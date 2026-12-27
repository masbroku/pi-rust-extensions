use crate::template::{self, Token, Values, get};
use pi_ext_sdk::style::{strip, truncate, truncate_with, visible_width as width};

pub type Zones = [String; 3];

pub fn join<'a>(items: impl IntoIterator<Item = &'a str>, sep: &str) -> String {
    items
        .into_iter()
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(sep)
}

fn align([left, middle, right]: &Zones, w: usize) -> Option<String> {
    let [l, m, r] = [left, middle, right].map(|s| width(s));
    let space = w.checked_sub(l + m + r)?;
    if m == 0 {
        if space == 0 && l > 0 && r > 0 {
            return None;
        }
        return Some(format!("{left}{}{right}", " ".repeat(space)));
    }
    let a = space / 2;
    if (l > 0 && a == 0) || (r > 0 && space == a) {
        return None;
    }
    Some(format!(
        "{left}{}{middle}{}{right}",
        " ".repeat(a),
        " ".repeat(space - a)
    ))
}

pub fn wide(zones: &Zones, w: usize, responsive: bool, fill: bool) -> Option<Vec<String>> {
    if let Some(line) = align(zones, w) {
        return Some(vec![line]);
    }
    let [left, middle, right] = zones;
    if !responsive {
        let line = align(&[left.clone(), String::new(), right.clone()], w)
            .unwrap_or_else(|| truncate_with(left, w, ""));
        return Some(vec![line]);
    }
    for [a, b] in [
        [left.clone(), join([middle.as_str(), right], " ")],
        [join([left.as_str(), middle], " "), right.clone()],
    ] {
        if width(&a) <= w && width(&b) <= w {
            let b = if fill && !right.is_empty() {
                format!("{}{b}", " ".repeat(w - width(&b)))
            } else {
                b
            };
            return Some([a, b].into_iter().filter(|s| !s.is_empty()).collect());
        }
    }
    None
}

pub fn hidden(mut zones: Zones, w: usize) -> Vec<String> {
    let mut active: Vec<_> = (0..3)
        .filter(|&i| width(&zones[i]) > 0)
        .take(w.div_ceil(2))
        .collect();
    if active.is_empty() {
        return vec![];
    }
    for (i, zone) in zones.iter_mut().enumerate() {
        if !active.contains(&i) {
            zone.clear();
        }
    }
    let mut remaining = w - (active.len() - 1);
    active.sort_by_key(|&i| width(&zones[i]));
    for (n, &i) in active.iter().enumerate() {
        let budget = width(&zones[i]).min(remaining / (active.len() - n));
        zones[i] = truncate_with(&zones[i], budget, "...");
        remaining -= budget;
    }
    let [l, m, r] = zones.each_ref().map(|s| width(s));
    let mut row = zones[0].clone();
    if m > 0 {
        let column = ((w - m) / 2)
            .min((w - m - r).saturating_sub(usize::from(r != 0)))
            .max(l + usize::from(l != 0));
        row.push_str(&" ".repeat(column - l));
        row.push_str(&zones[1]);
    }
    if r > 0 {
        row.push_str(&" ".repeat((w - r).saturating_sub(width(&row))));
        row.push_str(&zones[2]);
    }
    vec![row]
}

struct Chunk {
    text: String,
    separator: bool,
}

fn chunks(tokens: &[Token], values: &Values, budget: usize, statuses: &[String]) -> Vec<Chunk> {
    let mut chunks = Vec::new();
    let mut separator = false;
    let mut start = 0;
    for i in 0..=tokens.len() {
        if i < tokens.len() && !matches!(tokens[i], Token::Var("wrap" | "wrap_sep")) {
            continue;
        }
        let piece = &tokens[start..i];
        if matches!(piece, [Token::Var("extensions")]) {
            for s in statuses {
                chunks.push(Chunk {
                    text: s.clone(),
                    separator,
                });
                separator = false;
            }
        } else {
            let mut text = template::clean(&template::render(piece, values));
            if template::has_project(piece) {
                text = truncate(&text, budget);
            }
            if !text.is_empty() {
                chunks.push(Chunk { text, separator });
            }
        }
        separator = matches!(tokens.get(i), Some(Token::Var("wrap_sep")));
        start = i + 1;
    }
    chunks
}

fn omit(line: &mut String, w: usize) {
    *line = truncate_with(line, w.saturating_sub(1), "");
    line.push('…');
}

fn pack(
    chunks: &[Chunk],
    w: usize,
    limit: usize,
    sep: &str,
    mut right: Vec<String>,
) -> Vec<String> {
    let mut left = Vec::new();
    let mut next = 0;
    let mut last = None;
    while left.len() < limit && (next < chunks.len() || left.len() < right.len()) {
        let r = right.get(left.len()).map_or("", String::as_str);
        let budget = w.saturating_sub(width(r) + usize::from(!r.is_empty()));
        let mut line = String::new();
        while budget > 0 && next < chunks.len() {
            let chunk = &chunks[next];
            let glue = if line.is_empty() {
                ""
            } else if chunk.separator {
                sep
            } else {
                " "
            };
            let size = width(&chunk.text);
            if !line.is_empty() && width(&line) + width(glue) + size > budget {
                break;
            }
            line.push_str(glue);
            line.push_str(&truncate(&chunk.text, budget));
            last = Some((
                left.len(),
                budget,
                size > budget || (!right.is_empty() && strip(&line).ends_with('…')),
            ));
            next += 1;
        }
        left.push(line);
    }
    if next < chunks.len() {
        match last {
            Some((i, budget, false)) => omit(&mut left[i], budget),
            None => {
                if let Some(r) = right.last_mut() {
                    omit(r, w)
                }
            }
            _ => {}
        }
    }
    for (line, r) in left.iter_mut().zip(right) {
        line.push_str(&" ".repeat(w.saturating_sub(width(line) + width(&r))));
        line.push_str(&r);
    }
    left
}

pub fn compact(
    format: &str,
    values: &Values,
    w: usize,
    limit: usize,
    statuses: &[String],
) -> Vec<String> {
    let budget = 8.max(w.saturating_sub(1) / 2);
    let mut compact = values.clone();
    for (name, cost) in [
        ("cwd", 0),
        ("session_name", 3),
        (
            "git_branch",
            3 + width(get(values, "git_status"))
                + usize::from(!get(values, "git_status").is_empty()),
        ),
    ] {
        compact.insert(
            name.into(),
            truncate(get(values, name), budget.saturating_sub(cost).max(1)),
        );
    }
    let tokens = template::parse(format);
    let mut parts = tokens
        .splitn(2, |t| matches!(t, Token::Var("fill")))
        .map(|ts| chunks(ts, &compact, budget, statuses));
    let left = parts.next().unwrap_or_default();
    let sep = get(values, "sep");
    let right = pack(&parts.next().unwrap_or_default(), w, limit, sep, vec![]);
    let rows = pack(&left, w, limit, sep, right);
    if rows.is_empty() {
        vec![String::new()]
    } else {
        rows
    }
}
