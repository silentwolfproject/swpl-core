//! Module management for SWPL FFI

use alloc::{string::String, vec::Vec, sync::Arc, collections::BTreeMap};
use core::cell::RefCell;

use crate::error::{SwplError, SwplErrorCode, SwplResult};
use crate::runtime::RuntimeInner;
use crate::value::{Value, FromValue, IntoValue};
use crate::scope::Scope;
use crate::handle::SwplHandle;

/// A loaded SWPL module
#[derive(Debug, Clone)]
pub struct Module {
    runtime: Arc<RuntimeInner>,
    name: String,
    exports: Arc<RefCell<BTreeMap<String, Value>>>,
    scope: Scope,
}

impl Module {
    /// Create a new module (internal use)
    pub(crate) fn new(runtime: Arc<RuntimeInner>, name: String, scope: Scope) -> Self {
        Self {
            runtime,
            name,
            exports: Arc::new(RefCell::new(alloc::collections::BTreeMap::new())),
            scope,
        }
    }

    /// Get the module name
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Get an exported value by name
    pub fn get_export(&self, name: &str) -> SwplResult<Value> {
        self.exports.borrow().get(name)
            .cloned()
            .ok_or_else(|| SwplError::new(
                crate::error::SwplErrorCode::KeyError,
                format!("module '{}' has no export '{}'", self.name, name),
            ))
    }

    /// Get an export with type conversion
    pub fn get_export_typed<T: crate::value::FromValue>(&self, name: &str) -> SwplResult<T> {
        let v = self.get_export(name)?;
        T::from_value(&v)
    }

    /// Call a function exported by this module
    pub fn call(&self, name: &str, args: &[Value]) -> SwplResult<Value> {
        let func = self.get_export(name)?;
        // In real implementation, would invoke the function
        Err(crate::error::SwplError::new(
            crate::error::SwplErrorCode::NotImplementedError,
            "module function call not yet implemented",
        ))
    }

    /// Get the module's scope (for accessing internal state)
    pub fn scope(&self) -> &Scope {
        &self.scope
    }

    /// Get a mutable reference to the module's scope
    pub fn scope_mut(&mut self) -> &mut Scope {
        &mut self.scope
    }

    /// List all exported names
    pub fn exports(&self) -> Vec<String> {
        self.exports.borrow().keys().cloned().collect()
    }

    /// Get the module's runtime
    pub fn runtime(&self) -> &crate::runtime::RuntimeInner {
        &self.runtime
    }
}

/// Module loader for discovering and loading modules
pub struct ModuleLoader {
    runtime: Arc<RuntimeInner>,
    search_paths: Vec<String>,
    loaded: Arc<RefCell<alloc::collections::BTreeMap<String, Module>>>,
}

impl ModuleLoader {
    /// Create a new module loader
    pub fn new(runtime: Arc<RuntimeInner>, search_paths: Vec<String>) -> Self {
        Self {
            runtime,
            search_paths,
            loaded: Arc::new(RefCell::new(alloc::collections::BTreeMap::new())),
        }
    }

    /// Load a module by name
    pub fn load(&self, name: &str) -> SwplResult<Module> {
        // Check if already loaded
        if let Some(m) = self.loaded.borrow().get(name) {
            return Ok(m.clone());
        }

        // Try to find the module
        let path = self.find_module(name)?;
        
        // Load the module (placeholder - real implementation would parse/execute)
        let module = self.load_from_path(name, &path)?;
        
        // Cache and return
        self.loaded.borrow_mut().insert(name.to_string(), module.clone());
        Ok(module)
    }

    /// Find a module file by name
    fn find_module(&self, name: &str) -> SwplResult<String> {
        // Check search paths
        for path in &self.search_paths {
            let candidate = format!("{}/{}.swpl", path, name.replace('.', "/"));
            if std::path::Path::new(&candidate).exists() {
                return Ok(candidate);
            }
            // Also check for package directories
            let pkg_candidate = format!("{}/{}/__init__.swpl", path, name.replace('.', "/"));
            if std::path::Path::new(&pkg_candidate).exists() {
                return Ok(pkg_candidate);
            }
        }

        Err(crate::error::SwplError::new(
            crate::error::SwplErrorCode::ModuleNotFoundError,
            format!("module '{}' not found in search paths", name),
        ))
    }

    /// Load a module from a specific file path
    fn load_from_path(&self, name: &str, path: &str) -> SwplResult<crate::module::Module> {
        // Placeholder - real implementation would:
        // 1. Read the file
        // 2. Parse it
        // 3. Type-check
        // 4. Execute in a new scope
        // 5. Extract exports
        
        let scope = Scope::new(self.runtime.clone());
        let module = Module::new(self.runtime.clone(), name.to_string(), scope);
        
        // For now, just return empty module
        Ok(module)
    }

    /// Reload a module (for development)
    pub fn reload(&self, name: &str) -> SwplResult<Module> {
        self.loaded.borrow_mut().remove(name);
        self.load(name)
    }

    /// Get all loaded module names
    pub fn loaded_modules(&self) -> Vec<String> {
        self.loaded.borrow().keys().cloned().collect()
    }

    /// Add a search path
    pub fn add_search_path(&mut self, path: String) {
        self.search_paths.push(path);
    }
}

/// Module builder for creating modules programmatically
pub struct ModuleBuilder {
    runtime: Arc<RuntimeInner>,
    name: String,
    exports: BTreeMap<String, Value>,
    init_code: Option<String>,
}

impl ModuleBuilder {
    pub fn new(runtime: Arc<RuntimeInner>, name: impl Into<String>) -> Self {
        Self {
            runtime,
            name: name.into(),
            exports: BTreeMap::new(),
            init_code: None,
        }
    }

    /// Add an exported value
    pub fn export(mut self, name: impl Into<String>, value: impl IntoValue) -> Self {
        self.exports.insert(name.into(), value.into_value());
        self
    }

    /// Add an exported function (placeholder)
    pub fn export_fn(mut self, name: impl Into<String>, _func: fn(&[Value]) -> Value) -> Self {
        // In real implementation, would store the function
        self
    }

    /// Set initialization code to run when module is loaded
    pub fn init(mut self, code: impl Into<String>) -> Self {
        self.init_code = Some(code.into());
        self
    }

    /// Build the module
    pub fn build(self) -> SwplResult<Module> {
        let runtime = self.runtime.clone();
        let scope = Scope::new(runtime.clone());
        
        // Add exports to scope
        for (name, value) in &self.exports {
            scope.bind(name.clone(), value.clone()).ok();
        }
        
        // Run init code if provided
        if let Some(code) = self.init_code {
            // In real implementation, would execute the code
        }
        
        let mut module = Module::new(runtime, self.name, scope);
        
        // Move exports to module
        for (name, value) in self.exports {
            module.exports.borrow_mut().insert(name, value);
        }
        
        Ok(module)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::runtime::Runtime;

    #[test]
    fn test_module_builder() {
        let rt = Runtime::new(crate::runtime::RuntimeConfig::default()).unwrap();
        let module = ModuleBuilder::new(rt.inner(), "test")
            .export("CONSTANT", 42i64)
            .export("GREETING", "Hello, World!")
            .build()
            .unwrap();

        assert_eq!(module.name(), "test");
        assert_eq!(module.get_export_typed::<i64>("CONSTANT").unwrap(), 42);
    }

    #[test]
    fn test_module_exports() {
        let rt = Runtime::new(crate::runtime::RuntimeConfig::default()).unwrap();
        let mut module = ModuleBuilder::new(rt.inner(), "test")
            .export("x", 1)
            .export("y", 2)
            .build()
            .unwrap();

        let exports = module.exports();
        assert_eq!(exports.len(), 2);
        assert!(exports.contains(&"x".to_string()));
        assert!(exports.contains(&"y".to_string()));
    }
}