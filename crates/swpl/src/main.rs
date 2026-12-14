mod ast;
mod class_model;
mod codegen;
mod definite_assignment;
mod diagnostic;
mod lexer;
mod lint;
mod module_graph;
mod parser;
mod pm;
mod progress;
mod resolver;
mod runtime;
mod semantic;
mod stdlib;
#[cfg(test)]
mod tests;
mod token;
mod typed_hir;

use std::{env, fs, process};

use diagnostic::Diagnostic;
use lexer::Lexer;
use parser::Parser;

fn usage() {
    eprintln!("SWPL v{} compiler\n\nUSAGE:\n  swpl check <file.swpl>\n  swpl ast <file.swpl>\n  swpl build <file.swpl> [--release]\n  swpl run <file.swpl> [--release] [-- <program arguments>...]\n  swpl version\n  swpl install [--prefix <dir> | --venv <dir> | -t <site-packages>] [-e] [--dry-run] <path|git+url[@ref][#subdir=]|...>\n  swpl install -r <requirements.txt> [-e] [--dry-run]\n  swpl uninstall [--prefix <dir> | --venv <dir>] <name>...\n  swpl list [--prefix <dir> | --venv <dir>]\n  swpl venv <directory>\n  swpl init [directory]\n  swpl pip install|uninstall|list ...   (alias)\n  swpl -m venv <directory>              (alias)", env!("CARGO_PKG_VERSION"));
}

struct PmOptions {
    prefix: Option<std::path::PathBuf>,
    target: Option<std::path::PathBuf>,
    editable: bool,
    dry_run: bool,
    positional: Vec<String>,
    requirement: Option<std::path::PathBuf>,
}

fn parse_pm_options(args: &[String]) -> PmOptions {
    let mut opts = PmOptions {
        prefix: None,
        target: None,
        editable: false,
        dry_run: false,
        positional: Vec::new(),
        requirement: None,
    };
    let mut i = 0;
    while i < args.len() {
        let arg = &args[i];
        let take_value = |name: &str, i: &mut usize| -> Option<std::path::PathBuf> {
            if let Some(v) = arg.strip_prefix(&format!("{name}=")) {
                return Some(std::path::PathBuf::from(v));
            }
            if arg == name {
                *i += 1;
                return args.get(*i).map(std::path::PathBuf::from);
            }
            None
        };
        if arg == "-e" || arg == "--editable" {
            opts.editable = true;
        } else if arg == "--dry-run" {
            opts.dry_run = true;
        } else if let Some(v) = take_value("--prefix", &mut i) {
            opts.prefix = Some(v);
        } else if let Some(v) = take_value("--venv", &mut i) {
            opts.target = Some(pm::venv_site_packages(&v));
        } else if arg == "-t" || arg == "--target" || arg.starts_with("--target=") {
            let v = if let Some(stripped) = arg.strip_prefix("--target=") {
                Some(std::path::PathBuf::from(stripped))
            } else {
                i += 1;
                args.get(i).map(std::path::PathBuf::from)
            };
            opts.target = v;
        } else if arg == "-r" || arg == "--requirement" || arg.starts_with("--requirement=") {
            let v = if let Some(stripped) = arg.strip_prefix("--requirement=") {
                Some(std::path::PathBuf::from(stripped))
            } else {
                i += 1;
                args.get(i).map(std::path::PathBuf::from)
            };
            opts.requirement = v;
        } else if arg == "--user" {
            opts.prefix = Some(pm::default_user_prefix());
        } else if arg.starts_with('-') && arg.len() > 1 {
            cli_error(
                format!("unknown option '{arg}'"),
                "check the available install options in the usage below",
            );
            usage();
            process::exit(2);
        } else {
            opts.positional.push(arg.clone());
        }
        let _ = &take_value;
        i += 1;
    }
    opts
}

fn pm_install_spec(
    spec: &str,
    editable: bool,
    site: &std::path::Path,
    dry_run: bool,
) -> Result<(), String> {
    match pm::parse_git_spec(spec) {
        Ok(git) => pm::install_git_opts(&git, site, editable, dry_run).map(|_| ()),
        Err(e) if spec.starts_with("git+") => Err(e),
        Err(_) => pm::install_path_opts(std::path::Path::new(spec), site, editable, None, dry_run)
            .map(|_| ()),
    }
}

fn pm_dispatch(command: &str, args: &[String]) -> ! {
    let code = match command {
        "install" => {
            let opts = parse_pm_options(args);
            let site = pm::install_target(opts.prefix.as_deref(), opts.target.as_deref());
            let mut specs: Vec<(String, bool)> = opts
                .positional
                .iter()
                .map(|s| (s.clone(), opts.editable))
                .collect();
            if let Some(req) = &opts.requirement {
                let text = match fs::read_to_string(req) {
                    Ok(t) => t,
                    Err(e) => {
                        cli_error(
                            format!("cannot read requirements '{}': {}", req.display(), e),
                            "check that the requirements file exists and the path is spelled correctly",
                        );
                        process::exit(1);
                    }
                };
                for raw in text.lines() {
                    // A comment starts at " #"; a bare '#' belongs to a
                    // git spec fragment (#subdir=...) and must survive.
                    let line = match raw.find(" #") {
                        Some(at) => raw[..at].trim(),
                        None => raw.trim(),
                    };
                    if line.is_empty() {
                        continue;
                    }
                    let (line, line_editable) = match line.strip_prefix("-e ") {
                        Some(rest) => (rest.trim(), true),
                        None => (line, opts.editable),
                    };
                    specs.push((line.to_string(), line_editable));
                }
            }
            if specs.is_empty() {
                specs.push((".".to_string(), opts.editable));
            }
            let mut failures = 0;
            for (spec, editable) in &specs {
                if let Err(e) = pm_install_spec(spec, *editable, &site, opts.dry_run) {
                    cli_error(
                        format!("install '{}': {}", spec, e),
                        "check the package path or git URL, then try again",
                    );
                    failures += 1;
                }
            }
            if failures > 0 {
                1
            } else {
                0
            }
        }
        "uninstall" => {
            let opts = parse_pm_options(args);
            if opts.positional.is_empty() {
                cli_error(
                    "uninstall requires at least one package name",
                    "usage: swpl uninstall <name>...",
                );
                2
            } else {
                let site = pm::install_target(opts.prefix.as_deref(), opts.target.as_deref());
                let mut failures = 0;
                for name in &opts.positional {
                    if let Err(e) = pm::uninstall(name, &site) {
                        cli_error(
                            format!("uninstall '{}': {}", name, e),
                            "the package may not be installed in this prefix; run 'swpl list' to see installed packages",
                        );
                        failures += 1;
                    }
                }
                if failures > 0 {
                    1
                } else {
                    0
                }
            }
        }
        "list" => {
            let opts = parse_pm_options(args);
            let site = pm::install_target(opts.prefix.as_deref(), opts.target.as_deref());
            pm::print_list(&site);
            0
        }
        "venv" => {
            let opts = parse_pm_options(args);
            match opts.positional.first() {
                Some(path) => match pm::create_venv(std::path::Path::new(path)) {
                    Ok(()) => 0,
                    Err(e) => {
                        cli_error(
                            format!("venv: {}", e),
                            "check that the destination directory can be created",
                        );
                        1
                    }
                },
                None => {
                    cli_error("venv requires a directory", "usage: swpl venv <directory>");
                    2
                }
            }
        }
        "init" => {
            let opts = parse_pm_options(args);
            let path = opts
                .positional
                .first()
                .map(|s| std::path::PathBuf::from(s))
                .unwrap_or_else(|| std::path::PathBuf::from("."));
            match pm::init_project(&path) {
                Ok(()) => 0,
                Err(e) => {
                    cli_error(
                        format!("init: {}", e),
                        "check that the project directory can be created",
                    );
                    1
                }
            }
        }
        _ => {
            usage();
            2
        }
    };
    process::exit(code);
}

fn root_sources(path: &str) -> Vec<(String, String)> {
    vec![(
        path.to_string(),
        fs::read_to_string(path).unwrap_or_default(),
    )]
}

/// Sources of the root file plus every module it (transitively) imports,
/// for locating diagnostics from stages that carry no spans. Only called
/// on error paths, so the extra load is off the happy path.
fn linked_sources(path: &str) -> Vec<(String, String)> {
    let file = std::path::Path::new(path);
    let project = file.parent().unwrap_or(std::path::Path::new("."));
    let stdlib = env::current_dir().unwrap_or_default().join("stdlib");
    let mut graph = module_graph::ModuleGraph::new(project, stdlib);
    let root = root_sources(path);
    let _ = graph.load_root(file);
    let sources = graph.sources();
    if sources.is_empty() {
        root
    } else {
        sources
    }
}

fn print_diags(diagnostics: &mut [Diagnostic], files: &[(String, String)]) {
    diagnostic::enrich(diagnostics, files);
    diagnostic::print_diagnostics(diagnostics);
}

fn print_plain(diagnostics: &[Diagnostic]) {
    diagnostic::print_diagnostics(diagnostics);
}

fn cli_error(message: impl Into<String>, help: impl Into<String>) {
    let diagnostic = Diagnostic::error(message).with_help(help);
    print_plain(&[diagnostic]);
}

fn typed_hir_diags(messages: Vec<String>) -> Vec<Diagnostic> {
    messages
        .into_iter()
        .map(|m| {
            // Typed HIR diagnostics are plain strings; split the
            // "; move executable code into fn main(); ..." tail back into
            // a proper help line so this stage renders exactly like the
            // semantic stage's diagnostic for the same problem.
            match m.split_once("; move executable code into fn main()") {
                Some((msg, tail)) => Diagnostic::error(msg.to_string())
                    .with_help(format!("move executable code into fn main(){tail}")),
                None => Diagnostic::error(m),
            }
        })
        .collect()
}

fn compile_frontend(path: &str) -> Result<ast::Module, Vec<Diagnostic>> {
    let source = fs::read_to_string(path).map_err(|e| {
        vec![Diagnostic::error(format!("cannot read '{}': {}", path, e))
            .with_help("check that the file exists and the path is spelled correctly")]
    })?;
    let attach = |mut diags: Vec<Diagnostic>| -> Vec<Diagnostic> {
        for d in diags.iter_mut() {
            diagnostic::attach_source(d, path, &source);
        }
        diags
    };
    let tokens = Lexer::new(&source).tokenize().map_err(attach)?;
    Parser::new(tokens).parse_module().map_err(attach)
}

fn main() {
    let args: Vec<String> = env::args().collect();
    if args.len() < 2 {
        usage();
        process::exit(2);
    }

    match args[1].as_str() {
        "version" | "--version" | "-V" => println!(
            "SWPL {} — typed HIR, native backend, runtime ABI and semantic analysis",
            env!("CARGO_PKG_VERSION")
        ),
        "check" | "ast" | "build" | "run" if args.len() >= 3 => {
            let command = args[1].as_str();
            let path = &args[2];
            let (release, program_args) = if command == "run" {
                let options = &args[3..];
                let separator = options.iter().position(|arg| arg == "--");
                let (compiler_options, program_args) = match separator {
                    Some(index) => (&options[..index], &options[index + 1..]),
                    None => (options, &[][..]),
                };
                let release = match compiler_options
                    .iter()
                    .map(String::as_str)
                    .collect::<Vec<_>>()
                    .as_slice()
                {
                    [] => false,
                    ["--release"] => true,
                    _ => {
                        cli_error(
                            "invalid options for 'run'",
                            "supported option: --release; program arguments go after '--'",
                        );
                        usage();
                        process::exit(2);
                    }
                };
                (release, program_args)
            } else if command == "build" {
                let release = match args[3..]
                    .iter()
                    .map(String::as_str)
                    .collect::<Vec<_>>()
                    .as_slice()
                {
                    [] => false,
                    ["--release"] => true,
                    _ => {
                        cli_error("invalid build options", "supported option: --release");
                        usage();
                        process::exit(2);
                    }
                };
                (release, &[][..])
            } else if args.len() == 3 {
                (false, &[][..])
            } else {
                cli_error(
                    format!("unexpected arguments for '{}'", command),
                    "usage: swpl <check|ast|build|run> <file.swpl> [options]",
                );
                usage();
                process::exit(2);
            };
            match compile_frontend(path) {
                Ok(module) => {
                    // The pre-link Typed HIR gate only makes sense for a
                    // self-contained module. With imports, classes and
                    // functions from other files are not present yet, so
                    // lowering the unlinked module reports spurious errors
                    // (e.g. "class 'C' extends unknown class 'Task'"). The
                    // fully linked module is gated below for check/run/build.
                    let has_imports = module
                        .items
                        .iter()
                        .any(|item| matches!(item, ast::Item::Import(_)));
                    let mut generic_instance_count = 0usize;
                    if !has_imports {
                        let typed_hir = typed_hir::lower(&module);
                        if !typed_hir.diagnostics.is_empty() {
                            let root_files = root_sources(path);
                            let mut diags = typed_hir_diags(typed_hir.diagnostics);
                            print_diags(&mut diags, &root_files);
                            process::exit(1);
                        }
                        generic_instance_count =
                            match typed_hir::discover_native_specializations(&typed_hir) {
                                Ok(instances) => instances.len(),
                                Err(error) => {
                                    let root_files = root_sources(path);
                                    let mut diags = vec![Diagnostic::error(format!(
                                        "generic specialization: {}",
                                        error
                                    ))];
                                    print_diags(&mut diags, &root_files);
                                    process::exit(1);
                                }
                            };
                    }
                    let graph_check = || {
                        let file = std::path::Path::new(path);
                        let project = file.parent().unwrap_or(std::path::Path::new("."));
                        let stdlib = env::current_dir().unwrap_or_default().join("stdlib");
                        let mut graph = module_graph::ModuleGraph::new(project, stdlib);
                        graph.load_root(file)
                    };
                    let validation = if command == "build" {
                        graph_check()
                    } else if command == "ast" {
                        semantic::validate(&module)
                            .and_then(|_| definite_assignment::check(&module))
                            .and_then(|_| class_model::ClassModel::build(&module).map(|_| ()))
                            .and_then(|_| graph_check())
                    } else {
                        let file = std::path::Path::new(path);
                        let project = file.parent().unwrap_or(std::path::Path::new("."));
                        let stdlib = env::current_dir().unwrap_or_default().join("stdlib");
                        let mut graph = module_graph::ModuleGraph::new(project, stdlib);
                        graph.flatten_root(file).and_then(|linked| {
                            semantic::validate(&linked)
                                .and_then(|_| definite_assignment::check(&linked))
                                .and_then(|_| class_model::ClassModel::build(&linked).map(|_| ()))
                        })
                    };
                    if let Err(mut diags) = validation {
                        let files = linked_sources(path);
                        print_diags(&mut diags, &files);
                        process::exit(1);
                    }
                    if command == "check" {
                        let file = std::path::Path::new(path);
                        let project = file.parent().unwrap_or(std::path::Path::new("."));
                        let stdlib = env::current_dir().unwrap_or_default().join("stdlib");
                        let mut graph = module_graph::ModuleGraph::new(project, stdlib);
                        let linked = match graph.flatten_root(file) {
                            Ok(linked) => linked,
                            Err(mut diags) => {
                                let files = linked_sources(path);
                                print_diags(&mut diags, &files);
                                process::exit(1);
                            }
                        };
                        let linked_hir = typed_hir::lower(&linked);
                        if !linked_hir.diagnostics.is_empty() {
                            let files = linked_sources(path);
                            let mut diags = typed_hir_diags(linked_hir.diagnostics);
                            print_diags(&mut diags, &files);
                            process::exit(1);
                        }
                        generic_instance_count =
                            match typed_hir::discover_native_specializations(&linked_hir) {
                                Ok(instances) => instances.len(),
                                Err(error) => {
                                    let files = linked_sources(path);
                                    let mut diags = vec![Diagnostic::error(format!(
                                        "generic specialization: {}",
                                        error
                                    ))];
                                    print_diags(&mut diags, &files);
                                    process::exit(1);
                                }
                            };
                    }
                    let deny_warnings = env::var("SWPL_DENY_WARNINGS")
                        .map(|v| v == "1" || v == "true")
                        .unwrap_or(false);
                    let mut allow = Vec::new();
                    if let Ok(codes) = env::var("SWPL_LINT_ALLOW") {
                        allow.extend(
                            codes
                                .split(',')
                                .map(str::trim)
                                .filter(|s| !s.is_empty())
                                .map(str::to_string),
                        );
                    }
                    let mut deny = Vec::new();
                    if let Ok(codes) = env::var("SWPL_LINT_DENY") {
                        deny.extend(
                            codes
                                .split(',')
                                .map(str::trim)
                                .filter(|s| !s.is_empty())
                                .map(str::to_string),
                        );
                    }
                    let lint_config = lint::LintConfig {
                        deny_warnings,
                        allow: allow.into_iter().collect(),
                        deny: deny.into_iter().collect(),
                    };
                    let mut lint_diagnostics = lint::analyze(&module, &lint_config);
                    if !lint_diagnostics.is_empty() {
                        let files = root_sources(path);
                        print_diags(&mut lint_diagnostics, &files);
                    }
                    if lint_diagnostics.iter().any(|d| d.is_error)
                        || (lint_config.deny_warnings
                            && lint_diagnostics.iter().any(|d| d.is_warning()))
                    {
                        cli_error(
                            "warnings denied by lint configuration",
                            "fix the warnings above, or allow them with SWPL_LINT_ALLOW / SWPL_DENY_WARNINGS=0",
                        );
                        process::exit(1);
                    }
                    if command == "ast" {
                        println!("{:#?}", module);
                    } else if command == "check" {
                        println!("OK: {} parsed; typed-HIR lowering, {} concrete generic instance(s), semantic checks, definite assignment, inheritance and module exports passed.", path, generic_instance_count);
                    } else {
                        let file = std::path::Path::new(path);
                        let project = file.parent().unwrap_or(std::path::Path::new("."));
                        let stdlib = env::current_dir().unwrap_or_default().join("stdlib");
                        let mut linker = module_graph::ModuleGraph::new(project, stdlib);
                        let linked = match linker.flatten_root(file) {
                            Ok(unit) => unit,
                            Err(mut diags) => {
                                let files = linked_sources(path);
                                print_diags(&mut diags, &files);
                                process::exit(1);
                            }
                        };
                        if let Err(mut diags) = semantic::validate(&linked)
                            .and_then(|_| definite_assignment::check(&linked))
                            .and_then(|_| class_model::ClassModel::build(&linked).map(|_| ()))
                        {
                            let files = linked_sources(path);
                            print_diags(&mut diags, &files);
                            process::exit(1);
                        }
                        let native_hir = typed_hir::lower(&linked);
                        if !native_hir.diagnostics.is_empty() {
                            let files = linked_sources(path);
                            let mut diags = typed_hir_diags(native_hir.diagnostics);
                            print_diags(&mut diags, &files);
                            process::exit(1);
                        }
                        match codegen::build_native_from_typed_hir(&native_hir, path, release) {
                            Ok(out) if command == "run" => {
                                match process::Command::new(&out).args(program_args).status() {
                                    Ok(status) => process::exit(status.code().unwrap_or(1)),
                                    Err(error) => {
                                        cli_error(
                                            format!("cannot execute '{}': {}", out, error),
                                            "check that the built executable exists and is runnable",
                                        );
                                        process::exit(1);
                                    }
                                }
                            }
                            Ok(out) => println!("Built {}", out),
                            Err(e) => {
                                let mut diags = vec![Diagnostic::error(format!(
                                    "build failed: {}",
                                    e
                                ))
                                .with_help(
                                    "check the compiler error above; a C compiler (cc/gcc/clang) must be available",
                                )];
                                let files = linked_sources(path);
                                print_diags(&mut diags, &files);
                                process::exit(1);
                            }
                        }
                    }
                }
                Err(diags) => {
                    // Lexer/parser diagnostics already carry file+snippet
                    // from compile_frontend.
                    print_plain(&diags);
                    process::exit(1);
                }
            }
        }
        "install" | "uninstall" | "list" | "venv" | "init" => {
            pm_dispatch(args[1].as_str(), &args[2..]);
        }
        "pip" if args.len() >= 3 => {
            pm_dispatch(args[2].as_str(), &args[3..]);
        }
        "-m" if args.len() >= 4 && args[2] == "venv" => {
            pm_dispatch("venv", &args[3..]);
        }
        "-m" if args.len() >= 4 && args[2] == "pip" => {
            pm_dispatch(args[3].as_str(), &args[4..]);
        }
        _ => {
            usage();
            process::exit(2);
        }
    }
}
