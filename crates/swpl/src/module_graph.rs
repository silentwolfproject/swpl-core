use crate::{
    ast::*, diagnostic::Diagnostic, lexer::Lexer, parser::Parser, resolver::ModuleResolver,
};
use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
};

/// Overload identity for same-file duplicate function names: type params plus
/// the declared parameter-type list. Two same-name functions are overloads
/// (allowed) only when this key differs; identical keys stay duplicates.
fn function_signature_key(f: &Function) -> String {
    format!(
        "{:?}|{}",
        f.type_params,
        f.params
            .iter()
            .map(|p| format!("{:?}", p.ty))
            .collect::<Vec<_>>()
            .join(",")
    )
}

#[allow(dead_code)]
#[derive(Clone, Debug)]
pub struct Export {
    pub name: String,
    pub kind: &'static str,
}
#[derive(Clone, Debug)]
pub struct LoadedModule {
    pub path: PathBuf,
    pub ast: Module,
    pub source: String,
    pub exports: HashMap<String, Export>,
}

/// Where a top-level name was defined, for collision diagnostics that must
/// name both origins instead of a bare "conflicts" message.
#[derive(Clone, Debug)]
struct Origin {
    kind: String,
    path: PathBuf,
}

fn collision_error(message: String, first: &Origin, second: &Origin, help: String) -> Diagnostic {
    Diagnostic::error(message)
        .with_note(format!(
            "first defined as {} in `{}`",
            first.kind,
            first.path.display()
        ))
        .with_note(format!(
            "also defined as {} in `{}`",
            second.kind,
            second.path.display()
        ))
        .with_help(help)
}

/// The flat (linked) name for a definition of `name` in `path`: usually the
/// name itself, but a unique internal name when several modules define the
/// same top-level name (the first defining module — or the root — keeps the
/// original name; the others are renamed so qualified and aliased access
/// stay unambiguous).
fn flat_symbol(
    rename_maps: &HashMap<PathBuf, HashMap<String, String>>,
    path: &Path,
    name: &str,
) -> String {
    rename_maps
        .get(path)
        .and_then(|m| m.get(name))
        .cloned()
        .unwrap_or_else(|| name.to_string())
}

/// export name -> flat symbol, for namespace (`mod.name`) rewriting.
fn build_namespace_map(
    loaded: &HashMap<PathBuf, LoadedModule>,
    resolver: &ModuleResolver,
    dep_path: &Path,
    rename_maps: &HashMap<PathBuf, HashMap<String, String>>,
) -> HashMap<String, String> {
    let mut map = HashMap::new();
    if let Some(dep) = loaded.get(dep_path) {
        for export_name in dep.exports.keys() {
            let mut seen = HashSet::new();
            let symbol = find_export_origin(loaded, resolver, dep_path, export_name, &mut seen)
                .map(|(def_path, def_name)| flat_symbol(rename_maps, &def_path, &def_name))
                .unwrap_or_else(|| export_name.clone());
            map.insert(export_name.clone(), symbol);
        }
    }
    map
}

/// Register qualified type spellings (`mod.Class`) for one importing module:
/// dotted prefix + exported class name -> flat (possibly collision-renamed)
/// class symbol. Applied per module (like `module_refs`) so two modules may
/// import different classes under the same qualified spelling.
fn register_qualified_type_refs(
    refs: &mut HashMap<PathBuf, HashMap<String, String>>,
    module_path: &Path,
    prefix: &str,
    exports: &HashMap<String, Export>,
    namespace_map: &HashMap<String, String>,
) {
    for (export_name, export) in exports {
        if export.kind == "class" {
            if let Some(flat) = namespace_map.get(export_name) {
                refs.entry(module_path.to_path_buf())
                    .or_default()
                    .insert(format!("{prefix}.{export_name}"), flat.clone());
            }
        }
    }
}

fn rename_help(name: &str, second_path: &Path) -> String {
    let stem = second_path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("module");
    format!(
        "rename one of the '{name}' definitions, or import one under a different name, e.g. `from {stem} import {name} as {name}_{stem}` or `import {stem}` and use the qualified `{stem}.{name}(...)`"
    )
}
pub struct ModuleGraph {
    resolver: ModuleResolver,
    loaded: HashMap<PathBuf, LoadedModule>,
    visiting: HashSet<PathBuf>,
    partial_exports: HashMap<PathBuf, HashMap<String, Export>>,
    order: Vec<PathBuf>,
}
impl ModuleGraph {
    pub fn new(project: impl Into<PathBuf>, stdlib: impl Into<PathBuf>) -> Self {
        Self {
            resolver: ModuleResolver::new(project, stdlib),
            loaded: HashMap::new(),
            visiting: HashSet::new(),
            partial_exports: HashMap::new(),
            order: Vec::new(),
        }
    }
    pub fn load_root(&mut self, path: &Path) -> Result<(), Vec<Diagnostic>> {
        self.visit(path).map(|_| ())
    }
    fn visit(&mut self, path: &Path) -> Result<HashMap<String, Export>, Vec<Diagnostic>> {
        let canonical = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
        if let Some(m) = self.loaded.get(&canonical) {
            return Ok(m.exports.clone());
        }
        if !self.visiting.insert(canonical.clone()) {
            // Cyclic / self imports (e.g. a package `__init__.swpl` importing
            // its own submodule, or `from . import sub` inside `__init__`):
            // return the exports known so far instead of failing outright.
            if let Some(partial) = self.partial_exports.get(&canonical) {
                return Ok(partial.clone());
            }
            return Ok(HashMap::new());
        }
        let source = self.resolver.load(&canonical).map_err(|e| vec![e])?;
        let source_name = canonical.display().to_string();
        let tokens = Lexer::new(&source).tokenize().map_err(|mut diags| {
            for d in diags.iter_mut() {
                crate::diagnostic::attach_source(d, &source_name, &source);
            }
            diags
        })?;
        let ast = Parser::new(tokens).parse_module().map_err(|mut diags| {
            for d in diags.iter_mut() {
                crate::diagnostic::attach_source(d, &source_name, &source);
            }
            diags
        })?;
        let mut exports = HashMap::new();
        let mut fn_signatures: HashMap<String, HashSet<String>> = HashMap::new();
        for item in &ast.items {
            let pair = match item {
                Item::Function(f) => Some((f.name.clone(), "function")),
                Item::Class(c) => Some((c.name.clone(), "class")),
                Item::Statement(Stmt::Var(v)) => Some((v.name.clone(), "global")),
                _ => None,
            };
            if let Some((name, kind)) = pair {
                // Same-file function overloads: same name, different signature.
                // Identical signatures (and any duplicate class/global) remain
                // errors, exactly as before.
                let is_overload = if kind == "function" {
                    if let Item::Function(f) = item {
                        let sig = function_signature_key(f);
                        let seen = fn_signatures.entry(name.clone()).or_default();
                        let fresh = seen.insert(sig);
                        fresh && seen.len() > 1
                    } else {
                        false
                    }
                } else {
                    false
                };
                if exports
                    .insert(
                        name.clone(),
                        Export {
                            name: name.clone(),
                            kind,
                        },
                    )
                    .is_some()
                    && !is_overload
                {
                    let mut diag = Diagnostic::error(format!(
                        "duplicate export '{}' in '{}'",
                        name,
                        canonical.display()
                    ))
                    .with_file(source_name.clone())
                    .with_help(format!(
                        "rename or remove one of the '{}' definitions in this file",
                        name
                    ));
                    crate::diagnostic::locate_in_sources(
                        &mut diag,
                        &[(source_name.clone(), source.clone())],
                    );
                    return Err(vec![diag]);
                }
            }
        }
        // Builtin names are reserved for user code. Calls are dispatched
        // to the builtin intrinsic by name, so a user function called
        // `len`/`print`/`abs`/... would be silently ignored (or, worse,
        // check would pass against the user signature while run called
        // the builtin). Reject the definition instead, in check, build
        // and run alike, with a rename hint. Stdlib implementation
        // modules are exempt: they legitimately provide builtin-named
        // wrappers (`math.abs`, `fileinput.input`, ...). Methods are
        // unaffected; this only covers top-level functions.
        if !self.resolver.is_stdlib_path(&canonical) {
            for item in &ast.items {
                if let Item::Function(f) = item {
                    if crate::stdlib::is_builtin(&f.name) {
                        let mut diag = Diagnostic::error(format!(
                            "cannot redefine builtin function '{}'",
                            f.name
                        ))
                        .with_file(source_name.clone())
                        .with_help(format!(
                            "'{}' is a reserved builtin name; rename this function (e.g. '{}_custom') — the builtin cannot be shadowed",
                            f.name, f.name
                        ));
                        crate::diagnostic::locate_in_sources(
                            &mut diag,
                            &[(source_name.clone(), source.clone())],
                        );
                        return Err(vec![diag]);
                    }
                }
            }
        }
        // List/Map (and their lowercase `list`/`dict` aliases) are
        // compiler-provided generic types, not source-level declarations.
        // Export them from the standard collections module so
        // `from collections import List as ArrayList` and
        // `from collections import dict as D` are valid type imports.
        if canonical.file_stem().and_then(|s| s.to_str()) == Some("collections") {
            for name in ["List", "Map", "list", "dict", "map"] {
                exports.entry(name.to_string()).or_insert_with(|| Export {
                    name: name.to_string(),
                    kind: "builtin_type",
                });
            }
        }
        self.partial_exports
            .insert(canonical.clone(), exports.clone());
        let own_exports: HashSet<String> = exports.keys().cloned().collect();
        for item in &ast.items {
            if let Item::Import(i) = item {
                let parts = self
                    .resolver
                    .resolved_parts(i, &canonical)
                    .map_err(|e| vec![e])?;
                let dep = self.resolver.resolve_parts(&parts).map_err(|e| vec![e])?;
                let dep_canonical = dep.canonicalize().unwrap_or_else(|_| dep.clone());
                // Load parent packages first (Python semantics): importing
                // `pkg.sub` also executes `pkg/__init__.swpl`. Skip parents
                // already being visited to tolerate `__init__` cycles.
                for len in 1..parts.len() {
                    if let Ok(parent) = self.resolver.resolve_parts(&parts[..len]) {
                        let parent_c = parent.canonicalize().unwrap_or(parent);
                        if parent_c != dep_canonical && !self.visiting.contains(&parent_c) {
                            let _ = self.visit(&parent_c)?;
                        }
                    }
                }
                let dep_exports = self.visit(&dep)?;
                if !i.names.is_empty() {
                    for (name, alias) in &i.names {
                        if name == "*" {
                            for (exported, export) in &dep_exports {
                                if own_exports.contains(exported) {
                                    continue;
                                }
                                exports.entry(exported.clone()).or_insert_with(|| Export {
                                    name: exported.clone(),
                                    kind: export.kind,
                                });
                            }
                            continue;
                        }
                        if dep_exports.contains_key(name) {
                            let local = alias.as_deref().unwrap_or(name);
                            if own_exports.contains(local) {
                                let mut diag = Diagnostic::error(format!(
                                    "import '{}' conflicts with local export",
                                    local
                                ))
                                .with_file(source_name.clone())
                                .with_help(format!(
                                    "the local definition shadows this import; import it under a different name, e.g. `from {} import {} as {}_imported`",
                                    parts.join("."),
                                    name,
                                    local
                                ));
                                crate::diagnostic::locate_in_sources(
                                    &mut diag,
                                    &[(source_name.clone(), source.clone())],
                                );
                                return Err(vec![diag]);
                            }
                            let kind = dep_exports[name].kind;
                            exports.insert(
                                local.to_string(),
                                Export {
                                    name: local.to_string(),
                                    kind,
                                },
                            );
                            continue;
                        }
                        // `from pkg import sub` where `sub` is a submodule
                        // that `pkg/__init__.swpl` did not re-export.
                        let mut sub_parts = parts.clone();
                        sub_parts.push(name.clone());
                        if let Ok(sub) = self.resolver.resolve_parts(&sub_parts) {
                            let _ = self.visit(&sub)?;
                            let local = alias.as_deref().unwrap_or(name);
                            if !own_exports.contains(local) {
                                exports.insert(
                                    local.to_string(),
                                    Export {
                                        name: local.to_string(),
                                        kind: "module",
                                    },
                                );
                            }
                            continue;
                        }
                        let suggestion = crate::diagnostic::did_you_mean(
                            name,
                            dep_exports.keys().map(String::as_str),
                        );
                        let mut diag = Diagnostic::error(format!(
                            "module '{}' does not export '{}'",
                            parts.join("."),
                            name
                        ))
                        .with_file(source_name.clone())
                        .with_help("check the spelling of the imported name")
                        .with_suggestion(suggestion);
                        crate::diagnostic::locate_in_sources(
                            &mut diag,
                            &[(source_name.clone(), source.clone())],
                        );
                        return Err(vec![diag]);
                    }
                }
                self.partial_exports
                    .insert(canonical.clone(), exports.clone());
            }
        }
        self.visiting.remove(&canonical);
        self.loaded.insert(
            canonical.clone(),
            LoadedModule {
                path: canonical.clone(),
                ast,
                source,
                exports: exports.clone(),
            },
        );
        self.order.push(canonical);
        Ok(exports)
    }
    #[allow(dead_code)]
    pub fn modules(&self) -> impl Iterator<Item = &LoadedModule> {
        self.loaded.values()
    }

    /// (display path, source text) for every loaded module, in load order.
    /// Used to give location-less diagnostics (semantic/typed-HIR stages) a
    /// concrete file, line and snippet.
    pub fn sources(&self) -> Vec<(String, String)> {
        self.order
            .iter()
            .filter_map(|p| self.loaded.get(p))
            .map(|m| (m.path.display().to_string(), m.source.clone()))
            .collect()
    }

    /// Build one native compilation unit from the complete dependency graph.
    /// Namespace member references are statically resolved against the dependency
    /// graph before code generation; this keeps modules as compile-time namespaces.
    pub fn flatten_root(&mut self, root: &Path) -> Result<Module, Vec<Diagnostic>> {
        self.load_root(root)?;
        let root_path = root.canonicalize().unwrap_or_else(|_| root.to_path_buf());
        let mut items = Vec::new();
        let mut item_origins: Vec<PathBuf> = Vec::new();
        let mut names: HashMap<String, Origin> = HashMap::new();
        let mut aliases: Vec<(String, Function, Origin)> = Vec::new();
        let mut class_aliases: Vec<(Class, Origin)> = Vec::new();
        let mut namespace_aliases: HashMap<String, HashMap<String, String>> = HashMap::new();
        let mut namespace_origins: HashMap<String, Origin> = HashMap::new();
        let mut type_aliases: HashMap<String, String> = HashMap::new();
        let mut type_origins: HashMap<String, Origin> = HashMap::new();
        let mut global_aliases: HashMap<String, String> = HashMap::new();
        let mut global_origins: HashMap<String, Origin> = HashMap::new();
        // Flat (unaliased) from-imports seen so far: local name -> origin.
        // Importing the same name flat from two different modules is
        // ambiguous for the importing module's own references.
        let mut flat_imports: HashMap<String, Origin> = HashMap::new();
        // Per-module reference rewriting: original name -> flat symbol.
        // Seeded with own definitions that were renamed due to a collision;
        // augmented with flat-import bindings below.
        let mut module_refs: HashMap<PathBuf, HashMap<String, String>> = HashMap::new();
        // Per-module qualified type spellings (`mod.Class`) -> flat class
        // symbol, rewritten into TypeExpr names before semantic analysis.
        let mut qualified_type_refs: HashMap<PathBuf, HashMap<String, String>> = HashMap::new();

        // --- Collision pre-pass -------------------------------------------
        // Top-level names defined by more than one module would collide in
        // the flat linked namespace. Instead of rejecting the whole program,
        // all but one defining module (the root if it defines the name, else
        // the first in load order) get a unique internal name; references
        // inside each module are rewritten to the right symbol, and
        // qualified (`mod.name`) / aliased (`from mod import name as local`)
        // access resolves through the maps built below.
        let mut definition_sites: HashMap<String, Vec<PathBuf>> = HashMap::new();
        let mut taken_names: HashSet<String> = HashSet::new();
        for path in &self.order {
            if let Some(loaded) = self.loaded.get(path) {
                for item in &loaded.ast.items {
                    let defined_name = match item {
                        Item::Function(f) => Some(&f.name),
                        Item::Class(c) => Some(&c.name),
                        Item::Statement(Stmt::Var(v)) => Some(&v.name),
                        _ => None,
                    };
                    if let Some(name) = defined_name {
                        taken_names.insert(name.clone());
                        let sites = definition_sites.entry(name.clone()).or_default();
                        if !sites.contains(path) {
                            sites.push(path.clone());
                        }
                    }
                }
            }
        }
        let mut rename_maps: HashMap<PathBuf, HashMap<String, String>> = HashMap::new();
        for (name, sites) in &definition_sites {
            if sites.len() < 2 {
                continue;
            }
            let keeper = if sites.contains(&root_path) {
                root_path.clone()
            } else {
                sites[0].clone()
            };
            for site in sites {
                if *site == keeper {
                    continue;
                }
                let stem = site
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .unwrap_or("module");
                let stem: String = stem
                    .chars()
                    .map(|c| {
                        if c.is_ascii_alphanumeric() || c == '_' {
                            c
                        } else {
                            '_'
                        }
                    })
                    .collect();
                let mut internal = format!("{}__{}", name, stem);
                let mut counter = 2usize;
                while taken_names.contains(&internal) {
                    internal = format!("{}__{}_{}", name, stem, counter);
                    counter += 1;
                }
                taken_names.insert(internal.clone());
                rename_maps
                    .entry(site.clone())
                    .or_default()
                    .insert(name.clone(), internal);
            }
        }
        for (path, map) in &rename_maps {
            module_refs.insert(path.clone(), map.clone());
        }
        // Top-level function overloads: name -> (defining file, signatures seen).
        // Only same-file overloads with distinct signatures merge; a same name
        // from another module (or an identical signature) stays a duplicate.
        let mut function_signatures: HashMap<String, (PathBuf, HashSet<String>)> = HashMap::new();

        for path in self.order.clone() {
            let loaded = self.loaded.get(&path).ok_or_else(|| {
                vec![Diagnostic::error(format!(
                    "internal module graph error: '{}' was not loaded",
                    path.display()
                ))]
            })?;
            let is_root = path == root_path;
            for item in &loaded.ast.items {
                match item {
                    Item::Import(import) => {
                        let parts = self
                            .resolver
                            .resolved_parts(import, &path)
                            .map_err(|e| vec![e])?;
                        let dep_raw = self.resolver.resolve_parts(&parts).map_err(|e| vec![e])?;
                        let dep_path = dep_raw.canonicalize().unwrap_or(dep_raw);
                        let dep = self.loaded.get(&dep_path).ok_or_else(|| {
                            vec![Diagnostic::error(format!(
                                "imported module '{}' is missing from graph",
                                parts.join(".")
                            ))]
                        })?;
                        if import.names.is_empty() {
                            let alias_key = import.alias.clone().unwrap_or_else(|| parts.join("."));
                            let exports_map = build_namespace_map(
                                &self.loaded,
                                &self.resolver,
                                &dep_path,
                                &rename_maps,
                            );
                            register_qualified_type_refs(
                                &mut qualified_type_refs,
                                &path,
                                &alias_key,
                                &dep.exports,
                                &exports_map,
                            );
                            match namespace_aliases.get(&alias_key) {
                                Some(existing) if *existing == exports_map => {}
                                Some(_) => {
                                    let first = namespace_origins
                                        .get(&alias_key)
                                        .cloned()
                                        .unwrap_or_else(|| Origin {
                                            kind: "module".to_string(),
                                            path: dep_path.clone(),
                                        });
                                    let second = Origin {
                                        kind: format!("module `{}`", parts.join(".")),
                                        path: dep_path.clone(),
                                    };
                                    return Err(vec![collision_error(
                                        format!(
                                            "namespace alias '{}' is ambiguous across linked modules",
                                            alias_key
                                        ),
                                        &first,
                                        &second,
                                        format!(
                                            "use explicit distinct aliases, e.g. `import {} as {}_a` for one of them; qualified calls like `{}_a.name(...)` then stay unambiguous",
                                            parts.join("."),
                                            alias_key.replace('.', "_"),
                                            alias_key.replace('.', "_")
                                        ),
                                    )]);
                                }
                                None => {
                                    namespace_aliases.insert(alias_key.clone(), exports_map);
                                    namespace_origins.insert(
                                        alias_key,
                                        Origin {
                                            kind: format!("module `{}`", parts.join(".")),
                                            path: dep_path.clone(),
                                        },
                                    );
                                }
                            }
                            // Register submodule exports (kind == "module") under
                            // their plain names so chains like `pkg.other.via()`
                            // resolve after the `pkg.other` prefix collapses.
                            let mut queue: Vec<(String, Vec<String>)> = dep
                                .exports
                                .iter()
                                .filter(|(_, e)| e.kind == "module")
                                .map(|(n, _)| {
                                    let mut p = parts.clone();
                                    p.push(n.clone());
                                    (n.clone(), p)
                                })
                                .collect();
                            while let Some((alias_name, sub_parts)) = queue.pop() {
                                let sub_raw = match self.resolver.resolve_parts(&sub_parts) {
                                    Ok(v) => v,
                                    Err(_) => continue,
                                };
                                let sub_path = sub_raw.canonicalize().unwrap_or(sub_raw);
                                let sub = match self.loaded.get(&sub_path) {
                                    Some(s) => s,
                                    None => continue,
                                };
                                let sub_exports = build_namespace_map(
                                    &self.loaded,
                                    &self.resolver,
                                    &sub_path,
                                    &rename_maps,
                                );
                                register_qualified_type_refs(
                                    &mut qualified_type_refs,
                                    &path,
                                    &alias_name,
                                    &sub.exports,
                                    &sub_exports,
                                );
                                register_qualified_type_refs(
                                    &mut qualified_type_refs,
                                    &path,
                                    &sub_parts.join("."),
                                    &sub.exports,
                                    &sub_exports,
                                );
                                match namespace_aliases.get(&alias_name) {
                                    Some(existing) if *existing == sub_exports => {}
                                    Some(_) => {
                                        let first = namespace_origins
                                            .get(&alias_name)
                                            .cloned()
                                            .unwrap_or_else(|| Origin {
                                                kind: "module".to_string(),
                                                path: sub_path.clone(),
                                            });
                                        let second = Origin {
                                            kind: format!("module `{}`", sub_parts.join(".")),
                                            path: sub_path.clone(),
                                        };
                                        return Err(vec![collision_error(
                                            format!(
                                                "namespace alias '{}' is ambiguous across linked modules",
                                                alias_name
                                            ),
                                            &first,
                                            &second,
                                            format!(
                                                "use explicit distinct aliases, e.g. `import {} as {}_a` for one of them",
                                                sub_parts.join("."),
                                                alias_name
                                            ),
                                        )]);
                                    }
                                    None => {
                                        namespace_aliases.insert(alias_name.clone(), sub_exports);
                                        namespace_origins.insert(
                                            alias_name.clone(),
                                            Origin {
                                                kind: format!("module `{}`", sub_parts.join(".")),
                                                path: sub_path.clone(),
                                            },
                                        );
                                    }
                                }
                                for (n, e) in &sub.exports {
                                    if e.kind == "module" {
                                        let mut p = sub_parts.clone();
                                        p.push(n.clone());
                                        queue.push((n.clone(), p));
                                    }
                                }
                            }
                        } else {
                            for (original, alias) in &import.names {
                                if original == "*" {
                                    continue;
                                }
                                let local = alias.as_deref().unwrap_or(original);
                                let is_builtin_type = dep.exports.get(original).map(|e| e.kind)
                                    == Some("builtin_type")
                                    || (parts.last().map(String::as_str) == Some("collections")
                                        && matches!(
                                            original.as_str(),
                                            "List" | "Map" | "list" | "dict" | "map"
                                        ));
                                if is_builtin_type {
                                    if local != original {
                                        match type_aliases.get(local) {
                                            Some(existing) if existing == original => {}
                                            Some(_) => {
                                                let first = type_origins
                                                    .get(local)
                                                    .cloned()
                                                    .unwrap_or_else(|| Origin {
                                                        kind: "type import".to_string(),
                                                        path: dep_path.clone(),
                                                    });
                                                let second = Origin {
                                                    kind: format!(
                                                        "type `{}` imported from `{}`",
                                                        original,
                                                        parts.join(".")
                                                    ),
                                                    path: dep_path.clone(),
                                                };
                                                return Err(vec![collision_error(
                                                    format!(
                                                        "type import alias '{}' is ambiguous",
                                                        local
                                                    ),
                                                    &first,
                                                    &second,
                                                    format!(
                                                        "use a distinct type alias for one of them, e.g. `from {} import {} as {}_other`",
                                                        parts.join("."),
                                                        original,
                                                        local
                                                    ),
                                                )]);
                                            }
                                            None => {
                                                type_aliases.insert(
                                                    local.to_string(),
                                                    original.to_string(),
                                                );
                                                type_origins.insert(
                                                    local.to_string(),
                                                    Origin {
                                                        kind: format!(
                                                            "type `{}` imported from `{}`",
                                                            original,
                                                            parts.join(".")
                                                        ),
                                                        path: dep_path.clone(),
                                                    },
                                                );
                                            }
                                        }
                                    }
                                    continue;
                                }
                                let mut seen = HashSet::new();
                                let origin = find_export_origin(
                                    &self.loaded,
                                    &self.resolver,
                                    &dep_path,
                                    original,
                                    &mut seen,
                                );
                                if let Some((origin_path, origin_name)) = origin {
                                    if local == origin_name {
                                        // Flat import. If another module's
                                        // same-named definition was already
                                        // flat-imported under this name, this
                                        // module's own references would be
                                        // ambiguous: reject with both origins
                                        // and an alias remedy (which works:
                                        // wrappers forward to the internal
                                        // renamed symbol).
                                        let flat_sym =
                                            flat_symbol(&rename_maps, &origin_path, &origin_name);
                                        if definition_sites.contains_key(local) {
                                            module_refs
                                                .entry(path.clone())
                                                .or_default()
                                                .insert(local.to_string(), flat_sym);
                                        }
                                        let kind_str = dep
                                            .exports
                                            .get(original)
                                            .map(|e| e.kind)
                                            .unwrap_or("exported name");
                                        if let Some(first) = flat_imports.get(local) {
                                            if first.path != origin_path {
                                                let second = Origin {
                                                    kind: format!(
                                                        "{} `{}` imported from `{}`",
                                                        kind_str,
                                                        origin_name,
                                                        parts.join(".")
                                                    ),
                                                    path: origin_path.clone(),
                                                };
                                                let stem = parts
                                                    .last()
                                                    .map(|s| s.replace('.', "_"))
                                                    .unwrap_or_else(|| "module".to_string());
                                                return Err(vec![collision_error(
                                                    format!(
                                                        "imported name '{}' is ambiguous: it is defined in two linked modules",
                                                        local
                                                    ),
                                                    first,
                                                    &second,
                                                    format!(
                                                        "import one of them under a different name, e.g. `from {} import {} as {}_{}`; plain `{}` then stays unambiguous, or drop the flat imports and use qualified `mod.{}(...)` calls",
                                                        parts.join("."),
                                                        original,
                                                        local,
                                                        stem,
                                                        local,
                                                        local
                                                    ),
                                                )]);
                                            }
                                        } else {
                                            flat_imports.insert(
                                                local.to_string(),
                                                Origin {
                                                    kind: format!(
                                                        "{} `{}` imported from `{}`",
                                                        kind_str,
                                                        origin_name,
                                                        parts.join(".")
                                                    ),
                                                    path: origin_path.clone(),
                                                },
                                            );
                                        }
                                        continue;
                                    }
                                    let origin_loaded =
                                        self.loaded.get(&origin_path).ok_or_else(|| {
                                            vec![Diagnostic::error(format!(
                                                "module '{}' does not export '{}'",
                                                parts.join("."),
                                                original
                                            ))]
                                        })?;
                                    match origin_loaded.ast.items.iter().find(|it| match it {
                                        Item::Function(f) => f.name == origin_name,
                                        Item::Class(c) => c.name == origin_name,
                                        Item::Statement(Stmt::Var(v)) => v.name == origin_name,
                                        _ => false,
                                    }) {
                                        Some(Item::Function(target)) => {
                                            let params = target.params.clone();
                                            let args = params
                                                .iter()
                                                .map(|pr| Expr::Name(pr.name.clone()))
                                                .collect();
                                            let forwarded_call = Expr::Call {
                                                callee: Box::new(Expr::Name(flat_symbol(
                                                    &rename_maps,
                                                    &origin_path,
                                                    &origin_name,
                                                ))),
                                                args,
                                                kwargs: Vec::new(),
                                                type_args: Vec::new(),
                                            };
                                            // An async alias must await the origin:
                                            // returning the raw call would hand the
                                            // caller a Coroutine instead of the value.
                                            let forwarded = if target.is_async {
                                                Expr::Await(Box::new(forwarded_call))
                                            } else {
                                                forwarded_call
                                            };
                                            aliases.push((
                                                local.to_string(),
                                                Function {
                                                    name: local.to_string(),
                                                    type_params: target.type_params.clone(),
                                                    params,
                                                    return_type: target.return_type.clone(),
                                                    body: vec![Stmt::Return(Some(forwarded))],
                                                    is_async: target.is_async,
                                                    is_static: false,
                                                    is_classmethod: false,
                                                    is_property: false,
                                                    is_property_setter: false,
                                                    is_abstract: false,
                                                    is_extern: false,
                                                    extern_lib: None,
                                                    extern_name: None,
                                                    decorators: Vec::new(),
                                                },
                                                Origin {
                                                    kind: format!(
                                                        "function `{}` imported from `{}`",
                                                        origin_name,
                                                        parts.join(".")
                                                    ),
                                                    path: origin_path.clone(),
                                                },
                                            ));
                                        }
                                        Some(Item::Class(target)) => {
                                            let mut c = target.clone();
                                            c.name = local.to_string();
                                            class_aliases.push((
                                                c,
                                                Origin {
                                                    kind: format!(
                                                        "class `{}` imported from `{}`",
                                                        origin_name,
                                                        parts.join(".")
                                                    ),
                                                    path: origin_path.clone(),
                                                },
                                            ));
                                            // Map the alias to the origin's
                                            // flat symbol in the importing
                                            // module so type/handler/expr
                                            // references resolve to the real
                                            // (possibly collision-renamed)
                                            // class. Without this, an aliased
                                            // `except WaveError` interns
                                            // "WaveError" while the raising
                                            // module interns e.g. "Error__wave"
                                            // (linker collision rename), and
                                            // the handler never matches. The
                                            // clone above stays for collision
                                            // detection/resolution parity.
                                            let flat_sym = flat_symbol(
                                                &rename_maps,
                                                &origin_path,
                                                &origin_name,
                                            );
                                            module_refs
                                                .entry(path.clone())
                                                .or_default()
                                                .insert(local.to_string(), flat_sym);
                                        }
                                        Some(Item::Statement(Stmt::Var(_target))) => {
                                            let second = Origin {
                                                kind: format!(
                                                    "global `{}` imported from `{}`",
                                                    origin_name,
                                                    parts.join(".")
                                                ),
                                                path: origin_path.clone(),
                                            };
                                            if let Some(first) = names.get(local) {
                                                return Err(vec![collision_error(
                                                    format!(
                                                        "global import alias '{}' conflicts with another declaration",
                                                        local
                                                    ),
                                                    first,
                                                    &second,
                                                    rename_help(local, &origin_path),
                                                )]);
                                            }
                                            let flat_sym = flat_symbol(
                                                &rename_maps,
                                                &origin_path,
                                                &origin_name,
                                            );
                                            match global_aliases.get(local) {
                                                Some(existing) if *existing == flat_sym => {}
                                                Some(_) => {
                                                    let first = global_origins
                                                        .get(local)
                                                        .cloned()
                                                        .unwrap_or_else(|| Origin {
                                                            kind: "global import".to_string(),
                                                            path: origin_path.clone(),
                                                        });
                                                    return Err(vec![collision_error(
                                                        format!(
                                                            "global import alias '{}' conflicts with another declaration",
                                                            local
                                                        ),
                                                        &first,
                                                        &second,
                                                        rename_help(local, &origin_path),
                                                    )]);
                                                }
                                                None => {
                                                    global_aliases
                                                        .insert(local.to_string(), flat_sym);
                                                    global_origins
                                                        .insert(local.to_string(), second);
                                                }
                                            }
                                        }
                                        _ => {
                                            return Err(vec![Diagnostic::error(format!(
                                                "module '{}' does not export '{}'",
                                                parts.join("."),
                                                original
                                            ))])
                                        }
                                    }
                                    continue;
                                }
                                // `from pkg import sub`: submodule namespace binding.
                                let mut sub_parts = parts.clone();
                                sub_parts.push(original.clone());
                                if let Ok(sub_raw) = self.resolver.resolve_parts(&sub_parts) {
                                    let sub_path = sub_raw.canonicalize().unwrap_or(sub_raw);
                                    if let Some(sub) = self.loaded.get(&sub_path) {
                                        let _ = sub;
                                        let sub_exports = build_namespace_map(
                                            &self.loaded,
                                            &self.resolver,
                                            &sub_path,
                                            &rename_maps,
                                        );
                                        register_qualified_type_refs(
                                            &mut qualified_type_refs,
                                            &path,
                                            local,
                                            &sub.exports,
                                            &sub_exports,
                                        );
                                        if let Some(existing) = namespace_aliases.get(local) {
                                            if *existing != sub_exports {
                                                let first = namespace_origins
                                                    .get(local)
                                                    .cloned()
                                                    .unwrap_or_else(|| Origin {
                                                        kind: "module".to_string(),
                                                        path: sub_path.clone(),
                                                    });
                                                let second = Origin {
                                                    kind: format!(
                                                        "module `{}`",
                                                        sub_parts.join(".")
                                                    ),
                                                    path: sub_path.clone(),
                                                };
                                                return Err(vec![collision_error(
                                                    format!(
                                                        "namespace alias '{}' is ambiguous across linked modules",
                                                        local
                                                    ),
                                                    &first,
                                                    &second,
                                                    format!(
                                                        "use explicit distinct aliases, e.g. `from {} import {} as {}_other`",
                                                        parts.join("."),
                                                        original,
                                                        local
                                                    ),
                                                )]);
                                            }
                                        } else {
                                            namespace_aliases
                                                .insert(local.to_string(), sub_exports);
                                            namespace_origins.insert(
                                                local.to_string(),
                                                Origin {
                                                    kind: format!(
                                                        "module `{}`",
                                                        sub_parts.join(".")
                                                    ),
                                                    path: sub_path.clone(),
                                                },
                                            );
                                        }
                                        continue;
                                    }
                                }
                                return Err(vec![Diagnostic::error(format!(
                                    "module '{}' does not export '{}'",
                                    parts.join("."),
                                    original
                                ))]);
                            }
                        }
                    }
                    Item::Function(f) => {
                        if global_aliases.contains_key(&f.name) {
                            let first =
                                global_origins
                                    .get(&f.name)
                                    .cloned()
                                    .unwrap_or_else(|| Origin {
                                        kind: "global import".to_string(),
                                        path: path.clone(),
                                    });
                            let second = Origin {
                                kind: "function".to_string(),
                                path: path.clone(),
                            };
                            return Err(vec![collision_error(
                                format!("duplicate function '{}' while linking modules", f.name),
                                &first,
                                &second,
                                rename_help(&f.name, &path),
                            )]);
                        }
                        let flat_name = flat_symbol(&rename_maps, &path, &f.name);
                        let sig = function_signature_key(f);
                        let duplicate_from = match function_signatures.get_mut(&flat_name) {
                            Some((origin, sigs)) => {
                                if *origin != path || !sigs.insert(sig) {
                                    Some(Origin {
                                        kind: "function".to_string(),
                                        path: origin.clone(),
                                    })
                                } else {
                                    None
                                }
                            }
                            None => {
                                if let Some(first) = names.get(&flat_name) {
                                    Some(first.clone())
                                } else {
                                    names.insert(
                                        flat_name.clone(),
                                        Origin {
                                            kind: "function".to_string(),
                                            path: path.clone(),
                                        },
                                    );
                                    function_signatures.insert(
                                        flat_name.clone(),
                                        (path.clone(), HashSet::from([sig])),
                                    );
                                    None
                                }
                            }
                        };
                        if let Some(first) = duplicate_from {
                            let second = Origin {
                                kind: "function".to_string(),
                                path: path.clone(),
                            };
                            return Err(vec![collision_error(
                                format!("duplicate function '{}' while linking modules", f.name),
                                &first,
                                &second,
                                rename_help(&f.name, &path),
                            )]);
                        }
                        let mut renamed = f.clone();
                        renamed.name = flat_name;
                        items.push(Item::Function(renamed));
                        item_origins.push(path.clone());
                    }
                    Item::Class(c) => {
                        let flat_name = flat_symbol(&rename_maps, &path, &c.name);
                        let conflict: Option<Origin> =
                            if global_aliases.contains_key(&c.name) {
                                Some(global_origins.get(&c.name).cloned().unwrap_or_else(|| {
                                    Origin {
                                        kind: "global import".to_string(),
                                        path: path.clone(),
                                    }
                                }))
                            } else {
                                names.get(&flat_name).cloned()
                            };
                        if let Some(first) = conflict {
                            let second = Origin {
                                kind: "class".to_string(),
                                path: path.clone(),
                            };
                            return Err(vec![collision_error(
                                format!("duplicate declaration '{}' while linking modules", c.name),
                                &first,
                                &second,
                                rename_help(&c.name, &path),
                            )]);
                        }
                        names.insert(
                            flat_name.clone(),
                            Origin {
                                kind: "class".to_string(),
                                path: path.clone(),
                            },
                        );
                        let mut renamed = c.clone();
                        renamed.name = flat_name;
                        items.push(Item::Class(renamed));
                        item_origins.push(path.clone());
                    }
                    Item::Statement(Stmt::Var(global)) => {
                        let flat_name = flat_symbol(&rename_maps, &path, &global.name);
                        let conflict: Option<Origin> =
                            if global_aliases.contains_key(&global.name) {
                                Some(global_origins.get(&global.name).cloned().unwrap_or_else(
                                    || Origin {
                                        kind: "global import".to_string(),
                                        path: path.clone(),
                                    },
                                ))
                            } else {
                                names.get(&flat_name).cloned()
                            };
                        if let Some(first) = conflict {
                            let second = Origin {
                                kind: "global".to_string(),
                                path: path.clone(),
                            };
                            return Err(vec![collision_error(
                                format!("duplicate global '{}' while linking modules", global.name),
                                &first,
                                &second,
                                rename_help(&global.name, &path),
                            )]);
                        }
                        names.insert(
                            flat_name.clone(),
                            Origin {
                                kind: "global".to_string(),
                                path: path.clone(),
                            },
                        );
                        let mut renamed = global.clone();
                        renamed.name = flat_name;
                        items.push(Item::Statement(Stmt::Var(renamed)));
                        item_origins.push(path.clone());
                    }
                    Item::Statement(stmt) if is_root => {
                        items.push(Item::Statement(stmt.clone()));
                        item_origins.push(path.clone());
                    }
                    // Never silently drop top-level statements from an
                    // imported module: that turned `print(...)` /
                    // assignments in a library into a program that ran
                    // with the old global initializer and no diagnostic.
                    // Root statements are preserved above so semantic
                    // validation reports them with source context.
                    Item::Statement(stmt) => {
                        return Err(vec![Diagnostic::error(format!(
                            "top-level executable statements are not supported in imported module `{}` ({})",
                            path.display(),
                            crate::ast::describe_stmt(stmt)
                        ))
                        .with_help(
                            "move executable code into fn main(); library modules should only declare functions, classes, and global variables",
                        )]);
                    }
                }
            }
        }
        for (name, wrapper, origin) in aliases {
            if let Some(first) = names.get(&name).cloned() {
                return Err(vec![collision_error(
                    format!("import alias '{}' conflicts with another declaration", name),
                    &first,
                    &origin,
                    rename_help(&name, &origin.path),
                )]);
            }
            item_origins.push(origin.path.clone());
            names.insert(name.clone(), origin);
            items.push(Item::Function(wrapper));
        }
        for (class, origin) in class_aliases {
            if let Some(first) = names.get(&class.name).cloned() {
                return Err(vec![collision_error(
                    format!(
                        "class import alias '{}' conflicts with another declaration",
                        class.name
                    ),
                    &first,
                    &origin,
                    rename_help(&class.name, &origin.path),
                )]);
            }
            item_origins.push(origin.path.clone());
            names.insert(class.name.clone(), origin);
            items.push(Item::Class(class));
        }
        // Per-module reference rewriting for collision-renamed definitions
        // and flat-import bindings must run before namespace rewriting
        // (which creates flat symbols that must not be rewritten again).
        for (item, origin_path) in items.iter_mut().zip(item_origins.iter()) {
            if let Some(map) = module_refs.get(origin_path) {
                if !map.is_empty() {
                    rewrite_ref_extras_item(item, map);
                    rewrite_global_alias_item(item, map);
                    rewrite_type_alias_item(item, map);
                }
            }
            if let Some(map) = qualified_type_refs.get(origin_path) {
                if !map.is_empty() {
                    rewrite_type_alias_item(item, map);
                }
            }
        }
        for item in &mut items {
            rewrite_namespace_item(item, &namespace_aliases);
            rewrite_type_alias_item(item, &type_aliases);
            rewrite_global_alias_item(item, &global_aliases);
        }
        Ok(Module { items })
    }
}

/// Follow `from X import Y [as Z]` re-exports (typically in a package
/// `__init__.swpl`) back to the module that actually defines `name`.
/// Returns `(defining module path, defining name)`.
fn find_export_origin(
    loaded: &HashMap<PathBuf, LoadedModule>,
    resolver: &ModuleResolver,
    module_path: &Path,
    name: &str,
    seen: &mut HashSet<PathBuf>,
) -> Option<(PathBuf, String)> {
    let canonical = module_path
        .canonicalize()
        .unwrap_or_else(|_| module_path.to_path_buf());
    if !seen.insert(canonical.clone()) {
        return None;
    }
    let module = loaded.get(&canonical)?;
    for item in &module.ast.items {
        let direct = match item {
            Item::Function(f) => f.name == name,
            Item::Class(c) => c.name == name,
            Item::Statement(Stmt::Var(v)) => v.name == name,
            _ => false,
        };
        if direct {
            return Some((canonical.clone(), name.to_string()));
        }
    }
    for item in &module.ast.items {
        if let Item::Import(import) = item {
            if import.names.is_empty() {
                continue;
            }
            let dep_parts = match resolver.resolved_parts(import, &canonical) {
                Ok(v) => v,
                Err(_) => continue,
            };
            let dep = match resolver.resolve_parts(&dep_parts) {
                Ok(v) => v,
                Err(_) => continue,
            };
            let dep = dep.canonicalize().unwrap_or(dep);
            for (original, alias) in &import.names {
                let local = alias.as_deref().unwrap_or(original);
                if local == name {
                    if let Some(found) = find_export_origin(loaded, resolver, &dep, original, seen)
                    {
                        return Some(found);
                    }
                }
            }
        }
    }
    None
}

/// Rewrite name references the main body/type walkers do not visit:
/// parameter defaults and decorator names/args.
fn rewrite_ref_extras_item(item: &mut Item, aliases: &HashMap<String, String>) {
    fn function_extras(f: &mut Function, aliases: &HashMap<String, String>) {
        let param_names: HashSet<String> = f.params.iter().map(|p| p.name.clone()).collect();
        let filtered: HashMap<String, String> = aliases
            .iter()
            .filter(|(alias, _)| !param_names.contains(*alias))
            .map(|(a, o)| (a.clone(), o.clone()))
            .collect();
        for param in &mut f.params {
            if let Some(default) = &mut param.default {
                rewrite_global_alias_expr(default, &filtered);
            }
        }
        for decorator in &mut f.decorators {
            if let Some(original) = aliases.get(&decorator.name) {
                decorator.name = original.clone();
            }
            for arg in &mut decorator.args {
                rewrite_global_alias_expr(arg, aliases);
            }
        }
    }
    match item {
        Item::Function(f) => function_extras(f, aliases),
        Item::Class(c) => {
            if let Some(original) = aliases.get(&c.name) {
                let _ = original; // definition names are renamed at push time
            }
            for decorator in &mut c.decorators {
                if let Some(original) = aliases.get(&decorator.name) {
                    decorator.name = original.clone();
                }
                for arg in &mut decorator.args {
                    rewrite_global_alias_expr(arg, aliases);
                }
            }
            for member in &mut c.members {
                if let ClassMember::Method(f) = member {
                    function_extras(f, aliases);
                }
            }
        }
        _ => {}
    }
}

fn rewrite_type_alias(ty: &mut TypeExpr, aliases: &HashMap<String, String>) {
    match ty {
        TypeExpr::Named(name) => {
            if let Some(original) = aliases.get(name) {
                *name = original.clone();
            }
        }
        TypeExpr::Generic(name, args) => {
            if let Some(original) = aliases.get(name) {
                *name = original.clone();
            }
            for arg in args {
                rewrite_type_alias(arg, aliases);
            }
        }
        TypeExpr::Optional(inner) => rewrite_type_alias(inner, aliases),
    }
}

fn rewrite_type_alias_function(f: &mut Function, aliases: &HashMap<String, String>) {
    for param in &mut f.params {
        if let Some(ty) = &mut param.ty {
            rewrite_type_alias(ty, aliases);
        }
    }
    if let Some(ty) = &mut f.return_type {
        rewrite_type_alias(ty, aliases);
    }
    rewrite_type_alias_stmts(&mut f.body, aliases);
}

fn rewrite_type_alias_stmts(body: &mut [Stmt], aliases: &HashMap<String, String>) {
    for stmt in body {
        match stmt {
            Stmt::Var(v) => {
                if let Some(ty) = &mut v.ty {
                    rewrite_type_alias(ty, aliases);
                }
            }
            Stmt::If {
                then_body,
                else_body,
                ..
            } => {
                rewrite_type_alias_stmts(then_body, aliases);
                rewrite_type_alias_stmts(else_body, aliases);
            }
            Stmt::While { body, .. } | Stmt::For { body, .. } | Stmt::Block(body) => {
                rewrite_type_alias_stmts(body, aliases)
            }
            Stmt::Try {
                body,
                handlers,
                else_body,
                finally_body,
            } => {
                rewrite_type_alias_stmts(body, aliases);
                for handler in handlers {
                    if let Some(ty) = &mut handler.ty {
                        rewrite_type_alias(ty, aliases);
                    }
                    rewrite_type_alias_stmts(&mut handler.body, aliases);
                }
                rewrite_type_alias_stmts(else_body, aliases);
                rewrite_type_alias_stmts(finally_body, aliases);
            }
            Stmt::Expr(_) | Stmt::Return(_) | Stmt::Raise(_) | Stmt::Break | Stmt::Continue => {}
        }
    }
}

fn rewrite_type_alias_item(item: &mut Item, aliases: &HashMap<String, String>) {
    match item {
        Item::Function(f) => rewrite_type_alias_function(f, aliases),
        Item::Class(c) => {
            if let Some(ty) = &mut c.base {
                rewrite_type_alias(ty, aliases);
            }
            for member in &mut c.members {
                match member {
                    ClassMember::Field(v) => {
                        if let Some(ty) = &mut v.ty {
                            rewrite_type_alias(ty, aliases);
                        }
                    }
                    ClassMember::Method(f) => rewrite_type_alias_function(f, aliases),
                }
            }
        }
        Item::Statement(stmt) => rewrite_type_alias_stmts(std::slice::from_mut(stmt), aliases),
        Item::Import(_) => {}
    }
}

fn rewrite_namespace_expr(e: &mut Expr, aliases: &HashMap<String, HashMap<String, String>>) {
    match e {
        Expr::Member { object, name } => {
            // Collect a dotted chain `a.b.c` and try module-alias prefixes
            // longest-first (`a.b` from `import a.b`, or `a` from `import a`).
            let mut segments: Vec<String> = vec![name.clone()];
            let mut cur: &Expr = object.as_ref();
            let mut root: Option<String> = None;
            loop {
                match cur {
                    Expr::Member {
                        object: inner,
                        name: n,
                    } => {
                        segments.push(n.clone());
                        cur = inner.as_ref();
                    }
                    Expr::Name(n) => {
                        root = Some(n.clone());
                        break;
                    }
                    _ => break,
                }
            }
            if let Some(root_name) = root {
                segments.push(root_name);
                segments.reverse();
                for j in (1..segments.len()).rev() {
                    let key = segments[..j].join(".");
                    if let Some(exports) = aliases.get(&key) {
                        let exported = &segments[j];
                        if let Some(symbol) = exports.get(exported).cloned() {
                            if j + 1 == segments.len() {
                                *e = Expr::Name(symbol);
                                return;
                            }
                            // Intermediate submodule segment, e.g. `pkg.other.via`:
                            // collapse the prefix to `other`, keep `.via`, and
                            // rewrite again against the submodule alias.
                            let mut rebuilt = Expr::Name(symbol);
                            for seg in &segments[j + 1..] {
                                rebuilt = Expr::Member {
                                    object: Box::new(rebuilt),
                                    name: seg.clone(),
                                };
                            }
                            *e = rebuilt;
                            rewrite_namespace_expr(e, aliases);
                            return;
                        }
                    }
                }
            }
            rewrite_namespace_expr(object, aliases);
        }
        Expr::List(xs) | Expr::Tuple(xs) => {
            for x in xs {
                rewrite_namespace_expr(x, aliases);
            }
        }
        Expr::Map(xs) => {
            for (k, v) in xs {
                rewrite_namespace_expr(k, aliases);
                rewrite_namespace_expr(v, aliases);
            }
        }
        Expr::Unary { expr, .. } => rewrite_namespace_expr(expr, aliases),
        Expr::Binary { left, right, .. }
        | Expr::Range {
            start: left,
            end: right,
            ..
        } => {
            rewrite_namespace_expr(left, aliases);
            rewrite_namespace_expr(right, aliases);
        }
        Expr::Assign { target, value, .. } => {
            rewrite_namespace_expr(target, aliases);
            rewrite_namespace_expr(value, aliases);
        }
        Expr::Call {
            callee,
            args,
            kwargs,
            type_args: _,
        } => {
            rewrite_namespace_expr(callee, aliases);
            for a in args {
                rewrite_namespace_expr(a, aliases);
            }
            for (_, a) in kwargs {
                rewrite_namespace_expr(a, aliases);
            }
        }
        Expr::Index { object, index } => {
            rewrite_namespace_expr(object, aliases);
            rewrite_namespace_expr(index, aliases);
        }
        Expr::Await(inner) => rewrite_namespace_expr(inner, aliases),
        Expr::Ternary {
            then_expr,
            condition,
            else_expr,
        } => {
            rewrite_namespace_expr(then_expr, aliases);
            rewrite_namespace_expr(condition, aliases);
            rewrite_namespace_expr(else_expr, aliases);
        }
        Expr::ChainCompare { operands, .. } => {
            for op in operands {
                rewrite_namespace_expr(op, aliases);
            }
        }
        Expr::Literal(_) | Expr::Name(_) => {}
    }
}
fn rewrite_namespace_stmts(body: &mut [Stmt], aliases: &HashMap<String, HashMap<String, String>>) {
    for s in body {
        match s {
            Stmt::Var(v) => {
                if let Some(e) = &mut v.value {
                    rewrite_namespace_expr(e, aliases);
                }
            }
            Stmt::Expr(e) => rewrite_namespace_expr(e, aliases),
            Stmt::Return(Some(e)) | Stmt::Raise(Some(e)) => rewrite_namespace_expr(e, aliases),
            Stmt::If {
                condition,
                then_body,
                else_body,
            } => {
                rewrite_namespace_expr(condition, aliases);
                rewrite_namespace_stmts(then_body, aliases);
                rewrite_namespace_stmts(else_body, aliases);
            }
            Stmt::While { condition, body } => {
                rewrite_namespace_expr(condition, aliases);
                rewrite_namespace_stmts(body, aliases);
            }
            Stmt::For { iterable, body, .. } => {
                rewrite_namespace_expr(iterable, aliases);
                rewrite_namespace_stmts(body, aliases);
            }
            Stmt::Block(b) => rewrite_namespace_stmts(b, aliases),
            Stmt::Try {
                body,
                handlers,
                else_body,
                finally_body,
            } => {
                rewrite_namespace_stmts(body, aliases);
                for h in handlers {
                    rewrite_namespace_stmts(&mut h.body, aliases);
                }
                rewrite_namespace_stmts(else_body, aliases);
                rewrite_namespace_stmts(finally_body, aliases);
            }
            Stmt::Return(None) | Stmt::Raise(None) | Stmt::Break | Stmt::Continue => {}
        }
    }
}
fn rewrite_namespace_item(item: &mut Item, aliases: &HashMap<String, HashMap<String, String>>) {
    match item {
        Item::Function(f) => rewrite_namespace_stmts(&mut f.body, aliases),
        Item::Class(c) => {
            for m in &mut c.members {
                match m {
                    ClassMember::Method(f) => rewrite_namespace_stmts(&mut f.body, aliases),
                    ClassMember::Field(v) => {
                        if let Some(e) = &mut v.value {
                            rewrite_namespace_expr(e, aliases)
                        }
                    }
                }
            }
        }
        Item::Statement(s) => rewrite_namespace_stmts(std::slice::from_mut(s), aliases),
        Item::Import(_) => {}
    }
}

fn rewrite_global_alias_expr(expr: &mut Expr, aliases: &HashMap<String, String>) {
    match expr {
        Expr::Name(name) => {
            if let Some(original) = aliases.get(name) {
                *name = original.clone();
            }
        }
        Expr::List(items) | Expr::Tuple(items) => {
            for item in items {
                rewrite_global_alias_expr(item, aliases);
            }
        }
        Expr::Map(entries) => {
            for (key, value) in entries {
                rewrite_global_alias_expr(key, aliases);
                rewrite_global_alias_expr(value, aliases);
            }
        }
        Expr::Unary { expr, .. } => rewrite_global_alias_expr(expr, aliases),
        Expr::Binary { left, right, .. } => {
            rewrite_global_alias_expr(left, aliases);
            rewrite_global_alias_expr(right, aliases);
        }
        Expr::Assign { target, value, .. } => {
            rewrite_global_alias_expr(target, aliases);
            rewrite_global_alias_expr(value, aliases);
        }
        Expr::Call {
            callee,
            args,
            type_args: _,
            kwargs,
        } => {
            rewrite_global_alias_expr(callee, aliases);
            for arg in args {
                rewrite_global_alias_expr(arg, aliases);
            }
            for (_, arg) in kwargs {
                rewrite_global_alias_expr(arg, aliases);
            }
        }
        Expr::Member { object, .. } => rewrite_global_alias_expr(object, aliases),
        Expr::Index { object, index } => {
            rewrite_global_alias_expr(object, aliases);
            rewrite_global_alias_expr(index, aliases);
        }
        Expr::Range { start, end, .. } => {
            rewrite_global_alias_expr(start, aliases);
            rewrite_global_alias_expr(end, aliases);
        }
        Expr::Await(inner) => rewrite_global_alias_expr(inner, aliases),
        Expr::Ternary {
            then_expr,
            condition,
            else_expr,
        } => {
            rewrite_global_alias_expr(then_expr, aliases);
            rewrite_global_alias_expr(condition, aliases);
            rewrite_global_alias_expr(else_expr, aliases);
        }
        Expr::ChainCompare { operands, .. } => {
            for op in operands {
                rewrite_global_alias_expr(op, aliases);
            }
        }
        Expr::Literal(_) => {}
    }
}

fn rewrite_global_alias_stmts(body: &mut [Stmt], aliases: &HashMap<String, String>) {
    for stmt in body {
        match stmt {
            Stmt::Var(var) => {
                if let Some(value) = &mut var.value {
                    rewrite_global_alias_expr(value, aliases);
                }
            }
            Stmt::Expr(expr) => rewrite_global_alias_expr(expr, aliases),
            Stmt::Return(Some(expr)) | Stmt::Raise(Some(expr)) => {
                rewrite_global_alias_expr(expr, aliases)
            }
            Stmt::If {
                condition,
                then_body,
                else_body,
            } => {
                rewrite_global_alias_expr(condition, aliases);
                rewrite_global_alias_stmts(then_body, aliases);
                rewrite_global_alias_stmts(else_body, aliases);
            }
            Stmt::While { condition, body } => {
                rewrite_global_alias_expr(condition, aliases);
                rewrite_global_alias_stmts(body, aliases);
            }
            Stmt::For { iterable, body, .. } => {
                rewrite_global_alias_expr(iterable, aliases);
                rewrite_global_alias_stmts(body, aliases);
            }
            Stmt::Block(body) => rewrite_global_alias_stmts(body, aliases),
            Stmt::Try {
                body,
                handlers,
                else_body,
                finally_body,
            } => {
                rewrite_global_alias_stmts(body, aliases);
                for handler in handlers {
                    rewrite_global_alias_stmts(&mut handler.body, aliases);
                }
                rewrite_global_alias_stmts(else_body, aliases);
                rewrite_global_alias_stmts(finally_body, aliases);
            }
            Stmt::Return(None) | Stmt::Raise(None) | Stmt::Break | Stmt::Continue => {}
        }
    }
}

fn rewrite_global_alias_item(item: &mut Item, aliases: &HashMap<String, String>) {
    match item {
        Item::Function(function) => rewrite_global_alias_function(function, aliases),
        Item::Class(class) => {
            for member in &mut class.members {
                match member {
                    ClassMember::Method(function) => {
                        rewrite_global_alias_function(function, aliases)
                    }
                    ClassMember::Field(field) => {
                        if let Some(value) = &mut field.value {
                            rewrite_global_alias_expr(value, aliases);
                        }
                    }
                }
            }
        }
        Item::Statement(stmt) => rewrite_global_alias_stmts(std::slice::from_mut(stmt), aliases),
        Item::Import(_) => {}
    }
}

fn rewrite_global_alias_function(function: &mut Function, aliases: &HashMap<String, String>) {
    let mut local_names: HashSet<String> = function
        .params
        .iter()
        .map(|parameter| parameter.name.clone())
        .collect();
    collect_local_names(&function.body, &mut local_names);
    let aliases: HashMap<String, String> = aliases
        .iter()
        .filter(|(alias, _)| !local_names.contains(*alias))
        .map(|(alias, original)| (alias.clone(), original.clone()))
        .collect();
    rewrite_global_alias_stmts(&mut function.body, &aliases);
}

fn collect_local_names(body: &[Stmt], names: &mut HashSet<String>) {
    for stmt in body {
        match stmt {
            Stmt::Var(var) => {
                names.insert(var.name.clone());
            }
            Stmt::If {
                then_body,
                else_body,
                ..
            } => {
                collect_local_names(then_body, names);
                collect_local_names(else_body, names);
            }
            Stmt::While { body, .. } | Stmt::Block(body) => collect_local_names(body, names),
            Stmt::For { name, body, .. } => {
                names.insert(name.clone());
                collect_local_names(body, names);
            }
            Stmt::Try {
                body,
                handlers,
                else_body,
                finally_body,
            } => {
                collect_local_names(body, names);
                for handler in handlers {
                    if let Some(name) = &handler.name {
                        names.insert(name.clone());
                    }
                    collect_local_names(&handler.body, names);
                }
                collect_local_names(else_body, names);
                collect_local_names(finally_body, names);
            }
            Stmt::Expr(_) | Stmt::Return(_) | Stmt::Raise(_) | Stmt::Break | Stmt::Continue => {}
        }
    }
}

#[cfg(test)]
mod native_link_tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    #[test]
    fn flattens_imported_functions_and_aliases_dependency_first() {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = std::env::temp_dir().join(format!("swpl-link-{}-{nonce}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(
            root.join("mathx.swpl"),
            "fn twice(x: int) -> int { return x * 2; }",
        )
        .unwrap();
        std::fs::write(
            root.join("main.swpl"),
            "from mathx import twice as double\nfn main() { print(double(21)); }",
        )
        .unwrap();
        let mut graph = ModuleGraph::new(&root, root.join("stdlib"));
        let linked = graph.flatten_root(&root.join("main.swpl")).unwrap();
        let names: HashSet<String> = linked
            .items
            .iter()
            .filter_map(|item| match item {
                Item::Function(f) => Some(f.name.clone()),
                _ => None,
            })
            .collect();
        assert!(names.contains("main"));
        assert!(names.contains("twice"));
        assert!(names.contains("double"));
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn flattens_imported_globals_and_rewrites_aliases_and_namespace_reads() {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root =
            std::env::temp_dir().join(format!("swpl-globals-{}-{nonce}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(
            root.join("settings.swpl"),
            "let VERSION: int = 7; var count: int = 0;",
        )
        .unwrap();
        std::fs::write(
            root.join("main.swpl"),
            "from settings import VERSION as RELEASE, count as requests\nimport settings as config\nfn local_shadow(RELEASE: int) -> int { return RELEASE; }\nfn main() { requests += 1; print(RELEASE + config.count); }",
        )
        .unwrap();
        let mut graph = ModuleGraph::new(&root, root.join("stdlib"));
        let linked = graph.flatten_root(&root.join("main.swpl")).unwrap();
        let globals: Vec<&str> = linked
            .items
            .iter()
            .filter_map(|item| match item {
                Item::Statement(Stmt::Var(global)) => Some(global.name.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(globals, vec!["VERSION", "count"]);
        let main = linked
            .items
            .iter()
            .find_map(|item| match item {
                Item::Function(function) if function.name == "main" => Some(function),
                _ => None,
            })
            .unwrap();
        assert!(format!("{:?}", main.body).contains("VERSION"));
        assert!(format!("{:?}", main.body).contains("count"));
        assert!(!format!("{:?}", main.body).contains("RELEASE"));
        assert!(!format!("{:?}", main.body).contains("requests"));
        let local_shadow = linked
            .items
            .iter()
            .find_map(|item| match item {
                Item::Function(function) if function.name == "local_shadow" => Some(function),
                _ => None,
            })
            .unwrap();
        assert!(format!("{:?}", local_shadow.body).contains("RELEASE"));
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn imports_builtin_collection_types_and_rewrites_type_aliases() {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = std::env::temp_dir().join(format!("swpl-types-{}-{nonce}", std::process::id()));
        std::fs::create_dir_all(root.join("stdlib")).unwrap();
        std::fs::write(
            root.join("stdlib/collections.swpl"),
            "fn list_length<T>(values: List<T>) -> int { return len(values); }",
        )
        .unwrap();
        std::fs::write(root.join("main.swpl"), "from collections import List as ArrayList\nfn consume(values: ArrayList<int>) -> int { return len(values); }\nfn main() { let values: ArrayList<int> = [1, 2, 3]; print(consume(values)); }").unwrap();
        let mut graph = ModuleGraph::new(&root, root.join("stdlib"));
        let linked = graph.flatten_root(&root.join("main.swpl")).unwrap();
        let consume = linked
            .items
            .iter()
            .find_map(|item| match item {
                Item::Function(f) if f.name == "consume" => Some(f),
                _ => None,
            })
            .unwrap();
        assert!(
            matches!(consume.params[0].ty.as_ref(), Some(TypeExpr::Generic(name, _)) if name == "List")
        );
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn imports_lowercase_collection_types_and_bracket_generics() {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root =
            std::env::temp_dir().join(format!("swpl-lower-types-{}-{nonce}", std::process::id()));
        std::fs::create_dir_all(root.join("stdlib")).unwrap();
        std::fs::write(
            root.join("stdlib/collections.swpl"),
            "fn list_length<T>(values: List<T>) -> int { return len(values); }",
        )
        .unwrap();
        std::fs::write(
            root.join("main.swpl"),
            "from collections import list as L\nfrom collections import dict as D\nfn consume(values: L[int], labels: D[str, int]) -> int { return len(values) + len(labels); }\nfn main() { let values: L[int] = [1, 2, 3]; let labels: D[str, int] = {\"a\": 1}; print(consume(values, labels)); }",
        )
        .unwrap();
        let mut graph = ModuleGraph::new(&root, root.join("stdlib"));
        let linked = graph.flatten_root(&root.join("main.swpl")).unwrap();
        let consume = linked
            .items
            .iter()
            .find_map(|item| match item {
                Item::Function(f) if f.name == "consume" => Some(f),
                _ => None,
            })
            .unwrap();
        assert!(
            matches!(consume.params[0].ty.as_ref(), Some(TypeExpr::Generic(name, _)) if name == "list")
        );
        assert!(
            matches!(consume.params[1].ty.as_ref(), Some(TypeExpr::Generic(name, _)) if name == "dict")
        );
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn resolves_namespace_import_members_and_class_aliases() {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = std::env::temp_dir().join(format!("swpl-ns-{}-{nonce}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(
            root.join("models.swpl"),
            "fn twice(x: int) -> int { return x * 2; } class Point { var x: int; }",
        )
        .unwrap();
        std::fs::write(
            root.join("main.swpl"),
            "import models as m\nfn main() { print(m.twice(21)); }",
        )
        .unwrap();
        let mut graph = ModuleGraph::new(&root, root.join("stdlib"));
        let linked = graph.flatten_root(&root.join("main.swpl")).unwrap();
        let main = linked
            .items
            .iter()
            .find_map(|i| {
                if let Item::Function(f) = i {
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
        let Stmt::Expr(Expr::Call { callee, args, .. }) = &main.body[0] else {
            panic!("expected call")
        };
        assert!(matches!(callee.as_ref(),Expr::Name(n) if n=="print"));
        let Expr::Call {
            callee: qualified, ..
        } = args.first().unwrap()
        else {
            panic!("expected qualified call")
        };
        assert!(matches!(qualified.as_ref(),Expr::Name(n) if n=="twice"));
        assert!(linked
            .items
            .iter()
            .any(|i| matches!(i,Item::Class(c) if c.name=="Point")));
        std::fs::remove_dir_all(root).unwrap();
    }
}
