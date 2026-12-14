# SWPL Cross-Language Interoperability Guide

This document describes how SWPL programs interoperate with other languages: Python, Rust, C/C++, and JavaScript/WASM.

---

## Table of Contents

1. [Overview](#overview)
2. [SWPL ↔ Python](#swpl--python)
3. [SWPL ↔ Rust](#swpl--rust)
4. [SWPL ↔ C/C++](#swpl--cc)
4. [SWPL ↔ JavaScript/WASM](#swpl--javascriptwasm)
5. [Type Mapping Tables](#type-mapping-tables)
5. [Error Handling](#error-handling)
5. [Performance Considerations](#performance-considerations)

---

## Overview

SWPL is designed for seamless interoperability. The core principles:

- **Zero-copy where possible**: Primitive values pass by value, objects by reference
- **Explicit ownership**: Clear lifetime semantics across language boundaries
- **Type safety**: Static types in SWPL map to dynamic types in Python, checked at boundaries
- **No hidden GC**: SWPL's precise GC cooperates with host language GC
- **Explicit FFI**: All cross-language calls are explicit, no hidden magic

---

## SWPL ↔ Python

### Embedding Python in SWPL

```swpl
from python import py_import, py_call, py_eval, PyObject

fn call_python() {
    # Import a module
    var requests = py_import("requests");
    
    # Call a function with arguments
    var response = py_call(requests.get, ["https://api.example.com"]);
    
    # Evaluate Python expression
    var result = py_eval("[x*x for x in range(10)]");
    
    # Access attributes
    var status = response.status_code;
    print(f"Status: {status}");
}
```

### Embedding SWPL in Python

```python
import swpl

# Compile and run SWPL code
swpl_code = """
fn add(a: int, b: int) -> int {
    return a + b;
}
fn main() {
    print(add(2, 3));
}
"""

rt = swpl.Runtime()
rt.eval(swpl_code)
rt.call("main")  # Prints: 5

# Call SWPL functions from Python
result = rt.call("add", 10, 20)  # Returns 30
```

### Python ↔ SWPL Type Mapping

| SWPL Type | Python Type | Notes |
|-----------|-------------|-------|
| `int` | `int` | 64-bit signed |
| `float` | `float` | 64-bit IEEE 754 |
| `bool` | `bool` | |
| `str` | `str` | UTF-8 |
| `list<T>` | `list` | Elements converted |
| `dict<K, V>` | `dict` | Keys/values converted |
| `Option<T>` | `Optional[T]` | `None` ↔ `None` |
| `Function` | `Callable` | Callable objects |
| `Class` | Custom type | Via `__swpl_class__` |
| `ptr` | `int` | Opaque pointer |
| `any` | `Any` | Dynamic type |

### Calling Python from SWPL (Builtins)

```swpl
# The SWPL stdlib provides Python integration
from python import (
    py_import,      # import module
    py_call,        # call function
    py_getattr,     # get attribute
    py_setattr,     # set attribute
    py_eval,        # eval expression
    py_str,         # convert to str
    py_int,         # convert to int
    py_bool,        # convert to bool
    py_list,        # convert to list
    py_dict,        # convert to dict
    py_len,         # len()
    py_iter,        # iter()
    py_next,        # next()
)

fn example() {
    var json = py_import("json");
    var data = py_call(json.loads, ['{"key": "value"}']);
    var value = py_getattr(data, "get")("key", "default");
    print(py_str(value));  # "value"
}
```

### Calling SWPL from Python

```python
import swpl

# Create runtime
rt = swpl.Runtime()

# Load SWPL module
rt.load_module("mymodule", """
fn process(items: list[str]) -> dict[str, int]:
    var counts = {};
    for item in items:
        if item in counts:
            counts[item] = counts[item] + 1;
        else:
            counts[item] = 1;
    return counts;
""")

# Call function
result = rt.call("process", ["a", "b", "a", "c"])
# Returns: {"a": 2, "b": 1, "c": 1}

# Pass Python objects
result = rt.call("process", ["x", "y", "x"])
```

### Data Conversion Rules

| Direction | SWPL → Python | Python → SWPL |
|-----------|---------------|---------------|
| `int` | `int` (64-bit) | `int` (truncated to 64-bit) |
| `float` | `float` | `float` |
| `bool` | `bool` | `bool` |
| `str` | `str` (UTF-8) | `str` (must be valid UTF-8) |
| `list<T>` | `list` | `list` (elements converted) |
| `dict<K,V>` | `dict` | `dict` (keys/values converted) |
| `Option<T>` | `None` or `T` | `None` or `T` |
| `Function` | `Callable` | `Callable` wrapped |
| `Class instance` | `SWPLObject` proxy | Not directly supported |
| `ptr` | `int` (address) | `int` (must be valid) |
| `any` | Dynamic | Dynamic |

### Exception Handling

```swpl
# SWPL exceptions in Python
try:
    rt.call("risky_function")
except swpl.SWPLException as e:
    print(f"SWPL Error: {e.message}")
    if e.type == "ValueError":
        # Handle specifically
        pass

# Python exceptions in SWPL
from python import py_catch

fn call_python_safely() {
    var result = py_catch({
        try:
            return py_call(risky_python_func, []);
        except ValueError as e:
            return {"error": "ValueError", "message": str(e)};
        except Exception as e:
            return {"error": "Exception", "message": str(e)};
    });
}
```

---

## SWPL ↔ Rust

### Calling Rust from SWPL (FFI)

```swpl
// Declare external Rust function
extern fn rust_compute(x: int, y: int) -> int link "mylib" as "compute";

// Or with custom C name
extern fn rust_process(data: ptr, len: int) -> int link "mylib" as "process_data";

// Use in SWPL
fn main() {
    var result = rust_compute(10, 20);
    print(result);
}
```

### Rust FFI Implementation

```rust
// mylib/src/lib.rs
use swpl_runtime::{SwplHandle, SwplAbiValue, SwplRuntime};

#[no_mangle]
pub extern "C" fn compute(x: i64, y: i64) -> i64 {
    x + y * 2
}

#[no_mangle]
pub extern "C" fn process_data(data: *const u8, len: u64) -> i64 {
    let slice = unsafe { std::slice::from_raw_parts(data, len as usize) };
    slice.iter().sum::<u8>() as i64
}

// For complex types, use SWPL ABI
#[no_mangle]
pub extern "C" fn swpl_rust_complex(input: SwplAbiValue) -> SwplAbiValue {
    // input.tag tells you the type
    // Return properly tagged value
    swpl_runtime::swpl_abi_value_new_int(42)
}
```

### Cargo.toml for FFI Library

```toml
[package]
name = "mylib"
version = "0.1.0"
edition = "2021"

[lib]
crate-type = ["cdylib", "staticlib"]

[dependencies]
swpl-runtime = { path = "../swpl_runtime" }  # or from crates.io
libc = "0.2"
```

### Calling SWPL from Rust

```rust
use swpl_runtime::{Runtime, Value};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let rt = Runtime::new()?;
    
    // Evaluate SWPL code
    rt.eval(r#"
        fn add(a: int, b: int) -> int {
            return a + b;
        }
    "#)?;
    
    // Call function
    let result = rt.call("add", &[Value::Int(10), Value::Int(20)])?;
    println!("Result: {:?}", result);  // Value::Int(30)
    
    Ok(())
}
```

### Type Mapping: SWPL ↔ Rust

| SWPL | Rust | Notes |
|------|------|-------|
| `int` | `i64` | |
| `float` | `f64` | |
| `bool` | `bool` | |
| `str` | `String` | UTF-8 |
| `list<T>` | `Vec<T>` | |
| `dict<K,V>` | `HashMap<K,V>` | |
| `Option<T>` | `Option<T>` | |
| `ptr` | `*mut c_void` | Opaque |
| `Function` | `Fn(&[Value]) -> Result<Value>` | Via trampoline |

---

## SWPL ↔ C/C++

### C API (swpl_runtime.h)

```c
#include "swpl_runtime.h"

// Initialize runtime
void swpl_sys_init(int argc, char** argv);

// Evaluate SWPL code
int64_t swpl_eval(const char* code);

// Call function by name
int64_t swpl_call(const char* name, int64_t* args, size_t argc);

// Global variable access
int64_t swpl_global_get(const char* name);
void swpl_global_set(const char* name, int64_t value);

// Exception handling
int swpl_exception_report(void);  // Returns 1 if exception pending
void swpl_exception_clear(void);
```

### C Example

```c
#include "swpl_runtime.h"
#include <stdio.h>

int main(int argc, char** argv) {
    swpl_sys_init(argc, argv);
    
    // Run SWPL code
    swpl_eval("fn add(a: int, b: int) -> int { return a + b; }");
    
    // Call function
    int64_t args[] = {10, 20};
    int64_t result = swpl_call("add", args, 2);
    printf("Result: %lld\n", result);  // 30
    
    // Check for exceptions
    if (swpl_exception_report()) {
        fprintf(stderr, "Exception occurred\n");
        return 1;
    }
    
    return 0;
}
```

### Building with CMake

```cmake
cmake_minimum_required(VERSION 3.16)
project(myapp)

find_library(SWPL_RUNTIME swpl_runtime REQUIRED)

add_executable(myapp main.c)
target_link_libraries(myapp ${SWPL_RUNTIME})
```

### C++ Wrapper

```cpp
#include "swpl_runtime.h"
#include <string>
#include <vector>
#include <stdexcept>

class SwplRuntime {
    bool initialized_;
    
public:
    SwplRuntime(int argc, char** argv) {
        swpl_sys_init(argc, argv);
        initialized_ = true;
    }
    
    ~SwplRuntime() {
        if (initialized_) {
            // Cleanup if needed
        }
    }
    
    template<typename... Args>
    int64_t call(const std::string& name, Args... args) {
        std::vector<int64_t> argv = {args...};
        int64_t result = swpl_call(name.c_str(), argv.data(), argv.size());
        if (swpl_exception_report()) {
            throw std::runtime_error("SWPL exception");
        }
        return result;
    }
    
    void eval(const std::string& code) {
        swpl_eval(code.c_str());
        if (swpl_exception_report()) {
            throw std::runtime_error("SWPL eval error");
        }
    }
};

// Usage
int main(int argc, char** argv) {
    SwplRuntime rt(argc, argv);
    rt.eval("fn add(a: int, b: int) -> int { return a + b; }");
    int64_t result = rt.call("add", 10, 20);
    // result == 30
}
```

### Type Mapping: SWPL ↔ C/C++

| SWPL | C Type | C++ Type |
|------|--------|----------|
| `int` | `int64_t` | `int64_t` |
| `float` | `double` | `double` |
| `bool` | `int` (0/1) | `bool` |
| `str` | `const char*` | `const char*` / `std::string` |
| `ptr` | `void*` / `uintptr_t` | `void*` / `uintptr_t` |
| `list<T>` | `SwplList*` | `SwplList*` |
| `dict<K,V>` | `SwplMap*` | `SwplMap*` |
| `Function` | `SwplFunction*` | `SwplFunction*` |

---

## SWPL ↔ JavaScript/WASM

### Compiling to WebAssembly

```bash
# Build SWPL with WASM target
cargo build --target wasm32-unknown-unknown --release

# Output: target/wasm32-unknown-unknown/release/swpl.wasm
```

### JavaScript Integration

```javascript
// Load WASM module
const swpl = await WebAssembly.instantiateStreaming(
    fetch('swpl.wasm'),
    {
        env: {
            // Provide host functions
            swpl_print_i64: (val) => console.log(val),
            swpl_print_str: (id) => console.log(getString(id)),
            // ... other host functions
        }
    }
);

// Create runtime instance
const rt = new swpl.Runtime();

// Run SWPL code
await rt.eval(`
    fn add(a: int, b: int) -> int {
        return a + b;
    }
`);

// Call function
const result = await rt.call("add", [10, 20]);
console.log(result);  // 30
```

### WASM Host Functions Required

```javascript
const imports = {
    env: {
        // Memory
        memory: new WebAssembly.Memory({ initial: 256 }),
        
        // Console
        swpl_print_i64: (val) => console.log(val),
        swpl_print_str: (id) => console.log(getString(id)),
        swpl_print_bool: (val) => console.log(val ? "true" : "false"),
        swpl_print_f64: (val) => console.log(val),
        swpl_print_newline: () => console.log(),
        
        // Memory management
        swpl_alloc: (size) => allocate(size),
        swpl_free: (ptr) => deallocate(ptr),
        
        // String interning
        swpl_set_string: (id, ptr) => setString(id, ptr),
        swpl_string_concat: (a, b) => concat(a, b),
        
        // Collections
        list_new: () => newList(),
        list_push: (list, val) => push(list, val),
        list_get: (list, idx) => get(list, idx),
        map_new: () => newMap(),
        map_set: (map, key, val) => set(map, key, val),
        
        // Exception handling
        swpl_exception_raise: (msg) => throwError(msg),
        swpl_exception_report: () => checkException(),
    }
};
```

---

## Type Mapping Tables

### Complete Type Mapping

| SWPL | Python | Rust | C/C++ | JS/WASM |
|------|--------|------|-------|---------|
| `int` | `int` | `i64` | `int64_t` | `number` (BigInt) |
| `float` | `float` | `f64` | `double` | `number` |
| `bool` | `bool` | `bool` | `int` (0/1) | `boolean` |
| `str` | `str` | `String` | `const char*` | `string` |
| `list<T>` | `list` | `Vec<T>` | `SwplList*` | `Array` |
| `dict<K,V>` | `dict` | `HashMap<K,V>` | `SwplMap*` | `Object`/`Map` |
| `set<T>` | `set` | `HashSet<T>` | `SwplSet*` | `Set` |
| `tuple<T...>` | `tuple` | Tuple | struct | `Array` |
| `Option<T>` | `Optional[T]` | `Option<T>` | `SwplOptional*` | `T \| null` |
| `Function` | `Callable` | `Fn(...) -> Result` | `SwplFunction*` | `Function` |
| `Class` | `SWPLObject` | `SwplClass*` | `SwplClass*` | `Class` |
| `ptr` | `int` | `*mut c_void` | `void*` | `number` |
| `any` | `Any` | `Value` | `SwplAbiValue` | `any` |
| `ptr` (raw) | `int` | `*mut c_void` | `void*` | `number` |

### Numeric Conversions

| From \ To | int | float | bool | str |
|-----------|-----|-------|------|-----|
| int | - | widening | 0=false, else true | to_string |
| float | trunc | - | 0.0=false, else true | to_string |
| bool | 0/1 | 0.0/1.0 | - | "true"/"false" |
| str | parse | parse | empty=false | - |

---

## Error Handling

### Exception Propagation

| Direction | Behavior |
|-----------|----------|
| SWPL → Python | `swpl.SWPLException` with `message` and `type` |
| Python → SWPL | Caught by `py_catch`, converted to SWPL value |
| SWPL → Rust | Returns `Result<Value, SwplError>` |
| Rust → SWPL | Panic caught, converted to SWPL exception |
| SWPL → C | Sets pending exception, check `swpl_exception_report()` |
| C → SWPL | Return error code, sets exception if needed |
| SWPL → JS | Throws JS `Error` with message |
| JS → SWPL | Promise rejection → SWPL exception |

### Error Types

```swpl
# SWPL built-in exception types
ValueError      # Invalid value
TypeError       # Type mismatch
IndexError      # Out of bounds
KeyError        # Missing key
AttributeError  # Missing attribute
RuntimeError    # General runtime error
NotImplementedError  # Unimplemented feature
OSError         # System error
IOError         # I/O error
```

### Best Practices

1. **Always check exceptions** after FFI calls
2. **Use `py_catch`** for Python calls
3. **Match on `Result`** in Rust
4. **Check `swpl_exception_report()`** after every C call
5. **Use `try/catch`** in JavaScript

---

## Performance Considerations

### Minimizing Crossing Overhead

1. **Batch operations**: Pass arrays instead of individual elements
2. **Avoid chaining**: `a.b.c.d()` crosses boundary 4 times
3. **Use bulk APIs**: `list_extend` vs multiple `list_append`
4. **Reuse buffers**: Pre-allocate buffers for C/JS

### Zero-Copy Patterns

```swpl
# Good: Pass large list once
var result = process_large_list(large_list);

# Bad: Cross boundary per element
for item in large_list:
    process_item(item)  # Crosses boundary each iteration
```

### Memory Management

| Language | Strategy |
|----------|----------|
| Python | Reference counted, GC cooperation |
| Rust | Ownership transfer, `Drop` impl |
| C/C++ | Manual, `swpl_free` for SWPL objects |
| JS/WASM | WASM linear memory, GC for JS objects |

### Benchmarks (Typical)

| Operation | SWPL→Python | Python→SWPL | SWPL→Rust | Rust→SWPL |
|-----------|-------------|-------------|-----------|-----------|
| Function call | ~500ns | ~800ns | ~200ns | ~300ns |
| List pass (1000) | ~5μs | ~8μs | ~1μs | ~2μs |
| Dict pass (1000) | ~10μs | ~15μs | ~2μs | ~3μs |
| String (1KB) | ~2μs | ~3μs | ~500ns | ~1μs |

---

## Migration from Python

### Common Patterns

| Python | SWPL |
|--------|------|
| `def f(x: int) -> int:` | `fn f(x: int) -> int {` |
| `class Foo:` | `class Foo {` |
| `@property` | `@property` |
| `@classmethod` | `@classmethod` |
| `@staticmethod` | `@staticmethod` |
| `async def` | `async fn` |
| `await x` | `await x` |
| `with x:` | Not supported (use try/finally) |
| `yield` | Not supported (use iterators) |
| `lambda x: x+1` | `fn (x) => x + 1` |

### Migration Checklist

- [ ] Replace `:` with `{` and add `}`
- [ ] Add type annotations to all params/returns
- [ ] Replace `self.` with `self.`
- [ ] Convert `@property` / `@x.setter`
- [ ] Replace `async/await` syntax
- [ ] Convert comprehensions to loops or `list_comp`
- [ ] Handle `with` statements via try/finally
- [ ] Convert `yield` to iterator objects
- [ ] Replace `lambda` with named functions
- [ ] Update type hints to SWPL syntax

---

## Testing Interoperability

```bash
# Run interop tests
cargo test --features python interop

# Test specific language
cargo test --features python python::interop
cargo test --features rust rust::interop
cargo test --features c c::interop
cargo test --features wasm wasm::interop

# Benchmark
python3 scripts/bench/run_interop_bench.py
```

---

## Troubleshooting

### Common Issues

| Issue | Cause | Solution |
|-------|-------|----------|
| "unresolved import" | Module not in path | Check `SWPL_PATH` |
| "type mismatch" | Wrong type at boundary | Check type mapping table |
| "exception not caught" | Forgot to check | Add exception check |
| "memory leak" | Forgot to free | Use RAII / `with` / `try/finally` |
| "segfault in C" | Invalid pointer | Validate pointers before use |
| "WASM memory error" | Out of memory | Increase `initial` pages |

### Debugging

```swpl
# Enable debug logging
import os
os.environ["SWPL_DEBUG"] = "1"

# Trace FFI calls
os.environ["SWPL_TRACE_FFI"] = "1"
```

---

## Version Compatibility

| SWPL Version | Python | Rust | C ABI | WASM |
|--------------|--------|------|-------|------|
| 0.1.x | 3.8+ | 1.70+ | v5 | 1.0 |

---

*Last updated: 2024. This document is part of SWPL core documentation.*