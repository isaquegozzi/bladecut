use crate::error::{MediaError, MediaResult};
use crate::probe::{ensure_ffmpeg_initialized, probe_media, verify_readable_file};
use crate::waveform::extract_waveform;
use serde::{Deserialize, Serialize};
use std::io::{BufRead, BufReader, Read};
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SilenceSplitMode {
    /// Emit each detected silent span `[start, end]` (ideal for invert-cut removal of pauses).
    Bounding,
    /// Split non-silent speech content at the midpoint of each silence gap.
    MidpointSplit,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DetectedInterval {
    pub start_sec: f64,
    pub end_sec: f64,
    pub label: String,
}

/// Detects silent intervals natively in Rust over decoded PCM RMS energy (zero stderr parsing fragility).
///
/// - `noise_db`: threshold in dBFS (e.g. `-45.0` or `-50.0`)
/// - `min_duration_sec`: minimum contiguous silence duration (e.g. `1.0` or `2.0`)
pub fn detect_silence(
    path: &Path,
    audio_stream_index: Option<usize>,
    noise_db: f64,
    min_duration_sec: f64,
    mode: SilenceSplitMode,
    cancel: Option<&Arc<AtomicBool>>,
) -> MediaResult<Vec<DetectedInterval>> {
    // 50 bins/sec = 20ms RMS resolution
    let bins_per_sec = 50usize;
    let wf = extract_waveform(path, audio_stream_index, bins_per_sec, cancel)?;
    let bin_dur = (wf.samples_per_bin as f64) / f64::from(wf.sample_rate);
    let linear_thresh = 10.0_f64.powf(noise_db / 20.0) as f32;

    let mut raw_silences: Vec<(f64, f64)> = Vec::new();
    let mut cur_start: Option<f64> = None;

    for (i, peak) in wf.peaks.iter().enumerate() {
        let t = (i as f64) * bin_dur;
        let is_silent = peak.rms <= linear_thresh;
        match (cur_start, is_silent) {
            (None, true) => cur_start = Some(t),
            (Some(s), false) => {
                if t - s >= min_duration_sec {
                    raw_silences.push((s, t));
                }
                cur_start = None;
            }
            _ => {}
        }
    }
    if let Some(s) = cur_start {
        let end = wf.duration_sec;
        if end - s >= min_duration_sec {
            raw_silences.push((s, end));
        }
    }

    match mode {
        SilenceSplitMode::Bounding => Ok(raw_silences
            .into_iter()
            .enumerate()
            .map(|(i, (s, e))| DetectedInterval {
                start_sec: s,
                end_sec: e,
                label: format!("Silence {}", i + 1),
            })
            .collect()),
        SilenceSplitMode::MidpointSplit => {
            let mut out = Vec::new();
            let mut cursor = 0.0_f64;
            for (s, e) in &raw_silences {
                let mid = s + (e - s) * 0.5;
                if mid > cursor + 0.05 {
                    let clip_idx = out.len() + 1;
                    out.push(DetectedInterval {
                        start_sec: cursor,
                        end_sec: mid,
                        label: format!("Clip {clip_idx}"),
                    });
                    cursor = mid;
                }
            }
            if wf.duration_sec > cursor + 0.05 {
                let idx = out.len() + 1;
                out.push(DetectedInterval {
                    start_sec: cursor,
                    end_sec: wf.duration_sec,
                    label: format!("Clip {idx}"),
                });
            }
            Ok(out)
        }
    }
}

/// Detects visual scene changes via FFmpeg's `select='gt(scene,<threshold>)'` filter
/// streaming metadata live with `direct=1` and cancellation support (SPEC §7.3).
pub fn detect_scene_changes(
    path: &Path,
    threshold: f64,
    cancel: Option<&Arc<AtomicBool>>,
) -> MediaResult<Vec<DetectedInterval>> {
    ensure_ffmpeg_initialized()?;
    verify_readable_file(path)?;
    let info = probe_media(path)?;
    let total_dur = info.duration_sec.unwrap_or(0.0);

    let thresh = threshold.clamp(0.05, 0.95);
    let filter = format!("select='gt(scene,{thresh:.3})',metadata=print:file=-:direct=1");

    let mut child = Command::new("ffmpeg")
        .args([
            "-hide_banner",
            "-loglevel",
            "error",
            "-i",
            &path.to_string_lossy(),
            "-an",
            "-sn",
            "-dn",
            "-filter:v",
            &filter,
            "-f",
            "null",
            "-",
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;

    // Drain stderr concurrently to avoid 64KB kernel pipe deadlock (Audit F8).
    let stderr_handle = child.stderr.take().map(|mut pipe| {
        std::thread::spawn(move || {
            let mut buf = Vec::new();
            let _ = std::io::Read::take(&mut pipe, 256 * 1024).read_to_end(&mut buf);
            String::from_utf8_lossy(&buf).to_string()
        })
    });

    let mut cuts: Vec<f64> = Vec::new();
    if let Some(stdout) = child.stdout.take() {
        let reader = BufReader::new(stdout);
        for line_res in reader.lines() {
            if cancel.is_some_and(|c| c.load(Ordering::Relaxed)) {
                let _ = child.kill();
                let _ = child.wait();
                if let Some(h) = stderr_handle {
                    let _ = h.join();
                }
                return Err(MediaError::Cancelled);
            }
            let Ok(line) = line_res else { break };
            if let Some(idx) = line.find("pts_time:") {
                let rest = &line[idx + "pts_time:".len()..];
                let token = rest.split_whitespace().next().unwrap_or("");
                if let Ok(ts) = token.parse::<f64>()
                    && ts.is_finite()
                    && ts > 0.0
                {
                    cuts.push(ts);
                }
            }
        }
    }

    let status = child.wait()?;
    let stderr = stderr_handle
        .and_then(|h| h.join().ok())
        .unwrap_or_default();
    if !status.success() {
        return Err(MediaError::FfmpegFailed {
            code: status.code(),
            stderr: stderr.trim().to_string(),
        });
    }

    cuts.sort_by(f64::total_cmp);
    cuts.dedup_by(|a, b| (*a - *b).abs() < 0.05);

    let mut intervals = Vec::new();
    let mut prev = 0.0_f64;
    for ts in &cuts {
        if *ts > prev + 0.05 {
            let scene_idx = intervals.len() + 1;
            intervals.push(DetectedInterval {
                start_sec: prev,
                end_sec: *ts,
                label: format!("Scene {scene_idx}"),
            });
            prev = *ts;
        }
    }
    if total_dur > prev + 0.05 {
        let idx = intervals.len() + 1;
        intervals.push(DetectedInterval {
            start_sec: prev,
            end_sec: total_dur,
            label: format!("Scene {idx}"),
        });
    }

    Ok(intervals)
}
