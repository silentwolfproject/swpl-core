use crate::{
    diagnostic::Diagnostic,
    token::{FStrPart, Token, TokenKind as K},
};

pub struct Lexer {
    chars: Vec<char>,
    pos: usize,
    line: usize,
    col: usize,
}

impl Lexer {
    pub fn new(src: &str) -> Self {
        Self {
            chars: src.chars().collect(),
            pos: 0,
            line: 1,
            col: 1,
        }
    }

    fn peek(&self) -> char {
        self.chars.get(self.pos).copied().unwrap_or('\0')
    }
    fn peek2(&self) -> char {
        self.chars.get(self.pos + 1).copied().unwrap_or('\0')
    }
    fn advance(&mut self) -> char {
        let c = self.peek();
        if c != '\0' {
            self.pos += 1;
            if c == '\n' {
                self.line += 1;
                self.col = 1;
            } else {
                self.col += 1;
            }
        }
        c
    }
    fn token(&self, kind: K, line: usize, col: usize) -> Token {
        Token {
            kind,
            line,
            column: col,
        }
    }

    /// Consume one escape sequence (the backslash is already consumed;
    /// the escape character is current) and push the decoded char(s).
    fn lex_escape(&mut self, value: &mut String, errors: &mut Vec<Diagnostic>) {
        let esc = self.advance();
        match esc {
            'n' => value.push('\n'),
            'r' => value.push('\r'),
            't' => value.push('\t'),
            '0' => value.push('\0'),
            'a' => value.push('\x07'),
            'b' => value.push('\x08'),
            'f' => value.push('\x0c'),
            'v' => value.push('\x0b'),
            '\\' => value.push('\\'),
            '"' => value.push('"'),
            '\'' => value.push('\''),
            'x' | 'u' => {
                let digits = if esc == 'x' { 2 } else { 4 };
                let mut hex = String::new();
                for _ in 0..digits {
                    let d = self.peek();
                    if d.is_ascii_hexdigit() {
                        hex.push(self.advance());
                    } else {
                        break;
                    }
                }
                match u32::from_str_radix(&hex, 16).ok().and_then(char::from_u32) {
                    Some(ch) if hex.len() == digits => value.push(ch),
                    _ => errors.push(Diagnostic::at(
                        format!("invalid escape sequence \\{}{}", esc, hex),
                        self.line,
                        self.col.saturating_sub(1),
                    )),
                }
            }
            other => errors.push(Diagnostic::at(
                format!("invalid escape sequence \\{}", other),
                self.line,
                self.col.saturating_sub(1),
            )),
        }
    }

    fn at_triple_quote(&self, quote: char) -> bool {
        self.peek() == quote
            && self.peek2() == quote
            && self.chars.get(self.pos + 2).copied() == Some(quote)
    }

    /// Diagnostic for a string that never closed. Carries the exact
    /// closing quote(s) as an insertion suggestion so the rendered error
    /// shows the repair in place (green in color mode): for single-line
    /// strings the quote belongs at the end of the opening line (the
    /// typical forgotten-quote typo); for triple-quoted strings it
    /// belongs at end of file, where the diagnostic is anchored instead.
    fn unterminated_diag(
        &self,
        message: &str,
        quote: char,
        triple: bool,
        start_line: usize,
        start_col: usize,
        start_pos: usize,
    ) -> Diagnostic {
        let closing = if triple {
            quote.to_string().repeat(3)
        } else {
            quote.to_string()
        };
        if triple {
            let mut d = Diagnostic::at(message, self.line, self.col.max(1))
                .with_help(format!(
                    "add a closing `{}` at the end of the file (the inserted quotes are shown in the line above)",
                    closing
                ))
                .with_insertion(closing, self.col.max(1));
            d.span_len = 1;
            if self.line != start_line {
                d.notes.push(format!(
                    "string started on line {} at column {}",
                    start_line, start_col
                ));
            }
            d
        } else {
            // End of the line the string opened on (excluding a CR of a
            // CRLF pair): the column just past its last character.
            let mut line_start = start_pos;
            while line_start > 0 && self.chars[line_start - 1] != '\n' {
                line_start -= 1;
            }
            let mut line_end = start_pos;
            while line_end < self.chars.len() && self.chars[line_end] != '\n' {
                line_end += 1;
            }
            if line_end > line_start && self.chars[line_end - 1] == '\r' {
                line_end -= 1;
            }
            let insert_col = line_end - line_start + 1;
            Diagnostic::at(message, start_line, start_col)
                .with_help(format!(
                    "add a closing `{}` at the end of this line (the inserted quote is shown in the line above); for a string that spans lines, close it on its last line or use triple quotes {0}{0}{0}...{0}{0}{0}",
                    quote
                ))
                .with_insertion(closing, insert_col)
        }
    }

    /// Scan a raw (r-prefix) string body; the opening quote is current.
    fn scan_raw_string(&mut self, errors: &mut Vec<Diagnostic>, line: usize, col: usize) -> String {
        let start_pos = self.pos;
        let quote = self.peek();
        let triple = self.at_triple_quote(quote);
        for _ in 0..if triple { 3 } else { 1 } {
            self.advance();
        }
        let mut value = String::new();
        let mut closed = false;
        while self.peek() != '\0' {
            if triple {
                if self.at_triple_quote(quote) {
                    self.advance();
                    self.advance();
                    self.advance();
                    closed = true;
                    break;
                }
            } else if self.peek() == quote {
                self.advance();
                closed = true;
                break;
            }
            value.push(self.advance());
        }
        if !closed {
            errors.push(self.unterminated_diag(
                "unterminated string literal",
                quote,
                triple,
                line,
                col,
                start_pos,
            ));
        }
        value
    }

    /// Scan an f-string body (prefix already consumed; opening quote is
    /// current). Returns literal text runs and raw replacement fields.
    fn scan_fstring(
        &mut self,
        raw: bool,
        errors: &mut Vec<Diagnostic>,
        line: usize,
        col: usize,
    ) -> Vec<FStrPart> {
        let start_pos = self.pos;
        let quote = self.peek();
        let triple = self.at_triple_quote(quote);
        for _ in 0..if triple { 3 } else { 1 } {
            self.advance();
        }
        let mut parts: Vec<FStrPart> = Vec::new();
        let mut text = String::new();
        let mut closed = false;
        while self.peek() != '\0' {
            if triple {
                if self.at_triple_quote(quote) {
                    self.advance();
                    self.advance();
                    self.advance();
                    closed = true;
                    break;
                }
            } else if self.peek() == quote {
                self.advance();
                closed = true;
                break;
            }
            let ch = self.advance();
            if ch == '\\' && !raw {
                self.lex_escape(&mut text, errors);
                continue;
            }
            if ch == '{' {
                if self.peek() == '{' {
                    self.advance();
                    text.push('{');
                    continue;
                }
                if !text.is_empty() {
                    parts.push(FStrPart::Text(std::mem::take(&mut text)));
                }
                // Raw replacement field: balance braces, skipping over
                // string literals inside the expression.
                let mut field = String::new();
                let mut depth: i64 = 1;
                let mut inner_quote: Option<char> = None;
                let mut inner_esc = false;
                while self.peek() != '\0' {
                    let fc = self.advance();
                    if let Some(q) = inner_quote {
                        field.push(fc);
                        if inner_esc {
                            inner_esc = false;
                        } else if fc == '\\' {
                            inner_esc = true;
                        } else if fc == q {
                            inner_quote = None;
                        }
                        continue;
                    }
                    match fc {
                        '\'' | '"' => {
                            inner_quote = Some(fc);
                            field.push(fc);
                        }
                        '{' => {
                            depth += 1;
                            field.push(fc);
                        }
                        '}' => {
                            depth -= 1;
                            if depth == 0 {
                                break;
                            }
                            field.push(fc);
                        }
                        _ => field.push(fc),
                    }
                }
                if depth != 0 {
                    errors.push(Diagnostic::at(
                        "unterminated replacement field in f-string",
                        line,
                        col,
                    ));
                    break;
                }
                parts.push(FStrPart::Field(field));
                continue;
            }
            if ch == '}' {
                if self.peek() == '}' {
                    self.advance();
                    text.push('}');
                    continue;
                }
                errors.push(Diagnostic::at(
                    "single '}' encountered in f-string literal",
                    self.line,
                    self.col.saturating_sub(1),
                ));
                continue;
            }
            text.push(ch);
        }
        if !text.is_empty() || parts.is_empty() {
            parts.push(FStrPart::Text(text));
        }
        if !closed {
            errors.push(self.unterminated_diag(
                "unterminated f-string literal",
                quote,
                triple,
                line,
                col,
                start_pos,
            ));
        }
        parts
    }

    pub fn tokenize(mut self) -> Result<Vec<Token>, Vec<Diagnostic>> {
        let mut out = Vec::new();
        let mut errors = Vec::new();
        while self.peek() != '\0' {
            let c = self.peek();
            if c.is_whitespace() {
                self.advance();
                continue;
            }
            if c == '#' {
                while self.peek() != '\n' && self.peek() != '\0' {
                    self.advance();
                }
                continue;
            }
            let line = self.line;
            let col = self.col;
            if c.is_ascii_alphabetic() || c == '_' {
                let start = self.pos;
                while self.peek().is_ascii_alphanumeric() || self.peek() == '_' {
                    self.advance();
                }
                let word: String = self.chars[start..self.pos].iter().collect();
                // Python string prefixes: f"..." / r"..." / rf"..." (and
                // triple-quoted forms). A bare `f`/`r` identifier followed
                // by a quote is a string prefix, never juxtaposition.
                let lower = word.to_ascii_lowercase();
                if matches!(lower.as_str(), "f" | "fr" | "rf")
                    && (self.peek() == '"' || self.peek() == '\'')
                {
                    let parts = self.scan_fstring(lower.contains('r'), &mut errors, line, col);
                    out.push(self.token(K::FStr(parts), line, col));
                    continue;
                }
                if lower == "r" && (self.peek() == '"' || self.peek() == '\'') {
                    let value = self.scan_raw_string(&mut errors, line, col);
                    out.push(self.token(K::Str(value), line, col));
                    continue;
                }
                let kind = match word.as_str() {
                    "fn" => K::Fn,
                    "lambda" => K::Lambda,
                    "class" => K::Class,
                    "let" => K::Let,
                    "var" => K::Var,
                    "if" => K::If,
                    "else" => K::Else,
                    "while" => K::While,
                    "for" => K::For,
                    "in" => K::In,
                    "return" => K::Return,
                    "break" => K::Break,
                    "continue" => K::Continue,
                    "try" => K::Try,
                    "except" => K::Except,
                    "finally" => K::Finally,
                    "raise" => K::Raise,
                    "true" | "True" => K::True,
                    "false" | "False" => K::False,
                    "None" | "none" => K::None,
                    "and" => K::And,
                    "or" => K::Or,
                    "not" => K::Not,
                    "import" => K::Import,
                    "from" => K::From,
                    "as" => K::As,
                    "with" => K::With,
                    "extern" => K::Extern,
                    "async" => K::Async,
                    "await" => K::Await,
                    "static" => K::Static,
                    _ => K::Ident(word),
                };
                out.push(self.token(kind, line, col));
                continue;
            }
            if c.is_ascii_digit() || (c == '.' && self.peek2().is_ascii_digit()) {
                let start = self.pos;
                while self.peek().is_ascii_digit() {
                    self.advance();
                }
                let mut is_float = false;
                if self.peek() == '.' && self.peek2().is_ascii_digit() {
                    is_float = true;
                    self.advance();
                    while self.peek().is_ascii_digit() {
                        self.advance();
                    }
                }
                // Optional exponent part, e.g. 1.0e308, 1.5E3, 2.5e-2, 1e5, .5e2
                // Always consume 'e'/'E' + optional sign + digits when present so
                // invalid forms like `1e`, `1e+`, `1.5e-` become a single invalid
                // float literal error instead of an int followed by identifier `e`.
                if self.peek() == 'e' || self.peek() == 'E' {
                    is_float = true;
                    self.advance(); // consume 'e' / 'E'
                    if self.peek() == '+' || self.peek() == '-' {
                        self.advance(); // consume exponent sign
                    }
                    while self.peek().is_ascii_digit() {
                        self.advance(); // consume exponent digits (may be none)
                    }
                }
                // Trailing letters/underscores immediately after a numeric
                // literal (e.g. `123abc`, `1e5x`, `1_000`) are invalid — consume
                // the whole word so the error points at one literal.
                let mut has_trailing_junk = false;
                while self.peek().is_ascii_alphanumeric() || self.peek() == '_' {
                    has_trailing_junk = true;
                    self.advance();
                }
                let s: String = self.chars[start..self.pos].iter().collect();

                if has_trailing_junk {
                    errors.push(Diagnostic::at(
                        format!("invalid numeric literal '{}'", s),
                        line,
                        col,
                    ));
                } else if is_float {
                    match s.parse::<f64>() {
                        Ok(value) if value.is_finite() => {
                            out.push(self.token(K::Float(value), line, col))
                        }
                        _ => errors.push(Diagnostic::at(
                            format!("invalid or out-of-range floating-point literal '{}'", s),
                            line,
                            col,
                        )),
                    }
                } else {
                    match s.parse::<i64>() {
                        Ok(value) => out.push(self.token(K::Int(value), line, col)),
                        Err(_) => errors.push(Diagnostic::at(
                            format!("integer literal '{}' is out of range for i64", s),
                            line,
                            col,
                        )),
                    }
                }
                continue;
            }
            if c == '"' || c == '\'' {
                let start_pos = self.pos;
                let quote = self.advance();
                let mut value = String::new();
                let mut closed = false;
                while self.peek() != '\0' {
                    let ch = self.advance();
                    if ch == quote {
                        closed = true;
                        break;
                    }
                    if ch == '\\' {
                        let esc = self.advance();
                        match esc {
                            'n' => value.push('\n'),
                            'r' => value.push('\r'),
                            't' => value.push('\t'),
                            '0' => value.push('\0'),
                            'a' => value.push('\x07'),
                            'b' => value.push('\x08'),
                            'f' => value.push('\x0c'),
                            'v' => value.push('\x0b'),
                            '\\' => value.push('\\'),
                            '"' => value.push('"'),
                            '\'' => value.push('\''),
                            'x' | 'u' => {
                                let digits = if esc == 'x' { 2 } else { 4 };
                                let mut hex = String::new();
                                for _ in 0..digits {
                                    let d = self.peek();
                                    if d.is_ascii_hexdigit() {
                                        hex.push(self.advance());
                                    } else {
                                        break;
                                    }
                                }
                                match u32::from_str_radix(&hex, 16).ok().and_then(char::from_u32) {
                                    Some(ch) if hex.len() == digits => value.push(ch),
                                    _ => errors.push(Diagnostic::at(
                                        format!("invalid escape sequence \\{}{}", esc, hex),
                                        self.line,
                                        self.col.saturating_sub(1),
                                    )),
                                }
                            }
                            other => errors.push(Diagnostic::at(
                                format!("invalid escape sequence \\{}", other),
                                self.line,
                                self.col.saturating_sub(1),
                            )),
                        }
                    } else {
                        value.push(ch);
                    }
                }
                if !closed {
                    errors.push(self.unterminated_diag(
                        "unterminated string literal",
                        quote,
                        false,
                        line,
                        col,
                        start_pos,
                    ));
                } else {
                    out.push(self.token(K::Str(value), line, col));
                }
                continue;
            }

            let (kind, width) = match (c, self.peek2()) {
                ('.', '.') if self.chars.get(self.pos + 2) == Some(&'=') => (K::DotDotEq, 3),
                ('.', '.') => (K::DotDot, 2),
                ('-', '>') => (K::Arrow, 2),
                ('=', '=') => (K::EqEq, 2),
                ('=', '>') => (K::FatArrow, 2),
                ('!', '=') => (K::NotEq, 2),
                ('<', '=') => (K::Lte, 2),
                ('>', '=') => (K::Gte, 2),
                ('+', '=') => (K::PlusEq, 2),
                ('-', '=') => (K::MinusEq, 2),
                ('*', '=') => (K::StarEq, 2),
                ('/', '=') => (K::SlashEq, 2),
                ('%', '=') => (K::PercentEq, 2),
                ('*', '*') if self.chars.get(self.pos + 2) == Some(&'=') => (K::StarStarEq, 3),
                ('*', '*') => (K::Power, 2),
                ('/', '/') => (K::FloorSlash, 2),
                ('<', '<') => (K::Shl, 2),
                ('>', '>') => (K::Shr, 2),
                ('&', '&') => (K::AmpAmp, 2),
                ('|', '|') => (K::PipePipe, 2),
                (':', '=') => (K::ColonEq, 2),
                ('(', _) => (K::LParen, 1),
                (')', _) => (K::RParen, 1),
                ('{', _) => (K::LBrace, 1),
                ('}', _) => (K::RBrace, 1),
                ('[', _) => (K::LBracket, 1),
                (']', _) => (K::RBracket, 1),
                (',', _) => (K::Comma, 1),
                ('.', _) => (K::Dot, 1),
                (':', _) => (K::Colon, 1),
                (';', _) => (K::Semicolon, 1),
                ('@', _) => (K::At, 1),
                ('?', _) => (K::Question, 1),
                ('+', _) => (K::Plus, 1),
                ('-', _) => (K::Minus, 1),
                ('*', _) => (K::Star, 1),
                ('/', _) => (K::Slash, 1),
                ('%', _) => (K::Percent, 1),
                ('=', _) => (K::Eq, 1),
                ('<', _) => (K::Lt, 1),
                ('>', _) => (K::Gt, 1),
                ('&', _) => (K::Amp, 1),
                ('|', _) => (K::Pipe, 1),
                ('^', _) => (K::Caret, 1),
                ('~', _) => (K::Tilde, 1),
                ('!', _) => (K::Bang, 1),
                _ => {
                    errors.push(Diagnostic::at(
                        format!("unexpected character '{}'", c),
                        line,
                        col,
                    ));
                    self.advance();
                    continue;
                }
            };
            for _ in 0..width {
                self.advance();
            }
            out.push(self.token(kind, line, col));
        }
        out.push(self.token(K::Eof, self.line, self.col));
        if errors.is_empty() {
            Ok(out)
        } else {
            Err(errors)
        }
    }
}
