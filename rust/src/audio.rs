//! Native WASAPI loopback and 64-band stereo analysis, shared by the pointer and widgets.
use std::{
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    thread,
    time::{Duration, Instant},
};
use windows::{
    core::{Result, PCWSTR},
    Win32::{
        Foundation::{CloseHandle, HANDLE, WAIT_FAILED, WAIT_OBJECT_0, WAIT_TIMEOUT},
        Media::Audio::*,
        System::{Com::*, Threading::*},
    },
};
pub mod beat;
pub mod burst;
pub mod chladni;
pub mod disc;
mod disc_layout;
pub mod effects;
pub mod scale;
mod snapshot;
use snapshot::Snapshots;

pub const BAND_COUNT: usize = 64;
pub const SAMPLE_RATE: u32 = 44100;
pub const FFT_SIZE: usize = 4096;
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum LoopbackState {
    #[default]
    Idle,
    Connecting,
    Live,
    Unavailable,
}
#[derive(Clone, Debug)]
pub struct AudioSnapshot {
    pub levels: [f32; BAND_COUNT],
    pub hits: [f32; 18],
    pub audible: bool,
    pub peak: f32,
    pub rms: f32,
    pub frames: u64,
    pub pulse_revision: u64,
    pub device: Arc<str>,
    pub state: LoopbackState,
    pub beat: f32,
    pub onset: f32,
    pub period: f32,
}
impl Default for AudioSnapshot {
    fn default() -> Self {
        Self {
            levels: [0.0; BAND_COUNT],
            hits: [0.0; 18],
            audible: false,
            peak: 0.0,
            rms: 0.0,
            frames: 0,
            pulse_revision: 0,
            device: Arc::from(""),
            state: LoopbackState::Idle,
            beat: 0.0,
            onset: 0.0,
            period: 0.0,
        }
    }
}
struct AudioEvent(isize);
impl AudioEvent {
    fn new() -> Result<Self> {
        let handle = unsafe { CreateEventW(None, false, false, PCWSTR::null())? };
        Ok(Self(handle.0 as isize))
    }

    fn handle(&self) -> HANDLE {
        HANDLE(self.0 as *mut _)
    }

    fn signal(&self) {
        let _ = unsafe { SetEvent(self.handle()) };
    }
}
impl Drop for AudioEvent {
    fn drop(&mut self) {
        let _ = unsafe { CloseHandle(self.handle()) };
    }
}

struct CaptureControl {
    wanted: AtomicBool,
    stop: AtomicBool,
    changed: AudioEvent,
}

pub struct AudioService {
    snapshot: Arc<Snapshots>,
    control: Arc<CaptureControl>,
}
impl AudioService {
    pub fn start() -> Self {
        let snapshot = Arc::new(Snapshots::default());
        let control = Arc::new(CaptureControl {
            wanted: AtomicBool::new(false),
            stop: AtomicBool::new(false),
            changed: AudioEvent::new().expect("WASAPI control event"),
        });
        let target = snapshot.clone();
        let worker_control = control.clone();
        thread::Builder::new()
            .name("InterestingMouse WASAPI".into())
            .spawn(move || unsafe {
                if CoInitializeEx(None, COINIT_MULTITHREADED).is_ok() {
                    capture_worker(target, worker_control);
                    CoUninitialize();
                } else {
                    let mut unavailable = AudioSnapshot::default();
                    unavailable.state = LoopbackState::Unavailable;
                    target.publish(&unavailable);
                }
            })
            .expect("WASAPI worker");
        Self { snapshot, control }
    }
    pub fn listen(&self, wanted: bool) {
        if self.control.wanted.load(Ordering::Relaxed) != wanted
            && self.control.wanted.swap(wanted, Ordering::AcqRel) != wanted
        {
            self.control.changed.signal();
        }
    }
    pub fn snapshot(&self) -> AudioSnapshot {
        self.snapshot.read()
    }
}
impl Drop for AudioService {
    fn drop(&mut self) {
        self.control.stop.store(true, Ordering::Release);
        self.control.changed.signal();
    }
}

#[derive(Clone, Copy, Default)]
struct Complex {
    r: f64,
    i: f64,
}
fn fft(input: &[f32], bins: &mut [Complex]) {
    let n = input.len();
    let bits = n.trailing_zeros();
    for i in 0..n {
        let j = i.reverse_bits() >> (usize::BITS - bits);
        let window = 0.5 * (1.0 - (std::f64::consts::TAU * i as f64 / (n - 1) as f64).cos());
        bins[j] = Complex {
            r: input[i] as f64 * window / n as f64,
            i: 0.0,
        };
    }
    let mut length = 2;
    while length <= n {
        let angle = -std::f64::consts::TAU / length as f64;
        let root = Complex {
            r: angle.cos(),
            i: angle.sin(),
        };
        for base in (0..n).step_by(length) {
            let mut factor = Complex { r: 1.0, i: 0.0 };
            for j in 0..length / 2 {
                let a = bins[base + j];
                let b = bins[base + j + length / 2];
                let t = Complex {
                    r: b.r * factor.r - b.i * factor.i,
                    i: b.r * factor.i + b.i * factor.r,
                };
                bins[base + j] = Complex {
                    r: a.r + t.r,
                    i: a.i + t.i,
                };
                bins[base + j + length / 2] = Complex {
                    r: a.r - t.r,
                    i: a.i - t.i,
                };
                factor = Complex {
                    r: factor.r * root.r - factor.i * root.i,
                    i: factor.r * root.i + factor.i * root.r,
                };
            }
        }
        length *= 2;
    }
}
pub fn band_frequency(boundary: usize) -> f64 {
    40.0 * 400f64.powf(boundary as f64 / BAND_COUNT as f64)
}
pub struct Spectrum {
    left: Vec<f32>,
    right: Vec<f32>,
    left_bins: Vec<Complex>,
    right_bins: Vec<Complex>,
    count: usize,
    zero_run: usize,
    targets: [f32; BAND_COUNT],
    pub levels: [f32; BAND_COUNT],
    pub hits: [f32; 18],
    last_sample: Option<f64>,
    last_audible: Option<f64>,
    pub frames: u64,
    pub peak: f32,
    pub rms: f32,
    pub onset: f32,
    pub beat: f32,
    pub period: f32,
    scale: scale::ScaleSpectrum,
    beat_tracker: beat::BeatTracker,
    paused_at: Option<f64>,
    hold_since: Option<f64>,
}
impl Default for Spectrum {
    fn default() -> Self {
        Self {
            left: vec![0.0; FFT_SIZE],
            right: vec![0.0; FFT_SIZE],
            left_bins: vec![Complex::default(); FFT_SIZE],
            right_bins: vec![Complex::default(); FFT_SIZE],
            count: 0,
            zero_run: 0,
            targets: [0.0; BAND_COUNT],
            levels: [0.0; BAND_COUNT],
            hits: [0.0; 18],
            last_sample: None,
            last_audible: None,
            frames: 0,
            peak: 0.0,
            rms: 0.0,
            onset: 0.0,
            beat: 0.0,
            period: 0.0,
            scale: Default::default(),
            beat_tracker: Default::default(),
            paused_at: None,
            hold_since: None,
        }
    }
}
impl Spectrum {
    pub fn feed(&mut self, stereo: &[f32], silent: bool, now: f64) {
        let all_zero = silent || stereo.iter().all(|&s| s == 0.0);
        if all_zero
            && self.zero_run >= FFT_SIZE
            && !self.audible(now)
            && self.levels.iter().all(|&v| v == 0.0)
            && self.targets.iter().all(|&v| v == 0.0)
        {
            self.peak = 0.0;
            self.rms = 0.0;
            return;
        }
        self.scale.feed(stereo, silent);
        self.beat_tracker.feed(stereo, silent);
        let mut peak = 0f32;
        let mut square = 0f64;
        for pair in stereo.chunks_exact(2) {
            let l = if !silent && pair[0].is_finite() {
                pair[0]
            } else {
                0.0
            };
            let r = if !silent && pair[1].is_finite() {
                pair[1]
            } else {
                0.0
            };
            peak = peak.max(l.abs()).max(r.abs());
            square += (l as f64 * l as f64 + r as f64 * r as f64) / 2.0;
            self.left[self.count] = l;
            self.right[self.count] = r;
            self.count += 1;
            self.zero_run = if l == 0.0 && r == 0.0 {
                (self.zero_run + 1).min(FFT_SIZE)
            } else {
                0
            };
            if self.count == FFT_SIZE {
                if self.zero_run >= FFT_SIZE {
                    self.targets.fill(0.0)
                } else {
                    self.transform(now)
                }
                self.left.copy_within(FFT_SIZE / 2.., 0);
                self.right.copy_within(FFT_SIZE / 2.., 0);
                self.count = FFT_SIZE / 2;
                self.last_sample = Some(now);
                self.frames += 1;
                self.hold_since = None;
            }
        }
        self.peak = peak;
        self.rms = (square / (stereo.len() / 2).max(1) as f64).sqrt() as f32;
        if peak > 2e-4 {
            self.last_audible = Some(now)
        }
        let hits = self.scale.take_hits();
        for i in 0..18 {
            self.hits[i] = self.hits[i].max(hits[i]);
        }
        let pulse = self.beat_tracker.read();
        self.onset = self.onset.max(pulse.onset);
        self.beat = self.beat.max(pulse.beat);
        self.period = pulse.period;
    }
    fn transform(&mut self, _now: f64) {
        fft(&self.left, &mut self.left_bins);
        fft(&self.right, &mut self.right_bins);
        for band in 0..BAND_COUNT {
            let lower = band_frequency(band) * FFT_SIZE as f64 / SAMPLE_RATE as f64;
            let upper = band_frequency(band + 1) * FFT_SIZE as f64 / SAMPLE_RATE as f64;
            let first = (lower.floor() as usize).max(1);
            let last = (upper.ceil() as usize).min(FFT_SIZE / 2);
            let (mut power, mut weights) = (0.0, 0.0);
            for bin in first..=last {
                let l = self.left_bins[bin];
                let r = self.right_bins[bin];
                let weight = (upper.min(bin as f64 + 0.5) - lower.max(bin as f64 - 0.5)).max(0.0);
                power += weight * (l.r * l.r + l.i * l.i + r.r * r.r + r.i * r.i) / 2.0;
                weights += weight;
            }
            let amplitude = 4.0 * (power / weights.max(1e-8)).sqrt();
            self.targets[band] =
                ((20.0 * amplitude.max(1e-8).log10() + 72.0) / 72.0).clamp(0.0, 1.0) as f32;
        }
    }
    pub fn advance(&mut self, seconds: f64, now: f64) {
        let now = self.paused_at.unwrap_or(now);
        if self.hold_since.is_some_and(|at| now - at < 1.0) {
            return;
        }
        let fresh = self.last_sample.is_some_and(|at| now - at < 0.25);
        for b in 0..BAND_COUNT {
            let target = if fresh { self.targets[b] } else { 0.0 };
            let before = self.levels[b];
            self.levels[b] += (target - before)
                * (1.0 - (-seconds / if target > before { 0.022 } else { 0.11 }).exp()) as f32;
            if self.levels[b] < 0.002 {
                self.levels[b] = 0.0;
            }
        }
    }
    pub fn audible(&self, now: f64) -> bool {
        let now = self.paused_at.unwrap_or(now);
        self.last_audible.is_some_and(|at| now - at < 2.5)
    }
    pub fn pause(&mut self, now: f64) {
        self.paused_at = Some(now);
        if self.last_sample.is_some_and(|at| now - at < 0.25)
            || self.hold_since.is_some_and(|at| now - at < 1.0)
        {
            self.hold_since = Some(now);
        }
        self.count = 0;
        self.zero_run = 0;
        self.scale.pause();
        self.beat_tracker.pause();
    }
    pub fn resume(&mut self, now: f64) {
        if let Some(paused) = self.paused_at.take() {
            if let Some(audible) = self.last_audible.as_mut() {
                *audible += now - paused;
            }
            if self.hold_since.is_some() {
                self.hold_since = Some(now);
            }
        }
    }
}
fn range_edge(index: usize) -> f64 {
    const E: [f64; 10] = [
        40.0, 110.0, 220.0, 440.0, 880.0, 1750.0, 3500.0, 6000.0, 9000.0, 12000.0,
    ];
    let band = index / 2;
    if index % 2 == 0 {
        E[band]
    } else {
        (E[band] * E[band + 1]).sqrt()
    }
}

struct Capture {
    client: IAudioClient,
    capture: IAudioCaptureClient,
    id: String,
    silence: Vec<f32>,
    ready: Option<AudioEvent>,
    period: Duration,
}
impl Drop for Capture {
    fn drop(&mut self) {
        unsafe {
            let _ = self.client.Stop();
        }
    }
}
impl Capture {
    unsafe fn drain(&self, spectrum: &mut Spectrum, start: Instant) -> Option<bool> {
        let mut had_packets = false;
        unsafe {
            while self.capture.GetNextPacketSize().ok()? != 0 {
                let mut data = std::ptr::null_mut();
                let mut frames = 0;
                let mut flags = 0;
                self.capture
                    .GetBuffer(&mut data, &mut frames, &mut flags, None, None)
                    .ok()?;
                let len = frames as usize * 2;
                let silent = (flags & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32) != 0 || data.is_null();
                let samples = if silent {
                    self.silence.get(..len)
                } else {
                    Some(std::slice::from_raw_parts(data.cast::<f32>(), len))
                };
                if let Some(samples) = samples {
                    spectrum.feed(samples, silent, start.elapsed().as_secs_f64());
                }
                let valid = samples.is_some();
                self.capture.ReleaseBuffer(frames).ok()?;
                if !valid {
                    return None;
                }
                had_packets = true;
            }
        }
        Some(had_packets)
    }
}
unsafe fn default_device() -> Result<(IMMDevice, String)> {
    unsafe {
        let devices: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
        let device = devices.GetDefaultAudioEndpoint(eRender, eConsole)?;
        let id = device.GetId()?;
        let text = id.to_string()?;
        CoTaskMemFree(Some(id.0.cast()));
        Ok((device, text))
    }
}
const POLL_INTERVAL: Duration = Duration::from_millis(8);
const QUIET_POLL_INTERVAL: Duration = Duration::from_millis(64);
const DEVICE_CHECK: Duration = Duration::from_secs(3);
const IDLE_CLOSE: Duration = Duration::from_secs(30);

unsafe fn open_capture(device: &IMMDevice, id: &str, event_driven: bool) -> Result<Capture> {
    unsafe {
        let client: IAudioClient = device.Activate(CLSCTX_ALL, None)?;
        let ready = event_driven.then(AudioEvent::new).transpose()?;
        let mut flags = AUDCLNT_STREAMFLAGS_LOOPBACK
            | AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM
            | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY;
        if ready.is_some() {
            flags |= AUDCLNT_STREAMFLAGS_EVENTCALLBACK;
        }
        let format = WAVEFORMATEX {
            wFormatTag: 3,
            nChannels: 2,
            nSamplesPerSec: SAMPLE_RATE,
            nAvgBytesPerSec: SAMPLE_RATE * 8,
            nBlockAlign: 8,
            wBitsPerSample: 32,
            cbSize: 0,
        };
        let buffer_duration = if event_driven { 0 } else { 400_000 };
        client.Initialize(
            AUDCLNT_SHAREMODE_SHARED,
            flags,
            buffer_duration,
            0,
            &format,
            None,
        )?;
        if let Some(event) = &ready {
            client.SetEventHandle(event.handle())?;
        }
        let mut period_100ns = 0;
        let period = if event_driven
            && client
                .GetDevicePeriod(Some(&mut period_100ns), None)
                .is_ok()
            && period_100ns > 0
        {
            Duration::from_nanos((period_100ns as u64).saturating_mul(100))
        } else {
            POLL_INTERVAL
        };
        let capture: IAudioCaptureClient = client.GetService()?;
        let silence = vec![0.0; client.GetBufferSize()? as usize * 2];
        client.Start()?;
        Ok(Capture {
            client,
            capture,
            id: id.to_owned(),
            silence,
            ready,
            period,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CaptureWake {
    Control,
    Samples,
    Timeout,
    Failed,
}

fn wait_capture(
    control: &CaptureControl,
    ready: Option<&AudioEvent>,
    deadline: Option<Instant>,
) -> CaptureWake {
    let wait_ms = deadline.map_or(INFINITE, |deadline| {
        deadline
            .saturating_duration_since(Instant::now())
            .as_nanos()
            .div_ceil(1_000_000)
            .min((INFINITE - 1) as u128) as u32
    });
    let result = unsafe {
        match ready {
            Some(ready) => {
                WaitForMultipleObjects(&[control.changed.handle(), ready.handle()], false, wait_ms)
            }
            None => WaitForSingleObject(control.changed.handle(), wait_ms),
        }
    };
    match result {
        WAIT_OBJECT_0 => CaptureWake::Control,
        WAIT_TIMEOUT => CaptureWake::Timeout,
        WAIT_FAILED => CaptureWake::Failed,
        value if ready.is_some() && value.0 == WAIT_OBJECT_0.0 + 1 => CaptureWake::Samples,
        _ => CaptureWake::Failed,
    }
}

unsafe fn capture_worker(shared: Arc<Snapshots>, control: Arc<CaptureControl>) {
    unsafe {
        let start = Instant::now();
        let mut spectrum = Spectrum::default();
        let mut published = AudioSnapshot::default();
        let mut stream: Option<Capture> = None;
        let mut retry = Duration::from_secs(1);
        let mut next_try = start;
        let mut next_device = start;
        let mut last_frame = start;
        let mut idle_since: Option<Instant> = None;
        let mut was_listening = false;
        let mut wake = CaptureWake::Control;
        let mut missed_callbacks = 0;
        let mut polling_device = None;

        while !control.stop.load(Ordering::Acquire) {
            let period = stream.as_ref().map_or(POLL_INTERVAL, |s| s.period);
            let timing =
                crate::diagnostics::Timing::with_period(crate::diagnostics::Metric::Audio, period);
            let now = Instant::now();
            let listening = control.wanted.load(Ordering::Acquire);
            let mut publish = listening;
            if listening != was_listening {
                if listening {
                    idle_since = None;
                    spectrum.resume(now.duration_since(start).as_secs_f64());
                    if stream.as_ref().is_some_and(|s| s.client.Start().is_err()) {
                        stream = None;
                        next_try = now;
                    }
                } else {
                    idle_since = Some(now);
                    spectrum.pause(now.duration_since(start).as_secs_f64());
                    if stream
                        .as_ref()
                        .is_some_and(|s| s.client.Stop().is_err() || s.client.Reset().is_err())
                    {
                        stream = None;
                    }
                }
                was_listening = listening;
            }
            if !listening && idle_since.is_some_and(|at| now >= at + IDLE_CLOSE) {
                stream = None;
                idle_since = None;
                published.state = LoopbackState::Idle;
                published.levels.fill(0.0);
                published.audible = false;
                publish = true;
            }

            if listening && stream.is_some() && now >= next_device {
                next_device = now + DEVICE_CHECK;
                if let Ok((_, id)) = default_device() {
                    if stream.as_ref().is_some_and(|s| s.id != id) {
                        stream = None;
                        next_try = now;
                        retry = Duration::from_secs(1);
                    }
                }
            }
            let mut opened = false;
            if listening && stream.is_none() && now >= next_try {
                published.state = LoopbackState::Connecting;
                shared.publish(&published);
                let capture = default_device().and_then(|(device, id)| {
                    if polling_device.as_deref() != Some(id.as_str()) {
                        if let Ok(capture) = open_capture(&device, &id, true) {
                            return Ok(capture);
                        }
                    }
                    open_capture(&device, &id, false)
                });
                match capture {
                    Ok(capture) => {
                        published.device = Arc::from(capture.id.as_str());
                        crate::diagnostics::line(if capture.ready.is_some() {
                            "AUDIO_CAPTURE mode=event"
                        } else {
                            "AUDIO_CAPTURE mode=poll"
                        });
                        stream = Some(capture);
                        missed_callbacks = 0;
                        retry = Duration::from_secs(1);
                        next_device = Instant::now() + DEVICE_CHECK;
                        published.state = LoopbackState::Live;
                        opened = true;
                    }
                    Err(_) => {
                        published.state = LoopbackState::Unavailable;
                        next_try = Instant::now() + retry;
                        retry = (retry * 2).min(Duration::from_secs(5));
                    }
                }
            }
            if let Some(capture) = stream.as_ref().filter(|_| listening) {
                match capture.drain(&mut spectrum, start) {
                    Some(had_packets) => {
                        // Older Windows releases can accept an event callback on
                        // a loopback stream and never signal it. Keep the old
                        // polling path when a driver behaves this way.
                        if wake == CaptureWake::Samples {
                            missed_callbacks = 0;
                        } else if !opened
                            && had_packets
                            && wake == CaptureWake::Timeout
                            && capture.ready.as_ref().is_some_and(|event| {
                                WaitForSingleObject(event.handle(), 0) == WAIT_TIMEOUT
                            })
                        {
                            missed_callbacks += 1;
                            if missed_callbacks >= 2 {
                                polling_device = Some(capture.id.clone());
                                stream = None;
                                next_try = Instant::now();
                            }
                        }
                    }
                    None => {
                        stream = None;
                        published.state = LoopbackState::Unavailable;
                        next_try = Instant::now() + retry;
                    }
                }
            }

            let frame = Instant::now();
            let dt = frame.duration_since(last_frame).as_secs_f64();
            last_frame = frame;
            let now = frame.duration_since(start).as_secs_f64();
            spectrum.advance(dt, now);
            if listening {
                published.levels = spectrum.levels;
                published.audible = spectrum.audible(now);
                published.peak = spectrum.peak;
                published.rms = spectrum.rms;
                published.frames = spectrum.frames;
                published.period = spectrum.period;
                if spectrum.beat > 0.0
                    || spectrum.onset > 0.0
                    || spectrum.hits.iter().any(|v| *v > 0.0)
                {
                    published.pulse_revision = published.pulse_revision.wrapping_add(1);
                    published.hits = spectrum.hits;
                    published.beat = spectrum.beat;
                    published.onset = spectrum.onset;
                }
                spectrum.hits.fill(0.0);
                spectrum.beat = 0.0;
                spectrum.onset = 0.0;
            }
            if publish {
                shared.publish(&published);
            }
            drop(timing);

            let deadline = if listening {
                let poll = if published.audible || spectrum.levels.iter().any(|&v| v > 0.0) {
                    POLL_INTERVAL
                } else {
                    QUIET_POLL_INTERVAL
                };
                let mut deadline = match &stream {
                    Some(capture) if capture.ready.is_some() => next_device,
                    Some(_) => frame + poll,
                    None => next_try,
                };
                if spectrum.levels.iter().any(|&level| level > 0.0) {
                    deadline = deadline.min(frame + Duration::from_millis(16));
                } else if published.audible {
                    if let Some(at) = spectrum.last_audible {
                        deadline = deadline.min(start + Duration::from_secs_f64(at + 2.5));
                    }
                }
                Some(deadline)
            } else {
                idle_since.map(|at| at + IDLE_CLOSE)
            };
            let ready = stream
                .as_ref()
                .filter(|_| listening)
                .and_then(|capture| capture.ready.as_ref());
            wake = wait_capture(&control, ready, deadline);
            if wake == CaptureWake::Failed {
                published.state = LoopbackState::Unavailable;
                shared.publish(&published);
                crate::diagnostics::line("AUDIO_CAPTURE error=wait_failed");
                break;
            }
        }
    }
}

pub struct MusicWaveTrail {
    pub points: Vec<(f32, f32)>,
    pub visible_right: f32,
    offset: f64,
    smoothed: [f32; 64],
}
impl Default for MusicWaveTrail {
    fn default() -> Self {
        Self {
            points: vec![],
            visible_right: 0.0,
            offset: 0.0,
            smoothed: [0.0; 64],
        }
    }
}
impl MusicWaveTrail {
    pub fn advance(&mut self, seconds: f64, playing: bool, levels: &[f32]) {
        let dt = seconds.clamp(0.0, 0.1);
        if playing {
            let appearing = self.points.is_empty();
            if appearing {
                self.points = vec![(0.0, 169.0); 161];
            }
            self.visible_right = 320.0;
            self.offset = (self.offset + dt * 40.0) % 320.0;
            let n = levels.len().min(64);
            if n == 0 {
                return;
            }
            for i in 0..n {
                self.smoothed[i] =
                    (levels[(i + n - 1) % n] * 0.25 + levels[i] * 0.5 + levels[(i + 1) % n] * 0.25)
                        .clamp(0.0, 1.0);
            }
            let blend = if appearing {
                1.0
            } else {
                (1.0 - (-dt / 0.04).exp()) as f32
            };
            for i in 0..161 {
                let pos = (((i as f64 * 2.0 + self.offset) % 320.0) / 320.0 * n as f64) as f32;
                let j = pos.floor() as usize;
                let t = pos - j as f32;
                let p0 = self.smoothed[(j + n - 1) % n];
                let p1 = self.smoothed[j % n];
                let p2 = self.smoothed[(j + 1) % n];
                let p3 = self.smoothed[(j + 2) % n];
                let v = 0.5
                    * (2.0 * p1
                        + (-p0 + p2) * t
                        + (2.0 * p0 - 5.0 * p1 + 4.0 * p2 - p3) * t * t
                        + (-p0 + 3.0 * p1 - 3.0 * p2 + p3) * t * t * t);
                let target = 169.0 - v.clamp(0.0, 1.0) * 54.0;
                let y = if appearing {
                    target
                } else {
                    self.points[i].1 + (target - self.points[i].1) * blend
                };
                self.points[i] = (i as f32 * 2.0, y);
            }
        } else {
            self.visible_right = (self.visible_right - dt as f32 * 160.0).max(0.0);
            if self.visible_right == 0.0 {
                self.points.clear();
            }
        }
    }

    pub fn is_animating(&self, playing: bool, levels: &[f32]) -> bool {
        if playing {
            self.points.is_empty()
                || self.visible_right < 320.0
                || levels.iter().any(|&v| v > 0.0)
                || self.points.iter().any(|&(_, y)| (y - 169.0).abs() > 0.05)
        } else {
            self.visible_right > 0.0
        }
    }
}

#[derive(Default, Debug)]
pub struct CursorMusicGate {
    pub enter_seconds: f64,
    pub idle_seconds: f64,
    pub active: bool,
    resting: bool,
    held: bool,
}
impl CursorMusicGate {
    pub fn new(enter_seconds: f64) -> Self {
        Self {
            enter_seconds,
            ..Default::default()
        }
    }
    pub fn update(
        &mut self,
        seconds: f64,
        moved_or_input: bool,
        ordinary: bool,
        audible: bool,
        held: bool,
    ) {
        self.resting = ordinary && !moved_or_input;
        self.held = held;
        self.idle_seconds = if moved_or_input || !ordinary {
            0.0
        } else {
            self.idle_seconds + seconds.max(0.0)
        };
        self.active =
            ordinary && audible && !moved_or_input && self.idle_seconds >= self.enter_seconds;
    }
    pub fn wants_capture(&self) -> bool {
        if self.enter_seconds < 3.0 {
            !self.held
        } else {
            self.resting && self.idle_seconds >= (self.enter_seconds - 3.0).max(0.0)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn capture_wait_prioritizes_control_then_delivers_sample_event() {
        let control = CaptureControl {
            wanted: AtomicBool::new(false),
            stop: AtomicBool::new(false),
            changed: AudioEvent::new().unwrap(),
        };
        let samples = AudioEvent::new().unwrap();
        let now = Some(Instant::now());
        assert_eq!(
            wait_capture(&control, Some(&samples), now),
            CaptureWake::Timeout
        );
        samples.signal();
        control.changed.signal();
        assert_eq!(
            wait_capture(&control, Some(&samples), now),
            CaptureWake::Control
        );
        assert_eq!(
            wait_capture(&control, Some(&samples), now),
            CaptureWake::Samples
        );
        assert_eq!(
            wait_capture(&control, Some(&samples), now),
            CaptureWake::Timeout
        );
    }
    #[test]
    fn stereo_phase_inversion_keeps_real_spectrum() {
        let mut s = Spectrum::default();
        let mut samples = vec![];
        for i in 0..8192 {
            let a =
                (std::f64::consts::TAU * 1000.0 * i as f64 / SAMPLE_RATE as f64).sin() as f32 * 0.5;
            samples.extend([a, -a]);
        }
        s.feed(&samples, false, 0.0);
        s.advance(0.2, 0.0);
        let peak = s
            .levels
            .iter()
            .enumerate()
            .max_by(|a, b| a.1.total_cmp(b.1))
            .unwrap()
            .0;
        assert!((band_frequency(peak) - 1000.0).abs() < 180.0);
        assert!(s.levels[peak] > 0.7);
        assert!(s.audible(2.4));
        assert!(!s.audible(2.6));
    }
    #[test]
    fn silence_decays_and_avoids_nan() {
        let mut s = Spectrum::default();
        s.feed(&vec![f32::NAN; 8192], false, 0.0);
        s.advance(1.0, 1.0);
        assert!(s.levels.iter().all(|v| *v == 0.0));
    }
}
