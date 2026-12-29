use std::cell::RefCell;
use std::rc::Rc;

use bsl_runtime::datetime::{
    date_add_seconds_rounded, date_diff_seconds, format_iso_naive, local_from_utc_ticks,
    now_local_seconds_ticks, now_utc_seconds_ticks, parse_iso_date, ticks_to_parts,
    utc_from_local_ticks, IsoDateZone, ParsedIsoDate, TICKS_PER_SECOND,
};
use bsl_runtime::test_host::{UnitTestHost, UnitTestState};
use bsl_runtime::{
    type_name, value_to_string, values_equal, BinOp, Decimal, HostObject, Runtime, RuntimeError,
    Value, ValueTag,
};

fn s(rt: &mut Runtime, text: &str) -> Value {
    rt.alloc_string(text)
}

fn text(rt: &Runtime, value: Value) -> String {
    value_to_string(&rt.heap, value).expect("value_to_string")
}

fn dec(rt: &mut Runtime, text: &str) -> Value {
    rt.alloc_decimal(Decimal::parse(text).expect("decimal"))
}

fn date(rt: &mut Runtime, parts: [i64; 6]) -> Value {
    let args: Vec<Value> = parts.iter().map(|&part| Value::int(part)).collect();
    rt.call_builtin("Дата", &args).expect("Дата")
}

fn base_date(rt: &mut Runtime) -> Value {
    date(rt, [2026, 2, 1, 15, 30, 45])
}

fn equal(rt: &Runtime, left: Value, right: Value) -> bool {
    values_equal(&rt.heap, left, right).expect("values_equal")
}

fn add_decimal(rt: &mut Runtime, left: Value, delta: &str) -> Value {
    let delta = dec(rt, delta);
    rt.binary(BinOp::Add, left, delta).expect("date + decimal")
}

fn sub_decimal(rt: &mut Runtime, left: Value, delta: &str) -> Value {
    let delta = dec(rt, delta);
    rt.binary(BinOp::Sub, left, delta).expect("date - decimal")
}

fn diff_dates(rt: &mut Runtime, left: Value, right: Value) -> Value {
    rt.binary(BinOp::Sub, left, right).expect("date - date")
}

fn date_ticks(value: Value) -> i64 {
    value.as_date_ticks().expect("date ticks")
}

fn iso_format(rt: &mut Runtime) -> Value {
    rt.install_standard_globals();
    let property = rt
        .global_property("ФорматДатыJSON")
        .expect("ФорматДатыJSON global property");
    rt.member_get(property, "ISO")
        .expect("ФорматДатыJSON.ISO")
}

fn new_reader(rt: &mut Runtime, source: &str) -> Value {
    let reader = rt.new_object("ЧтениеJSON", &[]).expect("Новый ЧтениеJSON");
    let source = s(rt, source);
    rt.call_method(reader, "УстановитьСтроку", &[source])
        .expect("УстановитьСтроку");
    reader
}

fn new_writer(rt: &mut Runtime) -> Value {
    let writer = rt.new_object("ЗаписьJSON", &[]).expect("Новый ЗаписьJSON");
    rt.call_method(writer, "УстановитьСтроку", &[])
        .expect("УстановитьСтроку");
    writer
}

fn write_json(rt: &mut Runtime, value: Value) -> String {
    let writer = new_writer(rt);
    rt.call_builtin("ЗаписатьJSON", &[writer, value])
        .expect("ЗаписатьJSON");
    let closed = rt.call_method(writer, "Закрыть", &[]).expect("Закрыть");
    assert_eq!(closed.tag(), ValueTag::Str);
    text(rt, closed)
}

fn parse_json_with_dates(
    rt: &mut Runtime,
    source: &str,
    names: &[&str],
    format: Option<Value>,
) -> Result<Value, RuntimeError> {
    let reader = new_reader(rt, source);
    let names: Vec<Value> = names.iter().map(|name| s(rt, name)).collect();
    let names = rt.alloc_array(names);
    let mut args = vec![reader, Value::bool(false), names];
    if let Some(format) = format {
        args.push(format);
    }
    rt.call_builtin("ПрочитатьJSON", &args)
}

#[test]
fn decimal_rounding_matches_date_behavior_table() {
    let mut rt = Runtime::new();
    let base = base_date(&mut rt);

    for delta in ["0.001", "0.1", "0.5", "0.999", "0.0001"] {
        let shifted = add_decimal(&mut rt, base, delta);
        assert!(
            !equal(&rt, shifted, base),
            "delta {delta} must change the date"
        );
    }
    for delta in ["0.00001", "0.0000001", "0.00004"] {
        let shifted = add_decimal(&mut rt, base, delta);
        assert!(
            equal(&rt, shifted, base),
            "delta {delta} must be ignored below half tick"
        );
    }

    let cases = [
        ("0.00005", "0.0001"),
        ("0.00006", "0.0001"),
        ("0.00015", "0.0002"),
        ("0.00016", "0.0002"),
        ("0.00025", "0.0003"),
        ("-0.00005", "-0.0001"),
        ("-0.00015", "-0.0002"),
        ("-0.00025", "-0.0003"),
    ];
    for (delta, expected) in cases {
        let shifted = if let Some(rest) = delta.strip_prefix('-') {
            sub_decimal(&mut rt, base, rest)
        } else {
            add_decimal(&mut rt, base, delta)
        };
        let actual_diff = diff_dates(&mut rt, shifted, base);
        let expected_diff = dec(&mut rt, expected);
        assert!(
            equal(&rt, actual_diff, expected_diff),
            "delta {delta}: expected {expected}, got {}",
            text(&rt, actual_diff)
        );
    }

    let plus_000006 = add_decimal(&mut rt, base, "0.00006");
    let plus_000015 = add_decimal(&mut rt, base, "0.00015");
    let plus_000016 = add_decimal(&mut rt, base, "0.00016");
    let plus_00001 = add_decimal(&mut rt, base, "0.0001");
    let plus_00002 = add_decimal(&mut rt, base, "0.0002");
    assert!(equal(&rt, plus_000006, plus_00001));
    assert!(!equal(&rt, plus_000016, plus_00001));
    assert!(equal(&rt, plus_000016, plus_00002));
    assert!(equal(&rt, plus_000015, plus_00002));

    for delta in ["0.6", "0.4", "0.0004", "0.0006"] {
        let shifted = add_decimal(&mut rt, base, delta);
        assert!(
            !equal(&rt, shifted, base),
            "{delta} must keep its fractional part"
        );
    }
    let plus_06 = add_decimal(&mut rt, base, "0.6");
    let plus_1 = add_decimal(&mut rt, base, "1");
    assert!(!equal(&rt, plus_06, plus_1));

    let zero_point_one = add_decimal(&mut rt, base, "0.1");
    let zero_point_one_again = add_decimal(&mut rt, base, "0.1");
    assert!(equal(&rt, zero_point_one, zero_point_one_again));
    assert_eq!(
        date_ticks(zero_point_one) - date_ticks(base),
        1_000,
        "0.1 seconds is 1000 ticks"
    );
}

#[test]
fn date_diff_returns_int_or_decimal_and_ordering_uses_ticks() {
    let mut rt = Runtime::new();
    let base = base_date(&mut rt);

    for (delta, expected) in [
        ("0.5", "0.5"),
        ("1.5", "1.5"),
        ("0.25", "0.25"),
        ("2", "2"),
    ] {
        let shifted = add_decimal(&mut rt, base, delta);
        let difference = diff_dates(&mut rt, shifted, base);
        let expected_diff = dec(&mut rt, expected);
        assert!(
            equal(&rt, difference, expected_diff),
            "diff for {delta}: {}",
            text(&rt, difference)
        );
    }
    let plus_two = add_decimal(&mut rt, base, "2");
    let int_diff = diff_dates(&mut rt, plus_two, base);
    assert_eq!(int_diff.tag(), ValueTag::Int);
    assert_eq!(int_diff.as_int(), Some(2));

    let fractional = add_decimal(&mut rt, base, "0.5");
    assert_eq!(fractional.tag(), ValueTag::Date);
    let fractional_diff = diff_dates(&mut rt, fractional, base);
    assert_eq!(fractional_diff.tag(), ValueTag::Decimal);
    assert_eq!(text(&rt, fractional_diff), "0.5");

    let tiny = add_decimal(&mut rt, base, "0.001");
    assert_eq!(
        rt.binary(BinOp::Gt, tiny, base).unwrap().as_bool(),
        Some(true)
    );
    assert!(rt.binary(BinOp::Ge, tiny, base).unwrap().as_bool().unwrap());
    assert!(!rt.binary(BinOp::Lt, tiny, base).unwrap().as_bool().unwrap());
    assert!(rt.binary(BinOp::Le, base, tiny).unwrap().as_bool().unwrap());
    assert!(!equal(&rt, base, tiny));
    assert!(equal(&rt, tiny, tiny));
    assert!(equal(&rt, base, base));
    assert!(
        !rt.binary(BinOp::Eq, base, tiny).unwrap().as_bool().unwrap(),
        "equality must distinguish fractional ticks"
    );

    let base_ticks = date_ticks(base);
    let decimal_diff = date_diff_seconds(&mut rt.heap, base_ticks + 5_000, base_ticks);
    assert_eq!(decimal_diff.tag(), ValueTag::Decimal);
    assert_eq!(text(&rt, decimal_diff), "0.5");
    let int_diff = date_diff_seconds(&mut rt.heap, base_ticks + 20_000, base_ticks);
    assert_eq!(int_diff, Value::int(2));
    let small_diff = date_diff_seconds(&mut rt.heap, base_ticks + 1_234, base_ticks);
    assert_eq!(text(&rt, small_diff), "0.1234");
    let negative_diff = date_diff_seconds(&mut rt.heap, base_ticks, base_ticks + 1);
    assert_eq!(text(&rt, negative_diff), "-0.0001");
}

#[test]
fn direct_tick_rounding_and_component_helpers() {
    let mut rt = Runtime::new();
    let base = base_date(&mut rt);
    let base_ticks = date_ticks(base);
    assert_eq!(base_ticks % TICKS_PER_SECOND, 0);

    for (delta, ticks) in [
        ("0.00005", 1),
        ("0.00006", 1),
        ("0.00015", 2),
        ("0.00016", 2),
        ("0.00025", 3),
        ("-0.00005", -1),
        ("-0.00015", -2),
        ("-0.00025", -3),
        ("0.00004", 0),
        ("0.0005", 5),
        ("-0.0005", -5),
        ("0.5", 5_000),
        ("-0.5", -5_000),
        ("1.00005", 10_001),
        ("2", 20_000),
    ] {
        let delta = Decimal::parse(delta).expect("delta decimal");
        assert_eq!(
            date_add_seconds_rounded(base_ticks, &delta),
            base_ticks + ticks,
            "delta {delta:?}"
        );
    }

    let parts = ticks_to_parts(base_ticks + 9_999);
    assert_eq!(parts.year, 2026);
    assert_eq!(parts.month, 2);
    assert_eq!(parts.day, 1);
    assert_eq!(parts.hour, 15);
    assert_eq!(parts.minute, 30);
    assert_eq!(parts.second, 45);

    let year_one = date(&mut rt, [1, 1, 1, 0, 0, 0]);
    let year_one_ticks = date_ticks(year_one);
    assert_eq!(format_iso_naive(base_ticks), "2026-02-01T15:30:45");
    assert_eq!(format_iso_naive(base_ticks + 1_239), "2026-02-01T15:30:45");
    assert_eq!(format_iso_naive(year_one_ticks), "0001-01-01T00:00:00");
}

#[test]
fn date_components_and_ceil_builtins() {
    let mut rt = Runtime::new();
    let base = base_date(&mut rt);
    let fractional = add_decimal(&mut rt, base, "0.9999");

    for (name, expected) in [
        ("Год", 2026),
        ("Месяц", 2),
        ("День", 1),
        ("Час", 15),
        ("Минута", 30),
        ("Секунда", 45),
    ] {
        let value = rt.call_builtin(name, &[fractional]).expect(name);
        assert_eq!(value.tag(), ValueTag::Int, "{name} returns Int");
        assert_eq!(value.as_int(), Some(expected), "{name} truncates fraction");
        assert_eq!(
            rt.call_builtin(name, &[base]).unwrap().as_int(),
            Some(expected),
            "{name} on base date"
        );
    }

    let year_one = date(&mut rt, [1, 1, 1, 0, 0, 0]);
    for (name, expected) in [
        ("Год", 1),
        ("Месяц", 1),
        ("День", 1),
        ("Час", 0),
        ("Минута", 0),
        ("Секунда", 0),
    ] {
        assert_eq!(
            rt.call_builtin(name, &[year_one]).unwrap().as_int(),
            Some(expected),
            "{name} on year-one date"
        );
        assert_eq!(
            rt.call_builtin(name, &[Value::empty_date()])
                .unwrap()
                .as_int(),
            Some(expected),
            "{name} on empty date"
        );
    }

    for name in ["Год", "Месяц", "День", "Час", "Минута", "Секунда"] {
        assert!(matches!(
            rt.call_builtin(name, &[]),
            Err(RuntimeError::InsufficientArguments(_))
        ));
        assert!(rt.call_builtin(name, &[Value::int(1)]).is_err());
        assert!(rt.call_builtin(name, &[base, base]).is_err());
    }

    assert_eq!(
        rt.call_builtin("Цел", &[Value::int(7)]).unwrap(),
        Value::int(7)
    );
    assert_eq!(
        rt.call_builtin("Цел", &[Value::int(i64::MIN)])
            .unwrap()
            .as_int(),
        Some(i64::MIN)
    );
    for (input, expected) in [
        ("1.9", 1),
        ("-1.9", -1),
        ("1.0", 1),
        ("9223372036854775807", i64::MAX),
        ("-9223372036854775808", i64::MIN),
    ] {
        let value = dec(&mut rt, input);
        let result = rt.call_builtin("Цел", &[value]).expect(input);
        assert_eq!(result.tag(), ValueTag::Int, "Цел({input})");
        assert_eq!(result.as_int(), Some(expected), "Цел({input})");
    }
    let huge_input = dec(&mut rt, "1000000000000000000000000000000.9");
    let huge = rt.call_builtin("Цел", &[huge_input]).unwrap();
    assert_eq!(huge.tag(), ValueTag::Decimal);
    assert_eq!(text(&rt, huge), "1000000000000000000000000000000");
    let above_input = dec(&mut rt, "9223372036854775808");
    let above = rt.call_builtin("Цел", &[above_input]).unwrap();
    assert_eq!(above.tag(), ValueTag::Decimal);
    assert_eq!(text(&rt, above), "9223372036854775808");
    let below_input = dec(&mut rt, "-9223372036854775809");
    let below = rt.call_builtin("Цел", &[below_input]).unwrap();
    assert_eq!(below.tag(), ValueTag::Decimal);

    assert!(matches!(
        rt.call_builtin("Цел", &[]),
        Err(RuntimeError::InsufficientArguments(_))
    ));
    assert!(rt
        .call_builtin("Цел", &[Value::int(1), Value::int(2)])
        .is_err());
    let numeric_text = s(&mut rt, "1.5");
    assert!(rt.call_builtin("Цел", &[numeric_text]).is_err());
    assert!(rt.call_builtin("Цел", &[Value::undefined()]).is_err());
}

#[test]
fn iso_parser_and_timezone_conversion_helpers() {
    let mut rt = Runtime::new();
    let base = base_date(&mut rt);
    let base_ticks = date_ticks(base);

    let naive = parse_iso_date("2026-02-01T15:30:45").expect("naive iso");
    assert_eq!(
        naive,
        ParsedIsoDate {
            ticks: base_ticks,
            zone: IsoDateZone::Naive
        }
    );
    assert_eq!(naive.local_ticks(), base_ticks);

    let fractional = parse_iso_date("2026-02-01T15:30:45.1234567").expect("fractional iso");
    assert_eq!(fractional.ticks, base_ticks, "fraction is truncated on parse");
    assert_eq!(fractional.zone, IsoDateZone::Naive);

    let utc = parse_iso_date("2026-02-01T15:30:45Z").expect("utc iso");
    assert_eq!(
        utc,
        ParsedIsoDate {
            ticks: base_ticks,
            zone: IsoDateZone::Utc
        }
    );
    assert_eq!(utc.local_ticks(), local_from_utc_ticks(base_ticks));

    let offset = parse_iso_date("2026-02-01T15:30:45+03:00").expect("offset iso");
    assert_eq!(
        offset,
        ParsedIsoDate {
            ticks: base_ticks,
            zone: IsoDateZone::Offset(3 * 3_600)
        }
    );
    assert_eq!(
        offset.local_ticks(),
        local_from_utc_ticks(base_ticks - 3 * 3_600 * TICKS_PER_SECOND)
    );
    let west = parse_iso_date("2026-02-01T15:30:45-05:30").expect("west iso");
    assert_eq!(west.zone, IsoDateZone::Offset(-(5 * 3_600 + 30 * 60)));
    assert_eq!(
        west.local_ticks(),
        local_from_utc_ticks(base_ticks + (5 * 3_600 + 30 * 60) * TICKS_PER_SECOND)
    );
    let lower_z = parse_iso_date("2026-02-01T15:30:45z").expect("lowercase z");
    assert_eq!(lower_z.zone, IsoDateZone::Utc);

    for invalid in [
        "",
        "2026-02-01",
        "2026-02-01T15:30",
        "2026-02-01T15:30:45.",
        "2026-02-01T15:30:45.abc",
        "2026-02-01T15:30:45+3:00",
        "2026-02-01T15:30:45+03",
        "2026-02-01T15:30:45+03:00X",
        "2026-02-01T15:30:45ZZ",
        "2026-13-01T15:30:45",
        "2026-02-30T15:30:45",
        "2026-02-01T24:30:45",
        "2026-02-01T15:60:45",
        "2026-02-01T15:30:60",
        "0000-01-01T00:00:00",
        "2026-02-01 15:30:45Z",
        "20260-02-01T15:30:45",
        "2026-02-01T15:30:45.123+24:00",
        "2026-02-01T15:30:45.123+03:60",
        "не дата",
    ] {
        assert!(
            parse_iso_date(invalid).is_err(),
            "expected parse error for {invalid:?}"
        );
    }

    // Timezone FFI is date-aware and preserves fractional ticks.
    let shifted = base_ticks + 1_234;
    let local = local_from_utc_ticks(shifted);
    assert_eq!(local.rem_euclid(TICKS_PER_SECOND), 1_234);
    assert_eq!(
        (local - shifted) % TICKS_PER_SECOND,
        0,
        "offset is whole seconds"
    );
    assert_eq!(utc_from_local_ticks(local), shifted);
    let local_direct = local_from_utc_ticks(base_ticks);
    let offset_ticks = local_direct - base_ticks;
    assert_eq!(offset_ticks % TICKS_PER_SECOND, 0);
    assert!(offset_ticks.abs() <= 14 * 3_600 * TICKS_PER_SECOND);
    assert_eq!(utc_from_local_ticks(local_direct), base_ticks);

    // Now helpers are truncated to whole seconds and consistent with timezone.
    let now_utc = now_utc_seconds_ticks();
    let now_local = now_local_seconds_ticks();
    assert_eq!(now_utc.rem_euclid(TICKS_PER_SECOND), 0);
    assert_eq!(now_local.rem_euclid(TICKS_PER_SECOND), 0);
    let expected_local = local_from_utc_ticks(now_utc);
    assert!(
        (now_local - expected_local).abs() <= 2 * TICKS_PER_SECOND,
        "now local should match local conversion of UTC now"
    );
    assert!(
        (now_local - now_utc).abs() <= 28 * 3_600 * TICKS_PER_SECOND,
        "local offset must be within timezone bounds"
    );
}

#[test]
fn timezone_builtins_preserve_fraction_and_current_dates_are_whole_seconds() {
    let mut rt = Runtime::new();
    rt.install_standard_globals();
    let base = base_date(&mut rt);
    let fractional = add_decimal(&mut rt, base, "0.001");

    let expected_local = local_from_utc_ticks(date_ticks(fractional));
    let local = rt
        .call_builtin("МестноеВремя", &[fractional])
        .expect("МестноеВремя");
    assert_eq!(local.tag(), ValueTag::Date);
    assert_eq!(date_ticks(local), expected_local);

    let utc = rt
        .call_builtin("УниверсальноеВремя", &[fractional])
        .expect("УниверсальноеВремя");
    assert_eq!(utc.tag(), ValueTag::Date);
    assert_eq!(date_ticks(utc), utc_from_local_ticks(date_ticks(fractional)));
    let round_trip = rt
        .call_builtin("МестноеВремя", &[utc])
        .expect("МестноеВремя roundtrip");
    assert!(equal(&rt, round_trip, fractional));

    assert_eq!(
        rt.call_builtin("МестноеВремя", &[Value::empty_date()])
            .unwrap(),
        Value::empty_date()
    );
    assert_eq!(
        rt.call_builtin("УниверсальноеВремя", &[Value::empty_date()])
            .unwrap(),
        Value::empty_date()
    );
    for name in ["МестноеВремя", "УниверсальноеВремя"] {
        assert!(rt.call_builtin(name, &[]).is_err());
        assert!(rt.call_builtin(name, &[Value::int(1)]).is_err());
        assert!(rt.call_builtin(name, &[base, base]).is_err());
    }

    let local_now = rt.call_builtin("ТекущаяДата", &[]).expect("ТекущаяДата");
    let utc_now = rt
        .call_builtin("ТекущаяУниверсальнаяДата", &[])
        .expect("ТекущаяУниверсальнаяДата");
    assert_eq!(local_now.tag(), ValueTag::Date);
    assert_eq!(utc_now.tag(), ValueTag::Date);
    assert_eq!(date_ticks(local_now).rem_euclid(TICKS_PER_SECOND), 0);
    assert_eq!(date_ticks(utc_now).rem_euclid(TICKS_PER_SECOND), 0);
    let offset = diff_dates(&mut rt, local_now, utc_now);
    assert_eq!(offset.tag(), ValueTag::Int);
    assert!(offset.as_int().unwrap().abs() <= 28 * 3_600);
    assert!(
        (date_ticks(utc_now) - now_utc_seconds_ticks()).abs() <= 5 * TICKS_PER_SECOND,
        "ТекущаяУниверсальнаяДата matches UTC now"
    );
    assert!(
        (date_ticks(local_now) - now_local_seconds_ticks()).abs() <= 5 * TICKS_PER_SECOND,
        "ТекущаяДата matches local now"
    );
    for name in ["ТекущаяДата", "ТекущаяУниверсальнаяДата"] {
        assert!(rt.call_builtin(name, &[Value::int(1)]).is_err());
    }

    let ms = rt
        .call_builtin("ТекущаяУниверсальнаяДатаВМиллисекундах", &[])
        .unwrap();
    assert_eq!(ms.tag(), ValueTag::Int);
    let ms_value = ms.as_int().unwrap();
    assert!(ms_value / 1_000 > 0);
}

#[test]
fn xml_string_value_filled_and_format_year_one_behaviors() {
    let mut rt = Runtime::new();
    rt.install_standard_globals();
    let base = base_date(&mut rt);
    let fractional = add_decimal(&mut rt, base, "0.123");
    let year_one = date(&mut rt, [1, 1, 1, 0, 0, 0]);

    let xml = |rt: &mut Runtime, value: Value| {
        rt.call_builtin("XMLСтрока", &[value])
            .map(|result| text(rt, result))
    };
    assert_eq!(xml(&mut rt, base).unwrap(), "2026-02-01T15:30:45");
    assert_eq!(xml(&mut rt, fractional).unwrap(), "2026-02-01T15:30:45");
    assert_eq!(xml(&mut rt, year_one).unwrap(), "0001-01-01T00:00:00");
    assert_eq!(
        xml(&mut rt, Value::empty_date()).unwrap(),
        "0001-01-01T00:00:00"
    );
    assert!(rt.call_builtin("XMLСтрока", &[]).is_err());
    assert!(rt.call_builtin("XMLСтрока", &[base, base]).is_err());

    let filled = |rt: &mut Runtime, value: Value| {
        rt.call_builtin("ЗначениеЗаполнено", &[value])
            .unwrap()
            .as_bool()
            .unwrap()
    };
    assert!(filled(&mut rt, base));
    assert!(!filled(&mut rt, Value::empty_date()));
    assert!(!filled(&mut rt, year_one), "year-one date is not filled");
    assert!(filled(&mut rt, Value::date(0)));

    let fmt = |rt: &mut Runtime, value: Value, pattern: &str| {
        let pattern = s(rt, pattern);
        let result = rt.call_builtin("Формат", &[value, pattern]).unwrap();
        text(rt, result)
    };
    assert_eq!(fmt(&mut rt, year_one, "ДФ=гггг"), "");
    assert_eq!(fmt(&mut rt, year_one, "ДП=--"), "--");
    assert_eq!(fmt(&mut rt, Value::empty_date(), "ДФ=гггг"), "");
    assert_eq!(fmt(&mut rt, fractional, "ДФ=сс"), "45");
    assert_eq!(
        fmt(&mut rt, fractional, "ДФ=ггггММддЧЧммсс"),
        "20260201153045"
    );
    assert_eq!(text(&rt, fractional), text(&rt, base));
}

#[test]
fn json_writer_serializes_dates_primitives_and_collections() {
    let mut rt = Runtime::new();
    rt.install_standard_globals();
    let base = base_date(&mut rt);
    let fractional = add_decimal(&mut rt, base, "0.123");
    let year_one = date(&mut rt, [1, 1, 1, 0, 0, 0]);

    let writer = rt.new_object("ЗаписьJSON", &[]).expect("ЗаписьJSON");
    assert_eq!(type_name(&rt.heap, writer), "ЗаписьJSON");
    assert_eq!(text(&rt, writer), "ЗаписьJSON");
    assert!(rt
        .new_object("ЗаписьJSON", &[Value::int(1)])
        .is_err());
    rt.member_get(writer, "УстановитьСтроку")
        .expect("УстановитьСтроку bound method");
    rt.member_get(writer, "Закрыть")
        .expect("Закрыть bound method");
    assert!(matches!(
        rt.member_get(writer, "НеизвестныйМетод"),
        Err(RuntimeError::UnknownMember(_))
    ));

    assert_eq!(write_json(&mut rt, base), "\"2026-02-01T15:30:45\"");
    assert_eq!(write_json(&mut rt, Value::int(42)), "42");
    assert_eq!(write_json(&mut rt, Value::bool(true)), "true");
    assert_eq!(write_json(&mut rt, Value::bool(false)), "false");
    assert_eq!(write_json(&mut rt, Value::null()), "null");
    assert_eq!(write_json(&mut rt, Value::undefined()), "null");
    assert_eq!(
        write_json(&mut rt, Value::empty_date()),
        "\"0001-01-01T00:00:00\""
    );
    assert_eq!(write_json(&mut rt, year_one), "\"0001-01-01T00:00:00\"");

    let data = rt.alloc_structure_with(vec![
        ("Литерал".to_string(), base),
        ("ПустаяДата".to_string(), year_one),
        ("Дробная".to_string(), fractional),
        ("Пусто".to_string(), Value::empty_date()),
    ]);
    let output = write_json(&mut rt, data);
    for expected in [
        "\"Литерал\": \"2026-02-01T15:30:45\"",
        "\"ПустаяДата\": \"0001-01-01T00:00:00\"",
        "\"Дробная\": \"2026-02-01T15:30:45\"",
        "\"Пусто\": \"0001-01-01T00:00:00\"",
    ] {
        assert!(output.contains(expected), "missing {expected:?} in {output:?}");
    }
    assert!(!output.contains(".123"), "fraction leaked: {output}");
    assert!(!output.contains('Z'), "zone leaked: {output}");
    assert!(!output.contains('+'), "offset leaked: {output}");
    assert!(!output.contains("\\u"), "Cyrillic escaped: {output}");

    let current_local = rt.call_builtin("ТекущаяДата", &[]).unwrap();
    let current_utc = rt
        .call_builtin("ТекущаяУниверсальнаяДата", &[])
        .unwrap();
    let current = rt.alloc_structure_with(vec![
        ("ТекущаяДата".to_string(), current_local),
        ("УниверсальнаяДата".to_string(), current_utc),
    ]);
    let current_text = write_json(&mut rt, current);
    assert!(!current_text.contains('Z'), "zone leaked: {current_text}");
    assert!(!current_text.contains('+'), "offset leaked: {current_text}");

    let source_array = rt.alloc_array(vec![Value::int(1), Value::int(2)]);
    let fixed_array = rt
        .new_object("ФиксированныйМассив", &[source_array])
        .unwrap();
    let source_map = rt.alloc_map();
    let key = s(&mut rt, "Ключ");
    rt.index_set(source_map, key, Value::int(7)).unwrap();
    let fixed_map = rt
        .new_object("ФиксированноеСоответствие", &[source_map])
        .unwrap();
    let fixed_field_value = s(&mut rt, "Значение");
    let structure_for_fixed =
        rt.alloc_structure_with(vec![("Поле".to_string(), fixed_field_value)]);
    let fixed_structure = rt
        .new_object("ФиксированнаяСтруктура", &[structure_for_fixed])
        .unwrap();
    let map = rt.alloc_map();
    let key = s(&mut rt, "Ключ");
    rt.index_set(map, key, Value::int(7)).unwrap();
    let array_string = s(&mut rt, "строка");
    let array = rt.alloc_array(vec![
        Value::int(1),
        array_string,
        Value::bool(false),
        Value::null(),
    ]);
    let string_value = s(&mut rt, "Кавычка \" слэш \\ перенос");
    let decimal_value = dec(&mut rt, "1.5");
    let data = rt.alloc_structure_with(vec![
        ("Число".to_string(), Value::int(42)),
        ("Дробное".to_string(), decimal_value),
        ("Массив".to_string(), array),
        ("Соответствие".to_string(), map),
        ("ФиксМассив".to_string(), fixed_array),
        ("ФиксСоответствие".to_string(), fixed_map),
        ("ФиксСтруктура".to_string(), fixed_structure),
        ("Строка".to_string(), string_value),
    ]);
    let output = write_json(&mut rt, data).replace("\r\n", "\n");
    assert!(output.contains("\"Число\": 42"), "{output}");
    assert!(output.contains("\"Дробное\": 1.5"), "{output}");
    assert!(output.contains("\"Ключ\": 7"), "{output}");
    assert!(
        output.contains("\"Массив\": [\n1,\n\"строка\",\nfalse,\nnull\n]"),
        "{output}"
    );
    assert!(output.contains("\"Поле\": \"Значение\""), "{output}");

    // Serialized output parses back through the shared reader.
    let reader = new_reader(&mut rt, &output);
    let parsed = rt
        .call_builtin("ПрочитатьJSON", &[reader])
        .expect("roundtrip JSON");
    rt.call_method(reader, "Закрыть", &[]).unwrap();
    assert_eq!(
        rt.member_get(parsed, "Число").unwrap().as_int(),
        Some(42)
    );
    let parsed_string = rt.member_get(parsed, "Строка").unwrap();
    assert_eq!(text(&rt, parsed_string), "Кавычка \" слэш \\ перенос");

    // Writer state machine and argument validation.
    let writer = new_writer(&mut rt);
    rt.call_builtin("ЗаписатьJSON", &[writer, Value::int(1)])
        .expect("first write");
    let first = rt.call_method(writer, "Закрыть", &[]).expect("close");
    assert_eq!(text(&rt, first), "1");
    assert!(
        rt.call_builtin("ЗаписатьJSON", &[writer, Value::int(2)])
            .is_err(),
        "writing to a closed writer must fail"
    );
    rt.call_method(writer, "УстановитьСтроку", &[])
        .expect("reopen");
    rt.call_builtin("ЗаписатьJSON", &[writer, Value::int(42)])
        .expect("write after reopen");
    let second = rt.call_method(writer, "Закрыть", &[]).expect("close again");
    assert_eq!(text(&rt, second), "42");

    assert!(rt
        .call_method(writer, "УстановитьСтроку", &[Value::int(1)])
        .is_err());
    assert!(rt
        .call_method(writer, "Закрыть", &[Value::int(1)])
        .is_err());
    assert!(matches!(
        rt.call_method(writer, "НеизвестныйМетод", &[]),
        Err(RuntimeError::UnknownMethod(_))
    ));
    assert!(rt.call_builtin("ЗаписатьJSON", &[Value::int(1), base]).is_err());
    assert!(rt.call_builtin("ЗаписатьJSON", &[writer]).is_err());
    assert!(rt
        .call_builtin("ЗаписатьJSON", &[writer, Value::int(1), Value::int(2)])
        .is_err());
}

#[test]
fn json_reader_named_dates_and_read_date_json() {
    let mut rt = Runtime::new();
    rt.install_standard_globals();
    let base = base_date(&mut rt);
    let base_ticks = date_ticks(base);
    let source = r#"{"a":"2026-02-01T15:30:45",
        "b":"2026-02-01T15:30:45.123",
        "c":"2026-02-01T15:30:45Z",
        "d":"2026-02-01T15:30:45+03:00",
        "e":"2026-02-01T15:30:45.1234567Z"}"#;

    // Default 1-arg and 2-arg readers keep string values.
    for (source, as_map) in [(source, None), (source, Some(false)), (source, Some(true))] {
        let reader = new_reader(&mut rt, source);
        let mut args = vec![reader];
        if let Some(as_map) = as_map {
            args.push(Value::bool(as_map));
        }
        let data = rt
            .call_builtin("ПрочитатьJSON", &args)
            .unwrap_or_else(|error| panic!("ПрочитатьJSON {args:?}: {error}"));
        rt.call_method(reader, "Закрыть", &[]).unwrap();
        let get = |rt: &mut Runtime, key: &str| -> Value {
            let key = s(rt, key);
            rt.index_get(data, key).expect("map item")
        };
        if as_map == Some(true) {
            let item = get(&mut rt, "a");
            assert_eq!(item.tag(), ValueTag::Str);
            assert_eq!(text(&rt, item), "2026-02-01T15:30:45");
            let item = get(&mut rt, "e");
            assert_eq!(item.tag(), ValueTag::Str);
            assert_eq!(text(&rt, item), "2026-02-01T15:30:45.1234567Z");
        } else {
            let item = rt.member_get(data, "a").unwrap();
            assert_eq!(item.tag(), ValueTag::Str);
            assert_eq!(text(&rt, item), "2026-02-01T15:30:45");
            let item = rt.member_get(data, "b").unwrap();
            assert_eq!(text(&rt, item), "2026-02-01T15:30:45.123");
            let item = rt.member_get(data, "c").unwrap();
            assert_eq!(text(&rt, item), "2026-02-01T15:30:45Z");
            let item = rt.member_get(data, "d").unwrap();
            assert_eq!(text(&rt, item), "2026-02-01T15:30:45+03:00");
            let item = rt.member_get(data, "e").unwrap();
            assert_eq!(text(&rt, item), "2026-02-01T15:30:45.1234567Z");
        }
    }

    let iso = iso_format(&mut rt);
    let names = ["a", "b", "c", "d", "e"];
    let data = parse_json_with_dates(&mut rt, source, &names, Some(iso.clone()))
        .expect("ПрочитатьJSON with date names");
    let expected_c = Value::date_ticks(local_from_utc_ticks(base_ticks));
    let expected_d = Value::date_ticks(local_from_utc_ticks(date_ticks(date(
        &mut rt,
        [2026, 2, 1, 12, 30, 45],
    ))));
    for (key, expected) in [
        ("a", base),
        ("b", base),
        ("c", expected_c),
        ("d", expected_d),
        ("e", expected_c),
    ] {
        let value = rt.member_get(data, key).unwrap();
        assert_eq!(value.tag(), ValueTag::Date, "field {key} must be a Date");
        assert!(equal(&rt, value, expected), "field {key} = {}", text(&rt, value));
        assert_eq!(
            date_ticks(value) % TICKS_PER_SECOND,
            0,
            "field {key} must be truncated to whole seconds"
        );
    }

    // Default format when omitted/undefined and explicit ISO enum both work.
    let data = parse_json_with_dates(&mut rt, r#"{"a":"2026-02-01T15:30:45.9"}"#, &["a"], None)
        .expect("default format");
    let field = rt.member_get(data, "a").unwrap();
    assert!(equal(&rt, field, base));
    let undefined = Value::undefined();
    let data = parse_json_with_dates(
        &mut rt,
        r#"{"a":"2026-02-01T15:30:45.9"}"#,
        &["a"],
        Some(undefined),
    )
    .expect("undefined format");
    let field = rt.member_get(data, "a").unwrap();
    assert!(equal(&rt, field, base));

    // Property matching is case-insensitive for both structure and map modes.
    let iso = iso_format(&mut rt);
    let data = parse_json_with_dates(
        &mut rt,
        r#"{"MiXeD":"2026-02-01T15:30:45","Other":"2026-02-01T15:30:45"}"#,
        &["mixed"],
        Some(iso),
    )
    .expect("case-insensitive names");
    let mixed = rt.member_get(data, "MiXeD").unwrap();
    assert!(equal(&rt, mixed, base));
    let other = rt.member_get(data, "Other").unwrap();
    assert_eq!(other.tag(), ValueTag::Str);
    assert_eq!(text(&rt, other), "2026-02-01T15:30:45");

    let reader = new_reader(&mut rt, r#"{"a":"2026-02-01T15:30:45"}"#);
    let upper_name = s(&mut rt, "A");
    let names = rt.alloc_array(vec![upper_name]);
    let iso = iso_format(&mut rt);
    let map_data = rt
        .call_builtin(
            "ПрочитатьJSON",
            &[reader, Value::bool(true), names, iso],
        )
        .expect("map mode named dates");
    let key = s(&mut rt, "a");
    let value = rt.index_get(map_data, key).unwrap();
    assert_eq!(value.tag(), ValueTag::Date);
    assert!(equal(&rt, value, base));

    // Invalid option combinations fail deterministically.
    let iso = iso_format(&mut rt);
    assert!(parse_json_with_dates(
        &mut rt,
        r#"{"a":"not a date"}"#,
        &["a"],
        Some(iso),
    )
    .is_err());
    assert!(parse_json_with_dates(
        &mut rt,
        r#"{"a":"2026-02-01T15:30:45"}"#,
        &["a"],
        Some(Value::int(1)),
    )
    .is_err());
    {
        let reader = new_reader(&mut rt, r#"{"a":"2026-02-01T15:30:45"}"#);
        let names = Value::int(1);
        assert!(rt
            .call_builtin("ПрочитатьJSON", &[reader, Value::bool(false), names])
            .is_err());
        let names = rt.alloc_array(vec![Value::int(1)]);
        assert!(rt
            .call_builtin("ПрочитатьJSON", &[reader, Value::bool(false), names])
            .is_err());
        let a_name = s(&mut rt, "a");
        let names = rt.alloc_array(vec![a_name]);
        assert!(rt
            .call_builtin(
                "ПрочитатьJSON",
                &[reader, Value::bool(false), names, Value::bool(true)],
            )
            .is_err());
        let format = iso_format(&mut rt);
        let a_name = s(&mut rt, "a");
        let names = rt.alloc_array(vec![a_name]);
        assert!(rt
            .call_builtin(
                "ПрочитатьJSON",
                &[
                    reader,
                    Value::bool(false),
                    names,
                    format,
                    Value::bool(true),
                ],
            )
            .is_err());
    }

    // ПрочитатьДатуJSON.
    let date_with_fraction = s(&mut rt, "2026-02-01T15:30:45.123");
    let parsed = rt
        .call_builtin("ПрочитатьДатуJSON", &[date_with_fraction])
        .expect("ПрочитатьДатуJSON default");
    assert_eq!(parsed.tag(), ValueTag::Date);
    assert!(equal(&rt, parsed, base));
    assert_eq!(date_ticks(parsed) % TICKS_PER_SECOND, 0);
    let date_text = s(&mut rt, "2026-02-01T15:30:45.123");
    let iso = iso_format(&mut rt);
    let parsed = rt
        .call_builtin("ПрочитатьДатуJSON", &[date_text, iso])
        .expect("ПрочитатьДатуJSON ISO");
    assert!(equal(&rt, parsed, base));
    let date_with_z = s(&mut rt, "2026-02-01T15:30:45Z");
    assert_eq!(
        rt.call_builtin("ПрочитатьДатуJSON", &[date_with_z])
            .unwrap(),
        base,
        "ПрочитатьДатуJSON truncates fraction and returns naive date components"
    );
    let invalid_date = s(&mut rt, "не дата");
    assert!(rt
        .call_builtin("ПрочитатьДатуJSON", &[invalid_date])
        .is_err());
    assert!(rt
        .call_builtin("ПрочитатьДатуJSON", &[Value::int(1)])
        .is_err());
    assert!(rt.call_builtin("ПрочитатьДатуJSON", &[]).is_err());
    let date_text = s(&mut rt, "2026-02-01T15:30:45");
    let iso = iso_format(&mut rt);
    assert!(rt
        .call_builtin(
            "ПрочитатьДатуJSON",
            &[date_text, iso, Value::int(1)],
        )
        .is_err());
    assert!(rt
        .call_builtin("ПрочитатьДатуJSON", &[date_text, Value::int(1)])
        .is_err());
}

#[test]
fn unit_test_host_check_contains_records_checks_and_failures() {
    let mut rt = Runtime::new();
    let state = Rc::new(RefCell::new(UnitTestState::default()));
    let mut host = UnitTestHost {
        state: Rc::clone(&state),
    };
    let haystack = s(&mut rt, "абвгде");
    let needle = s(&mut rt, "вг");
    let missing = s(&mut rt, "zx");
    let comment = s(&mut rt, "комментарий");

    let result = host
        .call_method(&mut rt.heap, "ПроверитьВхождение", &[haystack, needle])
        .expect("contains check passes");
    assert_eq!(result, Value::undefined());
    assert_eq!(state.borrow().checks, 1);
    assert!(state.borrow().failures.is_empty());

    host.call_method(&mut rt.heap, "проверитьвхождение", &[haystack, missing])
        .expect("failure is recorded, not returned");
    assert_eq!(state.borrow().checks, 2);
    assert_eq!(
        state.borrow().failures,
        vec!["Проверка вхождения: ожидалось вхождение 'zx' в 'абвгде'".to_string()]
    );

    host.call_method(
        &mut rt.heap,
        "ПроверитьВхождение",
        &[haystack, missing, comment],
    )
    .expect("commented failure is recorded");
    assert_eq!(state.borrow().checks, 3);
    assert_eq!(
        state.borrow().failures[1],
        "комментарий: ожидалось вхождение 'zx' в 'абвгде'"
    );

    let array = rt.alloc_array(vec![Value::int(1), Value::int(2)]);
    host.call_method(&mut rt.heap, "ПроверитьВхождение", &[array, Value::int(2)])
        .expect("array contains");
    assert_eq!(state.borrow().checks, 4);
    assert_eq!(state.borrow().failures.len(), 2);
    host.call_method(&mut rt.heap, "ПроверитьВхождение", &[array, Value::int(3)])
        .expect("array missing");
    assert_eq!(state.borrow().checks, 5);
    assert_eq!(state.borrow().failures.len(), 3);

    assert!(matches!(
        host.call_method(&mut rt.heap, "ПроверитьВхождение", &[haystack]),
        Err(RuntimeError::InsufficientArguments(_))
    ));
    assert!(matches!(
        host.call_method(&mut rt.heap, "ПроверитьВхождение", &[]),
        Err(RuntimeError::InsufficientArguments(_))
    ));
    assert_eq!(state.borrow().checks, 5);
}
