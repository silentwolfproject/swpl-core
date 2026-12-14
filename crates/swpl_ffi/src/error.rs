//! Error handling for SWPL FFI

use alloc::{string::String, vec::Vec};
use core::fmt;

/// SWPL error codes (compatible with C errno style)
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(i32)]
pub enum SwplErrorCode {
    /// No error
    Ok = 0,
    /// Generic runtime error
    RuntimeError = 1,
    /// Compilation error (syntax, type, etc.)
    CompileError = 2,
    /// Type mismatch
    TypeError = 3,
    /// Index out of bounds
    IndexError = 4,
    /// Key not found
    KeyError = 5,
    /// Attribute not found
    AttributeError = 6,
    /// Value error (invalid argument value)
    ValueError = 7,
    /// Division by zero
    ZeroDivisionError = 8,
    /// Overflow
    OverflowError = 9,
    /// Memory allocation failure
    MemoryError = 10,
    /// I/O error
    IoError = 11,
    /// Not implemented
    NotImplementedError = 12,
    /// Invalid operation
    InvalidOperation = 13,
    /// Module not found
    ModuleNotFoundError = 13,
    /// FFI boundary error
    FfiError = 14,
    /// Async/coroutine error
    CoroutineError = 15,
    /// Timeout
    TimeoutError = 16,
    /// Cancellation
    CancelledError = 17,
}

impl From<SwplErrorCode> for i32 {
    fn from(code: SwplErrorCode) -> Self {
        code as i32
    }
}

/// SWPL error with message and optional cause chain
#[derive(Debug, Clone)]
pub struct SwplError {
    code: SwplErrorCode,
    message: String,
    cause: Option<Box<SwplError>>,
}

impl SwplError {
    /// Create a new error with the given code and message
    pub fn new(code: SwplErrorCode, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
            cause: None,
        }
    }

    /// Create a new error with a cause
    pub fn with_cause(code: SwplErrorCode, message: impl Into<String>, cause: SwplError) -> Self {
        Self {
            code,
            message: message.into(),
            cause: Some(Box::new(cause)),
        }
    }

    /// Get the error code
    pub fn code(&self) -> SwplErrorCode {
        self.code
    }

    /// Get the error message
    pub fn message(&self) -> &str {
        &self.message
    }

    /// Get the cause chain
    pub fn cause(&self) -> Option<&SwplError> {
        self.cause.as_deref()
    }

    /// Convert to a C-compatible string (caller must free)
    #[cfg(feature = "std")]
    pub fn to_c_string(&self) -> alloc::ffi::CString {
        alloc::ffi::CString::new(self.message.as_bytes()).unwrap_or_else(|_| {
            alloc::ffi::CString::new("SWPL error (message conversion failed)").unwrap()
        })
    }
}

impl fmt::Display for SwplError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:?}: {}", self.code, self.message)?;
        if let Some(cause) = &self.cause {
            write!(f, " (caused by: {cause})")?;
        }
        Ok(())
    }
}

impl core::error::Error for SwplError {
    fn source(&self) -> Option<&(dyn core::error::Error + 'static)> {
        self.cause.as_deref()
    }
}

/// Result type alias for SWPL operations
pub type SwplResult<T> = Result<T, SwplError>;

/// Convenience macros for error creation
#[macro_export]
macro_rules! swpl_err {
    ($code:expr, $($arg:tt)*) => {
        $crate::error::SwplError::new($code, alloc::format!($($arg)*))
    };
    ($code:expr, $msg:expr, caused_by: $cause:expr) => {
        $crate::error::SwplError::with_cause($code, $msg, $cause)
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_error_creation() {
        let err = SwplError::new(SwplErrorCode::TypeError, "expected int, got str");
        assert_eq!(err.code(), SwplErrorCode::TypeError);
        assert_eq!(err.message(), "expected int, got str");
    }

    #[test]
    fn test_error_with_cause() {
        let cause = SwplError::new(SwplErrorCode::IoError, "file not found");
        let err = SwplError::with_cause(SwplErrorCode::RuntimeError, "failed to load module", cause);
        assert_eq!(err.code(), SwplErrorCode::RuntimeError);
        assert!(err.cause().is_some());
    }
}