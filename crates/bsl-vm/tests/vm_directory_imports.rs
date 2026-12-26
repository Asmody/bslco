mod common;

use std::collections::HashMap;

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
    assert_eq!(program.modules.len(), 4);
    let dynamic_module_id = program
        .module_by_name("Тест")
        .expect("dynamic test module");
    let module_id = program.module_by_name("Модуль").expect("imported module");
    let other_id = program.module_by_name("Другой").expect("other module");
    assert_eq!(other_id, 1);
    assert_eq!(module_id, 2);
    assert_eq!(dynamic_module_id, 3);
    assert_eq!(program.modules[module_id as usize].name, "Модуль");
    assert_eq!(program.modules[other_id as usize].name, "Другой");
    let dynamic_module = program
        .module(dynamic_module_id)
        .expect("dynamic module metadata");
    let expected_objects: HashMap<String, u32> = [
        ("другой".to_string(), other_id),
        ("модуль".to_string(), module_id),
    ]
    .into_iter()
    .collect();
    assert_eq!(dynamic_module.module_objects, expected_objects);
    let _ = std::fs::remove_dir_all(&dir);
}
