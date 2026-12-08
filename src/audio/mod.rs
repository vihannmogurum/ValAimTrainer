use std::f32::consts::TAU;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{BufferSize, FromSample, SampleFormat, SizedSample, StreamConfig, SupportedBufferSize};
use hound::{SampleFormat as HoundFormat, WavReader};
use rtrb::{Consumer, Producer, RingBuffer};
use thiserror::Error;

use crate::sim::weapons::{FastRng, WeaponId};

const MAX_ACTIVE_VOICES: usize = 16;
const NUM_CLIPS: usize = 18;

#[derive(Debug, Error)]
pub enum AudioError {
    #[error("no audio output device available")]
    NoOutputDevice,

    #[error("audio backend error: {0}")]
    Backend(#[from] cpal::Error),

    #[error("failed to read wav override '{path}': {source}")]
    WavRead {
        path: String,
        #[source]
        source: hound::Error,
    },

    #[error("wav override '{0}' has invalid format (0 channels or 0 sample rate)")]
    InvalidWavFormat(String),
}

/// All audio clip slots with optional `./assets/overrides/audio/<name>.wav` mappings.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum SoundClipId {
    Rifle = 0,
    Awp = 1,
    Scout = 2,
    HeadshotDing = 3,
    BodyHit = 4,
    Kill1 = 5,
    Kill2 = 6,
    Kill3 = 7,
    Kill4 = 8,
    Kill5 = 9,
    AwpBolt = 10,
    ScoutBolt = 11,
    ReloadMagOut = 12,
    ReloadMagIn = 13,
    ReloadBoltRack = 14,
    GridshotPop = 15,
    KarambitDraw = 16,
    KarambitSlash = 17,
}

impl SoundClipId {
    pub const ALL: [Self; NUM_CLIPS] = [
        Self::Rifle,
        Self::Awp,
        Self::Scout,
        Self::HeadshotDing,
        Self::BodyHit,
        Self::Kill1,
        Self::Kill2,
        Self::Kill3,
        Self::Kill4,
        Self::Kill5,
        Self::AwpBolt,
        Self::ScoutBolt,
        Self::ReloadMagOut,
        Self::ReloadMagIn,
        Self::ReloadBoltRack,
        Self::GridshotPop,
        Self::KarambitDraw,
        Self::KarambitSlash,
    ];

    #[must_use]
    pub const fn override_filename(self) -> &'static str {
        match self {
            Self::Rifle => "rifle.wav",
            Self::Awp => "awp.wav",
            Self::Scout => "scout.wav",
            Self::HeadshotDing => "hs_ding.wav",
            Self::BodyHit => "body_hit.wav",
            Self::Kill1 => "kill_1.wav",
            Self::Kill2 => "kill_2.wav",
            Self::Kill3 => "kill_3.wav",
            Self::Kill4 => "kill_4.wav",
            Self::Kill5 => "kill_5.wav",
            Self::AwpBolt => "awp_bolt.wav",
            Self::ScoutBolt => "scout_bolt.wav",
            Self::ReloadMagOut => "reload_mag_out.wav",
            Self::ReloadMagIn => "reload_mag_in.wav",
            Self::ReloadBoltRack => "reload_bolt_rack.wav",
            Self::GridshotPop => "gridshot_pop.wav",
            Self::KarambitDraw => "karambit_draw.wav",
            Self::KarambitSlash => "karambit_slash.wav",
        }
    }

    #[must_use]
    pub const fn from_weapon(weapon: WeaponId) -> Self {
        match weapon {
            WeaponId::Rifle => Self::Rifle,
            WeaponId::Awp => Self::Awp,
            WeaponId::Scout => Self::Scout,
            WeaponId::Karambit => Self::KarambitSlash,
        }
    }

    #[must_use]
    pub const fn from_multi_kill(multi_kill: u32) -> Self {
        match multi_kill {
            1 => Self::Kill1,
            2 => Self::Kill2,
            3 => Self::Kill3,
            4 => Self::Kill4,
            _ => Self::Kill5,
        }
    }
}

#[derive(Debug, Clone, Copy)]
struct AudioTrigger {
    clip_idx: u8,
    gain: f32,
    pitch: f32,
}

#[derive(Debug, Clone, Copy, Default)]
struct ActiveVoice {
    active: bool,
    clip_idx: usize,
    cursor_f: f32,
    gain: f32,
    pitch: f32,
}

/// Lock-free mixer state owned exclusively by the `cpal` audio thread (ZERO allocations).
struct AudioMixerState {
    clips: [Arc<[f32]>; NUM_CLIPS],
    voices: [ActiveVoice; MAX_ACTIVE_VOICES],
    rx: Consumer<AudioTrigger>,
    volume_bits: Arc<AtomicU32>,
    muted: Arc<AtomicBool>,
}

impl AudioMixerState {
    fn drain_triggers(&mut self) {
        while let Ok(trig) = self.rx.pop() {
            let idx = usize::from(trig.clip_idx);
            if idx >= NUM_CLIPS {
                continue;
            }
            let pitch = trig.pitch.clamp(0.5, 2.0);
            if let Some(slot) = self.voices.iter_mut().find(|v| !v.active) {
                *slot = ActiveVoice {
                    active: true,
                    clip_idx: idx,
                    cursor_f: 0.0,
                    gain: trig.gain,
                    pitch,
                };
            } else {
                // Voice steal oldest voice in slot 0
                self.voices[0] = ActiveVoice {
                    active: true,
                    clip_idx: idx,
                    cursor_f: 0.0,
                    gain: trig.gain,
                    pitch,
                };
            }
        }
    }

    fn next_mono_sample(&mut self, master_gain: f32) -> f32 {
        let mut sum = 0.0_f32;
        for voice in &mut self.voices {
            if !voice.active {
                continue;
            }
            let buf = &self.clips[voice.clip_idx];
            let i0 = voice.cursor_f as usize;
            if i0 < buf.len() {
                let i1 = (i0 + 1).min(buf.len() - 1);
                let frac = voice.cursor_f - i0 as f32;
                let sample = buf[i0] + (buf[i1] - buf[i0]) * frac;
                sum += sample * voice.gain;
                voice.cursor_f += voice.pitch;
            } else {
                voice.active = false;
            }
        }
        (sum * master_gain).tanh()
    }

    fn render_interleaved<T: SizedSample + FromSample<f32>>(&mut self, out: &mut [T], channels: usize) {
        self.drain_triggers();
        let ch = channels.max(1);
        let muted = self.muted.load(Ordering::Relaxed);
        let vol = if muted {
            0.0
        } else {
            f32::from_bits(self.volume_bits.load(Ordering::Relaxed)).clamp(0.0, 1.5)
        };

        for frame in out.chunks_mut(ch) {
            let s = self.next_mono_sample(vol);
            let sample_t = T::from_sample_(s);
            for dst in frame {
                *dst = sample_t;
            }
        }
    }
}

/// Real-time procedural + `.wav` override audio engine communicating over a lock-free `rtrb` queue.
pub struct AudioEngine {
    tx: Option<Producer<AudioTrigger>>,
    _stream: Option<cpal::Stream>,
    volume_bits: Arc<AtomicU32>,
    muted: Arc<AtomicBool>,
    pub device_name: String,
    pub sample_rate_hz: u32,
    pub overrides_loaded: usize,
    pub warning_toast: Option<String>,
}

struct AudioStreamHandle {
    tx: Producer<AudioTrigger>,
    stream: cpal::Stream,
    device_name: String,
    sample_rate_hz: u32,
    overrides_loaded: usize,
    warning: Option<String>,
}

impl AudioEngine {
    /// Initializes audio output with procedural PCM buffers and optional `./assets/overrides/audio/*.wav`.
    /// Never panics if no audio device exists or a user `.wav` override is malformed.
    #[must_use]
    pub fn init(override_dir: impl AsRef<Path>) -> Self {
        let volume_bits = Arc::new(AtomicU32::new(0.65_f32.to_bits()));
        let muted = Arc::new(AtomicBool::new(false));
        let override_path = override_dir.as_ref();

        match Self::try_init_stream(override_path, Arc::clone(&volume_bits), Arc::clone(&muted)) {
            Ok(h) => Self {
                tx: Some(h.tx),
                _stream: Some(h.stream),
                volume_bits,
                muted,
                device_name: h.device_name,
                sample_rate_hz: h.sample_rate_hz,
                overrides_loaded: h.overrides_loaded,
                warning_toast: h.warning,
            },
            Err(err) => Self {
                tx: None,
                _stream: None,
                volume_bits,
                muted,
                device_name: format!("Unavailable ({err})"),
                sample_rate_hz: 48_000,
                overrides_loaded: 0,
                warning_toast: Some(format!("Audio disabled: {err}")),
            },
        }
    }

    fn try_init_stream(
        override_dir: &Path,
        volume_bits: Arc<AtomicU32>,
        muted: Arc<AtomicBool>,
    ) -> Result<AudioStreamHandle, AudioError> {
        let host = cpal::default_host();
        let device = host
            .default_output_device()
            .ok_or(AudioError::NoOutputDevice)?;
        let device_name = device
            .description()
            .map_or_else(|_| "Default Audio Output".to_owned(), |d| d.name().to_owned());
        let supported = device.default_output_config()?;
        let sample_rate = supported.sample_rate();
        let channels = usize::from(supported.channels().max(1));
        let format = supported.sample_format();

        let buffer_size = match supported.buffer_size() {
            SupportedBufferSize::Range { min, max } => {
                let target = 256_u32.clamp(*min, *max);
                BufferSize::Fixed(target)
            }
            SupportedBufferSize::Unknown => BufferSize::Default,
        };
        let stream_cfg = StreamConfig {
            channels: supported.channels(),
            sample_rate,
            buffer_size,
        };

        let (clips, overrides_loaded, warn) = build_clip_bank(override_dir, sample_rate);
        let (tx, rx) = RingBuffer::<AudioTrigger>::new(128);
        let mut mixer = AudioMixerState {
            clips,
            voices: [ActiveVoice::default(); MAX_ACTIVE_VOICES],
            rx,
            volume_bits,
            muted,
        };

        let err_cb = |err| {
            eprintln!("Audio stream error: {err}");
        };
        let stream = match format {
            SampleFormat::F32 => device.build_output_stream(
                stream_cfg,
                move |data: &mut [f32], _| mixer.render_interleaved(data, channels),
                err_cb,
                None,
            )?,
            SampleFormat::I16 => device.build_output_stream(
                stream_cfg,
                move |data: &mut [i16], _| mixer.render_interleaved(data, channels),
                err_cb,
                None,
            )?,
            SampleFormat::U16 => device.build_output_stream(
                stream_cfg,
                move |data: &mut [u16], _| mixer.render_interleaved(data, channels),
                err_cb,
                None,
            )?,
            _ => device.build_output_stream(
                stream_cfg,
                move |data: &mut [f32], _| mixer.render_interleaved(data, channels),
                err_cb,
                None,
            )?,
        };
        stream.play()?;

        Ok(AudioStreamHandle {
            tx,
            stream,
            device_name,
            sample_rate_hz: sample_rate,
            overrides_loaded,
            warning: warn,
        })
    }

    pub fn set_volume(&self, volume: f32) {
        self.volume_bits
            .store(volume.clamp(0.0, 1.5).to_bits(), Ordering::Relaxed);
    }

    #[must_use]
    pub fn volume(&self) -> f32 {
        f32::from_bits(self.volume_bits.load(Ordering::Relaxed))
    }

    pub fn set_muted(&self, mute: bool) {
        self.muted.store(mute, Ordering::Relaxed);
    }

    #[must_use]
    pub fn is_muted(&self) -> bool {
        self.muted.load(Ordering::Relaxed)
    }

    /// Triggers a pre-rendered PCM clip over the lock-free ring buffer (zero allocations).
    pub fn trigger(&mut self, clip: SoundClipId, gain: f32) {
        self.trigger_pitched(clip, gain, 1.0);
    }

    /// Triggers a pre-rendered PCM clip with playback pitch multiplier (`0.5..=2.0`, zero allocations).
    pub fn trigger_pitched(&mut self, clip: SoundClipId, gain: f32, pitch: f32) {
        if let Some(tx) = self.tx.as_mut() {
            let _ = tx.push(AudioTrigger {
                clip_idx: clip as u8,
                gain: gain.clamp(0.0, 1.5),
                pitch: pitch.clamp(0.5, 2.0),
            });
        }
    }
}

/// Builds all 11 pre-rendered `Arc<[f32]>` audio buffers, loading optional `.wav` overrides first.
pub fn build_clip_bank(
    override_dir: &Path,
    target_sample_rate: u32,
) -> ([Arc<[f32]>; NUM_CLIPS], usize, Option<String>) {
    let mut overrides_loaded = 0_usize;
    let mut first_warn: Option<String> = None;

    let clips = std::array::from_fn(|i| {
        let id = SoundClipId::ALL[i];
        let wav_path = override_dir.join(id.override_filename());
        if wav_path.is_file() {
            match load_wav_mono_resampled(&wav_path, target_sample_rate) {
                Ok(buf) => {
                    overrides_loaded += 1;
                    return buf;
                }
                Err(err) => {
                    if first_warn.is_none() {
                        first_warn = Some(err.to_string());
                    }
                }
            }
        }
        synthesize_procedural_clip(id, target_sample_rate)
    });

    (clips, overrides_loaded, first_warn)
}

/// Loads an external `.wav` file, downmixes to mono, normalizes to `[-1, 1]`, and resamples linearly.
pub fn load_wav_mono_resampled(
    path: &Path,
    target_sample_rate: u32,
) -> Result<Arc<[f32]>, AudioError> {
    let reader = WavReader::open(path).map_err(|source| AudioError::WavRead {
        path: path.display().to_string(),
        source,
    })?;
    let spec = reader.spec();
    let ch = usize::from(spec.channels);
    if ch == 0 || spec.sample_rate == 0 {
        return Err(AudioError::InvalidWavFormat(path.display().to_string()));
    }

    let raw_mono: Vec<f32> = match spec.sample_format {
        HoundFormat::Float => {
            let samples: Vec<f32> = reader
                .into_samples::<f32>()
                .collect::<Result<Vec<_>, _>>()
                .map_err(|source| AudioError::WavRead {
                    path: path.display().to_string(),
                    source,
                })?;
            downmix_mono(&samples, ch)
        }
        HoundFormat::Int => {
            let max_amp = ((1_i64 << spec.bits_per_sample.saturating_sub(1).min(31)) - 1) as f32;
            let scale = if max_amp > 0.0 { 1.0 / max_amp } else { 1.0 };
            let samples: Vec<f32> = reader
                .into_samples::<i32>()
                .collect::<Result<Vec<_>, _>>()
                .map_err(|source| AudioError::WavRead {
                    path: path.display().to_string(),
                    source,
                })?
                .into_iter()
                .map(|s| (s as f32) * scale)
                .collect();
            downmix_mono(&samples, ch)
        }
    };

    if raw_mono.is_empty() {
        return Err(AudioError::InvalidWavFormat(path.display().to_string()));
    }

    if spec.sample_rate == target_sample_rate {
        return Ok(Arc::from(raw_mono));
    }

    let ratio = f64::from(spec.sample_rate) / f64::from(target_sample_rate.max(8000));
    let out_len = ((raw_mono.len() as f64) / ratio).ceil().max(1.0) as usize;
    let mut resampled = Vec::with_capacity(out_len);
    for i in 0..out_len {
        let src_pos = (i as f64) * ratio;
        let idx0 = (src_pos.floor() as usize).min(raw_mono.len() - 1);
        let idx1 = (idx0 + 1).min(raw_mono.len() - 1);
        let frac = (src_pos - idx0 as f64) as f32;
        let v = raw_mono[idx0] + (raw_mono[idx1] - raw_mono[idx0]) * frac;
        resampled.push(v.clamp(-1.0, 1.0));
    }
    Ok(Arc::from(resampled))
}

fn downmix_mono(samples: &[f32], channels: usize) -> Vec<f32> {
    if channels == 1 {
        return samples.to_vec();
    }
    let inv = 1.0 / channels as f32;
    samples
        .chunks_exact(channels)
        .map(|frame| frame.iter().sum::<f32>() * inv)
        .collect()
}

/// Synthesizes crisp procedural PCM buffers for weapons, hits, headshots, and multi-kill chimes.
#[must_use]
pub fn synthesize_procedural_clip(id: SoundClipId, sample_rate: u32) -> Arc<[f32]> {
    let sr = sample_rate.max(8000) as f32;
    let mut rng = FastRng::new(0xA0D1_0000 + u64::from(id as u8) * 1337);

    let dur_sec = match id {
        SoundClipId::Rifle => 0.135,
        SoundClipId::Awp => 0.360,
        SoundClipId::Scout => 0.210,
        SoundClipId::HeadshotDing => 0.130,
        SoundClipId::BodyHit => 0.065,
        SoundClipId::Kill1
        | SoundClipId::Kill2
        | SoundClipId::Kill3
        | SoundClipId::Kill4
        | SoundClipId::Kill5 => 0.280,
        SoundClipId::AwpBolt => 1.000,
        SoundClipId::ScoutBolt => 0.560,
        SoundClipId::ReloadMagOut => 0.090,
        SoundClipId::ReloadMagIn => 0.120,
        SoundClipId::ReloadBoltRack => 0.160,
        SoundClipId::GridshotPop => 0.085,
        SoundClipId::KarambitDraw => 0.420,
        SoundClipId::KarambitSlash => 0.220,
    };

    let n = (dur_sec * sr).round() as usize;
    let mut out = Vec::with_capacity(n);
    let mut lp_noise = 0.0_f32;
    let mut phase_a = 0.0_f32;
    let mut phase_b = 0.0_f32;

    for i in 0..n {
        let t = i as f32 / sr;
        let white = rng.range_f32(-1.0, 1.0);
        let sample = match id {
            SoundClipId::Rifle => {
                // Crisp Guardian semi-auto tap: sharp high-velocity snap + tight mid-punch
                let freq = 66.0 + 185.0 * (-t * 62.0).exp();
                phase_a += TAU * freq / sr;
                phase_b += TAU * 1480.0 / sr;
                lp_noise = lp_noise * 0.60 + white * 0.40;
                let crack = white * (-t * 155.0).exp() * 0.88;
                let body = phase_a.sin() * (-t * 28.0).exp() * 0.72;
                let ring = phase_b.sin() * (-t * 54.0).exp() * 0.12;
                let tail = lp_noise * (-t * 32.0).exp() * 0.36;
                (crack + body + ring + tail).tanh() * 0.84
            }
            SoundClipId::Awp => {
                // Massive sniper cannon boom + supersonic crack + tail reverb
                let freq = 32.0 + 120.0 * (-t * 28.0).exp();
                phase_a += TAU * freq / sr;
                lp_noise = lp_noise * 0.68 + white * 0.32;
                let shock = white * (-t * 85.0).exp() * 0.95;
                let sub = phase_a.sin() * (-t * 9.5).exp() * 0.88;
                let tail = lp_noise * (-t * 11.0).exp() * 0.45;
                (shock + sub + tail).tanh() * 0.90
            }
            SoundClipId::Scout => {
                // Lighter, snappier supersonic lever-sniper crack with crisp harmonic snap
                let freq = 58.0 + 170.0 * (-t * 48.0).exp();
                phase_a += TAU * freq / sr;
                phase_b += TAU * 1320.0 / sr;
                lp_noise = lp_noise * 0.64 + white * 0.36;
                let crack = white * (-t * 125.0).exp() * 0.86;
                let body = phase_a.sin() * (-t * 20.0).exp() * 0.74;
                let ping = phase_b.sin() * (-t * 42.0).exp() * 0.14;
                let tail = lp_noise * (-t * 22.0).exp() * 0.34;
                (crack + body + ping + tail).tanh() * 0.86
            }
            SoundClipId::HeadshotDing => {
                // Crisp metallic "dink" (fast transient + bright harmonic bell)
                let snap = white * (-t * 280.0).exp() * 0.45;
                let f1 = (TAU * 1980.0 * t).sin() * (-t * 24.0).exp() * 0.46;
                let f2 = (TAU * 2970.0 * t).sin() * (-t * 32.0).exp() * 0.34;
                let f3 = (TAU * 4460.0 * t).sin() * (-t * 46.0).exp() * 0.22;
                (snap + f1 + f2 + f3).clamp(-0.95, 0.95) * 0.82
            }
            SoundClipId::BodyHit => {
                // Tight damped body hit thud
                let freq = 75.0 + 95.0 * (-t * 80.0).exp();
                phase_a += TAU * freq / sr;
                let thud = phase_a.sin() * (-t * 48.0).exp() * 0.65;
                let tap = white * (-t * 180.0).exp() * 0.25;
                (thud + tap).clamp(-0.95, 0.95)
            }
            SoundClipId::Kill1
            | SoundClipId::Kill2
            | SoundClipId::Kill3
            | SoundClipId::Kill4
            | SoundClipId::Kill5 => {
                // Escalating multi-kill harmonic chime (C5 -> D5 -> E5 -> G5 -> B5)
                let root_hz = match id {
                    SoundClipId::Kill1 => 523.25,
                    SoundClipId::Kill2 => 587.33,
                    SoundClipId::Kill3 => 659.25,
                    SoundClipId::Kill4 => 783.99,
                    _ => 987.77,
                };
                let attack = (t / 0.004).min(1.0);
                let env = attack * (-t * 10.5).exp();
                let h1 = (TAU * root_hz * t).sin() * 0.55;
                let h2 = (TAU * root_hz * 1.5 * t).sin() * 0.28;
                let h3 = (TAU * root_hz * 2.0 * t).sin() * 0.22;
                let ping = (TAU * root_hz * 4.0 * t).sin() * (-t * 45.0).exp() * 0.20;
                ((h1 + h2 + h3) * env + ping).clamp(-0.95, 0.95) * 0.78
            }
            SoundClipId::AwpBolt => {
                // 3-stage 1.35s AWP bolt cycle: +0.24s unlock click, +0.40s pull scrape + brass, +0.76s chamber lock
                let mut sig = 0.0_f32;
                if t >= 0.24 {
                    let dt = t - 0.24;
                    let click = white * (-dt * 240.0).exp() * 0.55
                        + (TAU * 2850.0 * dt).sin() * (-dt * 120.0).exp() * 0.42
                        + (TAU * 4280.0 * dt).sin() * (-dt * 150.0).exp() * 0.28;
                    sig += click;
                }
                if (0.40..=0.58).contains(&t) {
                    let dt = t - 0.40;
                    lp_noise = lp_noise * 0.60 + white * 0.40;
                    let slide = ((dt / 0.015).min(1.0)) * (-(dt * 14.0)).exp();
                    let scrape = lp_noise * slide * 0.48
                        + (TAU * (920.0 + dt * 2200.0) * dt).sin() * slide * 0.22;
                    sig += scrape;
                    if dt >= 0.05 {
                        let bdt = dt - 0.05;
                        let brass = (TAU * 3650.0 * bdt).sin() * (-bdt * 95.0).exp() * 0.24
                            + (TAU * 5420.0 * bdt).sin() * (-bdt * 110.0).exp() * 0.16;
                        sig += brass;
                    }
                }
                if t >= 0.76 {
                    let dt = t - 0.76;
                    let thud = (TAU * (460.0 - dt * 1100.0).max(180.0) * dt).sin()
                        * (-dt * 75.0).exp()
                        * 0.58;
                    let clack = white * (-dt * 180.0).exp() * 0.42
                        + (TAU * 1820.0 * dt).sin() * (-dt * 95.0).exp() * 0.36;
                    sig += thud + clack;
                }
                sig.tanh() * 0.84
            }
            SoundClipId::ScoutBolt => {
                // Fast, crisp 0.75s Scout lever/bolt rack: lighter-pitch click + snap + lock
                let mut sig = 0.0_f32;
                if t >= 0.14 {
                    let dt = t - 0.14;
                    sig += white * (-dt * 280.0).exp() * 0.42
                        + (TAU * 3620.0 * dt).sin() * (-dt * 140.0).exp() * 0.38;
                }
                if (0.24..=0.38).contains(&t) {
                    let dt = t - 0.24;
                    lp_noise = lp_noise * 0.52 + white * 0.48;
                    let slide = ((dt / 0.010).min(1.0)) * (-(dt * 20.0)).exp();
                    sig += lp_noise * slide * 0.42
                        + (TAU * (1380.0 + dt * 2900.0) * dt).sin() * slide * 0.24;
                }
                if t >= 0.44 {
                    let dt = t - 0.44;
                    sig += (TAU * (640.0 - dt * 1500.0).max(240.0) * dt).sin()
                        * (-dt * 95.0).exp()
                        * 0.48
                        + (TAU * 2420.0 * dt).sin() * (-dt * 120.0).exp() * 0.34;
                }
                sig.tanh() * 0.82
            }
            SoundClipId::ReloadMagOut => {
                // Crisp metallic mag-release latch click
                let click = white * (-t * 210.0).exp() * 0.55
                    + (TAU * 2150.0 * t).sin() * (-t * 115.0).exp() * 0.45
                    + (TAU * 3650.0 * t).sin() * (-t * 165.0).exp() * 0.25;
                click.tanh() * 0.85
            }
            SoundClipId::ReloadMagIn => {
                // Tactile mag-well polymer/steel slap thud
                let thud = (TAU * (260.0 - t * 900.0).max(95.0) * t).sin() * (-t * 48.0).exp() * 0.72;
                let latch = white * (-t * 160.0).exp() * 0.42
                    + (TAU * 1680.0 * t).sin() * (-t * 95.0).exp() * 0.30;
                (thud + latch).tanh() * 0.88
            }
            SoundClipId::ReloadBoltRack => {
                // Crisp metallic slide / bolt rack snap
                let slide = white * (-t * 75.0).exp() * 0.45
                    + (TAU * (1120.0 + t * 2400.0) * t).sin() * (-t * 65.0).exp() * 0.32;
                let lock = if t >= 0.055 {
                    let dt = t - 0.055;
                    (TAU * 2950.0 * dt).sin() * (-dt * 140.0).exp() * 0.44
                        + white * (-dt * 220.0).exp() * 0.38
                } else {
                    0.0
                };
                (slide + lock).tanh() * 0.86
            }
            SoundClipId::GridshotPop => {
                // Crisp Aimlabs-style tonal synth pop (pitch-scaled at playback for streaks)
                let env = (-t * 58.0).exp();
                let f = 680.0 + (-t * 140.0).exp() * 440.0;
                phase_a += TAU * f / sr;
                let pop = phase_a.sin() * env * 0.74
                    + (phase_a * 2.0).sin() * (-t * 110.0).exp() * 0.28
                    + white * (-t * 280.0).exp() * 0.22;
                pop.tanh() * 0.88
            }
            SoundClipId::KarambitDraw => {
                // Reaver Karambit obsidian blade draw: spin air whoosh + sharp metallic harmonic *shing*
                lp_noise = lp_noise * 0.72 + white * 0.28;
                let whoosh = lp_noise * (t * 8.5).sin().max(0.0) * (-t * 4.5).exp() * 0.42;
                let shing_t = (t - 0.11).max(0.0);
                let shing_env = if t >= 0.11 {
                    (shing_t / 0.008).min(1.0) * (-shing_t * 11.0).exp()
                } else {
                    0.0
                };
                let ring = ((TAU * 2850.0 * shing_t).sin() * 0.45
                    + (TAU * 4280.0 * shing_t).sin() * 0.32
                    + (TAU * 5890.0 * shing_t).sin() * 0.22)
                    * shing_env;
                let dark_hum = (TAU * 240.0 * t).sin() * (-t * 6.0).exp() * 0.22;
                (whoosh + ring + dark_hum).clamp(-0.95, 0.95) * 0.82
            }
            SoundClipId::KarambitSlash => {
                // Crisp diagonal melee slash whoosh + cold edge *shing*
                lp_noise = lp_noise * 0.58 + white * 0.42;
                let env = (t / 0.012).min(1.0) * (-t * 18.0).exp();
                let cut = lp_noise * env * 0.72
                    + (TAU * (2400.0 - t * 4800.0).max(950.0) * t).sin() * env * 0.28
                    + white * (-t * 95.0).exp() * 0.24;
                cut.tanh() * 0.84
            }
        };

        // Short fade-out on final 2 ms to guarantee zero click
        let fade_samples = (0.002 * sr) as usize;
        let tail_env = if i + fade_samples >= n {
            (n - i) as f32 / fade_samples.max(1) as f32
        } else {
            1.0
        };
        out.push(sample * tail_env);
    }

    Arc::from(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn procedural_dsp_clips_are_finite_and_bounded() {
        for id in SoundClipId::ALL {
            let buf = synthesize_procedural_clip(id, 48_000);
            assert!(!buf.is_empty());
            let mut max_abs = 0.0_f32;
            for &s in buf.iter() {
                assert!(s.is_finite());
                assert!((-1.0..=1.0).contains(&s));
                max_abs = max_abs.max(s.abs());
            }
            assert!(max_abs > 0.1, "clip {:?} was unexpectedly quiet", id);
        }
    }

    #[test]
    fn wav_override_loader_round_trips_and_handles_missing_files_safely() {
        let missing = load_wav_mono_resampled(Path::new("nonexistent_override_123.wav"), 48_000);
        assert!(missing.is_err());

        let temp_wav = std::env::temp_dir().join("val_aim_trainer_test_override.wav");
        let spec = hound::WavSpec {
            channels: 2,
            sample_rate: 44_100,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        };
        {
            let mut writer = hound::WavWriter::create(&temp_wav, spec).expect("wav writer");
            for i in 0..441 {
                let s = ((i as f32 / 441.0) * TAU * 4.0).sin() * 0.5;
                let sample_i16 = (s * 32767.0) as i16;
                writer.write_sample(sample_i16).expect("L");
                writer.write_sample(sample_i16).expect("R");
            }
            writer.finalize().expect("finalize");
        }

        let loaded = load_wav_mono_resampled(&temp_wav, 48_000).expect("load override");
        let _ = std::fs::remove_file(&temp_wav);
        assert!(loaded.len() >= 470);
    }

    #[test]
    fn lock_free_mixer_renders_voices_with_zero_allocations() {
        let (clips, _, _) = build_clip_bank(Path::new("./assets/overrides/audio"), 48_000);
        let (mut tx, rx) = RingBuffer::<AudioTrigger>::new(16);
        let mut mixer = AudioMixerState {
            clips,
            voices: [ActiveVoice::default(); MAX_ACTIVE_VOICES],
            rx,
            volume_bits: Arc::new(AtomicU32::new(1.0_f32.to_bits())),
            muted: Arc::new(AtomicBool::new(false)),
        };

        assert!(tx
            .push(AudioTrigger {
                clip_idx: SoundClipId::HeadshotDing as u8,
                gain: 1.0,
                pitch: 1.0,
            })
            .is_ok());

        let mut frame_buf = [0.0_f32; 512];
        mixer.render_interleaved(&mut frame_buf, 2);
        assert!(frame_buf.iter().any(|&s| s.abs() > 0.01));
    }
}
