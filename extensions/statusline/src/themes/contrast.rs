use crate::colors::{self, ColorMode};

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
pub(crate) fn text_color(rgb: [u8; 3], light: bool, mode: ColorMode) -> [u8; 3] {
    let background = linear(if light { 245 } else { 27 }) + 0.05;
    // Mix toward a light tint of the hue instead of clipping saturated channels.
    let [r, g, b] = rgb;
    let peak = u16::from(r.max(g).max(b));
    let target = if light {
        [0; 3]
    } else if peak == 0 {
        [255; 3]
    } else {
        rgb.map(|c| 128 + u16::from(c) * 127 / peak)
    };
    for step in 0..=16 {
        let candidate = std::array::from_fn(|i| {
            ((u16::from(rgb[i]) * (16 - step) + target[i] * step) / 16) as u8
        });
        let color = luminance(mode.displayed(candidate)) + 0.05;
        if color.max(background) >= 4.5 * color.min(background) {
            return candidate;
        }
    }
    if light { [0; 3] } else { [255; 3] }
}

/// Dark ink on light backgrounds and light ink on dark ones (WCAG relative luminance).
pub fn ink_for(rgb: [u8; 3]) -> [u8; 3] {
    ink_in(rgb, colors::mode())
}

pub(super) fn ink_in(rgb: [u8; 3], mode: ColorMode) -> [u8; 3] {
    let fill = luminance(mode.displayed(rgb));
    let dark_contrast = (fill + 0.05) / (luminance(mode.displayed([27; 3])) + 0.05);
    let light_contrast = (luminance(mode.displayed([245; 3])) + 0.05) / (fill + 0.05);
    if dark_contrast.max(light_contrast) >= 4.5 {
        if dark_contrast >= light_contrast {
            [27, 27, 27]
        } else {
            [245, 245, 245]
        }
    } else if (fill + 0.05) / 0.05 >= 1.05 / (fill + 0.05) {
        [0, 0, 0]
    } else {
        [255, 255, 255]
    }
}
