//! Small progress reporting for long operations (package installs).
//!
//! On a terminal this draws a single overwritten line for `stderr`:
//!
//! ```text
//! Installing mypackage [##########--------------] 42% (21/50)
//! ```
//!
//! When stderr is not a terminal (scripts, CI, tests) it degrades to one
//! start line and no per-file chatter, so piped output stays clean and
//! parseable. A zero total means "indeterminate" (e.g. `git clone`): only
//! the label is shown.

use std::io::{IsTerminal, Write};

pub struct Progress {
    label: String,
    total: u64,
    done: u64,
    tty: bool,
    finished: bool,
    last_pct: u64,
    drawn: bool,
}

impl Progress {
    pub fn new(label: impl Into<String>, total: u64) -> Self {
        let tty = std::io::stderr().is_terminal();
        let mut progress = Self {
            label: label.into(),
            total,
            done: 0,
            tty,
            finished: false,
            last_pct: u64::MAX,
            drawn: false,
        };
        if progress.tty {
            progress.draw();
        } else {
            eprintln!("{}...", progress.label);
        }
        progress
    }

    pub fn inc(&mut self, n: u64) {
        if self.finished {
            return;
        }
        self.done = (self.done + n).min(self.total.max(1));
        self.draw();
    }

    pub fn finish(&mut self) {
        if self.finished {
            return;
        }
        if self.tty {
            self.done = self.total;
            self.last_pct = u64::MAX;
            self.draw();
            eprintln!();
        }
        self.finished = true;
    }

    /// Terminate the progress line without completing it (error path).
    pub fn abandon(&mut self) {
        if self.tty && self.drawn && !self.finished {
            eprintln!();
        }
        self.finished = true;
    }

    fn draw(&mut self) {
        if !self.tty || self.finished {
            return;
        }
        if self.total == 0 {
            eprint!("\r{}...", self.label);
            let _ = std::io::stderr().flush();
            self.drawn = true;
            return;
        }
        let pct = self.done.saturating_mul(100) / self.total;
        if pct == self.last_pct && self.done != self.total {
            return;
        }
        self.last_pct = pct;
        const WIDTH: usize = 24;
        let filled = (pct as usize * WIDTH) / 100;
        let filled_text = "#".repeat(filled);
        let rest_text = "-".repeat(WIDTH - filled);
        let bar = if crate::diagnostic::color_enabled() {
            format!("\x1b[32m{}\x1b[0m{}", filled_text, rest_text)
        } else {
            format!("{}{}", filled_text, rest_text)
        };
        eprint!(
            "\r{} [{}] {}% ({}/{})",
            self.label, bar, pct, self.done, self.total
        );
        let _ = std::io::stderr().flush();
        self.drawn = true;
    }
}

impl Drop for Progress {
    fn drop(&mut self) {
        if self.tty && self.drawn && !self.finished {
            eprintln!();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Progress;

    #[test]
    fn non_terminal_progress_smoke() {
        // Under `cargo test` stderr is not a terminal: this must stay a
        // harmless no-op apart from a start line on stderr.
        let mut p = Progress::new("Installing demo", 3);
        p.inc(1);
        p.inc(1);
        p.finish();
        p.inc(1); // after finish: no-op
        let mut q = Progress::new("Cloning repo", 0);
        q.abandon();
    }
}
