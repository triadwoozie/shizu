//! Procedural 8-bit chiptune sound effects using `rodio`.
//!
//! Degrades silently with zero crashes if no audio output device is available.

use std::num::NonZero;

use rodio::buffer::SamplesBuffer;
use rodio::{DeviceSinkBuilder, MixerDeviceSink};

const SAMPLE_RATE: u32 = 44_100;

/// Synthesized 8-bit sound effect kinds for the offline Space Invaders game.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum SfxKind {
    Laser,
    Explosion,
    Hit,
    WaveClear,
    GameOver,
}

/// Optional audio output wrapper; safe when no sound device exists.
pub struct RetroAudio {
    sink: Option<MixerDeviceSink>,
    init_attempted: bool,
    pub muted: bool,
}

impl Default for RetroAudio {
    fn default() -> Self {
        Self {
            sink: None,
            init_attempted: false,
            muted: false,
        }
    }
}

impl RetroAudio {
    /// Plays a procedural 8-bit sound effect if unmuted and an audio device is available.
    pub fn play(&mut self, kind: SfxKind) {
        if self.muted {
            return;
        }
        if !self.init_attempted {
            self.init_attempted = true;
            self.sink = DeviceSinkBuilder::open_default_sink().ok();
        }
        let Some(sink) = &self.sink else {
            return;
        };

        let samples = synthesize(kind);
        let ch = NonZero::new(1).unwrap();
        let sr = NonZero::new(SAMPLE_RATE).unwrap();
        sink.mixer().add(SamplesBuffer::new(ch, sr, samples));
    }
}

fn synthesize(kind: SfxKind) -> Vec<f32> {
    match kind {
        SfxKind::Laser => synth_sweep(880.0, 240.0, 0.08, 0.14),
        SfxKind::Hit => synth_sweep(560.0, 320.0, 0.055, 0.14),
        SfxKind::Explosion => synth_explosion(0.18, 0.18),
        SfxKind::WaveClear => synth_arpeggio(&[523.25, 659.25, 783.99, 1046.5], 0.065, 0.14),
        SfxKind::GameOver => synth_arpeggio(&[392.0, 329.63, 261.63], 0.12, 0.15),
    }
}

fn synth_sweep(f_start: f32, f_end: f32, secs: f32, gain: f32) -> Vec<f32> {
    let n = (SAMPLE_RATE as f32 * secs) as usize;
    let mut out = Vec::with_capacity(n);
    let mut phase = 0.0f32;
    for i in 0..n {
        let t = i as f32 / n.max(1) as f32;
        let freq = f_start + (f_end - f_start) * t;
        phase = (phase + freq / SAMPLE_RATE as f32) % 1.0;
        let sq = if phase < 0.5 { 1.0 } else { -1.0 };
        let env = 1.0 - t;
        out.push(sq * gain * env);
    }
    out
}

fn synth_explosion(secs: f32, _gain: f32) -> Vec<f32> {
    // Punchy, softer low-pitched retro thud decay with smoothed noise burst (no harsh buzz).
    let n = (SAMPLE_RATE as f32 * secs.max(0.22)) as usize;
    let mut out = Vec::with_capacity(n);
    let mut lfsr: u32 = 0xACE1;
    let mut phase = 0.0f32;
    let mut lp = 0.0f32;
    for i in 0..n {
        let t = i as f32 / n.max(1) as f32;
        if i % 10 == 0 {
            let bit = ((lfsr >> 0) ^ (lfsr >> 2) ^ (lfsr >> 3) ^ (lfsr >> 5)) & 1;
            lfsr = (lfsr >> 1) | (bit << 15);
        }
        let raw_noise = if (lfsr & 1) == 1 { 1.0 } else { -1.0 };
        lp = lp * 0.82 + raw_noise * 0.18;
        let sweep_freq = 115.0 * (1.0 - t * 0.68).max(0.28);
        phase = (phase + sweep_freq / SAMPLE_RATE as f32) % 1.0;
        let thud = (phase * std::f32::consts::TAU).sin();
        let env = (1.0 - t).powf(2.1);
        out.push((thud * 0.65 + lp * 0.35) * 0.11 * env);
    }
    out
}

fn synth_arpeggio(notes: &[f32], note_secs: f32, gain: f32) -> Vec<f32> {
    let per_note = (SAMPLE_RATE as f32 * note_secs) as usize;
    let mut out = Vec::with_capacity(per_note * notes.len());
    for &freq in notes {
        let mut phase = 0.0f32;
        for i in 0..per_note {
            let t = i as f32 / per_note.max(1) as f32;
            phase = (phase + freq / SAMPLE_RATE as f32) % 1.0;
            let sq = if phase < 0.5 { 1.0 } else { -1.0 };
            let env = (1.0 - t * 0.7).max(0.0);
            out.push(sq * gain * env);
        }
    }
    out
}
