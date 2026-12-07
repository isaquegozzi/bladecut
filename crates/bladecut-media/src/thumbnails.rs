use crate::error::{MediaError, MediaResult};
use crate::probe::{ensure_ffmpeg_initialized, verify_readable_file};
use ffmpeg_next as ffmpeg;
use ffmpeg_sys_next as ffi;
use lru::LruCache;
use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use std::num::NonZeroUsize;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

fn thumb_worker_pool() -> &'static rayon::ThreadPool {
    static POOL: OnceLock<rayon::ThreadPool> = OnceLock::new();
    POOL.get_or_init(|| {
        rayon::ThreadPoolBuilder::new()
            .num_threads(2)
            .thread_name(|i| format!("bladecut-thumb-{i}"))
            .build()
            .unwrap_or_else(|_| {
                // Fallback only if OS forbids 2 threads
                rayon::ThreadPoolBuilder::new()
                    .num_threads(1)
                    .build()
                    .unwrap_or_else(|_| unreachable!())
            })
    })
}

/// A single filmstrip thumbnail tile encoded as compact JPEG (or RGBA raw bytes).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ThumbnailTile {
    pub timestamp_sec: f64,
    pub width: u32,
    pub height: u32,
    /// Compact JPEG bytes (typically 2-6 KB per 160x90 tile).
    pub jpeg_bytes: Vec<u8>,
}

/// Bounded LRU cache keyed by `(path, target_height, timestamp_ms)` so pan/zoom
/// reuses decoded tiles safely across files and resolutions (SPEC §7.2 & Audit F19).
pub struct ThumbnailCache {
    cache: Mutex<LruCache<(String, u32, u64), ThumbnailTile>>,
}

impl ThumbnailCache {
    pub fn new(max_tiles: usize) -> Self {
        let cap = NonZeroUsize::new(max_tiles.max(16)).unwrap_or(NonZeroUsize::MIN);
        Self {
            cache: Mutex::new(LruCache::new(cap)),
        }
    }

    pub fn get(&self, path_key: &str, height: u32, timestamp_ms: u64) -> Option<ThumbnailTile> {
        self.cache.lock().ok().and_then(|mut guard| {
            guard
                .get(&(path_key.to_string(), height, timestamp_ms))
                .cloned()
        })
    }

    pub fn put(&self, path_key: String, height: u32, timestamp_ms: u64, tile: ThumbnailTile) {
        if let Ok(mut guard) = self.cache.lock() {
            guard.put((path_key, height, timestamp_ms), tile);
        }
    }

    pub fn clear(&self) {
        if let Ok(mut guard) = self.cache.lock() {
            guard.clear();
        }
    }
}

/// Generates a strip of filmstrip thumbnails across `[start_sec, end_sec]` in parallel
/// using a bounded Rayon pool, reusing cached tiles whenever available.
pub fn generate_filmstrip_thumbnails(
    path: &Path,
    start_sec: f64,
    end_sec: f64,
    count: usize,
    target_height: u32,
    cache: Option<&ThumbnailCache>,
    cancel: Option<&Arc<AtomicBool>>,
) -> MediaResult<Vec<ThumbnailTile>> {
    ensure_ffmpeg_initialized()?;
    verify_readable_file(path)?;

    let count = count.clamp(1, 64);
    let span = (end_sec - start_sec).max(0.0);
    let step = if count > 1 {
        span / ((count - 1) as f64)
    } else {
        0.0
    };

    let timestamps: Vec<f64> = (0..count)
        .map(|i| (start_sec + step * (i as f64)).max(0.0))
        .collect();

    let path_key = path.to_string_lossy().to_string();
    let mut resolved: Vec<Option<ThumbnailTile>> = vec![None; timestamps.len()];
    let mut misses: Vec<(usize, f64, u64)> = Vec::new();

    for (idx, &ts) in timestamps.iter().enumerate() {
        let bucket_ms = ((ts * 20.0).round() as u64) * 50;
        if let Some(c) = cache
            && let Some(hit) = c.get(&path_key, target_height, bucket_ms)
        {
            resolved[idx] = Some(hit);
        } else {
            misses.push((idx, ts, bucket_ms));
        }
    }

    if !misses.is_empty() {
        // Split cache misses into at most 2 chunks so we reuse 2 decoder contexts
        // instead of opening 12+ parallel FFmpeg decoders / glibc malloc arenas.
        let chunk_size = misses.len().div_ceil(2).max(1);
        let chunks: Vec<Vec<(usize, f64, u64)>> =
            misses.chunks(chunk_size).map(|c| c.to_vec()).collect();

        let decoded_batches: Vec<Vec<(usize, u64, ThumbnailTile)>> =
            thumb_worker_pool().install(|| {
                chunks
                    .into_par_iter()
                    .map(|chunk| {
                        decode_thumbnail_batch_reusing_context(path, &chunk, target_height, cancel)
                    })
                    .collect()
            });

        for batch in decoded_batches {
            for (idx, bucket_ms, tile) in batch {
                if let Some(c) = cache {
                    c.put(path_key.clone(), target_height, bucket_ms, tile.clone());
                }
                if let Some(slot) = resolved.get_mut(idx) {
                    *slot = Some(tile);
                }
            }
        }
    }

    if cancel.is_some_and(|c| c.load(Ordering::Relaxed)) {
        return Err(MediaError::Cancelled);
    }

    Ok(resolved.into_iter().flatten().collect())
}

fn decode_thumbnail_batch_reusing_context(
    path: &Path,
    items: &[(usize, f64, u64)],
    target_height: u32,
    cancel: Option<&Arc<AtomicBool>>,
) -> Vec<(usize, u64, ThumbnailTile)> {
    let Ok(mut ictx) = ffmpeg::format::input(path) else {
        return Vec::new();
    };
    let Some((video_idx, params)) = ictx
        .streams()
        .find(|s| {
            s.parameters().medium() == ffmpeg::media::Type::Video
                && (s.disposition().bits() & ffi::AV_DISPOSITION_ATTACHED_PIC) == 0
        })
        .map(|s| (s.index(), s.parameters()))
    else {
        return Vec::new();
    };

    let Ok(mut ctx) = ffmpeg::codec::context::Context::from_parameters(params) else {
        return Vec::new();
    };
    ctx.set_threading(ffmpeg::threading::Config {
        kind: ffmpeg::threading::Type::Slice,
        count: 1,
    });
    let Ok(mut decoder) = ctx.decoder().video() else {
        return Vec::new();
    };

    let mut out = Vec::with_capacity(items.len());
    let mut decoded = ffmpeg::frame::Video::empty();

    for &(idx, ts, bucket_ms) in items {
        if cancel.is_some_and(|c| c.load(Ordering::Relaxed)) {
            break;
        }
        let seek_ts = (ts.max(0.0) * (ffi::AV_TIME_BASE as f64)) as i64;
        let _ = ictx.seek(seek_ts, ..seek_ts);
        decoder.flush();

        let mut got_frame = false;
        for (stream, packet) in ictx.packets() {
            if stream.index() != video_idx {
                continue;
            }
            if decoder.send_packet(&packet).is_err() {
                continue;
            }
            if decoder.receive_frame(&mut decoded).is_ok() {
                got_frame = true;
                break;
            }
        }
        if !got_frame {
            let _ = decoder.send_eof();
            if decoder.receive_frame(&mut decoded).is_ok() {
                got_frame = true;
            }
        }
        if !got_frame || decoded.width() == 0 || decoded.height() == 0 {
            continue;
        }
        let src_w = decoded.width();
        let src_h = decoded.height();
        let out_h = target_height.clamp(48, 360) & !1;
        let out_w = ((((src_w as f64) * (out_h as f64) / (src_h as f64)).round() as u32).max(16)
            & !1)
            .min(640);

        let Ok(mut scaler) = ffmpeg::software::scaling::Context::get(
            decoded.format(),
            src_w,
            src_h,
            ffmpeg::format::Pixel::YUVJ420P,
            out_w,
            out_h,
            ffmpeg::software::scaling::Flags::BILINEAR,
        ) else {
            continue;
        };
        let mut yuv_frame = ffmpeg::frame::Video::empty();
        if scaler.run(&decoded, &mut yuv_frame).is_err() {
            continue;
        }
        yuv_frame.set_pts(Some(0));
        if let Ok(jpeg_bytes) = encode_frame_as_jpeg(&yuv_frame, out_w, out_h) {
            out.push((
                idx,
                bucket_ms,
                ThumbnailTile {
                    timestamp_sec: ts,
                    width: out_w,
                    height: out_h,
                    jpeg_bytes,
                },
            ));
        }
    }
    out
}

/// Decodes one video frame at/near `timestamp_sec`, scales with `libswscale 10`,
/// and encodes it to compact JPEG via in-process `libavcodec` (`mjpeg`).
pub fn decode_single_thumbnail_jpeg(
    path: &Path,
    timestamp_sec: f64,
    target_height: u32,
) -> MediaResult<ThumbnailTile> {
    ensure_ffmpeg_initialized()?;

    let mut ictx = ffmpeg::format::input(path).map_err(|e| MediaError::CorruptedOrUnreadable {
        path: path.to_path_buf(),
        detail: e.to_string(),
    })?;

    let video_stream = ictx
        .streams()
        .find(|s| {
            s.parameters().medium() == ffmpeg::media::Type::Video
                && (s.disposition().bits() & ffi::AV_DISPOSITION_ATTACHED_PIC) == 0
        })
        .ok_or(MediaError::NoVideoStream)?;
    let video_idx = video_stream.index();
    let params = video_stream.parameters();

    let ctx = ffmpeg::codec::context::Context::from_parameters(params)?;
    let mut decoder = ctx.decoder().video()?;

    if timestamp_sec > 0.0 {
        let seek_ts = (timestamp_sec * (ffi::AV_TIME_BASE as f64)) as i64;
        let _ = ictx.seek(seek_ts, ..seek_ts);
    }

    let mut decoded = ffmpeg::frame::Video::empty();
    let mut got_frame = false;

    for (stream, packet) in ictx.packets() {
        if stream.index() != video_idx {
            continue;
        }
        if decoder.send_packet(&packet).is_err() {
            continue;
        }
        if decoder.receive_frame(&mut decoded).is_ok() {
            got_frame = true;
            break;
        }
    }

    if !got_frame {
        let _ = decoder.send_eof();
        if decoder.receive_frame(&mut decoded).is_ok() {
            got_frame = true;
        }
    }

    if !got_frame || decoded.width() == 0 || decoded.height() == 0 {
        return Err(MediaError::NoVideoStream);
    }

    let src_w = decoded.width();
    let src_h = decoded.height();
    let out_h = target_height.clamp(48, 360) & !1;
    let out_w =
        ((((src_w as f64) * (out_h as f64) / (src_h as f64)).round() as u32).max(16) & !1).min(640);

    // Scale to YUVJ420P for native MJPEG encoder
    let mut scaler = ffmpeg::software::scaling::Context::get(
        decoded.format(),
        src_w,
        src_h,
        ffmpeg::format::Pixel::YUVJ420P,
        out_w,
        out_h,
        ffmpeg::software::scaling::Flags::BILINEAR,
    )?;

    let mut yuv_frame = ffmpeg::frame::Video::empty();
    scaler.run(&decoded, &mut yuv_frame)?;
    yuv_frame.set_pts(Some(0));

    let jpeg_bytes = encode_frame_as_jpeg(&yuv_frame, out_w, out_h)?;
    Ok(ThumbnailTile {
        timestamp_sec,
        width: out_w,
        height: out_h,
        jpeg_bytes,
    })
}

fn encode_frame_as_jpeg(
    yuv_frame: &ffmpeg::frame::Video,
    width: u32,
    height: u32,
) -> MediaResult<Vec<u8>> {
    let codec = ffmpeg::encoder::find(ffmpeg::codec::Id::MJPEG).ok_or_else(|| {
        MediaError::FfmpegFailed {
            code: None,
            stderr: "MJPEG encoder not available in libavcodec".to_string(),
        }
    })?;

    let enc_ctx = ffmpeg::codec::context::Context::new_with_codec(codec);
    let mut vid_enc = enc_ctx.encoder().video()?;
    vid_enc.set_width(width);
    vid_enc.set_height(height);
    vid_enc.set_format(ffmpeg::format::Pixel::YUVJ420P);
    vid_enc.set_time_base(ffmpeg::Rational(1, 25));
    vid_enc.set_qmin(2);
    vid_enc.set_qmax(12);

    // Allow YUVJ420P cleanly across FFmpeg 7/8/9
    unsafe {
        let raw = vid_enc.as_mut_ptr();
        if !raw.is_null() {
            (*raw).strict_std_compliance = ffi::FF_COMPLIANCE_UNOFFICIAL;
        }
    }

    let mut encoder = vid_enc.open_as(codec)?;
    encoder.send_frame(yuv_frame)?;
    encoder.send_eof()?;

    let mut pkt = ffmpeg::Packet::empty();
    if encoder.receive_packet(&mut pkt).is_ok()
        && let Some(data) = pkt.data()
    {
        return Ok(data.to_vec());
    }

    Err(MediaError::FfmpegFailed {
        code: None,
        stderr: "MJPEG encoder produced no output packet".to_string(),
    })
}
