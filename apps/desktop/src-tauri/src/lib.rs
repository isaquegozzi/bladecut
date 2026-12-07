use bladecut_core::{
    AvoidNegativeTs, CutMode, EditCommand, ExportMode, KeyframeEntry, MediaInfo, ProjectState,
    Session, render_batch_output_paths, resolve_cut_intervals,
};
use bladecut_media::{
    CutRequest, DetectedInterval, ExportReport, ExtractTracksRequest, MergeCompatibilityIssue,
    MergeRequest, NativePlayer, PlayerStatus, SilenceSplitMode, SmartCutRequest, ThumbnailCache,
    WaveformData, check_merge_compatibility, detect_scene_changes, detect_silence,
    export_lossless_cut, export_merge, export_smart_cut, extract_tracks, extract_waveform,
    generate_filmstrip_thumbnails, index_keyframes, init_media, probe_media,
};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use tauri::State;

struct AppState {
    player: Mutex<Option<NativePlayer>>,
    media_info: Mutex<Option<MediaInfo>>,
    keyframes: Mutex<Vec<KeyframeEntry>>,
    session: Mutex<Option<Session>>,
    thumb_cache: Arc<ThumbnailCache>,
    active_cancel: Mutex<Option<Arc<AtomicBool>>>,
    initial_cli_file: Mutex<Option<String>>,
}

impl AppState {
    fn new(initial_file: Option<String>) -> Self {
        Self {
            player: Mutex::new(None),
            media_info: Mutex::new(None),
            keyframes: Mutex::new(Vec::new()),
            session: Mutex::new(None),
            thumb_cache: Arc::new(ThumbnailCache::new(160)),
            active_cancel: Mutex::new(None),
            initial_cli_file: Mutex::new(initial_file),
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct SessionSnapshot {
    pub state: ProjectState,
    pub can_undo: bool,
    pub can_redo: bool,
    pub undo_label: Option<String>,
    pub redo_label: Option<String>,
}

impl SessionSnapshot {
    fn from_session(s: &Session) -> Self {
        Self {
            state: s.state().clone(),
            can_undo: s.can_undo(),
            can_redo: s.can_redo(),
            undo_label: s.next_undo_label().map(ToString::to_string),
            redo_label: s.next_redo_label().map(ToString::to_string),
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct OpenMediaResponse {
    pub media: MediaInfo,
    pub keyframes: Vec<KeyframeEntry>,
    pub session: SessionSnapshot,
    pub player: PlayerStatus,
}

#[derive(Debug, Clone, Serialize)]
pub struct ThumbnailDto {
    pub timestamp_sec: f64,
    pub width: u32,
    pub height: u32,
    pub data_url: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct ExportPlanPreview {
    pub output_paths: Vec<String>,
    pub segment_count: usize,
    pub mode: CutMode,
    pub export_mode: ExportMode,
    pub estimated_seconds: f64,
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ExportExecuteParams {
    pub output_dir: String,
    pub overwrite: bool,
    pub faststart: bool,
    pub verify_output: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct ProcessTelemetry {
    pub rss_mb: f64,
    pub pid: u32,
}

#[tauri::command]
fn take_initial_cli_file(state: State<'_, AppState>) -> Option<String> {
    state
        .initial_cli_file
        .lock()
        .ok()
        .and_then(|mut g| g.take())
}

#[tauri::command]
fn get_process_telemetry() -> ProcessTelemetry {
    let pid = std::process::id();
    let rss_mb = read_linux_rss_mb().unwrap_or(0.0);
    ProcessTelemetry { rss_mb, pid }
}

fn read_linux_rss_mb() -> Option<f64> {
    let status = std::fs::read_to_string("/proc/self/status").ok()?;
    for line in status.lines() {
        if let Some(rest) = line.strip_prefix("VmRSS:") {
            let kb: f64 = rest.split_whitespace().next()?.parse().ok()?;
            return Some((kb / 1024.0 * 10.0).round() / 10.0);
        }
    }
    None
}

#[tauri::command]
async fn open_media(path: String, state: State<'_, AppState>) -> Result<OpenMediaResponse, String> {
    let path_buf = PathBuf::from(&path);
    let (info, kfs, player) = tauri::async_runtime::spawn_blocking(move || -> Result<_, String> {
        init_media().map_err(|e| e.to_string())?;
        let info = probe_media(&path_buf).map_err(|e| e.to_string())?;
        let kfs = if info.primary_video_stream().is_some() {
            index_keyframes(&path_buf, info.primary_video_stream().map(|s| s.index))
                .unwrap_or_default()
        } else {
            Vec::new()
        };
        let player = if info.primary_video_stream().is_some() {
            Some(NativePlayer::open(&path_buf).map_err(|e| e.to_string())?)
        } else {
            None
        };
        Ok((info, kfs, player))
    })
    .await
    .map_err(|e| e.to_string())??;

    state.thumb_cache.clear();

    let mut project = ProjectState::new(&path, info.duration_sec);
    project.rotation_cw_deg = info.display_rotation_cw();
    for s in &info.streams {
        project.stream_overrides.insert(
            s.index,
            bladecut_core::StreamOverride {
                enabled: s.default_enabled(),
                custom_title: None,
                language: s.language().map(ToString::to_string),
                disposition_override: None,
            },
        );
    }

    let session = Session::new(project);
    let snapshot = SessionSnapshot::from_session(&session);

    let player_status = match &player {
        Some(p) => p.status(),
        None => PlayerStatus {
            loaded: true,
            playing: false,
            pts_sec: 0.0,
            duration_sec: info.duration_sec.unwrap_or(0.0),
            rate: 1.0,
            volume: 1.0,
            muted: false,
            frame_seq: 0,
            width: 0,
            height: 0,
            rotation_cw_deg: 0,
            hw_backend: "audio-only".to_string(),
            active_audio_stream: info.primary_audio_stream().map(|s| s.index),
        },
    };

    if let Ok(mut g) = state.player.lock() {
        *g = player;
    }
    if let Ok(mut g) = state.media_info.lock() {
        *g = Some(info.clone());
    }
    if let Ok(mut g) = state.keyframes.lock() {
        *g = kfs.clone();
    }
    if let Ok(mut g) = state.session.lock() {
        *g = Some(session);
    }

    Ok(OpenMediaResponse {
        media: info,
        keyframes: kfs,
        session: snapshot,
        player: player_status,
    })
}

#[tauri::command]
fn close_media(state: State<'_, AppState>) {
    if let Ok(mut g) = state.player.lock() {
        *g = None;
    }
    if let Ok(mut g) = state.media_info.lock() {
        *g = None;
    }
    if let Ok(mut g) = state.keyframes.lock() {
        g.clear();
    }
    if let Ok(mut g) = state.session.lock() {
        *g = None;
    }
    state.thumb_cache.clear();
}

#[tauri::command]
fn pull_preview_frame(last_seq: u64, state: State<'_, AppState>) -> tauri::ipc::Response {
    let maybe_frame = state
        .player
        .lock()
        .ok()
        .and_then(|g| g.as_ref().and_then(|p| p.latest_frame_if_newer(last_seq)));

    match maybe_frame {
        Some(frame) => tauri::ipc::Response::new(frame.to_binary_packet()),
        None => tauri::ipc::Response::new(Vec::<u8>::new()),
    }
}

#[tauri::command]
fn get_player_status(state: State<'_, AppState>) -> Option<PlayerStatus> {
    state
        .player
        .lock()
        .ok()
        .and_then(|g| g.as_ref().map(NativePlayer::status))
}

#[tauri::command]
fn player_play(state: State<'_, AppState>) {
    if let Ok(g) = state.player.lock()
        && let Some(p) = g.as_ref()
    {
        p.play();
    }
}

#[tauri::command]
fn player_pause(state: State<'_, AppState>) {
    if let Ok(g) = state.player.lock()
        && let Some(p) = g.as_ref()
    {
        p.pause();
    }
}

#[tauri::command]
fn player_toggle(state: State<'_, AppState>) -> bool {
    state
        .player
        .lock()
        .ok()
        .and_then(|g| g.as_ref().map(NativePlayer::toggle_play))
        .unwrap_or(false)
}

#[tauri::command]
fn player_seek(seconds: f64, state: State<'_, AppState>) {
    if let Ok(g) = state.player.lock()
        && let Some(p) = g.as_ref()
    {
        p.seek_to(seconds);
    }
}

#[tauri::command]
fn player_step_frame(delta: i32, state: State<'_, AppState>) {
    if let Ok(g) = state.player.lock()
        && let Some(p) = g.as_ref()
    {
        p.step_frame(delta);
    }
}

#[tauri::command]
fn player_set_rate(rate: f64, state: State<'_, AppState>) {
    if let Ok(g) = state.player.lock()
        && let Some(p) = g.as_ref()
    {
        p.set_rate(rate);
    }
}

#[tauri::command]
fn player_set_volume(volume: f64, state: State<'_, AppState>) {
    if let Ok(g) = state.player.lock()
        && let Some(p) = g.as_ref()
    {
        p.set_volume(volume);
    }
}

#[tauri::command]
fn player_set_muted(muted: bool, state: State<'_, AppState>) {
    if let Ok(g) = state.player.lock()
        && let Some(p) = g.as_ref()
    {
        p.set_muted(muted);
    }
}

#[tauri::command]
fn player_set_audio_stream(stream_index: Option<usize>, state: State<'_, AppState>) {
    if let Ok(g) = state.player.lock()
        && let Some(p) = g.as_ref()
    {
        p.set_audio_stream(stream_index);
    }
}

#[tauri::command]
fn session_apply(
    command: EditCommand,
    coalesce_key: Option<String>,
    state: State<'_, AppState>,
) -> Result<SessionSnapshot, String> {
    let mut guard = state.session.lock().map_err(|e| e.to_string())?;
    let session = guard
        .as_mut()
        .ok_or_else(|| "no active project".to_string())?;
    if let EditCommand::SetRotation { rotation_cw_deg } = &command
        && let Ok(pg) = state.player.lock()
        && let Some(p) = pg.as_ref()
    {
        p.set_rotation_cw(*rotation_cw_deg);
    }
    session
        .apply(command, coalesce_key)
        .map_err(|e| e.to_string())?;
    Ok(SessionSnapshot::from_session(session))
}

#[tauri::command]
fn session_undo(state: State<'_, AppState>) -> Result<SessionSnapshot, String> {
    let mut guard = state.session.lock().map_err(|e| e.to_string())?;
    let session = guard
        .as_mut()
        .ok_or_else(|| "no active project".to_string())?;
    session.undo().map_err(|e| e.to_string())?;
    let rot = session.state().rotation_cw_deg;
    if let Ok(pg) = state.player.lock()
        && let Some(p) = pg.as_ref()
    {
        p.set_rotation_cw(rot);
    }
    Ok(SessionSnapshot::from_session(session))
}

#[tauri::command]
fn session_redo(state: State<'_, AppState>) -> Result<SessionSnapshot, String> {
    let mut guard = state.session.lock().map_err(|e| e.to_string())?;
    let session = guard
        .as_mut()
        .ok_or_else(|| "no active project".to_string())?;
    session.redo().map_err(|e| e.to_string())?;
    let rot = session.state().rotation_cw_deg;
    if let Ok(pg) = state.player.lock()
        && let Some(p) = pg.as_ref()
    {
        p.set_rotation_cw(rot);
    }
    Ok(SessionSnapshot::from_session(session))
}

#[tauri::command]
fn session_set_active_segment(
    id: Option<String>,
    state: State<'_, AppState>,
) -> Result<SessionSnapshot, String> {
    let parsed_id = match id {
        Some(s) => Some(uuid::Uuid::parse_str(&s).map_err(|e| e.to_string())?),
        None => None,
    };
    let mut guard = state.session.lock().map_err(|e| e.to_string())?;
    let session = guard
        .as_mut()
        .ok_or_else(|| "no active project".to_string())?;
    session.set_active_segment(parsed_id);
    Ok(SessionSnapshot::from_session(session))
}

#[tauri::command]
fn save_project(path: String, state: State<'_, AppState>) -> Result<(), String> {
    let guard = state.session.lock().map_err(|e| e.to_string())?;
    let session = guard
        .as_ref()
        .ok_or_else(|| "no active project".to_string())?;
    session
        .state()
        .save_to_file(Path::new(&path))
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn get_waveform(
    audio_stream_index: Option<usize>,
    state: State<'_, AppState>,
) -> Result<WaveformData, String> {
    let path = state
        .media_info
        .lock()
        .map_err(|e| e.to_string())?
        .as_ref()
        .map(|m| PathBuf::from(&m.path))
        .ok_or_else(|| "no media loaded".to_string())?;

    tauri::async_runtime::spawn_blocking(move || {
        extract_waveform(&path, audio_stream_index, 60, None).map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn get_thumbnails(
    start_sec: f64,
    end_sec: f64,
    count: usize,
    state: State<'_, AppState>,
) -> Result<Vec<ThumbnailDto>, String> {
    let path = state
        .media_info
        .lock()
        .map_err(|e| e.to_string())?
        .as_ref()
        .map(|m| PathBuf::from(&m.path))
        .ok_or_else(|| "no media loaded".to_string())?;
    let cache = Arc::clone(&state.thumb_cache);

    let tiles = tauri::async_runtime::spawn_blocking(move || {
        generate_filmstrip_thumbnails(&path, start_sec, end_sec, count, 112, Some(&cache), None)
            .map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())??;

    Ok(tiles
        .into_iter()
        .map(|t| ThumbnailDto {
            timestamp_sec: t.timestamp_sec,
            width: t.width,
            height: t.height,
            data_url: format!("data:image/jpeg;base64,{}", encode_base64(&t.jpeg_bytes)),
        })
        .collect())
}

#[tauri::command]
async fn detect_silence_cmd(
    noise_db: f64,
    min_duration_sec: f64,
    midpoint_split: bool,
    state: State<'_, AppState>,
) -> Result<Vec<DetectedInterval>, String> {
    let path = state
        .media_info
        .lock()
        .map_err(|e| e.to_string())?
        .as_ref()
        .map(|m| PathBuf::from(&m.path))
        .ok_or_else(|| "no media loaded".to_string())?;

    let mode = if midpoint_split {
        SilenceSplitMode::MidpointSplit
    } else {
        SilenceSplitMode::Bounding
    };

    tauri::async_runtime::spawn_blocking(move || {
        detect_silence(&path, None, noise_db, min_duration_sec, mode, None)
            .map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn detect_scenes_cmd(
    threshold: f64,
    state: State<'_, AppState>,
) -> Result<Vec<DetectedInterval>, String> {
    let path = state
        .media_info
        .lock()
        .map_err(|e| e.to_string())?
        .as_ref()
        .map(|m| PathBuf::from(&m.path))
        .ok_or_else(|| "no media loaded".to_string())?;

    tauri::async_runtime::spawn_blocking(move || {
        detect_scene_changes(&path, threshold, None).map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
fn preview_export_plan(
    output_dir: String,
    state: State<'_, AppState>,
) -> Result<ExportPlanPreview, String> {
    let info = state
        .media_info
        .lock()
        .map_err(|e| e.to_string())?
        .clone()
        .ok_or_else(|| "no media loaded".to_string())?;
    let proj = state
        .session
        .lock()
        .map_err(|e| e.to_string())?
        .as_ref()
        .ok_or_else(|| "no active session".to_string())?
        .state()
        .clone();
    let kfs = state.keyframes.lock().map_err(|e| e.to_string())?.clone();

    let intervals = resolve_cut_intervals(&proj.segments, info.duration_sec, proj.invert_cut)
        .map_err(|e| e.to_string())?;
    if intervals.is_empty() {
        return Err("No valid segments selected for export.".to_string());
    }

    let ext = bladecut_media::extension_for_muxer(&info.canonical_muxer);
    let in_path = PathBuf::from(&info.path);
    let out_dir = PathBuf::from(&output_dir);

    let paths = render_batch_output_paths(
        &proj.filename_template,
        &in_path,
        &out_dir,
        &ext,
        &intervals,
        1,
    )
    .map_err(|e| e.to_string())?;

    let mut warnings = Vec::new();
    if proj.cut_mode == CutMode::Lossless {
        for iv in &intervals {
            if let Some(ratio) =
                bladecut_core::sparse_keyframe_inflation_ratio(iv.start, iv.end, &kfs)
            {
                warnings.push(format!(
                    "Segment {:.2}s–{:.2}s has sparse keyframes (~{:.1}x snap expansion). Consider Smart Cut.",
                    iv.start, iv.end, ratio
                ));
            }
        }
    }

    let total_dur: f64 = intervals.iter().map(|i| i.duration()).sum();
    let estimated_seconds = match proj.cut_mode {
        CutMode::Lossless => (total_dur * 0.015).max(0.25),
        CutMode::SmartCut => (intervals.len() as f64) * 1.4 + (total_dur * 0.02),
    };

    let output_paths = if proj.export_mode == ExportMode::Merge {
        let stem = in_path
            .file_stem()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_else(|| "merged".to_string());
        vec![
            out_dir
                .join(format!("{stem}-merged{ext}"))
                .display()
                .to_string(),
        ]
    } else {
        paths.into_iter().map(|p| p.display().to_string()).collect()
    };

    Ok(ExportPlanPreview {
        output_paths,
        segment_count: intervals.len(),
        mode: proj.cut_mode,
        export_mode: proj.export_mode,
        estimated_seconds,
        warnings,
    })
}

#[tauri::command]
async fn execute_export(
    params: ExportExecuteParams,
    state: State<'_, AppState>,
) -> Result<ExportReport, String> {
    let info = state
        .media_info
        .lock()
        .map_err(|e| e.to_string())?
        .clone()
        .ok_or_else(|| "no media loaded".to_string())?;
    let proj = state
        .session
        .lock()
        .map_err(|e| e.to_string())?
        .as_ref()
        .ok_or_else(|| "no active session".to_string())?
        .state()
        .clone();

    let cancel = Arc::new(AtomicBool::new(false));
    if let Ok(mut g) = state.active_cancel.lock() {
        *g = Some(Arc::clone(&cancel));
    }

    let res = tauri::async_runtime::spawn_blocking(move || -> Result<ExportReport, String> {
        let intervals = resolve_cut_intervals(&proj.segments, info.duration_sec, proj.invert_cut)
            .map_err(|e| e.to_string())?;
        if intervals.is_empty() {
            return Err("No valid segments to export.".to_string());
        }

        let ext = bladecut_media::extension_for_muxer(&info.canonical_muxer);
        let in_path = PathBuf::from(&info.path);
        let out_dir = PathBuf::from(&params.output_dir);

        let selected_streams: Vec<usize> = info
            .streams
            .iter()
            .filter(|s| {
                proj.stream_overrides
                    .get(&s.index)
                    .map_or_else(|| s.default_enabled(), |ov| ov.enabled)
            })
            .map(|s| s.index)
            .collect();

        let rot_override = if proj.rotation_cw_deg != info.display_rotation_cw() {
            Some(proj.rotation_cw_deg)
        } else {
            None
        };

        let out_paths = render_batch_output_paths(
            &proj.filename_template,
            &in_path,
            &out_dir,
            &ext,
            &intervals,
            1,
        )
        .map_err(|e| e.to_string())?;

        let started = std::time::Instant::now();
        let mut produced = Vec::new();
        let mut previews = Vec::new();
        let mut warnings = Vec::new();
        let mut last_ver = None;
        let mut any_smart = false;

        let merge_after = matches!(
            proj.export_mode,
            ExportMode::Merge | ExportMode::MergeAndSeparate
        );

        for (iv, target_path) in intervals.iter().zip(out_paths.iter()) {
            let rep = match proj.cut_mode {
                CutMode::Lossless => {
                    let req = CutRequest {
                        input_path: in_path.clone(),
                        output_path: target_path.clone(),
                        cut_from: iv.start,
                        cut_to: iv.end,
                        snap_policy: proj.snap_policy,
                        selected_streams: Some(selected_streams.clone()),
                        avoid_negative_ts: if merge_after {
                            AvoidNegativeTs::MakeNonNegative
                        } else {
                            AvoidNegativeTs::MakeZero
                        },
                        use_output_seeking: false,
                        preserve_chapters: proj.preserve_chapters,
                        metadata_mode: proj.metadata_mode,
                        rotation_cw_override: rot_override,
                        output_muxer_override: None,
                        overwrite: params.overwrite,
                        verify_output: params.verify_output,
                        faststart: params.faststart,
                    };
                    export_lossless_cut(&req, Some(&cancel)).map_err(|e| e.to_string())?
                }
                CutMode::SmartCut => {
                    any_smart = true;
                    let req = SmartCutRequest {
                        input_path: in_path.clone(),
                        output_path: target_path.clone(),
                        cut_from: iv.start,
                        cut_to: iv.end,
                        selected_streams: Some(selected_streams.clone()),
                        preserve_chapters: proj.preserve_chapters,
                        metadata_mode: proj.metadata_mode,
                        overwrite: params.overwrite,
                        verify_output: params.verify_output,
                        allow_full_reencode_fallback: true,
                    };
                    export_smart_cut(&req, Some(&cancel)).map_err(|e| e.to_string())?
                }
            };
            produced.extend(rep.output_paths);
            previews.extend(rep.command_preview);
            warnings.extend(rep.warnings);
            last_ver = rep.verification;
        }

        if merge_after && produced.len() >= 2 {
            let stem = in_path
                .file_stem()
                .map(|s| s.to_string_lossy().to_string())
                .unwrap_or_else(|| "merged".to_string());
            let merged_path = out_dir.join(format!("{stem}-merged{ext}"));
            let titles: Vec<String> = intervals
                .iter()
                .enumerate()
                .map(|(i, iv)| {
                    if iv.label.is_empty() {
                        format!("Segment {}", i + 1)
                    } else {
                        iv.label.clone()
                    }
                })
                .collect();
            let merge_req = MergeRequest {
                input_paths: produced.clone(),
                output_path: merged_path,
                include_all_streams: true,
                generate_chapters: proj.preserve_chapters,
                chapter_titles: Some(titles),
                overwrite: params.overwrite,
                verify_output: params.verify_output,
                force_incompatible: false,
            };
            let mrep = export_merge(&merge_req, Some(&cancel)).map_err(|e| e.to_string())?;
            previews.extend(mrep.command_preview);
            warnings.extend(mrep.warnings);
            last_ver = mrep.verification;
            if proj.export_mode == ExportMode::Merge {
                for intermediate in &produced {
                    let _ = std::fs::remove_file(intermediate);
                }
                produced = mrep.output_paths;
            } else {
                produced.extend(mrep.output_paths);
            }
        }

        Ok(ExportReport {
            output_paths: produced,
            elapsed_ms: started.elapsed().as_millis() as u64,
            used_smart_cut: any_smart,
            command_preview: previews,
            warnings,
            verification: last_ver,
        })
    })
    .await
    .map_err(|e| e.to_string())?;

    if let Ok(mut g) = state.active_cancel.lock() {
        *g = None;
    }
    res
}

#[tauri::command]
fn cancel_active_export(state: State<'_, AppState>) {
    if let Ok(g) = state.active_cancel.lock()
        && let Some(flag) = g.as_ref()
    {
        flag.store(true, Ordering::Relaxed);
    }
}

#[tauri::command]
async fn extract_tracks_cmd(
    output_dir: String,
    stream_indices: Option<Vec<usize>>,
    state: State<'_, AppState>,
) -> Result<ExportReport, String> {
    let path = state
        .media_info
        .lock()
        .map_err(|e| e.to_string())?
        .as_ref()
        .map(|m| PathBuf::from(&m.path))
        .ok_or_else(|| "no media loaded".to_string())?;

    tauri::async_runtime::spawn_blocking(move || {
        let req = ExtractTracksRequest {
            input_path: path,
            output_dir: PathBuf::from(output_dir),
            stream_indices,
            overwrite: true,
        };
        extract_tracks(&req, None).map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn check_merge_files(paths: Vec<String>) -> Result<Vec<MergeCompatibilityIssue>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let mut infos = Vec::with_capacity(paths.len());
        for p in paths {
            infos.push(probe_media(Path::new(&p)).map_err(|e| e.to_string())?);
        }
        Ok(check_merge_compatibility(&infos))
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn merge_files_cmd(
    paths: Vec<String>,
    output_path: String,
    generate_chapters: bool,
    force_incompatible: bool,
) -> Result<ExportReport, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let req = MergeRequest {
            input_paths: paths.into_iter().map(PathBuf::from).collect(),
            output_path: PathBuf::from(output_path),
            include_all_streams: true,
            generate_chapters,
            chapter_titles: None,
            overwrite: true,
            verify_output: true,
            force_incompatible,
        };
        export_merge(&req, None).map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Minimal dependency-free RFC 4648 base64 encoder for JPEG thumbnail data URLs.
fn encode_base64(input: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    for chunk in input.chunks(3) {
        let b0 = u32::from(chunk[0]);
        let b1 = if chunk.len() > 1 {
            u32::from(chunk[1])
        } else {
            0
        };
        let b2 = if chunk.len() > 2 {
            u32::from(chunk[2])
        } else {
            0
        };
        let triple = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((triple >> 18) & 0x3F) as usize] as char);
        out.push(TABLE[((triple >> 12) & 0x3F) as usize] as char);
        out.push(if chunk.len() > 1 {
            TABLE[((triple >> 6) & 0x3F) as usize] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            TABLE[(triple & 0x3F) as usize] as char
        } else {
            '='
        });
    }
    out
}

pub fn run() {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("warn")),
        )
        .init();

    // Accept an optional media file path on CLI: `bladecut-desktop /path/to/video.mkv`
    let initial_file = std::env::args()
        .skip(1)
        .find(|arg| !arg.starts_with('-') && Path::new(arg).exists());

    let app_result = tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .manage(AppState::new(initial_file))
        .invoke_handler(tauri::generate_handler![
            take_initial_cli_file,
            get_process_telemetry,
            open_media,
            close_media,
            pull_preview_frame,
            get_player_status,
            player_play,
            player_pause,
            player_toggle,
            player_seek,
            player_step_frame,
            player_set_rate,
            player_set_volume,
            player_set_muted,
            player_set_audio_stream,
            session_apply,
            session_undo,
            session_redo,
            session_set_active_segment,
            save_project,
            get_waveform,
            get_thumbnails,
            detect_silence_cmd,
            detect_scenes_cmd,
            preview_export_plan,
            execute_export,
            cancel_active_export,
            extract_tracks_cmd,
            check_merge_files,
            merge_files_cmd,
        ])
        .run(tauri::generate_context!());

    if let Err(err) = app_result {
        eprintln!("BladeCut fatal Tauri startup error: {err}");
    }
}
