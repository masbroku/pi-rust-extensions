pub const BAR_CELLS: usize = 10;

/// The part that fills each bar cell, or `None` for an empty cell. The used half-cell steps are
/// shared by the parts in proportion to their tokens, and a cell has the part of its left half.
pub fn bar_cell_parts(percent: f64, parts: &[u64]) -> Vec<Option<usize>> {
    let steps = BAR_CELLS * 2;
    let used = ((percent.clamp(0.0, 100.0) / 100.0) * steps as f64).round() as usize;
    let total = parts.iter().sum::<u64>().max(1) as u128;
    let mut sum = 0u128;
    let ends: Vec<usize> = parts
        .iter()
        .map(|tokens| {
            sum += u128::from(*tokens);
            ((sum * used as u128 + total / 2) / total) as usize
        })
        .collect();
    let last = parts.len().saturating_sub(1);
    (0..BAR_CELLS)
        .map(|cell| {
            let step = cell * 2;
            (step < used).then(|| ends.iter().position(|&end| end > step).unwrap_or(last))
        })
        .collect()
}

pub(crate) const STYLES: &[&str] = &["line", "braille", "blocks", "dots", "ascii"];

pub(crate) fn context_bar(snapshot: &crate::model::StatusSnapshot, style: &str) -> Option<String> {
    snapshot.context_window?;
    let Some(percent) = snapshot.context_percent() else {
        return Some("context ?".into());
    };
    let percent = percent.clamp(0.0, 100.0);
    Some(format!("{} {percent:.0}%", meter(percent, style)))
}

pub(crate) fn meter(percent: f64, style: &str) -> String {
    let (filled, partial, empty) = match style {
        "line" => ("━", "╾", "─"),
        "blocks" => ("█", "▌", "░"),
        // Full-cell circles touch in common terminal fonts.
        "dots" => ("•", "◦", "·"),
        "ascii" => ("#", "+", "-"),
        _ => ("⣿", "⡇", "\u{2800}"),
    };
    let halves = ((percent / 100.0) * (BAR_CELLS * 2) as f64).round() as usize;
    let (full, half) = (halves / 2, halves % 2);
    format!(
        "{}{}{}",
        filled.repeat(full),
        partial.repeat(half),
        empty.repeat(BAR_CELLS - full - half)
    )
}
