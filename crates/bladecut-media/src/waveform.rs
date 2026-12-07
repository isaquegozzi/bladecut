use crate::error::{MediaError, MediaResult};
use crate::probe::{ensure_ffmpeg_initialized, verify_readable_file};
use ffmpeg_next as ffmpeg;
use serde::{Deserialize, Serialize};
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

/// One summary peak bucket for multi-resolution timeline waveform rendering.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct WaveformPeak {
    pub min: f32,
    pub max: f32,
    pub rms: f32,
}

/// Multi-resolution waveform mipmap pyramid (LOD levels) decoded directly via `libavcodec` + `libswresample`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WaveformData {
    pub sample_rate: u32,
    pub duration_sec: f64,
    /// Number of samples aggregated into each base-level peak bin.
    pub samples_per_bin: usize,
    /// Base peaks (highest resolution, e.g., ~200 bins/sec for detailed zooming).
    pub peaks: Vec<WaveformPeak>,
    /// Coarse overview (~1000–2000 bins across entire file) for instant zoomed-out rendering.
    pub overview: Vec<WaveformPeak>,
}

/// Decodes the primary (or specified) audio stream directly in Rust into mono f32 samples
/// and builds a multi-resolution peak pyramid (`peaks` + `overview`) with zero subprocess spawns.
pub fn extract_waveform(
    path: &Path,
    audio_stream_index: Option<usize>,
    target_bins_per_sec: usize,
    cancel: Option<&Arc<AtomicBool>>,
) -> MediaResult<WaveformData> {
    ensure_ffmpeg_initialized()?;
    verify_readable_file(path)?;

    let mut ictx = ffmpeg::format::input(path).map_err(|e| MediaError::CorruptedOrUnreadable {
        path: path.to_path_buf(),
        detail: e.to_string(),
    })?;

    let stream = match audio_stream_index {
        Some(idx) => ictx.stream(idx).ok_or(MediaError::NoAudioStream)?,
        None => ictx
            .streams()
            .best(ffmpeg::media::Type::Audio)
            .ok_or(MediaError::NoAudioStream)?,
    };
    let stream_idx = stream.index();
    let params = stream.parameters();

    let ctx = ffmpeg::codec::context::Context::from_parameters(params)?;
    let mut decoder = ctx.decoder().audio()?;

    // Downsample to 16 kHz mono f32 for ultra-fast waveform peak extraction (~3x faster than 48 kHz stereo)
    let out_rate = 16_000u32;
    let bins_per_sec = target_bins_per_sec.clamp(10, 400);
    let samples_per_bin = (out_rate as usize / bins_per_sec).max(1);

    let in_layout = if decoder.channel_layout().is_empty() {
        ffmpeg::ChannelLayout::default(i32::from(decoder.channels()))
    } else {
        decoder.channel_layout()
    };

    let mut resampler = ffmpeg::software::resampling::Context::get(
        decoder.format(),
        in_layout,
        decoder.rate(),
        ffmpeg::format::Sample::F32(ffmpeg::format::sample::Type::Packed),
        ffmpeg::ChannelLayout::MONO,
        out_rate,
    )?;

    let mut peaks = Vec::new();
    let mut acc_min = 0.0_f32;
    let mut acc_max = 0.0_f32;
    let mut acc_sq = 0.0_f64;
    let mut acc_count = 0usize;
    let mut total_samples = 0u64;

    let mut decoded = ffmpeg::frame::Audio::empty();

    let mut push_frame = |out: &ffmpeg::frame::Audio| {
        if out.samples() == 0 || out.planes() == 0 {
            return;
        }
        let raw_bytes = out.data(0);
        let available = (raw_bytes.len() / 4).min(out.samples());
        for &chunk in raw_bytes[..available * 4].as_chunks::<4>().0 {
            let s = f32::from_le_bytes(chunk);
            let v = if s.is_finite() {
                s.clamp(-1.0, 1.0)
            } else {
                0.0
            };
            if acc_count == 0 {
                acc_min = v;
                acc_max = v;
                acc_sq = f64::from(v) * f64::from(v);
            } else {
                if v < acc_min {
                    acc_min = v;
                }
                if v > acc_max {
                    acc_max = v;
                }
                acc_sq += f64::from(v) * f64::from(v);
            }
            acc_count += 1;
            total_samples += 1;
            if acc_count >= samples_per_bin {
                let rms = (acc_sq / (acc_count as f64)).sqrt() as f32;
                peaks.push(WaveformPeak {
                    min: acc_min,
                    max: acc_max,
                    rms,
                });
                acc_count = 0;
            }
        }
    };

    for (s, packet) in ictx.packets() {
        if cancel.is_some_and(|c| c.load(Ordering::Relaxed)) {
            return Err(MediaError::Cancelled);
        }
        if s.index() != stream_idx {
            continue;
        }
        if decoder.send_packet(&packet).is_err() {
            continue;
        }
        while decoder.receive_frame(&mut decoded).is_ok() {
            let mut resampled = ffmpeg::frame::Audio::empty();
            if let Ok(mut delay) = resampler.run(&decoded, &mut resampled) {
                push_frame(&resampled);
                while delay.is_some() {
                    let mut extra = new_mono_f32_frame(out_rate);
                    match resampler.flush(&mut extra) {
                        Ok(next_delay) => {
                            push_frame(&extra);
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
    }

    let _ = decoder.send_eof();
    while decoder.receive_frame(&mut decoded).is_ok() {
        let mut resampled = ffmpeg::frame::Audio::empty();
        if let Ok(mut delay) = resampler.run(&decoded, &mut resampled) {
            push_frame(&resampled);
            while delay.is_some() {
                let mut extra = new_mono_f32_frame(out_rate);
                match resampler.flush(&mut extra) {
                    Ok(next_delay) => {
                        push_frame(&extra);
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

    // Drain any buffered samples remaining inside libswresample with configured output frame (Audit F16)
    loop {
        let mut flushed = new_mono_f32_frame(out_rate);
        match resampler.flush(&mut flushed) {
            Ok(Some(_)) if flushed.samples() > 0 => push_frame(&flushed),
            Ok(None) => {
                if flushed.samples() > 0 {
                    push_frame(&flushed);
                }
                break;
            }
            _ => break,
        }
    }

    if acc_count > 0 {
        let rms = (acc_sq / (acc_count as f64)).sqrt() as f32;
        peaks.push(WaveformPeak {
            min: acc_min,
            max: acc_max,
            rms,
        });
    }

    let overview = downsample_peaks(&peaks, 1200);
    let duration_sec = (total_samples as f64) / f64::from(out_rate);

    Ok(WaveformData {
        sample_rate: out_rate,
        duration_sec,
        samples_per_bin,
        peaks,
        overview,
    })
}

fn new_mono_f32_frame(sample_rate: u32) -> ffmpeg::frame::Audio {
    let mut frame = ffmpeg::frame::Audio::empty();
    frame.set_format(ffmpeg::format::Sample::F32(
        ffmpeg::format::sample::Type::Packed,
    ));
    frame.set_channel_layout(ffmpeg::ChannelLayout::MONO);
    frame.set_rate(sample_rate);
    frame
}

/// Downsamples a peak array to at most `max_bins` preserving true min/max envelope and RMS energy.
pub fn downsample_peaks(peaks: &[WaveformPeak], max_bins: usize) -> Vec<WaveformPeak> {
    if peaks.len() <= max_bins || max_bins == 0 {
        return peaks.to_vec();
    }
    let chunk = peaks.len().div_ceil(max_bins);
    let mut out = Vec::with_capacity(max_bins);
    for group in peaks.chunks(chunk) {
        let mut min = f32::INFINITY;
        let mut max = f32::NEG_INFINITY;
        let mut rms_sq = 0.0_f64;
        for p in group {
            if p.min < min {
                min = p.min;
            }
            if p.max > max {
                max = p.max;
            }
            rms_sq += f64::from(p.rms) * f64::from(p.rms);
        }
        out.push(WaveformPeak {
            min: if min.is_finite() { min } else { 0.0 },
            max: if max.is_finite() { max } else { 0.0 },
            rms: (rms_sq / (group.len() as f64)).sqrt() as f32,
        });
    }
    out
}
