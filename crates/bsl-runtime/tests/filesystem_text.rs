use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use bsl_runtime::{type_name, value_to_string, HeapObject, Runtime, Value, ValueTag};

static NEXT_DIR: AtomicUsize = AtomicUsize::new(0);

fn temp_dir(name: &str) -> PathBuf {
    let id = NEXT_DIR.fetch_add(1, Ordering::SeqCst);
    let mut path = std::env::temp_dir();
    path.push(format!(
        "bslc_filesystem_text_{name}_{}_{id}",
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
    assert_eq!(
        member_text(&mut rt, file, "Путь"),
        with_trailing_sep(&dir)
    );
    assert_eq!(member_text(&mut rt, file, "Каталог"), dir.to_string_lossy());

    assert!(rt.call_method(file, "Существует", &[]).unwrap().as_bool().unwrap());
    assert!(rt.call_method(file, "ЭтоФайл", &[]).unwrap().as_bool().unwrap());
    assert!(!rt.call_method(file, "ЭтоКаталог", &[]).unwrap().as_bool().unwrap());
    let size = rt.call_method(file, "Размер", &[]).unwrap();
    assert_eq!(size.as_int(), Some(5));

    let delete_path = s(&mut rt, &format!("{file_text}\0more"));
    rt.call_builtin("УдалитьФайлы", &[delete_path])
        .expect("УдалитьФайлы with NUL suffix");
    assert!(!file_path.exists());
    assert!(!rt.call_method(file, "Существует", &[]).unwrap().as_bool().unwrap());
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
    assert!(rt.call_method(dir_file, "Существует", &[]).unwrap().as_bool().unwrap());
    assert!(rt.call_method(dir_file, "ЭтоКаталог", &[]).unwrap().as_bool().unwrap());
    assert!(!rt.call_method(dir_file, "ЭтоФайл", &[]).unwrap().as_bool().unwrap());
    assert_eq!(rt.call_method(dir_file, "Размер", &[]).unwrap().as_int(), Some(0));
    assert_eq!(member_text(&mut rt, dir_file, "Имя"), "made");
    let modified = rt.call_method(dir_file, "ПолучитьВремяИзменения", &[]).unwrap();
    assert_eq!(modified.tag(), ValueTag::Date);
    let created = rt.call_method(dir_file, "ПолучитьВремяСоздания", &[]).unwrap();
    assert!(matches!(created.tag(), ValueTag::Date | ValueTag::EmptyDate));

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
    assert!(!rt.call_method(empty, "Существует", &[]).unwrap().as_bool().unwrap());

    let relative_path = s(&mut rt, "ЧтоТоГдеТо");
    let relative = rt.new_object("Файл", &[relative_path]).unwrap();
    assert_eq!(member_text(&mut rt, relative, "Путь"), "");
    assert_eq!(member_text(&mut rt, relative, "Каталог"), "");
    assert_eq!(member_text(&mut rt, relative, "Имя"), "ЧтоТоГдеТо");
    assert_eq!(member_text(&mut rt, relative, "ИмяБезРасширения"), "ЧтоТоГдеТо");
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
    assert_eq!(member_text(&mut rt, plain, "Имя"), dir.file_name().unwrap().to_string_lossy());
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

    let encoding = rt.global_property("КодировкаТекста").expect("КодировкаТекста");
    let utf8 = rt.member_get(encoding, "UTF8NoBOM").expect("UTF8NoBOM");
    let ansi = rt.member_get(encoding, "ANSI").expect("ANSI");
    assert_eq!(text_of(&rt, utf8), "UTF8NoBOM");
    assert_eq!(text_of(&rt, ansi), "ANSI");
    assert_eq!(type_name(&rt.heap, utf8), "КодировкаТекста");

    let ignored = s(&mut rt, "игнорируется");
    let noisy_path_value = s(&mut rt, &noisy_path);
    let writer = rt
        .new_object("ЗаписьТекста", &[noisy_path_value, utf8, ignored])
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
        "Приветмир\n".as_bytes(),
        "UTF-8 without BOM"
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
    assert_eq!(fs::read_to_string(&file_path).unwrap(), "снова\n");

    let reader_path = s(&mut rt, &noisy_path);
    let reader = rt
        .new_object("ЧтениеТекста", &[reader_path, ansi])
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
    assert_eq!(call_text(&mut rt, empty_reader, "Прочитать", &[]), "");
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
    assert!(rt.call_builtin("Символ", &[Value::int(-1)]).is_err());
    assert!(rt.call_builtin("Символ", &[]).is_err());

    let privet = s(&mut rt, "Привет");
    let right = rt
        .call_builtin("Прав", &[privet, Value::int(3)])
        .unwrap();
    assert_eq!(text_of(&rt, right), "вет");
    let whole = rt
        .call_builtin("Прав", &[privet, Value::int(99)])
        .unwrap();
    assert_eq!(text_of(&rt, whole), "Привет");
    let empty = rt
        .call_builtin("Прав", &[privet, Value::int(0)])
        .unwrap();
    assert_eq!(text_of(&rt, empty), "");
    let negative = rt
        .call_builtin("Прав", &[privet, Value::int(-2)])
        .unwrap();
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

    let temp_catalog = rt
        .call_builtin("КаталогВременныхФайлов", &[])
        .unwrap();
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
        assert!(!Path::new(name).exists(), "temp name must not create file: {name}");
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
    assert_eq!(array_len(&rt, disks), 0);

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
    assert_eq!(joined_text, base.join("child").join("leaf").to_string_lossy());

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
    assert_eq!(rt.heap.live_count(), 2, "File and TextReader must be leaves");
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
    assert!(rt.new_object("ЧтениеТекста", &[]).is_err());
    assert!(rt.new_object("ЧтениеТекста", &[Value::int(1)]).is_err());
    assert!(rt.new_object("ЗаписьТекста", &[]).is_err());
    assert!(rt.new_object("ЗаписьТекста", &[Value::int(1)]).is_err());
}
