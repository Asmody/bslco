#[test]
fn streams_owns_text_io_protocol() {
    let streams = include_str!("../src/streams.rs");
    let runtime = include_str!("../src/runtime.rs");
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
        assert!(streams.contains(symbol), "streams.rs must own {symbol}");
        assert!(
            !runtime.contains(&format!("fn {symbol}"))
                && !runtime.contains(&format!("struct {symbol}")),
            "runtime.rs must not define {symbol}"
        );
    }
}
