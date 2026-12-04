//! Wave's bars: what they show and how they move.
//!
//! Spotify plays the sound, not Ember, so Ember can't hear the song
//! directly. On Linux and Windows it can listen to what the computer is
//! playing, like cava does: on Linux it records the default output's
//! monitor with `parec` (PipeWire and PulseAudio) or `pw-record`; on Windows
//! it opens a WASAPI loopback stream on the default output (see
//! [`loopback`]). Either way the sound becomes a spectrum. Nothing is saved
//! or sent anywhere. When that isn't possible (macOS, Spotify playing on
//! another device, `--bars pattern`) the bars follow a lively pattern on a
//! steady beat instead.
//!
//! Either way the bars move like cava's: they jump up quickly, fall back
//! with gravity, and sink slowly to rest when the music stops.

use std::{
    f32::consts::TAU,
    io::Read,
    process::{Child, Command, Stdio},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

#[cfg(all(windows, feature = "librespot-backend"))]
mod loopback;

/// Where the bars come from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, clap::ValueEnum)]
pub enum BarsSource {
    /// The computer's sound where Ember can hear it, else the pattern.
    #[default]
    Auto,
    /// Always the pattern; never listen to the computer's sound.
    Pattern,
}

const RATE: u32 = 44_100;
/// Samples per spectrum: about 46 ms, enough for the bass notes.
const FFT_SIZE: usize = 2048;
/// A new spectrum every this many samples (about 11 ms, ~90 a second).
const HOP: usize = 512;
/// Bands computed; the view resamples them to however many bars fit.
pub const BANDS: usize = 48;
const LOW_HZ: f32 = 45.0;
const HIGH_HZ: f32 = 14_000.0;
/// Quieter than this counts as silence (the song plays somewhere else).
const SILENCE_RMS: f32 = 0.0025;
/// The spectrum is stale after this long without new sound.
const STALE: Duration = Duration::from_millis(400);

/// The latest spectrum from the computer's sound.
#[derive(Debug, Default)]
pub struct Heard {
    /// `BANDS` levels from 0 to 1, low notes first.
    pub bands: Vec<f32>,
    pub updated: Option<Instant>,
    /// Whether there was sound in it.
    pub loud: bool,
}

/// Listens to the computer's sound in the background until dropped.
pub struct Listener {
    heard: Arc<Mutex<Heard>>,
    source: Source,
}

/// What the sound comes from.
enum Source {
    /// A recorder program (Linux).
    Recorder(Child),
    /// A loopback stream on the default output (Windows). Dropping it stops
    /// the stream.
    #[cfg(all(windows, feature = "librespot-backend"))]
    #[allow(dead_code)] // Held only to be dropped.
    Loopback(loopback::Loopback),
}

impl Listener {
    /// Start listening, if the computer's sound can be heard.
    pub fn start() -> Option<Self> {
        #[cfg(all(windows, feature = "librespot-backend"))]
        {
            let heard = Arc::new(Mutex::new(Heard::default()));
            return loopback::Loopback::start(heard.clone()).map(|stream| Self {
                heard,
                source: Source::Loopback(stream),
            });
        }
        #[allow(unreachable_code)]
        Self::start_recorder()
    }

    /// Start a recorder program, if one is installed.
    fn start_recorder() -> Option<Self> {
        let rate = RATE.to_string();
        let recorders: [(&str, Vec<&str>); 2] = [
            (
                "parec",
                vec![
                    "--device=@DEFAULT_MONITOR@",
                    "--format=s16le",
                    "--rate",
                    &rate,
                    "--channels=1",
                    "--latency-msec=15",
                    "--client-name=Ember",
                    "--stream-name=Ember visualiser",
                ],
            ),
            (
                "pw-record",
                vec![
                    "-P",
                    "{ stream.capture.sink = true }",
                    "--rate",
                    &rate,
                    "--channels",
                    "1",
                    "--format",
                    "s16",
                    "--latency",
                    "15ms",
                    "-",
                ],
            ),
        ];
        for (program, args) in recorders {
            let spawned = Command::new(program)
                .args(&args)
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .spawn();
            let Ok(mut child) = spawned else { continue };
            let Some(stdout) = child.stdout.take() else {
                let _ = child.kill();
                continue;
            };
            log::info!("listening to the computer's sound with {program} for Wave's bars");
            let heard = Arc::new(Mutex::new(Heard::default()));
            let shared = heard.clone();
            let spawned = std::thread::Builder::new()
                .name("ember-listen".into())
                .spawn(move || analyse(stdout, &shared));
            if spawned.is_err() {
                let _ = child.kill();
                return None;
            }
            return Some(Self {
                heard,
                source: Source::Recorder(child),
            });
        }
        log::info!("no parec or pw-record: Wave's bars follow a pattern");
        None
    }

    pub fn heard(&self) -> Arc<Mutex<Heard>> {
        self.heard.clone()
    }
}

impl Drop for Listener {
    fn drop(&mut self) {
        // The only kind of source on most systems.
        #[allow(irrefutable_let_patterns)]
        if let Source::Recorder(child) = &mut self.source {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

/// Read samples until the recorder stops, publishing a spectrum per hop.
fn analyse(mut input: impl Read, heard: &Mutex<Heard>) {
    let window: Vec<f32> = (0..FFT_SIZE)
        .map(|i| 0.5 - 0.5 * (TAU * i as f32 / (FFT_SIZE - 1) as f32).cos())
        .collect();
    let edges = band_edges();
    let mut samples = vec![0.0f32; FFT_SIZE];
    let mut bytes = vec![0u8; HOP * 2];
    let mut gain = Gain::default();
    let mut re = vec![0.0f32; FFT_SIZE];
    let mut im = vec![0.0f32; FFT_SIZE];
    loop {
        if input.read_exact(&mut bytes).is_err() {
            log::info!("the sound recorder stopped");
            return;
        }
        samples.drain(..HOP);
        samples.extend(
            bytes
                .as_chunks::<2>()
                .0
                .iter()
                .map(|b| f32::from(i16::from_le_bytes(*b)) / 32768.0),
        );
        let rms =
            (samples[FFT_SIZE - HOP..].iter().map(|s| s * s).sum::<f32>() / HOP as f32).sqrt();
        for i in 0..FFT_SIZE {
            re[i] = samples[i] * window[i];
            im[i] = 0.0;
        }
        fft(&mut re, &mut im);
        let bands = gain.apply(&spectrum_bands(&re, &im, &edges));
        if let Ok(mut h) = heard.lock() {
            h.bands = bands;
            h.updated = Some(Instant::now());
            h.loud = rms > SILENCE_RMS;
        }
    }
}

/// FFT bin ranges for log-spaced bands.
fn band_edges() -> Vec<(usize, usize)> {
    let bin_hz = RATE as f32 / FFT_SIZE as f32;
    let ratio = (HIGH_HZ / LOW_HZ).powf(1.0 / BANDS as f32);
    let mut edges = Vec::with_capacity(BANDS);
    let mut last = 0;
    for b in 0..BANDS {
        let lo = LOW_HZ * ratio.powi(b as i32);
        let hi = lo * ratio;
        let start = ((lo / bin_hz) as usize).max(last).max(1);
        let end = ((hi / bin_hz) as usize).max(start + 1).min(FFT_SIZE / 2);
        edges.push((start, end));
        last = end;
    }
    edges
}

/// Loudness per band, in a perceptual (log) scale, roughly 0 to 1.
fn spectrum_bands(re: &[f32], im: &[f32], edges: &[(usize, usize)]) -> Vec<f32> {
    edges
        .iter()
        .enumerate()
        .map(|(b, &(start, end))| {
            let end = end.max(start + 1).min(re.len() / 2);
            let peak = (start..end)
                .map(|k| (re[k] * re[k] + im[k] * im[k]).sqrt())
                .fold(0.0f32, f32::max);
            // Higher bands carry less energy in music; lift them, like cava.
            let lift = 1.0 + 2.5 * b as f32 / BANDS as f32;
            let db = 20.0 * (peak * lift / (FFT_SIZE as f32 / 4.0) + 1e-9).log10();
            ((db + 60.0) / 60.0).clamp(0.0, 1.0)
        })
        .collect()
}

/// Automatic sensitivity: quiet songs still fill the bars, loud ones don't
/// pin them to the top.
#[derive(Debug)]
struct Gain {
    peak: f32,
}

impl Default for Gain {
    fn default() -> Self {
        Self { peak: 0.6 }
    }
}

impl Gain {
    fn apply(&mut self, bands: &[f32]) -> Vec<f32> {
        let loudest = bands.iter().copied().fold(0.0f32, f32::max);
        // Rise at once, relax over a few seconds.
        self.peak = if loudest > self.peak {
            loudest
        } else {
            (self.peak * 0.997).max(0.25)
        };
        bands
            .iter()
            .map(|v| (v / self.peak * 0.95).clamp(0.0, 1.0))
            .collect()
    }
}

/// In-place radix-2 FFT. `re.len()` must be a power of two.
fn fft(re: &mut [f32], im: &mut [f32]) {
    let n = re.len();
    let mut j = 0;
    for i in 1..n {
        let mut bit = n >> 1;
        while j & bit != 0 {
            j ^= bit;
            bit >>= 1;
        }
        j |= bit;
        if i < j {
            re.swap(i, j);
            im.swap(i, j);
        }
    }
    let mut len = 2;
    while len <= n {
        let angle = -TAU / len as f32;
        let (wr, wi) = (angle.cos(), angle.sin());
        for start in (0..n).step_by(len) {
            let (mut cr, mut ci) = (1.0f32, 0.0f32);
            for k in 0..len / 2 {
                let a = start + k;
                let b = a + len / 2;
                let tr = re[b] * cr - im[b] * ci;
                let ti = re[b] * ci + im[b] * cr;
                re[b] = re[a] - tr;
                im[b] = im[a] - ti;
                re[a] += tr;
                im[a] += ti;
                let next = cr * wr - ci * wi;
                ci = cr * wi + ci * wr;
                cr = next;
            }
        }
        len <<= 1;
    }
}

/// The heard spectrum, if it's fresh and has sound in it.
pub fn fresh(heard: &Mutex<Heard>, now: Instant) -> Option<Vec<f32>> {
    let h = heard.lock().ok()?;
    let fresh = h
        .updated
        .is_some_and(|t| now.saturating_duration_since(t) < STALE);
    (fresh && h.loud && !h.bands.is_empty()).then(|| h.bands.clone())
}

/// `bands` stretched or squeezed to `count` bars.
pub fn resample(bands: &[f32], count: usize) -> Vec<f32> {
    if bands.is_empty() || count == 0 {
        return vec![0.0; count];
    }
    (0..count)
        .map(|i| {
            let x = (i as f32 + 0.5) / count as f32 * bands.len() as f32 - 0.5;
            let x = x.clamp(0.0, (bands.len() - 1) as f32);
            let (a, t) = (x as usize, x.fract());
            let b = (a + 1).min(bands.len() - 1);
            bands[a] * (1.0 - t) + bands[b] * t
        })
        .collect()
}

/// The pattern when Ember can't hear the song: a kick on a steady beat,
/// bass-heavy bands that drift like music does, and a little shimmer on top.
pub fn pattern(count: usize, t: f32, seed: u64) -> Vec<f32> {
    // ~118 BPM, with a softer off-beat.
    let beat_len = 60.0 / 118.0;
    let in_beat = (t / beat_len).fract();
    let bar = ((t / beat_len) as u64) % 4;
    let kick = (-in_beat * 7.0).exp() * if bar.is_multiple_of(2) { 1.0 } else { 0.7 };
    let snare = (-((in_beat + 0.5).fract()) * 9.0).exp() * 0.5;
    (0..count)
        .map(|i| {
            let x = i as f32 / count.max(1) as f32;
            let s = seed ^ (i as u64).wrapping_mul(0x9E37_79B9);
            let drift = noise(s, t * (0.7 + 1.1 * x)) * 0.55 + noise(s ^ 0xABCD, t * 3.1) * 0.2;
            let bass = (1.0 - x).powf(2.2) * kick * 0.6;
            let mid = (-(x - 0.35).powi(2) * 18.0).exp() * snare;
            let air = x.powi(2) * noise(s ^ 0x55, t * 6.0) * 0.25;
            let tilt = 1.0 - x * 0.5;
            (0.08 + tilt * drift + bass + mid + air).clamp(0.0, 1.0)
        })
        .collect()
}

/// Smooth value noise, 0 to 1.
fn noise(seed: u64, t: f32) -> f32 {
    let i = t.floor();
    let f = t - i;
    let a = hash01(seed, i as u64);
    let b = hash01(seed, i as u64 + 1);
    let s = f * f * (3.0 - 2.0 * f);
    a + (b - a) * s
}

fn hash01(seed: u64, i: u64) -> f32 {
    let mut z = seed.wrapping_add(i.wrapping_mul(0x9E37_79B9_7F4A_7C15));
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^= z >> 31;
    (z >> 40) as f32 / (1u64 << 24) as f32
}

/// How the bars move towards what they show, like cava: up fast, down with
/// gravity, and each bar lifts its neighbours a little so they flow
/// together.
#[derive(Debug, Clone, Default)]
pub struct Motion {
    levels: Vec<f32>,
    falling: Vec<f32>,
    last: Option<Instant>,
}

/// Pull of gravity on a falling bar, in heights per second squared…
const GRAVITY: f32 = 3.2;
/// …and gentler once the music has stopped, so the bars sink slowly.
const REST_GRAVITY: f32 = 0.9;
/// Bars at rest sit this high.
pub const FLOOR: f32 = 0.015;

impl Motion {
    /// Move the bars towards `targets` (`None`: the music stopped).
    pub fn step(&mut self, targets: Option<&[f32]>, count: usize, now: Instant) -> &[f32] {
        if self.levels.len() != count {
            // A new width: keep the shape, stretched.
            let old = std::mem::take(&mut self.levels);
            self.levels = if old.is_empty() {
                vec![FLOOR; count]
            } else {
                resample(&old, count)
            };
            self.falling = vec![0.0; count];
        }
        let dt = self
            .last
            .map_or(0.0, |l| now.saturating_duration_since(l).as_secs_f32())
            .min(0.1);
        self.last = Some(now);
        let resting = targets.is_none();
        let smoothed = targets.map(|t| monstercat(t, count));
        let gravity = if resting { REST_GRAVITY } else { GRAVITY };
        for i in 0..count {
            let target = smoothed.as_ref().map_or(FLOOR, |t| t[i].max(FLOOR));
            let level = &mut self.levels[i];
            if target > *level {
                // Rise quickly but not in a single jump: about 40 ms.
                *level += (target - *level) * (dt * 28.0).min(1.0);
                self.falling[i] = 0.0;
            } else {
                self.falling[i] += gravity * dt;
                *level = (*level - self.falling[i] * dt).max(target);
                if *level <= target {
                    self.falling[i] = 0.0;
                }
            }
        }
        &self.levels
    }

    /// Whether every bar has come to rest at the floor.
    pub fn at_rest(&self) -> bool {
        self.levels.iter().all(|l| *l <= FLOOR + 0.002)
    }

    #[cfg(test)]
    pub fn levels(&self) -> &[f32] {
        &self.levels
    }
}

/// cava's "monstercat" filter: each bar is at least a share of its
/// neighbours, so peaks become smooth hills instead of lone spikes.
fn monstercat(targets: &[f32], count: usize) -> Vec<f32> {
    let mut out = resample(targets, count);
    let base = 1.6f32;
    for i in 0..count {
        let v = out[i];
        let mut fall = v;
        for o in out.iter_mut().skip(i + 1) {
            fall /= base;
            if fall < 0.01 {
                break;
            }
            *o = o.max(fall);
        }
        let mut fall = v;
        for o in out[..i].iter_mut().rev() {
            fall /= base;
            if fall < 0.01 {
                break;
            }
            *o = o.max(fall);
        }
    }
    out
}

/// A sine for tests: the FFT puts it in the right band.
#[cfg(test)]
fn tone(hz: f32) -> Vec<f32> {
    (0..FFT_SIZE)
        .map(|i| 0.5 * (TAU * hz * i as f32 / RATE as f32).sin())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_low_tone_lights_the_low_bands() {
        let edges = band_edges();
        let mut re = tone(80.0);
        let mut im = vec![0.0; FFT_SIZE];
        fft(&mut re, &mut im);
        let bands = spectrum_bands(&re, &im, &edges);
        let loudest = bands
            .iter()
            .enumerate()
            .max_by(|a, b| a.1.total_cmp(b.1))
            .map(|(i, _)| i)
            .unwrap();
        assert!(loudest < BANDS / 4, "80 Hz landed in band {loudest}");

        let mut re = tone(6000.0);
        let mut im = vec![0.0; FFT_SIZE];
        fft(&mut re, &mut im);
        let bands = spectrum_bands(&re, &im, &edges);
        let loudest = bands
            .iter()
            .enumerate()
            .max_by(|a, b| a.1.total_cmp(b.1))
            .map(|(i, _)| i)
            .unwrap();
        assert!(loudest > BANDS * 3 / 4, "6 kHz landed in band {loudest}");
    }

    #[test]
    fn bars_rise_fast_and_sink_slowly_when_the_music_stops() {
        let t0 = Instant::now();
        let mut m = Motion::default();
        m.step(None, 8, t0);
        let loud = vec![0.9; 8];
        let mut now = t0;
        for _ in 0..6 {
            now += Duration::from_millis(16);
            m.step(Some(&loud), 8, now);
        }
        assert!(m.levels()[0] > 0.8, "up in about 100 ms");

        // Paused: no snap to the bottom; a slow fall over most of a second.
        now += Duration::from_millis(16);
        m.step(None, 8, now);
        assert!(m.levels()[0] > 0.85);
        now += Duration::from_millis(300);
        for _ in 0..19 {
            now += Duration::from_millis(16);
            m.step(None, 8, now);
        }
        let mid = m.levels()[0];
        assert!(mid > 0.2 && mid < 0.85, "half way down after ~0.6 s: {mid}");
        assert!(!m.at_rest());
        for _ in 0..120 {
            now += Duration::from_millis(16);
            m.step(None, 8, now);
        }
        assert!(m.at_rest());
    }

    #[test]
    fn recorded_sound_becomes_a_spectrum() {
        // What parec would send: 16-bit little-endian mono, a 100 Hz hum.
        let pcm: Vec<u8> = (0..FFT_SIZE * 4)
            .flat_map(|i| {
                let v = 0.4 * (TAU * 100.0 * i as f32 / RATE as f32).sin();
                ((v * 32767.0) as i16).to_le_bytes()
            })
            .collect();
        let heard = Mutex::new(Heard::default());
        analyse(std::io::Cursor::new(pcm), &heard);
        let bands = fresh(&heard, Instant::now()).expect("sound heard");
        assert_eq!(bands.len(), BANDS);
        let low: f32 = bands[..BANDS / 4].iter().sum();
        let high: f32 = bands[BANDS * 3 / 4..].iter().sum();
        assert!(low > high * 2.0, "low {low} high {high}");

        // Silence: nothing fresh, so the bars fall back to the pattern.
        let quiet = Mutex::new(Heard::default());
        analyse(std::io::Cursor::new(vec![0u8; FFT_SIZE * 4]), &quiet);
        assert!(fresh(&quiet, Instant::now()).is_none());
    }

    #[test]
    fn pattern_moves_and_stays_in_range() {
        let a = pattern(40, 3.0, 7);
        let b = pattern(40, 3.2, 7);
        assert_ne!(a, b);
        assert!(a.iter().all(|v| (0.0..=1.0).contains(v)));
    }

    #[test]
    fn resampling_keeps_the_ends() {
        let r = resample(&[0.0, 1.0], 5);
        assert_eq!(r.len(), 5);
        assert!(r[0] < 0.1 && r[4] > 0.9);
    }
}
