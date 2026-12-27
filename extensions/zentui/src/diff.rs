use crate::config::text;
use crate::paint::plain;
use pi_ext_sdk::ToolResultRender;
use pi_ext_sdk::prelude::*;

struct Line {
    sign: char,
    number: String,
    text: String,
}

impl Line {
    fn parse(s: &str) -> Self {
        let sign = s.chars().next().unwrap_or(' ');
        let tail = s.strip_prefix(sign).unwrap_or_default().trim_start();
        let end = tail.bytes().take_while(u8::is_ascii_digit).count();
        let number = tail[..end].to_owned();
        let body = if end > 0 {
            tail[end..].strip_prefix(' ').unwrap_or(&tail[end..])
        } else {
            s
        };
        Self {
            sign,
            number,
            text: plain(body),
        }
    }
    fn draw(&self, theme: &Theme, mode: &str, num: usize, width: usize) -> String {
        let color = match self.sign {
            '+' => "toolDiffAdded",
            '-' => "toolDiffRemoved",
            _ => "toolDiffContext",
        };
        let symbol = match mode {
            "none" => String::new(),
            "classic" => self.sign.to_string(),
            _ if matches!(self.sign, '+' | '-') => "▌".into(),
            _ => " ".into(),
        };
        let s = format!("{symbol} {:>num$} │ {}", self.number, self.text);
        theme.fg(color, &style::truncate(&s, width))
    }
}

pub fn render(req: &ToolResultRender, cfg: &Value, theme: &Theme) -> Vec<String> {
    let w = req.width.min(8192);
    let write = req.tool_name == "write";
    let diff = &req.result["details"]["diff"];
    let lines: Vec<_> = if write && !diff.is_string() {
        text(&req.context.args["content"])
            .lines()
            .take(20000)
            .enumerate()
            .map(|(i, s)| Line {
                sign: '+',
                number: (i + 1).to_string(),
                text: plain(s),
            })
            .collect()
    } else {
        text(diff).lines().take(20000).map(Line::parse).collect()
    };
    if lines.is_empty() {
        return vec![theme.fg("muted", if write { "↳ written" } else { "↳ edited" })];
    }
    let adds = lines.iter().filter(|l| l.sign == '+').count();
    let removes = lines.iter().filter(|l| l.sign == '-').count();
    let hunks = 1 + lines.iter().filter(|l| l.text.trim() == "...").count();
    let mode = text(&cfg["diffIndicatorMode"]);
    let split = !write
        && w >= 70
        && match text(&cfg["diffViewMode"]) {
            "split" => true,
            "unified" => false,
            _ => {
                w >= cfg["diffSplitMinWidth"]
                    .as_u64()
                    .unwrap_or(120)
                    .clamp(70, 240) as usize
            }
        };
    let layout = if split { "split" } else { "unified" };
    let header = if write {
        "↳ written".into()
    } else {
        let changes = adds + removes;
        let n = (8 * adds + changes / 2).checked_div(changes).unwrap_or(0);
        let graph = format!(
            "{}{}",
            theme.fg("toolDiffAdded", &"━".repeat(n)),
            theme.fg("toolDiffRemoved", &"━".repeat(8 - n))
        );
        format!(
            "↳ diff • +{adds} • -{removes} • {hunks} hunk{} • 1 file • {layout} [{graph}]",
            if hunks == 1 { "" } else { "s" }
        )
    };
    let border = theme.fg("borderMuted", &"─".repeat(w));
    let mut rows = vec![theme.fg("muted", &header)];
    if w < 12 {
        return rows;
    }
    rows.push(border.clone());
    let num = lines
        .iter()
        .map(|l| l.number.len())
        .max()
        .unwrap_or(2)
        .max(2);
    let limit = if req.options.expanded || req.context.expanded {
        20000
    } else {
        cfg["diffCollapsedLines"]
            .as_u64()
            .unwrap_or(24)
            .clamp(4, 240) as usize
    };
    if split {
        let pane = (w - 3) / 2;
        let mut pos = 0;
        while pos < lines.len() && rows.len() < limit + 2 {
            let mut old = Vec::new();
            let mut new = Vec::new();
            if matches!(lines[pos].sign, '+' | '-') {
                while let Some(l) = lines.get(pos).filter(|l| matches!(l.sign, '+' | '-')) {
                    if l.sign == '+' {
                        new.push(l);
                    } else {
                        old.push(l);
                    }
                    pos += 1;
                }
            } else {
                old.push(&lines[pos]);
                new.push(&lines[pos]);
                pos += 1;
            }
            for i in 0..old.len().max(new.len()).min(limit + 2 - rows.len()) {
                let side = |line: Option<&&Line>| {
                    line.map_or(String::new(), |l| l.draw(theme, mode, num, pane))
                };
                rows.push(format!(
                    "{} │ {}",
                    style::fit(&side(old.get(i)), pane),
                    side(new.get(i))
                ));
            }
        }
    } else {
        for line in lines.iter().take(limit) {
            rows.push(line.draw(theme, mode, num, w));
        }
    }
    if lines.len() > limit && rows.len() >= limit + 2 {
        rows.push(theme.fg("muted", "… • Ctrl+O to expand"));
    }
    rows.push(border);
    rows
}
