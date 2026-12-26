fn linear(channel: u8) -> f64 {
    let value = f64::from(channel) / 255.0;
    if value <= 0.04045 {
        value / 12.92
    } else {
        ((value + 0.055) / 1.055).powf(2.4)
    }
}

pub(super) fn luminance([r, g, b]: [u8; 3]) -> f64 {
    0.2126 * linear(r) + 0.7152 * linear(g) + 0.0722 * linear(b)
}

/// Pi reports appearance, not terminal background RGB. Use the same near-black
/// and near-white references as chip ink and mix only as far as needed.
pub(crate) fn text_color(rgb: [u8; 3], light: bool) -> [u8; 3] {
    let background = linear(if light { 245 } else { 27 }) + 0.05;
    let target = if light { 0 } else { 255 };
    for step in 0..=16 {
        let candidate = rgb.map(|c| ((u16::from(c) * (16 - step) + target * step) / 16) as u8);
        let color = luminance(candidate) + 0.05;
        if color.max(background) >= 4.5 * color.min(background) {
            return candidate;
        }
    }
    [target as u8; 3]
}

/// Dark ink on light backgrounds and light ink on dark ones (WCAG relative luminance).
pub fn ink_for(rgb: [u8; 3]) -> [u8; 3] {
    let luminance = luminance(rgb);
    let dark_contrast = (luminance + 0.05) / (linear(27) + 0.05);
    let light_contrast = (linear(245) + 0.05) / (luminance + 0.05);
    if dark_contrast.max(light_contrast) >= 4.5 {
        if dark_contrast >= light_contrast {
            [27, 27, 27]
        } else {
            [245, 245, 245]
        }
    } else if (luminance + 0.05) / 0.05 >= 1.05 / (luminance + 0.05) {
        [0, 0, 0]
    } else {
        [255, 255, 255]
    }
}
