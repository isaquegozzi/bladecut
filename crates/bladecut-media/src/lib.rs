//! BladeCut native media crate (FFmpeg 9.1 FFI + deterministic export engine + universal preview player).

pub mod detect;
pub mod error;
pub mod export;
pub mod player;
pub mod probe;
pub mod thumbnails;
pub mod waveform;

pub use detect::{DetectedInterval, SilenceSplitMode, detect_scene_changes, detect_silence};
pub use error::{MediaError, MediaResult};
pub use export::{
    CutRequest, ExportReport, ExtractTracksRequest, MergeCompatibilityIssue, MergeRequest,
    SmartCutRequest, VerificationReport, check_merge_compatibility, export_lossless_cut,
    export_merge, export_smart_cut, extract_tracks, verify_exported_file,
};
pub use player::{ColorMatrixCode, NativePlayer, PlayerStatus, PreviewFrame};
pub use probe::{
    disambiguate_canonical_muxer, ensure_ffmpeg_initialized, extension_for_muxer,
    find_frame_pts_before, index_keyframes, probe_media, verify_readable_file,
};
pub use thumbnails::{
    ThumbnailCache, ThumbnailTile, decode_single_thumbnail_jpeg, generate_filmstrip_thumbnails,
};
pub use waveform::{WaveformData, WaveformPeak, downsample_peaks, extract_waveform};

pub fn init_media() -> MediaResult<()> {
    ensure_ffmpeg_initialized()
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    use bladecut_core::{AvoidNegativeTs, MetadataMode, SnapPolicy, StreamType};
    use std::path::PathBuf;

    fn fixture(name: &str) -> PathBuf {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap()
            .parent()
            .unwrap()
            .to_path_buf();
        let p = root.join("tests/fixtures/generated").join(name);
        assert!(
            p.exists(),
            "Synthetic fixture missing: {} (run tests/fixtures/generate.sh)",
            p.display()
        );
        p
    }

    #[test]
    fn probe_and_keyframe_index_all_valid_fixtures_and_reject_corrupt() {
        // 1. H.264 2s GOP MP4
        let mp4 = probe_media(&fixture("gop2s_h264_aac.mp4")).unwrap();
        assert_eq!(mp4.canonical_muxer, "mp4");
        assert!((mp4.duration_sec.unwrap() - 10.0).abs() < 0.15);
        assert_eq!(mp4.primary_video_stream().unwrap().codec_name, "h264");
        let kfs = index_keyframes(&fixture("gop2s_h264_aac.mp4"), None).unwrap();
        assert!(
            kfs.len() >= 5,
            "expected >= 5 keyframes (every 2s in 10s), got {}",
            kfs.len()
        );
        assert!((kfs[1].pts_sec - 2.0).abs() < 0.05);
        assert_eq!(kfs[0].is_closed_gop, Some(true));

        // 2. HEVC B-frames + 2 audio + SRT + 3 chapters MKV
        let mkv = probe_media(&fixture("bframes_hevc_multi.mkv")).unwrap();
        assert_eq!(mkv.canonical_muxer, "matroska");
        assert_eq!(mkv.primary_video_stream().unwrap().codec_name, "hevc");
        assert!(mkv.has_video_b_frames());
        assert_eq!(
            mkv.streams
                .iter()
                .filter(|s| s.codec_type == StreamType::Audio)
                .count(),
            2
        );
        assert_eq!(
            mkv.streams
                .iter()
                .filter(|s| s.codec_type == StreamType::Subtitle)
                .count(),
            1
        );
        assert_eq!(mkv.chapters.len(), 3);

        // 3. Rotated MOV with Display Matrix 90° + PCM audio
        let mov = probe_media(&fixture("rotated_portrait.mov")).unwrap();
        assert_eq!(mov.canonical_muxer, "mov");
        assert_eq!(mov.display_rotation_cw(), 90);

        // 4. VFR screen capture
        let vfr = probe_media(&fixture("vfr_screen.mp4")).unwrap();
        assert!(vfr.primary_video_stream().unwrap().is_vfr);

        // 5. Corrupted truncated MP4 -> structured error, NEVER panic!
        let corrupt = probe_media(&fixture("corrupted_truncated.mp4"));
        assert!(matches!(
            corrupt,
            Err(MediaError::CorruptedOrUnreadable { .. })
        ));
    }

    #[test]
    fn lossless_cut_preserves_codecs_streams_dts_and_rotation() {
        let tmp_dir = tempfile::tempdir().unwrap();

        // A. Lossless cut on HEVC B-frame multi-track MKV (exercises Matroska dts_heuristic compensation)
        let mkv_out = tmp_dir.path().join("cut_hevc.mkv");
        let mut req =
            CutRequest::simple(fixture("bframes_hevc_multi.mkv"), mkv_out.clone(), 4.0, 8.0);
        req.snap_policy = SnapPolicy::Before;
        let report = export_lossless_cut(&req, None).unwrap();
        let ver = report.verification.unwrap();
        assert!(ver.valid);
        assert!(
            !ver.has_negative_dts,
            "negative DTS detected: {:?}",
            ver.min_dts_sec
        );
        assert_eq!(ver.video_codec.as_deref(), Some("hevc"));
        assert_eq!(ver.stream_count, 4, "must keep 1 video + 2 audio + 1 SRT");
        assert!((ver.duration_sec.unwrap() - 4.0).abs() < 0.35);

        // B. Lossless cut on rotated MOV preserves 90° Display Matrix and PCM audio
        let mov_out = tmp_dir.path().join("cut_rotated.mov");
        let mov_req =
            CutRequest::simple(fixture("rotated_portrait.mov"), mov_out.clone(), 1.0, 4.0);
        let mov_report = export_lossless_cut(&mov_req, None).unwrap();
        let mov_ver = mov_report.verification.unwrap();
        assert!(mov_ver.valid);
        assert_eq!(
            mov_ver.rotation_cw_deg, 90,
            "Display Matrix rotation must be preserved"
        );
        assert_eq!(mov_ver.video_codec.as_deref(), Some("h264"));
    }

    #[test]
    fn smart_cut_non_keyframe_produces_exact_duration_and_valid_video() {
        let tmp_dir = tempfile::tempdir().unwrap();
        let out = tmp_dir.path().join("smart_cut_out.mp4");

        // gop2s_h264_aac.mp4 has keyframes at 0.0, 2.0, 4.0, 6.0, 8.0.
        // Cutting from 1.25s to 5.75s starts mid-GOP -> triggers true hybrid Smart Cut!
        let req = SmartCutRequest {
            input_path: fixture("gop2s_h264_aac.mp4"),
            output_path: out.clone(),
            cut_from: 1.25,
            cut_to: 5.75,
            selected_streams: None,
            preserve_chapters: true,
            metadata_mode: MetadataMode::Default,
            overwrite: true,
            verify_output: true,
            allow_full_reencode_fallback: false,
        };
        let report = export_smart_cut(&req, None).unwrap();
        assert!(report.used_smart_cut);
        let ver = report.verification.unwrap();
        assert!(ver.valid);
        assert!(!ver.has_negative_dts);
        assert_eq!(ver.video_codec.as_deref(), Some("h264"));
        let dur = ver.duration_sec.unwrap();
        assert!(
            (dur - 4.5).abs() < 0.25,
            "Smart Cut duration should be ~4.5s (not snapped to 5.75s!), got {dur:.3}s"
        );
        if let Some(av_delta) = ver.audio_video_duration_delta_sec {
            assert!(
                av_delta < 0.12,
                "Audio/Video duration drift too large after Smart Cut: {av_delta:.4}s"
            );
        }
    }

    #[test]
    fn merge_three_cut_segments_keeps_av_sync_and_chapters() {
        let tmp_dir = tempfile::tempdir().unwrap();
        let src = fixture("gop2s_h264_aac.mp4");

        let mut parts = Vec::new();
        let mut expected_sum_dur = 0.0_f64;
        for (i, (from, to)) in [(0.0, 2.0), (4.0, 6.0), (8.0, 10.0)].iter().enumerate() {
            let p = tmp_dir.path().join(format!("seg_{i}.mp4"));
            let mut req = CutRequest::simple(src.clone(), p.clone(), *from, *to);
            req.avoid_negative_ts = AvoidNegativeTs::MakeNonNegative;
            let rep = export_lossless_cut(&req, None).unwrap();
            expected_sum_dur += rep.verification.unwrap().duration_sec.unwrap();
            parts.push(p);
        }

        let merged_out = tmp_dir.path().join("merged_3segs.mp4");
        let merge_req = MergeRequest {
            input_paths: parts,
            output_path: merged_out.clone(),
            include_all_streams: true,
            generate_chapters: true,
            chapter_titles: Some(vec![
                "Part A".to_string(),
                "Part B".to_string(),
                "Part C".to_string(),
            ]),
            overwrite: true,
            verify_output: true,
            force_incompatible: false,
        };
        let report = export_merge(&merge_req, None).unwrap();
        let ver = report.verification.unwrap();
        assert!(ver.valid);
        assert!(!ver.has_negative_dts);
        let dur = ver.duration_sec.unwrap();
        assert!(
            (dur - expected_sum_dur).abs() < 0.2,
            "expected merged duration ~{expected_sum_dur:.3}s (sum of parts), got {dur:.3}s"
        );
        if let Some(av_delta) = ver.audio_video_duration_delta_sec {
            assert!(
                av_delta < 0.15,
                "A/V drift after 3-segment merge exceeded tolerance: {av_delta:.4}s"
            );
        }
        let merged_info = probe_media(&merged_out).unwrap();
        assert_eq!(merged_info.chapters.len(), 3);
    }

    #[test]
    fn extract_tracks_waveforms_thumbnails_and_silence_detection() {
        let tmp_dir = tempfile::tempdir().unwrap();

        // Track extraction on multi-track MKV
        let ext_req = ExtractTracksRequest {
            input_path: fixture("bframes_hevc_multi.mkv"),
            output_dir: tmp_dir.path().to_path_buf(),
            stream_indices: Some(vec![1, 2, 3]),
            overwrite: true,
        };
        let ext_rep = extract_tracks(&ext_req, None).unwrap();
        assert_eq!(ext_rep.output_paths.len(), 3);
        assert!(ext_rep.output_paths.iter().all(|p| p.exists()));

        // Waveform pyramid
        let wf = extract_waveform(&fixture("gop2s_h264_aac.mp4"), None, 50, None).unwrap();
        assert!(!wf.peaks.is_empty());
        assert!(!wf.overview.is_empty());
        assert!((wf.duration_sec - 10.0).abs() < 0.2);

        // Filmstrip thumbnails with LRU cache
        let cache = ThumbnailCache::new(32);
        let tiles = generate_filmstrip_thumbnails(
            &fixture("bframes_hevc_multi.mkv"),
            0.0,
            10.0,
            4,
            120,
            Some(&cache),
            None,
        )
        .unwrap();
        assert_eq!(tiles.len(), 4);
        assert!(tiles.iter().all(|t| t.jpeg_bytes.len() > 200));

        // Silence detection on silence_podcast.mp4 (silences at 2.0-4.5s and 7.0-9.5s)
        let silences = detect_silence(
            &fixture("silence_podcast.mp4"),
            None,
            -45.0,
            1.5,
            SilenceSplitMode::Bounding,
            None,
        )
        .unwrap();
        assert_eq!(
            silences.len(),
            2,
            "expected 2 silence intervals in silence_podcast.mp4, got {:?}",
            silences
        );
        assert!((silences[0].start_sec - 2.0).abs() < 0.2);
        assert!((silences[1].start_sec - 7.0).abs() < 0.2);
    }

    #[test]
    fn native_player_opens_hevc_mkv_seeks_and_steps_frames() {
        let player = NativePlayer::open(&fixture("bframes_hevc_multi.mkv")).unwrap();
        let st = player.status();
        assert!(st.loaded);
        assert!(st.width > 0 && st.height > 0);
        let f0 = player.latest_frame().unwrap();
        let pkt = f0.to_binary_packet();
        assert_eq!(pkt.len(), 32 + f0.yuv420p.len());

        // Seek to 5.0s and wait briefly for decoded frame
        let seq_before = f0.seq;
        player.seek_to(5.0);
        let mut got_seek = None;
        for _ in 0..40 {
            if let Some(f) = player.latest_frame_if_newer(seq_before) {
                got_seek = Some(f);
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(25));
        }
        let seek_frame = got_seek.expect("seek should decode frame near 5.0s");
        assert!(
            ((seek_frame.pts_us as f64) / 1_000_000.0 - 5.0).abs() < 0.2,
            "seek landed at {}s",
            (seek_frame.pts_us as f64) / 1_000_000.0
        );

        // Step forward 1 frame
        let seq_seek = seek_frame.seq;
        player.step_frame(1);
        let mut stepped = None;
        for _ in 0..30 {
            if let Some(f) = player.latest_frame_if_newer(seq_seek) {
                stepped = Some(f);
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        let f_next = stepped.expect("step_frame(1) should emit next frame");
        assert!(f_next.pts_us > seek_frame.pts_us);

        // Regression test Audit F3: stepping backward inside GOP cache then forward again
        // must replay the cached frame smoothly instead of teleporting past the GOP!
        let seq_next = f_next.seq;
        player.step_frame(-1);
        let mut stepped_back = None;
        for _ in 0..30 {
            if let Some(f) = player.latest_frame_if_newer(seq_next) {
                stepped_back = Some(f);
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        let f_back = stepped_back.expect("step_frame(-1) should hit GOP cache");
        assert!(f_back.pts_us < f_next.pts_us);

        let seq_back = f_back.seq;
        player.step_frame(1);
        let mut stepped_again = None;
        for _ in 0..30 {
            if let Some(f) = player.latest_frame_if_newer(seq_back) {
                stepped_again = Some(f);
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        let f_again =
            stepped_again.expect("step_frame(+1) after backstep should replay cached frame");
        assert_eq!(
            f_again.pts_us, f_next.pts_us,
            "F3 regression: GOP cache cursor teleported"
        );
    }

    #[test]
    fn smart_cut_rotated_mov_preserves_coded_dimensions_and_display_matrix() {
        // Regression test Audit F5: Smart Cut on rotated MOV must NOT autorotate head GOP
        // and must preserve 90-degree Display Matrix across the splice.
        let tmp_dir = tempfile::tempdir().unwrap();
        let out = tmp_dir.path().join("smart_rotated.mov");
        let req = SmartCutRequest {
            input_path: fixture("rotated_portrait.mov"),
            output_path: out.clone(),
            cut_from: 0.45,
            cut_to: 3.5,
            selected_streams: None,
            preserve_chapters: true,
            metadata_mode: MetadataMode::Default,
            overwrite: true,
            verify_output: true,
            allow_full_reencode_fallback: false,
        };
        let rep = export_smart_cut(&req, None).unwrap();
        let ver = rep.verification.unwrap();
        assert!(ver.valid);
        assert_eq!(
            ver.rotation_cw_deg, 90,
            "Display Matrix rotation lost in Smart Cut"
        );
        let out_info = probe_media(&out).unwrap();
        let v = out_info.primary_video_stream().unwrap();
        assert_eq!(v.width, Some(1280), "head GOP autorotated coded width");
        assert_eq!(v.height, Some(720), "head GOP autorotated coded height");
    }
}
