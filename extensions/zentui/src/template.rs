//! Footer, metadata and summary templates. A publisher's value is never parsed as syntax.
use pi_ext_sdk::style;
use regex::Regex;
use std::collections::BTreeMap;
use std::sync::LazyLock;

pub type Values = BTreeMap<String, String>;

#[derive(Debug)]
pub enum Token<'a> {
    Text(&'a str),
    Var(&'a str),
    Group(Vec<Token<'a>>),
}

pub fn parse(format: &str) -> Vec<Token<'_>> {
    static TOKEN: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"\$\{[A-Za-z_][A-Za-z_0-9]*\}|\$[A-Za-z_][A-Za-z_0-9]*|[()]").unwrap()
    });
    let mut stack: Vec<Vec<Token>> = Vec::new();
    let mut tokens = Vec::new();
    let mut pos = 0;
    for part in TOKEN.find_iter(format) {
        if pos < part.start() {
            tokens.push(Token::Text(&format[pos..part.start()]));
        }
        pos = part.end();
        match part.as_str() {
            "(" if stack.len() < 32 => stack.push(std::mem::take(&mut tokens)),
            ")" if !stack.is_empty() => {
                let group = std::mem::replace(&mut tokens, stack.pop().unwrap());
                tokens.push(Token::Group(group));
            }
            "(" | ")" => tokens.push(Token::Text(part.as_str())),
            s => tokens.push(Token::Var(s[1..].trim_matches(['{', '}']))),
        }
    }
    if pos < format.len() {
        tokens.push(Token::Text(&format[pos..]));
    }
    while let Some(mut parent) = stack.pop() {
        parent.push(Token::Group(tokens));
        tokens = parent;
    }
    tokens
}

pub fn canonical(name: &str) -> &str {
    match name {
        "directory" => "cwd",
        "branch" => "git_branch",
        "status" => "git_status",
        "state" => "git_state",
        "commit" => "git_commit",
        "tag" => "git_tag",
        "duration" => "session_duration",
        "separator" => "sep",
        _ => name,
    }
}

pub fn get<'a>(values: &'a Values, key: &str) -> &'a str {
    values
        .get(key)
        .or_else(|| values.get(canonical(key)))
        .map_or("", String::as_str)
}

fn scope(tokens: &[Token], values: &Values) -> (String, bool) {
    let mut has_var = false;
    let mut live = false;
    let mut has_literal = false;
    let mut has_sep = false;
    let mut fields = Vec::new();
    let mut part = String::new();
    for token in tokens {
        match token {
            Token::Text(s) => {
                part.push_str(s);
                has_literal |= !s.trim().is_empty();
            }
            Token::Group(nested) => {
                has_var = true;
                let (text, show) = scope(nested, values);
                if show {
                    part.push_str(&text);
                    live = true;
                }
            }
            Token::Var("fill") => {}
            Token::Var("join_sep") => {
                has_sep = true;
                fields.push(std::mem::take(&mut part));
            }
            Token::Var("sep" | "separator") => {
                has_sep = true;
                part.push_str(get(values, "sep"));
            }
            Token::Var(name) => {
                has_var = true;
                let value = get(values, name);
                live |= !value.is_empty();
                part.push_str(value);
            }
        }
    }
    let mut show = live || (!has_var && (!has_sep || has_literal));
    if !fields.is_empty() {
        fields.push(part);
        fields.retain(|s| !style::strip(s).trim().is_empty());
        show &= !fields.is_empty();
        part = fields.join(get(values, "sep"));
    }
    (part, show)
}

pub fn render(tokens: &[Token], values: &Values) -> String {
    scope(tokens, values).0
}

pub fn clean(s: &str) -> String {
    static PIPES: LazyLock<[Regex; 3]> = LazyLock::new(|| {
        let sep = r"(?:\x1b\[[0-9;]*m)?\s+\|\s+(?:\x1b\[[0-9;]*m)?";
        [
            format!("({sep})(?:{sep})+"),
            format!("^(?:{sep})+"),
            format!("(?:{sep})+$"),
        ]
        .map(|s| Regex::new(&s).unwrap())
    });
    let s = PIPES[0].replace_all(s, "$1");
    let s = PIPES[1].replace(&s, "");
    let s = PIPES[2].replace(&s, "");
    if style::strip(&s).trim().is_empty() {
        String::new()
    } else {
        s.trim().to_owned()
    }
}

pub fn zones(tokens: &[Token], values: &Values) -> [String; 3] {
    let mut parts = tokens
        .splitn(3, |t| matches!(t, Token::Var("fill")))
        .map(|ts| clean(&render(ts, values)));
    let left = parts.next().unwrap_or_default();
    let second = parts.next().unwrap_or_default();
    if let Some(right) = parts.next() {
        [left, second, right]
    } else {
        [left, String::new(), second]
    }
}

pub fn has_project(tokens: &[Token]) -> bool {
    tokens.iter().any(|t| match t {
        Token::Group(nested) => has_project(nested),
        Token::Var(name) => matches!(canonical(name), "cwd" | "session_name" | "git_branch"),
        _ => false,
    })
}
