use std::borrow::Cow;
use std::collections::HashMap;

use crate::symbols::ParamInfo;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct TypeId(pub u32);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct GlobalFunctionId(pub u32);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct GlobalPropertyId(pub u32);

pub(crate) fn names_equal(a: &str, b: &str) -> bool {
    if a == b {
        return true;
    }
    if a.is_ascii() && b.is_ascii() {
        return a.eq_ignore_ascii_case(b);
    }
    a.chars()
        .flat_map(char::to_lowercase)
        .eq(b.chars().flat_map(char::to_lowercase))
}

pub(crate) fn lower_name_cow(name: &str) -> Cow<'_, str> {
    if name.chars().all(|character| !character.is_uppercase()) {
        Cow::Borrowed(name)
    } else {
        Cow::Owned(name.to_lowercase())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MethodInfo {
    pub name: String,
    pub aliases: Vec<String>,
    pub params: Vec<ParamInfo>,
    pub is_function: bool,
}

impl MethodInfo {
    pub fn new(name: &str, params: Vec<ParamInfo>, is_function: bool) -> Self {
        Self {
            name: name.to_string(),
            aliases: Vec::new(),
            params,
            is_function,
        }
    }

    pub fn alias(mut self, alias: &str) -> Self {
        self.aliases.push(alias.to_string());
        self
    }

    pub fn matches_name(&self, name: &str) -> bool {
        names_equal(&self.name, name) || self.aliases.iter().any(|a| names_equal(a, name))
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PropertyInfo {
    pub name: String,
    pub aliases: Vec<String>,
}

impl PropertyInfo {
    pub fn matches_name(&self, name: &str) -> bool {
        names_equal(&self.name, name) || self.aliases.iter().any(|a| names_equal(a, name))
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TypeInfo {
    pub id: TypeId,
    pub name: String,
    pub aliases: Vec<String>,
    pub constructible: bool,
    pub methods: Vec<MethodInfo>,
    pub properties: Vec<PropertyInfo>,
}

impl TypeInfo {
    pub fn matches_name(&self, name: &str) -> bool {
        names_equal(&self.name, name) || self.aliases.iter().any(|a| names_equal(a, name))
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GlobalFunctionInfo {
    pub id: GlobalFunctionId,
    pub name: String,
    pub aliases: Vec<String>,
    pub params: Vec<ParamInfo>,
    pub is_function: bool,
}

impl GlobalFunctionInfo {
    pub fn matches_name(&self, name: &str) -> bool {
        names_equal(&self.name, name) || self.aliases.iter().any(|a| names_equal(a, name))
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GlobalPropertyInfo {
    pub id: GlobalPropertyId,
    pub name: String,
    pub aliases: Vec<String>,
}

impl GlobalPropertyInfo {
    pub fn matches_name(&self, name: &str) -> bool {
        names_equal(&self.name, name) || self.aliases.iter().any(|a| names_equal(a, name))
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ContextRegistry {
    types: Vec<TypeInfo>,
    global_functions: Vec<GlobalFunctionInfo>,
    global_properties: Vec<GlobalPropertyInfo>,
    type_lookup: HashMap<String, TypeId>,
    global_function_lookup: HashMap<String, GlobalFunctionId>,
    global_property_lookup: HashMap<String, GlobalPropertyId>,
}

impl ContextRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn register_type(&mut self, name: &str, aliases: &[&str], constructible: bool) -> TypeId {
        let id = TypeId(self.types.len() as u32);
        self.type_lookup
            .entry(name.to_lowercase())
            .or_insert(id);
        for alias in aliases {
            self.type_lookup
                .entry(alias.to_lowercase())
                .or_insert(id);
        }
        self.types.push(TypeInfo {
            id,
            name: name.to_string(),
            aliases: aliases.iter().map(|s| s.to_string()).collect(),
            constructible,
            methods: Vec::new(),
            properties: Vec::new(),
        });
        id
    }

    pub fn register_type_method(&mut self, type_id: TypeId, method: MethodInfo) {
        self.types[type_id.0 as usize].methods.push(method);
    }

    pub fn register_global_function(
        &mut self,
        name: &str,
        aliases: &[&str],
        params: Vec<ParamInfo>,
        is_function: bool,
    ) -> GlobalFunctionId {
        let id = GlobalFunctionId(self.global_functions.len() as u32);
        self.global_function_lookup
            .entry(name.to_lowercase())
            .or_insert(id);
        for alias in aliases {
            self.global_function_lookup
                .entry(alias.to_lowercase())
                .or_insert(id);
        }
        self.global_functions.push(GlobalFunctionInfo {
            id,
            name: name.to_string(),
            aliases: aliases.iter().map(|s| s.to_string()).collect(),
            params,
            is_function,
        });
        id
    }

    pub fn register_global_property(&mut self, name: &str, aliases: &[&str]) -> GlobalPropertyId {
        let id = GlobalPropertyId(self.global_properties.len() as u32);
        self.global_property_lookup
            .entry(name.to_lowercase())
            .or_insert(id);
        for alias in aliases {
            self.global_property_lookup
                .entry(alias.to_lowercase())
                .or_insert(id);
        }
        self.global_properties.push(GlobalPropertyInfo {
            id,
            name: name.to_string(),
            aliases: aliases.iter().map(|s| s.to_string()).collect(),
        });
        id
    }

    pub fn find_type(&self, name: &str) -> Option<&TypeInfo> {
        let key = lower_name_cow(name);
        let id = *self.type_lookup.get(key.as_ref())?;
        self.types.get(id.0 as usize)
    }

    pub fn find_global_function(&self, name: &str) -> Option<&GlobalFunctionInfo> {
        let key = lower_name_cow(name);
        let id = *self.global_function_lookup.get(key.as_ref())?;
        self.global_functions.get(id.0 as usize)
    }

    pub fn find_global_property(&self, name: &str) -> Option<&GlobalPropertyInfo> {
        let key = lower_name_cow(name);
        let id = *self.global_property_lookup.get(key.as_ref())?;
        self.global_properties.get(id.0 as usize)
    }

    pub fn types(&self) -> &[TypeInfo] {
        &self.types
    }

    pub fn global_functions(&self) -> &[GlobalFunctionInfo] {
        &self.global_functions
    }

    pub fn global_properties(&self) -> &[GlobalPropertyInfo] {
        &self.global_properties
    }
}
