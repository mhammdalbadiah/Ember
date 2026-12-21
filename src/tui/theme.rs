//! The colour theme, derived from one accent colour.
//!
//! The accent follows the album art and glides to the new colour when the
//! track changes.

use std::time::{Duration, Instant};

use ratatui::style::{Modifier, Style};

use super::color::Rgb;

/// Ember's teal, used until a cover gives a better colour.
pub const DEFAULT_ACCENT: Rgb = Rgb::hex(0x00CED1);
const BASE_BG: Rgb = Rgb::hex(0x0E0F12);
const TEXT: Rgb = Rgb::hex(0xFFFFFF);
const ERROR: Rgb = Rgb::hex(0xFF6B6B);
const WARNING: Rgb = Rgb::hex(0xFFC857);
/// The accent (and the whole palette with it) glides to a new song's colour
/// over this long.
const FADE: Duration = Duration::from_millis(1600);

/// Every colour the view uses.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Theme {
    pub accent: Rgb,
    /// The album's second tone, for gradients and secondary marks.
    pub secondary: Rgb,
    /// Painted behind everything, unless the terminal background is kept.
    pub bg: Option<Rgb>,
    /// Background of pop-ups.
    pub surface: Rgb,
    pub text: Rgb,
    /// Secondary text (artist, album).
    pub subtle: Rgb,
    /// Hints and inactive things.
    pub muted: Rgb,
    pub border: Rgb,
    /// The darkest tone, for pills and the prompt bar; also the text on
    /// white ones.
    pub ink: Rgb,
    /// A light tint of the accent, for prompts, keys and labels.
    pub sky: Rgb,
    pub error: Rgb,
    pub warning: Rgb,
}

impl Theme {
    pub fn new(accent: Rgb, paint_background: bool) -> Self {
        let bg = plain_background(accent);
        let mut theme = Self::on(accent, bg);
        theme.bg = paint_background.then_some(bg);
        theme
    }

    /// Colours for drawing on `bg`, so faded text fades into it.
    pub fn on(accent: Rgb, bg: Rgb) -> Self {
        let (h, s, _) = accent.to_hsl();
        Self {
            accent,
            secondary: default_secondary(accent),
            bg: Some(bg),
            surface: Rgb::from_hsl(h, deep(s), 0.17),
            text: TEXT,
            subtle: TEXT.mix(bg, 0.22),
            muted: TEXT.mix(bg, 0.48),
            border: TEXT.mix(bg, 0.72),
            ink: Rgb::from_hsl(h, deep(s), 0.05),
            sky: Rgb::from_hsl(h, s, 0.78),
            error: ERROR,
            warning: WARNING,
        }
    }

    /// The colour text fades towards.
    pub fn base(&self) -> Rgb {
        self.bg.unwrap_or(BASE_BG)
    }

    pub fn fg(&self, c: Rgb) -> Style {
        Style::new().fg(c.into())
    }

    pub fn accent_style(&self) -> Style {
        self.fg(self.accent).add_modifier(Modifier::BOLD)
    }

    pub fn background(&self) -> Style {
        match self.bg {
            Some(bg) => Style::new().bg(bg.into()).fg(self.text.into()),
            None => Style::new().fg(self.text.into()),
        }
    }

    pub fn surface_style(&self) -> Style {
        Style::new().bg(self.surface.into()).fg(self.text.into())
    }
}

/// A second tone when the art gives none: a soft grey version of the
/// accent.
pub fn default_secondary(accent: Rgb) -> Rgb {
    let (h, s, _) = accent.to_hsl();
    Rgb::from_hsl(h, s * 0.35, 0.62)
}

/// The saturation of the dark tones for an accent's.
fn deep(s: f32) -> f32 {
    if s < 0.12 { s } else { (s * 1.1).min(0.72) }
}

/// The background for an accent colour.
pub fn plain_background(accent: Rgb) -> Rgb {
    // A deep night of the accent's own hue. Grey covers stay grey.
    let (h, s, _) = accent.to_hsl();
    Rgb::from_hsl(h, deep(s), 0.085)
}

/// Glass: blurred art darkened enough for text, even faded lyrics, to read
/// on it. The colour stays; the brightness is capped.
pub fn glass_tint(c: Rgb, accent: Rgb) -> Rgb {
    const MAX_LUMINANCE: f32 = 0.05;
    let base = plain_background(accent);
    let dark = c.mix(base, 0.5);
    let l = dark.luminance();
    if l <= MAX_LUMINANCE {
        dark
    } else {
        dark.mix(base, ((l - MAX_LUMINANCE) / l).min(0.92))
    }
}

/// Glass's frosted panels: a little lighter than what's behind.
pub fn frosted(c: Rgb) -> Rgb {
    c.mix(Rgb(255, 255, 255), 0.06)
}

/// An accent colour that eases from one value to the next.
#[derive(Debug, Clone, Copy)]
pub struct AccentFade {
    from: Rgb,
    to: Rgb,
    /// `None` until the first change.
    started: Option<Instant>,
}

impl AccentFade {
    pub fn new(colour: Rgb) -> Self {
        Self {
            from: colour,
            to: colour,
            started: None,
        }
    }

    pub fn set(&mut self, target: Rgb, now: Instant) {
        if target != self.to {
            self.from = self.current(now);
            self.to = target;
            self.started = Some(now);
        }
    }

    pub fn current(&self, now: Instant) -> Rgb {
        let Some(started) = self.started else {
            return self.to;
        };
        let t = now.saturating_duration_since(started).as_secs_f32() / FADE.as_secs_f32();
        if t >= 1.0 {
            return self.to;
        }
        // Ease in and out, so the change has no visible start or end.
        let eased = if t < 0.5 {
            4.0 * t * t * t
        } else {
            1.0 - (-2.0 * t + 2.0).powi(3) / 2.0
        };
        self.from.mix(self.to, eased)
    }

    /// How far into the current change, 0 to 1 (1 when settled).
    pub fn progress(&self, now: Instant) -> f32 {
        self.started.map_or(1.0, |s| {
            (now.saturating_duration_since(s).as_secs_f32() / FADE.as_secs_f32()).min(1.0)
        })
    }

    pub fn is_animating(&self, now: Instant) -> bool {
        self.started
            .is_some_and(|s| now.saturating_duration_since(s) < FADE)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fade_reaches_target() {
        let start = Instant::now();
        let mut fade = AccentFade::new(DEFAULT_ACCENT);
        assert!(!fade.is_animating(start));
        let red = Rgb(255, 0, 0);
        fade.set(red, start);
        assert!(fade.is_animating(start));
        assert_eq!(fade.current(start), DEFAULT_ACCENT);
        assert_eq!(fade.current(start + FADE), red);
        let mid = fade.current(start + FADE / 2);
        assert_ne!(mid, red);
        assert_ne!(mid, DEFAULT_ACCENT);
    }

    #[test]
    fn text_contrasts_with_background() {
        let theme = Theme::new(DEFAULT_ACCENT, true);
        assert!(theme.text.luminance() - theme.base().luminance() > 0.6);
        assert!(theme.subtle.luminance() > theme.muted.luminance());
    }
}
