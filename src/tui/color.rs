//! Small colour helpers: RGB values, mixing and HSL adjustments.

use ratatui::style::Color;

/// An sRGB colour.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rgb(pub u8, pub u8, pub u8);

impl Rgb {
    /// Parse `#RRGGBB`.
    pub const fn hex(value: u32) -> Self {
        Self((value >> 16) as u8, (value >> 8) as u8, value as u8)
    }

    /// Blend towards `other`; `t = 0` is `self`, `t = 1` is `other`.
    pub fn mix(self, other: Rgb, t: f32) -> Rgb {
        let t = t.clamp(0.0, 1.0);
        let lerp = |a: u8, b: u8| (f32::from(a) + (f32::from(b) - f32::from(a)) * t).round() as u8;
        Rgb(
            lerp(self.0, other.0),
            lerp(self.1, other.1),
            lerp(self.2, other.2),
        )
    }

    /// Relative luminance (0 dark … 1 bright), per WCAG.
    pub fn luminance(self) -> f32 {
        let channel = |c: u8| {
            let c = f32::from(c) / 255.0;
            if c <= 0.039_28 {
                c / 12.92
            } else {
                ((c + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * channel(self.0) + 0.7152 * channel(self.1) + 0.0722 * channel(self.2)
    }

    pub fn to_hsl(self) -> (f32, f32, f32) {
        let r = f32::from(self.0) / 255.0;
        let g = f32::from(self.1) / 255.0;
        let b = f32::from(self.2) / 255.0;
        let max = r.max(g).max(b);
        let min = r.min(g).min(b);
        let l = (max + min) / 2.0;
        let d = max - min;
        if d < f32::EPSILON {
            return (0.0, 0.0, l);
        }
        let s = if l > 0.5 {
            d / (2.0 - max - min)
        } else {
            d / (max + min)
        };
        let h = if max == r {
            (g - b) / d + if g < b { 6.0 } else { 0.0 }
        } else if max == g {
            (b - r) / d + 2.0
        } else {
            (r - g) / d + 4.0
        };
        (h / 6.0, s, l)
    }

    pub fn from_hsl(h: f32, s: f32, l: f32) -> Rgb {
        if s <= 0.0 {
            let v = (l * 255.0).round() as u8;
            return Rgb(v, v, v);
        }
        let q = if l < 0.5 {
            l * (1.0 + s)
        } else {
            l + s - l * s
        };
        let p = 2.0 * l - q;
        let hue = |mut t: f32| {
            if t < 0.0 {
                t += 1.0;
            }
            if t > 1.0 {
                t -= 1.0;
            }
            let v = if t < 1.0 / 6.0 {
                p + (q - p) * 6.0 * t
            } else if t < 0.5 {
                q
            } else if t < 2.0 / 3.0 {
                p + (q - p) * (2.0 / 3.0 - t) * 6.0
            } else {
                p
            };
            (v * 255.0).round().clamp(0.0, 255.0) as u8
        };
        Rgb(hue(h + 1.0 / 3.0), hue(h), hue(h - 1.0 / 3.0))
    }

    /// Keep the hue but make the colour vivid and readable on a dark background.
    pub fn readable_accent(self) -> Rgb {
        let (h, s, l) = self.to_hsl();
        // Muted art keeps a muted accent; only the dullest get a lift.
        let s = s.clamp(0.28, 0.9);
        let mut l = l.clamp(0.55, 0.7);
        // Blues and purples look dark at the same lightness; lift them.
        while Rgb::from_hsl(h, s, l).luminance() < 0.2 && l < 0.82 {
            l += 0.02;
        }
        Rgb::from_hsl(h, s, l)
    }
}

impl From<Rgb> for Color {
    fn from(c: Rgb) -> Self {
        Color::Rgb(c.0, c.1, c.2)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hex_and_mix() {
        let teal = Rgb::hex(0x00CED1);
        assert_eq!(teal, Rgb(0, 206, 209));
        assert_eq!(teal.mix(Rgb(0, 0, 0), 0.0), teal);
        assert_eq!(teal.mix(Rgb(0, 0, 0), 1.0), Rgb(0, 0, 0));
        assert_eq!(Rgb(0, 0, 0).mix(Rgb(200, 100, 50), 0.5), Rgb(100, 50, 25));
    }

    #[test]
    fn hsl_round_trip() {
        for c in [
            Rgb(0, 206, 209),
            Rgb(255, 69, 0),
            Rgb(12, 200, 40),
            Rgb(90, 90, 90),
        ] {
            let (h, s, l) = c.to_hsl();
            let back = Rgb::from_hsl(h, s, l);
            for (a, b) in [(c.0, back.0), (c.1, back.1), (c.2, back.2)] {
                assert!(a.abs_diff(b) <= 1, "{c:?} -> {back:?}");
            }
        }
    }

    #[test]
    fn accents_are_readable() {
        for c in [Rgb(10, 0, 40), Rgb(250, 250, 200), Rgb(120, 30, 30)] {
            assert!(c.readable_accent().luminance() > 0.12, "{c:?}");
        }
    }
}
