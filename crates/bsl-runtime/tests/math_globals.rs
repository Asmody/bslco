use bsl_runtime::*;

fn dec(rt: &mut Runtime, text: &str) -> Value {
    match parse_number_literal(text).expect("valid number literal") {
        NumberLiteral::Int(value) => Value::int(value),
        NumberLiteral::Decimal(decimal) => rt.alloc_decimal(decimal),
    }
}

fn call(rt: &mut Runtime, name: &str, args: &[Value]) -> Result<Value, RuntimeError> {
    rt.call_builtin(name, args)
}

fn number_text(rt: &Runtime, value: Value) -> String {
    assert!(
        matches!(value.tag(), ValueTag::Int | ValueTag::Decimal),
        "expected numeric value, got {:?}",
        value.tag()
    );
    value_to_string(&rt.heap, value).expect("number conversion")
}

fn assert_number(rt: &Runtime, value: Value, expected: &str) {
    assert_eq!(number_text(rt, value), expected);
}

fn assert_int(value: Value) {
    assert_eq!(value.tag(), ValueTag::Int, "expected Int value, got {value:?}");
}

fn assert_decimal(value: Value) {
    assert_eq!(
        value.tag(),
        ValueTag::Decimal,
        "expected Decimal value, got {value:?}"
    );
}

fn assert_bsl_error_contains(result: Result<Value, RuntimeError>, expected: &str) {
    match result {
        Err(RuntimeError::Bsl(message)) => {
            assert!(
                message.contains(expected),
                "error message {message:?} does not contain {expected:?}"
            );
        }
        other => panic!("expected Bsl error containing {expected:?}, got {other:?}"),
    }
}

#[test]
fn round_matches_reference_vector_table() {
    let mut rt = Runtime::new();

    // (argument, expected value text, must be integral Int result)
    let cases: &[(&[&str], &str, bool)] = &[
        (&["1234.567"], "1235", true),
        (&["2234.567", "2"], "2234.57", false),
        (&["3234", "-2"], "3200", true),
        (&["4234.567", "-2"], "4200", true),
        (&["5234.55", "1"], "5234.6", false),
        (&["6234.55", "1", "0"], "6234.5", false),
        (&["7234.55", "1", "1"], "7234.6", false),
        (&["8234.555", "1", "0"], "8234.6", false),
        (&["9234.55", "1", "-4"], "9234.6", false),
        (&["10250", "-2", "0"], "10200", true),
        (&["11251", "-2", "0"], "11300", true),
        (&["12251", "-2", "1"], "12300", true),
        (&["-13250", "-2", "0"], "-13200", true),
        (&["-14251", "-2", "0"], "-14300", true),
        (&["-15250", "-2", "1"], "-15300", true),
        (&["-16234.55", "1", "0"], "-16234.5", false),
        (&["-17234.55", "1", "1"], "-17234.6", false),
        (&["-18234.551", "1", "0"], "-18234.6", false),
        (&["-19234.551", "1", "1"], "-19234.6", false),
    ];

    for (args, expected, integral) in cases {
        let mut values = Vec::with_capacity(args.len());
        for arg in args.iter() {
            values.push(dec(&mut rt, arg));
        }
        let result = call(&mut rt, "Окр", &values)
            .unwrap_or_else(|error| panic!("Окр({args:?}) failed: {error}"));
        assert_number(&rt, result, expected);
        if *integral {
            assert_int(result);
        } else {
            assert_decimal(result);
        }
    }

    // Numeric string arguments with a non-integral decimal mode.
    let value = rt.alloc_string("20234.5");
    let digits = rt.alloc_string("0");
    let mode = rt.alloc_decimal(Decimal::parse("-1.9").unwrap());
    let result = call(&mut rt, "Окр", &[value, digits, mode]).unwrap();
    assert_int(result);
    assert_number(&rt, result, "20235");
}

#[test]
fn round_handles_modes_and_fractional_boundaries() {
    let mut rt = Runtime::new();

    for (args, expected) in [
        (&["2.5", "0", "0"][..], "2"),
        (&["-2.5", "0", "0"][..], "-2"),
        (&["2.5", "0", "1"][..], "3"),
        (&["-2.5", "0", "1"][..], "-3"),
        (&["2.4", "0", "0"][..], "2"),
        (&["2.6", "0", "0"][..], "3"),
        (&["1.23", "5"][..], "1.23"),
        (&["-1.235", "2", "1"][..], "-1.24"),
        (&["-1.235", "2", "0"][..], "-1.23"),
    ] {
        let mut values = Vec::new();
        for arg in args {
            values.push(dec(&mut rt, arg));
        }
        let result = call(&mut rt, "Окр", &values)
            .unwrap_or_else(|error| panic!("Окр({args:?}) failed: {error}"));
        assert_number(&rt, result, expected);
    }
}

#[test]
fn math_functions_match_reference_values() {
    let mut rt = Runtime::new();
    let cases: &[(&str, &str, &str)] = &[
        ("Log", "256", "5.54517744447956"),
        ("Log10", "1000", "3"),
        ("Sin", "30", "-0.988031624092862"),
        ("Cos", "45", "0.52532198881773"),
        ("Tan", "45", "1.61977519054386"),
        ("ASin", "0.56", "0.594385800001062"),
        ("ACos", "0.56", "0.976410526793834"),
        ("ATan", "0.56", "0.510488321916776"),
    ];

    for (name, argument, expected) in cases {
        let value = dec(&mut rt, argument);
        let result = call(&mut rt, name, &[value])
            .unwrap_or_else(|error| panic!("{name}({argument}) failed: {error}"));
        assert_decimal(result);
        assert_number(&rt, result, expected);
    }

    let exp_arg = dec(&mut rt, "9");
    let exp = call(&mut rt, "Exp", &[exp_arg]).unwrap();
    assert_decimal(exp);
    assert_number(&rt, exp, "8103.08392757538");

    let rounded_exp = call(&mut rt, "Окр", &[exp, Value::int(10)]).unwrap();
    assert_number(&rt, rounded_exp, "8103.0839275754");
}

#[test]
fn math_domain_errors_are_bsl() {
    let mut rt = Runtime::new();

    for (name, argument) in [
        ("Log", "0"),
        ("Log", "-1"),
        ("Log10", "0"),
        ("Log10", "-2"),
        ("ASin", "1.5"),
        ("ASin", "-1.5"),
        ("ACos", "1.5"),
        ("ACos", "-1.5"),
        ("Exp", "1000"),
        ("Pow", "-1"),
    ] {
        let value = dec(&mut rt, argument);
        let args = if name == "Pow" {
            vec![value, dec(&mut rt, "0.5")]
        } else {
            vec![value]
        };
        match call(&mut rt, name, &args) {
            Err(RuntimeError::Bsl(_)) => {}
            other => panic!("expected Bsl domain error for {name}({argument}), got {other:?}"),
        }
    }
}

#[test]
fn pow_matches_all_reference_vectors() {
    let mut rt = Runtime::new();
    let cases: &[(&str, &str, &str)] = &[
        ("2", "2", "4"),
        ("2", "1", "2"),
        ("2", "0", "1"),
        ("2", "-1", "0.5"),
        ("2", "0.5", "1.4142135623731"),
        ("0.00065536", "-0.125", "2.5"),
        ("0", "2", "0"),
        ("2", "50", "1125899906842624"),
        ("2", "50.001", "1126680591722150"),
        ("2.001", "50", "1154394986095681.3754617408527"),
        ("2", "95", "39614081257132168796771975168"),
        ("2", "95.9999999999999", "79228162514258900000000000000"),
        ("3", "32", "1853020188851841"),
        ("5", "22", "2384185791015625"),
        ("7", "18", "1628413597910449"),
    ];

    for (base, exponent, expected) in cases {
        let base_value = dec(&mut rt, base);
        let exponent_value = dec(&mut rt, exponent);
        let result = call(&mut rt, "Pow", &[base_value, exponent_value])
            .unwrap_or_else(|error| panic!("Pow({base},{exponent}) failed: {error}"));
        assert_number(&rt, result, expected);
    }
}

#[test]
fn pow_rounds_to_29_digits_after_every_multiplication() {
    let mut rt = Runtime::new();
    let base = dec(&mut rt, "2.001");
    let exponent = dec(&mut rt, "50");
    let result = call(&mut rt, "Pow", &[base, exponent]).unwrap();
    // Final-only rounding of the exact product yields ...8526; the per-step
    // 29-significant-digit exponentiation-by-squaring result is ...8527.
    assert_number(&rt, result, "1154394986095681.3754617408527");
    assert_ne!(number_text(&rt, result), "1154394986095681.3754617408526");
}

#[test]
fn min_and_max_compare_reference_cases() {
    let mut rt = Runtime::new();

    let min_numbers = call(
        &mut rt,
        "Мин",
        &[
            Value::int(3),
            Value::int(1),
            Value::int(2),
            Value::int(5),
            Value::int(4),
        ],
    )
    .unwrap();
    assert_eq!(min_numbers.as_int(), Some(1));
    let min_single = call(&mut rt, "Мин", &[Value::int(3)]).unwrap();
    assert_eq!(min_single.as_int(), Some(3));

    let max_numbers = call(
        &mut rt,
        "Макс",
        &[
            Value::int(1),
            Value::int(3),
            Value::int(2),
            Value::int(5),
            Value::int(4),
        ],
    )
    .unwrap();
    assert_eq!(max_numbers.as_int(), Some(5));
    let max_single = call(&mut rt, "Макс", &[Value::int(5)]).unwrap();
    assert_eq!(max_single.as_int(), Some(5));

    let b = rt.alloc_string("Б");
    let v = rt.alloc_string("В");
    let a = rt.alloc_string("А");
    let g = rt.alloc_string("Г");
    let min_strings = call(&mut rt, "Мин", &[b, v, a, g]).unwrap();
    assert_eq!(text_of(&rt, min_strings), "А");
    let max_strings = call(&mut rt, "Макс", &[b, v, a, g]).unwrap();
    assert_eq!(text_of(&rt, max_strings), "Г");
    let min_string_single = call(&mut rt, "Мин", &[b]).unwrap();
    assert_eq!(text_of(&rt, min_string_single), "Б");
    let max_string_single = call(&mut rt, "Макс", &[b]).unwrap();
    assert_eq!(text_of(&rt, max_string_single), "Б");

    // Decimal/int mixed numeric comparison keeps the selected original value.
    let decimal = dec(&mut rt, "1.5");
    let min_mixed = call(&mut rt, "Мин", &[Value::int(3), decimal]).unwrap();
    assert_number(&rt, min_mixed, "1.5");
    assert_eq!(min_mixed.tag(), ValueTag::Decimal);

    // Variadic support beyond the five-argument reference cases.
    let six = call(
        &mut rt,
        "Мин",
        &[
            Value::int(5),
            Value::int(4),
            Value::int(3),
            Value::int(2),
            Value::int(1),
            Value::int(0),
        ],
    )
    .unwrap();
    assert_eq!(six.as_int(), Some(0));

    // Single argument is returned unchanged, even for non-comparable values.
    let single_undefined = call(&mut rt, "Мин", &[Value::undefined()]).unwrap();
    assert_eq!(single_undefined.tag(), ValueTag::Undefined);
    let single_undefined = call(&mut rt, "Макс", &[Value::undefined()]).unwrap();
    assert_eq!(single_undefined.tag(), ValueTag::Undefined);
}

#[test]
fn min_and_max_reject_mixed_or_incomparable_values() {
    let mut rt = Runtime::new();

    let mixed = rt.alloc_string("F");
    let result = call(
        &mut rt,
        "Мин",
        &[Value::int(1), mixed, Value::undefined()],
    );
    assert_bsl_error_contains(result, "Сравнение на больше/меньше");

    let result = call(
        &mut rt,
        "Макс",
        &[Value::int(1), mixed, Value::undefined()],
    );
    assert_bsl_error_contains(result, "Сравнение на больше/меньше");

    let result = call(
        &mut rt,
        "Мин",
        &[Value::undefined(), Value::int(1)],
    );
    assert_bsl_error_contains(result, "Сравнение на больше/меньше");

    let result = call(
        &mut rt,
        "Макс",
        &[Value::null(), Value::int(1)],
    );
    assert_bsl_error_contains(result, "Сравнение на больше/меньше");

    assert!(call(&mut rt, "Мин", &[]).is_err());
    assert!(call(&mut rt, "Макс", &[]).is_err());
}

fn text_of(rt: &Runtime, value: Value) -> String {
    assert_eq!(value.tag(), ValueTag::Str, "expected String value");
    value_to_string(&rt.heap, value).expect("string conversion")
}
