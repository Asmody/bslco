use bsl_runtime::*;

fn call(rt: &mut Runtime, name: &str, args: &[Value]) -> Result<Value, RuntimeError> {
    rt.call_builtin(name, args)
}

fn int(rt: &mut Runtime, name: &str, args: &[Value]) -> i64 {
    call(rt, name, args)
        .unwrap_or_else(|error| panic!("{name} failed: {error}"))
        .as_int()
        .unwrap_or_else(|| panic!("{name} did not return Int"))
}

fn bool_value(rt: &mut Runtime, name: &str, args: &[Value]) -> bool {
    call(rt, name, args)
        .unwrap_or_else(|error| panic!("{name} failed: {error}"))
        .as_bool()
        .unwrap_or_else(|| panic!("{name} did not return Bool"))
}

fn assert_bsl_error(result: Result<Value, RuntimeError>, context: &str) {
    match result {
        Err(RuntimeError::Bsl(_)) => {}
        other => panic!("expected Bsl error for {context}, got {other:?}"),
    }
}

fn binary_ints(rt: &mut Runtime, name: &str, left: i64, right: i64) -> i64 {
    int(rt, name, &[Value::int(left), Value::int(right)])
}

fn binary_bool(rt: &mut Runtime, name: &str, left: i64, right: i64) -> bool {
    bool_value(rt, name, &[Value::int(left), Value::int(right)])
}

#[test]
fn bitwise_and_matches_reference_cases() {
    let mut rt = Runtime::new();
    let max = 4_294_967_295;

    assert_eq!(binary_ints(&mut rt, "ПобитовоеИ", max, 0), 0);
    assert_eq!(binary_ints(&mut rt, "ПобитовоеИ", 0, max), 0);
    assert_eq!(binary_ints(&mut rt, "ПобитовоеИ", 1, max), 1);
    assert_eq!(binary_ints(&mut rt, "ПобитовоеИ", 2, max), 2);
    assert_eq!(binary_ints(&mut rt, "ПобитовоеИ", 7, 5), 5);
    assert_eq!(binary_ints(&mut rt, "побитовоеи", 7, 5), 5);
}

#[test]
fn bitwise_and_not_matches_reference_cases() {
    let mut rt = Runtime::new();
    let max = 4_294_967_295;

    assert_eq!(binary_ints(&mut rt, "ПобитовоеИНе", max, 0), max);
    assert_eq!(binary_ints(&mut rt, "ПобитовоеИНе", 0, max), 0);
    assert_eq!(binary_ints(&mut rt, "ПобитовоеИНе", 1, max), 0);
    assert_eq!(binary_ints(&mut rt, "ПобитовоеИНе", 2, max), 0);
    assert_eq!(binary_ints(&mut rt, "ПобитовоеИНе", 7, 5), 2);
}

#[test]
fn bitwise_or_and_xor_match_reference_cases() {
    let mut rt = Runtime::new();
    let max = 4_294_967_295;

    assert_eq!(binary_ints(&mut rt, "ПобитовоеИли", max, 0), max);
    assert_eq!(binary_ints(&mut rt, "ПобитовоеИли", 0, max), max);
    assert_eq!(binary_ints(&mut rt, "ПобитовоеИли", 1, max), max);
    assert_eq!(binary_ints(&mut rt, "ПобитовоеИли", 2, max), max);
    assert_eq!(binary_ints(&mut rt, "ПобитовоеИли", 7, 1), 7);
    assert_eq!(binary_ints(&mut rt, "ПобитовоеИли", 17, 7), 23);

    assert_eq!(
        binary_ints(&mut rt, "ПобитовоеИсключительноеИли", max, 0),
        max
    );
    assert_eq!(binary_ints(&mut rt, "ПобитовоеИсключительноеИли", 7, 1), 6);
    assert_eq!(
        binary_ints(&mut rt, "ПобитовоеИсключительноеИли", 17, 7),
        22
    );
}

#[test]
fn bitwise_operations_mask_to_u32() {
    let mut rt = Runtime::new();

    assert_eq!(
        binary_ints(&mut rt, "ПобитовоеИ", -1, 4_294_967_295),
        4_294_967_295
    );
    assert_eq!(
        binary_ints(&mut rt, "ПобитовоеИ", 4_294_967_296, 4_294_967_295),
        0
    );
    assert_eq!(
        binary_ints(&mut rt, "ПобитовыйСдвигВлево", 1, 31),
        2_147_483_648
    );
    assert_eq!(
        binary_ints(&mut rt, "ПобитовыйСдвигВправо", 4_294_967_295, 1),
        2_147_483_647
    );
}

#[test]
fn bitwise_shifts_match_reference_cases_and_validate_shift() {
    let mut rt = Runtime::new();

    assert_eq!(binary_ints(&mut rt, "ПобитовыйСдвигВлево", 1, 0), 1);
    assert_eq!(binary_ints(&mut rt, "ПобитовыйСдвигВлево", 1, 1), 2);
    assert_eq!(binary_ints(&mut rt, "ПобитовыйСдвигВлево", 1, 2), 4);
    assert_eq!(binary_ints(&mut rt, "ПобитовыйСдвигВлево", 1, 3), 8);

    for shift in [32, 33, -1, -2] {
        assert_bsl_error(
            call(
                &mut rt,
                "ПобитовыйСдвигВлево",
                &[Value::int(1), Value::int(shift)],
            ),
            "shift left out of range",
        );
    }

    assert_eq!(binary_ints(&mut rt, "ПобитовыйСдвигВправо", 1, 0), 1);
    assert_eq!(binary_ints(&mut rt, "ПобитовыйСдвигВправо", 2, 1), 1);
    assert_eq!(binary_ints(&mut rt, "ПобитовыйСдвигВправо", 3, 2), 0);
    assert_eq!(binary_ints(&mut rt, "ПобитовыйСдвигВправо", 8, 3), 1);

    for shift in [32, 33, -1, -2] {
        assert_bsl_error(
            call(
                &mut rt,
                "ПобитовыйСдвигВправо",
                &[Value::int(1), Value::int(shift)],
            ),
            "shift right out of range",
        );
    }
}

#[test]
fn set_bit_and_check_bit_match_reference_cases() {
    let mut rt = Runtime::new();

    let mut number = 0;
    for bit in 0..=3 {
        number = int(
            &mut rt,
            "УстановитьБит",
            &[Value::int(number), Value::int(bit), Value::int(1)],
        );
    }
    assert_eq!(number, 15);
    number = int(
        &mut rt,
        "УстановитьБит",
        &[Value::int(number), Value::int(0), Value::int(0)],
    );
    assert_eq!(number, 14);

    let truthy = int(
        &mut rt,
        "УстановитьБит",
        &[Value::int(0), Value::int(4), Value::int(7)],
    );
    assert_eq!(truthy, 16);
    let falsy = int(
        &mut rt,
        "УстановитьБит",
        &[Value::int(16), Value::int(4), Value::int(0)],
    );
    assert_eq!(falsy, 0);
    let bool_true = int(
        &mut rt,
        "УстановитьБит",
        &[Value::int(0), Value::int(2), Value::bool(true)],
    );
    assert_eq!(bool_true, 4);
    let bool_false = int(
        &mut rt,
        "УстановитьБит",
        &[Value::int(4), Value::int(2), Value::bool(false)],
    );
    assert_eq!(bool_false, 0);

    let number = 48;
    assert!(!binary_bool(&mut rt, "ПроверитьБит", number, 1));
    assert!(!binary_bool(&mut rt, "ПроверитьБит", number, 2));
    assert!(!binary_bool(&mut rt, "ПроверитьБит", number, 3));
    assert!(binary_bool(&mut rt, "ПроверитьБит", number, 4));
    assert!(binary_bool(&mut rt, "ПроверитьБит", number, 5));
    assert!(!binary_bool(&mut rt, "ПроверитьБит", number, 6));
}

#[test]
fn check_bit_mask_matches_reference_cases() {
    let mut rt = Runtime::new();

    assert!(binary_bool(&mut rt, "ПроверитьПоБитовойМаске", 127, 48));
    assert!(binary_bool(&mut rt, "ПроверитьПоБитовойМаске", 52, 48));
    assert!(binary_bool(&mut rt, "ПроверитьПоБитовойМаске", 56, 48));
    assert!(!binary_bool(&mut rt, "ПроверитьПоБитовойМаске", 33, 48));
    assert!(!binary_bool(&mut rt, "ПроверитьПоБитовойМаске", 47, 48));
}

#[test]
fn bitwise_rejects_non_int_and_invalid_bit_or_shift() {
    let mut rt = Runtime::new();
    let text = rt.alloc_string("1");
    let decimal = rt
        .binary(BinOp::Div, Value::int(3), Value::int(2))
        .expect("decimal");

    assert_bsl_error(
        call(&mut rt, "ПобитовоеИ", &[text, Value::int(1)]),
        "string operand",
    );
    assert_bsl_error(
        call(&mut rt, "ПобитовоеИли", &[Value::int(1), decimal]),
        "decimal operand",
    );
    assert_bsl_error(
        call(&mut rt, "ПобитовыйСдвигВлево", &[Value::int(1), text]),
        "string shift",
    );

    for bit in [32, 33, -1, -2] {
        assert_bsl_error(
            call(
                &mut rt,
                "УстановитьБит",
                &[Value::int(0), Value::int(bit), Value::int(1)],
            ),
            "set bit out of range",
        );
        assert_bsl_error(
            call(&mut rt, "ПроверитьБит", &[Value::int(48), Value::int(bit)]),
            "check bit out of range",
        );
    }

    assert_bsl_error(
        call(
            &mut rt,
            "УстановитьБит",
            &[text, Value::int(0), Value::int(1)],
        ),
        "non-int number in set bit",
    );
    assert_bsl_error(
        call(
            &mut rt,
            "УстановитьБит",
            &[Value::int(0), text, Value::int(1)],
        ),
        "non-int bit in set bit",
    );
}
