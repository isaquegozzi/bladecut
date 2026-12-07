use crate::error::{MediaError, MediaResult};
use crate::probe::{
    ensure_ffmpeg_initialized, extension_for_muxer, find_frame_pts_before, index_keyframes,
    probe_media,
};
use bladecut_core::{
    AvoidNegativeTs, ChapterInfo, MediaInfo, MetadataMode, SnapPolicy, StreamInfo, StreamType,
    snap_timestamp, sparse_keyframe_inflation_ratio,
};
use ffmpeg_next as ffmpeg;
use serde::{Deserialize, Serialize};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

/// Matroska/WebM B-frame `dts_heuristic` compensation constant (SPEC §3.2): (3/23) + 0.001 s.
const MKV_DTS_HEURISTIC_COMP_SEC: f64 = (3.0 / 23.0) + 0.001;

/// RAII sibling temporary output guard: writes on the same mount for atomic `rename()` commit,
/// and unconditionally removes the temp file on drop if not committed.
struct AtomicTempOutput {
    temp_path: PathBuf,
    final_path: PathBuf,
    committed: bool,
}

impl AtomicTempOutput {
    fn new(final_path: &Path, extension_hint: &str) -> MediaResult<Self> {
        let parent = final_path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."));
        std::fs::create_dir_all(parent)?;

        let ext = if extension_hint.starts_with('.') {
            extension_hint.to_string()
        } else if extension_hint.is_empty() {
            final_path
                .extension()
                .map(|e| format!(".{}", e.to_string_lossy()))
                .unwrap_or_default()
        } else {
            format!(".{extension_hint}")
        };

        let unique = uuid::Uuid::new_v4();
        let temp_path = parent.join(format!(".bladecut.tmp.{unique}{ext}"));
        Ok(Self {
            temp_path,
            final_path: final_path.to_path_buf(),
            committed: false,
        })
    }

    fn temp_path(&self) -> &Path {
        &self.temp_path
    }

    fn commit(mut self) -> MediaResult<PathBuf> {
        // Retry bounded exponential backoff for transient OS/antivirus locks (SPEC §8.2).
        let mut delay_ms = 50u64;
        for attempt in 0..8 {
            match std::fs::rename(&self.temp_path, &self.final_path) {
                Ok(()) => {
                    self.committed = true;
                    return Ok(self.final_path.clone());
                }
                Err(err) if attempt < 7 && is_retryable_fs_error(&err) => {
                    std::thread::sleep(Duration::from_millis(delay_ms));
                    delay_ms = (delay_ms * 2).min(1000);
                }
                Err(err) => return Err(MediaError::Io(err)),
            }
        }
        Err(MediaError::Io(std::io::Error::other(
            "failed to atomically rename temporary output",
        )))
    }
}

impl Drop for AtomicTempOutput {
    fn drop(&mut self) {
        if !self.committed && self.temp_path.exists() {
            let _ = std::fs::remove_file(&self.temp_path);
        }
    }
}

/// RAII cleanup guard for intermediate temp files (Smart Cut parts, ffmetadata, etc.).
struct TempPathGuard {
    paths: Vec<PathBuf>,
}

impl TempPathGuard {
    fn new() -> Self {
        Self { paths: Vec::new() }
    }
    fn track(&mut self, p: PathBuf) {
        self.paths.push(p);
    }
}

impl Drop for TempPathGuard {
    fn drop(&mut self) {
        for p in &self.paths {
            if p.exists() {
                let _ = std::fs::remove_file(p);
            }
        }
    }
}

fn is_retryable_fs_error(err: &std::io::Error) -> bool {
    matches!(
        err.kind(),
        std::io::ErrorKind::PermissionDenied | std::io::ErrorKind::WouldBlock
    ) || matches!(err.raw_os_error(), Some(16 | 24 | 23)) // EBUSY, EMFILE, ENFILE
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CutRequest {
    pub input_path: PathBuf,
    pub output_path: PathBuf,
    pub cut_from: f64,
    pub cut_to: f64,
    pub snap_policy: SnapPolicy,
    /// `None` uses `StreamInfo::default_enabled()`.
    pub selected_streams: Option<Vec<usize>>,
    pub avoid_negative_ts: AvoidNegativeTs,
    pub use_output_seeking: bool,
    pub preserve_chapters: bool,
    pub metadata_mode: MetadataMode,
    /// Optional explicit clockwise rotation override (`0 | 90 | 180 | 270`).
    pub rotation_cw_override: Option<u16>,
    /// Optional explicit output muxer override (`mp4`, `matroska`, `mov`, etc.).
    pub output_muxer_override: Option<String>,
    pub overwrite: bool,
    pub verify_output: bool,
    pub faststart: bool,
}

impl CutRequest {
    pub fn simple(input_path: PathBuf, output_path: PathBuf, cut_from: f64, cut_to: f64) -> Self {
        Self {
            input_path,
            output_path,
            cut_from,
            cut_to,
            snap_policy: SnapPolicy::Before,
            selected_streams: None,
            avoid_negative_ts: AvoidNegativeTs::MakeZero,
            use_output_seeking: false,
            preserve_chapters: true,
            metadata_mode: MetadataMode::Default,
            rotation_cw_override: None,
            output_muxer_override: None,
            overwrite: true,
            verify_output: true,
            faststart: false,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SmartCutRequest {
    pub input_path: PathBuf,
    pub output_path: PathBuf,
    pub cut_from: f64,
    pub cut_to: f64,
    pub selected_streams: Option<Vec<usize>>,
    pub preserve_chapters: bool,
    pub metadata_mode: MetadataMode,
    pub overwrite: bool,
    pub verify_output: bool,
    /// If true and hybrid splice fails verification or codec cannot be matched, fall back to full-segment re-encode.
    pub allow_full_reencode_fallback: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MergeRequest {
    pub input_paths: Vec<PathBuf>,
    pub output_path: PathBuf,
    pub include_all_streams: bool,
    pub generate_chapters: bool,
    pub chapter_titles: Option<Vec<String>>,
    pub overwrite: bool,
    pub verify_output: bool,
    pub force_incompatible: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExtractTracksRequest {
    pub input_path: PathBuf,
    pub output_dir: PathBuf,
    /// `None` extracts all streams.
    pub stream_indices: Option<Vec<usize>>,
    pub overwrite: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MergeCompatibilityIssue {
    pub file_index: usize,
    pub stream_index: Option<usize>,
    pub field: String,
    pub expected: String,
    pub found: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VerificationReport {
    pub valid: bool,
    pub duration_sec: Option<f64>,
    pub stream_count: usize,
    pub video_codec: Option<String>,
    pub rotation_cw_deg: u16,
    pub min_dts_sec: Option<f64>,
    pub has_negative_dts: bool,
    pub audio_video_duration_delta_sec: Option<f64>,
    pub size_bytes: u64,
    pub notes: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExportReport {
    pub output_paths: Vec<PathBuf>,
    pub elapsed_ms: u64,
    pub used_smart_cut: bool,
    pub command_preview: Vec<String>,
    pub warnings: Vec<String>,
    pub verification: Option<VerificationReport>,
}

fn ensure_safe_output_path(
    input_path: &Path,
    output_path: &Path,
    overwrite: bool,
) -> MediaResult<()> {
    let same = input_path == output_path
        || match (
            std::fs::canonicalize(input_path),
            std::fs::canonicalize(output_path),
        ) {
            (Ok(a), Ok(b)) => a == b,
            _ => false,
        };
    if same {
        return Err(MediaError::OutputMatchesInput {
            path: output_path.to_path_buf(),
        });
    }
    if output_path.exists() && !overwrite {
        return Err(MediaError::OverwriteRefused {
            path: output_path.to_path_buf(),
        });
    }
    Ok(())
}

/// Resolves which streams to include and returns `(selected_streams, warnings)`.
fn resolve_selected_streams<'a>(
    info: &'a MediaInfo,
    explicit: Option<&[usize]>,
) -> Vec<&'a StreamInfo> {
    match explicit {
        Some(indices) => info
            .streams
            .iter()
            .filter(|s| indices.contains(&s.index))
            .collect(),
        None => info
            .streams
            .iter()
            .filter(|s| s.default_enabled())
            .collect(),
    }
}

/// Resolves target muxer based on explicit override, output file extension, and container/codec rules (SPEC §5.1).
fn resolve_target_muxer(
    info: &MediaInfo,
    output_path: &Path,
    selected: &[&StreamInfo],
    override_muxer: Option<&str>,
    warnings: &mut Vec<String>,
) -> String {
    let mut muxer = if let Some(m) = override_muxer {
        m.to_string()
    } else if let Some(ext) = output_path.extension().and_then(|e| e.to_str()) {
        match ext.to_lowercase().as_str() {
            "mp4" | "m4v" => "mp4".to_string(),
            "mov" => "mov".to_string(),
            "m4a" | "m4b" => "ipod".to_string(),
            "mkv" | "mka" | "mks" => "matroska".to_string(),
            "webm" => "webm".to_string(),
            "ts" | "m2ts" | "mts" => "mpegts".to_string(),
            "flac" => "flac".to_string(),
            "aac" => "adts".to_string(),
            "ogg" | "oga" => "ogg".to_string(),
            "opus" => "opus".to_string(),
            "mp3" => "mp3".to_string(),
            "wav" => "wav".to_string(),
            "avi" => "avi".to_string(),
            "flv" => "flv".to_string(),
            _ => info.canonical_muxer.clone(),
        }
    } else {
        info.canonical_muxer.clone()
    };

    let has_pcm = selected.iter().any(|s| {
        s.codec_type == StreamType::Audio
            && (s.codec_name.starts_with("pcm_") || s.codec_name.starts_with("adpcm_"))
    });
    if muxer == "mp4" && has_pcm {
        warnings.push(
            "MP4 muxer cannot carry PCM audio; switching output muxer to MOV automatically."
                .to_string(),
        );
        muxer = "mov".to_string();
    }

    muxer
}

/// Executes a lossless stream-copy cut obeying all SPEC §3 & §5 container/timestamp invariants.
pub fn export_lossless_cut(
    req: &CutRequest,
    cancel: Option<&Arc<AtomicBool>>,
) -> MediaResult<ExportReport> {
    let started = Instant::now();
    ensure_ffmpeg_initialized()?;
    ensure_safe_output_path(&req.input_path, &req.output_path, req.overwrite)?;

    if !req.cut_from.is_finite() || !req.cut_to.is_finite() || req.cut_to <= req.cut_from {
        return Err(MediaError::InvalidCutRange {
            from: req.cut_from,
            to: req.cut_to,
        });
    }

    let info = probe_media(&req.input_path)?;
    let mut warnings = Vec::new();
    let selected = resolve_selected_streams(&info, req.selected_streams.as_deref());
    if selected.is_empty() {
        return Err(MediaError::NoVideoStream);
    }

    let has_real_video = selected.iter().any(|s| s.is_real_video());
    let has_attached_pic = selected.iter().any(|s| s.disposition.attached_pic);
    let is_audio_only_selection =
        !has_real_video && selected.iter().any(|s| s.codec_type == StreamType::Audio);

    let frame_dur = info
        .primary_video_stream()
        .and_then(|s| s.effective_fps())
        .and_then(|r| r.frame_duration_sec())
        .unwrap_or(1.0 / 30.0);

    let mut cut_from = req.cut_from.max(0.0);
    let mut cut_to = req.cut_to;
    if let Some(dur) = info.duration_sec {
        cut_to = cut_to.min(dur);
    }

    // Keyframe snapping + sparse-keyframe warning heuristic (SPEC §3.1)
    if has_real_video
        && req.snap_policy != SnapPolicy::None
        && let Ok(kfs) = index_keyframes(
            &req.input_path,
            info.primary_video_stream().map(|s| s.index),
        )
        && !kfs.is_empty()
    {
        if let Some(ratio) = sparse_keyframe_inflation_ratio(cut_from, cut_to, &kfs) {
            warnings.push(format!(
                "Sparse keyframes detected: lossless snap will lengthen this clip by ~{ratio:.1}x. Consider Smart Cut."
            ));
        }
        cut_from = snap_timestamp(cut_from, &kfs, req.snap_policy, false);
        if req.snap_policy == SnapPolicy::Opposing {
            cut_to = snap_timestamp(cut_to, &kfs, req.snap_policy, true);
        }
    }

    if cut_to <= cut_from {
        cut_to = cut_from + frame_dur.max(0.05);
    }

    let muxer = resolve_target_muxer(
        &info,
        &req.output_path,
        &selected,
        req.output_muxer_override.as_deref(),
        &mut warnings,
    );

    let atomic = AtomicTempOutput::new(&req.output_path, &extension_for_muxer(&muxer))?;
    let mut temp_guard = TempPathGuard::new();

    // Prepare clipped chapters ffmetadata if requested (SPEC §5.2)
    let chapters_meta_path = if req.preserve_chapters && !info.chapters.is_empty() {
        let clipped = clip_and_shift_chapters(
            &info.chapters,
            cut_from,
            cut_to,
            matches!(muxer.as_str(), "mp4" | "mov" | "ipod"),
        );
        if !clipped.is_empty() {
            let meta_path = atomic.temp_path().with_extension("ffmeta");
            write_ffmetadata_chapters(&meta_path, &clipped)?;
            temp_guard.track(meta_path.clone());
            Some(meta_path)
        } else {
            None
        }
    } else {
        None
    };

    let mut args: Vec<String> = vec![
        "-hide_banner".to_string(),
        "-loglevel".to_string(),
        "error".to_string(),
    ];

    let cutting_start = cut_from > 1e-4;
    let cutting_end = info
        .duration_sec
        .is_none_or(|d| cut_to < d - frame_dur * 0.5);
    let cut_dur = (cut_to - cut_from).max(frame_dur.max(0.001));

    // Rotation override (SPEC §5.2 & Audit F15: target the real video stream index, never attached_pic)
    if let Some(cw) = req.rotation_cw_override
        && let Some(vid) = info.primary_video_stream()
    {
        let ccw = (360 - (cw % 360)) % 360;
        args.push(format!("-display_rotation:{}", vid.index));
        args.push(ccw.to_string());
    }

    // Input seeking + Matroska/WebM B-frame dts_heuristic compensation (SPEC §3.2 & Audit F15 cap)
    if cutting_start && !req.use_output_seeking {
        if info.is_matroska_or_webm() && info.has_video_b_frames() {
            let comp_ss = cut_from + MKV_DTS_HEURISTIC_COMP_SEC;
            args.push("-ss".to_string());
            args.push(format!("{comp_ss:.6}"));
            args.push("-itsoffset".to_string());
            args.push(format!("{MKV_DTS_HEURISTIC_COMP_SEC:.6}"));
        } else {
            args.push("-ss".to_string());
            args.push(format!("{cut_from:.6}"));
        }
    }

    args.push("-i".to_string());
    args.push(req.input_path.to_string_lossy().to_string());

    if let Some(meta) = &chapters_meta_path {
        args.push("-f".to_string());
        args.push("ffmetadata".to_string());
        args.push("-i".to_string());
        args.push(meta.to_string_lossy().to_string());
    }

    if cutting_start && req.use_output_seeking {
        args.push("-ss".to_string());
        args.push(format!("{cut_from:.6}"));
        // SPEC §3.2: audio-only stss trap -> -copyinkf strictly when no real video is copied
        if is_audio_only_selection {
            args.push("-copyinkf".to_string());
        }
    }

    if cutting_end {
        args.push("-t".to_string());
        args.push(format!("{cut_dur:.6}"));
    }

    // Stream mapping & container-specific codec rules (SPEC §5.1 & §5.2)
    let mut out_idx: usize = 0;
    for stream in &selected {
        // Skip bitmap subtitles when targeting MP4/MOV/WebM (FFmpeg cannot convert bitmap -> text)
        if stream.is_bitmap_subtitle() && matches!(muxer.as_str(), "mp4" | "mov" | "ipod" | "webm")
        {
            warnings.push(format!(
                "Skipped bitmap subtitle stream #{} ({}) incompatible with {} container.",
                stream.index, stream.codec_name, muxer
            ));
            continue;
        }

        args.push("-map".to_string());
        args.push(format!("0:{}", stream.index));

        let codec_override = stream_codec_for_container(stream, &muxer);
        args.push(format!("-c:{out_idx}"));
        args.push(codec_override.to_string());

        // FFmpeg >= 9 FLAC rule (SPEC §5.1): explicit frame_size 4608 avoids bloat
        if codec_override == "flac" {
            args.push(format!("-frame_size:{out_idx}"));
            args.push("4608".to_string());
        }

        // Preserve explicit subtitle dispositions (forced/hearing_impaired) while keeping non-default (Audit F18)
        if stream.codec_type == StreamType::Subtitle && !stream.disposition.default {
            args.push(format!("-disposition:{out_idx}"));
            args.push(format_disposition_arg(stream));
        }

        out_idx += 1;
    }

    if out_idx == 0 {
        return Err(MediaError::NoVideoStream);
    }

    // Metadata & Chapters mapping
    match req.metadata_mode {
        MetadataMode::Default => {
            args.push("-map_metadata".to_string());
            args.push("0".to_string());
        }
        MetadataMode::NonGlobal => {
            args.push("-map_metadata:g".to_string());
            args.push("-1".to_string());
        }
        MetadataMode::StripAll => {
            args.push("-map_metadata".to_string());
            args.push("-1".to_string());
        }
    }

    if chapters_meta_path.is_some() {
        args.push("-map_chapters".to_string());
        args.push("1".to_string());
    } else {
        // Audit F15: never leak unclipped out-of-range source chapters when clipped is empty or disabled
        args.push("-map_chapters".to_string());
        args.push("-1".to_string());
    }

    // Container flags (SPEC §5.1)
    args.push("-ignore_unknown".to_string());
    if muxer == "matroska" {
        args.push("-default_mode".to_string());
        args.push("infer_no_subs".to_string());
        if req.rotation_cw_override.is_some() {
            warnings.push(
                "Matroska display-matrix rotation is ignored by some players; consider MP4/MOV for lossless rotation."
                    .to_string(),
            );
        }
    }

    if matches!(muxer.as_str(), "mp4" | "mov" | "ipod") {
        let mut movflags = Vec::new();
        if req.faststart || muxer == "ipod" {
            movflags.push("+faststart");
        }
        if muxer != "ipod" && req.metadata_mode != MetadataMode::StripAll {
            movflags.push("+use_metadata_tags");
        }
        if !movflags.is_empty() {
            args.push("-movflags".to_string());
            args.push(movflags.join(""));
        }
    }

    // avoid_negative_ts + attached_pic critical downgrade (SPEC §3.2)
    if cutting_start && !req.use_output_seeking {
        let effective_ants = if has_attached_pic
            && matches!(
                req.avoid_negative_ts,
                AvoidNegativeTs::MakeZero | AvoidNegativeTs::MakeNonNegative
            ) {
            warnings.push(
                "Cover art (attached_pic) detected: downgraded avoid_negative_ts to 'auto' to prevent duration inflation."
                    .to_string(),
            );
            AvoidNegativeTs::Auto
        } else {
            req.avoid_negative_ts
        };
        args.push("-avoid_negative_ts".to_string());
        args.push(effective_ants.as_ffmpeg_arg().to_string());
    }

    args.push("-f".to_string());
    args.push(muxer);
    args.push("-y".to_string());
    args.push(atomic.temp_path().to_string_lossy().to_string());

    let preview = format_command_preview("ffmpeg", &args);
    run_ffmpeg(&args, None, cancel)?;

    let final_path = atomic.commit()?;
    let verification = if req.verify_output {
        let report =
            verify_exported_file(&final_path, Some(&info), true, req.rotation_cw_override)?;
        if !report.valid {
            return Err(MediaError::VerificationFailed {
                reason: report.notes.join("; "),
            });
        }
        Some(report)
    } else {
        None
    };

    Ok(ExportReport {
        output_paths: vec![final_path],
        elapsed_ms: started.elapsed().as_millis() as u64,
        used_smart_cut: false,
        command_preview: vec![preview],
        warnings,
        verification,
    })
}

/// Executes Smart Cut (SPEC §4): re-encodes ONLY the head GOP `[cut_from, prev_frame_before_next_idr]`
/// while stream-copying the remaining video body and keeping audio/subtitles continuous in a single pass
/// (eliminating AAC/Opus priming-sample clicks and drift!).
pub fn export_smart_cut(
    req: &SmartCutRequest,
    cancel: Option<&Arc<AtomicBool>>,
) -> MediaResult<ExportReport> {
    let started = Instant::now();
    ensure_ffmpeg_initialized()?;
    ensure_safe_output_path(&req.input_path, &req.output_path, req.overwrite)?;

    if !req.cut_from.is_finite() || !req.cut_to.is_finite() || req.cut_to <= req.cut_from {
        return Err(MediaError::InvalidCutRange {
            from: req.cut_from,
            to: req.cut_to,
        });
    }

    let info = probe_media(&req.input_path)?;
    let real_videos = info.real_video_streams();
    if real_videos.len() != 1 {
        return Err(MediaError::SmartCutUnsupported {
            reason: format!(
                "Smart Cut requires exactly 1 real video stream (found {})",
                real_videos.len()
            ),
        });
    }
    let video = real_videos[0];
    let encoder = encoder_for_video_codec(&video.codec_name).ok_or_else(|| {
        MediaError::SmartCutUnsupported {
            reason: format!(
                "no matching encoder available for codec '{}'",
                video.codec_name
            ),
        }
    })?;

    let frame_dur = video
        .effective_fps()
        .and_then(|r| r.frame_duration_sec())
        .unwrap_or(1.0 / 30.0);

    let cut_from = req.cut_from.max(0.0);
    let cut_to = match info.duration_sec {
        Some(d) => req.cut_to.min(d),
        None => req.cut_to,
    };

    let keyframes = index_keyframes(&req.input_path, Some(video.index))?;
    // Check if cut_from already sits on a closed IDR keyframe -> pure lossless!
    if let Some(hit) = keyframes.iter().find(|kf| {
        (kf.pts_sec - cut_from).abs() <= frame_dur * 0.35 && kf.is_closed_gop != Some(false)
    }) {
        let mut lossless_req = CutRequest::simple(
            req.input_path.clone(),
            req.output_path.clone(),
            hit.pts_sec,
            cut_to,
        );
        lossless_req.snap_policy = SnapPolicy::None;
        lossless_req.selected_streams = req.selected_streams.clone();
        lossless_req.preserve_chapters = req.preserve_chapters;
        lossless_req.metadata_mode = req.metadata_mode;
        lossless_req.overwrite = req.overwrite;
        lossless_req.verify_output = req.verify_output;
        return export_lossless_cut(&lossless_req, cancel);
    }

    let mut warnings = Vec::new();
    let selected = resolve_selected_streams(&info, req.selected_streams.as_deref());
    let muxer = resolve_target_muxer(&info, &req.output_path, &selected, None, &mut warnings);

    // Find next closed IDR keyframe > cut_from (Open-GOP guard per SPEC §4.1)
    let next_closed_kf = keyframes
        .iter()
        .find(|kf| kf.pts_sec > cut_from + frame_dur * 0.35 && kf.is_closed_gop != Some(false))
        .or_else(|| {
            keyframes
                .iter()
                .find(|kf| kf.pts_sec > cut_from + frame_dur * 0.35)
        });

    let non_video_selected: Vec<&StreamInfo> = selected
        .iter()
        .copied()
        .filter(|s| s.index != video.index)
        .collect();

    // Case 2: Intra-GOP segment (next keyframe is at or after cut_to) -> direct short re-encode
    let Some(splice_kf) = next_closed_kf.filter(|kf| kf.pts_sec < cut_to - frame_dur) else {
        return smart_cut_direct_reencode(
            req,
            &info,
            video,
            &non_video_selected,
            encoder,
            &muxer,
            cut_from,
            cut_to,
            warnings,
            started,
            cancel,
        );
    };

    if splice_kf.is_closed_gop == Some(false) {
        warnings.push(
            "Splice keyframe is Open-GOP (non-IDR); minor boundary artifacts are possible."
                .to_string(),
        );
    }

    // Normalize timestamps relative to container start_time (Audit F6: MPEG-TS/edit-list safety)
    let container_start = info.start_time_sec.unwrap_or(0.0).max(0.0);
    let splice_kf_rel = (splice_kf.pts_sec - container_start).max(0.0);
    let cut_from_rel = (cut_from - container_start).max(0.0);
    let cut_to_rel = (cut_to - container_start).max(cut_from_rel + frame_dur);

    // VFR-safe exact PTS of frame immediately preceding splice_kf (SPEC §4.1 & Audit F6 strict clamp)
    let exact_prev_rel = find_frame_pts_before(&req.input_path, video.index, splice_kf.pts_sec)?
        .map(|p| (p - container_start).max(0.0))
        .filter(|&p| p >= cut_from_rel && p < splice_kf_rel - 1e-4)
        .unwrap_or_else(|| (splice_kf_rel - frame_dur).max(cut_from_rel));

    // Strictly stay below splice_kf_rel so splice_kf is NEVER duplicated into head_path (Audit F6)
    let max_head_dur = (splice_kf_rel - cut_from_rel - 0.001).max(0.001);
    let head_dur = (exact_prev_rel - cut_from_rel + frame_dur * 0.5)
        .min(max_head_dur)
        .max(0.001);

    let parent = req
        .output_path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    std::fs::create_dir_all(parent)?;

    let mut guards = TempPathGuard::new();
    let uid = uuid::Uuid::new_v4();
    let part_muxer = if matches!(muxer.as_str(), "matroska" | "webm") {
        muxer.as_str()
    } else {
        "mp4"
    };
    let part_ext = extension_for_muxer(part_muxer);
    let head_path = parent.join(format!(".bladecut.sc_head.{uid}{part_ext}"));
    let body_path = parent.join(format!(".bladecut.sc_body.{uid}{part_ext}"));
    guards.track(head_path.clone());
    guards.track(body_path.clone());

    let mut previews = Vec::new();

    // Step A: Re-encode VIDEO ONLY for head GOP [cut_from, splice_kf)
    // Critical invariants:
    //  - `-noautorotate` keeps coded dimensions identical to Step B on rotated videos (Audit F5)
    //  - BOTH `-ss <cut_from>` before `-i` AND `-ss 0` after `-i` prevent leading black gap (SPEC §4.1)
    let mut head_args: Vec<String> = vec![
        "-hide_banner".to_string(),
        "-loglevel".to_string(),
        "error".to_string(),
        "-noautorotate".to_string(),
        "-ss".to_string(),
        format!("{cut_from_rel:.6}"),
        "-i".to_string(),
        req.input_path.to_string_lossy().to_string(),
        "-ss".to_string(),
        "0".to_string(),
        "-t".to_string(),
        format!("{head_dur:.6}"),
        "-map".to_string(),
        format!("0:{}", video.index),
        "-an".to_string(),
        "-sn".to_string(),
        "-dn".to_string(),
        "-fps_mode".to_string(),
        "passthrough".to_string(),
    ];
    append_matched_video_encoder_args(&mut head_args, &info, video, encoder, part_muxer);
    head_args.extend([
        "-f".to_string(),
        part_muxer.to_string(),
        "-y".to_string(),
        head_path.to_string_lossy().to_string(),
    ]);
    previews.push(format_command_preview("ffmpeg", &head_args));
    run_ffmpeg(&head_args, None, cancel)?;

    // Step B: Stream-copy VIDEO ONLY for body [splice_kf, cut_to]
    // Audit F6: output-side `-ss` compares DTS (which leads PTS by `has_b_frames * frame_dur`),
    // so place `body_post_seek` safely before `splice_kf`'s DTS without `-copyinkf`; FFmpeg
    // deterministically discards trailing inter-frames of the prior GOP and starts cleanly on `splice_kf`.
    let body_dur = (cut_to_rel - splice_kf_rel).max(frame_dur);
    let dts_margin = ((f64::from(video.has_b_frames) + 1.5) * frame_dur).min(0.45);
    let body_pre_seek = (splice_kf_rel - 0.6).max(0.0);
    let body_post_seek = (splice_kf_rel - body_pre_seek - dts_margin).max(0.0);
    let mut body_args: Vec<String> = vec![
        "-hide_banner".to_string(),
        "-loglevel".to_string(),
        "error".to_string(),
    ];
    if body_pre_seek > 1e-4 {
        body_args.extend(["-ss".to_string(), format!("{body_pre_seek:.6}")]);
    }
    body_args.extend([
        "-i".to_string(),
        req.input_path.to_string_lossy().to_string(),
    ]);
    if body_post_seek > 1e-4 {
        body_args.extend(["-ss".to_string(), format!("{body_post_seek:.6}")]);
    }
    body_args.extend([
        "-t".to_string(),
        format!("{body_dur:.6}"),
        "-map".to_string(),
        format!("0:{}", video.index),
        "-an".to_string(),
        "-sn".to_string(),
        "-dn".to_string(),
        "-c:v".to_string(),
        "copy".to_string(),
    ]);
    if matches!(part_muxer, "mp4" | "mov") && video.time_base.den > 0 {
        body_args.extend([
            "-video_track_timescale".to_string(),
            video.time_base.den.to_string(),
        ]);
    }
    body_args.extend([
        "-avoid_negative_ts".to_string(),
        "make_zero".to_string(),
        "-f".to_string(),
        part_muxer.to_string(),
        "-y".to_string(),
        body_path.to_string_lossy().to_string(),
    ]);
    previews.push(format_command_preview("ffmpeg", &body_args));
    run_ffmpeg(&body_args, None, cancel)?;

    let total_dur = (cut_to_rel - cut_from_rel).max(frame_dur);

    // Step B2: Extract continuous audio & subtitle tracks over exact [cut_from, cut_to]
    // Audit F13: exclude `attached_pic` and `data` (GoPro gpmd) from Matroska temp mux.
    let mut mapped_non_video: Vec<&StreamInfo> = Vec::new();
    for stream in &non_video_selected {
        if stream.disposition.attached_pic || stream.codec_type == StreamType::Data {
            warnings.push(format!(
                "Omitted auxiliary stream #{} ({}) during Smart Cut splice.",
                stream.index, stream.codec_name
            ));
            continue;
        }
        if stream.is_bitmap_subtitle() && matches!(muxer.as_str(), "mp4" | "mov" | "ipod" | "webm")
        {
            warnings.push(format!(
                "Skipped bitmap subtitle stream #{} ({}) incompatible with {} container.",
                stream.index, stream.codec_name, muxer
            ));
            continue;
        }
        mapped_non_video.push(*stream);
    }

    let non_video_temp_path = if !mapped_non_video.is_empty() {
        let nv_path = parent.join(format!(".bladecut.sc_av.{uid}.mkv"));
        guards.track(nv_path.clone());
        let pre_seek = (cut_from_rel - 0.5).max(0.0);
        let post_seek = (cut_from_rel - pre_seek).max(0.0);
        let mut nv_args = vec![
            "-hide_banner".to_string(),
            "-loglevel".to_string(),
            "error".to_string(),
        ];
        if pre_seek > 1e-4 {
            nv_args.extend(["-ss".to_string(), format!("{pre_seek:.6}")]);
        }
        nv_args.extend([
            "-i".to_string(),
            req.input_path.to_string_lossy().to_string(),
        ]);
        if post_seek > 1e-4 {
            nv_args.extend([
                "-ss".to_string(),
                format!("{post_seek:.6}"),
                "-copyinkf".to_string(),
            ]);
        }
        nv_args.extend([
            "-t".to_string(),
            format!("{total_dur:.6}"),
            "-vn".to_string(),
        ]);
        for (idx, stream) in mapped_non_video.iter().enumerate() {
            let codec = stream_codec_for_container(stream, "matroska");
            nv_args.extend([
                "-map".to_string(),
                format!("0:{}", stream.index),
                format!("-c:{idx}"),
                codec.to_string(),
            ]);
            if codec == "flac" {
                nv_args.extend([format!("-frame_size:{idx}"), "4608".to_string()]);
            }
        }
        nv_args.extend([
            "-avoid_negative_ts".to_string(),
            "make_zero".to_string(),
            "-f".to_string(),
            "matroska".to_string(),
            "-y".to_string(),
            nv_path.to_string_lossy().to_string(),
        ]);
        previews.push(format_command_preview("ffmpeg", &nv_args));
        run_ffmpeg(&nv_args, None, cancel)?;
        Some(nv_path)
    } else {
        None
    };

    // Step C: Single-pass Video Concat (Input 0) + Continuous Audio/Subtitles (Input 1) + Metadata/Rotation
    let atomic = AtomicTempOutput::new(&req.output_path, &extension_for_muxer(&muxer))?;
    let concat_manifest = build_concat_manifest(&[head_path.as_path(), body_path.as_path()])?;

    let mut final_args: Vec<String> = vec![
        "-hide_banner".to_string(),
        "-loglevel".to_string(),
        "error".to_string(),
    ];

    // Audit F5: Preserve Display Matrix rotation properly via input-side `-display_rotation:v:0 <ccw>`
    if video.rotation_cw_deg != 0 {
        let ccw = (360 - (video.rotation_cw_deg % 360)) % 360;
        final_args.extend(["-display_rotation:v:0".to_string(), ccw.to_string()]);
    }

    final_args.extend([
        "-f".to_string(),
        "concat".to_string(),
        "-safe".to_string(),
        "0".to_string(),
        "-protocol_whitelist".to_string(),
        "file,pipe,fd".to_string(),
        "-i".to_string(),
        "-".to_string(),
    ]);

    let mut next_input_idx = 1usize;
    let nv_input_idx = if let Some(ref nv_path) = non_video_temp_path {
        let idx = next_input_idx;
        next_input_idx += 1;
        final_args.extend(["-i".to_string(), nv_path.to_string_lossy().to_string()]);
        Some(idx)
    } else {
        None
    };

    // Original source input for global metadata preservation when MetadataMode::Default (Audit F13)
    let orig_meta_idx = if req.metadata_mode == MetadataMode::Default {
        let idx = next_input_idx;
        next_input_idx += 1;
        final_args.extend([
            "-i".to_string(),
            req.input_path.to_string_lossy().to_string(),
        ]);
        Some(idx)
    } else {
        None
    };

    // Optional chapters metadata input
    let chapters_meta_idx = if req.preserve_chapters && !info.chapters.is_empty() {
        let clipped = clip_and_shift_chapters(
            &info.chapters,
            cut_from,
            cut_to,
            matches!(muxer.as_str(), "mp4" | "mov" | "ipod"),
        );
        if !clipped.is_empty() {
            let meta_path = parent.join(format!(".bladecut.sc_meta.{uid}.ffmeta"));
            write_ffmetadata_chapters(&meta_path, &clipped)?;
            guards.track(meta_path.clone());
            let idx = next_input_idx;
            final_args.extend([
                "-f".to_string(),
                "ffmetadata".to_string(),
                "-i".to_string(),
                meta_path.to_string_lossy().to_string(),
            ]);
            Some(idx)
        } else {
            None
        }
    } else {
        None
    };

    // Map concatenated video from input 0
    final_args.extend([
        "-map".to_string(),
        "0:v:0".to_string(),
        "-c:0".to_string(),
        "copy".to_string(),
    ]);

    // Map continuous non-video tracks from nv_input_idx
    let mut out_idx: usize = 1;
    if let Some(nv_idx) = nv_input_idx {
        for (in_idx, stream) in mapped_non_video.iter().enumerate() {
            let codec = stream_codec_for_container(stream, &muxer);
            final_args.extend([
                "-map".to_string(),
                format!("{nv_idx}:{in_idx}"),
                format!("-c:{out_idx}"),
                codec.to_string(),
            ]);
            if codec == "flac" {
                final_args.extend([format!("-frame_size:{out_idx}"), "4608".to_string()]);
            }
            if stream.codec_type == StreamType::Subtitle && !stream.disposition.default {
                final_args.extend([
                    format!("-disposition:{out_idx}"),
                    format_disposition_arg(stream),
                ]);
            }
            out_idx += 1;
        }
    }

    final_args.extend(["-t".to_string(), format!("{total_dur:.6}")]);

    match req.metadata_mode {
        MetadataMode::Default => {
            if let Some(m_idx) = orig_meta_idx {
                final_args.extend(["-map_metadata:g".to_string(), format!("{m_idx}:g")]);
            }
        }
        MetadataMode::NonGlobal => {
            final_args.extend(["-map_metadata:g".to_string(), "-1".to_string()]);
        }
        MetadataMode::StripAll => {
            final_args.extend(["-map_metadata".to_string(), "-1".to_string()]);
        }
    }

    if matches!(muxer.as_str(), "mp4" | "mov") && video.time_base.den > 0 {
        final_args.extend([
            "-video_track_timescale".to_string(),
            video.time_base.den.to_string(),
        ]);
    }
    if muxer == "matroska" {
        final_args.extend(["-default_mode".to_string(), "infer_no_subs".to_string()]);
    }
    if let Some(c_idx) = chapters_meta_idx {
        final_args.extend(["-map_chapters".to_string(), c_idx.to_string()]);
    } else {
        final_args.extend(["-map_chapters".to_string(), "-1".to_string()]);
    }

    final_args.extend([
        "-ignore_unknown".to_string(),
        "-avoid_negative_ts".to_string(),
        "make_zero".to_string(),
        "-f".to_string(),
        muxer.clone(),
        "-y".to_string(),
        atomic.temp_path().to_string_lossy().to_string(),
    ]);

    previews.push(format_command_preview("ffmpeg", &final_args));
    let concat_res = run_ffmpeg(&final_args, Some(concat_manifest.as_bytes()), cancel);
    if let Err(err) = concat_res {
        if req.allow_full_reencode_fallback {
            warnings.push(format!(
                "Smart Cut hybrid splice failed ({err}); falling back to full segment re-encode."
            ));
            return smart_cut_direct_reencode(
                req,
                &info,
                video,
                &non_video_selected,
                encoder,
                &muxer,
                cut_from,
                cut_to,
                warnings,
                started,
                cancel,
            );
        }
        return Err(err);
    }

    let final_path = atomic.commit()?;
    let verification = if req.verify_output {
        let report = verify_exported_file(&final_path, Some(&info), false, None)?;
        if !report.valid {
            return Err(MediaError::VerificationFailed {
                reason: report.notes.join("; "),
            });
        }
        Some(report)
    } else {
        None
    };

    Ok(ExportReport {
        output_paths: vec![final_path],
        elapsed_ms: started.elapsed().as_millis() as u64,
        used_smart_cut: true,
        command_preview: previews,
        warnings,
        verification,
    })
}

#[allow(clippy::too_many_arguments)]
fn smart_cut_direct_reencode(
    req: &SmartCutRequest,
    info: &MediaInfo,
    video: &StreamInfo,
    non_video_selected: &[&StreamInfo],
    encoder: &str,
    muxer: &str,
    cut_from: f64,
    cut_to: f64,
    mut warnings: Vec<String>,
    started: Instant,
    cancel: Option<&Arc<AtomicBool>>,
) -> MediaResult<ExportReport> {
    let atomic = AtomicTempOutput::new(&req.output_path, &extension_for_muxer(muxer))?;
    let mut guards = TempPathGuard::new();
    let container_start = info.start_time_sec.unwrap_or(0.0).max(0.0);
    let cut_from_rel = (cut_from - container_start).max(0.0);
    let dur = (cut_to - cut_from).max(0.05);

    let chapters_meta_path = if req.preserve_chapters && !info.chapters.is_empty() {
        let clipped = clip_and_shift_chapters(
            &info.chapters,
            cut_from,
            cut_to,
            matches!(muxer, "mp4" | "mov" | "ipod"),
        );
        if !clipped.is_empty() {
            let meta_path = atomic.temp_path().with_extension("ffmeta");
            write_ffmetadata_chapters(&meta_path, &clipped)?;
            guards.track(meta_path.clone());
            Some(meta_path)
        } else {
            None
        }
    } else {
        None
    };

    let mut args = vec![
        "-hide_banner".to_string(),
        "-loglevel".to_string(),
        "error".to_string(),
        "-noautorotate".to_string(),
    ];
    if video.rotation_cw_deg != 0 {
        let ccw = (360 - (video.rotation_cw_deg % 360)) % 360;
        args.extend([
            format!("-display_rotation:{}", video.index),
            ccw.to_string(),
        ]);
    }
    args.extend([
        "-ss".to_string(),
        format!("{cut_from_rel:.6}"),
        "-i".to_string(),
        req.input_path.to_string_lossy().to_string(),
    ]);
    if let Some(meta) = &chapters_meta_path {
        args.extend([
            "-f".to_string(),
            "ffmetadata".to_string(),
            "-i".to_string(),
            meta.to_string_lossy().to_string(),
        ]);
    }
    args.extend([
        "-ss".to_string(),
        "0".to_string(),
        "-t".to_string(),
        format!("{dur:.6}"),
        "-map".to_string(),
        format!("0:{}", video.index),
    ]);
    append_matched_video_encoder_args(&mut args, info, video, encoder, muxer);

    let mut out_idx = 1usize;
    for stream in non_video_selected {
        if stream.is_bitmap_subtitle() && matches!(muxer, "mp4" | "mov" | "ipod" | "webm") {
            warnings.push(format!(
                "Skipped bitmap subtitle stream #{} incompatible with {muxer}.",
                stream.index
            ));
            continue;
        }
        let codec = stream_codec_for_container(stream, muxer);
        args.extend([
            "-map".to_string(),
            format!("0:{}", stream.index),
            format!("-c:{out_idx}"),
            codec.to_string(),
        ]);
        if codec == "flac" {
            args.extend([format!("-frame_size:{out_idx}"), "4608".to_string()]);
        }
        out_idx += 1;
    }

    match req.metadata_mode {
        MetadataMode::Default => args.extend(["-map_metadata".to_string(), "0".to_string()]),
        MetadataMode::NonGlobal => args.extend(["-map_metadata:g".to_string(), "-1".to_string()]),
        MetadataMode::StripAll => args.extend(["-map_metadata".to_string(), "-1".to_string()]),
    }
    if chapters_meta_path.is_some() {
        args.extend(["-map_chapters".to_string(), "1".to_string()]);
    } else {
        args.extend(["-map_chapters".to_string(), "-1".to_string()]);
    }
    if muxer == "matroska" {
        args.extend(["-default_mode".to_string(), "infer_no_subs".to_string()]);
    }
    args.extend([
        "-ignore_unknown".to_string(),
        "-avoid_negative_ts".to_string(),
        "make_zero".to_string(),
        "-f".to_string(),
        muxer.to_string(),
        "-y".to_string(),
        atomic.temp_path().to_string_lossy().to_string(),
    ]);

    let preview = format_command_preview("ffmpeg", &args);
    run_ffmpeg(&args, None, cancel)?;
    let final_path = atomic.commit()?;

    let verification = if req.verify_output {
        let report = verify_exported_file(&final_path, Some(info), false, None)?;
        if !report.valid {
            return Err(MediaError::VerificationFailed {
                reason: report.notes.join("; "),
            });
        }
        Some(report)
    } else {
        None
    };

    Ok(ExportReport {
        output_paths: vec![final_path],
        elapsed_ms: started.elapsed().as_millis() as u64,
        used_smart_cut: true,
        command_preview: vec![preview],
        warnings,
        verification,
    })
}

/// Checks per-stream compatibility across inputs prior to lossless merge/concat (SPEC §6.1).
pub fn check_merge_compatibility(infos: &[MediaInfo]) -> Vec<MergeCompatibilityIssue> {
    let mut issues = Vec::new();
    let Some(first) = infos.first() else {
        return issues;
    };

    for (file_idx, other) in infos.iter().enumerate().skip(1) {
        if other.streams.len() != first.streams.len() {
            issues.push(MergeCompatibilityIssue {
                file_index: file_idx,
                stream_index: None,
                field: "stream_count".to_string(),
                expected: first.streams.len().to_string(),
                found: other.streams.len().to_string(),
            });
        }

        for (s_idx, (s0, s1)) in first.streams.iter().zip(other.streams.iter()).enumerate() {
            let mut cmp = |field: &str, a: String, b: String| {
                if a != b {
                    issues.push(MergeCompatibilityIssue {
                        file_index: file_idx,
                        stream_index: Some(s_idx),
                        field: field.to_string(),
                        expected: a,
                        found: b,
                    });
                }
            };
            cmp(
                "codec_type",
                format!("{:?}", s0.codec_type),
                format!("{:?}", s1.codec_type),
            );
            cmp("codec_name", s0.codec_name.clone(), s1.codec_name.clone());
            cmp(
                "resolution",
                format!("{:?}x{:?}", s0.width, s0.height),
                format!("{:?}x{:?}", s1.width, s1.height),
            );
            cmp(
                "pix_fmt",
                s0.pix_fmt.clone().unwrap_or_default(),
                s1.pix_fmt.clone().unwrap_or_default(),
            );
            cmp(
                "profile",
                s0.profile.clone().unwrap_or_default(),
                s1.profile.clone().unwrap_or_default(),
            );
            cmp(
                "time_base",
                format!("{}/{}", s0.time_base.num, s0.time_base.den),
                format!("{}/{}", s1.time_base.num, s1.time_base.den),
            );
            cmp(
                "sample_rate",
                format!("{:?}", s0.sample_rate),
                format!("{:?}", s1.sample_rate),
            );
            cmp(
                "channels",
                format!("{:?}", s0.channels),
                format!("{:?}", s1.channels),
            );
            cmp(
                "rotation_cw_deg",
                s0.rotation_cw_deg.to_string(),
                s1.rotation_cw_deg.to_string(),
            );
        }
    }

    issues
}

/// Lossless merge/concatenation obeying all SPEC §6.2 invariants:
/// - pre-merge compatibility check
/// - `stdin` concat demuxer with `file:` prefix and single-quote escaping
/// - duplicate file 0 as input 1 for `-map_metadata 1` + explicit `-map 0:<idx>`
/// - explicit disposition restoration + auto-generated chapters from actual probed durations
/// - >5% post-merge size divergence guard + `ffprobe`/demuxer verification.
pub fn export_merge(
    req: &MergeRequest,
    cancel: Option<&Arc<AtomicBool>>,
) -> MediaResult<ExportReport> {
    let started = Instant::now();
    ensure_ffmpeg_initialized()?;
    if req.input_paths.len() < 2 {
        return Err(MediaError::IncompatibleMerge {
            reasons: "at least 2 input files are required for merge".to_string(),
        });
    }
    for p in &req.input_paths {
        ensure_safe_output_path(p, &req.output_path, req.overwrite)?;
    }

    let mut infos = Vec::with_capacity(req.input_paths.len());
    let mut total_input_bytes: u64 = 0;
    for p in &req.input_paths {
        let info = probe_media(p)?;
        total_input_bytes = total_input_bytes.saturating_add(info.size_bytes);
        infos.push(info);
    }

    let issues = check_merge_compatibility(&infos);
    let mut warnings = Vec::new();
    if !issues.is_empty() {
        let summary = issues
            .iter()
            .take(6)
            .map(|i| {
                format!(
                    "file#{} {:?} {}: expected {}, found {}",
                    i.file_index, i.stream_index, i.field, i.expected, i.found
                )
            })
            .collect::<Vec<_>>()
            .join("; ");
        if !req.force_incompatible {
            return Err(MediaError::IncompatibleMerge { reasons: summary });
        }
        warnings.push(format!("Forced merge despite mismatches: {summary}"));
    }

    let first = &infos[0];
    let selected: Vec<&StreamInfo> = if req.include_all_streams {
        first
            .streams
            .iter()
            .filter(|s| s.default_enabled())
            .collect()
    } else {
        let mut s = Vec::new();
        if let Some(v) = first.primary_video_stream() {
            s.push(v);
        }
        if let Some(a) = first.primary_audio_stream() {
            s.push(a);
        }
        if let Some(sub) = first
            .streams
            .iter()
            .find(|st| st.codec_type == StreamType::Subtitle && st.default_enabled())
        {
            s.push(sub);
        }
        s
    };

    let muxer = resolve_target_muxer(first, &req.output_path, &selected, None, &mut warnings);
    let atomic = AtomicTempOutput::new(&req.output_path, &extension_for_muxer(&muxer))?;
    let mut guards = TempPathGuard::new();

    // Generate chapters from actual probed durations (SPEC §6.2)
    let chapters_meta_path = if req.generate_chapters {
        let mut chapters = Vec::new();
        let mut cursor = 0.0_f64;
        for (i, info) in infos.iter().enumerate() {
            let dur = info.duration_sec.unwrap_or(0.0);
            if dur > 1e-4 {
                let title = req
                    .chapter_titles
                    .as_ref()
                    .and_then(|t| t.get(i))
                    .cloned()
                    .unwrap_or_else(|| {
                        Path::new(&info.path)
                            .file_stem()
                            .map(|s| s.to_string_lossy().to_string())
                            .unwrap_or_else(|| format!("Part {}", i + 1))
                    });
                chapters.push(ChapterInfo {
                    id: i as i64,
                    start_sec: cursor,
                    end_sec: cursor + dur,
                    title,
                });
                cursor += dur;
            }
        }
        if !chapters.is_empty() {
            let meta_path = atomic.temp_path().with_extension("ffmeta");
            write_ffmetadata_chapters(&meta_path, &chapters)?;
            guards.track(meta_path.clone());
            Some(meta_path)
        } else {
            None
        }
    } else {
        None
    };

    let path_refs: Vec<&Path> = req.input_paths.iter().map(PathBuf::as_path).collect();
    let manifest = build_concat_manifest(&path_refs)?;

    let mut args = vec![
        "-hide_banner".to_string(),
        "-loglevel".to_string(),
        "error".to_string(),
        "-f".to_string(),
        "concat".to_string(),
        "-safe".to_string(),
        "0".to_string(),
        "-protocol_whitelist".to_string(),
        "file,pipe,fd".to_string(),
        "-i".to_string(),
        "-".to_string(),
        // Input 1: duplicate file 0 solely to preserve global metadata (SPEC §6.2)
        "-i".to_string(),
        req.input_paths[0].to_string_lossy().to_string(),
    ];

    if let Some(meta) = &chapters_meta_path {
        args.extend([
            "-f".to_string(),
            "ffmetadata".to_string(),
            "-i".to_string(),
            meta.to_string_lossy().to_string(),
        ]);
    }

    // Explicit stream mapping from input 0 + per-stream metadata alignment + disposition restoration (Audit F14)
    let mut out_idx = 0usize;
    let mut mapped_stream_indices = Vec::new();
    for stream in &selected {
        if stream.is_bitmap_subtitle() && matches!(muxer.as_str(), "mp4" | "mov" | "ipod" | "webm")
        {
            continue;
        }
        args.extend([
            "-map".to_string(),
            format!("0:{}", stream.index),
            format!("-c:{out_idx}"),
            stream_codec_for_container(stream, &muxer).to_string(),
        ]);
        let disp = format_disposition_arg(stream);
        args.extend([format!("-disposition:{out_idx}"), disp]);
        mapped_stream_indices.push((out_idx, stream.index));
        out_idx += 1;
    }

    if out_idx == 0 {
        return Err(MediaError::NoVideoStream);
    }

    args.extend(["-map_metadata:g".to_string(), "1:g".to_string()]);
    for (o_idx, s_idx) in mapped_stream_indices {
        args.extend([format!("-map_metadata:s:{o_idx}"), format!("1:s:{s_idx}")]);
    }
    if chapters_meta_path.is_some() {
        args.extend(["-map_chapters".to_string(), "2".to_string()]);
    } else {
        args.extend(["-map_chapters".to_string(), "-1".to_string()]);
    }
    if muxer == "matroska" {
        args.extend(["-default_mode".to_string(), "infer_no_subs".to_string()]);
    }
    args.extend([
        "-ignore_unknown".to_string(),
        "-f".to_string(),
        muxer,
        "-y".to_string(),
        atomic.temp_path().to_string_lossy().to_string(),
    ]);

    let preview = format_command_preview("ffmpeg", &args);
    run_ffmpeg(&args, Some(manifest.as_bytes()), cancel)?;
    let final_path = atomic.commit()?;

    // Post-merge >5% size divergence guard (SPEC §6.2)
    let out_size = std::fs::metadata(&final_path).map(|m| m.len()).unwrap_or(0);
    if total_input_bytes > 0 {
        let divergence =
            (out_size as f64 - total_input_bytes as f64).abs() / (total_input_bytes as f64);
        if divergence > 0.05 {
            warnings.push(format!(
                "Merged output size ({out_size} B) differs by {:.1}% from sum of inputs ({total_input_bytes} B).",
                divergence * 100.0
            ));
        }
    }

    let verification = if req.verify_output {
        let report = verify_exported_file(&final_path, Some(first), true, None)?;
        if !report.valid {
            return Err(MediaError::VerificationFailed {
                reason: report.notes.join("; "),
            });
        }
        Some(report)
    } else {
        None
    };

    Ok(ExportReport {
        output_paths: vec![final_path],
        elapsed_ms: started.elapsed().as_millis() as u64,
        used_smart_cut: false,
        command_preview: vec![preview],
        warnings,
        verification,
    })
}

/// Extracts individual selected tracks in a single multi-output pass + attachments via `-dump_attachment` (SPEC §5.2).
pub fn extract_tracks(
    req: &ExtractTracksRequest,
    cancel: Option<&Arc<AtomicBool>>,
) -> MediaResult<ExportReport> {
    let started = Instant::now();
    ensure_ffmpeg_initialized()?;
    std::fs::create_dir_all(&req.output_dir)?;

    let info = probe_media(&req.input_path)?;
    let stem = req
        .input_path
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| "track".to_string());

    let targets: Vec<&StreamInfo> = match &req.stream_indices {
        Some(idxs) => info
            .streams
            .iter()
            .filter(|s| idxs.contains(&s.index))
            .collect(),
        None => info.streams.iter().collect(),
    };

    let mut output_paths = Vec::new();
    let mut previews = Vec::new();
    let mut warnings = Vec::new();

    // 1. Non-attachment tracks in a single multi-output pass
    let regular: Vec<&StreamInfo> = targets
        .iter()
        .copied()
        .filter(|s| s.codec_type != StreamType::Attachment)
        .collect();

    if !regular.is_empty() {
        let mut args = vec![
            "-hide_banner".to_string(),
            "-loglevel".to_string(),
            "error".to_string(),
            "-i".to_string(),
            req.input_path.to_string_lossy().to_string(),
        ];
        let mut atomics = Vec::new();

        for stream in &regular {
            let (muxer, ext) = track_extract_muxer_and_ext(stream);
            // Audit F2: strictly allow ASCII alphanumeric/underscore/hyphen for language tag
            let lang = stream
                .language()
                .map(|l| {
                    let clean: String = l
                        .chars()
                        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-'))
                        .take(12)
                        .collect();
                    if clean.is_empty() {
                        String::new()
                    } else {
                        format!(".{clean}")
                    }
                })
                .unwrap_or_default();
            let clean_codec: String = stream
                .codec_name
                .chars()
                .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-'))
                .take(24)
                .collect();
            let out_name = format!("{stem}.track{}_{clean_codec}{lang}{ext}", stream.index);
            let out_path = req.output_dir.join(&out_name);
            if out_path.parent() != Some(req.output_dir.as_path()) {
                return Err(MediaError::OverwriteRefused { path: out_path });
            }
            ensure_safe_output_path(&req.input_path, &out_path, req.overwrite)?;
            let atomic = AtomicTempOutput::new(&out_path, ext)?;
            args.extend([
                "-map".to_string(),
                format!("0:{}", stream.index),
                "-c".to_string(),
                "copy".to_string(),
                "-f".to_string(),
                muxer.to_string(),
                "-y".to_string(),
                atomic.temp_path().to_string_lossy().to_string(),
            ]);
            atomics.push(atomic);
        }

        previews.push(format_command_preview("ffmpeg", &args));
        run_ffmpeg(&args, None, cancel)?;
        for atomic in atomics {
            output_paths.push(atomic.commit()?);
        }
    }

    // 2. Attachment streams via input-side `-dump_attachment:<idx>` (SPEC §5.2 & Audit F2 path traversal guard)
    let mut used_attachment_names = std::collections::HashSet::new();
    for stream in targets
        .iter()
        .copied()
        .filter(|s| s.codec_type == StreamType::Attachment)
    {
        let safe_base = stream
            .tags
            .get("filename")
            .and_then(|raw| Path::new(raw).file_name())
            .map(|os| bladecut_core::sanitize_field(&os.to_string_lossy(), 120))
            .filter(|s| !s.is_empty() && s != "." && s != "..")
            .unwrap_or_else(|| format!("{stem}.attachment{}.bin", stream.index));

        let final_name = if used_attachment_names.insert(safe_base.to_lowercase()) {
            safe_base
        } else {
            format!("s{}_{safe_base}", stream.index)
        };
        let out_path = req.output_dir.join(&final_name);
        if out_path.parent() != Some(req.output_dir.as_path()) {
            return Err(MediaError::OverwriteRefused { path: out_path });
        }
        ensure_safe_output_path(&req.input_path, &out_path, req.overwrite)?;

        let args = vec![
            "-hide_banner".to_string(),
            "-loglevel".to_string(),
            "error".to_string(),
            format!("-dump_attachment:{}", stream.index),
            out_path.to_string_lossy().to_string(),
            "-i".to_string(),
            req.input_path.to_string_lossy().to_string(),
        ];
        previews.push(format_command_preview("ffmpeg", &args));
        if let Err(MediaError::Cancelled) = run_ffmpeg(&args, None, cancel) {
            return Err(MediaError::Cancelled);
        }
        if out_path.exists() {
            output_paths.push(out_path);
        } else {
            warnings.push(format!(
                "Failed to dump attachment stream #{}",
                stream.index
            ));
        }
    }

    Ok(ExportReport {
        output_paths,
        elapsed_ms: started.elapsed().as_millis() as u64,
        used_smart_cut: false,
        command_preview: previews,
        warnings,
        verification: None,
    })
}

/// Verifies an exported file using in-process `libavformat` probing + packet DTS inspection.
pub fn verify_exported_file(
    path: &Path,
    source_info: Option<&MediaInfo>,
    expect_same_video_codec: bool,
    rotation_override_cw: Option<u16>,
) -> MediaResult<VerificationReport> {
    let out_info = probe_media(path)?;
    let mut notes = Vec::new();
    let mut valid = true;

    let mut ictx = ffmpeg::format::input(path).map_err(|e| MediaError::CorruptedOrUnreadable {
        path: path.to_path_buf(),
        detail: e.to_string(),
    })?;

    // Inspect packets with legitimate B-frame reorder & audio-priming margin + monotonicity check (Audit F12)
    let frame_dur = out_info
        .primary_video_stream()
        .and_then(|s| s.effective_fps())
        .and_then(|r| r.frame_duration_sec())
        .unwrap_or(1.0 / 30.0);
    let video_delay = out_info
        .primary_video_stream()
        .map(|s| s.has_b_frames)
        .unwrap_or(0);
    let allowed_video_neg_dts = -((f64::from(video_delay) + 1.0) * frame_dur + 0.025);

    let mut min_dts_sec: Option<f64> = None;
    let mut has_negative_dts = false;
    let mut non_monotonic_dts = false;
    let mut last_dts_per_stream: std::collections::HashMap<usize, i64> =
        std::collections::HashMap::new();
    let mut packet_count = 0usize;

    for (stream, pkt) in ictx.packets() {
        packet_count += 1;
        if let Some(dts) = pkt.dts() {
            let s_idx = stream.index();
            if let Some(&prev) = last_dts_per_stream.get(&s_idx)
                && dts < prev
            {
                non_monotonic_dts = true;
            }
            last_dts_per_stream.insert(s_idx, dts);

            let tb = stream.time_base();
            if tb.denominator() > 0 {
                let dts_sec =
                    (dts as f64) * f64::from(tb.numerator()) / f64::from(tb.denominator());
                let is_video = stream.parameters().medium() == ffmpeg::media::Type::Video;
                let threshold = if is_video {
                    allowed_video_neg_dts
                } else {
                    -0.08
                };
                if dts_sec < threshold {
                    has_negative_dts = true;
                }
                if min_dts_sec.is_none_or(|m| dts_sec < m) {
                    min_dts_sec = Some(dts_sec);
                }
            }
        }
        if packet_count >= 240 {
            break;
        }
    }

    if packet_count == 0 {
        valid = false;
        notes.push("exported file contains zero packets".to_string());
    }
    if non_monotonic_dts {
        valid = false;
        notes.push("detected backwards/non-monotonic DTS in output packets".to_string());
    }
    if has_negative_dts {
        if min_dts_sec.is_some_and(|m| m < -0.5) {
            valid = false;
        }
        notes.push(format!(
            "detected anomalous negative DTS ({:.4}s) in output packets",
            min_dts_sec.unwrap_or(0.0)
        ));
    }

    let out_video = out_info.primary_video_stream();
    if expect_same_video_codec
        && let (Some(src), Some(ov)) = (
            source_info.and_then(MediaInfo::primary_video_stream),
            out_video,
        )
        && src.codec_name != ov.codec_name
    {
        valid = false;
        notes.push(format!(
            "lossless invariant violated: codec changed from {} to {}",
            src.codec_name, ov.codec_name
        ));
    }

    if let Some(expected_rot) = rotation_override_cw
        && out_info.display_rotation_cw() != (expected_rot % 360)
        && out_info.canonical_muxer != "matroska"
    {
        notes.push(format!(
            "rotation mismatch: expected {}°, probed {}°",
            expected_rot % 360,
            out_info.display_rotation_cw()
        ));
    }

    let av_delta = match (
        out_info.primary_video_stream().and_then(|s| s.duration),
        out_info.primary_audio_stream().and_then(|s| s.duration),
    ) {
        (Some(vd), Some(ad)) => Some((ad - vd).abs()),
        _ => None,
    };

    Ok(VerificationReport {
        valid,
        duration_sec: out_info.duration_sec,
        stream_count: out_info.streams.len(),
        video_codec: out_video.map(|v| v.codec_name.clone()),
        rotation_cw_deg: out_info.display_rotation_cw(),
        min_dts_sec,
        has_negative_dts,
        audio_video_duration_delta_sec: av_delta,
        size_bytes: out_info.size_bytes,
        notes,
    })
}

fn stream_codec_for_container(stream: &StreamInfo, muxer: &str) -> &'static str {
    if muxer == "flac" && stream.codec_type == StreamType::Audio {
        return "flac";
    }
    match stream.codec_type {
        StreamType::Subtitle => match muxer {
            "mp4" | "mov" | "ipod" => {
                if stream.codec_name == "mov_text" {
                    "copy"
                } else {
                    "mov_text"
                }
            }
            "matroska" => {
                if stream.codec_name == "mov_text" {
                    "srt"
                } else {
                    "copy"
                }
            }
            "webm" => {
                if stream.codec_name == "webvtt" {
                    "copy"
                } else {
                    "webvtt"
                }
            }
            _ => "copy",
        },
        StreamType::Audio => match (muxer, stream.codec_name.as_str()) {
            ("matroska" | "mov", "pcm_bluray") => "pcm_s24le",
            ("matroska" | "mov", "pcm_dvd") => "pcm_s32le",
            _ => "copy",
        },
        _ => "copy",
    }
}

fn encoder_for_video_codec(codec_name: &str) -> Option<&'static str> {
    match codec_name {
        "h264" => Some("libx264"),
        "hevc" => Some("libx265"),
        "av1" => Some("libsvtav1"),
        "vp9" => Some("libvpx-vp9"),
        "vp8" => Some("libvpx"),
        "prores" => Some("prores_ks"),
        "mpeg4" => Some("mpeg4"),
        _ => None,
    }
}

fn append_matched_video_encoder_args(
    args: &mut Vec<String>,
    info: &MediaInfo,
    video: &StreamInfo,
    encoder: &str,
    muxer: &str,
) {
    args.extend(["-c:v".to_string(), encoder.to_string()]);

    if let Some(pf) = &video.pix_fmt {
        // Audit F18: normalize legacy full-range yuvj* formats for libx265/libsvtav1 compatibility
        let normalized = match pf.as_str() {
            "yuvj420p" => "yuv420p",
            "yuvj422p" => "yuv422p",
            "yuvj444p" => "yuv444p",
            other => other,
        };
        args.extend(["-pix_fmt".to_string(), normalized.to_string()]);
        if pf.starts_with("yuvj") && video.color.range.is_none() {
            args.extend(["-color_range".to_string(), "pc".to_string()]);
        }
    }

    match encoder {
        "libx264" => {
            args.extend(["-preset".to_string(), "fast".to_string()]);
            if let Some(prof) = &video.profile {
                let p = prof.to_lowercase();
                let mapped = if p.contains("baseline") {
                    Some("baseline")
                } else if p.contains("main") {
                    Some("main")
                } else if p.contains("high 10") {
                    Some("high10")
                } else if p.contains("high 4:2:2") {
                    Some("high422")
                } else if p.contains("high 4:4:4") {
                    Some("high444")
                } else if p.contains("high") {
                    Some("high")
                } else {
                    None
                };
                if let Some(m) = mapped {
                    args.extend(["-profile:v".to_string(), m.to_string()]);
                }
            }
            if let Some(lvl) = video.level
                && lvl > 0
            {
                let lvl_str = if lvl == 9 {
                    "1b".to_string()
                } else {
                    format!("{}.{}", lvl / 10, lvl % 10)
                };
                args.extend(["-level:v".to_string(), lvl_str]);
            }
            // Audit F18: explicitly pass `-bf 0` when source has no B-frames so libx264 won't inject 3
            args.extend(["-bf".to_string(), video.has_b_frames.to_string()]);
        }
        "libx265" => {
            args.extend(["-preset".to_string(), "fast".to_string()]);
            let mut x265_params = vec!["log-level=error".to_string(), "open-gop=0".to_string()];
            if video.has_b_frames > 0 {
                x265_params.push(format!("bframes={}", video.has_b_frames));
            }
            args.extend(["-x265-params".to_string(), x265_params.join(":")]);
        }
        "libsvtav1" => {
            args.extend(["-preset".to_string(), "6".to_string()]);
        }
        _ => {}
    }

    // Match bitrate with 1.2x headroom (SPEC §4.2), or high-quality CRF if missing
    let target_bitrate = video.bit_rate.or_else(|| {
        info.duration_sec
            .filter(|&d| d > 0.1)
            .map(|d| ((info.size_bytes as f64) * 8.0 / d) as u64)
    });
    if let Some(br) = target_bitrate.filter(|&b| b >= 100_000) {
        let boosted = ((br as f64) * 1.2) as u64;
        args.extend(["-b:v".to_string(), boosted.to_string()]);
    } else if matches!(encoder, "libx264" | "libx265") {
        args.extend(["-crf".to_string(), "18".to_string()]);
    }

    // Preserve Color VUI flags
    if let Some(cp) = &video.color.primaries {
        args.extend(["-color_primaries".to_string(), cp.clone()]);
    }
    if let Some(ct) = &video.color.transfer {
        args.extend(["-color_trc".to_string(), ct.clone()]);
    }
    if let Some(cs) = &video.color.space {
        args.extend(["-colorspace".to_string(), cs.clone()]);
    }
    if let Some(cr) = &video.color.range {
        args.extend(["-color_range".to_string(), cr.clone()]);
    }

    if matches!(muxer, "mp4" | "mov") && video.time_base.den > 0 {
        args.extend([
            "-video_track_timescale".to_string(),
            video.time_base.den.to_string(),
        ]);
    }
    if let Some(tag) = &video.codec_tag_string
        && matches!(tag.as_str(), "hvc1" | "hev1" | "avc1" | "avc3")
        && matches!(muxer, "mp4" | "mov")
    {
        args.extend(["-tag:v".to_string(), tag.clone()]);
    }
}

fn track_extract_muxer_and_ext(stream: &StreamInfo) -> (&'static str, &'static str) {
    match stream.codec_name.as_str() {
        "mp3" => ("mp3", ".mp3"),
        "opus" => ("opus", ".opus"),
        "vorbis" => ("ogg", ".ogg"),
        "aac" => ("adts", ".aac"),
        "flac" => ("flac", ".flac"),
        "eac3" => ("eac3", ".eac3"),
        "ac3" => ("ac3", ".ac3"),
        "subrip" | "srt" => ("srt", ".srt"),
        "ass" | "ssa" => ("ass", ".ass"),
        "webvtt" => ("webvtt", ".vtt"),
        "mov_text" => ("mp4", ".mp4"),
        "h264" | "hevc" => ("mp4", ".mp4"),
        "mjpeg" => ("image2", ".jpg"),
        "png" => ("image2", ".png"),
        c if c.starts_with("pcm_") => ("wav", ".wav"),
        _ => match stream.codec_type {
            StreamType::Video => ("matroska", ".mkv"),
            StreamType::Audio => ("matroska", ".mka"),
            StreamType::Subtitle => ("matroska", ".mks"),
            _ => ("data", ".bin"),
        },
    }
}

fn format_disposition_arg(stream: &StreamInfo) -> String {
    let mut parts = Vec::new();
    if stream.disposition.default {
        parts.push("default");
    }
    if stream.disposition.forced {
        parts.push("forced");
    }
    if stream.disposition.attached_pic {
        parts.push("attached_pic");
    }
    if stream.disposition.hearing_impaired {
        parts.push("hearing_impaired");
    }
    if stream.disposition.visual_impaired {
        parts.push("visual_impaired");
    }
    if parts.is_empty() {
        "0".to_string()
    } else {
        parts.join("+")
    }
}

/// Builds a safe FFmpeg concat demuxer manifest using `file:` prefix and single-quote escaping (SPEC §6.2).
fn build_concat_manifest(paths: &[&Path]) -> MediaResult<String> {
    let mut out = String::new();
    for p in paths {
        let abs = std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
        let raw = abs.to_string_lossy();
        // Audit F14: reject control chars/newlines that could inject concat demuxer directives
        if raw.contains('\n') || raw.contains('\r') || raw.contains('\0') {
            return Err(MediaError::IncompatibleMerge {
                reasons: format!("input path contains illegal newline/NUL character: {raw}"),
            });
        }
        let escaped = raw.replace('\'', "'\\''");
        out.push_str("file 'file:");
        out.push_str(&escaped);
        out.push_str("'\n");
    }
    Ok(out)
}

fn clip_and_shift_chapters(
    chapters: &[ChapterInfo],
    cut_from: f64,
    cut_to: f64,
    fill_gaps: bool,
) -> Vec<ChapterInfo> {
    let mut clipped = Vec::new();
    for ch in chapters {
        let s = ch.start_sec.max(cut_from);
        let e = ch.end_sec.min(cut_to);
        if e > s + 1e-3 {
            clipped.push(ChapterInfo {
                id: ch.id,
                start_sec: s - cut_from,
                end_sec: e - cut_from,
                title: ch.title.clone(),
            });
        }
    }
    if !fill_gaps || clipped.is_empty() {
        return clipped;
    }

    // MP4/MOV chapters must be contiguous starting at 0 (SPEC §5.1)
    let mut contiguous = Vec::new();
    let mut cursor = 0.0_f64;
    for ch in clipped {
        if ch.start_sec > cursor + 0.05 {
            contiguous.push(ChapterInfo {
                id: contiguous.len() as i64,
                start_sec: cursor,
                end_sec: ch.start_sec,
                title: String::new(),
            });
        }
        cursor = ch.end_sec;
        contiguous.push(ch);
    }
    contiguous
}

fn write_ffmetadata_chapters(path: &Path, chapters: &[ChapterInfo]) -> MediaResult<()> {
    let mut out = String::from(";FFMETADATA1\n");
    for ch in chapters {
        let start_ms = (ch.start_sec.max(0.0) * 1000.0).round() as i64;
        let end_ms = (ch.end_sec.max(ch.start_sec) * 1000.0).round() as i64;
        let escaped_title = ch
            .title
            .replace('\\', "\\\\")
            .replace('=', "\\=")
            .replace(';', "\\;")
            .replace('#', "\\#")
            .replace('\n', " ");
        out.push_str("[CHAPTER]\nTIMEBASE=1/1000\n");
        out.push_str(&format!("START={start_ms}\nEND={end_ms}\n"));
        if !escaped_title.is_empty() {
            out.push_str(&format!("title={escaped_title}\n"));
        }
    }
    std::fs::write(path, out)?;
    Ok(())
}

fn run_ffmpeg(
    args: &[String],
    stdin_payload: Option<&[u8]>,
    cancel: Option<&Arc<AtomicBool>>,
) -> MediaResult<()> {
    if cancel.is_some_and(|c| c.load(Ordering::Relaxed)) {
        return Err(MediaError::Cancelled);
    }

    let mut cmd = Command::new("ffmpeg");
    cmd.args(args)
        .stdin(if stdin_payload.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::null())
        .stderr(Stdio::piped());

    let mut child = cmd.spawn()?;
    // Audit F8: drain stderr concurrently in a bounded background thread to prevent 64KB pipe deadlock
    let stderr_handle = child.stderr.take().map(|mut pipe| {
        std::thread::spawn(move || {
            let mut buf = Vec::new();
            let _ = std::io::Read::take(&mut pipe, 256 * 1024).read_to_end(&mut buf);
            String::from_utf8_lossy(&buf).to_string()
        })
    });

    if let Some(payload) = stdin_payload
        && let Some(mut stdin) = child.stdin.take()
    {
        // Ignore BrokenPipe so we still wait() and report FFmpeg's real stderr message (Audit F8)
        if let Err(err) = stdin.write_all(payload)
            && err.kind() != std::io::ErrorKind::BrokenPipe
        {
            let _ = child.kill();
            let _ = child.wait();
            if let Some(h) = stderr_handle {
                let _ = h.join();
            }
            return Err(MediaError::Io(err));
        }
    }

    // Poll with cancellation responsiveness
    loop {
        if cancel.is_some_and(|c| c.load(Ordering::Relaxed)) {
            let _ = child.kill();
            let _ = child.wait();
            if let Some(h) = stderr_handle {
                let _ = h.join();
            }
            return Err(MediaError::Cancelled);
        }
        match child.try_wait()? {
            Some(status) => {
                let stderr_str = stderr_handle
                    .and_then(|h| h.join().ok())
                    .unwrap_or_default();
                if status.success() {
                    return Ok(());
                }
                return Err(MediaError::FfmpegFailed {
                    code: status.code(),
                    stderr: stderr_str.trim().to_string(),
                });
            }
            None => std::thread::sleep(Duration::from_millis(15)),
        }
    }
}

fn format_command_preview(bin: &str, args: &[String]) -> String {
    let mut parts = Vec::with_capacity(args.len() + 1);
    parts.push(bin.to_string());
    for a in args {
        if a.contains(' ') || a.contains('\'') || a.contains('"') {
            parts.push(format!("'{}'", a.replace('\'', "'\\''")));
        } else {
            parts.push(a.clone());
        }
    }
    parts.join(" ")
}
