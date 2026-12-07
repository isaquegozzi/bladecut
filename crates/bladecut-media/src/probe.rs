use crate::error::{MediaError, MediaResult};
use bladecut_core::{
    ChapterInfo, ColorInfo, KeyframeEntry, MediaInfo, Rational, StreamDisposition, StreamInfo,
    StreamType,
};
use ffmpeg_next as ffmpeg;
use ffmpeg_sys_next as ffi;
use std::collections::BTreeMap;
use std::ffi::{CStr, c_char, c_int};
use std::fs::File;
use std::io::Read;
use std::path::Path;
use std::sync::OnceLock;

// Safe C-ABI declarations taking raw `c_int` so out-of-range/corrupt format integers
// never trigger Rust enum transmute UB (Audit F1). FFmpeg returns NULL for invalid IDs.
unsafe extern "C" {
    #[link_name = "av_get_pix_fmt_name"]
    fn raw_av_get_pix_fmt_name(pix_fmt: c_int) -> *const c_char;
    #[link_name = "av_get_sample_fmt_name"]
    fn raw_av_get_sample_fmt_name(sample_fmt: c_int) -> *const c_char;
}

static FFMPEG_INIT: OnceLock<Result<(), String>> = OnceLock::new();

/// Initializes FFmpeg libraries once globally (thread-safe).
pub fn ensure_ffmpeg_initialized() -> MediaResult<()> {
    let res = FFMPEG_INIT.get_or_init(|| {
        ffmpeg::init().map_err(|e| e.to_string())?;
        // Keep FFmpeg library logs quiet in production unless explicitly enabled.
        unsafe {
            ffi::av_log_set_level(ffi::AV_LOG_ERROR);
        }
        Ok(())
    });
    match res {
        Ok(()) => Ok(()),
        Err(msg) => Err(MediaError::CorruptedOrUnreadable {
            path: std::path::PathBuf::new(),
            detail: format!("failed to initialize libav: {msg}"),
        }),
    }
}

/// Verifies that the input file exists and can actually be opened/read (catches cloud mounts where `exists()` lies).
pub fn verify_readable_file(path: &Path) -> MediaResult<u64> {
    if !path.exists() {
        return Err(MediaError::FileNotFound {
            path: path.to_path_buf(),
        });
    }
    let mut f = File::open(path).map_err(|e| MediaError::NotReadable {
        path: path.to_path_buf(),
        reason: e.to_string(),
    })?;
    let meta = f.metadata().map_err(|e| MediaError::NotReadable {
        path: path.to_path_buf(),
        reason: e.to_string(),
    })?;
    if meta.len() == 0 {
        return Err(MediaError::CorruptedOrUnreadable {
            path: path.to_path_buf(),
            detail: "file is empty (0 bytes)".to_string(),
        });
    }
    let mut probe_buf = [0u8; 16];
    let n = f
        .read(&mut probe_buf)
        .map_err(|e| MediaError::NotReadable {
            path: path.to_path_buf(),
            reason: e.to_string(),
        })?;
    if n == 0 {
        return Err(MediaError::CorruptedOrUnreadable {
            path: path.to_path_buf(),
            detail: "unable to read header bytes".to_string(),
        });
    }
    Ok(meta.len())
}

/// Probes complete container, stream, metadata, Display Matrix rotation, and chapter info
/// directly in-process via `libavformat` (zero subprocess overhead).
pub fn probe_media(path: &Path) -> MediaResult<MediaInfo> {
    ensure_ffmpeg_initialized()?;
    let size_bytes = verify_readable_file(path)?;

    let ictx = ffmpeg::format::input(path).map_err(|e| MediaError::CorruptedOrUnreadable {
        path: path.to_path_buf(),
        detail: e.to_string(),
    })?;

    let format_name = ictx.format().name().to_string();
    let duration_sec = av_ts_to_sec_global(ictx.duration());
    let start_time_sec = {
        let raw_ctx = unsafe { ictx.as_ptr() };
        if raw_ctx.is_null() {
            None
        } else {
            let st = unsafe { (*raw_ctx).start_time };
            av_ts_to_sec_global(st)
        }
    };
    let bit_rate = {
        let br = ictx.bit_rate();
        if br > 0 { Some(br as u64) } else { None }
    };

    let mut global_tags = BTreeMap::new();
    for (k, v) in ictx.metadata().iter() {
        global_tags.insert(k.to_string(), v.to_string());
    }

    let mut chapters = Vec::new();
    for ch in ictx.chapters() {
        let tb = ch.time_base();
        let scale = if tb.denominator() > 0 {
            f64::from(tb.numerator()) / f64::from(tb.denominator())
        } else {
            1e-9
        };
        let title = ch.metadata().get("title").unwrap_or_default().to_string();
        chapters.push(ChapterInfo {
            id: ch.id(),
            start_sec: (ch.start() as f64) * scale,
            end_sec: (ch.end() as f64) * scale,
            title,
        });
    }

    let mut streams = Vec::with_capacity(ictx.nb_streams() as usize);
    for stream in ictx.streams() {
        streams.push(extract_stream_info(&stream));
    }

    if streams.is_empty() {
        return Err(MediaError::CorruptedOrUnreadable {
            path: path.to_path_buf(),
            detail: "container contains zero decodable streams".to_string(),
        });
    }

    let canonical_muxer = disambiguate_canonical_muxer(path, &format_name, &streams);

    Ok(MediaInfo {
        path: path.to_string_lossy().to_string(),
        format_name,
        canonical_muxer,
        duration_sec,
        start_time_sec,
        bit_rate,
        size_bytes,
        streams,
        chapters,
        tags: global_tags,
    })
}

fn av_ts_to_sec_global(ts: i64) -> Option<f64> {
    if ts == ffi::AV_NOPTS_VALUE {
        return None;
    }
    let sec = (ts as f64) / (ffi::AV_TIME_BASE as f64);
    if sec.is_finite() { Some(sec) } else { None }
}

fn extract_stream_info(stream: &ffmpeg::Stream<'_>) -> StreamInfo {
    let raw_stream = unsafe { stream.as_ptr() };
    let params = stream.parameters();
    let raw_par = unsafe { params.as_ptr() };

    let codec_type = match params.medium() {
        ffmpeg::media::Type::Video => StreamType::Video,
        ffmpeg::media::Type::Audio => StreamType::Audio,
        ffmpeg::media::Type::Subtitle => StreamType::Subtitle,
        ffmpeg::media::Type::Data => StreamType::Data,
        ffmpeg::media::Type::Attachment => StreamType::Attachment,
        ffmpeg::media::Type::Unknown => StreamType::Unknown,
    };

    let codec_id = params.id();
    let codec_name = unsafe {
        let ptr = ffi::avcodec_get_name(codec_id.into());
        if ptr.is_null() {
            "unknown".to_string()
        } else {
            CStr::from_ptr(ptr).to_string_lossy().to_string()
        }
    };

    let codec_tag_string = unsafe {
        if raw_par.is_null() || (*raw_par).codec_tag == 0 {
            None
        } else {
            let tag = (*raw_par).codec_tag.to_le_bytes();
            if tag.iter().all(|b| b.is_ascii_graphic() || *b == b' ') {
                Some(String::from_utf8_lossy(&tag).trim().to_string())
            } else {
                None
            }
        }
    };

    let profile = unsafe {
        if raw_par.is_null() {
            None
        } else {
            let p_id = (*raw_par).profile;
            let p_ptr = ffi::avcodec_profile_name(codec_id.into(), p_id);
            if p_ptr.is_null() {
                None
            } else {
                Some(CStr::from_ptr(p_ptr).to_string_lossy().to_string())
            }
        }
    };

    let level = unsafe {
        if raw_par.is_null() || (*raw_par).level == ffi::AV_LEVEL_UNKNOWN {
            None
        } else {
            Some((*raw_par).level)
        }
    };

    let tb = stream.time_base();
    let time_base = Rational::new(i64::from(tb.numerator()), i64::from(tb.denominator()));

    let start_time = {
        let st = stream.start_time();
        if st == ffi::AV_NOPTS_VALUE || tb.denominator() <= 0 {
            None
        } else {
            Some((st as f64) * f64::from(tb.numerator()) / f64::from(tb.denominator()))
        }
    };

    let duration = {
        let d = stream.duration();
        if d == ffi::AV_NOPTS_VALUE || d <= 0 || tb.denominator() <= 0 {
            None
        } else {
            Some((d as f64) * f64::from(tb.numerator()) / f64::from(tb.denominator()))
        }
    };

    let bit_rate = unsafe {
        if raw_par.is_null() || (*raw_par).bit_rate <= 0 {
            None
        } else {
            Some((*raw_par).bit_rate as u64)
        }
    };

    let mut tags = BTreeMap::new();
    for (k, v) in stream.metadata().iter() {
        tags.insert(k.to_string(), v.to_string());
    }

    let disp_bits = stream.disposition().bits();
    let disposition = StreamDisposition {
        default: (disp_bits & ffi::AV_DISPOSITION_DEFAULT) != 0,
        forced: (disp_bits & ffi::AV_DISPOSITION_FORCED) != 0,
        attached_pic: (disp_bits & ffi::AV_DISPOSITION_ATTACHED_PIC) != 0,
        hearing_impaired: (disp_bits & ffi::AV_DISPOSITION_HEARING_IMPAIRED) != 0,
        visual_impaired: (disp_bits & ffi::AV_DISPOSITION_VISUAL_IMPAIRED) != 0,
    };

    let (
        width,
        height,
        pix_fmt,
        avg_frame_rate,
        r_frame_rate,
        sample_aspect_ratio,
        display_aspect_ratio,
        has_b_frames,
        color,
        rotation_cw_deg,
        is_vfr,
    ) = if codec_type == StreamType::Video && !raw_par.is_null() {
        unsafe {
            let w = (*raw_par).width;
            let h = (*raw_par).height;
            let width = if w > 0 { Some(w as u32) } else { None };
            let height = if h > 0 { Some(h as u32) } else { None };

            let pf_val = (*raw_par).format;
            let pix_fmt = if pf_val >= 0 {
                c_str_opt(raw_av_get_pix_fmt_name(pf_val))
            } else {
                None
            };

            let afr = stream.avg_frame_rate();
            let avg_fr = if afr.numerator() > 0 && afr.denominator() > 0 {
                Some(Rational::new(
                    i64::from(afr.numerator()),
                    i64::from(afr.denominator()),
                ))
            } else {
                None
            };

            let rfr = stream.rate();
            let r_fr = if rfr.numerator() > 0 && rfr.denominator() > 0 {
                Some(Rational::new(
                    i64::from(rfr.numerator()),
                    i64::from(rfr.denominator()),
                ))
            } else {
                None
            };

            let is_vfr = match (
                avg_fr.and_then(|r| r.to_f64()),
                r_fr.and_then(|r| r.to_f64()),
            ) {
                (Some(a), Some(r)) if r > 0.0 => ((a - r).abs() / r) > 0.02,
                _ => false,
            };

            let sar_raw = (*raw_par).sample_aspect_ratio;
            let sar = if sar_raw.num > 0 && sar_raw.den > 0 {
                Some(format!("{}:{}", sar_raw.num, sar_raw.den))
            } else {
                None
            };

            let dar = match (width, height) {
                (Some(vw), Some(vh)) => {
                    let s_num = if sar_raw.num > 0 {
                        sar_raw.num as i64
                    } else {
                        1
                    };
                    let s_den = if sar_raw.den > 0 {
                        sar_raw.den as i64
                    } else {
                        1
                    };
                    let mut dn = i64::from(vw) * s_num;
                    let mut dd = i64::from(vh) * s_den;
                    let g = gcd(dn, dd);
                    if g > 0 {
                        dn /= g;
                        dd /= g;
                    }
                    Some(format!("{dn}:{dd}"))
                }
                _ => None,
            };

            let has_b_frames = (*raw_par).video_delay.max(0) as u32;

            let color = ColorInfo {
                primaries: c_str_opt(ffi::av_color_primaries_name((*raw_par).color_primaries))
                    .filter(|s| s != "unknown" && s != "reserved"),
                transfer: c_str_opt(ffi::av_color_transfer_name((*raw_par).color_trc))
                    .filter(|s| s != "unknown" && s != "reserved"),
                space: c_str_opt(ffi::av_color_space_name((*raw_par).color_space))
                    .filter(|s| s != "unknown" && s != "reserved"),
                range: c_str_opt(ffi::av_color_range_name((*raw_par).color_range))
                    .filter(|s| s != "unknown"),
                chroma_location: c_str_opt(ffi::av_chroma_location_name(
                    (*raw_par).chroma_location,
                ))
                .filter(|s| s != "unspecified"),
            };

            let rotation_cw_deg = read_display_rotation_cw(raw_par, raw_stream, &tags);

            (
                width,
                height,
                pix_fmt,
                avg_fr,
                r_fr,
                sar,
                dar,
                has_b_frames,
                color,
                rotation_cw_deg,
                is_vfr,
            )
        }
    } else {
        (
            None,
            None,
            None,
            None,
            None,
            None,
            None,
            0,
            ColorInfo::default(),
            0,
            false,
        )
    };

    let (sample_fmt, sample_rate, channels, channel_layout) =
        if codec_type == StreamType::Audio && !raw_par.is_null() {
            unsafe {
                let sf_val = (*raw_par).format;
                let sample_fmt = if sf_val >= 0 {
                    c_str_opt(raw_av_get_sample_fmt_name(sf_val))
                } else {
                    None
                };
                let sr = (*raw_par).sample_rate;
                let sample_rate = if sr > 0 { Some(sr as u32) } else { None };
                let ch = (*raw_par).ch_layout.nb_channels;
                let channels = if ch > 0 { Some(ch as u32) } else { None };
                let mut buf = [0u8; 128];
                let layout_res = ffi::av_channel_layout_describe(
                    &(*raw_par).ch_layout,
                    buf.as_mut_ptr().cast(),
                    buf.len(),
                );
                let channel_layout = if layout_res > 0 {
                    CStr::from_ptr(buf.as_ptr().cast())
                        .to_str()
                        .ok()
                        .map(ToString::to_string)
                } else {
                    None
                };
                (sample_fmt, sample_rate, channels, channel_layout)
            }
        } else {
            (None, None, None, None)
        };

    StreamInfo {
        index: stream.index(),
        codec_type,
        codec_name,
        codec_tag_string,
        profile,
        level,
        time_base,
        start_time,
        duration,
        bit_rate,
        width,
        height,
        pix_fmt,
        avg_frame_rate,
        r_frame_rate,
        sample_aspect_ratio,
        display_aspect_ratio,
        has_b_frames,
        color,
        rotation_cw_deg,
        is_vfr,
        sample_fmt,
        sample_rate,
        channels,
        channel_layout,
        disposition,
        tags,
    }
}

/// Reads clockwise rotation degrees (0, 90, 180, 270) from Display Matrix side data first
/// (modern FFmpeg 6/7/8/9 standard), falling back to legacy `tags.rotate` (SPEC §5.2).
unsafe fn read_display_rotation_cw(
    raw_par: *const ffi::AVCodecParameters,
    _raw_stream: *const ffi::AVStream,
    tags: &BTreeMap<String, String>,
) -> u16 {
    if !raw_par.is_null() {
        let nb = unsafe { (*raw_par).nb_coded_side_data };
        let list = unsafe { (*raw_par).coded_side_data };
        if nb > 0 && !list.is_null() {
            let sd = unsafe {
                ffi::av_packet_side_data_get(
                    list,
                    nb,
                    ffi::AVPacketSideDataType::AV_PKT_DATA_DISPLAYMATRIX,
                )
            };
            if !sd.is_null() && unsafe { !(*sd).data.is_null() && (*sd).size >= 36 } {
                // `av_display_rotation_get` returns counter-clockwise degrees in [-180, 180].
                let ccw = unsafe { ffi::av_display_rotation_get((*sd).data.cast::<i32>()) };
                if ccw.is_finite() {
                    let cw = ((-ccw).rem_euclid(360.0) / 90.0).round() as u16 * 90 % 360;
                    return cw;
                }
            }
        }
    }

    if let Some(rot_str) = tags.get("rotate")
        && let Ok(deg) = rot_str.trim().parse::<f64>()
    {
        return (deg.rem_euclid(360.0) / 90.0).round() as u16 * 90 % 360;
    }

    0
}

unsafe fn c_str_opt(ptr: *const std::ffi::c_char) -> Option<String> {
    if ptr.is_null() {
        None
    } else {
        Some(unsafe { CStr::from_ptr(ptr) }.to_string_lossy().to_string())
    }
}

fn gcd(mut a: i64, mut b: i64) -> i64 {
    a = a.abs();
    b = b.abs();
    while b != 0 {
        let t = b;
        b = a % b;
        a = t;
    }
    a
}

/// Disambiguates FFmpeg's multi-format demuxer names (`mov,mp4,m4a,...` and `matroska,webm`)
/// via container magic headers and extension, plus SPEC §5.1 safety rules (e.g., MP4 + PCM -> MOV).
pub fn disambiguate_canonical_muxer(
    path: &Path,
    format_name: &str,
    streams: &[StreamInfo],
) -> String {
    let ext = path
        .extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .unwrap_or_default();

    let has_pcm = streams.iter().any(|s| {
        s.codec_type == StreamType::Audio
            && (s.codec_name.starts_with("pcm_") || s.codec_name.starts_with("adpcm_"))
    });

    if format_name.contains("matroska") || format_name.contains("webm") {
        if let Some(doctype) = sniff_ebml_doctype(path) {
            if doctype == "webm" {
                return "webm".to_string();
            }
            if doctype == "matroska" {
                return "matroska".to_string();
            }
        }
        return if ext == "webm" {
            "webm".to_string()
        } else {
            "matroska".to_string()
        };
    }

    if format_name.contains("mov,mp4") || format_name == "mp4" || format_name == "mov" {
        let brand = sniff_isobmff_brand(path);
        let base = match brand.as_deref() {
            Some("qt  ") => "mov",
            Some("M4A ") | Some("M4B ") => "ipod",
            Some(b) if b.starts_with("3gp") => "3gp",
            Some(b) if b.starts_with("3g2") => "3g2",
            _ => match ext.as_str() {
                "mov" => "mov",
                "m4a" | "m4b" => "ipod",
                "3gp" => "3gp",
                "3g2" => "3g2",
                _ => "mp4",
            },
        };
        // SPEC §5.1: FFmpeg cannot mux PCM/ADPCM into MP4 -> auto-select MOV.
        if base == "mp4" && has_pcm {
            return "mov".to_string();
        }
        return base.to_string();
    }

    if format_name == "aac" {
        return "adts".to_string();
    }

    format_name
        .split(',')
        .next()
        .unwrap_or(format_name)
        .to_string()
}

fn sniff_isobmff_brand(path: &Path) -> Option<String> {
    let mut f = File::open(path).ok()?;
    let mut header = [0u8; 16];
    let n = f.read(&mut header).ok()?;
    if n >= 12 && &header[4..8] == b"ftyp" {
        Some(String::from_utf8_lossy(&header[8..12]).to_string())
    } else {
        None
    }
}

fn sniff_ebml_doctype(path: &Path) -> Option<&'static str> {
    let mut f = File::open(path).ok()?;
    let mut header = [0u8; 64];
    let n = f.read(&mut header).ok()?;
    let slice = &header[..n];
    if slice.windows(8).any(|w| w == b"matroska") {
        Some("matroska")
    } else if slice.windows(4).any(|w| w == b"webm") {
        Some("webm")
    } else {
        None
    }
}

/// Maps a canonical FFmpeg muxer name to its standard file extension (including leading dot).
pub fn extension_for_muxer(muxer: &str) -> String {
    match muxer {
        "matroska" => ".mkv".to_string(),
        "ipod" => ".m4a".to_string(),
        "adts" => ".aac".to_string(),
        "mpegts" => ".ts".to_string(),
        other => format!(".{other}"),
    }
}

/// Indexes all keyframes in the primary (or specified) video stream directly via `libavformat` packets.
///
/// Zero video decoding is performed, making indexing near-instant even on multi-GB files.
/// Inspects H.264/HEVC NAL unit types to classify closed IDR vs Open-GOP CRA/BLA random-access points.
pub fn index_keyframes(
    path: &Path,
    video_stream_index: Option<usize>,
) -> MediaResult<Vec<KeyframeEntry>> {
    ensure_ffmpeg_initialized()?;
    verify_readable_file(path)?;

    let mut ictx = ffmpeg::format::input(path).map_err(|e| MediaError::CorruptedOrUnreadable {
        path: path.to_path_buf(),
        detail: e.to_string(),
    })?;

    let target_idx = match video_stream_index {
        Some(idx) => idx,
        None => ictx
            .streams()
            .find(|s| {
                s.parameters().medium() == ffmpeg::media::Type::Video
                    && (s.disposition().bits() & ffi::AV_DISPOSITION_ATTACHED_PIC) == 0
            })
            .map(|s| s.index())
            .ok_or(MediaError::NoVideoStream)?,
    };

    let (tb_num, tb_den, codec_id, is_avcc_hvcc) = {
        let s = ictx.stream(target_idx).ok_or(MediaError::NoVideoStream)?;
        let tb = s.time_base();
        let params = s.parameters();
        let cid = params.id();
        let has_extradata = unsafe {
            let par = params.as_ptr();
            !par.is_null() && (*par).extradata_size > 4 && !(*par).extradata.is_null()
        };
        (
            f64::from(tb.numerator()),
            f64::from(tb.denominator()),
            cid,
            has_extradata,
        )
    };
    let tb_scale = if tb_den > 0.0 { tb_num / tb_den } else { 1.0 };

    let mut keyframes = Vec::new();
    let mut frame_counter: u64 = 0;

    for (stream, packet) in ictx.packets() {
        if stream.index() != target_idx {
            continue;
        }
        let current_frame = frame_counter;
        frame_counter += 1;

        if !packet.is_key() {
            continue;
        }

        let Some(pts) = packet.pts().or_else(|| packet.dts()) else {
            continue;
        };
        let dts = packet.dts().unwrap_or(pts);
        let pts_sec = (pts as f64) * tb_scale;
        if !pts_sec.is_finite() {
            continue;
        }

        let is_closed_gop = packet
            .data()
            .and_then(|bytes| classify_keyframe_closed_gop(codec_id, bytes, is_avcc_hvcc));

        keyframes.push(KeyframeEntry {
            pts_sec,
            pts,
            dts,
            byte_offset: packet.position() as i64,
            frame_index: Some(current_frame),
            is_closed_gop,
        });
    }

    // Sort by presentation timestamp (B-frames arrive in decode order) and deduplicate.
    keyframes.sort_by(|a, b| a.pts_sec.total_cmp(&b.pts_sec));
    keyframes.dedup_by(|a, b| (a.pts_sec - b.pts_sec).abs() < 1e-6);

    Ok(keyframes)
}

/// Finds the exact presentation timestamp of the video frame immediately preceding `target_pts_sec`.
/// Used by Smart Cut (SPEC §4.1) for VFR-accurate head GOP boundaries instead of approximating `1 / avg_fps`.
pub fn find_frame_pts_before(
    path: &Path,
    video_stream_index: usize,
    target_pts_sec: f64,
) -> MediaResult<Option<f64>> {
    ensure_ffmpeg_initialized()?;
    verify_readable_file(path)?;

    let mut ictx = ffmpeg::format::input(path).map_err(|e| MediaError::CorruptedOrUnreadable {
        path: path.to_path_buf(),
        detail: e.to_string(),
    })?;

    let tb = ictx
        .stream(video_stream_index)
        .ok_or(MediaError::NoVideoStream)?
        .time_base();
    let tb_scale = if tb.denominator() > 0 {
        f64::from(tb.numerator()) / f64::from(tb.denominator())
    } else {
        1.0
    };

    // Seek slightly before target_pts_sec (up to 15s earlier) to avoid scanning huge files from 0.
    let seek_sec = (target_pts_sec - 15.0).max(0.0);
    if seek_sec > 0.0 {
        let seek_ts = (seek_sec * (ffi::AV_TIME_BASE as f64)) as i64;
        let _ = ictx.seek(seek_ts, ..seek_ts);
    }

    let mut best_before: Option<f64> = None;
    for (stream, packet) in ictx.packets() {
        if stream.index() != video_stream_index {
            continue;
        }
        let Some(pts) = packet.pts().or_else(|| packet.dts()) else {
            continue;
        };
        let pts_sec = (pts as f64) * tb_scale;
        if !pts_sec.is_finite() {
            continue;
        }
        if pts_sec < target_pts_sec - 1e-5 {
            if best_before.is_none_or(|prev| pts_sec > prev) {
                best_before = Some(pts_sec);
            }
        } else if pts_sec > target_pts_sec + 1.0 {
            // Safely past B-frame reordering window
            break;
        }
    }

    Ok(best_before)
}

/// Inspects H.264 / HEVC packet NAL units to distinguish closed IDR keyframes (`Some(true)`)
/// from Open-GOP CRA/BLA/Recovery-Point random-access frames (`Some(false)`).
fn classify_keyframe_closed_gop(
    codec_id: ffmpeg::codec::Id,
    data: &[u8],
    is_length_prefixed: bool,
) -> Option<bool> {
    match codec_id {
        ffmpeg::codec::Id::H264 => {
            let mut saw_idr = false;
            let mut saw_non_idr_slice = false;
            visit_nal_units(data, is_length_prefixed, |nal| {
                if let Some(&first) = nal.first() {
                    let nal_type = first & 0x1F;
                    if nal_type == 5 {
                        saw_idr = true;
                    } else if nal_type == 1 {
                        saw_non_idr_slice = true;
                    }
                }
            });
            if saw_idr {
                Some(true)
            } else if saw_non_idr_slice {
                Some(false)
            } else {
                None
            }
        }
        ffmpeg::codec::Id::HEVC => {
            let mut saw_idr = false;
            let mut saw_open_gop = false;
            visit_nal_units(data, is_length_prefixed, |nal| {
                if let Some(&first) = nal.first() {
                    let nal_type = (first >> 1) & 0x3F;
                    // 19 = IDR_W_RADL, 20 = IDR_N_LP (closed IDR)
                    // 16..=18 = BLA_*, 21 = CRA_NUT (Open GOP)
                    if matches!(nal_type, 19 | 20) {
                        saw_idr = true;
                    } else if matches!(nal_type, 16..=18 | 21) {
                        saw_open_gop = true;
                    }
                }
            });
            if saw_idr {
                Some(true)
            } else if saw_open_gop {
                Some(false)
            } else {
                None
            }
        }
        _ => None,
    }
}

fn visit_nal_units(data: &[u8], try_length_prefixed: bool, mut f: impl FnMut(&[u8])) {
    // Validate the entire length-prefixed framing BEFORE invoking `f` so Annex-B start codes
    // (`00 00 00 01`) are never misparsed as a 1-byte length prefix (Audit F19).
    if try_length_prefixed && data.len() >= 5 {
        let mut offset = 0usize;
        let mut spans: Vec<(usize, usize)> = Vec::new();
        let mut valid_framing = true;
        while offset + 4 <= data.len() {
            let len = u32::from_be_bytes([
                data[offset],
                data[offset + 1],
                data[offset + 2],
                data[offset + 3],
            ]) as usize;
            offset += 4;
            let Some(end) = offset.checked_add(len) else {
                valid_framing = false;
                break;
            };
            if len == 0 || end > data.len() {
                valid_framing = false;
                break;
            }
            spans.push((offset, end));
            offset = end;
        }
        if valid_framing && offset == data.len() && !spans.is_empty() {
            for (s, e) in spans {
                f(&data[s..e]);
            }
            return;
        }
    }

    // Annex-B start code scan (0x000001 or 0x00000001)
    let mut i = 0;
    let mut start: Option<usize> = None;
    while i + 3 <= data.len() {
        let sc_len = if i + 4 <= data.len()
            && data[i] == 0
            && data[i + 1] == 0
            && data[i + 2] == 0
            && data[i + 3] == 1
        {
            4
        } else if data[i] == 0 && data[i + 1] == 0 && data[i + 2] == 1 {
            3
        } else {
            0
        };

        if sc_len > 0 {
            if let Some(s) = start
                && i > s
            {
                f(&data[s..i]);
            }
            i += sc_len;
            start = Some(i);
        } else {
            i += 1;
        }
    }
    if let Some(s) = start
        && s < data.len()
    {
        f(&data[s..]);
    }
}
