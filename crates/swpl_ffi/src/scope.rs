//! Scope management for variable bindings in SWPL FFI

use alloc::{collections::BTreeMap, string::String, sync::Arc};
use core::cell::RefCell;

use crate::error::{SwplError, SwplErrorCode, SwplResult};
use crate::runtime::RuntimeInner;
use crate::value::{Value, ValueKind, FromValue, IntoValue};

/// A scope for variable bindings, tied to a specific runtime
#[derive(Debug, Clone)]
pub struct Scope {
    runtime: Arc<RuntimeInner>,
    bindings: Arc<RefCell<BTreeMap<String, Value>>>,
    parent: Option<Arc<Scope>>,
}

impl Scope {
    /// Create a new empty scope
    pub fn new(runtime: Arc<RuntimeInner>) -> Self {
        Self {
            runtime,
            bindings: Arc::new(RefCell::new(BTreeMap::new())),
            parent: None,
        }
    }

    /// Create a child scope that inherits from this one
    pub fn child(&self) -> Self {
        Self {
            runtime: self.runtime.clone(),
            bindings: Arc::new(RefCell::new(BTreeMap::new())),
            parent: Some(Arc::new(self.clone())),
        }
    }

    /// Bind a variable in this scope
    pub fn bind(&self, name: impl Into<String>, value: impl IntoValue) -> SwplResult<()> {
        let mut bindings = self.bindings.borrow_mut();
        bindings.insert(name.into(), value.into_value());
        Ok(())
    }

    /// Get a variable from this scope (or parent scopes)
    pub fn get(&self, name: &str) -> SwplResult<Value> {
        // Check this scope first
        if let Some(v) = self.bindings.borrow().get(name) {
            return Ok(v.clone());
        }
        // Check parent scopes
        if let Some(parent) = &self.parent {
            return parent.get(name);
        }
        Err(SwplError::new(
            SwplErrorCode::KeyError,
            format!("variable '{}' not found in scope", name),
        ))
    }

    /// Get a variable with type conversion
    pub fn get_typed<T: crate::value::FromValue>(&self, name: &str) -> SwplResult<T> {
        let v = self.get(name)?;
        T::from_value(&v)
    }

    /// Check if a variable exists in this scope (not parents)
    pub fn has_local(&self, name: &str) -> bool {
        self.bindings.borrow().contains_key(name)
    }

    /// Check if a variable exists in this scope or parents
    pub fn has(&self, name: &str) -> bool {
        self.bindings.borrow().contains_key(name) ||
        self.parent.as_ref().map_or(false, |p| p.has(name))
    }

    /// Unbind a variable from this scope only
    pub fn unbind(&self, name: &str) -> SwplResult<()> {
        let mut bindings = self.bindings.borrow_mut();
        if bindings.remove(name).is_some() {
            Ok(())
        } else {
            Err(SwplError::new(
                SwplErrorCode::KeyError,
                format!("variable '{}' not found in scope", name),
            ))
        }
    }

    /// Clear all bindings in this scope
    pub fn clear(&self) {
        self.bindings.borrow_mut().clear();
    }

    /// Get all local binding names
    pub fn local_names(&self) -> Vec<String> {
        self.bindings.borrow().keys().cloned().collect()
    }

    /// Get the runtime this scope belongs to
    pub fn runtime(&self) -> &Arc<RuntimeInner> {
        &self.runtime
    }

    /// Merge another scope into this one (shallow copy)
    pub fn merge(&self, other: &Scope) -> SwplResult<()> {
        if !Arc::ptr_eq(&self.runtime, &other.runtime) {
            return Err(SwplError::new(
                SwplErrorCode::InvalidOperation,
                "cannot merge scopes from different runtimes",
            ));
        }
        let mut bindings = self.bindings.borrow_mut();
        for (k, v) in other.bindings.borrow().iter() {
            bindings.insert(k.clone(), v.clone());
        }
        Ok(())
    }
}

impl Scope {
    /// Create a scope with initial bindings
    pub fn with_bindings(runtime: Arc<RuntimeInner>, bindings: Vec<(String, Value)>) -> Self {
        let scope = Self::new(runtime);
        for (name, value) in bindings {
            scope.bind(name, value).ok();
        }
        scope
    }

    /// Execute a closure with this scope as the active scope
    pub fn with<F, R>(&self, f: F) -> R
    where
        F: FnOnce(&Scope) -> R,
    {
        f(self)
    }
}

impl Default for Scope {
    fn default() -> Self {
        // This requires a runtime - use a dummy for default
        // In practice, always use Scope::new(runtime)
        panic!("Scope::default() not supported - use Scope::new(runtime)")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::runtime::Runtime;
    use crate::value::Value;

    #[test]
    fn test_scope_basic() {
        let rt = Runtime::new(crate::runtime::RuntimeConfig::default()).unwrap();
        let scope = Scope::new(rt.inner());

        scope.bind("x", 42i64).unwrap();
        scope.bind("y", "hello").unwrap();

        assert_eq!(scope.get_typed::<i64>("x").unwrap(), 42);
        assert_eq!(scope.get_typed::<String>("y").unwrap(), "hello");
    }

    #[test]
    fn test_scope_shadowing() {
        let rt = Runtime::new(crate::runtime::RuntimeConfig::default()).unwrap();
        let parent = Scope::new(rt.inner());
        parent.bind("x", 100i64).unwrap();

        let child = parent.child();
        child.bind("x", 200i64).unwrap();

        // Child sees its own binding
        assert_eq!(child.get_typed::<i64>("x").unwrap(), 200);
        // Parent still sees original
        assert_eq!(parent.get_typed::<i64>("x").unwrap(), 100);
    }

    #[test]
    fn test_scope_inheritance() {
        let rt = Runtime::new(crate::runtime::RuntimeConfig::default()).unwrap();
        let parent = Scope::new(rt.inner());
        parent.bind("shared", "from parent").unwrap();

        let child = parent.child();
        child.bind("local", "from child").unwrap();

        // Child can see parent's binding
        assert_eq!(child.get_typed::<String>("shared").unwrap(), "from parent");
        // Child's own binding
        assert_eq!(child.get_typed::<String>("local").unwrap(), "from child");
        // Parent cannot see child's binding
        assert!(parent.get("local").is_err());
    }
}