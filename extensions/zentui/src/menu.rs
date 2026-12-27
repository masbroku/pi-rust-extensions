use crate::App;
use crate::menu_rows::{PAGES, Row, rows};
use crate::paint::plain;
use pi_ext_sdk::prelude::*;

fn render(
    rows: &[Row],
    page: usize,
    index: usize,
    width: usize,
    height: usize,
    notice: &str,
) -> Vec<String> {
    let count = height.saturating_sub(4).clamp(1, 14);
    let start = index.saturating_sub(count - 1);
    let mut lines = vec![style::bold(&format!("Zentui · {}", PAGES[page]))];
    for (i, row) in rows.iter().enumerate().skip(start).take(count) {
        let s = format!(
            "{} {}  {}",
            if index == i { "›" } else { " " },
            row.label,
            plain(&row.value)
        );
        lines.push(if index == i { style::inverse(&s) } else { s });
    }
    if !notice.is_empty() {
        lines.push(notice.to_owned());
    }
    lines.push(style::dim(&format!(
        "↵ Change · Tab Sections · Esc {}",
        if page > 7 { "Back" } else { "Close" }
    )));
    lines
        .into_iter()
        .map(|s| style::truncate(&s, width))
        .collect()
}

pub async fn show(app: &App, ctx: &CommandCtx, route: &str) -> Result<()> {
    let mut page = match route {
        "editor" => 1,
        "messages" | "user-messages" => 2,
        "thinking" | "thinking-steps" => 3,
        "working-line" => 4,
        "tool-display" => 5,
        "footer" | "status" | "statusline" | "status-line" => 6,
        "extensions" => 7,
        "segments" => 8,
        "git" => 9,
        _ => 0,
    };
    let mut notice = "";
    if page > 7 && app.config().await.footer_style() != "starship" {
        page = 6;
        notice = "Segments and Git require Starship.";
    }
    let mut index: usize = 0;
    let (w, h) = (
        ctx.snapshot().terminal_width.unwrap_or(80) as usize,
        ctx.snapshot().terminal_height.unwrap_or(24) as usize,
    );
    let keys = app.status_keys().await;
    let mut items = rows(page, &app.config().await, &keys);
    let mut panel = ctx
        .host()
        .panel(render(&items, page, index, w, h, notice))
        .open()
        .await?;
    loop {
        match panel.next_event().await {
            PanelEvent::Closed => return Ok(()),
            PanelEvent::Resize(_) => {}
            PanelEvent::Key(key) => {
                notice = "";
                match key {
                    Key::Escape if page > 7 => {
                        let child = page;
                        page = 6;
                        index = rows(6, &app.config().await, &keys)
                            .len()
                            .saturating_sub(10 - child);
                    }
                    Key::Escape | Key::Ctrl('c') | Key::Char('q') => {
                        panel.close(()).await?;
                        return Ok(());
                    }
                    Key::Tab | Key::BackTab => {
                        let section = if page > 7 { 6 } else { page };
                        page = (section + if key == Key::Tab { 1 } else { 7 }) % 8;
                        index = 0;
                    }
                    Key::Up | Key::Char('k') => index = (index + items.len() - 1) % items.len(),
                    Key::Down | Key::Char('j') => index = (index + 1) % items.len(),
                    Key::Enter | Key::Right | Key::Char(' ') => {
                        let item = items.swap_remove(index);
                        if item.value == "→" {
                            page = if item.label == "Git" { 9 } else { 8 };
                            index = 0;
                        } else {
                            app.change(ctx.host(), item.next).await?;
                        }
                    }
                    _ => continue,
                }
                if page == 5 {
                    notice = "Reload Pi after changing tool ownership.";
                }
                items = rows(page, &app.config().await, &keys);
                index = index.min(items.len() - 1);
            }
        }
        panel.set_lines(render(
            &items,
            page,
            index,
            panel.width().unwrap_or(w),
            panel.height().unwrap_or(h),
            notice,
        ))?;
    }
}
