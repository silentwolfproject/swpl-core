//! SWPL semantic analysis: declaration collection, lexical scopes, type inference,
//! operator checking, call checking, mutability and return validation.
use crate::{
    ast::*,
    diagnostic::{did_you_mean, Diagnostic},
};
use std::collections::{HashMap, HashSet};

#[derive(Clone, Debug, PartialEq)]
enum Ty {
    Int,
    Float,
    Bool,
    Str,
    /// Opaque native address (`ptr`); see `typed_hir::Type::Ptr`.
    Ptr,
    Void,
    None,
    Any,
    List(Box<Ty>),
    Map(Box<Ty>, Box<Ty>),
    Range(Box<Ty>),
    Function(Vec<Ty>, Box<Ty>),
    Class(String),
    Applied(String, Vec<Ty>),
    Optional(Box<Ty>),
    GenericVar(String),
    Unknown,
}
impl Ty {
    fn from_expr(t: &TypeExpr) -> Self {
        Self::from_expr_generic(t, &[])
    }
    fn from_expr_generic(t: &TypeExpr, generic: &[String]) -> Self {
        match t {
            TypeExpr::Named(n) => {
                if generic.contains(n) {
                    Ty::GenericVar(n.clone())
                } else {
                    match n.as_str() {
                        "int" | "i32" | "i64" | "u32" | "u64" => Ty::Int,
                        "float" | "f64" | "f32" => Ty::Float,
                        "bool" => Ty::Bool,
                        "str" | "string" => Ty::Str,
                        "ptr" => Ty::Ptr,
                        "void" => Ty::Void,
                        "any" | "Any" => Ty::Any,
                        "None" | "none" => Ty::None,
                        // Bare collections (no type arguments) are the
                        // dynamic spellings: `List` == `List<any>`,
                        // `Map` == `Map<str, any>` (the JSON shape).
                        "List" | "list" => Ty::List(Box::new(Ty::Any)),
                        "Map" | "map" | "dict" => Ty::Map(Box::new(Ty::Str), Box::new(Ty::Any)),
                        x => Ty::Class(x.into()),
                    }
                }
            }
            TypeExpr::Generic(n, a) => {
                let v: Vec<Ty> = a
                    .iter()
                    .map(|x| Ty::from_expr_generic(x, generic))
                    .collect();
                match (n.as_str(), v.as_slice()) {
                    ("List", [x]) | ("list", [x]) => Ty::List(Box::new(x.clone())),
                    ("Map", [k, v]) | ("map", [k, v]) | ("dict", [k, v]) => {
                        Ty::Map(Box::new(k.clone()), Box::new(v.clone()))
                    }
                    ("Range", [x]) => Ty::Range(Box::new(x.clone())),
                    _ => Ty::Applied(n.clone(), v),
                }
            }
            TypeExpr::Optional(x) => Ty::Optional(Box::new(Ty::from_expr_generic(x, generic))),
        }
    }
    fn name(&self) -> String {
        match self {
            Ty::Int => "int".into(),
            Ty::Float => "float".into(),
            Ty::Bool => "bool".into(),
            Ty::Str => "str".into(),
            Ty::Ptr => "ptr".into(),
            Ty::Void => "void".into(),
            Ty::None => "None".into(),
            Ty::Any => "any".into(),
            Ty::List(t) => format!("List<{}>", t.name()),
            Ty::Map(k, v) => format!("Map<{}, {}>", k.name(), v.name()),
            Ty::Range(t) => format!("Range<{}>", t.name()),
            Ty::Function(_, _) => "function".into(),
            Ty::Class(n) => n.clone(),
            Ty::Applied(n, a) => format!(
                "{}<{}>",
                n,
                a.iter().map(|x| x.name()).collect::<Vec<_>>().join(", ")
            ),
            Ty::Optional(t) => format!("{}?", t.name()),
            Ty::GenericVar(n) => n.clone(),
            Ty::Unknown => "unknown".into(),
        }
    }
    #[allow(dead_code)]
    fn accepts(&self, other: &Ty) -> bool {
        accepts_with_bases(self, other, &HashMap::new())
    }
    #[allow(dead_code)]
    fn merge(&self, other: &Ty) -> Option<Ty> {
        self.merge_with_bases(other, &HashMap::new())
    }
    #[allow(dead_code)]
    fn merge_with_bases(&self, other: &Ty, bases: &HashMap<String, String>) -> Option<Ty> {
        match (self, other) {
            (Ty::Unknown, ty) | (ty, Ty::Unknown) => Some(ty.clone()),
            (Ty::Any, _) | (_, Ty::Any) => Some(Ty::Any),
            (Ty::None, Ty::Optional(inner)) | (Ty::Optional(inner), Ty::None) => {
                Some(Ty::Optional(inner.clone()))
            }
            (Ty::Optional(left), Ty::Optional(right)) => {
                Some(Ty::Optional(Box::new(left.merge_with_bases(right, bases)?)))
            }
            (Ty::List(left), Ty::List(right)) => {
                Some(Ty::List(Box::new(left.merge_with_bases(right, bases)?)))
            }
            (Ty::Map(left_key, left_value), Ty::Map(right_key, right_value)) => Some(Ty::Map(
                Box::new(left_key.merge_with_bases(right_key, bases)?),
                Box::new(left_value.merge_with_bases(right_value, bases)?),
            )),
            (Ty::Class(left), Ty::Class(right)) => {
                common_ancestor(left, right, bases).map(Ty::Class)
            }
            _ if accepts_with_bases(self, other, bases) => Some(self.clone()),
            _ if accepts_with_bases(other, self, bases) => Some(other.clone()),
            _ => None,
        }
    }
}
/// Declared type of a parameter inside the body/signature: `*args: T`
/// binds `List<T>`, `**kw: T` binds `Map<str, T>` (the annotation names
/// the element/value type), everything else binds as written.
fn param_ty(p: &Parameter, generics: &[String]) -> Ty {
    let base =
        p.ty.as_ref()
            .map(|t| Ty::from_expr_generic(t, generics))
            .unwrap_or(Ty::Any);
    if p.is_vararg {
        Ty::List(Box::new(base))
    } else if p.is_kwargs {
        Ty::Map(Box::new(Ty::Str), Box::new(base))
    } else {
        base
    }
}

/// True when `sub` is `sup` or a (possibly transitive) subclass of it.
/// `bases` maps each class name to its direct base class name.
fn class_is_subtype(sub: &str, sup: &str, bases: &HashMap<String, String>) -> bool {
    let mut cur = sub;
    let mut seen = std::collections::HashSet::new();
    loop {
        if cur == sup {
            return true;
        }
        if !seen.insert(cur.to_string()) {
            return false;
        }
        match bases.get(cur) {
            Some(base) => cur = base.as_str(),
            None => return false,
        }
    }
}
/// Nearest common ancestor of two classes (either class itself counts),
/// or None when their hierarchies are disjoint.
fn common_ancestor(a: &str, b: &str, bases: &HashMap<String, String>) -> Option<String> {
    let mut cur = a;
    let mut seen = std::collections::HashSet::new();
    loop {
        if class_is_subtype(b, cur, bases) {
            return Some(cur.to_string());
        }
        if !seen.insert(cur.to_string()) {
            return None;
        }
        cur = bases.get(cur)?.as_str();
    }
}
/// Like `Ty::accepts`, but class types also accept values of subclasses
/// (covariantly through List/Map/Optional/Applied containers).
fn accepts_with_bases(expected: &Ty, actual: &Ty, bases: &HashMap<String, String>) -> bool {
    if expected == actual {
        return true;
    }
    if matches!(expected, Ty::Any | Ty::Unknown | Ty::GenericVar(_))
        || matches!(actual, Ty::Any | Ty::Unknown | Ty::GenericVar(_))
    {
        return true;
    }
    match (expected, actual) {
        (Ty::Float, Ty::Int) => true,
        // `None` is the null pointer; plain ints are not (ffi_cast_ptr).
        (Ty::Ptr, Ty::None) => true,
        (Ty::Optional(a), b) => {
            **a == *b || **a == Ty::Any || matches!(b, Ty::None) || accepts_with_bases(a, b, bases)
        }
        (Ty::List(a), Ty::List(b)) => accepts_with_bases(a, b, bases),
        (Ty::Map(ak, av), Ty::Map(bk, bv)) => {
            accepts_with_bases(ak, bk, bases) && accepts_with_bases(av, bv, bases)
        }
        (Ty::Applied(an, aa), Ty::Applied(bn, bb)) => {
            an == bn
                && aa.len() == bb.len()
                && aa
                    .iter()
                    .zip(bb.iter())
                    .all(|(x, y)| accepts_with_bases(x, y, bases))
        }
        (Ty::Class(e), Ty::Class(a)) => class_is_subtype(a, e, bases),
        // A bare `Box` and an applied `Box<int>` are the same erased
        // runtime class; bare is the dynamic (argument-free) spelling.
        (Ty::Class(e), Ty::Applied(an, _)) => class_is_subtype(an, e, bases),
        (Ty::Applied(en, _), Ty::Class(a)) => class_is_subtype(a, &en, bases),
        _ => false,
    }
}
/// Concrete result types for builtins whose type does not depend on the
/// arguments. Without this, every builtin call types as `any`, which
/// rejects valid nested calls such as passing `str_to_bytes(text)` to a
/// `List<int>` parameter. Argument-dependent builtins (e.g. `abs`,
/// `list_pop`) intentionally stay unmapped and keep the `any` fallback.
/// Python-style primitive method signatures for the semantic checker.
/// The receiver is parameter 0 (skipped for member calls, mirroring class
/// methods); trailing `Any` parameters cover optional arguments whose exact
/// validation Typed-HIR performs.
fn primitive_method_ty(recv: &Ty, name: &str) -> Option<Ty> {
    let f = |params: Vec<Ty>, result: Ty| Ty::Function(params, Box::new(result));
    let any = Ty::Any;
    match recv {
        Ty::Str => {
            let s = Ty::Str;
            Some(match name {
                "upper" | "lower" | "title" | "capitalize" | "casefold" | "swapcase" => {
                    f(vec![s.clone()], Ty::Str)
                }
                "center" | "ljust" | "rjust" => f(vec![s.clone(), Ty::Int, any.clone()], Ty::Str),
                "zfill" => f(vec![s.clone(), Ty::Int], Ty::Str),
                "expandtabs" => f(vec![s.clone(), Ty::Int], Ty::Str),
                "isalnum" | "isalpha" | "isascii" | "isdecimal" | "isdigit" | "isidentifier"
                | "islower" | "isnumeric" | "isprintable" | "isspace" | "istitle" | "isupper" => {
                    f(vec![s.clone()], Ty::Bool)
                }
                "partition" | "rpartition" => {
                    f(vec![s.clone(), s.clone()], Ty::List(Box::new(s.clone())))
                }
                "encode" => f(
                    vec![s.clone(), any.clone(), any.clone()],
                    Ty::List(Box::new(Ty::Int)),
                ),
                "translate" => f(vec![s.clone(), any.clone()], Ty::Str),
                // maketrans is a str classmethod in CPython; on an instance
                // the receiver still occupies parameter 0 here and the
                // caller supplies 2-3 further arguments.
                "maketrans" => f(
                    vec![s.clone(), any.clone(), any.clone(), any.clone()],
                    Ty::Map(Box::new(Ty::Int), Box::new(Ty::Any)),
                ),
                "format_map" => f(vec![s.clone(), any.clone()], Ty::Str),
                "strip" | "lstrip" | "rstrip" => f(vec![s.clone(), any.clone()], Ty::Str),
                "split" | "rsplit" => f(
                    vec![s.clone(), any.clone(), any.clone()],
                    Ty::List(Box::new(Ty::Str)),
                ),
                "splitlines" => f(vec![s.clone(), any.clone()], Ty::List(Box::new(Ty::Str))),
                "join" => f(vec![s.clone(), any.clone()], Ty::Str),
                "replace" => f(
                    vec![s.clone(), any.clone(), any.clone(), any.clone()],
                    Ty::Str,
                ),
                "startswith" | "endswith" | "contains" => f(vec![s.clone(), any.clone()], Ty::Bool),
                "removeprefix" | "removesuffix" => f(vec![s.clone(), any.clone()], Ty::Str),
                "find" | "rfind" | "index" | "rindex" | "count" => f(
                    vec![s.clone(), any.clone(), any.clone(), any.clone()],
                    Ty::Int,
                ),
                // Variadic: the fixed-arity Function check cannot express
                // `format(*args, **kwargs)`; Any (result and receiver of the
                // call) keeps the checker permissive and Typed-HIR validates.
                "format" => Ty::Any,
                _ => return None,
            })
        }
        Ty::List(elem) => {
            let list = Ty::List(elem.clone());
            let e = (**elem).clone();
            Some(match name {
                "append" => f(vec![list, e], Ty::Void),
                "extend" => f(vec![list, any.clone()], Ty::Void),
                "insert" => f(vec![list, Ty::Int, e], Ty::Void),
                "pop" => f(vec![list, any.clone()], e),
                "remove" => f(vec![list, e], Ty::Void),
                "index" => f(vec![list, e, any.clone(), any.clone()], Ty::Int),
                "count" => f(vec![list, e], Ty::Int),
                "clear" => f(vec![list], Ty::Void),
                "copy" => f(vec![list.clone()], list),
                "sort" => f(vec![list, any.clone()], Ty::Void),
                "reverse" => f(vec![list], Ty::Void),
                "decode" => f(vec![list, any.clone(), any.clone()], Ty::Str),
                _ => return None,
            })
        }
        Ty::Map(k, v) => {
            let map = Ty::Map(k.clone(), v.clone());
            let key = (**k).clone();
            let val = (**v).clone();
            Some(match name {
                "get" | "pop" | "setdefault" => f(vec![map, key, any.clone()], val),
                "clear" => f(vec![map], Ty::Void),
                "copy" => f(vec![map.clone()], map),
                "keys" => f(vec![map], Ty::List(Box::new(key))),
                "values" => f(vec![map], Ty::List(Box::new(val))),
                "items" => f(vec![map], Ty::List(Box::new(Ty::List(Box::new(Ty::Any))))),
                "popitem" => f(vec![map], Ty::List(Box::new(Ty::Any))),
                "fromkeys" => f(
                    vec![map, any.clone(), any.clone()],
                    Ty::Map(Box::new(key), Box::new(val)),
                ),
                _ => return None,
            })
        }
        _ => None,
    }
}
fn builtin_result_ty(name: &str, arg_tys: &[Ty]) -> Option<Ty> {
    // Arity/type-dependent results mirrored from typed_hir (Python):
    // round(x) -> int, round(x, n) -> int for int x else float;
    // pow(int, int) -> any (int, or float for negative exponent),
    // pow(..., mod) -> int.
    match name {
        "round" => {
            return Some(match (arg_tys.len(), arg_tys.first()) {
                (1, Some(Ty::Any | Ty::Unknown)) => Ty::Any,
                (1, _) => Ty::Int,
                (2, Some(Ty::Float)) => Ty::Float,
                (2, Some(Ty::Int | Ty::Bool)) => Ty::Int,
                (2, _) => Ty::Any,
                _ => Ty::Float,
            })
        }
        "pow" => {
            return Some(match arg_tys.len() {
                2 if arg_tys.iter().any(|t| matches!(t, Ty::Float)) => Ty::Float,
                3 if arg_tys.iter().all(|t| matches!(t, Ty::Int | Ty::Bool)) => Ty::Int,
                _ => Ty::Any,
            })
        }
        _ => {}
    }
    let list_of = |inner: Ty| Ty::List(Box::new(inner));
    Some(match name {
        "len"
        | "str_find_bytes"
        | "file_size"
        | "file_open"
        | "file_seek"
        | "file_tell"
        | "os_getpid"
        | "sys_argc"
        | "time_unix_ns"
        | "time_monotonic_ns"
        | "str_to_int"
        | "ws_connect"
        | "ws_accept"
        | "ws_poll"
        | "ws_last_close_code"
        | "time_mktime"
        | "time_local_gmtoff"
        | "time_local_isdst"
        | "time_pthread_getcpuclockid"
        | "random_int_range"
        | "ord"
        | "int"
        | "hash"
        | "id"
        | "gc_collect"
        | "gc_live_objects"
        | "os_system"
        | "os_popen_exit"
        | "ffi_load_int"
        | "ffi_cast_int"
        | "os_exec_argv"
        | "os_process_wait"
        | "os_spawn_argv" => Ty::Int,
        "str_contains"
        | "str_pred"
        | "str_starts_with"
        | "str_ends_with"
        | "re_search"
        | "re_match"
        | "re_fullmatch"
        | "file_exists"
        | "is_dir"
        | "env_set"
        | "os_mkdir"
        | "os_chdir"
        | "os_rmdir"
        | "remove_file"
        | "time_sleep_ms"
        | "time_clock_settime_ns"
        | "file_flush"
        | "file_close"
        | "bool"
        | "ws_send_text"
        | "ws_send_bytes"
        | "ws_send_ping"
        | "ws_send_pong"
        | "ws_close"
        | "ws_is_closed"
        | "tk_available"
        | "tk_init"
        | "tk_register_widget"
        | "tk_unregister_widget"
        | "env_present"
        | "env_unset"
        | "os_process_write"
        | "os_process_kill"
        | "file_write_bytes"
        | "all"
        | "any"
        | "callable"
        | "crypto_compare_digest"
        | "isinstance" => Ty::Bool,
        "str_join"
        | "str_replace"
        | "str_slice"
        | "re_find"
        | "re_sub"
        | "re_escape"
        | "json_dump"
        | "json_dump_indent"
        | "json_type_of"
        | "bytes_to_str"
        | "bytes_to_str_lossy"
        | "env_get"
        | "os_getcwd"
        | "sys_argv"
        | "sys_platform"
        | "sys_version"
        | "read_text"
        | "file_read"
        | "os_popen"
        | "file_readline"
        | "input"
        | "input_prompt"
        | "time_local_zone_name"
        | "int_to_str"
        | "tk_quote"
        | "tk_eval"
        | "tk_register_callback"
        | "ws_recv_text"
        | "ws_accept_key"
        | "float_to_str"
        | "base64_encode"
        | "chr"
        | "str"
        | "fernet_generate_key"
        | "hex"
        | "oct"
        | "bin"
        | "repr"
        | "ascii"
        | "type"
        | "type_of"
        | "ffi_read_cstr"
        | "os_popen_argv"
        | "os_process_read_line"
        | "format" => Ty::Str,
        "str_to_float" | "time_unix_s" | "time_monotonic_s" | "random_float" | "math_sin"
        | "float" | "round" | "math_cos" | "math_tan" | "math_asin" | "math_acos" | "math_atan"
        | "math_atan2" | "math_sinh" | "math_cosh" | "math_tanh" | "math_exp" | "math_log"
        | "math_log10" | "math_log2" | "math_pow" => Ty::Float,
        "str_split" | "re_find_all" | "re_groups" | "re_split" | "os_listdir" | "time_tz_names" => {
            list_of(Ty::Str)
        }
        "str_to_bytes"
        | "file_read_bytes"
        | "ws_recv_bytes"
        | "http_request_bytes"
        | "http_request_bytes_h"
        | "http_request_bytes_hv"
        | "base64_decode"
        | "crypto_hash"
        | "crypto_hmac"
        | "crypto_random_bytes"
        | "fernet_encrypt"
        | "fernet_encrypt_at"
        | "fernet_decrypt"
        | "fernet_decrypt_at"
        | "time_local_parts"
        | "time_gmtime_parts"
        | "bytes"
        | "bytearray" => list_of(Ty::Int),
        "str_upper" | "str_lower" | "str_title" | "str_capitalize" | "str_strip" | "str_lstrip"
        | "str_rstrip" | "str_strip_chars" | "str_lstrip_chars" | "str_rstrip_chars"
        | "str_replace_count" | "str_removeprefix" | "str_removesuffix" | "str_swapcase"
        | "str_justify" | "str_expandtabs" | "str_translate" | "str_format_map" => Ty::Str,
        "str_partition" | "str_rpartition" => list_of(Ty::Str),
        "str_maketrans" | "str_maketrans_map" => Ty::Map(Box::new(Ty::Int), Box::new(Ty::Any)),
        "map_get_or" | "map_get_or_str" | "map_pop_or" | "map_pop_or_str" | "map_setdefault"
        | "map_setdefault_str" => Ty::Any,
        "map_keys" | "map_values" | "map_popitem" => list_of(Ty::Any),
        "map_items" => list_of(list_of(Ty::Any)),
        "map_copy" | "map_fromkeys" => Ty::Map(Box::new(Ty::Any), Box::new(Ty::Any)),
        "map_clear" => Ty::Void,
        "str_find" | "str_rfind" | "str_index_of" | "str_rindex_of" | "str_count"
        | "list_index" | "list_count" => Ty::Int,
        "str_starts_with_list" | "str_ends_with_list" => Ty::Bool,
        "str_split_ws" | "str_rsplit_ws" | "str_split_max" | "str_rsplit_max"
        | "str_splitlines" => list_of(Ty::Str),
        "list_append"
        | "list_extend"
        | "list_insert"
        | "list_remove"
        | "list_clear"
        | "list_sort"
        | "list_reverse_inplace" => Ty::Void,
        "ffi_null" | "ffi_alloc_int" | "ffi_alloc_ptr" | "ffi_alloc_bytes" | "ffi_load_ptr"
        | "ffi_cast_ptr" | "addr_of" => Ty::Ptr,
        "ffi_store_int" | "ffi_store_ptr" | "ffi_write_cstr" | "ffi_free" => Ty::Void,
        "list_copy" => list_of(Ty::Any),
        "divmod" | "set" | "frozenset" => list_of(Ty::Any),
        "enumerate" | "zip" => list_of(list_of(Ty::Any)),
        "map_update" => Ty::Void,
        _ => return None,
    })
}
fn unify_generic(
    expected: &Ty,
    actual: &Ty,
    subst: &mut HashMap<String, Ty>,
    bases: &HashMap<String, String>,
) -> bool {
    match expected {
        Ty::GenericVar(n) => {
            if let Some(old) = subst.get(n) {
                accepts_with_bases(old, actual, bases)
            } else {
                subst.insert(n.clone(), actual.clone());
                true
            }
        }
        Ty::List(a) => {
            if let Ty::List(b) = actual {
                unify_generic(a, b, subst, bases)
            } else {
                false
            }
        }
        Ty::Map(ak, av) => {
            if let Ty::Map(bk, bv) = actual {
                unify_generic(ak, bk, subst, bases) && unify_generic(av, bv, subst, bases)
            } else {
                false
            }
        }
        Ty::Applied(an, aa) => {
            if let Ty::Applied(bn, bb) = actual {
                an == bn
                    && aa.len() == bb.len()
                    && aa
                        .iter()
                        .zip(bb)
                        .all(|(x, y)| unify_generic(x, y, subst, bases))
            } else {
                false
            }
        }
        _ => accepts_with_bases(expected, actual, bases),
    }
}
fn return_from_generic(t: &Ty, subst: &HashMap<String, Ty>) -> Ty {
    match t {
        Ty::GenericVar(n) => subst.get(n).cloned().unwrap_or(Ty::Any),
        Ty::List(x) => Ty::List(Box::new(return_from_generic(x, subst))),
        Ty::Map(k, v) => Ty::Map(
            Box::new(return_from_generic(k, subst)),
            Box::new(return_from_generic(v, subst)),
        ),
        Ty::Applied(n, a) => Ty::Applied(
            n.clone(),
            a.iter().map(|x| return_from_generic(x, subst)).collect(),
        ),
        Ty::Optional(x) => Ty::Optional(Box::new(return_from_generic(x, subst))),
        _ => t.clone(),
    }
}
/// Substitute class type parameters (`T` in `Box<T>`) with the concrete
/// arguments of an applied receiver/ctor (`Box<int>`), recursing through
/// containers and function types. Unbound variables stay generic vars.
fn substitute_ty(t: &Ty, subst: &HashMap<String, Ty>) -> Ty {
    match t {
        Ty::GenericVar(n) => subst.get(n).cloned().unwrap_or_else(|| t.clone()),
        Ty::List(x) => Ty::List(Box::new(substitute_ty(x, subst))),
        Ty::Map(k, v) => Ty::Map(
            Box::new(substitute_ty(k, subst)),
            Box::new(substitute_ty(v, subst)),
        ),
        Ty::Range(x) => Ty::Range(Box::new(substitute_ty(x, subst))),
        Ty::Optional(x) => Ty::Optional(Box::new(substitute_ty(x, subst))),
        Ty::Applied(n, a) => Ty::Applied(
            n.clone(),
            a.iter().map(|x| substitute_ty(x, subst)).collect(),
        ),
        Ty::Function(ps, r) => Ty::Function(
            ps.iter().map(|x| substitute_ty(x, subst)).collect(),
            Box::new(substitute_ty(r, subst)),
        ),
        _ => t.clone(),
    }
}
#[derive(Clone)]
struct Binding {
    ty: Ty,
    mutable: bool,
}
struct Checker {
    errors: Vec<Diagnostic>,
    globals: HashMap<String, Binding>,
    functions: HashMap<String, (Vec<Ty>, Ty, Vec<String>)>,
    /// All overloads per top-level function name: (params, result, generics,
    /// min positional args considering trailing defaults). Canonical (first)
    /// signature stays in `functions`/`globals`; extras live only here.
    function_overloads: HashMap<String, Vec<(Vec<Ty>, Ty, Vec<String>, usize)>>,
    /// Minimum positional arity per declared method, keyed by (class, name),
    /// so omitted trailing-default arguments are not semantic errors.
    method_mins: HashMap<(String, String), usize>,
    /// Top-level functions declaring `*args` or `**kwargs`: positional
    /// arity is settled by Typed-HIR bundling, not exact counts here.
    variadic_functions: HashSet<String>,
    /// Methods declaring `*args`/`**kwargs`, keyed by (class, name).
    variadic_methods: HashSet<(String, String)>,
    /// Declared `@staticmethod` methods, keyed by (class, name). Statics have
    /// no implicit receiver, so member-call checking must NOT skip their
    /// first parameter the way it does for instance/class methods.
    static_methods: HashSet<(String, String)>,
    classes: HashMap<String, HashMap<String, Binding>>,
    class_bases: HashMap<String, String>,
    /// Declared type parameters per class (`class Box<T>` -> ["T"]).
    class_params: HashMap<String, Vec<String>>,
    /// Parameterized base spelling per class (`Child(Base<int>)` ->
    /// `Applied("Base", [Int])`); bare bases stay in `class_bases` only.
    class_base_tys: HashMap<String, Ty>,
    /// Type-parameter names in scope for the function being checked
    /// (own `type_params` plus the enclosing class's, for methods).
    current_generics: Vec<String>,
    scopes: Vec<HashMap<String, Binding>>,
    return_type: Ty,
    loops: usize,
    in_function: bool,
}
impl Checker {
    fn error(&mut self, m: impl Into<String>) {
        self.errors.push(Diagnostic::error(m));
    }
    fn error_help(&mut self, m: impl Into<String>, help: impl Into<String>) {
        self.errors
            .push(Diagnostic::error(m).with_help(help.into()));
    }
    /// Error plus a "did you mean '…'?" suggestion from `candidates`.
    fn error_suggest(&mut self, m: String, target: &str, candidates: Vec<String>) {
        let refs: Vec<&str> = candidates.iter().map(String::as_str).collect();
        let suggestion = did_you_mean(target, refs);
        self.errors
            .push(Diagnostic::error(m).with_suggestion(suggestion));
    }
    /// Every name visible at this point: locals, globals, functions,
    /// builtins and exception types (the "did you mean" pool for names).
    fn visible_names(&self) -> Vec<String> {
        let mut names: Vec<String> = Vec::new();
        for scope in &self.scopes {
            names.extend(scope.keys().cloned());
        }
        names.extend(self.globals.keys().cloned());
        names.extend(self.functions.keys().cloned());
        names.extend(crate::stdlib::BUILTINS.iter().map(|b| b.name.to_string()));
        names.extend(crate::stdlib::EXCEPTION_TYPES.iter().map(|s| s.to_string()));
        names
    }
    fn member_error(&mut self, class: &str, member: &str) {
        let mut candidates: Vec<String> = self
            .classes
            .get(class)
            .map(|m| m.keys().cloned().collect())
            .unwrap_or_default();
        candidates.sort();
        self.error_suggest(
            format!("class '{}' has no member '{}'", class, member),
            member,
            candidates,
        );
    }
    fn lookup(&self, n: &str) -> Option<Binding> {
        self.scopes
            .iter()
            .rev()
            .find_map(|s| s.get(n).cloned())
            .or_else(|| self.globals.get(n).cloned())
    }
    fn declare(&mut self, n: &str, b: Binding) {
        let duplicate = self
            .scopes
            .last()
            .map(|s| s.contains_key(n))
            .unwrap_or(false);
        if duplicate {
            self.error_help(
                format!("'{}' is already declared in this scope", n),
                "rename one of them, or remove the earlier declaration",
            );
        } else if let Some(s) = self.scopes.last_mut() {
            s.insert(n.into(), b);
        }
    }
    fn compatible(&mut self, expected: &Ty, actual: &Ty, where_: &str) {
        if !accepts_with_bases(expected, actual, &self.class_bases) {
            if matches!(actual, Ty::Void) && !matches!(expected, Ty::Void) {
                // A void expression produces no value at all, so the fix is
                // never "convert" it: use the call as its own statement or
                // supply a value-returning expression in this position.
                self.error_help(
                    format!(
                        "type mismatch in {}: expected {}, found void (a call that returns no value)",
                        where_,
                        expected.name()
                    ),
                    "use the void call as its own statement, or supply a value-returning expression here",
                );
            } else {
                self.error(format!(
                    "type mismatch in {}: expected {}, found {}",
                    where_,
                    expected.name(),
                    actual.name()
                ));
            }
        }
    }
    /// Substitution map for an applied class type: its declared type
    /// parameters bound to the supplied arguments (`Box<int>` ->
    /// `{T: Int}`). Bare/unknown classes yield an empty map.
    fn subst_for(&self, class: &str, args: &[Ty]) -> HashMap<String, Ty> {
        let mut m = HashMap::new();
        if let Some(params) = self.class_params.get(class) {
            for (p, a) in params.iter().zip(args.iter()) {
                m.insert(p.clone(), a.clone());
            }
        }
        m
    }
    /// Constructor result + argument validation for class `n`.
    /// Generic classes are checked precisely (declared `__init__`
    /// parameters carry the class's type variables): explicit
    /// `type_args` (`Box<int>(...)`) bind first, otherwise arguments
    /// infer them (`Box(42)` -> `Box<int>`). The result is the applied
    /// type when the class is generic, bare `Class` otherwise (and for
    /// classes this checker does not know, e.g. builtin exceptions).
    fn ctor_result(&mut self, n: &str, positional: &[Ty], type_args: &[TypeExpr]) -> Ty {
        let params: Vec<String> = self.class_params.get(n).cloned().unwrap_or_default();
        if !self.classes.contains_key(n) {
            if !type_args.is_empty() {
                let given: Vec<Ty> = type_args.iter().map(Ty::from_expr).collect();
                return Ty::Applied(n.into(), given);
            }
            return Ty::Class(n.into());
        }
        if !type_args.is_empty() && type_args.len() != params.len() {
            self.error(format!(
                "class '{}' takes {} type argument(s), received {}",
                n,
                params.len(),
                type_args.len()
            ));
        }
        let mut subst: HashMap<String, Ty> = HashMap::new();
        for (p, ta) in params.iter().zip(type_args.iter()) {
            subst.insert(p.clone(), Ty::from_expr(ta));
        }
        let explicit = !type_args.is_empty();
        let init = self
            .classes
            .get(n)
            .and_then(|m| m.get("__init__"))
            .map(|b| b.ty.clone());
        if let Some(Ty::Function(ps, _)) = init {
            let declared: Vec<Ty> = ps.into_iter().skip(1).collect();
            let min_args = self
                .method_mins
                .get(&(n.to_string(), "__init__".to_string()))
                .copied()
                .map(|m| m.saturating_sub(1))
                .unwrap_or(declared.len());
            if positional.len() < min_args || positional.len() > declared.len() {
                self.error(format!(
                    "constructor '{}' expects {} argument(s), received {}",
                    n,
                    declared.len(),
                    positional.len()
                ));
            }
            for (i, (d, a)) in declared.iter().zip(positional.iter()).enumerate() {
                if matches!(a, Ty::Void) {
                    continue; // already reported by the generic void check
                }
                if explicit {
                    let want = substitute_ty(d, &subst);
                    self.compatible(&want, a, &format!("argument {} of '{}'", i + 1, n));
                } else {
                    // Infer class type vars from this argument; a
                    // conflicting second binding surfaces via unify.
                    let before: HashMap<String, Ty> = subst.clone();
                    if !unify_generic(d, a, &mut subst, &self.class_bases) {
                        let want = substitute_ty(d, &before);
                        let want = if matches!(want, Ty::GenericVar(_)) {
                            d.clone()
                        } else {
                            want
                        };
                        self.error(format!(
                            "type mismatch in argument {} of '{}': expected {}, found {}",
                            i + 1,
                            n,
                            want.name(),
                            a.name()
                        ));
                    }
                }
            }
        } else if !positional.is_empty() {
            self.error(format!(
                "constructor '{}' expects 0 argument(s), received {}",
                n,
                positional.len()
            ));
        }
        if params.is_empty() {
            Ty::Class(n.into())
        } else {
            Ty::Applied(
                n.into(),
                params
                    .iter()
                    .map(|p| subst.get(p).cloned().unwrap_or(Ty::Any))
                    .collect(),
            )
        }
    }
    /// Reject a statically-`void` expression in a value position. A void
    /// call (e.g. `numbers.append(10)`, or a `-> void` function) produces
    /// no value, so storing/returning/passing it can never work; saying so
    /// directly (with both fixes) beats a never-read warning, a cryptic
    /// "cannot box a void value" build failure, or a runtime TypeError.
    /// Unannotated functions keep their `any` return type here (an empty
    /// body dynamically returns None); only statically-void sources fire.
    fn reject_void_value(&mut self, actual: &Ty, message: String, help: String) -> bool {
        if matches!(actual, Ty::Void) {
            self.error_help(message, help);
            true
        } else {
            false
        }
    }
    fn collect(&mut self, m: &Module) {
        // Register every class's own members before resolving inheritance. This makes
        // semantic lookup independent of declaration order (a child may precede its base).
        for i in &m.items {
            if let Item::Class(c) = i {
                if self.globals.contains_key(&c.name) {
                    self.error(format!("duplicate top-level declaration '{}'", c.name));
                }
                self.globals.insert(
                    c.name.clone(),
                    Binding {
                        ty: Ty::Class(c.name.clone()),
                        mutable: false,
                    },
                );
                self.class_params
                    .insert(c.name.clone(), c.type_params.clone());
                let class_generics = c.type_params.clone();
                let mut own = HashMap::new();
                for member in &c.members {
                    match member {
                        ClassMember::Field(v) => {
                            let t =
                                v.ty.as_ref()
                                    .map(|t| Ty::from_expr_generic(t, &class_generics))
                                    .unwrap_or(Ty::Any);
                            own.insert(
                                v.name.clone(),
                                Binding {
                                    ty: t,
                                    mutable: v.mutable,
                                },
                            );
                        }
                        ClassMember::Method(f) => {
                            // Class type vars and the method's own vars
                            // are both in scope (method vars may shadow).
                            let mut generics = class_generics.clone();
                            for g in &f.type_params {
                                if !generics.contains(g) {
                                    generics.push(g.clone());
                                }
                            }
                            let ps: Vec<Ty> =
                                f.params.iter().map(|p| param_ty(p, &generics)).collect();
                            let r = f
                                .return_type
                                .as_ref()
                                .map(|t| Ty::from_expr_generic(t, &generics))
                                .unwrap_or(Ty::Any);
                            let min_args =
                                f.params.iter().take_while(|p| p.default.is_none()).count();
                            self.method_mins
                                .entry((c.name.clone(), f.name.clone()))
                                .or_insert(min_args);
                            if f.params.iter().any(|p| p.is_vararg || p.is_kwargs) {
                                self.variadic_methods
                                    .insert((c.name.clone(), f.name.clone()));
                            }
                            if f.is_static {
                                self.static_methods.insert((c.name.clone(), f.name.clone()));
                            }
                            if f.is_property {
                                // `@property` reads as the getter's result type,
                                // not as a callable; writable iff a setter exists.
                                let has_setter = c.members.iter().any(|m| {
                                    matches!(m, ClassMember::Method(s) if s.is_property_setter && s.name == f.name)
                                });
                                own.insert(
                                    f.name.clone(),
                                    Binding {
                                        ty: r,
                                        mutable: has_setter,
                                    },
                                );
                            } else if f.is_property_setter {
                                // Companion setter: makes the property writable
                                // without replacing the getter's read type.
                                let setter_ty = f
                                    .params
                                    .iter()
                                    .zip(ps.iter())
                                    .find(|(p, _)| p.name != "self")
                                    .map(|(_, t)| t.clone())
                                    .unwrap_or(Ty::Any);
                                match own.get_mut(&f.name) {
                                    Some(b) => b.mutable = true,
                                    None => {
                                        own.insert(
                                            f.name.clone(),
                                            Binding {
                                                ty: setter_ty,
                                                mutable: true,
                                            },
                                        );
                                    }
                                }
                            } else {
                                // First (canonical) overload wins for member
                                // lookup, mirroring Typed-HIR canonicalization;
                                // later overloads do not overwrite it.
                                own.entry(f.name.clone()).or_insert(Binding {
                                    ty: Ty::Function(ps, Box::new(r)),
                                    mutable: false,
                                });
                            }
                        }
                    }
                }
                self.classes.insert(c.name.clone(), own);
                match &c.base {
                    Some(TypeExpr::Named(base)) => {
                        self.class_bases.insert(c.name.clone(), base.clone());
                    }
                    Some(TypeExpr::Generic(base, args)) => {
                        self.class_bases.insert(c.name.clone(), base.clone());
                        self.class_base_tys.insert(
                            c.name.clone(),
                            Ty::Applied(
                                base.clone(),
                                args.iter()
                                    .map(|a| Ty::from_expr_generic(a, &c.type_params))
                                    .collect(),
                            ),
                        );
                    }
                    _ => {}
                }
            }
        }
        // Repeatedly merge base members. At most N passes are needed for an
        // inheritance chain of N classes, regardless of source declaration order.
        for _ in 0..self.classes.len() {
            for i in &m.items {
                if let Item::Class(c) = i {
                    let base_name: Option<String> = match &c.base {
                        Some(TypeExpr::Named(b)) => Some(b.clone()),
                        Some(TypeExpr::Generic(b, _)) => Some(b.clone()),
                        _ => None,
                    };
                    if let Some(base) = base_name {
                        if let Some(parent) = self.classes.get(&base).cloned() {
                            // Substitute the base's type vars with this
                            // class's actual arguments (`Base<int>` ->
                            // field `T` reads as `int`; `Base<U>` keeps
                            // this class's own `U` in scope).
                            let subst = match &c.base {
                                Some(TypeExpr::Generic(_, args)) => {
                                    let arg_tys: Vec<Ty> = args
                                        .iter()
                                        .map(|a| Ty::from_expr_generic(a, &c.type_params))
                                        .collect();
                                    self.subst_for(&base, &arg_tys)
                                }
                                _ => HashMap::new(),
                            };
                            let mut merged: HashMap<String, Binding> = parent
                                .into_iter()
                                .map(|(name, b)| {
                                    (
                                        name,
                                        Binding {
                                            ty: substitute_ty(&b.ty, &subst),
                                            mutable: b.mutable,
                                        },
                                    )
                                })
                                .collect();
                            if let Some(own) = self.classes.get(&c.name) {
                                for (name, binding) in own {
                                    // Only overwrite with our own declared
                                    // members (present before any merge):
                                    // `own` here is the merged map on later
                                    // passes, so re-inserting is idempotent
                                    // for classes whose base was already
                                    // merged because declarations win.
                                    merged.insert(name.clone(), binding.clone());
                                }
                            }
                            self.classes.insert(c.name.clone(), merged);
                        }
                    }
                }
            }
        }
        for i in &m.items {
            match i {
                Item::Function(f) => {
                    let ps: Vec<Ty> = f
                        .params
                        .iter()
                        .map(|p| param_ty(p, &f.type_params))
                        .collect();
                    let r_declared = f
                        .return_type
                        .as_ref()
                        .map(|t| Ty::from_expr_generic(t, &f.type_params))
                        .unwrap_or(Ty::Any);
                    let r = if f.is_async {
                        match &r_declared {
                            Ty::Applied(n, a) if n == "Coroutine" && a.len() == 1 => {
                                r_declared.clone()
                            }
                            other => Ty::Applied("Coroutine".into(), vec![other.clone()]),
                        }
                    } else {
                        r_declared
                    };
                    let min_args = f.params.iter().take_while(|p| p.default.is_none()).count();
                    if f.params.iter().any(|p| p.is_vararg || p.is_kwargs) {
                        self.variadic_functions.insert(f.name.clone());
                    }
                    let duplicate_sig = self
                        .function_overloads
                        .get(&f.name)
                        .map(|v| v.iter().any(|(p, _, _, _)| p == &ps))
                        .unwrap_or(false);
                    let clash_nonfunction =
                        self.globals.contains_key(&f.name) && !self.functions.contains_key(&f.name);
                    if duplicate_sig || clash_nonfunction {
                        self.error(format!("duplicate top-level declaration '{}'", f.name));
                    }
                    if !self.functions.contains_key(&f.name) {
                        self.globals.insert(
                            f.name.clone(),
                            Binding {
                                ty: Ty::Function(ps.clone(), Box::new(r.clone())),
                                mutable: false,
                            },
                        );
                        self.functions.insert(
                            f.name.clone(),
                            (ps.clone(), r.clone(), f.type_params.clone()),
                        );
                    }
                    if !duplicate_sig {
                        self.function_overloads
                            .entry(f.name.clone())
                            .or_default()
                            .push((ps, r, f.type_params.clone(), min_args));
                    }
                }
                Item::Class(_) => {}
                Item::Statement(Stmt::Var(v)) => {
                    let t = v.ty.as_ref().map(Ty::from_expr).unwrap_or(Ty::Unknown);
                    if self.globals.contains_key(&v.name) {
                        self.error(format!("duplicate top-level declaration '{}'", v.name));
                    }
                    self.globals.insert(
                        v.name.clone(),
                        Binding {
                            ty: t,
                            mutable: v.mutable,
                        },
                    );
                }
                _ => {}
            }
        }
        // Infer unannotated top-level `var` globals from their
        // initializers (e.g. `var s = Box()`), mirroring local inference
        // in `stmt`. Without this the binding stays `Unknown` and any
        // member use in `main` (`s.echo(x)`) is rejected with
        // "type unknown has no member", while the annotated spelling
        // works. Diagnostics from this quiet pass are discarded; the
        // real check in `check_module` reports them exactly once.
        for i in &m.items {
            if let Item::Statement(Stmt::Var(v)) = i {
                if v.ty.is_some() {
                    continue;
                }
                let Some(init) = &v.value else { continue };
                let err_len = self.errors.len();
                let inferred = self.expr(init);
                self.errors.truncate(err_len);
                if matches!(inferred, Ty::Unknown | Ty::Void) {
                    continue;
                }
                if let Some(b) = self.globals.get_mut(&v.name) {
                    b.ty = inferred;
                }
            }
        }
    }
    fn check_module(&mut self, m: &Module) {
        for i in &m.items {
            match i {
                Item::Function(f) => self.check_function(f, None),
                Item::Class(c) => {
                    let owner = format!("class '{}'", c.name);
                    self.validate_decorators(&c.decorators, &owner);
                    for x in &c.members {
                        match x {
                            ClassMember::Field(v) => {
                                if let Some(e) = &v.value {
                                    let actual = self.expr(e);
                                    let expected =
                                        v.ty.as_ref()
                                            .map(|t| Ty::from_expr_generic(t, &c.type_params))
                                            .unwrap_or_else(|| actual.clone());
                                    if !self.reject_void_value(
                                        &actual,
                                        format!(
                                            "field '{}.{}' is initialized with a void value, which produces no value",
                                            c.name, v.name
                                        ),
                                        format!(
                                            "initialize '{}.{}' with a value (a literal, a variable, or a call that returns one), or remove the initializer",
                                            c.name, v.name
                                        ),
                                    ) {
                                        self.compatible(
                                            &expected,
                                            &actual,
                                            &format!("field '{}.{}'", c.name, v.name),
                                        );
                                    }
                                }
                            }
                            ClassMember::Method(f) => self.check_function(f, Some(&c.name)),
                        }
                    }
                }
                Item::Statement(s) => {
                    if !matches!(s, Stmt::Var(_)) {
                        // Top-level `var` declarations are the only executable
                        // statements allowed at module scope (they become
                        // globals). Everything else must live inside
                        // `fn main()`. Still type-check the statement below
                        // so specific diagnostics (e.g. "return used outside
                        // a function", undefined names, type mismatches) are
                        // preserved instead of being masked by this error.
                        self.error_help(
                            format!(
                                "top-level executable statements are not supported ({})",
                                crate::ast::describe_stmt(s)
                            ),
                            "move executable code into fn main(); the entry point is a top-level fn main()",
                        );
                    }
                    self.scopes.push(HashMap::new());
                    self.stmt(s);
                    self.scopes.pop();
                }
                Item::Import(_) => {}
            }
        }
    }
    /// FFI contract for `extern fn`: top-level only, scalar signature.
    /// Allowed boundary spellings: int/i32/i64/u32/u64, float/f64/f32,
    /// bool, str, ptr (return also `void`). Codegen marshals exactly
    /// these; anything else would need a struct/collection ABI first.
    fn validate_extern(&mut self, f: &Function, class: Option<&str>) {
        if class.is_some() {
            self.error(format!(
                "extern methods are not supported yet ('{}.{}'); declare `extern fn` at top level and wrap it in a method",
                class.unwrap_or("?"),
                f.name
            ));
            return;
        }
        if !f.type_params.is_empty() {
            self.error(format!("extern function '{}' cannot be generic", f.name));
        }
        const PARAM_OK: [&str; 11] = [
            "int", "i32", "i64", "u32", "u64", "float", "f64", "f32", "bool", "str", "ptr",
        ];
        for p in &f.params {
            let ok = matches!(&p.ty, Some(TypeExpr::Named(n)) if PARAM_OK.contains(&n.as_str()))
                && p.default.is_none()
                && !p.is_vararg
                && !p.is_kwargs;
            if !ok {
                self.error(format!(
                    "extern parameter '{}' of '{}' must have a scalar FFI type (int, i32, i64, u32, u64, float, f64, f32, bool, str, ptr) and no default",
                    p.name, f.name
                ));
            }
        }
        let ret_ok = match &f.return_type {
            None => true,
            Some(TypeExpr::Named(n)) => PARAM_OK.contains(&n.as_str()) || n == "void",
            _ => false,
        };
        if !ret_ok {
            self.error(format!(
                "extern function '{}' must return a scalar FFI type (int, i32, i64, u32, u64, float, f64, f32, bool, str, ptr, void)",
                f.name
            ));
        }
    }
    /// Validate decorators (both built-in and user-defined).
    /// Built-ins are folded into flags by the parser; user decorators are
    /// checked for basic validity (name exists, arity matches) but applied
    /// during typed HIR lowering where we have access to function values.
    fn validate_decorators(&mut self, decorators: &[crate::ast::Decorator], _owner: &str) {
        for d in decorators {
            // Built-in decorators are already folded into flags by the parser
            // and don't appear in this list. But we still validate they exist.
            let is_builtin = matches!(
                d.name.as_str(),
                "property" | "staticmethod" | "classmethod" | "abstractmethod"
            ) || d.name.ends_with(".setter")
                || d.name.ends_with(".getter");

            if !is_builtin {
                // User-defined decorator: check that the name refers to something callable
                // We do a loose check here; full validation happens in typed HIR
                // when we try to call the decorator.
                if self.lookup(&d.name).is_none() && !crate::stdlib::is_builtin(&d.name) {
                    // It might be a module import or class member - defer to typed HIR
                    // where we have full context.
                }
                // Validate decorator arguments
                for arg in &d.args {
                    self.expr(arg);
                }
            }
        }
    }
    fn check_function(&mut self, f: &Function, class: Option<&str>) {
        let owner = match class {
            Some(c) => format!("method '{}.{}'", c, f.name),
            None => format!("function '{}'", f.name),
        };
        self.validate_decorators(&f.decorators, &owner);
        if f.is_extern {
            self.validate_extern(f, class);
            return;
        }
        if f.is_async && class.is_some() {
            self.error(format!(
                "async methods are not supported yet ('{}.{}'); use a top-level async fn",
                class.unwrap_or("?"),
                f.name
            ));
        }
        if f.is_async && !f.type_params.is_empty() {
            self.error(format!(
                "generic async function '{}' is not supported yet; drop the type parameters",
                f.name
            ));
        }
        if f.is_async {
            if let Some(TypeExpr::Generic(n, args)) = &f.return_type {
                if n == "Coroutine" && args.len() == 1 {
                    // Explicit Coroutine<T> return spelling: body returns T.
                }
            }
        }
        let old_return = self.return_type.clone();
        let old_in_function = self.in_function;
        let old_generics = self.current_generics.clone();
        let mut generics: Vec<String> = match class {
            Some(c) => self.class_params.get(c).cloned().unwrap_or_default(),
            None => vec![],
        };
        for g in &f.type_params {
            if !generics.contains(g) {
                generics.push(g.clone());
            }
        }
        self.current_generics = generics.clone();
        self.return_type = f
            .return_type
            .as_ref()
            .map(|t| Ty::from_expr_generic(t, &generics))
            .unwrap_or(Ty::Any);
        if f.is_async {
            if let Ty::Applied(n, a) = &self.return_type {
                if n == "Coroutine" && a.len() == 1 {
                    self.return_type = a[0].clone();
                }
            }
        }
        self.in_function = true;
        {
            let n_var = f.params.iter().filter(|p| p.is_vararg).count();
            let n_kw = f.params.iter().filter(|p| p.is_kwargs).count();
            if n_var > 1 {
                self.error(format!(
                    "function '{}' declares more than one *args parameter",
                    f.name
                ));
            }
            if n_kw > 1 {
                self.error(format!(
                    "function '{}' declares more than one **kwargs parameter",
                    f.name
                ));
            }
            let mut seen_kwargs = false;
            for p in &f.params {
                if seen_kwargs {
                    self.error(format!(
                        "parameter '{}' of '{}' follows **kwargs",
                        p.name, f.name
                    ));
                }
                if p.is_kwargs {
                    seen_kwargs = true;
                }
                if (p.is_vararg || p.is_kwargs) && p.default.is_some() {
                    self.error(format!(
                        "{} parameter '{}' of '{}' cannot have a default value",
                        if p.is_vararg { "*args" } else { "**kwargs" },
                        p.name,
                        f.name
                    ));
                }
            }
        }
        self.scopes.push(HashMap::new());
        for (i, p) in f.params.iter().enumerate() {
            let ty = param_ty(p, &generics);
            self.declare(&p.name, Binding { ty, mutable: false });
            if i == 0 && p.name == "self" {
                if let Some(c) = class {
                    if let Some(scope) = self.scopes.last_mut() {
                        scope.insert(
                            "self".into(),
                            Binding {
                                ty: Ty::Class(c.into()),
                                mutable: false,
                            },
                        );
                    }
                }
            }
        }
        if let Some(c) = class {
            if let Some(base) = self.class_bases.get(c).cloned() {
                let super_ty = self
                    .class_base_tys
                    .get(c)
                    .cloned()
                    .unwrap_or_else(|| Ty::Class(base));
                if let Some(scope) = self.scopes.last_mut() {
                    scope.insert(
                        "super".into(),
                        Binding {
                            ty: super_ty,
                            mutable: false,
                        },
                    );
                }
            } else if let Some(scope) = self.scopes.last_mut() {
                // `super` in a base-less class still resolves to a name so the
                // diagnostic points at the missing base rather than being
                // reported as an unrelated unresolved identifier at each use.
                scope.insert(
                    "super".into(),
                    Binding {
                        ty: Ty::Unknown,
                        mutable: false,
                    },
                );
            }
        }
        for stmt in &f.body {
            self.stmt(stmt);
        }
        if !matches!(&self.return_type, Ty::Any | Ty::Void) && !returns_on_all_paths(&f.body) {
            self.error(format!(
                "function '{}' may finish without returning a value of type {}",
                f.name,
                self.return_type.name()
            ));
        }
        self.scopes.pop();
        self.return_type = old_return;
        self.in_function = old_in_function;
        self.current_generics = old_generics;
    }
    fn stmt(&mut self, s: &Stmt) {
        match s {
            Stmt::Var(v) => {
                let actual = v
                    .value
                    .as_ref()
                    .map(|e| self.expr(e))
                    .unwrap_or(Ty::Unknown);
                let declared =
                    v.ty.as_ref()
                        .map(|t| Ty::from_expr_generic(t, &self.current_generics.clone()))
                        .unwrap_or(actual.clone());
                if v.value.is_none() && v.ty.is_none() {
                    self.error(format!(
                        "variable '{}' requires a type or initializer",
                        v.name
                    ));
                }
                // `var juan = numbers.append(10);` initializes from a void
                // call: refuse it as an error (not merely a never-read
                // warning) and offer both repairs — delete the declaration
                // and call it as its own statement, or give it a value.
                let void_init = v.value.is_some()
                    && self.reject_void_value(
                        &actual,
                        format!(
                            "variable '{}' is initialized with a void value, which produces no value",
                            v.name
                        ),
                        format!(
                            "remove this declaration and use the call as its own statement, or initialize '{}' with a value (a literal, a variable, or a call that returns one)",
                            v.name
                        ),
                    );
                if v.value.is_some() && !void_init {
                    self.compatible(&declared, &actual, &format!("variable '{}'", v.name));
                }
                // A void-inferred binding would poison later uses with
                // cascades; bind it as unknown so this one error stands.
                let bind_ty = if void_init && matches!(declared, Ty::Void) {
                    Ty::Unknown
                } else {
                    declared
                };
                self.declare(
                    &v.name,
                    Binding {
                        ty: bind_ty,
                        mutable: v.mutable,
                    },
                );
            }
            Stmt::Expr(e) => {
                self.expr(e);
            }
            Stmt::Return(e) => {
                if !self.in_function {
                    self.error("return used outside a function");
                }
                let actual = e.as_ref().map(|x| self.expr(x)).unwrap_or(Ty::Void);
                let expected = self.return_type.clone();
                if e.is_some()
                    && self.reject_void_value(
                        &actual,
                        "cannot return a void value: it produces no value to return".to_string(),
                        "return a value (a literal, a variable, or a call that returns one), or use a bare `return;`".to_string(),
                    )
                {
                    // Already reported; skip the generic mismatch cascade.
                } else if expected != Ty::Any {
                    self.compatible(&expected, &actual, "return value");
                }
            }
            Stmt::If {
                condition,
                then_body,
                else_body,
            } => {
                let t = self.expr(condition);
                self.compatible(&Ty::Bool, &t, "if condition");
                self.block(then_body);
                self.block(else_body);
            }
            Stmt::While { condition, body } => {
                let t = self.expr(condition);
                self.compatible(&Ty::Bool, &t, "while condition");
                self.loops += 1;
                self.block(body);
                self.loops -= 1;
            }
            Stmt::For {
                name,
                iterable,
                body,
            } => {
                let t = self.expr(iterable);
                let item = match t.clone() {
                    Ty::List(x) | Ty::Range(x) => *x,
                    Ty::Map(k, _) => *k,
                    Ty::Str => Ty::Str,
                    Ty::Any => Ty::Any,
                    Ty::Unknown => Ty::Any,
                    _ => {
                        self.error(format!("value of type {} is not iterable", t.name()));
                        Ty::Any
                    }
                };
                self.scopes.push(HashMap::new());
                self.declare(
                    name,
                    Binding {
                        ty: item,
                        mutable: false,
                    },
                );
                self.loops += 1;
                for x in body {
                    self.stmt(x);
                }
                self.loops -= 1;
                self.scopes.pop();
            }
            Stmt::Break | Stmt::Continue => {
                if self.loops == 0 {
                    self.error("break/continue used outside a loop");
                }
            }
            Stmt::Block(b) => self.block(b),
            Stmt::Raise(value) => {
                if let Some(e) = value {
                    let raised = self.expr(e);
                    if !matches!(
                        raised,
                        Ty::Class(_) | Ty::Applied(_, _) | Ty::Any | Ty::Unknown
                    ) {
                        self.error(format!(
                            "raise expects an exception object, found {}",
                            raised.name()
                        ));
                    }
                }
            }
            Stmt::Try {
                body,
                handlers,
                else_body,
                finally_body,
            } => {
                self.block(body);
                for h in handlers {
                    if let Some(TypeExpr::Named(name)) = &h.ty {
                        let builtin = crate::stdlib::is_exception_type(name);
                        if !builtin && !self.classes.contains_key(name) {
                            let mut candidates: Vec<String> = crate::stdlib::EXCEPTION_TYPES
                                .iter()
                                .map(|s| s.to_string())
                                .collect();
                            candidates.extend(self.classes.keys().cloned());
                            self.error_suggest(
                                format!("unknown exception type '{}'", name),
                                name,
                                candidates,
                            );
                        }
                    }
                }
                for h in handlers {
                    self.scopes.push(HashMap::new());
                    if let Some(name) = &h.name {
                        // The bound handler variable is the exception
                        // message string (see MIGRATING_FROM_PYTHON);
                        // declare it truthfully as Str so misuse (e.g.
                        // field access) fails here, not at build time.
                        self.declare(
                            name,
                            Binding {
                                ty: Ty::Str,
                                mutable: false,
                            },
                        );
                    }
                    for stmt in &h.body {
                        self.stmt(stmt);
                    }
                    self.scopes.pop();
                }
                self.block(else_body);
                self.block(finally_body);
            }
        }
    }
    fn block(&mut self, b: &[Stmt]) {
        self.scopes.push(HashMap::new());
        for s in b {
            self.stmt(s);
        }
        self.scopes.pop();
    }
    fn expr(&mut self, e: &Expr) -> Ty {
        match e {
            Expr::Literal(l) => match l {
                Literal::Int(_) => Ty::Int,
                Literal::Float(_) => Ty::Float,
                Literal::Str(_) => Ty::Str,
                Literal::Bool(_) => Ty::Bool,
                Literal::None => Ty::None,
            },
            Expr::Ternary {
                then_expr,
                condition,
                else_expr,
            } => {
                let ct = self.expr(condition);
                self.compatible(&Ty::Bool, &ct, "conditional expression condition");
                let tt = self.expr(then_expr);
                let et = self.expr(else_expr);
                if let Some(merged) = tt.merge_with_bases(&et, &self.class_bases) {
                    merged
                } else if tt == Ty::None && et != Ty::None {
                    Ty::Optional(Box::new(et))
                } else if et == Ty::None && tt != Ty::None {
                    Ty::Optional(Box::new(tt))
                } else {
                    self.error(format!(
                        "conditional expression branches have incompatible types {} and {}",
                        tt.name(),
                        et.name()
                    ));
                    Ty::Any
                }
            }
            Expr::Await(operand) => {
                let t = self.expr(operand);
                match &t {
                    Ty::Applied(n, a) if n == "Coroutine" && a.len() == 1 => a[0].clone(),
                    Ty::Class(n) if n == "Coroutine" => Ty::Any,
                    Ty::Any | Ty::Unknown => Ty::Any,
                    other => {
                        self.error(format!(
                            "await expects a Coroutine<T> value (the result of calling an async fn), found {}",
                            other.name()
                        ));
                        Ty::Any
                    }
                }
            }
            Expr::Name(n) => {
                if let Some(b) = self.lookup(n) {
                    b.ty
                } else if let Some((p, r, _)) = self.functions.get(n) {
                    Ty::Function(p.clone(), Box::new(r.clone()))
                } else if crate::stdlib::is_builtin(n) {
                    Ty::Any
                } else if crate::stdlib::is_exception_type(n) {
                    Ty::Class(n.clone())
                } else if n == "__swpl_slice__" || n == "__swpl_callable_of__" {
                    // Internal builtin callees (parser desugars).
                    Ty::Any
                } else {
                    let candidates = self.visible_names();
                    self.error_suggest(format!("unresolved name '{}'", n), n, candidates);
                    Ty::Unknown
                }
            }
            Expr::List(xs) | Expr::Tuple(xs) => {
                let mut item = Ty::Unknown;
                let mut widened = false;
                for x in xs {
                    let t = self.expr(x);
                    if self.reject_void_value(
                        &t,
                        "a list element cannot be void: it produces no value".to_string(),
                        "remove the void call from the list, or replace it with a value-returning expression".to_string(),
                    ) {
                        continue;
                    }
                    if widened {
                        continue;
                    }
                    if let Some(merged) = item.merge_with_bases(&t, &self.class_bases) {
                        item = merged;
                    } else {
                        // Heterogeneous literals widen to List<any> (Python parity).
                        item = Ty::Any;
                        widened = true;
                    }
                }
                Ty::List(Box::new(item))
            }
            Expr::Unary { op, expr } => {
                let t = self.expr(expr);
                match op.as_str() {
                    "not" => {
                        self.compatible(&Ty::Bool, &t, "logical negation");
                        Ty::Bool
                    }
                    "~" => {
                        // Python: `~x` dispatches `__invert__` on a
                        // class operand defining it.
                        if let Some(r) = self.dunder_result(&t, "__invert__") {
                            return r;
                        }
                        self.compatible(&Ty::Int, &t, "bitwise negation");
                        Ty::Int
                    }
                    "+" | "-" => {
                        // Python: `-x`/`+x` dispatch `__neg__`/`__pos__`
                        // on a class operand defining them.
                        let dunder = if op == "-" { "__neg__" } else { "__pos__" };
                        if let Some(r) = self.dunder_result(&t, dunder) {
                            return r;
                        }
                        if !matches!(&t, Ty::Int | Ty::Float | Ty::Any | Ty::Unknown) {
                            self.error(format!(
                                "unary '{}' requires a number, found {}",
                                op,
                                t.name()
                            ));
                        }
                        t
                    }
                    _ => Ty::Any,
                }
            }
            Expr::Binary { left, op, right } => {
                let a = self.expr(left);
                let b = self.expr(right);
                self.binary(&a, op, &b)
            }
            Expr::ChainCompare { operands, ops } => {
                // Python semantics: each operand evaluated once, left-to-right;
                // short-circuit on first false comparison; overall type is Bool.
                // We check each adjacent pair for compatibility.
                if operands.len() != ops.len() + 1 {
                    self.error(format!(
                        "internal error: chained comparison has {} operands and {} ops",
                        operands.len(),
                        ops.len()
                    ));
                    return Ty::Bool;
                }
                let mut prev_ty = self.expr(&operands[0]);
                for (i, op) in ops.iter().enumerate() {
                    let curr_ty = self.expr(&operands[i + 1]);
                    // Check that the comparison is valid between prev_ty and curr_ty.
                    self.binary(&prev_ty, op, &curr_ty);
                    prev_ty = curr_ty;
                }
                Ty::Bool
            }
            Expr::Assign { target, op, value } => {
                let v = self.expr(value);
                match target.as_ref() {
                    Expr::Name(n) => {
                        // Walrus `:=`: assignment expression. Like `=` on a
                        // declared binding, plus it declares the binding
                        // (in the current scope, typed from the RHS) when
                        // the name is not visible yet — Python semantics.
                        let walrus = op == ":=";
                        if let Some(binding) = self.lookup(n) {
                            // Python augmented assignment on a class
                            // operand (`x += y` -> `__iadd__`/`__add__`):
                            // Typed-HIR checks the RHS against the
                            // dunder, and the expression type is the
                            // dunder's return type.
                            let aug_ret: Option<Ty> = if op != "=" && !walrus {
                                crate::typed_hir::augmented_dunder(op).and_then(
                                    |(imethod, method)| {
                                        self.dunder_result(&binding.ty, imethod)
                                            .or_else(|| self.dunder_result(&binding.ty, method))
                                    },
                                )
                            } else {
                                None
                            };
                            if !binding.mutable {
                                self.error_help(
                                    format!(
                                        "cannot assign to immutable binding '{}' (declared with let)",
                                        n
                                    ),
                                    "declare it with 'var' if it must be reassigned",
                                );
                            }
                            let void_rhs = (op == "=" || walrus)
                                && self.reject_void_value(
                                    &v,
                                    format!("cannot assign a void value to '{}'", n),
                                    "the right-hand side returns no value; use the call as its own statement, or assign a value-returning expression".to_string(),
                                );
                            if !void_rhs && aug_ret.is_none() {
                                self.compatible(&binding.ty, &v, &format!("assignment to '{}'", n));
                            }
                            if op != "=" && !walrus && aug_ret.is_none() {
                                let string_concat_ok = op == "+="
                                    && binding.ty == Ty::Str
                                    && matches!(v, Ty::Str | Ty::Any | Ty::Unknown);
                                if !string_concat_ok
                                    && !matches!(
                                        &binding.ty,
                                        Ty::Int | Ty::Float | Ty::Any | Ty::Unknown
                                    )
                                {
                                    self.error(format!(
                                        "compound assignment '{}' requires a numeric or string-concatenation target",
                                        op
                                    ));
                                }
                                if binding.ty == Ty::Str
                                    && !string_concat_ok
                                    && !matches!(v, Ty::Any | Ty::Unknown)
                                {
                                    self.error(format!(
                                        "compound assignment '{}' on a str requires '+=' with a str value",
                                        op
                                    ));
                                }
                            }
                            aug_ret.unwrap_or(binding.ty)
                        } else if walrus {
                            // Walrus on a fresh name declares it here.
                            let void_rhs = self.reject_void_value(
                                &v,
                                format!("cannot assign a void value to '{}'", n),
                                "the right-hand side returns no value; use the call as its own statement, or assign a value-returning expression".to_string(),
                            );
                            if !void_rhs {
                                self.declare(
                                    n,
                                    Binding {
                                        ty: v.clone(),
                                        mutable: true,
                                    },
                                );
                            }
                            v
                        } else {
                            let candidates = self.visible_names();
                            self.error_suggest(
                                format!("assignment to unresolved name '{}'", n),
                                n,
                                candidates,
                            );
                            Ty::Unknown
                        }
                    }
                    Expr::Member { object, name } => {
                        let obj = self.expr(object);
                        let (cname, subst) = match &obj {
                            Ty::Class(c) => (Some(c.clone()), HashMap::new()),
                            Ty::Applied(c, a) => (Some(c.clone()), self.subst_for(c, a)),
                            _ => (None, HashMap::new()),
                        };
                        if let Some(c) = cname {
                            if let Some(b) = self.classes.get(&c).and_then(|m| m.get(name)).cloned()
                            {
                                let bty = substitute_ty(&b.ty, &subst);
                                if !b.mutable {
                                    self.error(format!(
                                        "cannot assign to immutable field '{}.{}'",
                                        c, name
                                    ));
                                }
                                // Augmented assignment on a class-typed
                                // field dispatches its dunder (Python);
                                // Typed-HIR checks the RHS against it
                                // and the result is the dunder's type.
                                let aug_ret: Option<Ty> = if op != "=" {
                                    crate::typed_hir::augmented_dunder(op).and_then(
                                        |(imethod, method)| {
                                            self.dunder_result(&bty, imethod)
                                                .or_else(|| self.dunder_result(&bty, method))
                                        },
                                    )
                                } else {
                                    None
                                };
                                if !self.reject_void_value(
                                    &v,
                                    format!("cannot assign a void value to field '{}.{}'", c, name),
                                    "the right-hand side returns no value; use the call as its own statement, or assign a value-returning expression".to_string(),
                                ) && aug_ret.is_none() {
                                    self.compatible(&bty, &v, "field assignment");
                                }
                                aug_ret.unwrap_or(bty)
                            } else {
                                self.member_error(&c.clone(), name);
                                Ty::Unknown
                            }
                        } else if matches!(obj, Ty::Any) {
                            // Dynamic member assignment on `any`: the
                            // field is resolved by name at runtime.
                            Ty::Any
                        } else {
                            self.error("member assignment target is not a class instance");
                            Ty::Unknown
                        }
                    }
                    Expr::Index { object, index } => {
                        let o = self.expr(object);
                        let i = self.expr(index);
                        match o.clone() {
                            Ty::List(t) => {
                                self.compatible(&Ty::Int, &i, "list index");
                                // Augmented assignment on a class-typed
                                // element dispatches its dunder (Python).
                                let aug_ret: Option<Ty> = if op != "=" {
                                    crate::typed_hir::augmented_dunder(op).and_then(
                                        |(imethod, method)| {
                                            self.dunder_result(&t, imethod)
                                                .or_else(|| self.dunder_result(&t, method))
                                        },
                                    )
                                } else {
                                    None
                                };
                                if !self.reject_void_value(
                                    &v,
                                    "cannot store a void value in a list".to_string(),
                                    "only values can be stored; use the void call as its own statement, or store a value-returning expression".to_string(),
                                ) && aug_ret.is_none() {
                                    self.compatible(&t, &v, "list item assignment");
                                }
                                aug_ret.unwrap_or(*t)
                            }
                            Ty::Map(k, t) => {
                                self.compatible(&k, &i, "map key assignment");
                                // Augmented assignment on a class-typed
                                // value dispatches its dunder (Python).
                                let aug_ret: Option<Ty> = if op != "=" {
                                    crate::typed_hir::augmented_dunder(op).and_then(
                                        |(imethod, method)| {
                                            self.dunder_result(&t, imethod)
                                                .or_else(|| self.dunder_result(&t, method))
                                        },
                                    )
                                } else {
                                    None
                                };
                                if !self.reject_void_value(
                                    &v,
                                    "cannot store a void value in a map".to_string(),
                                    "only values can be stored; use the void call as its own statement, or store a value-returning expression".to_string(),
                                ) && aug_ret.is_none() {
                                    self.compatible(&t, &v, "map value assignment");
                                }
                                aug_ret.unwrap_or(*t)
                            }
                            Ty::Any => Ty::Any,
                            _ => {
                                self.error("indexed assignment requires a mutable list or map");
                                Ty::Unknown
                            }
                        }
                    }
                    _ => {
                        self.error("invalid assignment target");
                        Ty::Unknown
                    }
                }
            }
            Expr::Call {
                callee,
                args,
                kwargs,
                type_args,
            } => {
                let c = self.expr(callee);
                // `*args` unpack markers (`__swpl_unpack__(xs)`) and
                // `**kwargs` markers are expanded by Typed-HIR once the
                // callee signature is known: check only the inner
                // collection here (never resolve the marker name), and
                // relax the exact-arity diagnosis below for this call.
                fn is_unpack_arg<'a>(a: &'a Expr) -> Option<&'a Expr> {
                    if let Expr::Call {
                        callee: inner_callee,
                        args: inner_args,
                        ..
                    } = a
                    {
                        if matches!(inner_callee.as_ref(), Expr::Name(n) if n == "__swpl_unpack__")
                        {
                            return inner_args.first();
                        }
                    }
                    None
                }
                let has_unpack = args.iter().any(|a| is_unpack_arg(a).is_some())
                    || kwargs.iter().any(|(n, _)| n == "__swpl_kwargs_unpack__");
                let mut arg_types: Vec<Ty> = args
                    .iter()
                    .map(|a| {
                        if let Some(inner) = is_unpack_arg(a) {
                            self.expr(inner)
                        } else {
                            self.expr(a)
                        }
                    })
                    .collect();
                // HIR validates kwargs against parameter names/defaults; the
                // AST checker only needs the value types inferred (once).
                let kw_types: Vec<Ty> = kwargs
                    .iter()
                    .map(|(n, v)| {
                        if n == "__swpl_kwargs_unpack__" {
                            self.expr(v)
                        } else {
                            self.expr(v)
                        }
                    })
                    .collect();
                arg_types.extend(kw_types);
                // A void argument produces no value to pass (e.g.
                // `print(noret())`): reject it here so every callee shape
                // (builtin, overload, method, constructor) fails closed
                // with this message instead of a cryptic lowering error.
                for (index, ty) in arg_types.iter().enumerate() {
                    self.reject_void_value(
                        ty,
                        format!(
                            "argument {} produces no value (void) and cannot be passed",
                            index + 1
                        ),
                        "use the void call as its own statement, or pass a value-returning expression".to_string(),
                    );
                }
                if let Expr::Name(n) = callee.as_ref() {
                    if n == "range" {
                        if arg_types.is_empty() || arg_types.len() > 3 {
                            self.error(
                                "range expects a stop integer, or a start and a stop integer, or a start, stop and step integer",
                            );
                        }
                        for (index, ty) in arg_types.iter().enumerate() {
                            if !matches!(ty, Ty::Void) {
                                self.compatible(
                                    &Ty::Int,
                                    ty,
                                    &format!("range argument {}", index + 1),
                                );
                            }
                        }
                        Ty::Range(Box::new(Ty::Int))
                    } else if n == "__swpl_callable_of__" {
                        // Closure creation from lambda / fn-expression /
                        // nested-fn / comprehension lifting: args are
                        // [synthetic fn value, capture env List<any>].
                        // The result is the synthetic function's type
                        // minus its leading environment parameter.
                        if arg_types.len() != 2 {
                            self.error(
                                "__swpl_callable_of__ expects a function and an environment list",
                            );
                            Ty::Unknown
                        } else {
                            match &arg_types[0] {
                                Ty::Function(params, r) if !params.is_empty() => {
                                    Ty::Function(params[1..].to_vec(), r.clone())
                                }
                                Ty::Any | Ty::Unknown => Ty::Any,
                                other => {
                                    self.error(format!(
                                        "closure creation expects a function value, found {}",
                                        other.name()
                                    ));
                                    Ty::Unknown
                                }
                            }
                        }
                    } else if n == "__swpl_slice__" {
                        // Internal slice builtin from `obj[a:b:c]` desugar:
                        // result type follows the sliced value, bounds are
                        // int/None/any. An optional 5th bool arg requests
                        // a plain-list result (starred-target desugar).
                        if arg_types.len() != 4 && arg_types.len() != 5 {
                            self.error("slice expects a value and three bounds");
                            Ty::Unknown
                        } else {
                            for (i, ty) in arg_types[1..4].iter().enumerate() {
                                if !matches!(
                                    ty,
                                    Ty::Int | Ty::None | Ty::Any | Ty::Unknown | Ty::Void
                                ) {
                                    self.error(format!(
                                        "slice bound {} must be int or None, found {}",
                                        i + 1,
                                        ty.name()
                                    ));
                                }
                            }
                            match &arg_types[0] {
                                Ty::Str => Ty::Str,
                                Ty::List(item) => Ty::List(item.clone()),
                                Ty::Range(item) => Ty::List(item.clone()),
                                Ty::Any | Ty::Unknown => Ty::Any,
                                other => {
                                    self.error(format!(
                                        "value of type {} is not sliceable (expected str, List, or any)",
                                        other.name()
                                    ));
                                    Ty::Unknown
                                }
                            }
                        }
                    } else if let Some(cands) = self.function_overloads.get(n).cloned() {
                        if has_unpack || self.variadic_functions.contains(n) {
                            // `f(*xs)` / `f(**kw)`: final arity/types are
                            // settled by Typed-HIR expansion; take the
                            // canonical overload's result type.
                            let (params, result, _, _) = &cands[0];
                            let mut subst = HashMap::new();
                            for (p, a) in params.iter().zip(arg_types.iter()) {
                                let _ = unify_generic(p, a, &mut subst, &self.class_bases);
                            }
                            return_from_generic(result, &subst)
                        } else if !kwargs.is_empty() {
                            // Kwarg/default filling is validated by Typed-HIR;
                            // approximate the result from the canonical overload.
                            let (params, result, _, _) = &cands[0];
                            let mut subst = HashMap::new();
                            for (p, a) in params.iter().zip(arg_types.iter()) {
                                if matches!(a, Ty::Void) {
                                    continue; // already reported above
                                }
                                let _ = unify_generic(p, a, &mut subst, &self.class_bases);
                            }
                            return_from_generic(result, &subst)
                        } else {
                            let mut chosen: Option<Ty> = None;
                            for (params, result, _, min_args) in &cands {
                                if arg_types.len() < *min_args || arg_types.len() > params.len() {
                                    continue;
                                }
                                let mut subst = HashMap::new();
                                if params.iter().zip(arg_types.iter()).all(|(p, a)| {
                                    // Void arguments were already reported;
                                    // do not cascade an overload mismatch.
                                    matches!(a, Ty::Void)
                                        || unify_generic(p, a, &mut subst, &self.class_bases)
                                }) {
                                    chosen = Some(return_from_generic(result, &subst));
                                    break;
                                }
                            }
                            match chosen {
                                Some(r) => r,
                                None if cands.len() == 1 => {
                                    let (params, result, _, min_args) = &cands[0];
                                    if arg_types.len() < *min_args || arg_types.len() > params.len()
                                    {
                                        self.error(format!(
                                            "function '{}' expects {} argument(s), received {}",
                                            n,
                                            params.len(),
                                            arg_types.len()
                                        ));
                                    }
                                    let mut subst = HashMap::new();
                                    for (i, (p, a)) in
                                        params.iter().zip(arg_types.iter()).enumerate()
                                    {
                                        if matches!(a, Ty::Void) {
                                            continue; // already reported above
                                        }
                                        if !unify_generic(p, a, &mut subst, &self.class_bases) {
                                            self.error(format!(
                                                "type mismatch in argument {} of '{}': expected {}, found {}",
                                                i + 1,
                                                n,
                                                p.name(),
                                                a.name()
                                            ));
                                        }
                                    }
                                    return_from_generic(result, &subst)
                                }
                                None => {
                                    self.error(format!(
                                        "function '{}' does not match any overload for the supplied arguments",
                                        n
                                    ));
                                    Ty::Unknown
                                }
                            }
                        }
                    } else if let Some(result) = builtin_result_ty(n, &arg_types) {
                        result
                    } else {
                        match c.clone() {
                            Ty::Function(params, r) => {
                                // Kwarg values are appended after the positional
                                // types above; only the leading positional prefix
                                // aligns with `params`. Kwarg name/type binding is
                                // validated by Typed-HIR (see the overload branch).
                                let check_n = if kwargs.is_empty() {
                                    params.len()
                                } else {
                                    args.len()
                                };
                                for (i, (p, a)) in params
                                    .iter()
                                    .zip(arg_types.iter())
                                    .enumerate()
                                    .take(check_n)
                                {
                                    if !matches!(a, Ty::Void) {
                                        self.compatible(p, a, &format!("argument {}", i + 1));
                                    }
                                }
                                *r
                            }
                            Ty::Class(n) => {
                                let positional = &arg_types[..args.len()];
                                self.ctor_result(&n, positional, type_args)
                            }
                            Ty::Any | Ty::Unknown => Ty::Any,
                            _ => Ty::Unknown,
                        }
                    }
                } else {
                    match c.clone() {
                        Ty::Function(params, r) => {
                            // A non-static method's first declared parameter is its
                            // implicit receiver (self/cls). Member-call syntax supplies
                            // that receiver through the object expression, so only the
                            // remaining parameters are source-level arguments. A
                            // @staticmethod has NO implicit receiver: all of its
                            // parameters are source-level arguments, whether reached
                            // via class, instance, qualified module path, or alias.
                            let is_member_call = matches!(callee.as_ref(), Expr::Member { .. });
                            // Resolve the receiver's class for any object shape
                            // (plain name, `mod.Class`, `obj.field`, `make().m()`):
                            // first hit walking up the base chain gives the declared
                            // method's minimum arity and static-ness. The object was
                            // already evaluated while typing the callee, so this
                            // quiet re-evaluation only reads its type; any duplicate
                            // diagnostics are truncated away. Excess arguments are
                            // rejected exactly as before.
                            let mut recv_class: Option<String> = None;
                            let mut eff_min: Option<usize> = None;
                            let mut method_is_static = false;
                            let mut method_found = false;
                            // Unbound instance-method call `K.im(k, 10)`: the
                            // member's object is the class name itself (not
                            // shadowed by a local variable) and the first
                            // argument is an instance of that class (or a
                            // subclass / dynamic). Python semantics: the
                            // receiver is explicit, so nothing is skipped.
                            // Without this, `check` rejected the verified
                            // shape while Typed-HIR accepted it (parity gap).
                            let mut is_unbound_call = false;
                            let mut call_on_function = false;
                            if let Expr::Member { object, name } = callee.as_ref() {
                                let err_len = self.errors.len();
                                let obj_ty = self.expr(object);
                                self.errors.truncate(err_len);
                                // `f.call(...)` where `f` is itself a
                                // function value (plain fn, lambda, or a
                                // bound-method value): the member is not a
                                // declared method of a receiver class, so
                                // the legacy member-call receiver skip
                                // must not fire blindly (see below).
                                call_on_function =
                                    name.as_str() == "call" && matches!(obj_ty, Ty::Function(_, _));
                                let obj_class: Option<String> = match &obj_ty {
                                    Ty::Class(c) => Some(c.clone()),
                                    Ty::Applied(c, _) => Some(c.clone()),
                                    _ => None,
                                };
                                if let Some(cls) = obj_class {
                                    recv_class = Some(cls.clone());
                                    if let Expr::Name(clsname) = object.as_ref() {
                                        let shadowed = self
                                            .scopes
                                            .iter()
                                            .rev()
                                            .any(|s| s.contains_key(clsname.as_str()));
                                        let first_ok = match arg_types.first() {
                                            Some(Ty::Class(rc)) => {
                                                class_is_subtype(rc, &cls, &self.class_bases)
                                            }
                                            Some(Ty::Applied(rc, _)) => {
                                                class_is_subtype(rc, &cls, &self.class_bases)
                                            }
                                            Some(Ty::Any) | Some(Ty::Unknown) => true,
                                            _ => false,
                                        };
                                        if first_ok
                                            && !shadowed
                                            && clsname.as_str() == cls.as_str()
                                            && self.classes.contains_key(clsname.as_str())
                                        {
                                            is_unbound_call = true;
                                        }
                                    }
                                    let mut cur = cls;
                                    for _ in 0..=self.class_bases.len() {
                                        if let Some(m) = self
                                            .method_mins
                                            .get(&(cur.clone(), name.clone()))
                                            .copied()
                                        {
                                            method_found = true;
                                            method_is_static = self
                                                .static_methods
                                                .contains(&(cur.clone(), name.clone()));
                                            eff_min =
                                                Some(if method_is_static || is_unbound_call {
                                                    m
                                                } else {
                                                    m.saturating_sub(1)
                                                });
                                            break;
                                        }
                                        match self.class_bases.get(&cur) {
                                            Some(base) => cur = base.clone(),
                                            None => break,
                                        }
                                    }
                                }
                            }
                            // Skip the implicit receiver only for a declared
                            // non-static method. When the receiver class resolved
                            // but no method was found (callable field/property),
                            // nothing is implicit. When no receiver class could be
                            // resolved (primitives, exotic shapes), keep the legacy
                            // skip: Typed-HIR still validates the call.
                            let skip_receiver = if call_on_function {
                                // `.call` on a function value: skip the
                                // receiver only for a bound-method value,
                                // whose semantic type still carries `self`
                                // as params[0]. Detect that by arity
                                // (params == args + 1) plus alignment: the
                                // skip alignment must be strictly more
                                // compatible than the plain alignment.
                                // Plain fns/lambdas called with fewer args
                                // than params (defaults) keep params as-is;
                                // Typed-HIR validates the exact arity.
                                let mismatches = |offset: usize| {
                                    params
                                        .iter()
                                        .skip(offset)
                                        .zip(arg_types.iter())
                                        .filter(|(p, a)| {
                                            !matches!(a, Ty::Void)
                                                && !accepts_with_bases(p, a, &self.class_bases)
                                        })
                                        .count()
                                };
                                params.len() == arg_types.len() + 1
                                    && !params.is_empty()
                                    && mismatches(1) < mismatches(0)
                            } else {
                                is_member_call
                                    && !is_unbound_call
                                    && !method_is_static
                                    && (method_found || recv_class.is_none())
                            };
                            let params = if skip_receiver {
                                params.into_iter().skip(1).collect::<Vec<_>>()
                            } else if !is_member_call
                                && params.len() == arg_types.len() + 1
                                && !params.is_empty()
                            {
                                // Bound-method value reached through a
                                // non-member callee shape (`fs[0](x)` over
                                // a list of bound methods): the member
                                // type still carries the implicit receiver
                                // as its first parameter, but the stored
                                // callable is already bound. Typed-HIR
                                // validates the exact arity again, so this
                                // leniency can only affect which stage
                                // reports a genuinely wrong call.
                                params.into_iter().skip(1).collect::<Vec<_>>()
                            } else {
                                params
                            };
                            let arity_bad = if !kwargs.is_empty() {
                                false
                            } else if arg_types.len() > params.len() {
                                true
                            } else {
                                match eff_min {
                                    Some(m) => arg_types.len() < m,
                                    None => !is_member_call && arg_types.len() < params.len(),
                                }
                            };
                            if arity_bad {
                                self.error(format!(
                                    "function expects {} argument(s), received {}",
                                    params.len(),
                                    arg_types.len()
                                ));
                            }
                            // As above, kwarg values trail the positional types;
                            // only the positional prefix is checked here.
                            let check_n = if kwargs.is_empty() {
                                params.len()
                            } else {
                                args.len()
                            };
                            for (i, (p, a)) in params
                                .iter()
                                .zip(arg_types.iter())
                                .enumerate()
                                .take(check_n)
                            {
                                if !matches!(a, Ty::Void) {
                                    self.compatible(p, a, &format!("argument {}", i + 1));
                                }
                            }
                            // Generic method: substitute the call's type
                            // arguments into the declared result, exactly
                            // like generic top-level functions above.
                            // Without this `var r = box.echo(item)` infers
                            // the abstract `T` and `r.v()` is rejected with
                            // "type T has no member 'v'" even though the
                            // concrete specialization returns `Item`.
                            let mut subst = HashMap::new();
                            for (p, a) in params.iter().zip(arg_types.iter()).take(check_n) {
                                if !matches!(a, Ty::Void) {
                                    let _ = unify_generic(p, a, &mut subst, &self.class_bases);
                                }
                            }
                            return_from_generic(&r, &subst)
                        }
                        Ty::Class(n) => {
                            let positional = &arg_types[..args.len()];
                            self.ctor_result(&n, positional, type_args)
                        }
                        Ty::Any | Ty::Unknown => Ty::Any,
                        _ => {
                            self.error(format!("value of type {} is not callable", c.name()));
                            Ty::Unknown
                        }
                    }
                }
            }
            Expr::Member { object, name } => {
                let o = self.expr(object);
                match o.clone() {
                    Ty::Applied(c, cargs) if c != "Coroutine" => {
                        let subst = self.subst_for(&c, &cargs);
                        let found = self
                            .classes
                            .get(&c)
                            .and_then(|m| m.get(name))
                            .map(|b| substitute_ty(&b.ty, &subst));
                        if let Some(t) = found {
                            t
                        } else if name != "__getattr__" {
                            let fallback = self
                                .classes
                                .get(&c)
                                .and_then(|m| m.get("__getattr__"))
                                .map(|b| substitute_ty(&b.ty, &subst));
                            match fallback {
                                Some(Ty::Function(params, result))
                                    if params.len() == 2
                                        && matches!(params[1], Ty::Str | Ty::Any) =>
                                {
                                    *result
                                }
                                _ => {
                                    self.member_error(&c.clone(), name);
                                    Ty::Unknown
                                }
                            }
                        } else {
                            self.member_error(&c.clone(), name);
                            Ty::Unknown
                        }
                    }
                    Ty::Class(c) => {
                        let found = self
                            .classes
                            .get(&c)
                            .and_then(|m| m.get(name))
                            .map(|b| b.ty.clone());
                        if let Some(t) = found {
                            t
                        } else if name != "__getattr__" {
                            // Generic fallback (Python `__getattr__`):
                            // a class may define
                            // `fn __getattr__(self, name: str) -> T` and
                            // unknown member reads lower to
                            // `recv.__getattr__("name")` in Typed-HIR.
                            // Declared fields/properties/methods above
                            // always win, exactly like Python.
                            let fallback = self
                                .classes
                                .get(&c)
                                .and_then(|m| m.get("__getattr__"))
                                .map(|b| b.ty.clone());
                            match fallback {
                                Some(Ty::Function(params, result))
                                    if params.len() == 2
                                        && matches!(params[1], Ty::Str | Ty::Any) =>
                                {
                                    *result
                                }
                                _ => {
                                    self.member_error(&c.clone(), name);
                                    Ty::Unknown
                                }
                            }
                        } else {
                            self.member_error(&c.clone(), name);
                            Ty::Unknown
                        }
                    }
                    Ty::Str if name == "length" => Ty::Int,
                    // `f.call(args)` on a function-typed value is the
                    // explicit spelling of calling `f` itself (bound
                    // methods, lambdas, stored fns); the member read
                    // keeps the function's own type so the enclosing
                    // call checks arguments against it.
                    Ty::Function(_, _) if name == "call" => o.clone(),
                    _ if primitive_method_ty(&o, name).is_some() => {
                        primitive_method_ty(&o, name).unwrap()
                    }
                    Ty::Map(k, v) if name == "update" => Ty::Function(
                        vec![Ty::Map(k.clone(), v.clone()), Ty::Map(k, v)],
                        Box::new(Ty::Void),
                    ),
                    Ty::Any => Ty::Any,
                    _ => {
                        self.error(format!("type {} has no member '{}'", o.name(), name));
                        Ty::Unknown
                    }
                }
            }
            Expr::Index { object, index } => {
                let o = self.expr(object);
                let i = self.expr(index);
                // Python: `obj[i]` on a class defining `__getitem__`
                // has the dunder's return type.
                let getitem_ret = self.dunder_result(&o, "__getitem__");
                match o.clone() {
                    Ty::List(t) | Ty::Range(t) => {
                        self.compatible(&Ty::Int, &i, "list index");
                        *t
                    }
                    Ty::Map(k, v) => {
                        self.compatible(&k, &i, "map key");
                        *v
                    }
                    Ty::Str => {
                        self.compatible(&Ty::Int, &i, "string index");
                        Ty::Str
                    }
                    Ty::Any => {
                        // Dynamic subscript: int/str/any keys dispatch on
                        // runtime tags; anything else stays fail-closed.
                        if !matches!(i, Ty::Int | Ty::Str | Ty::Any | Ty::Unknown) {
                            self.error(format!(
                                "cannot index a value of type any with a {} index: indices must be int or str",
                                i.name()
                            ));
                        }
                        Ty::Any
                    }
                    _ if getitem_ret.is_some() => getitem_ret.expect("guarded by is_some() above"),
                    _ => {
                        self.error(format!("type {} cannot be indexed", o.name()));
                        Ty::Unknown
                    }
                }
            }
            Expr::Range { start, end, .. } => {
                let a = self.expr(start);
                let b = self.expr(end);
                if !matches!(a, Ty::Int | Ty::Any | Ty::Unknown)
                    || !matches!(b, Ty::Int | Ty::Any | Ty::Unknown)
                {
                    self.error("range bounds must be integers");
                }
                Ty::Range(Box::new(Ty::Int))
            }
            Expr::Map(xs) => {
                let mut k = Ty::Unknown;
                let mut v = Ty::Unknown;
                let mut kwide = false;
                let mut vwide = false;
                for (a, b) in xs {
                    let kt = self.expr(a);
                    let vt = self.expr(b);
                    let void_entry = self.reject_void_value(
                        &kt,
                        "a map key cannot be void: it produces no value".to_string(),
                        "replace the void call with a value-returning expression, or remove this entry".to_string(),
                    );
                    let void_entry = self.reject_void_value(
                        &vt,
                        "a map value cannot be void: it produces no value".to_string(),
                        "replace the void call with a value-returning expression, or remove this entry".to_string(),
                    ) || void_entry;
                    if void_entry {
                        continue;
                    }
                    if !kwide {
                        if let Some(merged) = k.merge_with_bases(&kt, &self.class_bases) {
                            k = merged;
                        } else {
                            // Heterogeneous keys widen to any (Python dict parity).
                            k = Ty::Any;
                            kwide = true;
                        }
                    }
                    if !vwide {
                        if let Some(merged) = v.merge_with_bases(&vt, &self.class_bases) {
                            v = merged;
                        } else {
                            v = Ty::Any;
                            vwide = true;
                        }
                    }
                }
                Ty::Map(Box::new(k), Box::new(v))
            }
        }
    }
    /// Return type of method `name` declared by the class of a
    /// class-typed value (`Some(ret)` when the class declares it,
    /// inherited members included), used to accept Python-style
    /// operator dispatch (`a + b` -> `a.__add__`, `obj[i]` ->
    /// `obj.__getitem__`, `x += y` -> `__iadd__`/`__add__`).
    /// Typed-HIR performs the full call check; this only needs to
    /// agree on presence and result type.
    fn dunder_result(&self, ty: &Ty, name: &str) -> Option<Ty> {
        let cname = match ty {
            Ty::Class(c) | Ty::Applied(c, _) => c.clone(),
            _ => return None,
        };
        match self.classes.get(&cname).and_then(|m| m.get(name)) {
            Some(Binding {
                ty: Ty::Function(_, ret),
                ..
            }) => Some((**ret).clone()),
            Some(_) => Some(Ty::Any),
            None => None,
        }
    }
    fn binary(&mut self, a: &Ty, op: &str, b: &Ty) -> Ty {
        match op {
            "and" | "or" => {
                self.compatible(&Ty::Bool, a, "logical operator");
                self.compatible(&Ty::Bool, b, "logical operator");
                Ty::Bool
            }
            "==" | "!=" => {
                // Python rich comparison: a class defining `__eq__`
                // on either side (or `__ne__` for `!=`) compares by
                // value through the dunder, not by identity.
                let eq_defined = self.dunder_result(a, "__eq__").is_some()
                    || self.dunder_result(b, "__eq__").is_some();
                let ne_defined = self.dunder_result(a, "__ne__").is_some()
                    || self.dunder_result(b, "__ne__").is_some();
                if eq_defined || (op == "!=" && ne_defined) {
                    return Ty::Bool;
                }
                if !accepts_with_bases(a, b, &self.class_bases)
                    && !accepts_with_bases(b, a, &self.class_bases)
                {
                    self.error(format!("cannot compare {} with {}", a.name(), b.name()));
                }
                Ty::Bool
            }
            "<" | "<=" | ">" | ">=" => {
                // Python rich-comparison dunders (`__lt__` &c. on the
                // left class, with the reflected comparison on the
                // right class) make the comparison well-typed.
                let primary = crate::typed_hir::dunder_for_binary(op)
                    .map_or(false, |d| self.dunder_result(a, d).is_some());
                let reflected = crate::typed_hir::reflected_dunder_for_binary(op)
                    .map_or(false, |d| self.dunder_result(b, d).is_some());
                if primary || reflected {
                    return Ty::Bool;
                }
                if !matches!(
                    (a, b),
                    (Ty::Int | Ty::Float, Ty::Int | Ty::Float)
                        | (Ty::Str, Ty::Str)
                        | (Ty::Any, _)
                        | (_, Ty::Any)
                ) {
                    self.error(format!(
                        "operator '{}' is not defined for {} and {}",
                        op,
                        a.name(),
                        b.name()
                    ));
                }
                Ty::Bool
            }
            "+" if *a == Ty::Str && *b == Ty::Str => Ty::Str,
            "%" if matches!(a, Ty::Str | Ty::Unknown) => Ty::Str,
            // Dynamic left operand: numeric modulo or %-formatting is
            // decided by the runtime tag (see `swpl_any_binary` op 6);
            // the right operand may be a scalar, list, or map.
            "%" if *a == Ty::Any => Ty::Any,
            "+" | "-" | "*" | "/" | "//" | "%" | "**" => {
                // Python operator dunders on class operands
                // (`__add__` &c. on the left class, reflected
                // `__radd__` &c. on the right): the result type is
                // the dunder's return type, exactly what Typed-HIR
                // produces for the lowered call.
                if let Some(d) = crate::typed_hir::dunder_for_binary(op) {
                    if let Some(r) = self.dunder_result(a, d) {
                        return r;
                    }
                }
                if let Some(d) = crate::typed_hir::reflected_dunder_for_binary(op) {
                    if let Some(r) = self.dunder_result(b, d) {
                        return r;
                    }
                }
                if !matches!(a, Ty::Int | Ty::Float | Ty::Any | Ty::Unknown)
                    || !matches!(b, Ty::Int | Ty::Float | Ty::Any | Ty::Unknown)
                {
                    self.error(format!(
                        "operator '{}' requires numeric operands, found {} and {}",
                        op,
                        a.name(),
                        b.name()
                    ));
                }
                if op == "/" || *a == Ty::Float || *b == Ty::Float {
                    Ty::Float
                } else if *a == Ty::Any || *b == Ty::Any {
                    Ty::Any
                } else {
                    Ty::Int
                }
            }
            "|" | "&" | "^" | "<<" | ">>" => {
                self.compatible(&Ty::Int, a, "bitwise operator");
                self.compatible(&Ty::Int, b, "bitwise operator");
                Ty::Int
            }
            _ => Ty::Any,
        }
    }
}
fn returns_on_all_paths(body: &[Stmt]) -> bool {
    for stmt in body {
        match stmt {
            Stmt::Return(_) => return true,
            // A raise-only body never falls through either (Python semantics).
            Stmt::Raise(_) => return true,
            Stmt::Block(inner) if returns_on_all_paths(inner) => return true,
            Stmt::Try {
                body,
                handlers,
                else_body,
                finally_body,
                ..
            } => {
                if (!finally_body.is_empty() && returns_on_all_paths(finally_body))
                    || ((returns_on_all_paths(body)
                        || (!else_body.is_empty() && returns_on_all_paths(else_body)))
                        && handlers
                            .iter()
                            .all(|handler| returns_on_all_paths(&handler.body)))
                {
                    return true;
                }
            }
            Stmt::If {
                then_body,
                else_body,
                ..
            } if !else_body.is_empty()
                && returns_on_all_paths(then_body)
                && returns_on_all_paths(else_body) =>
            {
                return true
            }
            _ => {}
        }
    }
    false
}

pub fn validate(module: &Module) -> Result<(), Vec<Diagnostic>> {
    let mut c = Checker {
        errors: vec![],
        globals: HashMap::new(),
        functions: HashMap::new(),
        function_overloads: HashMap::new(),
        method_mins: HashMap::new(),
        variadic_functions: HashSet::new(),
        variadic_methods: HashSet::new(),
        static_methods: HashSet::new(),
        classes: HashMap::new(),
        class_bases: HashMap::new(),
        class_params: HashMap::new(),
        class_base_tys: HashMap::new(),
        current_generics: vec![],
        scopes: vec![],
        return_type: Ty::Any,
        loops: 0,
        in_function: false,
    };
    c.collect(module);
    c.check_module(module);
    if c.errors.is_empty() {
        Ok(())
    } else {
        Err(c.errors)
    }
}
