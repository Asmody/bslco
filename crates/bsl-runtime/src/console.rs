//! Basic `Консоль` object compatible with OneScript's global console API.

use crate::error::RuntimeError;
use crate::heap::{HeapObject, TextEncoding};
use crate::ops;
use crate::runtime::Runtime;
use crate::value::{Value, ValueTag};

const OUT_STREAM_KEY: &str = "\u{1}bslco_console_out";
const ERR_STREAM_KEY: &str = "\u{1}bslco_console_err";

fn bsl(message: impl Into<String>) -> RuntimeError {
    RuntimeError::Bsl(message.into())
}

fn encoding_enum_name(encoding: TextEncoding) -> &'static str {
    match encoding {
        TextEncoding::Utf8NoBom => "UTF8NoBOM",
        TextEncoding::Utf8 => "UTF8",
        TextEncoding::Ansi => "ANSI",
        TextEncoding::Oem => "OEM",
        TextEncoding::Utf16 => "UTF16",
        TextEncoding::Utf16Be => "UTF16",
        TextEncoding::Utf32 => "UTF16",
    }
}

fn encoding_from_arg(rt: &Runtime, value: Value) -> Result<TextEncoding, RuntimeError> {
    if value.tag() == ValueTag::Str {
        let text = ops::decode_string(&rt.heap, value)?;
        return crate::filesystem::text_encoding_from_name(&text)
            .ok_or_else(|| bsl(format!("Недопустимая кодировка текста: {text}")));
    }
    if let Some(id) = value.as_obj() {
        if let Ok(HeapObject::EnumValue {
            enum_name,
            value_name,
        }) = rt.heap.get(id)
        {
            if ops::names_equal_ci(enum_name, "КодировкаТекста") {
                return crate::filesystem::text_encoding_from_name(value_name)
                    .ok_or_else(|| bsl(format!("Недопустимая кодировка текста: {value_name}")));
            }
        }
    }
    Err(RuntimeError::TypeMismatch {
        expected: "КодировкаТекста",
        actual: ops::type_name(&rt.heap, value),
    })
}

fn hidden_stream(rt: &Runtime, key: &str) -> Option<Value> {
    rt.named_globals
        .get(key)
        .copied()
        .filter(|value| value.tag() == ValueTag::Obj)
}

pub(crate) fn console_stream_object(rt: &mut Runtime, kind: u8) -> Value {
    let id = rt.heap.alloc(HeapObject::ConsoleStream(
        crate::process::ConsoleStreamState { kind },
    ));
    Value::obj(id)
}

fn write_to_stream(rt: &mut Runtime, stream: Value, text: &str) -> Result<(), RuntimeError> {
    let Some(id) = stream.as_obj() else {
        return Ok(());
    };
    match rt.heap.get(id)? {
        HeapObject::MemoryStream(state) => {
            let bytes = crate::filesystem::encode_binary_text(
                text,
                rt.console_output_encoding,
                false,
            );
            let mut inner = state.inner.borrow_mut();
            if inner.closed {
                return Err(bsl(crate::streams::CLOSED_STREAM_MESSAGE));
            }
            if inner.pos > inner.data.len() {
                inner.pos = inner.data.len();
            }
            let pos = inner.pos;
            inner.data.splice(pos..pos, bytes);
            inner.pos = inner.data.len();
            Ok(())
        }
        HeapObject::FileStream(state) => {
            let bytes = crate::filesystem::encode_binary_text(
                text,
                rt.console_output_encoding,
                false,
            );
            let mut slot = state.clone();
            if slot.closed {
                return Err(bsl(crate::streams::CLOSED_STREAM_MESSAGE));
            }
            if let Some(file) = slot.file.as_mut() {
                use std::io::Write;
                file.write_all(&bytes)
                    .map_err(|error| bsl(format!("Ошибка записи в поток: {error}")))?;
                file.flush().ok();
            }
            Ok(())
        }
        HeapObject::ConsoleStream(state) => {
            if state.kind == 1 {
                rt.write_output(text);
            } else if state.kind == 2 {
                eprint!("{text}");
            }
            Ok(())
        }
        _ => Err(bsl("Объект не является потоком")),
    }
}

fn write_console_text(rt: &mut Runtime, is_error: bool, text: &str) -> Result<(), RuntimeError> {
    let key = if is_error { ERR_STREAM_KEY } else { OUT_STREAM_KEY };
    if let Some(stream) = hidden_stream(rt, key) {
        return write_to_stream(rt, stream, text);
    }
    if is_error {
        eprint!("{text}");
    } else {
        rt.write_output(text);
    }
    Ok(())
}

pub(crate) fn is_console_method(name: &str) -> bool {
    matches!(
        ops::lower_name(name).as_str(),
        "вывести"
            | "write"
            | "вывестистроку"
            | "writeline"
            | "открытьстандартныйпотокввода"
            | "openstandardinputstream"
            | "открытьстандартныйпотоквывода"
            | "openstandardoutputstream"
            | "открытьстандартныйпотокошибок"
            | "openstandarderrorstream"
            | "установитьпотоквывода"
            | "setoutputstream"
            | "получитьпотоквывода"
            | "getoutputstream"
            | "установитьпотокошибок"
            | "seterrorstream"
            | "получитьпотокошибок"
            | "geterrorstream"
            | "прочитатьнажатие"
            | "readkey"
    )
}

pub(crate) fn console_get_property(
    rt: &mut Runtime,
    name: &str,
) -> Result<Option<Value>, RuntimeError> {
    let value = match ops::lower_name(name).as_str() {
        "кодировкавходногопотока" | "inputstreamencoding" => {
            let name = encoding_enum_name(rt.console_input_encoding);
            rt.alloc_enum_value("КодировкаТекста", name)
        }
        "кодировкавыходногопотока" | "outputstreamencoding" => {
            let name = encoding_enum_name(rt.console_output_encoding);
            rt.alloc_enum_value("КодировкаТекста", name)
        }
        "цветтекста" | "foregroundcolor" => rt.alloc_enum_value("ЦветКонсоли", "Серый"),
        "цветфона" | "backgroundcolor" => rt.alloc_enum_value("ЦветКонсоли", "Черный"),
        _ => return Ok(None),
    };
    Ok(Some(value))
}

pub(crate) fn console_set_property(
    rt: &mut Runtime,
    name: &str,
    value: Value,
) -> Result<(), RuntimeError> {
    match ops::lower_name(name).as_str() {
        "кодировкавходногопотока" | "inputstreamencoding" => {
            rt.console_input_encoding = encoding_from_arg(rt, value)?;
            Ok(())
        }
        "кодировкавыходногопотока" | "outputstreamencoding" => {
            rt.console_output_encoding = encoding_from_arg(rt, value)?;
            Ok(())
        }
        "цветтекста" | "foregroundcolor" | "цветфона" | "backgroundcolor" => Ok(()),
        _ => Err(RuntimeError::UnknownMember(name.to_string())),
    }
}

pub(crate) fn call_console_method(
    rt: &mut Runtime,
    name: &str,
    args: &[Value],
) -> Result<Value, RuntimeError> {
    let args = rt.deref_args(args)?;
    match ops::lower_name(name).as_str() {
        "вывести" | "write" => {
            if args.len() > 1 {
                return Err(RuntimeError::TypeMismatch {
                    expected: "0 или 1 аргумент",
                    actual: args.len().to_string(),
                });
            }
            let text = match args.first().copied() {
                None => String::new(),
                Some(value) if matches!(value.tag(), ValueTag::Undefined | ValueTag::Null) => {
                    String::new()
                }
                Some(value) => ops::value_to_string(&rt.heap, value)?,
            };
            write_console_text(rt, false, &text)?;
            Ok(Value::undefined())
        }
        "вывестистроку" | "writeline" => {
            if args.len() > 1 {
                return Err(RuntimeError::TypeMismatch {
                    expected: "0 или 1 аргумент",
                    actual: args.len().to_string(),
                });
            }
            let text = match args.first().copied() {
                None => String::new(),
                Some(value) if matches!(value.tag(), ValueTag::Undefined | ValueTag::Null) => {
                    String::new()
                }
                Some(value) => ops::value_to_string(&rt.heap, value)?,
            };
            write_console_text(rt, false, &format!("{text}\n"))?;
            Ok(Value::undefined())
        }
        "открытьстандартныйпотокввода" | "openstandardinputstream" => {
            Ok(console_stream_object(rt, 0))
        }
        "открытьстандартныйпотоквывода" | "openstandardoutputstream" => {
            Ok(console_stream_object(rt, 1))
        }
        "открытьстандартныйпотокошибок" | "openstandarderrorstream" => {
            Ok(console_stream_object(rt, 2))
        }
        "установитьпотоквывода" | "setoutputstream" => {
            if args.len() != 1 {
                return Err(RuntimeError::TypeMismatch {
                    expected: "1 аргумент",
                    actual: args.len().to_string(),
                });
            }
            let value = args[0];
            if matches!(
                value.tag(),
                ValueTag::Undefined | ValueTag::Null | ValueTag::Omitted
            ) {
                rt.named_globals.remove(OUT_STREAM_KEY);
            } else if value.tag() == ValueTag::Obj {
                rt.set_named_global(OUT_STREAM_KEY, value);
            } else {
                return Err(RuntimeError::TypeMismatch {
                    expected: "Поток или Неопределено",
                    actual: ops::type_name(&rt.heap, value),
                });
            }
            Ok(Value::undefined())
        }
        "получитьпотоквывода" | "getoutputstream" => {
            if let Some(stream) = hidden_stream(rt, OUT_STREAM_KEY) {
                Ok(stream)
            } else {
                Ok(console_stream_object(rt, 1))
            }
        }
        "установитьпотокошибок" | "seterrorstream" => {
            if args.len() != 1 {
                return Err(RuntimeError::TypeMismatch {
                    expected: "1 аргумент",
                    actual: args.len().to_string(),
                });
            }
            let value = args[0];
            if matches!(
                value.tag(),
                ValueTag::Undefined | ValueTag::Null | ValueTag::Omitted
            ) {
                rt.named_globals.remove(ERR_STREAM_KEY);
            } else if value.tag() == ValueTag::Obj {
                rt.set_named_global(ERR_STREAM_KEY, value);
            } else {
                return Err(RuntimeError::TypeMismatch {
                    expected: "Поток или Неопределено",
                    actual: ops::type_name(&rt.heap, value),
                });
            }
            Ok(Value::undefined())
        }
        "получитьпотокошибок" | "geterrorstream" => {
            if let Some(stream) = hidden_stream(rt, ERR_STREAM_KEY) {
                Ok(stream)
            } else {
                Ok(console_stream_object(rt, 2))
            }
        }
        "прочитатьнажатие" | "readkey" => Ok(Value::undefined()),
        _ => Err(RuntimeError::UnknownMethod(name.to_string())),
    }
}
