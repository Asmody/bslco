mod common;

use common::build_vm_keep;

#[test]
fn manifest_library_modules_classes_and_dynamic_ambient_refs_work() {
    let files = [
        (
            "main.os",
            "#Использовать \"lib\"\n\
             Функция Тест() Экспорт\n\
                 Модуль.Установить(10);\n\
                 А = Новый Класс(3);\n\
                 Б = Новый Класс(4);\n\
                 Модуль.Значение = Модуль.Значение + 1;\n\
                 Возврат Модуль.Значение + А.Сумма() + Б.Сумма() + А.Поле;\n\
             КонецФункции\n\
             Функция Динамический() Экспорт\n\
                 С = ЗагрузитьСценарий(\"dyn.os\");\n\
                 Возврат С.Ответ();\n\
             КонецФункции",
        ),
        (
            "lib/lib.config",
            "<package-def>\
             <module name=\"Модуль\" file=\"mod.os\"/>\
             <class name=\"Класс\" file=\"cls.os\"/>\
             </package-def>",
        ),
        (
            "lib/mod.os",
            "Перем Значение Экспорт;\n\
             Процедура Установить(Н) Экспорт\n\
                 Значение = Н;\n\
             КонецПроцедуры\n\
             Значение = 1;",
        ),
        (
            "lib/cls.os",
            "Перем Поле Экспорт;\n\
             Перем Метка;\n\
             Процедура ПриСозданииОбъекта(Н)\n\
                 Сообщить(\"ctor:\" + Метка);\n\
                 Поле = Н;\n\
                 Метка = \"готово\";\n\
             КонецПроцедуры\n\
             Функция Сумма() Экспорт\n\
                 Возврат Поле * 2 + ?(Метка = \"готово\", 100, 0);\n\
             КонецФункции\n\
             Метка = \"база\";",
        ),
        (
            "dyn.os",
            "Функция Ответ() Экспорт\n\
                 Возврат Модуль.Значение + 1;\n\
             КонецФункции",
        ),
    ];
    let (mut vm, dir) = build_vm_keep(&files);
    vm.set_search_paths(vec![dir.clone()]);

    let result = vm.call_export("main", "Тест", vec![]).expect("Тест");
    assert_eq!(result.as_int(), Some(228));
    assert_eq!(vm.runtime().output(), "ctor:база\nctor:база\n");

    // The dynamically loaded script sees the already initialized static
    // library module (`Значение = 11`), not a fresh copy.
    let dynamic = vm
        .call_export("main", "Динамический", vec![])
        .expect("Динамический");
    assert_eq!(dynamic.as_int(), Some(12));

    let _ = std::fs::remove_dir_all(&dir);
}
