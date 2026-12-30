use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, UNIX_EPOCH};

use bsl_runtime::{type_name, value_to_string, HeapObject, Runtime, Value, ValueTag};

static NEXT_DIR: AtomicUsize = AtomicUsize::new(0);

fn temp_dir(name: &str) -> PathBuf {
    let id = NEXT_DIR.fetch_add(1, Ordering::SeqCst);
    let mut path = std::env::temp_dir();
    path.push(format!(
        "bslco_filesystem_text_{name}_{}_{id}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&path);
    fs::create_dir_all(&path).unwrap();
    path
}

fn s(rt: &mut Runtime, text: &str) -> Value {
    rt.alloc_string(text)
}

fn text_of(rt: &Runtime, value: Value) -> String {
    value_to_string(&rt.heap, value).expect("value_to_string")
}

fn member_text(rt: &mut Runtime, object: Value, name: &str) -> String {
    let value = rt
        .member_get(object, name)
        .unwrap_or_else(|error| panic!("member_get {name}: {error}"));
    text_of(rt, value)
}

fn call_text(rt: &mut Runtime, object: Value, name: &str, args: &[Value]) -> String {
    let value = rt
        .call_method(object, name, args)
        .unwrap_or_else(|error| panic!("call_method {name}: {error}"));
    text_of(rt, value)
}

fn with_trailing_sep(path: &Path) -> String {
    let mut text = path.to_string_lossy().to_string();
    if !text.ends_with(['\\', '/']) {
        text.push(std::path::MAIN_SEPARATOR);
    }
    text
}

fn array_items(rt: &Runtime, value: Value) -> Vec<Value> {
    let id = value.as_obj().expect("array object");
    match rt.heap.get(id).expect("array heap object") {
        HeapObject::Array(items) => items.clone(),
        other => panic!("expected array, got {other:?}"),
    }
}

fn array_len(rt: &Runtime, value: Value) -> usize {
    array_items(rt, value).len()
}

fn trim_directory_separators(text: &str) -> String {
    let mut result = text.to_string();
    while result.len() > 1 && result.ends_with(['\\', '/']) {
        if result.len() == 3 && result.as_bytes().get(1) == Some(&b':') {
            break;
        }
        result.pop();
    }
    result
}

struct CurrentDirRestore {
    path: PathBuf,
}

impl Drop for CurrentDirRestore {
    fn drop(&mut self) {
        let _ = std::env::set_current_dir(&self.path);
    }
}

#[test]
fn file_object_exposes_live_properties_and_nul_safe_paths() {
    let mut rt = Runtime::new();
    let dir = temp_dir("file_props");
    let file_path = dir.join("sample.os");
    fs::write(&file_path, "hello").unwrap();
    let file_text = file_path.to_string_lossy().to_string();

    let noisy = format!("{file_text}\0ignored-suffix");
    let noisy_value = s(&mut rt, &noisy);
    let file = rt.new_object("Файл", &[noisy_value]).expect("Новый Файл");
    assert_eq!(type_name(&rt.heap, file), "Файл");
    assert_eq!(text_of(&rt, file), "Файл");

    assert_eq!(member_text(&mut rt, file, "Источник"), file_text);
    assert_eq!(member_text(&mut rt, file, "ПолноеИмя"), file_text);
    assert_eq!(member_text(&mut rt, file, "Имя"), "sample.os");
    assert_eq!(member_text(&mut rt, file, "ИмяБезРасширения"), "sample");
    assert_eq!(member_text(&mut rt, file, "Расширение"), ".os");
    assert_eq!(member_text(&mut rt, file, "Путь"), with_trailing_sep(&dir));
    assert_eq!(member_text(&mut rt, file, "Каталог"), dir.to_string_lossy());

    assert!(rt
        .call_method(file, "Существует", &[])
        .unwrap()
        .as_bool()
        .unwrap());
    assert!(rt
        .call_method(file, "ЭтоФайл", &[])
        .unwrap()
        .as_bool()
        .unwrap());
    assert!(!rt
        .call_method(file, "ЭтоКаталог", &[])
        .unwrap()
        .as_bool()
        .unwrap());
    let size = rt.call_method(file, "Размер", &[]).unwrap();
    assert_eq!(size.as_int(), Some(5));

    let delete_path = s(&mut rt, &format!("{file_text}\0more"));
    rt.call_builtin("УдалитьФайлы", &[delete_path])
        .expect("УдалитьФайлы with NUL suffix");
    assert!(!file_path.exists());
    assert!(!rt
        .call_method(file, "Существует", &[])
        .unwrap()
        .as_bool()
        .unwrap());
    assert!(
        rt.call_method(file, "ЭтоФайл", &[]).is_err(),
        "ЭтоФайл on missing path must raise"
    );
    assert!(
        rt.call_method(file, "ЭтоКаталог", &[]).is_err(),
        "ЭтоКаталог on missing path must raise"
    );

    let created_dir = dir.join("made");
    let created_dir_text = created_dir.to_string_lossy().to_string();
    let dir_value = s(&mut rt, &format!("{created_dir_text}\0tail"));
    rt.call_builtin("СоздатьКаталог", &[dir_value])
        .expect("СоздатьКаталог");
    let created_dir_noisy = s(&mut rt, &format!("{created_dir_text}\0"));
    let dir_file = rt.new_object("Файл", &[created_dir_noisy]).unwrap();
    assert!(rt
        .call_method(dir_file, "Существует", &[])
        .unwrap()
        .as_bool()
        .unwrap());
    assert!(rt
        .call_method(dir_file, "ЭтоКаталог", &[])
        .unwrap()
        .as_bool()
        .unwrap());
    assert!(!rt
        .call_method(dir_file, "ЭтоФайл", &[])
        .unwrap()
        .as_bool()
        .unwrap());
    assert_eq!(
        rt.call_method(dir_file, "Размер", &[]).unwrap().as_int(),
        Some(0)
    );
    assert_eq!(member_text(&mut rt, dir_file, "Имя"), "made");
    let modified = rt
        .call_method(dir_file, "ПолучитьВремяИзменения", &[])
        .unwrap();
    assert_eq!(modified.tag(), ValueTag::Date);
    let created = rt
        .call_method(dir_file, "ПолучитьВремяСоздания", &[])
        .unwrap();
    assert!(matches!(
        created.tag(),
        ValueTag::Date | ValueTag::EmptyDate
    ));

    let dir_delete = s(&mut rt, &format!("{created_dir_text}\0"));
    rt.call_builtin("УдалитьФайлы", &[dir_delete]).unwrap();
    assert!(!created_dir.exists());

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn file_object_path_components_cover_empty_relative_and_roots() {
    let mut rt = Runtime::new();

    let empty_path = s(&mut rt, "");
    let empty = rt.new_object("Файл", &[empty_path]).unwrap();
    for name in [
        "Источник",
        "ПолноеИмя",
        "Имя",
        "ИмяБезРасширения",
        "Расширение",
        "Путь",
        "Каталог",
    ] {
        assert_eq!(member_text(&mut rt, empty, name), "", "empty File {name}");
    }
    assert!(!rt
        .call_method(empty, "Существует", &[])
        .unwrap()
        .as_bool()
        .unwrap());

    let relative_path = s(&mut rt, "ЧтоТоГдеТо");
    let relative = rt.new_object("Файл", &[relative_path]).unwrap();
    assert_eq!(member_text(&mut rt, relative, "Путь"), "");
    assert_eq!(member_text(&mut rt, relative, "Каталог"), "");
    assert_eq!(member_text(&mut rt, relative, "Имя"), "ЧтоТоГдеТо");
    assert_eq!(
        member_text(&mut rt, relative, "ИмяБезРасширения"),
        "ЧтоТоГдеТо"
    );
    assert_eq!(member_text(&mut rt, relative, "Расширение"), "");
    assert_eq!(member_text(&mut rt, relative, "ПолноеИмя"), "ЧтоТоГдеТо");

    let root_text = if cfg!(windows) { "C:\\" } else { "/" };
    let root_path = s(&mut rt, root_text);
    let root = rt.new_object("Файл", &[root_path]).unwrap();
    assert_eq!(member_text(&mut rt, root, "Путь"), root_text);
    assert_eq!(member_text(&mut rt, root, "Имя"), "");
    assert_eq!(member_text(&mut rt, root, "ИмяБезРасширения"), "");
    assert_eq!(member_text(&mut rt, root, "Расширение"), "");

    let dir = temp_dir("path_components");
    let dir_text = dir.to_string_lossy().to_string();
    let with_sep = with_trailing_sep(&dir);
    let dir_text_value = s(&mut rt, &dir_text);
    let plain = rt.new_object("Файл", &[dir_text_value]).unwrap();
    let with_sep_value = s(&mut rt, &with_sep);
    let trailing = rt.new_object("Файл", &[with_sep_value]).unwrap();
    let expected_parent = with_trailing_sep(dir.parent().unwrap());
    assert_eq!(member_text(&mut rt, plain, "Путь"), expected_parent);
    assert_eq!(member_text(&mut rt, trailing, "Путь"), expected_parent);
    assert_eq!(
        member_text(&mut rt, plain, "Каталог"),
        dir.parent().unwrap().to_string_lossy()
    );
    assert_eq!(
        member_text(&mut rt, plain, "Имя"),
        dir.file_name().unwrap().to_string_lossy()
    );
    assert_eq!(
        member_text(&mut rt, trailing, "Имя"),
        dir.file_name().unwrap().to_string_lossy()
    );
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn text_writer_reader_roundtrip_encoding_and_nul_paths() {
    let mut rt = Runtime::new();
    rt.install_standard_globals();
    let dir = temp_dir("text_io");
    let file_path = dir.join("text.txt");
    let file_text = file_path.to_string_lossy().to_string();
    let noisy_path = format!("{file_text}\0tail");

    let encoding = rt
        .global_property("КодировкаТекста")
        .expect("КодировкаТекста");
    let utf8 = rt.member_get(encoding, "UTF8NoBOM").expect("UTF8NoBOM");
    let ansi = rt.member_get(encoding, "ANSI").expect("ANSI");
    assert_eq!(text_of(&rt, utf8), "UTF8NoBOM");
    assert_eq!(text_of(&rt, ansi), "ANSI");
    assert_eq!(type_name(&rt.heap, utf8), "КодировкаТекста");

    let noisy_path_value = s(&mut rt, &noisy_path);
    let writer = rt
        .new_object("ЗаписьТекста", &[noisy_path_value, utf8])
        .expect("ЗаписьТекста");
    assert_eq!(type_name(&rt.heap, writer), "ЗаписьТекста");
    let hello = s(&mut rt, "Привет");
    rt.call_method(writer, "Записать", &[hello]).unwrap();
    let world = s(&mut rt, "мир");
    rt.call_method(writer, "ЗаписатьСтроку", &[world]).unwrap();
    rt.call_method(writer, "Закрыть", &[]).unwrap();
    rt.call_method(writer, "Закрыть", &[]).unwrap();
    assert_eq!(
        fs::read(&file_path).expect("written file"),
        "Приветмир\r\n".as_bytes(),
        "UTF-8 without BOM with default CRLF line ending"
    );
    let forbidden = s(&mut rt, "нельзя");
    assert!(
        rt.call_method(writer, "Записать", &[forbidden]).is_err(),
        "write after close must fail"
    );

    let noisy_again = s(&mut rt, &noisy_path);
    rt.call_method(writer, "Открыть", &[noisy_again])
        .expect("Открыть clears closed state");
    let again = s(&mut rt, "снова");
    rt.call_method(writer, "ЗаписатьСтроку", &[again]).unwrap();
    rt.call_method(writer, "Закрыть", &[]).unwrap();
    assert_eq!(
        fs::read(&file_path).unwrap(),
        [0xEF, 0xBB, 0xBF]
            .into_iter()
            .chain("снова\r\n".as_bytes().iter().copied())
            .collect::<Vec<u8>>(),
        "reopening with defaults writes UTF-8 BOM and CRLF"
    );

    let reader_path = s(&mut rt, &noisy_path);
    let reader = rt
        .new_object("ЧтениеТекста", &[reader_path, utf8])
        .expect("ЧтениеТекста");
    assert_eq!(type_name(&rt.heap, reader), "ЧтениеТекста");
    let content = call_text(&mut rt, reader, "Прочитать", &[]);
    assert_eq!(content, "снова\n");
    rt.call_method(reader, "Закрыть", &[]).unwrap();
    rt.call_method(reader, "Закрыть", &[]).unwrap();
    assert!(
        rt.call_method(reader, "Прочитать", &[]).is_err(),
        "read after close must fail"
    );

    let bom_path = dir.join("bom.txt");
    fs::write(&bom_path, [0xEF, 0xBB, 0xBF, b'A', b'B']).unwrap();
    let bom_value = s(&mut rt, &bom_path.to_string_lossy());
    let bom_reader = rt.new_object("ЧтениеТекста", &[bom_value]).unwrap();
    assert_eq!(call_text(&mut rt, bom_reader, "Прочитать", &[]), "AB");
    rt.call_method(bom_reader, "Закрыть", &[]).unwrap();

    let empty_path = dir.join("empty.txt");
    fs::write(&empty_path, []).unwrap();
    let empty_value = s(&mut rt, &empty_path.to_string_lossy());
    let empty_reader = rt.new_object("ЧтениеТекста", &[empty_value]).unwrap();
    let empty_result = rt.call_method(empty_reader, "Прочитать", &[]).unwrap();
    assert_eq!(empty_result.tag(), ValueTag::Undefined);
    rt.call_method(empty_reader, "Закрыть", &[]).unwrap();

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn symbol_right_and_value_filled_builtins() {
    let mut rt = Runtime::new();
    rt.install_standard_globals();

    let nul = rt.call_builtin("Символ", &[Value::int(0)]).unwrap();
    assert_eq!(nul.tag(), ValueTag::Str);
    assert_eq!(text_of(&rt, nul), "\0");
    let letter = rt.call_builtin("Символ", &[Value::int(65)]).unwrap();
    assert_eq!(text_of(&rt, letter), "A");
    let empty = rt.call_builtin("Символ", &[Value::int(-1)]).unwrap();
    assert_eq!(text_of(&rt, empty), "");
    let out_of_bmp = rt.call_builtin("Символ", &[Value::int(65859)]).unwrap();
    assert_eq!(text_of(&rt, out_of_bmp), "");
    assert!(rt.call_builtin("Символ", &[]).is_err());

    let privet = s(&mut rt, "Привет");
    let right = rt.call_builtin("Прав", &[privet, Value::int(3)]).unwrap();
    assert_eq!(text_of(&rt, right), "вет");
    let whole = rt.call_builtin("Прав", &[privet, Value::int(99)]).unwrap();
    assert_eq!(text_of(&rt, whole), "Привет");
    let empty = rt.call_builtin("Прав", &[privet, Value::int(0)]).unwrap();
    assert_eq!(text_of(&rt, empty), "");
    let negative = rt.call_builtin("Прав", &[privet, Value::int(-2)]).unwrap();
    assert_eq!(text_of(&rt, negative), "");

    let filled = |rt: &mut Runtime, value: Value| {
        rt.call_builtin("ЗначениеЗаполнено", &[value])
            .unwrap()
            .as_bool()
            .unwrap()
    };
    assert!(!filled(&mut rt, Value::undefined()));
    assert!(!filled(&mut rt, Value::null()));
    assert!(!filled(&mut rt, Value::omitted()));
    assert!(!filled(&mut rt, Value::empty_date()));
    assert!(filled(&mut rt, Value::date(0)));
    assert!(!filled(&mut rt, Value::int(0)));
    assert!(filled(&mut rt, Value::int(1)));
    assert!(filled(&mut rt, Value::bool(false)));
    assert!(filled(&mut rt, Value::bool(true)));
    let empty_string = s(&mut rt, "");
    let blank_string = s(&mut rt, "  \t ");
    let text_string = s(&mut rt, "x");
    assert!(!filled(&mut rt, empty_string));
    assert!(!filled(&mut rt, blank_string));
    assert!(filled(&mut rt, text_string));
    let empty_array = rt.alloc_array(Vec::new());
    let filled_array = rt.alloc_array(vec![Value::int(1)]);
    assert!(!filled(&mut rt, empty_array));
    assert!(filled(&mut rt, filled_array));
    let empty_structure = rt.alloc_structure();
    let filled_structure = rt.alloc_structure_with(vec![("A".to_string(), Value::int(1))]);
    assert!(!filled(&mut rt, empty_structure));
    assert!(filled(&mut rt, filled_structure));
    let empty_map = rt.alloc_map();
    assert!(!filled(&mut rt, empty_map));
    let key = s(&mut rt, "k");
    rt.index_set(empty_map, key, Value::int(1)).unwrap();
    assert!(filled(&mut rt, empty_map));
}

#[test]
fn temp_directory_search_system_info_and_sleep_builtins() {
    let mut rt = Runtime::new();
    rt.install_standard_globals();

    let temp_catalog = rt.call_builtin("КаталогВременныхФайлов", &[]).unwrap();
    let temp_text = text_of(&rt, temp_catalog);
    assert!(
        temp_text.ends_with(std::path::MAIN_SEPARATOR),
        "КаталогВременныхФайлов must end with separator: {temp_text:?}"
    );
    assert!(Path::new(&temp_text).is_dir());

    let no_ext = rt.call_builtin("ПолучитьИмяВременногоФайла", &[]).unwrap();
    let empty_ext_value = s(&mut rt, "");
    let empty_ext = rt
        .call_builtin("ПолучитьИмяВременногоФайла", &[empty_ext_value])
        .unwrap();
    let txt_ext_value = s(&mut rt, "txt");
    let txt_ext = rt
        .call_builtin("ПолучитьИмяВременногоФайла", &[txt_ext_value])
        .unwrap();
    let dot_ext_value = s(&mut rt, ".log");
    let dot_ext = rt
        .call_builtin("ПолучитьИмяВременногоФайла", &[dot_ext_value])
        .unwrap();
    let names = [
        text_of(&rt, no_ext),
        text_of(&rt, empty_ext),
        text_of(&rt, txt_ext),
        text_of(&rt, dot_ext),
    ];
    for name in &names {
        assert!(!name.is_empty());
        assert!(
            !Path::new(name).exists(),
            "temp name must not create file: {name}"
        );
    }
    assert_ne!(names[0], names[1]);
    assert!(names[2].ends_with(".txt"));
    assert!(names[3].ends_with(".log"));

    let system_info = rt.new_object("СистемнаяИнформация", &[]).unwrap();
    let version = member_text(&mut rt, system_info, "ВерсияОС");
    if cfg!(windows) {
        assert!(version.contains("Windows"), "version: {version}");
    } else {
        assert!(version.contains("Linux"), "version: {version}");
    }
    let disks = rt.member_get(system_info, "ИменаЛогическихДисков").unwrap();
    assert!(array_len(&rt, disks) > 0);

    let base = temp_dir("search");
    let base_text = base.to_string_lossy().to_string();
    let nested = base.join("nested");
    let created = format!("{}\0suffix", nested.to_string_lossy());
    let created_value = s(&mut rt, &created);
    rt.call_builtin("СоздатьКаталог", &[created_value])
        .expect("СоздатьКаталог NUL-safe");
    assert!(nested.is_dir());
    let nested_value = s(&mut rt, &nested.to_string_lossy());
    rt.call_builtin("СоздатьКаталог", &[nested_value])
        .expect("СоздатьКаталог existing directory");

    fs::write(nested.join("b.txt"), "b").unwrap();
    fs::write(nested.join("a.txt"), "a").unwrap();
    fs::write(nested.join("c.log"), "c").unwrap();

    let nested_noisy = s(&mut rt, &format!("{}\0tail", nested.to_string_lossy()));
    let mask_txt = s(&mut rt, "*.txt");
    let found = rt
        .call_builtin("НайтиФайлы", &[nested_noisy, mask_txt])
        .expect("НайтиФайлы NUL-safe");
    assert_eq!(type_name(&rt.heap, found), "Массив");
    let items = array_items(&rt, found);
    assert_eq!(items.len(), 2, "items: {items:?}");
    let mut names = Vec::new();
    for item in items {
        assert_eq!(type_name(&rt.heap, item), "Файл");
        names.push(member_text(&mut rt, item, "Имя"));
        let full = member_text(&mut rt, item, "ПолноеИмя");
        assert!(!full.contains('\0'));
        assert!(Path::new(&full).is_file());
    }
    assert_eq!(names, vec!["a.txt".to_string(), "b.txt".to_string()]);

    let exact_mask = s(&mut rt, "a.txt");
    let nested_dir_value = s(&mut rt, &nested.to_string_lossy());
    let exact = rt
        .call_builtin("НайтиФайлы", &[nested_dir_value, exact_mask])
        .unwrap();
    let exact_items = array_items(&rt, exact);
    assert_eq!(exact_items.len(), 1);
    assert_eq!(member_text(&mut rt, exact_items[0], "Имя"), "a.txt");

    let base_value = s(&mut rt, &base_text);
    let child_value = s(&mut rt, "child\0tail");
    let leaf_value = s(&mut rt, "leaf");
    let joined = rt
        .call_builtin("ОбъединитьПути", &[base_value, child_value, leaf_value])
        .unwrap();
    let joined_text = text_of(&rt, joined);
    assert!(!joined_text.contains('\0'));
    assert_eq!(
        joined_text,
        base.join("child").join("leaf").to_string_lossy()
    );

    let remove_base_value = s(&mut rt, &format!("{base_text}\0tail"));
    let removed = rt
        .call_builtin("УдалитьФайлы", &[remove_base_value])
        .unwrap();
    assert_eq!(removed.tag(), ValueTag::Undefined);
    assert!(!base.exists());

    let start = std::time::Instant::now();
    let paused = rt.call_builtin("Приостановить", &[Value::int(-5)]).unwrap();
    assert_eq!(paused.tag(), ValueTag::Undefined);
    assert!(start.elapsed() < std::time::Duration::from_millis(500));
    let paused_zero = rt.call_builtin("Приостановить", &[Value::int(0)]).unwrap();
    assert_eq!(paused_zero.tag(), ValueTag::Undefined);
    assert!(rt.call_builtin("Приостановить", &[]).is_err());

    let _ = fs::remove_dir_all(&base);
}

#[test]
fn file_and_text_reader_are_gc_leaves() {
    let mut rt = Runtime::new();
    let dir = temp_dir("gc_leaves");
    let file_path = dir.join("gc.txt");
    fs::write(&file_path, "data").unwrap();
    let gc_path = s(&mut rt, &file_path.to_string_lossy());
    let file_value = rt.new_object("Файл", &[gc_path]).unwrap();
    let gc_reader_path = s(&mut rt, &file_path.to_string_lossy());
    let reader_value = rt.new_object("ЧтениеТекста", &[gc_reader_path]).unwrap();

    rt.heap.collect(&[file_value, reader_value]);
    assert_eq!(
        rt.heap.live_count(),
        2,
        "File and TextReader must be leaves"
    );
    assert!(rt.heap.get(file_value.as_obj().unwrap()).is_ok());
    assert!(rt.heap.get(reader_value.as_obj().unwrap()).is_ok());

    rt.heap.collect(&[]);
    assert_eq!(rt.heap.live_count(), 0);
    assert!(rt.heap.get(file_value.as_obj().unwrap()).is_err());
    assert!(rt.heap.get(reader_value.as_obj().unwrap()).is_err());
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn file_constructor_rejects_non_string_and_wrong_arity() {
    let mut rt = Runtime::new();
    assert!(rt.new_object("Файл", &[Value::int(1)]).is_err());
    assert!(rt.new_object("Файл", &[]).is_err());
    assert!(rt.new_object("ЧтениеТекста", &[Value::int(1)]).is_err());
    assert!(rt.new_object("ЗаписьТекста", &[Value::int(1)]).is_err());
    let unopened_reader = rt
        .new_object("ЧтениеТекста", &[])
        .expect("no-arg reader is unopened, not a constructor error");
    assert!(rt.call_method(unopened_reader, "Прочитать", &[]).is_err());
    let unopened_writer = rt
        .new_object("ЗаписьТекста", &[])
        .expect("no-arg writer is unopened, not a constructor error");
    let value = s(&mut rt, "x");
    assert!(rt
        .call_method(unopened_writer, "Записать", &[value])
        .is_err());
}

#[test]
fn current_directory_program_directory_and_separator_globals() {
    let mut rt = Runtime::new();
    let original = std::env::current_dir().expect("current_dir");
    let _restore = CurrentDirRestore {
        path: original.clone(),
    };

    let separator = rt
        .call_builtin("ПолучитьРазделительПути", &[])
        .expect("ПолучитьРазделительПути");
    let separator_text = text_of(&rt, separator);
    assert_eq!(separator_text, std::path::MAIN_SEPARATOR.to_string());

    let current = rt
        .call_builtin("ТекущийКаталог", &[])
        .expect("ТекущийКаталог");
    let current_text = text_of(&rt, current);
    assert_eq!(
        current_text,
        trim_directory_separators(&original.to_string_lossy()),
        "ТекущийКаталог must omit a trailing separator"
    );

    let program = rt
        .call_builtin("КаталогПрограммы", &[])
        .expect("КаталогПрограммы");
    let program_text = text_of(&rt, program);
    let expected_program = std::env::current_exe()
        .expect("current_exe")
        .parent()
        .expect("executable parent")
        .to_path_buf();
    assert_eq!(
        program_text,
        trim_directory_separators(&expected_program.to_string_lossy()),
        "КаталогПрограммы must omit a trailing separator"
    );
    assert!(
        !program_text.ends_with(['\\', '/']) || Path::new(&program_text).parent().is_none(),
        "program directory unexpectedly has trailing separator: {program_text:?}"
    );

    let program_value = s(&mut rt, &program_text);
    let program_with_separator = s(&mut rt, &format!("{program_text}{separator_text}"));
    let plain = rt.new_object("Файл", &[program_value]).unwrap();
    let trailing = rt.new_object("Файл", &[program_with_separator]).unwrap();
    assert_eq!(
        member_text(&mut rt, plain, "Путь"),
        member_text(&mut rt, trailing, "Путь"),
        "trailing separator on directory path must not change Файл.Путь"
    );

    let base = temp_dir("chdir");
    let nested = base.join("nested");
    fs::create_dir_all(&nested).unwrap();
    let nested_with_nul = s(&mut rt, &format!("{}\0ignored", nested.to_string_lossy()));
    rt.call_builtin("УстановитьТекущийКаталог", &[nested_with_nul])
        .expect("УстановитьТекущийКаталог nested");
    let after_nested = rt
        .call_builtin("ТекущийКаталог", &[])
        .expect("ТекущийКаталог after nested");
    assert_eq!(
        text_of(&rt, after_nested),
        trim_directory_separators(&nested.to_string_lossy()),
        "current directory should reflect chdir and omit trailing separator"
    );

    let parent_relative = s(&mut rt, "..");
    rt.call_builtin("УстановитьТекущийКаталог", &[parent_relative])
        .expect("УстановитьТекущийКаталог ..");
    let after_parent = rt
        .call_builtin("ТекущийКаталог", &[])
        .expect("ТекущийКаталог after ..");
    assert_eq!(
        text_of(&rt, after_parent),
        trim_directory_separators(&base.to_string_lossy()),
        "УстановитьТекущийКаталог must resolve relative .."
    );

    let restore = s(
        &mut rt,
        &trim_directory_separators(&original.to_string_lossy()),
    );
    rt.call_builtin("УстановитьТекущийКаталог", &[restore])
        .expect("УстановитьТекущийКаталог restore");
    assert_eq!(std::env::current_dir().unwrap(), original);

    let missing = s(
        &mut rt,
        &base.join("definitely_missing_directory").to_string_lossy(),
    );
    assert!(
        rt.call_builtin("УстановитьТекущийКаталог", &[missing])
            .is_err(),
        "changing to a missing directory must raise"
    );
    assert!(rt.call_builtin("УстановитьТекущийКаталог", &[]).is_err());
    assert!(rt
        .call_builtin("УстановитьТекущийКаталог", &[Value::int(1)])
        .is_err());
    assert!(rt.call_builtin("ТекущийКаталог", &[Value::int(1)]).is_err());
    assert!(rt
        .call_builtin("КаталогПрограммы", &[Value::int(1)])
        .is_err());
    assert!(rt
        .call_builtin("ПолучитьРазделительПути", &[Value::int(1)])
        .is_err());

    let _ = fs::remove_dir_all(&base);
}

#[test]
fn date_constructor_parses_strings_formatted_roundtrip_and_components() {
    let mut rt = Runtime::new();
    let parse = |rt: &mut Runtime, text: &str| {
        let argument = s(rt, text);
        rt.call_builtin("Дата", &[argument])
            .unwrap_or_else(|error| panic!("Дата({text:?}): {error}"))
    };

    let compact = parse(&mut rt, "20240101120030");
    assert_eq!(compact.tag(), ValueTag::Date);
    assert_eq!(compact.as_date(), Some(1_704_110_430));
    assert_eq!(parse(&mut rt, "20240101").as_date(), Some(1_704_067_200));
    assert_eq!(
        parse(&mut rt, "202401011200").as_date(),
        Some(1_704_110_400)
    );
    assert_eq!(
        parse(&mut rt, "2024-01-01 12:00:30").as_date(),
        Some(1_704_110_430),
        "date string with separators"
    );
    assert_eq!(
        parse(
            &mut rt,
            "2024 год 01 месяц 01 число 12 часов 00 минут 30 секунд"
        )
        .as_date(),
        Some(1_704_110_430),
        "date literal style words"
    );
    assert_eq!(parse(&mut rt, "00000000000000").tag(), ValueTag::EmptyDate);
    assert_eq!(parse(&mut rt, "00000000").tag(), ValueTag::EmptyDate);

    let invalid = s(&mut rt, "not a date");
    assert!(rt.call_builtin("Дата", &[invalid]).is_err());

    let format = s(&mut rt, "ДФ=ггггММддЧЧммсс");
    let formatted = rt
        .call_builtin("Формат", &[compact, format])
        .expect("Формат date");
    let reparsed = rt
        .call_builtin("Дата", &[formatted])
        .expect("Дата(Формат(...))");
    assert_eq!(reparsed.as_date(), compact.as_date());

    let components = [
        Value::int(2024),
        Value::int(1),
        Value::int(1),
        Value::int(12),
        Value::int(0),
        Value::int(30),
    ];
    let from_components = rt.call_builtin("Дата", &components).unwrap();
    assert_eq!(from_components.as_date(), Some(1_704_110_430));
    let three = [Value::int(2024), Value::int(2), Value::int(1)];
    assert_eq!(
        rt.call_builtin("Дата", &three).unwrap().as_date(),
        Some(1_706_745_600)
    );
    let two = [Value::int(2024), Value::int(1)];
    assert!(rt.call_builtin("Дата", &two).is_err());
    let bad_month = [Value::int(2024), Value::int(13), Value::int(1)];
    assert!(rt.call_builtin("Дата", &bad_month).is_err());
    let wrong_type = s(&mut rt, "строка");
    assert!(rt
        .call_builtin("Дата", &[wrong_type, Value::int(1), Value::int(1)])
        .is_err());
    assert!(rt.call_builtin("Дата", &[]).is_err());

    let pass_through = rt.call_builtin("Дата", &[compact]).unwrap();
    assert_eq!(pass_through.as_date(), compact.as_date());
}

#[test]
fn file_object_time_metadata_updates_and_path_kind_globals() {
    let mut rt = Runtime::new();
    let dir = temp_dir("metadata_live");
    let file_path = dir.join("meta.txt");
    fs::write(&file_path, "abc").unwrap();
    let file_text = file_path.to_string_lossy().to_string();
    let noisy = s(&mut rt, &format!("{file_text}\0tail"));
    let file = rt.new_object("Файл", &[noisy]).unwrap();

    let old_time = UNIX_EPOCH + Duration::from_secs(946_684_800);
    let handle = fs::OpenOptions::new()
        .write(true)
        .open(&file_path)
        .expect("open for set_times");
    handle
        .set_times(fs::FileTimes::new().set_modified(old_time))
        .expect("set modified time");
    drop(handle);

    let modified = rt
        .call_method(file, "ПолучитьВремяИзменения", &[])
        .expect("ПолучитьВремяИзменения");
    assert_eq!(modified.tag(), ValueTag::Date);
    let utc_date = rt
        .call_builtin(
            "Дата",
            &[
                Value::int(2000),
                Value::int(1),
                Value::int(1),
                Value::int(0),
                Value::int(0),
                Value::int(0),
            ],
        )
        .expect("Дата(2000,1,1)");
    let expected_modified = rt
        .call_builtin("МестноеВремя", &[utc_date])
        .expect("МестноеВремя");
    assert_eq!(
        modified, expected_modified,
        "metadata timestamps must match local-naive МестноеВремя conversion"
    );
    assert_eq!(modified.as_date(), expected_modified.as_date());
    let created = rt
        .call_method(file, "ПолучитьВремяСоздания", &[])
        .expect("ПолучитьВремяСоздания");
    assert!(matches!(
        created.tag(),
        ValueTag::Date | ValueTag::EmptyDate | ValueTag::Undefined
    ));

    let writer_path = s(&mut rt, &file_text);
    let writer = rt.new_object("ЗаписьТекста", &[writer_path]).unwrap();
    let line = s(&mut rt, "data");
    rt.call_method(writer, "ЗаписатьСтроку", &[line]).unwrap();
    rt.call_method(writer, "Закрыть", &[]).unwrap();

    let modified_after = rt
        .call_method(file, "ПолучитьВремяИзменения", &[])
        .expect("ПолучитьВремяИзменения after write");
    assert!(
        modified_after.as_date().unwrap() > expected_modified.as_date().unwrap(),
        "modification time must update after write/open"
    );
    assert_eq!(
        rt.call_method(file, "Размер", &[]).unwrap().as_int(),
        Some(9),
        "size must reflect UTF-8 BOM plus written bytes with default CRLF"
    );

    let noisy_again = s(&mut rt, &format!("{file_text}\0tail"));
    assert!(rt
        .call_builtin("ЭтоФайл", &[noisy_again])
        .unwrap()
        .as_bool()
        .unwrap());
    let file_plain = s(&mut rt, &file_text);
    assert!(!rt
        .call_builtin("ЭтоКаталог", &[file_plain])
        .unwrap()
        .as_bool()
        .unwrap());
    let dir_text = dir.to_string_lossy().to_string();
    let dir_noisy = s(&mut rt, &format!("{dir_text}\0tail"));
    assert!(!rt
        .call_builtin("ЭтоФайл", &[dir_noisy])
        .unwrap()
        .as_bool()
        .unwrap());
    let dir_plain = s(&mut rt, &dir_text);
    assert!(rt
        .call_builtin("ЭтоКаталог", &[dir_plain])
        .unwrap()
        .as_bool()
        .unwrap());
    let missing_text = dir.join("missing.txt").to_string_lossy().to_string();
    let missing = s(&mut rt, &missing_text);
    assert!(!rt
        .call_builtin("ЭтоФайл", &[missing])
        .unwrap()
        .as_bool()
        .unwrap());
    let missing_again = s(&mut rt, &missing_text);
    assert!(!rt
        .call_builtin("ЭтоКаталог", &[missing_again])
        .unwrap()
        .as_bool()
        .unwrap());
    assert!(rt.call_builtin("ЭтоФайл", &[Value::int(1)]).is_err());
    assert!(rt.call_builtin("ЭтоКаталог", &[Value::int(1)]).is_err());
    assert!(rt.call_builtin("ЭтоФайл", &[]).is_err());
    assert!(rt.call_builtin("ЭтоКаталог", &[]).is_err());

    let _ = fs::remove_dir_all(&dir);
}
