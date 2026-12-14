//! Opaque handle management for SWPL values

use alloc::sync::Arc;
use core::{fmt, marker::PhantomData};

use crate::runtime::RuntimeInner;
use crate::value::Value;

/// Opaque handle to a SWPL value managed by the runtime.
///
/// This is the primary way to refer to SWPL values across FFI boundaries.
/// The handle is reference-counted and tied to a specific runtime instance.
#[derive(Clone)]
pub struct SwplHandle {
    inner: Arc<SwplHandleInner>,
}

impl SwplHandle {
    /// Create a new handle from a value and runtime
    pub(crate) fn new(value: Value, runtime: Arc<RuntimeInner>) -> Self {
        Self {
            inner: Arc::new(SwplHandleInner {
                value,
                runtime,
            }),
        }
    }

    /// Get the underlying value (borrows)
    pub fn value(&self) -> &Value {
        &self.inner.value
    }

    /// Get the runtime this handle belongs to
    pub fn runtime(&self) -> &Arc<RuntimeInner> {
        &self.inner.runtime
    }

    /// Try to convert to a concrete Rust type
    pub fn try_into<T>(&self) -> Result<T, crate::error::SwplError>
    where
        T: crate::value::FromValue,
    {
        T::from_value(&self.inner.value)
    }

    /// Check if this handle is from the same runtime as another
    pub fn same_runtime(&self, other: &SwplHandle) -> bool {
        Arc::ptr_eq(&self.inner.runtime, &other.inner.runtime)
    }
}

impl fmt::Debug for SwplHandle {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SwplHandle")
            .field("value", &self.inner.value)
            .finish()
    }
}

/// Internal handle storage
pub struct SwplHandleInner {
    value: Value,
    runtime: Arc<RuntimeInner>,
}

impl SwplHandleInner {
    pub fn new(value: Value, runtime: Arc<RuntimeInner>) -> Self {
        Self { value, runtime }
    }
}

/// A handle that owns its value (for returning from FFI calls)
#[derive(Debug)]
pub struct OwnedHandle {
    inner: SwplHandleInner,
}

impl OwnedHandle {
    pub fn new(value: Value, runtime: Arc<RuntimeInner>) -> Self {
        Self {
            inner: SwplHandleInner::new(value, runtime),
        }
    }

    pub fn into_handle(self) -> SwplHandle {
        SwplHandle {
            inner: Arc::new(self.inner),
        }
    }

    pub fn value(&self) -> &Value {
        &self.inner.value
    }
}

/// Typed handle for compile-time type safety
#[derive(Debug, Clone)]
pub struct TypedHandle<T> {
    handle: SwplHandle,
    _phantom: PhantomData<T>,
}

impl<T> TypedHandle<T> {
    pub fn new(handle: SwplHandle) -> Self {
        Self {
            handle,
            _phantom: PhantomData,
        }
    }

    pub fn handle(&self) -> &SwplHandle {
        &self.handle
    }

    pub fn into_handle(self) -> SwplHandle {
        self.handle
    }
}

impl<T> core::ops::Deref for TypedHandle<T> {
    type Target = SwplHandle;

    fn deref(&self) -> &Self::Target {
        &self.handle
    }
}

impl<T: crate::value::FromValue> TypedHandle<T> {
    pub fn get(&self) -> Result<T, crate::error::SwplError> {
        self.handle.try_into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::value::Value;
    use crate::runtime::Runtime;

    #[test]
    fn test_handle_creation() {
        let rt = Runtime::new(crate::runtime::RuntimeConfig::default()).unwrap();
        let val = Value::Int(42);
        let handle = SwplHandle::new(val, rt.inner());
        assert_eq!(*handle.value(), Value::Int(42));
    }

    #[test]
    fn handle_clone_shares_value() {
        let rt = Runtime::new(crate::runtime::RuntimeConfig::default()).unwrap();
        let handle1 = SwplHandle::new(Value::Int(42), rt.inner());
        let handle2 = handle1.clone();
        assert!(handle1.same_runtime(&handle2));
    }
}