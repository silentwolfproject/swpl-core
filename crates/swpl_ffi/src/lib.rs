//! SWPL Foreign Function Interface
//!
//! This crate provides safe, zero-cost abstractions for calling SWPL code from
//! C, Rust, and Python. It uses opaque handles and explicit lifetime management
//! to ensure memory safety across language boundaries.
//!
//! ## Design Principles
//!
//! 1. **Opaque Handles**: All SWPL objects are represented as opaque `SwplHandle`
//!    pointers. The Rust side manages memory via a precise mark/sweep GC.
//! 2. **Explicit Ownership**: Every handle creation has a matching `swpl_release`
//!    or is tied to a scope via `SwplScope`.
//! 3. **Type-Safe Marshaling**: Primitive types (int, float, bool, string) have
//!    direct ABI mappings. Complex types (lists, maps, objects) use tagged unions.
//! 4. **Error Handling**: All fallible operations return `SwplResult` with a
//!    discriminated union of success value or error code/message.
//! 5. **Thread Safety**: The runtime is not thread-safe by default. Use
//!    `swpl_runtime_lock`/`unlock` for multi-threaded access, or create
//!    independent runtime instances per thread.
//!
//! ## Quick Start (C)
//!
//! ```c
//! #include "swpl_ffi.h"
//!
//! int main() {
//!     SwplRuntime* rt = swpl_runtime_new();
//!     SwplHandle h = swpl_eval(rt, "42 + 58", NULL);
//!     int64_t result = swpl_to_int(h);
//!     printf("Result: %lld\n", result);
//!     swpl_release(h);
//!     swpl_runtime_free(rt);
//!     return 0;
//! }
//! ```
//!
//! ## Quick Start (Rust)
//!
//! ```rust
//! use swpl_ffi::{Runtime, Value, Error};
//!
//! fn main() -> Result<(), Error> {
//!     let rt = Runtime::new()?;
//!     let result = rt.eval("42 + 58")?;
//!     let n: i64 = result.try_into()?;
//!     println!("Result: {}", n);
//!     Ok(())
//! }
//! ```
//!
//! ## Quick Start (Python)
//!
//! ```python
//! import swpl
//!
//! rt = swpl.Runtime()
//! result = rt.eval("42 + 58")
//! print(f"Result: {result}")
//! ```

#![cfg_attr(not(feature = "std"), no_std)]
#![deny(unsafe_op_in_unsafe_fn, clippy::undocumented_unsafe_blocks)]

extern crate alloc;

#[cfg(feature = "python")]
pub mod python;

pub mod error;
pub mod handle;
pub mod runtime;
pub mod value;
pub mod scope;
pub mod module;
pub mod async_support;

// Re-export core types for convenience
pub use error::{SwplError, SwplResult};
pub use handle::{SwplHandle, SwplHandleInner};
pub use runtime::{Runtime, RuntimeConfig};
pub use value::{Value, ValueKind, IntoValue, FromValue};
pub use scope::Scope;
pub use module::Module;

/// SWPL FFI API version (major << 16 | minor << 8 | patch)
pub const SWPL_FFI_VERSION: u32 = (0 << 16) | (1 << 8) | 0;

/// Initialize the SWPL runtime globally (for single-threaded embedding).
/// Returns a handle to the default runtime.
#[cfg(feature = "std")]
pub fn init() -> SwplResult<Runtime> {
    Runtime::new(RuntimeConfig::default())
}

/// Initialize with custom configuration.
#[cfg(feature = "std")]
pub fn init_with(config: RuntimeConfig) -> SwplResult<Runtime> {
    Runtime::new(config)
}

/// Get the FFI API version.
pub fn version() -> u32 {
    SWPL_FFI_VERSION
}

// C-compatible API (for generating headers via cbindgen)
#[cfg(feature = "c_api")]
pub mod c_api {
    use super::*;
    use core::ffi::{c_char, c_int, c_void};

    /// Opaque runtime handle for C API
    pub type SwplRuntimeOpaque = *mut c_void;

    /// Opaque value handle for C API
    pub type SwplValueOpaque = *mut c_void;

    /// Error info for C API
    #[repr(C)]
    pub struct SwplErrorInfo {
        pub code: i32,
        pub message: *const c_char,
    }

    /// Result type for C API
    #[repr(C)]
    pub union SwplResultUnion {
        pub value: SwplValueOpaque,
        pub error: SwplErrorInfo,
    }

    #[repr(C)]
    pub struct SwplResult {
        pub is_ok: c_int,
        pub data: SwplResultUnion,
    }

    /// Create a new runtime
    #[no_mangle]
    pub unsafe extern "C" fn swpl_runtime_new() -> SwplRuntimeOpaque {
        match Runtime::new(RuntimeConfig::default()) {
            Ok(rt) => Box::into_raw(Box::new(rt)) as *mut c_void,
            Err(_) => core::ptr::null_mut(),
        }
    }

    /// Free a runtime
    #[no_mangle]
    pub unsafe extern "C" fn swpl_runtime_free(rt: SwplRuntimeOpaque) {
        if !rt.is_null() {
            drop(Box::from_raw(rt as *mut Runtime));
        }
    }

    /// Evaluate a SWPL expression string
    #[no_mangle]
    pub unsafe extern "C" fn swpl_eval(
        rt: SwplRuntimeOpaque,
        code: *const c_char,
        error_out: *mut SwplErrorInfo,
    ) -> SwplValueOpaque {
        let rt = &*(rt as *const Runtime);
        let code = core::ffi::CStr::from_ptr(code).to_str().unwrap_or("");
        match rt.eval(code) {
            Ok(v) => Box::into_raw(Box::new(v)) as *mut c_void,
            Err(e) => {
                if !error_out.is_null() {
                    *error_out = SwplErrorInfo {
                        code: e.code(),
                        message: e.to_c_string().into_raw(),
                    };
                }
                core::ptr::null_mut()
            }
        }
    }

    /// Convert value to int64
    #[no_mangle]
    pub unsafe extern "C" fn swpl_to_int(val: SwplValueOpaque) -> i64 {
        let val = &*(val as *const Value);
        val.try_into().unwrap_or(0)
    }

    /// Convert value to double
    #[no_mangle]
    pub unsafe extern "C" fn swpl_to_float(val: SwplValueOpaque) -> f64 {
        let val = &*(val as *const Value);
        val.try_into().unwrap_or(0.0)
    }

    /// Convert value to bool
    #[no_mangle]
    pub unsafe extern "C" fn swpl_to_bool(val: SwplValueOpaque) -> c_int {
        let val = &*(val as *const Value);
        val.try_into().unwrap_or(false) as c_int
    }

    /// Convert value to string (caller must free with swpl_string_free)
    #[no_mangle]
    pub unsafe extern "C" fn swpl_to_string(val: SwplValueOpaque) -> *mut c_char {
        let val = &*(val as *const Value);
        match val.try_into() {
            Ok(s) => core::ffi::CString::new(s).unwrap().into_raw(),
            Err(_) => core::ptr::null_mut(),
        }
    }

    /// Free a string returned by swpl_to_string
    #[no_mangle]
    pub unsafe extern "C" fn swpl_string_free(s: *mut c_char) {
        if !s.is_null() {
            drop(core::ffi::CString::from_raw(s));
        }
    }

    /// Release a value handle
    #[no_mangle]
    pub unsafe extern "C" fn swpl_release(val: SwplValueOpaque) {
        if !val.is_null() {
            drop(Box::from_raw(val as *mut Value));
        }
    }

    /// Call a function by name with arguments
    #[no_mangle]
    pub unsafe extern "C" fn swpl_call(
        rt: SwplRuntimeOpaque,
        name: *const c_char,
        args: *const SwplValueOpaque,
        argc: usize,
        error_out: *mut SwplErrorInfo,
    ) -> SwplValueOpaque {
        let rt = &*(rt as *const Runtime);
        let name = core::ffi::CStr::from_ptr(name).to_str().unwrap_or("");
        let args_slice = core::slice::from_raw_parts(args, argc);
        let args_vec: Vec<Value> = args_slice.iter().map(|p| (*(*p)).clone()).collect();

        match rt.call(name, &args_vec) {
            Ok(v) => Box::into_raw(Box::new(v)) as *mut c_void,
            Err(e) => {
                if !error_out.is_null() {
                    *error_out = SwplErrorInfo {
                        code: e.code(),
                        message: e.to_c_string().into_raw(),
                    };
                }
                core::ptr::null_mut()
            }
        }
    }

    /// Load a module from source file
    #[no_mangle]
    pub unsafe extern "C" fn swpl_load_module(
        rt: SwplRuntimeOpaque,
        path: *const c_char,
        error_out: *mut SwplErrorInfo,
    ) -> SwplValueOpaque {
        let rt = &*(rt as *const Runtime);
        let path = core::ffi::CStr::from_ptr(path).to_str().unwrap_or("");
        match rt.load_module(path) {
            Ok(m) => Box::into_raw(Box::new(m)) as *mut c_void,
            Err(e) => {
                if !error_out.is_null() {
                    *error_out = SwplErrorInfo {
                        code: e.code(),
                        message: e.to_c_string().into_raw(),
                    };
                }
                core::ptr::null_mut()
            }
        }
    }
}