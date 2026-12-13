#!/usr/bin/env python3
"""CPython-vs-SWPL stdlib parity harness.

Compares CPython 3.14 public top-level names (`dir(module)` without
underscores) against SWPL's public top-level names in `stdlib/<mod>.swpl`
(`fn`/`class`/`var` declarations), classifying each CPython name as:

- exact:    SWPL defines the same name;
- renamed:  SWPL defines a prefixed variant (e.g. `zlib_compress` for
            `compress`) but not the exact name;
- missing:  no SWPL definition at all.

Usage:
    python3 scripts/check_stdlib_parity.py            # report only
    python3 scripts/check_stdlib_parity.py --strict   # fail if any
                                                      # REQUIRED name is
                                                      # not exact in SWPL

The report always exits 0 unless --strict finds a REQUIRED gap, so it
can run in check-all.sh as a gate on the closable surface while the
full CPython surface (297 modules) remains visible in the report.
"""

import argparse
import importlib
import pathlib
import re
import sys


def _neutralise_browser_openers() -> None:
    """CPython's `antigravity` opens https://xkcd.com/353/ in the user's
    browser at import time. The parity harness must never trigger that:
    patch `webbrowser.open*` to a no-op BEFORE any module is imported so
    classification stays identical but no browser ever launches."""
    try:
        wb = importlib.import_module("webbrowser")
    except Exception:
        return
    def _noop(*_a, **_k):
        return False
    wb.open = _noop  # type: ignore[assignment]
    wb.open_new = _noop  # type: ignore[assignment]
    wb.open_new_tab = _noop  # type: ignore[assignment]


_neutralise_browser_openers()

ROOT = pathlib.Path(__file__).resolve().parent.parent
STDLIB = ROOT / "stdlib"

DEF_RE = re.compile(r"^(?:fn|class|var)\s+([A-Za-z_][A-Za-z0-9_]*)", re.M)

# Closable surface that must exist under exact CPython names. Keep in
# sync with TODO.local.md Section Q.
REQUIRED = {
    "zlib": ["compress", "decompress", "crc32", "compressobj", "decompressobj", "adler32", "error"],
    "struct": ["pack", "unpack", "calcsize", "iter_unpack", "pack_into", "unpack_from", "Struct", "error"],
    "operator": ["add", "sub", "mul", "truediv", "floordiv", "mod", "pow", "neg", "pos", "abs",
                 "and_", "or_", "xor", "invert", "lshift", "rshift", "eq", "ne", "lt", "le", "gt", "ge",
                 "contains", "index", "concat", "length_hint", "countOf", "indexOf"],
    "platform": ["system", "machine", "release", "version", "platform", "node", "processor",
                 "python_version", "python_implementation", "architecture", "uname"],
    "shlex": ["split", "quote", "join"],
    "warnings": ["warn", "warn_explicit", "simplefilter", "filterwarnings", "resetwarnings"],
    "uuid": ["uuid4", "uuid1", "uuid3", "uuid5", "getnode", "NIL", "NAMESPACE_DNS", "NAMESPACE_URL", "NAMESPACE_OID", "NAMESPACE_X500"],
    "tempfile": ["gettempdir", "gettempprefix", "mkdtemp", "mktemp", "mkstemp", "TMP_MAX"],
    "timeit": ["timeit", "repeat", "Timer", "default_timer"],
    "pprint": ["pformat", "pprint", "pp", "saferepr", "PrettyPrinter"],
    "random": ["randint", "randrange", "choice", "choices", "sample", "shuffle", "random", "uniform",
               "getrandbits", "randbytes", "seed", "gauss", "normalvariate", "expovariate", "triangular",
               "betavariate", "binomialvariate", "gammavariate", "lognormvariate", "paretovariate",
               "vonmisesvariate", "weibullvariate", "getstate", "setstate", "SystemRandom", "Random",
               "BPF", "TWOPI", "RECIP_BPF", "NV_MAGICCONST", "SG_MAGICCONST", "LOG4"],
    "re": ["search", "match", "fullmatch", "findall", "finditer", "sub", "subn", "split", "escape",
           "purge", "compile", "Pattern", "Match", "PatternError", "Scanner",
           "IGNORECASE", "DOTALL", "MULTILINE", "VERBOSE", "ASCII", "DEBUG", "NOFLAG", "UNICODE", "LOCALE"],
    "math": ["acosh", "asinh", "atanh", "cbrt", "comb", "copysign", "dist", "erf", "erfc", "exp2", "expm1",
             "fma", "fmod", "frexp", "fsum", "gamma", "inf", "isclose", "isfinite", "isqrt", "ldexp",
             "lgamma", "log1p", "modf", "nan", "nextafter", "perm", "prod", "remainder", "sumprod", "trunc", "ulp",
             "sin", "cos", "tan", "asin", "acos", "atan", "atan2", "sinh", "cosh", "tanh", "exp", "log",
             "log10", "log2", "pow", "sqrt", "hypot", "degrees", "radians", "gcd", "lcm", "factorial",
             "isnan", "isinf", "isfinite", "fabs", "floor", "ceil"],
    "statistics": ["mean", "median", "variance", "pvariance", "stdev", "pstdev", "fmean", "geometric_mean",
                   "harmonic_mean", "median_low", "median_high", "median_grouped", "mode", "multimode",
                   "quantiles", "covariance", "correlation", "linear_regression", "NormalDist",
                   "LinearRegression", "Fraction", "Counter", "StatisticsError"],
    "string": ["ascii_lowercase", "ascii_uppercase", "ascii_letters", "digits", "hexdigits", "octdigits",
               "whitespace", "punctuation", "printable", "Formatter", "Template", "capwords"],
    "os": ["F_OK", "R_OK", "W_OK", "X_OK", "SEEK_SET", "SEEK_CUR", "SEEK_END", "EX_OK",
           "O_RDONLY", "O_WRONLY", "O_RDWR", "O_CREAT", "O_EXCL", "O_TRUNC", "O_APPEND", "TMP_MAX",
           "access", "urandom", "scandir", "walk", "strerror", "cpu_count", "getcwd", "getpid",
           "getenv", "putenv", "unsetenv", "listdir", "mkdir", "rmdir", "rename", "chdir", "system"],
    "binascii": ["b2a_hex", "a2b_hex", "hexlify", "unhexlify", "b2a_base64", "a2b_base64",
                 "crc32", "crc_hqx", "b2a_uu", "a2b_uu", "b2a_qp", "a2b_qp", "Error", "Incomplete"],
    "gzip": ["compress", "decompress", "GzipFile"],
    "difflib": ["SequenceMatcher", "get_close_matches", "unified_diff", "ndiff", "ratio"],
    "configparser": ["ConfigParser"],
    "tomllib": ["loads", "load", "TOMLDecodeError"],
    "html": ["escape", "unescape", "entities"],
    "argparse": ["ArgumentParser"],
    "shutil": ["copy", "copyfile", "copy2", "copytree", "rmtree", "move", "which", "disk_usage", "get_terminal_size"],
    "codecs": ["encode", "decode", "lookup", "rot13", "utf8_encode", "utf8_decode"],
    "numbers": ["Number", "Complex", "Real", "Rational", "Integral", "complex_abs"],
    "base64": ["b64encode", "b64decode", "urlsafe_b64encode", "urlsafe_b64decode",
               "b32encode", "b32decode", "b16encode", "b16decode", "a85encode", "a85decode",
               "b85encode", "b85decode", "standard_b64encode", "standard_b64decode",
               "encodebytes", "decodebytes"],
    "wave": ["Error", "Wave_read", "Wave_write"],
    "getopt": ["GetoptError", "getopt", "gnu_getopt", "short_has_arg", "long_has_args"],
    "graphlib": ["CycleError", "TopologicalSorter"],
    "netrc": ["NetrcParseError", "netrc"],
    "reprlib": ["Repr", "repr", "recursive_repr", "get_ident"],
    "gc": ["collect", "disable", "enable", "freeze", "unfreeze", "garbage", "get_count",
           "get_debug", "set_debug", "get_objects", "get_referents", "get_referrers",
           "get_stats", "get_threshold", "set_threshold", "get_freeze_count", "is_tracked",
           "is_finalized", "isenabled", "DEBUG_STATS", "DEBUG_COLLECTABLE", "DEBUG_UNCOLLECTABLE",
           "DEBUG_SAVEALL", "DEBUG_LEAK", "callbacks"],
    "grp": ["getgrall", "getgrgid", "getgrnam", "struct_group"],
    "pwd": ["getpwall", "getpwnam", "getpwuid", "struct_passwd"],
    "gettext": ["Catalog", "GNUTranslations", "NullTranslations", "bindtextdomain", "c2py",
                "dgettext", "dngettext", "dnpgettext", "dpgettext", "find", "gettext",
                "install", "ngettext", "npgettext", "pgettext", "textdomain", "translation"],
    "contextlib": ["ExitStack", "aclosing", "chdir", "closing", "nullcontext",
                   "redirect_stderr", "redirect_stdout", "suppress"],
    "tty": ["cfmakeraw", "cfmakecbreak", "setcbreak", "setraw", "tcgetattr", "tcsetattr",
            "tcdrain", "tcflow", "tcflush", "tcsendbreak", "tcgetwinsize", "tcsetwinsize",
            "error", "B9600", "ECHO", "ICANON", "ISIG", "TCSANOW", "VMIN", "VTIME"],
    "cmath": ["acos", "acosh", "asin", "asinh", "atan", "atanh", "cos", "cosh", "e", "exp",
              "inf", "infj", "isclose", "isfinite", "isinf", "isnan", "log", "log10", "nan",
              "nanj", "phase", "pi", "polar", "rect", "sin", "sinh", "sqrt", "tan", "tanh", "tau"],
    "signal": ["Signals", "Handlers", "SIGTERM", "SIGINT", "SIGKILL", "SIG_DFL", "SIG_IGN",
               "SIG_BLOCK", "SIG_UNBLOCK", "SIG_SETMASK", "NSIG", "SIGRTMIN", "SIGRTMAX",
               "ITIMER_REAL", "ITIMER_VIRTUAL", "ITIMER_PROF", "alarm", "getsignal",
               "signal", "valid_signals"],
    "syslog": ["LOG_MASK", "LOG_UPTO", "LOG_EMERG", "LOG_ALERT", "LOG_CRIT", "LOG_ERR",
               "LOG_WARNING", "LOG_NOTICE", "LOG_INFO", "LOG_DEBUG", "LOG_PID", "LOG_CONS",
               "LOG_NOWAIT", "LOG_ODELAY", "LOG_NDELAY", "LOG_PERROR", "LOG_USER", "LOG_MAIL",
               "LOG_DAEMON", "closelog", "openlog", "setlogmask", "syslog"],
    "resource": ["getpagesize", "getrlimit", "setrlimit", "getrusage", "prlimit",
                 "RLIM_INFINITY", "RUSAGE_SELF", "RUSAGE_CHILDREN", "RLIMIT_NOFILE",
                 "RLIMIT_AS", "RLIMIT_CORE", "RLIMIT_CPU", "RLIMIT_STACK"],
    "fcntl": ["fcntl", "flock", "ioctl", "lockf", "F_GETFD", "F_SETFD", "F_DUPFD",
              "F_GETFL", "F_SETFL", "F_RDLCK", "F_WRLCK", "F_UNLCK", "LOCK_SH", "LOCK_EX",
              "LOCK_UN", "LOCK_NB", "FD_CLOEXEC"],
    "termios": ["tcgetattr", "tcsetattr", "tcdrain", "tcflow", "tcflush", "tcsendbreak",
                "tcgetwinsize", "B9600", "ECHO", "ICANON", "INLCR", "ISIG",
                "ICRNL", "IXON", "OPOST", "CS8", "PARENB", "CREAD", "CLOCAL", "VINTR",
                "VQUIT", "VERASE", "TCSANOW", "TCIFLUSH", "TCOFLUSH", "TCIOFLUSH", "NCCS",
                "VMIN", "VTIME"],
    "token": ["NAME", "NUMBER", "STRING", "OP", "ENDMARKER", "NEWLINE", "NL", "INDENT",
              "DEDENT", "ENCODING", "ERRORTOKEN", "COMMENT", "N_TOKENS", "NT_OFFSET",
              "tok_name", "EXACT_TOKEN_TYPES", "ISEOF", "ISTERMINAL", "ISNONTERMINAL"],
    "opcode": ["HAVE_ARGUMENT", "EXTENDED_ARG", "MIN_INSTRUMENTED_OPCODE", "opname", "i", "op",
             "opmap", "cmp_op", "hasarg", "hascompare", "hasconst", "hasexc", "hasfree",
             "hasjabs", "hasjrel", "hasjump", "haslocal", "hasname"],
    "errno": ["EINVAL", "EACCES", "ENOENT", "EAGAIN", "EINTR", "EIO", "EPERM", "EPIPE",
              "ERANGE", "ENOMEM", "EEXIST", "ENOSPC", "EISDIR", "ENOTDIR", "EBADF",
              "errorcode", "errorcode_name"],
    "stat": ["S_IFREG", "S_IFDIR", "S_IFLNK", "S_IFIFO", "S_IFCHR", "S_IFBLK", "S_IFSOCK",
             "S_IFMT", "S_IRUSR", "S_IWUSR", "S_IXUSR", "S_IRGRP", "S_IWGRP", "S_IXGRP",
             "S_IROTH", "S_IWOTH", "S_IXOTH", "S_ISUID", "S_ISGID", "S_ISVTX",
             "ST_ATIME", "ST_MTIME", "ST_CTIME", "ST_DEV", "ST_INO", "ST_MODE", "ST_NLINK",
             "ST_SIZE", "ST_UID", "ST_GID", "S_IMODE", "S_ISDIR", "S_ISREG", "S_ISLNK",
             "S_ISFIFO", "S_ISSOCK", "S_ISBLK", "S_ISCHR", "S_ISDOOR", "S_ISPORT", "S_ISWHT",
             "filemode"],
    "abc": ["ABC", "ABCMeta", "abstractclassmethod", "abstractmethod", "abstractproperty",
            "abstractstaticmethod", "get_cache_token", "update_abstractmethods"],
    "types": ["SimpleNamespace", "MappingProxyType", "ModuleType", "NoneType",
              "FunctionType", "BuiltinFunctionType", "BuiltinMethodType", "MethodType",
              "CodeType", "FrameType", "TracebackType", "GeneratorType", "CoroutineType",
              "AsyncGeneratorType", "CellType", "GenericAlias", "UnionType",
              "DynamicClassAttribute", "new_class", "prepare_class", "resolve_bases",
              "get_original_bases", "coroutine"],
    "contextvars": ["Context", "ContextVar", "Token", "copy_context"],
    "copyreg": ["dispatch_table", "pickle", "add_extension"],
    "webbrowser": ["Error", "get", "open", "open_new", "open_new_tab", "register"],
    "zoneinfo": ["TZPATH", "ZoneInfo", "ZoneInfoNotFoundError", "InvalidTZPathWarning",
                 "available_timezones", "reset_tzpath"],
    "locale": ["LC_ALL", "LC_CTYPE", "LC_COLLATE", "LC_TIME", "LC_MONETARY", "LC_NUMERIC",
               "LC_MESSAGES", "CODESET", "setlocale", "getlocale", "getpreferredencoding",
               "getdefaultlocale", "localeconv", "nl_langinfo", "normalize", "atoi",
               "atof", "strcoll", "Error"],
    "unicodedata": ["bidirectional", "category", "combining", "decimal", "digit",
                    "east_asian_width", "is_normalized", "lookup", "mirrored", "name",
                    "normalize", "numeric"],
    "codeop": ["CommandCompiler", "PyCF_ONLY_AST", "PyCF_DONT_IMPLY_DEDENT",
               "PyCF_ALLOW_INCOMPLETE_INPUT", "compile_command"],
    "dbm": ["error", "open", "whichdb"],
    "sched": ["Event", "scheduler"],
    "getpass": ["getpass", "getuser", "unix_getpass"],
    "ntpath": ["abspath", "altsep", "basename", "commonpath", "commonprefix", "curdir",
               "defpath", "dirname", "exists", "expanduser", "expandvars", "extsep",
               "getatime", "getctime", "getmtime", "getsize", "isabs", "isdir", "isfile",
               "isjunction", "islink", "ismount", "isreserved", "join", "lexists",
               "normcase", "normpath", "pardir", "pathsep", "realpath", "relpath",
               "samefile", "sameopenfile", "samestat", "sep", "split", "splitdrive",
               "splitext", "splitroot", "devnull", "ALLOW_MISSING",
               "supports_unicode_filenames"],
    "posixpath": ["abspath", "altsep", "basename", "commonpath", "commonprefix", "curdir",
                  "defpath", "devnull", "dirname", "exists", "expanduser", "expandvars",
                  "extsep", "getatime", "getctime", "getmtime", "getsize", "isabs", "isdevdrive",
                  "isdir", "isfile", "islink", "ismount", "join", "normcase", "normpath",
                  "pardir", "pathsep", "realpath", "relpath", "samefile", "sameopenfile",
                  "samestat", "sep", "split", "splitdrive", "splitext", "splitroot",
                  "ALLOW_MISSING", "supports_unicode_filenames", "lexists", "isjunction"],
    "genericpath": ["commonprefix", "exists", "getatime", "getctime", "getmtime",
                    "getsize", "isdir", "isfile", "samefile", "sameopenfile", "samestat",
                    "ALLOW_MISSING", "lexists", "isjunction", "isdevdrive"],
    "quopri": ["decode", "decodestring", "encode", "encodestring", "ishex",
             "MAXLINESIZE", "EMPTYSTRING", "ESCAPE", "HEX", "quote", "unhex",
             "needsquoting", "a2b_qp", "b2a_qp"],
    "linecache": ["checkcache", "clearcache", "getline", "getlines", "lazycache",
                  "updatecache"],
    "filecmp": ["clear_cache", "cmp", "cmpfiles", "dircmp"],
    "atexit": ["register", "unregister"],
    "this": ["d", "s"],
    "nturl2path": ["pathname2url", "url2pathname"],
    "queue": ["Empty", "Full", "ShutDown", "LifoQueue", "PriorityQueue", "Queue", "SimpleQueue"],
    "pathlib": ["Path"],
    "sre_constants": ["ANY", "AT_BEGINNING", "IN", "LITERAL", "MAX_REPEAT", "SUCCESS",
                      "FAILURE", "BRANCH", "SUBPATTERN", "CHARSET", "BIGCHARSET"],
    "antigravity": ["geohash", "url", "open_browser"],
    "traceback": ["TracebackException", "format_exc", "format_exception",
                  "format_exception_only", "print_exc", "print_exception"],
    "mmap": ["ACCESS_COPY", "ACCESS_READ", "ACCESS_WRITE", "PROT_EXEC", "PROT_NONE",
             "PROT_READ", "PROT_WRITE", "SEEK_CUR", "SEEK_END", "SEEK_SET", "mmap",
             "mmap_file"],
    "fileinput": ["FileInput", "input"],
    "optparse": ["OptionParser"],
    "cmd": ["Cmd"],
    "socket": ["AF_INET", "AF_INET6", "AF_UNIX", "AF_UNSPEC", "IPPROTO_TCP",
               "IPPROTO_UDP", "SHUT_RD", "SHUT_RDWR", "SHUT_WR", "SOCK_DGRAM",
               "SOCK_RAW", "SOCK_STREAM", "SOL_SOCKET", "SO_KEEPALIVE",
               "SO_REUSEADDR", "create_connection", "gethostbyname",
               "gethostname", "socket"],
    "glob": ["glob", "iglob", "escape", "translate", "has_magic"],
    "io": ["SEEK_SET", "SEEK_CUR", "SEEK_END", "DEFAULT_BUFFER_SIZE"],
    "keyword": ["kwlist", "iskeyword", "softkwlist", "issoftkeyword"],
    "secrets": ["choice", "compare_digest", "randbelow", "randbits", "token_bytes",
                "token_hex", "token_urlsafe", "DEFAULT_ENTROPY"],
    "colorsys": ["rgb_to_hsv", "hsv_to_rgb", "rgb_to_hls", "hls_to_rgb", "rgb_to_yiq",
                 "yiq_to_rgb", "ONE_SIXTH", "ONE_THIRD", "TWO_THIRD"],
    "time": ["CLOCK_REALTIME", "CLOCK_MONOTONIC", "CLOCK_PROCESS_CPUTIME_ID",
             "CLOCK_THREAD_CPUTIME_ID", "CLOCK_MONOTONIC_RAW", "CLOCK_BOOTTIME",
             "CLOCK_TAI", "clock_gettime", "clock_gettime_ns", "clock_getres",
             "ClockInfo", "get_clock_info"],
}


def swpl_names(module: str) -> set:
    path = STDLIB / f"{module}.swpl"
    if not path.exists():
        return set()
    return set(DEF_RE.findall(path.read_text()))


def cpython_names(module: str):
    try:
        mod = importlib.import_module(module)
    except Exception:
        return None
    return {n for n in dir(mod) if not n.startswith("_")}


def classify(module: str):
    swpl = swpl_names(module)
    cpy = cpython_names(module)
    if cpy is None:
        return {"module": module, "swpl_only": True, "swpl": swpl}
    exact, renamed, missing = set(), set(), set()
    for name in cpy:
        if name in swpl:
            exact.add(name)
        elif any(s == f"{module}_{name}" or s.endswith("_" + name) for s in swpl):
            renamed.add(name)
        else:
            missing.add(name)
    return {
        "module": module,
        "swpl_only": False,
        "exact": exact,
        "renamed": renamed,
        "missing": missing,
        "swpl": swpl,
    }


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    ap.add_argument("--strict", action="store_true", help="fail on REQUIRED gaps")
    ap.add_argument("--module", action="append", help="limit to one module (repeatable)")
    args = ap.parse_args()

    modules = sorted(
        p.stem for p in STDLIB.glob("*.swpl") if not args.module or p.stem in args.module
    )
    failures = []
    for module in modules:
        info = classify(module)
        if info["swpl_only"]:
            print(f"{module}: SWPL-only ({len(info['swpl'])} public names)")
            continue
        print(
            f"{module}: exact={len(info['exact'])} "
            f"renamed={len(info['renamed'])} missing={len(info['missing'])}"
        )
        if info["renamed"]:
            print(f"  renamed: {', '.join(sorted(info['renamed']))}")
        if module in REQUIRED:
            for name in REQUIRED[module]:
                if name not in info["swpl"]:
                    failures.append(f"{module}.{name}")
                    print(f"  REQUIRED-MISSING: {name}")
    total_missing = 0
    print(f"modules={len(modules)} required_failures={len(failures)}")
    if failures:
        print("STRICT FAILURES: " + ", ".join(failures))
        if args.strict:
            return 1
    print("PARITY_REPORT_OK")
    return 0


if __name__ == "__main__":
    sys.exit(main())
