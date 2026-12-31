//! Deterministic cross-platform fuzz smoke for the frontend (stage 3.2).
//!
//! `cargo-fuzz`/libFuzzer is not available on the MSVC toolchain, so this
//! harness feeds structured pseudo-random inputs into the lexer, parser and
//! preprocessor. It is not coverage-guided, but it runs on every PR (also on
//! Linux in CI) and asserts the only allowed failure mode is a diagnostic —
//! never a panic, hang or abort. Found crashers should be reduced into
//! dedicated `#[test]`s.

use bsl_syntax::{lex, parse_module, SourceId, SourceText};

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

/// Character pool that stresses the lexer's edge cases: quotes, pipes,
/// directives, operators, digits and invalid UTF-8 continuation bytes.
/// Cyrillic identifiers are injected separately as valid UTF-8.
const POOL: &[u8] = b"\"'|#&\t \n\r\\{}[]().,;:=<>+-*/%0123456789_.eE+\xD0\x9F\xFF\xC3\x28";

/// Valid UTF-8 Cyrillic fragments (identifiers/keywords of the language).
const CYRILLIC: &[&str] = &[
    "Если",
    "Тогда",
    "Процедура",
    "КонецЕсли",
    "Истина",
    "х",
    "А",
];

fn fuzz_input(rng: &mut Pcg) -> String {
    let length = 1 + rng.below(220) as usize;
    let mut text = String::with_capacity(length);
    for _ in 0..length {
        let byte = POOL[rng.below(POOL.len() as u32) as usize];
        // Cyrillic injection: splice a valid UTF-8 identifier instead of the
        // raw continuation bytes, so half the noise is well-formed Cyrillic.
        if byte == 0xD0 {
            text.push_str(CYRILLIC[rng.below(CYRILLIC.len() as u32) as usize]);
        } else {
            text.push(byte as char);
        }
    }
    // Deterministic structural mutations: splice known-crashy shapes
    // (annotation towers, operator chains).
    match rng.below(8) {
        0 => format!("&А({text}&А)"),
        1 => format!("х = {};", "1 + ".repeat(rng.below(60) as usize + 1)),
        2 => format!("&А(&А({text})"),
        _ => text,
    }
}

#[test]
fn lexer_parser_survive_deterministic_noise() {
    let mut rng = Pcg(0x5EED05C0_u64);
    for iteration in 0..4000u32 {
        let text = fuzz_input(&mut rng);
        let source = SourceText::new(SourceId(0), "fuzz.os", &text);
        // Lexing must not panic; lexer diagnostics are allowed.
        let _tokens = lex(&source);
        // Parsing must not panic (annotation/chain guards abort, never crash).
        let parsed = parse_module(&source);
        for diagnostic in &parsed.diagnostics {
            assert!(
                !diagnostic.message.is_empty(),
                "iteration {iteration}: empty diagnostic for {text:?}"
            );
        }
    }
}

#[test]
fn parser_survives_deep_structured_nesting() {
    let mut rng = Pcg(0x5eed_0002_u64);
    for _ in 0..800u32 {
        let depth = 1 + rng.below(600) as usize;
        let shapes = [
            format!("{}1{}", "(".repeat(depth), ")".repeat(depth)),
            format!(
                "{}1{}",
                "Если Истина Тогда\n".repeat(depth),
                "\n".repeat(depth) + "КонецЕсли;"
            ),
            format!(
                "{}1{}",
                "Если Истина Тогда ".repeat(depth),
                "КонецЕсли;".repeat(depth)
            ),
            "&А(".repeat(depth) + "1" + &")".repeat(depth),
        ];
        for text in shapes {
            let source = SourceText::new(SourceId(0), "fuzz.os", &text);
            let _parsed = parse_module(&source);
        }
    }
}
