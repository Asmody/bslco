//! Deterministic cross-platform fuzz smoke for the runtime parsers
//! (stage 3.2): regex, JSON, gzip. libFuzzer/cargo-fuzz is unavailable on
//! MSVC, so this harness feeds structured pseudo-random inputs with a fixed
//! seed; the only allowed failure mode is a BSL `RuntimeError`, never a
//! panic, hang or abort. Found crashers should be reduced into dedicated
//! `#[test]`s.

use bsl_runtime::*;

/// Small deterministic PRNG (PCG-XSH-RR); same seed = same inputs.
struct Pcg(u64);

impl Pcg {
    fn next_u32(&mut self) -> u32 {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        let xorshifted = ((self.0 >> 18) ^ self.0) as u32;
        xorshifted >> 27
    }

    fn below(&mut self, bound: u32) -> u32 {
        self.next_u32() % bound
    }
}

const REGEX_POOL: &[u8] = b"(a+)+$[]()|?.*{2,5}\\d\\w^$[]";

fn fuzz_regex(rng: &mut Pcg) {
    let length = 1 + rng.below(30) as usize;
    let mut pattern = String::with_capacity(length);
    for _ in 0..length {
        pattern.push(REGEX_POOL[rng.below(REGEX_POOL.len() as u32) as usize] as char);
    }
    let input: Vec<u16> = (0..rng.below(120))
        .map(|_| match rng.below(4) {
            0 => b'a' as u16,
            1 => b'b' as u16,
            2 => 0x0430,
            _ => 0x0431,
        })
        .collect();
    // Compilation and matching must either succeed or return a BSL error
    // (compile limits, match budgets) — never panic.
    if let Ok(regex) = regex::Regex::compile(&pattern) {
        let flags = regex::RegexFlags::default();
        let _ = regex.is_match(&input, flags);
        let _ = regex.find(&input, flags);
    }
}

const JSON_POOL: &[u8] = b"{}[]\",:0123456789.-+truefalsnul\\ \t\n";

fn fuzz_json(rng: &mut Pcg) {
    let length = 1 + rng.below(200) as usize;
    let mut text = String::with_capacity(length);
    for _ in 0..length {
        text.push(JSON_POOL[rng.below(JSON_POOL.len() as u32) as usize] as char);
    }
    let mut rt = Runtime::new();
    let reader = rt.new_object("ЧтениеJSON", &[]).expect("new ЧтениеJSON");
    let source = rt.alloc_string(&text);
    rt.call_method(reader, "УстановитьСтроку", &[source])
        .expect("УстановитьСтроку");
    let _ = rt.call_builtin("ПрочитатьJSON", &[reader]);
}

fn fuzz_gzip(rng: &mut Pcg) {
    let length = rng.below(64) as usize;
    let mut data = Vec::with_capacity(length);
    for _ in 0..length {
        data.push(rng.below(256) as u8);
    }
    let _ = gzip::decompress_gzip(&data);
}

#[test]
fn regex_survives_deterministic_noise() {
    let mut rng = Pcg(0x5EED0C01);
    for _ in 0..3000u32 {
        fuzz_regex(&mut rng);
    }
}

#[test]
fn json_reader_survives_deterministic_noise() {
    let mut rng = Pcg(0x5EED0C02);
    for _ in 0..2000u32 {
        fuzz_json(&mut rng);
    }
}

#[test]
fn gzip_survives_deterministic_noise() {
    let mut rng = Pcg(0x5EED0C03);
    for _ in 0..2000u32 {
        fuzz_gzip(&mut rng);
    }
}

fn fuzz_xml(rng: &mut Pcg) {
    const XML_POOL: &[u8] = b"<>&/'\"?=?![CDATA[]-- \n\t";
    let length = 1 + rng.below(160) as usize;
    let mut text = String::with_capacity(length);
    for _ in 0..length {
        text.push(XML_POOL[rng.below(XML_POOL.len() as u32) as usize] as char);
    }
    // Random well-formed-ish heads keep the reader inside real code paths.
    let head = match rng.below(4) {
        0 => "<a>".to_string(),
        1 => "<?xml version=\"1.0\"?><root>".to_string(),
        2 => "<!--".to_string(),
        _ => String::new(),
    };
    let mut rt = Runtime::new();
    let reader = rt.new_object("ЧтениеXML", &[]).expect("new ЧтениеXML");
    let source = rt.alloc_string(&format!("{head}{text}"));
    // УстановитьСтроку validates eagerly: malformed XML is a BSL error —
    // an allowed outcome that ends this input.
    match rt.call_method(reader, "УстановитьСтроку", &[source]) {
        Ok(_) => {}
        Err(_) => return,
    }
    // Draining the reader must yield events or a BSL error — never a panic
    // or an endless event stream. `Прочитать` returns Истина per event and
    // Ложь at the end of the document; the event cap bounds malformed
    // inputs that would keep the parser looping.
    let mut events = 0usize;
    let mut more = true;
    while more {
        let outcome = rt.call_method(reader, "Прочитать", &[]);
        more = match outcome {
            Ok(value) => ops::to_bool(&rt.heap, value).unwrap_or(false),
            Err(_) => false,
        };
        if !more {
            break;
        }
        events += 1;
        assert!(
            events < 10_000,
            "XML reader emitted an unbounded event stream for input: {head}{text}"
        );
    }
}

#[test]
fn xml_reader_survives_deterministic_noise() {
    let mut rng = Pcg(0x5EED0C04);
    for _ in 0..1500u32 {
        fuzz_xml(&mut rng);
    }
}
