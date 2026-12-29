use crate::collections;
use crate::error::RuntimeError;
use crate::heap::{Heap, HeapObject, HostId};
use crate::ops;
use crate::table;
use crate::tree;
use crate::value::{ObjId, Value, ValueTag};

use super::Runtime;

impl Runtime {
    fn member_bound_or_unknown(
        &mut self,
        object: Value,
        name: &str,
        supported: bool,
    ) -> Result<Value, RuntimeError> {
        if supported {
            Ok(self.make_bound_method(object, name))
        } else {
            Err(RuntimeError::UnknownMember(name.to_string()))
        }
    }

    fn member_property_or_method(
        &mut self,
        object: Value,
        name: &str,
        property: Option<Value>,
        is_method: bool,
    ) -> Result<Value, RuntimeError> {
        if let Some(value) = property {
            Ok(value)
        } else {
            self.member_bound_or_unknown(object, name, is_method)
        }
    }

    pub fn member_get(&mut self, object: Value, name: &str) -> Result<Value, RuntimeError> {
        let object_id = match object.tag() {
            ValueTag::Obj => object.as_obj().ok_or(RuntimeError::InvalidHandle)?,
            _ => {
                return Err(RuntimeError::TypeMismatch {
                    expected: "Объект",
                    actual: ops::type_name(&self.heap, object),
                })
            }
        };
        match classify_object(&self.heap, object_id)? {
            ObjectKind::Array => {
                self.member_bound_or_unknown(object, name, collections::is_array_method(name))
            }
            ObjectKind::FixedArray => {
                self.member_bound_or_unknown(object, name, collections::is_fixed_array_method(name))
            }
            ObjectKind::Structure => {
                let property = collections::structure_get_field(&self.heap, object_id, name)?;
                self.member_property_or_method(
                    object,
                    name,
                    property,
                    collections::is_structure_method(name),
                )
            }
            ObjectKind::FixedStructure => {
                let property =
                    collections::fixed_structure_get_field(&self.heap, object_id, name)?;
                self.member_property_or_method(
                    object,
                    name,
                    property,
                    collections::is_fixed_structure_method(name),
                )
            }
            ObjectKind::Map => {
                self.member_bound_or_unknown(object, name, collections::is_map_method(name))
            }
            ObjectKind::FixedMap => {
                self.member_bound_or_unknown(object, name, collections::is_fixed_map_method(name))
            }
            ObjectKind::JsonReader => {
                let property = crate::json::reader_get_property(self, object_id, name)?;
                self.member_property_or_method(
                    object,
                    name,
                    property,
                    crate::json::is_reader_method(name),
                )
            }
            ObjectKind::JsonWriter => {
                let property = crate::json::writer_get_property(self, object_id, name)?;
                self.member_property_or_method(
                    object,
                    name,
                    property,
                    crate::json::is_writer_method(name),
                )
            }
            ObjectKind::JsonWriteParams => {
                if let Some(value) =
                    crate::json::write_params_get_property(self, object_id, name)?
                {
                    Ok(value)
                } else {
                    Err(RuntimeError::UnknownMember(name.to_string()))
                }
            }
            ObjectKind::XmlWriter => {
                let property = crate::xml_stream::writer_get_property(self, object_id, name)?;
                self.member_property_or_method(
                    object,
                    name,
                    property,
                    crate::xml_stream::is_writer_method(name),
                )
            }
            ObjectKind::XmlReader => {
                let property = crate::xml_stream::reader_get_property(self, object_id, name)?;
                self.member_property_or_method(
                    object,
                    name,
                    property,
                    crate::xml_stream::is_reader_method(name),
                )
            }
            ObjectKind::XmlContext { owner, reader } => {
                let property =
                    crate::xml_stream::context_get_property(self, owner, reader, name)?;
                self.member_property_or_method(
                    object,
                    name,
                    property,
                    crate::xml_stream::is_context_method(name),
                )
            }
            ObjectKind::ValueList => {
                let property =
                    collections::value_list_get_property(&self.heap, object_id, name)?;
                self.member_property_or_method(
                    object,
                    name,
                    property,
                    collections::is_value_list_method(name),
                )
            }
            ObjectKind::ValueListItem => {
                let property =
                    collections::value_list_item_get_property(&self.heap, object_id, name)?;
                self.member_property_or_method(
                    object,
                    name,
                    property,
                    collections::is_value_list_item_method(name),
                )
            }
            ObjectKind::TypeDescription => {
                let property =
                    collections::type_description_get_property(&self.heap, object_id, name)?;
                self.member_property_or_method(
                    object,
                    name,
                    property,
                    collections::is_type_description_method(name),
                )
            }
            ObjectKind::BinaryQualifiers => {
                if let Some(value) =
                    collections::binary_qualifiers_get_property(self, object_id, name)?
                {
                    Ok(value)
                } else {
                    Err(RuntimeError::UnknownMember(name.to_string()))
                }
            }
            ObjectKind::NumberQualifiers => {
                if let Some(value) =
                    collections::number_qualifiers_get_property(self, object_id, name)?
                {
                    Ok(value)
                } else {
                    Err(RuntimeError::UnknownMember(name.to_string()))
                }
            }
            ObjectKind::StringQualifiers => {
                if let Some(value) =
                    collections::string_qualifiers_get_property(&self.heap, object_id, name)?
                {
                    Ok(value)
                } else {
                    Err(RuntimeError::UnknownMember(name.to_string()))
                }
            }
            ObjectKind::DateQualifiers => {
                if let Some(value) =
                    collections::date_qualifiers_get_property(&self.heap, object_id, name)?
                {
                    Ok(value)
                } else {
                    Err(RuntimeError::UnknownMember(name.to_string()))
                }
            }
            ObjectKind::ValueTable => {
                let property = table::table_get_property(self, object_id, name)?;
                self.member_property_or_method(
                    object,
                    name,
                    property,
                    table::is_table_method(name),
                )
            }
            ObjectKind::TableColumns => {
                let property = table::table_columns_get_property(self, object_id, name)?;
                self.member_property_or_method(
                    object,
                    name,
                    property,
                    table::is_table_columns_method(name),
                )
            }
            ObjectKind::TableColumn => {
                if let Some(value) = table::table_column_get_property(self, object_id, name)? {
                    return Ok(value);
                }
                Err(RuntimeError::UnknownMember(name.to_string()))
            }
            ObjectKind::TableRow => {
                let property = table::table_row_get_property(self, object_id, name)?;
                self.member_property_or_method(
                    object,
                    name,
                    property,
                    table::is_table_row_method(name),
                )
            }
            ObjectKind::TableIndices => {
                let property = table::table_indices_member_get(self, object_id, name)?;
                self.member_property_or_method(
                    object,
                    name,
                    property,
                    table::is_table_indices_method(name),
                )
            }
            ObjectKind::TableIndex => {
                if let Some(value) = table::table_index_member_get(self, object_id, name)? {
                    return Ok(value);
                }
                Err(RuntimeError::UnknownMember(name.to_string()))
            }
            ObjectKind::ValueTree => {
                let property = tree::tree_get_property(self, object_id, name)?;
                self.member_property_or_method(
                    object,
                    name,
                    property,
                    tree::is_tree_method(name),
                )
            }
            ObjectKind::TreeColumns => {
                let property = tree::tree_columns_get_property(self, object_id, name)?;
                self.member_property_or_method(
                    object,
                    name,
                    property,
                    tree::is_tree_columns_method(name),
                )
            }
            ObjectKind::TreeColumn => {
                if let Some(value) = tree::tree_column_get_property(self, object_id, name)? {
                    return Ok(value);
                }
                Err(RuntimeError::UnknownMember(name.to_string()))
            }
            ObjectKind::TreeRow => {
                let property = tree::tree_row_get_property(self, object_id, name)?;
                self.member_property_or_method(
                    object,
                    name,
                    property,
                    tree::is_tree_row_method(name),
                )
            }
            ObjectKind::TreeRows => {
                let property = tree::tree_rows_member_get(self, object_id, name)?;
                self.member_property_or_method(
                    object,
                    name,
                    property,
                    tree::is_tree_rows_method(name),
                )
            }
            ObjectKind::RandomGenerator => {
                let supported = matches!(
                    crate::ops::lower_name(name).as_str(),
                    "случайноечисло"
                        | "случайноечисел"
                        | "randomnumber"
                        | "nextrandom"
                        | "random"
                );
                self.member_bound_or_unknown(object, name, supported)
            }
            ObjectKind::Action => {
                let supported = matches!(
                    crate::ops::lower_name(name).as_str(),
                    "выполнить" | "execute"
                );
                self.member_bound_or_unknown(object, name, supported)
            }
            ObjectKind::Process => {
                let property = crate::process::process_get_property(self, object_id, name)?;
                self.member_property_or_method(
                    object,
                    name,
                    property,
                    crate::process::is_process_method(name),
                )
            }
            ObjectKind::ProcessStream => {
                let property = crate::process::stream_get_property(self, object_id, name)?;
                self.member_property_or_method(
                    object,
                    name,
                    property,
                    crate::process::is_stream_method(name),
                )
            }
            ObjectKind::Console => {
                let property = crate::console::console_get_property(self, name)?;
                self.member_property_or_method(
                    object,
                    name,
                    property,
                    crate::console::is_console_method(name),
                )
            }
            ObjectKind::ConsoleStream => {
                let property = crate::process::stream_get_property(self, object_id, name)?;
                self.member_property_or_method(
                    object,
                    name,
                    property,
                    crate::process::is_stream_method(name),
                )
            }
            ObjectKind::SystemInfo => {
                let property = crate::system_info::system_info_get_property(self, name)?;
                self.member_property_or_method(
                    object,
                    name,
                    property,
                    crate::system_info::is_system_info_method(name),
                )
            }
            ObjectKind::DriveInfo => {
                if let Some(value) =
                    crate::drive_info::drive_info_get_property(self, object_id, name)?
                {
                    Ok(value)
                } else {
                    Err(RuntimeError::UnknownMember(name.to_string()))
                }
            }
            ObjectKind::KeyValue => {
                if let Some(id) = object.as_obj() {
                    if let Ok(HeapObject::KeyValue(state)) = self.heap.get(id) {
                        match crate::ops::lower_name(name).as_str() {
                            "ключ" | "key" => return Ok(state.key),
                            "значение" | "value" => return Ok(state.value),
                            _ => {}
                        }
                    }
                }
                Err(RuntimeError::UnknownMember(name.to_string()))
            }
            ObjectKind::EnumType => {
                let (enum_name, found) = match self.heap.get(object_id)? {
                    HeapObject::EnumType {
                        name: enum_name,
                        values,
                    } => {
                        let found = values
                            .iter()
                            .find(|value| crate::ops::names_equal_ci(value, name))
                            .cloned();
                        (enum_name.clone(), found)
                    }
                    _ => {
                        return Err(RuntimeError::InvalidOperand(
                            "Ожидалось перечисление".to_string(),
                        ))
                    }
                };
                match found {
                    Some(value_name) => Ok(self.alloc_enum_value(&enum_name, &value_name)),
                    None => Err(RuntimeError::UnknownMember(name.to_string())),
                }
            }
            ObjectKind::EnumValue => Err(RuntimeError::UnknownMember(name.to_string())),
            ObjectKind::Reflector => {
                self.member_bound_or_unknown(object, name, is_reflector_method(name))
            }
            ObjectKind::TextWriter => {
                self.member_bound_or_unknown(object, name, crate::streams::is_text_writer_method(name))
            }
            ObjectKind::TextReader => {
                self.member_bound_or_unknown(object, name, crate::streams::is_text_reader_method(name))
            }
            ObjectKind::TextDocument => {
                let property = crate::text_document::get_property(self, object_id, name)?;
                self.member_property_or_method(
                    object,
                    name,
                    property,
                    crate::text_document::is_method(name),
                )
            }
            ObjectKind::MemoryStream => {
                let property =
                    crate::streams::memory_stream_get_property(self, object_id, name)?;
                self.member_property_or_method(
                    object,
                    name,
                    property,
                    crate::streams::is_memory_stream_method(name),
                )
            }
            ObjectKind::FileStream => {
                let property = crate::streams::file_stream_get_property(self, object_id, name)?;
                self.member_property_or_method(
                    object,
                    name,
                    property,
                    crate::streams::is_file_stream_method(name),
                )
            }
            ObjectKind::FileStreams => {
                self.member_bound_or_unknown(object, name, crate::streams::is_file_streams_method(name))
            }
            ObjectKind::DataReader => {
                self.member_bound_or_unknown(object, name, crate::streams::is_data_reader_method(name))
            }
            ObjectKind::HashingData => {
                let property = crate::hashing::get_property(self, object_id, name)?;
                self.member_property_or_method(
                    object,
                    name,
                    property,
                    crate::hashing::is_hashing_method(name),
                )
            }
            ObjectKind::BinaryBuffer => {
                let property = crate::binary_buffer::get_property(self, object_id, name)?;
                self.member_property_or_method(
                    object,
                    name,
                    property,
                    crate::binary_buffer::is_buffer_method(name),
                )
            }
            ObjectKind::BinaryData => {
                self.member_bound_or_unknown(object, name, crate::streams::is_binary_data_method(name))
            }
            ObjectKind::DataWriter => {
                self.member_bound_or_unknown(object, name, crate::streams::is_data_writer_method(name))
            }
            ObjectKind::File => crate::filesystem::file_member_get(self, object_id, name),
            ObjectKind::RegexPattern => {
                if let Some(value) = crate::regex::pattern_member_get(self, object_id, name)? {
                    Ok(value)
                } else {
                    Err(RuntimeError::UnknownMember(name.to_string()))
                }
            }
            ObjectKind::RegexMatchCollection => {
                if let Some(value) = crate::regex::match_collection_member_get(self, object_id, name)
                {
                    Ok(value)
                } else {
                    Err(RuntimeError::UnknownMember(name.to_string()))
                }
            }
            ObjectKind::RegexMatch => {
                if let Some(value) = crate::regex::match_member_get(self, object_id, name)? {
                    Ok(value)
                } else {
                    Err(RuntimeError::UnknownMember(name.to_string()))
                }
            }
            ObjectKind::RegexGroupCollection => {
                if let Some(value) =
                    crate::regex::group_collection_member_get(self, object_id, name)
                {
                    Ok(value)
                } else {
                    Err(RuntimeError::UnknownMember(name.to_string()))
                }
            }
            ObjectKind::RegexGroup => {
                if let Some(value) = crate::regex::group_member_get(self, object_id, name)? {
                    Ok(value)
                } else {
                    Err(RuntimeError::UnknownMember(name.to_string()))
                }
            }
            ObjectKind::RegexSearchResult => {
                if let Some(value) =
                    crate::regex::search_result_member_get(self, object_id, name)?
                {
                    Ok(value)
                } else {
                    Err(RuntimeError::UnknownMember(name.to_string()))
                }
            }
            ObjectKind::RegexSearchGroup => {
                if let Some(value) =
                    crate::regex::search_group_member_get(self, object_id, name)?
                {
                    Ok(value)
                } else {
                    Err(RuntimeError::UnknownMember(name.to_string()))
                }
            }
            ObjectKind::HttpConnection => {
                let property = crate::http::connection_member_get(self, object_id, name)?;
                self.member_property_or_method(
                    object,
                    name,
                    property,
                    crate::http::is_connection_method(name),
                )
            }
            ObjectKind::InternetProxy => {
                let property = crate::http::proxy_member_get(self, object_id, name)?;
                self.member_property_or_method(
                    object,
                    name,
                    property,
                    crate::http::is_proxy_method(name),
                )
            }
            ObjectKind::HttpRequest => {
                let property = crate::http::request_member_get(self, object_id, name)?;
                self.member_property_or_method(
                    object,
                    name,
                    property,
                    crate::http::is_request_method(name),
                )
            }
            ObjectKind::HttpResponse => {
                let property = crate::http::response_member_get(self, object_id, name)?;
                self.member_property_or_method(
                    object,
                    name,
                    property,
                    crate::http::is_response_method(name),
                )
            }
            ObjectKind::Host(host_id) => {
                let found = {
                    let Runtime { heap, hosts, .. } = self;
                    let host = hosts.get_mut(host_id as usize).ok_or_else(|| {
                        RuntimeError::Host(format!("Внешний объект {host_id} не найден"))
                    })?;
                    host.get_member(heap, name)
                };
                if let Some(value) = found {
                    Ok(value)
                } else {
                    Ok(self.make_bound_method(object, name))
                }
            }
            ObjectKind::ErrorInfo => match crate::ops::lower_name(name).as_str() {
                "описание" => {
                    let description = match self.heap.get(object_id)? {
                        HeapObject::ErrorInfo(state) => crate::decode_utf16(&state.description),
                        _ => String::new(),
                    };
                    Ok(self.alloc_string(&description))
                }
                "причина" => {
                    let cause = match self.heap.get(object_id)? {
                        HeapObject::ErrorInfo(state) => state.cause,
                        _ => None,
                    };
                    Ok(cause.unwrap_or(Value::undefined()))
                }
                _ => Err(RuntimeError::UnknownMember(name.to_string())),
            },
            ObjectKind::Other => Err(RuntimeError::UnknownMember(name.to_string())),
        }
    }

    pub fn member_set(
        &mut self,
        object: Value,
        name: &str,
        value: Value,
    ) -> Result<(), RuntimeError> {
        let object_id = match object.tag() {
            ValueTag::Obj => object.as_obj().ok_or(RuntimeError::InvalidHandle)?,
            _ => {
                return Err(RuntimeError::TypeMismatch {
                    expected: "Объект",
                    actual: ops::type_name(&self.heap, object),
                })
            }
        };
        match classify_object(&self.heap, object_id)? {
            ObjectKind::Structure => {
                collections::structure_set_field(&mut self.heap, object_id, name, value)
            }
            ObjectKind::XmlReader => {
                crate::xml_stream::set_reader_property(self, object_id, name, value)
            }
            ObjectKind::Process => {
                crate::process::process_set_property(self, object_id, name, value)
            }
            ObjectKind::ProcessStream | ObjectKind::ConsoleStream => {
                crate::process::stream_set_property(self, object_id, name, value)
            }
            ObjectKind::Console => {
                crate::console::console_set_property(self, name, value)
            }
            ObjectKind::SystemInfo | ObjectKind::DriveInfo | ObjectKind::InternetProxy => {
                Err(RuntimeError::UnknownMember(name.to_string()))
            }
            ObjectKind::FixedStructure => Err(collections::read_only_error()),
            ObjectKind::ValueList => {
                collections::value_list_member_set(self, object_id, name, value)
            }
            ObjectKind::ValueListItem => {
                collections::value_list_item_member_set(self, object_id, name, value)
            }
            ObjectKind::ValueTable => table::table_member_set(self, object_id, name, value),
            ObjectKind::TableColumns => {
                table::table_columns_member_set(self, object_id, name, value)
            }
            ObjectKind::TableColumn => {
                table::table_column_member_set(self, object_id, name, value)
            }
            ObjectKind::TableRow => table::table_row_member_set(self, object_id, name, value),
            ObjectKind::TableIndices => {
                table::table_indices_member_set(self, object_id, name, value)
            }
            ObjectKind::TableIndex => {
                table::table_index_member_set(self, object_id, name, value)
            }
            ObjectKind::ValueTree => tree::tree_member_set(self, object_id, name, value),
            ObjectKind::TreeColumns => {
                tree::tree_columns_member_set(self, object_id, name, value)
            }
            ObjectKind::TreeColumn => {
                tree::tree_column_member_set(self, object_id, name, value)
            }
            ObjectKind::TreeRow => tree::tree_row_member_set(self, object_id, name, value),
            ObjectKind::TreeRows => tree::tree_rows_member_set(self, object_id, name, value),
            ObjectKind::RegexPattern => {
                crate::regex::pattern_member_set(self, object_id, name, value)
            }
            ObjectKind::RegexMatchCollection
            | ObjectKind::RegexMatch
            | ObjectKind::RegexGroupCollection
            | ObjectKind::RegexGroup
            | ObjectKind::RegexSearchResult
            | ObjectKind::RegexSearchGroup => {
                Err(RuntimeError::UnknownMember(name.to_string()))
            }
            ObjectKind::HttpConnection => {
                crate::http::connection_member_set(self, object_id, name, value)
            }
            ObjectKind::HttpRequest => {
                crate::http::request_member_set(self, object_id, name, value)
            }
            ObjectKind::HttpResponse => Err(RuntimeError::UnknownMember(name.to_string())),
            ObjectKind::Host(host_id) => {
                let Runtime { heap, hosts, .. } = self;
                let host = hosts.get_mut(host_id as usize).ok_or_else(|| {
                    RuntimeError::Host(format!("Внешний объект {host_id} не найден"))
                })?;
                host.set_member(heap, name, value)
            }
            ObjectKind::TextDocument => {
                crate::text_document::set_property(self, object_id, name, value)
            }
            ObjectKind::ErrorInfo => Err(RuntimeError::UnknownMember(name.to_string())),
            ObjectKind::NumberQualifiers
            | ObjectKind::BinaryQualifiers
            | ObjectKind::TypeDescription
            | ObjectKind::StringQualifiers
            | ObjectKind::DateQualifiers
            | ObjectKind::KeyValue
            | ObjectKind::EnumType
            | ObjectKind::EnumValue
            | ObjectKind::Reflector
            | ObjectKind::TextWriter
            | ObjectKind::TextReader
            | ObjectKind::MemoryStream
            | ObjectKind::FileStream
            | ObjectKind::FileStreams
            | ObjectKind::DataReader
            | ObjectKind::HashingData
            | ObjectKind::BinaryData
            | ObjectKind::BinaryBuffer
            | ObjectKind::DataWriter
            | ObjectKind::File
            | ObjectKind::Array
            | ObjectKind::FixedArray
            | ObjectKind::Map
            | ObjectKind::FixedMap
            | ObjectKind::JsonReader
            | ObjectKind::JsonWriter
            | ObjectKind::JsonWriteParams
            | ObjectKind::XmlWriter
            | ObjectKind::XmlContext { .. }
            | ObjectKind::RandomGenerator
            | ObjectKind::Action
            | ObjectKind::Other => Err(RuntimeError::TypeMismatch {
                expected: "Структура",
                actual: ops::type_name(&self.heap, object),
            }),
        }
    }

    pub fn index_get(&mut self, object: Value, index: Value) -> Result<Value, RuntimeError> {
        match object.tag() {
            ValueTag::Str => {
                let numeric_index = ops::index_to_i64(&self.heap, index)?;
                let unit = {
                    let units = ops::string_units(&self.heap, object)?;
                    let position = ops::one_based_position(numeric_index, units.len())?;
                    units[position]
                };
                Ok(self.alloc_string_utf16(vec![unit]))
            }
            ValueTag::Obj => {
                let object_id = object.as_obj().ok_or(RuntimeError::InvalidHandle)?;
                match classify_object(&self.heap, object_id)? {
                    ObjectKind::Array | ObjectKind::FixedArray => {
                        collections::array_index_get(&self.heap, object_id, index)
                    }
                    ObjectKind::Structure => {
                        let key = ops::decode_string(&self.heap, index)?;
                        Ok(collections::structure_get_field(&self.heap, object_id, &key)?
                            .unwrap_or(Value::undefined()))
                    }
                    ObjectKind::FixedStructure => {
                        let key = ops::decode_string(&self.heap, index)?;
                        Ok(
                            collections::fixed_structure_get_field(&self.heap, object_id, &key)?
                                .unwrap_or(Value::undefined()),
                        )
                    }
                    ObjectKind::Map => Ok(collections::map_find(&self.heap, object_id, index)?
                        .unwrap_or(Value::undefined())),
                    ObjectKind::FixedMap => {
                        collections::fixed_map_index_get(&self.heap, object_id, index)
                    }
                    ObjectKind::ValueList => {
                        collections::value_list_index_get(&self.heap, object_id, index)
                    }
                    ObjectKind::ValueTable => {
                        table::table_index_get(self, object_id, index)
                    }
                    ObjectKind::TableColumns => {
                        table::table_columns_index_get(self, object_id, index)
                    }
                    ObjectKind::TableRow => {
                        table::table_row_index_get(self, object_id, index)
                    }
                    ObjectKind::TableIndices => {
                        table::table_indices_index_get(self, object_id, index)
                    }
                    ObjectKind::TableIndex => {
                        table::table_index_index_get(self, object_id, index)
                    }
                    ObjectKind::TreeColumns => {
                        tree::tree_columns_index_get(self, object_id, index)
                    }
                    ObjectKind::TreeRow => {
                        tree::tree_row_index_get(self, object_id, index)
                    }
                    ObjectKind::TreeRows => {
                        tree::tree_rows_index_get(self, object_id, index)
                    }
                    ObjectKind::BinaryBuffer => {
                        let position = ops::index_to_i64(&self.heap, index)?;
                        crate::binary_buffer::get_property(self, object_id, "размер")?;
                        crate::binary_buffer::call_method(
                            self,
                            object_id,
                            "Получить",
                            &[Value::int(position)],
                        )
                    }
                    ObjectKind::RegexMatchCollection => {
                        crate::regex::match_collection_index_get(self, object_id, index)
                    }
                    ObjectKind::RegexGroupCollection => {
                        crate::regex::group_collection_index_get(self, object_id, index)
                    }
                    ObjectKind::RegexPattern
                    | ObjectKind::RegexMatch
                    | ObjectKind::RegexGroup
                    | ObjectKind::RegexSearchResult
                    | ObjectKind::RegexSearchGroup
                    | ObjectKind::HttpConnection
                    | ObjectKind::HttpRequest
                    | ObjectKind::HttpResponse
                    | ObjectKind::ValueTree
                    | ObjectKind::TreeColumn
                    | ObjectKind::TableColumn
                    | ObjectKind::ValueListItem
                    | ObjectKind::TypeDescription
                    | ObjectKind::NumberQualifiers
                    | ObjectKind::StringQualifiers
                    | ObjectKind::DateQualifiers
                    | ObjectKind::BinaryQualifiers
                    | ObjectKind::KeyValue
                    | ObjectKind::EnumType
                    | ObjectKind::EnumValue
                    | ObjectKind::Reflector
                    | ObjectKind::TextWriter
                    | ObjectKind::TextReader
                    | ObjectKind::TextDocument
                    | ObjectKind::MemoryStream
                    | ObjectKind::FileStream
                    | ObjectKind::FileStreams
                    | ObjectKind::DataReader
                    | ObjectKind::HashingData
                    | ObjectKind::BinaryData
                    | ObjectKind::DataWriter
                    | ObjectKind::File
                    | ObjectKind::JsonReader
                    | ObjectKind::JsonWriter
                    | ObjectKind::JsonWriteParams
                    | ObjectKind::XmlWriter
                    | ObjectKind::XmlReader
                    | ObjectKind::XmlContext { .. }
                    | ObjectKind::RandomGenerator
                    | ObjectKind::Action
                    | ObjectKind::Process
                    | ObjectKind::ProcessStream
                    | ObjectKind::Console
                    | ObjectKind::ConsoleStream
                    | ObjectKind::SystemInfo
                    | ObjectKind::DriveInfo
                    | ObjectKind::InternetProxy
                    | ObjectKind::ErrorInfo
                    | ObjectKind::Host(_)
                    | ObjectKind::Other => {
                        Err(RuntimeError::TypeMismatch {
                            expected: "Массив, Структура или Соответствие",
                            actual: ops::type_name(&self.heap, object),
                        })
                    }
                }
            }
            _ => Err(RuntimeError::TypeMismatch {
                expected: "Массив или Строка",
                actual: ops::type_name(&self.heap, object),
            }),
        }
    }

    pub fn index_set(
        &mut self,
        object: Value,
        index: Value,
        value: Value,
    ) -> Result<(), RuntimeError> {
        match object.tag() {
            ValueTag::Str => Err(RuntimeError::Unsupported(
                "Изменение строки не поддерживается".to_string(),
            )),
            ValueTag::Obj => {
                let object_id = object.as_obj().ok_or(RuntimeError::InvalidHandle)?;
                match classify_object(&self.heap, object_id)? {
                    ObjectKind::Array | ObjectKind::FixedArray => {
                        collections::array_index_set(&mut self.heap, object_id, index, value)
                    }
                    ObjectKind::Structure => {
                        let key = ops::decode_string(&self.heap, index)?;
                        collections::structure_set_field(&mut self.heap, object_id, &key, value)
                    }
                    ObjectKind::FixedStructure => Err(collections::read_only_error()),
                    ObjectKind::Map | ObjectKind::FixedMap => {
                        collections::map_set(&mut self.heap, object_id, index, value)
                    }
                    ObjectKind::BinaryBuffer => {
                        let position = ops::index_to_i64(&self.heap, index)?;
                        let byte = ops::index_to_i64(&self.heap, value)?;
                        crate::binary_buffer::call_method(
                            self,
                            object_id,
                            "Установить",
                            &[Value::int(position), Value::int(byte)],
                        )?;
                        Ok(())
                    }
                    ObjectKind::ValueList | ObjectKind::ValueListItem => {
                        Err(collections::read_only_error())
                    }
                    ObjectKind::TableRow => {
                        table::table_row_index_set(self, object_id, index, value)
                    }
                    ObjectKind::ValueTable => {
                        table::table_table_index_set(self, object_id, index, value)
                    }
                    ObjectKind::TableColumns => {
                        table::table_columns_index_set(self, object_id, index, value)
                    }
                    ObjectKind::TableColumn => {
                        table::table_column_index_set(self, object_id, index, value)
                    }
                    ObjectKind::TableIndices => {
                        table::table_indices_index_set(self, object_id, index, value)
                    }
                    ObjectKind::TableIndex => {
                        table::table_index_index_set(self, object_id, index, value)
                    }
                    ObjectKind::TreeRow => {
                        tree::tree_row_index_set(self, object_id, index, value)
                    }
                    ObjectKind::RegexMatchCollection | ObjectKind::RegexGroupCollection => {
                        Err(collections::read_only_error())
                    }
                    ObjectKind::RegexPattern
                    | ObjectKind::RegexMatch
                    | ObjectKind::RegexGroup
                    | ObjectKind::RegexSearchResult
                    | ObjectKind::RegexSearchGroup
                    | ObjectKind::HttpConnection
                    | ObjectKind::HttpRequest
                    | ObjectKind::HttpResponse
                    | ObjectKind::ValueTree
                    | ObjectKind::TreeColumns
                    | ObjectKind::TreeColumn
                    | ObjectKind::TreeRows => Err(RuntimeError::TypeMismatch {
                        expected: "Массив, Структура или Соответствие",
                        actual: ops::type_name(&self.heap, object),
                    }),
                    ObjectKind::TypeDescription
                    | ObjectKind::NumberQualifiers
                    | ObjectKind::StringQualifiers
                    | ObjectKind::DateQualifiers
                    | ObjectKind::BinaryQualifiers
                    | ObjectKind::KeyValue
                    | ObjectKind::EnumType
                    | ObjectKind::EnumValue
                    | ObjectKind::Reflector
                    | ObjectKind::TextWriter
                    | ObjectKind::TextReader
                    | ObjectKind::TextDocument
                    | ObjectKind::MemoryStream
                    | ObjectKind::FileStream
                    | ObjectKind::FileStreams
                    | ObjectKind::DataReader
                    | ObjectKind::HashingData
                    | ObjectKind::BinaryData
                    | ObjectKind::DataWriter
                    | ObjectKind::File
                    | ObjectKind::JsonReader
                    | ObjectKind::JsonWriter
                    | ObjectKind::JsonWriteParams
                    | ObjectKind::XmlWriter
                    | ObjectKind::XmlReader
                    | ObjectKind::XmlContext { .. }
                    | ObjectKind::RandomGenerator
                    | ObjectKind::Action
                    | ObjectKind::Process
                    | ObjectKind::ProcessStream
                    | ObjectKind::Console
                    | ObjectKind::ConsoleStream
                    | ObjectKind::SystemInfo
                    | ObjectKind::DriveInfo
                    | ObjectKind::InternetProxy
                    | ObjectKind::ErrorInfo
                    | ObjectKind::Host(_)
                    | ObjectKind::Other => {
                        Err(RuntimeError::TypeMismatch {
                            expected: "Массив, Структура или Соответствие",
                            actual: ops::type_name(&self.heap, object),
                        })
                    }
                }
            }
            _ => Err(RuntimeError::TypeMismatch {
                expected: "Массив, Структура или Соответствие",
                actual: ops::type_name(&self.heap, object),
            }),
        }
    }

    pub fn call_method(
        &mut self,
        receiver: Value,
        name: &str,
        args: &[Value],
    ) -> Result<Value, RuntimeError> {
        let object_id = match receiver.tag() {
            ValueTag::Obj => receiver.as_obj().ok_or(RuntimeError::InvalidHandle)?,
            _ => {
                return Err(RuntimeError::TypeMismatch {
                    expected: "Объект",
                    actual: ops::type_name(&self.heap, receiver),
                })
            }
        };
        match classify_object(&self.heap, object_id)? {
            ObjectKind::Array => collections::call_array_method(self, object_id, name, args),
            ObjectKind::FixedArray => {
                collections::call_fixed_array_method(self, object_id, name, args)
            }
            ObjectKind::Structure => {
                collections::call_structure_method(self, object_id, name, args)
            }
            ObjectKind::FixedStructure => {
                collections::call_fixed_structure_method(self, object_id, name, args)
            }
            ObjectKind::Map => collections::call_map_method(self, object_id, name, args),
            ObjectKind::FixedMap => {
                collections::call_fixed_map_method(self, object_id, name, args)
            }
            ObjectKind::JsonReader => {
                crate::json::call_reader_method(self, object_id, name, args)
            }
            ObjectKind::JsonWriter => {
                crate::json::call_writer_method(self, object_id, name, args)
            }
            ObjectKind::JsonWriteParams => Err(RuntimeError::UnknownMethod(name.to_string())),
            ObjectKind::XmlWriter => {
                crate::xml_stream::call_writer_method(self, object_id, name, args)
            }
            ObjectKind::XmlReader => {
                crate::xml_stream::call_reader_method(self, object_id, name, args)
            }
            ObjectKind::XmlContext { owner, reader } => {
                crate::xml_stream::call_context_method(self, owner, reader, name, args)
            }
            ObjectKind::TypeDescription => {
                collections::call_type_description_method(self, object_id, name, args)
            }
            ObjectKind::ValueList => {
                collections::call_value_list_method(self, object_id, name, args)
            }
            ObjectKind::ValueListItem => {
                collections::call_value_list_item_method(self, object_id, name, args)
            }
            ObjectKind::ValueTable => {
                table::call_table_method(self, object_id, name, args)
            }
            ObjectKind::TableColumns => {
                table::call_table_columns_method(self, object_id, name, args)
            }
            ObjectKind::TableColumn => {
                table::call_table_column_method(self, object_id, name, args)
            }
            ObjectKind::TableRow => {
                table::call_table_row_method(self, object_id, name, args)
            }
            ObjectKind::TableIndices => {
                table::call_table_indices_method(self, object_id, name, args)
            }
            ObjectKind::TableIndex => {
                table::call_table_index_method(self, object_id, name, args)
            }
            ObjectKind::ValueTree => tree::call_tree_method(self, object_id, name, args),
            ObjectKind::TreeColumns => {
                tree::call_tree_columns_method(self, object_id, name, args)
            }
            ObjectKind::TreeColumn => {
                tree::call_tree_column_method(self, object_id, name, args)
            }
            ObjectKind::TreeRow => tree::call_tree_row_method(self, object_id, name, args),
            ObjectKind::TreeRows => tree::call_tree_rows_method(self, object_id, name, args),
            ObjectKind::TextWriter => {
                crate::streams::call_text_writer_method(self, object_id, name, args)
            }
            ObjectKind::TextReader => {
                crate::streams::call_text_reader_method(self, object_id, name, args)
            }
            ObjectKind::TextDocument => {
                crate::text_document::call_method(self, object_id, name, args)
            }
            ObjectKind::MemoryStream => {
                crate::streams::call_memory_stream_method(self, object_id, name, args)
            }
            ObjectKind::FileStream => {
                crate::streams::call_file_stream_method(self, object_id, name, args)
            }
            ObjectKind::FileStreams => {
                crate::streams::call_file_streams_method(self, name, args)
            }
            ObjectKind::DataReader => {
                crate::streams::call_data_reader_method(self, object_id, name, args)
            }
            ObjectKind::HashingData => {
                crate::hashing::call_method(self, object_id, name, args)
            }
            ObjectKind::BinaryBuffer => {
                crate::binary_buffer::call_method(self, object_id, name, args)
            }
            ObjectKind::BinaryData => {
                crate::streams::call_binary_data_method(self, object_id, name, args)
            }
            ObjectKind::DataWriter => {
                crate::streams::call_data_writer_method(self, object_id, name, args)
            }
            ObjectKind::File => crate::filesystem::call_file_method(self, object_id, name, args),
            ObjectKind::RegexPattern => {
                crate::regex::call_pattern_method(self, object_id, name, args)
            }
            ObjectKind::RegexMatchCollection => {
                crate::regex::call_match_collection_method(self, object_id, name, args)
            }
            ObjectKind::RegexMatch => Err(RuntimeError::UnknownMethod(name.to_string())),
            ObjectKind::RegexGroupCollection => {
                crate::regex::call_group_collection_method(self, object_id, name, args)
            }
            ObjectKind::RegexGroup => Err(RuntimeError::UnknownMethod(name.to_string())),
            ObjectKind::RegexSearchResult => {
                crate::regex::call_search_result_method(self, object_id, name, args)
            }
            ObjectKind::RegexSearchGroup => {
                Err(RuntimeError::UnknownMethod(name.to_string()))
            }
            ObjectKind::HttpConnection => {
                crate::http::call_connection_method(self, object_id, name, args)
            }
            ObjectKind::InternetProxy => {
                crate::http::call_proxy_method(self, object_id, name, args)
            }
            ObjectKind::HttpRequest => {
                crate::http::call_request_method(self, object_id, name, args)
            }
            ObjectKind::HttpResponse => {
                crate::http::call_response_method(self, object_id, name, args)
            }
            ObjectKind::Host(host_id) => {
                let deref_args = self.deref_args_cow(args)?;
                let (result, spawned) = {
                    let Runtime { heap, hosts, .. } = self;
                    let host = hosts.get_mut(host_id as usize).ok_or_else(|| {
                        RuntimeError::Host(format!("Внешний объект {host_id} не найден"))
                    })?;
                    let result = host.call_method(heap, name, &deref_args)?;
                    let spawned = host.take_spawned_host();
                    (result, spawned)
                };
                if let Some(spawned_host) = spawned {
                    Ok(self.add_host(spawned_host))
                } else {
                    Ok(result)
                }
            }
            ObjectKind::RandomGenerator => {
                self.call_random_generator_method(object_id, name, args)
            }
            ObjectKind::Action => Err(RuntimeError::Unsupported(
                "Выполнение действия".to_string(),
            )),
            ObjectKind::Process => {
                crate::process::call_process_method(self, object_id, name, args)
            }
            ObjectKind::ProcessStream | ObjectKind::ConsoleStream => {
                crate::process::call_stream_method(self, object_id, name, args)
            }
            ObjectKind::Console => crate::console::call_console_method(self, name, args),
            ObjectKind::SystemInfo => {
                crate::system_info::call_system_info_method(self, name, args)
            }
            ObjectKind::DriveInfo => {
                Err(RuntimeError::UnknownMethod(name.to_string()))
            }
            ObjectKind::KeyValue
            | ObjectKind::NumberQualifiers
            | ObjectKind::StringQualifiers
            | ObjectKind::DateQualifiers
            | ObjectKind::BinaryQualifiers
            | ObjectKind::EnumType
            | ObjectKind::EnumValue
            | ObjectKind::Reflector
            | ObjectKind::ErrorInfo
            | ObjectKind::Other => Err(RuntimeError::UnknownMethod(name.to_string())),
        }
    }
}

fn is_reflector_method(name: &str) -> bool {
    matches!(
        crate::ops::lower_name(name).as_str(),
        "получитьтаблицуметодов" | "получитьтаблицусвойств"
    )
}

#[derive(Clone, Copy)]
enum ObjectKind {
    Array,
    FixedArray,
    Structure,
    FixedStructure,
    Map,
    FixedMap,
    JsonReader,
    JsonWriter,
    JsonWriteParams,
    XmlWriter,
    XmlReader,
    XmlContext { owner: ObjId, reader: bool },
    ValueList,
    ValueListItem,
    ValueTable,
    TableColumns,
    TableColumn,
    TableRow,
    TableIndices,
    TableIndex,
    ValueTree,
    TreeColumns,
    TreeColumn,
    TreeRow,
    TreeRows,
    TypeDescription,
    NumberQualifiers,
    StringQualifiers,
    DateQualifiers,
    BinaryQualifiers,
    EnumType,
    EnumValue,
    Reflector,
    TextWriter,
    TextReader,
    TextDocument,
    MemoryStream,
    FileStream,
    FileStreams,
    DataReader,
    HashingData,
    KeyValue,
    RandomGenerator,
    Action,
    Process,
    ProcessStream,
    Console,
    ConsoleStream,
    SystemInfo,
    DriveInfo,
    BinaryData,
    BinaryBuffer,
    DataWriter,
    File,
    RegexPattern,
    RegexMatchCollection,
    RegexMatch,
    RegexGroupCollection,
    RegexGroup,
    RegexSearchResult,
    RegexSearchGroup,
    HttpConnection,
    HttpRequest,
    HttpResponse,
    InternetProxy,
    ErrorInfo,
    Host(HostId),
    Other,
}

fn classify_object(heap: &Heap, id: ObjId) -> Result<ObjectKind, RuntimeError> {
    Ok(match heap.get(id)? {
        HeapObject::Array(_) => ObjectKind::Array,
        HeapObject::FixedArray(_) => ObjectKind::FixedArray,
        HeapObject::Structure(_) => ObjectKind::Structure,
        HeapObject::FixedStructure(_) => ObjectKind::FixedStructure,
        HeapObject::Map(_) => ObjectKind::Map,
        HeapObject::FixedMap(_) => ObjectKind::FixedMap,
        HeapObject::JsonReader(_) => ObjectKind::JsonReader,
        HeapObject::JsonWriter(_) => ObjectKind::JsonWriter,
        HeapObject::JsonWriteParams(_) => ObjectKind::JsonWriteParams,
        HeapObject::XmlWriter(_) => ObjectKind::XmlWriter,
        HeapObject::XmlReader(_) => ObjectKind::XmlReader,
        HeapObject::XmlContext { owner, reader } => ObjectKind::XmlContext {
            owner: *owner,
            reader: *reader,
        },
        HeapObject::ValueList(_) => ObjectKind::ValueList,
        HeapObject::ValueListItem(_) => ObjectKind::ValueListItem,
        HeapObject::ValueTable(_) => ObjectKind::ValueTable,
        HeapObject::TableColumns(_) => ObjectKind::TableColumns,
        HeapObject::TableColumn(_) => ObjectKind::TableColumn,
        HeapObject::TableRow(_) => ObjectKind::TableRow,
        HeapObject::TableIndices(_) => ObjectKind::TableIndices,
        HeapObject::TableIndex(_) => ObjectKind::TableIndex,
        HeapObject::ValueTree(_) => ObjectKind::ValueTree,
        HeapObject::TreeColumns(_) => ObjectKind::TreeColumns,
        HeapObject::TreeColumn(_) => ObjectKind::TreeColumn,
        HeapObject::TreeRow(_) => ObjectKind::TreeRow,
        HeapObject::TreeRows(_) => ObjectKind::TreeRows,
        HeapObject::TypeDescription(_) => ObjectKind::TypeDescription,
        HeapObject::NumberQualifiers(_) => ObjectKind::NumberQualifiers,
        HeapObject::StringQualifiers(_) => ObjectKind::StringQualifiers,
        HeapObject::DateQualifiers(_) => ObjectKind::DateQualifiers,
        HeapObject::BinaryQualifiers(_) => ObjectKind::BinaryQualifiers,
        HeapObject::EnumType { .. } => ObjectKind::EnumType,
        HeapObject::EnumValue { .. } => ObjectKind::EnumValue,
        HeapObject::Reflector => ObjectKind::Reflector,
        HeapObject::TextWriter(_) => ObjectKind::TextWriter,
        HeapObject::TextReader(_) => ObjectKind::TextReader,
        HeapObject::TextDocument(_) => ObjectKind::TextDocument,
        HeapObject::MemoryStream(_) => ObjectKind::MemoryStream,
        HeapObject::FileStream(_) => ObjectKind::FileStream,
        HeapObject::FileStreams => ObjectKind::FileStreams,
        HeapObject::DataReader(_) => ObjectKind::DataReader,
        HeapObject::HashingData(_) => ObjectKind::HashingData,
        HeapObject::KeyValue(_) => ObjectKind::KeyValue,
        HeapObject::RandomGenerator(_) => ObjectKind::RandomGenerator,
        HeapObject::Action(_) => ObjectKind::Action,
        HeapObject::Process(_) => ObjectKind::Process,
        HeapObject::ProcessStream(_) => ObjectKind::ProcessStream,
        HeapObject::Console => ObjectKind::Console,
        HeapObject::ConsoleStream(_) => ObjectKind::ConsoleStream,
        HeapObject::SystemInfo => ObjectKind::SystemInfo,
        HeapObject::DriveInfo(_) => ObjectKind::DriveInfo,
        HeapObject::BinaryData(_) => ObjectKind::BinaryData,
        HeapObject::BinaryBuffer(_) => ObjectKind::BinaryBuffer,
        HeapObject::DataWriter(_) => ObjectKind::DataWriter,
        HeapObject::File(_) => ObjectKind::File,
        HeapObject::RegexPattern(_) => ObjectKind::RegexPattern,
        HeapObject::RegexMatchCollection(_) => ObjectKind::RegexMatchCollection,
        HeapObject::RegexMatch(_) => ObjectKind::RegexMatch,
        HeapObject::RegexGroupCollection(_) => ObjectKind::RegexGroupCollection,
        HeapObject::RegexGroup(_) => ObjectKind::RegexGroup,
        HeapObject::RegexSearchResult(_) => ObjectKind::RegexSearchResult,
        HeapObject::RegexSearchGroup(_) => ObjectKind::RegexSearchGroup,
        HeapObject::HttpConnection(_) => ObjectKind::HttpConnection,
        HeapObject::HttpRequest(_) => ObjectKind::HttpRequest,
        HeapObject::HttpResponse(_) => ObjectKind::HttpResponse,
        HeapObject::InternetProxy(_) => ObjectKind::InternetProxy,
        HeapObject::ErrorInfo(_) => ObjectKind::ErrorInfo,
        HeapObject::Host { id, .. } => ObjectKind::Host(*id),
        HeapObject::Decimal(_)
        | HeapObject::String(_)
        | HeapObject::Ref(_)
        | HeapObject::BoundMethod { .. }
        | HeapObject::Callable(_)
        | HeapObject::Iterator(_)
        | HeapObject::ModuleRef(_)
        | HeapObject::Type { .. }
        | HeapObject::Script { .. }
        | HeapObject::Uuid { .. }
        | HeapObject::ScriptInstance { .. } => ObjectKind::Other,
    })
}
