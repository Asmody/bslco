use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use bsl_conformance::{compile_file, standard_registry, CompileError};
use bsl_ir::{BytecodeCallTarget, BytecodeInstr};
use bsl_vm::{compile_source_module, VmExportKind, VmProgram};

static NEXT_DIR: AtomicUsize = AtomicUsize::new(0);

fn temp_dir(name: &str) -> PathBuf {
    let id = NEXT_DIR.fetch_add(1, Ordering::SeqCst);
    let mut path = std::env::temp_dir();
    path.push(format!(
        "bslco_conformance_{name}_{}_{id}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&path);
    fs::create_dir_all(&path).unwrap();
    path
}

fn write_script(dir: &Path, name: &str, content: &str) -> PathBuf {
    let path = dir.join(name);
    fs::write(&path, content).unwrap();
    path
}

fn compile_script(name: &str, content: &str) -> (VmProgram, PathBuf) {
    let dir = temp_dir(name);
    let path = write_script(&dir, "main.os", content);
    let program = compile_file(&path).expect("compile_file should succeed");
    (program, path)
}

fn diagnostics_for(error: CompileError) -> (&'static str, Vec<bsl_syntax::Diagnostic>) {
    match error {
        CompileError::Diagnostics { stage, diagnostics } => (stage, diagnostics),
        other => panic!("expected Diagnostics, got {other:?}"),
    }
}

#[test]
fn compiles_module_with_collection_usage() {
    let script = r#"Перем Г;
Процедура Тест() Экспорт
    А = Новый Массив;
    А.Добавить("ok");
КонецПроцедуры
"#;
    let (program, path) = compile_script("collection", script);
    assert_eq!(program.modules.len(), 1);
    let module = &program.modules[0];
    assert_eq!(module.name, "main");
    let export = module
        .exports
        .iter()
        .find(|export| export.name == "Тест")
        .expect("export Тест should exist");
    assert_eq!(export.kind, VmExportKind::Method);
    assert!(module.bytecode.functions.iter().any(|f| f.name == "Тест"));
    let _ = fs::remove_dir_all(path.parent().unwrap());
}

#[test]
fn standard_registry_declares_types_and_builtins() {
    let registry = standard_registry();

    for (name, alias) in [
        ("Массив", "Array"),
        ("Структура", "Structure"),
        ("Соответствие", "Map"),
    ] {
        let ty = registry
            .find_type(name)
            .unwrap_or_else(|| panic!("type {name} should be registered"));
        assert!(ty.constructible, "type {name} should be constructible");
        assert!(
            ty.aliases.iter().any(|a| a == alias),
            "type {name} should have alias {alias}"
        );
        assert!(registry.find_type(alias).is_some());
    }

    for name in ["ТипЗнч", "Строка", "Число", "СтрДлина"] {
        let function = registry
            .find_global_function(name)
            .unwrap_or_else(|| panic!("global function {name} should be registered"));
        assert!(function.is_function, "global {name} should be a function");
        assert_eq!(function.params.len(), 1, "global {name} arity");
        assert!(
            function.params[0].by_value,
            "global {name} parameter should be by value"
        );
    }
}

#[test]
fn builtin_call_with_variable_argument_targets_global() {
    let script = r#"Функция Тест(Знач Х) Экспорт
    Возврат Строка(Х);
КонецФункции
"#;
    let (program, path) = compile_script("builtin", script);
    let registry = standard_registry();
    let expected = registry
        .find_global_function("Строка")
        .expect("Строка global")
        .id;

    let mut found = false;
    for function in &program.modules[0].bytecode.functions {
        for op in &function.ops {
            if let BytecodeInstr::Call { target, .. } = &op.instr {
                if let BytecodeCallTarget::Global { id, name } = target {
                    if name.as_ref() == "Строка" {
                        assert_eq!(*id, expected, "global function id");
                        found = true;
                    }
                }
            }
        }
    }
    assert!(found, "expected a Global call target for Строка");
    let _ = fs::remove_dir_all(path.parent().unwrap());
}

#[test]
fn unknown_type_identifier_is_deferred_to_runtime_resolution() {
    let dir = temp_dir("unknown_type");
    let path = write_script(
        &dir,
        "main.os",
        "Процедура П()\n    А = Новый НеизвестныйТип;\nКонецПроцедуры\n",
    );
    let program = compile_file(&path).expect("unknown New type should compile");
    assert_eq!(program.modules.len(), 1);
    let mut found = false;
    for function in &program.modules[0].bytecode.functions {
        for op in &function.ops {
            if let BytecodeInstr::New { type_ref, .. } = &op.instr {
                if matches!(
                    type_ref,
                    bsl_ir::BytecodeNewType::Unresolved { name } if name.as_ref() == "НеизвестныйТип"
                ) {
                    found = true;
                }
            }
        }
    }
    assert!(found, "expected unresolved New for НеизвестныйТип");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn parse_error_reports_module_diagnostics() {
    let dir = temp_dir("parse_error");
    let path = write_script(
        &dir,
        "main.os",
        "Процедура П()\n    А = ;\nКонецПроцедуры\n",
    );
    let error = compile_file(&path).expect_err("parse error should fail");
    let (stage, diagnostics) = diagnostics_for(error);
    assert_eq!(stage, "module");
    assert!(!diagnostics.is_empty());
    assert!(
        diagnostics.iter().all(|d| d.code.starts_with("parse.")),
        "expected parse diagnostics, got {:?}",
        diagnostics
    );
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn missing_import_reports_module_diagnostics() {
    let dir = temp_dir("missing_import");
    let path = write_script(&dir, "main.os", "#Использовать nonexistent\n");
    let error = compile_file(&path).expect_err("missing import should fail");
    let (stage, diagnostics) = diagnostics_for(error);
    assert_eq!(stage, "module");
    assert!(
        diagnostics.iter().any(|d| d.code == "mod.import_not_found"),
        "expected mod.import_not_found, got {:?}",
        diagnostics
    );
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn missing_file_reports_io_error() {
    let dir = temp_dir("missing_file");
    let path = dir.join("does_not_exist.os");
    match compile_file(&path) {
        Err(CompileError::Io(_)) => {}
        other => panic!("expected Io error, got {other:?}"),
    }
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn compile_is_deterministic() {
    let script = r#"Функция Тест(Знач Х) Экспорт
    Возврат Строка(Х);
КонецФункции
"#;
    let dir = temp_dir("deterministic");
    let path = write_script(&dir, "main.os", script);
    let first = compile_file(&path).expect("first compile");
    let second = compile_file(&path).expect("second compile");
    assert_eq!(first, second);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn standard_registry_covers_m3_matrix() {
    let registry = standard_registry();

    let types: &[(&str, &[&str])] = &[
        ("Массив", &["Array"]),
        ("Структура", &["Structure"]),
        ("Соответствие", &["Map"]),
        ("ФиксированныйМассив", &[]),
        ("ФиксированнаяСтруктура", &[]),
        ("ФиксированноеСоответствие", &[]),
        ("УникальныйИдентификатор", &[]),
        ("ЧтениеJSON", &[]),
        ("ЗаписьJSON", &[]),
        ("Файл", &[]),
        ("СписокЗначений", &[]),
        ("ЭлементСпискаЗначений", &[]),
        ("ОписаниеТипов", &[]),
        ("КвалификаторыЧисла", &[]),
        ("КвалификаторыСтроки", &[]),
        ("КвалификаторыДаты", &[]),
        ("ЗаписьXML", &[]),
        ("ТаблицаЗначений", &[]),
        ("ДеревоЗначений", &[]),
        ("Рефлектор", &["Reflector"]),
        ("ЗаписьТекста", &["TextWriter"]),
        ("ЧтениеТекста", &["TextReader"]),
        ("СистемнаяИнформация", &["SystemInfo"]),
        ("ПотокВПамяти", &["MemoryStream"]),
        ("ДвоичныеДанные", &["BinaryData"]),
        ("ЗаписьДанных", &["DataWriter"]),
        ("ТекстовыйДокумент", &["TextDocument"]),
        ("РегулярноеВыражение", &["Regex"]),
        ("КоллекцияСовпаденийРегулярногоВыражения", &[]),
        ("СовпадениеРегулярногоВыражения", &[]),
        ("КоллекцияГруппРегулярногоВыражения", &[]),
        ("ГруппаРегулярногоВыражения", &[]),
        ("ИнформацияОбОшибке", &[]),
        (
            "HTTPСоединение",
            &["HttpСоединение", "HTTPConnection", "HttpConnection"],
        ),
        ("HTTPЗапрос", &["HttpЗапрос", "HTTPRequest", "HttpRequest"]),
        ("HTTPОтвет", &["HttpОтвет", "HTTPResponse", "HttpResponse"]),
    ];
    for (name, aliases) in types.iter().copied() {
        for candidate in std::iter::once(name).chain(aliases.iter().copied()) {
            let ty = registry
                .find_type(candidate)
                .unwrap_or_else(|| panic!("type {candidate} should be registered"));
            assert_eq!(ty.name, name, "type {candidate} canonical name");
            assert!(ty.constructible, "type {name} should be constructible");
        }
    }

    for name in [
        "НаправлениеПоиска",
        "НаправлениеСортировки",
        "Ожидаем",
        "ЧастиДаты",
        "Символы",
        "Chars",
        "ДопустимыйЗнак",
        "ДопустимаяДлина",
        "СпособКодированияСтроки",
        "ИспользованиеByteOrderMark",
        "ПростоПеречисление",
        "КодировкаТекста",
        "ПозицияВПотоке",
        "ФорматДатыJSON",
        "ФоновыеЗадания",
        "BackgroundJobs",
    ] {
        assert!(
            registry.find_global_property(name).is_some(),
            "global property {name} should be registered"
        );
    }

    let functions: &[(&str, &[&str], usize, usize)] = &[
        ("ТипЗнч", &[], 1, 0),
        ("Строка", &[], 1, 0),
        ("Число", &[], 1, 0),
        ("СтрДлина", &[], 1, 0),
        ("Тип", &[], 1, 0),
        ("ЗагрузитьСценарийИзСтроки", &[], 1, 0),
        ("ЗаполнитьЗначенияСвойств", &[], 2, 2),
        ("ОписаниеОшибки", &[], 0, 0),
        ("ИнформацияОбОшибке", &[], 0, 0),
        ("КраткоеПредставлениеОшибки", &[], 1, 0),
        ("ПобитовоеИ", &[], 2, 0),
        ("ПобитовоеИНе", &[], 2, 0),
        ("ПобитовоеИли", &[], 2, 0),
        ("ПобитовоеИсключительноеИли", &[], 2, 0),
        ("ПобитовыйСдвигВлево", &[], 2, 0),
        ("ПобитовыйСдвигВправо", &[], 2, 0),
        ("УстановитьБит", &[], 3, 0),
        ("ПроверитьБит", &[], 2, 0),
        ("ПроверитьПоБитовойМаске", &[], 2, 0),
        ("СтрНачинаетсяС", &["StrStartsWith"], 2, 0),
        ("СтрЗаканчиваетсяНа", &["StrEndsWith"], 2, 0),
        ("СтрРазделить", &["StrSplit"], 2, 1),
        ("СтрШаблон", &[], 1, 10),
        ("СтрСоединить", &[], 1, 1),
        ("СтрНайти", &[], 2, 3),
        ("Найти", &[], 2, 1),
        ("СтрЧислоВхождений", &["StrOccurrenceCount"], 2, 0),
        ("СтрЧислоСтрок", &["StrLineCount"], 1, 0),
        ("СтрПолучитьСтроку", &["StrGetLine"], 2, 0),
        ("Сред", &[], 3, 0),
        ("Лев", &["Left"], 2, 0),
        ("СтрЗаменить", &[], 3, 0),
        ("Вычислить", &["Eval"], 1, 0),
        ("Сообщить", &[], 1, 1),
        ("НСтр", &[], 1, 1),
        ("ПрочитатьJSON", &[], 1, 3),
        ("ПрочитатьДатуJSON", &[], 1, 1),
        ("ЗаписатьJSON", &[], 2, 0),
        ("XMLСтрока", &[], 1, 0),
        ("XMLЗначение", &[], 2, 0),
        ("КодироватьСтроку", &[], 2, 0),
        ("РаскодироватьСтроку", &[], 2, 0),
        ("ПодключитьСценарий", &[], 2, 0),
        ("ЗагрузитьСценарий", &[], 1, 0),
        ("ТекущийСценарий", &[], 0, 0),
        ("СтартовыйСценарий", &["EntryScript"], 0, 0),
        ("ПодробноеПредставлениеОшибки", &[], 1, 0),
        ("ОбъединитьПути", &[], 2, 2),
        ("СокрЛП", &[], 1, 0),
        ("Формат", &[], 1, 1),
        ("КодСимвола", &[], 1, 1),
        ("ТекущаяДата", &[], 0, 0),
        ("ТекущаяУниверсальнаяДата", &[], 0, 0),
        ("ТекущаяУниверсальнаяДатаВМиллисекундах", &[], 0, 0),
        ("МестноеВремя", &[], 1, 1),
        ("УниверсальноеВремя", &[], 1, 1),
        ("Год", &[], 1, 0),
        ("Месяц", &[], 1, 0),
        ("День", &[], 1, 0),
        ("Час", &[], 1, 0),
        ("Минута", &[], 1, 0),
        ("Секунда", &[], 1, 0),
        ("Цел", &[], 1, 0),
        ("Дата", &[], 1, 5),
        ("ТекущийКаталог", &[], 0, 0),
        ("УстановитьТекущийКаталог", &[], 1, 0),
        ("КаталогПрограммы", &[], 0, 0),
        ("ПолучитьРазделительПути", &[], 0, 0),
        ("ЭтоФайл", &[], 1, 0),
        ("ЭтоКаталог", &[], 1, 0),
        ("ПолучитьИмяВременногоФайла", &[], 0, 1),
        ("УдалитьФайлы", &["DeleteFiles"], 1, 1),
        ("КаталогВременныхФайлов", &[], 0, 0),
        ("СоздатьКаталог", &[], 1, 0),
        ("НайтиФайлы", &["FindFiles"], 1, 2),
        ("ПолучитьМаскуВсеФайлы", &["GetAllFilesMask"], 0, 0),
        ("КопироватьФайл", &["CopyFile"], 2, 0),
        ("ПереместитьФайл", &["MoveFile"], 2, 0),
        ("ПолучитьПеременнуюСреды", &["GetEnvironmentVariable"], 1, 0),
        (
            "ПолучитьДвоичныеДанныеИзСтроки",
            &["GetBinaryDataFromString"],
            1,
            2,
        ),
        (
            "ПолучитьСтрокуИзДвоичныхДанных",
            &["GetStringFromBinaryData"],
            1,
            1,
        ),
        ("Символ", &["Char"], 1, 0),
        ("Прав", &["Right"], 2, 0),
        ("ЗначениеЗаполнено", &[], 1, 0),
        ("Приостановить", &[], 1, 0),
        ("ПодключитьВнешнююКомпоненту", &[], 1, 0),
        ("ПустаяСтрока", &[], 1, 0),
        ("ВРег", &["Upper"], 1, 0),
        ("НРег", &["Lower"], 1, 0),
        ("Base64Строка", &["Base64String"], 1, 0),
        ("Base64Значение", &["Base64Value"], 1, 0),
        ("Окр", &["Round"], 1, 2),
        ("Log", &[], 1, 0),
        ("Log10", &[], 1, 0),
        ("Sin", &[], 1, 0),
        ("Cos", &[], 1, 0),
        ("Tan", &[], 1, 0),
        ("ASin", &[], 1, 0),
        ("ACos", &[], 1, 0),
        ("ATan", &[], 1, 0),
        ("Exp", &[], 1, 0),
        ("Pow", &[], 2, 0),
        ("Мин", &["Min"], 1, 0),
        ("Макс", &["Max"], 1, 0),
    ];
    for (name, aliases, required, optional) in functions.iter().copied() {
        let function = registry
            .find_global_function(name)
            .unwrap_or_else(|| panic!("global function {name} should be registered"));
        assert_eq!(function.name, name, "global function canonical name");
        assert!(function.is_function, "global {name} should be a function");
        assert_eq!(
            function.params.len(),
            required + optional,
            "global {name} arity"
        );
        for (index, param) in function.params.iter().enumerate() {
            assert!(
                param.by_value,
                "global {name} param {index} should be by value"
            );
            assert_eq!(
                param.optional,
                index >= required,
                "global {name} param {index} optionality"
            );
        }
        for alias in aliases.iter().copied() {
            let found = registry
                .find_global_function(alias)
                .unwrap_or_else(|| panic!("global alias {alias} for {name} should resolve"));
            assert_eq!(found.id, function.id, "global alias {alias} target");
        }
    }
}

#[test]
fn standard_registry_accepts_stream_and_encoding_members_in_source() {
    let script = r#"Процедура Тест()
    Кодировка = КодировкаТекста.UTF8;
    Позиция = ПозицияВПотоке.Начало;
    Поток = Новый ПотокВПамяти;
    Данные = Новый ДвоичныеДанные("data.bin");
    Запись = Новый ЗаписьДанных(Поток, "UTF-8");
КонецПроцедуры
"#;
    let (program, path) = compile_script("stream_members", script);
    assert_eq!(program.modules.len(), 1);
    let _ = fs::remove_dir_all(path.parent().unwrap());
}

#[test]
fn standard_registry_accepts_regex_types_and_case_globals_in_source() {
    let script = r#"Процедура Тест()
    Р = Новый РегулярноеВыражение("(\d)");
    С = Р.Совпадает(ВРег("a"));
    Н = НРег("A");
КонецПроцедуры
"#;
    let (program, path) = compile_script("regex_members", script);
    assert_eq!(program.modules.len(), 1);
    let _ = fs::remove_dir_all(path.parent().unwrap());
}

#[test]
fn standard_registry_accepts_text_document_and_base64_source() {
    let script = r#"Процедура Тест()
    ТД = Новый ТекстовыйДокумент;
    ТД.ДобавитьСтроку("строка");
    Текст = ТД.ПолучитьТекст();
    Файл = ТД.ИспользуемоеИмяФайла;
    СтрокаBase64 = Base64Строка(Новый ДвоичныеДанные("data.bin"));
    Данные = Base64Значение(СтрокаBase64);
КонецПроцедуры
"#;
    let (program, path) = compile_script("text_document_members", script);
    assert_eq!(program.modules.len(), 1);
    let _ = fs::remove_dir_all(path.parent().unwrap());
}

#[test]
fn standard_registry_accepts_xml_fill_and_url_source() {
    let script = r#"Процедура Тест()
    Стр = XMLСтрока(Истина);
    Длина = XMLЗначение(Тип("ДопустимаяДлина"), "Fixed");
    Эталон = ДопустимаяДлина.Фиксированная;
    Код = КодироватьСтроку("a b", СпособКодированияСтроки.КодировкаURL);
    Декод = РаскодироватьСтроку(Код, СпособКодированияСтроки.URLВКодировкеURL);
    Приемник = Новый Структура("А");
    Источник = Новый Структура("А", 1);
    ЗаполнитьЗначенияСвойств(Приемник, Источник, "А", "Несуществующее");
    BOM = ИспользованиеByteOrderMark.Использовать;
КонецПроцедуры
"#;
    let (program, path) = compile_script("xml_fill_url_members", script);
    assert_eq!(program.modules.len(), 1);
    let _ = fs::remove_dir_all(path.parent().unwrap());
}

#[test]
fn shared_source_pipeline_handles_implicit_module_vars_across_entry_points() {
    let source = "Процедура Тест()\n    Значение = 2;\nКонецПроцедуры\nЗначение = 1;\n";
    let registry = standard_registry();
    let shared = compile_source_module(source, "snippet", &registry)
        .expect("shared source pipeline should compile implicit module vars");
    assert_eq!(shared.modules.len(), 1);
    assert_eq!(shared.entry, 0);
    assert!(shared.modules[0].exports.is_empty());

    let program = bsl_conformance::compile_source(source)
        .expect("conformance compile_source should use shared pipeline");
    assert_eq!(program.modules.len(), 1);
    assert_eq!(
        shared.modules[0].bytecode.functions.len(),
        program.modules[0].bytecode.functions.len()
    );
    bsl_conformance::validate_source(source).expect("conformance validate_source");
    bsl_vm::validate_source_module(source, "snippet", &registry)
        .expect("shared validate_source_module");

    let invalid = "Процедура Сломанная(";
    let shared_error = compile_source_module(invalid, "snippet", &registry)
        .expect_err("invalid source must fail shared pipeline");
    assert!(matches!(
        shared_error,
        bsl_vm::SourceCompileError::Diagnostics { stage: "parse", .. }
    ));
    let conformance_error = bsl_conformance::compile_source(invalid)
        .expect_err("invalid source must fail conformance compile_source");
    assert!(
        conformance_error
            .to_string()
            .contains("Ошибки на этапе 'parse'"),
        "unexpected error: {conformance_error}"
    );
}

#[test]
fn iterator_directive_missing_next_reports_binder_diagnostic() {
    let dir = temp_dir("iterator_missing_next");
    let path = write_script(
        &dir,
        "main.os",
        "#Итератор\nПроцедура Привет()\nКонецПроцедуры\n",
    );
    let error = compile_file(&path).expect_err("iterator module without Следующий must fail");
    let (stage, diagnostics) = diagnostics_for(error);
    assert_eq!(stage, "bind");
    let matching: Vec<_> = diagnostics
        .iter()
        .filter(|diagnostic| diagnostic.code == "sem.iterator_missing_next")
        .collect();
    assert_eq!(matching.len(), 1, "diagnostics: {diagnostics:?}");
    assert_eq!(
        matching[0].message,
        "Обязательный метод Следующий отсутствует"
    );
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn validate_source_reports_iterator_diagnostic_without_execution() {
    let error = bsl_conformance::validate_source("#Итератор\nПроцедура Привет()\nКонецПроцедуры\n")
        .expect_err("iterator module without Следующий must be invalid");
    let (stage, diagnostics) = diagnostics_for(error);
    assert_eq!(stage, "bind");
    assert!(
        diagnostics
            .iter()
            .any(|diagnostic| diagnostic.code == "sem.iterator_missing_next"
                && diagnostic
                    .message
                    .contains("Обязательный метод Следующий отсутствует")),
        "diagnostics: {diagnostics:?}"
    );

    bsl_conformance::validate_source(
        "#Итератор\nФункция Следующий()\n    Возврат Ложь;\nКонецФункции\n",
    )
    .expect("iterator module with Следующий should validate");
    bsl_conformance::validate_source("#Обходимое\nФункция Количество() Экспорт\nКонецФункции\n")
        .expect("traversable module should validate");
    bsl_conformance::validate_source("Процедура Привет() КонецПроцедуры\n")
        .expect("plain module should validate");
}

#[test]
fn validate_source_reports_parse_diagnostics() {
    let error = bsl_conformance::validate_source("Процедура Сломанная(")
        .expect_err("broken source must be invalid");
    let (stage, diagnostics) = diagnostics_for(error);
    assert_eq!(stage, "parse");
    assert!(!diagnostics.is_empty());
}

#[test]
fn compile_file_air_shares_pipeline_with_compile_file() {
    use bsl_conformance::compile_file_air;
    use bsl_ir::{encode_module, optimize_module};
    use bsl_vm::VmProgram;

    let dir = temp_dir("air_parity");
    write_script(
        &dir,
        "lib.os",
        "Перем Значение Экспорт;\n\
         Функция Плюс(Знач А = 1) Экспорт\n\
             Возврат Значение + А;\n\
         КонецФункции\n",
    );
    let main_path = write_script(
        &dir,
        "main.os",
        "#Использовать lib\n\
         Перем Значение;\n\
         Процедура Тест() Экспорт\n\
             Значение = lib.Плюс(2);\n\
         КонецПроцедуры\n\
         Значение = 5;\n",
    );

    let program = compile_file(&main_path).expect("compile_file");
    let (linked, modules) = compile_file_air(&main_path).expect("compile_file_air");

    assert_eq!(linked.modules.len(), program.modules.len());
    assert_eq!(modules.len(), program.modules.len());
    for (index, module) in modules.iter().enumerate() {
        assert_eq!(
            module.module_id,
            Some(index as u32),
            "module id at index {index}"
        );
        assert_eq!(module.name, program.modules[index].name);
        assert_eq!(
            optimize_module(module),
            *module,
            "compile_file_air must return optimized AIR for module {index}"
        );
    }

    // Encoding the public AIR modules through the shared bytecode builder must
    // reproduce exactly the modules produced by compile_file (same order,
    // symbols, globals, functions, ops, handlers).
    let bytecodes: Vec<_> = modules
        .iter()
        .map(|module| encode_module(module).expect("encode optimized AIR module"))
        .collect();
    let rebuilt = VmProgram::from_linked(&linked, bytecodes).expect("VmProgram::from_linked");
    assert_eq!(rebuilt.modules.len(), program.modules.len());
    for (index, (rebuilt_module, compiled_module)) in rebuilt
        .modules
        .iter()
        .zip(program.modules.iter())
        .enumerate()
    {
        assert_eq!(rebuilt_module.name, compiled_module.name, "module {index}");
        assert_eq!(
            rebuilt_module.bytecode, compiled_module.bytecode,
            "module {index}"
        );
        assert_eq!(
            rebuilt_module.exports, compiled_module.exports,
            "module {index}"
        );
        assert_eq!(
            rebuilt_module.symbol_functions, compiled_module.symbol_functions,
            "module {index}"
        );
        assert_eq!(
            rebuilt_module.global_symbols, compiled_module.global_symbols,
            "module {index}"
        );
        assert_eq!(
            rebuilt_module.module_objects, compiled_module.module_objects,
            "module {index}"
        );
        assert!(
            compiled_module.source_text.is_some(),
            "module {index} retains source text"
        );
    }
    assert_eq!(rebuilt.module_paths.len(), program.module_paths.len());
    for (index, source) in program.modules.iter().enumerate() {
        assert!(
            source
                .source_text
                .as_deref()
                .is_some_and(|text| !text.is_empty()),
            "module {index} source text"
        );
    }

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn compile_file_air_reports_same_diagnostics_as_compile_file() {
    use bsl_conformance::compile_file_air;

    let dir = temp_dir("air_diagnostics");
    let path = write_script(
        &dir,
        "main.os",
        "Процедура Тест() Экспорт\n    НеизвестнаяФункция();\n    НеизвестнаяВторая();\nКонецПроцедуры\n",
    );
    let program_error = compile_file(&path).expect_err("compile_file must fail");
    let air_error = compile_file_air(&path).expect_err("compile_file_air must fail");
    let (program_stage, program_diagnostics) = diagnostics_for(program_error);
    let (air_stage, air_diagnostics) = diagnostics_for(air_error);
    assert_eq!(air_stage, program_stage);
    assert!(!program_diagnostics.is_empty());
    let program_pairs: Vec<_> = program_diagnostics
        .iter()
        .map(|d| (d.code, d.message.as_str()))
        .collect();
    let air_pairs: Vec<_> = air_diagnostics
        .iter()
        .map(|d| (d.code, d.message.as_str()))
        .collect();
    assert_eq!(air_pairs, program_pairs);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn compile_file_air_with_sources_returns_aligned_sources_and_paths() {
    use bsl_conformance::{compile_file_air_with_paths, compile_file_air_with_sources};

    let dir = temp_dir("air_sources");
    write_script(&dir, "lib.os", "Перем Значение Экспорт;\nЗначение = 1;\n");
    let main_path = write_script(
        &dir,
        "main.os",
        "#Использовать lib\nПерем З;\nЗ = lib.Значение;\n",
    );
    let (linked, modules, paths, entry_module, sources) =
        compile_file_air_with_sources(&main_path).expect("compile_file_air_with_sources");
    assert_eq!(modules.len(), linked.modules.len());
    assert_eq!(paths.len(), modules.len());
    assert_eq!(sources.len(), modules.len());
    assert_eq!(entry_module, 1, "imports load before the entry module");
    assert!(sources[0]
        .as_deref()
        .is_some_and(|source| source.contains("Значение Экспорт")));
    assert!(sources[1]
        .as_deref()
        .is_some_and(|source| source.contains("lib.Значение")));

    let (plain_linked, plain_modules, plain_paths, plain_entry) =
        compile_file_air_with_paths(&main_path).expect("compile_file_air_with_paths");
    assert_eq!(plain_linked.modules.len(), linked.modules.len());
    assert_eq!(plain_modules.len(), modules.len());
    assert_eq!(plain_paths, paths);
    assert_eq!(plain_entry, entry_module);
    let _ = fs::remove_dir_all(&dir);
}
