use crate::{ast::*, diagnostic::Diagnostic};
use std::collections::{HashMap, HashSet};

#[derive(Clone, Debug)]
pub struct MethodSlot {
    pub name: String,
    pub slot: usize,
    pub implementation_class: String,
}
#[derive(Clone, Debug)]
pub struct ClassInfo {
    pub base: Option<String>,
    /// Mutability of all inherited and declared fields.
    pub fields: HashMap<String, bool>,
    /// Declared field types, retained for native ABI/GC descriptor emission.
    pub field_types: HashMap<String, TypeExpr>,
    pub field_offsets: HashMap<String, usize>,
    /// Declaration-order field sequence; layout must never depend on HashMap iteration.
    pub field_order: Vec<String>,
    /// Payload-relative offsets of managed-object or registered native-container fields for precise tracing.
    pub pointer_offsets: Vec<usize>,
    /// Method name to stable vtable slot, including inherited methods.
    pub methods: HashMap<String, usize>,
    /// Declaration-order method sequence for stable vtable slot assignment.
    pub method_order: Vec<String>,
    pub vtable: Vec<MethodSlot>,
    pub instance_size: usize,
}
#[derive(Default, Clone, Debug)]
pub struct ClassModel {
    pub classes: HashMap<String, ClassInfo>,
}
impl ClassModel {
    pub fn build(m: &Module) -> Result<Self, Vec<Diagnostic>> {
        let mut model = Self::default();
        let mut errors = vec![];
        let mut declarations: HashMap<String, &Class> = HashMap::new();
        for item in &m.items {
            if let Item::Class(c) = item {
                if declarations.insert(c.name.clone(), c).is_some() {
                    errors.push(Diagnostic::error(format!(
                        "duplicate class declaration '{}'",
                        c.name
                    )));
                    continue;
                }
                let mut fields = HashMap::new();
                let mut field_types = HashMap::new();
                let mut field_order = Vec::new();
                let mut own_methods = HashMap::new();
                let mut method_order = Vec::new();
                for member in &c.members {
                    match member {
                        ClassMember::Field(v) => {
                            if v.is_static {
                                // Static fields live outside instance layout.
                                continue;
                            }
                            if fields.insert(v.name.clone(), v.mutable).is_some() {
                                errors.push(Diagnostic::error(format!(
                                    "duplicate field '{}.{}'",
                                    c.name, v.name
                                )));
                            }
                            field_types.insert(
                                v.name.clone(),
                                erase_generic_type_expr(
                                    &v.ty.clone().unwrap_or(TypeExpr::Named("any".into())),
                                    &c.type_params,
                                ),
                            );
                            field_order.push(v.name.clone());
                        }
                        ClassMember::Method(f) => {
                            if f.is_static || f.is_classmethod {
                                // Lifted to direct functions; no vtable slot.
                                continue;
                            }
                            if !f.type_params.is_empty() {
                                // Generic instance methods have no single
                                // native implementation symbol (only their
                                // concrete specializations exist, reached
                                // via the specialized call rewrite in
                                // codegen). No vtable slot: a vtable slot
                                // would emit a thunk that references the
                                // template symbol, which is never emitted.
                                continue;
                            }
                            let effective_name = if f.is_property_setter {
                                format!("__swpl_set_{}", f.name)
                            } else {
                                f.name.clone()
                            };
                            if own_methods.contains_key(&effective_name) {
                                if f.is_property_setter {
                                    errors.push(Diagnostic::error(format!(
                                        "duplicate property setter '{}.{}'",
                                        c.name, f.name
                                    )));
                                }
                                // Same-name overloads: only the canonical
                                // (first) declaration owns the vtable slot;
                                // the rest are lifted by typed HIR lowering.
                                continue;
                            }
                            own_methods.insert(effective_name.clone(), 0usize);
                            method_order.push(effective_name);
                        }
                    }
                }
                let base = match c.base.as_ref() {
                    None => None,
                    Some(TypeExpr::Named(n)) => Some(n.clone()),
                    // Parameterized bases share the base's single erased
                    // (dynamic) implementation: layout and vtable are
                    // inherited unchanged, and type precision (which
                    // concrete argument was supplied) is enforced by the
                    // semantic checker, not by layout specialization.
                    Some(TypeExpr::Generic(n, _)) => Some(n.clone()),
                    Some(TypeExpr::Optional(_)) => {
                        errors.push(Diagnostic::error(format!(
                            "class '{}' has an invalid optional base type",
                            c.name
                        )));
                        None
                    }
                };
                model.classes.insert(
                    c.name.clone(),
                    ClassInfo {
                        base,
                        fields,
                        field_types,
                        field_offsets: HashMap::new(),
                        field_order,
                        pointer_offsets: vec![],
                        methods: own_methods,
                        method_order,
                        vtable: vec![],
                        instance_size: 0,
                    },
                );
            }
        }
        // Seed the builtin exception hierarchy as ordinary (empty) classes
        // so `class MyError(ValueError)` / `class Empty(Exception)` are
        // valid user classes, subclass queries see the full chain, and the
        // native class registry contains every catchable exception type.
        // A user declaration of the same name always wins.
        for (builtin_name, builtin_base) in crate::stdlib::BUILTIN_EXCEPTION_BASES {
            if declarations.contains_key(*builtin_name) {
                continue;
            }
            model
                .classes
                .entry(builtin_name.to_string())
                .or_insert_with(|| ClassInfo {
                    base: builtin_base.map(|b| b.to_string()),
                    fields: HashMap::new(),
                    field_types: HashMap::new(),
                    field_offsets: HashMap::new(),
                    field_order: Vec::new(),
                    pointer_offsets: vec![],
                    methods: HashMap::new(),
                    method_order: Vec::new(),
                    vtable: vec![],
                    instance_size: 0,
                });
        }
        for name in model.classes.keys() {
            let mut seen = HashSet::new();
            let mut cur = Some(name.as_str());
            while let Some(n) = cur {
                if !seen.insert(n.to_string()) {
                    errors.push(Diagnostic::error(format!(
                        "inheritance cycle at class '{}'",
                        n
                    )));
                    break;
                }
                cur = model.classes.get(n).and_then(|x| x.base.as_deref());
            }
        }
        for (name, info) in &model.classes {
            if let Some(base) = &info.base {
                if !model.classes.contains_key(base) {
                    errors.push(Diagnostic::error(format!(
                        "class '{}' extends unknown class '{}'",
                        name, base
                    )));
                }
            }
        }
        // Overrides must preserve the complete declared call contract. Silently
        // accepting a different signature would make static calls and vtable
        // dispatch disagree about the ABI.
        for (name, info) in &model.classes {
            let Some(decl) = declarations.get(name) else {
                continue;
            };
            let mut ancestor = info.base.as_deref();
            while let Some(base_name) = ancestor {
                let Some(base_decl) = declarations.get(base_name) else {
                    break;
                };
                for member in &decl.members {
                    let ClassMember::Method(method) = member else {
                        continue;
                    };
                    // Constructors are exempt from the identical-signature
                    // rule: `ClassName(args)` is resolved against the
                    // concrete class's own `__init__` at the construction
                    // site (like Python), where arity is checked statically.
                    // Ordinary methods remain strictly signature-preserving
                    // so vtable dispatch through a base type stays ABI-safe.
                    if method.name == "__init__" {
                        continue;
                    }
                    if method.is_static
                        || method.is_classmethod
                        || method.is_property
                        || method.is_property_setter
                    {
                        continue;
                    }
                    let dup_in_child = decl
                        .members
                        .iter()
                        .filter(|m| matches!(m, ClassMember::Method(x) if x.name == method.name))
                        .count()
                        > 1;
                    if dup_in_child {
                        continue;
                    }
                    let inherited = base_decl.members.iter().find_map(|m| match m {
                        ClassMember::Method(candidate) if candidate.name == method.name => {
                            Some(candidate)
                        }
                        _ => None,
                    });
                    if let Some(parent_method) = inherited {
                        let dup_in_parent = base_decl
                            .members
                            .iter()
                            .filter(
                                |m| matches!(m, ClassMember::Method(x) if x.name == method.name),
                            )
                            .count()
                            > 1;
                        if parent_method.is_static
                            || parent_method.is_classmethod
                            || parent_method.is_property
                            || dup_in_parent
                        {
                            continue;
                        }
                        if !same_method_signature(method, parent_method) {
                            errors.push(Diagnostic::error(format!(
                                "method override '{}.{}' does not match inherited signature from '{}': parameter and return types must be identical",
                                name,method.name,base_name
                            )));
                        }
                        break;
                    }
                }
                ancestor = model.classes.get(base_name).and_then(|x| x.base.as_deref());
            }
        }
        if !errors.is_empty() {
            return Err(errors);
        }
        let names: Vec<String> = model.classes.keys().cloned().collect();
        let mut done = HashSet::new();
        for name in names {
            let _ = layout_class(
                &name,
                &mut model.classes,
                &mut done,
                &mut HashSet::new(),
                &mut errors,
            );
        }
        if errors.is_empty() {
            Ok(model)
        } else {
            Err(errors)
        }
    }

    /// Build the native class model from the already-validated Typed HIR.
    /// This keeps native object layout, field offsets and vtable slots tied to
    /// the typed representation instead of recomputing them from compatibility AST.
    pub fn from_typed_hir(module: &crate::typed_hir::TypedModule) -> Result<Self, String> {
        fn type_expr(ty: &crate::typed_hir::Type) -> TypeExpr {
            use crate::typed_hir::Type as T;
            match ty {
                T::Int => TypeExpr::Named("int".into()),
                T::Float => TypeExpr::Named("float".into()),
                T::Bool => TypeExpr::Named("bool".into()),
                T::Str => TypeExpr::Named("str".into()),
                T::Ptr => TypeExpr::Named("ptr".into()),
                T::Void => TypeExpr::Named("void".into()),
                T::None => TypeExpr::Named("None".into()),
                T::Any | T::Var(_) => TypeExpr::Named("any".into()),
                T::Class(name) => TypeExpr::Named(name.clone()),
                T::List(inner) => TypeExpr::Generic("List".into(), vec![type_expr(inner)]),
                T::Map(key, value) => {
                    TypeExpr::Generic("Map".into(), vec![type_expr(key), type_expr(value)])
                }
                T::Range(inner) => TypeExpr::Generic("Range".into(), vec![type_expr(inner)]),
                T::Optional(inner) => TypeExpr::Optional(Box::new(type_expr(inner))),
                T::Applied(name, args) => {
                    TypeExpr::Generic(name.clone(), args.iter().map(type_expr).collect())
                }
                T::Function(_, _) => TypeExpr::Named("any".into()),
            }
        }
        fn visit(
            name: &str,
            source: &HashMap<String, &crate::typed_hir::TypedClass>,
            built: &mut HashMap<String, ClassInfo>,
            active: &mut HashSet<String>,
        ) -> Result<ClassInfo, String> {
            if let Some(info) = built.get(name) {
                return Ok(info.clone());
            }
            if !active.insert(name.to_string()) {
                return Err(format!("inheritance cycle at class '{name}' in Typed HIR"));
            }
            let Some(class) = source.get(name) else {
                // Builtin exception classes have no Typed HIR declaration;
                // synthesise their (empty) layout from the builtin
                // hierarchy so user subclasses of ValueError/Exception/...
                // resolve through the same machinery as declared classes.
                if let Some(base) = crate::stdlib::builtin_exception_base(name) {
                    let mut info = match base {
                        Some(b) => visit(b, source, built, active)?,
                        None => ClassInfo {
                            base: None,
                            fields: HashMap::new(),
                            field_types: HashMap::new(),
                            field_offsets: HashMap::new(),
                            field_order: Vec::new(),
                            pointer_offsets: Vec::new(),
                            methods: HashMap::new(),
                            method_order: Vec::new(),
                            vtable: Vec::new(),
                            instance_size: 0,
                        },
                    };
                    info.base = base.map(|b| b.to_string());
                    info.instance_size = 0;
                    active.remove(name);
                    built.insert(name.to_string(), info.clone());
                    return Ok(info);
                }
                return Err(format!("unknown Typed HIR base class '{name}'"));
            };
            let mut info = if let Some(base) = class.base.as_deref() {
                visit(base, source, built, active)?
            } else {
                ClassInfo {
                    base: None,
                    fields: HashMap::new(),
                    field_types: HashMap::new(),
                    field_offsets: HashMap::new(),
                    field_order: Vec::new(),
                    pointer_offsets: Vec::new(),
                    methods: HashMap::new(),
                    method_order: Vec::new(),
                    vtable: Vec::new(),
                    instance_size: 0,
                }
            };
            info.base = class.base.clone();
            for field in &class.fields {
                let offset = *class.field_offsets.get(&field.name).ok_or_else(|| {
                    format!(
                        "Typed HIR has no layout offset for '{}.{}'",
                        name, field.name
                    )
                })?;
                if info
                    .field_offsets
                    .insert(field.name.clone(), offset)
                    .is_some()
                {
                    return Err(format!(
                        "duplicate inherited field '{}.{}' in Typed HIR layout",
                        name, field.name
                    ));
                }
                let ty = erase_generic_type_expr(&type_expr(&field.ty), &class.generic_params);
                if is_pointer_type(&ty) {
                    info.pointer_offsets.push(offset);
                }
                info.field_types.insert(field.name.clone(), ty);
                info.fields.insert(field.name.clone(), field.mutable);
                info.field_order.push(field.name.clone());
            }
            let field_offsets = &info.field_offsets;
            info.field_order
                .sort_by_key(|field| field_offsets.get(field).copied().unwrap_or(usize::MAX));
            info.pointer_offsets.sort_unstable();
            info.pointer_offsets.dedup();
            info.methods = class.method_slots.clone();
            info.method_order = class
                .method_slots
                .iter()
                .map(|(method, slot)| (slot, method))
                .collect::<Vec<_>>()
                .into_iter()
                .map(|(_, method)| method.clone())
                .collect();
            let method_slots = &class.method_slots;
            info.method_order
                .sort_by_key(|method| method_slots.get(method).copied().unwrap_or(usize::MAX));
            info.vtable = class
                .vtable
                .iter()
                .map(|slot| MethodSlot {
                    name: slot.name.clone(),
                    slot: slot.slot,
                    implementation_class: slot.implementation_class.clone(),
                })
                .collect();
            info.instance_size = class.instance_size;
            let mut offsets: Vec<usize> = info.field_offsets.values().copied().collect();
            offsets.sort_unstable();
            let offsets_are_valid = offsets.windows(2).all(|pair| pair[0] != pair[1])
                && offsets
                    .iter()
                    .all(|offset| offset % 8 == 0 && *offset < class.instance_size)
                && class.instance_size % 8 == 0;
            let slots_are_valid = info
                .vtable
                .iter()
                .enumerate()
                .all(|(index, slot)| slot.slot == index)
                && info.vtable.len() == class.method_slots.len()
                && class
                    .method_slots
                    .values()
                    .copied()
                    .collect::<HashSet<_>>()
                    .len()
                    == class.method_slots.len();
            if info.field_offsets.len() != class.field_offsets.len()
                || !offsets_are_valid
                || !slots_are_valid
            {
                return Err(format!(
                    "inconsistent Typed HIR layout metadata for class '{name}'"
                ));
            }
            active.remove(name);
            built.insert(name.to_string(), info.clone());
            Ok(info)
        }

        let source: HashMap<String, &crate::typed_hir::TypedClass> = module
            .classes
            .iter()
            .map(|class| (class.name.clone(), class))
            .collect();
        let mut model = Self::default();
        let mut built = HashMap::new();
        for name in source.keys() {
            let info = visit(name, &source, &mut built, &mut HashSet::new())?;
            model.classes.insert(name.clone(), info);
        }
        // Builtin exception bases were synthesised into `built` while
        // resolving user subclasses; they must also appear in the model
        // itself so native registration links `MyError -> ValueError ->
        // Exception -> BaseException` with real base ids (instead of 0).
        for (name, info) in built {
            if crate::stdlib::is_exception_type(&name) {
                model.classes.entry(name).or_insert(info);
            }
        }
        Ok(model)
    }

    pub fn is_subclass(&self, child: &str, parent: &str) -> bool {
        let mut cur = Some(child);
        let mut guard = HashSet::new();
        while let Some(n) = cur {
            if n == parent {
                return true;
            }
            if !guard.insert(n) {
                return false;
            }
            cur = self.classes.get(n).and_then(|x| x.base.as_deref());
        }
        false
    }
    #[allow(dead_code)]
    pub fn resolve_method(&self, class: &str, method: &str) -> Option<(String, usize)> {
        let info = self.classes.get(class)?;
        let slot = *info.methods.get(method)?;
        let entry = info.vtable.get(slot)?;
        Some((entry.implementation_class.clone(), slot))
    }
}
fn same_type(a: &Option<TypeExpr>, b: &Option<TypeExpr>) -> bool {
    fn eq_type(a: &TypeExpr, b: &TypeExpr) -> bool {
        match (a, b) {
            (TypeExpr::Named(x), TypeExpr::Named(y)) => x == y,
            (TypeExpr::Generic(x, xa), TypeExpr::Generic(y, ya)) => {
                x == y && xa.len() == ya.len() && xa.iter().zip(ya).all(|(l, r)| eq_type(l, r))
            }
            (TypeExpr::Optional(x), TypeExpr::Optional(y)) => eq_type(x, y),
            _ => false,
        }
    }
    match (a, b) {
        (None, None) => true,
        (Some(x), Some(y)) => eq_type(x, y),
        _ => false,
    }
}
fn same_method_signature(a: &Function, b: &Function) -> bool {
    // The receiver is supplied by member dispatch and is not part of the
    // externally visible method contract. Its concrete class necessarily
    // differs between a base implementation and an overriding implementation.
    let a_params = if a.params.first().map(|p| p.name.as_str()) == Some("self") {
        &a.params[1..]
    } else {
        &a.params[..]
    };
    let b_params = if b.params.first().map(|p| p.name.as_str()) == Some("self") {
        &b.params[1..]
    } else {
        &b.params[..]
    };
    a.type_params == b.type_params
        && a_params.len() == b_params.len()
        && a_params
            .iter()
            .zip(b_params)
            .all(|(x, y)| compatible_override_type(&x.ty, &y.ty))
        && compatible_override_type(&a.return_type, &b.return_type)
}

/// An omitted annotation is `Any` in the language type system. Treat it as
/// compatible here, while keeping two explicitly declared concrete types
/// invariant until variance rules are implemented consistently in HIR/ABI.
fn compatible_override_type(a: &Option<TypeExpr>, b: &Option<TypeExpr>) -> bool {
    match (a, b) {
        (None, _) | (_, None) => true,
        (Some(TypeExpr::Named(a)), Some(TypeExpr::Named(b))) if a == "any" || b == "any" => true,
        _ => same_type(a, b),
    }
}
/// Erase a class's generic parameters to `any` in a field type: the
/// native layout stores boxed dynamic values in those slots, and
/// `any` (like the placeholder name) is a pointer slot for GC tracing.
fn erase_generic_type_expr(t: &TypeExpr, params: &[String]) -> TypeExpr {
    match t {
        TypeExpr::Named(n) if params.iter().any(|p| p == n) => TypeExpr::Named("any".into()),
        TypeExpr::Named(_) => t.clone(),
        TypeExpr::Generic(n, args) => TypeExpr::Generic(
            n.clone(),
            args.iter()
                .map(|a| erase_generic_type_expr(a, params))
                .collect(),
        ),
        TypeExpr::Optional(inner) => {
            TypeExpr::Optional(Box::new(erase_generic_type_expr(inner, params)))
        }
    }
}
fn is_pointer_type(t: &TypeExpr) -> bool {
    match t {
        TypeExpr::Named(n) => !matches!(
            n.as_str(),
            "int" | "float" | "bool" | "str" | "string" | "void" | "None" | "none"
        ),
        TypeExpr::Generic(n, _) => !matches!(n.as_str(), "Range" | "range"),
        TypeExpr::Optional(inner) => is_pointer_type(inner),
    }
}
fn layout_class(
    name: &str,
    classes: &mut HashMap<String, ClassInfo>,
    done: &mut HashSet<String>,
    active: &mut HashSet<String>,
    errors: &mut Vec<Diagnostic>,
) -> Option<()> {
    if done.contains(name) {
        return Some(());
    }
    if !active.insert(name.to_string()) {
        return None;
    }
    let base = classes.get(name)?.base.clone();
    let mut fields = HashMap::new();
    let mut field_types = HashMap::new();
    let mut field_offsets = HashMap::new();
    let mut field_order = Vec::new();
    let mut pointer_offsets = Vec::new();
    let mut methods = HashMap::new();
    let mut method_order = Vec::new();
    let mut vtable = Vec::new();
    let mut size = 0usize;
    if let Some(b) = base.as_deref() {
        layout_class(b, classes, done, active, errors)?;
        let parent = classes.get(b)?.clone();
        fields = parent.fields;
        field_types = parent.field_types;
        field_offsets = parent.field_offsets;
        field_order = parent.field_order;
        pointer_offsets = parent.pointer_offsets;
        methods = parent.methods;
        method_order = parent.method_order;
        vtable = parent.vtable;
        size = parent.instance_size;
    }
    let own = classes.get(name)?.clone();
    for field in &own.field_order {
        let mutable = own.fields.get(field).copied().unwrap_or(false);
        if fields.contains_key(field) {
            errors.push(Diagnostic::error(format!(
                "field '{}.{}' shadows an inherited field",
                name, field
            )));
            continue;
        }
        let ty = own
            .field_types
            .get(field)
            .cloned()
            .unwrap_or(TypeExpr::Named("any".into()));
        field_offsets.insert(field.clone(), size);
        if is_pointer_type(&ty) {
            pointer_offsets.push(size);
        }
        field_types.insert(field.clone(), ty);
        fields.insert(field.clone(), mutable);
        field_order.push(field.clone());
        size += 8;
    }
    for method in &own.method_order {
        if let Some(slot) = methods.get(method).copied() {
            vtable[slot] = MethodSlot {
                name: method.clone(),
                slot,
                implementation_class: name.to_string(),
            };
        } else {
            let slot = vtable.len();
            methods.insert(method.clone(), slot);
            method_order.push(method.clone());
            vtable.push(MethodSlot {
                name: method.clone(),
                slot,
                implementation_class: name.to_string(),
            });
        }
    }
    let info = classes.get_mut(name)?;
    info.fields = fields;
    info.field_types = field_types;
    info.field_offsets = field_offsets;
    info.field_order = field_order;
    info.pointer_offsets = pointer_offsets;
    info.methods = methods;
    info.method_order = method_order;
    info.vtable = vtable;
    info.instance_size = size;
    active.remove(name);
    done.insert(name.to_string());
    Some(())
}
