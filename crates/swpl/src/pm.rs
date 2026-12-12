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

/// Minimal `swpl.toml` manifest: `[package] name/version` plus an optional
/// `packages` list. Parsed by hand to avoid a TOML dependency.
#[derive(Clone, Debug, Default)]
pub struct Manifest {
    pub name: Option<String>,
    pub version: Option<String>,
    pub packages: Vec<String>,
}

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

pub fn parse_manifest_text(text: &str) -> Manifest {
    let mut manifest = Manifest::default();
    let mut in_package = false;
    let mut in_list = false;
    for raw in text.lines() {
        let line = raw.split('#').next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        if in_list {
            for part in line.split(',') {
                let part = part.trim().trim_end_matches(']');
                if !part.is_empty() {
                    manifest.packages.push(strip_quotes(part));
                }
            }
            if line.contains(']') {
                in_list = false;
            }
            continue;
        }
        if line.starts_with('[') {
            in_package = line.trim_matches(|c| c == '[' || c == ']') == "package";
            continue;
        }
        if !in_package {
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let key = key.trim();
        let value = value.trim();
        match key {
            "name" => manifest.name = Some(strip_quotes(value)),
            "version" => manifest.version = Some(strip_quotes(value)),
            "packages" => {
                let inner = value.trim_start_matches('[').trim_end_matches(']');
                if value.contains('[') && !value.contains(']') {
                    in_list = true;
                }
                for part in inner.split(',') {
                    let part = part.trim();
                    if !part.is_empty() {
                        manifest.packages.push(strip_quotes(part));
                    }
                }
            }
            _ => {}
        }
    }
    manifest
}

pub fn read_manifest(dir: &Path) -> Manifest {
    match fs::read_to_string(dir.join("swpl.toml")) {
        Ok(text) => parse_manifest_text(&text),
        Err(_) => Manifest::default(),
    }
}

/// Top-level importable items of a source tree: every `*.swpl` file plus
/// every directory containing `__init__.swpl` or `mod.swpl`. When the
/// manifest lists `packages`, exactly those names are used.
pub fn discover_packages(src: &Path, manifest: &Manifest) -> Vec<PathBuf> {
    let mut items = Vec::new();
    let push = |p: PathBuf, items: &mut Vec<PathBuf>| {
        if !items.contains(&p) {
            items.push(p);
        }
    };
    if !manifest.packages.is_empty() {
        for name in &manifest.packages {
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
    let Ok(meta) = fs::metadata(path) else {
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

fn copy_recursive(
    src: &Path,
    dst: &Path,
    site: &Path,
    record: &mut Vec<PathBuf>,
    progress: &mut crate::progress::Progress,
) -> Result<(), String> {
    let meta =
        fs::metadata(src).map_err(|e| err(format!("cannot stat '{}': {e}", src.display())))?;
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

/// Install a local source tree (or a single `.swpl` file) into `site`.
/// Editable installs write only a `.pth` file pointing at the source.
pub fn install_path(
    src: &Path,
    site: &Path,
    editable: bool,
    subdir: Option<&str>,
) -> Result<Vec<String>, String> {
    let mut root = src.to_path_buf();
    if let Some(sub) = subdir {
        root = root.join(sub);
    }
    if !root.exists() {
        return Err(err(format!("source '{}' does not exist", root.display())));
    }
    // Canonicalize so .pth entries stay valid from any cwd.
    let root = root.canonicalize().unwrap_or(root);
    fs::create_dir_all(site)
        .map_err(|e| err(format!("cannot create '{}': {e}", site.display())))?;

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
    let manifest = read_manifest(&src_dir);
    let version = manifest
        .version
        .clone()
        .unwrap_or_else(|| "0.1.0".to_string());
    let package_name = manifest.name.clone().unwrap_or_else(|| {
        src_dir
            .file_name()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_else(|| "package".to_string())
    });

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
                subdir = Some(v.to_string());
            }
        }
    }
    // The ref is the last `@...` after the scheme/host part. `file:///`
    // URLs and scp-like `git@host:path` forms must not be split early.
    let (url, git_ref) = match main.rfind('@') {
        Some(at) if at > main.find("://").map(|i| i + 3).unwrap_or(0) => {
            (main[..at].to_string(), Some(main[at + 1..].to_string()))
        }
        _ => (main.to_string(), None),
    };
    if url.is_empty() {
        return Err(err(format!("invalid git spec '{spec}'")));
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
pub fn install_git(spec: &GitSpec, site: &Path, editable: bool) -> Result<Vec<String>, String> {
    let nonce = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let tmp = env::temp_dir().join(format!("swpl-pm-{}-{nonce}", std::process::id()));
    let _ = fs::remove_dir_all(&tmp);
    let result = (|| {
        let mut cloning = crate::progress::Progress::new(format!("Cloning {}", spec.url), 0);
        let cloned = run_command(
            "git",
            &["clone", "--quiet", &spec.url, &tmp.to_string_lossy()],
        );
        match &cloned {
            Ok(()) => cloning.finish(),
            Err(_) => cloning.abandon(),
        }
        cloned?;
        if let Some(git_ref) = &spec.git_ref {
            // A branch clones directly only with --branch; a tag/SHA needs
            // a checkout. Try checkout first (covers tags and SHAs).
            let _ = std::process::Command::new("git")
                .args(["-C", &tmp.to_string_lossy(), "checkout", "--quiet", git_ref])
                .status();
        }
        install_path(&tmp, site, editable, spec.subdir.as_deref())
    })();
    let _ = fs::remove_dir_all(&tmp);
    result
}

/// Uninstall by package (manifest) name or top-level module name.
pub fn uninstall(name: &str, site: &Path) -> Result<usize, String> {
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
            let _ = fs::remove_file(site.join(pth));
        }
        // Remove files deepest-first so directories empty out.
        let mut files = item.files.clone();
        files.sort_by_key(|p| std::cmp::Reverse(p.components().count()));
        let mut dirs: Vec<PathBuf> = Vec::new();
        for f in &files {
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
    let name = path
        .canonicalize()
        .unwrap_or_else(|_| path.to_path_buf())
        .file_name()
        .map(|s| s.to_string_lossy().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "app".to_string());
    let manifest_path = path.join("swpl.toml");
    if manifest_path.exists() {
        return Err(err(format!("'{}' already exists", manifest_path.display())));
    }
    let text = format!("[package]\nname = \"{name}\"\nversion = \"0.1.0\"\n");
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
