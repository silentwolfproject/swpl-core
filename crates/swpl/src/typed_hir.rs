use crate::ast::*;
use std::collections::{HashMap, HashSet};

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Type {
    Int,
    Float,
    Bool,
    Str,
    /// Raw native address (`ptr`): an opaque i64 underneath, marshalled
    /// as `void*` across the FFI boundary. Values come from `ffi_*`
    /// helpers or `ptr`-returning extern calls, never from int literals
    /// (use `ffi_null()` / `ffi_cast_ptr`).
    Ptr,
    Void,
    None,
    Any,
    Var(u32),
    List(Box<Type>),
    Map(Box<Type>, Box<Type>),
    Range(Box<Type>),
    Optional(Box<Type>),
    Function(Vec<Type>, Box<Type>),
    Class(String),
    Applied(String, Vec<Type>),
}
#[derive(Clone, Debug)]
pub struct TypedModule {
    pub functions: Vec<TypedFunction>,
    pub classes: Vec<TypedClass>,
    pub globals: Vec<TypedGlobal>,
    pub diagnostics: Vec<String>,
}
#[derive(Clone, Debug)]
pub struct TypedFunction {
    pub name: String,
    pub generic_params: Vec<String>,
    pub params: Vec<(String, Type)>,
    pub result: Type,
    pub typed_body: Vec<TypedStmt>,
    /// `async fn`: `result` is the awaited type; calls produce `Coroutine<result>`.
    pub is_async: bool,
    pub is_static: bool,
    pub is_classmethod: bool,
    pub is_property: bool,
    pub is_property_setter: bool,
    pub is_abstract: bool,
    /// User decorators (built-ins already folded into flags).
    pub decorators: Vec<Decorator>,
    /// Parallel to `params`: inferred default value per parameter, if any.
    pub defaults: Vec<Option<TypedExpr>>,
    /// Parallel to `params`: raw default expressions from the AST, inferred
    /// in a later pass once signatures/globals exist.
    pub default_exprs: Vec<Option<Expr>>,
    /// Owning class when this is a static/class method lifted to a function.
    pub static_class: Option<String>,
    /// Original (pre-mangling) method name for lifted statics / overloads.
    pub original_name: Option<String>,
    /// FFI binding (`extern fn`): codegen skips the (empty) body, emits
    /// a C conversion wrapper under the `swpl_fn_<name>` symbol and
    /// links `lib`. Type spellings are preserved verbatim (`i32` vs
    /// `i64` pick different C widths at the boundary; both are SWPL
    /// `int` inside the program).
    pub ffi: Option<ExternInfo>,
}

/// C-boundary signature of an `extern fn` declaration.
#[derive(Clone, Debug, PartialEq)]
pub struct ExternInfo {
    pub lib: Option<String>,
    /// C symbol to call (the SWPL name unless `as "..."` overrode it).
    pub c_name: String,
    pub param_tys: Vec<String>,
    pub return_ty: String,
}

#[derive(Clone, Debug)]
pub struct TypedProperty {
    pub name: String,
    /// Internal method name implementing the getter (`__swpl_prop_get_<name>`).
    pub getter_name: Option<String>,
    pub getter_result: Type,
    pub setter_name: Option<String>,
    pub setter_param: Option<Type>,
}

/// Wrap a result type as `Coroutine<T>` for an async call site.
pub fn coroutine_type(inner: Type) -> Type {
    match inner {
        Type::Applied(ref n, ref a) if n == "Coroutine" && a.len() == 1 => inner,
        other => Type::Applied("Coroutine".into(), vec![other]),
    }
}

/// Unwrap `Coroutine<T>` to `T`; leave other types unchanged.
pub fn coroutine_inner(ty: &Type) -> Type {
    match ty {
        Type::Applied(n, a) if n == "Coroutine" && a.len() == 1 => a[0].clone(),
        other => other.clone(),
    }
}
#[derive(Clone, Debug)]
pub struct TypedClass {
    pub name: String,
    pub generic_params: Vec<String>,
    pub base: Option<String>,
    pub fields: Vec<TypedField>,
    pub methods: Vec<TypedFunction>,
    pub field_offsets: HashMap<String, usize>,
    pub method_slots: HashMap<String, usize>,
    pub instance_size: usize,
    pub vtable: Vec<TypedMethodSlot>,
    /// `static var` members: shared per class, stored as globals after lowering.
    pub static_fields: Vec<TypedField>,
    /// Static/class methods lifted out of the vtable (also in module functions).
    pub static_methods: Vec<TypedFunction>,
    pub properties: Vec<TypedProperty>,
    /// Abstract method names not yet overridden in this class.
    pub abstract_methods: Vec<String>,
    pub decorators: Vec<Decorator>,
}
#[derive(Clone, Debug)]
pub struct TypedMethodSlot {
    pub name: String,
    pub slot: usize,
    pub implementation_class: String,
}
#[derive(Clone, Debug)]
pub struct TypedField {
    pub name: String,
    pub ty: Type,
    pub mutable: bool,
    pub value: Option<TypedExpr>,
}
#[derive(Clone, Debug)]
pub struct TypedGlobal {
    pub name: String,
    pub ty: Type,
    pub mutable: bool,
    pub value: Option<TypedExpr>,
}

#[derive(Default, Debug)]
pub struct Unifier {
    next: u32,
    substitutions: HashMap<u32, Type>,
    /// Direct base-class edges (class name -> base class name) used for
    /// subclass-aware unification of `Class` types.
    class_bases: HashMap<String, String>,
}
impl Unifier {
    pub fn with_bases(class_bases: &HashMap<String, String>) -> Self {
        Self {
            next: 0,
            substitutions: HashMap::new(),
            class_bases: class_bases.clone(),
        }
    }
    /// True when `sub` is `sup` or a (possibly transitive) subclass of it.
    fn is_subclass(&self, sub: &str, sup: &str) -> bool {
        let mut cur = sub;
        let mut seen: HashSet<&str> = HashSet::new();
        loop {
            if cur == sup {
                return true;
            }
            if !seen.insert(cur) {
                return false;
            }
            match self.class_bases.get(cur) {
                Some(base) => cur = base.as_str(),
                None => return false,
            }
        }
    }
    /// Nearest common ancestor of two classes, or None if disjoint.
    fn common_ancestor(&self, a: &str, b: &str) -> Option<String> {
        let mut cur = a;
        let mut seen: HashSet<&str> = HashSet::new();
        loop {
            if self.is_subclass(b, cur) {
                return Some(cur.to_string());
            }
            if !seen.insert(cur) {
                return None;
            }
            cur = self.class_bases.get(cur)?.as_str();
        }
    }
    pub fn fresh(&mut self) -> Type {
        let n = self.next;
        self.next += 1;
        Type::Var(n)
    }
    pub fn resolve(&self, t: &Type) -> Type {
        match t {
            Type::Var(n) => self
                .substitutions
                .get(n)
                .map(|x| self.resolve(x))
                .unwrap_or_else(|| t.clone()),
            Type::List(x) => Type::List(Box::new(self.resolve(x))),
            Type::Map(k, v) => Type::Map(Box::new(self.resolve(k)), Box::new(self.resolve(v))),
            Type::Range(x) => Type::Range(Box::new(self.resolve(x))),
            Type::Optional(x) => Type::Optional(Box::new(self.resolve(x))),
            Type::Function(p, r) => Type::Function(
                p.iter().map(|x| self.resolve(x)).collect(),
                Box::new(self.resolve(r)),
            ),
            Type::Applied(n, a) => {
                Type::Applied(n.clone(), a.iter().map(|x| self.resolve(x)).collect())
            }
            _ => t.clone(),
        }
    }
    fn occurs(&self, n: u32, t: &Type) -> bool {
        match self.resolve(t) {
            Type::Var(m) => n == m,
            Type::List(x) | Type::Range(x) | Type::Optional(x) => self.occurs(n, &x),
            Type::Map(k, v) => self.occurs(n, &k) || self.occurs(n, &v),
            Type::Function(p, r) => p.iter().any(|x| self.occurs(n, x)) || self.occurs(n, &r),
            Type::Applied(_, a) => a.iter().any(|x| self.occurs(n, x)),
            _ => false,
        }
    }
    pub fn unify(&mut self, a: &Type, b: &Type) -> Result<Type, String> {
        let a = self.resolve(a);
        let b = self.resolve(b);
        if a == b {
            return Ok(a);
        }
        match (a, b) {
            (Type::Var(n), Type::Any) | (Type::Any, Type::Var(n)) => {
                self.substitutions.insert(n, Type::Any);
                Ok(Type::Any)
            }
            (Type::Any, t) | (t, Type::Any) => Ok(t),
            (Type::Var(n), t) | (t, Type::Var(n)) => {
                if self.occurs(n, &t) {
                    return Err("recursive generic type".into());
                }
                self.substitutions.insert(n, t.clone());
                Ok(t)
            }
            (Type::Int, Type::Float) | (Type::Float, Type::Int) => Ok(Type::Float),
            (Type::List(a), Type::List(b)) => Ok(Type::List(Box::new(self.unify(&a, &b)?))),
            (Type::Map(ak, av), Type::Map(bk, bv)) => Ok(Type::Map(
                Box::new(self.unify(&ak, &bk)?),
                Box::new(self.unify(&av, &bv)?),
            )),
            (Type::Range(a), Type::Range(b)) => Ok(Type::Range(Box::new(self.unify(&a, &b)?))),
            (Type::Optional(a), Type::Optional(b)) => {
                Ok(Type::Optional(Box::new(self.unify(&a, &b)?)))
            }
            (Type::Optional(inner), Type::None) | (Type::None, Type::Optional(inner)) => {
                Ok(Type::Optional(inner))
            }
            (Type::Class(a), Type::Class(b)) if a == b => Ok(Type::Class(a)),
            (Type::Class(a), Type::Class(b)) => {
                // Subclass-aware unification: the least upper bound of two
                // classes is their nearest common ancestor (which covers
                // both the ancestor/descendant case and sibling classes
                // meeting at a shared base, e.g. `[CountTask, SleepTask]`
                // unifying to `Task`). The semantic layer still rejects
                // the unsound reverse flow (base value into subclass slot).
                if self.is_subclass(&a, &b) {
                    Ok(Type::Class(b))
                } else if self.is_subclass(&b, &a) {
                    Ok(Type::Class(a))
                } else if let Some(common) = self.common_ancestor(&a, &b) {
                    Ok(Type::Class(common))
                } else {
                    Err(format!(
                        "cannot unify {:?} with {:?}",
                        Type::Class(a),
                        Type::Class(b)
                    ))
                }
            }
            (Type::Applied(a, aa), Type::Applied(b, bb)) if a == b && aa.len() == bb.len() => {
                let mut out = Vec::new();
                for (x, y) in aa.iter().zip(bb.iter()) {
                    out.push(self.unify(x, y)?);
                }
                Ok(Type::Applied(a, out))
            }
            (a, b) => Err(format!("cannot unify {:?} with {:?}", a, b)),
        }
    }
}
/// Direct base-class edges of every class in an AST module.
fn class_bases_from_ast(module: &Module) -> HashMap<String, String> {
    module
        .items
        .iter()
        .filter_map(|item| {
            if let Item::Class(c) = item {
                if let Some(TypeExpr::Named(base)) = &c.base {
                    return Some((c.name.clone(), base.clone()));
                }
            }
            None
        })
        .collect()
}
/// True when `name` is a builtin exception type or a user class whose
/// base chain reaches one (e.g. `class MyError(ValueError)`). Such
/// constructors accept arbitrary Python-style exception arguments
/// (`MyError("msg", extra)`) even without an explicit `__init__`.
fn is_exception_class(name: &str, bases: &HashMap<String, String>) -> bool {
    if crate::stdlib::is_exception_type(name) {
        return true;
    }
    let mut cur = bases.get(name).map(|s| s.as_str());
    let mut guard = std::collections::HashSet::new();
    while let Some(n) = cur {
        if crate::stdlib::is_exception_type(n) {
            return true;
        }
        if !guard.insert(n.to_string()) {
            return false;
        }
        cur = bases.get(n).map(|s| s.as_str());
    }
    false
}
/// Direct base-class edges of every class in a typed module.
fn class_bases_from_typed(module: &TypedModule) -> HashMap<String, String> {
    module
        .classes
        .iter()
        .filter_map(|c| c.base.as_ref().map(|b| (c.name.clone(), b.clone())))
        .collect()
}
fn lower_type(t: &TypeExpr) -> Type {
    match t {
        TypeExpr::Named(n) => match n.as_str() {
            "int" | "i32" | "i64" | "u32" | "u64" => Type::Int,
            "float" | "f64" | "f32" => Type::Float,
            "bool" => Type::Bool,
            "str" | "string" => Type::Str,
            "ptr" => Type::Ptr,
            "void" => Type::Void,
            "None" | "none" => Type::None,
            "any" => Type::Any,
            x => Type::Class(x.into()),
        },
        TypeExpr::Optional(x) => Type::Optional(Box::new(lower_type(x))),
        TypeExpr::Generic(n, a) => match (n.as_str(), a.as_slice()) {
            ("List" | "list", [x]) => Type::List(Box::new(lower_type(x))),
            ("Map" | "map", [k, v]) => Type::Map(Box::new(lower_type(k)), Box::new(lower_type(v))),
            ("Range" | "range", [x]) => Type::Range(Box::new(lower_type(x))),
            _ => Type::Applied(n.clone(), a.iter().map(lower_type).collect()),
        },
    }
}
pub fn lower(module: &Module) -> TypedModule {
    fn lower_fn(f: &Function, owner: Option<&str>) -> TypedFunction {
        let scope: HashMap<String, Type> = f
            .type_params
            .iter()
            .map(|n| (n.clone(), Type::Class(n.clone())))
            .collect();
        TypedFunction {
            name: f.name.clone(),
            generic_params: f.type_params.clone(),
            params: f
                .params
                .iter()
                .map(|p| {
                    (
                        p.name.clone(),
                        if p.name == "self" {
                            owner
                                .map(|n| Type::Class(n.to_string()))
                                .unwrap_or(Type::Any)
                        } else {
                            p.ty.as_ref()
                                .map(|t| lower_type_in_scope(t, &scope))
                                .unwrap_or(Type::Any)
                        },
                    )
                })
                .collect(),
            result: {
                let declared = f
                    .return_type
                    .as_ref()
                    .map(|t| lower_type_in_scope(t, &scope))
                    .unwrap_or(Type::Any);
                if f.is_async {
                    coroutine_inner(&declared)
                } else {
                    declared
                }
            },
            typed_body: vec![],
            is_async: f.is_async,
            is_static: f.is_static,
            is_classmethod: f.is_classmethod,
            is_property: f.is_property,
            is_property_setter: f.is_property_setter,
            is_abstract: f.is_abstract,
            decorators: f.decorators.clone(),
            defaults: f.params.iter().map(|_| None).collect(),
            default_exprs: f.params.iter().map(|p| p.default.clone()).collect(),
            static_class: if f.is_static || f.is_classmethod {
                owner.map(|n| n.to_string())
            } else {
                None
            },
            original_name: None,
            ffi: if f.is_extern {
                let spelling = |t: &Option<TypeExpr>| match t {
                    Some(TypeExpr::Named(n)) => n.clone(),
                    _ => "int".to_string(),
                };
                Some(ExternInfo {
                    lib: f.extern_lib.clone(),
                    c_name: f.extern_name.clone().unwrap_or_else(|| f.name.clone()),
                    param_tys: f.params.iter().map(|p| spelling(&p.ty)).collect(),
                    return_ty: match &f.return_type {
                        Some(TypeExpr::Named(n)) => n.clone(),
                        None => "void".to_string(),
                        _ => "int".to_string(),
                    },
                })
            } else {
                None
            },
        }
    }
    /// Normalize a method AST before `lower_fn`: property setters get an
    /// internal name, and a classmethod drops its implicit class receiver
    /// parameter (whatever it is named, as in Python). A staticmethod has
    /// no implicit receiver, so ALL of its parameters stay explicit --
    /// even one that happens to be named `self`.
    fn transform_method(f: &Function) -> Function {
        let mut f = f.clone();
        if f.is_property_setter {
            f.name = format!("__swpl_set_{}", f.name);
        }
        if f.is_classmethod && !f.params.is_empty() {
            f.params.remove(0);
        }
        f
    }
    fn static_global_name(class: &str, field: &str) -> String {
        format!("__swpl_static_{}_{}", class, field)
    }
    fn mangled_static_fn(class: &str, method: &str) -> String {
        format!("__swpl_{}_{}", class, method)
    }
    let mut out = TypedModule {
        functions: vec![],
        classes: vec![],
        globals: vec![],
        diagnostics: vec![],
    };
    let class_layout = match crate::class_model::ClassModel::build(module) {
        Ok(model) => Some(model),
        Err(errors) => {
            out.diagnostics
                .extend(errors.into_iter().map(|d| d.message));
            None
        }
    };
    let class_bases = class_bases_from_ast(module);
    for item in &module.items {
        match item {
            Item::Function(f) => {
                let mut tf = lower_fn(f, None);
                let existing = out
                    .functions
                    .iter()
                    .filter(|x| {
                        x.name == f.name || x.original_name.as_deref() == Some(f.name.as_str())
                    })
                    .count();
                if existing > 0 {
                    tf.original_name = Some(f.name.clone());
                    tf.name = format!("{}__ov{}", f.name, existing);
                }
                out.functions.push(tf);
            }
            Item::Class(c) => {
                let scope: HashMap<String, Type> = c
                    .type_params
                    .iter()
                    .map(|n| (n.clone(), Type::Class(n.clone())))
                    .collect();
                let mut fields = vec![];
                let mut methods = vec![];
                let mut static_fields = vec![];
                let mut static_methods = vec![];
                let mut properties: Vec<TypedProperty> = vec![];
                let mut abstract_methods: Vec<String> = vec![];
                let mut method_counts: HashMap<String, usize> = HashMap::new();
                for m in &c.members {
                    if let ClassMember::Method(f) = m {
                        if !f.is_property_setter {
                            *method_counts.entry(f.name.clone()).or_insert(0) += 1;
                        }
                    }
                }
                let mut seen_methods: HashMap<String, usize> = HashMap::new();
                for m in &c.members {
                    match m {
                        ClassMember::Field(v) => {
                            let ty =
                                v.ty.as_ref()
                                    .map(|t| lower_type_in_scope(t, &scope))
                                    .unwrap_or(Type::Any);
                            if v.is_static {
                                static_fields.push(TypedField {
                                    name: v.name.clone(),
                                    ty: ty.clone(),
                                    mutable: v.mutable,
                                    value: None,
                                });
                                out.globals.push(TypedGlobal {
                                    name: static_global_name(&c.name, &v.name),
                                    ty,
                                    mutable: v.mutable,
                                    value: None,
                                });
                            } else {
                                fields.push(TypedField {
                                    name: v.name.clone(),
                                    ty,
                                    mutable: v.mutable,
                                    value: None,
                                });
                            }
                        }
                        ClassMember::Method(f) => {
                            let declaring_name = f.name.clone();
                            let overload_index = if f.is_property_setter {
                                0
                            } else {
                                let e = seen_methods.entry(f.name.clone()).or_insert(0);
                                let idx = *e;
                                *e += 1;
                                idx
                            };
                            let is_extra_overload = !f.is_property_setter
                                && overload_index > 0
                                && method_counts.get(&f.name).copied().unwrap_or(0) > 1;
                            let transformed = transform_method(f);
                            let mut tf = lower_fn(&transformed, Some(&c.name));
                            if f.is_abstract && !f.is_property_setter {
                                abstract_methods.push(declaring_name.clone());
                            }
                            if f.is_property {
                                let idx = properties.iter().position(|p| p.name == declaring_name);
                                let prop = TypedProperty {
                                    name: declaring_name.clone(),
                                    getter_name: Some(declaring_name.clone()),
                                    getter_result: tf.result.clone(),
                                    setter_name: None,
                                    setter_param: None,
                                };
                                match idx {
                                    Some(i) => {
                                        properties[i].getter_name = prop.getter_name;
                                        properties[i].getter_result = prop.getter_result;
                                    }
                                    None => properties.push(prop),
                                }
                            }
                            if f.is_property_setter {
                                let value_ty = tf
                                    .params
                                    .iter()
                                    .find(|(n, _)| n != "self")
                                    .map(|(_, t)| t.clone())
                                    .unwrap_or(Type::Any);
                                let idx = properties.iter().position(|p| p.name == declaring_name);
                                let prop = TypedProperty {
                                    name: declaring_name.clone(),
                                    getter_name: None,
                                    getter_result: Type::Any,
                                    setter_name: Some(tf.name.clone()),
                                    setter_param: Some(value_ty),
                                };
                                match idx {
                                    Some(i) => {
                                        properties[i].setter_name = prop.setter_name;
                                        properties[i].setter_param = prop.setter_param;
                                    }
                                    None => properties.push(prop),
                                }
                            }
                            if f.is_static || f.is_classmethod {
                                tf.original_name = Some(declaring_name.clone());
                                tf.name = if overload_index > 0 {
                                    format!(
                                        "{}__ov{}",
                                        mangled_static_fn(&c.name, &declaring_name),
                                        overload_index
                                    )
                                } else {
                                    mangled_static_fn(&c.name, &declaring_name)
                                };
                                static_methods.push(tf.clone());
                                out.functions.push(tf);
                            } else if is_extra_overload {
                                // Non-canonical overload: lifted as a direct
                                // function; canonical stays in the vtable.
                                tf.static_class = Some(c.name.clone());
                                tf.original_name = Some(declaring_name.clone());
                                tf.name = format!(
                                    "__swpl_{}_{}__ov{}",
                                    c.name, declaring_name, overload_index
                                );
                                out.functions.push(tf);
                            } else {
                                methods.push(tf);
                            }
                        }
                    }
                }
                let layout = class_layout.as_ref().and_then(|m| m.classes.get(&c.name));
                out.classes.push(TypedClass {
                    name: c.name.clone(),
                    generic_params: c.type_params.clone(),
                    base: c.base.as_ref().and_then(|t| {
                        if let TypeExpr::Named(n) = t {
                            Some(n.clone())
                        } else {
                            None
                        }
                    }),
                    fields,
                    methods,
                    field_offsets: layout.map(|x| x.field_offsets.clone()).unwrap_or_default(),
                    method_slots: layout.map(|x| x.methods.clone()).unwrap_or_default(),
                    instance_size: layout.map(|x| x.instance_size).unwrap_or(0),
                    vtable: layout
                        .map(|x| {
                            x.vtable
                                .iter()
                                .map(|m| TypedMethodSlot {
                                    name: m.name.clone(),
                                    slot: m.slot,
                                    implementation_class: m.implementation_class.clone(),
                                })
                                .collect()
                        })
                        .unwrap_or_default(),
                    static_fields,
                    static_methods,
                    properties,
                    abstract_methods,
                    decorators: c.decorators.clone(),
                });
            }
            Item::Statement(Stmt::Var(v)) => {
                let mut env = HashMap::new();
                let mut u = Unifier::with_bases(&class_bases);
                let value = v
                    .value
                    .as_ref()
                    .and_then(|e| infer_expr(e, &mut env, &LowerCtx::default(), &mut u).ok());
                let ty =
                    v.ty.as_ref()
                        .map(lower_type)
                        .or_else(|| value.as_ref().map(|x| x.ty.clone()))
                        .unwrap_or(Type::Any);
                out.globals.push(TypedGlobal {
                    name: v.name.clone(),
                    ty,
                    mutable: v.mutable,
                    value,
                });
            }
            // Defense in depth: TypedHIR lowering must never silently drop
            // a top-level executable statement. Semantic validation rejects
            // these with a nicer diagnostic, but direct callers of `lower`
            // (the pre-link gate in main, tests, tooling) rely on this
            // diagnostic instead of producing a program that quietly
            // ignores the statement. Imports are legitimately ignored
            // here: linking has already flattened them away.
            Item::Statement(stmt) => {
                out.diagnostics.push(format!(
                    "top-level executable statements are not supported ({}); move executable code into fn main(); the entry point is a top-level fn main()",
                    crate::ast::describe_stmt(stmt)
                ));
            }
            Item::Import(_) => {}
        }
    }
    let class_fields_map: HashMap<String, HashMap<String, Type>> = class_layout
        .as_ref()
        .map(|model| {
            model
                .classes
                .iter()
                .map(|(name, info)| {
                    (
                        name.clone(),
                        info.field_types
                            .iter()
                            .map(|(field, ty)| (field.clone(), lower_type(ty)))
                            .collect(),
                    )
                })
                .collect()
        })
        .unwrap_or_default();
    let build_ctx = |out: &TypedModule| -> LowerCtx {
        let mut ctx = LowerCtx {
            class_fields: class_fields_map.clone(),
            class_bases: out
                .classes
                .iter()
                .filter_map(|c| c.base.as_ref().map(|b| (c.name.clone(), b.clone())))
                .collect(),
            ..LowerCtx::default()
        };
        for f in &out.functions {
            let key = f.original_name.clone().unwrap_or_else(|| f.name.clone());
            ctx.functions.entry(key).or_default().push(f.clone());
        }
        let class_by_name: HashMap<String, &TypedClass> =
            out.classes.iter().map(|c| (c.name.clone(), c)).collect();
        // Instance methods (with overloads) resolved through each vtable.
        for class in &out.classes {
            for slot in &class.vtable {
                let impl_class = &slot.implementation_class;
                let mut candidates: Vec<TypedFunction> = Vec::new();
                if let Some(impl_decl) = class_by_name.get(impl_class) {
                    for m in &impl_decl.methods {
                        if m.name == slot.name {
                            candidates.push(m.clone());
                        }
                    }
                }
                for f in &out.functions {
                    if f.static_class.as_deref() == Some(impl_class.as_str())
                        && f.original_name.as_deref() == Some(slot.name.as_str())
                        && !f.is_static
                        && !f.is_classmethod
                    {
                        candidates.push(f.clone());
                    }
                }
                if !candidates.is_empty() {
                    ctx.class_methods
                        .insert((class.name.clone(), slot.name.clone()), candidates);
                }
            }
        }
        // Statics + static fields: subclass wins, walk the base chain.
        for class in &out.classes {
            let mut cur: Option<&str> = Some(class.name.as_str());
            let mut guard = HashSet::new();
            while let Some(name) = cur {
                if !guard.insert(name.to_string()) {
                    break;
                }
                let Some(decl) = class_by_name.get(name) else {
                    break;
                };
                for sm in &decl.static_methods {
                    let key = (
                        class.name.clone(),
                        sm.original_name.clone().unwrap_or_else(|| sm.name.clone()),
                    );
                    let entry = ctx.class_static_methods.entry(key).or_default();
                    if !entry.iter().any(|x| x.name == sm.name) {
                        entry.push(sm.clone());
                    }
                }
                for f in &out.functions {
                    if f.static_class.as_deref() == Some(name) && (f.is_static || f.is_classmethod)
                    {
                        let orig = f.original_name.clone().unwrap_or_else(|| f.name.clone());
                        let entry = ctx
                            .class_static_methods
                            .entry((class.name.clone(), orig))
                            .or_default();
                        if !entry.iter().any(|x| x.name == f.name) {
                            entry.push(f.clone());
                        }
                    }
                }
                let statics = ctx.class_statics.entry(class.name.clone()).or_default();
                for sf in &decl.static_fields {
                    statics
                        .entry(sf.name.clone())
                        .or_insert_with(|| (name.to_string(), sf.ty.clone()));
                }
                // Properties: subclass declaration wins over inherited.
                let props = ctx.class_properties.entry(class.name.clone()).or_default();
                for p in &decl.properties {
                    props.entry(p.name.clone()).or_insert_with(|| p.clone());
                }
                cur = decl.base.as_deref();
            }
        }
        // Abstract methods resolved through inheritance.
        let mut resolved: HashMap<String, Vec<String>> = HashMap::new();
        for _ in 0..out.classes.len().max(1) {
            let mut changed = false;
            for class in &out.classes {
                let mut set: Vec<String> = Vec::new();
                if let Some(base) = &class.base {
                    if let Some(base_abs) = resolved.get(base) {
                        set.extend(base_abs.iter().cloned());
                    }
                }
                let concrete: HashSet<String> = class
                    .methods
                    .iter()
                    .filter(|m| !m.is_abstract)
                    .map(|m| m.name.clone())
                    .collect();
                set.retain(|n| !concrete.contains(n));
                for m in &class.methods {
                    if m.is_abstract && !set.contains(&m.name) {
                        set.push(m.name.clone());
                    }
                }
                if resolved.get(&class.name) != Some(&set) {
                    resolved.insert(class.name.clone(), set);
                    changed = true;
                }
            }
            if !changed {
                break;
            }
        }
        ctx.abstract_classes = resolved;
        ctx
    };
    let mut ctx: LowerCtx = build_ctx(&out);
    // Infer parameter defaults now that signatures/statics exist. Defaults
    // see globals and classes only (like Python, never sibling parameters).
    {
        let global_env: HashMap<String, Type> = out
            .globals
            .iter()
            .map(|g| (g.name.clone(), g.ty.clone()))
            .collect();
        let mut default_diags: Vec<String> = Vec::new();
        let mut infer_one = |f: &mut TypedFunction, ctx: &LowerCtx, diags: &mut Vec<String>| {
            for i in 0..f.default_exprs.len() {
                let Some(expr) = f.default_exprs[i].clone() else {
                    continue;
                };
                let mut env = global_env.clone();
                let mut u = Unifier::with_bases(&class_bases);
                match infer_expr(&expr, &mut env, ctx, &mut u) {
                    Ok(typed) => {
                        if i < f.defaults.len() {
                            f.defaults[i] = Some(resolve_expr_types(&typed, &u));
                        }
                    }
                    Err(e) => diags.push(format!("default of {}.{}: {e}", f.name, i)),
                }
            }
        };
        for f in &mut out.functions {
            infer_one(f, &ctx, &mut default_diags);
        }
        for class in &mut out.classes {
            for m in &mut class.methods {
                infer_one(m, &ctx, &mut default_diags);
            }
            for m in &mut class.static_methods {
                infer_one(m, &ctx, &mut default_diags);
            }
        }
        out.diagnostics.extend(default_diags);
    }
    ctx = build_ctx(&out);
    for class in &mut out.classes {
        if let Some(abs) = ctx.abstract_classes.get(&class.name) {
            class.abstract_methods = abs.clone();
        }
    }
    // Keep the source AST as the input to type inference. TypedFunction deliberately
    // stores only typed_body; reading `body` from it was a stale AST-era access and
    // made the dev.16 workspace fail to compile.
    // Re-infer global initializers only after the complete module signature and
    // class method tables exist. The initial declaration pass intentionally runs
    // before signatures are collected; leaving its provisional `Any` nodes in the
    // executable HIR silently erased calls, constructor result types, and generic
    // information from module-level constants.
    for item in &module.items {
        if let Item::Statement(Stmt::Var(source)) = item {
            if let Some(value) = &source.value {
                let env: HashMap<String, Type> = out
                    .globals
                    .iter()
                    .filter(|g| g.name != source.name)
                    .map(|g| (g.name.clone(), g.ty.clone()))
                    .collect();
                let mut env = env;
                let mut unifier = Unifier::with_bases(&class_bases);
                match infer_expr(value, &mut env, &ctx, &mut unifier) {
                    Ok(typed) => {
                        if let Some(index) = out.globals.iter().position(|g| g.name == source.name)
                        {
                            let declared = out.globals[index].ty.clone();
                            match unifier.unify(&declared, &typed.ty) {
                                Ok(resolved) => {
                                    out.globals[index].value =
                                        Some(resolve_expr_types(&typed, &unifier));
                                    out.globals[index].ty = unifier.resolve(&resolved);
                                }
                                Err(error) => out
                                    .diagnostics
                                    .push(format!("global {}: {error}", source.name)),
                            }
                        }
                    }
                    Err(error) => out
                        .diagnostics
                        .push(format!("global {}: {error}", source.name)),
                }
            }
        }
    }
    // Field initializers need the same complete module/class environment as
    // global initializers. The declaration pass above intentionally runs before
    // function signatures and method tables are available.
    for item in &module.items {
        let Item::Class(source_class) = item else {
            continue;
        };
        let Some(class_index) = out
            .classes
            .iter()
            .position(|class| class.name == source_class.name)
        else {
            continue;
        };
        let globals: HashMap<String, Type> = out
            .globals
            .iter()
            .map(|global| (global.name.clone(), global.ty.clone()))
            .collect();
        for source_member in &source_class.members {
            let ClassMember::Field(source_field) = source_member else {
                continue;
            };
            let Some(source_value) = &source_field.value else {
                continue;
            };
            let Some(field_index) = out.classes[class_index]
                .fields
                .iter()
                .position(|field| field.name == source_field.name)
            else {
                continue;
            };
            let mut env = globals.clone();
            let mut unifier = Unifier::with_bases(&class_bases);
            match infer_expr(source_value, &mut env, &ctx, &mut unifier) {
                Ok(typed) => {
                    let declared = out.classes[class_index].fields[field_index].ty.clone();
                    match unifier.unify(&declared, &typed.ty) {
                        Ok(resolved) => {
                            let field = &mut out.classes[class_index].fields[field_index];
                            field.value = Some(resolve_expr_types(&typed, &unifier));
                            field.ty = unifier.resolve(&resolved);
                        }
                        Err(error) => out.diagnostics.push(format!(
                            "{}.{} field initializer: {error}",
                            source_class.name, source_field.name
                        )),
                    }
                }
                Err(error) => out.diagnostics.push(format!(
                    "{}.{} field initializer: {error}",
                    source_class.name, source_field.name
                )),
            }
        }
    }
    for class in &out.classes {
        let fields = ctx.class_fields.entry(class.name.clone()).or_default();
        for field in &class.fields {
            fields.insert(field.name.clone(), field.ty.clone());
        }
    }
    // Static field initializers: infer into the mangled globals.
    for item in &module.items {
        let Item::Class(source_class) = item else {
            continue;
        };
        let globals_env: HashMap<String, Type> = out
            .globals
            .iter()
            .map(|global| (global.name.clone(), global.ty.clone()))
            .collect();
        for source_member in &source_class.members {
            let ClassMember::Field(source_field) = source_member else {
                continue;
            };
            if !source_field.is_static {
                continue;
            }
            let Some(source_value) = &source_field.value else {
                continue;
            };
            let mangled = static_global_name(&source_class.name, &source_field.name);
            let mut env = globals_env.clone();
            let mut unifier = Unifier::with_bases(&class_bases);
            match infer_expr(source_value, &mut env, &ctx, &mut unifier) {
                Ok(typed) => {
                    if let Some(gi) = out.globals.iter().position(|g| g.name == mangled) {
                        let declared = out.globals[gi].ty.clone();
                        match unifier.unify(&declared, &typed.ty) {
                            Ok(resolved) => {
                                out.globals[gi].value = Some(resolve_expr_types(&typed, &unifier));
                                out.globals[gi].ty = unifier.resolve(&resolved);
                            }
                            Err(error) => out.diagnostics.push(format!(
                                "{}.{} static initializer: {error}",
                                source_class.name, source_field.name
                            )),
                        }
                    }
                    if let Some(class) =
                        out.classes.iter_mut().find(|c| c.name == source_class.name)
                    {
                        if let Some(sf) = class
                            .static_fields
                            .iter_mut()
                            .find(|f| f.name == source_field.name)
                        {
                            sf.value = Some(resolve_expr_types(&typed, &unifier));
                        }
                    }
                }
                Err(error) => out.diagnostics.push(format!(
                    "{}.{} static initializer: {error}",
                    source_class.name, source_field.name
                )),
            }
        }
    }
    // Body inference matched by signature (params + result), not by name
    // alone, so overloads and lifted statics each receive their own body.
    fn sig_match(
        f: &TypedFunction,
        expected_params: &[(String, Type)],
        expected_result: &Type,
    ) -> bool {
        f.params == expected_params && &f.result == expected_result
    }
    for item in &module.items {
        if let Item::Function(source) = item {
            let expected = lower_fn(source, None);
            if let Some(function) = out.functions.iter_mut().find(|f| {
                f.static_class.is_none()
                    && (f.name == source.name
                        || f.original_name.as_deref() == Some(source.name.as_str()))
                    && sig_match(f, &expected.params, &expected.result)
            }) {
                let mut env: HashMap<String, Type> = out
                    .globals
                    .iter()
                    .map(|global| (global.name.clone(), global.ty.clone()))
                    .collect();
                env.extend(function.params.iter().cloned());
                let mut unifier = Unifier::with_bases(&class_bases);
                match infer_stmts(&source.body, &mut env, &ctx, &mut unifier) {
                    Ok(body) => function.typed_body = resolve_stmt_types(&body, &unifier),
                    Err(e) => out.diagnostics.push(format!("{}: {e}", function.name)),
                }
            }
        }
    }
    for item in &module.items {
        if let Item::Class(source_class) = item {
            for member in &source_class.members {
                let ClassMember::Method(source_method) = member else {
                    continue;
                };
                let transformed = transform_method(source_method);
                let expected = lower_fn(&transformed, Some(&source_class.name));
                // Env shared by whichever pool holds the implementation.
                let base_of_class = out
                    .classes
                    .iter()
                    .find(|c| c.name == source_class.name)
                    .and_then(|c| c.base.clone());
                let mut env: HashMap<String, Type> = out
                    .globals
                    .iter()
                    .map(|global| (global.name.clone(), global.ty.clone()))
                    .collect();
                env.extend(expected.params.iter().cloned());
                if !source_method.is_static {
                    if let Some(base) = &base_of_class {
                        env.insert("super".into(), Type::Class(base.clone()));
                    }
                }
                if source_method.is_classmethod {
                    env.insert("cls".into(), Type::Class(source_class.name.clone()));
                    env.insert("klass".into(), Type::Class(source_class.name.clone()));
                    if let Some(first) = source_method.params.first() {
                        env.insert(first.name.clone(), Type::Class(source_class.name.clone()));
                    }
                }
                let mut unifier = Unifier::with_bases(&class_bases);
                let inferred = infer_stmts(&source_method.body, &mut env, &ctx, &mut unifier);
                let diag_name = format!("{}.{}", source_class.name, source_method.name);
                match inferred {
                    Ok(body) => {
                        let body = resolve_stmt_types(&body, &unifier);
                        if source_method.is_static || source_method.is_classmethod {
                            if let Some(function) = out.functions.iter_mut().find(|f| {
                                f.static_class.as_deref() == Some(source_class.name.as_str())
                                    && f.original_name.as_deref()
                                        == Some(source_method.name.as_str())
                                    && sig_match(f, &expected.params, &expected.result)
                            }) {
                                function.typed_body = body.clone();
                            }
                            if let Some(class) =
                                out.classes.iter_mut().find(|c| c.name == source_class.name)
                            {
                                if let Some(sm) = class.static_methods.iter_mut().find(|f| {
                                    f.original_name.as_deref() == Some(source_method.name.as_str())
                                        && sig_match(f, &expected.params, &expected.result)
                                }) {
                                    sm.typed_body = body;
                                }
                            }
                        } else {
                            // Canonical (vtable) or lifted extra overload.
                            let mut placed = false;
                            if let Some(class) =
                                out.classes.iter_mut().find(|c| c.name == source_class.name)
                            {
                                if let Some(method) = class.methods.iter_mut().find(|m| {
                                    m.name == expected.name
                                        && sig_match(m, &expected.params, &expected.result)
                                }) {
                                    method.typed_body = body.clone();
                                    placed = true;
                                }
                            }
                            if !placed {
                                if let Some(function) = out.functions.iter_mut().find(|f| {
                                    f.static_class.as_deref() == Some(source_class.name.as_str())
                                        && f.original_name.as_deref()
                                            == Some(source_method.name.as_str())
                                        && sig_match(f, &expected.params, &expected.result)
                                }) {
                                    function.typed_body = body;
                                }
                            }
                        }
                    }
                    Err(e) => out.diagnostics.push(format!("{diag_name}: {e}")),
                }
            }
        }
    }
    out
}

/// A fully typed expression node used by both optimization and backend lowering.
#[derive(Clone, Debug)]
pub struct TypedExpr {
    pub ty: Type,
    pub kind: TypedExprKind,
}
#[derive(Clone, Debug)]
pub enum TypedExprKind {
    Literal(Literal),
    Name(String),
    List(Vec<TypedExpr>),
    Map(Vec<(TypedExpr, TypedExpr)>),
    Unary {
        op: String,
        value: Box<TypedExpr>,
    },
    Binary {
        op: String,
        left: Box<TypedExpr>,
        right: Box<TypedExpr>,
    },
    Call {
        callee: Box<TypedExpr>,
        args: Vec<TypedExpr>,
    },
    Member {
        object: Box<TypedExpr>,
        name: String,
    },
    Index {
        object: Box<TypedExpr>,
        index: Box<TypedExpr>,
    },
    Range {
        start: Box<TypedExpr>,
        end: Box<TypedExpr>,
        inclusive: bool,
    },
    Await(Box<TypedExpr>),
    Assign {
        target: Box<TypedExpr>,
        op: String,
        value: Box<TypedExpr>,
    },
    Ternary {
        then_expr: Box<TypedExpr>,
        condition: Box<TypedExpr>,
        else_expr: Box<TypedExpr>,
    },
}
#[derive(Clone, Debug)]
pub struct TypedExceptHandler {
    pub ty: Option<Type>,
    pub name: Option<String>,
    pub body: Vec<TypedStmt>,
}
#[derive(Clone, Debug)]
pub enum TypedStmt {
    Var {
        name: String,
        ty: Type,
        mutable: bool,
        value: Option<TypedExpr>,
    },
    Expr(TypedExpr),
    Return(Option<TypedExpr>),
    If {
        condition: TypedExpr,
        then_body: Vec<TypedStmt>,
        else_body: Vec<TypedStmt>,
    },
    While {
        condition: TypedExpr,
        body: Vec<TypedStmt>,
    },
    For {
        name: String,
        iterable: TypedExpr,
        body: Vec<TypedStmt>,
    },
    Block(Vec<TypedStmt>),
    Break,
    Continue,
    Try {
        body: Vec<TypedStmt>,
        handlers: Vec<TypedExceptHandler>,
        else_body: Vec<TypedStmt>,
        finally_body: Vec<TypedStmt>,
    },
    Raise(Option<TypedExpr>),
}

fn display_expr_name(e: &TypedExpr) -> String {
    match &e.kind {
        TypedExprKind::Name(n) => n.clone(),
        _ => "<object>".into(),
    }
}

fn unify_builtin_args(
    name: &str,
    args: &[TypedExpr],
    expected: &[Type],
    unifier: &mut Unifier,
) -> Result<(), String> {
    if args.len() != expected.len() {
        return Err(format!(
            "builtin '{name}' expects {} arguments, got {}",
            expected.len(),
            args.len()
        ));
    }
    for (expected, actual) in expected.iter().zip(args) {
        unifier.unify(expected, &actual.ty)?;
    }
    Ok(())
}

fn swpl_literal_int(v: i64) -> TypedExpr {
    TypedExpr {
        ty: Type::Int,
        kind: TypedExprKind::Literal(crate::ast::Literal::Int(v)),
    }
}
fn swpl_literal_bool(v: bool) -> TypedExpr {
    TypedExpr {
        ty: Type::Bool,
        kind: TypedExprKind::Literal(crate::ast::Literal::Bool(v)),
    }
}
fn swpl_literal_str(s: &str) -> TypedExpr {
    TypedExpr {
        ty: Type::Str,
        kind: TypedExprKind::Literal(crate::ast::Literal::Str(s.to_string())),
    }
}
/// Bind Python-style keyword arguments for the builtins that take them
/// (`enumerate(start=)`, `zip(strict=)`, `int(base=)`) to a canonical
/// positional form understood by both `infer_builtin_call` and codegen.
/// Returns None when the builtin does not accept keyword arguments.
fn bind_builtin_kwargs(
    name: &str,
    pos: &[TypedExpr],
    kw: &[(String, TypedExpr)],
) -> Result<Option<Vec<TypedExpr>>, String> {
    match name {
        "enumerate" => {
            if pos.len() > 2 {
                return Err("enumerate() takes at most 2 arguments".into());
            }
            if pos.is_empty() {
                return Err("enumerate() missing required argument: 'iterable'".into());
            }
            let mut start: Option<TypedExpr> = if pos.len() == 2 {
                Some(pos[1].clone())
            } else {
                None
            };
            for (kname, kval) in kw {
                if kname != "start" {
                    return Err(format!(
                        "enumerate() got an unexpected keyword argument '{kname}'"
                    ));
                }
                if start.is_some() {
                    // distinguish positional duplicate from repeated kwarg
                    if pos.len() == 2 {
                        return Err("enumerate() got multiple values for argument 'start'".into());
                    }
                    return Err("enumerate() got multiple values for argument 'start'".into());
                }
                start = Some(kval.clone());
            }
            let start = start.unwrap_or_else(|| swpl_literal_int(0));
            Ok(Some(vec![pos[0].clone(), start]))
        }
        "zip" => {
            if pos.len() > 2 {
                return Err("zip() supports at most two iterables in SWPL".into());
            }
            if pos.len() < 2 {
                return Err("zip() requires at least two iterables".into());
            }
            let mut strict: Option<TypedExpr> = None;
            for (kname, kval) in kw {
                if kname != "strict" {
                    return Err(format!(
                        "zip() got an unexpected keyword argument '{kname}'"
                    ));
                }
                if strict.is_some() {
                    return Err("zip() got multiple values for argument 'strict'".into());
                }
                strict = Some(kval.clone());
            }
            let strict = strict.unwrap_or_else(|| swpl_literal_bool(false));
            Ok(Some(vec![pos[0].clone(), pos[1].clone(), strict]))
        }
        "int" => {
            if pos.len() > 2 {
                return Err("int() takes at most 2 arguments".into());
            }
            let mut base: Option<TypedExpr> = if pos.len() == 2 {
                Some(pos[1].clone())
            } else {
                None
            };
            for (kname, kval) in kw {
                if kname != "base" {
                    return Err(format!(
                        "int() got an unexpected keyword argument '{kname}'"
                    ));
                }
                if base.is_some() {
                    return Err("int() got multiple values for argument 'base'".into());
                }
                base = Some(kval.clone());
            }
            match (pos.first(), base) {
                (None, None) => Ok(Some(vec![])),
                (None, Some(_)) => Err("int() missing required argument: 'x'".into()),
                (Some(x), None) => Ok(Some(vec![x.clone()])),
                (Some(x), Some(b)) => Ok(Some(vec![x.clone(), b])),
            }
        }
        _ => Ok(None),
    }
}

const SWPL_BIG_INDEX: i64 = i64::MAX / 4;

fn is_none_literal(e: &TypedExpr) -> bool {
    matches!(e.kind, TypedExprKind::Literal(crate::ast::Literal::None))
}

fn kw_value<'a>(kw: &'a [(String, TypedExpr)], name: &str) -> Option<&'a TypedExpr> {
    kw.iter().find(|(k, _)| k == name).map(|(_, v)| v)
}

fn check_no_unknown_kw(
    method: &str,
    kw: &[(String, TypedExpr)],
    allowed: &[&str],
) -> Result<(), String> {
    for (k, _) in kw {
        if !allowed.contains(&k.as_str()) {
            return Err(format!(
                "{method}() got an unexpected keyword argument '{k}'"
            ));
        }
    }
    Ok(())
}

/// Rewrite a Python-style method call on a `str` or `List` receiver to a
/// canonical builtin call (`str_upper`, `str_split_ws`, `list_append`, ...).
/// Returns None when `name` is not a primitive method for this receiver.
fn primitive_method_rewrite(
    name: &str,
    recv: &TypedExpr,
    recv_ty: &Type,
    pos: &[TypedExpr],
    kw: &[(String, TypedExpr)],
) -> Result<Option<(String, Vec<TypedExpr>)>, String> {
    let r = recv.clone();
    match recv_ty {
        Type::Str => {
            match name {
                "upper" | "lower" | "title" | "capitalize" | "casefold" => {
                    if !pos.is_empty() || !kw.is_empty() {
                        return Err(format!("{name}() takes no arguments"));
                    }
                    let builtin = if name == "casefold" {
                        "str_lower"
                    } else {
                        match name {
                            "upper" => "str_upper",
                            "lower" => "str_lower",
                            "title" => "str_title",
                            _ => "str_capitalize",
                        }
                    };
                    Ok(Some((builtin.to_string(), vec![r])))
                }
                "strip" | "lstrip" | "rstrip" => {
                    check_no_unknown_kw(name, kw, &["chars"])?;
                    if pos.len() > 1 {
                        return Err(format!("{name}() takes at most one argument"));
                    }
                    let chars = pos.first().or_else(|| kw_value(kw, "chars"));
                    match chars {
                        None => Ok(Some((format!("str_{name}"), vec![r]))),
                        Some(c) if is_none_literal(c) => Ok(Some((format!("str_{name}"), vec![r]))),
                        Some(c) => Ok(Some((format!("str_{name}_chars"), vec![r, c.clone()]))),
                    }
                }
                "split" | "rsplit" => {
                    check_no_unknown_kw(name, kw, &["sep", "maxsplit"])?;
                    if pos.len() > 2 {
                        return Err(format!("{name}() takes at most two arguments"));
                    }
                    let sep = if !pos.is_empty() {
                        Some(pos[0].clone())
                    } else {
                        kw_value(kw, "sep").cloned()
                    };
                    let maxsplit = if pos.len() > 1 {
                        Some(pos[1].clone())
                    } else {
                        kw_value(kw, "maxsplit").cloned()
                    };
                    let maxsplit = maxsplit.unwrap_or_else(|| swpl_literal_int(-1));
                    match sep {
                        None => Ok(Some((format!("str_{name}_ws"), vec![r, maxsplit]))),
                        Some(s) if is_none_literal(&s) => {
                            Ok(Some((format!("str_{name}_ws"), vec![r, maxsplit])))
                        }
                        Some(s) => Ok(Some((format!("str_{name}_max"), vec![r, s, maxsplit]))),
                    }
                }
                "splitlines" => {
                    check_no_unknown_kw(name, kw, &["keepends"])?;
                    if pos.len() > 1 {
                        return Err("splitlines() takes at most one argument".into());
                    }
                    let keep = pos
                        .first()
                        .or_else(|| kw_value(kw, "keepends"))
                        .cloned()
                        .unwrap_or_else(|| swpl_literal_bool(false));
                    Ok(Some(("str_splitlines".to_string(), vec![r, keep])))
                }
                "join" => {
                    if pos.len() != 1 || !kw.is_empty() {
                        return Err("join() takes exactly one argument".into());
                    }
                    Ok(Some(("str_join".to_string(), vec![r, pos[0].clone()])))
                }
                "replace" => {
                    check_no_unknown_kw(name, kw, &["old", "new", "count"])?;
                    if pos.len() > 3 {
                        return Err("replace() takes at most three arguments".into());
                    }
                    let old = pos
                        .first()
                        .or_else(|| kw_value(kw, "old"))
                        .cloned()
                        .ok_or_else(|| "replace() missing required argument: 'old'".to_string())?;
                    let new = pos
                        .get(1)
                        .or_else(|| kw_value(kw, "new"))
                        .cloned()
                        .ok_or_else(|| "replace() missing required argument: 'new'".to_string())?;
                    let count = pos.get(2).or_else(|| kw_value(kw, "count")).cloned();
                    match count {
                        Some(c) => Ok(Some((
                            "str_replace_count".to_string(),
                            vec![r, old, new, c],
                        ))),
                        None => Ok(Some(("str_replace".to_string(), vec![r, old, new]))),
                    }
                }
                "contains" => {
                    if pos.len() != 1 || !kw.is_empty() {
                        return Err("contains() takes exactly one argument".into());
                    }
                    Ok(Some(("str_contains".to_string(), vec![r, pos[0].clone()])))
                }
                "startswith" | "endswith" => {
                    if pos.len() != 1 || !kw.is_empty() {
                        return Err(format!("{name}() takes exactly one argument"));
                    }
                    // Canonical builtin names use "starts_with"/"ends_with"
                    // (see stdlib.rs / codegen runtime refs), not the Python
                    // method spelling.
                    let builtin = if name == "startswith" {
                        "str_starts_with"
                    } else {
                        "str_ends_with"
                    };
                    let arg = &pos[0];
                    if matches!(arg.ty, Type::List(_)) {
                        let mode = match &arg.ty {
                            Type::List(e) if matches!(**e, Type::Str) => 0,
                            _ => 1,
                        };
                        Ok(Some((
                            format!("{builtin}_list"),
                            vec![r, arg.clone(), swpl_literal_int(mode)],
                        )))
                    } else {
                        Ok(Some((builtin.to_string(), vec![r, arg.clone()])))
                    }
                }
                "removeprefix" | "removesuffix" => {
                    if pos.len() != 1 || !kw.is_empty() {
                        return Err(format!("{name}() takes exactly one argument"));
                    }
                    Ok(Some((format!("str_{name}"), vec![r, pos[0].clone()])))
                }
                "find" | "rfind" | "index" | "rindex" | "count" => {
                    if pos.is_empty() || pos.len() > 3 || !kw.is_empty() {
                        return Err(format!("{name}() takes one to three arguments"));
                    }
                    let start = pos.get(1).cloned().unwrap_or_else(|| swpl_literal_int(0));
                    let end = pos
                        .get(2)
                        .cloned()
                        .unwrap_or_else(|| swpl_literal_int(SWPL_BIG_INDEX));
                    let builtin = match name {
                        "find" => "str_find",
                        "rfind" => "str_rfind",
                        "index" => "str_index_of",
                        "rindex" => "str_rindex_of",
                        _ => "str_count",
                    };
                    Ok(Some((
                        builtin.to_string(),
                        vec![r, pos[0].clone(), start, end],
                    )))
                }
                "swapcase" => {
                    if !pos.is_empty() || !kw.is_empty() {
                        return Err("swapcase() takes no arguments".into());
                    }
                    Ok(Some(("str_swapcase".to_string(), vec![r])))
                }
                "center" | "ljust" | "rjust" => {
                    check_no_unknown_kw(name, kw, &["width", "fillchar"])?;
                    if pos.is_empty() || pos.len() > 2 {
                        return Err(format!("{name}() requires a width argument"));
                    }
                    let width = pos
                        .first()
                        .cloned()
                        .or_else(|| kw_value(kw, "width").cloned())
                        .ok_or_else(|| format!("{name}() missing required width"))?;
                    let fill = pos
                        .get(1)
                        .cloned()
                        .or_else(|| kw_value(kw, "fillchar").cloned())
                        .unwrap_or_else(|| swpl_literal_str(" "));
                    let mode = match name {
                        "ljust" => 0,
                        "rjust" => 1,
                        _ => 2,
                    };
                    Ok(Some((
                        "str_justify".to_string(),
                        vec![r, width, fill, swpl_literal_int(mode)],
                    )))
                }
                "zfill" => {
                    check_no_unknown_kw(name, kw, &["width"])?;
                    if pos.is_empty() || pos.len() > 1 {
                        return Err("zfill() requires a width argument".into());
                    }
                    let width = pos
                        .first()
                        .cloned()
                        .or_else(|| kw_value(kw, "width").cloned())
                        .ok_or_else(|| "zfill() missing required width".to_string())?;
                    Ok(Some((
                        "str_justify".to_string(),
                        vec![r, width, swpl_literal_str(""), swpl_literal_int(3)],
                    )))
                }
                "expandtabs" => {
                    check_no_unknown_kw(name, kw, &["tabsize"])?;
                    if pos.len() > 1 {
                        return Err("expandtabs() takes at most one argument".into());
                    }
                    let tabsize = pos
                        .first()
                        .cloned()
                        .or_else(|| kw_value(kw, "tabsize").cloned())
                        .unwrap_or_else(|| swpl_literal_int(8));
                    Ok(Some(("str_expandtabs".to_string(), vec![r, tabsize])))
                }
                "isalnum" | "isalpha" | "isascii" | "isdecimal" | "isdigit" | "isidentifier"
                | "islower" | "isnumeric" | "isprintable" | "isspace" | "istitle" | "isupper" => {
                    if !pos.is_empty() || !kw.is_empty() {
                        return Err(format!("{name}() takes no arguments"));
                    }
                    let code = match name {
                        "isalnum" => 0,
                        "isalpha" => 1,
                        "isascii" => 2,
                        "isdecimal" => 3,
                        "isdigit" => 4,
                        "isidentifier" => 5,
                        "islower" => 6,
                        "isnumeric" => 7,
                        "isprintable" => 8,
                        "isspace" => 9,
                        "istitle" => 10,
                        _ => 11,
                    };
                    Ok(Some((
                        "str_pred".to_string(),
                        vec![r, swpl_literal_int(code)],
                    )))
                }
                "partition" | "rpartition" => {
                    if pos.len() != 1 || !kw.is_empty() {
                        return Err(format!("{name}() takes exactly one argument"));
                    }
                    let reverse = if name == "rpartition" { 1 } else { 0 };
                    Ok(Some((
                        format!("str_{name}"),
                        vec![r, pos[0].clone(), swpl_literal_int(reverse)],
                    )))
                }
                "encode" => {
                    check_no_unknown_kw(name, kw, &["encoding", "errors"])?;
                    if pos.len() > 2 {
                        return Err("encode() takes at most two arguments".into());
                    }
                    let enc = pos.first().or_else(|| kw_value(kw, "encoding"));
                    if let Some(e) = enc {
                        if let TypedExprKind::Literal(crate::ast::Literal::Str(s)) = &e.kind {
                            let norm: String = s
                                .chars()
                                .filter(|c| *c != '_' && *c != '-')
                                .collect::<String>()
                                .to_lowercase();
                            if norm != "utf8" && norm != "ascii" {
                                return Err(format!(
                                    "encode() encoding '{s}' is not supported (utf-8 only)"
                                ));
                            }
                        }
                    }
                    Ok(Some(("str_to_bytes".to_string(), vec![r])))
                }
                "translate" => {
                    if pos.len() != 1 || !kw.is_empty() {
                        return Err("translate() takes exactly one argument".into());
                    }
                    // Runtime mode from the translation map's value type:
                    // 0 = int codepoints, 2 = str replacements, 3 = any
                    // (unboxed per-entry: int/str/None), 4 = bool-ish ints.
                    let mode = match &pos[0].ty {
                        Type::Map(_, v) => match **v {
                            Type::Int => 0,
                            Type::Str => 2,
                            Type::Bool => 4,
                            Type::Any | Type::Var(_) => 3,
                            Type::None => 3,
                            _ => {
                                return Err(
                                    "translate() table values must be int, str, or None".into()
                                )
                            }
                        },
                        Type::Any | Type::Var(_) => 3,
                        _ => return Err("translate() expects a mapping argument".into()),
                    };
                    Ok(Some((
                        "str_translate".to_string(),
                        vec![r, pos[0].clone(), swpl_literal_int(mode)],
                    )))
                }
                "maketrans" => {
                    if !kw.is_empty() {
                        return Err("maketrans() takes no keyword arguments".into());
                    }
                    if pos.len() == 1 && matches!(pos[0].ty, Type::Map(_, _)) {
                        let (kt, vt) = match &pos[0].ty {
                            Type::Map(k, v) => ((**k).clone(), (**v).clone()),
                            _ => (Type::Any, Type::Any),
                        };
                        if matches!(kt, Type::Str) {
                            return Err(
                                "maketrans() mapping keys must be int codepoints in SWPL (str keys are not supported)"
                                    .into(),
                            );
                        }
                        // Mode 3 unboxes `any` keys/values (int/str/None);
                        // otherwise the value mode mirrors elem_mode.
                        let mode = if matches!(kt, Type::Any | Type::Var(_))
                            || matches!(vt, Type::Any | Type::Var(_))
                        {
                            3
                        } else {
                            match vt {
                                Type::Float => 1,
                                Type::Str => 2,
                                Type::Bool => 4,
                                _ => 0,
                            }
                        };
                        return Ok(Some((
                            "str_maketrans_map".to_string(),
                            vec![pos[0].clone(), swpl_literal_int(mode)],
                        )));
                    }
                    if pos.len() < 2 || pos.len() > 3 {
                        return Err(
                            "maketrans() takes two or three string arguments, or one mapping"
                                .into(),
                        );
                    }
                    let del = pos.get(2).cloned().unwrap_or_else(|| swpl_literal_str(""));
                    Ok(Some((
                        "str_maketrans".to_string(),
                        vec![pos[0].clone(), pos[1].clone(), del],
                    )))
                }
                "format_map" => {
                    if pos.len() != 1 || !kw.is_empty() {
                        return Err("format_map() takes exactly one argument".into());
                    }
                    let value_mode = match &pos[0].ty {
                        Type::Map(k, v) => {
                            if !matches!(**k, Type::Str | Type::Any | Type::Var(_)) {
                                return Err("format_map() requires a mapping with str keys".into());
                            }
                            match **v {
                                Type::Int => 0,
                                Type::Float => 1,
                                Type::Str => 2,
                                Type::Bool => 4,
                                Type::Any | Type::Var(_) => 3,
                                Type::None => 3,
                                _ => {
                                    return Err(format!(
                                        "format_map() values of type {:?} are not supported",
                                        pos[0].ty
                                    ))
                                }
                            }
                        }
                        Type::Any | Type::Var(_) => 3,
                        _ => return Err("format_map() expects a mapping argument".into()),
                    };
                    Ok(Some((
                        "str_format_map".to_string(),
                        vec![r, pos[0].clone(), swpl_literal_int(value_mode)],
                    )))
                }
                "format" => {
                    let mut bound = vec![r];
                    bound.extend(pos.iter().cloned());
                    for (k, v) in kw {
                        bound.push(swpl_literal_str(k));
                        bound.push(v.clone());
                    }
                    bound.push(swpl_literal_int(pos.len() as i64));
                    bound.push(swpl_literal_int(kw.len() as i64));
                    Ok(Some(("__swpl_str_format__".to_string(), bound)))
                }
                _ => Ok(None),
            }
        }
        Type::List(elem) => {
            let elem = (**elem).clone();
            match name {
                "append" => {
                    if pos.len() != 1 || !kw.is_empty() {
                        return Err("append() takes exactly one argument".into());
                    }
                    Ok(Some(("list_append".to_string(), vec![r, pos[0].clone()])))
                }
                "extend" => {
                    if pos.len() != 1 || !kw.is_empty() {
                        return Err("extend() takes exactly one argument".into());
                    }
                    Ok(Some(("list_extend".to_string(), vec![r, pos[0].clone()])))
                }
                "insert" => {
                    if pos.len() != 2 || !kw.is_empty() {
                        return Err("insert() takes exactly two arguments".into());
                    }
                    Ok(Some((
                        "list_insert".to_string(),
                        vec![r, pos[0].clone(), pos[1].clone()],
                    )))
                }
                "pop" => {
                    if kw.is_empty() && pos.is_empty() {
                        Ok(Some(("list_pop".to_string(), vec![r])))
                    } else if kw.is_empty() && pos.len() == 1 {
                        Ok(Some(("list_pop_at".to_string(), vec![r, pos[0].clone()])))
                    } else {
                        Err("pop() takes at most one argument".into())
                    }
                }
                "remove" => {
                    if pos.len() != 1 || !kw.is_empty() {
                        return Err("remove() takes exactly one argument".into());
                    }
                    Ok(Some(("list_remove".to_string(), vec![r, pos[0].clone()])))
                }
                "index" => {
                    if pos.is_empty() || pos.len() > 3 || !kw.is_empty() {
                        return Err("index() takes one to three arguments".into());
                    }
                    let start = pos.get(1).cloned().unwrap_or_else(|| swpl_literal_int(0));
                    let stop = pos
                        .get(2)
                        .cloned()
                        .unwrap_or_else(|| swpl_literal_int(SWPL_BIG_INDEX));
                    Ok(Some((
                        "list_index".to_string(),
                        vec![r, pos[0].clone(), start, stop],
                    )))
                }
                "count" => {
                    if pos.len() != 1 || !kw.is_empty() {
                        return Err("count() takes exactly one argument".into());
                    }
                    Ok(Some(("list_count".to_string(), vec![r, pos[0].clone()])))
                }
                "clear" => {
                    if !pos.is_empty() || !kw.is_empty() {
                        return Err("clear() takes no arguments".into());
                    }
                    Ok(Some(("list_clear".to_string(), vec![r])))
                }
                "copy" => {
                    if !pos.is_empty() || !kw.is_empty() {
                        return Err("copy() takes no arguments".into());
                    }
                    Ok(Some(("list_copy".to_string(), vec![r])))
                }
                "sort" => {
                    check_no_unknown_kw(name, kw, &["key", "reverse"])?;
                    if !pos.is_empty() {
                        return Err("sort() takes no positional arguments".into());
                    }
                    if let Some(key) = kw_value(kw, "key") {
                        if !is_none_literal(key) {
                            return Err(
                                "sort() key= function is not supported; sort without key or sort a copy"
                                    .into(),
                            );
                        }
                    }
                    let reverse = kw_value(kw, "reverse")
                        .cloned()
                        .unwrap_or_else(|| swpl_literal_bool(false));
                    Ok(Some(("list_sort".to_string(), vec![r, reverse])))
                }
                "reverse" => {
                    if !pos.is_empty() || !kw.is_empty() {
                        return Err("reverse() takes no arguments".into());
                    }
                    Ok(Some(("list_reverse_inplace".to_string(), vec![r])))
                }
                "decode" => {
                    check_no_unknown_kw(name, kw, &["encoding", "errors"])?;
                    if pos.len() > 2 {
                        return Err("decode() takes at most two arguments".into());
                    }
                    if !matches!(elem, Type::Int | Type::Any | Type::Var(_)) {
                        return Err("decode() expects a List<int> of byte values".into());
                    }
                    let enc = pos.first().or_else(|| kw_value(kw, "encoding"));
                    if let Some(e) = enc {
                        if let TypedExprKind::Literal(crate::ast::Literal::Str(s)) = &e.kind {
                            let norm: String = s
                                .chars()
                                .filter(|c| *c != '_' && *c != '-')
                                .collect::<String>()
                                .to_lowercase();
                            if norm != "utf8" && norm != "ascii" {
                                return Err(format!(
                                    "decode() encoding '{s}' is not supported (utf-8 only)"
                                ));
                            }
                        }
                    }
                    Ok(Some(("bytes_to_str".to_string(), vec![r])))
                }
                _ => {
                    let _ = elem;
                    Ok(None)
                }
            }
        }
        Type::Map(kt, vt) => {
            let (kt, vt) = ((**kt).clone(), (**vt).clone());
            // SWPL has no None-valued dict.get default; a missing key
            // without an explicit default yields the value type's zero
            // value (empty list/map for collection values).
            let zero_value = |vt: &Type| -> TypedExpr {
                match vt {
                    Type::Float => TypedExpr {
                        ty: Type::Float,
                        kind: TypedExprKind::Literal(crate::ast::Literal::Float(0.0)),
                    },
                    Type::Bool => swpl_literal_bool(false),
                    Type::Str => swpl_literal_str(""),
                    Type::List(e) => TypedExpr {
                        ty: Type::List(e.clone()),
                        kind: TypedExprKind::List(Vec::new()),
                    },
                    Type::Map(k, v) => TypedExpr {
                        ty: Type::Map(k.clone(), v.clone()),
                        kind: TypedExprKind::Map(Vec::new()),
                    },
                    Type::None => TypedExpr {
                        ty: Type::None,
                        kind: TypedExprKind::Literal(crate::ast::Literal::None),
                    },
                    _ => swpl_literal_int(0),
                }
            };
            let elem_mode = |t: &Type| -> i64 {
                match t {
                    Type::Float => 1,
                    Type::Str => 2,
                    Type::Any | Type::Var(_) => 3,
                    Type::Bool => 4,
                    _ => 0,
                }
            };
            match name {
                "get" | "pop" | "setdefault" => {
                    check_no_unknown_kw(name, kw, &["key", "default"])?;
                    if pos.is_empty() || pos.len() > 2 {
                        return Err(format!("{name}() takes one or two arguments"));
                    }
                    let key = pos
                        .first()
                        .cloned()
                        .or_else(|| kw_value(kw, "key").cloned())
                        .ok_or_else(|| format!("{name}() missing required key"))?;
                    let default = if pos.len() > 1 {
                        pos[1].clone()
                    } else if let Some(d) = kw_value(kw, "default") {
                        d.clone()
                    } else if name == "setdefault" {
                        zero_value(&vt)
                    } else {
                        zero_value(&vt)
                    };
                    // String-keyed maps need the `_str` runtime variant
                    // (content-equality key lookup); fall back to the key
                    // argument's type for `any`-keyed receivers.
                    let str_key = matches!(kt, Type::Str) || matches!(key.ty, Type::Str);
                    let builtin = match name {
                        "get" => {
                            if str_key {
                                "map_get_or_str"
                            } else {
                                "map_get_or"
                            }
                        }
                        "pop" => {
                            if str_key {
                                "map_pop_or_str"
                            } else {
                                "map_pop_or"
                            }
                        }
                        _ => {
                            if str_key {
                                "map_setdefault_str"
                            } else {
                                "map_setdefault"
                            }
                        }
                    };
                    Ok(Some((builtin.to_string(), vec![r, key, default])))
                }
                "clear" => {
                    if !pos.is_empty() || !kw.is_empty() {
                        return Err("clear() takes no arguments".into());
                    }
                    Ok(Some(("map_clear".to_string(), vec![r])))
                }
                "copy" => {
                    if !pos.is_empty() || !kw.is_empty() {
                        return Err("copy() takes no arguments".into());
                    }
                    Ok(Some(("map_copy".to_string(), vec![r])))
                }
                "keys" => {
                    if !pos.is_empty() || !kw.is_empty() {
                        return Err("keys() takes no arguments".into());
                    }
                    Ok(Some(("map_keys".to_string(), vec![r])))
                }
                "values" => {
                    if !pos.is_empty() || !kw.is_empty() {
                        return Err("values() takes no arguments".into());
                    }
                    Ok(Some(("map_values".to_string(), vec![r])))
                }
                "items" => {
                    if !pos.is_empty() || !kw.is_empty() {
                        return Err("items() takes no arguments".into());
                    }
                    Ok(Some((
                        "map_items".to_string(),
                        vec![
                            r,
                            swpl_literal_int(elem_mode(&kt)),
                            swpl_literal_int(elem_mode(&vt)),
                        ],
                    )))
                }
                "popitem" => {
                    if !pos.is_empty() || !kw.is_empty() {
                        return Err("popitem() takes no arguments".into());
                    }
                    Ok(Some((
                        "map_popitem".to_string(),
                        vec![
                            r,
                            swpl_literal_int(elem_mode(&kt)),
                            swpl_literal_int(elem_mode(&vt)),
                        ],
                    )))
                }
                "fromkeys" => {
                    // Classmethod-style: the receiver map is ignored, like
                    // CPython's `{}.fromkeys(keys, value)`.
                    check_no_unknown_kw(name, kw, &["iterable", "value"])?;
                    if pos.is_empty() || pos.len() > 2 {
                        return Err("fromkeys() takes one or two arguments".into());
                    }
                    let keys = pos
                        .first()
                        .cloned()
                        .or_else(|| kw_value(kw, "iterable").cloned())
                        .ok_or_else(|| "fromkeys() missing required iterable".to_string())?;
                    let value = if pos.len() > 1 {
                        pos[1].clone()
                    } else if let Some(v) = kw_value(kw, "value") {
                        v.clone()
                    } else {
                        zero_value(&vt)
                    };
                    let key_mode = match &keys.ty {
                        Type::List(e) => elem_mode(e),
                        Type::Any | Type::Var(_) => 3,
                        _ => {
                            return Err(
                                "fromkeys() expects a list of keys (SWPL has no arbitrary iterables here)"
                                    .into(),
                            )
                        }
                    };
                    Ok(Some((
                        "map_fromkeys".to_string(),
                        vec![keys, value, swpl_literal_int(key_mode)],
                    )))
                }
                _ => Ok(None),
            }
        }
        _ => Ok(None),
    }
}

fn infer_builtin_call(
    name: &str,
    args: &[TypedExpr],
    unifier: &mut Unifier,
) -> Result<Option<Type>, String> {
    use Type as T;
    let str_type = || T::Str;
    let int_type = || T::Int;
    let bool_type = || T::Bool;
    let void_type = || T::Void;
    let simple = |expected: Vec<T>, result: T, unifier: &mut Unifier| {
        unify_builtin_args(name, args, &expected, unifier).map(|()| Some(result))
    };

    match name {
        "print" => Ok(Some(void_type())),
        "type_of" | "type" if args.len() == 1 => simple(vec![T::Any], str_type(), unifier),
        "type_of" | "type" => Err(format!("builtin '{name}' expects one argument")),
        "input" if args.is_empty() => Ok(Some(str_type())),
        "input" => Err("builtin 'input' expects no arguments".into()),
        "input_prompt" => simple(vec![str_type()], str_type(), unifier),
        "os_getcwd" | "sys_platform" | "sys_version" if args.is_empty() => Ok(Some(str_type())),
        "os_getcwd" | "sys_platform" | "sys_version" => {
            Err(format!("builtin '{name}' expects no arguments"))
        }
        "time_unix_s" | "time_monotonic_s" | "random_float" if args.is_empty() => {
            Ok(Some(T::Float))
        }
        "time_unix_s" | "time_monotonic_s" | "random_float" => {
            Err(format!("builtin '{name}' expects no arguments"))
        }
        "int_to_str" => simple(vec![int_type()], str_type(), unifier),
        "float_to_str" => simple(vec![T::Float], str_type(), unifier),
        "str_to_int" => simple(vec![str_type()], int_type(), unifier),
        "str_to_float" => simple(vec![str_type()], T::Float, unifier),
        "time_local_parts" | "time_gmtime_parts" => {
            simple(vec![int_type()], T::List(Box::new(int_type())), unifier)
        }
        "time_mktime" => simple(
            vec![
                int_type(),
                int_type(),
                int_type(),
                int_type(),
                int_type(),
                int_type(),
            ],
            int_type(),
            unifier,
        ),
        "os_listdir" => simple(vec![str_type()], T::List(Box::new(str_type())), unifier),
        // FFI helpers (see stdlib catalog "ffi"): opaque cells/buffers
        // for out-parameters and native handles. `addr_of` takes the
        // variable itself; codegen special-cases it to the stack slot.
        "ffi_null" => simple(vec![], T::Ptr, unifier),
        "ffi_alloc_int" => simple(vec![int_type()], T::Ptr, unifier),
        "ffi_alloc_ptr" => simple(vec![T::Ptr], T::Ptr, unifier),
        "ffi_alloc_bytes" => simple(vec![int_type()], T::Ptr, unifier),
        "ffi_load_int" => simple(vec![T::Ptr], int_type(), unifier),
        "ffi_load_ptr" => simple(vec![T::Ptr], T::Ptr, unifier),
        "ffi_store_int" => simple(vec![T::Ptr, int_type()], void_type(), unifier),
        "ffi_store_ptr" => simple(vec![T::Ptr, T::Ptr], void_type(), unifier),
        "ffi_read_cstr" => simple(vec![T::Ptr], str_type(), unifier),
        "ffi_write_cstr" => simple(vec![T::Ptr, str_type()], void_type(), unifier),
        "ffi_free" => simple(vec![T::Ptr], void_type(), unifier),
        "ffi_cast_ptr" => simple(vec![int_type()], T::Ptr, unifier),
        "ffi_cast_int" => simple(vec![T::Ptr], int_type(), unifier),
        "addr_of" => simple(vec![T::Any], T::Ptr, unifier),
        // Shell-free process execution: argv lists, never a shell string.
        "os_exec_argv" => simple(vec![T::List(Box::new(str_type()))], int_type(), unifier),
        "os_popen_argv" => simple(vec![T::List(Box::new(str_type()))], str_type(), unifier),
        "os_spawn_argv" => simple(vec![T::List(Box::new(str_type()))], int_type(), unifier),
        "os_process_read_line" => simple(vec![int_type()], str_type(), unifier),
        "os_process_write" => simple(vec![int_type(), str_type()], bool_type(), unifier),
        "os_process_wait" => simple(vec![int_type()], int_type(), unifier),
        "os_process_kill" => simple(vec![int_type()], bool_type(), unifier),
        "random_seed" => simple(vec![int_type()], void_type(), unifier),
        "random_int_range" => simple(vec![int_type(), int_type()], int_type(), unifier),
        "base64_encode" => simple(vec![T::List(Box::new(int_type()))], str_type(), unifier),
        "base64_decode" => simple(vec![str_type()], T::List(Box::new(int_type())), unifier),
        "crypto_hash" => simple(
            vec![str_type(), T::List(Box::new(int_type()))],
            T::List(Box::new(int_type())),
            unifier,
        ),
        "crypto_hmac" => simple(
            vec![
                str_type(),
                T::List(Box::new(int_type())),
                T::List(Box::new(int_type())),
            ],
            T::List(Box::new(int_type())),
            unifier,
        ),
        "crypto_random_bytes" => simple(vec![int_type()], T::List(Box::new(int_type())), unifier),
        "crypto_compare_digest" => simple(
            vec![T::List(Box::new(int_type())), T::List(Box::new(int_type()))],
            bool_type(),
            unifier,
        ),
        "fernet_generate_key" => simple(vec![], str_type(), unifier),
        "fernet_encrypt" => simple(
            vec![str_type(), T::List(Box::new(int_type()))],
            T::List(Box::new(int_type())),
            unifier,
        ),
        "fernet_encrypt_at" => simple(
            vec![
                str_type(),
                T::List(Box::new(int_type())),
                int_type(),
                T::List(Box::new(int_type())),
            ],
            T::List(Box::new(int_type())),
            unifier,
        ),
        "fernet_decrypt" => simple(
            vec![str_type(), T::List(Box::new(int_type())), int_type()],
            T::List(Box::new(int_type())),
            unifier,
        ),
        "fernet_decrypt_at" => simple(
            vec![
                str_type(),
                T::List(Box::new(int_type())),
                int_type(),
                int_type(),
            ],
            T::List(Box::new(int_type())),
            unifier,
        ),
        "math_sin" | "math_cos" | "math_tan" | "math_asin" | "math_acos" | "math_atan"
        | "math_sinh" | "math_cosh" | "math_tanh" | "math_exp" | "math_log" | "math_log10"
        | "math_log2" => simple(vec![T::Float], T::Float, unifier),
        "math_atan2" | "math_pow" => simple(vec![T::Float, T::Float], T::Float, unifier),
        "http_request_bytes_h" => simple(
            vec![
                str_type(),
                str_type(),
                T::List(Box::new(int_type())),
                int_type(),
                str_type(),
                str_type(),
            ],
            T::List(Box::new(int_type())),
            unifier,
        ),
        "http_request_bytes_hv" => simple(
            vec![
                str_type(),
                str_type(),
                T::List(Box::new(int_type())),
                int_type(),
                str_type(),
                str_type(),
                int_type(),
            ],
            T::List(Box::new(int_type())),
            unifier,
        ),
        "os_getpid" | "time_unix_ns" | "time_monotonic_ns" | "sys_argc" | "os_popen_exit"
            if args.is_empty() =>
        {
            Ok(Some(int_type()))
        }
        "os_getpid" | "time_unix_ns" | "time_monotonic_ns" | "sys_argc" | "os_popen_exit" => {
            Err(format!("builtin '{name}' expects no arguments"))
        }
        "str_contains" | "str_starts_with" | "str_ends_with" => {
            simple(vec![str_type(), str_type()], bool_type(), unifier)
        }
        "str_find_bytes" => simple(vec![str_type(), str_type()], int_type(), unifier),
        "str_split" => simple(
            vec![str_type(), str_type()],
            T::List(Box::new(str_type())),
            unifier,
        ),
        "str_join" => simple(
            vec![str_type(), T::List(Box::new(str_type()))],
            str_type(),
            unifier,
        ),
        "str_replace" => simple(
            vec![str_type(), str_type(), str_type()],
            str_type(),
            unifier,
        ),
        "str_slice" => simple(
            vec![str_type(), int_type(), int_type()],
            str_type(),
            unifier,
        ),
        "str_upper" | "str_lower" | "str_title" | "str_capitalize" | "str_strip" | "str_lstrip"
        | "str_rstrip" | "str_swapcase" => simple(vec![str_type()], str_type(), unifier),
        "str_justify" => simple(
            vec![str_type(), int_type(), str_type(), int_type()],
            str_type(),
            unifier,
        ),
        "str_expandtabs" => simple(vec![str_type(), int_type()], str_type(), unifier),
        "str_pred" => simple(vec![str_type(), int_type()], bool_type(), unifier),
        "str_partition" | "str_rpartition" => simple(
            vec![str_type(), str_type(), int_type()],
            T::List(Box::new(str_type())),
            unifier,
        ),
        "str_translate" => simple(vec![str_type(), T::Any, int_type()], str_type(), unifier),
        "str_maketrans" => simple(
            vec![str_type(), str_type(), str_type()],
            T::Map(Box::new(int_type()), Box::new(T::Any)),
            unifier,
        ),
        "str_maketrans_map" => simple(
            vec![T::Any, int_type()],
            T::Map(Box::new(int_type()), Box::new(T::Any)),
            unifier,
        ),
        "str_format_map" => simple(vec![str_type(), T::Any, int_type()], str_type(), unifier),
        "str_strip_chars" | "str_lstrip_chars" | "str_rstrip_chars" => {
            simple(vec![str_type(), str_type()], str_type(), unifier)
        }
        "str_split_ws" | "str_rsplit_ws" => simple(
            vec![str_type(), int_type()],
            T::List(Box::new(str_type())),
            unifier,
        ),
        "str_split_max" | "str_rsplit_max" => simple(
            vec![str_type(), str_type(), int_type()],
            T::List(Box::new(str_type())),
            unifier,
        ),
        "str_splitlines" => {
            // char argument (keepends) is a bool; bool unifies with int target loosely via Any
            simple(
                vec![str_type(), T::Any],
                T::List(Box::new(str_type())),
                unifier,
            )
        }
        "str_find" | "str_rfind" | "str_index_of" | "str_rindex_of" | "str_count" => simple(
            vec![str_type(), str_type(), int_type(), int_type()],
            int_type(),
            unifier,
        ),
        "str_replace_count" => simple(
            vec![str_type(), str_type(), str_type(), int_type()],
            str_type(),
            unifier,
        ),
        "str_removeprefix" | "str_removesuffix" => {
            simple(vec![str_type(), str_type()], str_type(), unifier)
        }
        "str_starts_with_list" | "str_ends_with_list" => {
            simple(vec![str_type(), T::Any, int_type()], bool_type(), unifier)
        }
        "__swpl_str_format__" => {
            if args.is_empty()
                || !matches!(unifier.resolve(&args[0].ty), T::Str | T::Any | T::Var(_))
            {
                return Err("str.format expects a string receiver".into());
            }
            Ok(Some(str_type()))
        }
        "re_search" | "re_match" | "re_fullmatch" => {
            simple(vec![str_type(), str_type()], bool_type(), unifier)
        }
        "re_find" => simple(vec![str_type(), str_type()], str_type(), unifier),
        "re_find_all" | "re_groups" | "re_split" => simple(
            vec![str_type(), str_type()],
            T::List(Box::new(str_type())),
            unifier,
        ),
        "re_sub" => simple(
            vec![str_type(), str_type(), str_type()],
            str_type(),
            unifier,
        ),
        "re_escape" => simple(vec![str_type()], str_type(), unifier),
        "json_parse" => simple(vec![str_type()], T::Any, unifier),
        "json_dump" => simple(vec![T::Any], str_type(), unifier),
        "json_dump_indent" => simple(vec![T::Any, int_type()], str_type(), unifier),
        "json_type_of" => simple(vec![T::Any], str_type(), unifier),
        "len" if args.len() == 1 => {
            let argument = unifier.resolve(&args[0].ty);
            if matches!(argument, T::Str | T::List(_) | T::Range(_) | T::Map(_, _)) {
                Ok(Some(int_type()))
            } else {
                Err(format!("builtin 'len' does not accept {argument:?}"))
            }
        }
        "len" => Err("builtin 'len' expects one argument".into()),
        "abs" if args.len() == 1 => {
            let argument = unifier.resolve(&args[0].ty);
            if matches!(argument, T::Int | T::Float) {
                Ok(Some(argument))
            } else {
                Err(format!("builtin 'abs' does not accept {argument:?}"))
            }
        }
        "abs" => Err("builtin 'abs' expects one argument".into()),
        "min" | "max" if args.len() == 2 => {
            let result = unifier.unify(&args[0].ty, &args[1].ty)?;
            if matches!(result, T::Int | T::Float) {
                Ok(Some(result))
            } else {
                Err(format!("builtin '{name}' expects numeric arguments"))
            }
        }
        "min" | "max" if args.len() == 1 => {
            let argument = unifier.resolve(&args[0].ty);
            match &argument {
                T::List(elem)
                    if matches!(
                        **elem,
                        T::Int | T::Float | T::Str | T::Bool | T::Any | T::Var(_)
                    ) =>
                {
                    Ok(Some((**elem).clone()))
                }
                T::Any => Ok(Some(T::Any)),
                _ => Err(format!(
                    "builtin '{name}' expects two numeric arguments or one list argument"
                )),
            }
        }
        "min" | "max" => Err(format!(
            "builtin '{name}' expects two arguments or one list argument"
        )),
        "chr" => simple(vec![int_type()], str_type(), unifier),
        "ord" => simple(vec![str_type()], int_type(), unifier),
        "round" if args.len() == 1 => {
            let argument = unifier.resolve(&args[0].ty);
            if matches!(argument, T::Int | T::Float) {
                Ok(Some(argument))
            } else {
                Err("builtin 'round' expects a numeric argument".into())
            }
        }
        "round" if args.len() == 2 => {
            let value = unifier.resolve(&args[0].ty);
            let ndigits = unifier.resolve(&args[1].ty);
            if !matches!(ndigits, T::Int | T::Bool | T::Any | T::Var(_)) {
                return Err("builtin 'round' ndigits must be an integer".into());
            }
            match value {
                T::Int | T::Bool => Ok(Some(int_type())),
                T::Float => Ok(Some(T::Float)),
                T::Any | T::Var(_) => Ok(Some(T::Any)),
                _ => Err("builtin 'round' expects a numeric argument".into()),
            }
        }
        "round" => Err("builtin 'round' expects one or two arguments".into()),
        // Python str(): str() == "" and str(x) accepts every object.
        "str" if args.is_empty() => Ok(Some(str_type())),
        "str" if args.len() == 1 => {
            let argument = unifier.resolve(&args[0].ty);
            if matches!(argument, T::Void) {
                Err("builtin 'str' does not accept void".into())
            } else {
                Ok(Some(str_type()))
            }
        }
        "str" => Err("builtin 'str' expects zero or one argument".into()),
        "int" if args.len() == 1 => {
            let argument = unifier.resolve(&args[0].ty);
            if matches!(
                argument,
                T::Int | T::Float | T::Bool | T::Str | T::Any | T::Var(_)
            ) {
                Ok(Some(int_type()))
            } else {
                Err(format!("builtin 'int' does not accept {argument:?}"))
            }
        }
        "int" if args.is_empty() => Ok(Some(int_type())),
        "int" if args.len() == 2 => {
            let argument = unifier.resolve(&args[0].ty);
            let base = unifier.resolve(&args[1].ty);
            if matches!(
                argument,
                T::Int | T::Float | T::Bool | T::Str | T::Any | T::Var(_)
            ) && matches!(base, T::Int | T::Bool | T::Any | T::Var(_))
            {
                Ok(Some(int_type()))
            } else {
                Err("builtin 'int' with base expects a string value and an integer base".into())
            }
        }
        "int" => Err("builtin 'int' expects one or two arguments".into()),
        "float" if args.len() == 1 => {
            let argument = unifier.resolve(&args[0].ty);
            if matches!(
                argument,
                T::Int | T::Float | T::Bool | T::Str | T::Any | T::Var(_)
            ) {
                Ok(Some(T::Float))
            } else {
                Err(format!("builtin 'float' does not accept {argument:?}"))
            }
        }
        "float" if args.is_empty() => Ok(Some(T::Float)),
        "float" => Err("builtin 'float' expects zero or one argument".into()),
        "bool" if args.len() == 1 => {
            let argument = unifier.resolve(&args[0].ty);
            if matches!(argument, T::Void) {
                Err("builtin 'bool' does not accept void".into())
            } else {
                Ok(Some(bool_type()))
            }
        }
        "bool" => Err("builtin 'bool' expects one argument".into()),
        "sorted" if args.len() == 1 => {
            let argument = unifier.resolve(&args[0].ty);
            match &argument {
                T::List(elem) => Ok(Some(T::List(elem.clone()))),
                T::Str => Ok(Some(T::List(Box::new(str_type())))),
                T::Any => Ok(Some(T::List(Box::new(T::Any)))),
                _ => Err(format!("builtin 'sorted' does not accept {argument:?}")),
            }
        }
        "sorted" => Err("builtin 'sorted' expects one argument".into()),
        "reversed" if args.len() == 1 => {
            let argument = unifier.resolve(&args[0].ty);
            match &argument {
                T::List(elem) => Ok(Some(T::List(elem.clone()))),
                T::Str => Ok(Some(str_type())),
                T::Any => Ok(Some(T::List(Box::new(T::Any)))),
                _ => Err(format!("builtin 'reversed' does not accept {argument:?}")),
            }
        }
        "reversed" => Err("builtin 'reversed' expects one argument".into()),
        "sum" if args.len() == 1 => {
            let argument = unifier.resolve(&args[0].ty);
            match &argument {
                T::List(elem) if matches!(**elem, T::Int | T::Bool) => Ok(Some(int_type())),
                T::List(elem) if matches!(**elem, T::Float) => Ok(Some(T::Float)),
                T::List(elem) if matches!(**elem, T::Any | T::Var(_)) => Ok(Some(T::Any)),
                T::Any => Ok(Some(T::Any)),
                _ => Err(format!("builtin 'sum' does not accept {argument:?}")),
            }
        }
        "sum" => Err("builtin 'sum' expects one argument".into()),
        "list" if args.len() == 1 => {
            let argument = unifier.resolve(&args[0].ty);
            match &argument {
                T::Range(_) => Ok(Some(T::List(Box::new(int_type())))),
                T::Str => Ok(Some(T::List(Box::new(str_type())))),
                T::List(elem) => Ok(Some(T::List(elem.clone()))),
                T::Any => Ok(Some(T::List(Box::new(T::Any)))),
                _ => Err(format!("builtin 'list' does not accept {argument:?}")),
            }
        }
        "list" => Err("builtin 'list' expects one argument".into()),
        "sys_exit" | "exit" | "quit" if args.is_empty() => Ok(Some(void_type())),
        "sys_exit" | "exit" | "quit" if args.len() == 1 => {
            let argument = unifier.resolve(&args[0].ty);
            if matches!(argument, T::Int | T::Bool) {
                Ok(Some(void_type()))
            } else {
                Err(format!("builtin '{name}' expects an integer exit code"))
            }
        }
        "sys_exit" | "exit" | "quit" => {
            Err(format!("builtin '{name}' expects zero or one argument"))
        }
        "sqrt" => simple(vec![T::Float], T::Float, unifier),
        "floor" | "ceil" => simple(vec![T::Float], T::Int, unifier),
        "read_text" | "env_get" | "sys_argv" | "os_popen" => {
            let expected = if name == "sys_argv" {
                int_type()
            } else {
                str_type()
            };
            let result = if name == "sys_argv" {
                str_type()
            } else {
                str_type()
            };
            simple(vec![expected], result, unifier)
        }
        "write_text" | "append_text" | "env_set" | "os_rename" | "copy_file" => {
            simple(vec![str_type(), str_type()], bool_type(), unifier)
        }
        "file_open" => simple(vec![str_type(), str_type()], int_type(), unifier),
        "file_read" => simple(vec![int_type(), int_type()], str_type(), unifier),
        "file_readline" => simple(vec![int_type()], str_type(), unifier),
        "file_write" => simple(vec![int_type(), str_type()], int_type(), unifier),
        "file_seek" => simple(
            vec![int_type(), int_type(), int_type()],
            int_type(),
            unifier,
        ),
        "file_tell" => simple(vec![int_type()], int_type(), unifier),
        "file_flush" | "file_close" => simple(vec![int_type()], bool_type(), unifier),
        "tcp_connect" | "tcp_listen" => simple(vec![str_type(), int_type()], int_type(), unifier),
        "tcp_connect_timeout" => simple(
            vec![str_type(), int_type(), int_type()],
            int_type(),
            unifier,
        ),
        "tcp_accept" | "tcp_local_port" => simple(vec![int_type()], int_type(), unifier),
        "tcp_send" => simple(vec![int_type(), str_type()], int_type(), unifier),
        "tcp_recv" => simple(vec![int_type(), int_type()], str_type(), unifier),
        "tcp_close" => simple(vec![int_type()], bool_type(), unifier),
        "tcp_send_bytes" => simple(
            vec![int_type(), T::List(Box::new(int_type()))],
            int_type(),
            unifier,
        ),
        "tcp_recv_bytes" | "udp_recv_from" => simple(
            vec![int_type(), int_type()],
            T::List(Box::new(int_type())),
            unifier,
        ),
        "tcp_set_timeout" => simple(
            vec![int_type(), int_type(), int_type()],
            bool_type(),
            unifier,
        ),
        "udp_bind" => simple(vec![str_type(), int_type()], int_type(), unifier),
        "udp_send_to" => simple(
            vec![
                int_type(),
                str_type(),
                int_type(),
                T::List(Box::new(int_type())),
            ],
            int_type(),
            unifier,
        ),
        "udp_peer_host" => simple(vec![int_type()], str_type(), unifier),
        "udp_peer_port" => simple(vec![int_type()], int_type(), unifier),
        "tls_connect" => simple(
            vec![str_type(), int_type(), str_type(), int_type()],
            int_type(),
            unifier,
        ),
        "ws_connect" => simple(
            vec![str_type(), str_type(), int_type(), str_type()],
            int_type(),
            unifier,
        ),
        "ws_accept" | "ws_poll" => simple(vec![int_type(), int_type()], int_type(), unifier),
        "ws_last_close_code" => simple(vec![int_type()], int_type(), unifier),
        "ws_send_text" => simple(vec![int_type(), str_type()], bool_type(), unifier),
        "ws_send_bytes" | "ws_send_ping" | "ws_send_pong" => simple(
            vec![int_type(), T::List(Box::new(int_type()))],
            bool_type(),
            unifier,
        ),
        "ws_recv_text" => simple(vec![int_type()], str_type(), unifier),
        "ws_accept_key" => simple(vec![str_type()], str_type(), unifier),
        "ws_recv_bytes" => simple(vec![int_type()], T::List(Box::new(int_type())), unifier),
        "ws_close" => simple(
            vec![int_type(), int_type(), str_type()],
            bool_type(),
            unifier,
        ),
        "ws_is_closed" => simple(vec![int_type()], bool_type(), unifier),
        "tk_quote" => simple(vec![str_type()], str_type(), unifier),
        "tk_available" | "tk_init" => simple(vec![], bool_type(), unifier),
        "tk_eval" => simple(vec![str_type()], str_type(), unifier),
        "tk_mainloop" | "tk_update" => simple(vec![], void_type(), unifier),
        "tk_register_widget" => simple(vec![str_type(), int_type()], bool_type(), unifier),
        "tk_unregister_widget" => simple(vec![str_type()], bool_type(), unifier),
        "tk_register_callback" => simple(
            vec![int_type(), str_type(), int_type()],
            str_type(),
            unifier,
        ),
        "http_request_bytes" => simple(
            vec![
                str_type(),
                str_type(),
                T::List(Box::new(int_type())),
                int_type(),
                str_type(),
            ],
            T::List(Box::new(int_type())),
            unifier,
        ),
        "bytes_to_str" => simple(vec![T::List(Box::new(int_type()))], str_type(), unifier),
        "bytes_to_str_lossy" => simple(vec![T::List(Box::new(int_type()))], str_type(), unifier),
        "file_read_bytes" => simple(vec![str_type()], T::List(Box::new(int_type())), unifier),
        "file_write_bytes" => simple(
            vec![str_type(), T::List(Box::new(int_type()))],
            bool_type(),
            unifier,
        ),
        "str_to_bytes" => simple(vec![str_type()], T::List(Box::new(int_type())), unifier),
        "file_exists" | "remove_file" | "is_dir" | "os_chdir" | "os_rmdir" | "env_present"
        | "env_unset" => simple(vec![str_type()], bool_type(), unifier),
        "file_size" | "os_system" => simple(vec![str_type()], int_type(), unifier),
        "os_mkdir" => simple(vec![str_type()], bool_type(), unifier),
        "time_sleep_ms" => simple(vec![int_type()], bool_type(), unifier),
        "assert" => simple(vec![bool_type()], void_type(), unifier),
        "list_append" if args.len() == 2 => {
            let item = unifier.fresh();
            simple(
                vec![T::List(Box::new(item.clone())), item],
                void_type(),
                unifier,
            )
        }
        "list_append" => Err("builtin 'list_append' expects two arguments".into()),
        "list_pop" if args.len() == 1 => {
            let item = unifier.fresh();
            simple(vec![T::List(Box::new(item.clone()))], item, unifier)
        }
        "list_pop" => Err("builtin 'list_pop' expects one argument".into()),
        "list_pop_at" if args.len() == 2 => {
            let item = unifier.fresh();
            simple(
                vec![T::List(Box::new(item.clone())), int_type()],
                item,
                unifier,
            )
        }
        "list_pop_at" => Err("builtin 'list_pop_at' expects two arguments".into()),
        "list_extend" if args.len() == 2 => {
            let item = unifier.fresh();
            simple(
                vec![T::List(Box::new(item.clone())), T::List(Box::new(item))],
                void_type(),
                unifier,
            )
        }
        "list_extend" => Err("builtin 'list_extend' expects two arguments".into()),
        "list_insert" if args.len() == 3 => {
            let item = unifier.fresh();
            simple(
                vec![T::List(Box::new(item.clone())), int_type(), item],
                void_type(),
                unifier,
            )
        }
        "list_insert" => Err("builtin 'list_insert' expects three arguments".into()),
        "list_remove" if args.len() == 2 => {
            let item = unifier.fresh();
            simple(
                vec![T::List(Box::new(item.clone())), item],
                void_type(),
                unifier,
            )
        }
        "list_remove" => Err("builtin 'list_remove' expects two arguments".into()),
        "list_index" if args.len() == 4 => {
            let item = unifier.fresh();
            simple(
                vec![
                    T::List(Box::new(item.clone())),
                    item,
                    int_type(),
                    int_type(),
                ],
                int_type(),
                unifier,
            )
        }
        "list_index" => Err("builtin 'list_index' expects four arguments".into()),
        "list_count" if args.len() == 2 => {
            let item = unifier.fresh();
            simple(
                vec![T::List(Box::new(item.clone())), item],
                int_type(),
                unifier,
            )
        }
        "list_count" => Err("builtin 'list_count' expects two arguments".into()),
        "list_clear" if args.len() == 1 => {
            let item = unifier.fresh();
            simple(vec![T::List(Box::new(item))], void_type(), unifier)
        }
        "list_clear" => Err("builtin 'list_clear' expects one argument".into()),
        "list_copy" if args.len() == 1 => {
            let arg = unifier.resolve(&args[0].ty);
            match &arg {
                T::List(_) => Ok(Some(arg.clone())),
                T::Any | T::Var(_) => Ok(Some(T::Any)),
                _ => Err("builtin 'list_copy' expects a list".into()),
            }
        }
        "list_copy" => Err("builtin 'list_copy' expects one argument".into()),
        "list_sort" if args.len() == 2 => {
            let item = unifier.fresh();
            simple(vec![T::List(Box::new(item)), T::Any], void_type(), unifier)
        }
        "list_sort" => Err("builtin 'list_sort' expects two arguments".into()),
        "list_reverse_inplace" if args.len() == 1 => {
            let item = unifier.fresh();
            simple(vec![T::List(Box::new(item))], void_type(), unifier)
        }
        "list_reverse_inplace" => Err("builtin 'list_reverse_inplace' expects one argument".into()),
        "map_update" if args.len() == 2 => {
            let key_type = unifier.fresh();
            let value_type = unifier.fresh();
            simple(
                vec![
                    T::Map(Box::new(key_type.clone()), Box::new(value_type.clone())),
                    T::Map(Box::new(key_type), Box::new(value_type)),
                ],
                void_type(),
                unifier,
            )
        }
        "map_update" => Err("builtin 'map_update' expects two arguments".into()),
        "map_get_or" | "map_get_or_str" | "map_pop_or" | "map_pop_or_str" | "map_setdefault"
        | "map_setdefault_str"
            if args.len() == 3 =>
        {
            let resolved = unifier.resolve(&args[0].ty);
            match &resolved {
                T::Map(key_type, value_type) => {
                    unifier.unify(key_type, &args[1].ty)?;
                    Ok(Some((**value_type).clone()))
                }
                T::Any | T::Var(_) => Ok(Some(T::Any)),
                _ => Err(format!("builtin '{name}' expects a map")),
            }
        }
        "map_get_or" | "map_get_or_str" | "map_pop_or" | "map_pop_or_str" | "map_setdefault"
        | "map_setdefault_str" => Err(format!("builtin '{name}' expects three arguments")),
        "map_clear" if args.len() == 1 => {
            let item = unifier.fresh();
            let item2 = unifier.fresh();
            simple(
                vec![T::Map(Box::new(item), Box::new(item2))],
                void_type(),
                unifier,
            )
        }
        "map_clear" => Err("builtin 'map_clear' expects one argument".into()),
        "map_copy" if args.len() == 1 => {
            let arg = unifier.resolve(&args[0].ty);
            match &arg {
                T::Map(_, _) => Ok(Some(arg.clone())),
                T::Any | T::Var(_) => Ok(Some(T::Any)),
                _ => Err("builtin 'map_copy' expects a map".into()),
            }
        }
        "map_copy" => Err("builtin 'map_copy' expects one argument".into()),
        "map_keys" if args.len() == 1 => {
            let arg = unifier.resolve(&args[0].ty);
            match &arg {
                T::Map(k, _) => Ok(Some(T::List(k.clone()))),
                T::Any | T::Var(_) => Ok(Some(T::List(Box::new(T::Any)))),
                _ => Err("builtin 'map_keys' expects a map".into()),
            }
        }
        "map_keys" => Err("builtin 'map_keys' expects one argument".into()),
        "map_values" if args.len() == 1 => {
            let arg = unifier.resolve(&args[0].ty);
            match &arg {
                T::Map(_, v) => Ok(Some(T::List(v.clone()))),
                T::Any | T::Var(_) => Ok(Some(T::List(Box::new(T::Any)))),
                _ => Err("builtin 'map_values' expects a map".into()),
            }
        }
        "map_values" => Err("builtin 'map_values' expects one argument".into()),
        "map_items" | "map_popitem" if args.len() == 3 => {
            let arg = unifier.resolve(&args[0].ty);
            // items() is a list of [key, value] pair lists (SWPL has no
            // tuples); popitem() is a single pair list.
            let result = if name == "map_items" {
                T::List(Box::new(T::List(Box::new(T::Any))))
            } else {
                T::List(Box::new(T::Any))
            };
            match &arg {
                T::Map(_, _) => Ok(Some(result)),
                T::Any | T::Var(_) => Ok(Some(result)),
                _ => Err(format!("builtin '{name}' expects a map")),
            }
        }
        "map_items" | "map_popitem" => Err(format!("builtin '{name}' expects three arguments")),
        "map_fromkeys" if args.len() == 3 => {
            let arg = unifier.resolve(&args[0].ty);
            let value_ty = unifier.resolve(&args[1].ty);
            match &arg {
                T::List(e) => Ok(Some(T::Map(e.clone(), Box::new(value_ty)))),
                T::Any | T::Var(_) => Ok(Some(T::Map(Box::new(T::Any), Box::new(value_ty)))),
                _ => Err("builtin 'map_fromkeys' expects a list of keys".into()),
            }
        }
        "map_fromkeys" => Err("builtin 'map_fromkeys' expects three arguments".into()),
        "map_set" | "map_set_str" if args.len() == 3 => {
            let key_type = if name == "map_set" {
                int_type()
            } else {
                str_type()
            };
            simple(
                vec![
                    T::Map(Box::new(key_type), Box::new(T::Any)),
                    if name == "map_set" {
                        int_type()
                    } else {
                        str_type()
                    },
                    T::Any,
                ],
                void_type(),
                unifier,
            )
        }
        "map_set" | "map_set_str" => Err(format!("builtin '{name}' expects three arguments")),
        "map_contains" | "map_remove" if args.len() == 2 => {
            let T::Map(key_type, _) = unifier.resolve(&args[0].ty) else {
                return Err(format!("builtin '{name}' expects a map"));
            };
            unifier.unify(&key_type, &args[1].ty)?;
            Ok(Some(bool_type()))
        }
        "map_contains_str" | "map_remove_str" if args.len() == 2 => simple(
            vec![T::Map(Box::new(str_type()), Box::new(T::Any)), str_type()],
            bool_type(),
            unifier,
        ),
        "map_contains" | "map_contains_str" | "map_remove" | "map_remove_str" => {
            Err(format!("builtin '{name}' expects two arguments"))
        }
        "hex" | "oct" | "bin" => simple(vec![int_type()], str_type(), unifier),
        "hash" if args.len() == 1 => Ok(Some(int_type())),
        "hash" => Err("builtin 'hash' expects one argument".into()),
        "repr" | "ascii" => simple(vec![T::Any], str_type(), unifier),
        "pow" if args.len() == 2 => {
            let base = unifier.resolve(&args[0].ty);
            let exponent = unifier.resolve(&args[1].ty);
            let is_numeric = |ty: &T| matches!(ty, T::Int | T::Float | T::Bool);
            if is_numeric(&base) && is_numeric(&exponent) {
                Ok(Some(
                    if matches!(base, T::Float) || matches!(exponent, T::Float) {
                        T::Float
                    } else {
                        int_type()
                    },
                ))
            } else if matches!(base, T::Any | T::Var(_)) || matches!(exponent, T::Any | T::Var(_)) {
                Ok(Some(T::Any))
            } else {
                Err("builtin 'pow' expects numeric arguments".into())
            }
        }
        "pow" if args.len() == 3 => {
            let tys: Vec<T> = args.iter().map(|a| unifier.resolve(&a.ty)).collect();
            if tys.iter().all(|t| matches!(t, T::Int | T::Bool)) {
                Ok(Some(int_type()))
            } else if tys
                .iter()
                .all(|t| matches!(t, T::Int | T::Bool | T::Any | T::Var(_)))
            {
                Ok(Some(T::Any))
            } else {
                Err("builtin 'pow' three-argument form requires integers".into())
            }
        }
        "pow" => Err("builtin 'pow' expects two or three arguments".into()),
        "divmod" if args.len() == 2 => {
            let tys: Vec<T> = args.iter().map(|a| unifier.resolve(&a.ty)).collect();
            if tys
                .iter()
                .all(|t| matches!(t, T::Int | T::Float | T::Bool | T::Any | T::Var(_)))
            {
                Ok(Some(T::List(Box::new(T::Any))))
            } else {
                Err("builtin 'divmod' expects numeric arguments".into())
            }
        }
        "divmod" => Err("builtin 'divmod' expects two arguments".into()),
        "all" | "any" if args.len() == 1 => {
            let argument = unifier.resolve(&args[0].ty);
            if matches!(argument, T::List(_) | T::Str | T::Any | T::Var(_)) {
                Ok(Some(bool_type()))
            } else {
                Err(format!("builtin '{name}' expects a list argument"))
            }
        }
        "all" | "any" => Err(format!("builtin '{name}' expects one argument")),
        "bytes" | "bytearray" if args.len() == 1 => {
            let argument = unifier.resolve(&args[0].ty);
            if matches!(
                argument,
                T::Int | T::Bool | T::Str | T::List(_) | T::Any | T::Var(_)
            ) {
                Ok(Some(T::List(Box::new(int_type()))))
            } else {
                Err(format!("builtin '{name}' does not accept {argument:?}"))
            }
        }
        "bytes" | "bytearray" => Err(format!("builtin '{name}' expects one argument")),
        "callable" if args.len() == 1 => Ok(Some(bool_type())),
        "callable" => Err("builtin 'callable' expects one argument".into()),
        "id" if args.len() == 1 => Ok(Some(int_type())),
        "id" => Err("builtin 'id' expects one argument".into()),
        "isinstance" if args.len() == 2 => {
            let argument = unifier.resolve(&args[1].ty);
            if matches!(argument, T::Str | T::Any | T::Var(_)) {
                Ok(Some(bool_type()))
            } else {
                Err("builtin 'isinstance' expects a type name string".into())
            }
        }
        "isinstance" => Err("builtin 'isinstance' expects two arguments".into()),
        "format" if args.len() == 2 => {
            let argument = unifier.resolve(&args[1].ty);
            if matches!(argument, T::Str | T::Any | T::Var(_)) {
                Ok(Some(str_type()))
            } else {
                Err("builtin 'format' expects a format spec string".into())
            }
        }
        "format" => Err("builtin 'format' expects two arguments".into()),
        "dict" if args.is_empty() => Ok(Some(T::Map(Box::new(str_type()), Box::new(T::Any)))),
        "dict" if args.len() == 1 => {
            let argument = unifier.resolve(&args[0].ty);
            match &argument {
                T::Map(key, _) => Ok(Some(T::Map(key.clone(), Box::new(T::Any)))),
                T::Any | T::Var(_) => Ok(Some(T::Map(Box::new(str_type()), Box::new(T::Any)))),
                _ => Err(format!("builtin 'dict' does not accept {argument:?}")),
            }
        }
        "dict" => Err("builtin 'dict' expects zero or one arguments".into()),
        "set" | "frozenset" if args.len() == 1 => {
            let argument = unifier.resolve(&args[0].ty);
            if matches!(argument, T::List(_) | T::Str | T::Any | T::Var(_)) {
                Ok(Some(T::List(Box::new(T::Any))))
            } else {
                Err(format!("builtin '{name}' expects a list argument"))
            }
        }
        "set" | "frozenset" => Err(format!("builtin '{name}' expects one argument")),
        "enumerate" if args.len() == 1 || args.len() == 2 => {
            let argument = unifier.resolve(&args[0].ty);
            let start_ok = args.len() == 1 || {
                let start = unifier.resolve(&args[1].ty);
                matches!(start, T::Int | T::Bool | T::Any | T::Var(_))
            };
            if matches!(
                argument,
                T::List(_) | T::Str | T::Range(_) | T::Any | T::Var(_)
            ) && start_ok
            {
                Ok(Some(T::List(Box::new(T::List(Box::new(T::Any))))))
            } else if !start_ok {
                Err("builtin 'enumerate' start must be an integer".into())
            } else {
                Err("builtin 'enumerate' expects a list argument".into())
            }
        }
        "enumerate" => Err("builtin 'enumerate' expects one or two arguments".into()),
        "zip" if args.len() == 2 || args.len() == 3 => {
            let ok = args[..2].iter().all(|a| {
                matches!(
                    unifier.resolve(&a.ty),
                    T::List(_) | T::Str | T::Range(_) | T::Any | T::Var(_)
                )
            });
            let strict_ok = args.len() == 2 || {
                let strict = unifier.resolve(&args[2].ty);
                matches!(strict, T::Bool | T::Int | T::Any | T::Var(_))
            };
            if ok && strict_ok {
                Ok(Some(T::List(Box::new(T::List(Box::new(T::Any))))))
            } else if !strict_ok {
                Err("builtin 'zip' strict must be a boolean".into())
            } else {
                Err("builtin 'zip' expects two list arguments".into())
            }
        }
        "zip" => Err("builtin 'zip' expects two arguments plus optional strict".into()),
        "iter" if args.len() == 1 => Ok(Some(args[0].ty.clone())),
        "iter" => Err("builtin 'iter' expects one argument".into()),
        "gc_collect" | "gc_live_objects" if args.is_empty() => Ok(Some(int_type())),
        "gc_collect" | "gc_live_objects" => Err(format!("builtin '{name}' expects no arguments")),
        "breakpoint" if args.is_empty() => Ok(Some(void_type())),
        "breakpoint" => Err("builtin 'breakpoint' expects no arguments".into()),
        _ => Ok(None),
    }
}

/// Signature tables shared by type inference. Function/method tables are
/// multimaps keyed by source name so overloads can coexist; the canonical
/// overload keeps the source name, extras carry mangled names.
#[derive(Clone, Default)]
pub struct LowerCtx {
    pub functions: HashMap<String, Vec<TypedFunction>>,
    pub class_fields: HashMap<String, HashMap<String, Type>>,
    pub class_methods: HashMap<(String, String), Vec<TypedFunction>>,
    /// class -> field -> (declaring class, type)
    pub class_statics: HashMap<String, HashMap<String, (String, Type)>>,
    pub class_static_methods: HashMap<(String, String), Vec<TypedFunction>>,
    pub abstract_classes: HashMap<String, Vec<String>>,
    pub class_properties: HashMap<String, HashMap<String, TypedProperty>>,
    pub class_bases: HashMap<String, String>,
}

/// Loose compatibility score for overload resolution: 3 exact, 1 widening /
/// subclass / optional-compatible, 0 Any/Var against anything, -1 incompatible.
fn loose_score(expected: &Type, actual: &Type, bases: &HashMap<String, String>) -> i32 {
    if expected == actual {
        return 3;
    }
    match (expected, actual) {
        (Type::Any, _) | (_, Type::Any) => 0,
        (Type::Var(_), _) | (_, Type::Var(_)) => 0,
        (Type::Int, Type::Float) | (Type::Float, Type::Int) => 1,
        (Type::List(e), Type::List(a)) => {
            let s = loose_score(e, a, bases);
            if s < 0 {
                -1
            } else {
                1 + s
            }
        }
        (Type::Map(ek, ev), Type::Map(ak, av)) => {
            let a = loose_score(ek, ak, bases);
            let b = loose_score(ev, av, bases);
            if a < 0 || b < 0 {
                -1
            } else {
                1 + a + b
            }
        }
        (Type::Range(_), Type::Range(_)) => 2,
        (Type::Optional(e), Type::None) => 1,
        (Type::Optional(e), t) => loose_score(e, t, bases),
        (t, Type::Optional(a)) => loose_score(t, a, bases),
        (Type::Class(e), Type::Class(a)) => {
            // subclass of expected is acceptable
            let mut cur: Option<&str> = Some(a.as_str());
            let mut seen = HashSet::new();
            while let Some(n) = cur {
                if n == e.as_str() {
                    return 1;
                }
                if !seen.insert(n.to_string()) {
                    break;
                }
                cur = bases.get(n).map(|s| s.as_str());
            }
            -1
        }
        (Type::Class(_), Type::Any) => 0,
        _ => -1,
    }
}

fn is_unpack_marker(e: &TypedExpr) -> bool {
    matches!(&e.kind, TypedExprKind::Call{callee, ..} if matches!(&callee.kind, TypedExprKind::Name(n) if n=="__swpl_unpack__"))
}
fn unpack_inner(e: &TypedExpr) -> Option<TypedExpr> {
    if let TypedExprKind::Call { args, .. } = &e.kind {
        return args.first().cloned();
    }
    None
}

/// Expand positional+kwarg (typed) arguments against `f.params[skip..]`,
/// filling omitted trailing/missing params from `f.defaults`.
/// Returns expanded args in effective-param order and a type score, or None
/// when the call cannot match this candidate (arity, unknown/duplicate kwarg,
/// missing required param, or `*list` unpack that cannot fit).
fn expand_call_args(
    f: &TypedFunction,
    skip: usize,
    pos: &[TypedExpr],
    kwargs: &[(String, TypedExpr)],
    bases: &HashMap<String, String>,
) -> Option<(Vec<TypedExpr>, i32)> {
    let eff_params: Vec<&(String, Type)> = f.params.iter().skip(skip).collect();
    let eff_n = eff_params.len();
    let has_unpack = pos.iter().any(is_unpack_marker);
    // Materialize the effective positional list for this candidate.
    let mut eff_pos: Vec<TypedExpr> = Vec::new();
    if has_unpack {
        let fixed = pos.iter().filter(|x| !is_unpack_marker(x)).count()
            + pos
                .iter()
                .filter(|x| is_unpack_marker(x))
                .map(|x| {
                    // each unpack supplies the remainder up to eff_n minus fixed/kwargs;
                    // compute count below after kwargs known names
                    0usize
                })
                .sum::<usize>();
        let _ = fixed;
        for a in pos {
            if is_unpack_marker(a) {
                let inner = unpack_inner(a)?;
                let elem_ty = match &inner.ty {
                    Type::List(x) => *x.clone(),
                    Type::Any => Type::Any,
                    _ => Type::Any,
                };
                let remaining = eff_n
                    .checked_sub(
                        eff_pos.len() + (pos.iter().filter(|x| !is_unpack_marker(x)).count()),
                    )
                    .unwrap_or(0);
                // If inner is a literal list, use its actual elements.
                if let TypedExprKind::List(elems) = &inner.kind {
                    for el in elems {
                        eff_pos.push(el.clone());
                    }
                } else {
                    for i in 0..remaining {
                        eff_pos.push(TypedExpr {
                            ty: elem_ty.clone(),
                            kind: TypedExprKind::Index {
                                object: Box::new(inner.clone()),
                                index: Box::new(TypedExpr {
                                    ty: Type::Int,
                                    kind: TypedExprKind::Literal(crate::ast::Literal::Int(
                                        i as i64,
                                    )),
                                }),
                            },
                        });
                    }
                }
            } else {
                eff_pos.push(a.clone());
            }
        }
    } else {
        eff_pos = pos.to_vec();
    }
    if eff_pos.len() > eff_n {
        return None;
    }
    let mut slots: Vec<Option<TypedExpr>> = vec![None; eff_n];
    let mut supplied_from_pos: Vec<bool> = vec![false; eff_n];
    for (i, a) in eff_pos.iter().enumerate() {
        slots[i] = Some(a.clone());
        supplied_from_pos[i] = true;
    }
    for (kname, kval) in kwargs {
        let idx = eff_params.iter().position(|(n, _)| n == kname)?;
        if slots[idx].is_some() {
            return None;
        }
        slots[idx] = Some(kval.clone());
    }
    let mut score: i32 = 0;
    let mut out: Vec<TypedExpr> = Vec::with_capacity(eff_n);
    for i in 0..eff_n {
        if let Some(v) = slots[i].take() {
            if supplied_from_pos[i] || kwargs.iter().any(|(k, _)| eff_params[i].0 == *k) {
                let mut s = loose_score(&eff_params[i].1, &v.ty, bases);
                if s < 0 && !f.generic_params.is_empty() {
                    fn contains_generic(t: &Type, gps: &[String]) -> bool {
                        match t {
                            Type::Class(n) => gps.iter().any(|g| g == n),
                            Type::Applied(_, a) => a.iter().any(|x| contains_generic(x, gps)),
                            Type::List(x) | Type::Range(x) | Type::Optional(x) => {
                                contains_generic(x, gps)
                            }
                            Type::Map(k2, v2) => {
                                contains_generic(k2, gps) || contains_generic(v2, gps)
                            }
                            Type::Function(p, r) => {
                                p.iter().any(|x| contains_generic(x, gps))
                                    || contains_generic(r, gps)
                            }
                            _ => false,
                        }
                    }
                    if contains_generic(&eff_params[i].1, &f.generic_params) {
                        s = 0;
                    }
                }
                if s < 0 {
                    return None;
                }
                score += s;
            }
            out.push(v);
        } else {
            let d = f.defaults.get(skip + i).cloned().flatten().or_else(|| {
                f.default_exprs.get(skip + i).cloned().flatten().map(|_| {
                    // Uninferred default should not happen after second pass;
                    // treat as Any literal none fallback.
                    TypedExpr {
                        ty: Type::Any,
                        kind: TypedExprKind::Literal(crate::ast::Literal::None),
                    }
                })
            })?;
            out.push(d);
        }
    }
    Some((out, score))
}

fn pick_candidate<'a>(
    cands: &'a [TypedFunction],
    skip: usize,
    pos: &[TypedExpr],
    kwargs: &[(String, TypedExpr)],
    bases: &HashMap<String, String>,
) -> Option<(&'a TypedFunction, Vec<TypedExpr>, i32)> {
    let mut best: Option<(&TypedFunction, Vec<TypedExpr>, i32)> = None;
    for c in cands {
        if let Some((expanded, score)) = expand_call_args(c, skip, pos, kwargs, bases) {
            match &best {
                None => best = Some((c, expanded, score)),
                Some((_, _, bs)) if score > *bs => best = Some((c, expanded, score)),
                _ => {}
            }
        }
    }
    best
}

fn unify_supplied(
    f: &TypedFunction,
    skip: usize,
    pos: &[TypedExpr],
    kwargs: &[(String, TypedExpr)],
    expanded: &[TypedExpr],
    u: &mut Unifier,
) -> Result<(), String> {
    // expanded is in effective order; supplied values are those among expanded
    // that came from pos/kwargs. We simply unify all expanded against params:
    // defaults were inferred from the declared type context, unifying them is
    // harmless, but to stay permissive only unify supplied ones by identity
    // of construction is not tracked, so unify everything except defaults
    // whose type already matched at definition. Unify all: errors surface.
    let _ = (pos, kwargs);
    for (i, v) in expanded.iter().enumerate() {
        if let Some((_, pty)) = f.params.get(skip + i) {
            u.unify(pty, &v.ty)?;
        }
    }
    Ok(())
}

fn obj_member_type(recv: &TypedExpr, name: &str, ctx: &LowerCtx) -> Type {
    if let Type::Class(cn) = &recv.ty {
        if let Some(ty) = ctx.class_fields.get(cn).and_then(|f| f.get(name)).cloned() {
            return ty;
        }
        if let Some((_, ty)) = ctx.class_statics.get(cn).and_then(|m| m.get(name)).cloned() {
            return ty;
        }
        if let Some(prop) = ctx.class_properties.get(cn).and_then(|m| m.get(name)) {
            return prop.getter_result.clone();
        }
        if let Some(method) = ctx
            .class_methods
            .get(&(cn.clone(), name.to_string()))
            .and_then(|v| v.first())
        {
            let skip = if method
                .params
                .first()
                .map(|p| p.0 == "self")
                .unwrap_or(false)
            {
                1
            } else {
                0
            };
            return Type::Function(
                method
                    .params
                    .iter()
                    .skip(skip)
                    .map(|p| p.1.clone())
                    .collect(),
                Box::new(method.result.clone()),
            );
        }
        if let Some(method) = ctx
            .class_static_methods
            .get(&(cn.clone(), name.to_string()))
            .and_then(|v| v.first())
        {
            return Type::Function(
                method.params.iter().map(|p| p.1.clone()).collect(),
                Box::new(method.result.clone()),
            );
        }
    }
    Type::Any
}

/// True when `cn` declares `name` as a field, static field/property,
/// property, method, or static method (the lookup order of
/// `obj_member_type`). Used by the `__getattr__` fallback: only
/// otherwise-unknown members route to it, mirroring Python.
fn class_declares_member(cn: &str, name: &str, ctx: &LowerCtx) -> bool {
    ctx.class_fields
        .get(cn)
        .map(|f| f.contains_key(name))
        .unwrap_or(false)
        || ctx
            .class_statics
            .get(cn)
            .map(|m| m.contains_key(name))
            .unwrap_or(false)
        || ctx
            .class_properties
            .get(cn)
            .map(|m| m.contains_key(name))
            .unwrap_or(false)
        || ctx
            .class_methods
            .contains_key(&(cn.to_string(), name.to_string()))
        || ctx
            .class_static_methods
            .contains_key(&(cn.to_string(), name.to_string()))
}

/// Result type of `fn __getattr__(self, name: str) -> T` on `cn`, if the
/// class declares it with exactly that shape (self + one str parameter).
fn getattr_result_type(cn: &str, ctx: &LowerCtx) -> Option<Type> {
    let method = ctx
        .class_methods
        .get(&(cn.to_string(), "__getattr__".to_string()))
        .and_then(|v| v.first())?;
    if method.params.len() == 2 && matches!(method.params[1].1, Type::Str | Type::Any) {
        Some(method.result.clone())
    } else {
        None
    }
}

/// If `member` (a typed Member expr on a class receiver) names a static
/// field, rewrite it to `Name(__swpl_static_<Declaring>_<field>)`.
fn static_member_rewrite(member: TypedExpr, ctx: &LowerCtx) -> TypedExpr {
    if let TypedExprKind::Member { object, name } = &member.kind {
        if let Type::Class(cn) = &object.ty {
            if let Some((declaring, ty)) =
                ctx.class_statics.get(cn).and_then(|m| m.get(name)).cloned()
            {
                return TypedExpr {
                    ty,
                    kind: TypedExprKind::Name(format!("__swpl_static_{}_{}", declaring, name)),
                };
            }
        }
    }
    member
}

fn infer_expr(
    e: &Expr,
    env: &mut HashMap<String, Type>,
    ctx: &LowerCtx,
    u: &mut Unifier,
) -> Result<TypedExpr, String> {
    use crate::ast::Literal as AstLiteral;
    use Expr::*;
    let (ty, kind) = match e {
        Literal(l) => (
            match l {
                AstLiteral::Int(_) => Type::Int,
                AstLiteral::Float(_) => Type::Float,
                AstLiteral::Str(_) => Type::Str,
                AstLiteral::Bool(_) => Type::Bool,
                AstLiteral::None => Type::None,
            },
            TypedExprKind::Literal(l.clone()),
        ),
        Name(n) => {
            let t = env
                .get(n)
                .cloned()
                .or_else(|| {
                    ctx.functions
                        .get(n)
                        .and_then(|cands| {
                            cands
                                .iter()
                                .find(|f| f.static_class.is_none())
                                .or_else(|| cands.first())
                        })
                        .map(|f| {
                            Type::Function(
                                f.params.iter().map(|p| p.1.clone()).collect(),
                                Box::new(f.result.clone()),
                            )
                        })
                })
                .or_else(|| {
                    if ctx.class_fields.contains_key(n) || ctx.class_statics.contains_key(n) {
                        Some(Type::Class(n.clone()))
                    } else {
                        None
                    }
                })
                .unwrap_or(Type::Any);
            (t, TypedExprKind::Name(n.clone()))
        }
        List(xs) => {
            let mut out = Vec::new();
            let mut item = u.fresh();
            let mut widened = false;
            for x in xs {
                let t = infer_expr(x, env, ctx, u)?;
                if !widened {
                    // Heterogeneous literals widen to List<any> (Python parity)
                    // instead of failing inference.
                    match u.unify(&item, &t.ty) {
                        Ok(v) => item = v,
                        Err(_) => widened = true,
                    }
                }
                out.push(t);
            }
            (
                Type::List(Box::new(if xs.is_empty() || widened {
                    Type::Any
                } else {
                    u.resolve(&item)
                })),
                TypedExprKind::List(out),
            )
        }
        Map(xs) => {
            let mut out = Vec::new();
            let mut kt = u.fresh();
            let mut vt = u.fresh();
            let mut kwide = false;
            let mut vwide = false;
            for (k, v) in xs {
                let a = infer_expr(k, env, ctx, u)?;
                let b = infer_expr(v, env, ctx, u)?;
                if !kwide {
                    match u.unify(&kt, &a.ty) {
                        Ok(v2) => kt = v2,
                        Err(_) => kwide = true,
                    }
                }
                if !vwide {
                    match u.unify(&vt, &b.ty) {
                        Ok(v2) => vt = v2,
                        Err(_) => vwide = true,
                    }
                }
                out.push((a, b));
            }
            (
                Type::Map(
                    Box::new(if xs.is_empty() || kwide {
                        Type::Any
                    } else {
                        u.resolve(&kt)
                    }),
                    Box::new(if xs.is_empty() || vwide {
                        Type::Any
                    } else {
                        u.resolve(&vt)
                    }),
                ),
                TypedExprKind::Map(out),
            )
        }
        Unary { op, expr } => {
            let x = infer_expr(expr, env, ctx, u)?;
            let t = match op.as_str() {
                "not" => Type::Bool,
                "~" => Type::Int,
                _ => x.ty.clone(),
            };
            (
                t,
                TypedExprKind::Unary {
                    op: op.clone(),
                    value: Box::new(x),
                },
            )
        }
        Ternary {
            then_expr,
            condition,
            else_expr,
        } => {
            let c = infer_expr(condition, env, ctx, u)?;
            let a = infer_expr(then_expr, env, ctx, u)?;
            let b = infer_expr(else_expr, env, ctx, u)?;
            let t = match u.unify(&a.ty, &b.ty) {
                Ok(t) => t,
                Err(_) if a.ty == Type::None && b.ty == Type::None => Type::None,
                Err(_) if a.ty == Type::None => Type::Optional(Box::new(b.ty.clone())),
                Err(_) if b.ty == Type::None => Type::Optional(Box::new(a.ty.clone())),
                Err(_) => {
                    return Err(format!(
                        "conditional expression branches have incompatible types {:?} and {:?}",
                        a.ty, b.ty
                    ))
                }
            };
            (
                t,
                TypedExprKind::Ternary {
                    then_expr: Box::new(a),
                    condition: Box::new(c),
                    else_expr: Box::new(b),
                },
            )
        }
        Binary { left, op, right } => {
            let a = infer_expr(left, env, ctx, u)?;
            let b = infer_expr(right, env, ctx, u)?;
            let t = match op.as_str() {
                "==" | "!=" | "<" | "<=" | ">" | ">=" | "and" | "or" => Type::Bool,
                "+" if a.ty == Type::Str && b.ty == Type::Str => Type::Str,
                // Python %-formatting: "fmt" % args -> str
                "%" if matches!(a.ty, Type::Str | Type::Any | Type::Var(_)) => Type::Str,
                "/" => Type::Float,
                _ => u.unify(&a.ty, &b.ty)?,
            };
            (
                t,
                TypedExprKind::Binary {
                    op: op.clone(),
                    left: Box::new(a),
                    right: Box::new(b),
                },
            )
        }
        Assign { target, op, value } => {
            // Property assignment: `obj.prop = v` -> setter call.
            if let Expr::Member { object, name } = target.as_ref() {
                let recv = infer_expr(object, env, ctx, u)?;
                let recv_class: Option<String> = match &recv.ty {
                    Type::Class(cn) => Some(cn.clone()),
                    _ => None,
                };
                let handled_prop = recv_class.as_ref().and_then(|cn| {
                    ctx.class_properties
                        .get(cn)
                        .and_then(|m| m.get(name).cloned())
                });
                if let Some(prop) = handled_prop {
                    if op != "=" {
                        return Err(format!(
                            "augmented assignment to property '{name}' is not supported; use '='"
                        ));
                    }
                    let Some(setter_name) = prop.setter_name.clone() else {
                        return Err(format!("property '{name}' has no setter"));
                    };
                    let v = infer_expr(value, env, ctx, u)?;
                    let result_ty = recv_class
                        .as_ref()
                        .and_then(|cn| ctx.class_methods.get(&(cn.clone(), setter_name.clone())))
                        .and_then(|c| c.first())
                        .map(|f| f.result.clone())
                        .unwrap_or(Type::Any);
                    (
                        result_ty,
                        TypedExprKind::Call {
                            callee: Box::new(TypedExpr {
                                ty: Type::Function(
                                    vec![prop.setter_param.clone().unwrap_or(Type::Any)],
                                    Box::new(Type::Any),
                                ),
                                kind: TypedExprKind::Member {
                                    object: Box::new(recv),
                                    name: setter_name,
                                },
                            }),
                            args: vec![v],
                        },
                    )
                } else {
                    let typed_target = TypedExpr {
                        ty: obj_member_type(&recv, name, ctx),
                        kind: TypedExprKind::Member {
                            object: Box::new(recv),
                            name: name.clone(),
                        },
                    };
                    // Static field target rewrites to the mangled global.
                    let typed_target = static_member_rewrite(typed_target, ctx);
                    let v = infer_expr(value, env, ctx, u)?;
                    (
                        v.ty.clone(),
                        TypedExprKind::Assign {
                            target: Box::new(typed_target),
                            op: op.clone(),
                            value: Box::new(v),
                        },
                    )
                }
            } else if matches!(target.as_ref(), Expr::Index { .. }) {
                let typed_target = infer_expr(target, env, ctx, u)?;
                let v = infer_expr(value, env, ctx, u)?;
                (
                    v.ty.clone(),
                    TypedExprKind::Assign {
                        target: Box::new(typed_target),
                        op: op.clone(),
                        value: Box::new(v),
                    },
                )
            } else if let Expr::Name(n) = target.as_ref() {
                let typed_target = infer_expr(target, env, ctx, u)?;
                let v = infer_expr(value, env, ctx, u)?;
                let old = env.get(n).cloned().unwrap_or(Type::Any);
                let t = u.unify(&old, &v.ty)?;
                env.insert(n.clone(), t.clone());
                (
                    t,
                    TypedExprKind::Assign {
                        target: Box::new(typed_target),
                        op: op.clone(),
                        value: Box::new(v),
                    },
                )
            } else {
                return Err(format!("invalid typed HIR assignment target: {target:?}"));
            }
        }
        Call {
            callee,
            args,
            kwargs,
        } if matches!(callee.as_ref(), Name(name) if name=="range") => {
            let typed_callee = infer_expr(callee, env, ctx, u)?;
            let mut typed_args = Vec::new();
            for x in args {
                typed_args.push(infer_expr(x, env, ctx, u)?);
            }
            for (_, x) in kwargs {
                typed_args.push(infer_expr(x, env, ctx, u)?);
            }
            if typed_args.len() == 1 {
                typed_args.insert(
                    0,
                    TypedExpr {
                        ty: Type::Int,
                        kind: TypedExprKind::Literal(crate::ast::Literal::Int(0)),
                    },
                );
            }
            if typed_args.len() != 2 {
                return Err("range expects a stop integer, or a start and a stop integer".into());
            }
            for arg in &typed_args {
                u.unify(&Type::Int, &arg.ty)?;
            }
            (
                Type::Range(Box::new(Type::Int)),
                TypedExprKind::Call {
                    callee: Box::new(typed_callee),
                    args: typed_args,
                },
            )
        }
        Call {
            callee,
            args,
            kwargs,
        } if matches!(callee.as_ref(), Name(name) if name == "super")
            && args.is_empty()
            && kwargs.is_empty()
            && env.contains_key("super") =>
        {
            // Python spelling `super().method(...)`: `super` here is the
            // enclosing method's base-class view of the receiver, rewritten
            // to the plain `super` name the SWPL spelling `super.method(...)`
            // already lowers with (codegen dispatches it via try_super_call).
            let t = env.get("super").cloned().unwrap_or(Type::Any);
            (t, TypedExprKind::Name("super".to_string()))
        }
        Call {
            callee,
            args,
            kwargs,
        } => {
            let c = infer_expr(callee, env, ctx, u)?;
            let mut pos: Vec<TypedExpr> = Vec::new();
            for x in args {
                pos.push(infer_expr(x, env, ctx, u)?);
            }
            let mut kw: Vec<(String, TypedExpr)> = Vec::new();
            for (kname, x) in kwargs {
                kw.push((kname.clone(), infer_expr(x, env, ctx, u)?));
            }
            if matches!(callee.as_ref(), Name(n) if n == "isinstance") && pos.len() == 2 {
                if let TypedExprKind::Name(type_name) = &pos[1].kind {
                    let type_name = type_name.clone();
                    if !env.contains_key(&type_name) && !ctx.functions.contains_key(&type_name) {
                        pos[1] = TypedExpr {
                            ty: Type::Str,
                            kind: TypedExprKind::Literal(AstLiteral::Str(type_name)),
                        };
                    }
                }
            }
            let bases = &ctx.class_bases;
            let mut result_ty: Type = Type::Any;
            let mut final_callee: TypedExpr = c.clone();
            let mut final_args: Vec<TypedExpr> = pos.clone();
            let mut resolved = false;
            if let Name(n) = callee.as_ref() {
                let is_local = env.contains_key(n);
                if !is_local {
                    let cands_all: Vec<TypedFunction> =
                        ctx.functions.get(n).cloned().unwrap_or_default();
                    let cands: Vec<TypedFunction> = cands_all
                        .iter()
                        .filter(|f| f.static_class.is_none())
                        .cloned()
                        .collect();
                    if !cands.is_empty() {
                        if let Some((f, expanded, _)) = pick_candidate(&cands, 0, &pos, &kw, bases)
                        {
                            let f = f.clone();
                            if f.generic_params.is_empty() {
                                let _ = unify_supplied(&f, 0, &pos, &kw, &expanded, u);
                            }
                            let r = if !f.generic_params.is_empty() {
                                let actual: Vec<Type> =
                                    expanded.iter().map(|x| x.ty.clone()).collect();
                                match instantiate_generic(&f, &actual, u) {
                                    Ok(inst) => inst.result,
                                    Err(_) => f.result.clone(),
                                }
                            } else {
                                f.result.clone()
                            };
                            result_ty = if f.is_async { coroutine_type(r) } else { r };
                            if f.name != *n {
                                final_callee = TypedExpr {
                                    ty: c.ty.clone(),
                                    kind: TypedExprKind::Name(f.name.clone()),
                                };
                            }
                            final_args = expanded;
                            resolved = true;
                        } else {
                            return Err(format!("call to '{n}' does not match any overload for the supplied arguments"));
                        }
                    }
                }
                if !resolved && ctx.class_fields.contains_key(n) {
                    if let Some(inits) = ctx
                        .class_methods
                        .get(&(n.clone(), "__init__".to_string()))
                        .cloned()
                    {
                        if let Some((f, expanded, _)) = pick_candidate(&inits, 1, &pos, &kw, bases)
                        {
                            let f = f.clone();
                            if f.generic_params.is_empty() {
                                let _ = unify_supplied(&f, 1, &pos, &kw, &expanded, u);
                            }
                            final_args = expanded;
                        } else {
                            return Err(format!(
                                "constructor '{n}' called with incompatible arguments"
                            ));
                        }
                    } else if (!pos.is_empty() || !kw.is_empty()) && !is_exception_class(n, bases) {
                        return Err(format!("class constructor '{n}' expects no arguments"));
                    }
                    result_ty = Type::Class(n.clone());
                    resolved = true;
                }
                if !resolved && n == "print" && !kw.is_empty() {
                    // print(*values, sep=' ', end='\n', file=None, flush=False):
                    // bound to the synthetic `__swpl_print_sep_end__` builtin
                    // whose trailing two arguments are sep and end.
                    let mut sep: Option<TypedExpr> = None;
                    let mut end: Option<TypedExpr> = None;
                    for (kname, kval) in kw.iter() {
                        match kname.as_str() {
                            "sep" | "end" => {
                                let slot = if kname == "sep" { &mut sep } else { &mut end };
                                if slot.is_some() {
                                    return Err(format!(
                                        "print() got multiple values for argument '{kname}'"
                                    ));
                                }
                                let kval_ty = u.resolve(&kval.ty);
                                if !matches!(
                                    kval_ty,
                                    Type::Str | Type::None | Type::Any | Type::Var(_)
                                ) {
                                    return Err(format!(
                                        "print() {kname} must be a string or None"
                                    ));
                                }
                                let is_none = matches!(
                                    kval.kind,
                                    TypedExprKind::Literal(crate::ast::Literal::None)
                                );
                                *slot = Some(if is_none {
                                    if kname == "sep" {
                                        swpl_literal_str(" ")
                                    } else {
                                        swpl_literal_str("")
                                    }
                                } else {
                                    kval.clone()
                                });
                            }
                            "flush" => {
                                let kval_ty = u.resolve(&kval.ty);
                                if !matches!(
                                    kval_ty,
                                    Type::Bool | Type::Int | Type::Any | Type::Var(_)
                                ) {
                                    return Err("print() flush must be a boolean".into());
                                }
                                // SWPL print flushes on newline already; accepted and ignored.
                            }
                            "file" => {
                                let is_none = matches!(
                                    kval.kind,
                                    TypedExprKind::Literal(crate::ast::Literal::None)
                                );
                                if !is_none {
                                    return Err(
                                        "print() file argument is not supported by SWPL (only file=None)"
                                            .into(),
                                    );
                                }
                            }
                            other => {
                                return Err(format!(
                                    "print() got an unexpected keyword argument '{other}'"
                                ));
                            }
                        }
                    }
                    let mut bound: Vec<TypedExpr> = pos.clone();
                    bound.push(sep.unwrap_or_else(|| swpl_literal_str(" ")));
                    bound.push(end.unwrap_or_else(|| swpl_literal_str("\n")));
                    final_callee = TypedExpr {
                        ty: Type::Function(
                            bound.iter().map(|a| Type::Any).collect(),
                            Box::new(Type::Void),
                        ),
                        kind: TypedExprKind::Name("__swpl_print_sep_end__".to_string()),
                    };
                    final_args = bound;
                    result_ty = Type::Void;
                    resolved = true;
                }
                if !resolved {
                    if let Some(bound) = bind_builtin_kwargs(n, &pos, &kw)? {
                        result_ty = infer_builtin_call(n, &bound, u)?.unwrap_or(Type::Any);
                        final_args = bound;
                        resolved = true;
                    } else if !kw.is_empty() {
                        return Err(format!(
                            "builtin '{n}' got an unexpected keyword argument '{}'",
                            kw[0].0
                        ));
                    }
                }
                if !resolved {
                    let mut all_args: Vec<TypedExpr> = pos.clone();
                    all_args.extend(kw.iter().map(|(_, v)| v.clone()));
                    if let Some(r) = infer_builtin_call(n, &all_args, u)? {
                        result_ty = r;
                        final_args = all_args;
                        resolved = true;
                    } else if let Type::Function(pp, r) = &c.ty {
                        if pp.len() != pos.len() || !kw.is_empty() {
                            return Err(format!("{n} argument count mismatch"));
                        }
                        for (x, y) in pp.iter().zip(&pos) {
                            u.unify(x, &y.ty)?;
                        }
                        result_ty = (**r).clone();
                        resolved = true;
                    }
                }
            } else if let Member { object, name } = callee.as_ref() {
                let recv_typed: Option<TypedExpr> = match &c.kind {
                    TypedExprKind::Member { object, .. } => Some((**object).clone()),
                    _ => None,
                };
                let recv_ty_opt: Option<Type> = recv_typed.as_ref().map(|r| r.ty.clone());
                if !resolved {
                    if let (Some(recv), Some(rty)) = (&recv_typed, &recv_ty_opt) {
                        let rty_resolved = u.resolve(rty);
                        if matches!(rty_resolved, Type::Str | Type::List(_) | Type::Map(_, _)) {
                            if let Some((builtin, marg)) =
                                primitive_method_rewrite(name, recv, &rty_resolved, &pos, &kw)?
                            {
                                result_ty =
                                    infer_builtin_call(&builtin, &marg, u)?.unwrap_or(Type::Any);
                                final_callee = TypedExpr {
                                    ty: Type::Function(
                                        marg.iter().map(|a| a.ty.clone()).collect(),
                                        Box::new(result_ty.clone()),
                                    ),
                                    kind: TypedExprKind::Name(builtin),
                                };
                                final_args = marg;
                                resolved = true;
                            }
                        }
                    }
                }
                if name == "update" {
                    if let (Some(recv), Some(Type::Map(_, _))) = (&recv_typed, &recv_ty_opt) {
                        if pos.len() != 1 || !kw.is_empty() {
                            return Err("map.update expects one map argument".into());
                        }
                        if !matches!(pos[0].ty, Type::Map(_, _) | Type::Any) {
                            return Err("map.update expects a map argument".into());
                        }
                        let merged = vec![recv.clone(), pos[0].clone()];
                        result_ty =
                            infer_builtin_call("map_update", &merged, u)?.unwrap_or(Type::Void);
                        final_callee = TypedExpr {
                            ty: Type::Function(
                                vec![recv.ty.clone(), pos[0].ty.clone()],
                                Box::new(result_ty.clone()),
                            ),
                            kind: TypedExprKind::Name("map_update".to_string()),
                        };
                        final_args = merged;
                        resolved = true;
                    }
                }
                if let (Some(recv), Some(Type::Class(cn))) = (&recv_typed, &recv_ty_opt) {
                    let is_class_receiver =
                        matches!(object.as_ref(), Expr::Name(x) if x==cn && !env.contains_key(x));
                    let mut done = false;
                    // property getter called explicitly? e.g. obj.prop() where prop is value: fallthrough
                    if is_class_receiver
                        || !ctx.class_methods.contains_key(&(cn.clone(), name.clone()))
                    {
                        if let Some(cands) = ctx
                            .class_static_methods
                            .get(&(cn.clone(), name.clone()))
                            .cloned()
                        {
                            if let Some((f, expanded, _)) =
                                pick_candidate(&cands, 0, &pos, &kw, bases)
                            {
                                let f = f.clone();
                                if f.generic_params.is_empty() {
                                    let _ = unify_supplied(&f, 0, &pos, &kw, &expanded, u);
                                }
                                let r = if !f.generic_params.is_empty() {
                                    let actual: Vec<Type> =
                                        expanded.iter().map(|x| x.ty.clone()).collect();
                                    match instantiate_generic(&f, &actual, u) {
                                        Ok(i) => i.result,
                                        Err(_) => f.result.clone(),
                                    }
                                } else {
                                    f.result.clone()
                                };
                                result_ty = if f.is_async { coroutine_type(r) } else { r };
                                final_callee = TypedExpr {
                                    ty: Type::Function(
                                        expanded.iter().map(|x| x.ty.clone()).collect(),
                                        Box::new(result_ty.clone()),
                                    ),
                                    kind: TypedExprKind::Name(f.name.clone()),
                                };
                                final_args = expanded;
                                done = true;
                            }
                        }
                    }
                    if !done {
                        if let Some(cands) =
                            ctx.class_methods.get(&(cn.clone(), name.clone())).cloned()
                        {
                            let skip = if cands
                                .first()
                                .and_then(|f| f.params.first())
                                .map(|p| p.0 == "self")
                                .unwrap_or(false)
                            {
                                1
                            } else {
                                0
                            };
                            if let Some((f, expanded, _)) =
                                pick_candidate(&cands, skip, &pos, &kw, bases)
                            {
                                let f = f.clone();
                                if f.generic_params.is_empty() {
                                    let _ = unify_supplied(&f, skip, &pos, &kw, &expanded, u);
                                }
                                let r = if !f.generic_params.is_empty() {
                                    let mut actual = vec![recv.ty.clone()];
                                    actual.extend(expanded.iter().map(|x| x.ty.clone()));
                                    match instantiate_generic(&f, &actual, u) {
                                        Ok(i) => i.result,
                                        Err(_) => f.result.clone(),
                                    }
                                } else {
                                    f.result.clone()
                                };
                                result_ty = if f.is_async { coroutine_type(r) } else { r };
                                if f.name == *name {
                                    final_callee = c.clone();
                                    final_args = expanded;
                                } else {
                                    final_callee = TypedExpr {
                                        ty: c.ty.clone(),
                                        kind: TypedExprKind::Name(f.name.clone()),
                                    };
                                    let mut with_recv = vec![recv.clone()];
                                    with_recv.extend(expanded);
                                    final_args = with_recv;
                                }
                                done = true;
                            } else {
                                return Err(format!(
                                    "method '{cn}.{name}' called with incompatible arguments"
                                ));
                            }
                        }
                    }
                    if !done && !is_class_receiver {
                        if let Some(cands) = ctx
                            .class_static_methods
                            .get(&(cn.clone(), name.clone()))
                            .cloned()
                        {
                            if let Some((f, expanded, _)) =
                                pick_candidate(&cands, 0, &pos, &kw, bases)
                            {
                                let f = f.clone();
                                let r = f.result.clone();
                                result_ty = if f.is_async { coroutine_type(r) } else { r };
                                final_callee = TypedExpr {
                                    ty: c.ty.clone(),
                                    kind: TypedExprKind::Name(f.name.clone()),
                                };
                                final_args = expanded;
                                done = true;
                            }
                        }
                    }
                    resolved = done;
                }
                if !resolved {
                    if let Type::Function(pp, r) = &c.ty {
                        if pp.len() != pos.len() || !kw.is_empty() {
                            return Err("method call argument count mismatch".into());
                        }
                        for (x, y) in pp.iter().zip(&pos) {
                            u.unify(x, &y.ty)?;
                        }
                        result_ty = (**r).clone();
                        resolved = true;
                    }
                }
                let _ = object;
            } else {
                if let Type::Function(pp, r) = &c.ty {
                    if pp.len() != pos.len() || !kw.is_empty() {
                        return Err("call argument count mismatch".into());
                    }
                    for (x, y) in pp.iter().zip(&pos) {
                        u.unify(x, &y.ty)?;
                    }
                    result_ty = (**r).clone();
                }
            }
            (
                result_ty,
                TypedExprKind::Call {
                    callee: Box::new(final_callee),
                    args: final_args,
                },
            )
        }
        Member { object, name } => {
            let o = infer_expr(object, env, ctx, u)?;
            if let Type::Class(cn) = &o.ty {
                if let Some(prop) = ctx
                    .class_properties
                    .get(cn)
                    .and_then(|m| m.get(name))
                    .cloned()
                {
                    if let Some(getter) = prop.getter_name.clone() {
                        // A same-named instance/static field shadows the
                        // property (unchanged legacy behaviour); otherwise a
                        // property read is a getter call. The getter normally
                        // carries the property's own name, and codegen resolves
                        // Call(Member(recv, getter)) directly as a method call,
                        // so there is no recursion through this arm.
                        let field_shadows = ctx
                            .class_statics
                            .get(cn)
                            .and_then(|m| m.get(name))
                            .is_some()
                            || ctx
                                .class_fields
                                .get(cn)
                                .map(|f| f.contains_key(name))
                                .unwrap_or(false);
                        if field_shadows {
                            let member = TypedExpr {
                                ty: obj_member_type(&o, name, ctx),
                                kind: TypedExprKind::Member {
                                    object: Box::new(o),
                                    name: name.clone(),
                                },
                            };
                            let member = static_member_rewrite(member, ctx);
                            (member.ty.clone(), member.kind)
                        } else {
                            let call_kind = TypedExprKind::Call {
                                callee: Box::new(TypedExpr {
                                    ty: Type::Function(
                                        vec![],
                                        Box::new(prop.getter_result.clone()),
                                    ),
                                    kind: TypedExprKind::Member {
                                        object: Box::new(o),
                                        name: getter,
                                    },
                                }),
                                args: vec![],
                            };
                            (prop.getter_result.clone(), call_kind)
                        }
                    } else {
                        let member = TypedExpr {
                            ty: obj_member_type(&o, name, ctx),
                            kind: TypedExprKind::Member {
                                object: Box::new(o),
                                name: name.clone(),
                            },
                        };
                        let member = static_member_rewrite(member, ctx);
                        (member.ty.clone(), member.kind)
                    }
                } else if name != "__getattr__"
                    && !class_declares_member(cn, name, ctx)
                    && getattr_result_type(cn, ctx).is_some()
                {
                    let result_ty = getattr_result_type(cn, ctx).unwrap();
                    // Python `__getattr__` fallback: an unknown member
                    // read lowers to `recv.__getattr__("name")`, exactly
                    // like a property-getter rewrite above. Declared
                    // members (checked first) always shadow it.
                    let call_kind = TypedExprKind::Call {
                        callee: Box::new(TypedExpr {
                            ty: Type::Function(vec![Type::Str], Box::new(result_ty.clone())),
                            kind: TypedExprKind::Member {
                                object: Box::new(o),
                                name: "__getattr__".to_string(),
                            },
                        }),
                        args: vec![TypedExpr {
                            ty: Type::Str,
                            kind: TypedExprKind::Literal(AstLiteral::Str(name.clone())),
                        }],
                    };
                    (result_ty, call_kind)
                } else {
                    let member = TypedExpr {
                        ty: obj_member_type(&o, name, ctx),
                        kind: TypedExprKind::Member {
                            object: Box::new(o),
                            name: name.clone(),
                        },
                    };
                    let member = static_member_rewrite(member, ctx);
                    (member.ty.clone(), member.kind)
                }
            } else {
                (
                    Type::Any,
                    TypedExprKind::Member {
                        object: Box::new(o),
                        name: name.clone(),
                    },
                )
            }
        }
        Index { object, index } => {
            let o = infer_expr(object, env, ctx, u)?;
            let i = infer_expr(index, env, ctx, u)?;
            let t = match &o.ty {
                Type::List(x) | Type::Range(x) => *x.clone(),
                Type::Map(_, v) => *v.clone(),
                Type::Str => Type::Str,
                _ => Type::Any,
            };
            (
                t,
                TypedExprKind::Index {
                    object: Box::new(o),
                    index: Box::new(i),
                },
            )
        }
        Range {
            start,
            end,
            inclusive,
        } => {
            let a = infer_expr(start, env, ctx, u)?;
            let b = infer_expr(end, env, ctx, u)?;
            u.unify(&a.ty, &b.ty)?;
            (
                Type::Range(Box::new(Type::Int)),
                TypedExprKind::Range {
                    start: Box::new(a),
                    end: Box::new(b),
                    inclusive: *inclusive,
                },
            )
        }
        Await(operand) => {
            let o = infer_expr(operand, env, ctx, u)?;
            let resolved = u.resolve(&o.ty);
            let result_ty = match resolved {
                Type::Applied(ref n, ref a) if n == "Coroutine" && a.len() == 1 => a[0].clone(),
                Type::Class(ref n) if n == "Coroutine" => Type::Any,
                Type::Any => Type::Any,
                Type::Var(_) => {
                    let inner = u.fresh();
                    u.unify(&o.ty, &coroutine_type(inner.clone()))?;
                    inner
                }
                other => {
                    return Err(format!(
                        "await expects a Coroutine<T> value (the result of calling an async fn), found {:?}",
                        other
                    ))
                }
            };
            (result_ty, TypedExprKind::Await(Box::new(o)))
        }
    };
    Ok(TypedExpr {
        ty: u.resolve(&ty),
        kind,
    })
}
fn infer_stmts(
    body: &[Stmt],
    env: &mut HashMap<String, Type>,
    ctx: &LowerCtx,
    u: &mut Unifier,
) -> Result<Vec<TypedStmt>, String> {
    let mut out = Vec::new();
    for s in body {
        out.push(match s {
            Stmt::Var(v) => {
                let value = v
                    .value
                    .as_ref()
                    .map(|e| infer_expr(e, env, ctx, u))
                    .transpose()?;
                let declared =
                    v.ty.as_ref().map(lower_type).unwrap_or_else(|| {
                        value.as_ref().map(|x| x.ty.clone()).unwrap_or(Type::Any)
                    });
                env.insert(v.name.clone(), declared.clone());
                TypedStmt::Var {
                    name: v.name.clone(),
                    ty: declared,
                    mutable: v.mutable,
                    value,
                }
            }
            Stmt::Expr(e) => TypedStmt::Expr(infer_expr(e, env, ctx, u)?),
            Stmt::Return(e) => {
                TypedStmt::Return(e.as_ref().map(|x| infer_expr(x, env, ctx, u)).transpose()?)
            }
            Stmt::If {
                condition,
                then_body,
                else_body,
            } => {
                let c = infer_expr(condition, env, ctx, u)?;
                let mut a = env.clone();
                let mut b = env.clone();
                let t = infer_stmts(then_body, &mut a, ctx, u)?;
                let e = infer_stmts(else_body, &mut b, ctx, u)?;
                for (k, v) in a {
                    if b.contains_key(&k) {
                        if let Some(old) = env.get(&k) {
                            let _ = u.unify(old, &v);
                        }
                    }
                }
                TypedStmt::If {
                    condition: c,
                    then_body: t,
                    else_body: e,
                }
            }
            Stmt::While { condition, body } => {
                let c = infer_expr(condition, env, ctx, u)?;
                let mut nested = env.clone();
                let b = infer_stmts(body, &mut nested, ctx, u)?;
                TypedStmt::While {
                    condition: c,
                    body: b,
                }
            }
            Stmt::For {
                name,
                iterable,
                body,
            } => {
                let i = infer_expr(iterable, env, ctx, u)?;
                let mut nested = env.clone();
                nested.insert(
                    name.clone(),
                    match &i.ty {
                        Type::List(x) | Type::Range(x) => *x.clone(),
                        Type::Map(k, _) => *k.clone(),
                        Type::Str => Type::Str,
                        _ => Type::Any,
                    },
                );
                let b = infer_stmts(body, &mut nested, ctx, u)?;
                TypedStmt::For {
                    name: name.clone(),
                    iterable: i,
                    body: b,
                }
            }
            Stmt::Block(b) => {
                let mut nested = env.clone();
                TypedStmt::Block(infer_stmts(b, &mut nested, ctx, u)?)
            }
            Stmt::Break => TypedStmt::Break,
            Stmt::Continue => TypedStmt::Continue,
            Stmt::Raise(e) => {
                TypedStmt::Raise(e.as_ref().map(|x| infer_expr(x, env, ctx, u)).transpose()?)
            }
            Stmt::Try {
                body,
                handlers,
                else_body,
                finally_body,
            } => {
                let mut body_env = env.clone();
                let typed_body = infer_stmts(body, &mut body_env, ctx, u)?;
                let mut typed_handlers = Vec::new();
                for h in handlers {
                    let mut henv = env.clone();
                    if let Some(n) = &h.name {
                        henv.insert(n.clone(), Type::Str);
                    }
                    typed_handlers.push(TypedExceptHandler {
                        ty: h.ty.as_ref().map(lower_type),
                        name: h.name.clone(),
                        body: infer_stmts(&h.body, &mut henv, ctx, u)?,
                    });
                }
                let mut else_env = env.clone();
                let typed_else = infer_stmts(else_body, &mut else_env, ctx, u)?;
                let mut finally_env = env.clone();
                let typed_finally = infer_stmts(finally_body, &mut finally_env, ctx, u)?;
                TypedStmt::Try {
                    body: typed_body,
                    handlers: typed_handlers,
                    else_body: typed_else,
                    finally_body: typed_finally,
                }
            }
        });
    }
    Ok(out)
}

#[derive(Clone, Debug)]
pub struct GenericInstance {
    pub function: String,
    pub arguments: Vec<Type>,
    pub type_arguments: Vec<Type>,
    pub params: Vec<Type>,
    pub result: Type,
}

fn contains_type_variable(ty: &Type) -> bool {
    match ty {
        Type::Var(_) => true,
        Type::List(x) | Type::Range(x) | Type::Optional(x) => contains_type_variable(x),
        Type::Map(k, v) => contains_type_variable(k) || contains_type_variable(v),
        Type::Function(args, result) => {
            args.iter().any(contains_type_variable) || contains_type_variable(result)
        }
        Type::Applied(_, args) => args.iter().any(contains_type_variable),
        _ => false,
    }
}

/// Substitute generic variables throughout an executable typed body. This is
/// deliberately exhaustive: expression result types, local declarations,
/// exception annotations and nested control-flow bodies all share one map.
fn substitute_type(ty: &Type, map: &HashMap<String, Type>) -> Type {
    match ty {
        Type::Class(name) if map.contains_key(name) => map[name].clone(),
        Type::List(x) => Type::List(Box::new(substitute_type(x, map))),
        Type::Map(k, v) => Type::Map(
            Box::new(substitute_type(k, map)),
            Box::new(substitute_type(v, map)),
        ),
        Type::Range(x) => Type::Range(Box::new(substitute_type(x, map))),
        Type::Optional(x) => Type::Optional(Box::new(substitute_type(x, map))),
        Type::Function(args, result) => Type::Function(
            args.iter().map(|x| substitute_type(x, map)).collect(),
            Box::new(substitute_type(result, map)),
        ),
        Type::Applied(name, args) => Type::Applied(
            name.clone(),
            args.iter().map(|x| substitute_type(x, map)).collect(),
        ),
        other => other.clone(),
    }
}
fn substitute_expr(expr: &TypedExpr, map: &HashMap<String, Type>) -> TypedExpr {
    let kind = match &expr.kind {
        TypedExprKind::Literal(x) => TypedExprKind::Literal(x.clone()),
        TypedExprKind::Name(x) => TypedExprKind::Name(x.clone()),
        TypedExprKind::List(xs) => {
            TypedExprKind::List(xs.iter().map(|x| substitute_expr(x, map)).collect())
        }
        TypedExprKind::Map(xs) => TypedExprKind::Map(
            xs.iter()
                .map(|(k, v)| (substitute_expr(k, map), substitute_expr(v, map)))
                .collect(),
        ),
        TypedExprKind::Unary { op, value } => TypedExprKind::Unary {
            op: op.clone(),
            value: Box::new(substitute_expr(value, map)),
        },
        TypedExprKind::Binary { op, left, right } => TypedExprKind::Binary {
            op: op.clone(),
            left: Box::new(substitute_expr(left, map)),
            right: Box::new(substitute_expr(right, map)),
        },
        TypedExprKind::Call { callee, args } => TypedExprKind::Call {
            callee: Box::new(substitute_expr(callee, map)),
            args: args.iter().map(|x| substitute_expr(x, map)).collect(),
        },
        TypedExprKind::Member { object, name } => TypedExprKind::Member {
            object: Box::new(substitute_expr(object, map)),
            name: name.clone(),
        },
        TypedExprKind::Index { object, index } => TypedExprKind::Index {
            object: Box::new(substitute_expr(object, map)),
            index: Box::new(substitute_expr(index, map)),
        },
        TypedExprKind::Range {
            start,
            end,
            inclusive,
        } => TypedExprKind::Range {
            start: Box::new(substitute_expr(start, map)),
            end: Box::new(substitute_expr(end, map)),
            inclusive: *inclusive,
        },
        TypedExprKind::Assign { target, op, value } => TypedExprKind::Assign {
            target: Box::new(substitute_expr(target, map)),
            op: op.clone(),
            value: Box::new(substitute_expr(value, map)),
        },
        TypedExprKind::Await(value) => TypedExprKind::Await(Box::new(substitute_expr(value, map))),
        TypedExprKind::Ternary {
            then_expr,
            condition,
            else_expr,
        } => TypedExprKind::Ternary {
            then_expr: Box::new(substitute_expr(then_expr, map)),
            condition: Box::new(substitute_expr(condition, map)),
            else_expr: Box::new(substitute_expr(else_expr, map)),
        },
    };
    TypedExpr {
        ty: substitute_type(&expr.ty, map),
        kind,
    }
}
fn substitute_stmts(body: &[TypedStmt], map: &HashMap<String, Type>) -> Vec<TypedStmt> {
    body.iter()
        .map(|s| match s {
            TypedStmt::Var {
                name,
                ty,
                mutable,
                value,
            } => TypedStmt::Var {
                name: name.clone(),
                ty: substitute_type(ty, map),
                mutable: *mutable,
                value: value.as_ref().map(|x| substitute_expr(x, map)),
            },
            TypedStmt::Expr(x) => TypedStmt::Expr(substitute_expr(x, map)),
            TypedStmt::Return(x) => TypedStmt::Return(x.as_ref().map(|x| substitute_expr(x, map))),
            TypedStmt::If {
                condition,
                then_body,
                else_body,
            } => TypedStmt::If {
                condition: substitute_expr(condition, map),
                then_body: substitute_stmts(then_body, map),
                else_body: substitute_stmts(else_body, map),
            },
            TypedStmt::While { condition, body } => TypedStmt::While {
                condition: substitute_expr(condition, map),
                body: substitute_stmts(body, map),
            },
            TypedStmt::For {
                name,
                iterable,
                body,
            } => TypedStmt::For {
                name: name.clone(),
                iterable: substitute_expr(iterable, map),
                body: substitute_stmts(body, map),
            },
            TypedStmt::Block(body) => TypedStmt::Block(substitute_stmts(body, map)),
            TypedStmt::Break => TypedStmt::Break,
            TypedStmt::Continue => TypedStmt::Continue,
            TypedStmt::Try {
                body,
                handlers,
                else_body,
                finally_body,
            } => TypedStmt::Try {
                body: substitute_stmts(body, map),
                handlers: handlers
                    .iter()
                    .map(|h| TypedExceptHandler {
                        ty: h.ty.as_ref().map(|t| substitute_type(t, map)),
                        name: h.name.clone(),
                        body: substitute_stmts(&h.body, map),
                    })
                    .collect(),
                else_body: substitute_stmts(else_body, map),
                finally_body: substitute_stmts(finally_body, map),
            },
            TypedStmt::Raise(x) => TypedStmt::Raise(x.as_ref().map(|x| substitute_expr(x, map))),
        })
        .collect()
}

/// Apply the final unifier substitutions to every type snapshot stored in a
/// typed body. Inference records types as they are known mid-pass (fresh
/// `Type::Var` placeholders for not-yet-bound results, e.g. the element type
/// returned by `list_pop`/`xs.pop()`); without this sweep those snapshots
/// keep unresolved variables even though the unifier has since bound them,
/// and `validate_native_hir` rightly rejects them. Unbound variables are
/// left untouched so the validator still reports genuinely ambiguous code.
fn resolve_expr_types(expr: &TypedExpr, u: &Unifier) -> TypedExpr {
    let kind = match &expr.kind {
        TypedExprKind::Literal(x) => TypedExprKind::Literal(x.clone()),
        TypedExprKind::Name(x) => TypedExprKind::Name(x.clone()),
        TypedExprKind::List(xs) => {
            TypedExprKind::List(xs.iter().map(|x| resolve_expr_types(x, u)).collect())
        }
        TypedExprKind::Map(xs) => TypedExprKind::Map(
            xs.iter()
                .map(|(k, v)| (resolve_expr_types(k, u), resolve_expr_types(v, u)))
                .collect(),
        ),
        TypedExprKind::Unary { op, value } => TypedExprKind::Unary {
            op: op.clone(),
            value: Box::new(resolve_expr_types(value, u)),
        },
        TypedExprKind::Binary { op, left, right } => TypedExprKind::Binary {
            op: op.clone(),
            left: Box::new(resolve_expr_types(left, u)),
            right: Box::new(resolve_expr_types(right, u)),
        },
        TypedExprKind::Call { callee, args } => TypedExprKind::Call {
            callee: Box::new(resolve_expr_types(callee, u)),
            args: args.iter().map(|x| resolve_expr_types(x, u)).collect(),
        },
        TypedExprKind::Member { object, name } => TypedExprKind::Member {
            object: Box::new(resolve_expr_types(object, u)),
            name: name.clone(),
        },
        TypedExprKind::Index { object, index } => TypedExprKind::Index {
            object: Box::new(resolve_expr_types(object, u)),
            index: Box::new(resolve_expr_types(index, u)),
        },
        TypedExprKind::Range {
            start,
            end,
            inclusive,
        } => TypedExprKind::Range {
            start: Box::new(resolve_expr_types(start, u)),
            end: Box::new(resolve_expr_types(end, u)),
            inclusive: *inclusive,
        },
        TypedExprKind::Assign { target, op, value } => TypedExprKind::Assign {
            target: Box::new(resolve_expr_types(target, u)),
            op: op.clone(),
            value: Box::new(resolve_expr_types(value, u)),
        },
        TypedExprKind::Await(value) => TypedExprKind::Await(Box::new(resolve_expr_types(value, u))),
        TypedExprKind::Ternary {
            then_expr,
            condition,
            else_expr,
        } => TypedExprKind::Ternary {
            then_expr: Box::new(resolve_expr_types(then_expr, u)),
            condition: Box::new(resolve_expr_types(condition, u)),
            else_expr: Box::new(resolve_expr_types(else_expr, u)),
        },
    };
    TypedExpr {
        ty: u.resolve(&expr.ty),
        kind,
    }
}
fn resolve_stmt_types(body: &[TypedStmt], u: &Unifier) -> Vec<TypedStmt> {
    body.iter()
        .map(|s| match s {
            TypedStmt::Var {
                name,
                ty,
                mutable,
                value,
            } => TypedStmt::Var {
                name: name.clone(),
                ty: u.resolve(ty),
                mutable: *mutable,
                value: value.as_ref().map(|x| resolve_expr_types(x, u)),
            },
            TypedStmt::Expr(x) => TypedStmt::Expr(resolve_expr_types(x, u)),
            TypedStmt::Return(x) => TypedStmt::Return(x.as_ref().map(|x| resolve_expr_types(x, u))),
            TypedStmt::If {
                condition,
                then_body,
                else_body,
            } => TypedStmt::If {
                condition: resolve_expr_types(condition, u),
                then_body: resolve_stmt_types(then_body, u),
                else_body: resolve_stmt_types(else_body, u),
            },
            TypedStmt::While { condition, body } => TypedStmt::While {
                condition: resolve_expr_types(condition, u),
                body: resolve_stmt_types(body, u),
            },
            TypedStmt::For {
                name,
                iterable,
                body,
            } => TypedStmt::For {
                name: name.clone(),
                iterable: resolve_expr_types(iterable, u),
                body: resolve_stmt_types(body, u),
            },
            TypedStmt::Block(body) => TypedStmt::Block(resolve_stmt_types(body, u)),
            TypedStmt::Break => TypedStmt::Break,
            TypedStmt::Continue => TypedStmt::Continue,
            TypedStmt::Try {
                body,
                handlers,
                else_body,
                finally_body,
            } => TypedStmt::Try {
                body: resolve_stmt_types(body, u),
                handlers: handlers
                    .iter()
                    .map(|h| TypedExceptHandler {
                        ty: h.ty.as_ref().map(|t| u.resolve(t)),
                        name: h.name.clone(),
                        body: resolve_stmt_types(&h.body, u),
                    })
                    .collect(),
                else_body: resolve_stmt_types(else_body, u),
                finally_body: resolve_stmt_types(finally_body, u),
            },
            TypedStmt::Raise(x) => TypedStmt::Raise(x.as_ref().map(|x| resolve_expr_types(x, u))),
        })
        .collect()
}

/// Build an executable, concrete typed function instance. Generic parameters
/// disappear from the instance and no unresolved generic type may remain in
/// its signature or body after substitution.
pub fn specialize_typed_function(
    function: &TypedFunction,
    type_arguments: &[Type],
) -> Result<TypedFunction, String> {
    if type_arguments.len() != function.generic_params.len() {
        return Err(format!(
            "{} requires {} concrete generic type arguments, got {}",
            function.name,
            function.generic_params.len(),
            type_arguments.len()
        ));
    }
    if type_arguments.iter().any(|t| contains_type_variable(t)) {
        return Err(format!(
            "{} specialization contains unresolved generic type variables",
            function.name
        ));
    }
    let vars: HashMap<String, Type> = function
        .generic_params
        .iter()
        .cloned()
        .zip(type_arguments.iter().cloned())
        .collect();
    let mut specialized = function.clone();
    specialized.name = specialization_symbol(&SpecializationKey {
        function: function.name.clone(),
        arguments: type_arguments.to_vec(),
    });
    specialized.generic_params.clear();
    specialized.params = function
        .params
        .iter()
        .map(|(n, t)| (n.clone(), substitute_type(t, &vars)))
        .collect();
    specialized.result = substitute_type(&function.result, &vars);
    specialized.typed_body = substitute_stmts(&function.typed_body, &vars);
    Ok(specialized)
}

/// Instantiate a generic function signature with concrete argument types.
/// Generic variables are fresh per call; no substitutions leak between call sites.
pub fn instantiate_generic(
    function: &TypedFunction,
    arguments: &[Type],
    unifier: &mut Unifier,
) -> Result<GenericInstance, String> {
    if arguments.len() != function.params.len() {
        return Err(format!(
            "{} expects {} arguments, got {}",
            function.name,
            function.params.len(),
            arguments.len()
        ));
    }
    let mut vars = HashMap::new();
    for name in &function.generic_params {
        vars.insert(name.clone(), unifier.fresh());
    }
    fn replace(t: &Type, vars: &HashMap<String, Type>) -> Type {
        match t {
            Type::Class(n) if vars.contains_key(n) => vars[n].clone(),
            Type::List(x) => Type::List(Box::new(replace(x, vars))),
            Type::Map(k, v) => Type::Map(Box::new(replace(k, vars)), Box::new(replace(v, vars))),
            Type::Range(x) => Type::Range(Box::new(replace(x, vars))),
            Type::Optional(x) => Type::Optional(Box::new(replace(x, vars))),
            Type::Function(p, r) => Type::Function(
                p.iter().map(|x| replace(x, vars)).collect(),
                Box::new(replace(r, vars)),
            ),
            Type::Applied(n, a) => {
                Type::Applied(n.clone(), a.iter().map(|x| replace(x, vars)).collect())
            }
            _ => t.clone(),
        }
    }
    let mut params = Vec::new();
    for ((_, declared), actual) in function.params.iter().zip(arguments) {
        let expected = replace(declared, &vars);
        unifier.unify(&expected, actual)?;
        params.push(unifier.resolve(&expected));
    }
    let result = unifier.resolve(&replace(&function.result, &vars));
    let type_arguments: Vec<Type> = function
        .generic_params
        .iter()
        .map(|name| unifier.resolve(&vars[name]))
        .collect();
    if type_arguments.iter().any(contains_type_variable) {
        return Err(format!(
            "cannot infer all generic type parameters for '{}'",
            function.name
        ));
    }
    Ok(GenericInstance {
        function: function.name.clone(),
        arguments: arguments.to_vec(),
        type_arguments,
        params,
        result,
    })
}

/// Converts a source type expression while treating in-scope generic names as variables.
pub fn lower_type_in_scope(t: &TypeExpr, scope: &HashMap<String, Type>) -> Type {
    match t {
        TypeExpr::Named(n) if scope.contains_key(n) => scope[n].clone(),
        TypeExpr::Generic(n, args) => match (n.as_str(), args.as_slice()) {
            ("List" | "list", [x]) => Type::List(Box::new(lower_type_in_scope(x, scope))),
            ("Map" | "map", [k, v]) => Type::Map(
                Box::new(lower_type_in_scope(k, scope)),
                Box::new(lower_type_in_scope(v, scope)),
            ),
            ("Range" | "range", [x]) => Type::Range(Box::new(lower_type_in_scope(x, scope))),
            _ => Type::Applied(
                n.clone(),
                args.iter().map(|x| lower_type_in_scope(x, scope)).collect(),
            ),
        },
        TypeExpr::Optional(x) => Type::Optional(Box::new(lower_type_in_scope(x, scope))),
        _ => lower_type(t),
    }
}

/// Validate invariants required before a typed module is handed to native lowering.
/// This pass deliberately checks the typed graph (not the source AST), so malformed
/// or partially inferred nodes cannot silently become machine code.
pub fn validate_native_hir(module: &TypedModule) -> Result<(), String> {
    // Type inference records semantic failures on the module instead of always
    // aborting construction. Native code generation must never ignore those
    // diagnostics: doing so can turn an invalid program into machine code.
    if !module.diagnostics.is_empty() {
        return Err(format!(
            "typed HIR contains {} semantic diagnostic(s):\n{}",
            module.diagnostics.len(),
            module
                .diagnostics
                .iter()
                .map(|d| format!("  - {d}"))
                .collect::<Vec<_>>()
                .join("\n")
        ));
    }
    fn check_type(ty: &Type, owner: &str, allow_generic: bool) -> Result<(), String> {
        match ty {
            Type::Var(_) if allow_generic => Ok(()),
            Type::Var(id) => Err(format!(
                "{owner}: unresolved inference variable ?{id} reached native lowering"
            )),
            Type::List(x) | Type::Range(x) | Type::Optional(x) => {
                check_type(x, owner, allow_generic)
            }
            Type::Map(k, v) => {
                check_type(k, owner, allow_generic)?;
                check_type(v, owner, allow_generic)
            }
            Type::Function(args, result) => {
                for arg in args {
                    check_type(arg, owner, allow_generic)?;
                }
                check_type(result, owner, allow_generic)
            }
            Type::Applied(_, args) => {
                for arg in args {
                    check_type(arg, owner, allow_generic)?;
                }
                Ok(())
            }
            Type::Class(name) if !allow_generic && name.starts_with('$') => Err(format!(
                "{owner}: unresolved type placeholder '{name}' reached native lowering"
            )),
            _ => Ok(()),
        }
    }
    fn check_expr(e: &TypedExpr, owner: &str, generic: bool) -> Result<(), String> {
        check_type(&e.ty, owner, generic)?;
        match &e.kind {
            TypedExprKind::List(xs) => {
                for x in xs {
                    check_expr(x, owner, generic)?;
                }
            }
            TypedExprKind::Map(xs) => {
                for (k, v) in xs {
                    check_expr(k, owner, generic)?;
                    check_expr(v, owner, generic)?;
                }
            }
            TypedExprKind::Unary { value, .. } => check_expr(value, owner, generic)?,
            TypedExprKind::Binary { left, right, .. } => {
                check_expr(left, owner, generic)?;
                check_expr(right, owner, generic)?;
            }
            TypedExprKind::Call { callee, args } => {
                check_expr(callee, owner, generic)?;
                for a in args {
                    check_expr(a, owner, generic)?;
                }
            }
            TypedExprKind::Member { object, .. } => check_expr(object, owner, generic)?,
            TypedExprKind::Index { object, index } => {
                check_expr(object, owner, generic)?;
                check_expr(index, owner, generic)?;
            }
            TypedExprKind::Range { start, end, .. } => {
                check_expr(start, owner, generic)?;
                check_expr(end, owner, generic)?;
            }
            TypedExprKind::Assign { target, value, .. } => {
                check_expr(target, owner, generic)?;
                check_expr(value, owner, generic)?;
            }
            TypedExprKind::Await(value) => check_expr(value, owner, generic)?,
            TypedExprKind::Ternary {
                then_expr,
                condition,
                else_expr,
            } => {
                check_expr(then_expr, owner, generic)?;
                check_expr(condition, owner, generic)?;
                check_expr(else_expr, owner, generic)?;
            }
            TypedExprKind::Literal(_) | TypedExprKind::Name(_) => {}
        }
        Ok(())
    }
    fn check_stmts(xs: &[TypedStmt], owner: &str, generic: bool) -> Result<(), String> {
        for s in xs {
            match s {
                TypedStmt::Var { ty, value, .. } => {
                    check_type(ty, owner, generic)?;
                    if let Some(e) = value {
                        check_expr(e, owner, generic)?;
                    }
                }
                TypedStmt::Expr(e) => check_expr(e, owner, generic)?,
                TypedStmt::Return(e) => {
                    if let Some(e) = e {
                        check_expr(e, owner, generic)?;
                    }
                }
                TypedStmt::If {
                    condition,
                    then_body,
                    else_body,
                } => {
                    check_expr(condition, owner, generic)?;
                    check_stmts(then_body, owner, generic)?;
                    check_stmts(else_body, owner, generic)?;
                }
                TypedStmt::While { condition, body } => {
                    check_expr(condition, owner, generic)?;
                    check_stmts(body, owner, generic)?;
                }
                TypedStmt::For { iterable, body, .. } => {
                    check_expr(iterable, owner, generic)?;
                    check_stmts(body, owner, generic)?;
                }
                TypedStmt::Block(body) => check_stmts(body, owner, generic)?,
                TypedStmt::Try {
                    body,
                    handlers,
                    else_body,
                    finally_body,
                } => {
                    check_stmts(body, owner, generic)?;
                    for h in handlers {
                        if let Some(t) = &h.ty {
                            check_type(t, owner, generic)?;
                        }
                        check_stmts(&h.body, owner, generic)?;
                    }
                    check_stmts(else_body, owner, generic)?;
                    check_stmts(finally_body, owner, generic)?;
                }
                TypedStmt::Raise(e) => {
                    if let Some(e) = e {
                        check_expr(e, owner, generic)?;
                    }
                }
                TypedStmt::Break | TypedStmt::Continue => {}
            }
        }
        Ok(())
    }
    let mut names = std::collections::HashSet::new();
    for f in &module.functions {
        if !names.insert(f.name.as_str()) {
            return Err(format!("duplicate typed function '{}'", f.name));
        }
        let generic = !f.generic_params.is_empty();
        for (_, t) in &f.params {
            check_type(t, &f.name, generic)?;
        }
        check_type(&f.result, &f.name, generic)?;
        check_stmts(&f.typed_body, &f.name, generic)?;
    }
    let mut classes = std::collections::HashSet::new();
    for c in &module.classes {
        if !classes.insert(c.name.as_str()) {
            return Err(format!("duplicate typed class '{}'", c.name));
        }
        let mut fields = std::collections::HashSet::new();
        for f in &c.fields {
            if !fields.insert(f.name.as_str()) {
                return Err(format!("class '{}': duplicate field '{}'", c.name, f.name));
            }
            check_type(
                &f.ty,
                &format!("{}.{}", c.name, f.name),
                !c.generic_params.is_empty(),
            )?;
            if let Some(v) = &f.value {
                check_expr(
                    v,
                    &format!("{}.{} initializer", c.name, f.name),
                    !c.generic_params.is_empty(),
                )?;
            }
        }
        let mut methods = std::collections::HashSet::new();
        for m in &c.methods {
            if !methods.insert(m.name.as_str()) {
                return Err(format!("class '{}': duplicate method '{}'", c.name, m.name));
            }
            let owner = format!("{}.{}", c.name, m.name);
            let generic = !c.generic_params.is_empty() || !m.generic_params.is_empty();
            for (_, t) in &m.params {
                check_type(t, &owner, generic)?;
            }
            check_type(&m.result, &owner, generic)?;
            check_stmts(&m.typed_body, &owner, generic)?;
        }
        for (method, slot) in &c.method_slots {
            if !c
                .vtable
                .iter()
                .any(|entry| entry.name.as_str() == method.as_str() && entry.slot == *slot)
            {
                return Err(format!(
                    "class '{}': method slot '{}'={} has no matching vtable entry",
                    c.name, method, slot
                ));
            }
        }
    }
    for g in &module.globals {
        check_type(&g.ty, &format!("global {}", g.name), false)?;
        if let Some(v) = &g.value {
            check_expr(v, &format!("global {} initializer", g.name), false)?;
        }
    }
    Ok(())
}

/// Materialize the executable AST consumed by legacy machine-lowering helpers from typed HIR.
/// Types and executable statements are sourced from the typed graph, not reparsed source text.
#[allow(dead_code)] // retained for tests/tooling; the native backend no longer uses AST materialization
pub fn materialize_ast(module: &TypedModule) -> Result<Module, String> {
    materialize_ast_impl(module, false)
}
/// Test/tooling compatibility bridge: expand generic calls into concrete typed
/// functions and rewrite call targets before handing the program to an
/// AST-shaped consumer. The native backend compiles Typed-HIR directly and
/// does not call this anymore.
#[allow(dead_code)]
pub fn materialize_native_ast(module: &TypedModule) -> Result<Module, String> {
    materialize_ast_impl(module, true)
}
fn materialize_ast_impl(module: &TypedModule, native_specialize: bool) -> Result<Module, String> {
    let class_bases = class_bases_from_typed(module);
    let specializations = if native_specialize {
        discover_native_specializations(module)?
    } else {
        Vec::new()
    };
    let symbols: HashMap<(String, Vec<Type>), String> = specializations
        .iter()
        .map(|s| {
            (
                (s.key.function.clone(), s.key.arguments.clone()),
                s.symbol.clone(),
            )
        })
        .collect();
    let mut generic_functions: HashMap<String, TypedFunction> = module
        .functions
        .iter()
        .filter(|f| !f.generic_params.is_empty())
        .cloned()
        .map(|f| (f.name.clone(), f))
        .collect();
    let mut generic_methods: HashMap<(String, String), String> = HashMap::new();
    for class in &module.classes {
        for method in class
            .methods
            .iter()
            .filter(|m| !m.generic_params.is_empty())
        {
            let key = format!("{}::{}", class.name, method.name);
            generic_methods.insert((class.name.clone(), method.name.clone()), key.clone());
            let mut template = method.clone();
            template.name = key.clone();
            generic_functions.insert(key, template);
        }
    }
    fn rewrite_expr(
        e: &mut TypedExpr,
        symbols: &HashMap<(String, Vec<Type>), String>,
        functions: &HashMap<String, TypedFunction>,
        methods: &HashMap<(String, String), String>,
        class_bases: &HashMap<String, String>,
    ) -> Result<(), String> {
        if let TypedExprKind::Call { callee, args } = &mut e.kind {
            if let TypedExprKind::Name(name) = &callee.kind {
                if let Some(function) = functions.get(name) {
                    let actual: Vec<Type> = args.iter().map(|a| a.ty.clone()).collect();
                    let instance = instantiate_generic(
                        function,
                        &actual,
                        &mut Unifier::with_bases(class_bases),
                    )?;
                    let key = (name.clone(), instance.type_arguments);
                    if let Some(symbol) = symbols.get(&key) {
                        callee.kind = TypedExprKind::Name(symbol.clone());
                    }
                }
            } else if let TypedExprKind::Member { object, name } = &callee.kind {
                if let Type::Class(class_name) = &object.ty {
                    if let Some(template_name) = methods.get(&(class_name.clone(), name.clone())) {
                        if let Some(function) = functions.get(template_name) {
                            let mut actual = vec![object.ty.clone()];
                            actual.extend(args.iter().map(|a| a.ty.clone()));
                            let instance = instantiate_generic(
                                function,
                                &actual,
                                &mut Unifier::with_bases(class_bases),
                            )?;
                            let key = (template_name.clone(), instance.type_arguments);
                            if let Some(symbol) = symbols.get(&key) {
                                let receiver = (**object).clone();
                                let mut all = Vec::with_capacity(args.len() + 1);
                                all.push(receiver);
                                all.extend(args.drain(..));
                                *args = all;
                                callee.kind = TypedExprKind::Name(symbol.clone());
                            }
                        }
                    }
                }
            }
            rewrite_expr(callee, symbols, functions, methods, class_bases)?;
            for a in args {
                rewrite_expr(a, symbols, functions, methods, class_bases)?;
            }
            return Ok(());
        }
        match &mut e.kind {
            TypedExprKind::List(xs) => {
                for x in xs {
                    rewrite_expr(x, symbols, functions, methods, class_bases)?
                }
            }
            TypedExprKind::Map(xs) => {
                for (k, v) in xs {
                    rewrite_expr(k, symbols, functions, methods, class_bases)?;
                    rewrite_expr(v, symbols, functions, methods, class_bases)?
                }
            }
            TypedExprKind::Unary { value, .. } => {
                rewrite_expr(value, symbols, functions, methods, class_bases)?
            }
            TypedExprKind::Binary { left, right, .. } => {
                rewrite_expr(left, symbols, functions, methods, class_bases)?;
                rewrite_expr(right, symbols, functions, methods, class_bases)?
            }
            TypedExprKind::Member { object, .. } => {
                rewrite_expr(object, symbols, functions, methods, class_bases)?
            }
            TypedExprKind::Index { object, index } => {
                rewrite_expr(object, symbols, functions, methods, class_bases)?;
                rewrite_expr(index, symbols, functions, methods, class_bases)?
            }
            TypedExprKind::Range { start, end, .. } => {
                rewrite_expr(start, symbols, functions, methods, class_bases)?;
                rewrite_expr(end, symbols, functions, methods, class_bases)?
            }
            TypedExprKind::Assign { target, value, .. } => {
                rewrite_expr(target, symbols, functions, methods, class_bases)?;
                rewrite_expr(value, symbols, functions, methods, class_bases)?
            }
            TypedExprKind::Await(value) => {
                rewrite_expr(value, symbols, functions, methods, class_bases)?
            }
            TypedExprKind::Ternary {
                then_expr,
                condition,
                else_expr,
            } => {
                rewrite_expr(then_expr, symbols, functions, methods, class_bases)?;
                rewrite_expr(condition, symbols, functions, methods, class_bases)?;
                rewrite_expr(else_expr, symbols, functions, methods, class_bases)?;
            }
            TypedExprKind::Literal(_) | TypedExprKind::Name(_) | TypedExprKind::Call { .. } => {}
        }
        Ok(())
    }
    fn rewrite_stmts(
        xs: &mut [TypedStmt],
        symbols: &HashMap<(String, Vec<Type>), String>,
        functions: &HashMap<String, TypedFunction>,
        methods: &HashMap<(String, String), String>,
        class_bases: &HashMap<String, String>,
    ) -> Result<(), String> {
        for s in xs {
            match s {
                TypedStmt::Var { value, .. } => {
                    if let Some(e) = value {
                        rewrite_expr(e, symbols, functions, methods, class_bases)?
                    }
                }
                TypedStmt::Expr(e) => rewrite_expr(e, symbols, functions, methods, class_bases)?,
                TypedStmt::Return(e) => {
                    if let Some(e) = e {
                        rewrite_expr(e, symbols, functions, methods, class_bases)?
                    }
                }
                TypedStmt::If {
                    condition,
                    then_body,
                    else_body,
                } => {
                    rewrite_expr(condition, symbols, functions, methods, class_bases)?;
                    rewrite_stmts(then_body, symbols, functions, methods, class_bases)?;
                    rewrite_stmts(else_body, symbols, functions, methods, class_bases)?
                }
                TypedStmt::While { condition, body } => {
                    rewrite_expr(condition, symbols, functions, methods, class_bases)?;
                    rewrite_stmts(body, symbols, functions, methods, class_bases)?
                }
                TypedStmt::For { iterable, body, .. } => {
                    rewrite_expr(iterable, symbols, functions, methods, class_bases)?;
                    rewrite_stmts(body, symbols, functions, methods, class_bases)?
                }
                TypedStmt::Block(body) => {
                    rewrite_stmts(body, symbols, functions, methods, class_bases)?
                }
                TypedStmt::Try {
                    body,
                    handlers,
                    else_body,
                    finally_body,
                } => {
                    rewrite_stmts(body, symbols, functions, methods, class_bases)?;
                    for h in handlers {
                        rewrite_stmts(&mut h.body, symbols, functions, methods, class_bases)?;
                    }
                    rewrite_stmts(else_body, symbols, functions, methods, class_bases)?;
                    rewrite_stmts(finally_body, symbols, functions, methods, class_bases)?
                }
                TypedStmt::Raise(e) => {
                    if let Some(e) = e {
                        rewrite_expr(e, symbols, functions, methods, class_bases)?
                    }
                }
                TypedStmt::Break | TypedStmt::Continue => {}
            }
        }
        Ok(())
    }
    fn ast_type(t: &Type) -> TypeExpr {
        match t {
            Type::Int => TypeExpr::Named("int".into()),
            Type::Float => TypeExpr::Named("float".into()),
            Type::Bool => TypeExpr::Named("bool".into()),
            Type::Str => TypeExpr::Named("str".into()),
            Type::Ptr => TypeExpr::Named("ptr".into()),
            Type::Void => TypeExpr::Named("void".into()),
            Type::None => TypeExpr::Named("None".into()),
            Type::Any | Type::Var(_) => TypeExpr::Named("any".into()),
            Type::Class(n) => TypeExpr::Named(n.clone()),
            Type::List(x) => TypeExpr::Generic("List".into(), vec![ast_type(x)]),
            Type::Map(k, v) => TypeExpr::Generic("Map".into(), vec![ast_type(k), ast_type(v)]),
            Type::Range(x) => TypeExpr::Generic("Range".into(), vec![ast_type(x)]),
            Type::Optional(x) => TypeExpr::Optional(Box::new(ast_type(x))),
            Type::Applied(n, a) => TypeExpr::Generic(n.clone(), a.iter().map(ast_type).collect()),
            Type::Function(_, _) => TypeExpr::Named("any".into()),
        }
    }
    fn expr(e: &TypedExpr) -> Expr {
        match &e.kind {
            TypedExprKind::Literal(v) => Expr::Literal(v.clone()),
            TypedExprKind::Name(n) => Expr::Name(n.clone()),
            TypedExprKind::List(xs) => Expr::List(xs.iter().map(expr).collect()),
            TypedExprKind::Map(xs) => {
                Expr::Map(xs.iter().map(|(k, v)| (expr(k), expr(v))).collect())
            }
            TypedExprKind::Unary { op, value } => Expr::Unary {
                op: op.clone(),
                expr: Box::new(expr(value)),
            },
            TypedExprKind::Binary { op, left, right } => Expr::Binary {
                left: Box::new(expr(left)),
                op: op.clone(),
                right: Box::new(expr(right)),
            },
            TypedExprKind::Call { callee, args } => Expr::Call {
                callee: Box::new(expr(callee)),
                args: args.iter().map(expr).collect(),
                kwargs: vec![],
            },
            TypedExprKind::Member { object, name } => Expr::Member {
                object: Box::new(expr(object)),
                name: name.clone(),
            },
            TypedExprKind::Index { object, index } => Expr::Index {
                object: Box::new(expr(object)),
                index: Box::new(expr(index)),
            },
            TypedExprKind::Range {
                start,
                end,
                inclusive,
            } => Expr::Range {
                start: Box::new(expr(start)),
                end: Box::new(expr(end)),
                inclusive: *inclusive,
            },
            TypedExprKind::Assign { target, op, value } => Expr::Assign {
                target: Box::new(expr(target)),
                op: op.clone(),
                value: Box::new(expr(value)),
            },
            TypedExprKind::Await(value) => Expr::Await(Box::new(expr(value))),
            TypedExprKind::Ternary {
                then_expr,
                condition,
                else_expr,
            } => Expr::Ternary {
                then_expr: Box::new(expr(then_expr)),
                condition: Box::new(expr(condition)),
                else_expr: Box::new(expr(else_expr)),
            },
        }
    }
    fn stmts(xs: &[TypedStmt]) -> Vec<Stmt> {
        xs.iter()
            .map(|s| match s {
                TypedStmt::Var {
                    name,
                    ty,
                    mutable,
                    value,
                } => Stmt::Var(VarDecl {
                    name: name.clone(),
                    ty: Some(ast_type(ty)),
                    mutable: *mutable,
                    value: value.as_ref().map(expr),
                    is_static: false,
                }),
                TypedStmt::Expr(e) => Stmt::Expr(expr(e)),
                TypedStmt::Return(e) => Stmt::Return(e.as_ref().map(expr)),
                TypedStmt::If {
                    condition,
                    then_body,
                    else_body,
                } => Stmt::If {
                    condition: expr(condition),
                    then_body: stmts(then_body),
                    else_body: stmts(else_body),
                },
                TypedStmt::While { condition, body } => Stmt::While {
                    condition: expr(condition),
                    body: stmts(body),
                },
                TypedStmt::For {
                    name,
                    iterable,
                    body,
                } => Stmt::For {
                    name: name.clone(),
                    iterable: expr(iterable),
                    body: stmts(body),
                },
                TypedStmt::Block(b) => Stmt::Block(stmts(b)),
                TypedStmt::Break => Stmt::Break,
                TypedStmt::Continue => Stmt::Continue,
                TypedStmt::Try {
                    body,
                    handlers,
                    else_body,
                    finally_body,
                } => Stmt::Try {
                    body: stmts(body),
                    handlers: handlers
                        .iter()
                        .map(|h| ExceptHandler {
                            ty: h.ty.as_ref().map(ast_type),
                            name: h.name.clone(),
                            body: stmts(&h.body),
                        })
                        .collect(),
                    else_body: stmts(else_body),
                    finally_body: stmts(finally_body),
                },
                TypedStmt::Raise(e) => Stmt::Raise(e.as_ref().map(expr)),
            })
            .collect()
    }
    fn function(f: &TypedFunction) -> Function {
        Function {
            name: f.name.clone(),
            type_params: f.generic_params.clone(),
            params: f
                .params
                .iter()
                .enumerate()
                .map(|(i, (n, t))| Parameter {
                    name: n.clone(),
                    ty: Some(ast_type(t)),
                    default: f
                        .defaults
                        .get(i)
                        .cloned()
                        .flatten()
                        .map(|d| expr(&d))
                        .or_else(|| f.default_exprs.get(i).cloned().flatten()),
                })
                .collect(),
            return_type: Some(ast_type(&f.result)),
            body: stmts(&f.typed_body),
            is_async: f.is_async,
            is_static: f.is_static,
            is_classmethod: f.is_classmethod,
            is_property: f.is_property,
            is_property_setter: f.is_property_setter,
            is_abstract: f.is_abstract,
            is_extern: f.ffi.is_some(),
            extern_lib: f.ffi.as_ref().and_then(|x| x.lib.clone()),
            extern_name: f.ffi.as_ref().map(|x| x.c_name.clone()),
            decorators: f.decorators.clone(),
        }
    }
    let mut items = Vec::new();
    let mut concrete_functions: Vec<TypedFunction> = if native_specialize {
        module
            .functions
            .iter()
            .filter(|f| f.generic_params.is_empty())
            .cloned()
            .collect()
    } else {
        module.functions.clone()
    };
    for instance in &specializations {
        concrete_functions.push(instance.lowered.clone());
    }
    if native_specialize {
        for f in &mut concrete_functions {
            rewrite_stmts(
                &mut f.typed_body,
                &symbols,
                &generic_functions,
                &generic_methods,
                &class_bases,
            )?;
        }
    }
    for f in &concrete_functions {
        items.push(Item::Function(function(f)));
    }
    for source_class in &module.classes {
        let mut c = source_class.clone();
        if native_specialize {
            for field in &mut c.fields {
                if let Some(value) = &mut field.value {
                    rewrite_expr(
                        value,
                        &symbols,
                        &generic_functions,
                        &generic_methods,
                        &class_bases,
                    )?;
                }
            }
            for method in &mut c.methods {
                if method.generic_params.is_empty() {
                    rewrite_stmts(
                        &mut method.typed_body,
                        &symbols,
                        &generic_functions,
                        &generic_methods,
                        &class_bases,
                    )?;
                }
            }
        }
        let mut members = Vec::new();
        for f in &c.static_fields {
            members.push(ClassMember::Field(VarDecl {
                name: f.name.clone(),
                ty: Some(ast_type(&f.ty)),
                mutable: f.mutable,
                value: f.value.as_ref().map(expr),
                is_static: true,
            }));
        }
        for f in &c.fields {
            members.push(ClassMember::Field(VarDecl {
                name: f.name.clone(),
                ty: Some(ast_type(&f.ty)),
                mutable: f.mutable,
                value: f.value.as_ref().map(expr),
                is_static: false,
            }));
        }
        for m in c
            .methods
            .iter()
            .filter(|m| !native_specialize || m.generic_params.is_empty())
        {
            members.push(ClassMember::Method(function(m)));
        }
        items.push(Item::Class(Class {
            name: c.name.clone(),
            type_params: c.generic_params.clone(),
            base: c.base.as_ref().map(|n| TypeExpr::Named(n.clone())),
            members,
            decorators: c.decorators.clone(),
        }));
    }
    for g in &module.globals {
        items.push(Item::Statement(Stmt::Var(VarDecl {
            name: g.name.clone(),
            ty: Some(ast_type(&g.ty)),
            mutable: g.mutable,
            value: g.value.as_ref().map(expr),
            is_static: false,
        })));
    }
    Ok(Module { items })
}

/// Concrete native specialization request. The key is structural, so two call
/// sites with the same concrete arguments share one emitted machine function.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct SpecializationKey {
    pub function: String,
    pub arguments: Vec<Type>,
}
#[derive(Clone, Debug)]
pub struct SpecializedFunction {
    pub key: SpecializationKey,
    pub instance: GenericInstance,
    pub symbol: String,
    pub depth: usize,
    pub lowered: TypedFunction,
}
#[derive(Clone, Debug)]
pub struct SpecializationWorklist {
    pending: std::collections::VecDeque<SpecializedFunction>,
    seen: std::collections::HashSet<SpecializationKey>,
    pub max_depth: usize,
    /// Direct base-class edges for subclass-aware generic instantiation.
    pub class_bases: HashMap<String, String>,
}
impl Default for SpecializationWorklist {
    fn default() -> Self {
        Self {
            pending: Default::default(),
            seen: Default::default(),
            max_depth: 64,
            class_bases: HashMap::new(),
        }
    }
}
impl SpecializationWorklist {
    pub fn enqueue(
        &mut self,
        function: &TypedFunction,
        arguments: Vec<Type>,
        depth: usize,
    ) -> Result<bool, String> {
        if depth > self.max_depth {
            return Err(format!(
                "generic specialization depth exceeded for '{}' (limit {})",
                function.name, self.max_depth
            ));
        }
        let mut unifier = Unifier::with_bases(&self.class_bases);
        let instance = instantiate_generic(function, &arguments, &mut unifier)?;
        let key = SpecializationKey {
            function: function.name.clone(),
            arguments: instance.type_arguments.clone(),
        };
        if self.seen.contains(&key) {
            return Ok(false);
        }
        let symbol = specialization_symbol(&key);
        let lowered = specialize_typed_function(function, &key.arguments)?;
        self.seen.insert(key.clone());
        self.pending.push_back(SpecializedFunction {
            key,
            instance,
            symbol,
            depth,
            lowered,
        });
        Ok(true)
    }
    pub fn pop(&mut self) -> Option<SpecializedFunction> {
        self.pending.pop_front()
    }
    pub fn contains(&self, key: &SpecializationKey) -> bool {
        self.seen.contains(key)
    }
    pub fn len(&self) -> usize {
        self.pending.len()
    }
    pub fn is_empty(&self) -> bool {
        self.pending.is_empty()
    }
}
/// Discover and specialize every statically-resolvable generic call reachable
/// from module functions. The worklist recursively scans each concrete body,
/// deduplicates equivalent instantiations and rejects unbounded type growth.
pub fn discover_native_specializations(
    module: &TypedModule,
) -> Result<Vec<SpecializedFunction>, String> {
    fn expr(
        e: &TypedExpr,
        functions: &HashMap<String, TypedFunction>,
        methods: &HashMap<(String, String), TypedFunction>,
        work: &mut SpecializationWorklist,
        depth: usize,
    ) -> Result<(), String> {
        match &e.kind {
            TypedExprKind::Call { callee, args } => {
                if let TypedExprKind::Name(name) = &callee.kind {
                    if let Some(f) = functions.get(name) {
                        if !f.generic_params.is_empty() {
                            let actual = args.iter().map(|x| x.ty.clone()).collect();
                            work.enqueue(f, actual, depth)?;
                        }
                    }
                } else if let TypedExprKind::Member { object, name } = &callee.kind {
                    if let Type::Class(class_name) = &object.ty {
                        if let Some(method) = methods.get(&(class_name.clone(), name.clone())) {
                            if !method.generic_params.is_empty() {
                                let mut actual = Vec::with_capacity(args.len() + 1);
                                actual.push(object.ty.clone());
                                actual.extend(args.iter().map(|x| x.ty.clone()));
                                // Method specializations have a class-qualified identity, so
                                // methods with equal names on different classes never collide.
                                let mut template = method.clone();
                                template.name = format!("{}::{}", class_name, name);
                                work.enqueue(&template, actual, depth)?;
                            }
                        }
                    }
                }
                expr(callee, functions, methods, work, depth)?;
                for a in args {
                    expr(a, functions, methods, work, depth)?;
                }
            }
            TypedExprKind::List(xs) => {
                for x in xs {
                    expr(x, functions, methods, work, depth)?
                }
            }
            TypedExprKind::Map(xs) => {
                for (k, v) in xs {
                    expr(k, functions, methods, work, depth)?;
                    expr(v, functions, methods, work, depth)?
                }
            }
            TypedExprKind::Unary { value, .. } => expr(value, functions, methods, work, depth)?,
            TypedExprKind::Binary { left, right, .. } => {
                expr(left, functions, methods, work, depth)?;
                expr(right, functions, methods, work, depth)?
            }
            TypedExprKind::Member { object, .. } => expr(object, functions, methods, work, depth)?,
            TypedExprKind::Index { object, index } => {
                expr(object, functions, methods, work, depth)?;
                expr(index, functions, methods, work, depth)?
            }
            TypedExprKind::Range { start, end, .. } => {
                expr(start, functions, methods, work, depth)?;
                expr(end, functions, methods, work, depth)?
            }
            TypedExprKind::Assign { target, value, .. } => {
                expr(target, functions, methods, work, depth)?;
                expr(value, functions, methods, work, depth)?
            }
            TypedExprKind::Await(value) => expr(value, functions, methods, work, depth)?,
            TypedExprKind::Ternary {
                then_expr,
                condition,
                else_expr,
            } => {
                expr(then_expr, functions, methods, work, depth)?;
                expr(condition, functions, methods, work, depth)?;
                expr(else_expr, functions, methods, work, depth)?;
            }
            TypedExprKind::Literal(_) | TypedExprKind::Name(_) => {}
        }
        Ok(())
    }
    fn stmts(
        xs: &[TypedStmt],
        functions: &HashMap<String, TypedFunction>,
        methods: &HashMap<(String, String), TypedFunction>,
        work: &mut SpecializationWorklist,
        depth: usize,
    ) -> Result<(), String> {
        for s in xs {
            match s {
                TypedStmt::Var { value, .. } => {
                    if let Some(e) = value {
                        expr(e, functions, methods, work, depth)?
                    }
                }
                TypedStmt::Expr(e) => expr(e, functions, methods, work, depth)?,
                TypedStmt::Return(e) => {
                    if let Some(e) = e {
                        expr(e, functions, methods, work, depth)?
                    }
                }
                TypedStmt::If {
                    condition,
                    then_body,
                    else_body,
                } => {
                    expr(condition, functions, methods, work, depth)?;
                    stmts(then_body, functions, methods, work, depth)?;
                    stmts(else_body, functions, methods, work, depth)?
                }
                TypedStmt::While { condition, body } => {
                    expr(condition, functions, methods, work, depth)?;
                    stmts(body, functions, methods, work, depth)?
                }
                TypedStmt::For { iterable, body, .. } => {
                    expr(iterable, functions, methods, work, depth)?;
                    stmts(body, functions, methods, work, depth)?
                }
                TypedStmt::Block(body) => stmts(body, functions, methods, work, depth)?,
                TypedStmt::Try {
                    body,
                    handlers,
                    else_body,
                    finally_body,
                } => {
                    stmts(body, functions, methods, work, depth)?;
                    for h in handlers {
                        stmts(&h.body, functions, methods, work, depth)?;
                    }
                    stmts(else_body, functions, methods, work, depth)?;
                    stmts(finally_body, functions, methods, work, depth)?
                }
                TypedStmt::Raise(e) => {
                    if let Some(e) = e {
                        expr(e, functions, methods, work, depth)?
                    }
                }
                TypedStmt::Break | TypedStmt::Continue => {}
            }
        }
        Ok(())
    }
    let functions: HashMap<String, TypedFunction> = module
        .functions
        .iter()
        .cloned()
        .map(|f| (f.name.clone(), f))
        .collect();
    let methods: HashMap<(String, String), TypedFunction> = module
        .classes
        .iter()
        .flat_map(|c| {
            c.methods
                .iter()
                .cloned()
                .map(move |m| ((c.name.clone(), m.name.clone()), m))
        })
        .collect();
    let mut work = SpecializationWorklist::default();
    work.class_bases = class_bases_from_typed(module);
    for f in module
        .functions
        .iter()
        .filter(|f| f.generic_params.is_empty())
    {
        stmts(&f.typed_body, &functions, &methods, &mut work, 0)?;
    }
    for class in &module.classes {
        for method in class.methods.iter().filter(|m| m.generic_params.is_empty()) {
            stmts(&method.typed_body, &functions, &methods, &mut work, 0)?;
        }
        for field in &class.fields {
            if let Some(value) = &field.value {
                expr(value, &functions, &methods, &mut work, 0)?;
            }
        }
    }
    let mut output = Vec::new();
    while let Some(item) = work.pop() {
        stmts(
            &item.lowered.typed_body,
            &functions,
            &methods,
            &mut work,
            item.depth + 1,
        )?;
        output.push(item);
        if output.len() > 65_536 {
            return Err("generic specialization worklist exceeded 65536 concrete instances".into());
        }
    }
    Ok(output)
}

fn specialization_symbol(key: &SpecializationKey) -> String {
    // Stable FNV-1a over the canonical Debug representation; unlike DefaultHasher,
    // this symbol remains deterministic across process executions and toolchains.
    let canonical = format!("{}<{:?}>", key.function, key.arguments);
    let mut hash = 0xcbf29ce484222325u64;
    for byte in canonical.bytes() {
        hash ^= byte as u64;
        hash = hash.wrapping_mul(0x100000001b3);
    }
    let safe: String = key
        .function
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    format!("swpl_generic_{}_{}", safe, format_args!("{hash:016x}"))
}

#[cfg(test)]
mod native_hir_validation_tests {
    use super::*;
    #[test]
    fn rejects_unresolved_inference_variables_before_native_codegen() {
        let module = TypedModule {
            functions: vec![TypedFunction {
                name: "main".into(),
                generic_params: vec![],
                params: vec![],
                result: Type::Void,
                typed_body: vec![TypedStmt::Var {
                    name: "x".into(),
                    ty: Type::Var(9),
                    mutable: false,
                    value: None,
                }],
                is_async: false,
                is_static: false,
                is_classmethod: false,
                is_property: false,
                is_property_setter: false,
                is_abstract: false,
                decorators: vec![],
                defaults: vec![],
                default_exprs: vec![],
                static_class: None,
                original_name: None,
                ffi: None,
            }],
            classes: vec![],
            globals: vec![],
            diagnostics: vec![],
        };
        assert!(validate_native_hir(&module)
            .unwrap_err()
            .contains("unresolved inference variable ?9"));
    }
    #[test]
    fn rejects_semantic_diagnostics_before_native_codegen() {
        let module = TypedModule {
            functions: vec![TypedFunction {
                name: "main".into(),
                generic_params: vec![],
                params: vec![],
                result: Type::Void,
                typed_body: vec![],
                is_async: false,
                is_static: false,
                is_classmethod: false,
                is_property: false,
                is_property_setter: false,
                is_abstract: false,
                decorators: vec![],
                defaults: vec![],
                default_exprs: vec![],
                static_class: None,
                original_name: None,
                ffi: None,
            }],
            classes: vec![],
            globals: vec![],
            diagnostics: vec!["main: cannot unify Int with Str".into()],
        };
        let error = validate_native_hir(&module).unwrap_err();
        assert!(error.contains("1 semantic diagnostic"));
        assert!(error.contains("cannot unify Int with Str"));
    }

    #[test]
    fn permits_generic_templates_but_rejects_duplicate_typed_symbols() {
        let f = TypedFunction {
            name: "identity".into(),
            generic_params: vec!["T".into()],
            params: vec![("x".into(), Type::Class("T".into()))],
            result: Type::Class("T".into()),
            typed_body: vec![],
            is_async: false,
            is_static: false,
            is_classmethod: false,
            is_property: false,
            is_property_setter: false,
            is_abstract: false,
            decorators: vec![],
            defaults: vec![],
            default_exprs: vec![],
            static_class: None,
            original_name: None,
            ffi: None,
        };
        let ok = TypedModule {
            functions: vec![f.clone()],
            classes: vec![],
            globals: vec![],
            diagnostics: vec![],
        };
        assert!(validate_native_hir(&ok).is_ok());
        let duplicate = TypedModule {
            functions: vec![f.clone(), f],
            classes: vec![],
            globals: vec![],
            diagnostics: vec![],
        };
        assert!(validate_native_hir(&duplicate)
            .unwrap_err()
            .contains("duplicate typed function"));
    }
}

#[cfg(test)]
mod specialization_tests {
    use super::*;
    #[test]
    fn lowering_populates_typed_function_bodies_from_source_ast() {
        let source =
            "fn add(a: int, b: int) -> int { return a + b; } fn main() { let value = add(1, 2); }";
        let ast = crate::parser::Parser::new(crate::lexer::Lexer::new(source).tokenize().unwrap())
            .parse_module()
            .unwrap();
        let typed = lower(&ast);
        assert!(typed.diagnostics.is_empty(), "{:?}", typed.diagnostics);
        let add = typed.functions.iter().find(|f| f.name == "add").unwrap();
        assert!(
            !add.typed_body.is_empty(),
            "source function body was not lowered into typed HIR"
        );
        let main = typed.functions.iter().find(|f| f.name == "main").unwrap();
        assert!(
            !main.typed_body.is_empty(),
            "main body was not lowered into typed HIR"
        );
    }

    #[test]
    fn range_loop_iterable_has_a_concrete_range_type_in_typed_hir() {
        let source = "fn main() { for i in range(0, 3) { print(i); } }";
        let ast = crate::parser::Parser::new(crate::lexer::Lexer::new(source).tokenize().unwrap())
            .parse_module()
            .unwrap();
        let typed = lower(&ast);
        assert!(typed.diagnostics.is_empty(), "{:?}", typed.diagnostics);
        let main = typed.functions.iter().find(|f| f.name == "main").unwrap();
        match &main.typed_body[0] {
            TypedStmt::For { iterable, .. } => {
                assert_eq!(iterable.ty, Type::Range(Box::new(Type::Int)));
            }
            other => panic!("expected for-loop in typed HIR, got {:?}", other),
        }
    }

    #[test]
    fn global_initializers_are_reinferred_against_complete_module_signatures() {
        let source =
            "fn answer() -> int { return 42; } let cached = answer(); fn main() { print(cached); }";
        let tokens = crate::lexer::Lexer::new(source).tokenize().unwrap();
        let ast = crate::parser::Parser::new(tokens).parse_module().unwrap();
        let typed = lower(&ast);
        assert!(typed.diagnostics.is_empty(), "{:?}", typed.diagnostics);
        let global = typed.globals.iter().find(|g| g.name == "cached").unwrap();
        assert_eq!(global.ty, Type::Int);
        let value = global
            .value
            .as_ref()
            .expect("global initializer must be retained in HIR");
        assert_eq!(value.ty, Type::Int);
        assert!(matches!(&value.kind, TypedExprKind::Call { callee, .. }
            if matches!(&callee.kind, TypedExprKind::Name(name) if name == "answer")));
    }

    #[test]
    fn class_field_initializers_are_reinferred_against_complete_module_signatures() {
        let source = "fn answer() -> int { return 42; } class Config { var cached = answer(); } fn main() {}";
        let tokens = crate::lexer::Lexer::new(source).tokenize().unwrap();
        let ast = crate::parser::Parser::new(tokens).parse_module().unwrap();
        let typed = lower(&ast);
        assert!(typed.diagnostics.is_empty(), "{:?}", typed.diagnostics);
        let class = typed
            .classes
            .iter()
            .find(|class| class.name == "Config")
            .unwrap();
        let field = class
            .fields
            .iter()
            .find(|field| field.name == "cached")
            .unwrap();
        assert_eq!(field.ty, Type::Int);
        let value = field
            .value
            .as_ref()
            .expect("class field initializer must be retained in HIR");
        assert_eq!(value.ty, Type::Int);
        assert!(matches!(&value.kind, TypedExprKind::Call { callee, .. }
            if matches!(&callee.kind, TypedExprKind::Name(name) if name == "answer")));
    }

    #[test]
    fn class_field_initializer_inference_errors_are_preserved() {
        let source = r#"class Config { var cached = 1 + "invalid"; } fn main() {}"#;
        let tokens = crate::lexer::Lexer::new(source).tokenize().unwrap();
        let ast = crate::parser::Parser::new(tokens).parse_module().unwrap();
        let typed = lower(&ast);
        assert!(
            typed
                .diagnostics
                .iter()
                .any(|message| message.contains("Config.cached field initializer")),
            "field initializer inference error was lost: {:?}",
            typed.diagnostics
        );
    }

    #[test]
    fn specialization_worklist_deduplicates_concrete_instances() {
        let f = TypedFunction {
            name: "identity".into(),
            generic_params: vec!["T".into()],
            params: vec![("value".into(), Type::Class("T".into()))],
            result: Type::Class("T".into()),
            typed_body: vec![],
            is_async: false,
            is_static: false,
            is_classmethod: false,
            is_property: false,
            is_property_setter: false,
            is_abstract: false,
            decorators: vec![],
            defaults: vec![],
            default_exprs: vec![],
            static_class: None,
            original_name: None,
            ffi: None,
        };
        let mut w = SpecializationWorklist::default();
        assert!(w.enqueue(&f, vec![Type::Int], 0).unwrap());
        assert!(!w.enqueue(&f, vec![Type::Int], 0).unwrap());
        assert_eq!(w.len(), 1);
        let item = w.pop().unwrap();
        assert_eq!(item.instance.result, Type::Int);
        assert!(item.symbol.starts_with("swpl_generic_identity_"));
    }
    #[test]
    fn specialization_depth_is_bounded() {
        let f = TypedFunction {
            name: "id".into(),
            generic_params: vec![],
            params: vec![],
            result: Type::Void,
            typed_body: vec![],
            is_async: false,
            is_static: false,
            is_classmethod: false,
            is_property: false,
            is_property_setter: false,
            is_abstract: false,
            decorators: vec![],
            defaults: vec![],
            default_exprs: vec![],
            static_class: None,
            original_name: None,
            ffi: None,
        };
        let mut w = SpecializationWorklist::default();
        w.max_depth = 2;
        assert!(w.enqueue(&f, vec![], 3).is_err());
    }
    #[test]
    fn discovers_concrete_instances_from_real_generic_calls() {
        let source = std::fs::read_to_string(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../examples/generic_smoke.swpl"
        ))
        .unwrap();
        let tokens = crate::lexer::Lexer::new(&source).tokenize().unwrap();
        let ast = crate::parser::Parser::new(tokens).parse_module().unwrap();
        let typed = lower(&ast);
        assert!(typed.diagnostics.is_empty(), "{:?}", typed.diagnostics);
        let instances = discover_native_specializations(&typed).unwrap();
        assert_eq!(instances.len(), 2);
        assert!(instances.iter().any(|x| x.instance.result == Type::Int));
        assert!(instances.iter().any(|x| x.instance.result == Type::Str));
        assert!(instances
            .iter()
            .all(|x| x.lowered.generic_params.is_empty()));
    }
    #[test]
    fn native_materialization_emits_and_retargets_concrete_generic_functions() {
        let source = std::fs::read_to_string(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../examples/generic_smoke.swpl"
        ))
        .unwrap();
        let ast = crate::parser::Parser::new(crate::lexer::Lexer::new(&source).tokenize().unwrap())
            .parse_module()
            .unwrap();
        let typed = lower(&ast);
        let native = materialize_native_ast(&typed).unwrap();
        let names: Vec<String> = native
            .items
            .iter()
            .filter_map(|item| {
                if let Item::Function(f) = item {
                    Some(f.name.clone())
                } else {
                    None
                }
            })
            .collect();
        assert!(!names.iter().any(|n| n == "identity"));
        assert_eq!(
            names
                .iter()
                .filter(|n| n.starts_with("swpl_generic_identity_"))
                .count(),
            2
        );
        let main = native
            .items
            .iter()
            .find_map(|item| {
                if let Item::Function(f) = item {
                    if f.name == "main" {
                        Some(f)
                    } else {
                        None
                    }
                } else {
                    None
                }
            })
            .unwrap();
        let rendered = format!("{:?}", main.body);
        assert!(rendered.contains("swpl_generic_identity_"));
    }
    #[test]
    fn specialization_uses_inferred_generic_type_not_first_value_argument() {
        let source="fn pick<T>(prefix: int, value: T) -> T { return value; } fn main() { let a = pick(1, \"first\"); let b = pick(2, \"second\"); print(a); }";
        let ast = crate::parser::Parser::new(crate::lexer::Lexer::new(source).tokenize().unwrap())
            .parse_module()
            .unwrap();
        let typed = lower(&ast);
        assert!(typed.diagnostics.is_empty(), "{:?}", typed.diagnostics);
        let instances = discover_native_specializations(&typed).unwrap();
        assert_eq!(instances.len(), 1);
        assert_eq!(instances[0].key.arguments, vec![Type::Str]);
        assert_eq!(instances[0].lowered.params[1].1, Type::Str);
        let native = materialize_native_ast(&typed).unwrap();
        let rendered = format!("{:?}", native.items);
        assert!(rendered.contains("swpl_generic_pick_"));
        assert!(!rendered.contains("Function { name: \"pick\""));
    }
    #[test]
    fn generic_instances_discover_transitive_calls_after_substitution() {
        let source="fn inner<T>(x: T) -> T { return x; } fn outer<U>(x: U) -> U { return inner(x); } fn main() { let value = outer(42); print(value); }";
        let ast = crate::parser::Parser::new(crate::lexer::Lexer::new(source).tokenize().unwrap())
            .parse_module()
            .unwrap();
        let typed = lower(&ast);
        assert!(typed.diagnostics.is_empty(), "{:?}", typed.diagnostics);
        let instances = discover_native_specializations(&typed).unwrap();
        assert_eq!(instances.len(), 2);
        assert!(instances.iter().all(|x| x.key.arguments == vec![Type::Int]));
        let native = materialize_native_ast(&typed).unwrap();
        let rendered = format!("{:?}", native.items);
        assert!(rendered.contains("swpl_generic_inner_"));
        assert!(rendered.contains("swpl_generic_outer_"));
    }
    #[test]
    fn generic_calls_inside_class_methods_are_specialized() {
        let source="fn identity<T>(value: T) -> T { return value; } class Label { fn text(self) -> str { return identity(\"native\"); } } fn main() { let item = Label(); print(item.text()); }";
        let ast = crate::parser::Parser::new(crate::lexer::Lexer::new(source).tokenize().unwrap())
            .parse_module()
            .unwrap();
        let typed = lower(&ast);
        assert!(typed.diagnostics.is_empty(), "{:?}", typed.diagnostics);
        let instances = discover_native_specializations(&typed).unwrap();
        assert_eq!(instances.len(), 1);
        let native = materialize_native_ast(&typed).unwrap();
        let rendered = format!("{:?}", native.items);
        assert!(rendered.contains("swpl_generic_identity_"));
    }
    #[test]
    fn generic_method_call_inference_resolves_concrete_result_type() {
        let source="class Box { fn echo<T>(self, value: T) -> T { return value; } } fn main() { let item = Box(); let result = item.echo(42); print(result); }";
        let ast = crate::parser::Parser::new(crate::lexer::Lexer::new(source).tokenize().unwrap())
            .parse_module()
            .unwrap();
        let typed = lower(&ast);
        assert!(typed.diagnostics.is_empty(), "{:?}", typed.diagnostics);
        let main = typed.functions.iter().find(|f| f.name == "main").unwrap();
        match &main.typed_body[1] {
            TypedStmt::Var {
                ty,
                value: Some(TypedExpr { ty: call_ty, .. }),
                ..
            } => {
                assert_eq!(ty, &Type::Int);
                assert_eq!(call_ty, &Type::Int);
            }
            other => panic!("unexpected typed statement: {:?}", other),
        }
    }
    #[test]
    fn generic_class_methods_get_concrete_specializations_and_rewritten_receiver_calls() {
        let source="class Box { fn echo<T>(self, value: T) -> T { return value; } } fn main() { let item = Box(); let result = item.echo(42); print(result); }";
        let ast = crate::parser::Parser::new(crate::lexer::Lexer::new(source).tokenize().unwrap())
            .parse_module()
            .unwrap();
        let typed = lower(&ast);
        assert!(typed.diagnostics.is_empty(), "{:?}", typed.diagnostics);
        let instances = discover_native_specializations(&typed).unwrap();
        assert_eq!(instances.len(), 1);
        assert_eq!(instances[0].key.function, "Box::echo");
        assert_eq!(instances[0].key.arguments, vec![Type::Int]);
        assert_eq!(
            instances[0].instance.arguments,
            vec![Type::Class("Box".into()), Type::Int]
        );
        assert_eq!(instances[0].lowered.params.len(), 2);
        assert_eq!(instances[0].lowered.params[0].1, Type::Class("Box".into()));
        assert_eq!(instances[0].lowered.params[1].1, Type::Int);
        let native = materialize_native_ast(&typed).unwrap();
        let rendered = format!("{:?}", native.items);
        assert!(rendered.contains("swpl_generic_Box__echo_"));
        assert!(!rendered.contains("name: \"echo\", type_params: [\"T\"]"));
    }
    #[test]
    fn generic_specialization_substitutes_nested_collection_types() {
        let source="fn first<T>(items: List<T>) -> T { return items[0]; } fn main() { let value = first([11, 12]); print(value); }";
        let ast = crate::parser::Parser::new(crate::lexer::Lexer::new(source).tokenize().unwrap())
            .parse_module()
            .unwrap();
        let typed = lower(&ast);
        assert!(typed.diagnostics.is_empty(), "{:?}", typed.diagnostics);
        let instances = discover_native_specializations(&typed).unwrap();
        assert_eq!(instances.len(), 1);
        assert_eq!(instances[0].key.arguments, vec![Type::Int]);
        assert_eq!(
            instances[0].lowered.params[0].1,
            Type::List(Box::new(Type::Int))
        );
        assert_eq!(instances[0].lowered.result, Type::Int);
    }
}
