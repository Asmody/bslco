use bsl_runtime::*;
use std::cell::RefCell;
use std::rc::Rc;

fn dec(rt: &mut Runtime, text: &str) -> Value {
    rt.alloc_decimal(Decimal::parse(text).unwrap())
}

fn text(rt: &Runtime, value: Value) -> String {
    value_to_string(&rt.heap, value).expect("value_to_string")
}

fn eq(rt: &Runtime, a: Value, b: Value) -> bool {
    values_equal(&rt.heap, a, b).expect("values_equal")
}

fn type_label(rt: &Runtime, value: Value) -> String {
    let id = value.as_obj().expect("type value is object");
    match rt.heap.get(id).expect("type heap object") {
        HeapObject::Type { name } => name.clone(),
        other => panic!("expected Type, got {other:?}"),
    }
}

fn expect_bound_method(rt: &Runtime, value: Value, receiver: Value, name: &str) {
    let id = value.as_obj().expect("bound method is object");
    match rt.heap.get(id).expect("bound method heap object") {
        HeapObject::BoundMethod {
            receiver: actual_receiver,
            name: actual_name,
        } => {
            assert_eq!(*actual_receiver, receiver);
            assert_eq!(actual_name.as_str(), name);
        }
        other => panic!("expected BoundMethod, got {other:?}"),
    }
}

#[test]
fn int_arithmetic_division_mod_and_overflow() {
    let mut rt = Runtime::new();
    assert_eq!(
        rt.binary(BinOp::Add, Value::int(1), Value::int(2)).unwrap(),
        Value::int(3)
    );
    assert_eq!(
        rt.binary(BinOp::Sub, Value::int(7), Value::int(2)).unwrap(),
        Value::int(5)
    );
    assert_eq!(
        rt.binary(BinOp::Mul, Value::int(6), Value::int(7)).unwrap(),
        Value::int(42)
    );

    // Exact integer division stays Int.
    assert_eq!(
        rt.binary(BinOp::Div, Value::int(6), Value::int(2)).unwrap(),
        Value::int(3)
    );
    // Non-exact division returns Decimal.
    let seven_halves = rt.binary(BinOp::Div, Value::int(7), Value::int(2)).unwrap();
    assert_eq!(seven_halves.tag(), ValueTag::Decimal);
    assert_eq!(text(&rt, seven_halves), "3.5");
    let three_and_a_half = dec(&mut rt, "3.5");
    assert!(eq(&rt, seven_halves, three_and_a_half));
    assert!(!eq(&rt, seven_halves, Value::int(3)));

    // Division by zero, both Int and Decimal rhs.
    assert_eq!(
        rt.binary(BinOp::Div, Value::int(1), Value::int(0))
            .unwrap_err(),
        RuntimeError::DivisionByZero
    );
    let zero = dec(&mut rt, "0");
    assert_eq!(
        rt.binary(BinOp::Div, Value::int(1), zero).unwrap_err(),
        RuntimeError::DivisionByZero
    );

    // Modulo.
    assert_eq!(
        rt.binary(BinOp::Mod, Value::int(7), Value::int(3)).unwrap(),
        Value::int(1)
    );
    assert_eq!(
        rt.binary(BinOp::Mod, Value::int(-7), Value::int(3))
            .unwrap(),
        Value::int(-1)
    );
    assert_eq!(
        rt.binary(BinOp::Mod, Value::int(1), Value::int(0))
            .unwrap_err(),
        RuntimeError::DivisionByZero
    );
    // Decimal remainder keeps the sign of the dividend (C# semantics,
    // OneScript oracle: `5.5 % 2 = 1.5`, `-5.5 % 2 = -1.5`).
    let five_and_half = dec(&mut rt, "5.5");
    let remainder = rt.binary(BinOp::Mod, five_and_half, Value::int(2)).unwrap();
    assert_eq!(text(&rt, remainder), "1.5");
    let minus_five_and_half = dec(&mut rt, "-5.5");
    let signed_remainder = rt
        .binary(BinOp::Mod, minus_five_and_half, Value::int(2))
        .unwrap();
    assert_eq!(text(&rt, signed_remainder), "-1.5");

    // Decimal arithmetic with mixed operands.
    let one_half = dec(&mut rt, "1.5");
    let sum = rt.binary(BinOp::Add, one_half, Value::int(2)).unwrap();
    assert_eq!(text(&rt, sum), "3.5");
    let product = rt.binary(BinOp::Mul, one_half, Value::int(2)).unwrap();
    assert_eq!(text(&rt, product), "3");
    assert!(eq(&rt, product, Value::int(3)));
    let difference = rt.binary(BinOp::Sub, Value::int(1), one_half).unwrap();
    assert_eq!(text(&rt, difference), "-0.5");

    // Overflow promotes Int to Decimal instead of panicking.
    let max_sum = rt
        .binary(BinOp::Add, Value::int(i64::MAX), Value::int(1))
        .unwrap();
    assert_eq!(max_sum.tag(), ValueTag::Decimal);
    assert_eq!(text(&rt, max_sum), "9223372036854775808");
    let min_diff = rt
        .binary(BinOp::Sub, Value::int(i64::MIN), Value::int(1))
        .unwrap();
    assert_eq!(min_diff.tag(), ValueTag::Decimal);
    assert_eq!(text(&rt, min_diff), "-9223372036854775809");
    let product = rt
        .binary(BinOp::Mul, Value::int(i64::MAX), Value::int(2))
        .unwrap();
    assert_eq!(product.tag(), ValueTag::Decimal);
    assert_eq!(text(&rt, product), "18446744073709551614");

    // Non-numeric operands are type mismatches.
    assert!(matches!(
        rt.binary(BinOp::Add, Value::int(1), Value::bool(true)),
        Err(RuntimeError::TypeMismatch { .. })
    ));
    assert!(matches!(
        rt.binary(BinOp::Sub, Value::undefined(), Value::int(1)),
        Err(RuntimeError::TypeMismatch { .. })
    ));
}

#[test]
fn string_concat_equality_comparisons_and_logic() {
    let mut rt = Runtime::new();
    let hello = rt.alloc_string("При");
    let world = rt.alloc_string("вет");
    let joined = rt.binary(BinOp::Add, hello, world).unwrap();
    assert_eq!(text(&rt, joined), "Привет");
    let expected = rt.alloc_string("Привет");
    assert!(eq(&rt, joined, expected));

    // Equality across null/undefined/numeric/string/bool/object identities.
    assert!(eq(&rt, Value::null(), Value::null()));
    assert!(eq(&rt, Value::undefined(), Value::undefined()));
    assert!(!eq(&rt, Value::null(), Value::undefined()));
    let one_decimal = dec(&mut rt, "1.0");
    assert!(eq(&rt, Value::int(1), one_decimal));
    assert!(eq(&rt, one_decimal, Value::int(1)));
    let decimal_a = dec(&mut rt, "1.25");
    let decimal_b = dec(&mut rt, "1.250");
    assert!(eq(&rt, decimal_a, decimal_b));
    assert!(!eq(&rt, Value::int(1), Value::int(2)));
    assert!(eq(&rt, Value::bool(true), Value::bool(true)));
    assert!(!eq(&rt, Value::bool(true), Value::bool(false)));
    let another_greeting = rt.alloc_string("Привет");
    assert!(eq(&rt, joined, another_greeting));
    let lowercase_greeting = rt.alloc_string("привет");
    assert!(!eq(&rt, joined, lowercase_greeting));
    let one_string = rt.alloc_string("1");
    assert!(!eq(&rt, Value::int(1), one_string));
    assert!(!eq(&rt, Value::bool(false), Value::int(0)));
    let array = rt.alloc_array(vec![]);
    let same_array = array;
    let other_array = rt.alloc_array(vec![]);
    assert!(eq(&rt, array, same_array));
    assert!(!eq(&rt, array, other_array));
    let cell_id = rt.make_ref_cell(Value::int(1));
    let cell = Value::ref_value(cell_id);
    assert!(eq(&rt, cell, cell));
    assert!(!eq(&rt, cell, array));

    // Relational comparisons on numbers and strings.
    let one = Value::int(1);
    let two = Value::int(2);
    assert!(rt.binary(BinOp::Lt, one, two).unwrap().as_bool().unwrap());
    assert!(!rt.binary(BinOp::Lt, two, one).unwrap().as_bool().unwrap());
    assert!(rt.binary(BinOp::Le, one, one).unwrap().as_bool().unwrap());
    assert!(rt.binary(BinOp::Gt, two, one).unwrap().as_bool().unwrap());
    assert!(rt.binary(BinOp::Ge, one, one).unwrap().as_bool().unwrap());
    let one_and_half = dec(&mut rt, "1.5");
    assert!(rt
        .binary(BinOp::Lt, one_and_half, two)
        .unwrap()
        .as_bool()
        .unwrap());
    let a = rt.alloc_string("А");
    let b = rt.alloc_string("Б");
    assert!(rt.binary(BinOp::Lt, a, b).unwrap().as_bool().unwrap());
    assert!(rt.binary(BinOp::Ge, b, a).unwrap().as_bool().unwrap());
    assert!(matches!(
        rt.binary(BinOp::Lt, Value::bool(true), Value::bool(false)),
        Err(RuntimeError::TypeMismatch { .. })
    ));
    assert!(matches!(
        rt.binary(BinOp::Lt, one, a),
        Err(RuntimeError::TypeMismatch { .. })
    ));

    // Eq / NotEq operators.
    let one_decimal = dec(&mut rt, "1.0");
    assert!(rt
        .binary(BinOp::Eq, Value::int(1), one_decimal)
        .unwrap()
        .as_bool()
        .unwrap());
    assert!(rt
        .binary(BinOp::NotEq, Value::int(1), Value::int(2))
        .unwrap()
        .as_bool()
        .unwrap());
    assert!(!rt
        .binary(BinOp::NotEq, Value::null(), Value::null())
        .unwrap()
        .as_bool()
        .unwrap());

    // Boolean logic and unary operators.
    assert!(!rt
        .binary(BinOp::And, Value::bool(true), Value::bool(false))
        .unwrap()
        .as_bool()
        .unwrap());
    assert!(rt
        .binary(BinOp::And, Value::bool(true), Value::bool(true))
        .unwrap()
        .as_bool()
        .unwrap());
    assert!(rt
        .binary(BinOp::Or, Value::bool(false), Value::bool(true))
        .unwrap()
        .as_bool()
        .unwrap());
    assert!(!rt
        .binary(BinOp::Or, Value::bool(false), Value::bool(false))
        .unwrap()
        .as_bool()
        .unwrap());
    let x = rt.alloc_string("x");
    assert!(rt
        .binary(BinOp::And, Value::int(1), x)
        .unwrap()
        .as_bool()
        .unwrap());
    assert!(rt
        .unary(UnOp::Not, Value::bool(false))
        .unwrap()
        .as_bool()
        .unwrap());
    assert!(!rt
        .unary(UnOp::Not, Value::bool(true))
        .unwrap()
        .as_bool()
        .unwrap());
    assert!(rt
        .unary(UnOp::Not, Value::int(0))
        .unwrap()
        .as_bool()
        .unwrap());

    assert_eq!(rt.unary(UnOp::Plus, Value::int(5)).unwrap(), Value::int(5));
    let two_and_half = dec(&mut rt, "2.5");
    let decimal_plus = rt.unary(UnOp::Plus, two_and_half).unwrap();
    assert_eq!(text(&rt, decimal_plus), "2.5");
    let forty_two = rt.alloc_string("42");
    assert_eq!(rt.unary(UnOp::Plus, forty_two).unwrap(), Value::int(42));
    let negative_decimal_text = rt.alloc_string("-12.5");
    let string_decimal_plus = rt.unary(UnOp::Plus, negative_decimal_text).unwrap();
    assert_eq!(string_decimal_plus.tag(), ValueTag::Decimal);
    assert_eq!(text(&rt, string_decimal_plus), "-12.5");
    let not_a_number = rt.alloc_string("abc");
    assert!(matches!(
        rt.unary(UnOp::Plus, not_a_number),
        Err(RuntimeError::TypeMismatch { .. })
    ));
    assert_eq!(
        rt.unary(UnOp::Minus, Value::int(5)).unwrap(),
        Value::int(-5)
    );
    let min_negated = rt.unary(UnOp::Minus, Value::int(i64::MIN)).unwrap();
    assert_eq!(min_negated.tag(), ValueTag::Decimal);
    assert_eq!(text(&rt, min_negated), "9223372036854775808");
    let two_and_half = dec(&mut rt, "2.5");
    let negated = rt.unary(UnOp::Minus, two_and_half).unwrap();
    assert_eq!(text(&rt, negated), "-2.5");
    assert!(matches!(
        rt.unary(UnOp::Minus, Value::bool(true)),
        Err(RuntimeError::TypeMismatch { .. })
    ));
}

#[test]
fn truthiness_type_names_and_value_to_string() {
    let mut rt = Runtime::new();
    assert!(!rt.to_bool(Value::bool(false)).unwrap());
    assert!(rt.to_bool(Value::bool(true)).unwrap());
    assert!(!rt.to_bool(Value::null()).unwrap());
    assert!(!rt.to_bool(Value::undefined()).unwrap());
    assert!(!rt.to_bool(Value::int(0)).unwrap());
    assert!(rt.to_bool(Value::int(1)).unwrap());
    let decimal_zero = dec(&mut rt, "0.0");
    assert!(!rt.to_bool(decimal_zero).unwrap());
    let decimal_small = dec(&mut rt, "0.1");
    assert!(rt.to_bool(decimal_small).unwrap());
    let empty_string = rt.alloc_string("");
    assert!(!rt.to_bool(empty_string).unwrap());
    let nonempty_string = rt.alloc_string("да");
    assert!(rt.to_bool(nonempty_string).unwrap());
    let empty_array = rt.alloc_array(vec![]);
    assert!(rt.to_bool(empty_array).unwrap());
    let structure = rt.alloc_structure();
    assert!(rt.to_bool(structure).unwrap());
    let map = rt.alloc_map();
    assert!(rt.to_bool(map).unwrap());

    // Free helpers mirror Runtime methods.
    assert!(!to_bool(&rt.heap, Value::null()).unwrap());
    assert!(to_bool(&rt.heap, Value::int(7)).unwrap());

    let decimal_value = dec(&mut rt, "1.5");
    let string_value = rt.alloc_string("x");
    assert_eq!(type_name(&rt.heap, Value::undefined()), "Неопределено");
    assert_eq!(type_name(&rt.heap, Value::null()), "Null");
    assert_eq!(type_name(&rt.heap, Value::bool(true)), "Булево");
    assert_eq!(type_name(&rt.heap, Value::int(1)), "Число");
    assert_eq!(type_name(&rt.heap, decimal_value), "Число");
    assert_eq!(type_name(&rt.heap, string_value), "Строка");
    assert_eq!(type_name(&rt.heap, Value::date(0)), "Дата");
    assert_eq!(type_name(&rt.heap, Value::empty_date()), "Дата");
    assert_eq!(type_name(&rt.heap, empty_array), "Массив");
    assert_eq!(type_name(&rt.heap, structure), "Структура");
    assert_eq!(type_name(&rt.heap, map), "Соответствие");
    let callable = rt.alloc_callable(CallableValue::Builtin {
        id: 1,
        name: "Строка".to_string(),
    });
    assert_eq!(type_name(&rt.heap, callable), "Объект");
    let module_ref = rt.alloc_module_ref(0);
    assert_eq!(type_name(&rt.heap, module_ref), "Объект");
    let cell_id = rt.make_ref_cell(Value::int(1));
    let cell = Value::ref_value(cell_id);
    assert_eq!(type_name(&rt.heap, cell), "Ссылка");

    assert_eq!(value_to_string(&rt.heap, Value::int(42)).unwrap(), "42");
    let decimal_text = value_to_string(&rt.heap, decimal_value).unwrap();
    assert_eq!(decimal_text, "1.5");
    assert_eq!(value_to_string(&rt.heap, Value::bool(true)).unwrap(), "Да");
    assert_eq!(
        value_to_string(&rt.heap, Value::bool(false)).unwrap(),
        "Нет"
    );
    assert_eq!(value_to_string(&rt.heap, Value::null()).unwrap(), "Null");
    assert_eq!(value_to_string(&rt.heap, Value::undefined()).unwrap(), "");
    assert_eq!(value_to_string(&rt.heap, string_value).unwrap(), "x");
    assert_eq!(value_to_string(&rt.heap, empty_array).unwrap(), "Массив");
    assert_eq!(value_to_string(&rt.heap, structure).unwrap(), "Структура");
    assert_eq!(value_to_string(&rt.heap, map).unwrap(), "Соответствие");
    assert_eq!(value_to_string(&rt.heap, cell).unwrap(), "Ссылка");
    assert_eq!(value_to_string(&rt.heap, Value::empty_date()).unwrap(), "");
    assert!(!value_to_string(&rt.heap, Value::date(0))
        .unwrap()
        .is_empty());
}

#[test]
fn array_indexing_and_methods() {
    let mut rt = Runtime::new();
    let array = rt.alloc_array(vec![Value::int(1), Value::int(2)]);
    assert_eq!(rt.index_get(array, Value::int(0)).unwrap(), Value::int(1));
    assert_eq!(rt.index_get(array, Value::int(1)).unwrap(), Value::int(2));
    assert!(matches!(
        rt.index_get(array, Value::int(2)),
        Err(RuntimeError::IndexOutOfBounds(_))
    ));
    assert!(matches!(
        rt.index_get(array, Value::int(-1)),
        Err(RuntimeError::IndexOutOfBounds(_))
    ));
    let one_decimal = dec(&mut rt, "1.0");
    assert_eq!(rt.index_get(array, one_decimal).unwrap(), Value::int(2));
    let one_string = rt.alloc_string("1");
    assert!(matches!(
        rt.index_get(array, one_string),
        Err(RuntimeError::TypeMismatch { .. })
    ));
    let one_and_half = dec(&mut rt, "1.5");
    assert!(matches!(
        rt.index_get(array, one_and_half),
        Err(RuntimeError::TypeMismatch { .. })
    ));

    rt.index_set(array, Value::int(1), Value::int(9)).unwrap();
    assert_eq!(rt.index_get(array, Value::int(1)).unwrap(), Value::int(9));
    assert!(matches!(
        rt.index_set(array, Value::int(2), Value::int(1)),
        Err(RuntimeError::IndexOutOfBounds(_))
    ));

    // Member lookup yields a bound method; unknown member is an error.
    let bound = rt.member_get(array, "Добавить").unwrap();
    expect_bound_method(&rt, bound, array, "Добавить");
    let bound_lower = rt.member_get(array, "добавить").unwrap();
    expect_bound_method(&rt, bound_lower, array, "добавить");
    assert!(matches!(
        rt.member_get(array, "НетТакогоМетода"),
        Err(RuntimeError::UnknownMember(_))
    ));

    assert_eq!(
        rt.call_method(array, "Добавить", &[Value::int(3)]).unwrap(),
        Value::undefined()
    );
    assert_eq!(
        rt.call_method(array, "Количество", &[]).unwrap(),
        Value::int(3)
    );
    assert_eq!(
        rt.call_method(array, "ВГраница", &[]).unwrap(),
        Value::int(2)
    );
    assert_eq!(rt.index_get(array, Value::int(2)).unwrap(), Value::int(3));

    assert_eq!(
        rt.call_method(array, "Найти", &[Value::int(9)]).unwrap(),
        Value::int(1)
    );
    assert_eq!(
        rt.call_method(array, "Найти", &[Value::int(2)]).unwrap(),
        Value::undefined()
    );
    assert_eq!(
        rt.call_method(array, "Найти", &[Value::int(99)]).unwrap(),
        Value::undefined()
    );
    let one_text = rt.alloc_string("один");
    let two_text = rt.alloc_string("два");
    let string_array = rt.alloc_array(vec![one_text, two_text]);
    let needle = rt.alloc_string("два");
    assert_eq!(
        rt.call_method(string_array, "Найти", &[needle]).unwrap(),
        Value::int(1)
    );

    // Insert/delete (0-based, insert accepts 0..=len, delete returns removed).
    rt.call_method(array, "Вставить", &[Value::int(1), Value::int(8)])
        .unwrap();
    assert_eq!(
        rt.call_method(array, "Количество", &[]).unwrap(),
        Value::int(4)
    );
    assert_eq!(rt.index_get(array, Value::int(0)).unwrap(), Value::int(1));
    assert_eq!(rt.index_get(array, Value::int(1)).unwrap(), Value::int(8));
    assert_eq!(rt.index_get(array, Value::int(2)).unwrap(), Value::int(9));
    assert_eq!(rt.index_get(array, Value::int(3)).unwrap(), Value::int(3));
    assert!(matches!(
        rt.call_method(array, "Вставить", &[Value::int(99), Value::int(0)]),
        Err(RuntimeError::IndexOutOfBounds(_))
    ));
    assert_eq!(
        rt.call_method(array, "Удалить", &[Value::int(1)]).unwrap(),
        Value::int(8)
    );
    assert_eq!(
        rt.call_method(array, "Количество", &[]).unwrap(),
        Value::int(3)
    );
    assert_eq!(rt.index_get(array, Value::int(1)).unwrap(), Value::int(9));
    assert!(matches!(
        rt.call_method(array, "Удалить", &[Value::int(99)]),
        Err(RuntimeError::IndexOutOfBounds(_))
    ));

    // Copy is independent.
    let copy = rt.call_method(array, "Скопировать", &[]).unwrap();
    assert_ne!(copy, array);
    assert_eq!(
        rt.call_method(copy, "Количество", &[]).unwrap(),
        Value::int(3)
    );
    rt.call_method(copy, "Добавить", &[Value::int(100)])
        .unwrap();
    assert_eq!(
        rt.call_method(copy, "Количество", &[]).unwrap(),
        Value::int(4)
    );
    assert_eq!(
        rt.call_method(array, "Количество", &[]).unwrap(),
        Value::int(3)
    );

    // Clear.
    rt.call_method(array, "Очистить", &[]).unwrap();
    assert_eq!(
        rt.call_method(array, "Количество", &[]).unwrap(),
        Value::int(0)
    );
    assert_eq!(
        rt.call_method(array, "ВГраница", &[]).unwrap(),
        Value::int(-1)
    );
    assert!(matches!(
        rt.index_get(array, Value::int(0)),
        Err(RuntimeError::IndexOutOfBounds(_))
    ));

    // Arity and unknown method errors.
    assert!(matches!(
        rt.call_method(copy, "Добавить", &[]),
        Err(RuntimeError::InsufficientArguments(_))
    ));
    assert!(matches!(
        rt.call_method(copy, "Вставить", &[Value::int(1)]),
        Err(RuntimeError::InsufficientArguments(_))
    ));
    assert!(matches!(
        rt.call_method(copy, "Найти", &[]),
        Err(RuntimeError::InsufficientArguments(_))
    ));
    assert!(matches!(
        rt.call_method(copy, "Добавить", &[Value::int(1), Value::int(2)]),
        Err(RuntimeError::TypeMismatch { .. })
    ));
    assert!(matches!(
        rt.call_method(copy, "НетТакогоМетода", &[]),
        Err(RuntimeError::UnknownMethod(_))
    ));
}

#[test]
fn structure_fields_and_methods() {
    let mut rt = Runtime::new();
    let structure = rt.alloc_structure();
    rt.member_set(structure, "Поле", Value::int(5)).unwrap();
    assert_eq!(rt.member_get(structure, "поле").unwrap(), Value::int(5));
    assert_eq!(rt.member_get(structure, "ПОЛЕ").unwrap(), Value::int(5));
    rt.member_set(structure, "поле", Value::int(7)).unwrap();
    assert_eq!(rt.member_get(structure, "Поле").unwrap(), Value::int(7));
    assert_eq!(
        rt.call_method(structure, "Количество", &[]).unwrap(),
        Value::int(1)
    );
    assert!(matches!(
        rt.member_get(structure, "Нет"),
        Err(RuntimeError::UnknownMember(_))
    ));

    let other_key = rt.alloc_string("Другое");
    rt.call_method(structure, "Вставить", &[other_key, Value::int(9)])
        .unwrap();
    assert_eq!(rt.member_get(structure, "другое").unwrap(), Value::int(9));
    assert_eq!(rt.index_get(structure, other_key).unwrap(), Value::int(9));
    assert_eq!(
        rt.call_method(structure, "Количество", &[]).unwrap(),
        Value::int(2)
    );
    assert_eq!(
        rt.call_method(structure, "Свойство", &[other_key]).unwrap(),
        Value::bool(true)
    );
    let missing_key = rt.alloc_string("Нет");
    assert_eq!(
        rt.call_method(structure, "Свойство", &[missing_key])
            .unwrap(),
        Value::bool(false)
    );
    let out_ref = Value::ref_value(rt.make_ref_cell(Value::undefined()));
    assert_eq!(
        rt.call_method(structure, "Свойство", &[other_key, out_ref])
            .unwrap(),
        Value::bool(true)
    );
    assert_eq!(rt.ref_get(out_ref).unwrap(), Value::int(9));
    assert_eq!(
        rt.index_get(structure, missing_key).unwrap(),
        Value::undefined()
    );

    // Index assignment inserts/replaces fields case-insensitively.
    let lower_other = rt.alloc_string("другое");
    rt.index_set(structure, lower_other, Value::int(11))
        .unwrap();
    assert_eq!(rt.member_get(structure, "Другое").unwrap(), Value::int(11));
    assert_eq!(
        rt.call_method(structure, "Количество", &[]).unwrap(),
        Value::int(2)
    );

    // Field lookup wins over method names on member_get.
    rt.member_set(structure, "Количество", Value::int(42))
        .unwrap();
    assert_eq!(
        rt.member_get(structure, "количество").unwrap(),
        Value::int(42)
    );
    assert_eq!(
        rt.call_method(structure, "Количество", &[]).unwrap(),
        Value::int(3)
    );

    let removed = rt.call_method(structure, "Удалить", &[other_key]).unwrap();
    assert_eq!(removed, Value::undefined());
    assert_eq!(
        rt.call_method(structure, "Свойство", &[other_key]).unwrap(),
        Value::bool(false)
    );
    assert_eq!(
        rt.call_method(structure, "Удалить", &[other_key]).unwrap(),
        Value::undefined()
    );
    assert_eq!(
        rt.call_method(structure, "Количество", &[]).unwrap(),
        Value::int(2)
    );

    // Bound method lookup after field lookup.
    let bound = rt.member_get(structure, "Вставить").unwrap();
    expect_bound_method(&rt, bound, structure, "Вставить");
    assert!(matches!(
        rt.member_get(structure, "НетТакого"),
        Err(RuntimeError::UnknownMember(_))
    ));
    let x = rt.alloc_string("x");
    assert!(matches!(
        rt.call_method(structure, "Вставить", &[x]),
        Err(RuntimeError::InsufficientArguments(_))
    ));
    assert!(matches!(
        rt.call_method(structure, "Вставить", &[Value::int(1), Value::int(2)]),
        Err(RuntimeError::TypeMismatch { .. })
    ));
    assert!(matches!(
        rt.call_method(structure, "НетТакогоМетода", &[]),
        Err(RuntimeError::UnknownMethod(_))
    ));
}

#[test]
fn map_methods_and_indexing() {
    let mut rt = Runtime::new();
    let map = rt.alloc_map();
    let key = rt.alloc_string("Ключ");
    rt.call_method(map, "Вставить", &[key, Value::int(1)])
        .unwrap();
    let equal_key = rt.alloc_string("Ключ");
    assert_eq!(
        rt.call_method(map, "Получить", &[equal_key]).unwrap(),
        Value::int(1)
    );
    assert_eq!(rt.index_get(map, equal_key).unwrap(), Value::int(1));
    assert_eq!(
        rt.call_method(map, "Количество", &[]).unwrap(),
        Value::int(1)
    );

    // Replace existing semantic key.
    rt.call_method(map, "Вставить", &[equal_key, Value::int(2)])
        .unwrap();
    assert_eq!(
        rt.call_method(map, "Получить", &[key]).unwrap(),
        Value::int(2)
    );
    assert_eq!(
        rt.call_method(map, "Количество", &[]).unwrap(),
        Value::int(1)
    );

    // Non-string keys use semantic equality too.
    let seven_text = rt.alloc_string("семь");
    rt.call_method(map, "Вставить", &[Value::int(7), seven_text])
        .unwrap();
    let seven_decimal = dec(&mut rt, "7.0");
    let got_seven = rt.call_method(map, "Получить", &[seven_decimal]).unwrap();
    assert!(eq(&rt, got_seven, seven_text));
    assert_eq!(
        rt.call_method(map, "Количество", &[]).unwrap(),
        Value::int(2)
    );

    // Index assignment through map.
    let new_key = rt.alloc_string("Новый");
    rt.index_set(map, new_key, Value::int(3)).unwrap();
    assert_eq!(
        rt.call_method(map, "Получить", &[new_key]).unwrap(),
        Value::int(3)
    );
    rt.index_set(map, new_key, Value::int(4)).unwrap();
    assert_eq!(
        rt.call_method(map, "Количество", &[]).unwrap(),
        Value::int(3)
    );

    let missing = rt.alloc_string("Нет");
    assert_eq!(
        rt.call_method(map, "Получить", &[missing]).unwrap(),
        Value::undefined()
    );
    assert_eq!(rt.index_get(map, missing).unwrap(), Value::undefined());

    // Delete and clear.
    assert_eq!(
        rt.call_method(map, "Удалить", &[equal_key]).unwrap(),
        Value::undefined()
    );
    assert_eq!(
        rt.call_method(map, "Удалить", &[equal_key]).unwrap(),
        Value::undefined()
    );
    assert_eq!(
        rt.call_method(map, "Количество", &[]).unwrap(),
        Value::int(2)
    );
    assert_eq!(
        rt.call_method(map, "Получить", &[key]).unwrap(),
        Value::undefined()
    );
    rt.call_method(map, "Очистить", &[]).unwrap();
    assert_eq!(
        rt.call_method(map, "Количество", &[]).unwrap(),
        Value::int(0)
    );

    let bound = rt.member_get(map, "вставить").unwrap();
    expect_bound_method(&rt, bound, map, "вставить");
    assert!(matches!(
        rt.member_get(map, "Нет"),
        Err(RuntimeError::UnknownMember(_))
    ));
    let x = rt.alloc_string("x");
    assert!(matches!(
        rt.call_method(map, "Вставить", &[x]),
        Err(RuntimeError::InsufficientArguments(_))
    ));
    assert!(matches!(
        rt.call_method(map, "Получить", &[]),
        Err(RuntimeError::InsufficientArguments(_))
    ));
    assert!(matches!(
        rt.call_method(map, "НетТакогоМетода", &[]),
        Err(RuntimeError::UnknownMethod(_))
    ));
}

struct TestHost {
    seen: Rc<RefCell<Vec<String>>>,
    member: Value,
}

impl HostObject for TestHost {
    fn type_name(&self) -> &str {
        "ТестовыйОбъект"
    }

    fn get_member(&mut self, _heap: &mut Heap, name: &str) -> Option<Value> {
        if name.to_lowercase() == "свойство" {
            Some(self.member)
        } else {
            None
        }
    }

    fn set_member(
        &mut self,
        _heap: &mut Heap,
        name: &str,
        value: Value,
    ) -> Result<(), RuntimeError> {
        if name.to_lowercase() == "свойство" {
            self.member = value;
            Ok(())
        } else {
            Err(RuntimeError::Host(format!("Нет свойства {name}")))
        }
    }

    fn call_method(
        &mut self,
        heap: &mut Heap,
        name: &str,
        args: &[Value],
    ) -> Result<Value, RuntimeError> {
        let rendered = args
            .iter()
            .map(|arg| value_to_string(heap, *arg).unwrap_or_else(|_| "?".to_string()))
            .collect::<Vec<_>>()
            .join(",");
        self.seen.borrow_mut().push(format!("{name}({rendered})"));
        match name.to_lowercase().as_str() {
            "эхо" => Ok(args.first().copied().unwrap_or(Value::undefined())),
            "сумма" => {
                let mut sum = 0i64;
                for arg in args {
                    match arg.as_int() {
                        Some(value) => sum += value,
                        None => {
                            return Err(RuntimeError::TypeMismatch {
                                expected: "Число",
                                actual: type_name(heap, *arg),
                            })
                        }
                    }
                }
                Ok(Value::int(sum))
            }
            "счётчик" => Ok(Value::int(self.seen.borrow().len() as i64)),
            _ => Err(RuntimeError::Host(format!("Неизвестный метод {name}"))),
        }
    }
}

struct OtherHost;

impl HostObject for OtherHost {
    fn type_name(&self) -> &str {
        "ДругойОбъект"
    }

    fn get_member(&mut self, _heap: &mut Heap, _name: &str) -> Option<Value> {
        None
    }

    fn set_member(
        &mut self,
        _heap: &mut Heap,
        _name: &str,
        _value: Value,
    ) -> Result<(), RuntimeError> {
        Ok(())
    }

    fn call_method(
        &mut self,
        _heap: &mut Heap,
        _name: &str,
        _args: &[Value],
    ) -> Result<Value, RuntimeError> {
        Ok(Value::undefined())
    }
}

#[test]
fn host_object_member_and_method_dispatch() {
    let mut rt = Runtime::new();
    let seen = Rc::new(RefCell::new(Vec::new()));
    let host = rt.add_host(Box::new(TestHost {
        seen: Rc::clone(&seen),
        member: Value::int(77),
    }));
    assert_eq!(host.tag(), ValueTag::Obj);
    assert_eq!(rt.host_type_name(0), Some("ТестовыйОбъект"));
    assert_eq!(rt.host_type_name(1), None);

    let host_id = host.as_obj().unwrap();
    match rt.heap.get(host_id).unwrap() {
        HeapObject::Host {
            id,
            type_name: stored_name,
        } => {
            assert_eq!(*id, 0);
            assert_eq!(stored_name.as_str(), "ТестовыйОбъект");
        }
        other => panic!("expected Host, got {other:?}"),
    }
    assert_eq!(type_name(&rt.heap, host), "ТестовыйОбъект");
    assert_eq!(value_to_string(&rt.heap, host).unwrap(), "ТестовыйОбъект");

    // Host property via get_member.
    assert_eq!(rt.member_get(host, "Свойство").unwrap(), Value::int(77));
    assert_eq!(rt.member_get(host, "свойство").unwrap(), Value::int(77));
    rt.member_set(host, "Свойство", Value::int(88)).unwrap();
    assert_eq!(rt.member_get(host, "Свойство").unwrap(), Value::int(88));
    assert!(matches!(
        rt.member_set(host, "Нет", Value::int(1)),
        Err(RuntimeError::Host(_))
    ));

    // Unknown host members become bound methods (marshalled by the VM).
    let bound = rt.member_get(host, "Метод").unwrap();
    expect_bound_method(&rt, bound, host, "Метод");

    // Direct method dispatch on the host object.
    let arg = rt.alloc_string("привет");
    assert_eq!(
        rt.call_method(host, "Эхо", &[arg, Value::int(5)]).unwrap(),
        arg
    );
    assert_eq!(
        rt.call_method(host, "Сумма", &[Value::int(2), Value::int(3)])
            .unwrap(),
        Value::int(5)
    );
    assert_eq!(rt.call_method(host, "Счётчик", &[]).unwrap(), Value::int(3));
    assert!(matches!(
        rt.call_method(host, "НетМетода", &[]),
        Err(RuntimeError::Host(_))
    ));
    let bad_arg = rt.alloc_string("x");
    assert!(matches!(
        rt.call_method(host, "Сумма", &[bad_arg]),
        Err(RuntimeError::TypeMismatch { .. })
    ));
    let observed = seen.borrow().clone();
    assert_eq!(
        observed,
        vec![
            "Эхо(привет,5)".to_string(),
            "Сумма(2,3)".to_string(),
            "Счётчик()".to_string(),
            "НетМетода()".to_string(),
            "Сумма(x)".to_string(),
        ]
    );

    // Second host gets a distinct HostId and stores its own type name.
    let other = rt.add_host(Box::new(OtherHost));
    assert_eq!(rt.host_type_name(1), Some("ДругойОбъект"));
    assert_eq!(type_name(&rt.heap, other), "ДругойОбъект");
    assert_eq!(rt.member_get(other, "Любой").unwrap().tag(), ValueTag::Obj);
}

#[test]
fn refs_cell_member_and_index() {
    let mut rt = Runtime::new();

    // Cell reference.
    let cell_id = rt.make_ref_cell(Value::int(5));
    let cell = Value::ref_value(cell_id);
    assert_eq!(cell.tag(), ValueTag::Ref);
    assert_eq!(rt.ref_get(cell).unwrap(), Value::int(5));
    rt.ref_set(cell, Value::int(6)).unwrap();
    assert_eq!(rt.ref_get(cell).unwrap(), Value::int(6));
    let new_text = rt.alloc_string("новое");
    rt.ref_set(cell, new_text).unwrap();
    let cell_value = rt.ref_get(cell).unwrap();
    assert!(eq(&rt, cell_value, new_text));

    // Member reference on a structure (case-insensitive).
    let structure = rt.alloc_structure();
    rt.member_set(structure, "Поле", Value::int(1)).unwrap();
    let member_id = rt.make_ref_member(structure, "поле");
    let member_ref = Value::ref_value(member_id);
    assert_eq!(rt.ref_get(member_ref).unwrap(), Value::int(1));
    rt.ref_set(member_ref, Value::int(9)).unwrap();
    assert_eq!(rt.member_get(structure, "Поле").unwrap(), Value::int(9));
    let new_field_id = rt.make_ref_member(structure, "Новое");
    let new_field_ref = Value::ref_value(new_field_id);
    rt.ref_set(new_field_ref, Value::int(10)).unwrap();
    assert_eq!(rt.member_get(structure, "новое").unwrap(), Value::int(10));
    let missing_id = rt.make_ref_member(structure, "Нет");
    assert!(matches!(
        rt.ref_get(Value::ref_value(missing_id)),
        Err(RuntimeError::UnknownMember(_))
    ));

    // Index reference on an array.
    let array = rt.alloc_array(vec![Value::int(1), Value::int(2)]);
    let index_id = rt.make_ref_index(array, Value::int(1));
    let index_ref = Value::ref_value(index_id);
    assert_eq!(rt.ref_get(index_ref).unwrap(), Value::int(2));
    rt.ref_set(index_ref, Value::int(20)).unwrap();
    assert_eq!(rt.index_get(array, Value::int(1)).unwrap(), Value::int(20));
    let out_of_range_id = rt.make_ref_index(array, Value::int(5));
    let out_of_range = Value::ref_value(out_of_range_id);
    assert!(matches!(
        rt.ref_get(out_of_range),
        Err(RuntimeError::IndexOutOfBounds(_))
    ));
    assert!(matches!(
        rt.ref_set(out_of_range, Value::int(1)),
        Err(RuntimeError::IndexOutOfBounds(_))
    ));

    // Index reference on a structure and a map.
    let field_key = rt.alloc_string("Поле");
    let struct_index_id = rt.make_ref_index(structure, field_key);
    let struct_index = Value::ref_value(struct_index_id);
    assert_eq!(rt.ref_get(struct_index).unwrap(), Value::int(9));
    rt.ref_set(struct_index, Value::int(12)).unwrap();
    assert_eq!(rt.member_get(structure, "Поле").unwrap(), Value::int(12));
    let map = rt.alloc_map();
    let map_key = rt.alloc_string("К");
    rt.call_method(map, "Вставить", &[map_key, Value::int(1)])
        .unwrap();
    let map_index_id = rt.make_ref_index(map, map_key);
    let map_index = Value::ref_value(map_index_id);
    assert_eq!(rt.ref_get(map_index).unwrap(), Value::int(1));
    rt.ref_set(map_index, Value::int(2)).unwrap();
    assert_eq!(
        rt.call_method(map, "Получить", &[map_key]).unwrap(),
        Value::int(2)
    );

    // Invalid reference values.
    assert!(matches!(
        rt.ref_get(Value::int(1)),
        Err(RuntimeError::TypeMismatch { .. })
    ));
    assert!(matches!(
        rt.ref_get(Value::undefined()),
        Err(RuntimeError::TypeMismatch { .. })
    ));
    assert!(matches!(
        rt.ref_set(Value::int(1), Value::int(2)),
        Err(RuntimeError::TypeMismatch { .. })
    ));
    // A Ref tag pointing at a non-Ref heap object is invalid.
    let array_ref = Value::ref_value(array.as_obj().unwrap());
    assert!(rt.ref_get(array_ref).is_err());
    assert!(rt.ref_set(array_ref, Value::int(1)).is_err());
    // A stale Ref handle is rejected.
    let stale_id = rt.make_ref_cell(Value::int(1));
    rt.heap
        .collect(&[cell, member_ref, index_ref, structure, array, map]);
    assert_eq!(
        rt.ref_get(Value::ref_value(stale_id)),
        Err(RuntimeError::InvalidHandle)
    );
}

#[test]
fn new_object_and_builtins() {
    let mut rt = Runtime::new();
    let array = rt.new_object("Массив", &[]).unwrap();
    assert_eq!(type_name(&rt.heap, array), "Массив");
    assert_eq!(
        rt.call_method(array, "Количество", &[]).unwrap(),
        Value::int(0)
    );
    let array2 = rt.new_object("массив", &[Value::int(1)]).unwrap();
    assert_eq!(type_name(&rt.heap, array2), "Массив");
    assert_eq!(
        rt.call_method(array2, "Количество", &[]).unwrap(),
        Value::int(1)
    );
    assert_eq!(
        rt.index_get(array2, Value::int(0)).unwrap(),
        Value::undefined()
    );
    let array3 = rt.new_object("ARRAY", &[]).unwrap();
    assert_eq!(type_name(&rt.heap, array3), "Массив");
    let structure = rt.new_object("Структура", &[]).unwrap();
    assert_eq!(type_name(&rt.heap, structure), "Структура");
    let structure2 = rt.new_object("structure", &[]).unwrap();
    assert_eq!(type_name(&rt.heap, structure2), "Структура");
    let map = rt.new_object("Соответствие", &[]).unwrap();
    assert_eq!(type_name(&rt.heap, map), "Соответствие");
    let map2 = rt.new_object("map", &[]).unwrap();
    assert_eq!(type_name(&rt.heap, map2), "Соответствие");
    let table = rt.new_object("ТаблицаЗначений", &[]).unwrap();
    assert_eq!(type_name(&rt.heap, table), "ТаблицаЗначений");
    assert!(matches!(
        rt.new_object("НеизвестныйТип", &[]),
        Err(RuntimeError::UnknownType(_))
    ));

    let seen = Rc::new(RefCell::new(Vec::new()));
    let host = rt.add_host(Box::new(TestHost {
        seen,
        member: Value::int(1),
    }));
    let decimal = dec(&mut rt, "1.5");
    let str_value = rt.alloc_string("Строка");
    let bool_value = Value::bool(true);
    let date = Value::date(0);
    let ref_cell_id = rt.make_ref_cell(Value::int(1));
    let ref_value = Value::ref_value(ref_cell_id);

    let type_of_cases = [
        (Value::int(1), "Число"),
        (decimal, "Число"),
        (str_value, "Строка"),
        (bool_value, "Булево"),
        (Value::undefined(), "Неопределено"),
        (Value::null(), "Null"),
        (array, "Массив"),
        (structure, "Структура"),
        (map, "Соответствие"),
        (host, "ТестовыйОбъект"),
        (date, "Дата"),
    ];
    for (value, expected) in type_of_cases {
        let result = rt.call_builtin("ТипЗнч", &[value]).unwrap();
        assert_eq!(type_name(&rt.heap, result), "Тип");
        assert_eq!(type_label(&rt, result), expected);
        assert_eq!(text(&rt, result), expected);
        let expected_type = rt.new_type(expected);
        assert!(eq(&rt, result, expected_type));
        // Builtin names are case-insensitive.
        let lower = rt.call_builtin("типзнч", &[value]).unwrap();
        assert_eq!(type_name(&rt.heap, lower), "Тип");
        assert_eq!(type_label(&rt, lower), expected);
        assert_eq!(text(&rt, lower), expected);
    }
    // Builtins dereference reference arguments; type_of inspects the raw Ref value.
    let deref_ref_type = rt.call_builtin("ТипЗнч", &[ref_value]).unwrap();
    assert_eq!(type_label(&rt, deref_ref_type), "Число");
    let raw_ref_type = rt.type_of(ref_value);
    assert_eq!(type_label(&rt, raw_ref_type), "Ссылка");

    let int_result = rt.call_builtin("Строка", &[Value::int(42)]).unwrap();
    assert_eq!(text(&rt, int_result), "42");
    let bool_result = rt.call_builtin("строка", &[bool_value]).unwrap();
    assert_eq!(text(&rt, bool_result), "Да");
    let null_result = rt.call_builtin("Строка", &[Value::null()]).unwrap();
    assert_eq!(text(&rt, null_result), "Null");
    let undefined_result = rt.call_builtin("Строка", &[Value::undefined()]).unwrap();
    assert_eq!(text(&rt, undefined_result), "");
    let host_result = rt.call_builtin("Строка", &[host]).unwrap();
    assert_eq!(text(&rt, host_result), "ТестовыйОбъект");

    let number_text = rt.alloc_string("12.5");
    let number = rt.call_builtin("Число", &[number_text]).unwrap();
    assert_eq!(number.tag(), ValueTag::Decimal);
    assert_eq!(text(&rt, number), "12.5");
    let int_text = rt.alloc_string("42");
    let int_from_string = rt.call_builtin("Число", &[int_text]).unwrap();
    assert_eq!(int_from_string, Value::int(42));
    assert_eq!(
        rt.call_builtin("Число", &[Value::int(5)]).unwrap(),
        Value::int(5)
    );
    let decimal_number = rt.call_builtin("Число", &[decimal]).unwrap();
    assert_eq!(decimal_number.tag(), ValueTag::Decimal);
    assert_eq!(
        rt.call_builtin("Число", &[Value::bool(true)]).unwrap(),
        Value::int(1)
    );
    let bad_number_text = rt.alloc_string("abc");
    assert!(matches!(
        rt.call_builtin("Число", &[bad_number_text]),
        Err(RuntimeError::InvalidOperand(_))
    ));

    let greeting = rt.alloc_string("Привет");
    let length = rt.call_builtin("СтрДлина", &[greeting]).unwrap();
    assert_eq!(length, Value::int(6));
    let emoji = rt.alloc_string("😀");
    let emoji_length = rt.call_builtin("СтрДлина", &[emoji]).unwrap();
    assert_eq!(emoji_length, Value::int(2));
    assert!(matches!(
        rt.call_builtin("СтрДлина", &[Value::int(1)]),
        Err(RuntimeError::TypeMismatch { .. })
    ));

    for name in ["ТипЗнч", "Строка", "Число", "СтрДлина"] {
        assert!(matches!(
            rt.call_builtin(name, &[]),
            Err(RuntimeError::InsufficientArguments(_))
        ));
        assert!(matches!(
            rt.call_builtin(name, &[Value::int(1), Value::int(2)]),
            Err(RuntimeError::TypeMismatch { .. })
        ));
    }
    assert!(matches!(
        rt.call_builtin("НетФункции", &[Value::int(1)]),
        Err(RuntimeError::UnknownMethod(_))
    ));
    assert!(matches!(
        rt.global_property("НетСвойства"),
        Err(RuntimeError::UnknownMember(_))
    ));
}

#[test]
fn iterators_snapshot_done_and_close() {
    let mut rt = Runtime::new();
    let two_text = rt.alloc_string("два");
    let array = rt.alloc_array(vec![Value::int(1), two_text, Value::int(3)]);
    let iterator = rt.alloc_iterator(array).unwrap();
    assert_eq!(iterator.tag(), ValueTag::Obj);

    let (value, done) = rt.iterator_next(iterator).unwrap();
    assert_eq!(value, Value::int(1));
    assert!(!done);
    let (value, done) = rt.iterator_next(iterator).unwrap();
    assert!(eq(&rt, value, two_text));
    assert!(!done);
    let (value, done) = rt.iterator_next(iterator).unwrap();
    assert_eq!(value, Value::int(3));
    assert!(!done);
    let (value, done) = rt.iterator_next(iterator).unwrap();
    assert_eq!(value, Value::undefined());
    assert!(done);
    let (value, done) = rt.iterator_next(iterator).unwrap();
    assert_eq!(value, Value::undefined());
    assert!(done);

    // Iterator snapshots the array at creation.
    let mutable = rt.alloc_array(vec![Value::int(1)]);
    let snapshot = rt.alloc_iterator(mutable).unwrap();
    rt.call_method(mutable, "Добавить", &[Value::int(2)])
        .unwrap();
    assert_eq!(rt.iterator_next(snapshot).unwrap(), (Value::int(1), false));
    assert_eq!(
        rt.iterator_next(snapshot).unwrap(),
        (Value::undefined(), true)
    );

    // Closing is idempotent and makes the iterator exhausted.
    let closable_array = rt.alloc_array(vec![Value::int(1), Value::int(2)]);
    let closable = rt.alloc_iterator(closable_array).unwrap();
    assert_eq!(rt.iterator_next(closable).unwrap(), (Value::int(1), false));
    rt.iterator_close(closable).unwrap();
    rt.iterator_close(closable).unwrap();
    assert_eq!(
        rt.iterator_next(closable).unwrap(),
        (Value::undefined(), true)
    );

    // Non-iterators are rejected.
    assert!(matches!(
        rt.iterator_close(array),
        Err(RuntimeError::TypeMismatch { .. })
    ));
    assert!(matches!(
        rt.iterator_close(Value::int(1)),
        Err(RuntimeError::TypeMismatch { .. })
    ));
    assert!(matches!(
        rt.iterator_next(array),
        Err(RuntimeError::TypeMismatch { .. })
    ));
    assert!(matches!(
        rt.iterator_next(Value::undefined()),
        Err(RuntimeError::TypeMismatch { .. })
    ));
    // Structures and maps iterate as KeyValue pairs (v1.1 compatibility).
    let structure = rt.alloc_structure();
    assert!(rt.alloc_iterator(structure).is_ok());
    let map = rt.alloc_map();
    assert!(rt.alloc_iterator(map).is_ok());
}

#[test]
fn gc_keeps_runtime_allocations_reachable_from_roots() {
    let mut rt = Runtime::new();
    let alive_text = rt.alloc_string("живой");
    let equal_text = rt.alloc_string("живой");
    let structure = rt.alloc_structure();
    rt.member_set(structure, "поле", alive_text).unwrap();
    let map = rt.alloc_map();
    let map_key = rt.alloc_string("ключ");
    rt.call_method(map, "Вставить", &[map_key, alive_text])
        .unwrap();
    let cell_id = rt.make_ref_cell(alive_text);
    let cell = Value::ref_value(cell_id);
    let array = rt.alloc_array(vec![
        alive_text,
        equal_text,
        structure,
        map,
        cell,
        Value::int(7),
    ]);
    let dead = rt.alloc_string("мусор");
    let iterator = rt.alloc_iterator(array).unwrap();

    // Allocation helpers and operations never collect on their own.
    assert_eq!(rt.heap.collections(), 0);

    let freed = rt.heap.collect(&[array, iterator, cell, alive_text]);
    assert_eq!(freed, 1);
    assert_eq!(
        rt.heap.get(dead.heap_obj().unwrap()),
        Err(RuntimeError::InvalidHandle)
    );
    assert_eq!(rt.heap.collections(), 1);

    // Strings and nested values remain usable after GC.
    assert!(eq(&rt, alive_text, equal_text));
    assert_eq!(text(&rt, alive_text), "живой");
    let stored = rt.member_get(structure, "поле").unwrap();
    assert_eq!(stored.as_obj(), alive_text.as_obj());
    let lookup_key = rt.alloc_string("ключ");
    let looked_up = rt.call_method(map, "Получить", &[lookup_key]).unwrap();
    assert!(eq(&rt, looked_up, alive_text));
    let cell_value = rt.ref_get(cell).unwrap();
    assert!(eq(&rt, cell_value, alive_text));
    rt.ref_set(cell, equal_text).unwrap();
    let updated_cell = rt.ref_get(cell).unwrap();
    assert!(eq(&rt, updated_cell, equal_text));
    let (value, done) = rt.iterator_next(iterator).unwrap();
    assert!(!done);
    assert!(eq(&rt, value, alive_text));
}

#[test]
fn fixed_array_iterators_reference_the_immutable_snapshot() {
    let mut rt = Runtime::new();
    let source = rt.alloc_array(vec![Value::int(1), Value::int(2)]);
    let fixed = rt
        .new_object("ФиксированныйМассив", &[source])
        .expect("fixed array");
    rt.call_method(source, "Добавить", &[Value::int(3)])
        .unwrap();
    let iterator = rt.alloc_iterator(fixed).unwrap();
    // The fixed array stays alive through the iterator source reference.
    assert_eq!(rt.heap.collect(&[iterator]), 1);
    assert_eq!(rt.iterator_next(iterator).unwrap(), (Value::int(1), false));
    assert_eq!(rt.iterator_next(iterator).unwrap(), (Value::int(2), false));
    assert_eq!(
        rt.iterator_next(iterator).unwrap(),
        (Value::undefined(), true)
    );
}
