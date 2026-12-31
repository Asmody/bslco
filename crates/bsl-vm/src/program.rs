use std::collections::HashMap;
use std::path::{Path, PathBuf};

use bsl_ir::{BytecodeModule, FuncId, GlobalId};
use bsl_semantics::{ExportId, ExportKind, LinkedProgram, ModuleId, ParamInfo, SymbolId};

use crate::error::VmBuildError;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VmExportKind {
    Var,
    Method,
}

#[derive(Debug, Clone, PartialEq)]
pub struct VmExport {
    pub id: ExportId,
    pub name: String,
    pub kind: VmExportKind,
    pub target_symbol: Option<SymbolId>,
    /// Export signature, retained so dynamically compiled scripts can be
    /// bound against already-loaded modules (arity checks).
    pub params: Vec<ParamInfo>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct VmModule {
    pub id: ModuleId,
    pub name: String,
    pub bytecode: BytecodeModule,
    pub entry_function: FuncId,
    pub exports: Vec<VmExport>,
    pub exports_by_lower: HashMap<String, usize>,
    pub symbol_functions: HashMap<SymbolId, FuncId>,
    pub functions_by_lower: HashMap<String, FuncId>,
    pub global_symbols: HashMap<SymbolId, GlobalId>,
    pub module_objects: HashMap<String, ModuleId>,
    /// Source text retained for error descriptions and diagnostics.
    pub source_text: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct VmProgram {
    pub modules: Vec<VmModule>,
    /// Source file path for each module, indexed by `ModuleId`; `None` for
    /// modules without a backing file (for example source-string scripts).
    pub module_paths: Vec<Option<PathBuf>>,
    /// Entry/start scenario path metadata used by `СтартовыйСценарий()`.
    pub start_script_path: Option<PathBuf>,
    /// Lowercase module-name index for O(1) `module_by_name` lookups.
    pub module_by_lower: HashMap<String, ModuleId>,
    /// Class symbols of loaded OneScript libraries: `(name, module)` pairs.
    pub class_symbols: Vec<(String, ModuleId)>,
    /// Class-only library modules whose bodies run per instance, not at
    /// module initialization.
    pub class_only_modules: Vec<ModuleId>,
}

impl VmProgram {
    pub fn from_linked(
        program: &LinkedProgram,
        bytecodes: Vec<BytecodeModule>,
    ) -> Result<VmProgram, VmBuildError> {
        if bytecodes.len() != program.modules.len() {
            return Err(VmBuildError {
                message: format!(
                    "Количество модулей байткода ({}) не совпадает с количеством связанных модулей ({})",
                    bytecodes.len(),
                    program.modules.len()
                ),
            });
        }
        let mut modules = Vec::with_capacity(bytecodes.len());
        let mut module_by_lower = HashMap::with_capacity(bytecodes.len());
        for (index, bytecode) in bytecodes.into_iter().enumerate() {
            let id = index as ModuleId;
            if let Err(errors) = bytecode.validate() {
                let details = errors
                    .iter()
                    .map(|error| format!("{}: {}", error.code, error.message))
                    .collect::<Vec<_>>()
                    .join("; ");
                return Err(VmBuildError {
                    message: format!("Ошибка валидации байткода модуля {id}: {details}"),
                });
            }
            if let Some(bytecode_id) = bytecode.module_id {
                if bytecode_id != id {
                    return Err(VmBuildError {
                        message: format!(
                            "Идентификатор модуля байткода {bytecode_id} не совпадает с ожидаемым {id}"
                        ),
                    });
                }
            }
            let name = program
                .module_exports(id)
                .map(|exports| exports.name.clone())
                .unwrap_or_else(|| bytecode.name.clone());
            let exports: Vec<VmExport> = program
                .module_exports(id)
                .map(|module_exports| {
                    module_exports
                        .exports
                        .iter()
                        .map(|export| VmExport {
                            id: export.id,
                            name: export.name.clone(),
                            kind: match export.kind {
                                ExportKind::Var => VmExportKind::Var,
                                ExportKind::Method => VmExportKind::Method,
                            },
                            target_symbol: export.target_symbol,
                            params: export.params.clone(),
                        })
                        .collect()
                })
                .unwrap_or_default();

            let mut symbol_functions = HashMap::new();
            let mut functions_by_lower: HashMap<String, FuncId> = HashMap::new();
            for (function_index, function) in bytecode.functions.iter().enumerate() {
                if function.id as usize != function_index {
                    return Err(VmBuildError {
                        message: format!(
                            "Некорректный идентификатор функции {} в модуле '{name}'",
                            function.id
                        ),
                    });
                }
                if let Some(symbol) = function.symbol {
                    symbol_functions.insert(symbol, function.id);
                }
                if !function.name.starts_with('$') {
                    functions_by_lower
                        .entry(function.name.to_lowercase())
                        .or_insert(function.id);
                }
            }
            let exports_by_lower: HashMap<String, usize> = exports
                .iter()
                .enumerate()
                .map(|(index, export)| (export.name.to_lowercase(), index))
                .collect();
            let mut global_symbols = HashMap::new();
            for (global_index, global) in bytecode.globals.iter().enumerate() {
                if global_index > u32::MAX as usize {
                    return Err(VmBuildError {
                        message: format!(
                            "Некорректный идентификатор глобальной переменной {global_index} в модуле '{name}'"
                        ),
                    });
                }
                global_symbols.insert(global.symbol, global_index as GlobalId);
            }
            let entry_function = bytecode
                .functions
                .iter()
                .find(|function| function.name == "$entry")
                .map(|function| function.id);
            let Some(entry_function) = entry_function else {
                return Err(VmBuildError {
                    message: format!("Модуль '{name}' не содержит функции входа $entry"),
                });
            };
            module_by_lower
                .entry(bsl_runtime::ops::lower_name(&name).into_owned())
                .or_insert(id);
            modules.push(VmModule {
                id,
                name,
                bytecode,
                entry_function,
                exports,
                exports_by_lower,
                symbol_functions,
                functions_by_lower,
                global_symbols,
                module_objects: program
                    .modules
                    .get(index)
                    .map(|module| module.module_objects.clone())
                    .unwrap_or_default(),
                source_text: None,
            });
        }
        let module_paths = vec![None; modules.len()];
        Ok(VmProgram {
            modules,
            module_paths,
            start_script_path: None,
            module_by_lower,
            class_symbols: program.class_symbols.clone(),
            class_only_modules: program.class_only_modules.clone(),
        })
    }

    pub fn set_module_path(&mut self, id: ModuleId, path: PathBuf) {
        let index = id as usize;
        if index >= self.module_paths.len() {
            self.module_paths.resize(index + 1, None);
        }
        self.module_paths[index] = Some(path);
    }

    pub fn module_path(&self, id: ModuleId) -> Option<&Path> {
        self.module_paths
            .get(id as usize)
            .and_then(|path| path.as_deref())
    }

    pub fn set_module_source(&mut self, id: ModuleId, source: String) {
        if let Some(module) = self.modules.get_mut(id as usize) {
            module.source_text = Some(source);
        }
    }

    pub fn module_source(&self, id: ModuleId) -> Option<&str> {
        self.modules
            .get(id as usize)
            .and_then(|module| module.source_text.as_deref())
    }

    /// Appends a dynamically compiled module, assigning it the next module id.
    pub fn push_dynamic_module(&mut self, mut module: VmModule) -> ModuleId {
        let id = self.modules.len() as ModuleId;
        module.id = id;
        let lower = bsl_runtime::ops::lower_name(&module.name).into_owned();
        self.modules.push(module);
        self.module_paths.push(None);
        self.module_by_lower.entry(lower).or_insert(id);
        id
    }

    /// Appends an internal dynamic snippet module without registering its name
    /// in the module-name index.
    pub fn push_snippet_module(&mut self, mut module: VmModule) -> ModuleId {
        let id = self.modules.len() as ModuleId;
        module.id = id;
        self.modules.push(module);
        self.module_paths.push(None);
        id
    }

    /// Replaces the contents of an existing snippet module slot.
    pub fn replace_snippet_module(&mut self, id: ModuleId, mut module: VmModule) {
        let index = id as usize;
        module.id = id;
        self.modules[index] = module;
        if index >= self.module_paths.len() {
            self.module_paths.resize(index + 1, None);
        }
        self.module_paths[index] = None;
    }

    pub fn module(&self, id: ModuleId) -> Option<&VmModule> {
        self.modules.get(id as usize)
    }

    pub fn module_by_name(&self, name: &str) -> Option<ModuleId> {
        let lower = bsl_runtime::ops::lower_name(name);
        self.module_by_lower.get(lower.as_ref()).copied()
    }

    pub fn export(&self, module: ModuleId, id: ExportId) -> Option<&VmExport> {
        self.module(module)?
            .exports
            .iter()
            .find(|export| export.id == id)
    }

    pub fn export_by_name(&self, module: ModuleId, name: &str) -> Option<&VmExport> {
        let module = self.module(module)?;
        let lower = bsl_runtime::ops::lower_name(name);
        let index = module.exports_by_lower.get(lower.as_ref()).copied()?;
        module.exports.get(index)
    }

    pub fn function_for_symbol(&self, module: ModuleId, symbol: SymbolId) -> Option<FuncId> {
        self.module(module)?.symbol_functions.get(&symbol).copied()
    }

    pub fn entry_function(&self, module: ModuleId) -> FuncId {
        self.module(module)
            .map(|module| module.entry_function)
            .unwrap_or(0)
    }
}
