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
                        "any" => Ty::Any,
                        "None" | "none" => Ty::None,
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
                    ("Map", [k, v]) | ("map", [k, v]) => {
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
    fn accepts(&self, other: &Ty) -> bool {
        accepts_with_bases(self, other, &HashMap::new())
    }
    fn merge(&self, other: &Ty) -> Option<Ty> {
        self.merge_with_bases(other, &HashMap::new())
    }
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
fn builtin_result_ty(name: &str) -> Option<Ty> {
    let list_of = |inner: Ty| Ty::List(Box::new(inner));
    Some(match name {
        "len" | "str_find_bytes" | "file_size" | "file_open" | "file_seek" | "file_tell"
        | "os_getpid" | "sys_argc" | "time_unix_ns" | "time_monotonic_ns" | "str_to_int"
        | "ws_connect" | "ws_accept" | "ws_poll" | "ws_last_close_code" | "time_mktime"
        | "random_int_range" | "ord" | "int" | "hash" | "id" | "gc_collect" | "gc_live_objects"
        | "os_system" | "os_popen_exit" | "ffi_load_int" | "ffi_cast_int" | "os_exec_argv"
        | "os_process_wait" | "os_spawn_argv" => Ty::Int,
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
        "str_split" | "re_find_all" | "re_groups" | "re_split" | "os_listdir" => list_of(Ty::Str),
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
    /// Declared `@staticmethod` methods, keyed by (class, name). Statics have
    /// no implicit receiver, so member-call checking must NOT skip their
    /// first parameter the way it does for instance/class methods.
    static_methods: HashSet<(String, String)>,
    classes: HashMap<String, HashMap<String, Binding>>,
    class_bases: HashMap<String, String>,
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
            self.error(format!(
                "type mismatch in {}: expected {}, found {}",
                where_,
                expected.name(),
                actual.name()
            ));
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
                let mut own = HashMap::new();
                for member in &c.members {
                    match member {
                        ClassMember::Field(v) => {
                            let t = v.ty.as_ref().map(Ty::from_expr).unwrap_or(Ty::Any);
                            own.insert(
                                v.name.clone(),
                                Binding {
                                    ty: t,
                                    mutable: v.mutable,
                                },
                            );
                        }
                        ClassMember::Method(f) => {
                            let ps: Vec<Ty> = f
                                .params
                                .iter()
                                .map(|p| {
                                    p.ty.as_ref()
                                        .map(|t| Ty::from_expr_generic(t, &f.type_params))
                                        .unwrap_or(Ty::Any)
                                })
                                .collect();
                            let r = f
                                .return_type
                                .as_ref()
                                .map(|t| Ty::from_expr_generic(t, &f.type_params))
                                .unwrap_or(Ty::Any);
                            let min_args =
                                f.params.iter().take_while(|p| p.default.is_none()).count();
                            self.method_mins
                                .entry((c.name.clone(), f.name.clone()))
                                .or_insert(min_args);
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
                if let Some(TypeExpr::Named(base)) = &c.base {
                    self.class_bases.insert(c.name.clone(), base.clone());
                }
            }
        }
        // Repeatedly merge base members. At most N passes are needed for an
        // inheritance chain of N classes, regardless of source declaration order.
        for _ in 0..self.classes.len() {
            for i in &m.items {
                if let Item::Class(c) = i {
                    if let Some(TypeExpr::Named(base)) = &c.base {
                        if let Some(parent) = self.classes.get(base).cloned() {
                            let mut merged = parent;
                            if let Some(own) = self.classes.get(&c.name) {
                                for (name, binding) in own {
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
                        .map(|p| {
                            p.ty.as_ref()
                                .map(|t| Ty::from_expr_generic(t, &f.type_params))
                                .unwrap_or(Ty::Any)
                        })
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
    }
    fn check_module(&mut self, m: &Module) {
        for i in &m.items {
            match i {
                Item::Function(f) => self.check_function(f, None),
                Item::Class(c) => {
                    for x in &c.members {
                        match x {
                            ClassMember::Field(v) => {
                                if let Some(e) = &v.value {
                                    let actual = self.expr(e);
                                    let expected =
                                        v.ty.as_ref()
                                            .map(Ty::from_expr)
                                            .unwrap_or_else(|| actual.clone());
                                    self.compatible(
                                        &expected,
                                        &actual,
                                        &format!("field '{}.{}'", c.name, v.name),
                                    );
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
                && p.default.is_none();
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
    fn check_function(&mut self, f: &Function, class: Option<&str>) {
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
        self.return_type = f
            .return_type
            .as_ref()
            .map(|t| Ty::from_expr_generic(t, &f.type_params))
            .unwrap_or(Ty::Any);
        if f.is_async {
            if let Ty::Applied(n, a) = &self.return_type {
                if n == "Coroutine" && a.len() == 1 {
                    self.return_type = a[0].clone();
                }
            }
        }
        self.in_function = true;
        self.scopes.push(HashMap::new());
        for (i, p) in f.params.iter().enumerate() {
            let ty =
                p.ty.as_ref()
                    .map(|t| Ty::from_expr_generic(t, &f.type_params))
                    .unwrap_or(Ty::Any);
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
                if let Some(scope) = self.scopes.last_mut() {
                    scope.insert(
                        "super".into(),
                        Binding {
                            ty: Ty::Class(base),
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
    }
    fn stmt(&mut self, s: &Stmt) {
        match s {
            Stmt::Var(v) => {
                let actual = v
                    .value
                    .as_ref()
                    .map(|e| self.expr(e))
                    .unwrap_or(Ty::Unknown);
                let declared = v.ty.as_ref().map(Ty::from_expr).unwrap_or(actual.clone());
                if v.value.is_none() && v.ty.is_none() {
                    self.error(format!(
                        "variable '{}' requires a type or initializer",
                        v.name
                    ));
                }
                if v.value.is_some() {
                    self.compatible(&declared, &actual, &format!("variable '{}'", v.name));
                }
                self.declare(
                    &v.name,
                    Binding {
                        ty: declared,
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
                if expected != Ty::Any {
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
                    Ty::Any | Ty::Unknown => Ty::Any,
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
                    if !matches!(raised, Ty::Class(_) | Ty::Any | Ty::Unknown) {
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
                        self.declare(
                            name,
                            Binding {
                                ty: Ty::Any,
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
                } else {
                    let candidates = self.visible_names();
                    self.error_suggest(format!("unresolved name '{}'", n), n, candidates);
                    Ty::Unknown
                }
            }
            Expr::List(xs) => {
                let mut item = Ty::Unknown;
                let mut widened = false;
                for x in xs {
                    let t = self.expr(x);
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
                        self.compatible(&Ty::Int, &t, "bitwise negation");
                        Ty::Int
                    }
                    "+" | "-" => {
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
            Expr::Assign { target, op, value } => {
                let v = self.expr(value);
                match target.as_ref() {
                    Expr::Name(n) => {
                        if let Some(binding) = self.lookup(n) {
                            if !binding.mutable {
                                self.error_help(
                                    format!(
                                        "cannot assign to immutable binding '{}' (declared with let)",
                                        n
                                    ),
                                    "declare it with 'var' if it must be reassigned",
                                );
                            }
                            self.compatible(&binding.ty, &v, &format!("assignment to '{}'", n));
                            if op != "=" {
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
                            binding.ty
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
                        if let Ty::Class(c) = obj {
                            if let Some(b) = self.classes.get(&c).and_then(|m| m.get(name)).cloned()
                            {
                                if !b.mutable {
                                    self.error(format!(
                                        "cannot assign to immutable field '{}.{}'",
                                        c, name
                                    ));
                                }
                                self.compatible(&b.ty, &v, "field assignment");
                                b.ty.clone()
                            } else {
                                self.member_error(&c.clone(), name);
                                Ty::Unknown
                            }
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
                                self.compatible(&t, &v, "list item assignment");
                                *t
                            }
                            Ty::Map(k, t) => {
                                self.compatible(&k, &i, "map key assignment");
                                self.compatible(&t, &v, "map value assignment");
                                *t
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
            } => {
                let c = self.expr(callee);
                let mut arg_types: Vec<Ty> = args.iter().map(|a| self.expr(a)).collect();
                // HIR validates kwargs against parameter names/defaults; the
                // AST checker only needs the value types inferred (once).
                let kw_types: Vec<Ty> = kwargs.iter().map(|(_, v)| self.expr(v)).collect();
                arg_types.extend(kw_types);
                if let Expr::Name(n) = callee.as_ref() {
                    if n == "range" {
                        if arg_types.len() != 1 && arg_types.len() != 2 {
                            self.error(
                                "range expects a stop integer, or a start and a stop integer",
                            );
                        }
                        for (index, ty) in arg_types.iter().enumerate() {
                            self.compatible(&Ty::Int, ty, &format!("range argument {}", index + 1));
                        }
                        Ty::Range(Box::new(Ty::Int))
                    } else if let Some(cands) = self.function_overloads.get(n).cloned() {
                        if !kwargs.is_empty() {
                            // Kwarg/default filling is validated by Typed-HIR;
                            // approximate the result from the canonical overload.
                            let (params, result, _, _) = &cands[0];
                            let mut subst = HashMap::new();
                            for (p, a) in params.iter().zip(arg_types.iter()) {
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
                                    unify_generic(p, a, &mut subst, &self.class_bases)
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
                    } else if let Some(result) = builtin_result_ty(n) {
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
                                    self.compatible(p, a, &format!("argument {}", i + 1));
                                }
                                *r
                            }
                            Ty::Class(n) => Ty::Class(n),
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
                            if let Expr::Member { object, name } = callee.as_ref() {
                                let err_len = self.errors.len();
                                let obj_ty = self.expr(object);
                                self.errors.truncate(err_len);
                                if let Ty::Class(cls) = obj_ty {
                                    recv_class = Some(cls.clone());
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
                                            eff_min = Some(if method_is_static {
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
                            let skip_receiver = is_member_call
                                && !method_is_static
                                && (method_found || recv_class.is_none());
                            let params = if skip_receiver {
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
                                self.compatible(p, a, &format!("argument {}", i + 1));
                            }
                            *r
                        }
                        Ty::Class(n) => Ty::Class(n),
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
                    Ty::Any => Ty::Any,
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
    fn binary(&mut self, a: &Ty, op: &str, b: &Ty) -> Ty {
        match op {
            "and" | "or" => {
                self.compatible(&Ty::Bool, a, "logical operator");
                self.compatible(&Ty::Bool, b, "logical operator");
                Ty::Bool
            }
            "==" | "!=" => {
                if !accepts_with_bases(a, b, &self.class_bases)
                    && !accepts_with_bases(b, a, &self.class_bases)
                {
                    self.error(format!("cannot compare {} with {}", a.name(), b.name()));
                }
                Ty::Bool
            }
            "<" | "<=" | ">" | ">=" => {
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
            "%" if matches!(a, Ty::Str | Ty::Any | Ty::Unknown) => Ty::Str,
            "+" | "-" | "*" | "/" | "//" | "%" | "**" => {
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
        static_methods: HashSet::new(),
        classes: HashMap::new(),
        class_bases: HashMap::new(),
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
