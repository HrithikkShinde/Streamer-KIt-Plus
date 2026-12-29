#[cfg(not(target_os = "linux"))]
use cpal::traits::StreamTrait;
use cpal::traits::{DeviceTrait, HostTrait};
#[cfg(not(target_os = "linux"))]
use cpal::SampleFormat;
use deep_filter_rt::tract::{DfParams, DfTract, RuntimeParams};
use hush_vani::{Hush, HushStream};
use ndarray::Array2;
use nnnoiseless::{DenoiseState, FRAME_SIZE};
use once_cell::sync::Lazy;
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::f32::consts::PI;
use std::path::PathBuf;
use std::sync::{
    atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering},
    Arc, Condvar, Mutex,
};

const DSP_SAMPLE_RATE: f32 = 48000.0;
const LOOKAHEAD_SAMPLES: usize = 96; // 2.0 ms @ 48 kHz (tight ultra-low latency!)
const LIMITER_LOOKAHEAD: usize = 48; // 1.0 ms @ 48 kHz

// Voice Gate & Onset Responsiveness Constants (10 ms frame cadence @ 48 kHz)
const SPEECH_HOLD_FRAMES: u32 = 16; // 160 ms phrase bridge (bridges 140 ms inter-word gaps without lingering tail)
const GATE_OPEN_VAD_THRESHOLD: f32 = 0.30;
const GATE_OPEN_PRIM_THRESHOLD: f32 = 0.34;
const GATE_STRONG_ONSET_VAD: f32 = 0.55;
const GATE_STRONG_ONSET_PRIM: f32 = 0.50;
const GATE_HOLD_VAD_THRESHOLD: f32 = 0.25;
const GATE_HOLD_PRIM_THRESHOLD: f32 = 0.28;
const GATE_FRICATIVE_LSNR_DB: f32 = 6.0; // Requires strong close-mic SNR; never re-triggers on quiet room decay
const GATE_ATTACK_SEC: f32 = 0.0015; // 1.5 ms click-free attack (matches 2 ms lookahead)
const GATE_RELEASE_SEC: f32 = 0.022; // 22 ms crisp broadcast release (~65 ms to -26 dB)
const GATE_CLOSED_FLOOR_GAIN: f32 = 0.0006; // ~-64 dB floor when gated closed
const NOISE_FLOOR_MIN_RMS: f32 = 0.00005;
const NOISE_FLOOR_MAX_RMS: f32 = 0.008; // Cap at -42 dBFS so voice tails/room noise never poison auto-threshold
const BURST_ENV_DECAY: f32 = 0.996; // ~2.5-5 s smooth recovery so transient WASAPI pull spikes don't collapse cushion
const BURST_ENV_SMOOTH: f32 = 1.0 - BURST_ENV_DECAY;

#[cfg(windows)]
fn boost_realtime_audio_thread() {
    use windows::Win32::System::Threading::{
        GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_HIGHEST,
    };
    unsafe {
        let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_HIGHEST);
    }
}

#[cfg(target_os = "linux")]
mod pulse_simple {
    use std::ffi::{c_char, c_int, c_void, CString};

    const PA_SAMPLE_FLOAT32LE: i32 = 5;
    const PA_STREAM_PLAYBACK: i32 = 1;
    const PA_STREAM_RECORD: i32 = 2;

    #[repr(C)]
    struct PaSampleSpec {
        format: i32,
        rate: u32,
        channels: u8,
    }

    #[repr(C)]
    struct PaBufferAttr {
        maxlength: u32,
        tlength: u32,
        prebuf: u32,
        minreq: u32,
        fragsize: u32,
    }

    #[repr(C)]
    struct PaSimple {
        _private: [u8; 0],
    }

    #[link(name = "pulse-simple")]
    extern "C" {
        fn pa_simple_new(
            server: *const c_char,
            name: *const c_char,
            dir: i32,
            dev: *const c_char,
            stream_name: *const c_char,
            ss: *const PaSampleSpec,
            map: *const c_void,
            attr: *const PaBufferAttr,
            error: *mut c_int,
        ) -> *mut PaSimple;
        fn pa_simple_read(
            s: *mut PaSimple,
            data: *mut c_void,
            bytes: usize,
            error: *mut c_int,
        ) -> c_int;
        fn pa_simple_write(
            s: *mut PaSimple,
            data: *const c_void,
            bytes: usize,
            error: *mut c_int,
        ) -> c_int;
        fn pa_simple_free(s: *mut PaSimple);
        fn pa_simple_get_latency(s: *mut PaSimple, error: *mut c_int) -> u64;
        fn pa_simple_flush(s: *mut PaSimple, error: *mut c_int) -> c_int;
    }

    pub struct PulseSimpleStream {
        raw: *mut PaSimple,
    }

    // SAFETY: PaSimple handle is owned exclusively by one audio worker thread.
    unsafe impl Send for PulseSimpleStream {}

    impl Drop for PulseSimpleStream {
        fn drop(&mut self) {
            if !self.raw.is_null() {
                unsafe {
                    pa_simple_free(self.raw);
                }
                self.raw = std::ptr::null_mut();
            }
        }
    }

    impl PulseSimpleStream {
        pub fn open_record(
            device: Option<&str>,
            rate: u32,
            channels: u8,
            frag_frames: u32,
        ) -> Result<Self, String> {
            // Capture fragsize must floor at PipeWire's native 1024-sample quantum
            // (21.3 ms @ 48 kHz). A smaller value (e.g. 480 frames / 10 ms)
            // micro-underruns continuously against the 1024-sample quantum and
            // produces static, while u32::MAX stalls pipewire-pulse at QUANT = 0 /
            // RATE = 0 and kills capture entirely (033 live pw-top diagnosis).
            let frag_bytes = super::linux_record_frag_bytes(frag_frames, channels);
            let app = CString::new("Streamer Kit").map_err(|e| e.to_string())?;
            let stream = CString::new("AI Mic Input").map_err(|e| e.to_string())?;
            let dev_c = match device.map(str::trim).filter(|s| !s.is_empty()) {
                Some(d) => Some(CString::new(d).map_err(|e| e.to_string())?),
                None => None,
            };
            let ss = PaSampleSpec {
                format: PA_SAMPLE_FLOAT32LE,
                rate,
                channels,
            };
            let attr = PaBufferAttr {
                // 038: hard cap at 2x the quantum fragsize (~42.6 ms @ 48 kHz mono)
                // instead of u32::MAX, so PipeWire can never buffer the DSP model-load
                // window (~0.7-0.8 s) of stale mic audio before the first read.
                maxlength: super::linux_record_max_bytes(frag_frames, channels),
                tlength: u32::MAX,
                prebuf: u32::MAX,
                minreq: u32::MAX,
                fragsize: frag_bytes,
            };
            let mut err: c_int = 0;
            let raw = unsafe {
                pa_simple_new(
                    std::ptr::null(),
                    app.as_ptr(),
                    PA_STREAM_RECORD,
                    dev_c.as_ref().map_or(std::ptr::null(), |c| c.as_ptr()),
                    stream.as_ptr(),
                    &ss,
                    std::ptr::null(),
                    &attr,
                    &mut err,
                )
            };
            if raw.is_null() {
                return Err(format!("Failed to open PipeWire/PulseAudio mic input (code {err})"));
            }
            Ok(Self { raw })
        }

        pub fn open_playback(
            device: Option<&str>,
            rate: u32,
            channels: u8,
            target_frames: u32,
        ) -> Result<Self, String> {
            let app = CString::new("Streamer Kit").map_err(|e| e.to_string())?;
            let stream = CString::new("AI Mic Virtual Output").map_err(|e| e.to_string())?;
            let dev_c = match device.map(str::trim).filter(|s| !s.is_empty()) {
                Some(d) => Some(CString::new(d).map_err(|e| e.to_string())?),
                None => None,
            };
            let ss = PaSampleSpec {
                format: PA_SAMPLE_FLOAT32LE,
                rate,
                channels,
            };
            // PipeWire's default quantum is 1024 samples (~21.3 ms @ 48 kHz); requesting a
            // smaller target buffer stalls/prebuf-retriggers mid-speech (audible 47 Hz buzz).
            // Enforce a 2400-frame (~50 ms) floor (035) for extra headroom against CPU/USB
            // jitter and hardware-vs-software clock drift, never prebuffer-stall, and ask
            // for refills in 10 ms chunks (FRAME_SIZE samples) so writes stay responsive.
            let safe_frames = target_frames.max(2400);
            let tlen_bytes = safe_frames.saturating_mul(channels as u32).saturating_mul(4);
            // Hard cap at ~2x the target buffer (~100 ms @ 48 kHz, 037): with the
            // old `u32::MAX` and unreported (0 usec) latency telemetry the drift
            // loop could pad silence until the server queued ~800 ms of audio
            // (0.8 s voice delay). PipeWire can now physically never exceed ~100 ms.
            let max_bytes = safe_frames
                .saturating_mul(2)
                .saturating_mul(channels as u32)
                .saturating_mul(4);
            let attr = PaBufferAttr {
                maxlength: max_bytes,
                tlength: tlen_bytes,
                prebuf: 0,
                minreq: (nnnoiseless::FRAME_SIZE as u32)
                    .saturating_mul(channels as u32)
                    .saturating_mul(4),
                fragsize: u32::MAX,
            };
            let mut err: c_int = 0;
            let raw = unsafe {
                pa_simple_new(
                    std::ptr::null(),
                    app.as_ptr(),
                    PA_STREAM_PLAYBACK,
                    dev_c.as_ref().map_or(std::ptr::null(), |c| c.as_ptr()),
                    stream.as_ptr(),
                    &ss,
                    std::ptr::null(),
                    &attr,
                    &mut err,
                )
            };
            if raw.is_null() {
                return Err(format!("Failed to open PipeWire/PulseAudio output sink (code {err})"));
            }
            Ok(Self { raw })
        }

        pub fn read_f32(&mut self, buf: &mut [f32]) -> Result<(), String> {
            let mut err: c_int = 0;
            let rc = unsafe {
                pa_simple_read(
                    self.raw,
                    buf.as_mut_ptr() as *mut c_void,
                    std::mem::size_of_val(buf),
                    &mut err,
                )
            };
            if rc < 0 {
                Err(format!("PipeWire/PulseAudio mic read error (code {err})"))
            } else {
                Ok(())
            }
        }

        pub fn get_latency_ms(&self) -> Option<f32> {
            let mut err: c_int = 0;
            let us = unsafe { pa_simple_get_latency(self.raw, &mut err) };
            if us == u64::MAX {
                None
            } else {
                Some((us as f64 / 1000.0) as f32)
            }
        }

        pub fn flush(&mut self) -> Result<(), String> {
            let mut err: c_int = 0;
            let rc = unsafe { pa_simple_flush(self.raw, &mut err) };
            if rc < 0 {
                Err(format!("PipeWire/PulseAudio flush error (code {err})"))
            } else {
                Ok(())
            }
        }

        pub fn write_f32(&mut self, buf: &[f32]) -> Result<(), String> {
            let mut err: c_int = 0;
            let rc = unsafe {
                pa_simple_write(
                    self.raw,
                    buf.as_ptr() as *const c_void,
                    std::mem::size_of_val(buf),
                    &mut err,
                )
            };
            if rc < 0 {
                Err(format!("PipeWire/PulseAudio output write error (code {err})"))
            } else {
                Ok(())
            }
        }
    }
}

#[cfg(any(target_os = "linux", test))]
fn linux_record_frag_bytes(frag_frames: u32, channels: u8) -> u32 {
    let safe_frames = frag_frames.max(1024);
    safe_frames.saturating_mul(channels.max(1) as u32).saturating_mul(4)
}

// 038: hard cap on the capture buffer. With the old `maxlength: u32::MAX`,
// PipeWire buffered the ENTIRE DSP model-load window (~0.7-0.8 s of stale USB
// mic audio) inside pa_in before the loop's first read, leaving voice output
// permanently ~0.8 s behind real time. 2x the quantum-sized fragsize (~42.6 ms
// at 48 kHz mono F32) means the server can physically never hold more than one
// quantum of stale audio, even if the consumer stalls.
#[cfg(any(target_os = "linux", test))]
fn linux_record_max_bytes(frag_frames: u32, channels: u8) -> u32 {
    linux_record_frag_bytes(frag_frames, channels).saturating_mul(2)
}

// Clock-drift compensation for the Linux libpulse-simple loop (035): the USB mic
// runs on its own hardware crystal clock while streamer_kit_mic_sink runs on
// PipeWire's software clock, so the playback buffer slowly drifts empty (static)
// or overflows until manual Resync. During active speech ZERO blanking is allowed
// (audible dropout); correction uses 1-sample micro stretch/shrink (+/-0.02 ms).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LinuxDriftAction {
    Normal,
    PadSilenceFrame,
    DropSilenceFrame,
    MicroStretch,
    MicroShrink,
    EmergencyFlush,
}

fn decide_linux_drift_action(
    out_lat_ms: f32,
    in_lat_ms: f32,
    is_silent_frame: bool,
) -> LinuxDriftAction {
    if !out_lat_ms.is_finite() || !in_lat_ms.is_finite() || out_lat_ms < 0.0 || in_lat_ms < 0.0 {
        return LinuxDriftAction::Normal;
    }
    if out_lat_ms > 250.0 || in_lat_ms > 220.0 {
        // Massive OS sleep/freeze only — never during normal speech.
        return LinuxDriftAction::EmergencyFlush;
    }
    // PipeWire/PulseAudio reports `0 usec` (0.0 ms) latency for virtual sinks
    // (telemetry unavailable). Since 0.0 < 24.0 the silence branch below would
    // pad fake 10 ms frames forever and grow the playback buffer to ~800 ms
    // (0.8 s voice delay, 037). Treat unreported latency (<= 0.5 ms) as inert;
    // a genuine capture freeze (in_lat_ms > 220) already flushed above.
    if out_lat_ms <= 0.5 {
        return LinuxDriftAction::Normal;
    }
    if is_silent_frame {
        if out_lat_ms < 24.0 {
            LinuxDriftAction::PadSilenceFrame
        } else if out_lat_ms > 76.0 {
            LinuxDriftAction::DropSilenceFrame
        } else {
            LinuxDriftAction::Normal
        }
    } else {
        if out_lat_ms < 22.0 {
            LinuxDriftAction::MicroStretch
        } else if out_lat_ms > 80.0 {
            LinuxDriftAction::MicroShrink
        } else {
            LinuxDriftAction::Normal
        }
    }
}

// Pure linear-interpolation resampler: mono -> stereo frame of `target_frames`.
// Clears `stereo_out`; empty input or zero target frames return immediately
// (zero panic). Non-finite samples clamp to 0.0 so NaN/Inf never reaches the sink.
fn resample_mono_to_stereo_frame(mono: &[f32], target_frames: usize, stereo_out: &mut Vec<f32>) {
    stereo_out.clear();
    if mono.is_empty() || target_frames == 0 {
        return;
    }
    if target_frames == 1 {
        let v = if mono[0].is_finite() { mono[0] } else { 0.0 };
        stereo_out.push(v);
        stereo_out.push(v);
        return;
    }
    let last = mono.len() - 1;
    let span = (target_frames - 1) as f64;
    for i in 0..target_frames {
        let pos = (i as f64) * (last as f64) / span;
        let idx = (pos as usize).min(last);
        let frac = pos - idx as f64;
        let s0 = mono[idx];
        let s1 = mono[idx.min(last)];
        let mut val = s0 + (s1 - s0) * frac as f32;
        if !val.is_finite() {
            val = 0.0;
        }
        stereo_out.push(val);
        stereo_out.push(val);
    }
}

#[cfg(target_os = "linux")]
fn boost_realtime_audio_thread() {
    unsafe {
        // Best-effort lower nice value for DSP thread; ignored if unprivileged.
        let _ = libc::setpriority(libc::PRIO_PROCESS, 0, -10);
    }
}

#[cfg(not(any(windows, target_os = "linux")))]
fn boost_realtime_audio_thread() {}

static SHARED_HUSH: Lazy<Option<Arc<Hush>>> = Lazy::new(|| Hush::new().ok().map(Arc::new));

fn default_ai_engine() -> String {
    "deepfilter".into()
}
fn default_true() -> bool {
    true
}
fn default_false() -> bool {
    false
}
fn default_deesser_amount() -> f32 {
    0.45
}
fn default_target_lufs() -> f32 {
    -18.0
}
fn default_hpf_hz() -> f32 {
    80.0
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EqFilterBand {
    pub index: usize,
    pub enabled: bool,
    pub filter_type: String,
    pub frequency: f32,
    pub gain: f32,
    pub q: f32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NoiseGateConfig {
    pub enabled: bool,
    pub threshold_db: f32,
    pub auto_enabled: bool,
    pub auto_offset_db: f32,
    #[serde(default = "default_true")]
    pub speech_only: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CompressorConfig {
    pub enabled: bool,
    pub amount: f32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NoiseReductionConfig {
    pub enabled: bool,
    pub background: f32,
    pub impact_enabled: bool,
    pub impact: f32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AiNoiseCancelingConfig {
    pub enabled: bool,
    pub mix: f32,
    #[serde(default = "default_ai_engine")]
    pub engine: String, // "deepfilter" | "rnnoise"
    #[serde(default = "default_true")]
    pub post_filter: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BroadcastPolishConfig {
    #[serde(default = "default_true")]
    pub low_cut_enabled: bool,
    #[serde(default = "default_hpf_hz")]
    pub low_cut_hz: f32,
    #[serde(default = "default_false")]
    pub sm7b_warmth_enabled: bool,
    #[serde(default)]
    pub warmth_amount: f32,
    #[serde(default = "default_true")]
    pub deesser_enabled: bool,
    #[serde(default = "default_deesser_amount")]
    pub deesser_amount: f32,
    #[serde(default = "default_false")]
    pub agc_enabled: bool,
    #[serde(default = "default_target_lufs")]
    pub target_lufs: f32,
}

impl Default for BroadcastPolishConfig {
    fn default() -> Self {
        Self {
            low_cut_enabled: true,
            low_cut_hz: 80.0,
            sm7b_warmth_enabled: false,
            warmth_amount: 0.30,
            deesser_enabled: true,
            deesser_amount: 0.45,
            agc_enabled: false,
            target_lufs: -18.0,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SonarMicPreset {
    pub id: String,
    pub name: String,
    pub parametric_eq_enabled: bool,
    pub filters: Vec<EqFilterBand>,
    pub noise_gate: NoiseGateConfig,
    pub compressor: CompressorConfig,
    pub noise_reduction: NoiseReductionConfig,
    pub ai_noise_canceling: AiNoiseCancelingConfig,
    pub aec_enabled: bool,
    #[serde(default)]
    pub is_custom: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MicDspSettings {
    pub bypass: bool,
    pub input_gain_db: f32,
    pub active_preset_id: String,
    pub parametric_eq_enabled: bool,
    pub filters: Vec<EqFilterBand>,
    pub noise_gate: NoiseGateConfig,
    pub compressor: CompressorConfig,
    pub noise_reduction: NoiseReductionConfig,
    pub ai_noise_canceling: AiNoiseCancelingConfig,
    pub aec_enabled: bool,
    #[serde(default)]
    pub broadcast: BroadcastPolishConfig,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PersistedMicProfile {
    pub selected_input: String,
    pub selected_output: String,
    pub auto_start_mic: bool,
    pub favorites: Vec<String>,
    pub custom_presets: Vec<SonarMicPreset>,
    pub settings: MicDspSettings,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MicMeterSnapshot {
    pub running: bool,
    pub muted: bool,
    pub input_db: f32,
    pub output_db: f32,
    pub noise_floor_db: f32,
    pub gate_open: bool,
    pub gain_reduction_db: f32,
    pub deesser_gr_db: f32,
    pub agc_gain_db: f32,
    pub lufs_short: f32,
    pub vad_prob: f32,
    pub lsnr_db: f32,
    pub primary_speaker_prob: f32,
    #[serde(default)]
    pub monitoring: bool,
    pub route_status: String,
    #[serde(default)]
    pub latency_total_ms: f32,
    #[serde(default)]
    pub latency_input_ms: f32,
    #[serde(default)]
    pub latency_dsp_ms: f32,
    #[serde(default)]
    pub latency_algo_ms: f32,
    #[serde(default)]
    pub latency_output_ms: f32,
    #[serde(default)]
    pub latency_health: String,
    #[serde(default)]
    pub underrun_count: u32,
    #[serde(default)]
    pub backlog_trim_count: u32,
    #[serde(default)]
    pub recovering: bool,
    #[serde(default)]
    pub recovery_count: u32,
    #[serde(default)]
    pub last_recovery_reason: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AudioDeviceInfo {
    pub name: String,
    pub is_default: bool,
}

/// Direct-Form I Biquad: immune to coefficient-change state clicks/crackles!
#[derive(Clone, Copy)]
struct Biquad {
    b0: f32,
    b1: f32,
    b2: f32,
    a1: f32,
    a2: f32,
    x1: f32,
    x2: f32,
    y1: f32,
    y2: f32,
}

impl Biquad {
    fn identity() -> Self {
        Self {
            b0: 1.0,
            b1: 0.0,
            b2: 0.0,
            a1: 0.0,
            a2: 0.0,
            x1: 0.0,
            x2: 0.0,
            y1: 0.0,
            y2: 0.0,
        }
    }

    fn set_identity(&mut self) {
        self.b0 = 1.0;
        self.b1 = 0.0;
        self.b2 = 0.0;
        self.a1 = 0.0;
        self.a2 = 0.0;
    }

    fn update(&mut self, filter_type: &str, freq: f32, gain_db: f32, q: f32, sample_rate: f32) {
        if !sample_rate.is_finite() || sample_rate <= 1000.0 {
            self.set_identity();
            return;
        }
        let f0 = sanitize_finite(freq, 20.0, sample_rate * 0.45, 1000.0);
        let q_val = sanitize_finite(q, 0.15, 12.0, 1.0);
        let g_db = sanitize_finite(gain_db, -15.0, 15.0, 0.0);
        let w0 = 2.0 * PI * f0 / sample_rate;
        let cos_w0 = w0.cos();
        let sin_w0 = w0.sin();
        let alpha = sin_w0 / (2.0 * q_val);
        let a = 10.0_f32.powf(g_db / 40.0);

        let (b0, b1, b2, a0, a1, a2) = match filter_type {
            "lowShelving" | "lowShelf" => {
                let two_sqrt_a_alpha = 2.0 * a.sqrt() * alpha;
                (
                    a * ((a + 1.0) - (a - 1.0) * cos_w0 + two_sqrt_a_alpha),
                    2.0 * a * ((a - 1.0) - (a + 1.0) * cos_w0),
                    a * ((a + 1.0) - (a - 1.0) * cos_w0 - two_sqrt_a_alpha),
                    (a + 1.0) + (a - 1.0) * cos_w0 + two_sqrt_a_alpha,
                    -2.0 * ((a - 1.0) + (a + 1.0) * cos_w0),
                    (a + 1.0) + (a - 1.0) * cos_w0 - two_sqrt_a_alpha,
                )
            }
            "highShelving" | "highShelf" => {
                let two_sqrt_a_alpha = 2.0 * a.sqrt() * alpha;
                (
                    a * ((a + 1.0) + (a - 1.0) * cos_w0 + two_sqrt_a_alpha),
                    -2.0 * a * ((a - 1.0) + (a + 1.0) * cos_w0),
                    a * ((a + 1.0) + (a - 1.0) * cos_w0 - two_sqrt_a_alpha),
                    (a + 1.0) - (a - 1.0) * cos_w0 + two_sqrt_a_alpha,
                    2.0 * ((a - 1.0) - (a + 1.0) * cos_w0),
                    (a + 1.0) - (a - 1.0) * cos_w0 - two_sqrt_a_alpha,
                )
            }
            "highPass" | "highPassFilter" => (
                (1.0 + cos_w0) * 0.5,
                -(1.0 + cos_w0),
                (1.0 + cos_w0) * 0.5,
                1.0 + alpha,
                -2.0 * cos_w0,
                1.0 - alpha,
            ),
            "lowPass" | "lowPassFilter" => (
                (1.0 - cos_w0) * 0.5,
                1.0 - cos_w0,
                (1.0 - cos_w0) * 0.5,
                1.0 + alpha,
                -2.0 * cos_w0,
                1.0 - alpha,
            ),
            "bandPass" => (
                sin_w0 * 0.5,
                0.0,
                -sin_w0 * 0.5,
                1.0 + alpha,
                -2.0 * cos_w0,
                1.0 - alpha,
            ),
            _ => (
                // peakingEQ
                1.0 + alpha * a,
                -2.0 * cos_w0,
                1.0 - alpha * a,
                1.0 + alpha / a,
                -2.0 * cos_w0,
                1.0 - alpha / a,
            ),
        };

        if !a0.is_finite() || a0.abs() < 1e-12 {
            self.set_identity();
            return;
        }
        let nb0 = b0 / a0;
        let nb1 = b1 / a0;
        let nb2 = b2 / a0;
        let na1 = a1 / a0;
        let na2 = a2 / a0;
        if !(nb0.is_finite()
            && nb1.is_finite()
            && nb2.is_finite()
            && na1.is_finite()
            && na2.is_finite())
        {
            self.set_identity();
            return;
        }
        self.b0 = nb0;
        self.b1 = nb1;
        self.b2 = nb2;
        self.a1 = na1;
        self.a2 = na2;
    }

    #[inline]
    fn process(&mut self, x: f32) -> f32 {
        if !x.is_finite() {
            self.x1 = 0.0;
            self.x2 = 0.0;
            self.y1 = 0.0;
            self.y2 = 0.0;
            return 0.0;
        }
        let mut y = self.b0 * x + self.b1 * self.x1 + self.b2 * self.x2
            - self.a1 * self.y1
            - self.a2 * self.y2;
        if !y.is_finite() || y.abs() < 1e-20 {
            if !y.is_finite() {
                self.x1 = 0.0;
                self.x2 = 0.0;
                self.y1 = 0.0;
                self.y2 = 0.0;
            }
            y = 0.0;
        }
        self.x2 = self.x1;
        self.x1 = x;
        self.y2 = self.y1;
        self.y1 = y;
        y
    }
}

/// Rock-Solid Glitch-Free Studio Microphone DSP Chain (runs on its own dedicated worker thread!)
/// Combines:
///  - Stage 0: Smooth C1-Continuous >2.8kHz Vowel-Aware De-Clicker (erases mouse/keyboard clicks mid-sentence with ZERO step static!)
///  - Stage 1: Native 48kHz DeepFilterNet3 (single pristine STFT path — zero 16kHz resampling or comb-filtering!)
///             + Time-Aligned Hush AVX2 + RNNoise Sidechain Analyzers
///  - Stage 3: Auto-Calibrating Close-Mic Proximity Expander (tracks your near-field voice level and rejects distant speakers/kitchen noise in other rooms even between words!)
struct MicDspProcessor {
    // Stage 0: Virtual Shock-Mount (<120 Hz Table-Knock Spike Tamer) + Phase-Exact 1st-Order De-Clicker (>1.35 kHz)
    shock_lp_state: f32,
    thump_fast_env: f32,
    thump_slow_env: f32,
    shock_gain_smooth: f32,
    click_voicing_lp: Biquad,
    click_lp_state: f32,
    voicing_env: f32,
    click_fast_env: f32,
    click_slow_env: f32,
    click_gain_smooth: f32,

    // Stage 1: Native 48kHz DeepFilterNet3 + Time-Aligned Hush AVX2 & RNNoise Sidechain
    df_tract: DfTract,
    df_in: Array2<f32>,
    df_out: Array2<f32>,
    rnnoise: Box<DenoiseState<'static>>,
    hush_stream: Option<HushStream>,
    decim_lpf1: Biquad,
    decim_lpf2: Biquad,
    raw_align_buf: Vec<f32>,
    raw_align_idx: usize,
    prev_hush_in_rms: f32,
    vad_hist: [f32; 2],
    prim_10ms: f32,
    lsnr_10ms: f32,
    primary_prob_smooth: f32,

    // Horror-Game Scream Guard: 2-frame raw delay + blend ramp for sustained screams
    df_raw_delay: [[f32; FRAME_SIZE]; 2],
    df_raw_delay_idx: usize,
    scream_consec_frames: u32,
    scream_blend: f32,

    // Studio Mid-Speech De-Breather: sustained-breath frame counter + smooth duck gain
    breath_consec_frames: u32,
    breath_duck_gain: f32,

    // Stage 2: Post-Denoiser 24 dB/oct Linkwitz-Riley Low-Cut HPF (85 Hz)
    lr4_hpf1: Biquad,
    lr4_hpf2: Biquad,

    // Stage 3: Close-Mic Proximity Tracker + Fast Inter-Syllable Downward Expander
    lookahead_buf: [f32; LOOKAHEAD_SAMPLES],
    lookahead_idx: usize,
    sc_hpf: Biquad,
    sc_lpf: Biquad,
    noise_floor_rms: f32,
    speech_env: f32,
    near_voice_peak_db: f32,
    hysteresis_open: bool,
    gate_gain: f32,
    speech_hold_frames: u32,

    // Stage 4: Optional Clean SM7B Static Voicing (zero dynamic biquad mutation!)
    sm7b_chest: Biquad,
    sm7b_mud: Biquad,
    sm7b_presence: Biquad,
    sm7b_smooth: Biquad,

    // Stage 5: 10-Band Sonar Parametric EQ (Direct-Form I — zero crackles!)
    eq_bands: Vec<Biquad>,
    last_version: u64,

    // Stage 6: Optional BS.1770 Speech-Gated Gentle Auto-Leveler (clamped max +3.0 dB so room never swells!)
    k_shelf: Biquad,
    k_hpf: Biquad,
    k_power_smooth: f32,
    agc_gain_db: f32,

    // Stage 7: Zero-Zipper Dual-Envelope Broadcast Optical Compressor
    comp_env: f32,
    comp_fast_peak: f32,
    comp_gain_smooth: f32,

    // Stage 8: Phase-Perfect 1st-Order Split-Band dbx-902 Relative De-Esser
    deess_lp_state: f32,
    deess_body_bpf: Biquad,
    deess_sib_env: f32,
    deess_body_env: f32,
    deess_gain: f32,
    deess_gr_db: f32,
    deess_meter_hold_db: f32,

    // Stage 9: 1.0ms Lookahead True-Peak Limiter (-1.0 dBTP)
    lim_buf: [f32; LIMITER_LOOKAHEAD],
    lim_idx: usize,
    limiter_gain: f32,

    // Telemetry
    last_gain_reduction_db: f32,
    last_gate_open: bool,
    last_vad_prob: f32,
    last_lsnr_db: f32,
    last_primary_prob: f32,
    last_lufs: f32,
}

impl MicDspProcessor {
    fn new() -> Self {
        // Keep DeepFilterNet3 Stage 1 + Stage 2 active even in noisy rooms (-25 dB min)
        // with gentle post-filter beta (0.008) — zero musical-noise static around sharp keyboard transients!
        let r_params = RuntimeParams::default()
            .with_thresholds(-25.0, 200.0, 200.0)
            .with_post_filter(0.016);
        let df_tract =
            DfTract::new(DfParams::default(), &r_params).unwrap_or_else(|_| DfTract::default());
        let ch = df_tract.ch;
        let hop = df_tract.hop_size;

        let hush_stream = SHARED_HUSH.as_ref().map(|h| HushStream::new(Arc::clone(h)));

        // Stage 0: 650 Hz voicing detector (click split uses phase-exact 1st-order RC @ 1.35 kHz)
        let mut click_voicing_lp = Biquad::identity();
        click_voicing_lp.update("lowPass", 650.0, 0.0, std::f32::consts::FRAC_1_SQRT_2, DSP_SAMPLE_RATE);

        // 4th-order Butterworth @ 6.4 kHz anti-aliasing filter for Hush 16kHz sidechain
        let xover_hz = 6400.0;
        let mut decim_lpf1 = Biquad::identity();
        let mut decim_lpf2 = Biquad::identity();
        decim_lpf1.update("lowPass", xover_hz, 0.0, 0.5412, DSP_SAMPLE_RATE);
        decim_lpf2.update("lowPass", xover_hz, 0.0, 1.3066, DSP_SAMPLE_RATE);

        let mut lr4_hpf1 = Biquad::identity();
        let mut lr4_hpf2 = Biquad::identity();
        lr4_hpf1.update("highPass", 85.0, 0.0, 0.5412, DSP_SAMPLE_RATE);
        lr4_hpf2.update("highPass", 85.0, 0.0, 1.3066, DSP_SAMPLE_RATE);

        // Wide Vocal Bandpass (200 Hz - 3600 Hz): captures all vowels, 'm'/'n' nasals, and consonants cleanly!
        let mut sc_hpf = Biquad::identity();
        sc_hpf.update("highPass", 200.0, 0.0, std::f32::consts::FRAC_1_SQRT_2, DSP_SAMPLE_RATE);
        let mut sc_lpf = Biquad::identity();
        sc_lpf.update("lowPass", 3600.0, 0.0, std::f32::consts::FRAC_1_SQRT_2, DSP_SAMPLE_RATE);

        let sm7b_chest = Biquad::identity();
        let sm7b_mud = Biquad::identity();
        let sm7b_presence = Biquad::identity();
        let sm7b_smooth = Biquad::identity();

        let mut k_shelf = Biquad::identity();
        k_shelf.update("highShelving", 1681.97, 4.0, std::f32::consts::FRAC_1_SQRT_2, DSP_SAMPLE_RATE);
        let mut k_hpf = Biquad::identity();
        k_hpf.update("highPass", 38.13, 0.0, 0.5, DSP_SAMPLE_RATE);

        let mut deess_body_bpf = Biquad::identity();
        deess_body_bpf.update("bandPass", 1000.0, 0.0, 0.7, DSP_SAMPLE_RATE);

        Self {
            shock_lp_state: 0.0,
            thump_fast_env: 0.0,
            thump_slow_env: 0.0005,
            shock_gain_smooth: 1.0,
            click_voicing_lp,
            click_lp_state: 0.0,
            voicing_env: 0.0,
            click_fast_env: 0.0,
            click_slow_env: 0.0005,
            click_gain_smooth: 1.0,
            df_tract,
            df_in: Array2::<f32>::zeros((ch, hop)),
            df_out: Array2::<f32>::zeros((ch, hop)),
            rnnoise: DenoiseState::new(),
            hush_stream,
            decim_lpf1,
            decim_lpf2,
            raw_align_buf: vec![0.0; FRAME_SIZE],
            raw_align_idx: 0,
            prev_hush_in_rms: 0.0,
            vad_hist: [0.0; 2],
            prim_10ms: 0.0,
            lsnr_10ms: -15.0,
            primary_prob_smooth: 0.0,
            df_raw_delay: [[0.0; FRAME_SIZE]; 2],
            df_raw_delay_idx: 0,
            scream_consec_frames: 0,
            scream_blend: 0.0,
            breath_consec_frames: 0,
            breath_duck_gain: 1.0,
            lr4_hpf1,
            lr4_hpf2,
            lookahead_buf: [0.0; LOOKAHEAD_SAMPLES],
            lookahead_idx: 0,
            sc_hpf,
            sc_lpf,
            noise_floor_rms: 0.0006,
            speech_env: 0.0,
            near_voice_peak_db: -26.0,
            hysteresis_open: false,
            gate_gain: 0.0,
            speech_hold_frames: 0,
            sm7b_chest,
            sm7b_mud,
            sm7b_presence,
            sm7b_smooth,
            eq_bands: vec![Biquad::identity(); 10],
            last_version: u64::MAX,
            k_shelf,
            k_hpf,
            k_power_smooth: 1e-6,
            agc_gain_db: 0.0,
            comp_env: 0.0,
            comp_fast_peak: 0.0,
            comp_gain_smooth: 1.0,
            deess_lp_state: 0.0,
            deess_body_bpf,
            deess_sib_env: 0.0,
            deess_body_env: 0.0,
            deess_gain: 1.0,
            deess_gr_db: 0.0,
            deess_meter_hold_db: 0.0,
            lim_buf: [0.0; LIMITER_LOOKAHEAD],
            lim_idx: 0,
            limiter_gain: 1.0,
            last_gain_reduction_db: 0.0,
            last_gate_open: false,
            last_vad_prob: 0.0,
            last_lsnr_db: -15.0,
            last_primary_prob: 0.0,
            last_lufs: -60.0,
        }
    }

    fn sync_if_needed(&mut self, cfg: &MicDspSettings, version: u64) {
        if version == self.last_version {
            return;
        }
        self.last_version = version;

        let hpf_hz = cfg.broadcast.low_cut_hz.clamp(50.0, 140.0);
        self.lr4_hpf1.update("highPass", hpf_hz, 0.0, 0.5412, DSP_SAMPLE_RATE);
        self.lr4_hpf2.update("highPass", hpf_hz, 0.0, 1.3066, DSP_SAMPLE_RATE);

        if cfg.ai_noise_canceling.enabled {
            let mix = cfg.ai_noise_canceling.mix.clamp(0.0, 1.0);
            let lim_db = if mix >= 0.99 {
                75.0
            } else if mix <= 0.01 {
                0.0
            } else {
                (-20.0 * (1.0 - mix).log10() * 2.0).clamp(0.0, 75.0)
            };
            self.df_tract.set_atten_lim(lim_db);
            self.df_tract
                .set_pf_beta(if cfg.ai_noise_canceling.post_filter { 0.016 } else { 0.0 });
        }

        // Authentic Shure SM7B Dynamic Capsule Voicing vs Bright USB Condenser:
        // Rich 145Hz proximity chest warmth + 380Hz boxy room cut + 2.8kHz broadcast presence + gentle 7.8kHz air balance
        let w = cfg.broadcast.warmth_amount.clamp(0.0, 1.0);
        self.sm7b_chest
            .update("lowShelving", 145.0, 5.5 * w, std::f32::consts::FRAC_1_SQRT_2, DSP_SAMPLE_RATE);
        self.sm7b_mud
            .update("peakingEQ", 380.0, -4.5 * w, 1.15, DSP_SAMPLE_RATE);
        self.sm7b_presence
            .update("peakingEQ", 2800.0, 3.0 * w, 0.85, DSP_SAMPLE_RATE);
        self.sm7b_smooth
            .update("highShelving", 7800.0, -2.5 * w, std::f32::consts::FRAC_1_SQRT_2, DSP_SAMPLE_RATE);

        for i in 0..10 {
            if let Some(band) = cfg.filters.get(i) {
                if band.enabled {
                    self.eq_bands[i].update(
                        &band.filter_type,
                        band.frequency,
                        band.gain,
                        band.q,
                        DSP_SAMPLE_RATE,
                    );
                } else {
                    self.eq_bands[i].set_identity();
                }
            } else {
                self.eq_bands[i].set_identity();
            }
        }
    }

    fn process_frame(
        &mut self,
        input: &[f32; FRAME_SIZE],
        output: &mut [f32; FRAME_SIZE],
        cfg: &MicDspSettings,
        version: u64,
    ) {
        self.sync_if_needed(cfg, version);

        if cfg.bypass {
            for i in 0..FRAME_SIZE {
                let s = input[i];
                output[i] = if s.is_finite() {
                    s.clamp(-0.999, 0.999)
                } else {
                    0.0
                };
            }
            self.last_gate_open = true;
            self.last_gain_reduction_db = 0.0;
            self.deess_gr_db = 0.0;
            return;
        }

        let gain_lin = 10.0_f32.powf(cfg.input_gain_db / 20.0);
        let ai_on = cfg.ai_noise_canceling.enabled;
        let use_deepfilter = ai_on && cfg.ai_noise_canceling.engine != "rnnoise";
        let ai_mix = cfg.ai_noise_canceling.mix.clamp(0.0, 1.0);
        let declick_on =
            ai_on || (cfg.noise_reduction.enabled && cfg.noise_reduction.impact_enabled);

        // --- STAGE 0: Sub-120Hz Transient Shock-Mount (Table Knocks) + Phase-Exact 1st-Order De-Clicker (>1.35 kHz) ---
        // 1st-order RC split @ 1.35 kHz guarantees `low + hi == x` with ZERO Butterworth crossover chirp,
        // while catching BOTH mechanical switch bottom-out clack (1.35-2.8kHz) AND upstroke clicks (>2.8kHz)!
        let mut declicked_buf = [0.0_f32; FRAME_SIZE];
        let mut low_sq = 0.0_f32;
        let mut hi_sq = 0.0_f32;
        let shock_alpha = 1.0 - (-2.0 * PI * 120.0 / DSP_SAMPLE_RATE).exp();
        let click_alpha = 1.0 - (-2.0 * PI * 1350.0 / DSP_SAMPLE_RATE).exp();

        for i in 0..FRAME_SIZE {
            let s_in = if input[i].is_finite() { input[i] } else { 0.0 };
            let raw_s = (s_in * gain_lin).clamp(-0.999, 0.999);

            // Part A: <120 Hz sudden-impact shock mount (never blocks speech detection!)
            self.shock_lp_state += shock_alpha * (raw_s - self.shock_lp_state);
            let sub_low = self.shock_lp_state;
            let sub_rest = raw_s - sub_low;
            let sub_abs = sub_low.abs();

            let tf_c = if sub_abs > self.thump_fast_env { 0.03 } else { 0.003 };
            self.thump_fast_env += tf_c * (sub_abs - self.thump_fast_env);

            let capped_sub = sub_abs.min(self.thump_slow_env * 2.5 + 0.0025);
            let ts_c = if capped_sub > self.thump_slow_env { 0.0010 } else { 0.0004 };
            self.thump_slow_env += ts_c * (capped_sub - self.thump_slow_env);

            let shock_over = self.thump_fast_env / (self.thump_slow_env * 3.4 + 0.0035);
            let target_sg = if declick_on && shock_over > 1.0 {
                (1.0 / (shock_over * shock_over)).clamp(0.08, 1.0)
            } else {
                1.0
            };
            let sg_c = if target_sg < self.shock_gain_smooth { 0.08 } else { 0.004 };
            self.shock_gain_smooth += sg_c * (target_sg - self.shock_gain_smooth);

            let s_deshocked = sub_low * self.shock_gain_smooth + sub_rest;

            // Part B: Phase-Exact 1st-Order >1.35 kHz Vowel-Aware De-Clicker
            let v_low = self.click_voicing_lp.process(s_deshocked).abs();
            let vc = if v_low > self.voicing_env { 0.006 } else { 0.0012 };
            self.voicing_env += vc * (v_low - self.voicing_env);

            self.click_lp_state += click_alpha * (s_deshocked - self.click_lp_state);
            let low = self.click_lp_state;
            let hi = s_deshocked - low;
            low_sq += low * low;
            hi_sq += hi * hi;
            let hi_abs = hi.abs();

            let fast_c = if hi_abs > self.click_fast_env { 0.09 } else { 0.012 };
            self.click_fast_env += fast_c * (hi_abs - self.click_fast_env);

            let capped_hi = hi_abs.min(self.click_slow_env * 2.3 + 0.0014);
            let slow_c = if capped_hi > self.click_slow_env { 0.0012 } else { 0.0005 };
            self.click_slow_env += slow_c * (capped_hi - self.click_slow_env);

            let ratio_trig = if self.voicing_env > 0.015 { 2.2 } else { 3.4 };
            let over = self.click_fast_env / (self.click_slow_env * ratio_trig + 0.0009);
            let target_cg = if declick_on && over > 1.0 {
                (1.0 / (over * over)).clamp(0.06, 1.0)
            } else {
                1.0
            };
            let cg_c = if target_cg < self.click_gain_smooth { 0.24 } else { 0.022 };
            self.click_gain_smooth += cg_c * (target_cg - self.click_gain_smooth);

            let s_clean = low + hi * self.click_gain_smooth;
            declicked_buf[i] = s_clean;
            self.df_in[[0, i]] = s_clean;
        }
        let low_rms = (low_sq / FRAME_SIZE as f32).sqrt();
        let hi_rms = (hi_sq / FRAME_SIZE as f32).sqrt();

        // --- STAGE 1A: RNNoise VAD + Hush AVX2 Background-Speaker & Room Suppressor (0-6.4 kHz) ---
        // Suppresses kitchen noise, distant speakers, and clicks IN THE FREQUENCY DOMAIN so your
        // continuous voice stays 100% uncut while background sounds underneath you disappear!
        let mut rnn_in = [0.0_f32; FRAME_SIZE];
        let mut rnn_out = [0.0_f32; FRAME_SIZE];
        for i in 0..FRAME_SIZE {
            rnn_in[i] = (declicked_buf[i] * 32767.0).clamp(-32768.0, 32767.0);
        }
        let raw_vad = self.rnnoise.process_frame(&mut rnn_out, &rnn_in);

        let mut raw_prim = raw_vad;
        let mut raw_hush_lsnr = if raw_vad > 0.55 { 10.0 } else { -12.0 };

        let run_hush = ai_on || cfg.noise_gate.speech_only;
        if run_hush {
            if let Some(ref mut hush) = self.hush_stream {
            let mut in_16k = [0.0_f32; 160];
            let mut out_16k = [0.0_f32; 160];
            let mut in_sq = 0.0_f32;
            let mut out_sq = 0.0_f32;
            for k in 0..160 {
                let f0 = self.decim_lpf2.process(self.decim_lpf1.process(declicked_buf[k * 3]));
                let _ = self.decim_lpf2.process(self.decim_lpf1.process(declicked_buf[k * 3 + 1]));
                let _ = self.decim_lpf2.process(self.decim_lpf1.process(declicked_buf[k * 3 + 2]));
                in_16k[k] = f0;
                in_sq += f0 * f0;
            }
            hush.process_frame(&in_16k, &mut out_16k);
            raw_hush_lsnr = hush.lsnr();
            for &y in &out_16k {
                out_sq += y * y;
            }

            let in_rms = (in_sq / 160.0).sqrt();
            let out_rms = (out_sq / 160.0).sqrt();
            let aligned_in_rms = self.prev_hush_in_rms;
            self.prev_hush_in_rms = in_rms;

            let retention = if aligned_in_rms > 0.0005 {
                (out_rms / (aligned_in_rms + 1e-6)).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let snr_norm = ((raw_hush_lsnr + 8.0) / 22.0).clamp(0.0, 1.0);
            raw_prim = (retention * 0.65 + snr_norm * 0.35).clamp(0.0, 1.0);
            }
        }

        // --- STAGE 1B: Pristine Single-STFT 48kHz DeepFilterNet3 Audio Path ---
        // (Hush is used strictly as sidechain confidence — never splices 16kHz audio or cuts sustained vowels!)
        let mut clean_buf = [0.0_f32; FRAME_SIZE];
        let mut df_lsnr_cur = -15.0_f32;
        let (aligned_vad, aligned_prim, onset_vad, onset_prim, lsnr_db) =
            if use_deepfilter && self.df_tract.ch > 0 && self.df_tract.hop_size >= FRAME_SIZE {
                if let Ok(lsnr) = self.df_tract.process(self.df_in.view(), self.df_out.view_mut())
                {
                    df_lsnr_cur = lsnr;
                }
                for i in 0..FRAME_SIZE {
                    let s = self.df_out[[0, i]];
                    clean_buf[i] = if s.is_finite() { s } else { 0.0 };
                }
                let av = self.vad_hist[0];
                let vad_ahead_10ms = self.vad_hist[1];
                self.vad_hist = [vad_ahead_10ms, raw_vad];
                // Hush already has 10ms internal lookahead -> +10ms = exact 20ms 1:1 alignment with DeepFilterNet3!
                let ap = self.prim_10ms;
                self.prim_10ms = raw_prim;
                let al = self.lsnr_10ms;
                self.lsnr_10ms = raw_hush_lsnr;
                // Zero-latency AI lookahead: RNNoise (`vad_ahead_10ms`, `raw_vad`) and Hush (`raw_prim`)
                // already see 10-20ms ahead of DeepFilterNet3's STFT output, allowing instant word-start
                // gate opening on soft initial consonants without opening on clicks or silence!
                let ov = av.max(vad_ahead_10ms).max(raw_vad);
                let op = ap.max(raw_prim);
                (av, ap, ov, op, df_lsnr_cur.max(al))
            } else {
                for i in 0..FRAME_SIZE {
                    let aligned_raw = self.raw_align_buf[self.raw_align_idx];
                    self.raw_align_buf[self.raw_align_idx] = declicked_buf[i];
                    self.raw_align_idx = (self.raw_align_idx + 1) % FRAME_SIZE;
                    let r_sample = rnn_out[i] / 32767.0;
                    clean_buf[i] = if ai_on {
                        aligned_raw * (1.0 - ai_mix) + r_sample * ai_mix
                    } else if cfg.noise_reduction.enabled && cfg.noise_reduction.background > 0.01 {
                        let bg = (cfg.noise_reduction.background * 0.88).clamp(0.0, 0.92);
                        aligned_raw * (1.0 - bg) + r_sample * bg
                    } else {
                        aligned_raw
                    };
                }
                (raw_vad, raw_prim, raw_vad, raw_prim, raw_hush_lsnr)
            };

        self.last_vad_prob = aligned_vad;
        self.last_primary_prob = aligned_prim;
        self.last_lsnr_db = lsnr_db;
        self.primary_prob_smooth += 0.25 * (aligned_prim - self.primary_prob_smooth);

        let mut frame_sq = 0.0_f32;
        for &s in &clean_buf {
            frame_sq += s * s;
        }
        let mut frame_rms_db = 20.0 * ((frame_sq / FRAME_SIZE as f32).sqrt() + 1e-7).log10();

        let post_floor_db = 20.0 * (self.noise_floor_rms + 1e-7).log10();

        // --- Horror-Game Scream Guard: DeepFilterNet3 falsely crushes sustained loud screams ---
        let mut scream_active = false;
        if use_deepfilter {
            let aligned_raw_frame = self.df_raw_delay[self.df_raw_delay_idx];
            self.df_raw_delay[self.df_raw_delay_idx] = declicked_buf;
            self.df_raw_delay_idx = (self.df_raw_delay_idx + 1) % 2;

            let mut raw_sq = 0.0_f32;
            for &s in &aligned_raw_frame {
                raw_sq += s * s;
            }
            let raw_rms_db = 20.0 * ((raw_sq / FRAME_SIZE as f32).sqrt() + 1e-7).log10();

            let mut clean_sq = 0.0_f32;
            for &s in &clean_buf {
                clean_sq += s * s;
            }
            let clean_rms_db = 20.0 * ((clean_sq / FRAME_SIZE as f32).sqrt() + 1e-7).log10();

            // Real horror screams are bright/harmonic above 1.35 kHz; dull mic-capsule taps,
            // keyboard clicks, and doorbells have tiny hi_rms and decay in <40 ms, so they
            // never qualify as "screams" and can never re-hold the gate after a word.
            let vocal_bright = hi_rms >= low_rms * 0.25;
            scream_active = update_scream_guard(
                self.hysteresis_open,
                vocal_bright,
                raw_rms_db,
                clean_rms_db,
                post_floor_db,
                &mut self.scream_consec_frames,
                &mut self.scream_blend,
            );

            if self.scream_blend > 0.001 {
                for i in 0..FRAME_SIZE {
                    clean_buf[i] = clean_buf[i] * (1.0 - self.scream_blend)
                        + aligned_raw_frame[i] * self.scream_blend;
                }
                // Recompute so the Voice Gate sees the un-crushed scream!
                let mut frame_sq = 0.0_f32;
                for &s in &clean_buf {
                    frame_sq += s * s;
                }
                frame_rms_db = 20.0 * ((frame_sq / FRAME_SIZE as f32).sqrt() + 1e-7).log10();
            }
        } else {
            self.scream_consec_frames = 0;
            self.scream_blend = 0.0;
        }

        let (strong_close_voice_start, continuing_own_speech) = evaluate_voice_gate_frame(
            frame_rms_db,
            post_floor_db,
            &cfg.noise_gate,
            self.hysteresis_open,
            aligned_vad,
            aligned_prim,
            onset_vad,
            onset_prim,
            df_lsnr_cur,
        );

        // --- Chew & Breath Onset Rejection Guard (Voice Gate) ---
        // Blocks close-mic chewing/crunching and soft breathing from OPENING the gate
        // from silence, while never touching already-open speech or loud screams.
        let adaptive_start_db = if cfg.noise_gate.auto_enabled {
            (post_floor_db + 10.0).clamp(-50.0, -38.0)
        } else {
            cfg.noise_gate.threshold_db.clamp(-65.0, -20.0)
        };
        let reject_chew_breath = cfg.noise_gate.speech_only
            && is_chew_or_breath_onset(
                self.hysteresis_open,
                low_rms,
                hi_rms,
                frame_rms_db,
                adaptive_start_db,
                onset_vad,
                onset_prim,
            );
        let mid_speech_breath = cfg.noise_gate.speech_only
            && update_mid_speech_breath_duck(
                self.hysteresis_open,
                scream_active,
                low_rms,
                hi_rms,
                frame_rms_db,
                adaptive_start_db,
                aligned_vad,
                aligned_prim,
                &mut self.breath_consec_frames,
                &mut self.breath_duck_gain,
            );
        if !cfg.noise_gate.speech_only {
            self.breath_consec_frames = 0;
            self.breath_duck_gain = 1.0;
        }
        let allow_voice_start = strong_close_voice_start && !reject_chew_breath;

        if allow_voice_start
            || (continuing_own_speech && !mid_speech_breath)
            || (self.hysteresis_open && scream_active)
        {
            self.hysteresis_open = true;
            self.speech_hold_frames = SPEECH_HOLD_FRAMES;
        } else if self.speech_hold_frames > 0 {
            self.speech_hold_frames -= 1;
            if self.speech_hold_frames == 0 && cfg.noise_gate.speech_only {
                self.hysteresis_open = false;
            }
        }
        let speech_active = self.speech_hold_frames > 0;
        let gate_attack_coeff = 1.0 - (-1.0 / (GATE_ATTACK_SEC * DSP_SAMPLE_RATE)).exp();
        let gate_release_coeff = 1.0 - (-1.0 / (GATE_RELEASE_SEC * DSP_SAMPLE_RATE)).exp();
        let quiet_for_floor_adapt = !speech_active && aligned_vad < 0.15 && raw_vad < 0.20;

        // Studio Mid-Speech De-Breather: smooth -20 dB duck on sustained mid-speech breaths
        if self.breath_duck_gain < 0.999 {
            for s in &mut clean_buf {
                *s *= self.breath_duck_gain;
            }
        }

        for i in 0..FRAME_SIZE {
            let mut s = clean_buf[i];

            // --- STAGE 2: Post-Denoiser 24 dB/oct Linkwitz-Riley Low-Cut HPF (85 Hz) ---
            if cfg.broadcast.low_cut_enabled {
                s = self.lr4_hpf2.process(self.lr4_hpf1.process(s));
            }

            // --- STAGE 3: Fast-Onset, Crisp-Release Conversational Voice Gate ---
            let vocal_band = self.sc_lpf.process(self.sc_hpf.process(s));
            let abs_vb = vocal_band.abs();
            let env_c = if abs_vb > self.speech_env { 0.015 } else { 0.0010 };
            self.speech_env += env_c * (abs_vb - self.speech_env);

            let env_db = 20.0 * (self.speech_env + 1e-7).log10();

            if aligned_vad > 0.55 && aligned_prim > 0.40 && env_db > -34.0 {
                if env_db > self.near_voice_peak_db {
                    self.near_voice_peak_db += 0.002 * (env_db.min(-6.0) - self.near_voice_peak_db);
                } else {
                    self.near_voice_peak_db -= 0.000004;
                }
                self.near_voice_peak_db = self.near_voice_peak_db.clamp(-28.0, -6.0);
            }

            if quiet_for_floor_adapt && env_db < self.near_voice_peak_db - 22.0 {
                self.noise_floor_rms += 0.0005 * (self.speech_env - self.noise_floor_rms);
                self.noise_floor_rms = self
                    .noise_floor_rms
                    .clamp(NOISE_FLOOR_MIN_RMS, NOISE_FLOOR_MAX_RMS);
            }

            let floor_db = 20.0 * (self.noise_floor_rms + 1e-7).log10();

            let delayed = self.lookahead_buf[self.lookahead_idx];
            self.lookahead_buf[self.lookahead_idx] = s;
            self.lookahead_idx = (self.lookahead_idx + 1) % LOOKAHEAD_SAMPLES;

            let mut x = delayed;

            if cfg.noise_gate.enabled {
                let open_thresh_db = if cfg.noise_gate.auto_enabled {
                    (floor_db + cfg.noise_gate.auto_offset_db.max(9.0)).clamp(-50.0, -36.0)
                } else {
                    cfg.noise_gate.threshold_db
                };
                let close_thresh_db = open_thresh_db - 5.0;

                if self.hysteresis_open {
                    if env_db < close_thresh_db && !speech_active {
                        self.hysteresis_open = false;
                    }
                } else if env_db >= open_thresh_db || speech_active {
                    if !cfg.noise_gate.speech_only || speech_active {
                        self.hysteresis_open = true;
                    }
                }

                let is_open = if cfg.noise_gate.speech_only {
                    self.hysteresis_open && speech_active
                } else {
                    self.hysteresis_open
                };
                self.last_gate_open = is_open;

                let target_gain = if is_open {
                    1.0
                } else if cfg.noise_gate.speech_only {
                    // AI confirmed speech ended and hold expired: smoothly ramp straight to floor
                    // instead of stalling on slowly decaying vocal-band envelope!
                    GATE_CLOSED_FLOOR_GAIN
                } else {
                    let under_db = (close_thresh_db - env_db).max(0.5);
                    let exp_atten_db = (under_db * 3.5).min(64.0);
                    10.0_f32.powf(-exp_atten_db / 20.0).max(GATE_CLOSED_FLOOR_GAIN)
                };

                let g_coeff = if target_gain > self.gate_gain {
                    gate_attack_coeff
                } else {
                    gate_release_coeff
                };
                self.gate_gain += g_coeff * (target_gain - self.gate_gain);
                x *= self.gate_gain;
            } else {
                self.last_gate_open = true;
                self.gate_gain = 1.0;
            }

            // --- STAGE 4: Authentic Shure SM7B Dynamic Capsule Voicing + Soft Transformer Warmth ---
            if cfg.broadcast.sm7b_warmth_enabled && cfg.broadcast.warmth_amount > 0.01 {
                let w = cfg.broadcast.warmth_amount.clamp(0.0, 1.0);
                x = self.sm7b_chest.process(x);
                x = self.sm7b_mud.process(x);
                x = self.sm7b_presence.process(x);
                x = self.sm7b_smooth.process(x);
                // Symmetrical odd-harmonic output-transformer warmth (level-compensated, zero static)
                let drive = 1.0 + 0.75 * w;
                x = (x * drive).tanh() / drive.tanh();
            }

            // --- STAGE 5: 10-Band Sonar Parametric EQ (Direct-Form I — crystal clear!) ---
            if cfg.parametric_eq_enabled {
                for bq in &mut self.eq_bands {
                    x = bq.process(x);
                }
            }

            // --- STAGE 6: True Speech-Gated BS.1770 LUFS Auto-Leveler (FREEZES during silence so noise is NEVER boosted!) ---
            let kw = self.k_hpf.process(self.k_shelf.process(x));
            let active_primary_voice =
                self.last_gate_open && speech_active && self.primary_prob_smooth > 0.45;
            if active_primary_voice {
                // ~250ms speech-only loudness integration (never decays to -60 LUFS during pauses!)
                self.k_power_smooth += 0.000085 * (kw * kw - self.k_power_smooth);
            }
            let current_lufs = -0.691 + 10.0 * (self.k_power_smooth.max(1e-10)).log10();
            self.last_lufs = current_lufs;

            if cfg.broadcast.agc_enabled {
                if active_primary_voice && current_lufs > -40.0 {
                    let err_db = (cfg.broadcast.target_lufs - current_lufs).clamp(-8.0, 4.0);
                    let agc_c = if err_db < self.agc_gain_db {
                        DSP_SMOOTH.agc_att
                    } else {
                        DSP_SMOOTH.agc_rel
                    };
                    self.agc_gain_db += agc_c * (err_db - self.agc_gain_db);
                }
                // Apply positive boost ONLY when gate is open so room noise between words stays at 0 dB!
                let applied_agc_db = if self.agc_gain_db > 0.0 {
                    self.agc_gain_db * self.gate_gain
                } else {
                    self.agc_gain_db
                };
                x *= 10.0_f32.powf(applied_agc_db / 20.0);
            } else {
                self.agc_gain_db = 0.0;
            }

            // --- STAGE 7: Zero-Static Dual-Envelope Broadcast Vocal Compressor ---
            // 1) Eliminates 100Hz frame-boundary zipper static by smoothing compressor gain sample-by-sample!
            // 2) Fast 0.5ms transient catcher tames residual keyboard clicks instead of letting 2ms clicks slip past a 10ms attack!
            // 3) Vocal-envelope-gated makeup (> -32 dBFS only, coordinated with AGC) so quiet gaps & keyboard noise are NEVER boosted!
            if cfg.compressor.enabled && cfg.compressor.amount > 0.01 {
                let amt = cfg.compressor.amount.clamp(0.0, 1.0);
                let thresh_db = -14.0 - amt * 14.0; // -14 dB .. -28 dB
                let ratio = 1.6 + amt * 3.0;        // 1.6:1 .. 4.6:1

                let level = x.abs();
                // Optical vocal body envelope (15ms attack, 150ms release)
                let c = if level > self.comp_env {
                    DSP_SMOOTH.comp_att
                } else {
                    DSP_SMOOTH.comp_rel
                };
                self.comp_env += c * (level - self.comp_env);

                // Fast 0.5ms transient peak catcher so 2ms keyboard clicks NEVER slip through uncompressed!
                let fc = if level > self.comp_fast_peak {
                    DSP_SMOOTH.comp_fast_att
                } else {
                    DSP_SMOOTH.comp_fast_rel
                };
                self.comp_fast_peak += fc * (level - self.comp_fast_peak);

                let detect_lin = self.comp_env.max(self.comp_fast_peak * 0.72);
                let comp_db = 20.0 * (detect_lin + 1e-7).log10();
                let body_only_db = 20.0 * (self.comp_env + 1e-7).log10();

                let gr_db = if comp_db > thresh_db {
                    (comp_db - thresh_db) * (1.0 - 1.0 / ratio)
                } else {
                    0.0
                };

                // Only apply makeup gain when sustained vocal body (> -32 dBFS) AND active speech gate are open!
                let vocal_body_gate = ((body_only_db + 33.0) / 11.0).clamp(0.0, 1.0)
                    * self.gate_gain
                    * if speech_active { 1.0 } else { 0.0 };
                let max_makeup = if cfg.broadcast.agc_enabled {
                    amt * 1.0
                } else {
                    amt * 2.8
                };
                let makeup_db = max_makeup * vocal_body_gate;

                let target_comp_gain = 10.0_f32.powf((makeup_db - gr_db) / 20.0);
                let cg_smooth = if target_comp_gain < self.comp_gain_smooth {
                    DSP_SMOOTH.comp_gain_att
                } else {
                    DSP_SMOOTH.comp_gain_rel
                };
                self.comp_gain_smooth += cg_smooth * (target_comp_gain - self.comp_gain_smooth);

                self.last_gain_reduction_db = gr_db;
                x *= self.comp_gain_smooth;
            } else {
                self.comp_gain_smooth = 1.0;
                self.last_gain_reduction_db = 0.0;
            }

            // --- STAGE 8: Phase-Perfect 1st-Order RC Split-Band dbx-902 Relative De-Esser (6.2 kHz) ---
            // 6.2 kHz split keeps 2.5-4.5 kHz vocal presence/articulation 100% crisp and untouched!
            let deess_alpha = 0.5558_f32; // 1 - exp(-2*pi*6200/48000)
            self.deess_lp_state += deess_alpha * (x - self.deess_lp_state);
            let low_band = self.deess_lp_state;
            let high_band = x - low_band;

            if cfg.broadcast.deesser_enabled && cfg.broadcast.deesser_amount > 0.01 {
                let amt = cfg.broadcast.deesser_amount.clamp(0.0, 1.0);
                let sib_e = high_band.abs();
                let body_e = self.deess_body_bpf.process(low_band).abs();
                self.deess_sib_env += 0.035 * (sib_e - self.deess_sib_env);
                self.deess_body_env += 0.018 * (body_e - self.deess_body_env);

                let sib_db = 20.0 * (self.deess_sib_env + 1e-7).log10();
                let body_db = 20.0 * (self.deess_body_env + 1e-7).log10();
                let diff_db = sib_db - body_db;

                let trigger_db = -4.5 - amt * 9.5;
                let target_cut_db = if sib_db > -50.0 && diff_db > trigger_db {
                    ((diff_db - trigger_db) * (1.1 + 1.5 * amt)).clamp(0.0, 12.0)
                } else {
                    0.0
                };
                let target_g = 10.0_f32.powf(-target_cut_db / 20.0);
                let ds_c = if target_g < self.deess_gain { 0.09 } else { 0.004 };
                self.deess_gain += ds_c * (target_g - self.deess_gain);
                let inst_gr_db = -20.0 * self.deess_gain.clamp(0.1, 1.0).log10();
                if inst_gr_db > self.deess_meter_hold_db {
                    self.deess_meter_hold_db = inst_gr_db;
                } else {
                    self.deess_meter_hold_db *= 0.99985; // ~220ms smooth UI meter hold so you see live dB action!
                }
                self.deess_gr_db = self.deess_meter_hold_db;

                x = low_band + high_band * self.deess_gain;
            } else {
                self.deess_gain = 1.0;
                self.deess_meter_hold_db = 0.0;
                self.deess_gr_db = 0.0;
            }

            // --- STAGE 9: 1.5ms Lookahead True-Peak Limiter (-1.0 dBTP = 0.891) ---
            let ceiling = 0.891_f32;
            let incoming_peak = x.abs();
            let needed_gain = if incoming_peak > ceiling {
                ceiling / incoming_peak
            } else {
                1.0
            };
            let lim_c = if needed_gain < self.limiter_gain {
                DSP_SMOOTH.lim_att
            } else {
                DSP_SMOOTH.lim_rel
            };
            self.limiter_gain += lim_c * (needed_gain - self.limiter_gain);

            let lim_delayed = self.lim_buf[self.lim_idx];
            self.lim_buf[self.lim_idx] = x;
            self.lim_idx = (self.lim_idx + 1) % LIMITER_LOOKAHEAD;

            output[i] = (lim_delayed * self.limiter_gain).clamp(-0.95, 0.95);
        }
    }
}

struct DspSmoothCoeffs {
    agc_att: f32,
    agc_rel: f32,
    comp_att: f32,
    comp_rel: f32,
    comp_fast_att: f32,
    comp_fast_rel: f32,
    comp_gain_att: f32,
    comp_gain_rel: f32,
    lim_att: f32,
    lim_rel: f32,
}

static DSP_SMOOTH: once_cell::sync::Lazy<DspSmoothCoeffs> = once_cell::sync::Lazy::new(|| {
    let coeff = |secs: f32| 1.0 - (-1.0 / (secs * DSP_SAMPLE_RATE)).exp();
    DspSmoothCoeffs {
        agc_att: coeff(0.080),
        agc_rel: coeff(0.280),
        comp_att: coeff(0.015),
        comp_rel: coeff(0.150),
        comp_fast_att: coeff(0.0005),
        comp_fast_rel: coeff(0.025),
        comp_gain_att: coeff(0.002),
        comp_gain_rel: coeff(0.035),
        lim_att: coeff(0.0008),
        lim_rel: coeff(0.060),
    }
});

struct LinearResampler {
    ratio: f64,
    pos: f64,
    prev: f32,
    aa_lpf: Biquad,
    scratch: Vec<f32>,
}

impl LinearResampler {
    fn new(src_rate: u32, dst_rate: u32) -> Self {
        let safe_src = src_rate.max(1);
        let safe_dst = dst_rate.max(1);
        let mut aa_lpf = Biquad::identity();
        if safe_src != safe_dst {
            let min_sr = safe_src.min(safe_dst).max(8000) as f32;
            aa_lpf.update(
                "lowPass",
                min_sr * 0.43,
                0.0,
                std::f32::consts::FRAC_1_SQRT_2,
                safe_src.max(8000) as f32,
            );
        }
        Self {
            ratio: safe_src as f64 / safe_dst as f64,
            pos: 0.0,
            prev: 0.0,
            aa_lpf,
            scratch: Vec::with_capacity(1024),
        }
    }

    fn process(&mut self, input: &[f32], out: &mut Vec<f32>) {
        if (self.ratio - 1.0).abs() < 1e-6 {
            out.extend_from_slice(input);
            if let Some(&last) = input.last() {
                self.prev = last;
            }
            return;
        }
        if input.is_empty() {
            return;
        }
        self.scratch.clear();
        self.scratch.extend(input.iter().map(|&s| self.aa_lpf.process(s)));
        let len = self.scratch.len() as f64;
        while self.pos < len {
            let idx = self.pos.floor() as isize;
            let frac = (self.pos - idx as f64) as f32;
            let s0 = if idx <= 0 {
                self.prev
            } else {
                self.scratch[(idx - 1) as usize]
            };
            let s1 = self.scratch[(idx.clamp(0, self.scratch.len() as isize - 1)) as usize];
            out.push(s0 + (s1 - s0) * frac);
            self.pos += self.ratio;
        }
        self.pos -= len;
        self.prev = *self.scratch.last().unwrap_or(&0.0);
    }
}

/// Horror-game Scream Guard: detects sustained loud VOCAL-BRIGHT close-mic screams
/// (>= 60 ms, >= -16 dBFS, >= +28 dB above room floor) that DeepFilterNet3 falsely
/// suppresses by > 10 dB. Requires an already-open voice gate (`hysteresis_open`) AND
/// vocal brightness (`vocal_bright` = `hi_rms >= low_rms * 0.25`, computed at the call
/// site): real screams are harmonic/bright above 1.35 kHz, while dull mic-capsule taps
/// and doorbells have tiny `hi_rms` and decay in <40 ms, so they NEVER trigger the guard
/// or extend the gate hold — and 60 ms (6 frames) is longer than one keyboard-click
/// transient, so short taps never reach the arming threshold either.
fn update_scream_guard(
    hysteresis_open: bool,
    vocal_bright: bool,
    raw_rms_db: f32,
    clean_rms_db: f32,
    post_floor_db: f32,
    consec_frames: &mut u32,
    blend: &mut f32,
) -> bool {
    let is_loud_close = hysteresis_open
        && vocal_bright
        && raw_rms_db.is_finite()
        && post_floor_db.is_finite()
        && raw_rms_db >= -16.0
        && raw_rms_db >= (post_floor_db + 28.0);
    if is_loud_close {
        *consec_frames = consec_frames.saturating_add(1);
    } else {
        *consec_frames = 0;
    }
    let scream_active = *consec_frames >= 6;
    let ai_crushing = scream_active
        && clean_rms_db.is_finite()
        && (raw_rms_db - clean_rms_db) > 10.0;
    let target = if ai_crushing { 0.65 } else { 0.0 };
    // Smooth per-frame crossfade (~25ms attack, ~80ms release) for zero clicks
    let coeff = if target > *blend { 0.35 } else { 0.15 };
    *blend = (*blend + coeff * (target - *blend)).clamp(0.0, 0.65);
    scream_active
}

/// Rejects unvoiced mouth crunches/chewing (high-frequency >1.35 kHz energy dominating
/// low-mid vocal energy without high AI voice confidence), soft near-threshold breaths,
/// and distant far-field room noise (nose breathing / kitchen sounds from another room)
/// ONLY when opening the Voice Gate from silence (`!hysteresis_open`).
/// Never suppresses an already-open gate or high-confidence close-mic speech.
fn is_chew_or_breath_onset(
    hysteresis_open: bool,
    low_rms: f32,
    hi_rms: f32,
    frame_rms_db: f32,
    adaptive_start_db: f32,
    onset_vad: f32,
    onset_prim: f32,
) -> bool {
    if hysteresis_open {
        return false;
    }
    // 1. Chewing / crunching / lip smacks: high-frequency transient dominates low-mid voice
    //    and neither AI classifier has strong speech confidence.
    let is_unvoiced_crunch =
        hi_rms > low_rms * 1.45 && onset_vad < 0.78 && onset_prim < 0.72;
    // 2. Dull low-frequency impacts (hands/bottles on the desk, table thuds/knocks):
    //    strong low-mid energy with almost no high-frequency vocal harmonics.
    let is_dull_impact = hi_rms < low_rms * 0.18 && onset_vad < 0.85;
    // 3. Soft nose/mouth breathing: near threshold with weak AI speech confidence. The
    //    +4.5 dB first clause catches quiet breaths; the second clause catches airy
    //    close-mic exhales (hi_rms ≈ low_rms) that sit up to +8 dB above threshold.
    let is_soft_breath = (frame_rms_db < (adaptive_start_db + 4.5)
        && onset_vad < 0.72
        && onset_prim < 0.62)
        || (hi_rms >= low_rms * 0.90
            && frame_rms_db < (adaptive_start_db + 8.0)
            && onset_vad < 0.78
            && onset_prim < 0.65);
    // 4. Non-speech knocks / bottles / bangs: RNNoise says "not human speech" regardless
    //    of loudness — real close-mic speech always carries meaningful VAD confidence.
    let is_non_speech_knock = onset_vad < 0.28 && onset_prim < 0.72;
    // 5. Distant room noise (kitchen, other-room voice, louder far-field knocks):
    //    low-level far-field energy with weak AI speech confidence — never close-mic speech.
    let is_distant_room_noise =
        frame_rms_db < (adaptive_start_db + 12.0) && onset_prim < 0.40 && onset_vad < 0.78;
    is_unvoiced_crunch || is_dull_impact || is_soft_breath || is_non_speech_knock || is_distant_room_noise
}

/// Studio Mid-Speech De-Breather: detects sustained unvoiced breath inhales/exhales
/// (>= 50 ms / 5 consecutive frames) while the Voice Gate is already open (`hysteresis_open`).
/// Leaves short crisp consonants ('s', 'f', 't', 'h' < 50 ms), real voiced speech, and
/// screams 100% untouched. Returns `true` when active breath suppression is engaged
/// (so `continuing_own_speech` stops extending `speech_hold_frames`) and smoothly updates
/// `duck_gain` toward `0.10` (-20 dB) with ~25 ms attack and instant ~10 ms voice recovery.
#[allow(clippy::too_many_arguments)]
fn update_mid_speech_breath_duck(
    hysteresis_open: bool,
    scream_active: bool,
    low_rms: f32,
    hi_rms: f32,
    frame_rms_db: f32,
    adaptive_start_db: f32,
    aligned_vad: f32,
    aligned_prim: f32,
    consec_frames: &mut u32,
    duck_gain: &mut f32,
) -> bool {
    let is_unvoiced_breath = hysteresis_open
        && !scream_active
        && low_rms.is_finite()
        && hi_rms.is_finite()
        && frame_rms_db.is_finite()
        && adaptive_start_db.is_finite()
        && aligned_vad < 0.22
        && aligned_prim < 0.50
        && hi_rms >= low_rms * 0.65
        && frame_rms_db < (adaptive_start_db + 16.0);

    if is_unvoiced_breath {
        *consec_frames = consec_frames.saturating_add(1);
    } else {
        *consec_frames = 0;
    }

    let breath_active = *consec_frames >= 5;
    let target = if breath_active { 0.10 } else { 1.0 };
    // Smooth ~25 ms duck attack (0.35), instant ~10 ms recovery (0.75) when voice resumes
    let coeff = if target < *duck_gain { 0.35 } else { 0.75 };
    *duck_gain = (*duck_gain + coeff * (target - *duck_gain)).clamp(0.10, 1.0);
    breath_active
}

/// Evaluates per-frame close-mic voice onset and continuation with zero-latency AI lookahead.
/// Returns `(strong_close_voice_start, continuing_own_speech)`.
#[allow(clippy::too_many_arguments)]
fn evaluate_voice_gate_frame(
    frame_rms_db: f32,
    post_floor_db: f32,
    gate_cfg: &NoiseGateConfig,
    hysteresis_open: bool,
    aligned_vad: f32,
    aligned_prim: f32,
    onset_vad: f32,
    onset_prim: f32,
    df_lsnr_cur: f32,
) -> (bool, bool) {
    let adaptive_start_db = if gate_cfg.auto_enabled {
        (post_floor_db + 10.0).clamp(-50.0, -38.0)
    } else {
        gate_cfg.threshold_db.clamp(-65.0, -20.0)
    };

    let strong_ai_onset =
        onset_vad >= GATE_STRONG_ONSET_VAD || onset_prim >= GATE_STRONG_ONSET_PRIM;
    let ai_voice_onset =
        onset_vad >= GATE_OPEN_VAD_THRESHOLD || onset_prim >= GATE_OPEN_PRIM_THRESHOLD;

    // Require actual AI voice confidence to open from silence so clicks/knocks never open the gate,
    // while allowing soft initial consonants (-4 dB) when lookahead AI already confirmed the vowel.
    let strong_close_voice_start = (frame_rms_db >= adaptive_start_db && ai_voice_onset)
        || (frame_rms_db >= (adaptive_start_db - 4.0) && strong_ai_onset);

    // Keep speech continuous across vowels, nasals, and loud close-mic unvoiced fricatives ('s'/'f'),
    // while dropping immediately on quiet room decay/reverb once speaking finishes.
    // Holding REQUIRES real AI voice confirmation (aligned VAD/prim, or strong close-mic
    // LSNR fricative): loud non-speech transients (mic taps, doorbells) after a word like
    // "hello" must NEVER reset speech_hold_frames. Real screams are protected separately
    // by the Scream Guard (update_scream_guard).
    let loud_close_fricative =
        frame_rms_db >= (adaptive_start_db + 4.0) && df_lsnr_cur > GATE_FRICATIVE_LSNR_DB;
    let continuing_own_speech = hysteresis_open
        && frame_rms_db >= (adaptive_start_db - 4.0)
        && (aligned_vad > GATE_HOLD_VAD_THRESHOLD
            || aligned_prim > 0.45
            || (aligned_prim > GATE_HOLD_PRIM_THRESHOLD && aligned_vad > 0.10)
            || loud_close_fricative);

    (strong_close_voice_start, continuing_own_speech)
}

const LOW_LAT_TROUGH_MARGIN_MS: f32 = 11.0;
const SAFE_TROUGH_MARGIN_MS: f32 = 16.0;
const LOW_LAT_MIN_POST_TARGET_MS: f32 = 18.0;
const LOW_LAT_MAX_POST_TARGET_MS: f32 = 38.0;
const SAFE_MIN_POST_TARGET_MS: f32 = 26.0;
const SAFE_MAX_POST_TARGET_MS: f32 = 52.0;
const MAX_TRACKED_BURST_MS: f32 = 30.0;
const SILENCE_PEAK_THRESHOLD: f32 = 0.0018;
const ADAPTIVE_PAD_STEP_MS: f32 = 4.0;
const ADAPTIVE_PAD_MAX_MS: f32 = 16.0;
const ADAPTIVE_PAD_FLOOR_STEP_MS: f32 = 2.0;
const ADAPTIVE_PAD_FLOOR_MAX_MS: f32 = 10.0;
const ADAPTIVE_PAD_DECAY_FRAMES: u32 = 6000;
const STARTUP_UNDERRUN_WARMUP_FRAMES: u32 = 10;
const LOW_LAT_WARN_MS: f32 = 75.0;
const LOW_LAT_CRITICAL_MS: f32 = 105.0;
const SAFE_WARN_MS: f32 = 90.0;
const SAFE_CRITICAL_MS: f32 = 120.0;
const DSP_WARN_MS: f32 = 6.0;
const DSP_CRITICAL_MS: f32 = 8.5;

/// Tracks transient underruns and expands the output ring safety cushion.
/// After sustained zero-underrun operation it gently tests lowering the pad, and if a
/// subsequent underrun proves the lower level is too tight for this hardware, it locks a
/// learned minimum floor (`min_pad_ms`) to stop recurring underrun sawtooth loops.
struct AdaptiveUnderrunPad {
    pad_ms: f32,
    min_pad_ms: f32,
    decayed_since_last_bump: bool,
    last_underruns: u32,
    frames_seen: u32,
    clean_frames: u32,
}

impl AdaptiveUnderrunPad {
    fn new(initial_underruns: u32) -> Self {
        Self {
            pad_ms: 0.0,
            min_pad_ms: 0.0,
            decayed_since_last_bump: false,
            last_underruns: initial_underruns,
            frames_seen: 0,
            clean_frames: 0,
        }
    }

    fn update(&mut self, current_underruns: u32) -> f32 {
        self.frames_seen = self.frames_seen.saturating_add(1);
        if current_underruns < self.last_underruns {
            // User reset telemetry counters: keep the learned hardware cushion intact.
            self.last_underruns = current_underruns;
            return self.pad_ms;
        }
        if current_underruns > self.last_underruns {
            let delta = current_underruns - self.last_underruns;
            self.last_underruns = current_underruns;
            if self.frames_seen >= STARTUP_UNDERRUN_WARMUP_FRAMES {
                if self.decayed_since_last_bump {
                    // Decaying lower caused another underrun: raise the learned hardware floor
                    // so we stop cycling back into underruns on this PC.
                    self.min_pad_ms = (self.min_pad_ms + ADAPTIVE_PAD_FLOOR_STEP_MS)
                        .min(ADAPTIVE_PAD_FLOOR_MAX_MS);
                }
                let bump = (delta.min(2) as f32) * ADAPTIVE_PAD_STEP_MS;
                self.pad_ms = (self.pad_ms + bump)
                    .max(self.min_pad_ms)
                    .min(ADAPTIVE_PAD_MAX_MS);
                self.decayed_since_last_bump = false;
            }
            self.clean_frames = 0;
        } else if self.pad_ms > self.min_pad_ms {
            self.clean_frames = self.clean_frames.saturating_add(1);
            if self.clean_frames >= ADAPTIVE_PAD_DECAY_FRAMES {
                self.clean_frames = 0;
                self.pad_ms = (self.pad_ms - 1.0).max(self.min_pad_ms);
                self.decayed_since_last_bump = true;
            }
        }
        self.pad_ms
    }

    fn reset(&mut self, current_underruns: u32) {
        self.pad_ms = 0.0;
        self.min_pad_ms = 0.0;
        self.decayed_since_last_bump = false;
        self.last_underruns = current_underruns;
        self.clean_frames = 0;
    }
}

/// Computes the desired post-push output ring buffer depth so the pre-push trough
/// always retains a safe jitter margin above the hardware's actual WASAPI burst size
/// (e.g. 10 ms vs 18-20 ms USB mics) plus any adaptive underrun pad.
fn compute_target_post_push_samples(
    out_sr: usize,
    low_lat: bool,
    observed_burst_samples: usize,
    adaptive_pad_ms: f32,
) -> usize {
    let sr = out_sr.max(8000);
    let burst_ms = ((observed_burst_samples as f32 / sr as f32) * 1000.0)
        .clamp(0.0, MAX_TRACKED_BURST_MS);
    let pad_ms = adaptive_pad_ms.clamp(0.0, ADAPTIVE_PAD_MAX_MS);
    let target_ms = if low_lat {
        (burst_ms + LOW_LAT_TROUGH_MARGIN_MS + pad_ms)
            .clamp(LOW_LAT_MIN_POST_TARGET_MS, LOW_LAT_MAX_POST_TARGET_MS)
    } else {
        (burst_ms + SAFE_TROUGH_MARGIN_MS + pad_ms)
            .clamp(SAFE_MIN_POST_TARGET_MS, SAFE_MAX_POST_TARGET_MS)
    };
    ((sr as f32 * target_ms / 1000.0).round() as usize).max(1)
}

/// Smooth burst-aware bidirectional clock-drift compensation for the decoupled WASAPI output ring.
/// Anchors the post-push peak to `observed_burst + trough_margin + adaptive_pad` using:
/// 1. Symmetric Silence-Snap & Silence-Refill: during quiet/gated pauses (<-55 dBFS), sheds excess
///    drift from the silent tail without clipping speech AND refills starved rings back to target.
/// 2. Proportional Resampling: smoothly shrinks or stretches active speech frames scaled to chunk size.
/// 3. Click-Free Hard Ceiling: crossfades over 32 samples if an extreme OS stall exceeds hard_cap.
/// Returns `true` only if the emergency hard ceiling trimmed excess active speech audio.
fn push_with_drift_compensation_adaptive(
    q: &mut VecDeque<f32>,
    out_final: &[f32],
    out_sr: usize,
    low_lat: bool,
    frame_peak: f32,
    observed_burst_samples: usize,
    adaptive_pad_ms: f32,
) -> bool {
    if out_final.is_empty() {
        return false;
    }
    let sr = out_sr.max(8000);
    let effective_burst = observed_burst_samples.max(out_final.len());
    let target_post_len =
        compute_target_post_push_samples(sr, low_lat, effective_burst, adaptive_pad_ms);
    let low_water_margin = if low_lat {
        (sr * 2 / 1000).max(96) // trigger stretch if trough dips >2ms below target
    } else {
        (sr * 3 / 1000).max(144)
    };
    let critical_margin = if low_lat {
        (sr * 5 / 1000).max(240)
    } else {
        (sr * 7 / 1000).max(336)
    };
    let low_water_post = target_post_len.saturating_sub(low_water_margin);
    let critical_low_post = target_post_len.saturating_sub(critical_margin);
    let silence_snap_post = target_post_len + (sr * 2 / 1000).max(96);
    let soft_drift_post = target_post_len + (sr * 5 / 1000).max(240);
    let fast_drift_post = target_post_len + (sr * 12 / 1000).max(576);
    let hard_cap_post = target_post_len + (sr * 22 / 1000).max(1056);

    let projected_post_len = q.len() + out_final.len();

    // 1. Symmetric Silence-Snap & Silence-Refill on natural pauses / gated silence (<-55 dBFS).
    if frame_peak < SILENCE_PEAK_THRESHOLD {
        if projected_post_len > silence_snap_post {
            q.extend(out_final.iter().copied());
            let drop_n = q.len().saturating_sub(target_post_len);
            // Prefer dropping from the freshly-pushed silent tail so preceding vocal endings are never clipped.
            let drop_tail = drop_n.min(out_final.len());
            for _ in 0..drop_tail {
                q.pop_back();
            }
            let drop_head = drop_n.saturating_sub(drop_tail);
            for _ in 0..drop_head {
                q.pop_front();
            }
            return false;
        }
        if projected_post_len < low_water_post {
            q.extend(out_final.iter().copied());
            let pad_n = target_post_len.saturating_sub(q.len());
            for _ in 0..pad_n {
                q.push_back(0.0);
            }
            return false;
        }
    }

    let starved_low_post = target_post_len.saturating_sub((sr * 9 / 1000).max(432));
    let nominal_frame = (sr / 100).max(1);
    let chunk_scale = ((out_final.len() + nominal_frame / 2) / nominal_frame).clamp(1, 2) as isize;
    let resample_delta: isize = if out_final.len() >= 120 {
        if projected_post_len > fast_drift_post {
            -12 * chunk_scale
        } else if projected_post_len > soft_drift_post {
            -5 * chunk_scale
        } else if projected_post_len < starved_low_post {
            // Ring was nearly emptied (e.g. post-underrun during continuous speech):
            // rebuild cushion rapidly (~4% smooth click-free stretch) to prevent cascading underruns.
            18 * chunk_scale
        } else if projected_post_len < critical_low_post {
            9 * chunk_scale
        } else if projected_post_len < low_water_post {
            5 * chunk_scale
        } else {
            0
        }
    } else {
        0
    };

    if resample_delta != 0 {
        let target_n = (out_final.len() as isize + resample_delta).max(1) as usize;
        let last_idx = out_final.len() - 1;
        for k in 0..target_n {
            let pos = (k as f64) * (last_idx as f64) / ((target_n - 1).max(1) as f64);
            let i0 = pos.floor() as usize;
            let i1 = (i0 + 1).min(last_idx);
            let frac = (pos - i0 as f64) as f32;
            q.push_back(out_final[i0] + (out_final[i1] - out_final[i0]) * frac);
        }
    } else {
        q.extend(out_final.iter().copied());
    }

    // 3. Emergency hard ceiling with 32-sample linear crossfade at the splice point (zero click!)
    if q.len() > hard_cap_post {
        let anchor = q.front().copied().unwrap_or(0.0);
        let drop_n = q.len().saturating_sub(target_post_len);
        for _ in 0..drop_n {
            q.pop_front();
        }
        let fade_len = 32.min(q.len());
        for i in 0..fade_len {
            let t = (i + 1) as f32 / (fade_len as f32 + 1.0);
            q[i] = anchor * (1.0 - t) + q[i] * t;
        }
        return true;
    }
    false
}

#[cfg(test)]
fn push_with_drift_compensation(
    q: &mut VecDeque<f32>,
    out_final: &[f32],
    out_sr: usize,
    low_lat: bool,
    frame_peak: f32,
) -> bool {
    push_with_drift_compensation_adaptive(q, out_final, out_sr, low_lat, frame_peak, out_final.len(), 0.0)
}

/// Estimates algorithmic lookahead + STFT framing latency (ms) of the currently active DSP chain.
pub fn estimate_algo_latency_ms(cfg: &MicDspSettings) -> f32 {
    if cfg.bypass {
        return 0.0;
    }
    let lookahead_ms = (LOOKAHEAD_SAMPLES + LIMITER_LOOKAHEAD) as f32 / DSP_SAMPLE_RATE * 1000.0;
    let ai_ms = if cfg.ai_noise_canceling.enabled && cfg.ai_noise_canceling.mix > 0.01 {
        if cfg.ai_noise_canceling.engine.eq_ignore_ascii_case("rnnoise") {
            10.0
        } else {
            20.0 // DeepFilterNet3 STFT overlap window
        }
    } else {
        0.0
    };
    lookahead_ms + ai_ms
}

/// Classifies real-time mic pipeline health for the Live Latency Monitor, calibrated to the
/// selected latency mode so Safe Mode's intentional extra cushion does not false-alarm as Elevated.
pub fn classify_latency_health_for_mode(
    running: bool,
    recovering: bool,
    total_ms: f32,
    dsp_frame_ms: f32,
    low_lat: bool,
) -> &'static str {
    if recovering {
        return "recovering";
    }
    if !running {
        return "stopped";
    }
    let (warn_ms, critical_ms) = if low_lat {
        (LOW_LAT_WARN_MS, LOW_LAT_CRITICAL_MS)
    } else {
        (SAFE_WARN_MS, SAFE_CRITICAL_MS)
    };
    if total_ms >= critical_ms || dsp_frame_ms >= DSP_CRITICAL_MS {
        "critical"
    } else if total_ms >= warn_ms || dsp_frame_ms >= DSP_WARN_MS {
        "warn"
    } else {
        "healthy"
    }
}

/// Classifies real-time mic pipeline health using Ultra-Low Latency thresholds.
pub fn classify_latency_health(
    running: bool,
    recovering: bool,
    total_ms: f32,
    dsp_frame_ms: f32,
) -> &'static str {
    classify_latency_health_for_mode(running, recovering, total_ms, dsp_frame_ms, true)
}

/// Returns `true` when wall-clock time jumped significantly past a dedicated sleep interval,
/// indicating Windows genuinely resumed from Sleep or Hibernation (never normal OS/game pauses).
pub fn detect_sleep_wake_jump(wall_elapsed_ms: i64, expected_interval_ms: i64) -> bool {
    wall_elapsed_ms - expected_interval_ms >= 8000
}

/// Trims stale excess input samples if a transient OS/game stall backed up the raw queue,
/// while respecting the hardware's observed WASAPI capture burst size so normal 18-20ms
/// USB bursts are never dropped.
fn trim_stale_input_backlog(
    q: &mut VecDeque<f32>,
    in_sr: usize,
    low_lat: bool,
    observed_in_burst_samples: usize,
) -> usize {
    let sr = in_sr.max(8000);
    let burst = observed_in_burst_samples.min((sr * 30 / 1000).max(1440));
    let base_max = if low_lat {
        (sr * 36 / 1000).max(1728)
    } else {
        (sr * 60 / 1000).max(2880)
    };
    let burst_max = burst.saturating_mul(2) + (sr * 16 / 1000).max(768);
    let max_fresh = base_max.max(burst_max);

    let base_keep = if low_lat {
        (sr * 12 / 1000).max(576)
    } else {
        (sr * 20 / 1000).max(960)
    };
    let keep_fresh = base_keep.max(burst);

    if q.len() > max_fresh {
        let drop_n = q.len().saturating_sub(keep_fresh);
        for _ in 0..drop_n {
            q.pop_front();
        }
        return drop_n;
    }
    0
}

/// Click-free underrun handler for WASAPI output callbacks:
/// smoothly decays toward 0 on emergency OS stalls and crossfades back in over 32 samples (~0.66 ms).
#[cfg(any(not(target_os = "linux"), test))]
struct OutputUnderrunGuard {
    last_s: f32,
    in_underrun: bool,
    fade_step: u32,
    fade_start: f32,
}

#[cfg(any(not(target_os = "linux"), test))]
impl OutputUnderrunGuard {
    fn new() -> Self {
        Self {
            last_s: 0.0,
            in_underrun: false,
            fade_step: 32,
            fade_start: 0.0,
        }
    }

    /// Pulls next sample and returns `(sample, entered_new_underrun)`.
    #[inline]
    fn next_sample(&mut self, q: &mut VecDeque<f32>) -> (f32, bool) {
        match q.pop_front() {
            Some(v) => {
                if self.in_underrun {
                    self.in_underrun = false;
                    self.fade_start = self.last_s;
                    self.fade_step = 0;
                }
                let out = if self.fade_step < 32 {
                    self.fade_step += 1;
                    let t = (self.fade_step as f32) / 32.0;
                    self.fade_start + (v - self.fade_start) * t
                } else {
                    v
                };
                self.last_s = out;
                (out, false)
            }
            None => {
                let fresh_underrun = !self.in_underrun;
                self.in_underrun = true;
                self.last_s *= 0.965;
                (self.last_s, fresh_underrun)
            }
        }
    }
}

pub fn load_prebuilt_sonar_presets() -> Vec<SonarMicPreset> {
    let raw = include_str!("sonar_presets.json");
    serde_json::from_str(raw).unwrap_or_default()
}

fn config_file_path() -> PathBuf {
    crate::settings::resolve_config_path("streamer_kit_config.json")
}

pub struct MicEngine {
    pub settings: Arc<Mutex<MicDspSettings>>,
    pub profile: Arc<Mutex<PersistedMicProfile>>,
    pub settings_version: Arc<AtomicU64>,
    pub builtin_presets: Vec<SonarMicPreset>,
    pub ultra_low_latency: Arc<AtomicBool>,
    pub muted: Arc<AtomicBool>,
    running: Arc<AtomicBool>,
    desired_running: Arc<AtomicBool>,
    recovering: Arc<AtomicBool>,
    recovery_count: Arc<AtomicU32>,
    last_recovery_reason: Arc<Mutex<String>>,
    last_requested_input: Arc<Mutex<Option<String>>>,
    last_requested_output: Arc<Mutex<Option<String>>>,
    stream_error_flag: Arc<AtomicBool>,
    last_stream_error: Arc<Mutex<Option<String>>>,
    input_callback_ticks: Arc<AtomicU64>,
    output_callback_ticks: Arc<AtomicU64>,
    has_output_stream: Arc<AtomicBool>,
    input_buffer_ms_bits: Arc<AtomicU32>,
    dsp_frame_ms_bits: Arc<AtomicU32>,
    algo_latency_ms_bits: Arc<AtomicU32>,
    output_buffer_ms_bits: Arc<AtomicU32>,
    total_latency_ms_bits: Arc<AtomicU32>,
    underrun_count: Arc<AtomicU32>,
    backlog_trim_count: Arc<AtomicU32>,
    flush_buffers_flag: Arc<AtomicBool>,
    input_db_bits: Arc<AtomicU32>,
    output_db_bits: Arc<AtomicU32>,
    noise_floor_bits: Arc<AtomicU32>,
    gain_reduction_bits: Arc<AtomicU32>,
    deesser_gr_bits: Arc<AtomicU32>,
    agc_gain_bits: Arc<AtomicU32>,
    lufs_bits: Arc<AtomicU32>,
    vad_prob_bits: Arc<AtomicU32>,
    lsnr_db_bits: Arc<AtomicU32>,
    primary_prob_bits: Arc<AtomicU32>,
    gate_open: Arc<AtomicBool>,
    route_status: Arc<Mutex<String>>,
    monitoring: Arc<AtomicBool>,
    monitor_ring: Arc<Mutex<VecDeque<f32>>>,
    monitor_pull_samples: Arc<AtomicUsize>,
    stop_tx: Mutex<Option<std::sync::mpsc::Sender<()>>>,
    worker_join: Mutex<Option<std::thread::JoinHandle<()>>>,
    monitor_stop_tx: Mutex<Option<std::sync::mpsc::Sender<()>>>,
    monitor_join: Mutex<Option<std::thread::JoinHandle<()>>>,
    monitor_gen: Arc<AtomicU64>,
    monitor_lock: Mutex<()>,
    lifecycle_lock: Mutex<()>,
}

impl MicEngine {
    pub fn new() -> Self {
        Self::new_with_latency(true)
    }

    pub fn new_with_latency(ultra_low_latency: bool) -> Self {
        let builtin_presets = load_prebuilt_sonar_presets();
        let default_preset = builtin_presets
            .iter()
            .find(|p| p.name == "Alias Pro - Boom Arm")
            .or_else(|| builtin_presets.first())
            .cloned();

        let default_settings = if let Some(p) = default_preset {
            MicDspSettings {
                bypass: false,
                input_gain_db: 0.0,
                active_preset_id: p.id,
                parametric_eq_enabled: p.parametric_eq_enabled,
                filters: p.filters,
                noise_gate: NoiseGateConfig {
                    enabled: true,
                    auto_enabled: true,
                    speech_only: true,
                    ..p.noise_gate
                },
                compressor: CompressorConfig {
                    enabled: true,
                    amount: 0.30,
                },
                noise_reduction: p.noise_reduction,
                ai_noise_canceling: AiNoiseCancelingConfig {
                    enabled: true,
                    mix: 1.0,
                    engine: "deepfilter".into(),
                    post_filter: true,
                },
                aec_enabled: p.aec_enabled,
                broadcast: BroadcastPolishConfig::default(),
            }
        } else {
            MicDspSettings {
                bypass: false,
                input_gain_db: 0.0,
                active_preset_id: "flat".into(),
                parametric_eq_enabled: true,
                filters: vec![],
                noise_gate: NoiseGateConfig {
                    enabled: true,
                    threshold_db: -34.0,
                    auto_enabled: true,
                    auto_offset_db: 10.0,
                    speech_only: true,
                },
                compressor: CompressorConfig {
                    enabled: true,
                    amount: 0.30,
                },
                noise_reduction: NoiseReductionConfig {
                    enabled: false,
                    background: 0.0,
                    impact_enabled: false,
                    impact: 0.0,
                },
                ai_noise_canceling: AiNoiseCancelingConfig {
                    enabled: true,
                    mix: 1.0,
                    engine: "deepfilter".into(),
                    post_filter: true,
                },
                aec_enabled: false,
                broadcast: BroadcastPolishConfig::default(),
            }
        };

        let loaded_profile: Option<PersistedMicProfile> =
            std::fs::read_to_string(config_file_path())
                .ok()
                .and_then(|s| serde_json::from_str(&s).ok());

        let mut profile = loaded_profile.unwrap_or_else(|| PersistedMicProfile {
            selected_input: String::new(),
            selected_output: String::new(),
            auto_start_mic: false,
            favorites: vec![
                "Clarity High Pitch".into(),
                "Flat".into(),
                "Alias Pro - Boom Arm".into(),
                "Broadcast Low Pitch".into(),
            ],
            custom_presets: vec![],
            settings: default_settings,
        });

        sanitize_mic_dsp_settings(&mut profile.settings);
        for p in &mut profile.custom_presets {
            sanitize_eq_filters(&mut p.filters);
            sanitize_noise_gate(&mut p.noise_gate);
            p.compressor.amount = sanitize_finite(p.compressor.amount, 0.0, 1.0, 0.45);
            sanitize_noise_reduction(&mut p.noise_reduction);
            p.ai_noise_canceling.mix = sanitize_finite(p.ai_noise_canceling.mix, 0.0, 1.0, 1.0);
        }
        let settings = profile.settings.clone();

        let engine = Self {
            settings: Arc::new(Mutex::new(settings)),
            profile: Arc::new(Mutex::new(profile)),
            settings_version: Arc::new(AtomicU64::new(1)),
            builtin_presets,
            ultra_low_latency: Arc::new(AtomicBool::new(ultra_low_latency)),
            muted: Arc::new(AtomicBool::new(false)),
            running: Arc::new(AtomicBool::new(false)),
            desired_running: Arc::new(AtomicBool::new(false)),
            recovering: Arc::new(AtomicBool::new(false)),
            recovery_count: Arc::new(AtomicU32::new(0)),
            last_recovery_reason: Arc::new(Mutex::new(String::new())),
            last_requested_input: Arc::new(Mutex::new(None)),
            last_requested_output: Arc::new(Mutex::new(None)),
            stream_error_flag: Arc::new(AtomicBool::new(false)),
            last_stream_error: Arc::new(Mutex::new(None)),
            input_callback_ticks: Arc::new(AtomicU64::new(0)),
            output_callback_ticks: Arc::new(AtomicU64::new(0)),
            has_output_stream: Arc::new(AtomicBool::new(false)),
            input_buffer_ms_bits: Arc::new(AtomicU32::new(0.0_f32.to_bits())),
            dsp_frame_ms_bits: Arc::new(AtomicU32::new(0.0_f32.to_bits())),
            algo_latency_ms_bits: Arc::new(AtomicU32::new(0.0_f32.to_bits())),
            output_buffer_ms_bits: Arc::new(AtomicU32::new(0.0_f32.to_bits())),
            total_latency_ms_bits: Arc::new(AtomicU32::new(0.0_f32.to_bits())),
            underrun_count: Arc::new(AtomicU32::new(0)),
            backlog_trim_count: Arc::new(AtomicU32::new(0)),
            flush_buffers_flag: Arc::new(AtomicBool::new(false)),
            input_db_bits: Arc::new(AtomicU32::new((-90.0_f32).to_bits())),
            output_db_bits: Arc::new(AtomicU32::new((-90.0_f32).to_bits())),
            noise_floor_bits: Arc::new(AtomicU32::new((-70.0_f32).to_bits())),
            gain_reduction_bits: Arc::new(AtomicU32::new(0.0_f32.to_bits())),
            deesser_gr_bits: Arc::new(AtomicU32::new(0.0_f32.to_bits())),
            agc_gain_bits: Arc::new(AtomicU32::new(0.0_f32.to_bits())),
            lufs_bits: Arc::new(AtomicU32::new((-60.0_f32).to_bits())),
            vad_prob_bits: Arc::new(AtomicU32::new(0.0_f32.to_bits())),
            lsnr_db_bits: Arc::new(AtomicU32::new((-15.0_f32).to_bits())),
            primary_prob_bits: Arc::new(AtomicU32::new(0.0_f32.to_bits())),
            gate_open: Arc::new(AtomicBool::new(false)),
            route_status: Arc::new(Mutex::new("Stopped".into())),
            monitoring: Arc::new(AtomicBool::new(false)),
            monitor_ring: Arc::new(Mutex::new(VecDeque::with_capacity(9600))),
            monitor_pull_samples: Arc::new(AtomicUsize::new(480)),
            stop_tx: Mutex::new(None),
            worker_join: Mutex::new(None),
            monitor_stop_tx: Mutex::new(None),
            monitor_join: Mutex::new(None),
            monitor_gen: Arc::new(AtomicU64::new(0)),
            monitor_lock: Mutex::new(()),
            lifecycle_lock: Mutex::new(()),
        };

        engine
    }

    /// Returns `(input_device, output_device)` if `auto_start_mic` is enabled in persisted profile.
    /// Called in `lib.rs::setup()` after `AudioRouter::new()` so startup never blocks or races virtual cables.
    pub fn auto_start_devices(&self) -> Option<(Option<String>, Option<String>)> {
        let prof = self.profile.lock().ok()?;
        if !prof.auto_start_mic {
            return None;
        }
        let in_opt = if prof.selected_input.is_empty() {
            None
        } else {
            Some(prof.selected_input.clone())
        };
        let out_opt =
            if prof.selected_output.is_empty() || prof.selected_output == "None (Metering Only)" {
                None
            } else {
                Some(prof.selected_output.clone())
            };
        Some((in_opt, out_opt))
    }

    pub fn save_to_disk(&self) {
        if let (Ok(mut prof), Ok(s)) = (self.profile.lock(), self.settings.lock()) {
            prof.settings = s.clone();
            if let Err(e) = crate::settings::atomic_write_json(&config_file_path(), &*prof) {
                eprintln!("[StreamerKit] Failed to save mic profile: {e}");
            }
        }
    }

    pub fn all_presets(&self) -> Vec<SonarMicPreset> {
        let mut list = self.builtin_presets.clone();
        if let Ok(prof) = self.profile.lock() {
            list.extend(prof.custom_presets.clone());
        }
        list
    }

    pub fn save_custom_preset(&self, name: String) -> Vec<SonarMicPreset> {
        let s = self
            .settings
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        let id = format!("custom-{}", chrono::Utc::now().timestamp_millis());
        let preset = SonarMicPreset {
            id: id.clone(),
            name,
            parametric_eq_enabled: s.parametric_eq_enabled,
            filters: s.filters.clone(),
            noise_gate: s.noise_gate.clone(),
            compressor: s.compressor.clone(),
            noise_reduction: s.noise_reduction.clone(),
            ai_noise_canceling: s.ai_noise_canceling.clone(),
            aec_enabled: s.aec_enabled,
            is_custom: true,
        };
        if let Ok(mut prof) = self.profile.lock() {
            prof.custom_presets.push(preset);
        }
        if let Ok(mut g) = self.settings.lock() {
            g.active_preset_id = id;
        }
        self.settings_version.fetch_add(1, Ordering::SeqCst);
        self.save_to_disk();
        self.all_presets()
    }

    pub fn update_profile_prefs(
        &self,
        selected_input: String,
        selected_output: String,
        auto_start_mic: bool,
        favorites: Vec<String>,
    ) {
        if let Ok(mut prof) = self.profile.lock() {
            prof.selected_input = selected_input;
            prof.selected_output = selected_output;
            prof.auto_start_mic = auto_start_mic;
            prof.favorites = favorites;
        }
        self.save_to_disk();
    }

    pub fn get_profile(&self) -> PersistedMicProfile {
        self.profile
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    pub fn import_profile(&self, mut next: PersistedMicProfile) {
        sanitize_mic_dsp_settings(&mut next.settings);
        for p in &mut next.custom_presets {
            sanitize_eq_filters(&mut p.filters);
            sanitize_noise_gate(&mut p.noise_gate);
            p.compressor.amount = sanitize_finite(p.compressor.amount, 0.0, 1.0, 0.45);
            sanitize_noise_reduction(&mut p.noise_reduction);
            p.ai_noise_canceling.mix = sanitize_finite(p.ai_noise_canceling.mix, 0.0, 1.0, 1.0);
        }
        if let Ok(mut s) = self.settings.lock() {
            *s = next.settings.clone();
        }
        if let Ok(mut p) = self.profile.lock() {
            *p = next;
        }
        self.settings_version.fetch_add(1, Ordering::SeqCst);
        self.save_to_disk();
    }

    pub fn update_settings(&self, next: MicDspSettings) -> MicDspSettings {
        self.update_settings_with_persist(next, true)
    }

    pub fn update_settings_with_persist(
        &self,
        mut next: MicDspSettings,
        persist: bool,
    ) -> MicDspSettings {
        sanitize_mic_dsp_settings(&mut next);
        if let Ok(mut g) = self.settings.lock() {
            *g = next.clone();
        }
        self.settings_version.fetch_add(1, Ordering::SeqCst);
        if persist {
            self.save_to_disk();
        }
        next
    }

    pub fn apply_preset(&self, preset_id: &str) -> Option<MicDspSettings> {
        let preset = self.all_presets().into_iter().find(|p| p.id == preset_id)?;
        let updated = {
            let mut s = self.settings.lock().unwrap_or_else(|e| e.into_inner());
            s.active_preset_id = preset.id;
            s.parametric_eq_enabled = preset.parametric_eq_enabled;
            s.filters = preset.filters;
            s.aec_enabled = preset.aec_enabled;
            if preset.is_custom {
                s.noise_gate = preset.noise_gate;
                s.compressor = preset.compressor;
                s.noise_reduction = preset.noise_reduction;
                s.ai_noise_canceling = preset.ai_noise_canceling;
            }
            s.clone()
        };
        self.settings_version.fetch_add(1, Ordering::SeqCst);
        self.save_to_disk();
        Some(updated)
    }

    #[cfg(target_os = "linux")]
    fn list_linux_pulse_devices(kind: &str) -> Vec<AudioDeviceInfo> {
        use std::process::Command;
        let default_cmd = if kind == "sources" {
            "get-default-source"
        } else {
            "get-default-sink"
        };
        let default_node = Command::new("pactl")
            .env("LC_ALL", "C")
            .arg(default_cmd)
            .output()
            .ok()
            .filter(|o| o.status.success())
            .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
            .unwrap_or_default();

        let Ok(out) = Command::new("pactl")
            .env("LC_ALL", "C")
            .args(["list", kind])
            .output()
        else {
            return Vec::new();
        };
        if !out.status.success() {
            return Vec::new();
        }
        let pairs =
            crate::router::cable::parse_pactl_named_devices(&String::from_utf8_lossy(&out.stdout));
        let mut devices = Vec::new();
        for (node, desc) in pairs {
            if kind == "sources" {
                // Skip sink monitors and our own virtual mic output from the input list
                if node.ends_with(".monitor") || node.contains("streamer_kit") {
                    continue;
                }
            }
            if crate::router::cable::is_16ch_aux_pin(&desc) {
                continue;
            }
            devices.push(AudioDeviceInfo {
                is_default: !default_node.is_empty() && node == default_node,
                name: desc,
            });
        }
        devices
    }

    /// True when a saved profile still carries a legacy Linux mic sink selection
    /// (pre-task-028 names, plus the truncated `Streamer` description that old
    /// `pactl load-module` calls produced). Such selections must resolve to the
    /// current `streamer_kit_mic_sink` node even though the friendly description
    /// is now `StreamerKit-Mic`.
    #[cfg(target_os = "linux")]
    fn is_legacy_mic_sink_selection(wanted: &str) -> bool {
        wanted.eq_ignore_ascii_case("Streamer_Kit_Mic_Sink")
            || wanted.eq_ignore_ascii_case("Streamer Kit Mic")
            || wanted.eq_ignore_ascii_case("StreamerKit-Mic")
            || wanted.eq_ignore_ascii_case("Streamer")
    }

    #[cfg(target_os = "linux")]
    fn resolve_linux_pulse_node(kind: &str, wanted: &str) -> Option<String> {
        use std::process::Command;
        let out = Command::new("pactl")
            .env("LC_ALL", "C")
            .args(["list", kind])
            .output()
            .ok()
            .filter(|o| o.status.success())?;
        let pairs =
            crate::router::cable::parse_pactl_named_devices(&String::from_utf8_lossy(&out.stdout));
        let legacy_mic_sink = kind == "sinks" && Self::is_legacy_mic_sink_selection(wanted);
        pairs
            .into_iter()
            .filter(|(node, _)| {
                !(kind == "sources"
                    && (is_streamer_kit_virtual_pulse_node(node) || node.ends_with(".monitor")))
            })
            .find(|(node, desc)| {
                desc.eq_ignore_ascii_case(wanted) || node.eq_ignore_ascii_case(wanted)
                    || (legacy_mic_sink && node.eq_ignore_ascii_case("streamer_kit_mic_sink"))
            })
            .map(|(node, _)| node)
    }

    #[cfg(target_os = "linux")]
    fn resolve_linux_physical_mic_node(preferred: Option<&str>) -> Option<String> {
        if let Some(w) = preferred.map(str::trim).filter(|s| !s.is_empty()) {
            if let Some(node) = Self::resolve_linux_pulse_node("sources", w) {
                return Some(node);
            }
        }
        use std::process::Command;
        let out = Command::new("pactl")
            .env("LC_ALL", "C")
            .args(["list", "sources"])
            .output()
            .ok()
            .filter(|o| o.status.success())?;
        let pairs =
            crate::router::cable::parse_pactl_named_devices(&String::from_utf8_lossy(&out.stdout));
        pairs
            .into_iter()
            .find(|(node, _)| {
                !is_streamer_kit_virtual_pulse_node(node) && !node.ends_with(".monitor")
            })
            .map(|(node, _)| node)
    }

    #[cfg(target_os = "linux")]
    pub fn enforce_linux_global_mic_guards(preferred_input: Option<&str>) {
        use std::process::Command;
        // 1. Prevent WirePlumber/KDE self-loop if AI Mic Input was moved onto streamer_kit_mic.
        let so_out = Command::new("pactl")
            .env("LC_ALL", "C")
            .args(["list", "source-outputs"])
            .output()
            .ok()
            .filter(|o| o.status.success());
        let src_short = Command::new("pactl")
            .env("LC_ALL", "C")
            .args(["list", "short", "sources"])
            .output()
            .ok()
            .filter(|o| o.status.success());
        if let (Some(so), Some(ss)) = (so_out, src_short) {
            let hijacked = find_hijacked_ai_mic_source_outputs(
                &String::from_utf8_lossy(&so.stdout),
                &String::from_utf8_lossy(&ss.stdout),
            );
            if !hijacked.is_empty() {
                if let Some(real_mic) = Self::resolve_linux_physical_mic_node(preferred_input) {
                    for id in hijacked {
                        let _ = Command::new("pactl")
                            .env("LC_ALL", "C")
                            .args(["move-source-output", &id, &real_mic])
                            .status();
                    }
                }
            }
        }
        // 2. Prevent virtual sinks from remaining System Default Output after card profile changes.
        let def_sink = Command::new("pactl")
            .env("LC_ALL", "C")
            .args(["get-default-sink"])
            .output()
            .ok()
            .filter(|o| o.status.success())
            .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string());
        let sinks_short = Command::new("pactl")
            .env("LC_ALL", "C")
            .args(["list", "short", "sinks"])
            .output()
            .ok()
            .filter(|o| o.status.success())
            .map(|o| String::from_utf8_lossy(&o.stdout).into_owned());
        if let (Some(def), Some(sinks)) = (def_sink, sinks_short) {
            if let Some(real_sink) = pick_non_virtual_default_sink(&def, &sinks) {
                let _ = Command::new("pactl")
                    .env("LC_ALL", "C")
                    .args(["set-default-sink", &real_sink])
                    .status();
            }
        }
    }

    pub fn list_input_devices() -> Vec<AudioDeviceInfo> {
        #[cfg(target_os = "linux")]
        {
            let pulse_devs = Self::list_linux_pulse_devices("sources");
            if !pulse_devs.is_empty() {
                return pulse_devs;
            }
        }
        let host = cpal::default_host();
        let default_name = host
            .default_input_device()
            .and_then(|d| d.name().ok())
            .unwrap_or_default();
        host.input_devices()
            .map(|devs| {
                devs.filter_map(|d| {
                    let name = d.name().ok()?;
                    Some(AudioDeviceInfo {
                        is_default: name == default_name,
                        name,
                    })
                })
                .collect()
            })
            .unwrap_or_default()
    }

    pub fn list_output_devices() -> Vec<AudioDeviceInfo> {
        #[cfg(target_os = "linux")]
        {
            let pulse_devs = Self::list_linux_pulse_devices("sinks");
            if !pulse_devs.is_empty() {
                return pulse_devs;
            }
        }
        let host = cpal::default_host();
        let default_name = host
            .default_output_device()
            .and_then(|d| d.name().ok())
            .unwrap_or_default();
        host.output_devices()
            .map(|devs| {
                devs.filter_map(|d| {
                    let name = d.name().ok()?;
                    if crate::router::cable::is_16ch_aux_pin(&name) {
                        return None;
                    }
                    Some(AudioDeviceInfo {
                        is_default: name == default_name,
                        name,
                    })
                })
                .collect()
            })
            .unwrap_or_default()
    }

    pub fn set_muted(&self, m: bool) -> bool {
        self.muted.store(m, Ordering::SeqCst);
        m
    }

    pub fn is_muted(&self) -> bool {
        self.muted.load(Ordering::Relaxed)
    }

    pub fn is_voice_active(&self) -> bool {
        self.running.load(Ordering::Relaxed)
            && !self.muted.load(Ordering::Relaxed)
            && self.gate_open.load(Ordering::Relaxed)
            && f32::from_bits(self.vad_prob_bits.load(Ordering::Relaxed)) > 0.42
    }

    /// Returns true when the AI Mic engine is live, unmuted, and actively transmitting
    /// audible voice output (works in both AI-filtered and Bypass/Raw modes).
    pub fn is_speaking_for_tray(&self) -> bool {
        if !self.running.load(Ordering::Relaxed) || self.muted.load(Ordering::Relaxed) {
            return false;
        }
        let out_db = f32::from_bits(self.output_db_bits.load(Ordering::Relaxed));
        if !out_db.is_finite() || out_db <= -44.0 {
            return false;
        }
        (self.gate_open.load(Ordering::Relaxed)
            && f32::from_bits(self.vad_prob_bits.load(Ordering::Relaxed)) > 0.35)
            || out_db > -34.0
    }

    pub fn get_meters(&self) -> MicMeterSnapshot {
        let is_running = self.running.load(Ordering::Relaxed);
        let is_recovering = self.recovering.load(Ordering::Relaxed);
        let lat_in = if is_running {
            f32::from_bits(self.input_buffer_ms_bits.load(Ordering::Relaxed))
        } else {
            0.0
        };
        let lat_dsp = if is_running {
            f32::from_bits(self.dsp_frame_ms_bits.load(Ordering::Relaxed))
        } else {
            0.0
        };
        let lat_algo = if is_running {
            f32::from_bits(self.algo_latency_ms_bits.load(Ordering::Relaxed))
        } else {
            0.0
        };
        let lat_out = if is_running {
            f32::from_bits(self.output_buffer_ms_bits.load(Ordering::Relaxed))
        } else {
            0.0
        };
        let lat_total = if is_running {
            f32::from_bits(self.total_latency_ms_bits.load(Ordering::Relaxed))
        } else {
            0.0
        };
        let low_lat = self.ultra_low_latency.load(Ordering::Relaxed);
        let health =
            classify_latency_health_for_mode(is_running, is_recovering, lat_total, lat_dsp, low_lat);

        MicMeterSnapshot {
            running: is_running,
            muted: self.muted.load(Ordering::Relaxed),
            input_db: f32::from_bits(self.input_db_bits.load(Ordering::Relaxed)),
            output_db: f32::from_bits(self.output_db_bits.load(Ordering::Relaxed)),
            noise_floor_db: f32::from_bits(self.noise_floor_bits.load(Ordering::Relaxed)),
            gate_open: self.gate_open.load(Ordering::Relaxed),
            gain_reduction_db: f32::from_bits(self.gain_reduction_bits.load(Ordering::Relaxed)),
            deesser_gr_db: f32::from_bits(self.deesser_gr_bits.load(Ordering::Relaxed)),
            agc_gain_db: f32::from_bits(self.agc_gain_bits.load(Ordering::Relaxed)),
            lufs_short: f32::from_bits(self.lufs_bits.load(Ordering::Relaxed)),
            vad_prob: f32::from_bits(self.vad_prob_bits.load(Ordering::Relaxed)),
            lsnr_db: f32::from_bits(self.lsnr_db_bits.load(Ordering::Relaxed)),
            primary_speaker_prob: f32::from_bits(self.primary_prob_bits.load(Ordering::Relaxed)),
            monitoring: self.monitoring.load(Ordering::Relaxed),
            route_status: self.route_status.lock().map(|g| g.clone()).unwrap_or_default(),
            latency_total_ms: lat_total,
            latency_input_ms: lat_in,
            latency_dsp_ms: lat_dsp,
            latency_algo_ms: lat_algo,
            latency_output_ms: lat_out,
            latency_health: health.to_string(),
            underrun_count: self.underrun_count.load(Ordering::Relaxed),
            backlog_trim_count: self.backlog_trim_count.load(Ordering::Relaxed),
            recovering: is_recovering,
            recovery_count: self.recovery_count.load(Ordering::Relaxed),
            last_recovery_reason: self
                .last_recovery_reason
                .lock()
                .map(|g| g.clone())
                .unwrap_or_default(),
        }
    }

    fn stop_monitor_unlocked(&self) {
        self.monitor_gen.fetch_add(1, Ordering::SeqCst);
        self.monitoring.store(false, Ordering::SeqCst);
        if let Ok(mut tx) = self.monitor_stop_tx.lock() {
            if let Some(sender) = tx.take() {
                let _ = sender.send(());
            }
        }
        if let Ok(mut j) = self.monitor_join.lock() {
            if let Some(handle) = j.take() {
                let _ = handle.join();
            }
        }
        if let Ok(mut q) = self.monitor_ring.lock() {
            q.clear();
        }
    }

    pub fn stop_monitor(&self) {
        let _mon_guard = self.monitor_lock.lock().unwrap_or_else(|e| e.into_inner());
        self.stop_monitor_unlocked();
    }

    /// Live Mic Hearing (Sidetone): plays the real-time processed 48 kHz AI Mic stream
    /// straight to the user's default headphones/speakers with zero extra DSP overhead.
    pub fn toggle_monitor(&self) -> Result<bool, String> {
        let _mon_guard = self.monitor_lock.lock().unwrap_or_else(|e| e.into_inner());
        if self.monitoring.load(Ordering::Relaxed) {
            self.stop_monitor_unlocked();
            return Ok(false);
        }
        self.stop_monitor_unlocked();
        if !self.running.load(Ordering::Relaxed) {
            return Err("Start the Mic Engine first to hear your live processed mic.".into());
        }

        // Pre-fill 24ms silence cushion so initial WASAPI callbacks start click-free
        if let Ok(mut q) = self.monitor_ring.lock() {
            q.clear();
            q.resize(1152, 0.0);
        }

        let (tx, rx) = std::sync::mpsc::channel::<()>();
        let (ready_tx, ready_rx) = std::sync::mpsc::channel::<Result<(), String>>();
        let my_gen = self.monitor_gen.fetch_add(1, Ordering::SeqCst) + 1;
        let gen_arc = self.monitor_gen.clone();
        let monitoring_flag = self.monitoring.clone();
        let ring_cb = self.monitor_ring.clone();
        let pull_cb = self.monitor_pull_samples.clone();
        let err_stop_tx = tx.clone();

        let join_handle = std::thread::spawn(move || {
            #[cfg(target_os = "linux")]
            {
                let mut pa_mon = match pulse_simple::PulseSimpleStream::open_playback(
                    None,
                    48_000,
                    2,
                    2048,
                ) {
                    Ok(s) => s,
                    Err(e) => {
                        let _ = ready_tx.send(Err(e));
                        return;
                    }
                };
                monitoring_flag.store(true, Ordering::SeqCst);
                let _ = ready_tx.send(Ok(()));

                let mut mono_buf = [0.0_f32; FRAME_SIZE];
                let mut stereo_buf = [0.0_f32; FRAME_SIZE * 2];
                while rx.try_recv().is_err() {
                    if gen_arc.load(Ordering::SeqCst) != my_gen {
                        break;
                    }
                    // Only write when the ring holds a full FRAME_SIZE of samples: partial
                    // frames used to be zero-padded, injecting hard clicks into "Hear Myself".
                    // Wait 2 ms for the DSP thread to top the ring up instead.
                    let has_frame = if let Ok(mut q) = ring_cb.lock() {
                        if q.len() >= FRAME_SIZE {
                            for slot in &mut mono_buf {
                                *slot = q.pop_front().unwrap_or(0.0);
                            }
                            true
                        } else {
                            false
                        }
                    } else {
                        false
                    };
                    if !has_frame {
                        std::thread::sleep(std::time::Duration::from_millis(2));
                        continue;
                    }
                    for i in 0..FRAME_SIZE {
                        let s = mono_buf[i];
                        stereo_buf[i * 2] = s;
                        stereo_buf[i * 2 + 1] = s;
                    }
                    if pa_mon.write_f32(&stereo_buf).is_err() {
                        let _ = err_stop_tx.send(());
                        break;
                    }
                }
                drop(pa_mon);
                let _ = &pull_cb;
                if gen_arc.load(Ordering::SeqCst) == my_gen {
                    monitoring_flag.store(false, Ordering::SeqCst);
                }
                return;
            }

            #[cfg(not(target_os = "linux"))]
            {
            let host = cpal::default_host();
            let Some(out_dev) = host.default_output_device() else {
                let _ = ready_tx.send(Err("No default speakers/headphones found".into()));
                return;
            };
            let Ok(out_cfg) = out_dev.default_output_config() else {
                let _ = ready_tx.send(Err("Failed to read default headphone/speaker config".into()));
                return;
            };

            let out_sr = out_cfg.sample_rate().0;
            let out_ch = out_cfg.channels() as usize;
            let fmt = out_cfg.sample_format();
            let ch = out_ch.max(1);
            let ratio = 48000.0_f64 / (out_sr.max(8000) as f64);

            let mut frac_pos = 0.0_f64;
            let mut cur_s = 0.0_f32;
            let mut next_s = 0.0_f32;
            let mut underrun_guard = OutputUnderrunGuard::new();

            let mut next_sample_from = move |q: &mut VecDeque<f32>| -> f32 {
                if (ratio - 1.0).abs() < 1e-6 {
                    return underrun_guard.next_sample(q).0;
                }
                while frac_pos >= 1.0 {
                    cur_s = next_s;
                    next_s = underrun_guard.next_sample(q).0;
                    frac_pos -= 1.0;
                }
                let f = frac_pos as f32;
                let out = cur_s + (next_s - cur_s) * f;
                frac_pos += ratio;
                out
            };

            let sc: cpal::StreamConfig = out_cfg.into();
            let stream = match fmt {
                SampleFormat::F32 => out_dev.build_output_stream(
                    &sc,
                    move |data: &mut [f32], _| {
                        let n_frames = data.len() / ch;
                        if n_frames > 0 {
                            let eq_48k = ((n_frames as f64) * ratio).round() as usize;
                            pull_cb.store(eq_48k.max(1), Ordering::Relaxed);
                        }
                        if let Ok(mut q) = ring_cb.lock() {
                            for frame in data.chunks_mut(ch) {
                                let s = next_sample_from(&mut q);
                                for ch_s in frame.iter_mut() {
                                    *ch_s = s;
                                }
                            }
                        } else {
                            data.fill(0.0);
                        }
                    },
                    move |e| {
                        eprintln!("Live mic monitor output error: {e}");
                        let _ = err_stop_tx.send(());
                    },
                    None,
                ),
                SampleFormat::I16 => out_dev.build_output_stream(
                    &sc,
                    move |data: &mut [i16], _| {
                        let n_frames = data.len() / ch;
                        if n_frames > 0 {
                            let eq_48k = ((n_frames as f64) * ratio).round() as usize;
                            pull_cb.store(eq_48k.max(1), Ordering::Relaxed);
                        }
                        if let Ok(mut q) = ring_cb.lock() {
                            for frame in data.chunks_mut(ch) {
                                let s = (next_sample_from(&mut q) * 32767.0)
                                    .clamp(-32768.0, 32767.0)
                                    as i16;
                                for ch_s in frame.iter_mut() {
                                    *ch_s = s;
                                }
                            }
                        } else {
                            data.fill(0);
                        }
                    },
                    move |e| {
                        eprintln!("Live mic monitor output error: {e}");
                        let _ = err_stop_tx.send(());
                    },
                    None,
                ),
                SampleFormat::I32 => out_dev.build_output_stream(
                    &sc,
                    move |data: &mut [i32], _| {
                        let n_frames = data.len() / ch;
                        if n_frames > 0 {
                            let eq_48k = ((n_frames as f64) * ratio).round() as usize;
                            pull_cb.store(eq_48k.max(1), Ordering::Relaxed);
                        }
                        if let Ok(mut q) = ring_cb.lock() {
                            for frame in data.chunks_mut(ch) {
                                let s = (next_sample_from(&mut q) as f64 * 2_147_483_647.0)
                                    .clamp(-2_147_483_648.0, 2_147_483_647.0)
                                    as i32;
                                for ch_s in frame.iter_mut() {
                                    *ch_s = s;
                                }
                            }
                        } else {
                            data.fill(0);
                        }
                    },
                    move |e| {
                        eprintln!("Live mic monitor output error: {e}");
                        let _ = err_stop_tx.send(());
                    },
                    None,
                ),
                SampleFormat::U16 => out_dev.build_output_stream(
                    &sc,
                    move |data: &mut [u16], _| {
                        let n_frames = data.len() / ch;
                        if n_frames > 0 {
                            let eq_48k = ((n_frames as f64) * ratio).round() as usize;
                            pull_cb.store(eq_48k.max(1), Ordering::Relaxed);
                        }
                        if let Ok(mut q) = ring_cb.lock() {
                            for frame in data.chunks_mut(ch) {
                                let s = ((next_sample_from(&mut q) * 32767.0) + 32768.0)
                                    .clamp(0.0, 65535.0)
                                    as u16;
                                for ch_s in frame.iter_mut() {
                                    *ch_s = s;
                                }
                            }
                        } else {
                            data.fill(32768);
                        }
                    },
                    move |e| {
                        eprintln!("Live mic monitor output error: {e}");
                        let _ = err_stop_tx.send(());
                    },
                    None,
                ),
                other => {
                    let _ = ready_tx.send(Err(format!("Unsupported monitor output format: {other:?}")));
                    return;
                }
            };

            let stream = match stream {
                Ok(s) => s,
                Err(e) => {
                    let _ = ready_tx.send(Err(format!("Failed to open headphone monitor: {e}")));
                    return;
                }
            };
            if let Err(e) = stream.play() {
                let _ = ready_tx.send(Err(format!("Failed to start headphone monitor: {e}")));
                return;
            }

            monitoring_flag.store(true, Ordering::SeqCst);
            let _ = ready_tx.send(Ok(()));
            let _ = rx.recv();
            drop(stream);
            if gen_arc.load(Ordering::SeqCst) == my_gen {
                monitoring_flag.store(false, Ordering::SeqCst);
            }
            }
        });

        let res = ready_rx
            .recv()
            .unwrap_or_else(|_| Err("Live monitor thread exited".into()));
        if res.is_ok() {
            if let Ok(mut g) = self.monitor_stop_tx.lock() {
                *g = Some(tx);
            }
            if let Ok(mut j) = self.monitor_join.lock() {
                *j = Some(join_handle);
            }
            Ok(true)
        } else {
            self.monitoring.store(false, Ordering::SeqCst);
            if let Ok(mut q) = self.monitor_ring.lock() {
                q.clear();
            }
            let _ = join_handle.join();
            Err(res.unwrap_err())
        }
    }

    fn stop_unlocked(&self) {
        self.stop_monitor();
        if let Ok(mut tx) = self.stop_tx.lock() {
            if let Some(sender) = tx.take() {
                let _ = sender.send(());
            }
        }
        if let Ok(mut j) = self.worker_join.lock() {
            if let Some(handle) = j.take() {
                let _ = handle.join();
            }
        }
        self.running.store(false, Ordering::Relaxed);
        self.has_output_stream.store(false, Ordering::Relaxed);
        self.input_buffer_ms_bits.store(0.0_f32.to_bits(), Ordering::Relaxed);
        self.dsp_frame_ms_bits.store(0.0_f32.to_bits(), Ordering::Relaxed);
        self.algo_latency_ms_bits.store(0.0_f32.to_bits(), Ordering::Relaxed);
        self.output_buffer_ms_bits.store(0.0_f32.to_bits(), Ordering::Relaxed);
        self.total_latency_ms_bits.store(0.0_f32.to_bits(), Ordering::Relaxed);
        self.input_db_bits.store((-90.0_f32).to_bits(), Ordering::Relaxed);
        self.output_db_bits.store((-90.0_f32).to_bits(), Ordering::Relaxed);
        self.gain_reduction_bits.store(0.0_f32.to_bits(), Ordering::Relaxed);
        self.deesser_gr_bits.store(0.0_f32.to_bits(), Ordering::Relaxed);
        self.agc_gain_bits.store(0.0_f32.to_bits(), Ordering::Relaxed);
        self.lufs_bits.store((-60.0_f32).to_bits(), Ordering::Relaxed);
        self.vad_prob_bits.store(0.0_f32.to_bits(), Ordering::Relaxed);
        self.lsnr_db_bits.store((-15.0_f32).to_bits(), Ordering::Relaxed);
        self.primary_prob_bits.store(0.0_f32.to_bits(), Ordering::Relaxed);
        self.gate_open.store(false, Ordering::Relaxed);
        if let Ok(mut st) = self.route_status.lock() {
            *st = "Stopped".into();
        }
    }

    pub fn stop(&self) {
        let _lifecycle = self.lifecycle_lock.lock().unwrap_or_else(|e| e.into_inner());
        self.stop_unlocked();
    }

    /// Explicit user-requested stop: disables auto-recovery until the user starts the mic again.
    pub fn set_user_stopped(&self) {
        let _lifecycle = self.lifecycle_lock.lock().unwrap_or_else(|e| e.into_inner());
        self.desired_running.store(false, Ordering::SeqCst);
        self.recovering.store(false, Ordering::SeqCst);
        self.stream_error_flag.store(false, Ordering::SeqCst);
        self.stop_unlocked();
    }

    /// Tears down a dead/stalled stream while keeping `desired_running = true` so the watchdog recovers it.
    pub fn stop_for_recovery(&self, reason: &str) {
        let _lifecycle = self.lifecycle_lock.lock().unwrap_or_else(|e| e.into_inner());
        self.recovering.store(true, Ordering::SeqCst);
        self.stop_unlocked();
        if let Ok(mut st) = self.route_status.lock() {
            *st = format!("Auto-recovering: {reason}");
        }
    }

    /// Cleanly tears down a faulted hardware stream when auto-recovery is disabled so UI accurately shows stopped/faulted.
    pub fn mark_stream_faulted(&self, reason: &str) {
        let _lifecycle = self.lifecycle_lock.lock().unwrap_or_else(|e| e.into_inner());
        self.desired_running.store(false, Ordering::SeqCst);
        self.recovering.store(false, Ordering::SeqCst);
        self.stop_unlocked();
        if let Ok(mut st) = self.route_status.lock() {
            *st = format!("Fault: {reason}");
        }
    }

    pub fn wants_running(&self) -> bool {
        self.desired_running.load(Ordering::Relaxed)
    }

    pub fn is_running(&self) -> bool {
        self.running.load(Ordering::Relaxed)
    }

    pub fn is_recovering(&self) -> bool {
        self.recovering.load(Ordering::Relaxed)
    }

    pub fn mark_recovering(&self, active: bool, status_msg: Option<&str>) {
        self.recovering.store(active, Ordering::SeqCst);
        if let Some(msg) = status_msg {
            if let Ok(mut st) = self.route_status.lock() {
                *st = msg.to_string();
            }
        }
    }

    pub fn take_stream_fault(&self) -> Option<String> {
        if self.stream_error_flag.swap(false, Ordering::SeqCst) {
            let msg = self
                .last_stream_error
                .lock()
                .ok()
                .and_then(|mut g| g.take())
                .unwrap_or_else(|| "Audio stream interrupted".into());
            Some(msg)
        } else {
            None
        }
    }

    pub fn audio_heartbeat_ticks(&self) -> (u64, u64, bool) {
        (
            self.input_callback_ticks.load(Ordering::Relaxed),
            self.output_callback_ticks.load(Ordering::Relaxed),
            self.has_output_stream.load(Ordering::Relaxed),
        )
    }

    pub fn requested_devices(&self) -> (Option<String>, Option<String>) {
        let inp = self
            .last_requested_input
            .lock()
            .ok()
            .and_then(|g| g.clone());
        let outp = self
            .last_requested_output
            .lock()
            .ok()
            .and_then(|g| g.clone());
        (inp, outp)
    }

    pub fn reset_health_counters(&self) {
        self.underrun_count.store(0, Ordering::Relaxed);
        self.backlog_trim_count.store(0, Ordering::Relaxed);
    }

    pub fn recovery_count(&self) -> u32 {
        self.recovery_count.load(Ordering::Relaxed)
    }

    /// Attempts to reconnect the user's exact requested mic & output cable after sleep/wake or USB hot-plug.
    /// If the user's pinned USB mic is still unplugged, returns `Err` without falling back to a wrong mic.
    pub fn attempt_auto_recovery(&self, reason: &str) -> Result<String, String> {
        if !self.wants_running() {
            self.recovering.store(false, Ordering::SeqCst);
            return Err("Mic engine is stopped by user".into());
        }

        let (req_in, req_out) = self.requested_devices();

        if let Some(ref pinned_in) = req_in {
            let available_ins = Self::list_input_devices();
            if !available_ins.iter().any(|d| d.name == *pinned_in) {
                let wait_msg = format!("Waiting for '{pinned_in}' to reconnect...");
                self.mark_recovering(true, Some(&wait_msg));
                return Err(wait_msg);
            }
        } else if Self::list_input_devices().is_empty() {
            let wait_msg = "Waiting for an audio input device...".to_string();
            self.mark_recovering(true, Some(&wait_msg));
            return Err(wait_msg);
        }

        if let Some(ref pinned_out) = req_out {
            if pinned_out != "None (Metering Only)" {
                let available_outs = Self::list_output_devices();
                if !available_outs.iter().any(|d| d.name == *pinned_out) {
                    let wait_msg = format!("Waiting for output '{pinned_out}' to reconnect...");
                    self.mark_recovering(true, Some(&wait_msg));
                    return Err(wait_msg);
                }
            }
        }

        self.mark_recovering(true, Some(&format!("Reconnecting mic ({reason})...")));
        match self.start_internal(req_in, req_out, true) {
            Ok(()) => {
                self.recovering.store(false, Ordering::SeqCst);
                self.recovery_count.fetch_add(1, Ordering::Relaxed);
                let msg = format!("Recovered mic automatically ({reason})");
                if let Ok(mut r) = self.last_recovery_reason.lock() {
                    *r = msg.clone();
                }
                Ok(msg)
            }
            Err(e) => {
                if !self.wants_running() {
                    self.recovering.store(false, Ordering::SeqCst);
                } else {
                    self.mark_recovering(true, Some(&format!("Retrying mic recovery: {e}")));
                }
                Err(e)
            }
        }
    }

    pub fn set_ultra_low_latency(&self, enabled: bool) {
        self.ultra_low_latency.store(enabled, Ordering::SeqCst);
    }

    /// Requests a live, non-destructive flush of any stale queued audio samples in the DSP & output rings.
    /// Keeps WASAPI streams 100% running with zero mic shutdown and zero dropout.
    pub fn flush_live_buffers(&self) {
        if self.running.load(Ordering::Relaxed) {
            self.flush_buffers_flag.store(true, Ordering::SeqCst);
        }
    }

    pub fn start(&self, input_name: Option<String>, output_name: Option<String>) -> Result<(), String> {
        self.start_internal(input_name, output_name, false)
    }

    fn start_internal(
        &self,
        input_name: Option<String>,
        output_name: Option<String>,
        require_desired: bool,
    ) -> Result<(), String> {
        let _lifecycle = self.lifecycle_lock.lock().unwrap_or_else(|e| e.into_inner());
        if require_desired && !self.desired_running.load(Ordering::SeqCst) {
            self.recovering.store(false, Ordering::SeqCst);
            return Err("Mic engine is stopped by user".into());
        }
        self.stop_unlocked();
        self.desired_running.store(true, Ordering::SeqCst);
        self.stream_error_flag.store(false, Ordering::SeqCst);
        if let Ok(mut e) = self.last_stream_error.lock() {
            *e = None;
        }
        if let Ok(mut ri) = self.last_requested_input.lock() {
            *ri = input_name.clone();
        }
        if let Ok(mut ro) = self.last_requested_output.lock() {
            *ro = output_name.clone();
        }
        self.input_callback_ticks.store(0, Ordering::Relaxed);
        self.output_callback_ticks.store(0, Ordering::Relaxed);

        let (tx, rx) = std::sync::mpsc::channel::<()>();
        let (ready_tx, ready_rx) = std::sync::mpsc::channel::<Result<(), String>>();

        let settings = self.settings.clone();
        let settings_version = self.settings_version.clone();
        let low_lat_flag = self.ultra_low_latency.clone();
        let muted_flag = self.muted.clone();
        let running = self.running.clone();
        let has_out_stream_flag = self.has_output_stream.clone();
        let stream_err_flag = self.stream_error_flag.clone();
        let last_stream_err = self.last_stream_error.clone();
        let in_ticks_arc = self.input_callback_ticks.clone();
        let out_ticks_arc = self.output_callback_ticks.clone();
        let in_buf_ms_bits = self.input_buffer_ms_bits.clone();
        let dsp_ms_bits = self.dsp_frame_ms_bits.clone();
        let algo_ms_bits = self.algo_latency_ms_bits.clone();
        let out_buf_ms_bits = self.output_buffer_ms_bits.clone();
        let total_lat_ms_bits = self.total_latency_ms_bits.clone();
        let underrun_cnt_arc = self.underrun_count.clone();
        let backlog_trim_arc = self.backlog_trim_count.clone();
        let flush_flag_dsp = self.flush_buffers_flag.clone();
        self.flush_buffers_flag.store(false, Ordering::SeqCst);
        let in_bits = self.input_db_bits.clone();
        let out_bits = self.output_db_bits.clone();
        let floor_bits = self.noise_floor_bits.clone();
        let gr_bits = self.gain_reduction_bits.clone();
        let ds_bits = self.deesser_gr_bits.clone();
        let agc_bits = self.agc_gain_bits.clone();
        let lufs_bits = self.lufs_bits.clone();
        let vad_bits = self.vad_prob_bits.clone();
        let lsnr_bits = self.lsnr_db_bits.clone();
        let prim_bits = self.primary_prob_bits.clone();
        let gate_open = self.gate_open.clone();
        let route_status = self.route_status.clone();
        let monitor_enabled_dsp = self.monitoring.clone();
        let monitor_ring_dsp = self.monitor_ring.clone();
        let monitor_pull_dsp = self.monitor_pull_samples.clone();

        let join_handle = std::thread::spawn(move || {
            #[cfg(target_os = "linux")]
            {
                // Direct 48 kHz F32 libpulse-simple path on Linux (PipeWire & PulseAudio):
                // bypasses the ALSA bridge completely so streams bind strictly to the chosen
                // physical mic and virtual sink (zero speaker echo, zero ALSA underruns).
                boost_realtime_audio_thread();

                let in_node = Self::resolve_linux_physical_mic_node(input_name.as_deref());
                let in_label = input_name
                    .clone()
                    .filter(|s| !s.trim().is_empty())
                    .unwrap_or_else(|| "Default Mic".into());

                let wanted_out = output_name
                    .as_deref()
                    .filter(|n| !n.is_empty() && *n != "None (Metering Only)");
                let out_node = wanted_out
                    .and_then(|wanted| Self::resolve_linux_pulse_node("sinks", wanted));
                if wanted_out.is_some() && out_node.is_none() {
                    let _ = ready_tx.send(Err(format!(
                        "Output device '{}' not found in PipeWire/PulseAudio",
                        wanted_out.unwrap_or("")
                    )));
                    return;
                }

                // 038: load the DSP (DeepFilterNet3 + Hush + RNNoise model load takes
                // ~0.7-0.8 s) BEFORE opening pa_in/pa_out, so the capture stream never
                // sits open buffering stale USB mic audio during model load. The invalid
                // output-device check above still fails fast before any model loading.
                let mut dsp = MicDspProcessor::new();
                let mut cached_ver = settings_version.load(Ordering::Relaxed);
                let mut cfg_snapshot = settings
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .clone();
                let silent_in = [0.0_f32; FRAME_SIZE];
                let mut silent_out = [0.0_f32; FRAME_SIZE];
                for _ in 0..3 {
                    dsp.process_frame(&silent_in, &mut silent_out, &cfg_snapshot, cached_ver);
                }

                let mut pa_in = match pulse_simple::PulseSimpleStream::open_record(
                    in_node.as_deref(),
                    48_000,
                    1,
                    FRAME_SIZE as u32,
                ) {
                    Ok(s) => s,
                    Err(e) => {
                        let _ = ready_tx.send(Err(e));
                        return;
                    }
                };

                let mut pa_out = if let Some(ref sink) = out_node {
                    match pulse_simple::PulseSimpleStream::open_playback(
                        Some(sink.as_str()),
                        48_000,
                        2,
                        2400,
                    ) {
                        Ok(s) => Some(s),
                        Err(e) => {
                            let _ = ready_tx.send(Err(e));
                            return;
                        }
                    }
                } else {
                    None
                };

                // 038: drop anything PipeWire buffered during the open handshake so the
                // first read_f32 is guaranteed fresh real-time audio (0 ms stale).
                let _ = pa_in.flush();

                let _ = (
                    &low_lat_flag,
                    &underrun_cnt_arc,
                    &backlog_trim_arc,
                    &flush_flag_dsp,
                    &monitor_pull_dsp,
                );
                let has_out = pa_out.is_some();
                has_out_stream_flag.store(has_out, Ordering::SeqCst);
                running.store(true, Ordering::Relaxed);
                if let Ok(mut rs) = route_status.lock() {
                    *rs = match wanted_out {
                        Some(o) => format!(
                            "{in_label} (48000 Hz PipeWire) -> Dedicated Thread [DeepFilterNet3+RNNoise+Hush-AVX2] -> {o} (48000 Hz F32 Direct)"
                        ),
                        None => format!(
                            "{in_label} (48000 Hz PipeWire) -> Dedicated Thread [DeepFilterNet3+RNNoise+Hush-AVX2] (Metering Only)"
                        ),
                    };
                }
                let _ = ready_tx.send(Ok(()));

                let mut frame_in = [0.0_f32; FRAME_SIZE];
                let mut frame_out = [0.0_f32; FRAME_SIZE];
                let mut stereo_out = [0.0_f32; FRAME_SIZE * 2];
                let mut dsp_ms_ema: f32 = 1.0;

                // Clock-drift compensation state (035): hardware mic clock vs
                // PipeWire software sink clock drift empty (static) or overflows the
                // playback buffer. Polled every 20 frames (~200 ms) to keep the hot
                // loop free of FFI latency queries.
                let silent_stereo = [0.0_f32; FRAME_SIZE * 2];
                let mut drift_stereo: Vec<f32> = Vec::with_capacity((FRAME_SIZE + 2) * 2);
                let mut cached_out_lat_ms: f32 = 50.0;
                let mut cached_in_lat_ms: f32 = 21.3;
                let mut drift_poll_counter: u32 = 0;

                loop {
                    if rx.try_recv().is_ok() {
                        break;
                    }
                    if let Err(err) = pa_in.read_f32(&mut frame_in) {
                        if let Ok(mut m) = last_stream_err.lock() {
                            *m = Some(err);
                        }
                        stream_err_flag.store(true, Ordering::SeqCst);
                        break;
                    }
                    in_ticks_arc.fetch_add(1, Ordering::Relaxed);

                    // Unity 1.0x input gain: no pre-DSP multiplier. Hardware gain around 80% is
                    // already clean, so samples pass through untouched and cannot clip before the
                    // DSP chain (the -1.0 dBTP limiter at the end stays the only guard).
                    let mut in_peak = 0.0_f32;
                    for s in &frame_in {
                        in_peak = in_peak.max(s.abs());
                    }
                    in_bits.store((20.0 * (in_peak + 1e-6).log10()).to_bits(), Ordering::Relaxed);

                    let ver = settings_version.load(Ordering::Relaxed);
                    if ver != cached_ver {
                        cfg_snapshot = settings
                            .lock()
                            .unwrap_or_else(|e| e.into_inner())
                            .clone();
                        cached_ver = ver;
                    }

                    let t0 = std::time::Instant::now();
                    dsp.process_frame(&frame_in, &mut frame_out, &cfg_snapshot, ver);
                    let frame_ms = t0.elapsed().as_secs_f32() * 1000.0;
                    dsp_ms_ema = dsp_ms_ema * 0.80 + frame_ms * 0.20;

                    if muted_flag.load(Ordering::Relaxed) {
                        frame_out.fill(0.0);
                    }

                    let mut out_peak = 0.0_f32;
                    for (i, &s) in frame_out.iter().enumerate() {
                        out_peak = out_peak.max(s.abs());
                        stereo_out[i * 2] = s;
                        stereo_out[i * 2 + 1] = s;
                    }

                    if let Some(ref mut out_s) = pa_out {
                        drift_poll_counter += 1;
                        if drift_poll_counter >= 20 {
                            drift_poll_counter = 0;
                            if let Some(l) = out_s.get_latency_ms() {
                                cached_out_lat_ms = l;
                            }
                            if let Some(l) = pa_in.get_latency_ms() {
                                cached_in_lat_ms = l;
                            }
                        }
                        let is_silent_frame = out_peak < SILENCE_PEAK_THRESHOLD;
                        let mut write_failed: Option<String> = None;
                        match decide_linux_drift_action(
                            cached_out_lat_ms,
                            cached_in_lat_ms,
                            is_silent_frame,
                        ) {
                            LinuxDriftAction::Normal => {
                                if let Err(err) = out_s.write_f32(&stereo_out) {
                                    write_failed = Some(err);
                                }
                            }
                            LinuxDriftAction::PadSilenceFrame => {
                                if let Err(err) = out_s.write_f32(&stereo_out) {
                                    write_failed = Some(err);
                                } else if let Err(err) = out_s.write_f32(&silent_stereo) {
                                    write_failed = Some(err);
                                }
                                backlog_trim_arc.fetch_add(1, Ordering::Relaxed);
                                cached_out_lat_ms += 10.0;
                            }
                            LinuxDriftAction::DropSilenceFrame => {
                                // Skip writing this silent frame (zero audible artifact).
                                backlog_trim_arc.fetch_add(1, Ordering::Relaxed);
                                cached_out_lat_ms = (cached_out_lat_ms - 10.0).max(0.0);
                            }
                            LinuxDriftAction::MicroStretch => {
                                resample_mono_to_stereo_frame(
                                    &frame_out,
                                    FRAME_SIZE + 1,
                                    &mut drift_stereo,
                                );
                                if let Err(err) = out_s.write_f32(&drift_stereo) {
                                    write_failed = Some(err);
                                }
                                backlog_trim_arc.fetch_add(1, Ordering::Relaxed);
                                cached_out_lat_ms += 0.02;
                            }
                            LinuxDriftAction::MicroShrink => {
                                resample_mono_to_stereo_frame(
                                    &frame_out,
                                    FRAME_SIZE - 1,
                                    &mut drift_stereo,
                                );
                                if let Err(err) = out_s.write_f32(&drift_stereo) {
                                    write_failed = Some(err);
                                }
                                backlog_trim_arc.fetch_add(1, Ordering::Relaxed);
                                cached_out_lat_ms = (cached_out_lat_ms - 0.02).max(0.0);
                            }
                            LinuxDriftAction::EmergencyFlush => {
                                let _ = out_s.flush();
                                let _ = pa_in.flush();
                                if let Err(err) = out_s.write_f32(&silent_stereo) {
                                    write_failed = Some(err);
                                } else if let Err(err) = out_s.write_f32(&silent_stereo) {
                                    write_failed = Some(err);
                                }
                                backlog_trim_arc.fetch_add(1, Ordering::Relaxed);
                                cached_out_lat_ms = 50.0;
                                cached_in_lat_ms = 21.3;
                            }
                        }
                        if let Some(err) = write_failed {
                            if let Ok(mut m) = last_stream_err.lock() {
                                *m = Some(err);
                            }
                            stream_err_flag.store(true, Ordering::SeqCst);
                            break;
                        }
                        out_ticks_arc.fetch_add(1, Ordering::Relaxed);
                    }

                    if monitor_enabled_dsp.load(Ordering::Relaxed) {
                        if let Ok(mut mq) = monitor_ring_dsp.lock() {
                            if mq.len() > FRAME_SIZE * 4 {
                                let drop_n = mq.len() - FRAME_SIZE * 2;
                                for _ in 0..drop_n {
                                    mq.pop_front();
                                }
                            }
                            mq.extend(frame_out.iter().copied());
                        }
                    }

                    out_bits.store((20.0 * (out_peak + 1e-6).log10()).to_bits(), Ordering::Relaxed);
                    floor_bits.store(
                        (20.0 * (dsp.noise_floor_rms + 1e-6).log10()).to_bits(),
                        Ordering::Relaxed,
                    );
                    gr_bits.store(dsp.last_gain_reduction_db.to_bits(), Ordering::Relaxed);
                    ds_bits.store(dsp.deess_gr_db.to_bits(), Ordering::Relaxed);
                    agc_bits.store(dsp.agc_gain_db.to_bits(), Ordering::Relaxed);
                    lufs_bits.store(dsp.last_lufs.to_bits(), Ordering::Relaxed);
                    vad_bits.store(dsp.last_vad_prob.to_bits(), Ordering::Relaxed);
                    lsnr_bits.store(dsp.last_lsnr_db.to_bits(), Ordering::Relaxed);
                    prim_bits.store(dsp.last_primary_prob.to_bits(), Ordering::Relaxed);
                    gate_open.store(dsp.last_gate_open, Ordering::Relaxed);

                    let algo_ms = estimate_algo_latency_ms(&cfg_snapshot);
                    let in_ms = 10.0_f32;
                    let out_ms = if has_out { 10.0_f32 } else { 0.0_f32 };
                    let total_ms = in_ms + dsp_ms_ema + algo_ms + out_ms;
                    in_buf_ms_bits.store(in_ms.to_bits(), Ordering::Relaxed);
                    dsp_ms_bits.store(dsp_ms_ema.to_bits(), Ordering::Relaxed);
                    algo_ms_bits.store(algo_ms.to_bits(), Ordering::Relaxed);
                    out_buf_ms_bits.store(out_ms.to_bits(), Ordering::Relaxed);
                    total_lat_ms_bits.store(total_ms.to_bits(), Ordering::Relaxed);
                }

                drop(pa_out);
                drop(pa_in);
                has_out_stream_flag.store(false, Ordering::SeqCst);
                running.store(false, Ordering::Relaxed);
                return;
            }

            #[cfg(not(target_os = "linux"))]
            {
            let host = cpal::default_host();

            #[cfg(target_os = "linux")]
            let (in_dev, in_dev_name) = {
                if let Some(ref wanted) = input_name {
                    if let Some(node) = Self::resolve_linux_pulse_node("sources", wanted) {
                        std::env::set_var("PULSE_SOURCE", &node);
                    }
                }
                let pick_linux_input = || {
                    let devs: Vec<cpal::Device> =
                        host.input_devices().ok().map(|d| d.collect()).unwrap_or_default();
                    for target in ["pulse", "pipewire", "default"] {
                        if let Some(d) = devs
                            .iter()
                            .find(|d| d.name().ok().as_deref() == Some(target))
                        {
                            return Some(d.clone());
                        }
                    }
                    host.default_input_device()
                };
                let pulse_bridge = pick_linux_input();
                let label = input_name
                    .clone()
                    .filter(|s| !s.trim().is_empty())
                    .or_else(|| pulse_bridge.as_ref().and_then(|d| d.name().ok()))
                    .unwrap_or_else(|| "Mic".into());
                (pulse_bridge, label)
            };

            #[cfg(not(target_os = "linux"))]
            let (in_dev, in_dev_name) = {
                let dev = if let Some(ref name) = input_name {
                    host.input_devices()
                        .ok()
                        .and_then(|mut ds| {
                            ds.find(|d| d.name().ok().as_deref() == Some(name.as_str()))
                        })
                        .or_else(|| host.default_input_device())
                } else {
                    host.default_input_device()
                };
                let label = dev
                    .as_ref()
                    .and_then(|d| d.name().ok())
                    .unwrap_or_else(|| "Mic".into());
                (dev, label)
            };

            let Some(in_dev) = in_dev else {
                let _ = ready_tx.send(Err("No input microphone device found".into()));
                return;
            };

            let in_cfg = {
                #[cfg(target_os = "linux")]
                {
                    // Prefer PipeWire's native 48 kHz F32 config to avoid 44.1 <-> 48 kHz resampling jitter
                    let preferred_48k = in_dev.supported_input_configs().ok().and_then(|cfgs| {
                        cfgs.filter(|r| {
                            r.min_sample_rate().0 <= 48_000 && r.max_sample_rate().0 >= 48_000
                        })
                        .find(|r| r.sample_format() == SampleFormat::F32)
                        .map(|r| r.with_sample_rate(cpal::SampleRate(48_000)))
                    });
                    match preferred_48k {
                        Some(c) => c,
                        None => match in_dev.default_input_config() {
                            Ok(c) => c,
                            Err(e) => {
                                let _ = ready_tx.send(Err(format!("Input config error: {e}")));
                                return;
                            }
                        },
                    }
                }
                #[cfg(not(target_os = "linux"))]
                match in_dev.default_input_config() {
                    Ok(c) => c,
                    Err(e) => {
                        let _ = ready_tx.send(Err(format!("Input config error: {e}")));
                        return;
                    }
                }
            };

            let in_sr = in_cfg.sample_rate().0;
            let in_ch = in_cfg.channels() as usize;
            let in_fmt = in_cfg.sample_format();

            let wanted_out = output_name
                .as_deref()
                .filter(|n| !n.is_empty() && *n != "None (Metering Only)");

            let out_setup = if let Some(out_name) = wanted_out {
                // Auto-sync virtual cables (especially bit-perfect VB-Audio Hi-Fi Cable / "Stream Audio")
                // so Render & Capture endpoints run at identical 48 kHz stereo before opening WASAPI output.
                if let Ok(true) = crate::router::cable::ensure_virtual_cable_matched_48k(out_name) {
                    std::thread::sleep(std::time::Duration::from_millis(150));
                }
                let out_dev = {
                    #[cfg(target_os = "linux")]
                    {
                        if let Some(node) = Self::resolve_linux_pulse_node("sinks", out_name) {
                            std::env::set_var("PULSE_SINK", &node);
                        }
                        let devs: Vec<cpal::Device> =
                            host.output_devices().ok().map(|d| d.collect()).unwrap_or_default();
                        let mut picked = None;
                        for target in ["pulse", "pipewire", "default"] {
                            if let Some(d) = devs
                                .iter()
                                .find(|d| d.name().ok().as_deref() == Some(target))
                            {
                                picked = Some(d.clone());
                                break;
                            }
                        }
                        picked.or_else(|| host.default_output_device())
                    }
                    #[cfg(not(target_os = "linux"))]
                    {
                        host.output_devices()
                            .ok()
                            .and_then(|mut ds| ds.find(|d| d.name().ok().as_deref() == Some(out_name)))
                    }
                };
                match out_dev {
                    Some(dev) => {
                        #[cfg(target_os = "linux")]
                        let chosen_out_cfg = dev
                            .supported_output_configs()
                            .ok()
                            .and_then(|cfgs| {
                                cfgs.filter(|r| {
                                    r.min_sample_rate().0 <= 48_000
                                        && r.max_sample_rate().0 >= 48_000
                                })
                                .find(|r| r.sample_format() == SampleFormat::F32)
                                .map(|r| r.with_sample_rate(cpal::SampleRate(48_000)))
                            })
                            .map(Ok)
                            .unwrap_or_else(|| dev.default_output_config());
                        #[cfg(not(target_os = "linux"))]
                        let chosen_out_cfg = dev.default_output_config();

                        match chosen_out_cfg {
                            Ok(cfg) => Some((dev, cfg, out_name.to_string())),
                            Err(e) => {
                                let _ = ready_tx
                                    .send(Err(format!("Failed to open output '{out_name}': {e}")));
                                return;
                            }
                        }
                    }
                    None => {
                        let _ = ready_tx.send(Err(format!("Output device '{out_name}' not found")));
                        return;
                    }
                }
            } else {
                None
            };

            let out_sr = out_setup
                .as_ref()
                .map(|(_, c, _)| c.sample_rate().0)
                .unwrap_or(48000);
            let out_setup_exists = out_setup.is_some();

            // DECOUPLED REAL-TIME ARCHITECTURE:
            // WASAPI Input Callback -> raw_in_queue -> Dedicated DSP Thread -> out_ring -> WASAPI Output Callback!
            // Neither WASAPI callback EVER waits on neural nets or EQ!
            let raw_pair: Arc<(Mutex<VecDeque<f32>>, Condvar)> =
                Arc::new((Mutex::new(VecDeque::with_capacity(24000)), Condvar::new()));
            let raw_pair_in = raw_pair.clone();
            let raw_pair_dsp = raw_pair.clone();

            let out_ring: Arc<Mutex<VecDeque<f32>>> =
                Arc::new(Mutex::new(VecDeque::with_capacity(24000)));
            let out_ring_dsp = out_ring.clone();

            // Live hardware WASAPI burst-size telemetry (in device frames) so the ring cushion
            // automatically adapts to 10ms, 18ms, or 20ms USB/virtual-cable callback intervals.
            let in_burst_samples: Arc<AtomicUsize> = Arc::new(AtomicUsize::new(0));
            let out_pull_samples: Arc<AtomicUsize> = Arc::new(AtomicUsize::new(0));
            let in_burst_dsp = in_burst_samples.clone();
            let out_pull_dsp = out_pull_samples.clone();
            let underrun_cnt_dsp = underrun_cnt_arc.clone();

            let stop_worker = Arc::new(AtomicBool::new(false));
            let stop_worker_dsp = stop_worker.clone();
            let low_lat_dsp = low_lat_flag.clone();
            let (dsp_ready_tx, dsp_ready_rx) = std::sync::mpsc::channel::<()>();

            // Spawn Dedicated Real-Time DSP Worker Thread (boosted priority + pre-warmed BEFORE WASAPI starts!)
            let dsp_worker = std::thread::spawn(move || {
                boost_realtime_audio_thread();
                let mut in_resampler = LinearResampler::new(in_sr, 48000);
                let mut out_resampler = LinearResampler::new(48000, out_sr);
                let mut dsp = MicDspProcessor::new();

                // Pre-warm DeepFilterNet3 + Hush + RNNoise with 3 silent frames so startup never stalls!
                let mut cached_ver = settings_version.load(Ordering::Relaxed);
                let mut cfg_snapshot = settings
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .clone();
                let silent_in = [0.0_f32; FRAME_SIZE];
                let mut silent_out = [0.0_f32; FRAME_SIZE];
                for _ in 0..3 {
                    dsp.process_frame(&silent_in, &mut silent_out, &cfg_snapshot, cached_ver);
                }

                let _ = dsp_ready_tx.send(());
                let max_chunk_in = ((in_sr as usize) * 25 / 1000).clamp(960, 4800);
                let mut accum_48k: VecDeque<f32> = VecDeque::with_capacity(3072);
                let mut chunk_tmp: Vec<f32> = Vec::with_capacity(max_chunk_in);
                let mut buf_48k: Vec<f32> = Vec::with_capacity(2048);
                let mut out_48k_all: Vec<f32> = Vec::with_capacity(2400);
                let mut out_final: Vec<f32> = Vec::with_capacity(2560);
                let mut dsp_ms_ema: f32 = 1.0;
                let mut in_buf_ms_ema: f32 = -1.0;
                let mut out_ring_ms_ema: f32 = -1.0;
                let mut in_burst_env_raw: f32 = (in_sr as f32) * 0.010;
                let mut burst_env_out_sr: f32 = (out_sr as f32) * 0.010;
                let mut adaptive_pad =
                    AdaptiveUnderrunPad::new(underrun_cnt_dsp.load(Ordering::Relaxed));
                let has_out_device = out_setup_exists;

                while !stop_worker_dsp.load(Ordering::Relaxed) {
                    chunk_tmp.clear();
                    let low_lat = low_lat_dsp.load(Ordering::Relaxed);
                    let raw_in_burst = in_burst_dsp.load(Ordering::Relaxed);
                    if raw_in_burst > 0 {
                        let clamped_in = (raw_in_burst as f32)
                            .min((in_sr as f32) * (MAX_TRACKED_BURST_MS / 1000.0));
                        if clamped_in > in_burst_env_raw {
                            in_burst_env_raw = clamped_in;
                        } else {
                            in_burst_env_raw =
                                in_burst_env_raw * BURST_ENV_DECAY + clamped_in * BURST_ENV_SMOOTH;
                        }
                    }
                    let observed_in_burst_raw = in_burst_env_raw.round() as usize;

                    let raw_in_depth_samples: usize;
                    let do_flush: bool;
                    {
                        let (lock, cvar) = &*raw_pair_dsp;
                        let mut q = lock.lock().unwrap_or_else(|e| e.into_inner());
                        while q.is_empty()
                            && !flush_flag_dsp.load(Ordering::Relaxed)
                            && !stop_worker_dsp.load(Ordering::Relaxed)
                        {
                            let (guard, _) = cvar
                                .wait_timeout(q, std::time::Duration::from_millis(12))
                                .unwrap_or_else(|e| e.into_inner());
                            q = guard;
                        }
                        do_flush = flush_flag_dsp.swap(false, Ordering::SeqCst);
                        if do_flush {
                            let keep_in = ((in_sr as usize) * 10 / 1000)
                                .max(480)
                                .max(observed_in_burst_raw);
                            if q.len() > keep_in {
                                let drop_n = q.len() - keep_in;
                                for _ in 0..drop_n {
                                    q.pop_front();
                                }
                                backlog_trim_arc.fetch_add(1, Ordering::Relaxed);
                            }
                        }

                        // Snap back to live audio if an OS/game stall ever backed up raw input,
                        // while never falsely trimming normal 18-20ms hardware capture bursts.
                        if trim_stale_input_backlog(
                            &mut q,
                            in_sr as usize,
                            low_lat,
                            observed_in_burst_raw,
                        ) > 0
                        {
                            backlog_trim_arc.fetch_add(1, Ordering::Relaxed);
                        }
                        raw_in_depth_samples = q.len();
                        while let Some(s) = q.pop_front() {
                            chunk_tmp.push(s);
                            if chunk_tmp.len() >= max_chunk_in {
                                break;
                            }
                        }
                    }

                    // Non-destructive live buffer flush (e.g. after Windows wake):
                    // runs outside raw_pair_dsp lock so the WASAPI input callback is never stalled.
                    if do_flush {
                        adaptive_pad.reset(underrun_cnt_dsp.load(Ordering::Relaxed));
                        if accum_48k.len() > FRAME_SIZE {
                            let drop_a = accum_48k.len() - FRAME_SIZE;
                            for _ in 0..drop_a {
                                accum_48k.pop_front();
                            }
                        }
                        if let Ok(mut oq) = out_ring_dsp.lock() {
                            let keep_out = compute_target_post_push_samples(
                                out_sr as usize,
                                low_lat,
                                burst_env_out_sr.round() as usize,
                                0.0,
                            );
                            if oq.len() > keep_out {
                                let anchor = oq.front().copied().unwrap_or(0.0);
                                let drop_o = oq.len() - keep_out;
                                for _ in 0..drop_o {
                                    oq.pop_front();
                                }
                                let fade_len = 32.min(oq.len());
                                for i in 0..fade_len {
                                    let t = (i + 1) as f32 / (fade_len as f32 + 1.0);
                                    oq[i] = anchor * (1.0 - t) + oq[i] * t;
                                }
                            }
                        }
                        if monitor_enabled_dsp.load(Ordering::Relaxed) {
                            if let Ok(mut mq) = monitor_ring_dsp.lock() {
                                let mon_pull = monitor_pull_dsp.load(Ordering::Relaxed);
                                let keep_mon = compute_target_post_push_samples(
                                    48000,
                                    low_lat,
                                    mon_pull.max(FRAME_SIZE),
                                    0.0,
                                );
                                if mq.len() > keep_mon {
                                    let anchor = mq.front().copied().unwrap_or(0.0);
                                    let drop_m = mq.len() - keep_mon;
                                    for _ in 0..drop_m {
                                        mq.pop_front();
                                    }
                                    let fade_len = 32.min(mq.len());
                                    for i in 0..fade_len {
                                        let t = (i + 1) as f32 / (fade_len as f32 + 1.0);
                                        mq[i] = anchor * (1.0 - t) + mq[i] * t;
                                    }
                                }
                            }
                        }
                    }

                    if chunk_tmp.is_empty() {
                        continue;
                    }

                    let mut in_peak = 0.0_f32;
                    for &s in &chunk_tmp {
                        in_peak = in_peak.max(s.abs());
                    }
                    in_bits.store((20.0 * (in_peak + 1e-6).log10()).to_bits(), Ordering::Relaxed);

                    buf_48k.clear();
                    in_resampler.process(&chunk_tmp, &mut buf_48k);

                    accum_48k.extend(buf_48k.iter().copied());
                    // Prevent unbounded accumulation inside the 48kHz staging buffer while allowing
                    // normal 18-25ms bursts plus up to 10ms of framing remainder without false drops.
                    let max_accum = FRAME_SIZE * 5;
                    if accum_48k.len() > max_accum {
                        let drop_n = accum_48k.len() - FRAME_SIZE;
                        for _ in 0..drop_n {
                            accum_48k.pop_front();
                        }
                        backlog_trim_arc.fetch_add(1, Ordering::Relaxed);
                    }

                    let ver = settings_version.load(Ordering::Relaxed);
                    if ver != cached_ver {
                        cfg_snapshot = settings
                            .lock()
                            .unwrap_or_else(|e| e.into_inner())
                            .clone();
                        cached_ver = ver;
                    }

                    out_48k_all.clear();
                    let mut out_peak = 0.0_f32;
                    let is_muted = muted_flag.load(Ordering::Relaxed);

                    while accum_48k.len() >= FRAME_SIZE {
                        let mut frame_in = [0.0_f32; FRAME_SIZE];
                        for s in &mut frame_in {
                            *s = accum_48k.pop_front().unwrap_or(0.0);
                        }
                        let mut frame_out = [0.0_f32; FRAME_SIZE];
                        let t0 = std::time::Instant::now();
                        dsp.process_frame(&frame_in, &mut frame_out, &cfg_snapshot, ver);
                        let frame_ms = t0.elapsed().as_secs_f32() * 1000.0;
                        dsp_ms_ema = dsp_ms_ema * 0.80 + frame_ms * 0.20;
                        if is_muted {
                            frame_out.fill(0.0);
                        }
                        for &s in &frame_out {
                            out_peak = out_peak.max(s.abs());
                        }
                        out_48k_all.extend_from_slice(&frame_out);
                    }

                    if !out_48k_all.is_empty() {
                        out_bits
                            .store((20.0 * (out_peak + 1e-6).log10()).to_bits(), Ordering::Relaxed);
                        floor_bits.store(
                            (20.0 * (dsp.noise_floor_rms + 1e-6).log10()).to_bits(),
                            Ordering::Relaxed,
                        );
                        gr_bits.store(dsp.last_gain_reduction_db.to_bits(), Ordering::Relaxed);
                        ds_bits.store(dsp.deess_gr_db.to_bits(), Ordering::Relaxed);
                        agc_bits.store(dsp.agc_gain_db.to_bits(), Ordering::Relaxed);
                        lufs_bits.store(dsp.last_lufs.to_bits(), Ordering::Relaxed);
                        vad_bits.store(dsp.last_vad_prob.to_bits(), Ordering::Relaxed);
                        lsnr_bits.store(dsp.last_lsnr_db.to_bits(), Ordering::Relaxed);
                        prim_bits.store(dsp.last_primary_prob.to_bits(), Ordering::Relaxed);
                        gate_open.store(dsp.last_gate_open, Ordering::Relaxed);

                        out_final.clear();
                        out_resampler.process(&out_48k_all, &mut out_final);

                        // Track hardware burst envelope (max of resampled input burst & output pull)
                        let in_burst_out = ((in_burst_env_raw as f64)
                            * (out_sr.max(8000) as f64)
                            / (in_sr.max(8000) as f64))
                            as f32;
                        let out_pull_now = out_pull_dsp.load(Ordering::Relaxed) as f32;
                        let max_burst_samples =
                            (out_sr.max(8000) as f32) * (MAX_TRACKED_BURST_MS / 1000.0);
                        let instant_burst_out = in_burst_out
                            .max(out_pull_now)
                            .max(out_final.len() as f32)
                            .min(max_burst_samples);
                        if instant_burst_out > burst_env_out_sr {
                            burst_env_out_sr = instant_burst_out;
                        } else {
                            burst_env_out_sr = burst_env_out_sr * BURST_ENV_DECAY
                                + instant_burst_out * BURST_ENV_SMOOTH;
                        }
                        let pad_ms = if has_out_device {
                            adaptive_pad.update(underrun_cnt_dsp.load(Ordering::Relaxed))
                        } else {
                            0.0
                        };

                        let mut out_ring_instant_ms = 0.0_f32;
                        if let Ok(mut q) = out_ring_dsp.lock() {
                            if push_with_drift_compensation_adaptive(
                                &mut q,
                                &out_final,
                                out_sr as usize,
                                low_lat,
                                out_peak,
                                burst_env_out_sr.round() as usize,
                                pad_ms,
                            ) {
                                backlog_trim_arc.fetch_add(1, Ordering::Relaxed);
                            }
                            if has_out_device {
                                // Measure true sawtooth midpoint depth (not post-push peak) for accurate latency telemetry
                                let mid_samples = q.len().saturating_sub(out_final.len() / 2);
                                out_ring_instant_ms =
                                    (mid_samples as f32 / (out_sr.max(8000) as f32)) * 1000.0;
                            }
                        }

                        // Feed live headphone sidetone directly from the processed 48 kHz stream
                        if monitor_enabled_dsp.load(Ordering::Relaxed) {
                            let mon_pull_48k = monitor_pull_dsp.load(Ordering::Relaxed);
                            let in_burst_48k = ((in_burst_env_raw as f64) * 48000.0
                                / (in_sr.max(8000) as f64))
                                .round() as usize;
                            let mon_burst = mon_pull_48k.max(in_burst_48k).max(out_48k_all.len());
                            if let Ok(mut mq) = monitor_ring_dsp.lock() {
                                let _ = push_with_drift_compensation_adaptive(
                                    &mut mq,
                                    &out_48k_all,
                                    48000,
                                    low_lat,
                                    out_peak,
                                    mon_burst,
                                    0.0,
                                );
                            }
                        }

                        // Measure true average input queueing delay (excess backlog + half the fresh burst
                        // + framing remainder) and smooth with an EMA so normal burst cadence doesn't spike.
                        let excess_raw_samples =
                            raw_in_depth_samples.saturating_sub(chunk_tmp.len());
                        let in_mid_samples = excess_raw_samples + (chunk_tmp.len() / 2);
                        let in_buf_instant_ms = (in_mid_samples as f32 / (in_sr.max(8000) as f32))
                            * 1000.0
                            + (accum_48k.len() as f32 / DSP_SAMPLE_RATE) * 1000.0;
                        if in_buf_ms_ema < 0.0 {
                            in_buf_ms_ema = in_buf_instant_ms;
                        } else {
                            in_buf_ms_ema = in_buf_ms_ema * 0.80 + in_buf_instant_ms * 0.20;
                        }
                        if out_ring_ms_ema < 0.0 || !has_out_device {
                            out_ring_ms_ema = out_ring_instant_ms;
                        } else {
                            out_ring_ms_ema = out_ring_ms_ema * 0.80 + out_ring_instant_ms * 0.20;
                        }

                        let algo_ms = estimate_algo_latency_ms(&cfg_snapshot);
                        let total_ms = in_buf_ms_ema + dsp_ms_ema + algo_ms + out_ring_ms_ema;

                        in_buf_ms_bits.store(in_buf_ms_ema.to_bits(), Ordering::Relaxed);
                        dsp_ms_bits.store(dsp_ms_ema.to_bits(), Ordering::Relaxed);
                        algo_ms_bits.store(algo_ms.to_bits(), Ordering::Relaxed);
                        out_buf_ms_bits.store(out_ring_ms_ema.to_bits(), Ordering::Relaxed);
                        total_lat_ms_bits.store(total_ms.to_bits(), Ordering::Relaxed);
                    }
                }
            });

            // Wait until DeepFilterNet3 + Hush models are fully loaded & warmed up BEFORE starting WASAPI!
            let _ = dsp_ready_rx.recv();

            // Pre-fill output ring with a burst-safe startup cushion (24ms low-lat / 32ms safe) so the
            // first 1-2 WASAPI callbacks never underrun while waiting for the first 18-20ms mic burst.
            if let Ok(mut q) = out_ring.lock() {
                let low_lat = low_lat_flag.load(Ordering::Relaxed);
                let prefill = if low_lat {
                    ((out_sr as usize) * 24 / 1000).clamp(1152, 2400)
                } else {
                    ((out_sr as usize) * 32 / 1000).clamp(1536, 3200)
                };
                q.resize(prefill, 0.0);
            }

            // On Windows WASAPI, ALWAYS use BufferSize::Default (double/triple-buffered shared mode).
            // On Linux ALSA-Pulse/PipeWire, BufferSize::Default can pull oversized uneven bursts (>25ms)
            // that drain our 24ms ring cushion, so use a steady 10ms fixed period (480 frames @ 48 kHz).
            let make_stream_cfg =
                |sup: &cpal::SupportedStreamConfig, _use_fixed: bool| -> cpal::StreamConfig {
                    #[cfg(target_os = "linux")]
                    {
                        let mut cfg: cpal::StreamConfig = sup.clone().into();
                        let frames_10ms = (cfg.sample_rate.0 / 100).clamp(240, 960);
                        cfg.buffer_size = cpal::BufferSize::Fixed(frames_10ms);
                        cfg
                    }
                    #[cfg(not(target_os = "linux"))]
                    {
                        sup.clone().into()
                    }
                };

            let want_low_lat = low_lat_flag.load(Ordering::Relaxed);
            // Generous 85ms lock-free safety ceiling in the input callback; mode-aware live trimming
            // is enforced dynamically by trim_stale_input_backlog in the DSP worker.
            let max_raw_in = ((in_sr as usize) * 85 / 1000).max(4080);

            let in_err_flag = stream_err_flag.clone();
            let in_err_msg = last_stream_err.clone();
            let in_ticks_cb = in_ticks_arc.clone();
            let in_burst_cb = in_burst_samples.clone();

            let in_stream = match in_fmt {
                SampleFormat::F32 => {
                    let pair = raw_pair_in.clone();
                    in_dev.build_input_stream(
                        &make_stream_cfg(&in_cfg, want_low_lat),
                        move |data: &[f32], _| {
                            in_ticks_cb.fetch_add(1, Ordering::Relaxed);
                            let ch = in_ch.max(1);
                            let n_frames = data.len() / ch;
                            if n_frames > 0 {
                                in_burst_cb.store(n_frames, Ordering::Relaxed);
                            }
                            let (lock, cvar) = &*pair;
                            if let Ok(mut q) = lock.lock() {
                                for frame in data.chunks(ch) {
                                    if q.len() >= max_raw_in {
                                        q.pop_front();
                                    }
                                    q.push_back(frame[0]);
                                }
                                cvar.notify_one();
                            }
                        },
                        move |err| {
                            eprintln!("Mic input error: {err}");
                            if let Ok(mut m) = in_err_msg.lock() {
                                *m = Some(format!("Mic input lost: {err}"));
                            }
                            in_err_flag.store(true, Ordering::SeqCst);
                        },
                        None,
                    )
                }
                SampleFormat::I16 => {
                    let pair = raw_pair_in.clone();
                    in_dev.build_input_stream(
                        &make_stream_cfg(&in_cfg, want_low_lat),
                        move |data: &[i16], _| {
                            in_ticks_cb.fetch_add(1, Ordering::Relaxed);
                            let ch = in_ch.max(1);
                            let n_frames = data.len() / ch;
                            if n_frames > 0 {
                                in_burst_cb.store(n_frames, Ordering::Relaxed);
                            }
                            let (lock, cvar) = &*pair;
                            if let Ok(mut q) = lock.lock() {
                                for frame in data.chunks(ch) {
                                    if q.len() >= max_raw_in {
                                        q.pop_front();
                                    }
                                    q.push_back(frame[0] as f32 / 32768.0);
                                }
                                cvar.notify_one();
                            }
                        },
                        move |err| {
                            eprintln!("Mic input error: {err}");
                            if let Ok(mut m) = in_err_msg.lock() {
                                *m = Some(format!("Mic input lost: {err}"));
                            }
                            in_err_flag.store(true, Ordering::SeqCst);
                        },
                        None,
                    )
                }
                SampleFormat::I32 => {
                    let pair = raw_pair_in.clone();
                    in_dev.build_input_stream(
                        &make_stream_cfg(&in_cfg, want_low_lat),
                        move |data: &[i32], _| {
                            in_ticks_cb.fetch_add(1, Ordering::Relaxed);
                            let ch = in_ch.max(1);
                            let n_frames = data.len() / ch;
                            if n_frames > 0 {
                                in_burst_cb.store(n_frames, Ordering::Relaxed);
                            }
                            let (lock, cvar) = &*pair;
                            if let Ok(mut q) = lock.lock() {
                                for frame in data.chunks(ch) {
                                    if q.len() >= max_raw_in {
                                        q.pop_front();
                                    }
                                    q.push_back((frame[0] as f64 / 2_147_483_648.0) as f32);
                                }
                                cvar.notify_one();
                            }
                        },
                        move |err| {
                            eprintln!("Mic input error: {err}");
                            if let Ok(mut m) = in_err_msg.lock() {
                                *m = Some(format!("Mic input lost: {err}"));
                            }
                            in_err_flag.store(true, Ordering::SeqCst);
                        },
                        None,
                    )
                }
                SampleFormat::U16 => {
                    let pair = raw_pair_in.clone();
                    in_dev.build_input_stream(
                        &make_stream_cfg(&in_cfg, want_low_lat),
                        move |data: &[u16], _| {
                            in_ticks_cb.fetch_add(1, Ordering::Relaxed);
                            let ch = in_ch.max(1);
                            let n_frames = data.len() / ch;
                            if n_frames > 0 {
                                in_burst_cb.store(n_frames, Ordering::Relaxed);
                            }
                            let (lock, cvar) = &*pair;
                            if let Ok(mut q) = lock.lock() {
                                for frame in data.chunks(ch) {
                                    if q.len() >= max_raw_in {
                                        q.pop_front();
                                    }
                                    q.push_back((frame[0] as f32 - 32768.0) / 32768.0);
                                }
                                cvar.notify_one();
                            }
                        },
                        move |err| {
                            eprintln!("Mic input error: {err}");
                            if let Ok(mut m) = in_err_msg.lock() {
                                *m = Some(format!("Mic input lost: {err}"));
                            }
                            in_err_flag.store(true, Ordering::SeqCst);
                        },
                        None,
                    )
                }
                other => {
                    stop_worker.store(true, Ordering::SeqCst);
                    raw_pair.1.notify_all();
                    let _ = dsp_worker.join();
                    let _ =
                        ready_tx.send(Err(format!("Unsupported mic sample format: {other:?}")));
                    return;
                }
            };

            let in_stream = match in_stream {
                Ok(s) => s,
                Err(e) => {
                    stop_worker.store(true, Ordering::SeqCst);
                    raw_pair.1.notify_all();
                    let _ = dsp_worker.join();
                    let _ = ready_tx.send(Err(format!("Failed to open mic stream: {e}")));
                    return;
                }
            };

            let mut out_label = "Metering Only".to_string();
            let out_stream = if let Some((out_dev, out_cfg, out_name)) = out_setup {
                let out_ch = out_cfg.channels() as usize;
                let out_fmt = out_cfg.sample_format();
                out_label = format!("{out_name} ({out_sr} Hz {out_fmt:?})");
                let ring_out = out_ring.clone();
                let out_err_flag = stream_err_flag.clone();
                let out_err_msg = last_stream_err.clone();
                let out_ticks_cb = out_ticks_arc.clone();
                let underrun_cb = underrun_cnt_arc.clone();
                let out_pull_cb = out_pull_samples.clone();

                let built = match out_fmt {
                    SampleFormat::F32 => {
                        let r1 = ring_out.clone();
                        let t1 = out_ticks_cb.clone();
                        let u1 = underrun_cb.clone();
                        let p1 = out_pull_cb.clone();
                        let ef1 = out_err_flag.clone();
                        let em1 = out_err_msg.clone();
                        let mut guard1 = OutputUnderrunGuard::new();
                        let primary = out_dev.build_output_stream(
                            &make_stream_cfg(&out_cfg, want_low_lat),
                            move |data: &mut [f32], _| {
                                t1.fetch_add(1, Ordering::Relaxed);
                                let ch = out_ch.max(1);
                                let n_frames = data.len() / ch;
                                if n_frames > 0 {
                                    p1.store(n_frames, Ordering::Relaxed);
                                }
                                if let Ok(mut q) = r1.lock() {
                                    for frame in data.chunks_mut(ch) {
                                        let (s, ur) = guard1.next_sample(&mut q);
                                        if ur {
                                            u1.fetch_add(1, Ordering::Relaxed);
                                        }
                                        for ch_s in frame.iter_mut() {
                                            *ch_s = s;
                                        }
                                    }
                                } else {
                                    data.fill(0.0);
                                }
                            },
                            move |err| {
                                eprintln!("Mic output error: {err}");
                                if let Ok(mut m) = em1.lock() {
                                    *m = Some(format!("Mic output lost: {err}"));
                                }
                                ef1.store(true, Ordering::SeqCst);
                            },
                            None,
                        );
                        primary.or_else(|_| {
                            let r2 = ring_out;
                            let mut guard2 = OutputUnderrunGuard::new();
                            out_dev.build_output_stream(
                                &make_stream_cfg(&out_cfg, false),
                                move |data: &mut [f32], _| {
                                    out_ticks_cb.fetch_add(1, Ordering::Relaxed);
                                    let ch = out_ch.max(1);
                                    let n_frames = data.len() / ch;
                                    if n_frames > 0 {
                                        out_pull_cb.store(n_frames, Ordering::Relaxed);
                                    }
                                    if let Ok(mut q) = r2.lock() {
                                        for frame in data.chunks_mut(ch) {
                                            let (s, ur) = guard2.next_sample(&mut q);
                                            if ur {
                                                underrun_cb.fetch_add(1, Ordering::Relaxed);
                                            }
                                            for ch_s in frame.iter_mut() {
                                                *ch_s = s;
                                            }
                                        }
                                    } else {
                                        data.fill(0.0);
                                    }
                                },
                                move |err| {
                                    eprintln!("Mic output error: {err}");
                                    if let Ok(mut m) = out_err_msg.lock() {
                                        *m = Some(format!("Mic output lost: {err}"));
                                    }
                                    out_err_flag.store(true, Ordering::SeqCst);
                                },
                                None,
                            )
                        })
                    }
                    SampleFormat::I16 => {
                        let r1 = ring_out.clone();
                        let t1 = out_ticks_cb.clone();
                        let u1 = underrun_cb.clone();
                        let p1 = out_pull_cb.clone();
                        let ef1 = out_err_flag.clone();
                        let em1 = out_err_msg.clone();
                        let mut guard1 = OutputUnderrunGuard::new();
                        let primary = out_dev.build_output_stream(
                            &make_stream_cfg(&out_cfg, want_low_lat),
                            move |data: &mut [i16], _| {
                                t1.fetch_add(1, Ordering::Relaxed);
                                let ch = out_ch.max(1);
                                let n_frames = data.len() / ch;
                                if n_frames > 0 {
                                    p1.store(n_frames, Ordering::Relaxed);
                                }
                                if let Ok(mut q) = r1.lock() {
                                    for frame in data.chunks_mut(ch) {
                                        let (fv, ur) = guard1.next_sample(&mut q);
                                        if ur {
                                            u1.fetch_add(1, Ordering::Relaxed);
                                        }
                                        let s = (fv * 32767.0).clamp(-32768.0, 32767.0) as i16;
                                        for ch_s in frame.iter_mut() {
                                            *ch_s = s;
                                        }
                                    }
                                } else {
                                    data.fill(0);
                                }
                            },
                            move |err| {
                                eprintln!("Mic output error: {err}");
                                if let Ok(mut m) = em1.lock() {
                                    *m = Some(format!("Mic output lost: {err}"));
                                }
                                ef1.store(true, Ordering::SeqCst);
                            },
                            None,
                        );
                        primary.or_else(|_| {
                            let r2 = ring_out;
                            let mut guard2 = OutputUnderrunGuard::new();
                            out_dev.build_output_stream(
                                &make_stream_cfg(&out_cfg, false),
                                move |data: &mut [i16], _| {
                                    out_ticks_cb.fetch_add(1, Ordering::Relaxed);
                                    let ch = out_ch.max(1);
                                    let n_frames = data.len() / ch;
                                    if n_frames > 0 {
                                        out_pull_cb.store(n_frames, Ordering::Relaxed);
                                    }
                                    if let Ok(mut q) = r2.lock() {
                                        for frame in data.chunks_mut(ch) {
                                            let (fv, ur) = guard2.next_sample(&mut q);
                                            if ur {
                                                underrun_cb.fetch_add(1, Ordering::Relaxed);
                                            }
                                            let s = (fv * 32767.0).clamp(-32768.0, 32767.0) as i16;
                                            for ch_s in frame.iter_mut() {
                                                *ch_s = s;
                                            }
                                        }
                                    } else {
                                        data.fill(0);
                                    }
                                },
                                move |err| {
                                    eprintln!("Mic output error: {err}");
                                    if let Ok(mut m) = out_err_msg.lock() {
                                        *m = Some(format!("Mic output lost: {err}"));
                                    }
                                    out_err_flag.store(true, Ordering::SeqCst);
                                },
                                None,
                            )
                        })
                    }
                    SampleFormat::I32 => {
                        let r1 = ring_out;
                        let mut guard1 = OutputUnderrunGuard::new();
                        out_dev.build_output_stream(
                            &make_stream_cfg(&out_cfg, want_low_lat),
                            move |data: &mut [i32], _| {
                                out_ticks_cb.fetch_add(1, Ordering::Relaxed);
                                let ch = out_ch.max(1);
                                let n_frames = data.len() / ch;
                                if n_frames > 0 {
                                    out_pull_cb.store(n_frames, Ordering::Relaxed);
                                }
                                if let Ok(mut q) = r1.lock() {
                                    for frame in data.chunks_mut(ch) {
                                        let (fv, ur) = guard1.next_sample(&mut q);
                                        if ur {
                                            underrun_cb.fetch_add(1, Ordering::Relaxed);
                                        }
                                        let s = (fv as f64 * 2_147_483_647.0)
                                            .clamp(-2_147_483_648.0, 2_147_483_647.0)
                                            as i32;
                                        for ch_s in frame.iter_mut() {
                                            *ch_s = s;
                                        }
                                    }
                                } else {
                                    data.fill(0);
                                }
                            },
                            move |err| {
                                eprintln!("Mic output error: {err}");
                                if let Ok(mut m) = out_err_msg.lock() {
                                    *m = Some(format!("Mic output lost: {err}"));
                                }
                                out_err_flag.store(true, Ordering::SeqCst);
                            },
                            None,
                        )
                    }
                    SampleFormat::U16 => {
                        let r1 = ring_out;
                        let mut guard1 = OutputUnderrunGuard::new();
                        out_dev.build_output_stream(
                            &make_stream_cfg(&out_cfg, want_low_lat),
                            move |data: &mut [u16], _| {
                                out_ticks_cb.fetch_add(1, Ordering::Relaxed);
                                let ch = out_ch.max(1);
                                let n_frames = data.len() / ch;
                                if n_frames > 0 {
                                    out_pull_cb.store(n_frames, Ordering::Relaxed);
                                }
                                if let Ok(mut q) = r1.lock() {
                                    for frame in data.chunks_mut(ch) {
                                        let (fv, ur) = guard1.next_sample(&mut q);
                                        if ur {
                                            underrun_cb.fetch_add(1, Ordering::Relaxed);
                                        }
                                        let s = ((fv * 32767.0) + 32768.0)
                                            .clamp(0.0, 65535.0)
                                            as u16;
                                        for ch_s in frame.iter_mut() {
                                            *ch_s = s;
                                        }
                                    }
                                } else {
                                    data.fill(32768);
                                }
                            },
                            move |err| {
                                eprintln!("Mic output error: {err}");
                                if let Ok(mut m) = out_err_msg.lock() {
                                    *m = Some(format!("Mic output lost: {err}"));
                                }
                                out_err_flag.store(true, Ordering::SeqCst);
                            },
                            None,
                        )
                    }
                    other => {
                        stop_worker.store(true, Ordering::SeqCst);
                        raw_pair.1.notify_all();
                        drop(in_stream);
                        let _ = dsp_worker.join();
                        let _ = ready_tx
                            .send(Err(format!("Unsupported output format: {other:?}")));
                        return;
                    }
                };
                match built {
                    Ok(s) => Some(s),
                    Err(e) => {
                        stop_worker.store(true, Ordering::SeqCst);
                        raw_pair.1.notify_all();
                        drop(in_stream);
                        let _ = dsp_worker.join();
                        let _ = ready_tx
                            .send(Err(format!("Failed to open output stream '{out_name}': {e}")));
                        return;
                    }
                }
            } else {
                None
            };

            if let Err(e) = in_stream.play() {
                stop_worker.store(true, Ordering::SeqCst);
                raw_pair.1.notify_all();
                drop(in_stream);
                drop(out_stream);
                let _ = dsp_worker.join();
                let _ = ready_tx.send(Err(format!("Failed to start mic capture: {e}")));
                return;
            }
            if let Some(ref os) = out_stream {
                if let Err(e) = os.play() {
                    stop_worker.store(true, Ordering::SeqCst);
                    raw_pair.1.notify_all();
                    drop(in_stream);
                    drop(out_stream);
                    let _ = dsp_worker.join();
                    let _ = ready_tx.send(Err(format!("Failed to start output playback: {e}")));
                    return;
                }
            }

            let hush_tag = if Hush::is_accelerated() {
                "Hush-AVX2"
            } else {
                "Hush"
            };
            if let Ok(mut st) = route_status.lock() {
                *st = format!(
                    "{in_dev_name} ({in_sr} Hz) → Dedicated Thread [DeepFilterNet3+RNNoise+{hush_tag}] → {out_label}"
                );
            }
            has_out_stream_flag.store(out_stream.is_some(), Ordering::SeqCst);
            running.store(true, Ordering::Relaxed);
            let _ = ready_tx.send(Ok(()));

            let _ = rx.recv();
            stop_worker.store(true, Ordering::SeqCst);
            raw_pair.1.notify_all();
            drop(in_stream);
            drop(out_stream);
            let _ = dsp_worker.join();
            has_out_stream_flag.store(false, Ordering::SeqCst);
            running.store(false, Ordering::Relaxed);
            }
        });

        let res = ready_rx
            .recv()
            .unwrap_or_else(|_| Err("Audio thread exited unexpectedly".into()));
        if res.is_ok() {
            self.recovering.store(false, Ordering::SeqCst);
            if let Ok(mut guard) = self.stop_tx.lock() {
                *guard = Some(tx);
            }
            if let Ok(mut jg) = self.worker_join.lock() {
                *jg = Some(join_handle);
            }
        } else {
            if !self.recovering.load(Ordering::Relaxed) {
                self.desired_running.store(false, Ordering::SeqCst);
            }
            let _ = join_handle.join();
        }
        res
    }
}

#[cfg(test)]
mod dsp_probe {
    use super::*;

    #[test]
    fn measure_frame_time_and_continuous_speech_isolation() {
        let mut dsp = MicDspProcessor::new();
        let engine = MicEngine::new();
        let mut cfg = engine.settings.lock().unwrap().clone();
        cfg.broadcast.deesser_enabled = true;
        cfg.broadcast.deesser_amount = 0.55;
        cfg.broadcast.sm7b_warmth_enabled = true;
        cfg.broadcast.warmth_amount = 0.60;
        cfg.broadcast.agc_enabled = true;
        cfg.broadcast.target_lufs = -16.0;

        let n_frames = 340; // 3.4 seconds
        let mut total_ms = 0.0_f64;
        let mut max_ms = 0.0_f64;
        let mut gap_noise_in_sq = 0.0_f64;
        let mut gap_noise_out_sq = 0.0_f64;
        let mut gap_samples = 0usize;
        let mut max_deess_gr = 0.0_f32;

        let mut min_speech_gate_gain = 1.0_f32;
        let mut voice_phase = 0.0_f32;
        // Klatt-style two-formant vocal tract filters (F1=520Hz, F2=1480Hz) so DeepFilterNet3 recognizes realistic human vowels!
        let mut f1_bq = Biquad::identity();
        f1_bq.update("bandPass", 520.0, 0.0, 2.2, 48000.0);
        let mut f2_bq = Biquad::identity();
        f2_bq.update("bandPass", 1480.0, 0.0, 2.8, 48000.0);

        let mut sib_bpf = Biquad::identity();
        sib_bpf.update("bandPass", 6800.0, 0.0, 1.4, 48000.0);

        for f in 0..n_frames {
            let mut in_noisy = [0.0_f32; FRAME_SIZE];
            let speaking_sentence = f < 200;
            let word_on = speaking_sentence && ((f % 40) < 26);
            for i in 0..FRAME_SIZE {
                let idx = f * FRAME_SIZE + i;
                let t = idx as f32 / 48000.0;
                let f0 = 132.0 + 10.0 * (2.0 * PI * 3.2 * t).sin();
                voice_phase += f0 / 48000.0;
                if voice_phase >= 1.0 {
                    voice_phase -= 1.0;
                }
                let rng = ((idx.wrapping_mul(1664525).wrapping_add(1013904223) >> 15) & 0x7fff)
                    as f32
                    / 16384.0
                    - 1.0;
                // Rosenberg glottal pulse source -> vocal-tract formant resonators
                let glottal = (2.0 * PI * voice_phase).sin()
                    + 0.65 * (4.0 * PI * voice_phase).sin()
                    + 0.45 * (6.0 * PI * voice_phase).sin()
                    + 0.30 * (8.0 * PI * voice_phase).sin()
                    + 0.20 * (10.0 * PI * voice_phase).sin()
                    + 0.15 * (12.0 * PI * voice_phase).sin();
                let shaped_vowel =
                    0.35 * glottal + 1.4 * f1_bq.process(glottal) + 0.9 * f2_bq.process(glottal);
                let fric_s = sib_bpf.process(rng);

                let voice = if word_on {
                    if (f % 40) >= 22 {
                        // Realistic broadband 6.8kHz 'sss' fricative + soft vocal tail
                        0.05 * shaped_vowel + 0.45 * fric_s
                    } else {
                        0.22 * shaped_vowel
                    }
                } else {
                    0.0
                };

                // Broadband kitchen fan/clatter (-36 dBFS) + mechanical keyboard clicks (-12 dBFS) + 95Hz table knock
                let kitchen = 0.014 * rng;
                let c_phase = idx % 9600;
                let click = if c_phase < 96 {
                    let env = (-(c_phase as f32) / 24.0).exp();
                    let n = ((idx.wrapping_mul(1103515245).wrapping_add(12345) >> 16) & 0x7fff)
                        as f32
                        / 16384.0
                        - 1.0;
                    0.24 * env * n
                } else {
                    0.0
                };
                let knock = if f == 275 || f == 276 {
                    let k_idx = (f - 275) * FRAME_SIZE + i;
                    0.40 * (-(k_idx as f32) / 280.0).exp() * (2.0 * PI * 95.0 * t).sin()
                } else {
                    0.0
                };

                let bg = kitchen + click + knock;
                if f >= 255 {
                    gap_noise_in_sq += (bg as f64).powi(2);
                    gap_samples += 1;
                }
                in_noisy[i] = (voice + bg).clamp(-0.99, 0.99);
            }

            let mut out_n = [0.0_f32; FRAME_SIZE];
            let t0 = std::time::Instant::now();
            dsp.process_frame(&in_noisy, &mut out_n, &cfg, 1);
            let dt = t0.elapsed().as_secs_f64() * 1000.0;
            if f >= 25 && f < 200 {
                // Once first word starts (after 30ms STFT latency), gate MUST stay 100% open across whole sentence!
                min_speech_gate_gain = min_speech_gate_gain.min(dsp.gate_gain);
            }
            if f >= 20 {
                total_ms += dt;
                max_ms = max_ms.max(dt);
                max_deess_gr = max_deess_gr.max(dsp.deess_gr_db);
            }
            if f >= 258 {
                for &s in &out_n {
                    gap_noise_out_sq += (s as f64).powi(2);
                }
            }
        }

        let in_gap_db = 10.0 * (gap_noise_in_sq / gap_samples.max(1) as f64 + 1e-12).log10();
        let out_gap_db = 10.0 * (gap_noise_out_sq / gap_samples.max(1) as f64 + 1e-12).log10();
        println!(
            "VERIFIED CONTINUITY: avg={:.2}ms | min_gate_during_speech={:.3} (1.000 = zero voice cutout!) | Non-speech kitchen+click+knock: {:.1} -> {:.1} dBFS ({:.1} dB sup) | De-Esser: -{:.1} dB | AGC: {:+.1} dB",
            total_ms / (n_frames - 20) as f64,
            min_speech_gate_gain,
            in_gap_db,
            out_gap_db,
            in_gap_db - out_gap_db,
            max_deess_gr,
            dsp.agc_gain_db,
        );
        assert!(
            min_speech_gate_gain > 0.95,
            "Voice was cut out during continuous speech! min_speech_gate_gain={min_speech_gate_gain}"
        );
        assert!(max_deess_gr > 1.5, "De-Esser must actively attenuate sibilants!");
        assert!((in_gap_db - out_gap_db) > 35.0, "Must suppress kitchen/click/knock by >35 dB!");
    }

    #[test]
    fn bidirectional_clock_drift_prevents_underrun_and_overflow() {
        let mut q = VecDeque::with_capacity(8192);
        let expected_target = compute_target_post_push_samples(48000, true, 480, 0.0);
        q.resize(expected_target - 480, 0.0); // 8ms pre-push trough at 48kHz
        let frame: Vec<f32> = (0..480)
            .map(|i| (2.0 * PI * 440.0 * i as f32 / 48000.0).sin() * 0.5)
            .collect();

        // Simulate a virtual cable clock running 0.2% faster (481 samples pulled per 480 produced)
        let mut min_len = q.len();
        for _ in 0..2000 {
            push_with_drift_compensation(&mut q, &frame, 48000, true, 0.5);
            for _ in 0..481 {
                assert!(q.pop_front().is_some(), "Ring buffer must NEVER underrun!");
            }
            min_len = min_len.min(q.len());
        }
        assert!(
            min_len >= 240,
            "Bidirectional drift stretch must keep safety cushion alive; min_len={min_len}"
        );

        // Verify Silence-Snap zeros out excess drift immediately during quiet pauses with zero hard-cap trim
        let mut drifted = VecDeque::from(vec![0.0_f32; 1400]); // ~29ms drifted buffer
        let silent_frame = vec![0.0_f32; 480];
        let hard_trimmed = push_with_drift_compensation(&mut drifted, &silent_frame, 48000, true, 0.0);
        assert!(!hard_trimmed, "Silence-snap must not count as a hard-cap trim");
        assert_eq!(
            drifted.len(),
            expected_target,
            "Silence-snap must reset output ring cleanly back to burst-aware target ({expected_target} samples)"
        );

        // Verify Symmetric Silence-Refill heals an empty post-underrun ring back to target immediately
        let mut starved = VecDeque::new();
        let trimmed_starved =
            push_with_drift_compensation(&mut starved, &silent_frame, 48000, true, 0.0);
        assert!(!trimmed_starved);
        assert_eq!(
            starved.len(),
            expected_target,
            "Silence-refill must restore starved ring back to target cushion immediately"
        );

        // Simulate an emergency stall underrun and verify smooth 32-sample crossfade (no step click)
        let mut guard = OutputUnderrunGuard::new();
        let mut empty = VecDeque::new();
        let (_, entered_first) = guard.next_sample(&mut empty);
        let (_, entered_second) = guard.next_sample(&mut empty);
        assert!(entered_first, "First empty pull must count as fresh underrun event");
        assert!(!entered_second, "Consecutive empty pulls in same stall must not double-count");
        let mut resumed = VecDeque::from(vec![0.8_f32; 64]);
        let (first_resumed, ur_resumed) = guard.next_sample(&mut resumed);
        assert!(!ur_resumed);
        assert!(
            first_resumed.abs() < 0.05,
            "Underrun exit must ramp smoothly instead of jumping to 0.8 (got {first_resumed})"
        );

        // Verify stale input backlog trims immediately back to 12ms (never stays 1-2s behind)
        let mut stale_in: VecDeque<f32> = VecDeque::from(vec![0.1_f32; 48000]); // 1.0s stall
        let dropped = trim_stale_input_backlog(&mut stale_in, 48000, true, 480);
        assert!(dropped > 40000, "Must shed stale 1s backlog immediately");
        assert!(
            stale_in.len() <= 576,
            "Fresh input tail must snap back to <=12ms, got {}",
            stale_in.len()
        );
    }

    #[test]
    fn bursty_wasapi_18ms_input_has_zero_underruns_and_no_false_trims() {
        // Reproduces hardware delivering ~18-20ms WASAPI capture bursts (864-960 samples @ 48kHz)
        // while the virtual cable output pulls continuously in 10ms (480-sample) chunks.
        for low_lat in [true, false] {
            let burst_len = 960; // 20ms bursts (2x 480-sample DSP frames)
            let target = compute_target_post_push_samples(48000, low_lat, burst_len, 0.0);
            let mut out_ring = VecDeque::with_capacity(8192);
            let prefill = if low_lat { 1152 } else { 1536 }; // 24ms / 32ms startup pre-fill
            out_ring.resize(prefill, 0.0);

            let speech_burst: Vec<f32> = (0..burst_len)
                .map(|i| (2.0 * PI * 320.0 * i as f32 / 48000.0).sin() * 0.4)
                .collect();
            let silent_burst = vec![0.0_f32; burst_len];
            let mut guard = OutputUnderrunGuard::new();
            let mut underruns = 0u32;
            let mut hard_trims = 0u32;

            for step in 0..1000 {
                // Output drains 20ms between 20ms bursts (with alternating +-2ms OS jitter)
                let jitter: isize = match step % 4 {
                    0 => 96,   // +2ms late input wake
                    2 => -96,  // -2ms early input wake
                    _ => 0,
                };
                let pull_count = (burst_len as isize + jitter) as usize;
                for _ in 0..pull_count {
                    let (_, ur) = guard.next_sample(&mut out_ring);
                    if ur {
                        underruns += 1;
                    }
                }
                // Alternate active speech and gated pauses to stress silence-snap & drift stretch
                let (buf, peak) = if (step / 25) % 2 == 0 {
                    (&speech_burst, 0.4_f32)
                } else {
                    (&silent_burst, 0.0_f32)
                };
                if push_with_drift_compensation_adaptive(
                    &mut out_ring,
                    buf,
                    48000,
                    low_lat,
                    peak,
                    burst_len,
                    0.0,
                ) {
                    hard_trims += 1;
                }
            }

            assert_eq!(
                underruns, 0,
                "Bursty 20ms WASAPI mic must achieve 0 underruns (low_lat={low_lat}, target={target})"
            );
            assert_eq!(
                hard_trims, 0,
                "Bursty 20ms WASAPI mic must not trigger emergency hard trims (low_lat={low_lat})"
            );
        }

        // Verify two slightly clustered 18ms bursts (36ms) are NOT falsely trimmed in raw input queue
        let mut two_bursts = VecDeque::from(vec![0.1_f32; 864 * 2]);
        assert_eq!(
            trim_stale_input_backlog(&mut two_bursts, 48000, true, 864),
            0,
            "Two back-to-back 18ms bursts must never be falsely dropped"
        );

        // Verify AdaptiveUnderrunPad expands on underrun and decays after sustained clean audio
        let mut pad = AdaptiveUnderrunPad::new(0);
        for _ in 0..STARTUP_UNDERRUN_WARMUP_FRAMES {
            assert_eq!(pad.update(0), 0.0);
        }
        assert_eq!(pad.update(1), ADAPTIVE_PAD_STEP_MS);
        // Counter reset must preserve learned pad
        assert_eq!(pad.update(0), ADAPTIVE_PAD_STEP_MS);
        for _ in 0..ADAPTIVE_PAD_DECAY_FRAMES {
            pad.update(0);
        }
        assert_eq!(pad.update(0), ADAPTIVE_PAD_STEP_MS - 1.0);
    }

    #[test]
    fn latency_health_and_sleep_wake_helpers_work() {
        let engine = MicEngine::new();
        let mut cfg = engine.settings.lock().unwrap().clone();
        cfg.bypass = false;
        cfg.ai_noise_canceling.enabled = true;
        cfg.ai_noise_canceling.mix = 1.0;
        cfg.ai_noise_canceling.engine = "deepfilter".into();
        assert!((estimate_algo_latency_ms(&cfg) - 23.0).abs() < 0.2);

        cfg.ai_noise_canceling.engine = "rnnoise".into();
        assert!((estimate_algo_latency_ms(&cfg) - 13.0).abs() < 0.2);

        cfg.bypass = true;
        assert_eq!(estimate_algo_latency_ms(&cfg), 0.0);

        assert_eq!(classify_latency_health(false, false, 0.0, 0.0), "stopped");
        assert_eq!(classify_latency_health(false, true, 0.0, 0.0), "recovering");
        assert_eq!(classify_latency_health(true, false, 58.0, 2.2), "healthy");
        assert_eq!(classify_latency_health(true, false, 78.0, 2.2), "warn");
        assert_eq!(classify_latency_health(true, false, 45.0, 6.5), "warn");
        assert_eq!(classify_latency_health(true, false, 108.0, 2.5), "critical");
        assert_eq!(classify_latency_health(true, false, 45.0, 9.0), "critical");

        // Safe Mode allows intentional extra cushion (71ms is healthy, >=90ms is warn, >=120ms is critical)
        assert_eq!(
            classify_latency_health_for_mode(true, false, 71.0, 2.2, false),
            "healthy"
        );
        assert_eq!(
            classify_latency_health_for_mode(true, false, 92.0, 2.2, false),
            "warn"
        );
        assert_eq!(
            classify_latency_health_for_mode(true, false, 122.0, 2.2, false),
            "critical"
        );

        assert!(!detect_sleep_wake_jump(520, 500));
        assert!(!detect_sleep_wake_jump(4500, 500));
        assert!(detect_sleep_wake_jump(9200, 500));
    }

    #[test]
    fn scream_guard_protects_horror_screams_and_ignores_short_clicks() {
        // Doorbell / mic-capsule tap (5 frames ~50 ms) of -10 dBFS from SILENCE:
        // hysteresis closed => never activates, blend stays 0 (even when vocal-bright).
        let mut consec = 0u32;
        let mut blend = 0.0f32;
        for _ in 0..5 {
            let active =
                update_scream_guard(false, true, -10.0, -60.0, -60.0, &mut consec, &mut blend);
            assert!(!active);
        }
        assert_eq!(consec, 0);
        assert_eq!(blend, 0.0);

        // Dull -8 dBFS mic tap right after "hello" (gate open, vocal_bright = false, 8 frames):
        // the brightness discriminator alone blocks it — no scream, no blend, no gate re-hold.
        let mut consec = 0u32;
        let mut blend = 0.0f32;
        for _ in 0..8 {
            let active =
                update_scream_guard(true, false, -8.0, -60.0, -60.0, &mut consec, &mut blend);
            assert!(!active);
        }
        assert_eq!(consec, 0);
        assert_eq!(blend, 0.0);

        // Short 4-frame (40 ms) bright burst with gate open: below the 6-frame (60 ms)
        // arming threshold => never activates, blend stays 0.
        let mut consec = 0u32;
        let mut blend = 0.0f32;
        for _ in 0..4 {
            let active =
                update_scream_guard(true, true, -12.0, -50.0, -60.0, &mut consec, &mut blend);
            assert!(!active);
        }
        assert_eq!(consec, 4);
        assert_eq!(blend, 0.0);

        // Real 8-frame (80 ms) bright horror scream (gate open, vocal_bright = true) with AI
        // crushing clean to -42 dBFS: frames 1-5 stay below the 60 ms arming threshold,
        // frame 6 arms the guard, and frame 8 ramps blend past 0.45.
        let mut consec = 0u32;
        let mut blend = 0.0f32;
        for _ in 0..5 {
            assert!(!update_scream_guard(
                true,
                true,
                -12.0,
                -42.0,
                -60.0,
                &mut consec,
                &mut blend
            ));
        }
        assert!(update_scream_guard(
            true,
            true,
            -12.0,
            -42.0,
            -60.0,
            &mut consec,
            &mut blend
        ));
        assert!(update_scream_guard(
            true,
            true,
            -12.0,
            -42.0,
            -60.0,
            &mut consec,
            &mut blend
        ));
        assert!(update_scream_guard(
            true,
            true,
            -12.0,
            -42.0,
            -60.0,
            &mut consec,
            &mut blend
        ));
        assert!(blend > 0.45);

        // Once shouting stops (silence), guard deactivates and blend decays smoothly to 0.
        let s1 = update_scream_guard(
            true,
            true,
            -55.0,
            -42.0,
            -60.0,
            &mut consec,
            &mut blend,
        );
        let blend_after_first = blend;
        let s2 = update_scream_guard(
            true,
            true,
            -55.0,
            -42.0,
            -60.0,
            &mut consec,
            &mut blend,
        );
        assert!(!s1);
        assert!(!s2);
        assert!(blend < blend_after_first);
        assert!(blend > 0.0);
        for _ in 0..100 {
            update_scream_guard(
                true,
                true,
                -55.0,
                -42.0,
                -60.0,
                &mut consec,
                &mut blend,
            );
        }
        assert!(blend < 0.001);
    }

    #[test]
    fn stop_resets_stale_meters_and_gate_state() {
        let engine = MicEngine::new();
        engine.running.store(true, Ordering::Relaxed);
        engine.gate_open.store(true, Ordering::Relaxed);
        engine.input_db_bits.store((-12.0_f32).to_bits(), Ordering::Relaxed);
        engine.output_db_bits.store((-14.0_f32).to_bits(), Ordering::Relaxed);
        engine.vad_prob_bits.store(0.95_f32.to_bits(), Ordering::Relaxed);
        engine.gain_reduction_bits.store(6.5_f32.to_bits(), Ordering::Relaxed);

        engine.stop();
        let snap = engine.get_meters();
        assert!(!snap.running);
        assert!(!snap.gate_open);
        assert_eq!(snap.input_db, -90.0);
        assert_eq!(snap.output_db, -90.0);
        assert_eq!(snap.vad_prob, 0.0);
        assert_eq!(snap.gain_reduction_db, 0.0);
        assert!(!engine.is_voice_active());
        assert!(!engine.is_speaking_for_tray());
    }

    #[test]
    fn tray_speaking_indicator_tracks_live_audible_voice_and_mute() {
        let engine = MicEngine::new();
        assert!(!engine.is_speaking_for_tray());

        engine.running.store(true, Ordering::Relaxed);
        engine.gate_open.store(true, Ordering::Relaxed);
        engine.vad_prob_bits.store(0.85_f32.to_bits(), Ordering::Relaxed);
        engine.output_db_bits.store((-60.0_f32).to_bits(), Ordering::Relaxed);
        // Silent output must not glow green
        assert!(!engine.is_speaking_for_tray());

        // Audible voice output glows green
        engine.output_db_bits.store((-22.0_f32).to_bits(), Ordering::Relaxed);
        assert!(engine.is_speaking_for_tray());

        // Muting immediately suppresses speaking glow
        engine.set_muted(true);
        assert!(!engine.is_speaking_for_tray());
        engine.set_muted(false);

        // Bypass-style loud speech still lights up even if VAD is low
        engine.gate_open.store(false, Ordering::Relaxed);
        engine.vad_prob_bits.store(0.0_f32.to_bits(), Ordering::Relaxed);
        engine.output_db_bits.store((-24.0_f32).to_bits(), Ordering::Relaxed);
        assert!(engine.is_speaking_for_tray());
    }

    #[test]
    fn nan_and_inf_dsp_settings_are_sanitized_without_silencing_biquad() {
        let mut bq = Biquad::identity();
        bq.update("peakingEQ", f32::NAN, f32::INFINITY, f32::NEG_INFINITY, 48000.0);
        let y = bq.process(0.5);
        assert!(y.is_finite() && y.abs() > 0.1);

        let engine = MicEngine::new();
        let mut bad = engine.settings.lock().unwrap().clone();
        bad.input_gain_db = f32::NAN;
        bad.compressor.amount = f32::INFINITY;
        bad.noise_gate.threshold_db = f32::NEG_INFINITY;
        bad.ai_noise_canceling.mix = f32::NAN;
        bad.broadcast.low_cut_hz = f32::NAN;
        bad.broadcast.target_lufs = f32::INFINITY;
        if let Some(f) = bad.filters.first_mut() {
            f.frequency = f32::NAN;
            f.gain = f32::INFINITY;
            f.q = f32::NAN;
        }
        let clean = engine.update_settings_with_persist(bad, false);
        assert!(clean.input_gain_db.is_finite());
        assert!(clean.compressor.amount.is_finite());
        assert!(clean.noise_gate.threshold_db.is_finite());
        assert!(clean.ai_noise_canceling.mix.is_finite());
        assert!(clean.broadcast.low_cut_hz.is_finite());
        assert!(clean.broadcast.target_lufs.is_finite());
        if let Some(f) = clean.filters.first() {
            assert!(f.frequency.is_finite() && f.gain.is_finite() && f.q.is_finite());
        }
    }

    #[test]
    fn voice_gate_catches_soft_onsets_fast_and_drops_room_tail_promptly() {
        let auto_gate = NoiseGateConfig {
            enabled: true,
            threshold_db: -45.0,
            auto_enabled: true,
            auto_offset_db: 10.0,
            speech_only: true,
        };

        // 1. Soft initial consonant (-52 dBFS) opens IMMEDIATELY when lookahead AI already sees the vowel
        let (start_soft, _) = evaluate_voice_gate_frame(
            -52.0,
            -64.0,
            &auto_gate,
            false,
            0.08, // aligned_vad on initial consonant is still low
            0.10,
            0.78, // onset_vad (10-20ms lookahead) already confirmed speech!
            0.15,
            -4.0,
        );
        assert!(
            start_soft,
            "Zero-latency AI lookahead must open gate on soft initial consonant"
        );

        // 2. Loud keyboard click / table knock during silence must NEVER open gate
        let (start_click, _) = evaluate_voice_gate_frame(
            -24.0,
            -64.0,
            &auto_gate,
            false,
            0.05,
            0.08,
            0.12,
            0.14,
            12.0,
        );
        assert!(
            !start_click,
            "Non-voice transient click/knock must never open speech gate"
        );

        // 3. Quiet post-speech room reverb / breath (-52 dBFS, LSNR = 0.0 dB) must NOT hold mic open
        let (_, hold_reverb) = evaluate_voice_gate_frame(
            -52.0,
            -64.0,
            &auto_gate,
            true,
            0.08,
            0.10,
            0.08,
            0.10,
            0.0, // Previously df_lsnr_cur > -1.0 falsely kept resetting speech_hold_frames!
        );
        assert!(
            !hold_reverb,
            "Post-speech room decay must not keep resetting speech_hold_frames"
        );

        // 4. Loud close-mic unvoiced fricative ('s'/'f') during active speech DOES keep gate open
        let (_, hold_fric) = evaluate_voice_gate_frame(
            -22.0,
            -64.0,
            &auto_gate,
            true,
            0.10,
            0.12,
            0.10,
            0.12,
            10.5,
        );
        assert!(
            hold_fric,
            "Close-mic unvoiced fricative must stay continuous while speaking"
        );

        // 5. Manual threshold is respected when auto_enabled == false
        let manual_gate = NoiseGateConfig {
            enabled: true,
            threshold_db: -58.0,
            auto_enabled: false,
            auto_offset_db: 10.0,
            speech_only: true,
        };
        let (start_manual, _) = evaluate_voice_gate_frame(
            -56.0,
            -50.0,
            &manual_gate,
            false,
            0.35,
            0.20,
            0.35,
            0.20,
            4.0,
        );
        assert!(
            start_manual,
            "Manual threshold_db must be honored when auto_enabled is false"
        );

        // 6. Crisp release fades below -26 dB (gain <= 0.05) within 70ms (3360 samples @ 48 kHz)
        let release_coeff = 1.0 - (-1.0 / (GATE_RELEASE_SEC * DSP_SAMPLE_RATE)).exp();
        let mut g = 1.0_f32;
        for _ in 0..3360 {
            g += release_coeff * (GATE_CLOSED_FLOOR_GAIN - g);
        }
        assert!(
            g <= 0.05,
            "Gate release must attenuate >=26 dB within 70ms (got gain={g:.4})"
        );
    }

    #[test]
    fn voice_gate_rejects_post_speech_mic_taps_and_doorbells() {
        let gate = NoiseGateConfig {
            enabled: true,
            threshold_db: -45.0,
            auto_enabled: true,
            auto_offset_db: 10.0,
            speech_only: true,
        };

        // adaptive_start_db = clamp(-58 + 10, -50, -38) = -48.0

        // 1. Gate already open after saying "hello": a loud NON-speech mic tap / doorbell
        //    (-18 dBFS, zero aligned VAD/prim, low LSNR) must NOT hold the gate open —
        //    taps after speech can NEVER reset speech_hold_frames.
        let (tap_start, tap_hold) = evaluate_voice_gate_frame(
            -18.0,  // frame_rms_db (loud tap, far above adaptive_start_db)
            -58.0,  // post_floor_db
            &gate,
            true,   // hysteresis_open (gate was opened by "hello")
            0.0,    // aligned_vad = 0 (no AI voice)
            0.0,    // aligned_prim = 0 (no AI voice)
            0.0,    // onset_vad
            0.0,    // onset_prim
            -10.0,  // df_lsnr_cur = -10 (below fricative threshold of 6)
        );
        assert!(
            !tap_start && !tap_hold,
            "Loud non-speech mic taps/doorbells must never open or hold the gate (got start={tap_start}, hold={tap_hold})"
        );

        // 2. Real continuing speech still holds the gate open via each confirmation path.
        let (_, hold_vad) = evaluate_voice_gate_frame(
            -18.0,
            -58.0,
            &gate,
            true,
            0.40, // aligned_vad > GATE_HOLD_VAD_THRESHOLD (0.25)
            0.0,
            0.0,
            0.0,
            -10.0,
        );
        assert!(
            hold_vad,
            "Aligned AI VAD must hold the gate open during real continuing speech"
        );

        let (_, hold_prim) = evaluate_voice_gate_frame(
            -18.0,
            -58.0,
            &gate,
            true,
            0.0,
            0.50, // aligned_prim > 0.45 holds the gate open even with zero VAD
            0.0,
            0.0,
            -10.0,
        );
        assert!(
            hold_prim,
            "Strong aligned AI prim must hold the gate open during real continuing speech"
        );

        // Weak post-thud room hum (aligned_prim only slightly above GATE_HOLD_PRIM_THRESHOLD
        // with zero VAD) must NOT hold the gate open — this leaked for 3-4 s after knocks.
        let (_, hold_hum) = evaluate_voice_gate_frame(
            -18.0,
            -58.0,
            &gate,
            true,
            0.0,
            0.32,
            0.0,
            0.0,
            -10.0,
        );
        assert!(
            !hold_hum,
            "Weak post-thud room hum must not hold the gate open (prevents 3-4 s post-knock leaks)"
        );

        // aligned_prim above GATE_HOLD_PRIM_THRESHOLD but with real (weak) aligned VAD
        // still holds the gate open for genuine low-level speech.
        let (_, hold_prim_vad) = evaluate_voice_gate_frame(
            -18.0,
            -58.0,
            &gate,
            true,
            0.20,
            0.32,
            0.0,
            0.0,
            -10.0,
        );
        assert!(
            hold_prim_vad,
            "Moderate aligned prim with aligned VAD must still hold the gate open"
        );

        let (_, hold_fric) = evaluate_voice_gate_frame(
            -18.0,
            -58.0,
            &gate,
            true,
            0.0,
            0.0,
            0.0,
            0.0,
            8.0, // df_lsnr_cur = 8.0 > GATE_FRICATIVE_LSNR_DB (6.0) on a loud close-mic frame
        );
        assert!(
            hold_fric,
            "Loud close-mic fricative with strong LSNR must hold the gate open during speech"
        );

        // 3. Silence with the gate closed (hysteresis_open = false, vad = 0.0, prim = 0.0)
        //    must never open or hold — even a loud transient needs AI voice confidence.
        let (silent_start, silent_hold) = evaluate_voice_gate_frame(
            -18.0,
            -58.0,
            &gate,
            false, // hysteresis_open = false
            0.0,
            0.0,
            0.0,
            0.0,
            -10.0,
        );
        assert!(
            !silent_start && !silent_hold,
            "Silence must never open or hold the gate without AI voice confidence (got start={silent_start}, hold={silent_hold})"
        );
    }

    #[test]
    fn chew_and_breath_guard_blocks_crunches_and_breaths_without_blocking_speech() {
        let adaptive_start_db = -40.0;

        // 1. Close-mic chewing/crunching: high-frequency transient dominates low-mid voice
        //    energy with weak AI speech confidence -> BLOCKED from opening from silence.
        assert!(
            is_chew_or_breath_onset(false, 0.004, 0.012, -24.0, adaptive_start_db, 0.45, 0.40),
            "High-frequency crunches must not open the Voice Gate from silence"
        );

        // 2. Nose breathing +3.0 dB above threshold (-37.0 vs -40.0 adaptive start)
        //    with weak AI confidence -> BLOCKED.
        assert!(
            is_chew_or_breath_onset(false, 0.02, 0.025, -37.0, adaptive_start_db, 0.55, 0.45),
            "Nose breathing above the threshold must not open the Voice Gate"
        );

        // 2b. Airy close-mic nose exhale (hi_rms ≈ low_rms, +6 dB above threshold,
        //     weak AI confidence) -> BLOCKED by the soft-breath clause.
        assert!(
            is_chew_or_breath_onset(false, 0.02, 0.021, -34.0, adaptive_start_db, 0.60, 0.50),
            "Airy close-mic nose exhales must not open the Voice Gate"
        );

        // 2c. Distant kitchen noise / other-room voice (low level, weak AI speech
        //     confidence) -> BLOCKED by far-field rejection.
        assert!(
            is_chew_or_breath_onset(false, 0.03, 0.015, -35.0, adaptive_start_db, 0.68, 0.22),
            "Distant room noise must not open the Voice Gate"
        );

        // 2d. Desk thud / bottle set on desk: strong low-frequency energy, almost no
        //     high-frequency vocal harmonics -> BLOCKED by dull-impact rejection.
        assert!(
            is_chew_or_breath_onset(false, 0.08, 0.008, -20.0, adaptive_start_db, 0.50, 0.55),
            "Desk thuds and bottles set on the desk must not open the Voice Gate"
        );

        // 2e. Loud non-speech knock: RNNoise says "not human speech" even at high
        //     loudness -> BLOCKED by non-speech knock rejection.
        assert!(
            is_chew_or_breath_onset(false, 0.04, 0.02, -22.0, adaptive_start_db, 0.18, 0.55),
            "Loud non-speech knocks must not open the Voice Gate at any loudness"
        );

        // 2f. Louder distant room knock/noise (+10 dB above threshold, weak AI prim)
        //     -> BLOCKED by the widened far-field rejection (+12 dB / 0.40).
        assert!(
            is_chew_or_breath_onset(false, 0.03, 0.015, -30.0, adaptive_start_db, 0.65, 0.32),
            "Louder distant room noises must not open the Voice Gate"
        );

        // 3. Real voiced speech (low-mid dominant, strong AI confidence) -> OPENS immediately.
        assert!(
            !is_chew_or_breath_onset(false, 0.05, 0.02, -24.0, adaptive_start_db, 0.85, 0.80),
            "Real close-mic speech must open the Voice Gate without delay"
        );

        // 3b. Soft close-mic voiced speech with strong AI confidence -> OPENS cleanly
        //     despite sitting near the threshold.
        assert!(
            !is_chew_or_breath_onset(false, 0.02, 0.021, -38.5, adaptive_start_db, 0.80, 0.68),
            "Soft close-mic voiced speech with strong AI must open the Voice Gate cleanly"
        );

        // 4. Already-open gate is NEVER suppressed mid-sentence, even on crunch-like frames.
        assert!(
            !is_chew_or_breath_onset(true, 0.004, 0.012, -24.0, adaptive_start_db, 0.45, 0.40),
            "An already-open Voice Gate must never be cut off"
        );
    }

    #[test]
    fn mid_speech_debreather_ducks_sustained_breaths_without_clipping_consonants() {
        let adaptive_start_db = -40.0;
        let mut consec = 0u32;
        let mut duck_gain = 1.0f32;

        // 1. Short 40 ms (4-frame) crisp 's'/'f' consonant: below the 5-frame (50 ms)
        //    arming threshold => never ducks, gain stays 100% untouched.
        for _ in 0..4 {
            let active = update_mid_speech_breath_duck(
                true,
                false,
                0.01,
                0.03,
                -35.0,
                adaptive_start_db,
                0.10,
                0.20,
                &mut consec,
                &mut duck_gain,
            );
            assert!(!active, "A short crisp consonant must never engage breath suppression");
        }
        assert_eq!(consec, 4);
        assert_eq!(duck_gain, 1.0, "Short consonants must be 100% untouched");

        // 2. Sustained 100 ms (10-frame) mid-speech breath with the gate already open:
        //    frames 1-4 stay below the arming threshold, frame 5 arms suppression, and
        //    the ~25 ms attack ramp drives duck_gain <= 0.25 by frame 10.
        consec = 0;
        duck_gain = 1.0;
        let mut active_frame5 = false;
        for i in 1..=10u32 {
            let active = update_mid_speech_breath_duck(
                true,
                false,
                0.02,
                0.02,
                -32.0,
                adaptive_start_db,
                0.10,
                0.25,
                &mut consec,
                &mut duck_gain,
            );
            if i < 5 {
                assert!(!active, "Breath frames below 50 ms must not duck yet");
            } else {
                active_frame5 = active;
            }
        }
        assert!(active_frame5, "Sustained mid-speech breath must duck from frame 5 onward");
        assert_eq!(consec, 10);
        assert!(
            duck_gain <= 0.25,
            "Sustained breath must reach deep suppression (-20 dB target) by frame 10 (got {duck_gain})"
        );

        // 3. Immediate voice resumption: consec resets instantly and duck_gain recovers
        //    (>= 0.75) on the very first voiced frame — zero clipping of real speech.
        let active = update_mid_speech_breath_duck(
            true,
            false,
            0.05,
            0.03,
            -24.0,
            adaptive_start_db,
            0.80,
            0.75,
            &mut consec,
            &mut duck_gain,
        );
        assert!(!active, "Real voiced speech must never count as breath");
        assert_eq!(consec, 0, "Consecutive breath frames must reset the instant voice resumes");
        assert!(
            duck_gain >= 0.75,
            "Duck gain must recover instantly (~10 ms) when voice resumes (got {duck_gain})"
        );

        // 4. Active scream: breath suppression never touches screams — gain stays 1.0.
        let mut scream_consec = 0u32;
        let mut scream_gain = 1.0f32;
        for _ in 0..8 {
            let active = update_mid_speech_breath_duck(
                true,
                true,
                0.08,
                0.10,
                -12.0,
                adaptive_start_db,
                0.10,
                0.25,
                &mut scream_consec,
                &mut scream_gain,
            );
            assert!(!active, "Screams must never be ducked by the de-breather");
        }
        assert_eq!(scream_consec, 0);
        assert_eq!(scream_gain, 1.0, "Screams must stay 100% untouched");
    }

    #[test]
    fn adaptive_pad_locks_learned_floor_and_starved_ring_recovers_fast() {
        let mut pad = AdaptiveUnderrunPad::new(0);
        for _ in 0..STARTUP_UNDERRUN_WARMUP_FRAMES {
            assert_eq!(pad.update(0), 0.0);
        }
        // First underrun bumps pad to ADAPTIVE_PAD_STEP_MS (4ms)
        assert_eq!(pad.update(1), ADAPTIVE_PAD_STEP_MS);
        // Sustained clean operation tests decaying down by 1ms
        for _ in 0..ADAPTIVE_PAD_DECAY_FRAMES {
            pad.update(1);
        }
        assert_eq!(pad.update(1), ADAPTIVE_PAD_STEP_MS - 1.0);
        // Second underrun after decay locks a learned minimum floor so it never decays back to 0ms
        let bumped = pad.update(2);
        assert!(bumped >= ADAPTIVE_PAD_STEP_MS);
        for _ in 0..(ADAPTIVE_PAD_DECAY_FRAMES * 20) {
            pad.update(2);
        }
        assert_eq!(
            pad.update(2),
            ADAPTIVE_PAD_FLOOR_STEP_MS,
            "Learned hardware floor must stop underrun sawtooth loops"
        );
        // Manual reset clears learned floor
        pad.reset(2);
        assert_eq!(pad.update(2), 0.0);

        // Starved ring (empty during active speech) must stretch >=18 samples per 10ms frame to rebuild cushion fast
        let mut starved = VecDeque::new();
        let active_frame = vec![0.35_f32; 480];
        let trimmed = push_with_drift_compensation_adaptive(
            &mut starved,
            &active_frame,
            48000,
            true,
            0.35,
            480,
            0.0,
        );
        assert!(!trimmed);
        assert!(
            starved.len() >= 498,
            "Starved active-speech ring must recover quickly (got {} samples)",
            starved.len()
        );
    }
}

fn sanitize_finite(val: f32, min: f32, max: f32, fallback: f32) -> f32 {
    if val.is_finite() {
        val.clamp(min, max)
    } else {
        fallback.clamp(min, max)
    }
}

fn sanitize_eq_filters(filters: &mut [EqFilterBand]) {
    for f in filters.iter_mut() {
        f.frequency = sanitize_finite(f.frequency, 20.0, 20000.0, 1000.0);
        f.gain = sanitize_finite(f.gain, -15.0, 15.0, 0.0);
        f.q = sanitize_finite(f.q, 0.15, 12.0, 1.0);
    }
}

fn sanitize_noise_gate(ng: &mut NoiseGateConfig) {
    ng.threshold_db = sanitize_finite(ng.threshold_db, -80.0, -5.0, -45.0);
    ng.auto_offset_db = sanitize_finite(ng.auto_offset_db, 0.0, 24.0, 8.0);
}

fn sanitize_noise_reduction(nr: &mut NoiseReductionConfig) {
    nr.background = sanitize_finite(nr.background, 0.0, 1.0, 0.4);
    nr.impact = sanitize_finite(nr.impact, 0.0, 1.0, 0.4);
}

fn sanitize_mic_dsp_settings(s: &mut MicDspSettings) {
    s.input_gain_db = sanitize_finite(s.input_gain_db, -24.0, 24.0, 0.0);
    sanitize_eq_filters(&mut s.filters);
    sanitize_noise_gate(&mut s.noise_gate);
    s.compressor.amount = sanitize_finite(s.compressor.amount, 0.0, 1.0, 0.45);
    sanitize_noise_reduction(&mut s.noise_reduction);
    s.ai_noise_canceling.mix = sanitize_finite(s.ai_noise_canceling.mix, 0.0, 1.0, 1.0);
    if s.ai_noise_canceling.engine != "deepfilter" && s.ai_noise_canceling.engine != "rnnoise" {
        s.ai_noise_canceling.engine = default_ai_engine();
    }
    s.broadcast.low_cut_hz = sanitize_finite(s.broadcast.low_cut_hz, 40.0, 180.0, default_hpf_hz());
    s.broadcast.warmth_amount = sanitize_finite(s.broadcast.warmth_amount, 0.0, 1.0, 0.30);
    s.broadcast.deesser_amount =
        sanitize_finite(s.broadcast.deesser_amount, 0.0, 1.0, default_deesser_amount());
    s.broadcast.target_lufs =
        sanitize_finite(s.broadcast.target_lufs, -28.0, -10.0, default_target_lufs());
}

pub fn is_streamer_kit_virtual_pulse_node(name: &str) -> bool {
    let low = name.trim().to_ascii_lowercase();
    low == "streamer_kit_mic"
        || low == "streamer_kit_mic_sink"
        || low == "streamer_kit_mic_sink.monitor"
        || low == "streamer_kit_stream_mix"
        || low == "streamer_kit_stream_mix.monitor"
}

/// Parses `pactl list source-outputs` + `pactl list short sources` and returns
/// numeric source-output IDs of Streamer Kit's `"AI Mic Input"` streams that
/// WirePlumber/KDE accidentally moved onto `streamer_kit_mic` or a `.monitor` source.
pub fn find_hijacked_ai_mic_source_outputs(
    source_outputs_stdout: &str,
    sources_short_stdout: &str,
) -> Vec<String> {
    let mut source_map: std::collections::HashMap<&str, &str> = std::collections::HashMap::new();
    for line in sources_short_stdout.lines() {
        let mut fields = line.trim().split('\t');
        if let (Some(idx), Some(node)) = (fields.next(), fields.next()) {
            let idx = idx.trim();
            let node = node.trim();
            if !idx.is_empty() && !node.is_empty() {
                source_map.insert(idx, node);
            }
        }
    }

    let mut hijacked = Vec::new();
    let mut cur_id: Option<String> = None;
    let mut cur_source_idx: Option<String> = None;
    let mut is_ai_mic_input = false;

    let flush = |hijacked: &mut Vec<String>,
                 id: &mut Option<String>,
                 src_idx: &mut Option<String>,
                 is_ai: &mut bool| {
        if let (Some(so_id), Some(s_idx)) = (id.take(), src_idx.take()) {
            if *is_ai {
                if let Some(&node) = source_map.get(s_idx.as_str()) {
                    if is_streamer_kit_virtual_pulse_node(node) || node.ends_with(".monitor") {
                        hijacked.push(so_id);
                    }
                }
            }
        } else {
            *id = None;
            *src_idx = None;
        }
        *is_ai = false;
    };

    for line in source_outputs_stdout.lines() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix("Source Output #") {
            flush(&mut hijacked, &mut cur_id, &mut cur_source_idx, &mut is_ai_mic_input);
            let id_str = rest.trim();
            if !id_str.is_empty() && id_str.chars().all(|c| c.is_ascii_digit()) {
                cur_id = Some(id_str.to_string());
            }
        } else if let Some(rest) = trimmed.strip_prefix("Source:") {
            let idx_str = rest.trim();
            if !idx_str.is_empty() {
                cur_source_idx = Some(idx_str.to_string());
            }
        } else if let Some(rest) = trimmed.strip_prefix("media.name =") {
            let val = rest.trim().trim_matches('"');
            if val == "AI Mic Input" {
                is_ai_mic_input = true;
            }
        }
    }
    flush(&mut hijacked, &mut cur_id, &mut cur_source_idx, &mut is_ai_mic_input);
    hijacked
}

/// If `default_sink` was hijacked by a Streamer Kit virtual sink (`streamer_kit_mic_sink`
/// or `streamer_kit_stream_mix`), returns the best physical hardware sink from
/// `pactl list short sinks` (preferring non-HDMI hardware over HDMI).
pub fn pick_non_virtual_default_sink(
    default_sink: &str,
    sinks_short_stdout: &str,
) -> Option<String> {
    if !is_streamer_kit_virtual_pulse_node(default_sink) {
        return None;
    }
    let candidates: Vec<String> = crate::router::cable::parse_pactl_short_names(sinks_short_stdout)
        .into_iter()
        .filter(|s| !is_streamer_kit_virtual_pulse_node(s))
        .collect();
    candidates
        .iter()
        .find(|s| !s.to_ascii_lowercase().contains("hdmi"))
        .or_else(|| candidates.first())
        .cloned()
}

#[cfg(test)]
mod linux_record_frag_bytes_tests {
    use super::{linux_record_frag_bytes, linux_record_max_bytes};

    #[test]
    fn linux_record_frag_bytes_enforces_pipewire_quantum_floor() {
        // 480-frame (10 ms) request floors to PipeWire's 1024-sample quantum: 1024 * 1 * 4
        assert_eq!(linux_record_frag_bytes(480, 1), 4096);
        // Zero frames floor to the quantum as well.
        assert_eq!(linux_record_frag_bytes(0, 1), 4096);
        // Already at/above the floor: exact stereo byte size, no inflation.
        assert_eq!(linux_record_frag_bytes(1024, 2), 8192);
        assert_eq!(linux_record_frag_bytes(2048, 1), 8192);
        // Zero channels safely clamped to 1 (never a 0-byte fragsize).
        assert_eq!(linux_record_frag_bytes(480, 0), 4096);
    }

    #[test]
    fn linux_record_max_bytes_caps_record_buffer_at_2x_frag() {
        // 038: 480-frame (10 ms) request -> frag floor 4096 B -> cap 8192 B
        // (2048 frames = 42.6 ms @ 48 kHz mono F32), replacing u32::MAX so
        // PipeWire can never hold the ~0.8 s DSP model-load window of stale audio.
        assert_eq!(linux_record_max_bytes(480, 1), 8192);
        // Zero frames floor to the quantum, cap doubles it.
        assert_eq!(linux_record_max_bytes(0, 1), 8192);
        // Stereo: 2x the 8192 B frag floor.
        assert_eq!(linux_record_max_bytes(1024, 2), 16384);
        // Zero channels clamped to 1 (never a 0-byte cap).
        assert_eq!(linux_record_max_bytes(480, 0), 8192);
    }
}

#[cfg(test)]
mod linux_drift_controller_tests {
    use super::{
        decide_linux_drift_action, resample_mono_to_stereo_frame, LinuxDriftAction,
    };
    use nnnoiseless::FRAME_SIZE;

    #[test]
    fn linux_drift_controller_prevents_underrun_without_blanking_speech() {
        use LinuxDriftAction::*;
        // Healthy range — no action on either silence or speech.
        assert_eq!(decide_linux_drift_action(50.0, 21.3, true), Normal);
        assert_eq!(decide_linux_drift_action(50.0, 21.3, false), Normal);
        // Silent + underrun risk: pad; silent + overflow: drop (zero artifact on silence).
        assert_eq!(decide_linux_drift_action(18.0, 21.3, true), PadSilenceFrame);
        assert_eq!(decide_linux_drift_action(85.0, 21.3, true), DropSilenceFrame);
        // Speaking low/high: micro stretch/shrink — NEVER blanking or flushing during speech!
        assert_eq!(decide_linux_drift_action(18.0, 21.3, false), MicroStretch);
        assert_eq!(decide_linux_drift_action(90.0, 21.3, false), MicroShrink);
        // Freeze/OS-sleep overflow on either clock: emergency flush.
        assert_eq!(decide_linux_drift_action(260.0, 21.3, false), EmergencyFlush);
        assert_eq!(decide_linux_drift_action(50.0, 240.0, true), EmergencyFlush);
        // Boundary garbage: NaN / Inf / negative latencies are inert.
        assert_eq!(decide_linux_drift_action(f32::NAN, 21.3, false), Normal);
        assert_eq!(decide_linux_drift_action(50.0, f32::INFINITY, true), Normal);
        assert_eq!(decide_linux_drift_action(-1.0, 21.3, true), Normal);
        assert_eq!(decide_linux_drift_action(50.0, -5.0, false), Normal);
        // PipeWire `0 usec` unreported latency (037): NEVER pad fake silence and
        // NEVER stretch speech; only a genuine capture freeze (in > 220 ms) flushes.
        assert_eq!(decide_linux_drift_action(0.0, 0.0, true), Normal);
        assert_eq!(decide_linux_drift_action(0.0, 0.0, false), Normal);
        assert_eq!(decide_linux_drift_action(0.5, 21.3, true), Normal);
        assert_eq!(decide_linux_drift_action(0.0, 240.0, true), EmergencyFlush);
    }

    #[test]
    fn resample_stereo_frame_preserves_endpoints_and_clamps_non_finite() {
        // +1 sample micro-stretch: exact 481 * 2 stereo samples, endpoints preserved.
        let mono: Vec<f32> = (0..FRAME_SIZE).map(|i| i as f32 / FRAME_SIZE as f32).collect();
        let mut stretched = Vec::new();
        resample_mono_to_stereo_frame(&mono, FRAME_SIZE + 1, &mut stretched);
        assert_eq!(stretched.len(), (FRAME_SIZE + 1) * 2);
        assert_eq!(stretched[0], mono[0]);
        assert_eq!(stretched[1], mono[0]);
        let last = stretched.len() - 1;
        assert_eq!(stretched[last], mono[FRAME_SIZE - 1]);
        assert_eq!(stretched[last - 1], mono[FRAME_SIZE - 1]);

        // -1 sample micro-shrink: exact 479 * 2 stereo samples, endpoints preserved.
        let mut shrunk = Vec::new();
        resample_mono_to_stereo_frame(&mono, FRAME_SIZE - 1, &mut shrunk);
        assert_eq!(shrunk.len(), (FRAME_SIZE - 1) * 2);
        assert_eq!(shrunk[0], mono[0]);
        let last_s = shrunk.len() - 1;
        assert_eq!(shrunk[last_s], mono[FRAME_SIZE - 1]);

        // Stereo pairing: every sample appears twice (L == R).
        for pair in shrunk.chunks(2) {
            assert_eq!(pair[0], pair[1]);
        }

        // Empty input / zero target frames: no panic, cleared output.
        resample_mono_to_stereo_frame(&[], FRAME_SIZE, &mut stretched);
        assert!(stretched.is_empty());
        resample_mono_to_stereo_frame(&mono, 0, &mut shrunk);
        assert!(shrunk.is_empty());

        // Single-frame target: duplicated endpoint, no panic.
        let mut one = Vec::new();
        resample_mono_to_stereo_frame(&mono, 1, &mut one);
        assert_eq!(one.len(), 2);
        assert_eq!(one[0], mono[0]);
        assert_eq!(one[1], mono[0]);

        // NaN clamping: non-finite samples never reach the sink.
        let mut dirty = mono.clone();
        dirty[0] = f32::NAN;
        dirty[FRAME_SIZE - 1] = f32::INFINITY;
        let mut clamped = Vec::new();
        resample_mono_to_stereo_frame(&dirty, FRAME_SIZE + 1, &mut clamped);
        assert_eq!(clamped.len(), (FRAME_SIZE + 1) * 2);
        assert!(clamped.iter().all(|v| v.is_finite()));
        assert_eq!(clamped[0], 0.0);
    }
}

#[cfg(test)]
#[cfg(target_os = "linux")]
mod linux_mic_migration_tests {
    use super::MicEngine;

    #[test]
    fn legacy_mic_sink_selection_matches_old_and_new_names_only() {
        assert!(MicEngine::is_legacy_mic_sink_selection("Streamer_Kit_Mic_Sink"));
        assert!(MicEngine::is_legacy_mic_sink_selection("streamer_kit_mic_sink"));
        assert!(MicEngine::is_legacy_mic_sink_selection("Streamer Kit Mic"));
        // Task 029: space-free description + truncated "Streamer" from old pactl calls.
        assert!(MicEngine::is_legacy_mic_sink_selection("StreamerKit-Mic"));
        assert!(MicEngine::is_legacy_mic_sink_selection("Streamer"));
        assert!(!MicEngine::is_legacy_mic_sink_selection("Streamer Kit Stream Mix"));
        assert!(!MicEngine::is_legacy_mic_sink_selection("streamer_kit_stream_mix"));
        assert!(!MicEngine::is_legacy_mic_sink_selection("StreamerKit-StreamMix"));
        assert!(!MicEngine::is_legacy_mic_sink_selection(""));
    }
}

#[cfg(test)]
mod linux_global_mic_guard_tests {
    use super::{find_hijacked_ai_mic_source_outputs, is_streamer_kit_virtual_pulse_node, pick_non_virtual_default_sink};

    #[test]
    fn virtual_pulse_node_matches_virtual_nodes_and_rejects_hardware() {
        assert!(is_streamer_kit_virtual_pulse_node("streamer_kit_mic"));
        assert!(is_streamer_kit_virtual_pulse_node("streamer_kit_mic_sink"));
        assert!(is_streamer_kit_virtual_pulse_node("streamer_kit_mic_sink.monitor"));
        assert!(is_streamer_kit_virtual_pulse_node("streamer_kit_stream_mix"));
        assert!(is_streamer_kit_virtual_pulse_node("streamer_kit_stream_mix.monitor"));
        assert!(is_streamer_kit_virtual_pulse_node("  Streamer_Kit_Mic  "));
        assert!(!is_streamer_kit_virtual_pulse_node("alsa_input.usb-BE-2.analog-stereo"));
        assert!(!is_streamer_kit_virtual_pulse_node("analog-stereo"));
        assert!(!is_streamer_kit_virtual_pulse_node("hdmi-stereo"));
        assert!(!is_streamer_kit_virtual_pulse_node(""));
    }

    #[test]
    fn hijacked_ai_mic_detection_catches_virtual_and_monitor_sources() {
        let sources_short = "67\tstreamer_kit_mic\t48000\n\
68\tstreamer_kit_mic_sink.monitor\t48000\n\
69\talsa_input.usb-BE-2.analog-stereo\t48000\n";
        let source_outputs = "Source Output #213\n\
\tSource: 67\n\
\tmedia.name = \"AI Mic Input\"\n\
Source Output #214\n\
\tSource: 67\n\
\tmedia.name = \"WEBRTC VoiceEngine\"\n\
Source Output #215\n\
\tSource: 69\n\
\tmedia.name = \"AI Mic Input\"\n\
Source Output #216\n\
\tSource: 68\n\
\tmedia.name = \"AI Mic Input\"\n";
        assert_eq!(
            find_hijacked_ai_mic_source_outputs(source_outputs, sources_short),
            vec!["213".to_string(), "216".to_string()]
        );
        // Empty / unknown-source inputs yield nothing and never panic.
        assert!(find_hijacked_ai_mic_source_outputs("", "").is_empty());
        assert!(find_hijacked_ai_mic_source_outputs(
            "Source Output #1\n\tSource: 999\n\tmedia.name = \"AI Mic Input\"\n",
            sources_short
        )
        .is_empty());
    }

    #[test]
    fn non_virtual_default_sink_prefers_non_hdmi_hardware() {
        let sinks_short = "1\tstreamer_kit_stream_mix\t48000\n\
2\thdmi-stereo\t48000\n\
3\tanalog-stereo\t48000\n";
        assert_eq!(
            pick_non_virtual_default_sink("streamer_kit_stream_mix", sinks_short),
            Some("analog-stereo".to_string())
        );
        assert_eq!(
            pick_non_virtual_default_sink("streamer_kit_mic_sink", sinks_short),
            Some("analog-stereo".to_string())
        );
        // Real hardware default is left untouched.
        assert_eq!(pick_non_virtual_default_sink("analog-stereo", sinks_short), None);
        assert_eq!(pick_non_virtual_default_sink("hdmi-stereo", sinks_short), None);
        // Only virtual sinks available: no safe replacement.
        assert_eq!(
            pick_non_virtual_default_sink("streamer_kit_stream_mix", "1\tstreamer_kit_mic_sink\t48000\n"),
            None
        );
    }
}
