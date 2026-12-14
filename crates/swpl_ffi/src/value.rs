//! Value representation and marshaling for SWPL FFI

use alloc::{string::String, vec::Vec, boxed::Box};
use core::{fmt, marker::PhantomData};

use crate::error::{SwplError, SwplErrorCode, SwplResult};

/// SWPL value kinds (matches the runtime's internal tag system)
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u32)]
pub enum ValueKind {
    /// 64-bit signed integer
    Int = 1,
    /// 64-bit IEEE 754 float
    Float = 2,
    /// Boolean (0 or 1)
    Bool = 3,
    /// String (UTF-8)
    Str = 4,
    /// Null/None
    None = 5,
    /// Object reference (class instance)
    Object = 6,
    /// List/Array
    List = 7,
    /// Map/Dictionary
    Map = 8,
    /// Function/Callable
    Function = 9,
    /// Raw pointer (for FFI)
    Ptr = 10,
    /// Range iterator
    Range = 11,
    /// Coroutine handle
    Coroutine = 12,
    /// Unknown/dynamic
    Any = 255,
}

/// SWPL value - a tagged union matching the runtime's ABI
#[derive(Debug, Clone)]
pub struct Value {
    kind: ValueKind,
    payload: Payload,
}

#[derive(Debug, Clone)]
enum Payload {
    Int(i64),
    Float(f64),
    Bool(bool),
    Str(String),
    None,
    Object(usize),      // Object ID in runtime
    List(Vec<Value>),
    Map(Vec<(Value, Value)>),
    Function(usize),    // Function ID
    Ptr(*mut core::ffi::c_void),
    Range { start: i64, end: i64, step: i64 },
    Coroutine(usize),
}

impl Value {
    /// Create an integer value
    pub fn int(v: i64) -> Self {
        Self { kind: ValueKind::Int, payload: Payload::Int(v) }
    }

    /// Create a float value
    pub fn float(v: f64) -> Self {
        Self { kind: ValueKind::Float, payload: Payload::Float(v) }
    }

    /// Create a boolean value
    pub fn bool(v: bool) -> Self {
        Self { kind: ValueKind::Bool, payload: Payload::Bool(v) }
    }

    /// Create a string value
    pub fn str(v: impl Into<String>) -> Self {
        Self { kind: ValueKind::Str, payload: Payload::Str(v.into()) }
    }

    /// Create a None value
    pub fn none() -> Self {
        Self { kind: ValueKind::None, payload: Payload::None }
    }

    /// Create an object reference
    pub fn object(id: usize) -> Self {
        Self { kind: ValueKind::Object, payload: Payload::Object(id) }
    }

    /// Create a list value
    pub fn list(v: Vec<Value>) -> Self {
        Self { kind: ValueKind::List, payload: Payload::List(v) }
    }

    /// Create a map value
    pub fn map(v: Vec<(Value, Value)>) -> Self {
        Self { kind: ValueKind::Map, payload: Payload::Map(v) }
    }

    /// Create a function reference
    pub fn function(id: usize) -> Self {
        Self { kind: ValueKind::Function, payload: Payload::Function(id) }
    }

    /// Create a raw pointer (FFI)
    pub fn ptr(p: *mut core::ffi::c_void) -> Self {
        Self { kind: ValueKind::Ptr, payload: Payload::Ptr(p) }
    }

    /// Create a range value
    pub fn range(start: i64, end: i64, step: i64) -> Self {
        Self { kind: ValueKind::Range, payload: Payload::Range { start, end, step } }
    }

    /// Create a coroutine handle
    pub fn coroutine(id: usize) -> Self {
        Self { kind: ValueKind::Coroutine, payload: Payload::Coroutine(id) }
    }

    /// Get the value kind
    pub fn kind(&self) -> ValueKind {
        self.kind
    }

    /// Check if the value is of a specific kind
    pub fn is(&self, kind: ValueKind) -> bool {
        self.kind == kind
    }

    /// Get as integer (if Int)
    pub fn as_int(&self) -> Option<i64> {
        match &self.payload {
            Payload::Int(v) => Some(*v),
            _ => None,
        }
    }

    /// Get as float (if Float)
    pub fn as_float(&self) -> Option<f64> {
        match &self.payload {
            Payload::Float(v) => Some(*v),
            _ => None,
        }
    }

    /// Get as bool (if Bool)
    pub fn as_bool(&self) -> Option<bool> {
        match &self.payload {
            Payload::Bool(v) => Some(*v),
            _ => None,
        }
    }

    /// Get as string (if Str)
    pub fn as_str(&self) -> Option<&str> {
        match &self.payload {
            Payload::Str(v) => Some(v),
            _ => None,
        }
    }

    /// Get as list (if List)
    pub fn as_list(&self) -> Option<&[Value]> {
        match &self.payload {
            Payload::List(v) => Some(v),
            _ => None,
        }
    }

    /// Get as map (if Map)
    pub fn as_map(&self) -> Option<&[(Value, Value)]> {
        match &self.payload {
            Payload::Map(v) => Some(v),
            _ => None,
        }
    }

    /// Convert to a concrete Rust type
    pub fn try_into<T>(&self) -> Result<T, SwplError>
    where
        T: FromValue,
    {
        T::from_value(self)
    }
}

impl fmt::Display for Value {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.payload {
            Payload::Int(v) => write!(f, "{v}"),
            Payload::Float(v) => write!(f, "{v}"),
            Payload::Bool(v) => write!(f, "{v}"),
            Payload::Str(v) => write!(f, "\"{v}\""),
            Payload::None => write!(f, "None"),
            Payload::Object(id) => write!(f, "<object:{id}>"),
            Payload::List(v) => {
                write!(f, "[")?;
                for (i, item) in v.iter().enumerate() {
                    if i > 0 { write!(f, ", ")?; }
                    write!(f, "{item}")?;
                }
                write!(f, "]")
            }
            Payload::Map(v) => {
                write!(f, "{{")?;
                for (i, (k, v)) in v.iter().enumerate() {
                    if i > 0 { write!(f, ", ")?; }
                    write!(f, "{k}: {v}")?;
                }
                write!(f, "}}")
            }
            Payload::Function(id) => write!(f, "<function:{id}>"),
            Payload::Ptr(p) => write!(f, "<ptr:{p:p}>"),
            Payload::Range { start, end, step } => write!(f, "range({start}, {end}, {step})"),
            Payload::Coroutine(id) => write!(f, "<coroutine:{id}>"),
        }
    }
}

/// Trait for converting from SWPL Value to Rust types
pub trait FromValue: Sized {
    fn from_value(v: &Value) -> Result<Self, SwplError>;
}

/// Trait for converting from Rust types to SWPL Value
pub trait IntoValue {
    fn into_value(self) -> Value;
}

// Primitive implementations
impl FromValue for i64 {
    fn from_value(v: &Value) -> Result<Self, SwplError> {
        v.as_int().ok_or_else(|| SwplError::new(SwplErrorCode::TypeError, "expected int"))
    }
}

impl FromValue for f64 {
    fn from_value(v: &Value) -> Result<Self, SwplError> {
        v.as_float().ok_or_else(|| SwplError::new(SwplErrorCode::TypeError, "expected float"))
    }
}

impl FromValue for bool {
    fn from_value(v: &Value) -> Result<Self, SwplError> {
        v.as_bool().ok_or_else(|| SwplError::new(SwplErrorCode::TypeError, "expected bool"))
    }
}

impl FromValue for String {
    fn from_value(v: &Value) -> Result<Self, SwplError> {
        v.as_str().map(|s| s.to_string())
            .ok_or_else(|| SwplError::new(SwplErrorCode::TypeError, "expected string"))
    }
}

impl FromValue for &str {
    fn from_value(v: &Value) -> Result<Self, SwplError> {
        v.as_str().ok_or_else(|| SwplError::new(SwplErrorCode::TypeError, "expected string"))
    }
}

impl FromValue for () {
    fn from_value(v: &Value) -> Result<Self, SwplError> {
        if v.is(ValueKind::None) {
            Ok(())
        } else {
            Err(SwplError::new(SwplErrorCode::TypeError, "expected None"))
        }
    }
}

// Vec<T> where T: FromValue
impl<T: FromValue> FromValue for Vec<T> {
    fn from_value(v: &Value) -> Result<Self, SwplError> {
        let list = v.as_list().ok_or_else(|| SwplError::new(SwplErrorCode::TypeError, "expected list"))?;
        list.iter().map(T::from_value).collect()
    }
}

// Option<T> where T: FromValue
impl<T: FromValue> FromValue for Option<T> {
    fn from_value(v: &Value) -> Result<Self, SwplError> {
        if v.is(ValueKind::None) {
            Ok(None)
        } else {
            Ok(Some(T::from_value(v)?))
        }
    }
}

// Result<T, E> where T: FromValue, E: FromValue
impl<T: FromValue, E: FromValue> FromValue for Result<T, E> {
    fn from_value(v: &Value) -> Result<Self, SwplError> {
        // SWPL doesn't have a built-in Result type, so we use a convention:
        // Ok(value) -> value, Err(e) -> tagged map {"__error__": e}
        if let Some(map) = v.as_map() {
            for (k, val) in map {
                if k.as_str() == Some("__error__") {
                    return Ok(Err(E::from_value(val)?));
                }
            }
        }
        Ok(Ok(T::from_value(v)?))
    }
}

// IntoValue implementations
impl IntoValue for i64 {
    fn into_value(self) -> Value {
        Value::int(self)
    }
}

impl IntoValue for i32 {
    fn into_value(self) -> Value {
        Value::int(self as i64)
    }
}

impl IntoValue for u64 {
    fn into_value(self) -> Value {
        Value::int(self as i64)
    }
}

impl IntoValue for u32 {
    fn into_value(self) -> Value {
        Value::int(self as i64)
    }
}

impl IntoValue for f64 {
    fn into_value(self) -> Value {
        Value::float(self)
    }
}

impl IntoValue for f32 {
    fn into_value(self) -> Value {
        Value::float(self as f64)
    }
}

impl IntoValue for bool {
    fn into_value(self) -> Value {
        Value::bool(self)
    }
}

impl IntoValue for String {
    fn into_value(self) -> Value {
        Value::str(self)
    }
}

impl IntoValue for &str {
    fn into_value(self) -> Value {
        Value::str(self)
    }
}

impl IntoValue for () {
    fn into_value(self) -> Value {
        Value::none()
    }
}

impl<T: IntoValue> IntoValue for Vec<T> {
    fn into_value(self) -> Value {
        Value::list(self.into_iter().map(|x| x.into_value()).collect())
    }
}

impl<T: IntoValue> IntoValue for Option<T> {
    fn into_value(self) -> Value {
        match self {
            Some(v) => v.into_value(),
            None => Value::none(),
        }
    }
}

// Tuple support via macro
macro_rules! impl_tuple_from_value {
    ($($name:ident),+) => {
        impl<$($name: FromValue),+> FromValue for ($($name,)+) {
            fn from_value(v: &Value) -> Result<Self, SwplError> {
                let list = v.as_list().ok_or_else(|| SwplError::new(SwplErrorCode::TypeError, "expected list for tuple"))?;
                if list.len() != core::mem::size_of::<($($name,)+)>() {
                    return Err(SwplError::new(SwplErrorCode::ValueError, "tuple length mismatch"));
                }
                let mut iter = list.iter();
                Ok(($( $name::from_value(iter.next().unwrap())?, )+))
            }
        }
    };
}

impl_tuple_from_value!(T1, T2);
impl_tuple_from_value!(T1, T2, T3);
impl_tuple_from_value!(T1, T2, T3, T4);
impl_tuple_from_value!(T1, T2, T3, T4, T5);
impl_tuple_from_value!(T1, T2, T3, T4, T5, T6);

macro_rules! impl_tuple_into_value {
    ($($name:ident),+) => {
        impl<$($name: IntoValue),+> IntoValue for ($($name,)+) {
            fn into_value(self) -> Value {
                Value::list(vec![$( self.$name.into_value() ),+])
            }
        }
    };
}

impl_tuple_into_value!(T1, T2);
impl_tuple_into_value!(T1, T2, T3);
impl_tuple_into_value!(T1, T2, T3, T4);
impl_tuple_into_value!(T1, T2, T3, T4, T5);
impl_tuple_into_value!(T1, T2, T3, T4, T5, T6);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_value_creation() {
        assert_eq!(Value::int(42).as_int(), Some(42));
        assert_eq!(Value::float(3.14).as_float(), Some(3.14));
        assert_eq!(Value::bool(true).as_bool(), Some(true));
        assert_eq!(Value::str("hello").as_str(), Some("hello"));
        assert!(Value::none().is(ValueKind::None));
    }

    #[test]
    fn test_from_value() {
        let v = Value::int(42);
        assert_eq!(i64::from_value(&v).unwrap(), 42);
        assert!(String::from_value(&v).is_err());

        let v = Value::str("hello");
        assert_eq!(String::from_value(&v).unwrap(), "hello");
        assert!(i64::from_value(&v).is_err());

        let v = Value::list(vec![Value::int(1), Value::int(2), Value::int(3)]);
        assert_eq!(Vec::<i64>::from_value(&v).unwrap(), vec![1, 2, 3]);
    }

    #[test]
    fn test_into_value() {
        let v: Value = 42i64.into_value();
        assert_eq!(v.as_int(), Some(42));

        let v: Value = "hello".into_value();
        assert_eq!(v.as_str(), Some("hello"));

        let v: Value = vec![1i64, 2, 3].into_value();
        assert_eq!(v.as_list().unwrap().len(), 3);
    }

    #[test]
    fn test_tuple() {
        let v: Value = (1i64, 2i64, "three").into_value();
        let (a, b, c): (i64, i64, String) = FromValue::from_value(&v).unwrap();
        assert_eq!((a, b, c), (1, 2, "three"));
    }
}