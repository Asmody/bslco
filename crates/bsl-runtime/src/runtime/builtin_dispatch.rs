use crate::args::single_builtin_arg;
use crate::collections;
use crate::error::RuntimeError;
use crate::error_info;
use crate::filesystem;
use crate::heap::HeapObject;
use crate::ops;
use crate::value::{Value, ValueTag};

use super::Runtime;

impl Runtime {
    pub fn call_builtin(&mut self, name: &str, args: &[Value]) -> Result<Value, RuntimeError> {
        let lower = crate::ops::lower_name(name);
        self.call_builtin_normalized(&lower, args)
    }

    /// Calls a builtin whose name has already been converted to lowercase.
    pub fn call_builtin_normalized(
        &mut self,
        name: &str,
        args: &[Value],
    ) -> Result<Value, RuntimeError> {
        let Some(id) = crate::builtins::lookup_builtin(name) else {
            return Err(RuntimeError::UnknownMethod(name.to_string()));
        };
        self.call_builtin_resolved(name, id, args)
    }

    /// Dispatches a builtin through the unified [`crate::builtins::BuiltinId`]
    /// table instead of probing every module dispatcher in turn.
    pub fn call_builtin_resolved(
        &mut self,
        name: &str,
        id: crate::builtins::BuiltinId,
        args: &[Value],
    ) -> Result<Value, RuntimeError> {
        let args = self.deref_args_cow(args)?;
        let unknown = || RuntimeError::UnknownMethod(name.to_string());
        match id.kind() {
            crate::builtins::BuiltinKind::Core => self.call_core_builtin(name, &args),
            crate::builtins::BuiltinKind::Bitwise => {
                crate::bitwise::call_builtin(self, name, &args).unwrap_or_else(|| Err(unknown()))
            }
            crate::builtins::BuiltinKind::Strings => {
                crate::strings::call_builtin(self, name, &args).unwrap_or_else(|| Err(unknown()))
            }
            crate::builtins::BuiltinKind::Math => {
                crate::math::call_builtin(self, name, &args).unwrap_or_else(|| Err(unknown()))
            }
            crate::builtins::BuiltinKind::Json => {
                crate::json::call_builtin(self, name, &args).unwrap_or_else(|| Err(unknown()))
            }
            crate::builtins::BuiltinKind::Streams => {
                crate::streams::call_builtin(self, name, &args).unwrap_or_else(|| Err(unknown()))
            }
            crate::builtins::BuiltinKind::Regex => {
                crate::regex::call_builtin(self, name, &args).unwrap_or_else(|| Err(unknown()))
            }
        }
    }

    fn call_core_builtin(&mut self, name: &str, args: &[Value]) -> Result<Value, RuntimeError> {
        match name {
            "тип" => {
                let arg = single_builtin_arg(name, &args)?;
                if arg.tag() != ValueTag::Str {
                    return Err(RuntimeError::TypeMismatch {
                        expected: "Строка",
                        actual: ops::type_name(&self.heap, arg),
                    });
                }
                let type_name = ops::decode_string(&self.heap, arg)?;
                Ok(self.new_type(&type_name))
            }
            "типзнч" => {
                let arg = single_builtin_arg(name, &args)?;
                Ok(self.type_of(arg))
            }
            "строка" => {
                let arg = single_builtin_arg(name, &args)?;
                let rendered = ops::value_to_string(&self.heap, arg)?;
                Ok(self.alloc_string(&rendered))
            }
            "число" => {
                let arg = single_builtin_arg(name, &args)?;
                self.builtin_number(arg)
            }
            "стрдлина" => {
                let arg = single_builtin_arg(name, &args)?;
                let length = {
                    let units = ops::string_units(&self.heap, arg)?;
                    units.len() as i64
                };
                Ok(Value::int(length))
            }
            "сообщить" => {
                if args.is_empty() {
                    return Err(RuntimeError::InsufficientArguments(name.to_string()));
                }
                if args.len() > 2 {
                    return Err(RuntimeError::TypeMismatch {
                        expected: "от 1 до 2 аргументов",
                        actual: args.len().to_string(),
                    });
                }
                let rendered = ops::value_to_string(&self.heap, args[0])?;
                self.output.push_str(&rendered);
                self.output.push('\n');
                Ok(Value::undefined())
            }
            "загрузитьсценарийизстроки" => {
                let arg = single_builtin_arg(name, &args)?;
                if arg.tag() != ValueTag::Str {
                    return Err(RuntimeError::TypeMismatch {
                        expected: "Строка",
                        actual: ops::type_name(&self.heap, arg),
                    });
                }
                let source = ops::decode_string(&self.heap, arg)?;
                Ok(self.alloc_script(source))
            }
            "описаниеошибки" => {
                if !args.is_empty() {
                    return Err(RuntimeError::TypeMismatch {
                        expected: "0 аргументов",
                        actual: args.len().to_string(),
                    });
                }
                Ok(self.alloc_string(""))
            }
            "информацияобошибке" => {
                if !args.is_empty() {
                    return Err(RuntimeError::TypeMismatch {
                        expected: "0 аргументов",
                        actual: args.len().to_string(),
                    });
                }
                Ok(self.alloc_error_info(""))
            }
            "заполнитьзначениясвойств" => {
                if args.len() < 2 {
                    return Err(RuntimeError::InsufficientArguments(name.to_string()));
                }
                if args.len() > 4 {
                    return Err(RuntimeError::TypeMismatch {
                        expected: "от 2 до 4 аргументов",
                        actual: args.len().to_string(),
                    });
                }
                collections::fill_properties(
                    self,
                    args[0],
                    args[1],
                    args.get(2).copied(),
                    args.get(3).copied(),
                )?;
                Ok(Value::undefined())
            }
            "объединитьпути" => {
                if args.len() < 2 {
                    return Err(RuntimeError::InsufficientArguments(name.to_string()));
                }
                if args.len() > 4 {
                    return Err(RuntimeError::TypeMismatch {
                        expected: "от 2 до 4 аргументов",
                        actual: args.len().to_string(),
                    });
                }
                let mut parts = Vec::with_capacity(args.len());
                for arg in args.iter() {
                    if arg.tag() != ValueTag::Str {
                        return Err(RuntimeError::TypeMismatch {
                            expected: "Строка",
                            actual: ops::type_name(&self.heap, *arg),
                        });
                    }
                    parts.push(ops::decode_string(&self.heap, *arg)?);
                }
                Ok(self.alloc_string(&filesystem::join_paths(&parts)))
            }
            "подробноепредставлениеошибки" => {
                let arg = single_builtin_arg(name, &args)?;
                let text = error_info::detailed_description(&self.heap, arg);
                Ok(self.alloc_string(&text))
            }
            "краткоепредставлениеошибки" => {
                let arg = single_builtin_arg(name, &args)?;
                let text = error_info::short_description(&self.heap, arg);
                Ok(self.alloc_string(&text))
            }
            "сокрлп" | "сокрп" => {
                let arg = single_builtin_arg(name, &args)?;
                let text = match arg.tag() {
                    ValueTag::Str => ops::decode_string(&self.heap, arg)?,
                    ValueTag::Undefined | ValueTag::Omitted | ValueTag::Null => String::new(),
                    _ => ops::value_to_string(&self.heap, arg)?,
                };
                Ok(self.alloc_string(text.trim()))
            }
            "кодсимвола" => {
                if args.is_empty() {
                    return Err(RuntimeError::InsufficientArguments(name.to_string()));
                }
                if args.len() > 2 {
                    return Err(RuntimeError::TypeMismatch {
                        expected: "1 или 2 аргумента",
                        actual: args.len().to_string(),
                    });
                }
                if args[0].tag() != ValueTag::Str {
                    return Err(RuntimeError::TypeMismatch {
                        expected: "Строка",
                        actual: ops::type_name(&self.heap, args[0]),
                    });
                }
                let units = ops::string_units(&self.heap, args[0])?.to_vec();
                let position = match args.get(1).copied() {
                    None => 1i64,
                    Some(value)
                        if matches!(value.tag(), ValueTag::Undefined | ValueTag::Omitted) =>
                    {
                        1
                    }
                    Some(value) => ops::index_to_i64(&self.heap, value)?,
                };
                if position < 1 || position as usize > units.len() {
                    return Ok(Value::int(-1));
                }
                let index = position as usize - 1;
                let unit = units[index];
                let code = if (0xD800..=0xDBFF).contains(&unit)
                    && index + 1 < units.len()
                    && (0xDC00..=0xDFFF).contains(&units[index + 1])
                {
                    0x10000 + ((unit as u32 - 0xD800) << 10) + (units[index + 1] as u32 - 0xDC00)
                } else {
                    unit as u32
                };
                Ok(Value::int(code as i64))
            }
            "формат" => {
                if args.is_empty() {
                    return Err(RuntimeError::InsufficientArguments(name.to_string()));
                }
                if args.len() > 2 {
                    return Err(RuntimeError::TypeMismatch {
                        expected: "1 или 2 аргумента",
                        actual: args.len().to_string(),
                    });
                }
                let value = args[0];
                let format = if args.len() == 2 {
                    match args[1].tag() {
                        ValueTag::Str => ops::decode_string(&self.heap, args[1])?,
                        ValueTag::Undefined | ValueTag::Omitted | ValueTag::Null => String::new(),
                        _ => {
                            return Err(RuntimeError::TypeMismatch {
                                expected: "Строка",
                                actual: ops::type_name(&self.heap, args[1]),
                            })
                        }
                    }
                } else {
                    String::new()
                };
                crate::format::format_value(self, value, &format)
            }
            "текущаядата" => self.builtin_current_date(name, &args),
            "текущаяуниверсальнаядата" => {
                self.builtin_current_utc_date(name, &args)
            }
            "местноевремя" => self.builtin_timezone_conversion(name, &args, true),
            "универсальноевремя" => {
                self.builtin_timezone_conversion(name, &args, false)
            }
            "началонедели" | "begofweek" => {
                self.builtin_week_boundary(name, &args, true)
            }
            "конецнедели" | "endofweek" => {
                self.builtin_week_boundary(name, &args, false)
            }
            "часовойпояс" | "timezone" => self.builtin_timezone(name, &args),
            "получитьдопустимыечасовыепояса" | "getavailabletimezones" => {
                self.builtin_available_time_zones(name, &args)
            }
            "представлениечасовогопояса" | "timezonepresentation" => {
                self.builtin_timezone_presentation(name, &args)
            }
            "смещениестандартноговремени" | "standardtimeoffset" => {
                self.builtin_standard_time_offset(name, &args)
            }
            "год" => self.builtin_date_component(name, &args, 0),
            "месяц" => self.builtin_date_component(name, &args, 1),
            "день" => self.builtin_date_component(name, &args, 2),
            "час" => self.builtin_date_component(name, &args, 3),
            "минута" => self.builtin_date_component(name, &args, 4),
            "секунда" => self.builtin_date_component(name, &args, 5),
            "цел" => self.builtin_ceil(name, &args),
            "xmlстрока" => crate::xml::xml_string_builtin(self, name, &args),
            "xmlзначение" => crate::xml::xml_value_builtin(self, name, &args),
            "кодироватьстроку" => self.builtin_url_encode(name, &args),
            "раскодироватьстроку" => self.builtin_url_decode(name, &args),
            "дата" | "date" => self.builtin_date(name, &args),
            "текущийкаталог" => {
                if !args.is_empty() {
                    return Err(RuntimeError::TypeMismatch {
                        expected: "0 аргументов",
                        actual: args.len().to_string(),
                    });
                }
                let text = filesystem::current_directory()?;
                Ok(self.alloc_string(&text))
            }
            "установитьтекущийкаталог" => {
                if args.is_empty() {
                    return Err(RuntimeError::InsufficientArguments(name.to_string()));
                }
                if args.len() > 1 {
                    return Err(RuntimeError::TypeMismatch {
                        expected: "1 аргумент",
                        actual: args.len().to_string(),
                    });
                }
                if args[0].tag() != ValueTag::Str {
                    return Err(RuntimeError::TypeMismatch {
                        expected: "Строка",
                        actual: ops::type_name(&self.heap, args[0]),
                    });
                }
                let raw = ops::decode_string(&self.heap, args[0])?;
                filesystem::set_current_directory(&raw)?;
                Ok(Value::undefined())
            }
            "каталогпрограммы" => {
                if !args.is_empty() {
                    return Err(RuntimeError::TypeMismatch {
                        expected: "0 аргументов",
                        actual: args.len().to_string(),
                    });
                }
                let text = filesystem::program_directory()?;
                Ok(self.alloc_string(&text))
            }
            "получитьразделительпути" => {
                if !args.is_empty() {
                    return Err(RuntimeError::TypeMismatch {
                        expected: "0 аргументов",
                        actual: args.len().to_string(),
                    });
                }
                Ok(self.alloc_string(filesystem::path_separator()))
            }
            "этофайл" | "isfile" => self.builtin_path_kind(name, &args, false),
            "этокаталог" | "isdir" => self.builtin_path_kind(name, &args, true),
            "текущаяуниверсальнаядатавмиллисекундах" => {
                self.builtin_current_universal_date_millis(name, &args)
            }
            "пустаястрока" => {
                let arg = single_builtin_arg(name, &args)?;
                match arg.tag() {
                    ValueTag::Str => {
                        let text = ops::decode_string(&self.heap, arg)?;
                        Ok(Value::bool(text.trim().is_empty()))
                    }
                    ValueTag::Undefined | ValueTag::Omitted | ValueTag::Null => {
                        Ok(Value::bool(true))
                    }
                    _ => Err(RuntimeError::TypeMismatch {
                        expected: "Строка",
                        actual: ops::type_name(&self.heap, arg),
                    }),
                }
            }
            "получитьимявременногофайла" => {
                self.builtin_temp_file_name(name, &args)
            }
            "удалитьфайлы" | "deletefiles" => self.builtin_delete_files(name, &args),
            "каталогвременныхфайлов" => {
                if !args.is_empty() {
                    return Err(RuntimeError::TypeMismatch {
                        expected: "0 аргументов",
                        actual: args.len().to_string(),
                    });
                }
                Ok(self.alloc_string(&filesystem::temp_directory()))
            }
            "создатькаталог" => self.builtin_create_directory(name, &args),
            "найтифайлы" | "findfiles" => self.builtin_find_files(name, &args),
            "получитьмаскувсефайлы" | "getallfilesmask" => {
                if !args.is_empty() {
                    return Err(RuntimeError::TypeMismatch {
                        expected: "0 аргументов",
                        actual: args.len().to_string(),
                    });
                }
                Ok(self.alloc_string(filesystem::all_files_mask()))
            }
            "копироватьфайл" | "copyfile" => self.builtin_copy_file(name, &args),
            "переместитьфайл" | "movefile" => self.builtin_move_file(name, &args),
            "получитьпеременнуюсреды" | "getenvironmentvariable" => {
                self.builtin_environment_variable(name, &args)
            }
            "переменныесреды" | "environmentvariables" => {
                self.builtin_environment_variables(name, &args)
            }
            "установитьпеременнуюсреды" | "setenvironmentvariable" => {
                self.builtin_set_environment_variable(name, &args)
            }
            "завершитьработу" | "exit" => self.builtin_exit(name, &args),
            "значениезаполнено" => {
                let arg = single_builtin_arg(name, &args)?;
                Ok(Value::bool(self.value_is_filled(arg)?))
            }
            "приостановить" => self.builtin_pause(name, &args),
            "подключитьвнешнююкомпоненту" => {
                self.builtin_connect_component(name, &args)
            }
            "создатьпроцесс" | "createprocess" => {
                crate::process::new_process_object(self, &args)
            }
            "запуститьприложение" | "runapp" => {
                crate::process::run_application(self, &args)
            }
            "текущийпроцесс" | "currentprocess" => {
                crate::process::current_process(self, &args)
            }
            "найтипроцессыпоимени" | "findprocessesbyname" => {
                crate::process::find_processes_by_name(self, &args)
            }
            "найтипроцесспоидентификатору" | "findprocessbyid" => {
                crate::process::find_process_by_id(self, &args)
            }
            _ => Err(RuntimeError::UnknownMethod(name.to_string())),
        }
    }

    fn parse_url_encoding_mode(
        &self,
        value: Value,
    ) -> Result<crate::encoding::UrlEncodingMode, RuntimeError> {
        let id = match value.tag() {
            ValueTag::Obj => value.as_obj().ok_or(RuntimeError::InvalidHandle)?,
            _ => {
                return Err(RuntimeError::Bsl(format!(
                    "Ожидалось значение перечисления СпособКодированияСтроки, получен {}",
                    ops::type_name(&self.heap, value)
                )))
            }
        };
        match self.heap.get(id)? {
            HeapObject::EnumValue {
                enum_name,
                value_name,
            } if crate::ops::lower_name(enum_name).as_str() == "способкодированиястроки" => {
                match crate::ops::lower_name(value_name).as_str() {
                    "кодировкаurl" => Ok(crate::encoding::UrlEncodingMode::Standard),
                    "urlвкодировкеurl" => Ok(crate::encoding::UrlEncodingMode::InUrl),
                    _ => Err(RuntimeError::Bsl(format!(
                        "Недопустимое значение перечисления СпособКодированияСтроки: {value_name}"
                    ))),
                }
            }
            _ => Err(RuntimeError::Bsl(format!(
                "Ожидалось значение перечисления СпособКодированияСтроки, получен {}",
                ops::type_name(&self.heap, value)
            ))),
        }
    }

    fn builtin_url_encode(&mut self, name: &str, args: &[Value]) -> Result<Value, RuntimeError> {
        if args.len() < 2 {
            return Err(RuntimeError::InsufficientArguments(name.to_string()));
        }
        if args.len() > 2 {
            return Err(RuntimeError::TypeMismatch {
                expected: "2 аргумента",
                actual: args.len().to_string(),
            });
        }
        if args[0].tag() != ValueTag::Str {
            return Err(RuntimeError::Bsl(format!(
                "Первый аргумент КодироватьСтроку должен быть строкой, получен {}",
                ops::type_name(&self.heap, args[0])
            )));
        }
        let mode = self.parse_url_encoding_mode(args[1])?;
        let source = ops::decode_string(&self.heap, args[0])?;
        let encoded = crate::encoding::url_encode(&source, mode);
        Ok(self.alloc_string(&encoded))
    }

    fn builtin_url_decode(&mut self, name: &str, args: &[Value]) -> Result<Value, RuntimeError> {
        if args.len() < 2 {
            return Err(RuntimeError::InsufficientArguments(name.to_string()));
        }
        if args.len() > 2 {
            return Err(RuntimeError::TypeMismatch {
                expected: "2 аргумента",
                actual: args.len().to_string(),
            });
        }
        let _mode = self.parse_url_encoding_mode(args[1])?;
        let decoded = match args[0].tag() {
            ValueTag::Str => {
                let source = ops::decode_string(&self.heap, args[0])?;
                crate::encoding::url_decode(&source)
            }
            ValueTag::Undefined | ValueTag::Omitted | ValueTag::Null => String::new(),
            _ => {
                return Err(RuntimeError::Bsl(format!(
                    "Первый аргумент РаскодироватьСтроку должен быть строкой, получен {}",
                    ops::type_name(&self.heap, args[0])
                )))
            }
        };
        Ok(self.alloc_string(&decoded))
    }

    fn value_is_filled(&self, value: Value) -> Result<bool, RuntimeError> {
        match value.tag() {
            ValueTag::Undefined | ValueTag::Omitted | ValueTag::Null | ValueTag::EmptyDate => {
                Ok(false)
            }
            ValueTag::Bool => Ok(true),
            ValueTag::Int => Ok(value.as_int().unwrap_or(0) != 0),
            ValueTag::Decimal => {
                let decimal = ops::decimal_from_value(&self.heap, value)?;
                Ok(!decimal.is_zero())
            }
            ValueTag::Str => {
                let text = ops::decode_string(&self.heap, value)?;
                Ok(!text.trim().is_empty())
            }
            ValueTag::Date => {
                let ticks = value.as_date_ticks().ok_or(RuntimeError::InvalidHandle)?;
                Ok(!crate::datetime::is_year_one_date_ticks(ticks))
            }
            ValueTag::Ref => Ok(true),
            ValueTag::Obj => {
                let id = value.as_obj().ok_or(RuntimeError::InvalidHandle)?;
                match self.heap.get(id)? {
                    HeapObject::Array(items) | HeapObject::FixedArray(items) => {
                        Ok(!items.is_empty())
                    }
                    HeapObject::Structure(fields) | HeapObject::FixedStructure(fields) => {
                        Ok(!fields.is_empty())
                    }
                    HeapObject::Map(state) => Ok(!state.is_empty()),
                    HeapObject::FixedMap(entries) => Ok(!entries.is_empty()),
                    HeapObject::ValueList(state) => Ok(!state.items.is_empty()),
                    HeapObject::ValueTable(state) => Ok(!state.rows.is_empty()),
                    HeapObject::ValueTree(state) => Ok(!state.rows.is_empty()),
                    _ => Ok(true),
                }
            }
        }
    }

    fn builtin_connect_component(
        &mut self,
        name: &str,
        args: &[Value],
    ) -> Result<Value, RuntimeError> {
        if args.is_empty() {
            return Err(RuntimeError::InsufficientArguments(name.to_string()));
        }
        if args.len() > 1 {
            return Err(RuntimeError::TypeMismatch {
                expected: "1 аргумент",
                actual: args.len().to_string(),
            });
        }
        Ok(Value::undefined())
    }

    pub fn global_property(&self, name: &str) -> Result<Value, RuntimeError> {
        self.named_global(name)
            .ok_or_else(|| RuntimeError::UnknownMember(name.to_string()))
    }

    pub fn is_reflector(&self, value: Value) -> bool {
        let Some(id) = value.as_obj() else {
            return false;
        };
        matches!(self.heap.get(id), Ok(HeapObject::Reflector))
    }

    fn builtin_number(&mut self, value: Value) -> Result<Value, RuntimeError> {
        match value.tag() {
            ValueTag::Int | ValueTag::Decimal => Ok(value),
            ValueTag::Bool => Ok(Value::int(if value.as_bool().unwrap_or(false) {
                1
            } else {
                0
            })),
            ValueTag::Str => {
                let text = ops::decode_string(&self.heap, value)?;
                let parsed = ops::parse_number_text(text.trim())?;
                Ok(self.alloc_parsed_number(parsed))
            }
            _ => Err(RuntimeError::TypeMismatch {
                expected: "Число или Строка",
                actual: ops::type_name(&self.heap, value),
            }),
        }
    }
}
