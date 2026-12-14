//! Package manager and virtual environment support.
//!
//! Layout (decided in SWPL_DEV21_CHECKPOINT.md):
//! ```text
//! PREFIX (~/.local default, /usr/local, or a venv)
//! ├── bin/swpl
//! ├── share/swpl/
//! │   ├── stdlib/            <- shipped with SWPL, never touched by pm
//! │   └── site-packages/     <- `swpl install` (prefix/global)
//! └── lib/swpl/site-packages/  <- venv only, highest priority
//! ```
//! Windows spells the venv library directory `Lib` and the binary
//! directory `Scripts`.
//!
//! `swpl venv DIR` copies only the executable plus activate scripts and a
//! `swplvenv.cfg` marker (`home = <origin prefix>`). The stdlib is not
//! copied per venv; the resolver follows the marker back to the origin
//! prefix.

use std::{
    env, fs,
    path::{Path, PathBuf},
};

pub const SITE_PACKAGES_SEGMENTS: &[&str] = &["share", "swpl", "site-packages"];
#[allow(dead_code)]
pub const VENV_SITE_PACKAGES_SEGMENTS: &[&str] = &["lib", "swpl", "site-packages"];

#[cfg(windows)]
pub const VENV_LIB_SEGMENT: &str = "Lib";
#[cfg(not(windows))]
pub const VENV_LIB_SEGMENT: &str = "lib";

#[cfg(windows)]
pub const VENV_BIN_SEGMENT: &str = "Scripts";
#[cfg(not(windows))]
pub const VENV_BIN_SEGMENT: &str = "bin";

pub const EXE_NAME: &str = if cfg!(windows) { "swpl.exe" } else { "swpl" };

/// `<prefix>/share/swpl/site-packages` (prefix-global install target).
pub fn prefix_site_packages(prefix: &Path) -> PathBuf {
    let mut p = prefix.to_path_buf();
    for seg in SITE_PACKAGES_SEGMENTS {
        p.push(seg);
    }
    p
}

/// `<venv>/lib/swpl/site-packages` (or `Lib` on Windows).
pub fn venv_site_packages(venv_root: &Path) -> PathBuf {
    venv_root
        .join(VENV_LIB_SEGMENT)
        .join("swpl")
        .join("site-packages")
}

/// User site-packages: `~/.local/share/swpl/site-packages`.
pub fn user_site_packages() -> Option<PathBuf> {
    let home = env::var_os("HOME")
        .or_else(|| env::var_os("USERPROFILE"))
        .map(PathBuf::from)?;
    Some(prefix_site_packages(&home.join(".local")))
}

/// Parse a `swplvenv.cfg` file, returning the `home = ...` prefix.
pub fn read_venv_cfg_home(cfg_path: &Path) -> Option<PathBuf> {
    let text = fs::read_to_string(cfg_path).ok()?;
    for line in text.lines() {
        let mut parts = line.splitn(2, '=');
        let key = parts.next()?.trim();
        if key.eq_ignore_ascii_case("home") {
            let value = parts.next()?.trim();
            if !value.is_empty() {
                return Some(PathBuf::from(value));
            }
        }
    }
    None
}

/// Directory containing the currently running executable (`bin/` in an
/// install prefix, `Scripts/` on Windows, `target/debug/` in the repo).
pub fn exe_dir() -> Option<PathBuf> {
    env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.to_path_buf()))
}

/// Root of the venv containing the running executable, if any. Detected by
/// the `swplvenv.cfg` marker next to the executable's parent directory.
pub fn venv_root_from_exe() -> Option<PathBuf> {
    let dir = exe_dir()?;
    let root = dir.parent()?.to_path_buf();
    if root.join("swplvenv.cfg").is_file() {
        Some(root)
    } else {
        None
    }
}

/// Active venv root from `SWPL_VENV` / `VIRTUAL_ENV`, or from the exe.
pub fn active_venv_root() -> Option<PathBuf> {
    for var in ["SWPL_VENV", "VIRTUAL_ENV"] {
        if let Some(v) = env::var_os(var) {
            let p = PathBuf::from(v);
            if p.is_dir() {
                return Some(p);
            }
        }
    }
    venv_root_from_exe()
}

/// Site-packages directory of the active venv, if any.
pub fn active_venv_site_packages() -> Option<PathBuf> {
    active_venv_root().map(|root| venv_site_packages(&root))
}

/// The prefix this executable was installed under (or the repo root in a
/// dev checkout). Follows `swplvenv.cfg` back to the ultimate origin so a
/// venv created from a venv still points at the shipped stdlib.
pub fn origin_prefix() -> PathBuf {
    if let Some(root) = venv_root_from_exe() {
        if let Some(home) = read_venv_cfg_home(&root.join("swplvenv.cfg")) {
            return home;
        }
    }
    if let Some(dir) = exe_dir() {
        // Walk up looking for a shipped stdlib (install prefix or repo).
        let mut cur: Option<&Path> = Some(&dir);
        while let Some(p) = cur {
            if p.join("share").join("swpl").join("stdlib").is_dir() || p.join("stdlib").is_dir() {
                return p.to_path_buf();
            }
            cur = p.parent();
        }
        if let Some(parent) = dir.parent() {
            return parent.to_path_buf();
        }
    }
    default_user_prefix()
}

/// `~/.local` (the default install prefix).
pub fn default_user_prefix() -> PathBuf {
    if let Some(home) = env::var_os("HOME").or_else(|| env::var_os("USERPROFILE")) {
        return PathBuf::from(home).join(".local");
    }
    PathBuf::from(".local")
}

/// Prefix used for installs outside a venv: `$SWPL_PREFIX`, else the exe's
/// own prefix when it lives in a `bin/` directory, else `~/.local`.
pub fn global_prefix() -> PathBuf {
    if let Some(p) = env::var_os("SWPL_PREFIX") {
        return PathBuf::from(p);
    }
    if let Some(dir) = exe_dir() {
        if dir
            .file_name()
            .map(|n| n == VENV_BIN_SEGMENT)
            .unwrap_or(false)
            && venv_root_from_exe().is_none()
        {
            if let Some(parent) = dir.parent() {
                return parent.to_path_buf();
            }
        }
    }
    default_user_prefix()
}

/// Resolve where `swpl install` writes: an explicit target directory wins,
/// then the active venv, then the (possibly overridden) prefix.
pub fn install_target(prefix_override: Option<&Path>, target_override: Option<&Path>) -> PathBuf {
    if let Some(t) = target_override {
        return t.to_path_buf();
    }
    if prefix_override.is_none() {
        if let Some(site) = active_venv_site_packages() {
            return site;
        }
    }
    let prefix = prefix_override
        .map(|p| p.to_path_buf())
        .unwrap_or_else(global_prefix);
    prefix_site_packages(&prefix)
}

/// Expand `*.pth` files inside a site-packages directory, in filename
/// order. Empty lines and comments are skipped; lines starting with
/// `import` are ignored (no code execution). Relative paths resolve
/// against the site-packages directory.
pub fn expand_pth(site_dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let Ok(entries) = fs::read_dir(site_dir) else {
        return out;
    };
    let mut files: Vec<PathBuf> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().map(|x| x == "pth").unwrap_or(false))
        .collect();
    files.sort();
    for file in files {
        let Ok(text) = fs::read_to_string(&file) else {
            continue;
        };
        for line in text.lines() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') || line.starts_with("import ") {
                continue;
            }
            let p = PathBuf::from(line);
            out.push(if p.is_absolute() { p } else { site_dir.join(p) });
        }
    }
    out
}

/// Canonical `swpl.toml` manifest (the SWPL equivalent of Python's
/// `pyproject.toml` `[project]` table). Parsed by hand to avoid a TOML
/// dependency, but validated strictly: see `docs/LIBRARIES.md` for the
/// schema. Unknown keys inside `[package]` are rejected so typos cannot
/// silently pass; unknown top-level tables/keys produce warnings.
#[derive(Clone, Debug, Default)]
pub struct Manifest {
    pub name: Option<String>,
    pub version: Option<String>,
    pub description: Option<String>,
    pub license: Option<String>,
    pub packages: Vec<String>,
    pub dependencies: Vec<String>,
}

/// Keys allowed inside the `[package]` table. Anything else is an error.
const MANIFEST_KEYS: &[&str] = &[
    "name",
    "version",
    "description",
    "license",
    "packages",
    "dependencies",
];

fn strip_quotes(s: &str) -> String {
    let s = s.trim();
    if s.len() >= 2
        && ((s.starts_with('"') && s.ends_with('"')) || (s.starts_with('\'') && s.ends_with('\'')))
    {
        s[1..s.len() - 1].to_string()
    } else {
        s.to_string()
    }
}

/// Strip a trailing `#` comment that is not inside a quoted string.
fn strip_comment(line: &str) -> &str {
    let mut in_double = false;
    let mut in_single = false;
    for (i, c) in line.char_indices() {
        match c {
            '"' if !in_single => in_double = !in_double,
            '\'' if !in_double => in_single = !in_single,
            '#' if !in_double && !in_single => return &line[..i],
            _ => {}
        }
    }
    line
}

/// Strictly parse `swpl.toml` text. Returns the manifest plus non-fatal
/// warnings (unknown top-level tables/keys outside `[package]`).
pub fn parse_manifest_strict(text: &str) -> Result<(Manifest, Vec<String>), String> {
    #[derive(PartialEq, Clone, Copy)]
    enum Section {
        Top,
        Package,
        Other,
    }
    #[derive(PartialEq, Clone, Copy)]
    enum ListKey {
        Packages,
        Dependencies,
    }
    let mut manifest = Manifest::default();
    let mut warnings: Vec<String> = Vec::new();
    let mut section = Section::Top;
    let mut seen: Vec<&str> = Vec::new();
    let mut list_key: Option<ListKey> = None;
    let push_list = |manifest: &mut Manifest, key: ListKey, part: &str| {
        let part = part.trim();
        if !part.is_empty() {
            match key {
                ListKey::Packages => manifest.packages.push(strip_quotes(part)),
                ListKey::Dependencies => manifest.dependencies.push(strip_quotes(part)),
            }
        }
    };
    for (lineno, raw) in text.lines().enumerate() {
        let line = strip_comment(raw).trim();
        if line.is_empty() {
            continue;
        }
        if let Some(key) = list_key {
            let done = line.contains(']');
            let body = line.split(']').next().unwrap_or("");
            for part in body.split(',') {
                push_list(&mut manifest, key, part);
            }
            if done {
                list_key = None;
            }
            continue;
        }
        if line.starts_with('[') {
            let name = line.trim_matches(|c| c == '[' || c == ']').trim();
            if name == "package" {
                section = Section::Package;
            } else {
                if section != Section::Other {
                    warnings.push(format!(
                        "unknown table '[{name}]' in swpl.toml is ignored (only [package] is read)"
                    ));
                }
                section = Section::Other;
            }
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            if section == Section::Package {
                return Err(err(format!(
                    "swpl.toml line {}: expected 'key = value' inside [package], got '{line}'",
                    lineno + 1
                )));
            }
            continue;
        };
        let key = key.trim();
        let value = value.trim();
        if section != Section::Package {
            warnings.push(format!(
                "key '{key}' outside [package] in swpl.toml is ignored"
            ));
            continue;
        }
        if !MANIFEST_KEYS.contains(&key) {
            return Err(err(format!(
                "swpl.toml: unknown key '{key}' in [package] (allowed keys: {})",
                MANIFEST_KEYS.join(", ")
            )));
        }
        if seen.contains(&key) {
            return Err(err(format!(
                "swpl.toml: duplicate key '{key}' in [package]"
            )));
        }
        seen.push(match key {
            "name" => "name",
            "version" => "version",
            "description" => "description",
            "license" => "license",
            "packages" => "packages",
            _ => "dependencies",
        });
        let unterminated = (value.starts_with('"') && !(value.len() >= 2 && value.ends_with('"')))
            || (value.starts_with('\'') && !(value.len() >= 2 && value.ends_with('\'')));
        if unterminated {
            return Err(err(format!(
                "swpl.toml line {}: unterminated string for key '{key}'",
                lineno + 1
            )));
        }
        match key {
            "name" => manifest.name = Some(strip_quotes(value)),
            "version" => manifest.version = Some(strip_quotes(value)),
            "description" => manifest.description = Some(strip_quotes(value)),
            "license" => manifest.license = Some(strip_quotes(value)),
            "packages" | "dependencies" => {
                let list_key_one = if key == "packages" {
                    ListKey::Packages
                } else {
                    ListKey::Dependencies
                };
                if !value.starts_with('[') {
                    return Err(err(format!(
                        "swpl.toml: key '{key}' must be an array like [\"mod\"], got '{value}'"
                    )));
                }
                let inner = value.trim_start_matches('[');
                if !inner.contains(']') {
                    list_key = Some(list_key_one);
                }
                let inner = inner.trim_end_matches(']');
                for part in inner.split(',') {
                    push_list(&mut manifest, list_key_one, part);
                }
            }
            _ => unreachable!(),
        }
    }
    if list_key.is_some() {
        return Err(err("swpl.toml: unterminated array (missing ']')"));
    }
    Ok((manifest, warnings))
}

/// Lenient wrapper kept for tooling/tests: malformed manifests yield the
/// default (empty) manifest instead of an error.
#[allow(dead_code)]
pub fn parse_manifest_text(text: &str) -> Manifest {
    parse_manifest_strict(text)
        .map(|(m, _)| m)
        .unwrap_or_default()
}

/// Read and strictly parse `<dir>/swpl.toml`. A missing file is an error:
/// installable source trees must carry a manifest.
pub fn read_manifest_strict(dir: &Path) -> Result<(Manifest, Vec<String>), String> {
    let path = dir.join("swpl.toml");
    let text = fs::read_to_string(&path).map_err(|e| {
        err(format!(
            "no swpl.toml found in '{}': {e} (a package must contain a swpl.toml with [package] name and version; run 'swpl init <dir>' to create one)",
            dir.display()
        ))
    })?;
    parse_manifest_strict(&text).map_err(|e| format!("{}: {e}", path.display()))
}

/// Package (distribution) name: starts with a letter or `_`, then letters,
/// digits, `_`, or `-`; 1–64 chars, no separators or dots.
pub fn is_valid_package_name(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 64
        && s.chars()
            .next()
            .map(|c| c.is_ascii_alphabetic() || c == '_')
            .unwrap_or(false)
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}

/// Importable module name: a plain SWPL identifier.
pub fn is_valid_module_name(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 64
        && s.chars()
            .next()
            .map(|c| c.is_ascii_alphabetic() || c == '_')
            .unwrap_or(false)
        && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// SemVer `x.y.z` with optional `-prerelease` / `+build` suffixes.
pub fn is_valid_version(s: &str) -> bool {
    let (core, _build) = match s.split_once('+') {
        Some((c, b)) => {
            if b.is_empty()
                || !b.split('.').all(|id| {
                    !id.is_empty() && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
                })
            {
                return false;
            }
            (c, Some(b))
        }
        None => (s, None),
    };
    let (core, pre) = match core.split_once('-') {
        Some((c, p)) => (c, Some(p)),
        None => (core, None),
    };
    if let Some(pre) = pre {
        if pre.is_empty() {
            return false;
        }
        for id in pre.split('.') {
            if id.is_empty() || !id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
                return false;
            }
            if id.chars().all(|c| c.is_ascii_digit()) && id.len() > 1 && id.starts_with('0') {
                return false;
            }
        }
    }
    let parts: Vec<&str> = core.split('.').collect();
    parts.len() == 3
        && parts.iter().all(|p| {
            !p.is_empty()
                && p.chars().all(|c| c.is_ascii_digit())
                && !(p.len() > 1 && p.starts_with('0'))
        })
}

/// Validate a parsed manifest against the canonical `swpl.toml` schema.
pub fn validate_manifest(manifest: &Manifest) -> Result<(), String> {
    let name = manifest
        .name
        .as_deref()
        .ok_or_else(|| err("swpl.toml: [package] name is required (e.g. name = \"mylib\")"))?;
    if !is_valid_package_name(name) {
        return Err(err(format!(
            "swpl.toml: invalid package name '{name}' (must start with a letter or '_', then contain only letters, digits, '_' or '-', at most 64 chars)"
        )));
    }
    let version = manifest.version.as_deref().ok_or_else(|| {
        err("swpl.toml: [package] version is required (SemVer x.y.z, e.g. version = \"0.1.0\")")
    })?;
    if !is_valid_version(version) {
        return Err(err(format!(
            "swpl.toml: invalid version '{version}' (expected SemVer x.y.z with optional -prerelease/+build, e.g. \"1.2.3\")"
        )));
    }
    if let Some(d) = &manifest.description {
        if d.trim().is_empty() {
            return Err(err("swpl.toml: description must not be empty when present"));
        }
    }
    if let Some(l) = &manifest.license {
        if l.trim().is_empty() {
            return Err(err("swpl.toml: license must not be empty when present"));
        }
    }
    let mut seen_packages: Vec<&str> = Vec::new();
    for pkg in &manifest.packages {
        if !is_valid_module_name(pkg) {
            return Err(err(format!(
                "swpl.toml: invalid packages entry '{pkg}' (must be a plain module identifier: letters, digits, '_', not starting with a digit)"
            )));
        }
        if seen_packages.contains(&pkg.as_str()) {
            return Err(err(format!("swpl.toml: duplicate packages entry '{pkg}'")));
        }
        seen_packages.push(pkg.as_str());
    }
    for dep in &manifest.dependencies {
        if !is_valid_package_name(dep) {
            return Err(err(format!(
                "swpl.toml: invalid dependencies entry '{dep}' (plain package names only in this version, e.g. \"requests\")"
            )));
        }
    }
    Ok(())
}

/// Top-level importable items of a source tree: every `*.swpl` file plus
/// every directory containing `__init__.swpl` or `mod.swpl`. When the
/// manifest lists `packages`, exactly those names are used.
#[allow(clippy::if_same_then_else)]
pub fn discover_packages(src: &Path, manifest: &Manifest) -> Vec<PathBuf> {
    let mut items = Vec::new();
    let push = |p: PathBuf, items: &mut Vec<PathBuf>| {
        if !items.contains(&p) {
            items.push(p);
        }
    };
    if !manifest.packages.is_empty() {
        for name in &manifest.packages {
            // Defense in depth: never let a manifest entry escape `src`.
            if !is_valid_module_name(name) {
                continue;
            }
            let file = src.join(format!("{name}.swpl"));
            let dir = src.join(name);
            if file.is_file() {
                push(file, &mut items);
            } else if dir.is_dir() {
                push(dir, &mut items);
            }
        }
        return items;
    }
    if let Ok(entries) = fs::read_dir(src) {
        let mut paths: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
        paths.sort();
        for path in paths {
            if path.is_file() && path.extension().map(|x| x == "swpl").unwrap_or(false) {
                push(path, &mut items);
            } else if path.is_dir()
                && (path.join("__init__.swpl").is_file() || path.join("mod.swpl").is_file())
            {
                push(path, &mut items);
            }
        }
    }
    items
}

fn err(msg: impl Into<String>) -> String {
    msg.into()
}

fn count_files(path: &Path) -> u64 {
    let Ok(meta) = fs::symlink_metadata(path) else {
        return 0;
    };
    if !meta.is_dir() {
        return 1;
    }
    let mut total = 0u64;
    if let Ok(entries) = fs::read_dir(path) {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            if matches!(name.as_str(), ".git" | "build" | "__pycache__") {
                continue;
            }
            total += count_files(&entry.path());
        }
    }
    total
}

/// Find a symbolic link anywhere inside `path` (skipping the same excluded
/// directories as the copy step). Installs refuse symlink content so a
/// hostile tree cannot smuggle files from outside the package (or into
/// the site-packages tree) through a link.
fn find_symlink(path: &Path) -> Option<PathBuf> {
    let meta = fs::symlink_metadata(path).ok()?;
    if meta.file_type().is_symlink() {
        return Some(path.to_path_buf());
    }
    if meta.is_dir() {
        if let Ok(entries) = fs::read_dir(path) {
            let mut paths: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
            paths.sort();
            for entry in paths {
                let name = entry
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .to_string();
                if matches!(name.as_str(), ".git" | "build" | "__pycache__") {
                    continue;
                }
                if let Some(found) = find_symlink(&entry) {
                    return Some(found);
                }
            }
        }
    }
    None
}

fn copy_recursive(
    src: &Path,
    dst: &Path,
    site: &Path,
    record: &mut Vec<PathBuf>,
    progress: &mut crate::progress::Progress,
) -> Result<(), String> {
    let meta = fs::symlink_metadata(src)
        .map_err(|e| err(format!("cannot stat '{}': {e}", src.display())))?;
    if meta.file_type().is_symlink() {
        return Err(err(format!(
            "refusing to copy symbolic link '{}' (packages must contain regular files and directories only)",
            src.display()
        )));
    }
    if meta.is_dir() {
        fs::create_dir_all(dst)
            .map_err(|e| err(format!("cannot create '{}': {e}", dst.display())))?;
        let mut entries: Vec<PathBuf> = fs::read_dir(src)
            .map_err(|e| err(format!("cannot read '{}': {e}", src.display())))?
            .flatten()
            .map(|e| e.path())
            .collect();
        entries.sort();
        for entry in entries {
            let name = entry
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .to_string();
            if matches!(name.as_str(), ".git" | "build" | "__pycache__") {
                continue;
            }
            copy_recursive(&entry, &dst.join(&name), site, record, progress)?;
        }
        Ok(())
    } else {
        if let Some(parent) = dst.parent() {
            fs::create_dir_all(parent)
                .map_err(|e| err(format!("cannot create '{}': {e}", parent.display())))?;
        }
        fs::copy(src, dst).map_err(|e| {
            err(format!(
                "cannot copy '{}' -> '{}': {e}",
                src.display(),
                dst.display()
            ))
        })?;
        if let Ok(rel) = dst.strip_prefix(site) {
            record.push(rel.to_path_buf());
        }
        progress.inc(1);
        Ok(())
    }
}

/// One installed top-level item, as tracked by its `<name>.swplpkg` marker.
#[derive(Clone, Debug)]
pub struct InstalledItem {
    pub name: String,
    pub package_name: String,
    pub version: String,
    pub source: PathBuf,
    pub editable: bool,
    pub pth_file: Option<String>,
    pub files: Vec<PathBuf>,
}

impl InstalledItem {
    fn write_marker(&self, site: &Path) -> Result<PathBuf, String> {
        let marker = site.join(format!("{}.swplpkg", self.name));
        let mut text = format!(
            "name={}\npackage={}\nversion={}\nsource={}\neditable={}\n",
            self.name,
            self.package_name,
            self.version,
            self.source.display(),
            self.editable
        );
        if let Some(pth) = &self.pth_file {
            text.push_str(&format!("pth={pth}\n"));
        }
        for f in &self.files {
            text.push_str(&format!("file={}\n", f.display()));
        }
        fs::write(&marker, text)
            .map_err(|e| err(format!("cannot write '{}': {e}", marker.display())))?;
        Ok(marker)
    }
}

pub fn read_marker(path: &Path) -> Option<InstalledItem> {
    let text = fs::read_to_string(path).ok()?;
    let mut item = InstalledItem {
        name: String::new(),
        package_name: String::new(),
        version: String::new(),
        source: PathBuf::new(),
        editable: false,
        pth_file: None,
        files: Vec::new(),
    };
    for line in text.lines() {
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        match key.trim() {
            "name" => item.name = value.trim().to_string(),
            "package" => item.package_name = value.trim().to_string(),
            "version" => item.version = value.trim().to_string(),
            "source" => item.source = PathBuf::from(value.trim()),
            "editable" => item.editable = value.trim() == "true",
            "pth" => item.pth_file = Some(value.trim().to_string()),
            "file" => item.files.push(PathBuf::from(value.trim())),
            _ => {}
        }
    }
    if item.name.is_empty() {
        return None;
    }
    if item.package_name.is_empty() {
        item.package_name = item.name.clone();
    }
    Some(item)
}

pub fn list_markers(site: &Path) -> Vec<InstalledItem> {
    let mut items = Vec::new();
    if let Ok(entries) = fs::read_dir(site) {
        let mut paths: Vec<PathBuf> = entries
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.extension().map(|x| x == "swplpkg").unwrap_or(false))
            .collect();
        paths.sort();
        for p in paths {
            if let Some(item) = read_marker(&p) {
                items.push(item);
            }
        }
    }
    items
}

fn remove_path_quiet(path: &Path) {
    if path.is_dir() {
        let _ = fs::remove_dir_all(path);
    } else {
        let _ = fs::remove_file(path);
    }
}

/// Validate a `#subdir=` fragment: a relative path that stays inside the
/// cloned tree (no absolute paths, no `..`, no backslash tricks).
pub fn validate_subdir(subdir: &str) -> Result<(), String> {
    if subdir == "." {
        return Ok(()); // repository root
    }
    let p = Path::new(subdir);
    if subdir.is_empty()
        || p.is_absolute()
        || subdir.contains('\\')
        || subdir
            .split('/')
            .any(|c| c.is_empty() || c == "." || c == "..")
    {
        return Err(err(format!(
            "invalid #subdir='{subdir}' (must be a relative path inside the repository, e.g. #subdir=pkg)"
        )));
    }
    Ok(())
}

/// Install a local source tree (or a single `.swpl` file) into `site`.
/// Editable installs write only a `.pth` file pointing at the source.
#[allow(dead_code)]
pub fn install_path(
    src: &Path,
    site: &Path,
    editable: bool,
    subdir: Option<&str>,
) -> Result<Vec<String>, String> {
    install_path_opts(src, site, editable, subdir, false)
}

/// Same as `install_path`, optionally as a dry run: everything is
/// validated and the install plan is printed, but nothing is written
/// (the site-packages directory is not even created).
pub fn install_path_opts(
    src: &Path,
    site: &Path,
    editable: bool,
    subdir: Option<&str>,
    dry_run: bool,
) -> Result<Vec<String>, String> {
    if let Some(sub) = subdir {
        validate_subdir(sub)?;
    }
    let mut root = src.to_path_buf();
    if let Some(sub) = subdir {
        root = root.join(sub);
    }
    if !root.exists() {
        return Err(err(format!("source '{}' does not exist", root.display())));
    }
    // Canonicalize so .pth entries stay valid from any cwd.
    let root = root.canonicalize().unwrap_or(root);

    let (src_dir, single_file) = if root.is_file() {
        (
            root.parent()
                .map(|p| p.to_path_buf())
                .unwrap_or_else(|| PathBuf::from(".")),
            Some(root.clone()),
        )
    } else {
        (root.clone(), None)
    };

    // Directory installs are library installs and must follow the
    // canonical format: a valid swpl.toml is required, exactly like a
    // Python sdist needs pyproject.toml. A single `.swpl` file is the one
    // documented ad-hoc exception (a lone module, no manifest needed;
    // a sibling swpl.toml, when present, is still validated and used).
    let (package_name, version, manifest) = if let Some(file) = &single_file {
        let stem = file
            .file_stem()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_default();
        if !is_valid_module_name(&stem) {
            return Err(err(format!(
                "invalid module name '{stem}' from '{}' (must be a plain identifier)",
                file.display()
            )));
        }
        if src_dir.join("swpl.toml").is_file() {
            let (m, warnings) = read_manifest_strict(&src_dir)?;
            for w in &warnings {
                eprintln!("warning: {w}");
            }
            validate_manifest(&m)?;
            let v = m.version.clone().unwrap();
            let n = m.name.clone().unwrap_or_else(|| stem.clone());
            (n, v, m)
        } else {
            (stem.clone(), "0.1.0".to_string(), Manifest::default())
        }
    } else {
        let (m, warnings) = read_manifest_strict(&src_dir)?;
        for w in &warnings {
            eprintln!("warning: {w}");
        }
        validate_manifest(&m)?;
        let v = m.version.clone().unwrap();
        let n = m.name.clone().unwrap();
        (n, v, m)
    };
    if !manifest.dependencies.is_empty() {
        eprintln!(
            "note: package '{}' declares dependencies [{}]; dependency resolution is not performed by this version - install them separately",
            package_name,
            manifest.dependencies.join(", ")
        );
    }

    let items: Vec<PathBuf> = match &single_file {
        Some(f) => vec![f.clone()],
        None => discover_packages(&src_dir, &manifest),
    };
    if items.is_empty() {
        return Err(err(format!(
            "no SWPL modules found in '{}' (expected *.swpl files or packages with __init__.swpl/mod.swpl)",
            src_dir.display()
        )));
    }
    if single_file.is_none() && !manifest.packages.is_empty() {
        // Every declared package must exist; a typo must not silently
        // install only half of the library.
        let mut missing: Vec<String> = Vec::new();
        for name in &manifest.packages {
            let present = items.iter().any(|p| {
                p.file_name()
                    .map(|f| f.to_string_lossy().to_string())
                    .map(|f| f == *name || f == format!("{name}.swpl"))
                    .unwrap_or(false)
            });
            if !present {
                missing.push(name.clone());
            }
        }
        if !missing.is_empty() {
            return Err(err(format!(
                "swpl.toml declares packages [{}] but {} not found in '{}'",
                manifest.packages.join(", "),
                format!("missing: {}", missing.join(", ")),
                src_dir.display()
            )));
        }
    }
    for item_path in &items {
        let item_name = item_path
            .file_stem()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_default();
        if !is_valid_module_name(&item_name) {
            return Err(err(format!(
                "invalid module/package name '{item_name}' in '{}' (must be a plain identifier)",
                item_path.display()
            )));
        }
    }
    if !editable {
        for item_path in &items {
            if let Some(link) = find_symlink(item_path) {
                return Err(err(format!(
                    "refusing to install: symbolic link '{}' inside '{}' (packages must contain regular files and directories only)",
                    link.display(),
                    item_path.display()
                )));
            }
        }
    }

    if dry_run {
        println!(
            "Dry run: would install package '{}' version {} ({}) from '{}' into '{}':",
            package_name,
            version,
            if editable { "editable" } else { "copy" },
            src_dir.display(),
            site.display()
        );
        for item_path in &items {
            let item_name = item_path
                .file_stem()
                .map(|s| s.to_string_lossy().to_string())
                .unwrap_or_default();
            if editable {
                println!("  {} (editable .pth -> {})", item_name, src_dir.display());
            } else {
                println!(
                    "  {} ({} file(s) -> {})",
                    item_name,
                    count_files(item_path),
                    site.join(item_path.file_name().unwrap_or_default())
                        .display()
                );
            }
        }
        println!("Dry run: nothing was written.");
        return Ok(items
            .iter()
            .map(|p| {
                p.file_stem()
                    .map(|s| s.to_string_lossy().to_string())
                    .unwrap_or_default()
            })
            .collect());
    }

    fs::create_dir_all(site)
        .map_err(|e| err(format!("cannot create '{}': {e}", site.display())))?;

    let total_files: u64 = if editable {
        items.len() as u64
    } else {
        items.iter().map(|p| count_files(p)).sum()
    };
    let mut progress =
        crate::progress::Progress::new(format!("Installing {}", package_name), total_files);
    let mut installed = Vec::new();
    for item_path in &items {
        let item_name = item_path
            .file_stem()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_else(|| "module".to_string());
        // Reinstalling an item replaces any previous installation of it
        // (copy <-> editable), so no orphaned files or .pth entries remain.
        let _ = uninstall(&item_name, site);
        let step = (|| -> Result<(), String> {
            if editable {
                let pth_name = format!("{item_name}.pth");
                let pth_path = site.join(&pth_name);
                fs::write(&pth_path, format!("{}\n", src_dir.display()))
                    .map_err(|e| err(format!("cannot write '{}': {e}", pth_path.display())))?;
                let record = InstalledItem {
                    name: item_name.clone(),
                    package_name: package_name.clone(),
                    version: version.clone(),
                    source: src_dir.clone(),
                    editable: true,
                    pth_file: Some(pth_name),
                    files: Vec::new(),
                };
                record.write_marker(site)?;
            } else {
                let mut files = Vec::new();
                copy_recursive(
                    item_path,
                    &site.join(item_path.file_name().unwrap_or_default()),
                    site,
                    &mut files,
                    &mut progress,
                )?;
                let record = InstalledItem {
                    name: item_name.clone(),
                    package_name: package_name.clone(),
                    version: version.clone(),
                    source: src_dir.clone(),
                    editable: false,
                    pth_file: None,
                    files,
                };
                record.write_marker(site)?;
            }
            Ok(())
        })();
        if let Err(e) = step {
            progress.abandon();
            return Err(e);
        }
        if editable {
            progress.inc(1);
        }
        println!(
            "Installed {} {} ({})",
            item_name,
            version,
            if editable { "editable" } else { "copy" }
        );
        installed.push(item_name);
    }
    progress.finish();
    Ok(installed)
}

/// Parse `git+<url>[@<ref>][#subdir=<path>]`.
pub struct GitSpec {
    pub url: String,
    pub git_ref: Option<String>,
    pub subdir: Option<String>,
}

/// Validate a `git+` URL before it is handed to `git clone` (always as a
/// single argv element, never through a shell). Rejects option injection
/// (`--upload-pack=...`, `-c ...`), ext-transport commands (`ext::sh -c`),
/// embedded credentials, whitespace/control characters, and schemes
/// outside the allowlist.
fn validate_git_url(url: &str) -> Result<(), String> {
    let bad = |why: &str| err(format!("unsafe or invalid git URL '{url}': {why}"));
    if url.is_empty() {
        return Err(bad("empty URL"));
    }
    if url.starts_with('-') {
        return Err(bad("URL must not start with '-' (option injection)"));
    }
    if url.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err(bad("URL must not contain whitespace or control characters"));
    }
    if url.contains("--upload-pack")
        || url.contains("--config")
        || url.contains("::") && !url.contains("://")
    {
        return Err(bad("URL contains a forbidden git option or transport"));
    }
    if let Some(scheme) = url.split("://").next().filter(|_| url.contains("://")) {
        match scheme {
            "http" | "https" | "git" | "ssh" | "file" => {}
            other => {
                return Err(bad(&format!(
                    "unsupported scheme '{other}://' (allowed: https, http, git, ssh, file)"
                )))
            }
        }
        let authority = url
            .split("://")
            .nth(1)
            .unwrap_or("")
            .split('/')
            .next()
            .unwrap_or("");
        if authority.contains('@') {
            let creds = authority.rsplit_once('@').map(|(u, _)| u).unwrap_or("");
            if creds.contains(':') {
                return Err(bad("embedded credentials (user:password@) are not allowed; use a credential helper or SSH instead"));
            }
            if (scheme == "http" || scheme == "https") && authority.contains('@') {
                return Err(bad("embedded userinfo is not allowed for http(s) URLs; use a credential helper instead"));
            }
        }
        Ok(())
    } else if url.contains('@') && url.contains(':') {
        // scp-like syntax: [user@]host:path -- the '@' must precede the ':'
        let at = url.find('@').unwrap_or(0);
        let colon = url.find(':').unwrap_or(0);
        if at > colon {
            return Err(bad("malformed scp-like URL (expected [user@]host:path)"));
        }
        Ok(())
    } else {
        Err(bad("expected a URL like https://host/repo.git, ssh://git@host/repo.git, file:///path, or git@host:owner/repo.git"))
    }
}

/// Validate a git ref (branch/tag/SHA) that will be passed to
/// `git checkout`: no leading '-', no `..`, no whitespace/control or
/// refspec metacharacters.
fn validate_git_ref(git_ref: &str) -> Result<(), String> {
    let bad = || {
        err(format!(
            "invalid git ref '{git_ref}' (expected a branch, tag, or commit SHA without spaces, '..', or leading '-')"
        ))
    };
    if git_ref.is_empty()
        || git_ref.starts_with('-')
        || git_ref.contains("..")
        || git_ref.ends_with('/')
        || git_ref.ends_with('.')
        || git_ref.chars().any(|c| {
            c.is_whitespace()
                || c.is_control()
                || matches!(c, '~' | '^' | ':' | '?' | '*' | '[' | '\\')
        })
    {
        return Err(bad());
    }
    Ok(())
}

pub fn parse_git_spec(spec: &str) -> Result<GitSpec, String> {
    let rest = spec
        .strip_prefix("git+")
        .ok_or_else(|| err("not a git spec"))?;
    let (main, fragment) = match rest.split_once('#') {
        Some((m, f)) => (m, Some(f)),
        None => (rest, None),
    };
    let mut subdir = None;
    if let Some(frag) = fragment {
        for part in frag.split('&') {
            if let Some(v) = part.strip_prefix("subdir=") {
                if subdir.is_some() {
                    return Err(err(format!(
                        "invalid git spec '{spec}': duplicate #subdir="
                    )));
                }
                validate_subdir(v)?;
                subdir = Some(v.to_string());
            } else if !part.is_empty() {
                return Err(err(format!(
                    "invalid git spec '{spec}': unsupported fragment '#{part}' (only #subdir= is supported)"
                )));
            }
        }
    }
    // Split the ref: it is the last '@' inside the *path* portion of the
    // URL. For scheme URLs the path starts at the first '/' after the
    // authority; for scp-like `git@host:path` it starts after the ':'.
    // This keeps `ssh://git@host/repo` (no ref) and `git@host:repo.git`
    // (no ref) intact instead of mistaking the user '@' for a ref.
    let path_start = if let Some(scheme_end) = main.find("://") {
        match main[scheme_end + 3..].find('/') {
            Some(off) => scheme_end + 3 + off,
            None => main.len(),
        }
    } else if let Some(colon) = main.find(':') {
        colon + 1
    } else {
        0
    };
    let (url, git_ref) = match main.rfind('@') {
        Some(at) if at >= path_start && at + 1 < main.len() => {
            (main[..at].to_string(), Some(main[at + 1..].to_string()))
        }
        _ => (main.to_string(), None),
    };
    if url.is_empty() {
        return Err(err(format!("invalid git spec '{spec}'")));
    }
    validate_git_url(&url)?;
    if let Some(r) = &git_ref {
        validate_git_ref(r)?;
    }
    Ok(GitSpec {
        url,
        git_ref,
        subdir,
    })
}

fn run_command(program: &str, args: &[&str]) -> Result<(), String> {
    let status = std::process::Command::new(program)
        .args(args)
        .status()
        .map_err(|e| err(format!("cannot run '{program}': {e}")))?;
    if status.success() {
        Ok(())
    } else {
        Err(err(format!(
            "'{program} {}' failed with {status}",
            args.join(" ")
        )))
    }
}

/// Install from a `git+...` spec by cloning into a temp directory.
#[allow(dead_code)]
pub fn install_git(spec: &GitSpec, site: &Path, editable: bool) -> Result<Vec<String>, String> {
    install_git_opts(spec, site, editable, false)
}

/// Same as `install_git`, optionally as a dry run (clone and validate,
/// but write nothing into the site-packages tree).
pub fn install_git_opts(
    spec: &GitSpec,
    site: &Path,
    editable: bool,
    dry_run: bool,
) -> Result<Vec<String>, String> {
    // Re-validate: a GitSpec may be constructed programmatically.
    validate_git_url(&spec.url)?;
    if let Some(r) = &spec.git_ref {
        validate_git_ref(r)?;
    }
    if let Some(sub) = &spec.subdir {
        validate_subdir(sub)?;
    }
    // Editable git installs need a persistent checkout (a .pth pointing
    // at a temp directory deleted right after would be useless), so --
    // like pip -- they clone into a per-user source directory keyed by a
    // hash of URL+ref. Copy-mode and dry-run clones are temporary.
    let persistent = editable && !dry_run;
    let (clone_dir, clone_parent) = if persistent {
        let dir = editable_git_dir(&spec.url, spec.git_ref.as_deref());
        if let Some(parent) = dir.parent() {
            let _ = fs::create_dir_all(parent);
        }
        (dir, false)
    } else {
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        (
            env::temp_dir().join(format!("swpl-pm-{}-{nonce}", std::process::id())),
            true,
        )
    };
    if clone_parent {
        let _ = fs::remove_dir_all(&clone_dir);
    }
    let result = (|| {
        let reuse = clone_dir.join(".git").is_dir();
        if persistent && reuse {
            // Refresh the existing editable checkout in place.
            run_command(
                "git",
                &[
                    "-C",
                    &clone_dir.to_string_lossy(),
                    "fetch",
                    "--quiet",
                    "origin",
                ],
            )?;
            if let Some(git_ref) = &spec.git_ref {
                git_checkout(&clone_dir, git_ref, &spec.url)?;
            }
        } else {
            if persistent && clone_dir.exists() {
                return Err(err(format!(
                    "editable checkout '{}' already exists and is not a git clone; remove it manually or pick another URL/ref",
                    clone_dir.display()
                )));
            }
            let mut cloning = crate::progress::Progress::new(format!("Cloning {}", spec.url), 0);
            // argv-only invocation, `--` before the URL so a URL can never
            // be reinterpreted as a git-clone option.
            let cloned = run_command(
                "git",
                &[
                    "clone",
                    "--quiet",
                    "--",
                    &spec.url,
                    &clone_dir.to_string_lossy(),
                ],
            );
            match &cloned {
                Ok(()) => cloning.finish(),
                Err(_) => cloning.abandon(),
            }
            cloned?;
            if let Some(git_ref) = &spec.git_ref {
                git_checkout(&clone_dir, git_ref, &spec.url)?;
            }
        }
        install_path_opts(&clone_dir, site, editable, spec.subdir.as_deref(), dry_run)
    })();
    if clone_parent {
        let _ = fs::remove_dir_all(&clone_dir);
    }
    result
}

fn git_checkout(dir: &Path, git_ref: &str, url: &str) -> Result<(), String> {
    // A missing ref is fatal: silently installing HEAD instead of the
    // requested tag/branch would be a wrong-version install.
    run_command(
        "git",
        &["-C", &dir.to_string_lossy(), "checkout", "--quiet", git_ref],
    )
    .map_err(|e| err(format!("cannot check out ref '{git_ref}' of '{url}': {e}")))
}

/// Persistent editable-checkout directory for a `git+` URL+ref:
/// `$SWPL_SRC_DIR` or `~/.local/share/swpl/src`, named `<repo>-<hash>`.
fn editable_git_dir(url: &str, git_ref: Option<&str>) -> PathBuf {
    let base = env::var_os("SWPL_SRC_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| default_user_prefix().join("share/swpl/src"));
    let tail = url
        .rsplit(['/', ':'])
        .next()
        .unwrap_or("repo")
        .trim_end_matches(".git");
    let slug: String = tail
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-') {
                c
            } else {
                '-'
            }
        })
        .take(40)
        .collect();
    let slug = if slug.is_empty() {
        "repo".to_string()
    } else {
        slug
    };
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    let material = format!("{url}@{}\0", git_ref.unwrap_or(""));
    for &byte in material.as_bytes() {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    base.join(format!("{slug}-{hash:016x}"))
}

/// Marker-stored relative paths must stay inside the site-packages tree:
/// an absolute path or a `..` component is never removed.
fn marker_path_is_safe(rel: &Path) -> bool {
    !rel.is_absolute()
        && rel.components().all(|c| {
            matches!(
                c,
                std::path::Component::Normal(_) | std::path::Component::CurDir
            )
        })
}

/// Uninstall by package (manifest) name or top-level module name.
pub fn uninstall(name: &str, site: &Path) -> Result<usize, String> {
    if !is_valid_package_name(name) {
        return Err(err(format!(
            "invalid package name '{name}' for uninstall (plain names only; no path separators)"
        )));
    }
    let markers = list_markers(site);
    let matched: Vec<&InstalledItem> = markers
        .iter()
        .filter(|m| m.name == name || m.package_name == name)
        .collect();
    if matched.is_empty() {
        // Fallback: remove a bare top-level item even without a marker.
        let file = site.join(format!("{name}.swpl"));
        let dir = site.join(name);
        if file.is_file() || dir.is_dir() {
            remove_path_quiet(&file);
            remove_path_quiet(&dir);
            println!("Removed {name}");
            return Ok(1);
        }
        return Err(err(format!(
            "package '{name}' is not installed in '{}'",
            site.display()
        )));
    }
    let mut count = 0;
    for item in matched {
        if let Some(pth) = &item.pth_file {
            let pth_path = Path::new(pth);
            if pth_path
                .parent()
                .map(|p| p.as_os_str().is_empty())
                .unwrap_or(true)
            {
                let _ = fs::remove_file(site.join(pth_path));
            } else {
                eprintln!("warning: refusing to remove unsafe .pth entry '{pth}' from marker");
            }
        }
        // Remove files deepest-first so directories empty out.
        let mut files = item.files.clone();
        files.sort_by_key(|p| std::cmp::Reverse(p.components().count()));
        let mut dirs: Vec<PathBuf> = Vec::new();
        for f in &files {
            if !marker_path_is_safe(f) {
                eprintln!(
                    "warning: refusing to remove unsafe path '{}' recorded in marker for '{}'",
                    f.display(),
                    item.name
                );
                continue;
            }
            let abs = site.join(f);
            if let Some(parent) = f.parent() {
                if !parent.as_os_str().is_empty() {
                    dirs.push(parent.to_path_buf());
                }
            }
            let _ = fs::remove_file(&abs);
        }
        dirs.sort_by_key(|p| std::cmp::Reverse(p.components().count()));
        for d in dirs {
            let _ = fs::remove_dir(site.join(&d));
        }
        let _ = fs::remove_file(site.join(format!("{}.swplpkg", item.name)));
        println!("Removed {} {}", item.name, item.version);
        count += 1;
    }
    Ok(count)
}

pub fn print_list(site: &Path) {
    let items = list_markers(site);
    if items.is_empty() {
        println!("No packages installed in '{}'.", site.display());
        return;
    }
    // Group by package so multi-module packages print once.
    let mut seen: Vec<String> = Vec::new();
    for item in &items {
        let key = format!("{}\0{}", item.package_name, item.version);
        if seen.contains(&key) {
            continue;
        }
        seen.push(key);
        let kind = if item.editable { "editable" } else { "copy" };
        println!(
            "{} {} [{}] ({})",
            item.package_name,
            item.version,
            kind,
            item.source.display()
        );
    }
}

/// Create a virtual environment at `path`: copy the executable, write
/// activate scripts and `swplvenv.cfg`, create the site-packages dir.
pub fn create_venv(path: &Path) -> Result<(), String> {
    // The venv path is interpolated into activation scripts; refuse any
    // character that could break out of those quoted contexts.
    let path_s = path.display().to_string();
    if path_s
        .chars()
        .any(|c| matches!(c, '"' | '\'' | '`' | '$' | '\\' | '\n' | '\r'))
    {
        return Err(err(format!(
            "venv path '{path_s}' contains characters that are unsafe in activation scripts (\" ' ` $ \\)"
        )));
    }
    let exe =
        env::current_exe().map_err(|e| err(format!("cannot locate current executable: {e}")))?;
    let home = origin_prefix();
    let bin = path.join(VENV_BIN_SEGMENT);
    let site = venv_site_packages(path);
    fs::create_dir_all(&bin).map_err(|e| err(format!("cannot create '{}': {e}", bin.display())))?;
    fs::create_dir_all(&site)
        .map_err(|e| err(format!("cannot create '{}': {e}", site.display())))?;

    let target_exe = bin.join(EXE_NAME);
    fs::copy(&exe, &target_exe).map_err(|e| {
        err(format!(
            "cannot copy executable to '{}': {e}",
            target_exe.display()
        ))
    })?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&target_exe, fs::Permissions::from_mode(0o755));
    }

    let prompt = path
        .file_name()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| "venv".to_string());
    let cfg_text = format!(
        "home = {}\ninclude-system-site-packages = false\nprompt = {}\n",
        home.display(),
        prompt
    );
    fs::write(path.join("swplvenv.cfg"), cfg_text)
        .map_err(|e| err(format!("cannot write swplvenv.cfg: {e}")))?;

    write_activate_scripts(path, &bin)?;
    println!(
        "Created venv at '{}' (home: {})",
        path.display(),
        home.display()
    );
    Ok(())
}

fn write_activate_scripts(root: &Path, bin: &Path) -> Result<(), String> {
    let root_s = root.display().to_string();
    let bin_s = bin.display().to_string();
    let sh = format!(
        "# SWPL venv activation (POSIX shell).\n# Usage: . {bin_s}/activate\nVIRTUAL_ENV=\"{root_s}\"\nexport VIRTUAL_ENV\nSWPL_VENV=\"{root_s}\"\nexport SWPL_VENV\nPATH=\"{bin_s}:$PATH\"\nexport PATH\n"
    );
    fs::write(bin.join("activate"), sh).map_err(|e| err(format!("cannot write activate: {e}")))?;
    let ps1 = format!(
        "# SWPL venv activation (PowerShell).\n$env:VIRTUAL_ENV = \"{root_s}\"\n$env:SWPL_VENV = \"{root_s}\"\n$env:PATH = \"{bin_s};\" + $env:PATH\n"
    );
    fs::write(bin.join("activate.ps1"), ps1)
        .map_err(|e| err(format!("cannot write activate.ps1: {e}")))?;
    let bat = format!(
        "@echo off\r\nset VIRTUAL_ENV={root_s}\r\nset SWPL_VENV={root_s}\r\nset PATH={bin_s};%PATH%\r\n"
    );
    fs::write(bin.join("activate.bat"), bat)
        .map_err(|e| err(format!("cannot write activate.bat: {e}")))?;
    Ok(())
}

/// `swpl init [PATH]`: write a starter `swpl.toml` (and `main.swpl` when the
/// directory has no SWPL sources yet).
pub fn init_project(path: &Path) -> Result<(), String> {
    fs::create_dir_all(path)
        .map_err(|e| err(format!("cannot create '{}': {e}", path.display())))?;
    let raw_name = path
        .canonicalize()
        .unwrap_or_else(|_| path.to_path_buf())
        .file_name()
        .map(|s| s.to_string_lossy().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "app".to_string());
    // Sanitize the directory name into a manifest-valid package name so a
    // freshly-initialised project always passes strict validation.
    let mut name: String = raw_name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '_' || c == '-' {
                c
            } else {
                '_'
            }
        })
        .collect();
    if name.is_empty()
        || !name
            .chars()
            .next()
            .map(|c| c.is_ascii_alphabetic() || c == '_')
            .unwrap_or(false)
    {
        name = format!("_{name}");
    }
    name.truncate(64);
    let manifest_path = path.join("swpl.toml");
    if manifest_path.exists() {
        return Err(err(format!("'{}' already exists", manifest_path.display())));
    }
    let text = format!(
        "[package]\nname = \"{name}\"\nversion = \"0.1.0\"\n\n# Optional manifest keys (see docs/LIBRARIES.md):\n# description = \"What this package does\"\n# license = \"MIT\"\n# packages = [\"{name}\"]\n# dependencies = []\n"
    );
    fs::write(&manifest_path, text)
        .map_err(|e| err(format!("cannot write '{}': {e}", manifest_path.display())))?;
    println!("Created {}", manifest_path.display());
    let has_sources = fs::read_dir(path)
        .map(|entries| {
            entries
                .flatten()
                .any(|e| e.path().extension().map(|x| x == "swpl").unwrap_or(false))
        })
        .unwrap_or(false);
    if !has_sources {
        let main_path = path.join("main.swpl");
        fs::write(
            &main_path,
            "fn main() -> int {\n    print(\"hello from SWPL\");\n    return 0;\n}\n",
        )
        .map_err(|e| err(format!("cannot write '{}': {e}", main_path.display())))?;
        println!("Created {}", main_path.display());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_root(tag: &str) -> PathBuf {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path = env::temp_dir().join(format!("swpl-pm-{tag}-{}-{nonce}", std::process::id()));
        fs::create_dir_all(&path).unwrap();
        path
    }

    #[test]
    fn parses_manifest_kinds() {
        let m = parse_manifest_text("[package]\nname = \"demo\"\nversion = \"1.2.3\"\n");
        assert_eq!(m.name.as_deref(), Some("demo"));
        assert_eq!(m.version.as_deref(), Some("1.2.3"));
        let m2 = parse_manifest_text("[package]\nname = 'x'\npackages = [\"a\", \"b\"]\n");
        assert_eq!(m2.packages, vec!["a".to_string(), "b".to_string()]);
        let m3 = parse_manifest_text("[package]\npackages = [\n  \"a\",\n  \"b\",\n]\n");
        assert_eq!(m3.packages.len(), 2);
    }

    #[test]
    fn parses_git_specs() {
        let s = parse_git_spec("git+https://example.com/repo.git@v1.0#subdir=pkg").unwrap();
        assert_eq!(s.url, "https://example.com/repo.git");
        assert_eq!(s.git_ref.as_deref(), Some("v1.0"));
        assert_eq!(s.subdir.as_deref(), Some("pkg"));
        let f = parse_git_spec("git+file:///tmp/repo").unwrap();
        assert_eq!(f.url, "file:///tmp/repo");
        assert!(f.git_ref.is_none());
    }

    #[test]
    fn install_copy_editable_uninstall_roundtrip() {
        let root = temp_root("roundtrip");
        let src = root.join("mypkg");
        fs::create_dir_all(src.join("subpkg")).unwrap();
        fs::write(
            src.join("swpl.toml"),
            "[package]\nname = \"demo\"\nversion = \"2.0.0\"\n",
        )
        .unwrap();
        fs::write(src.join("top.swpl"), "fn t() -> int { return 1; }\n").unwrap();
        fs::write(
            src.join("subpkg/__init__.swpl"),
            "fn s() -> int { return 2; }\n",
        )
        .unwrap();
        let site = root.join("site-packages");

        install_path(&src, &site, false, None).unwrap();
        assert!(site.join("top.swpl").is_file());
        assert!(site.join("subpkg/__init__.swpl").is_file());
        assert_eq!(list_markers(&site).len(), 2);

        uninstall("demo", &site).unwrap();
        assert!(!site.join("top.swpl").exists());
        assert!(!site.join("subpkg/__init__.swpl").exists());
        assert!(list_markers(&site).is_empty());

        install_path(&src, &site, true, None).unwrap();
        assert!(!site.join("top.swpl").exists());
        assert!(site.join("top.pth").is_file());
        let expanded = expand_pth(&site);
        assert!(expanded.iter().any(|p| p == &src.canonicalize().unwrap()));
        uninstall("top", &site).unwrap();
        assert!(!site.join("top.pth").exists());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn manifest_strict_validation() {
        // Happy path with every optional key.
        let text = "[package]\nname = \"my-lib\"\nversion = \"1.2.3-beta.1+build.5\"\ndescription = \"Demo # not a comment\"\nlicense = \"MIT\"\ndependencies = [\"requests\"]\n";
        let (m, warnings) = parse_manifest_strict(text).unwrap();
        assert!(warnings.is_empty());
        validate_manifest(&m).unwrap();
        assert_eq!(m.description.as_deref(), Some("Demo # not a comment"));

        // Unknown key inside [package] is a hard error (typos must not pass).
        let e = parse_manifest_strict(
            "[package]\nname = \"x\"\nversion = \"1.0.0\"\nversoin = \"2\"\n",
        )
        .unwrap_err();
        assert!(e.contains("unknown key 'versoin'"), "{e}");

        // Duplicate keys are rejected.
        let e =
            parse_manifest_strict("[package]\nname = \"x\"\nname = \"y\"\nversion = \"1.0.0\"\n")
                .unwrap_err();
        assert!(e.contains("duplicate key 'name'"), "{e}");

        // Unknown top-level table warns but still parses.
        let (m, warnings) = parse_manifest_strict(
            "[tool.demo]\nfoo = 1\n[package]\nname = \"x\"\nversion = \"1.0.0\"\n",
        )
        .unwrap();
        assert_eq!(m.name.as_deref(), Some("x"));
        assert!(
            warnings.iter().any(|w| w.contains("[tool.demo]")),
            "{warnings:?}"
        );

        // Name / version validation.
        for bad in ["../evil", "9bad", "-bad", "a/b", "a.b", ""] {
            let m = Manifest {
                name: Some(bad.to_string()),
                version: Some("1.0.0".into()),
                ..Manifest::default()
            };
            assert!(
                validate_manifest(&m).is_err(),
                "name '{bad}' must be rejected"
            );
        }
        for bad in ["1.0", "v1.0.0", "1.0.0.0", "01.0.0", "1.0.0-", ""] {
            let m = Manifest {
                name: Some("ok".into()),
                version: Some(bad.to_string()),
                ..Manifest::default()
            };
            assert!(
                validate_manifest(&m).is_err(),
                "version '{bad}' must be rejected"
            );
        }
        assert!(is_valid_version("0.1.0"));
        assert!(is_valid_version("10.20.30-rc.1"));

        // Bad packages / dependencies entries.
        let m = Manifest {
            name: Some("ok".into()),
            version: Some("1.0.0".into()),
            packages: vec!["../evil".into()],
            ..Manifest::default()
        };
        assert!(validate_manifest(&m).is_err());
        let m = Manifest {
            name: Some("ok".into()),
            version: Some("1.0.0".into()),
            dependencies: vec!["bad dep!".into()],
            ..Manifest::default()
        };
        assert!(validate_manifest(&m).is_err());
    }

    #[test]
    fn git_spec_rejects_dangerous_forms() {
        for bad in [
            "git+--upload-pack=touch /tmp/pwned",
            "git+-cprotocol.ext.allow=always",
            "git+ext::sh -c id",
            "git+https://user:pass@example.com/repo.git",
            "git+https://example.com/repo.git@-evil",
            "git+https://example.com/repo.git@v1..2",
            "git+https://example.com/repo.git#subdir=../escape",
            "git+https://example.com/repo.git#subdir=/abs",
            "git+ftp://example.com/repo.git",
            "git+https://example.com/repo .git",
        ] {
            assert!(parse_git_spec(bad).is_err(), "'{bad}' must be rejected");
        }
        // scp-like without a ref must keep the user '@' intact.
        let s = parse_git_spec("git+git@github.com:owner/repo.git").unwrap();
        assert_eq!(s.url, "git@github.com:owner/repo.git");
        assert!(s.git_ref.is_none());
        let s = parse_git_spec("git+git@github.com:owner/repo.git@v2").unwrap();
        assert_eq!(s.url, "git@github.com:owner/repo.git");
        assert_eq!(s.git_ref.as_deref(), Some("v2"));
        // ssh URL without a ref likewise.
        let s = parse_git_spec("git+ssh://git@github.com/owner/repo.git").unwrap();
        assert_eq!(s.url, "ssh://git@github.com/owner/repo.git");
        assert!(s.git_ref.is_none());
        // subdir "." (repository root) is allowed.
        assert!(parse_git_spec("git+file:///tmp/repo#subdir=.").is_ok());
        assert!(validate_subdir("..").is_err());
        assert!(validate_subdir("a/../b").is_err());
        assert!(validate_subdir("a\\b").is_err());
    }

    #[test]
    fn install_rejects_missing_manifest_and_dry_run_writes_nothing() {
        let root = temp_root("strict");
        let src = root.join("nomanifest");
        fs::create_dir_all(&src).unwrap();
        fs::write(src.join("mod.swpl"), "fn t() -> int { return 1; }\n").unwrap();
        let site = root.join("site-packages");
        // Directory without swpl.toml: rejected, site untouched.
        let e = install_path(&src, &site, false, None).unwrap_err();
        assert!(e.contains("swpl.toml"), "{e}");
        assert!(!site.exists());

        // Bad version in manifest: rejected.
        fs::write(
            src.join("swpl.toml"),
            "[package]\nname = \"demo\"\nversion = \"banana\"\n",
        )
        .unwrap();
        assert!(install_path(&src, &site, false, None).is_err());
        assert!(!site.exists());

        // Declared-but-missing package: rejected.
        fs::write(
            src.join("swpl.toml"),
            "[package]\nname = \"demo\"\nversion = \"1.0.0\"\npackages = [\"mod\", \"ghost\"]\n",
        )
        .unwrap();
        let e = install_path(&src, &site, false, None).unwrap_err();
        assert!(e.contains("ghost"), "{e}");

        // Valid again (without the ghost): dry run succeeds, writes nothing.
        fs::write(
            src.join("swpl.toml"),
            "[package]\nname = \"demo\"\nversion = \"1.0.0\"\npackages = [\"mod\"]\n",
        )
        .unwrap();
        let names = install_path_opts(&src, &site, false, None, true).unwrap();
        assert_eq!(names, vec!["mod".to_string()]);
        assert!(
            !site.exists(),
            "dry run must not create the site-packages dir"
        );
        // Real install now works.
        install_path(&src, &site, false, None).unwrap();
        assert!(site.join("mod.swpl").is_file());

        // Uninstall traversal is rejected.
        assert!(uninstall("../evil", &site).is_err());
        assert!(uninstall("a/b", &site).is_err());
        assert!(uninstall("..", &site).is_err());
        fs::remove_dir_all(root).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn install_rejects_symlinks() {
        let root = temp_root("symlink");
        let src = root.join("linkpkg");
        fs::create_dir_all(src.join("pkg")).unwrap();
        fs::write(
            src.join("swpl.toml"),
            "[package]\nname = \"linkpkg\"\nversion = \"1.0.0\"\npackages = [\"pkg\"]\n",
        )
        .unwrap();
        fs::write(
            src.join("pkg/__init__.swpl"),
            "fn t() -> int { return 1; }\n",
        )
        .unwrap();
        let outside = root.join("secret.txt");
        fs::write(&outside, "secret\n").unwrap();
        std::os::unix::fs::symlink(&outside, src.join("pkg/evil_link")).unwrap();
        let site = root.join("site-packages");
        let e = install_path(&src, &site, false, None).unwrap_err();
        assert!(e.contains("symbolic link"), "{e}");
        assert!(!site.join("pkg/evil_link").exists());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn venv_site_and_cfg_parse() {
        let root = temp_root("venv");
        let site = venv_site_packages(&root);
        assert!(site.ends_with(Path::new("swpl").join("site-packages")));
        let cfg = root.join("swplvenv.cfg");
        fs::write(&cfg, "home = /opt/swpl\nprompt = x\n").unwrap();
        assert_eq!(read_venv_cfg_home(&cfg), Some(PathBuf::from("/opt/swpl")));
        fs::remove_dir_all(root).unwrap();
    }
}
