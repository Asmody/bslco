mod common;

use bsl_runtime::{
    type_name, value_to_string, Heap, HostObject, RuntimeError, Value,
};

use common::{build_vm, run_export, run_export_text, run_export_vm};

const DYNAMIC_BYREF_SOURCE: &str = r#"
Процедура Установить(Х)
    Х = 7;
КонецПроцедуры
Функция ПолучитьЗначение(Знач Х)
    Возврат Х;
КонецФункции
Функция ТестДинамическаяСсылка() Экспорт
    А = Новый Массив;
    А.Добавить(1);
    С = Новый Структура;
    С.Вставить("Метод", Установить);
    С.Метод(А[0]);
    Возврат А[0];
КонецФункции
Функция ТестДинамическийЗнач() Экспорт
    С = Новый Структура;
    С.Вставить("Метод", ПолучитьЗначение);
    Х = 41;
    Возврат С.Метод(Х);
КонецФункции
Функция ТестДинамическийВстроенный() Экспорт
    С = Новый Структура;
    С.Вставить("Функция", Строка);
    Х = 42;
    Возврат С.Функция(Х);
КонецФункции
Функция ТестДинамическийЛокальный() Экспорт
    С = Новый Структура;
    С.Вставить("Метод", Установить);
    Х = 1;
    С.Метод(Х);
    Возврат Х;
КонецФункции
Функция ТестДинамическийЧлен() Экспорт
    Объект = Новый Структура;
    Объект.Вставить("Поле", 1);
    С = Новый Структура;
    С.Вставить("Метод", Установить);
    С.Метод(Объект.Поле);
    Возврат Объект.Поле;
КонецФункции
Функция ТестСвойствоВыводПараметр() Экспорт
    С = Новый Структура;
    С.Вставить("Ключ", 42);
    Значение = Неопределено;
    Найдено = С.Свойство("Ключ", Значение);
    Если Найдено И Значение = 42 Тогда
        Возврат 1;
    Иначе
        Возврат 0;
    КонецЕсли;
КонецФункции
Функция ТестСвойствоНетКлюча() Экспорт
    С = Новый Структура;
    Значение = 5;
    Найдено = С.Свойство("Нет", Значение);
    Если Не Найдено И Значение = Неопределено Тогда
        Возврат 1;
    Иначе
        Возврат 0;
    КонецЕсли;
КонецФункции
"#;

#[test]
fn dynamic_calls_pass_refs_and_dereference_by_value_and_out_params() {
    let files = [("main.os", DYNAMIC_BYREF_SOURCE)];
    assert_eq!(
        run_export(&files, "main", "ТестДинамическаяСсылка", vec![])
            .unwrap()
            .as_int(),
        Some(7)
    );
    assert_eq!(
        run_export(&files, "main", "ТестДинамическийЗнач", vec![])
            .unwrap()
            .as_int(),
        Some(41)
    );
    assert_eq!(
        run_export_text(&files, "main", "ТестДинамическийВстроенный", vec![]).unwrap(),
        "42"
    );
    assert_eq!(
        run_export(&files, "main", "ТестДинамическийЛокальный", vec![])
            .unwrap()
            .as_int(),
        Some(7)
    );
    assert_eq!(
        run_export(&files, "main", "ТестДинамическийЧлен", vec![])
            .unwrap()
            .as_int(),
        Some(7)
    );
    assert_eq!(
        run_export(&files, "main", "ТестСвойствоВыводПараметр", vec![])
            .unwrap()
            .as_int(),
        Some(1)
    );
    assert_eq!(
        run_export(&files, "main", "ТестСвойствоНетКлюча", vec![])
            .unwrap()
            .as_int(),
        Some(1)
    );
}

const TYPE_VALUES_SOURCE: &str = r#"
Функция ПроверитьТипы() Экспорт
    Если ТипЗнч(1) = Тип("Число")
        И ТипЗнч("x") = Тип("String")
        И ТипЗнч(Истина) = Тип("Булево")
        И Тип("Дата") = Тип("Date")
        И Тип("Неопределено") = Тип("Undefined")
        И Строка(ТипЗнч(Ложь)) = "Булево" Тогда
        Возврат 1;
    Иначе
        Возврат 0;
    КонецЕсли;
КонецФункции
Функция ПроверитьСценарий() Экспорт
    С = ЗагрузитьСценарийИзСтроки("Перем Привет;");
    Если ТипЗнч(С) = Тип("Сценарий") Тогда
        Возврат 1;
    Иначе
        Возврат 0;
    КонецЕсли;
КонецФункции
Функция ПроверитьУник() Экспорт
    А = Новый УникальныйИдентификатор;
    Б = Новый УникальныйИдентификатор;
    Если А <> Б И ТипЗнч(А) = Тип("УникальныйИдентификатор") Тогда
        Возврат 1;
    Иначе
        Возврат 0;
    КонецЕсли;
КонецФункции
"#;

#[test]
fn vm_type_values_aliases_script_and_uuid() {
    let files = [("main.os", TYPE_VALUES_SOURCE)];
    for function in ["ПроверитьТипы", "ПроверитьСценарий", "ПроверитьУник"] {
        let value = run_export(&files, "main", function, vec![]).unwrap();
        assert_eq!(value.as_int(), Some(1), "{function}");
    }
}

const ERROR_INFO_SOURCE: &str = r#"
Функция ОписаниеПойманной() Экспорт
    Результат = "";
    Попытка
        ВызватьИсключение "бум";
    Исключение
        Результат = ОписаниеОшибки();
    КонецПопытки;
    Возврат Результат;
КонецФункции
Функция ОписаниеДеления() Экспорт
    Попытка
        Х = 1 / 0;
    Исключение
        Возврат ОписаниеОшибки();
    КонецПопытки;
    Возврат "";
КонецФункции
Функция ИнформацияПойманной() Экспорт
    Попытка
        ВызватьИсключение "бум";
    Исключение
        Возврат ИнформацияОбОшибке();
    КонецПопытки;
    Возврат Неопределено;
КонецФункции
Функция ИнформацияВне() Экспорт
    Инфо = ИнформацияОбОшибке();
    Если ОписаниеОшибки() = "" И Инфо.Описание = "" И ТипЗнч(Инфо) = Тип("Структура") Тогда
        Возврат 1;
    Иначе
        Возврат 0;
    КонецЕсли;
КонецФункции
"#;

#[test]
fn error_info_functions_read_current_caught_exception() {
    let files = [("main.os", ERROR_INFO_SOURCE)];
    assert_eq!(
        run_export_text(&files, "main", "ОписаниеПойманной", vec![]).unwrap(),
        "бум"
    );
    let division = run_export_text(&files, "main", "ОписаниеДеления", vec![]).unwrap();
    assert!(
        division.contains("Деление на ноль"),
        "unexpected description: {division}"
    );

    let (mut vm, result) = run_export_vm(&files, "main", "ИнформацияПойманной", vec![]);
    let info = result.unwrap();
    assert_eq!(type_name(&vm.runtime().heap, info), "Структура");
    let description = vm.runtime_mut().member_get(info, "Описание").unwrap();
    assert_eq!(
        value_to_string(&vm.runtime().heap, description).unwrap(),
        "бум"
    );
    assert_eq!(
        run_export(&files, "main", "ИнформацияВне", vec![])
            .unwrap()
            .as_int(),
        Some(1)
    );
}

const POST_CATCH_SOURCE: &str = r#"
Функция ОписаниеПослеПопытки() Экспорт
    Попытка
        ВызватьИсключение "первая";
    Исключение
    КонецПопытки;
    Возврат ОписаниеОшибки();
КонецФункции
Функция ИнформацияПослеПопытки() Экспорт
    Попытка
        ВызватьИсключение "первая";
    Исключение
    КонецПопытки;
    Возврат ИнформацияОбОшибке();
КонецФункции
Функция НетПовтора() Экспорт
    Попытка
        Попытка
            ВызватьИсключение "первая";
        Исключение
        КонецПопытки;
        Попытка
            ВызватьИсключение;
        Исключение
            Возврат ОписаниеОшибки();
        КонецПопытки;
    Исключение
        Возврат "внешний";
    КонецПопытки;
    Возврат "нет";
КонецФункции
Функция ПрерватьИзОбработчика() Экспорт
    Для Сч = 1 По 1 Цикл
        Попытка
            ВызватьИсключение "первая";
        Исключение
            Прервать;
        КонецПопытки;
    КонецЦикла;
    Возврат ОписаниеОшибки();
КонецФункции
Функция ПерейтиИзОбработчика() Экспорт
    Попытка
        ВызватьИсключение "первая";
    Исключение
        Перейти ~После;
    КонецПопытки;
    ~После:
    Возврат ОписаниеОшибки();
КонецФункции
Функция ОшибкаВОбработчике() Экспорт
    Попытка
        Попытка
            ВызватьИсключение "внутренняя";
        Исключение
            ВызватьИсключение "новая";
        КонецПопытки;
    Исключение
        Возврат ОписаниеОшибки();
    КонецПопытки;
    Возврат "";
КонецФункции
Функция ПослеОшибкиВОбработчике() Экспорт
    Попытка
        Попытка
            ВызватьИсключение "внутренняя";
        Исключение
            ВызватьИсключение "новая";
        КонецПопытки;
    Исключение
    КонецПопытки;
    Возврат ОписаниеОшибки();
КонецФункции
"#;

#[test]
fn caught_exception_is_cleared_on_normal_handler_exit() {
    let files = [("main.os", POST_CATCH_SOURCE)];
    assert_eq!(
        run_export_text(&files, "main", "ОписаниеПослеПопытки", vec![]).unwrap(),
        ""
    );
    let (mut vm, result) = run_export_vm(&files, "main", "ИнформацияПослеПопытки", vec![]);
    let info = result.unwrap();
    assert_eq!(type_name(&vm.runtime().heap, info), "Структура");
    let description = vm.runtime_mut().member_get(info, "Описание").unwrap();
    assert_eq!(
        value_to_string(&vm.runtime().heap, description).unwrap(),
        ""
    );
    assert_eq!(
        run_export_text(&files, "main", "НетПовтора", vec![]).unwrap(),
        ""
    );
    assert_eq!(
        run_export_text(&files, "main", "ПрерватьИзОбработчика", vec![]).unwrap(),
        ""
    );
    assert_eq!(
        run_export_text(&files, "main", "ПерейтиИзОбработчика", vec![]).unwrap(),
        ""
    );
    assert_eq!(
        run_export_text(&files, "main", "ОшибкаВОбработчике", vec![]).unwrap(),
        "новая"
    );
    assert_eq!(
        run_export_text(&files, "main", "ПослеОшибкиВОбработчике", vec![]).unwrap(),
        ""
    );
}

const NAMED_GLOBAL_SOURCE: &str = r#"
Функция ПрочитатьГлобал() Экспорт
    Возврат Курс[0];
КонецФункции
Функция ГраницыПоиска() Экспорт
    Возврат НаправлениеПоиска.СНачала * 10 + НаправлениеПоиска.СКонца;
КонецФункции
"#;

#[test]
fn vm_reads_named_globals_and_roots_them_during_gc() {
    let files = [("main.os", NAMED_GLOBAL_SOURCE)];
    let mut vm = build_vm(&files);
    vm.runtime_mut().install_standard_globals();
    let course = vm.runtime_mut().alloc_array(vec![Value::int(55)]);
    vm.runtime_mut().set_named_global("курс", course);
    vm.runtime_mut().heap.set_gc_stress(true);

    let direction = vm
        .call_export("main", "ГраницыПоиска", vec![])
        .unwrap();
    assert_eq!(direction.as_int(), Some(1));
    let value = vm.call_export("main", "ПрочитатьГлобал", vec![]).unwrap();
    assert_eq!(value.as_int(), Some(55));
    assert!(vm.runtime().heap.collections() > 0);
}

struct VmRootHost {
    root: Value,
}

impl HostObject for VmRootHost {
    fn type_name(&self) -> &str {
        "КорневойХост"
    }

    fn get_member(&mut self, _heap: &mut Heap, _name: &str) -> Option<Value> {
        None
    }

    fn set_member(
        &mut self,
        _heap: &mut Heap,
        name: &str,
        _value: Value,
    ) -> Result<(), RuntimeError> {
        Err(RuntimeError::UnknownMember(name.to_string()))
    }

    fn call_method(
        &mut self,
        _heap: &mut Heap,
        name: &str,
        _args: &[Value],
    ) -> Result<Value, RuntimeError> {
        if name.to_lowercase() == "получить" {
            Ok(self.root)
        } else {
            Err(RuntimeError::Host(format!("Неизвестный метод {name}")))
        }
    }

    fn roots(&self, out: &mut Vec<Value>) {
        out.push(self.root);
    }
}

struct VmSpawnedHost;

impl HostObject for VmSpawnedHost {
    fn type_name(&self) -> &str {
        "Порождённый"
    }

    fn get_member(&mut self, _heap: &mut Heap, _name: &str) -> Option<Value> {
        None
    }

    fn set_member(
        &mut self,
        _heap: &mut Heap,
        name: &str,
        _value: Value,
    ) -> Result<(), RuntimeError> {
        Err(RuntimeError::UnknownMember(name.to_string()))
    }

    fn call_method(
        &mut self,
        _heap: &mut Heap,
        name: &str,
        _args: &[Value],
    ) -> Result<Value, RuntimeError> {
        if name.to_lowercase() == "значение" {
            Ok(Value::int(99))
        } else {
            Err(RuntimeError::Host(format!("Неизвестный метод {name}")))
        }
    }
}

struct VmSpawningHost {
    pending: Option<Box<dyn HostObject>>,
}

impl HostObject for VmSpawningHost {
    fn type_name(&self) -> &str {
        "Породитель"
    }

    fn get_member(&mut self, _heap: &mut Heap, _name: &str) -> Option<Value> {
        None
    }

    fn set_member(
        &mut self,
        _heap: &mut Heap,
        name: &str,
        _value: Value,
    ) -> Result<(), RuntimeError> {
        Err(RuntimeError::UnknownMember(name.to_string()))
    }

    fn call_method(
        &mut self,
        _heap: &mut Heap,
        name: &str,
        _args: &[Value],
    ) -> Result<Value, RuntimeError> {
        if name.to_lowercase() == "породить" {
            self.pending = Some(Box::new(VmSpawnedHost));
            Ok(Value::undefined())
        } else {
            Err(RuntimeError::Host(format!("Неизвестный метод {name}")))
        }
    }

    fn take_spawned_host(&mut self) -> Option<Box<dyn HostObject>> {
        self.pending.take()
    }
}

const HOST_HOOKS_SOURCE: &str = r#"
Функция ПолучитьКорень(Знач Х) Экспорт
    Возврат Х.Получить();
КонецФункции
Функция ПородитьИЗначение(Знач Х) Экспорт
    Возврат Х.Породить().Значение();
КонецФункции
"#;

#[test]
fn vm_roots_host_objects_and_returns_spawned_hosts() {
    let files = [("main.os", HOST_HOOKS_SOURCE)];
    let mut vm = build_vm(&files);
    let root_text = vm.runtime_mut().alloc_string("корень");
    let host = vm.runtime_mut().add_host(Box::new(VmRootHost { root: root_text }));
    vm.runtime_mut().heap.set_gc_stress(true);

    let returned = vm
        .call_export("main", "ПолучитьКорень", vec![host])
        .unwrap();
    assert_eq!(
        value_to_string(&vm.runtime().heap, returned).unwrap(),
        "корень"
    );
    assert!(vm.runtime().heap.get(root_text.heap_obj().unwrap()).is_ok());
    assert!(vm.runtime().heap.collections() >= 1);

    let spawner = vm
        .runtime_mut()
        .add_host(Box::new(VmSpawningHost { pending: None }));
    let spawned_result = vm
        .call_export("main", "ПородитьИЗначение", vec![spawner])
        .unwrap();
    assert_eq!(spawned_result.as_int(), Some(99));
    assert_eq!(vm.runtime().host_type_name(2), Some("Порождённый"));
}
