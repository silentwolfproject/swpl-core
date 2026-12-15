use crate::{ast::ImportDecl, diagnostic::Diagnostic, pm};
use std::{
    env, fs,
    path::{Path, PathBuf},
};

/// Resolves project modules and installed SWPL packages.
/// Search order is deterministic: project root, SWPL_PATH entries, the
/// active venv's site-packages (plus its `*.pth` entries), the install
/// prefix's site-packages (plus `*.pth`), the user site-packages, explicit
/// SWPL_STDLIB, the given stdlib root, executable-relative and
/// venv-home stdlib locations, then working-directory stdlib.
#[derive(Clone, Debug)]
pub struct ModuleResolver {
    roots: Vec<PathBuf>,
    /// Canonical stdlib roots, used to tell implementation modules
    /// (which may define builtin-named wrappers such as `math.abs`)
    /// apart from user modules.
    stdlib_roots: Vec<PathBuf>,
}

fn canonical_or_self(p: &Path) -> PathBuf {
    p.canonicalize().unwrap_or_else(|_| p.to_path_buf())
}

/// Prefixes whose `share/swpl/site-packages` may hold installed packages:
/// `$SWPL_PREFIX`, the running executable's prefix (origin prefix), and
/// the default user prefix. Deduplicated by the caller via normalization.
fn install_prefixes() -> Vec<PathBuf> {
    let mut prefixes = Vec::new();
    if let Some(p) = env::var_os("SWPL_PREFIX") {
        prefixes.push(PathBuf::from(p));
    }
    prefixes.push(pm::origin_prefix());
    prefixes.push(pm::global_prefix());
    prefixes
}

/// Sorted subdirectories of a `libraries/` tree (each entry is one
/// installable root containing a package directory). Returns an empty
/// vector when the tree does not exist.
fn sorted_library_dirs(libraries: &Path) -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = match fs::read_dir(libraries) {
        Ok(entries) => entries
            .flatten()
            .map(|entry| entry.path())
            .filter(|path| path.is_dir())
            .collect(),
        Err(_) => Vec::new(),
    };
    dirs.sort();
    dirs
}

impl ModuleResolver {
    pub fn new(project_root: impl Into<PathBuf>, stdlib_root: impl Into<PathBuf>) -> Self {
        let mut roots = vec![project_root.into()];
        if let Some(paths) = env::var_os("SWPL_PATH") {
            roots.extend(env::split_paths(&paths));
        }
        // Installed packages: venv site-packages first (highest priority),
        // then the running executable's prefix, then the user site.
        let mut site_dirs: Vec<PathBuf> = Vec::new();
        if let Some(site) = pm::active_venv_site_packages() {
            site_dirs.push(site);
        }
        for prefix in install_prefixes() {
            site_dirs.push(pm::prefix_site_packages(&prefix));
        }
        if let Some(user_site) = pm::user_site_packages() {
            if !site_dirs.contains(&user_site) {
                site_dirs.push(user_site);
            }
        }
        for site in &site_dirs {
            roots.push(site.clone());
            roots.extend(pm::expand_pth(site));
        }
        if let Some(path) = env::var_os("SWPL_STDLIB") {
            roots.push(PathBuf::from(path));
        }
        let stdlib_root_path: PathBuf = stdlib_root.into();
        // Source-checkout third-party libraries live in a sibling
        // `libraries/<pkg>/<pkg>/` tree next to this stdlib (see
        // libraries/README.md). Discovering them here means examples in a
        // checkout resolve `requests`/`rich`/`bs4`/... without requiring
        // SWPL_PATH to be set (bare `cargo test` in the workspace).
        // Installed layouts simply have no such directory, so this is a
        // no-op there; installed packages still resolve via site-packages.
        if let Some(parent) = stdlib_root_path.parent() {
            for entry in sorted_library_dirs(&parent.join("libraries")) {
                roots.push(entry);
            }
        }
        roots.push(stdlib_root_path.clone());
        if let Ok(exe) = env::current_exe() {
            if let Some(bin_dir) = exe.parent() {
                roots.push(bin_dir.join("..").join("share").join("swpl").join("stdlib"));
                // Also via the install prefix this exe belongs to.
                roots.push(bin_dir.join("..").join("stdlib"));
                roots.push(bin_dir.join("stdlib"));
            }
        }
        // Stdlib of the origin prefix a venv was created from (the venv
        // itself deliberately does not carry a copy of the stdlib).
        let origin = pm::origin_prefix();
        roots.push(origin.join("share").join("swpl").join("stdlib"));
        roots.push(origin.join("stdlib"));
        if let Ok(cwd) = env::current_dir() {
            for entry in sorted_library_dirs(&cwd.join("libraries")) {
                roots.push(entry);
            }
            roots.push(cwd.join("stdlib"));
        }
        let mut unique = Vec::new();
        for root in roots {
            let effective = if root.as_os_str().is_empty() {
                env::current_dir().unwrap_or_else(|_| PathBuf::from("."))
            } else {
                root
            };
            let normalized = effective.canonicalize().unwrap_or(effective);
            if !unique.contains(&normalized) {
                unique.push(normalized);
            }
        }
        // Stdlib roots for origin checks: the explicit root, SWPL_STDLIB,
        // and the exe-/origin-relative locations `new` searched above.
        // The working-directory `stdlib` fallback is deliberately not
        // added on its own: the caller passes it as the explicit root
        // when running from a source checkout (where it is the real
        // stdlib), and a user project's own `stdlib/` folder must not
        // silently become "implementation" code.
        let mut stdlib_roots: Vec<PathBuf> = Vec::new();
        let mut push_stdlib = |p: PathBuf| {
            let c = canonical_or_self(&p);
            if !stdlib_roots.contains(&c) {
                stdlib_roots.push(c);
            }
        };
        push_stdlib(stdlib_root_path);
        if let Some(path) = env::var_os("SWPL_STDLIB") {
            push_stdlib(PathBuf::from(path));
        }
        if let Ok(exe) = env::current_exe() {
            if let Some(bin_dir) = exe.parent() {
                push_stdlib(bin_dir.join("..").join("share").join("swpl").join("stdlib"));
                push_stdlib(bin_dir.join("..").join("stdlib"));
                push_stdlib(bin_dir.join("stdlib"));
            }
        }
        let origin = pm::origin_prefix();
        push_stdlib(origin.join("share").join("swpl").join("stdlib"));
        push_stdlib(origin.join("stdlib"));
        Self {
            roots: unique,
            stdlib_roots,
        }
    }

    /// True when `path` lives under a known stdlib root (implementation
    /// modules may define builtin-named wrapper functions).
    pub fn is_stdlib_path(&self, path: &Path) -> bool {
        let canonical = canonical_or_self(path);
        self.stdlib_roots
            .iter()
            .any(|root| canonical.starts_with(root) || path.starts_with(root))
    }

    #[allow(dead_code)]
    pub fn roots(&self) -> &[PathBuf] {
        &self.roots
    }

    #[allow(dead_code)]
    #[allow(clippy::result_large_err)]
    pub fn resolve(&self, import: &ImportDecl) -> Result<PathBuf, Diagnostic> {
        if import.level > 0 {
            return Err(Diagnostic::error(format!(
                "relative import '.{}' requires a known current package",
                import.module.join(".")
            )));
        }
        self.resolve_parts(&import.module)
    }

    #[allow(clippy::result_large_err)]
    pub fn resolve_parts(&self, parts: &[String]) -> Result<PathBuf, Diagnostic> {
        if parts.is_empty()
            || parts.iter().any(|part| {
                part.is_empty()
                    || part == "."
                    || part == ".."
                    || part.contains('/')
                    || part.contains('\\')
            })
        {
            return Err(Diagnostic::error(
                "invalid module path: module names must be dotted identifiers",
            ));
        }
        // CPython dotted stdlib spellings whose SWPL home is a flat module:
        // `os.path` is `posixpath` on Linux/Termux and `urllib.parse` is the
        // flat `urllib` module. Resolve them so Python-style code runs; any
        // name the flat module lacks still fails closed as an unknown member.
        let flat_alias: Option<&str> = match parts {
            [a, b] if a == "os" && b == "path" => Some("posixpath"),
            [a, b] if a == "urllib" && b == "parse" => Some("urllib"),
            _ => None,
        };
        if let Some(module) = flat_alias {
            for root in &self.roots {
                let candidate = root.join(module).with_extension("swpl");
                if candidate.is_file() {
                    return Ok(candidate);
                }
            }
        }
        let relative = parts
            .iter()
            .fold(PathBuf::new(), |path, part| path.join(part));
        for root in &self.roots {
            let candidate = root.join(&relative).with_extension("swpl");
            if candidate.is_file() {
                return Ok(candidate);
            }
            // Package entry-point conventions: mod.swpl and __init__.swpl.
            for entry in ["mod.swpl", "__init__.swpl"] {
                let init = root.join(&relative).join(entry);
                if init.is_file() {
                    return Ok(init);
                }
            }
        }
        // Offer the closest module that does exist (top-level names found
        // in the search roots), like a typo correction.
        let mut candidates: Vec<String> = Vec::new();
        for root in &self.roots {
            if let Ok(entries) = fs::read_dir(root) {
                for entry in entries.flatten() {
                    let path = entry.path();
                    if path.is_file() && path.extension().map(|e| e == "swpl").unwrap_or(false) {
                        if let Some(stem) = path.file_stem().and_then(|s| s.to_str()) {
                            candidates.push(stem.to_string());
                        }
                    } else if path.is_dir() {
                        if let Some(name) = path.file_name().and_then(|s| s.to_str()) {
                            candidates.push(name.to_string());
                        }
                    }
                }
            }
        }
        let refs: Vec<&str> = candidates.iter().map(String::as_str).collect();
        // Dotted CPython spellings with no flat-module equivalent: point at
        // the documented SWPL spelling instead of a typo suggestion.
        let known_flat: Option<(&'static str, &'static str)> = match parts {
            [a, b] if a == "http" && b == "client" => Some((
                "http",
                "SWPL's flat `http` module provides the client functions \
                 `http.request(...)` / `http.get(...)` / `http.post(...)` \
                 (there is no `HTTPConnection` class); write `import http`",
            )),
            _ => None,
        };
        let suggestion = match known_flat {
            Some((flat, _)) => Some(flat.to_string()),
            None => parts
                .first()
                .and_then(|first| crate::diagnostic::did_you_mean(first, refs)),
        };
        let help = match known_flat {
            Some((_, hint)) => format!(
                "check the spelling of the module name; {hint}; if the module lives elsewhere, add its directory to SWPL_PATH"
            ),
            None => "check the spelling of the module name; if the module lives elsewhere, add its directory to SWPL_PATH".to_string(),
        };
        Err(Diagnostic::error(format!("module '{}' not found", parts.join(".")))
            .with_note(format!(
                "searched {} location(s): project root, SWPL_PATH, venv/prefix/user site-packages (incl. *.pth), SWPL_STDLIB and installed stdlib",
                self.roots.len()
            ))
            .with_help(help)
            .with_suggestion(suggestion))
    }

    /// Dotted package parts containing `current_path`, e.g. `pkg` for
    /// `pkg/sub.swpl` and `pkg` for `pkg/__init__.swpl`, `[]` for a top-level
    /// file directly under a search root.
    pub fn package_parts(&self, current_path: &Path) -> Vec<String> {
        let canonical = current_path
            .canonicalize()
            .unwrap_or_else(|_| current_path.to_path_buf());
        let mut best: Option<Vec<String>> = None;
        for root in &self.roots {
            if root.as_os_str().is_empty() {
                continue;
            }
            let root_c = root.canonicalize().unwrap_or_else(|_| root.clone());
            if let Ok(rel) = canonical.strip_prefix(&root_c) {
                let mut parts: Vec<String> = rel
                    .parent()
                    .map(|p| {
                        p.components()
                            .filter_map(|c| match c {
                                std::path::Component::Normal(s) => {
                                    s.to_str().map(|s| s.to_string())
                                }
                                _ => None,
                            })
                            .collect()
                    })
                    .unwrap_or_default();
                // Prefer the longest root match (shortest package), so stdlib
                // files under `<project>/stdlib/x.swpl` yield `[]`, not `["stdlib"]`.
                let replace = match &best {
                    None => true,
                    Some(b) => parts.len() < b.len(),
                };
                if replace {
                    if canonical.file_name().and_then(|s| s.to_str()) == Some("__init__.swpl")
                        || canonical.file_name().and_then(|s| s.to_str()) == Some("mod.swpl")
                    {
                        // package includes the directory itself (already in parts)
                    }
                    best = Some(std::mem::take(&mut parts));
                }
            }
        }
        if let Some(b) = best {
            return b;
        }
        // Fallback: no search root contains the file.
        if canonical.file_name().and_then(|s| s.to_str()) == Some("__init__.swpl") {
            if let Some(parent) = canonical
                .parent()
                .and_then(|p| p.file_name())
                .and_then(|s| s.to_str())
            {
                return vec![parent.to_string()];
            }
        }
        Vec::new()
    }

    /// Absolute dotted parts for an import made from `current_path`,
    /// resolving `level` (leading dots) against the current package.
    #[allow(clippy::result_large_err)]
    pub fn resolved_parts(
        &self,
        import: &ImportDecl,
        current_path: &Path,
    ) -> Result<Vec<String>, Diagnostic> {
        if import.level == 0 {
            if import.module.is_empty() {
                return Err(Diagnostic::error(
                    "invalid module path: module names must be dotted identifiers",
                ));
            }
            return Ok(import.module.clone());
        }
        let mut base = self.package_parts(current_path);
        let drop = (import.level - 1) as usize;
        if drop > base.len() {
            return Err(Diagnostic::error(format!(
                "relative import beyond top-level package ('{}')",
                import.module.join(".")
            )));
        }
        base.truncate(base.len() - drop);
        base.extend(import.module.iter().cloned());
        if base.is_empty() {
            return Err(Diagnostic::error(
                "relative import resolves to an empty module path",
            ));
        }
        Ok(base)
    }

    #[allow(dead_code)]
    #[allow(clippy::result_large_err)]
    pub fn resolve_for(
        &self,
        import: &ImportDecl,
        current_path: &Path,
    ) -> Result<PathBuf, Diagnostic> {
        let parts = self.resolved_parts(import, current_path)?;
        self.resolve_parts(&parts)
    }

    #[allow(clippy::result_large_err)]
    pub fn load(&self, path: &Path) -> Result<String, Diagnostic> {
        fs::read_to_string(path).map_err(|e| {
            Diagnostic::error(format!("cannot read module '{}': {}", path.display(), e))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};
    fn temp_root() -> PathBuf {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path = env::temp_dir().join(format!("swpl-resolver-{}-{nonce}", std::process::id()));
        fs::create_dir_all(&path).unwrap();
        path
    }
    #[test]
    fn resolves_dotted_module_and_package_entry_points() {
        let root = temp_root();
        fs::create_dir_all(root.join("net/http")).unwrap();
        fs::write(root.join("net/http/__init__.swpl"), "").unwrap();
        let resolver = ModuleResolver {
            roots: vec![root.clone()],
            stdlib_roots: vec![],
        };
        let import = ImportDecl {
            module: vec!["net".into(), "http".into()],
            names: vec![],
            alias: None,
            level: 0,
        };
        assert_eq!(
            resolver.resolve(&import).unwrap(),
            root.join("net/http/__init__.swpl")
        );
        fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn rejects_module_path_traversal() {
        let resolver = ModuleResolver {
            roots: vec![],
            stdlib_roots: vec![],
        };
        let import = ImportDecl {
            module: vec!["..".into(), "secret".into()],
            names: vec![],
            alias: None,
            level: 0,
        };
        assert!(resolver
            .resolve(&import)
            .unwrap_err()
            .message
            .contains("invalid module path"));
    }
}
