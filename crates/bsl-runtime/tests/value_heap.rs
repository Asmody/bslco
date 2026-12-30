use bsl_runtime::*;
use std::mem::{align_of, size_of};

#[test]
fn value_is_16_bytes_and_round_trips_all_tags() {
    assert_eq!(size_of::<Value>(), 16);
    assert_eq!(align_of::<Value>(), 8);

    // Tag discriminants are part of the pinned ABI shape.
    assert_eq!(ValueTag::Undefined as u8, 0);
    assert_eq!(ValueTag::Null as u8, 1);
    assert_eq!(ValueTag::Bool as u8, 2);
    assert_eq!(ValueTag::Int as u8, 3);
    assert_eq!(ValueTag::Decimal as u8, 4);
    assert_eq!(ValueTag::Str as u8, 5);
    assert_eq!(ValueTag::Date as u8, 6);
    assert_eq!(ValueTag::EmptyDate as u8, 7);
    assert_eq!(ValueTag::Obj as u8, 8);
    assert_eq!(ValueTag::Ref as u8, 9);
    assert_eq!(ValueTag::Omitted as u8, 10);

    let undefined = Value::undefined();
    assert_eq!(undefined.tag(), ValueTag::Undefined);
    assert_eq!(undefined.as_bool(), None);
    assert_eq!(undefined.as_int(), None);
    assert_eq!(undefined.as_obj(), None);
    assert_eq!(undefined.as_date(), None);
    assert_eq!(undefined.heap_obj(), None);
    assert!(!undefined.is_heap_ref());

    let null = Value::null();
    assert_eq!(null.tag(), ValueTag::Null);
    assert_eq!(null.heap_obj(), None);

    assert_eq!(Value::bool(true).tag(), ValueTag::Bool);
    assert_eq!(Value::bool(true).as_bool(), Some(true));
    assert_eq!(Value::bool(false).as_bool(), Some(false));
    assert_eq!(Value::bool(true).as_int(), None);

    assert_eq!(Value::int(-42).tag(), ValueTag::Int);
    assert_eq!(Value::int(-42).as_int(), Some(-42));
    assert_eq!(Value::int(0).as_int(), Some(0));
    assert_eq!(Value::int(7).as_obj(), None);

    assert_eq!(Value::date(1234567890).tag(), ValueTag::Date);
    assert_eq!(Value::date(1234567890).as_date(), Some(1234567890));
    assert_eq!(Value::date(-5).as_date(), Some(-5));
    let ticks_per_second = bsl_runtime::datetime::TICKS_PER_SECOND;
    assert_eq!(
        Value::date(1234567890).as_date_ticks(),
        Some(1234567890 * ticks_per_second)
    );
    let fractional = Value::date_ticks(1234567890 * ticks_per_second + 4321);
    assert_eq!(fractional.as_date(), Some(1234567890));
    assert_eq!(
        fractional.as_date_ticks(),
        Some(1234567890 * ticks_per_second + 4321)
    );
    assert_eq!(Value::empty_date().as_date_ticks(), None);

    let empty_date = Value::empty_date();
    assert_eq!(empty_date.tag(), ValueTag::EmptyDate);
    assert_eq!(empty_date.as_date(), None);
    assert_eq!(empty_date.heap_obj(), None);

    let omitted = Value::omitted();
    assert_eq!(omitted.tag(), ValueTag::Omitted);
    assert_eq!(omitted.heap_obj(), None);
    assert_ne!(omitted.tag(), ValueTag::Undefined);

    let id = ObjId {
        index: 7,
        generation: 3,
    };
    assert_eq!(ObjId::from_handle(id.to_handle()), id);
    let other = ObjId {
        index: 1,
        generation: 0,
    };
    assert_eq!(ObjId::from_handle(other.to_handle()), other);
    assert_ne!(id.to_handle(), other.to_handle());

    let decimal = Value::decimal(id);
    assert_eq!(decimal.tag(), ValueTag::Decimal);
    assert_eq!(decimal.heap_obj(), Some(id));
    assert_eq!(decimal.as_obj(), None);
    assert!(decimal.is_heap_ref());

    let string = Value::string(id);
    assert_eq!(string.tag(), ValueTag::Str);
    assert_eq!(string.heap_obj(), Some(id));
    assert_eq!(string.as_obj(), None);
    assert!(string.is_heap_ref());

    let obj = Value::obj(id);
    assert_eq!(obj.tag(), ValueTag::Obj);
    assert_eq!(obj.heap_obj(), Some(id));
    assert_eq!(obj.as_obj(), Some(id));
    assert!(obj.is_heap_ref());

    let reference = Value::ref_value(id);
    assert_eq!(reference.tag(), ValueTag::Ref);
    assert_eq!(reference.heap_obj(), Some(id));
    assert_eq!(reference.as_obj(), None);
    assert!(reference.is_heap_ref());

    // Value is Copy and equality compares tag and payload.
    let copy = obj;
    assert_eq!(copy, obj);
    assert_ne!(Value::int(1), Value::int(2));
    assert_ne!(Value::int(1), Value::decimal(id));
}

#[test]
fn gc_keeps_roots_and_invalidates_unreachable_handles() {
    let mut heap = Heap::new();
    let live = heap.alloc(HeapObject::String(encode_utf16("жив")));
    let dead = heap.alloc(HeapObject::Array(vec![Value::int(1)]));
    let root = Value::string(live);
    let array = heap.alloc(HeapObject::Array(vec![
        Value::obj(live),
        Value::undefined(),
    ]));
    let freed = heap.collect(&[root, Value::obj(array)]);
    assert_eq!(freed, 1);
    assert!(heap.get(live).is_ok());
    assert_eq!(heap.get(dead), Err(RuntimeError::InvalidHandle));
    assert!(matches!(heap.get(array), Ok(HeapObject::Array(_))));
    let freed2 = heap.collect(&[]);
    assert_eq!(freed2, 2);
    assert_eq!(heap.get(array), Err(RuntimeError::InvalidHandle));
}

#[test]
fn fresh_slots_start_at_generation_zero() {
    let mut heap = Heap::new();
    let first = heap.alloc(HeapObject::Decimal(Decimal::from_i64(1)));
    assert_eq!(
        first,
        ObjId {
            index: 0,
            generation: 0
        }
    );
    let second = heap.alloc(HeapObject::Decimal(Decimal::from_i64(2)));
    assert_eq!(
        second,
        ObjId {
            index: 1,
            generation: 0
        }
    );
    assert_eq!(heap.live_count(), 2);
}

#[test]
fn deep_tracing_retains_all_children_and_frees_only_unreachable() {
    let mut heap = Heap::new();

    let text = heap.alloc(HeapObject::String(encode_utf16("строка")));
    let struct_value = heap.alloc(HeapObject::Structure(vec![(
        "поле".to_string(),
        Value::string(text),
    )]));
    let index_key = heap.alloc(HeapObject::Decimal(Decimal::from_i64(1)));
    let cell_ref = heap.alloc(HeapObject::Ref(RefTarget::Cell(Value::string(text))));
    let member_ref = heap.alloc(HeapObject::Ref(RefTarget::Member {
        object: Value::obj(struct_value),
        name: "поле".to_string(),
    }));
    let index_ref = heap.alloc(HeapObject::Ref(RefTarget::Index {
        object: Value::obj(struct_value),
        index: Value::decimal(index_key),
    }));
    let iterator = heap.alloc(HeapObject::Iterator(IteratorState {
        items: vec![
            Value::decimal(index_key),
            Value::ref_value(cell_ref),
            Value::ref_value(member_ref),
            Value::ref_value(index_ref),
        ],
        index: 0,
        source: None,
        length: 0,
    }));
    let receiver = heap.alloc(HeapObject::Array(vec![Value::string(text)]));
    let bound = heap.alloc(HeapObject::BoundMethod {
        receiver: Value::obj(receiver),
        name: "Метод".to_string(),
    });

    let map = heap.alloc(HeapObject::Map(Box::new(
        bsl_runtime::collections::map_state_from_entries(
            &heap,
            vec![
                (Value::string(text), Value::obj(iterator)),
                (Value::int(7), Value::obj(bound)),
            ],
        )
        .expect("map state"),
    )));
    let root_array = heap.alloc(HeapObject::Array(vec![
        Value::obj(struct_value),
        Value::obj(map),
        Value::int(1),
    ]));
    let host = heap.alloc(HeapObject::Host {
        id: 3,
        type_name: "ТестовыйОбъект".to_string(),
    });
    let callable = heap.alloc(HeapObject::Callable(CallableValue::Builtin {
        id: 9,
        name: "Строка".to_string(),
    }));
    let module_ref = heap.alloc(HeapObject::ModuleRef(2));
    let type_value = heap.alloc(HeapObject::Type {
        name: "Строка".to_string(),
    });
    let script_value = heap.alloc(HeapObject::Script {
        source: "Перем А;".to_string(),
    });
    let uuid_value = heap.alloc(HeapObject::Uuid { bytes: [7u8; 16] });

    let dead_string = heap.alloc(HeapObject::String(encode_utf16("мусор")));
    let dead_array = heap.alloc(HeapObject::Array(vec![Value::string(dead_string)]));

    let roots = vec![
        Value::obj(root_array),
        Value::obj(host),
        Value::obj(callable),
        Value::obj(module_ref),
        Value::obj(type_value),
        Value::obj(script_value),
        Value::obj(uuid_value),
    ];
    let freed = heap.collect(&roots);
    assert_eq!(freed, 2);

    // Everything reachable through Array -> Structure/Map -> Ref/Iterator/BoundMethod survives.
    for id in [
        text,
        struct_value,
        index_key,
        cell_ref,
        member_ref,
        index_ref,
        iterator,
        receiver,
        bound,
        map,
        root_array,
        host,
        callable,
        module_ref,
        type_value,
        script_value,
        uuid_value,
    ] {
        assert!(heap.get(id).is_ok(), "object {id:?} should be live");
    }
    assert_eq!(heap.get(dead_string), Err(RuntimeError::InvalidHandle));
    assert_eq!(heap.get(dead_array), Err(RuntimeError::InvalidHandle));
    assert_eq!(heap.live_count(), 17);
}

#[test]
fn generation_increments_and_free_list_reuse_rejects_stale_handles() {
    let mut heap = Heap::new();
    let stale = heap.alloc(HeapObject::String(encode_utf16("старый")));
    assert_eq!(stale.generation, 0);
    assert_eq!(heap.collect(&[]), 1);
    assert_eq!(heap.get(stale), Err(RuntimeError::InvalidHandle));
    assert_eq!(heap.live_count(), 0);

    let fresh = heap.alloc(HeapObject::Array(vec![Value::int(1)]));
    assert_eq!(fresh.index, stale.index);
    assert_ne!(fresh, stale);
    assert!(fresh.generation > stale.generation);
    assert_eq!(heap.get(stale), Err(RuntimeError::InvalidHandle));
    assert!(matches!(heap.get(fresh), Ok(HeapObject::Array(_))));
    assert_eq!(heap.live_count(), 1);

    // Mutating via get_mut still requires a live handle.
    if let Ok(HeapObject::Array(items)) = heap.get_mut(fresh) {
        items.push(Value::int(2));
    } else {
        panic!("expected live array");
    }
    assert_eq!(heap.get_mut(stale), Err(RuntimeError::InvalidHandle));
}

#[test]
fn gc_stress_flag_collect_and_counters() {
    let mut heap = Heap::new();
    assert!(!heap.gc_stress());
    assert_eq!(heap.collections(), 0);

    heap.set_gc_stress(true);
    assert!(heap.gc_stress());

    let obj = heap.alloc(HeapObject::String(encode_utf16("живой")));
    let root = Value::string(obj);
    assert_eq!(heap.collect(&[root]), 0);
    assert_eq!(heap.collections(), 1);
    assert!(heap.get(obj).is_ok());
    assert_eq!(heap.live_count(), 1);

    assert_eq!(heap.collect(&[root]), 0);
    assert_eq!(heap.collections(), 2);
    assert_eq!(heap.collect(&[]), 1);
    assert_eq!(heap.collections(), 3);
    assert_eq!(heap.get(obj), Err(RuntimeError::InvalidHandle));

    heap.set_gc_stress(false);
    assert!(!heap.gc_stress());
}

#[test]
fn stale_or_foreign_roots_are_ignored_by_collect() {
    let mut heap = Heap::new();
    let old = heap.alloc(HeapObject::Array(vec![]));
    heap.collect(&[]);
    let fresh = heap.alloc(HeapObject::String(encode_utf16("новый")));
    // Rooting a stale handle for the same slot must not retain the fresh object.
    let freed = heap.collect(&[Value::obj(old)]);
    assert_eq!(freed, 1);
    assert_eq!(heap.get(fresh), Err(RuntimeError::InvalidHandle));
}

#[test]
fn decimal_parse_and_format_round_trip() {
    let d = Decimal::parse("123.45").unwrap();
    assert_eq!(d.mantissa(), 12345);
    assert_eq!(d.scale(), 2);
    assert_eq!(d.to_string(), "123.45");

    assert_eq!(Decimal::parse("-0.50").unwrap().to_string(), "-0.5");
    assert_eq!(Decimal::parse("-0.50").unwrap().mantissa(), -5);
    assert_eq!(Decimal::parse("-0.50").unwrap().scale(), 1);
    assert_eq!(Decimal::parse("+2.5").unwrap().to_string(), "2.5");
    assert_eq!(Decimal::parse("000123.4500").unwrap().to_string(), "123.45");
    assert_eq!(Decimal::parse("0").unwrap().to_string(), "0");
    assert_eq!(Decimal::parse("-0").unwrap().to_string(), "0");
    assert_eq!(Decimal::parse("1.0").unwrap(), Decimal::from_i64(1));
    assert_eq!(
        Decimal::parse("0.10").unwrap(),
        Decimal::parse("0.1").unwrap()
    );
    assert_eq!(
        Decimal::from_parts(110, 2).unwrap(),
        Decimal::parse("1.1").unwrap()
    );
    assert_eq!(Decimal::from_parts(12345, 2).unwrap(), d);

    assert_eq!(Decimal::from_i64(-5).to_string(), "-5");
    assert!(!Decimal::from_i64(-5).is_zero());
    assert!(Decimal::parse("0.000").unwrap().is_zero());
    assert_eq!(Decimal::parse("0.001").unwrap().to_string(), "0.001");
    assert_eq!(Decimal::parse("1000000").unwrap().to_string(), "1000000");

    for bad in ["", "abc", "1.2.3", "1.", ".5", " 1", "1 ", "--1", "1..2"] {
        assert!(Decimal::parse(bad).is_err(), "{bad:?} must be rejected");
    }
    // Scale > 24? No: scale limit is 28.
    assert!(Decimal::parse("0.1234567890123456789012345678").is_ok());
    assert!(Decimal::parse("0.12345678901234567890123456789").is_err());
    assert!(Decimal::from_parts(1, 29).is_err());
    assert!(Decimal::parse("999999999999999999999999999999999999999999").is_err());
}

#[test]
fn decimal_parse_accepts_exponents_safely() {
    assert_eq!(Decimal::parse("1e3").unwrap(), Decimal::from_i64(1000));
    assert_eq!(Decimal::parse("1e3").unwrap().to_string(), "1000");
    assert_eq!(Decimal::parse("1.5e-2").unwrap().to_string(), "0.015");
    assert_eq!(Decimal::parse("1.5e-2").unwrap().mantissa(), 15);
    assert_eq!(Decimal::parse("1.5e-2").unwrap().scale(), 3);
    assert_eq!(Decimal::parse("1.5E+2").unwrap().to_string(), "150");
    assert_eq!(Decimal::parse("-2.5e1").unwrap().to_string(), "-25");
    assert_eq!(Decimal::parse("0e10").unwrap().to_string(), "0");
    assert_eq!(Decimal::parse("1.0e-0").unwrap().to_string(), "1");
    assert_eq!(
        Decimal::parse("10e-27").unwrap(),
        Decimal::parse("1e-26").unwrap()
    );
    assert_eq!(Decimal::parse("1e-28").unwrap().scale(), 28);
    assert_eq!(Decimal::parse("1e38").unwrap().mantissa(), 10i128.pow(38));

    for bad in [
        "1e",
        "1E",
        "1e+",
        "1e-",
        "e5",
        "1e2.5",
        "1e 2",
        "1.2e",
        "1e2x",
        "1.e3",
        "1ee3",
        "1e-29",
        "1e100000",
        "1e-100000",
        "1e999999999999999999999999",
        "1e-999999999999999999999999",
        "9e38",
    ] {
        assert!(Decimal::parse(bad).is_err(), "{bad:?} must be rejected");
    }
}

#[test]
fn decimal_arithmetic_and_comparison() {
    let dec = |s: &str| Decimal::parse(s).unwrap();

    assert_eq!((dec("1.5").add(&dec("2.25")).unwrap()).to_string(), "3.75");
    assert_eq!((dec("0.1").add(&dec("0.2")).unwrap()), dec("0.3"));
    assert_eq!((dec("-1.5").add(&dec("1.5")).unwrap()).to_string(), "0");
    assert_eq!((dec("5").sub(&dec("7.5")).unwrap()).to_string(), "-2.5");
    assert_eq!((dec("0.3").sub(&dec("0.1")).unwrap()), dec("0.2"));
    assert_eq!((dec("1.5").mul(&dec("2")).unwrap()).to_string(), "3");
    assert_eq!((dec("-2.5").mul(&dec("4")).unwrap()).to_string(), "-10");
    assert_eq!((dec("0.1").mul(&dec("0.2")).unwrap()), dec("0.02"));
    assert_eq!((dec("12.34").mul(&dec("0")).unwrap()).to_string(), "0");

    assert_eq!((dec("7").div(&dec("2")).unwrap()).to_string(), "3.5");
    assert_eq!((dec("10").div(&dec("4")).unwrap()).to_string(), "2.5");
    assert_eq!((dec("-7").div(&dec("2")).unwrap()).to_string(), "-3.5");
    assert_eq!(dec("0").div(&dec("5")).unwrap().to_string(), "0");
    assert_eq!(
        dec("1").div(&dec("3")).unwrap().to_string(),
        "0.333333333333"
    );
    assert_eq!(
        dec("2").div(&dec("3")).unwrap().to_string(),
        "0.666666666666"
    );
    assert_eq!(
        dec("-2").div(&dec("3")).unwrap().to_string(),
        "-0.666666666666"
    );
    assert_eq!(dec("6").div(&dec("2")).unwrap().to_string(), "3");
    assert_eq!(
        dec("1").div(&dec("0")).unwrap_err(),
        RuntimeError::DivisionByZero
    );
    assert_eq!(
        dec("-1").div(&dec("0")).unwrap_err(),
        RuntimeError::DivisionByZero
    );

    assert_eq!(dec("1.0").compare(&dec("1")), std::cmp::Ordering::Equal);
    assert_eq!(dec("-1").compare(&dec("1")), std::cmp::Ordering::Less);
    assert_eq!(
        dec("1.25").compare(&dec("1.250")),
        std::cmp::Ordering::Equal
    );
    assert_eq!(
        dec("2.5").compare(&dec("2.49")),
        std::cmp::Ordering::Greater
    );
    assert_eq!(
        dec("0.1").add(&dec("0.2")).unwrap().compare(&dec("0.3")),
        std::cmp::Ordering::Equal
    );

    assert_eq!(dec("5").neg().unwrap().to_string(), "-5");
    assert_eq!(dec("-5").neg().unwrap().to_string(), "5");
    assert_eq!(dec("0").neg().unwrap().to_string(), "0");
    assert_eq!(dec("1.25").neg().unwrap().to_string(), "-1.25");

    assert_eq!(dec("42.0").to_i64_exact(), Some(42));
    assert_eq!(dec("42.5").to_i64_exact(), None);
    assert_eq!(dec("-9223372036854775808").to_i64_exact(), Some(i64::MIN));
    assert_eq!(dec("9223372036854775807").to_i64_exact(), Some(i64::MAX));
    assert_eq!(dec("9223372036854775808").to_i64_exact(), None);
    assert_eq!(Decimal::from_i64(0).to_i64_exact(), Some(0));

    // Overflow cases map to InvalidOperand, never panic.
    let max = Decimal::from_parts(i128::MAX, 0).unwrap();
    assert!(matches!(
        max.add(&Decimal::from_i64(1)),
        Err(RuntimeError::InvalidOperand(_))
    ));
    assert!(matches!(
        max.mul(&Decimal::from_i64(2)),
        Err(RuntimeError::InvalidOperand(_))
    ));
    let min = Decimal::from_parts(i128::MIN, 0).unwrap();
    assert!(matches!(min.neg(), Err(RuntimeError::InvalidOperand(_))));
    let min_scaled = Decimal::from_parts(i128::MIN, 12).unwrap();
    assert!(matches!(
        min_scaled.div(&Decimal::from_i64(-1)),
        Err(RuntimeError::InvalidOperand(_))
    ));
}

#[test]
fn string_literal_decoding() {
    assert_eq!(decode_string_literal("\"0.1\"").unwrap(), "0.1");
    assert_eq!(decode_string_literal("\"a\"\"b\"").unwrap(), "a\"b");
    assert_eq!(decode_string_literal("\"\"").unwrap(), "");
    assert_eq!(decode_string_literal("\"\"\"\"").unwrap(), "\"");
    assert_eq!(
        decode_string_literal("\"Первая\"\n\"Вторая\"").unwrap(),
        "Первая\nВторая"
    );
    assert_eq!(
        decode_string_literal("\"Первая\" // комментарий\n\"Вторая\"").unwrap(),
        "Первая\nВторая"
    );
    assert_eq!(
        decode_string_literal("\"Первая\n\t|Вторая\"").unwrap(),
        "Первая\nВторая"
    );
    assert_eq!(
        decode_string_literal("\"Первая\n\t// комментарий\n\n\t|Вторая\"").unwrap(),
        "Первая\nВторая"
    );
    assert_eq!(decode_string_literal("\"a\r\n  |b\"").unwrap(), "a\nb");
    assert_eq!(
        decode_string_literal("\"строка с \"\"кавычками\"\" и | знаком\"").unwrap(),
        "строка с \"кавычками\" и | знаком"
    );

    for bad in ["", "abc", "\"abc", "\"abc\" \"def", "\"a\" x", "\"a\nb\""] {
        assert!(
            decode_string_literal(bad).is_err(),
            "{bad:?} must be rejected"
        );
    }
    assert!(matches!(
        decode_string_literal("\"abc"),
        Err(RuntimeError::InvalidOperand(_))
    ));
}

#[test]
fn utf16_round_trip() {
    assert_eq!(encode_utf16("Привет").len(), 6);
    assert_eq!(decode_utf16(&encode_utf16("Привет")), "Привет");
    let text = "Привет, мир! 😀";
    assert_eq!(decode_utf16(&encode_utf16(text)), text);
    assert_eq!(decode_utf16(&[]), "");
}

#[test]
fn gc_collects_during_growth_not_only_after_it() {
    // Regression for the audit finding: the old threshold compared
    // allocations against the CURRENT live count, which grows in lockstep
    // with allocations, so GC never ran while the heap grew and
    // `р = р + "а"` at 60k+ iterations died by OOM.
    let mut heap = Heap::new();
    let mut root: Option<Value> = None;
    for _ in 0..60_000 {
        let id = heap.alloc(HeapObject::String(encode_utf16("аааааааааааааааа")));
        root = Some(Value::string(id));
        if heap.should_collect() {
            heap.collect(&[root.unwrap()]);
        }
    }
    heap.collect(&[root.unwrap()]);
    assert!(
        heap.collections() > 1,
        "GC must run during growth, collections={}",
        heap.collections()
    );
    assert!(
        heap.live_count() < 100,
        "live heap must stay small, live={}",
        heap.live_count()
    );
}

#[test]
fn gc_byte_threshold_collects_few_but_large_objects() {
    // Few live objects with huge payloads: the object-count threshold alone
    // would let hundreds of megabytes accumulate.
    let mut heap = Heap::new();
    let mut roots: Vec<Value> = Vec::new();
    let mut collections = 0;
    for _ in 0..200 {
        let id = heap.alloc(HeapObject::String(vec![0x61; 1 << 16]));
        roots.push(Value::string(id));
        if heap.should_collect() {
            heap.collect(&roots);
            collections = heap.collections();
        }
    }
    heap.collect(&roots);
    assert!(
        collections > 1,
        "byte threshold must trigger collections, collections={collections}"
    );
    assert!(
        heap.live_count() >= 200,
        "rooted objects must survive, live={}",
        heap.live_count()
    );
}
