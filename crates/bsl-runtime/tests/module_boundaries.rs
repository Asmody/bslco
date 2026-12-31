fn defines_fn(source: &str, symbol: &str) -> bool {
    source.contains(&format!("fn {symbol}("))
}

fn runtime_sources() -> String {
    [
        include_str!("../../bsl-rt-stdlib/src/runtime/mod.rs"),
        include_str!("../../bsl-rt-stdlib/src/runtime/members.rs"),
        include_str!("../../bsl-rt-stdlib/src/runtime/objects.rs"),
        include_str!("../../bsl-rt-stdlib/src/runtime/builtin_dispatch.rs"),
    ]
    .concat()
}

#[test]
fn streams_owns_text_io_protocol() {
    let streams = include_str!("../../bsl-rt-stdlib/src/streams.rs");
    let runtime = runtime_sources();
    for symbol in [
        "call_text_writer_method",
        "call_text_reader_method",
        "is_text_writer_method",
        "is_text_reader_method",
        "new_text_writer_object",
        "new_text_reader_object",
        "WriterOpenParams",
        "ReaderOpenParams",
    ] {
        let is_owned = defines_fn(streams, symbol) || streams.contains(&format!("struct {symbol}"));
        assert!(is_owned, "streams.rs must own {symbol}");
        assert!(
            !defines_fn(&runtime, symbol) && !runtime.contains(&format!("struct {symbol}")),
            "runtime modules must not define {symbol}"
        );
    }
}

#[test]
fn process_owns_process_env_and_exit_builtins() {
    let process = include_str!("../../bsl-rt-stdlib/src/process.rs");
    let runtime = runtime_sources();
    for symbol in [
        "builtin_pause",
        "builtin_environment_variables",
        "builtin_set_environment_variable",
        "builtin_exit",
    ] {
        assert!(defines_fn(process, symbol), "process.rs must own {symbol}");
        assert!(
            !defines_fn(&runtime, symbol),
            "runtime modules must not define {symbol}"
        );
    }
}

#[test]
fn filesystem_owns_file_protocol_and_builtins() {
    let filesystem = include_str!("../../bsl-rt-stdlib/src/filesystem.rs");
    let runtime = runtime_sources();
    for symbol in [
        "is_file_method",
        "file_source",
        "file_member_get",
        "call_file_method",
        "builtin_temp_file_name",
        "builtin_delete_files",
        "builtin_copy_file",
        "builtin_move_file",
        "builtin_environment_variable",
        "builtin_create_directory",
        "builtin_find_files",
        "builtin_path_kind",
    ] {
        assert!(
            defines_fn(filesystem, symbol),
            "filesystem.rs must own {symbol}"
        );
        assert!(
            !defines_fn(&runtime, symbol),
            "runtime modules must not define {symbol}"
        );
    }
}

#[test]
fn datetime_and_math_own_time_and_math_builtins() {
    let datetime = include_str!("../../bsl-rt-stdlib/src/datetime.rs");
    let math = include_str!("../../bsl-rt-stdlib/src/math.rs");
    let runtime = runtime_sources();
    for symbol in [
        "builtin_date",
        "date_from_single_value",
        "builtin_timezone_conversion",
        "builtin_week_boundary",
        "builtin_date_component",
        "parse_date_function_text",
        "date_value_from_parts",
        "builtin_current_date",
        "builtin_current_utc_date",
        "builtin_timezone",
        "builtin_available_time_zones",
        "builtin_timezone_presentation",
        "builtin_standard_time_offset",
        "builtin_current_universal_date_millis",
    ] {
        assert!(
            defines_fn(datetime, symbol),
            "datetime.rs must own {symbol}"
        );
        assert!(
            !defines_fn(&runtime, symbol),
            "runtime modules must not define {symbol}"
        );
    }
    assert!(
        defines_fn(math, "builtin_ceil"),
        "math.rs must own builtin_ceil"
    );
    assert!(
        !defines_fn(&runtime, "builtin_ceil"),
        "runtime modules must not define builtin_ceil"
    );
}
