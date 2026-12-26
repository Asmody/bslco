use std::cell::RefCell;
use std::rc::Rc;

use bsl_runtime::{
    to_bool, value_to_string, values_equal, Heap, HostObject, RuntimeError, Value,
};

#[derive(Debug, Default, Clone)]
pub struct UnitTestState {
    pub checks: usize,
    pub failures: Vec<String>,
    pub current_test: Option<String>,
}

pub struct UnitTestHost {
    pub state: Rc<RefCell<UnitTestState>>,
}

impl UnitTestHost {
    fn bump_checks(&self) {
        let mut state = self.state.borrow_mut();
        state.checks += 1;
    }

    fn push_failure(&self, message: String) {
        let mut state = self.state.borrow_mut();
        state.failures.push(message);
    }
}

impl HostObject for UnitTestHost {
    fn type_name(&self) -> &str {
        "ЮнитТестирование"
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
        heap: &mut Heap,
        name: &str,
        args: &[Value],
    ) -> Result<Value, RuntimeError> {
        let lower = name.to_lowercase();
        match lower.as_str() {
            "проверить" | "проверитьистину" => {
                let arg = require_arg(name, args, 0)?;
                let truthy = to_bool(heap, arg)?;
                self.bump_checks();
                if !truthy {
                    self.push_failure("Проверка не пройдена".to_string());
                }
            }
            "проверитьложь" => {
                let arg = require_arg(name, args, 0)?;
                let truthy = to_bool(heap, arg)?;
                self.bump_checks();
                if truthy {
                    self.push_failure("Ожидалось ложное значение".to_string());
                }
            }
            "проверитьравенство" | "проверитьнеравенство" => {
                let equality = lower == "проверитьравенство";
                let expected = require_arg(name, args, 0)?;
                let actual = require_arg(name, args, 1)?;
                let equal = values_equal(heap, expected, actual)?;
                self.bump_checks();
                if equal != equality {
                    let label = if equality {
                        "Проверка равенства"
                    } else {
                        "Проверка неравенства"
                    };
                    let comment = match args.get(2).copied() {
                        Some(value) => value_to_string(heap, value).unwrap_or_default(),
                        None => String::new(),
                    };
                    let comment = if comment.is_empty() {
                        label.to_string()
                    } else {
                        comment
                    };
                    let expected_text = value_to_string(heap, expected)?;
                    let actual_text = value_to_string(heap, actual)?;
                    self.push_failure(format!(
                        "{comment}: ожидалось '{expected_text}', получено '{actual_text}'"
                    ));
                }
            }
            _ => return Err(RuntimeError::UnknownMethod(name.to_string())),
        }
        Ok(Value::undefined())
    }
}

fn require_arg(name: &str, args: &[Value], index: usize) -> Result<Value, RuntimeError> {
    args.get(index)
        .copied()
        .ok_or_else(|| RuntimeError::InsufficientArguments(name.to_string()))
}
