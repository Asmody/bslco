use bsl_syntax::{parse_module, SourceId, SourceText};

fn next(state: &mut u64) -> u64 {
    *state ^= *state << 13;
    *state ^= *state >> 7;
    *state ^= *state << 17;
    *state
}

#[test]
fn parser_never_panics_on_garbage() {
    let pieces = [
        "Если",
        "Тогда",
        "КонецЕсли",
        "Процедура",
        "Функция",
        "Перем",
        "Новый",
        "Попытка",
        "Исключение",
        "Цикл",
        "Для",
        "Каждого",
        "Из",
        "Пока",
        "Возврат",
        "(",
        ")",
        "[",
        "]",
        "{",
        "}",
        "\"",
        "'",
        "#",
        "&",
        "~",
        ":",
        ";",
        ",",
        ".",
        "=",
        "+",
        "-",
        "*",
        "/",
        "%",
        "<>",
        "<=",
        "А",
        "Б",
        "123",
        "\n",
        " ",
        "#Если",
        "#КонецЕсли",
        "#Использовать",
        "//",
        "|",
        "!",
    ];
    let mut state = 0x9E37_79B9_7F4A_7C15u64;
    for index in 0..2000 {
        let length = (next(&mut state) % 60) as usize;
        let mut source = String::new();
        for _ in 0..length {
            let piece = pieces[(next(&mut state) as usize) % pieces.len()];
            source.push_str(piece);
        }
        let result = std::panic::catch_unwind(|| {
            let text = SourceText::new(SourceId(0), "fuzz.os", source.clone());
            let _ = parse_module(&text);
        });
        assert!(
            result.is_ok(),
            "panic on generated input #{index}: {source:?}"
        );
    }
}
