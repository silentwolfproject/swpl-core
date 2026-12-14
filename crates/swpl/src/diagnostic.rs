//! Compiler diagnostics, SWPL style.
//!
//! A diagnostic should answer, at a glance: how severe is this, what went
//! wrong, where exactly, and what can the user do about it. The rendering is
//! deliberately compact:
//!
//! ```text
//! error: unresolved name 'prnt'
//!   --> src/main.swpl:2:5
//!    |
//!  2 |     prnt("halo");
//!    |     ^^^^
//!    = help: did you mean 'print'?
//! ```
//!
//! Color is used only when stderr is a terminal (and neither `NO_COLOR` nor
//! `TERM=dumb` says otherwise); `SWPL_COLOR=always|never` overrides. When
//! piped, output stays plain so scripts and tests see stable text.

use std::fmt;

#[allow(dead_code)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Severity {
    Error,
    Warning,
    Note,
}

#[derive(Clone, Debug)]
pub struct Diagnostic {
    pub message: String,
    pub line: usize,
    pub column: usize,
    pub is_error: bool,
    pub severity: Severity,
    pub code: Option<String>,
    pub help: Option<String>,
    pub notes: Vec<String>,
    /// Path of the file the diagnostic points at, when known.
    pub file: Option<String>,
    /// Length (in characters) of the underlined span on `source_line`.
    pub span_len: usize,
    /// Text of the offending source line, when known.
    pub source_line: Option<String>,
    /// Text that should be inserted into `source_line` to fix the problem
    /// (e.g. the closing quote of an unterminated string). Rendered spliced
    /// into the displayed line — bold green when color is on — with a
    /// matching green caret, so the user sees the exact repair in place.
    pub insertion_text: Option<String>,
    /// 1-based character column in `source_line` where `insertion_text`
    /// belongs (`source_line` length + 1 appends at end of line).
    pub insertion_column: usize,
}

impl Diagnostic {
    pub fn error(message: impl Into<String>) -> Self {
        Self::at(message, 0, 0)
    }

    pub fn at(message: impl Into<String>, line: usize, column: usize) -> Self {
        Self {
            message: message.into(),
            line,
            column,
            is_error: true,
            severity: Severity::Error,
            code: None,
            help: None,
            notes: Vec::new(),
            file: None,
            span_len: 0,
            source_line: None,
            insertion_text: None,
            insertion_column: 0,
        }
    }

    #[allow(dead_code)]
    pub fn warning(message: impl Into<String>) -> Self {
        Self::warning_at(message, 0, 0)
    }

    #[allow(dead_code)]
    pub fn warning_at(message: impl Into<String>, line: usize, column: usize) -> Self {
        Self {
            message: message.into(),
            line,
            column,
            is_error: false,
            severity: Severity::Warning,
            code: None,
            help: None,
            notes: Vec::new(),
            file: None,
            span_len: 0,
            source_line: None,
            insertion_text: None,
            insertion_column: 0,
        }
    }

    pub fn with_code(mut self, code: impl Into<String>) -> Self {
        self.code = Some(code.into());
        self
    }

    pub fn with_help(mut self, help: impl Into<String>) -> Self {
        self.help = Some(help.into());
        self
    }

    pub fn with_note(mut self, note: impl Into<String>) -> Self {
        self.notes.push(note.into());
        self
    }

    /// Attach text to insert into the displayed source line at
    /// `column` (1-based, in characters). See `insertion_text`.
    pub fn with_insertion(mut self, text: impl Into<String>, column: usize) -> Self {
        self.insertion_text = Some(text.into());
        self.insertion_column = column;
        self
    }

    pub fn with_file(mut self, file: impl Into<String>) -> Self {
        self.file = Some(file.into());
        self
    }

    /// Attach a "did you mean '…'?" suggestion, if one was found.
    pub fn with_suggestion(mut self, suggestion: Option<String>) -> Self {
        if let Some(name) = suggestion {
            let text = format!("did you mean '{}'?", name);
            match &mut self.help {
                None => self.help = Some(text),
                Some(h) => {
                    h.push_str(&format!("; {}", text));
                }
            }
        }
        self
    }

    pub fn is_warning(&self) -> bool {
        self.severity == Severity::Warning
    }

    /// Render this diagnostic. `color` adds ANSI styling (see module docs).
    pub fn render(&self, color: bool) -> String {
        let level = match self.severity {
            Severity::Error => "error",
            Severity::Warning => "warning",
            Severity::Note => "note",
        };
        let code = match &self.code {
            Some(c) => format!("[{}]", c),
            None => String::new(),
        };
        let mut out = String::new();
        if color {
            let color_code = match self.severity {
                Severity::Error => "1;31",
                Severity::Warning => "1;33",
                Severity::Note => "1;36",
            };
            out.push_str(&format!("\x1b[{}m{}{}\x1b[0m", color_code, level, code));
        } else {
            out.push_str(&format!("{}{}", level, code));
        }
        out.push_str(&format!(": {}", self.message));

        let gutter = if self.line > 0 {
            self.line.to_string().len()
        } else {
            1
        };
        let pad = " ".repeat(gutter);
        let paint = |text: &str| -> String {
            if color {
                format!("\x1b[1;34m{}\x1b[0m", text)
            } else {
                text.to_string()
            }
        };

        // Location line: "--> file:line:col" (or the parts that are known).
        let location = match (&self.file, self.line) {
            (Some(f), 0) => Some(f.clone()),
            (Some(f), _) => Some(format!("{}:{}:{}", f, self.line, self.column)),
            (None, 0) => None,
            (None, _) => Some(format!("{}:{}", self.line, self.column)),
        };
        if let Some(loc) = location {
            out.push_str(&format!("\n{} {} {}", pad, paint("-->"), loc));
        }

        // Source snippet with underline:
        //   |
        // 2 |     prnt("halo");
        //   |     ^^^^
        if let (Some(source), line) = (&self.source_line, self.line) {
            if line > 0 {
                let shown: String = source.chars().take(200).collect();
                let cleaned: String = shown
                    .chars()
                    .map(|c| if c == '\t' { ' ' } else { c })
                    .collect();
                // Splice any suggested insertion (e.g. a closing quote)
                // into the displayed line at its exact position, green
                // when color is on, so the repair is visible in place:
                //   2 |     var juan = "test"     <- final " is the fix
                //   |                ^^^^^^      (last caret green)
                let cleaned_chars: Vec<char> = cleaned.chars().collect();
                let ins_begin = if self.insertion_text.is_some() {
                    self.insertion_column.saturating_sub(1)
                } else {
                    usize::MAX
                };
                let ins_len = self
                    .insertion_text
                    .as_ref()
                    .map(|t| t.chars().count())
                    .unwrap_or(0);
                let display_line: String = match &self.insertion_text {
                    Some(text) => {
                        let at = ins_begin.min(cleaned_chars.len());
                        let mut s: String = cleaned_chars[..at].iter().collect();
                        while s.chars().count() < ins_begin {
                            s.push(' ');
                        }
                        if color {
                            s.push_str(&format!("\x1b[1;32m{}\x1b[0m", text));
                        } else {
                            s.push_str(text);
                        }
                        let suffix: String = cleaned_chars[at..].iter().collect();
                        s.push_str(suffix.trim_end());
                        s
                    }
                    None => cleaned.trim_end().to_string(),
                };
                out.push_str(&format!("\n{} {}", pad, paint("|")));
                out.push_str(&format!(
                    "\n{} {} {}",
                    paint(&line.to_string()),
                    paint("|"),
                    display_line
                ));
                // Caret line: severity carets over the offending span,
                // plus green carets over the inserted text. Built per
                // position so the two runs align even when adjacent.
                let span_start = self.column.saturating_sub(1);
                let span_len = self.span_len.max(1);
                let width =
                    (span_start + span_len).max(if ins_len > 0 { ins_begin + ins_len } else { 0 });
                let mut kinds = vec![0u8; width];
                for k in kinds
                    .iter_mut()
                    .take(span_start + span_len)
                    .skip(span_start)
                {
                    *k = 1;
                }
                if ins_len > 0 {
                    for k in kinds.iter_mut().take(ins_begin + ins_len).skip(ins_begin) {
                        *k = 2;
                    }
                }
                let sev_code = match self.severity {
                    Severity::Error => "1;31",
                    Severity::Warning => "1;33",
                    Severity::Note => "1;36",
                };
                let mut caret_text = String::new();
                let mut i = 0;
                while i < kinds.len() {
                    let kind = kinds[i];
                    let mut j = i + 1;
                    while j < kinds.len() && kinds[j] == kind {
                        j += 1;
                    }
                    let run = j - i;
                    match kind {
                        0 => caret_text.push_str(&" ".repeat(run)),
                        1 => {
                            let cs = "^".repeat(run);
                            if color {
                                caret_text.push_str(&format!("\x1b[{}m{}\x1b[0m", sev_code, cs));
                            } else {
                                caret_text.push_str(&cs);
                            }
                        }
                        _ => {
                            let cs = "^".repeat(run);
                            if color {
                                caret_text.push_str(&format!("\x1b[1;32m{}\x1b[0m", cs));
                            } else {
                                caret_text.push_str(&cs);
                            }
                        }
                    }
                    i = j;
                }
                out.push_str(&format!("\n{} {} {}", pad, paint("|"), caret_text));
            }
        }

        let label = |word: &str| -> String {
            if color {
                format!("\x1b[1;32m{} {}:\x1b[0m", "=", word)
            } else {
                format!("= {}:", word)
            }
        };
        if let Some(help) = &self.help {
            out.push_str(&format!("\n{} {}", pad, label("help")));
            out.push_str(&format!(" {}", help));
        }
        for note in &self.notes {
            out.push_str(&format!("\n{} {}", pad, label("note")));
            out.push_str(&format!(" {}", note));
        }
        out
    }
}

impl fmt::Display for Diagnostic {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.render(false))
    }
}

/// Whether diagnostics should be colored on stderr. Honors, in order:
/// `SWPL_COLOR=always|never`, `NO_COLOR` (any value), `TERM=dumb`, and
/// finally whether stderr is a terminal.
pub fn color_enabled() -> bool {
    if let Ok(v) = std::env::var("SWPL_COLOR") {
        match v.trim().to_ascii_lowercase().as_str() {
            "always" | "1" | "true" | "force" => return true,
            "never" | "0" | "false" => return false,
            _ => {}
        }
    }
    if std::env::var_os("NO_COLOR").is_some() {
        return false;
    }
    if std::env::var("TERM").map(|t| t == "dumb").unwrap_or(false) {
        return false;
    }
    use std::io::IsTerminal;
    std::io::stderr().is_terminal()
}

/// Print diagnostics to stderr: deduplicated, capped so a broken file cannot
/// flood the terminal, colored when [`color_enabled`].
pub fn print_diagnostics(diagnostics: &[Diagnostic]) {
    print_diagnostics_colored(diagnostics, color_enabled());
}

#[allow(clippy::type_complexity)]
pub fn print_diagnostics_colored(diagnostics: &[Diagnostic], color: bool) {
    const MAX_SHOWN: usize = 12;
    let mut seen: Vec<(String, Option<String>, usize, usize, Option<String>)> = Vec::new();
    let mut unique: Vec<&Diagnostic> = Vec::new();
    for d in diagnostics {
        let key = (
            d.message.clone(),
            d.file.clone(),
            d.line,
            d.column,
            d.code.clone(),
        );
        if !seen.contains(&key) {
            seen.push(key);
            unique.push(d);
        }
    }
    for d in unique.iter().take(MAX_SHOWN) {
        eprintln!("{}", d.render(color));
    }
    let hidden = unique.len().saturating_sub(MAX_SHOWN);
    if hidden > 0 {
        let note = format!(
            "... and {} more diagnostic(s) not shown; fix the first error(s) above",
            hidden
        );
        if color {
            eprintln!("\x1b[1;36mnote\x1b[0m: {}", note);
        } else {
            eprintln!("note: {}", note);
        }
    }
}

/// Best "did you mean" candidate for `name` among `candidates`, if any is
/// close enough (small edit distance, shared prefix, or case-only mismatch).
pub fn did_you_mean<'a>(
    name: &str,
    candidates: impl IntoIterator<Item = &'a str>,
) -> Option<String> {
    let mut best: Option<(usize, &str)> = None;
    for cand in candidates {
        if cand == name || cand.is_empty() {
            continue;
        }
        let dist = edit_distance(&name.to_lowercase(), &cand.to_lowercase());
        let threshold = match name.chars().count() {
            0..=4 => 1,
            5..=8 => 2,
            _ => 3,
        };
        let prefix_related = name.len() >= 3
            && cand.len() >= 3
            && (cand.starts_with(name) || name.starts_with(cand));
        if dist > threshold && !prefix_related {
            continue;
        }
        let score = if prefix_related { dist.min(1) } else { dist };
        match best {
            Some((best_score, _)) if score >= best_score => {}
            _ => best = Some((score, cand)),
        }
    }
    best.map(|(_, c)| c.to_string())
}

fn edit_distance(a: &str, b: &str) -> usize {
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    if a.is_empty() {
        return b.len();
    }
    if b.is_empty() {
        return a.len();
    }
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    let mut cur = vec![0usize; b.len() + 1];
    for i in 1..=a.len() {
        cur[0] = i;
        for j in 1..=b.len() {
            let cost = if a[i - 1] == b[j - 1] { 0 } else { 1 };
            cur[j] = (prev[j] + 1).min(cur[j - 1] + 1).min(prev[j - 1] + cost);
        }
        std::mem::swap(&mut prev, &mut cur);
    }
    prev[b.len()]
}

/// Identifiers quoted in a diagnostic message, in order of appearance.
/// Messages in this compiler quote names like `'prnt'`; those are exactly
/// the tokens a source search can locate.
pub fn quoted_names(message: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut rest = message;
    while let Some(open) = rest.find('\'') {
        let after = &rest[open + 1..];
        match after.find('\'') {
            Some(close) => {
                let name = &after[..close];
                if !name.is_empty()
                    && name
                        .chars()
                        .next()
                        .map(|c| c.is_ascii_alphabetic() || c == '_')
                        .unwrap_or(false)
                    && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
                {
                    out.push(name.to_string());
                }
                rest = &after[close + 1..];
            }
            None => break,
        }
    }
    out
}

fn span_at(source_line: &str, column: usize) -> usize {
    let start = column.saturating_sub(1);
    let chars: Vec<char> = source_line.chars().collect();
    if start >= chars.len() {
        return 1;
    }
    let first = chars[start];
    let is_ident = |c: char| c.is_ascii_alphanumeric() || c == '_';
    if is_ident(first) {
        let mut len = 0;
        for c in chars.iter().skip(start) {
            if is_ident(*c) || (*c == '.' && first.is_ascii_digit()) {
                len += 1;
            } else {
                break;
            }
        }
        // String prefixes (`r"..."`, `f"..."`, `rf"..."`): the span runs
        // through the string body, not just the prefix letter.
        let word: String = chars[start..start + len]
            .iter()
            .collect::<String>()
            .to_ascii_lowercase();
        let quote_at = start + len;
        if matches!(word.as_str(), "f" | "r" | "fr" | "rf")
            && quote_at < chars.len()
            && (chars[quote_at] == '"' || chars[quote_at] == '\'')
        {
            let q = chars[quote_at];
            let mut total = len + 1;
            let mut escaped = false;
            for c in chars.iter().skip(quote_at + 1) {
                total += 1;
                if escaped {
                    escaped = false;
                } else if *c == '\\' {
                    escaped = true;
                } else if *c == q {
                    break;
                }
            }
            return total;
        }
        len.max(1)
    } else if first == '"' || first == '\'' {
        let mut len = 1;
        let mut escaped = false;
        for c in chars.iter().skip(start + 1) {
            len += 1;
            if escaped {
                escaped = false;
            } else if *c == '\\' {
                escaped = true;
            } else if *c == first {
                break;
            }
        }
        len
    } else {
        1
    }
}

/// Fill file/snippet/span from a known source text for a diagnostic whose
/// line is already known.
pub fn attach_source(diag: &mut Diagnostic, file: &str, source: &str) {
    if diag.line == 0 {
        return;
    }
    if diag.file.is_none() {
        diag.file = Some(file.to_string());
    }
    if diag.source_line.is_none() {
        if let Some(text) = source.lines().nth(diag.line - 1) {
            diag.source_line = Some(text.to_string());
        } else if diag.line == source.lines().count() + 1
            && (source.is_empty() || source.ends_with('\n'))
        {
            // EOF just past a trailing newline: the (empty) last line.
            // Snippets anchored here (e.g. unterminated triple-quoted
            // strings) still render, with any insertion shown on it.
            diag.source_line = Some(String::new());
        }
    }
    if diag.span_len == 0 {
        if let Some(text) = &diag.source_line {
            diag.span_len = span_at(text, diag.column.max(1));
        } else {
            diag.span_len = 1;
        }
    }
}

fn word_before(source: &str, byte_pos: usize) -> String {
    let before = source[..byte_pos].trim_end();
    let mut word = String::new();
    for c in before.chars().rev() {
        if c.is_ascii_alphanumeric() || c == '_' {
            word.push(c);
        } else {
            break;
        }
    }
    word.chars().rev().collect()
}

/// Blank out every byte that is not code (line comments and string
/// literal bodies) while preserving byte offsets and newlines, so a
/// name search over the result only finds real code occurrences. A
/// diagnostic must never anchor on the word `key` inside a `#` comment
/// in an unrelated stdlib file (this hid the real site of
/// "assignment to unresolved name 'key'" in user code). Strings are
/// masked the same way, except an `r"..."` prefix disables escape
/// processing. f-string interpolation holes are masked too: locating a
/// diagnostic inside `{...}` is rarer than a false hit on literal text.
fn mask_non_code(source: &str) -> Vec<u8> {
    #[derive(PartialEq)]
    enum State {
        Code,
        Comment,
        Str(u8, bool),
        Triple(u8, bool),
    }
    let bytes = source.as_bytes();
    let mut masked = bytes.to_vec();
    let mut state = State::Code;
    let mut i = 0usize;
    while i < bytes.len() {
        let b = bytes[i];
        match &state {
            State::Code => {
                if b == b'#' {
                    masked[i] = b' ';
                    state = State::Comment;
                } else if b == b'"' || b == b'\'' {
                    // r"..." / R'...' raw strings: no escapes inside.
                    let raw = i > 0
                        && (bytes[i - 1] == b'r' || bytes[i - 1] == b'R')
                        && (i < 2
                            || !(bytes[i - 2].is_ascii_alphanumeric() || bytes[i - 2] == b'_'));
                    if bytes.get(i..i + 3) == Some(&[b, b, b]) {
                        masked[i] = b' ';
                        masked[i + 1] = b' ';
                        masked[i + 2] = b' ';
                        state = State::Triple(b, raw);
                        i += 2;
                    } else {
                        masked[i] = b' ';
                        state = State::Str(b, raw);
                    }
                }
            }
            State::Comment => {
                if b == b'\n' {
                    state = State::Code;
                } else {
                    masked[i] = b' ';
                }
            }
            State::Str(q, raw) => {
                if b != b'\n' {
                    masked[i] = b' ';
                }
                if !raw && b == b'\\' {
                    if let Some(next) = masked.get_mut(i + 1) {
                        if *next != b'\n' {
                            *next = b' ';
                        }
                        i += 1;
                    }
                } else if b == *q {
                    state = State::Code;
                } else if b == b'\n' {
                    // Unterminated string on this line: resync at code.
                    state = State::Code;
                }
            }
            State::Triple(q, raw) => {
                if b != b'\n' {
                    masked[i] = b' ';
                }
                if !raw && b == b'\\' {
                    if let Some(next) = masked.get_mut(i + 1) {
                        if *next != b'\n' {
                            *next = b' ';
                        }
                        i += 1;
                    }
                } else if b == *q && bytes.get(i..i + 3) == Some(&[*q, *q, *q]) {
                    masked[i + 1] = b' ';
                    masked[i + 2] = b' ';
                    state = State::Code;
                    i += 2;
                }
            }
        }
        i += 1;
    }
    masked
}

/// Locate a location-less diagnostic in the given (file, source) pairs by
/// searching for the quoted names in its message. This is a heuristic used
/// for pipeline stages whose AST carries no spans (semantic checks, typed
/// HIR): occurrences after a `.` (member access) and before `(` (call site)
/// are preferred, declarations (`fn name`, `class name`) are deprioritized.
/// Diagnostics that already have a line only gain file/snippet text.
#[allow(clippy::type_complexity)]
pub fn locate_in_sources(diag: &mut Diagnostic, files: &[(String, String)]) {
    if files.is_empty() || diag.source_line.is_some() {
        return;
    }
    if diag.line > 0 {
        if let Some(file) = diag.file.clone() {
            if let Some((_, src)) = files.iter().find(|(name, _)| name == &file) {
                attach_source(diag, &file, src);
            }
            return;
        }
        if files.len() == 1 {
            let (file, src) = &files[0];
            attach_source(diag, file, src);
        }
        return;
    }
    let candidates = quoted_names(&diag.message);
    if candidates.is_empty() {
        return;
    }
    // Search masked copies (comments/strings blanked) so a name that
    // only appears in prose — e.g. `key` in a stdlib `#` comment — can
    // never anchor the diagnostic. Byte offsets are preserved, so line
    // and column are computed against the original source below.
    let masked: Vec<String> = files
        .iter()
        .map(|(_, s)| String::from_utf8_lossy(&mask_non_code(s)).into_owned())
        .collect();
    // (score, candidate index, file index, file, line, column, span, line text)
    let mut best: Option<(i32, usize, usize, String, usize, usize, usize, String)> = None;
    for (cand_idx, name) in candidates.iter().enumerate() {
        for (file_idx, (file, source)) in files.iter().enumerate() {
            let masked_source = &masked[file_idx];
            let bytes = masked_source.as_bytes();
            let mut search_from = 0usize;
            while search_from < bytes.len() {
                let Some(rel) = masked_source[search_from..].find(name.as_str()) else {
                    break;
                };
                let pos = search_from + rel;
                let end = pos + name.len();
                let before_ok =
                    pos == 0 || !bytes[pos - 1].is_ascii_alphanumeric() && bytes[pos - 1] != b'_';
                let after_ok =
                    end >= bytes.len() || !bytes[end].is_ascii_alphanumeric() && bytes[end] != b'_';
                search_from = end.max(pos + 1);
                if !before_ok || !after_ok {
                    continue;
                }
                let mut score: i32 = 0;
                if pos > 0 && bytes[pos - 1] == b'.' {
                    score += 6;
                }
                match word_before(masked_source, pos.saturating_sub(1)).as_str() {
                    // A declaration site is almost never where the problem
                    // is used; penalize it more than any call-site bonus.
                    "fn" | "class" => score -= 12,
                    "let" | "var" => score -= 6,
                    // Import statements are where import problems live
                    // (not exported, ambiguous alias, ...).
                    "import" => score += 6,
                    "as" => score += 3,
                    _ => {}
                }
                let mut next = end;
                while next < bytes.len() && bytes[next] == b' ' {
                    next += 1;
                }
                if next < bytes.len() && bytes[next] == b'(' {
                    score += 4;
                }
                // A member assignment target (`obj.field = ...`) is a
                // write site; read errors ("has no member ...") belong
                // at reads, so a write loses ties to a read. A lone
                // write occurrence still anchors the diagnostic. The
                // inverse holds for assignment errors themselves
                // ("cannot use augmented assignment '+=' on member
                // 'v' ..."): writes win, and a compound write
                // (`obj.field += ...`) beats any earlier plain write.
                if pos > 0 && bytes[pos - 1] == b'.' && next < bytes.len() {
                    let is_compound_write = matches!(bytes[next], b'+' | b'-' | b'*' | b'/' | b'%')
                        && bytes.get(next + 1) == Some(&b'=');
                    let is_write = (bytes[next] == b'=' && bytes.get(next + 1) != Some(&b'='))
                        || is_compound_write;
                    if is_write {
                        let wants_write = diag.message.contains("assignment");
                        if wants_write {
                            score += 6;
                            if is_compound_write {
                                score += 6;
                            }
                        } else {
                            score -= 3;
                        }
                    }
                }
                let line_no = source[..pos].matches('\n').count() + 1;
                let line_start = source[..pos].rfind('\n').map(|i| i + 1).unwrap_or(0);
                let column = source[line_start..pos].chars().count() + 1;
                let line_text = source[line_start..]
                    .lines()
                    .next()
                    .unwrap_or("")
                    .to_string();
                let entry = (
                    score,
                    cand_idx,
                    file_idx,
                    file.clone(),
                    line_no,
                    column,
                    name.chars().count(),
                    line_text,
                );
                // Higher score wins. On a score tie the earlier quoted
                // candidate stays the subject of the diagnostic; for
                // the same candidate a later file wins the tie — the
                // load order puts dependencies (stdlib) before the root
                // file, and a root-file error must not be anchored on
                // an equally-scored occurrence inside a dependency
                // (e.g. the `value` parameter of an unrelated stdlib
                // function beating the user's own assignment). Within
                // one file the earliest occurrence still wins.
                let better = match &best {
                    None => true,
                    Some(b) => {
                        entry.0 > b.0
                            || (entry.0 == b.0
                                && (entry.1 < b.1 || (entry.1 == b.1 && entry.2 > b.2)))
                    }
                };
                if better {
                    best = Some(entry);
                }
            }
        }
    }
    if let Some((_, _, _, file, line_no, column, span, line_text)) = best {
        diag.file = Some(file);
        diag.line = line_no;
        diag.column = column;
        diag.span_len = span;
        diag.source_line = Some(line_text);
    }
}

/// Enrich every diagnostic in place from the given source files.
pub fn enrich(diagnostics: &mut [Diagnostic], files: &[(String, String)]) {
    for d in diagnostics.iter_mut() {
        locate_in_sources(d, files);
    }
}

#[cfg(test)]
mod tests {
    use super::{Diagnostic, Severity};

    #[test]
    fn warning_metadata_formats_code_help_and_notes() {
        let diagnostic = Diagnostic::warning_at("unused binding 'value'", 4, 9)
            .with_code("W0001")
            .with_help("prefix the binding with '_' if it is intentionally unused")
            .with_note("warnings do not fail compilation unless explicitly denied");
        assert_eq!(diagnostic.severity, Severity::Warning);
        assert!(!diagnostic.is_error);
        assert!(diagnostic.is_warning());
        let rendered = diagnostic.to_string();
        assert!(rendered.contains("warning[W0001]"));
        assert!(rendered.contains("--> 4:9"));
        assert!(rendered.contains("= help:"));
        assert!(rendered.contains("= note:"));
    }

    #[test]
    fn snippet_render_underlines_the_span() {
        let source = "fn main() {\n    prnt(\"halo\");\n}\n";
        let mut d = Diagnostic::error("unresolved name 'prnt'")
            .with_file("main.swpl")
            .with_suggestion(Some("print".to_string()));
        super::locate_in_sources(&mut d, &[(("main.swpl".to_string()), source.to_string())]);
        let rendered = d.render(false);
        assert!(rendered.contains("main.swpl:2:5"), "got:\n{}", rendered);
        assert!(rendered.contains("prnt(\"halo\")"), "got:\n{}", rendered);
        assert!(rendered.contains("^^^^"), "got:\n{}", rendered);
        assert!(
            rendered.contains("did you mean 'print'?"),
            "got:\n{}",
            rendered
        );
        assert!(!rendered.contains('\x1b'));
        let colored = d.render(true);
        assert!(colored.contains('\x1b'), "got:\n{}", colored);
    }

    #[test]
    fn did_you_mean_picks_close_names_only() {
        use super::did_you_mean;
        assert_eq!(
            did_you_mean("prnt", ["print", "println", "range"]).as_deref(),
            Some("print")
        );
        assert_eq!(
            did_you_mean("ValueErrorr", ["ValueError", "TypeError"]).as_deref(),
            Some("ValueError")
        );
        assert_eq!(did_you_mean("xyzzy", ["print", "range"]), None);
        // Member typo against the members of a class.
        assert_eq!(
            did_you_mean("widht", ["width", "height"]).as_deref(),
            Some("width")
        );
    }

    #[test]
    fn locate_prefers_member_use_over_class_definition() {
        let source = "class Point { var x: int = 0; }\nfn main() {\n    let p = Point();\n    print(p.z);\n}\n";
        let mut d = Diagnostic::error("class 'Point' has no member 'z'");
        super::locate_in_sources(&mut d, &[(("m.swpl".to_string()), source.to_string())]);
        assert_eq!(d.line, 4, "got:\n{}", d.render(false));
        assert_eq!(d.column, 13);
        assert_eq!(d.span_len, 1);
    }

    #[test]
    fn locate_prefers_member_read_over_earlier_member_write() {
        // `self.held = 5` (a write) appears before the offending read
        // `e.held`; both score the member-access bonus, so the write
        // penalty must let the read win.
        let source = "class MyError(ValueError) {\n    var held: any;\n    fn __init__(self) { self.held = 5; }\n}\nfn main() {\n    try { raise MyError(); } except MyError as e { print(e.held); }\n}\n";
        let mut d = Diagnostic::error("type str has no member 'held'");
        super::locate_in_sources(&mut d, &[("m.swpl".to_string(), source.to_string())]);
        assert_eq!(d.line, 6, "got:\n{}", d.render(false));
    }

    #[test]
    fn locate_prefers_compound_member_write_for_augmented_assignment() {
        // `self.v = v` (plain write) and `return self.v` (read) both
        // appear before the offending `b.v += 2`; the diagnostic is
        // about augmented assignment, so the compound write must win.
        let source = "class Box {\n    var v: int;\n    fn __init__(self) { self.v = 1; }\n    fn get(self) -> int { return self.v; }\n}\nfn main() {\n    var b = make();\n    b.v += 2;\n}\n";
        let mut d = Diagnostic::error(
            "main: cannot use augmented assignment '+=' on member 'v' of type any",
        );
        super::locate_in_sources(&mut d, &[("m.swpl".to_string(), source.to_string())]);
        assert_eq!(d.line, 8, "got:\n{}", d.render(false));
    }

    #[test]
    fn locate_prefers_variable_declaration_over_enclosing_function() {
        let source = "fn main() {\n    let unused_value = 1;\n    print(\"hi\");\n}\n";
        let mut d = Diagnostic::warning("local variable 'unused_value' in 'main' is never read");
        super::locate_in_sources(&mut d, &[("w.swpl".to_string(), source.to_string())]);
        assert_eq!(d.line, 2, "got:\n{}", d.render(false));
        assert_eq!(d.span_len, "unused_value".len());
    }

    #[test]
    fn locate_ignores_comments_and_strings_and_prefers_root_file_on_ties() {
        // Regression: with `import os`, an unresolved assignment in the
        // root file anchored on `key` inside an os.swpl `#` comment and
        // on the `value` parameter of an unrelated stdlib function.
        let stdlib = "# aliases: `os.getenv(key, default)`\nfn set_env(name: str, value: str) -> bool { return true; }\n";
        let root = "import os;\nfn main() {\n    key = 5;\n    value = 6;\n    print(\"value in a string\");\n}\n";
        let files = vec![
            ("os.swpl".to_string(), stdlib.to_string()),
            ("main.swpl".to_string(), root.to_string()),
        ];
        let mut d = Diagnostic::error("assignment to unresolved name 'key'");
        super::locate_in_sources(&mut d, &files);
        assert_eq!(
            d.file.as_deref(),
            Some("main.swpl"),
            "got:\n{}",
            d.render(false)
        );
        assert_eq!(d.line, 3, "got:\n{}", d.render(false));

        let mut d = Diagnostic::error("assignment to unresolved name 'value'");
        super::locate_in_sources(&mut d, &files);
        assert_eq!(
            d.file.as_deref(),
            Some("main.swpl"),
            "got:\n{}",
            d.render(false)
        );
        assert_eq!(d.line, 4, "got:\n{}", d.render(false));
    }

    #[test]
    fn attach_source_computes_span_from_existing_location() {
        let source = "fn main() {\n    print(\"hi\");\n}\n";
        let mut d = Diagnostic::at("expected ')' after parameters", 1, 4);
        super::attach_source(&mut d, "a.swpl", source);
        assert_eq!(d.span_len, 4); // "main"
        assert!(d.source_line.is_some());
    }
}
