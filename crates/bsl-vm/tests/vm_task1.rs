mod common;

use bsl_runtime::{type_name, value_to_string, Heap, HostObject, RuntimeError, Value};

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
    for function in ["ПроверитьТипы", "ПроверитьСценарий", "ПроверитьУник"]
    {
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
    Если ОписаниеОшибки() = "" И Инфо.Описание = "" И ТипЗнч(Инфо) = Тип("ИнформацияОбОшибке") Тогда
        Возврат 1;
    Иначе
        Возврат 0;
    КонецЕсли;
КонецФункции
"#;

#[test]
fn error_info_functions_read_current_caught_exception() {
    let files = [("main.os", ERROR_INFO_SOURCE)];
    let caught = run_export_text(&files, "main", "ОписаниеПойманной", vec![]).unwrap();
    assert!(caught.starts_with("{Модуль"), "caught: {caught:?}");
    assert!(caught.contains("Ошибка в строке:"), "caught: {caught:?}");
    assert!(caught.contains("бум}"), "caught: {caught:?}");
    assert!(
        !caught.contains("ВызватьИсключение"),
        "short description must not contain source snippet: {caught:?}"
    );
    let division = run_export_text(&files, "main", "ОписаниеДеления", vec![]).unwrap();
    assert!(
        division.contains("Деление на ноль"),
        "unexpected description: {division}"
    );

    let (mut vm, result) = run_export_vm(&files, "main", "ИнформацияПойманной", vec![]);
    let info = result.unwrap();
    assert_eq!(type_name(&vm.runtime().heap, info), "ИнформацияОбОшибке");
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
    assert_eq!(type_name(&vm.runtime().heap, info), "ИнформацияОбОшибке");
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
    let nested = run_export_text(&files, "main", "ОшибкаВОбработчике", vec![]).unwrap();
    assert!(nested.starts_with("{Модуль"), "nested: {nested:?}");
    assert!(nested.contains("Ошибка в строке:"), "nested: {nested:?}");
    assert!(nested.contains("новая}"), "nested: {nested:?}");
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
    let course = vm.runtime_mut().alloc_array(vec![Value::int(55)]);
    vm.runtime_mut().set_named_global("курс", course);
    vm.runtime_mut().heap.set_gc_stress(true);

    let direction = vm.call_export("main", "ГраницыПоиска", vec![]).unwrap();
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
    let host = vm
        .runtime_mut()
        .add_host(Box::new(VmRootHost { root: root_text }));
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

const STRUCTURED_ERROR_SOURCE: &str = r#"
Процедура Бросить(Текст)
    ВызватьИсключение Текст;
КонецПроцедуры

Функция ОписаниеПойманной() Экспорт
    Попытка
        Бросить("тест-тест-тест");
    Исключение
        Возврат ОписаниеОшибки();
    КонецПопытки;
КонецФункции

Функция ПодробноПойманной() Экспорт
    Попытка
        Бросить("тест-тест-тест");
    Исключение
        Возврат ПодробноеПредставлениеОшибки(ИнформацияОбОшибке());
    КонецПопытки;
КонецФункции

Функция КраткоПойманной() Экспорт
    Попытка
        Бросить("тест-тест-тест");
    Исключение
        Возврат КраткоеПредставлениеОшибки(ИнформацияОбОшибке());
    КонецПопытки;
КонецФункции

Функция ОписаниеИзИнформации() Экспорт
    Попытка
        Бросить("тест-тест-тест");
    Исключение
        Возврат ИнформацияОбОшибке().Описание;
    КонецПопытки;
КонецФункции

Функция ПричинаПроброса() Экспорт
    Попытка
        Бросить("тест-тест-тест");
    Исключение
        Оригинал = ИнформацияОбОшибке();
    КонецПопытки;
    Попытка
        ВызватьИсключение Оригинал;
    Исключение
        Новая = ИнформацияОбОшибке();
        Если Новая.Причина = Оригинал И ТипЗнч(Новая.Причина) = Тип("ИнформацияОбОшибке") Тогда
            Возврат "идентична:" + Строка(Новая.Причина.Описание);
        Иначе
            Возврат "различна";
        КонецЕсли;
    КонецПопытки;
    Возврат "нет";
КонецФункции

Функция ПричинаКонструктора() Экспорт
    Попытка
        Бросить("тест-тест-тест");
    Исключение
        Оригинал = ИнформацияОбОшибке();
    КонецПопытки;
    Объект = Новый ИнформацияОбОшибке("Я новая ошибка", Новый Массив, Оригинал);
    Попытка
        ВызватьИсключение Объект;
    Исключение
        Пойманная = ИнформацияОбОшибке();
        Если Пойманная = Объект И Пойманная.Причина = Оригинал Тогда
            Возврат Пойманная.Описание;
        Иначе
            Возврат "нет";
        КонецЕсли;
    КонецПопытки;
    Возврат "нет";
КонецФункции

Функция Заполненность() Экспорт
    Попытка
        ВызватьИсключение "бум";
    Исключение
        Возврат ?(ЗначениеЗаполнено(ИнформацияОбОшибке()), 1, 0);
    КонецПопытки;
КонецФункции

Функция КороткаяОшибка() Экспорт
    Попытка
        Х = 1 / 0;
    Исключение
        Возврат ОписаниеОшибки() + "|" + ИнформацияОбОшибке().Описание;
    КонецПопытки;
КонецФункции
"#;

#[test]
fn explicit_raise_creates_located_error_info_with_cause_and_short_runtime_errors() {
    let files = [("main.os", STRUCTURED_ERROR_SOURCE)];

    let rich = run_export_text(&files, "main", "ОписаниеПойманной", vec![]).unwrap();
    assert!(rich.starts_with("{Модуль"), "rich: {rich:?}");
    assert!(rich.contains("Ошибка в строке:"), "rich: {rich:?}");
    assert!(rich.contains("тест-тест-тест}"), "rich: {rich:?}");
    assert!(
        !rich.contains("ВызватьИсключение"),
        "rich description must not include source snippet: {rich:?}"
    );

    let detailed = run_export_text(&files, "main", "ПодробноПойманной", vec![]).unwrap();
    assert!(detailed.starts_with("{Модуль"), "detailed: {detailed:?}");
    assert!(
        detailed.contains("Ошибка в строке:"),
        "detailed: {detailed:?}"
    );
    assert!(
        detailed.contains("тест-тест-тест}"),
        "detailed: {detailed:?}"
    );
    assert!(
        detailed.contains("ВызватьИсключение"),
        "detailed description must include the source line: {detailed:?}"
    );

    assert_eq!(
        run_export_text(&files, "main", "КраткоПойманной", vec![]).unwrap(),
        "тест-тест-тест"
    );
    assert_eq!(
        run_export_text(&files, "main", "ОписаниеИзИнформации", vec![]).unwrap(),
        "тест-тест-тест"
    );
    assert_eq!(
        run_export_text(&files, "main", "ПричинаПроброса", vec![]).unwrap(),
        "идентична:тест-тест-тест"
    );
    assert_eq!(
        run_export_text(&files, "main", "ПричинаКонструктора", vec![]).unwrap(),
        "Я новая ошибка"
    );
    assert_eq!(
        run_export(&files, "main", "Заполненность", vec![])
            .unwrap()
            .as_int(),
        Some(1)
    );
    assert_eq!(
        run_export_text(&files, "main", "КороткаяОшибка", vec![]).unwrap(),
        "Деление на ноль|Деление на ноль"
    );
}
