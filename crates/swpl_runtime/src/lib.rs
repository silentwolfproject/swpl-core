//! SWPL Runtime Library
//!
//! This crate provides the low-level runtime for SWPL programs:
//! - Precise, non-moving mark/sweep garbage collector
//! - Object model with tagged value representation
//! - Native ABI for FFI (swpl_runtime.h)
//! - Builtin functions (string, list, map, I/O, etc.)
//! - Exception handling with stack unwinding
//!
//! The runtime is designed to be embedded in applications and called via
//! the C ABI defined in `swpl_runtime.h`. It can also be used directly
//! from Rust through the safe wrappers in `swpl_ffi`.

#![cfg_attr(not(feature = "std"), no_std)]
#![deny(unsafe_op_in_unsafe_fn, clippy::undocumented_unsafe_blocks)]

#[cfg(feature = "std")]
extern crate std;
#[cfg(not(feature = "std"))]
extern crate alloc;

// Public API modules
pub mod gc;
pub mod object;
pub mod value;
pub mod exception;
pub mod builtins;
pub mod ffi;
pub mod string;
pub mod list;
pub mod map;
pub mod io;
pub mod time;
pub mod process;
pub mod math;
pub mod random;

// Re-export core types
pub use gc::{Gc, GcHandle, Trace, TraceDescriptor};
pub use object::{SwplObject, SwplClass, SwplMethod};
pub use value::{SwplValue, SwplValueKind, SwplInt, SwplFloat, SwplBool, SwplStr};
pub use exception::{SwplException, SwplExceptionKind, swpl_try, swpl_catch};
pub use ffi::{
    SwplRuntime, SwplHandle, SwplAbiValue,
    swpl_runtime_new, swpl_runtime_free,
    swpl_eval, swpl_call, swpl_load_module,
    swpl_gc_collect, swpl_gc_stats,
};

/// Runtime ABI version
pub const SWPL_RUNTIME_ABI_VERSION: u32 = 5;

/// Initialize the runtime (called automatically by swpl_runtime_new)
#[cfg(feature = "std")]
pub fn init_runtime() -> Result<(), &'static str> {
    gc::init();
    builtins::register_all();
    Ok(())
}

/// Shutdown the runtime
#[cfg(feature = "std")]
pub fn shutdown_runtime() {
    gc::shutdown();
}

// C-compatible entry point for the generated entry point
#[no_mangle]
pub unsafe extern "C" fn swpl_user_main() -> i64 {
    // This is called from the generated C entry point
    // The actual main function is set up by the codegen
    0
}

/// Set a global string constant (used by codegen for string interning)
#[no_mangle]
pub unsafe extern "C" fn swpl_set_string(id: i64, value: *const core::ffi::c_char) {
    if value.is_null() { return; }
    let s = core::ffi::CStr::from_ptr(value).to_string_lossy().into_owned();
    string::intern(id, s);
}

/// Report an exception to stderr (used by generated code)
#[no_mangle]
pub unsafe extern "C" fn swpl_exception_report() -> i32 {
    exception::report_last()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_runtime_init() {
        init_runtime().unwrap();
        shutdown_runtime();
    }
}