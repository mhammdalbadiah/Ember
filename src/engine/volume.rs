//! Conversions between librespot's volume range and percentages.

/// librespot volume (`0..=65535`) to a percentage (`0..=100`).
pub fn to_percent(volume: u16) -> u8 {
    ((u32::from(volume) * 100 + u32::from(u16::MAX) / 2) / u32::from(u16::MAX)) as u8
}

/// Percentage (clamped to `0..=100`) to librespot volume.
pub fn from_percent(percent: f32) -> u16 {
    let p = percent.clamp(0.0, 100.0);
    (p / 100.0 * f32::from(u16::MAX)).round() as u16
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn endpoints() {
        assert_eq!(to_percent(0), 0);
        assert_eq!(to_percent(u16::MAX), 100);
        assert_eq!(from_percent(0.0), 0);
        assert_eq!(from_percent(100.0), u16::MAX);
    }

    #[test]
    fn clamps_out_of_range() {
        assert_eq!(from_percent(-5.0), 0);
        assert_eq!(from_percent(150.0), u16::MAX);
    }

    #[test]
    fn round_trips_every_percent() {
        for p in 0..=100u8 {
            assert_eq!(to_percent(from_percent(f32::from(p))), p);
        }
    }
}
