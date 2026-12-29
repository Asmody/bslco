use std::sync::OnceLock;

use bsl_semantics::{ContextRegistry, ParamInfo};

/// Returns the cached standard BSL context registry used by the conformance
/// pipeline (built once per process, then cloned).
pub fn standard_registry() -> ContextRegistry {
    static REGISTRY: OnceLock<ContextRegistry> = OnceLock::new();
    REGISTRY.get_or_init(build_standard_registry).clone()
}

/// Builds the standard BSL context registry used by the conformance pipeline.
///
/// Builtin global functions declare their parameters as by-value so the binder
/// does not emit by-reference argument modes for variable arguments.
fn build_standard_registry() -> ContextRegistry {
    let mut registry = ContextRegistry::new();

    for (name, aliases) in [
        ("Массив", &["Array"][..]),
        ("Структура", &["Structure"][..]),
        ("Соответствие", &["Map"][..]),
        ("КлючИЗначение", &["KeyValue"][..]),
        ("ФиксированныйМассив", &[][..]),
        ("ФиксированнаяСтруктура", &[][..]),
        ("ФиксированноеСоответствие", &[][..]),
        ("УникальныйИдентификатор", &[][..]),
        ("ЧтениеJSON", &[][..]),
        ("ЗаписьJSON", &[][..]),
        ("ПараметрыЗаписиJSON", &[][..]),
        ("Файл", &[][..]),
        ("СписокЗначений", &[][..]),
        ("ЭлементСпискаЗначений", &[][..]),
        ("ОписаниеТипов", &[][..]),
        ("КвалификаторыЧисла", &[][..]),
        ("КвалификаторыСтроки", &[][..]),
        ("КвалификаторыДаты", &[][..]),
        ("КвалификаторыДвоичныхДанных", &[][..]),
        ("ЗаписьXML", &[][..]),
        ("ЧтениеXML", &[][..]),
        ("Действие", &["Action"][..]),
        ("ГенераторСлучайныхЧисел", &[][..]),
        ("Процесс", &["Process"][..]),
        ("Поток", &["Stream"][..]),
        ("Консоль", &["Console"][..]),
        ("НажатиеКлавиши", &["KeyPress"][..]),
        ("ЦветКонсоли", &["ConsoleColor"][..]),
        ("ИнформацияОДиске", &["DriveInfo"][..]),
        ("ИнтернетПрокси", &["InternetProxy"][..]),
        ("ПараметрыЧтенияXML", &[][..]),
        ("КонтекстПространствИменXML", &[][..]),
        ("ПараметрыЗаписиXML", &[][..]),
        ("ТаблицаЗначений", &[][..]),
        ("ДеревоЗначений", &[][..]),
        ("Рефлектор", &["Reflector"][..]),
        ("ЗаписьТекста", &["TextWriter"][..]),
        ("ЧтениеТекста", &["TextReader"][..]),
        ("СистемнаяИнформация", &["SystemInfo"][..]),
        ("ПотокВПамяти", &["MemoryStream"][..]),
        ("ФайловыйПоток", &["FileStream"][..]),
        ("ФайловыеПотоки", &["FileStreams"][..]),
        ("ЧтениеДанных", &["DataReader"][..]),
        ("ХешированиеДанных", &["HashingData"][..]),
        ("ДвоичныеДанные", &["BinaryData"][..]),
        ("БуферДвоичныхДанных", &["BinaryBuffer"][..]),
        ("ЗаписьДанных", &["DataWriter"][..]),
        ("ТекстовыйДокумент", &["TextDocument"][..]),
        ("РегулярноеВыражение", &["Regex"][..]),
        ("КоллекцияСовпаденийРегулярногоВыражения", &[][..]),
        ("СовпадениеРегулярногоВыражения", &[][..]),
        ("КоллекцияГруппРегулярногоВыражения", &[][..]),
        ("ГруппаРегулярногоВыражения", &[][..]),
        (
            "РезультатПоискаПоРегулярномуВыражению",
            &[
                "ResultOfSearchByRegularExpression",
                "SearchResultByRegularExpression",
            ][..],
        ),
        (
            "ГруппаРезультатаПоискаПоРегулярномуВыражению",
            &["ResultOfSearchByRegularExpressionGroup"][..],
        ),
        ("ИнформацияОбОшибке", &[][..]),
        (
            "HTTPСоединение",
            &[
                "HttpСоединение",
                "HTTPConnection",
                "HttpConnection",
            ][..],
        ),
        (
            "HTTPЗапрос",
            &["HttpЗапрос", "HTTPRequest", "HttpRequest"][..],
        ),
        (
            "HTTPОтвет",
            &["HttpОтвет", "HTTPResponse", "HttpResponse"][..],
        ),
    ] {
        registry.register_type(name, aliases, true);
    }

    for name in [
        "НаправлениеПоиска",
        "НаправлениеСортировки",
        "Ожидаем",
        "ЧастиДаты",
        "ДопустимыйЗнак",
        "ДопустимаяДлина",
        "СпособКодированияСтроки",
        "ИспользованиеByteOrderMark",
        "ПростоПеречисление",
        "КодировкаТекста",
        "ПозицияВПотоке",
        "ФорматДатыJSON",
        "ВариантЗаписиДатыJSON",
        "ПереносСтрокJSON",
        "ЭкранированиеСимволовJSON",
        "ТипЗначенияJSON",
        "ПорядокБайтов",
        "РежимОткрытияФайла",
        "ДоступКФайлу",
        "ФайловыеПотоки",
        "ХешФункция",
        "СтатусСообщения",
        "ТипУзлаXML",
        "ПробельныеСимволыXML",
        "ТипПроверкиXML",
        "РасположениеПеременнойСреды",
        "ЦветКонсоли",
        "ТипПлатформы",
        "СпециальнаяПапка",
    ] {
        registry.register_global_property(name, &[]);
    }
    registry.register_global_property("Символы", &["Chars"]);
    registry.register_global_property("АргументыКоманднойСтроки", &[]);
    registry.register_global_property("Консоль", &["Console"]);
    registry.register_global_property("ФоновыеЗадания", &["BackgroundJobs"]);

    registry.register_global_function(
        "Мин",
        &["Min"],
        vec![ParamInfo::required("Аргумент1").by_value().variadic()],
        true,
    );
    registry.register_global_function(
        "Макс",
        &["Max"],
        vec![ParamInfo::required("Аргумент1").by_value().variadic()],
        true,
    );



    let mut register = |name: &str, aliases: &[&str], required: usize, optional: usize| {
        let mut params = Vec::with_capacity(required + optional);
        for index in 0..required {
            params.push(ParamInfo::required(&format!("Аргумент{}", index + 1)).by_value());
        }
        for index in 0..optional {
            params
                .push(ParamInfo::optional(&format!("Аргумент{}", required + index + 1)).by_value());
        }
        registry.register_global_function(name, aliases, params, true);
    };

    register("ТипЗнч", &[], 1, 0);
    register("Строка", &[], 1, 0);
    register("Число", &[], 1, 0);
    register("СтрДлина", &[], 1, 0);
    register("Тип", &[], 1, 0);
    register("ЗагрузитьСценарийИзСтроки", &[], 1, 0);
    register("ЗагрузитьСценарий", &[], 1, 0);
    register("ПодключитьСценарий", &[], 2, 0);
    register("ТекущийСценарий", &[], 0, 0);
    register("СтартовыйСценарий", &["EntryScript"], 0, 0);
    register("ПодробноеПредставлениеОшибки", &[], 1, 0);
    register("КраткоеПредставлениеОшибки", &[], 1, 0);
    register("ОбъединитьПути", &[], 2, 2);
    register("ЗаполнитьЗначенияСвойств", &[], 2, 2);
    register("ОписаниеОшибки", &[], 0, 0);
    register("ИнформацияОбОшибке", &[], 0, 0);

    register("ПобитовоеИ", &[], 2, 0);
    register("ПобитовоеИНе", &[], 2, 0);
    register("ПобитовоеИли", &[], 2, 0);
    register("ПобитовоеИсключительноеИли", &[], 2, 0);
    register("ПобитовыйСдвигВлево", &[], 2, 0);
    register("ПобитовыйСдвигВправо", &[], 2, 0);
    register("УстановитьБит", &[], 3, 0);
    register("ПроверитьБит", &[], 2, 0);
    register("ПроверитьПоБитовойМаске", &[], 2, 0);

    register("СтрНачинаетсяС", &["StrStartsWith"], 2, 0);
    register("СтрЗаканчиваетсяНа", &["StrEndsWith"], 2, 0);
    register("СтрРазделить", &["StrSplit"], 2, 1);
    register("СтрШаблон", &[], 1, 10);
    register("СтрСоединить", &[], 1, 1);
    register("СтрНайти", &[], 2, 3);
    register("Найти", &[], 2, 1);
    register("Сред", &[], 3, 0);
    register("Лев", &["Left"], 2, 0);
    register("СтрЗаменить", &[], 3, 0);
    register(
        "СтрПодобнаПоРегулярномуВыражению",
        &["StrLikeByRegularExpression"],
        2,
        2,
    );
    register(
        "СтрНайтиПоРегулярномуВыражению",
        &["StrFindByRegularExpression"],
        2,
        5,
    );
    register(
        "СтрНайтиВсеПоРегулярномуВыражению",
        &["StrFindAllByRegularExpression"],
        2,
        2,
    );
    register(
        "СтрЗаменитьПоРегулярномуВыражению",
        &["StrReplaceByRegularExpression"],
        3,
        2,
    );
    register("НСтр", &[], 1, 1);
    register("Вычислить", &["Eval"], 1, 0);
    register("Сообщить", &[], 1, 1);
    register("ВызватьСобытие", &["RaiseEvent"], 1, 1);

    register("ПрочитатьJSON", &[], 1, 3);
    register("ПрочитатьДатуJSON", &[], 1, 1);
    register("ЗаписатьJSON", &[], 2, 0);
    register("ЗаписатьДатуJSON", &[], 1, 2);
    register("XMLСтрока", &[], 1, 0);
    register("XMLЗначение", &[], 2, 0);
    register("КодироватьСтроку", &[], 2, 0);
    register("РаскодироватьСтроку", &[], 2, 0);
    register("СокрЛП", &[], 1, 0);
    register("Формат", &[], 1, 1);
    register("КодСимвола", &[], 1, 1);
    register("ТекущаяДата", &[], 0, 0);
    register("ТекущаяУниверсальнаяДата", &[], 0, 0);
    register("ТекущаяУниверсальнаяДатаВМиллисекундах", &[], 0, 0);
    register("МестноеВремя", &[], 1, 1);
    register("УниверсальноеВремя", &[], 1, 1);
    register("НачалоНедели", &["BegOfWeek"], 1, 0);
    register("КонецНедели", &["EndOfWeek"], 1, 0);
    register("ЧасовойПояс", &["TimeZone"], 0, 0);
    register(
        "ПолучитьДопустимыеЧасовыеПояса",
        &["GetAvailableTimeZones"],
        0,
        0,
    );
    register(
        "ПредставлениеЧасовогоПояса",
        &["TimeZonePresentation"],
        1,
        0,
    );
    register(
        "СмещениеСтандартногоВремени",
        &["StandardTimeOffset"],
        0,
        0,
    );
    register("Год", &[], 1, 0);
    register("Месяц", &[], 1, 0);
    register("День", &[], 1, 0);
    register("Час", &[], 1, 0);
    register("Минута", &[], 1, 0);
    register("Секунда", &[], 1, 0);
    register("Цел", &[], 1, 0);
    register("Дата", &["Date"], 1, 5);
    register("ТекущийКаталог", &[], 0, 0);
    register("УстановитьТекущийКаталог", &[], 1, 0);
    register("КаталогПрограммы", &[], 0, 0);
    register("ПолучитьРазделительПути", &[], 0, 0);
    register("ЭтоФайл", &[], 1, 0);
    register("ЭтоКаталог", &[], 1, 0);
    register("ПустаяСтрока", &[], 1, 0);
    register("ПолучитьИмяВременногоФайла", &[], 0, 1);
    register("УдалитьФайлы", &["DeleteFiles"], 1, 1);
    register("КаталогВременныхФайлов", &[], 0, 0);
    register("СоздатьКаталог", &[], 1, 0);
    register("НайтиФайлы", &["FindFiles"], 1, 2);
    register("ПолучитьМаскуВсеФайлы", &["GetAllFilesMask"], 0, 0);
    register("КопироватьФайл", &["CopyFile"], 2, 0);
    register("ПереместитьФайл", &["MoveFile"], 2, 0);
    register("ПолучитьПеременнуюСреды", &["GetEnvironmentVariable"], 1, 0);
    register("ПеременныеСреды", &["EnvironmentVariables"], 0, 0);
    register("УстановитьПеременнуюСреды", &["SetEnvironmentVariable"], 2, 1);
    register("ЗавершитьРаботу", &["Exit"], 0, 1);
    register("СоздатьПроцесс", &["CreateProcess"], 1, 5);
    register("ЗапуститьПриложение", &["RunApp"], 1, 3);
    register("ТекущийПроцесс", &["CurrentProcess"], 0, 0);
    register("НайтиПроцессыПоИмени", &["FindProcessesByName"], 1, 0);
    register("НайтиПроцессПоИдентификатору", &["FindProcessById"], 1, 0);
    register(
        "ПолучитьДвоичныеДанныеИзСтроки",
        &["GetBinaryDataFromString"],
        1,
        2,
    );
    register(
        "ПолучитьСтрокуИзДвоичныхДанных",
        &["GetStringFromBinaryData"],
        1,
        1,
    );
    register("Символ", &["Char"], 1, 0);
    register("Прав", &["Right"], 2, 0);
    register("ЗначениеЗаполнено", &[], 1, 0);
    register("Приостановить", &[], 1, 0);
    register("ПодключитьВнешнююКомпоненту", &[], 1, 0);
    register("ВРег", &["Upper"], 1, 0);
    register("НРег", &["Lower"], 1, 0);
    register("Base64Строка", &["Base64String"], 1, 0);
    register("Base64Значение", &["Base64Value"], 1, 0);

    register("СтрЧислоВхождений", &["StrOccurrenceCount"], 2, 0);
    register("СтрЧислоСтрок", &["StrLineCount"], 1, 0);
    register("СтрПолучитьСтроку", &["StrGetLine"], 2, 0);

    register("Окр", &["Round"], 1, 2);
    register("Log", &[], 1, 0);
    register("Log10", &[], 1, 0);
    register("Sin", &[], 1, 0);
    register("Cos", &[], 1, 0);
    register("Tan", &[], 1, 0);
    register("ASin", &[], 1, 0);
    register("ACos", &[], 1, 0);
    register("ATan", &[], 1, 0);
    register("Exp", &[], 1, 0);
    register("Pow", &[], 2, 0);
    register("ПолучитьБуферДвоичныхДанныхИзСтроки", &[], 1, 2);
    register("ПолучитьСтрокуИзБуфераДвоичныхДанных", &[], 1, 1);
    register("ПолучитьДвоичныеДанныеИзБуфераДвоичныхДанных", &[], 1, 0);
    register("ПолучитьБуферДвоичныхДанныхИзДвоичныхДанных", &[], 1, 0);
    register("ПолучитьHexСтрокуИзДвоичныхДанных", &[], 1, 0);
    register("ПолучитьHexСтрокуИзБуфераДвоичныхДанных", &[], 1, 0);
    register("ПолучитьДвоичныеДанныеИзHexСтроки", &[], 1, 0);
    register("ПолучитьБуферДвоичныхДанныхИзHexСтроки", &[], 1, 0);
    register("ПолучитьБуферДвоичныхДанныхИзHexБуфераДвоичныхДанных", &[], 1, 0);
    register("ПолучитьДвоичныеДанныеИзHexДвоичныхДанных", &[], 1, 0);
    register("ПолучитьHexБуферДвоичныхДанныхИзБуфераДвоичныхДанных", &[], 1, 0);
    register("ПолучитьHexДвоичныеДанныеИзДвоичныхДанных", &[], 1, 0);
    register("ПолучитьBase64СтрокуИзДвоичныхДанных", &[], 1, 0);
    register("ПолучитьBase64СтрокуИзБуфераДвоичныхДанных", &[], 1, 0);
    register("ПолучитьДвоичныеДанныеИзBase64Строки", &[], 1, 0);
    register("ПолучитьБуферДвоичныхДанныхИзBase64Строки", &[], 1, 0);
    register("ПолучитьДвоичныеДанныеИзBase64ДвоичныхДанных", &[], 1, 0);
    register("ПолучитьBase64БуферДвоичныхДанныхИзБуфераДвоичныхДанных", &[], 1, 0);
    register("ПолучитьБуферДвоичныхДанныхИзBase64БуфераДвоичныхДанных", &[], 1, 0);
    register("ПолучитьBase64ДвоичныеДанныеИзДвоичныхДанных", &[], 1, 0);
    register("СоединитьДвоичныеДанные", &[], 1, 0);
    register("РазделитьДвоичныеДанные", &[], 2, 0);
    register("СокрП", &[], 1, 0);
    registry
}
