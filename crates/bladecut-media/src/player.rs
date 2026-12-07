use crate::error::{MediaError, MediaResult};
use crate::probe::{ensure_ffmpeg_initialized, probe_media, verify_readable_file};
use bladecut_core::{MediaInfo, StreamType};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use ffmpeg_next as ffmpeg;
use ffmpeg_sys_next as ffi;
use ringbuf::HeapRb;
use ringbuf::traits::{Consumer, Observer, Producer, Split};
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicI64, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};
use std::sync::{Arc, RwLock};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

const MAX_GOP_CACHE_FRAMES: usize = 18;
const MAX_SEEK_PREROLL_FRAMES: usize = 900;
const DEFAULT_PREVIEW_MAX_WIDTH: u32 = 1280;
const DEFAULT_PREVIEW_MAX_HEIGHT: u32 = 720;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ColorMatrixCode {
    Bt709 = 0,
    Bt601 = 1,
    Bt2020 = 2,
}

/// Decoded viewport-scaled YUV420P preview frame ready for zero-GC WebGL2 `texSubImage2D` upload.
#[derive(Debug, Clone)]
pub struct PreviewFrame {
    pub seq: u64,
    pub pts_us: i64,
    pub width: u32,
    pub height: u32,
    pub color_matrix: ColorMatrixCode,
    pub is_full_range: bool,
    pub rotation_cw_deg: u16,
    /// Tightly packed planar YUV420P bytes: `[Y (w*h) | U (w/2*h/2) | V (w/2*h/2)]`.
    pub yuv420p: Vec<u8>,
}

impl PreviewFrame {
    /// Packs `[32-byte little-endian header | Y | U | V]` for single-hop binary IPC transport.
    pub fn to_binary_packet(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(32 + self.yuv420p.len());
        let rot_quad = u32::from((self.rotation_cw_deg / 90) % 4);
        let flags: u32 = (self.color_matrix as u32 & 0b11)
            | ((rot_quad & 0b11) << 2)
            | (if self.is_full_range { 1 << 6 } else { 0 });

        out.extend_from_slice(&self.seq.to_le_bytes());
        out.extend_from_slice(&self.pts_us.to_le_bytes());
        out.extend_from_slice(&self.width.to_le_bytes());
        out.extend_from_slice(&self.height.to_le_bytes());
        out.extend_from_slice(&self.width.to_le_bytes());
        out.extend_from_slice(&flags.to_le_bytes());
        out.extend_from_slice(&self.yuv420p);
        out
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlayerStatus {
    pub loaded: bool,
    pub playing: bool,
    pub pts_sec: f64,
    pub duration_sec: f64,
    pub rate: f64,
    pub volume: f64,
    pub muted: bool,
    pub frame_seq: u64,
    pub width: u32,
    pub height: u32,
    pub rotation_cw_deg: u16,
    pub hw_backend: String,
    pub active_audio_stream: Option<usize>,
}

enum PlayerCmd {
    Play,
    Pause,
    Seek(f64),
    StepFrame(i32),
    SetRate(f64),
    SetAudioStream(Option<usize>),
    SetRotation(u16),
    SetMaxResolution(u32, u32),
    Shutdown,
}

struct PlayerShared {
    current_frame: RwLock<Option<Arc<PreviewFrame>>>,
    playing: AtomicBool,
    pts_us: AtomicI64,
    duration_us: AtomicI64,
    rate_millix: AtomicI32,
    volume_milli: AtomicI32,
    muted: AtomicBool,
    frame_seq: AtomicU64,
    width: AtomicI32,
    height: AtomicI32,
    rotation_cw_deg: AtomicI32,
    active_audio_stream: AtomicI32,
    hw_backend: RwLock<String>,
}

/// Native Rust universal video/audio playback engine (SPEC §6.2 & ADR-001).
///
/// Hardened against all P0/P1 audit findings:
/// - Generation-tagged audio ring buffer eliminates flush/clock race conditions (F4).
/// - GOP cache replay cursor guarantees glitch-free playback after cache-hit seeks/steps (F3).
/// - `libswresample` full delay draining & seek-time resampler reset prevent leaks and stale audio (F7).
/// - `avcodec_get_hw_config` validation ensures HW accel is only attached when supported (F9).
/// - Graceful clock handoff on audio EOF shorter than video prevents video freezes (F10).
pub struct NativePlayer {
    shared: Arc<PlayerShared>,
    cmd_tx: Sender<PlayerCmd>,
    worker: Option<JoinHandle<()>>,
    info: MediaInfo,
}

impl NativePlayer {
    pub fn open(path: &Path) -> MediaResult<Self> {
        ensure_ffmpeg_initialized()?;
        verify_readable_file(path)?;
        let info = probe_media(path)?;

        let duration_us = (info.duration_sec.unwrap_or(0.0).max(0.0) * 1_000_000.0) as i64;
        let primary_audio = info
            .primary_audio_stream()
            .map(|s| s.index as i32)
            .unwrap_or(-1);
        let init_rot = i32::from(info.display_rotation_cw());

        let shared = Arc::new(PlayerShared {
            current_frame: RwLock::new(None),
            playing: AtomicBool::new(false),
            pts_us: AtomicI64::new(0),
            duration_us: AtomicI64::new(duration_us),
            rate_millix: AtomicI32::new(1000),
            volume_milli: AtomicI32::new(1000),
            muted: AtomicBool::new(false),
            frame_seq: AtomicU64::new(0),
            width: AtomicI32::new(0),
            height: AtomicI32::new(0),
            rotation_cw_deg: AtomicI32::new(init_rot),
            active_audio_stream: AtomicI32::new(primary_audio),
            hw_backend: RwLock::new("initializing".to_string()),
        });

        let (cmd_tx, cmd_rx) = mpsc::channel();
        let (ready_tx, ready_rx) = mpsc::channel::<MediaResult<()>>();

        let path_owned = path.to_path_buf();
        let info_clone = info.clone();
        let shared_clone = Arc::clone(&shared);

        let worker = thread::Builder::new()
            .name("bladecut-player".to_string())
            .spawn(move || {
                run_player_worker(path_owned, info_clone, shared_clone, cmd_rx, ready_tx);
            })
            .map_err(MediaError::Io)?;

        match ready_rx.recv_timeout(Duration::from_secs(15)) {
            Ok(Ok(())) => {}
            Ok(Err(err)) => return Err(err),
            Err(_) => {
                let _ = cmd_tx.send(PlayerCmd::Shutdown);
                return Err(MediaError::CorruptedOrUnreadable {
                    path: path.to_path_buf(),
                    detail: "timed out opening native playback decoder".to_string(),
                });
            }
        }

        Ok(Self {
            shared,
            cmd_tx,
            worker: Some(worker),
            info,
        })
    }

    pub fn media_info(&self) -> &MediaInfo {
        &self.info
    }

    pub fn play(&self) {
        let _ = self.cmd_tx.send(PlayerCmd::Play);
    }

    pub fn pause(&self) {
        let _ = self.cmd_tx.send(PlayerCmd::Pause);
    }

    pub fn toggle_play(&self) -> bool {
        if self.shared.playing.load(Ordering::Relaxed) {
            self.pause();
            false
        } else {
            self.play();
            true
        }
    }

    pub fn seek_to(&self, seconds: f64) {
        if seconds.is_finite() {
            let _ = self.cmd_tx.send(PlayerCmd::Seek(seconds.max(0.0)));
        }
    }

    pub fn step_frame(&self, delta: i32) {
        let _ = self.cmd_tx.send(PlayerCmd::StepFrame(delta));
    }

    pub fn set_rate(&self, rate: f64) {
        if rate.is_finite() && rate.abs() >= 0.1 {
            let clamped = rate.clamp(-8.0, 8.0);
            self.shared
                .rate_millix
                .store((clamped * 1000.0).round() as i32, Ordering::Relaxed);
            let _ = self.cmd_tx.send(PlayerCmd::SetRate(clamped));
        }
    }

    pub fn set_volume(&self, volume: f64) {
        let v = volume.clamp(0.0, 2.0);
        self.shared
            .volume_milli
            .store((v * 1000.0).round() as i32, Ordering::Relaxed);
    }

    pub fn set_muted(&self, muted: bool) {
        self.shared.muted.store(muted, Ordering::Relaxed);
    }

    pub fn set_audio_stream(&self, stream_index: Option<usize>) {
        self.shared
            .active_audio_stream
            .store(stream_index.map_or(-1, |i| i as i32), Ordering::Relaxed);
        let _ = self.cmd_tx.send(PlayerCmd::SetAudioStream(stream_index));
    }

    pub fn set_rotation_cw(&self, deg: u16) {
        let norm = (deg / 90 * 90) % 360;
        self.shared
            .rotation_cw_deg
            .store(i32::from(norm), Ordering::Relaxed);
        let _ = self.cmd_tx.send(PlayerCmd::SetRotation(norm));
    }

    pub fn set_max_resolution(&self, width: u32, height: u32) {
        let _ = self.cmd_tx.send(PlayerCmd::SetMaxResolution(
            width.clamp(320, 3840),
            height.clamp(180, 2160),
        ));
    }

    pub fn latest_frame_if_newer(&self, last_seen_seq: u64) -> Option<Arc<PreviewFrame>> {
        if self.shared.frame_seq.load(Ordering::Acquire) <= last_seen_seq {
            return None;
        }
        self.shared
            .current_frame
            .read()
            .ok()
            .and_then(|guard| guard.clone())
            .filter(|f| f.seq > last_seen_seq)
    }

    pub fn latest_frame(&self) -> Option<Arc<PreviewFrame>> {
        self.shared
            .current_frame
            .read()
            .ok()
            .and_then(|guard| guard.clone())
    }

    pub fn status(&self) -> PlayerStatus {
        let hw_backend = self
            .shared
            .hw_backend
            .read()
            .map(|g| g.clone())
            .unwrap_or_else(|_| "unknown".to_string());
        let active_audio = self.shared.active_audio_stream.load(Ordering::Relaxed);
        PlayerStatus {
            loaded: true,
            playing: self.shared.playing.load(Ordering::Relaxed),
            pts_sec: (self.shared.pts_us.load(Ordering::Relaxed) as f64) / 1_000_000.0,
            duration_sec: (self.shared.duration_us.load(Ordering::Relaxed) as f64) / 1_000_000.0,
            rate: f64::from(self.shared.rate_millix.load(Ordering::Relaxed)) / 1000.0,
            volume: f64::from(self.shared.volume_milli.load(Ordering::Relaxed)) / 1000.0,
            muted: self.shared.muted.load(Ordering::Relaxed),
            frame_seq: self.shared.frame_seq.load(Ordering::Relaxed),
            width: self.shared.width.load(Ordering::Relaxed).max(0) as u32,
            height: self.shared.height.load(Ordering::Relaxed).max(0) as u32,
            rotation_cw_deg: self.shared.rotation_cw_deg.load(Ordering::Relaxed).max(0) as u16,
            hw_backend,
            active_audio_stream: if active_audio >= 0 {
                Some(active_audio as usize)
            } else {
                None
            },
        }
    }
}

impl Drop for NativePlayer {
    fn drop(&mut self) {
        let _ = self.cmd_tx.send(PlayerCmd::Shutdown);
        if let Some(handle) = self.worker.take() {
            let _ = handle.join();
        }
    }
}

/// Generation-tagged audio sample eliminating flush/clock races (Audit F4).
#[derive(Clone, Copy)]
struct TaggedSample {
    gen_id: u64,
    sample: f32,
}

/// Optional PipeWire/ALSA/CoreAudio/WASAPI audio playback sink with generation-safe atomic master clock.
struct AudioPlaybackSink {
    _stream: cpal::Stream,
    sample_rate: u32,
    channels: usize,
    producer: ringbuf::HeapProd<TaggedSample>,
    generation: Arc<AtomicU64>,
    current_gen: u64,
    played_frames: Arc<AtomicU64>,
    playing_flag: Arc<AtomicBool>,
}

impl AudioPlaybackSink {
    fn try_open(shared: &Arc<PlayerShared>) -> Option<Self> {
        let host = cpal::default_host();
        let device = host.default_output_device()?;
        let default_cfg = device.default_output_config().ok()?;
        let sample_rate = default_cfg.sample_rate();
        let channels = usize::from(default_cfg.channels()).clamp(1, 2);

        let stream_cfg = cpal::StreamConfig {
            channels: channels as u16,
            sample_rate,
            buffer_size: cpal::BufferSize::Default,
        };

        let rb_cap = ((sample_rate as usize) * channels * 6 / 10).max(4096);
        let rb = HeapRb::<TaggedSample>::new(rb_cap);
        let (producer, mut consumer) = rb.split();

        let generation = Arc::new(AtomicU64::new(1));
        let played_frames = Arc::new(AtomicU64::new(0));
        let playing_flag = Arc::new(AtomicBool::new(false));

        let gen_cb = Arc::clone(&generation);
        let played_cb = Arc::clone(&played_frames);
        let playing_cb = Arc::clone(&playing_flag);
        let shared_cb = Arc::clone(shared);

        let mut last_seen_gen = 1u64;

        let stream = device
            .build_output_stream(
                stream_cfg,
                move |data: &mut [f32], _: &cpal::OutputCallbackInfo| {
                    let active_gen = gen_cb.load(Ordering::Acquire);
                    if active_gen != last_seen_gen {
                        last_seen_gen = active_gen;
                        // Discard ONLY stale samples from prior generations; preserve new generation!
                        while let Some(peek) = consumer.try_peek() {
                            if peek.gen_id < active_gen {
                                let _ = consumer.try_pop();
                            } else {
                                break;
                            }
                        }
                    }

                    if !playing_cb.load(Ordering::Relaxed) {
                        data.fill(0.0);
                        return;
                    }

                    let muted = shared_cb.muted.load(Ordering::Relaxed);
                    let vol = if muted {
                        0.0
                    } else {
                        (shared_cb.volume_milli.load(Ordering::Relaxed) as f32) / 1000.0
                    };

                    let mut consumed_samples = 0usize;
                    for slot in data.iter_mut() {
                        let mut emitted = 0.0f32;
                        while let Some(item) = consumer.try_pop() {
                            if item.gen_id < active_gen {
                                continue;
                            }
                            emitted = (item.sample * vol).clamp(-1.0, 1.0);
                            consumed_samples += 1;
                            break;
                        }
                        *slot = emitted;
                    }

                    let frames_advanced = (consumed_samples / channels.max(1)) as u64;
                    if frames_advanced > 0 && gen_cb.load(Ordering::Acquire) == active_gen {
                        played_cb.fetch_add(frames_advanced, Ordering::AcqRel);
                    }
                },
                |_err| {},
                None,
            )
            .ok()?;

        stream.play().ok()?;

        Some(Self {
            _stream: stream,
            sample_rate,
            channels,
            producer,
            generation,
            current_gen: 1,
            played_frames,
            playing_flag,
        })
    }

    fn set_playing(&self, playing: bool) {
        self.playing_flag.store(playing, Ordering::Release);
    }

    /// Advances audio generation and resets played frame clock atomically without deleting
    /// samples subsequently pushed under the new generation (Audit F4).
    fn advance_generation(&mut self) {
        self.playing_flag.store(false, Ordering::Release);
        self.current_gen = self.current_gen.wrapping_add(1).max(1);
        self.generation.store(self.current_gen, Ordering::Release);
        self.played_frames.store(0, Ordering::Release);
    }

    fn elapsed_sec(&self) -> f64 {
        let frames = self.played_frames.load(Ordering::Acquire);
        (frames as f64) / f64::from(self.sample_rate.max(1))
    }

    fn is_drained(&self) -> bool {
        self.producer.is_empty()
    }

    fn free_samples(&self) -> usize {
        self.producer.vacant_len()
    }

    fn push_interleaved(&mut self, samples: &[f32]) {
        let gen_id = self.current_gen;
        for &s in samples {
            if self
                .producer
                .try_push(TaggedSample { gen_id, sample: s })
                .is_err()
            {
                break;
            }
        }
    }
}

struct AudioDecoderState {
    ictx: ffmpeg::format::context::Input,
    stream_idx: usize,
    decoder: ffmpeg::decoder::Audio,
    resampler: ffmpeg::software::resampling::Context,
    out_rate: u32,
    out_channels: usize,
    tb_scale: f64,
    pending_pcm: VecDeque<f32>,
    eof: bool,
}

impl AudioDecoderState {
    fn open(path: &Path, stream_idx: usize, out_rate: u32, out_channels: usize) -> Option<Self> {
        let ictx = ffmpeg::format::input(path).ok()?;
        let stream = ictx.stream(stream_idx)?;
        let tb = stream.time_base();
        let tb_scale = if tb.denominator() > 0 {
            f64::from(tb.numerator()) / f64::from(tb.denominator())
        } else {
            1.0
        };
        let params = stream.parameters();
        let ctx = ffmpeg::codec::context::Context::from_parameters(params).ok()?;
        let decoder = ctx.decoder().audio().ok()?;
        let resampler = build_audio_resampler(&decoder, out_rate, out_channels)?;

        Some(Self {
            ictx,
            stream_idx,
            decoder,
            resampler,
            out_rate,
            out_channels,
            tb_scale,
            pending_pcm: VecDeque::new(),
            eof: false,
        })
    }

    fn seek(&mut self, target_sec: f64) {
        self.pending_pcm.clear();
        self.eof = false;
        let seek_ts = (target_sec.max(0.0) * (ffi::AV_TIME_BASE as f64)) as i64;
        let _ = self.ictx.seek(seek_ts, ..seek_ts);
        self.decoder.flush();
        // Audit F7: rebuild resampler on seek to purge stale FIFO audio from prior position
        if let Some(fresh) = build_audio_resampler(&self.decoder, self.out_rate, self.out_channels)
        {
            self.resampler = fresh;
        }

        let mut decoded = ffmpeg::frame::Audio::empty();
        for (s, pkt) in self.ictx.packets() {
            if s.index() != self.stream_idx {
                continue;
            }
            if self.decoder.send_packet(&pkt).is_err() {
                continue;
            }
            let mut reached = false;
            while self.decoder.receive_frame(&mut decoded).is_ok() {
                let pts_sec = decoded
                    .pts()
                    .map(|p| (p as f64) * self.tb_scale)
                    .unwrap_or(target_sec);
                if pts_sec + 0.04 >= target_sec {
                    push_resampled_into(
                        &mut self.resampler,
                        self.out_rate,
                        self.out_channels,
                        &mut self.pending_pcm,
                        &decoded,
                    );
                    reached = true;
                }
            }
            if reached {
                break;
            }
        }
    }

    fn pump_into(&mut self, sink: &mut AudioPlaybackSink) {
        drain_pending_to_sink(&mut self.pending_pcm, sink);
        if self.eof || sink.free_samples() < 2048 {
            return;
        }

        let mut decoded = ffmpeg::frame::Audio::empty();
        let mut packets_read = 0usize;
        for (s, pkt) in self.ictx.packets() {
            if s.index() != self.stream_idx {
                continue;
            }
            packets_read += 1;
            if self.decoder.send_packet(&pkt).is_ok() {
                while self.decoder.receive_frame(&mut decoded).is_ok() {
                    push_resampled_into(
                        &mut self.resampler,
                        self.out_rate,
                        self.out_channels,
                        &mut self.pending_pcm,
                        &decoded,
                    );
                }
            }
            drain_pending_to_sink(&mut self.pending_pcm, sink);
            if sink.free_samples() < 2048 || packets_read >= 12 {
                return;
            }
        }

        // Audit F7: flush decoder and libswresample tail cleanly on EOF
        let _ = self.decoder.send_eof();
        while self.decoder.receive_frame(&mut decoded).is_ok() {
            push_resampled_into(
                &mut self.resampler,
                self.out_rate,
                self.out_channels,
                &mut self.pending_pcm,
                &decoded,
            );
        }
        flush_resampler_into(
            &mut self.resampler,
            self.out_rate,
            self.out_channels,
            &mut self.pending_pcm,
        );
        drain_pending_to_sink(&mut self.pending_pcm, sink);
        self.eof = true;
    }
}

fn build_audio_resampler(
    decoder: &ffmpeg::decoder::Audio,
    out_rate: u32,
    out_channels: usize,
) -> Option<ffmpeg::software::resampling::Context> {
    let target_layout = if out_channels == 1 {
        ffmpeg::ChannelLayout::MONO
    } else {
        ffmpeg::ChannelLayout::STEREO
    };
    let in_layout = if decoder.channel_layout().is_empty() {
        ffmpeg::ChannelLayout::default(i32::from(decoder.channels()))
    } else {
        decoder.channel_layout()
    };
    ffmpeg::software::resampling::Context::get(
        decoder.format(),
        in_layout,
        decoder.rate(),
        ffmpeg::format::Sample::F32(ffmpeg::format::sample::Type::Packed),
        target_layout,
        out_rate,
    )
    .ok()
}

fn new_f32_audio_frame(out_rate: u32, out_channels: usize) -> ffmpeg::frame::Audio {
    let mut f = ffmpeg::frame::Audio::empty();
    f.set_format(ffmpeg::format::Sample::F32(
        ffmpeg::format::sample::Type::Packed,
    ));
    f.set_channel_layout(if out_channels == 1 {
        ffmpeg::ChannelLayout::MONO
    } else {
        ffmpeg::ChannelLayout::STEREO
    });
    f.set_rate(out_rate);
    f
}

fn append_audio_frame_samples(out: &ffmpeg::frame::Audio, pending_pcm: &mut VecDeque<f32>) {
    // Audit F7: guard against 0-sample / 0-plane frames before calling `data(0)`
    if out.samples() == 0 || out.planes() == 0 {
        return;
    }
    let channels = usize::from(out.channels()).max(1);
    let total_floats = out.samples() * channels;
    let raw_bytes = out.data(0);
    let available = (raw_bytes.len() / 4).min(total_floats);
    for &chunk in raw_bytes[..available * 4].as_chunks::<4>().0 {
        let v = f32::from_le_bytes(chunk);
        pending_pcm.push_back(if v.is_finite() { v } else { 0.0 });
    }
}

fn push_resampled_into(
    resampler: &mut ffmpeg::software::resampling::Context,
    out_rate: u32,
    out_channels: usize,
    pending_pcm: &mut VecDeque<f32>,
    decoded: &ffmpeg::frame::Audio,
) {
    let mut out = ffmpeg::frame::Audio::empty();
    if let Ok(mut delay) = resampler.run(decoded, &mut out) {
        append_audio_frame_samples(&out, pending_pcm);
        // Audit F7: drain buffered upsampled FIFO samples so SwrContext never leaks memory
        while delay.is_some() {
            let mut extra = new_f32_audio_frame(out_rate, out_channels);
            match resampler.flush(&mut extra) {
                Ok(next_delay) => {
                    append_audio_frame_samples(&extra, pending_pcm);
                    if extra.samples() == 0 {
                        break;
                    }
                    delay = next_delay;
                }
                Err(_) => break,
            }
        }
    }
}

fn flush_resampler_into(
    resampler: &mut ffmpeg::software::resampling::Context,
    out_rate: u32,
    out_channels: usize,
    pending_pcm: &mut VecDeque<f32>,
) {
    loop {
        let mut flushed = new_f32_audio_frame(out_rate, out_channels);
        match resampler.flush(&mut flushed) {
            Ok(Some(_)) if flushed.samples() > 0 => {
                append_audio_frame_samples(&flushed, pending_pcm)
            }
            Ok(None) => {
                if flushed.samples() > 0 {
                    append_audio_frame_samples(&flushed, pending_pcm);
                }
                break;
            }
            _ => break,
        }
    }
}

fn drain_pending_to_sink(pending_pcm: &mut VecDeque<f32>, sink: &mut AudioPlaybackSink) {
    while !pending_pcm.is_empty() && sink.free_samples() > 0 {
        let mut batch = [0.0f32; 1024];
        let to_take = pending_pcm.len().min(sink.free_samples()).min(batch.len());
        for item in batch.iter_mut().take(to_take) {
            if let Some(s) = pending_pcm.pop_front() {
                *item = s;
            }
        }
        sink.push_interleaved(&batch[..to_take]);
    }
}

struct VideoDecodeState {
    ictx: ffmpeg::format::context::Input,
    video_idx: usize,
    decoder: ffmpeg::decoder::Video,
    tb_scale: f64,
    frame_dur_sec: f64,
    max_width: u32,
    max_height: u32,
    rotation_cw_deg: u16,
    color_matrix: ColorMatrixCode,
    is_full_range: bool,
    scaler: Option<(
        ffmpeg::format::Pixel,
        u32,
        u32,
        u32,
        u32,
        ffmpeg::software::scaling::Context,
    )>,
    gop_cache: VecDeque<Arc<PreviewFrame>>,
    /// Index of the most recently presented frame within `gop_cache` (Audit F3 replay continuity).
    cache_cursor: Option<usize>,
    last_decoded_pts_us: Option<i64>,
    next_seq: u64,
    hw_backend: String,
    eof: bool,
}

impl VideoDecodeState {
    fn open(path: &Path, info: &MediaInfo) -> MediaResult<Self> {
        let ictx = ffmpeg::format::input(path).map_err(|e| MediaError::CorruptedOrUnreadable {
            path: path.to_path_buf(),
            detail: e.to_string(),
        })?;

        let primary_video = info
            .primary_video_stream()
            .ok_or(MediaError::NoVideoStream)?;
        let video_idx = primary_video.index;
        let stream = ictx.stream(video_idx).ok_or(MediaError::NoVideoStream)?;
        let tb = stream.time_base();
        let tb_scale = if tb.denominator() > 0 {
            f64::from(tb.numerator()) / f64::from(tb.denominator())
        } else {
            1.0
        };
        let frame_dur_sec = primary_video
            .effective_fps()
            .and_then(|r| r.frame_duration_sec())
            .unwrap_or(1.0 / 30.0);

        let (decoder, hw_backend) = open_video_decoder_hw_first(
            &stream,
            primary_video.width.unwrap_or(0),
            primary_video.height.unwrap_or(0),
        )?;

        let color_matrix = match primary_video.color.space.as_deref() {
            Some("bt470bg" | "smpte170m" | "fcc") => ColorMatrixCode::Bt601,
            Some("bt2020nc" | "bt2020c") => ColorMatrixCode::Bt2020,
            _ => ColorMatrixCode::Bt709,
        };
        let is_full_range = matches!(
            primary_video.color.range.as_deref(),
            Some("pc" | "jpeg" | "full")
        );

        Ok(Self {
            ictx,
            video_idx,
            decoder,
            tb_scale,
            frame_dur_sec,
            max_width: DEFAULT_PREVIEW_MAX_WIDTH,
            max_height: DEFAULT_PREVIEW_MAX_HEIGHT,
            rotation_cw_deg: primary_video.rotation_cw_deg,
            color_matrix,
            is_full_range,
            scaler: None,
            gop_cache: VecDeque::with_capacity(MAX_GOP_CACHE_FRAMES),
            cache_cursor: None,
            last_decoded_pts_us: None,
            next_seq: 1,
            hw_backend,
            eof: false,
        })
    }

    fn stamp_cached(&mut self, idx: usize) -> Option<Arc<PreviewFrame>> {
        let base = self.gop_cache.get(idx)?.clone();
        let mut stamped = (*base).clone();
        stamped.seq = self.next_seq;
        stamped.rotation_cw_deg = self.rotation_cw_deg; // Audit F11: reflect live rotation
        self.next_seq += 1;
        self.cache_cursor = Some(idx);
        Some(Arc::new(stamped))
    }

    /// Returns the next frame in presentation order, replaying cached GOP frames seamlessly
    /// before reading new packets from `libavformat` (Audit F3).
    fn next_frame(&mut self) -> Option<Arc<PreviewFrame>> {
        if let Some(cur) = self.cache_cursor
            && cur + 1 < self.gop_cache.len()
        {
            return self.stamp_cached(cur + 1);
        }
        self.decode_from_stream()
    }

    fn decode_from_stream(&mut self) -> Option<Arc<PreviewFrame>> {
        if self.eof {
            return None;
        }
        let mut raw_frame = ffmpeg::frame::Video::empty();

        if self.decoder.receive_frame(&mut raw_frame).is_ok() {
            return self.convert_and_cache_frame(&raw_frame);
        }

        for (stream, packet) in self.ictx.packets() {
            if stream.index() != self.video_idx {
                continue;
            }
            if self.decoder.send_packet(&packet).is_err() {
                continue;
            }
            if self.decoder.receive_frame(&mut raw_frame).is_ok() {
                return self.convert_and_cache_frame(&raw_frame);
            }
        }

        let _ = self.decoder.send_eof();
        if self.decoder.receive_frame(&mut raw_frame).is_ok() {
            return self.convert_and_cache_frame(&raw_frame);
        }
        self.eof = true;
        None
    }

    fn seek_exact(&mut self, target_sec: f64) -> Option<Arc<PreviewFrame>> {
        let target_us = (target_sec.max(0.0) * 1_000_000.0).round() as i64;
        let tol_us = (self.frame_dur_sec * 600_000.0) as i64;

        // O(1) cache hit check preserving replay cursor for subsequent playback/stepping (Audit F3)
        if let Some((hit_idx, _)) = self
            .gop_cache
            .iter()
            .enumerate()
            .min_by_key(|(_, f)| (f.pts_us - target_us).abs())
            .filter(|(_, f)| (f.pts_us - target_us).abs() <= tol_us)
        {
            return self.stamp_cached(hit_idx);
        }

        self.gop_cache.clear();
        self.cache_cursor = None;
        self.last_decoded_pts_us = None;
        self.eof = false;

        let seek_ts = (target_sec.max(0.0) * (ffi::AV_TIME_BASE as f64)) as i64;
        let _ = self.ictx.seek(seek_ts, ..seek_ts);
        self.decoder.flush();

        let mut last_frame: Option<Arc<PreviewFrame>> = None;
        for _ in 0..MAX_SEEK_PREROLL_FRAMES {
            let Some(frame) = self.decode_from_stream() else {
                break;
            };
            let pts = frame.pts_us;
            last_frame = Some(frame);
            if pts + ((self.frame_dur_sec * 450_000.0) as i64) >= target_us {
                break;
            }
        }
        last_frame
    }

    fn step_frame(&mut self, current_pts_us: i64, delta: i32) -> Option<Arc<PreviewFrame>> {
        if delta == 0 {
            return None;
        }
        if delta > 0 {
            let steps = delta.min(60) as usize;
            let mut out = None;
            for _ in 0..steps {
                if let Some(f) = self.next_frame() {
                    out = Some(f);
                } else {
                    break;
                }
            }
            out
        } else {
            let target_step = (-delta).min(60) as usize;
            if let Some(cur) = self.cache_cursor
                && cur >= target_step
            {
                return self.stamp_cached(cur - target_step);
            }
            let target_sec = ((current_pts_us as f64) / 1_000_000.0
                - (target_step as f64) * self.frame_dur_sec)
                .max(0.0);
            self.seek_exact(target_sec)
        }
    }

    fn convert_and_cache_frame(
        &mut self,
        decoded: &ffmpeg::frame::Video,
    ) -> Option<Arc<PreviewFrame>> {
        let mut sw_holder = ffmpeg::frame::Video::empty();
        let src_frame: &ffmpeg::frame::Video = if is_hw_pixel_format(decoded.format()) {
            let transfer_ok = unsafe {
                ffi::av_hwframe_transfer_data(sw_holder.as_mut_ptr(), decoded.as_ptr(), 0) == 0
            };
            if !transfer_ok {
                return None;
            }
            sw_holder.set_pts(decoded.pts());
            unsafe {
                let raw_dst = sw_holder.as_mut_ptr();
                let raw_src = decoded.as_ptr();
                if !raw_dst.is_null() && !raw_src.is_null() {
                    (*raw_dst).best_effort_timestamp = (*raw_src).best_effort_timestamp;
                }
            }
            &sw_holder
        } else {
            decoded
        };

        let src_w = src_frame.width();
        let src_h = src_frame.height();
        if src_w == 0 || src_h == 0 {
            return None;
        }

        let (out_w, out_h) = fit_even_dimensions(src_w, src_h, self.max_width, self.max_height);
        let src_fmt = src_frame.format();

        let rebuild_scaler = match &self.scaler {
            Some((f, sw, sh, ow, oh, _)) => {
                *f != src_fmt || *sw != src_w || *sh != src_h || *ow != out_w || *oh != out_h
            }
            None => true,
        };
        if rebuild_scaler {
            let ctx = ffmpeg::software::scaling::Context::get(
                src_fmt,
                src_w,
                src_h,
                ffmpeg::format::Pixel::YUV420P,
                out_w,
                out_h,
                ffmpeg::software::scaling::Flags::BILINEAR,
            )
            .ok()?;
            self.scaler = Some((src_fmt, src_w, src_h, out_w, out_h, ctx));
        }

        let mut scaled = ffmpeg::frame::Video::empty();
        if let Some((_, _, _, _, _, ref mut ctx)) = self.scaler {
            ctx.run(src_frame, &mut scaled).ok()?;
        }
        if scaled.planes() < 3 {
            return None;
        }

        let y_len = (out_w as usize) * (out_h as usize);
        let uv_w = (out_w as usize) / 2;
        let uv_h = (out_h as usize) / 2;
        let uv_len = uv_w * uv_h;
        let mut packed = Vec::with_capacity(y_len + uv_len * 2);

        copy_plane_tight(
            &mut packed,
            scaled.data(0),
            scaled.stride(0),
            out_w as usize,
            out_h as usize,
        );
        copy_plane_tight(&mut packed, scaled.data(1), scaled.stride(1), uv_w, uv_h);
        copy_plane_tight(&mut packed, scaled.data(2), scaled.stride(2), uv_w, uv_h);

        // Audit F19: prefer `best_effort_timestamp` with monotonic fallback if missing
        let raw_ts = unsafe {
            let p = src_frame.as_ptr();
            if !p.is_null() && (*p).best_effort_timestamp != ffi::AV_NOPTS_VALUE {
                Some((*p).best_effort_timestamp)
            } else {
                src_frame.pts()
            }
        };
        let pts_us = match raw_ts {
            Some(ts) => ((ts as f64) * self.tb_scale * 1_000_000.0).round() as i64,
            None => self
                .last_decoded_pts_us
                .map(|prev| prev + (self.frame_dur_sec * 1_000_000.0).round() as i64)
                .unwrap_or(0),
        };
        self.last_decoded_pts_us = Some(pts_us);

        let seq = self.next_seq;
        self.next_seq += 1;

        let frame = Arc::new(PreviewFrame {
            seq,
            pts_us,
            width: out_w,
            height: out_h,
            color_matrix: self.color_matrix,
            is_full_range: self.is_full_range,
            rotation_cw_deg: self.rotation_cw_deg,
            yuv420p: packed,
        });

        if self.gop_cache.len() >= MAX_GOP_CACHE_FRAMES {
            self.gop_cache.pop_front();
        }
        self.gop_cache.push_back(Arc::clone(&frame));
        self.cache_cursor = Some(self.gop_cache.len() - 1);

        Some(frame)
    }
}

fn copy_plane_tight(dst: &mut Vec<u8>, src: &[u8], stride: usize, width: usize, height: usize) {
    if stride == width && src.len() >= width * height {
        dst.extend_from_slice(&src[..width * height]);
        return;
    }
    for row in 0..height {
        let start = row * stride;
        let end = start + width;
        if end <= src.len() {
            dst.extend_from_slice(&src[start..end]);
        } else {
            dst.resize(dst.len() + width, 0);
        }
    }
}

fn fit_even_dimensions(src_w: u32, src_h: u32, max_w: u32, max_h: u32) -> (u32, u32) {
    let scale = (f64::from(max_w) / f64::from(src_w))
        .min(f64::from(max_h) / f64::from(src_h))
        .min(1.0);
    let w = (((f64::from(src_w) * scale).round() as u32).max(16) & !1).max(2);
    let h = (((f64::from(src_h) * scale).round() as u32).max(16) & !1).max(2);
    (w, h)
}

fn is_hw_pixel_format(fmt: ffmpeg::format::Pixel) -> bool {
    unsafe {
        let desc = ffi::av_pix_fmt_desc_get(fmt.into());
        if desc.is_null() {
            false
        } else {
            ((*desc).flags & (ffi::AV_PIX_FMT_FLAG_HWACCEL as u64)) != 0
        }
    }
}

/// Checks via `avcodec_get_hw_config` whether the codec actually supports `dev_type`
/// using `AV_CODEC_HW_CONFIG_METHOD_HW_DEVICE_CTX` (Audit F9).
fn codec_supports_hw_device(codec_id: ffmpeg::codec::Id, dev_type: ffi::AVHWDeviceType) -> bool {
    unsafe {
        let codec = ffi::avcodec_find_decoder(codec_id.into());
        if codec.is_null() {
            return false;
        }
        let mut idx = 0;
        loop {
            let cfg = ffi::avcodec_get_hw_config(codec, idx);
            if cfg.is_null() {
                return false;
            }
            if (*cfg).device_type == dev_type
                && ((*cfg).methods & (ffi::AV_CODEC_HW_CONFIG_METHOD_HW_DEVICE_CTX as i32)) != 0
            {
                return true;
            }
            idx += 1;
        }
    }
}

fn open_video_decoder_hw_first(
    stream: &ffmpeg::Stream<'_>,
    coded_width: u32,
    coded_height: u32,
) -> MediaResult<(ffmpeg::decoder::Video, String)> {
    let params = stream.parameters();
    let codec_id = params.id();

    let hw_pref = std::env::var("BLADECUT_HWACCEL")
        .unwrap_or_else(|_| "auto".to_string())
        .to_ascii_lowercase();

    // CUDA's driver context reserves ~190-220 MB of host RSS regardless of stream size.
    // On <=1080p previews, bounded multi-threaded CPU decoding runs in <2 ms/frame using ~20 MB RAM,
    // so auto mode engages CUDA only for UHD/4K+ streams (>1920px) unless forced via BLADECUT_HWACCEL=cuda.
    let is_uhd = coded_width.max(coded_height) > 1920;
    let has_nvidia_linux =
        cfg!(target_os = "linux") && std::path::Path::new("/proc/driver/nvidia/version").exists();

    let mut hw_candidates: Vec<(ffi::AVHWDeviceType, &'static str)> = Vec::new();
    match hw_pref.as_str() {
        "sw" | "software" | "off" | "none" => {}
        "cuda" => {
            hw_candidates.push((ffi::AVHWDeviceType::AV_HWDEVICE_TYPE_CUDA, "cuda"));
        }
        "vaapi" => {
            hw_candidates.push((ffi::AVHWDeviceType::AV_HWDEVICE_TYPE_VAAPI, "vaapi"));
        }
        _ => {
            if is_uhd {
                hw_candidates.push((ffi::AVHWDeviceType::AV_HWDEVICE_TYPE_CUDA, "cuda"));
            }
            if !has_nvidia_linux {
                hw_candidates.push((ffi::AVHWDeviceType::AV_HWDEVICE_TYPE_VAAPI, "vaapi"));
            }
            hw_candidates.push((
                ffi::AVHWDeviceType::AV_HWDEVICE_TYPE_VIDEOTOOLBOX,
                "videotoolbox",
            ));
            hw_candidates.push((ffi::AVHWDeviceType::AV_HWDEVICE_TYPE_D3D11VA, "d3d11va"));
        }
    }

    for (dev_type, name) in hw_candidates {
        if !codec_supports_hw_device(codec_id, dev_type) {
            continue;
        }
        let mut hw_ctx: *mut ffi::AVBufferRef = std::ptr::null_mut();
        let created = unsafe {
            ffi::av_hwdevice_ctx_create(
                &mut hw_ctx,
                dev_type,
                std::ptr::null(),
                std::ptr::null_mut(),
                0,
            )
        };
        if created == 0 && !hw_ctx.is_null() {
            if let Ok(mut ctx) = ffmpeg::codec::context::Context::from_parameters(params.clone()) {
                let attached = unsafe {
                    let raw = ctx.as_mut_ptr();
                    let cloned = ffi::av_buffer_ref(hw_ctx);
                    ffi::av_buffer_unref(&mut hw_ctx);
                    if !raw.is_null() && !cloned.is_null() {
                        (*raw).hw_device_ctx = cloned;
                        true
                    } else {
                        if !cloned.is_null() {
                            let mut tmp = cloned;
                            ffi::av_buffer_unref(&mut tmp);
                        }
                        false
                    }
                };
                if attached && let Ok(vid) = ctx.decoder().video() {
                    tracing::debug!("opened hardware video decoder backend: {name}");
                    return Ok((vid, name.to_string()));
                }
            } else {
                unsafe {
                    ffi::av_buffer_unref(&mut hw_ctx);
                }
            }
        }
    }

    let mut ctx = ffmpeg::codec::context::Context::from_parameters(params)?;
    let sw_threads = std::thread::available_parallelism()
        .map(|n| n.get().clamp(1, 4))
        .unwrap_or(2);
    ctx.set_threading(ffmpeg::threading::Config {
        kind: ffmpeg::threading::Type::Frame,
        count: sw_threads,
    });
    let vid = ctx.decoder().video()?;
    Ok((vid, "software".to_string()))
}

fn publish_frame(shared: &Arc<PlayerShared>, frame: Arc<PreviewFrame>) {
    shared.pts_us.store(frame.pts_us, Ordering::Relaxed);
    shared.width.store(frame.width as i32, Ordering::Relaxed);
    shared.height.store(frame.height as i32, Ordering::Relaxed);
    let seq = frame.seq;
    if let Ok(mut guard) = shared.current_frame.write() {
        *guard = Some(frame);
    }
    shared.frame_seq.store(seq, Ordering::Release);
}

#[allow(clippy::too_many_arguments)]
fn execute_seek(
    target_sec: f64,
    video: &mut VideoDecodeState,
    shared: &Arc<PlayerShared>,
    audio_sink: &mut Option<AudioPlaybackSink>,
    audio_dec: &mut Option<AudioDecoderState>,
    playing: bool,
    use_audio_clock: bool,
    clock_anchor_pts_sec: &mut f64,
    clock_anchor_instant: &mut Instant,
) {
    if let Some(f) = video.seek_exact(target_sec) {
        *clock_anchor_pts_sec = (f.pts_us as f64) / 1_000_000.0;
        *clock_anchor_instant = Instant::now();
        publish_frame(shared, f);
    } else {
        *clock_anchor_pts_sec = target_sec;
        *clock_anchor_instant = Instant::now();
    }
    if let Some(sink) = audio_sink.as_mut() {
        sink.advance_generation();
        if use_audio_clock
            && playing
            && let Some(dec) = audio_dec.as_mut()
        {
            dec.seek(*clock_anchor_pts_sec);
            dec.pump_into(sink);
            sink.set_playing(true);
        }
    }
}

fn run_player_worker(
    path: PathBuf,
    info: MediaInfo,
    shared: Arc<PlayerShared>,
    cmd_rx: Receiver<PlayerCmd>,
    ready_tx: Sender<MediaResult<()>>,
) {
    let mut video = match VideoDecodeState::open(&path, &info) {
        Ok(v) => v,
        Err(err) => {
            let _ = ready_tx.send(Err(err));
            return;
        }
    };

    if let Ok(mut hw) = shared.hw_backend.write() {
        *hw = video.hw_backend.clone();
    }

    if let Some(first) = video.next_frame() {
        publish_frame(&shared, first);
    }

    let mut audio_sink = AudioPlaybackSink::try_open(&shared);
    let mut audio_dec = audio_sink.as_ref().and_then(|sink| {
        info.primary_audio_stream()
            .and_then(|a| AudioDecoderState::open(&path, a.index, sink.sample_rate, sink.channels))
    });

    let _ = ready_tx.send(Ok(()));

    let mut playing = false;
    let mut rate = 1.0_f64;
    let mut clock_anchor_pts_sec = (shared.pts_us.load(Ordering::Relaxed) as f64) / 1_000_000.0;
    let mut clock_anchor_instant = Instant::now();
    let mut use_audio_clock = false;

    loop {
        let mut pending_seek: Option<f64> = None;
        let mut shutdown = false;

        let first_cmd = if playing {
            match cmd_rx.try_recv() {
                Ok(c) => Some(c),
                Err(TryRecvError::Empty) => None,
                Err(TryRecvError::Disconnected) => {
                    shutdown = true;
                    None
                }
            }
        } else {
            match cmd_rx.recv_timeout(Duration::from_millis(50)) {
                Ok(c) => Some(c),
                Err(mpsc::RecvTimeoutError::Timeout) => None,
                Err(mpsc::RecvTimeoutError::Disconnected) => {
                    shutdown = true;
                    None
                }
            }
        };

        let mut cmds = Vec::new();
        if let Some(c) = first_cmd {
            cmds.push(c);
        }
        while let Ok(c) = cmd_rx.try_recv() {
            cmds.push(c);
        }

        for cmd in cmds {
            // Audit F11: flush any coalesced Seek BEFORE executing non-Seek state transitions
            if !matches!(cmd, PlayerCmd::Seek(_) | PlayerCmd::Shutdown)
                && let Some(t) = pending_seek.take()
            {
                execute_seek(
                    t,
                    &mut video,
                    &shared,
                    &mut audio_sink,
                    &mut audio_dec,
                    playing,
                    use_audio_clock,
                    &mut clock_anchor_pts_sec,
                    &mut clock_anchor_instant,
                );
            }

            match cmd {
                PlayerCmd::Shutdown => {
                    shutdown = true;
                    break;
                }
                PlayerCmd::Seek(t) => {
                    pending_seek = Some(t);
                }
                PlayerCmd::Play => {
                    playing = true;
                    shared.playing.store(true, Ordering::Relaxed);
                    clock_anchor_pts_sec =
                        (shared.pts_us.load(Ordering::Relaxed) as f64) / 1_000_000.0;
                    clock_anchor_instant = Instant::now();
                    use_audio_clock =
                        (rate - 1.0).abs() < 1e-3 && audio_sink.is_some() && audio_dec.is_some();
                    if let Some(ref mut sink) = audio_sink {
                        sink.advance_generation();
                        if use_audio_clock && let Some(ref mut dec) = audio_dec {
                            dec.seek(clock_anchor_pts_sec);
                            dec.pump_into(sink);
                            sink.set_playing(true);
                        }
                    }
                }
                PlayerCmd::Pause => {
                    playing = false;
                    shared.playing.store(false, Ordering::Relaxed);
                    if let Some(ref sink) = audio_sink {
                        sink.set_playing(false);
                    }
                }
                PlayerCmd::StepFrame(delta) => {
                    playing = false;
                    shared.playing.store(false, Ordering::Relaxed);
                    if let Some(ref sink) = audio_sink {
                        sink.set_playing(false);
                    }
                    let cur_pts = shared.pts_us.load(Ordering::Relaxed);
                    if let Some(f) = video.step_frame(cur_pts, delta) {
                        clock_anchor_pts_sec = (f.pts_us as f64) / 1_000_000.0;
                        publish_frame(&shared, f);
                    }
                }
                PlayerCmd::SetRate(new_rate) => {
                    clock_anchor_pts_sec =
                        (shared.pts_us.load(Ordering::Relaxed) as f64) / 1_000_000.0;
                    clock_anchor_instant = Instant::now();
                    rate = new_rate;
                    use_audio_clock = playing
                        && (rate - 1.0).abs() < 1e-3
                        && audio_sink.is_some()
                        && audio_dec.is_some();
                    if let Some(ref mut sink) = audio_sink {
                        sink.advance_generation();
                        if use_audio_clock && let Some(ref mut dec) = audio_dec {
                            dec.seek(clock_anchor_pts_sec);
                            dec.pump_into(sink);
                            sink.set_playing(true);
                        }
                    }
                }
                PlayerCmd::SetAudioStream(idx_opt) => {
                    audio_dec = idx_opt.and_then(|idx| {
                        let is_audio = info
                            .streams
                            .iter()
                            .any(|s| s.index == idx && s.codec_type == StreamType::Audio);
                        if !is_audio {
                            return None;
                        }
                        audio_sink.as_ref().and_then(|sink| {
                            AudioDecoderState::open(&path, idx, sink.sample_rate, sink.channels)
                        })
                    });
                    if playing {
                        clock_anchor_pts_sec =
                            (shared.pts_us.load(Ordering::Relaxed) as f64) / 1_000_000.0;
                        clock_anchor_instant = Instant::now();
                        use_audio_clock = (rate - 1.0).abs() < 1e-3
                            && audio_sink.is_some()
                            && audio_dec.is_some();
                        if let Some(ref mut sink) = audio_sink {
                            sink.advance_generation();
                            if use_audio_clock && let Some(ref mut dec) = audio_dec {
                                dec.seek(clock_anchor_pts_sec);
                                dec.pump_into(sink);
                                sink.set_playing(true);
                            }
                        }
                    }
                }
                PlayerCmd::SetRotation(deg) => {
                    video.rotation_cw_deg = deg;
                    if let Ok(mut guard) = shared.current_frame.write()
                        && let Some(prev) = guard.as_ref()
                    {
                        let mut updated = (**prev).clone();
                        updated.rotation_cw_deg = deg;
                        updated.seq = video.next_seq;
                        video.next_seq += 1;
                        let seq = updated.seq;
                        *guard = Some(Arc::new(updated));
                        shared.frame_seq.store(seq, Ordering::Release);
                    }
                }
                PlayerCmd::SetMaxResolution(w, h) => {
                    video.max_width = w;
                    video.max_height = h;
                }
            }
        }

        if shutdown {
            if let Some(ref sink) = audio_sink {
                sink.set_playing(false);
            }
            break;
        }

        if let Some(target_sec) = pending_seek {
            execute_seek(
                target_sec,
                &mut video,
                &shared,
                &mut audio_sink,
                &mut audio_dec,
                playing,
                use_audio_clock,
                &mut clock_anchor_pts_sec,
                &mut clock_anchor_instant,
            );
        }

        if !playing {
            continue;
        }

        // Pump PipeWire/cpal audio ringbuffer & handle graceful handoff when audio EOF < video EOF (Audit F10)
        if use_audio_clock {
            if let (Some(sink), Some(dec)) = (audio_sink.as_mut(), audio_dec.as_mut()) {
                dec.pump_into(sink);
                if dec.eof && dec.pending_pcm.is_empty() && sink.is_drained() {
                    clock_anchor_pts_sec += sink.elapsed_sec();
                    clock_anchor_instant = Instant::now();
                    sink.set_playing(false);
                    use_audio_clock = false;
                }
            } else {
                use_audio_clock = false;
            }
        }

        let master_sec = if use_audio_clock
            && let Some(ref sink) = audio_sink
            && sink.elapsed_sec() > 0.0
        {
            clock_anchor_pts_sec + sink.elapsed_sec()
        } else {
            clock_anchor_pts_sec + clock_anchor_instant.elapsed().as_secs_f64() * rate
        };

        if rate < 0.0 {
            if master_sec <= 0.0 {
                playing = false;
                shared.playing.store(false, Ordering::Relaxed);
                continue;
            }
            if let Some(f) = video.seek_exact(master_sec) {
                publish_frame(&shared, f);
            }
            thread::sleep(Duration::from_millis(16));
            continue;
        }

        let cur_pts_sec = (shared.pts_us.load(Ordering::Relaxed) as f64) / 1_000_000.0;
        if cur_pts_sec + video.frame_dur_sec * 0.45 <= master_sec {
            let mut latest: Option<Arc<PreviewFrame>> = None;
            let mut decoded_steps = 0usize;
            while decoded_steps < 8 {
                let Some(f) = video.next_frame() else {
                    playing = false;
                    shared.playing.store(false, Ordering::Relaxed);
                    if let Some(ref sink) = audio_sink {
                        sink.set_playing(false);
                    }
                    break;
                };
                let f_sec = (f.pts_us as f64) / 1_000_000.0;
                latest = Some(f);
                decoded_steps += 1;
                if f_sec + video.frame_dur_sec * 0.35 >= master_sec {
                    break;
                }
            }
            if let Some(f) = latest {
                publish_frame(&shared, f);
            }
        } else {
            let wait_sec = (cur_pts_sec - master_sec).clamp(0.002, 0.012);
            thread::sleep(Duration::from_secs_f64(wait_sec));
        }
    }
}
