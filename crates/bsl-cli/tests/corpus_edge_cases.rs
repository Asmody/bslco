use bsl_syntax::{parse_module, Severity, SourceId, SourceText};

fn assert_clean(src: &str) {
    let source = SourceText::new(SourceId(0), "edge.os", src);
    let output = parse_module(&source);
    let errors: Vec<_> = output
        .diagnostics
        .iter()
        .filter(|d| d.severity == Severity::Error)
        .collect();
    assert!(
        errors.is_empty(),
        "errors for snippet: {errors:?}\n---\n{src}"
    );
}

#[test]
fn edge_cases_from_reference_corpus_syntax() {
    assert_clean(
        "#native\n\
         Перем А, Б Экспорт;\n\
         &Аннотация(П = &Вложенная(Х, Имя = \"знач\", 4, -5))\n\
         Процедура П(\n\
             &АннотацияДляПараметра\n\
             Знач Парам1,\n\
             Парам2 = Неопределено\n\
         ) Экспорт\n\
             Текст = \"Первая\n\
             |Вторая\";\n\
             Действие.Выполнить(1);\n\
             Выполнить \"А = 1\";\n\
             ДобавитьОбработчик Источник.Событие, ЭтотОбъект.Обработчик;\n\
             УдалитьОбработчик Источник.Событие, ЭтотОбъект.Обработчик;\n\
             Если А Тогда\n\
                 Перейти ~Метка;\n\
             ИначеЕсли Б Тогда\n\
                 А = 1;\n\
             Иначе\n\
                 А = 2;\n\
             КонецЕсли;\n\
             ~Метка:\n\
             Массив = Новый Массив;\n\
             Объект = Новый (\"Имя\");\n\
             Х = ?(А = 1, \"да\", \"нет\");\n\
         КонецПроцедуры\n\
         П();",
    );
}

#[test]
fn conditional_fixture_compiles() {
    assert_clean(
        "#Если Истина Тогда // ok\n\
         А = 1;\n\
         #Иначе\n\
         !!\n\
         #КонецЕсли\n",
    );
}

#[test]
fn unknown_preprocessor_flag_is_false_without_error() {
    assert_clean("#Если Клиент Тогда\nА = 1;\n#КонецЕсли\n");
}

#[test]
fn directives_with_inline_comments_are_clean() {
    assert_clean(
        "#Использовать asserts // комментарий\n\
         #Использовать \"x\" // комментарий\n\
         #Область X // комментарий\n\
         #native // комментарий\n\
         #КонецОбласти // комментарий\n",
    );
}

#[test]
fn date_literals_with_separators_and_words_parse() {
    assert_clean(
        "А = '20140101121727';\n\
         Б = '2014-01-01 12:17:27';\n\
         В = '2014 год 01 месяц 01 число 12 часов 17 минут 27 секунд';\n\
         Г = '0001-01-01';\n\
         Д = '2021-06-24';\n\
         Е = '0001-01-01 00:00';\n",
    );
}

#[test]
fn omitted_call_arguments_parse() {
    assert_clean(
        "ф(,);\n\
         ф(1,);\n\
         ф(,,4);\n\
         ф(3,,);\n\
         ф(1,,2);\n\
         Новый HttpСоединение(АдресХоста,,,,,5);\n\
         conn.Open(,,);\n",
    );
}

#[test]
fn bare_raise_and_adjacent_strings_parse() {
    assert_clean(
        "Процедура П()\n\
             Попытка\n\
                 А = 1;\n\
             Исключение\n\
                 ВызватьИсключение;\n\
             КонецПопытки;\n\
             С = \"abc\" \"def\";\n\
             С2 = \"\"   \"\";\n\
             С3 = \"abc\" // comment\n\
             \"def\";\n\
         КонецПроцедуры\n",
    );
}

#[test]
fn multiline_string_with_comments_and_blank_lines_parse() {
    assert_clean(
        "С = \"--boundary\n\t\t|line2\n\t\t|\n\t\t// comment\n\t\t|line4\n\n\t\t|line6\";",
    );
}

#[test]
fn traversable_directive_parses() {
    assert_clean(
        "#Обходимое\n\
         Функция Количество() Экспорт\n\
             Возврат 10;\n\
         КонецФункции\n",
    );
}

#[test]
fn shebang_line_is_ignored() {
    assert_clean("#!/usr/bin/oscript\r\nПерем юТест;\r\n");
}
