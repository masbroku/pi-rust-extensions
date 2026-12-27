//! xterm's fixed 216-color cube and 24-step grayscale ramp. The first 16 colors
//! depend on the terminal profile and cannot be used for contrast checks.
use super::ColorMode;

const LEVELS: [u8; 6] = [0, 95, 135, 175, 215, 255];

pub(super) fn ansi256(rgb: [u8; 3]) -> u8 {
    let cube = rgb.map(|c| match c {
        0..=47 => 0,
        48..=114 => 1,
        _ => (c - 35) / 40,
    });
    let mean = rgb.map(u16::from).into_iter().sum::<u16>() / 3;
    let step = (mean.saturating_sub(3) / 10).min(23) as u8;
    let distance = |other: [u8; 3]| {
        rgb.into_iter()
            .zip(other)
            .map(|(a, b)| u32::from(a.abs_diff(b)).pow(2))
            .sum::<u32>()
    };
    if distance([8 + step * 10; 3]) < distance(cube.map(|i| LEVELS[usize::from(i)])) {
        return 232 + step;
    }
    16 + 36 * cube[0] + 6 * cube[1] + cube[2]
}

impl ColorMode {
    pub(crate) fn displayed(self, rgb: [u8; 3]) -> [u8; 3] {
        if self == Self::Truecolor {
            return rgb;
        }
        let index = ansi256(rgb);
        if index >= 232 {
            return [8 + (index - 232) * 10; 3];
        }
        let n = usize::from(index - 16);
        [LEVELS[n / 36], LEVELS[n / 6 % 6], LEVELS[n % 6]]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn contrast_uses_the_same_cube_or_gray_as_the_emitted_escape() {
        for (color, index, displayed) in [
            ([0, 0, 0], 16, [0; 3]),
            ([255, 255, 255], 231, [255; 3]),
            ([42, 95, 213], 26, [0, 95, 215]),
            ([42, 44, 46], 236, [48; 3]),
            ([245; 3], 255, [238; 3]),
        ] {
            assert_eq!(ansi256(color), index);
            assert_eq!(ColorMode::Ansi256.displayed(color), displayed);
            assert_eq!(ColorMode::Truecolor.displayed(color), color);
        }
    }
}
