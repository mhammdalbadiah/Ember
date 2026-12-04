//! Windows: hear the computer's sound through a WASAPI loopback stream.
//!
//! cpal opens a loopback capture when it is asked for an input stream on an
//! output device, so this records exactly what the default speakers play,
//! like `parec` does with the monitor on Linux. The samples are mixed to
//! mono, resampled to [`RATE`] and handed to the same analyser.

use std::{
    io::{self, Read},
    sync::{
        Arc, Mutex,
        mpsc::{self, Receiver, SyncSender},
    },
};

use cpal::{
    SampleFormat,
    traits::{DeviceTrait, HostTrait, StreamTrait},
};

use super::{Heard, RATE, analyse};

/// Chunks queued between the audio thread and the analyser. The audio
/// callback never waits: if the analyser falls behind, chunks are dropped.
const QUEUE: usize = 64;

/// A running loopback stream. Dropping it stops the stream and the analyser.
pub struct Loopback {
    _stop: mpsc::Sender<()>,
}

impl Loopback {
    pub fn start(heard: Arc<Mutex<Heard>>) -> Option<Self> {
        let (stop_tx, stop_rx) = mpsc::channel::<()>();
        let (ready_tx, ready_rx) = mpsc::channel::<bool>();
        let (chunks_tx, chunks_rx) = mpsc::sync_channel::<Vec<u8>>(QUEUE);

        // cpal streams aren't Send everywhere, so the stream lives and dies
        // on its own thread.
        std::thread::Builder::new()
            .name("ember-loopback".into())
            .spawn(move || {
                let stream = match open(chunks_tx) {
                    Ok(stream) => stream,
                    Err(e) => {
                        log::info!("no loopback sound for Wave's bars: {e}");
                        let _ = ready_tx.send(false);
                        return;
                    }
                };
                let _ = ready_tx.send(true);
                // Wait until the listener is dropped.
                let _ = stop_rx.recv();
                drop(stream);
            })
            .ok()?;
        if !ready_rx.recv().unwrap_or(false) {
            return None;
        }

        std::thread::Builder::new()
            .name("ember-listen".into())
            .spawn(move || analyse(ChunkReader::new(chunks_rx), &heard))
            .ok()?;
        log::info!("listening to the computer's sound through WASAPI loopback for Wave's bars");
        Some(Self { _stop: stop_tx })
    }
}

/// Open and start the loopback stream on the default output device.
fn open(chunks: SyncSender<Vec<u8>>) -> Result<cpal::Stream, String> {
    let device = cpal::default_host()
        .default_output_device()
        .ok_or("no default output device")?;
    let supported = device.default_output_config().map_err(|e| e.to_string())?;
    let format = supported.sample_format();
    let config: cpal::StreamConfig = supported.into();
    let channels = usize::from(config.channels.max(1));
    let mut mixer = Mixer::new(config.sample_rate.0, channels, chunks);
    let on_error = |e: cpal::StreamError| log::warn!("loopback stream: {e}");

    let stream = match format {
        SampleFormat::F32 => device.build_input_stream(
            &config,
            move |data: &[f32], _: &_| mixer.push(data.iter().copied()),
            on_error,
            None,
        ),
        SampleFormat::I16 => device.build_input_stream(
            &config,
            move |data: &[i16], _: &_| mixer.push(data.iter().map(|s| f32::from(*s) / 32768.0)),
            on_error,
            None,
        ),
        SampleFormat::I32 => device.build_input_stream(
            &config,
            move |data: &[i32], _: &_| mixer.push(data.iter().map(|s| *s as f32 / 2_147_483_648.0)),
            on_error,
            None,
        ),
        other => return Err(format!("unsupported sample format {other}")),
    }
    .map_err(|e| e.to_string())?;
    stream.play().map_err(|e| e.to_string())?;
    Ok(stream)
}

/// Mixes interleaved frames to mono and resamples them to [`RATE`] as
/// 16-bit little-endian samples, the format the Linux recorders deliver.
struct Mixer {
    channels: usize,
    /// Input samples per output sample.
    step: f64,
    /// Position of the next output sample, in input samples from `last`.
    pos: f64,
    last: f32,
    frame: Vec<f32>,
    out: Vec<u8>,
    chunks: SyncSender<Vec<u8>>,
}

impl Mixer {
    fn new(rate: u32, channels: usize, chunks: SyncSender<Vec<u8>>) -> Self {
        Self {
            channels,
            step: f64::from(rate.max(1)) / f64::from(RATE),
            pos: 0.0,
            last: 0.0,
            frame: Vec::with_capacity(channels),
            out: Vec::with_capacity(4096),
            chunks,
        }
    }

    fn push(&mut self, samples: impl Iterator<Item = f32>) {
        for sample in samples {
            self.frame.push(sample);
            if self.frame.len() < self.channels {
                continue;
            }
            let mono = self.frame.iter().sum::<f32>() / self.channels as f32;
            self.frame.clear();
            // Linear interpolation between the previous frame and this one.
            while self.pos < 1.0 {
                let value = self.last + (mono - self.last) * self.pos as f32;
                let int = (value.clamp(-1.0, 1.0) * 32767.0) as i16;
                self.out.extend_from_slice(&int.to_le_bytes());
                self.pos += self.step;
            }
            self.pos -= 1.0;
            self.last = mono;
        }
        if !self.out.is_empty() {
            let chunk = std::mem::replace(&mut self.out, Vec::with_capacity(4096));
            // Never block the audio thread; a dropped chunk is a tiny glitch.
            let _ = self.chunks.try_send(chunk);
        }
    }
}

/// Reads the queued chunks as one byte stream. Ends when the stream stops.
struct ChunkReader {
    chunks: Receiver<Vec<u8>>,
    current: Vec<u8>,
    at: usize,
}

impl ChunkReader {
    fn new(chunks: Receiver<Vec<u8>>) -> Self {
        Self {
            chunks,
            current: Vec::new(),
            at: 0,
        }
    }
}

impl Read for ChunkReader {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        while self.at >= self.current.len() {
            self.current = self
                .chunks
                .recv()
                .map_err(|_| io::Error::from(io::ErrorKind::BrokenPipe))?;
            self.at = 0;
        }
        let n = buf.len().min(self.current.len() - self.at);
        buf[..n].copy_from_slice(&self.current[self.at..self.at + n]);
        self.at += n;
        Ok(n)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mixes_stereo_48k_to_mono_44k() {
        let (tx, rx) = mpsc::sync_channel(QUEUE);
        let mut mixer = Mixer::new(48_000, 2, tx);
        // One second of a constant half-scale signal, left and right.
        mixer.push(std::iter::repeat_n(0.5f32, 48_000 * 2));
        let bytes = rx.try_recv().unwrap();
        let samples: Vec<i16> = bytes
            .as_chunks::<2>()
            .0
            .iter()
            .map(|b| i16::from_le_bytes(*b))
            .collect();
        assert!((samples.len() as i64 - i64::from(RATE)).abs() <= 2);
        assert!(samples[10..].iter().all(|s| (*s - 16383).abs() <= 1));
    }

    #[test]
    fn reader_joins_chunks_and_ends_when_the_stream_stops() {
        let (tx, rx) = mpsc::sync_channel(QUEUE);
        tx.send(vec![1, 2, 3]).unwrap();
        tx.send(vec![4]).unwrap();
        drop(tx);
        let mut reader = ChunkReader::new(rx);
        let mut buf = [0u8; 4];
        let mut got = Vec::new();
        while let Ok(n) = reader.read(&mut buf) {
            got.extend_from_slice(&buf[..n]);
        }
        assert_eq!(got, vec![1, 2, 3, 4]);
    }
}
