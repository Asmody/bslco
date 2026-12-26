mod common;

use common::build_vm_keep;

#[test]
fn directory_import_module_object_is_callable_at_runtime() {
    let files = [
        (
            "main.os",
            "#Использовать \"libs\"\n\
             Функция Тест() Экспорт\n\
                 Возврат Модуль.Тест();\n\
             КонецФункции",
        ),
        (
            "libs/Модуль.os",
            "Функция Тест() Экспорт\n\
                 Возврат 7;\n\
             КонецФункции",
        ),
        (
            "libs/Другой.os",
            "Функция Другой() Экспорт\n\
                 Возврат 9;\n\
             КонецФункции",
        ),
    ];
    let (mut vm, dir) = build_vm_keep(&files);
    let result = vm
        .call_export("main", "Тест", vec![])
        .expect("directory import call");
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(result.as_int(), Some(7));
}

#[test]
fn dynamic_remap_shifts_module_objects_ids() {
    let files = [
        (
            "main.os",
            "Функция Загрузить() Экспорт\n\
                 С = ЗагрузитьСценарий(\"dyn/Тесты/Тест.os\");\n\
                 Возврат С.Тест();\n\
             КонецФункции",
        ),
        (
            "dyn/Тесты/Тест.os",
            "#Использовать \"..\"\n\
             Функция Тест() Экспорт\n\
                 Возврат Модуль.Тест();\n\
             КонецФункции",
        ),
        (
            "dyn/Модули/Модуль.os",
            "Функция Тест() Экспорт\n\
                 Возврат 5;\n\
             КонецФункции",
        ),
        (
            "dyn/Модули/Другой.os",
            "Функция Другой() Экспорт\n\
                 Возврат 6;\n\
             КонецФункции",
        ),
    ];
    let (mut vm, dir) = build_vm_keep(&files);
    vm.set_search_paths(vec![dir.clone()]);
    let result = vm
        .call_export("main", "Загрузить", vec![])
        .expect("dynamic directory import");
    assert_eq!(result.as_int(), Some(5));
    let program = vm.program();
    let dynamic_module_id = program
        .module_by_name("Тест")
        .expect("dynamic test module");
    let module_id = program.module_by_name("Модуль").expect("imported module");
    let other_id = program.module_by_name("Другой").expect("other module");
    let dynamic_module = program
        .module(dynamic_module_id)
        .expect("dynamic module metadata");
    assert!(module_id > 0);
    assert_eq!(dynamic_module.module_objects.get("модуль"), Some(&module_id));
    assert_eq!(dynamic_module.module_objects.get("другой"), Some(&other_id));
    assert_eq!(
        dynamic_module.module_objects.get("модуль").copied(),
        Some(module_id)
    );
    let _ = std::fs::remove_dir_all(&dir);
}
