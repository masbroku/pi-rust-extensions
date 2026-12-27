use std::fmt::Write;

use crate::config::{Compaction, Filter};

#[derive(Clone, Copy)]
pub enum Kind {
    Test,
    Build,
    Git,
    Lint,
    Search,
    Source(Filter),
}

pub fn bash(command: &str, cfg: &Compaction) -> Option<Kind> {
    // Don't classify the output of a chain or pipeline by its first command.
    if command.contains([';', '|', '&', '\n']) {
        return None;
    }
    let mut args = command
        .split_ascii_whitespace()
        .skip_while(|s| s.contains('='));
    let program = args.next()?;
    let mut sub = args.next().unwrap_or_default();
    if sub == "run" && matches!(program, "npm" | "pnpm" | "yarn" | "bun") {
        sub = args.next().unwrap_or_default();
    }
    match (program, sub) {
        ("rg" | "grep" | "ag", _) if cfg.group_search_output => Some(Kind::Search),
        ("git", "status") if cfg.compact_git_output => Some(Kind::Git),
        ("pytest" | "vitest" | "jest", _)
        | ("cargo" | "npm" | "pnpm" | "yarn" | "bun" | "go", "test")
            if cfg.aggregate_test_output =>
        {
            Some(Kind::Test)
        }
        ("cargo" | "npm" | "pnpm" | "yarn" | "bun" | "go", "build" | "check")
        | ("make" | "cmake" | "tsc", _)
            if cfg.filter_build_output =>
        {
            Some(Kind::Build)
        }
        ("eslint" | "ruff" | "clippy", _)
        | ("cargo" | "npm" | "pnpm" | "yarn" | "bun", "lint" | "clippy")
            if cfg.aggregate_linter_output =>
        {
            Some(Kind::Lint)
        }
        _ => None,
    }
}

impl Kind {
    pub fn name(self) -> &'static str {
        match self {
            Self::Test => "test",
            Self::Build => "build",
            Self::Lint => "linter",
            Self::Git => "git",
            Self::Search => "search",
            Self::Source(_) => "source",
        }
    }

    pub fn apply(self, text: &str) -> Option<String> {
        match self {
            Self::Search => group(text),
            Self::Source(level) => source(text, level),
            _ => self.summarize(text),
        }
    }

    fn summarize(self, text: &str) -> Option<String> {
        let mut omitted = 0;
        let mut out = String::new();
        let mut previous = "";
        let mut offset = 0;
        let mut keep_from = 0;
        for raw in text.split_inclusive('\n') {
            let line = raw.trim();
            let skip = match self {
                Self::Test => {
                    (line.starts_with("test ") && line.ends_with(" ... ok"))
                        || line.starts_with("PASS ")
                        || line.starts_with("✓ ")
                }
                Self::Build | Self::Lint => [
                    "Compiling ",
                    "Checking ",
                    "Fresh ",
                    "Downloading ",
                    "Downloaded ",
                ]
                .iter()
                .any(|prefix| line.starts_with(prefix)),
                Self::Git => line.starts_with("(use \"git ") && line.ends_with(')'),
                _ => false,
            };
            let duplicate = matches!(self, Self::Lint) && !line.is_empty() && raw == previous;
            if skip || duplicate {
                out.push_str(&text[keep_from..offset]);
                keep_from = offset + raw.len();
                omitted += 1;
            }
            previous = raw;
            offset += raw.len();
        }
        if omitted == 0 {
            return None;
        }
        out.push_str(&text[keep_from..]);
        let label = match self {
            Self::Test => "passed",
            Self::Git => "hints omitted",
            _ => "progress or duplicate lines omitted",
        };
        if !out.is_empty() && !out.ends_with('\n') {
            out.push('\n');
        }
        writeln!(out, "[RTK: {omitted} {label}]").unwrap();
        (out.len() < text.len()).then_some(out)
    }
}

/// Split path:line:match without treating the drive letter on Windows as a path.
fn location(line: &str) -> Option<(&str, &str)> {
    for (i, _) in line.match_indices(':').take(2) {
        let path = &line[..i];
        let rest = &line[i + 1..];
        let (number, _) = rest.split_once(':')?;
        if !path.is_empty() && !number.is_empty() && number.bytes().all(|b| b.is_ascii_digit()) {
            return Some((path, rest));
        }
    }
    None
}

// Group only adjacent hits. File context, separators, and diagnostics stay in order.
fn group(text: &str) -> Option<String> {
    let mut out = String::new();
    let mut start = 0;
    let mut offset = 0;
    let mut lines = text.split_inclusive('\n').peekable();
    let mut changed = false;
    while let Some(line) = lines.next() {
        let before = offset;
        offset += line.len();
        let Some((file, hit)) = location(line) else {
            continue;
        };
        if !lines
            .peek()
            .and_then(|s| location(s))
            .is_some_and(|(path, _)| path == file)
        {
            continue;
        }
        out.push_str(&text[start..before]);
        changed = true;
        writeln!(out, "{file}:").unwrap();
        out.push_str(hit);
        while let Some((path, hit)) = lines.peek().and_then(|s| location(s)) {
            if path != file {
                break;
            }
            out.push_str(hit);
            offset += lines.next()?.len();
        }
        start = offset;
    }
    if !changed {
        return None;
    }
    out.push_str(&text[start..]);
    (out.len() < text.len()).then_some(out)
}

fn source(text: &str, level: Filter) -> Option<String> {
    let mut out = String::from("[RTK compacted output: use offset and limit for exact lines]\n");
    let mut blank = false;
    let mut omitted = false;
    for raw in text.split_inclusive('\n') {
        let line = raw.trim_start();
        if line.starts_with("// ") && !line.starts_with("// ==") && !line.starts_with("// @") {
            continue;
        }
        if line.is_empty() && blank {
            continue;
        }
        blank = line.is_empty();
        // Only fold deep implementation lines. Numbered edit anchors are never stripped.
        if level == Filter::Aggressive
            && raw.starts_with("        ")
            && !line.starts_with(|c: char| c.is_ascii_digit())
        {
            if !omitted {
                out.push_str("        …\n");
            }
            omitted = true;
        } else {
            omitted = false;
            out.push_str(raw);
        }
    }
    (out.len() < text.len()).then_some(out)
}
