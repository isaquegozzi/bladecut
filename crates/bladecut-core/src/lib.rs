//! BladeCut core domain crate: media types, segments, interval resolution,
//! unlimited undo/redo session history, project persistence, and safe filename templates.

pub mod error;
pub mod segment;
pub mod session;
pub mod template;
pub mod types;

pub use error::{CoreError, CoreResult};
pub use segment::{
    CutInterval, Segment, resolve_cut_intervals, snap_timestamp, sparse_keyframe_inflation_ratio,
};
pub use session::{
    DEFAULT_FILENAME_TEMPLATE, EditCommand, PROJECT_SCHEMA_VERSION, ProjectState, Session,
    StreamOverride,
};
pub use template::{
    TemplateContext, middle_truncate_utf8, render_batch_output_paths, render_single_filename,
    sanitize_field,
};
pub use types::{
    AvoidNegativeTs, ChapterInfo, ColorInfo, CutMode, ExportMode, KeyframeEntry, MediaInfo,
    MetadataMode, Rational, SnapPolicy, StreamDisposition, StreamInfo, StreamType, format_timecode,
};

pub fn crate_version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    use std::path::Path;
    use uuid::Uuid;

    fn make_kfs(times: &[f64]) -> Vec<KeyframeEntry> {
        times
            .iter()
            .enumerate()
            .map(|(i, &t)| KeyframeEntry {
                pts_sec: t,
                pts: (t * 1000.0) as i64,
                dts: (t * 1000.0) as i64,
                byte_offset: (i as i64) * 1024,
                frame_index: Some((t * 30.0) as u64),
                is_closed_gop: Some(true),
            })
            .collect()
    }

    #[test]
    fn rational_ntsc_frame_conversion_is_stable() {
        let ntsc = Rational::new(30000, 1001);
        for f in [0u64, 1, 29, 30, 1000, 5994] {
            let sec = ntsc.frame_to_sec(f).unwrap();
            assert_eq!(ntsc.sec_to_frame(sec), Some(f));
        }
    }

    #[test]
    fn keyframe_snapping_policies_and_sparse_warning() {
        let kfs = make_kfs(&[0.0, 2.0, 4.0, 6.0, 8.0]);
        assert!((snap_timestamp(3.4, &kfs, SnapPolicy::Before, false) - 2.0).abs() < 1e-6);
        assert!((snap_timestamp(3.4, &kfs, SnapPolicy::After, false) - 4.0).abs() < 1e-6);
        assert!((snap_timestamp(3.4, &kfs, SnapPolicy::Nearest, false) - 4.0).abs() < 1e-6);
        assert!((snap_timestamp(2.4, &kfs, SnapPolicy::Nearest, false) - 2.0).abs() < 1e-6);
        assert!((snap_timestamp(3.4, &kfs, SnapPolicy::Opposing, false) - 2.0).abs() < 1e-6);
        assert!((snap_timestamp(3.4, &kfs, SnapPolicy::Opposing, true) - 4.0).abs() < 1e-6);

        // Sparse warning: requested [3.5, 4.5] (1.0s), snapped start is 2.0 -> 2.5s (2.5x > 1.5x)
        let ratio = sparse_keyframe_inflation_ratio(3.5, 4.5, &kfs).unwrap();
        assert!(ratio > 2.4);
        assert!(sparse_keyframe_inflation_ratio(2.0, 4.0, &kfs).is_none());
    }

    #[test]
    fn invert_mode_complements_and_rejects_overlap() {
        let s1 = Segment::new(2.0, Some(4.0), "Cut Out 1", 0).unwrap();
        let s2 = Segment::new(7.0, Some(9.0), "Cut Out 2", 1).unwrap();
        let intervals = resolve_cut_intervals(&[s1.clone(), s2], Some(10.0), true).unwrap();
        assert_eq!(intervals.len(), 3);
        assert!((intervals[0].start - 0.0).abs() < 1e-6 && (intervals[0].end - 2.0).abs() < 1e-6);
        assert!((intervals[1].start - 4.0).abs() < 1e-6 && (intervals[1].end - 7.0).abs() < 1e-6);
        assert!((intervals[2].start - 9.0).abs() < 1e-6 && (intervals[2].end - 10.0).abs() < 1e-6);
        // Labels suppressed in invert mode per SPEC §6.2
        assert!(intervals.iter().all(|i| i.label.is_empty()));

        // Overlapping segments rejected
        let s_overlap = Segment::new(3.0, Some(5.0), "Overlap", 2).unwrap();
        assert!(matches!(
            resolve_cut_intervals(&[s1, s_overlap], Some(10.0), true),
            Err(CoreError::OverlappingSegmentsForInvert { .. })
        ));
    }

    #[test]
    fn unlimited_undo_redo_with_drag_coalescing_and_split() {
        let state = ProjectState::new("/tmp/video.mkv", Some(12.0));
        let seg_id = state.segments[0].id;
        let mut session = Session::new(state);

        // Simulate 20 drag frames coalesced into 1 undo step
        for i in 1..=20 {
            session
                .apply(
                    EditCommand::UpdateSegmentBounds {
                        id: seg_id,
                        start: (i as f64) * 0.1,
                        end: Some(10.0),
                    },
                    Some(format!("drag:{seg_id}")),
                )
                .unwrap();
        }
        assert_eq!(session.undo_depth(), 1);
        assert!((session.state().segments[0].start - 2.0).abs() < 1e-6);

        // Split at 6.0s -> 2 segments
        session
            .apply(EditCommand::SplitAt { time_sec: 6.0 }, None)
            .unwrap();
        assert_eq!(session.state().segments.len(), 2);
        assert_eq!(session.undo_depth(), 2);

        // Undo split -> back to 1 segment [2.0, 10.0]
        session.undo().unwrap();
        assert_eq!(session.state().segments.len(), 1);
        assert!((session.state().segments[0].start - 2.0).abs() < 1e-6);

        // Undo coalesced drag -> back to [0.0, 12.0]
        session.undo().unwrap();
        assert!((session.state().segments[0].start - 0.0).abs() < 1e-6);
        assert!((session.state().segments[0].end.unwrap() - 12.0).abs() < 1e-6);

        // Redo both
        session.redo().unwrap();
        session.redo().unwrap();
        assert_eq!(session.state().segments.len(), 2);
    }

    #[test]
    fn project_json_roundtrip_and_version_check() {
        let state = ProjectState::new("/media/clip.mp4", Some(30.5));
        let tmp =
            std::env::temp_dir().join(format!("bladecut-test-{}.bladecut.json", Uuid::new_v4()));
        state.save_to_file(&tmp).unwrap();
        let loaded = ProjectState::load_from_file(&tmp).unwrap();
        assert_eq!(state, loaded);

        // Unsupported version rejected
        let mut bad = loaded;
        bad.schema_version = 999;
        bad.save_to_file(&tmp).unwrap();
        assert!(matches!(
            ProjectState::load_from_file(&tmp),
            Err(CoreError::UnsupportedSchemaVersion { found: 999, .. })
        ));
        let _ = std::fs::remove_file(&tmp);
    }

    #[test]
    fn filename_template_sanitizes_truncates_and_blocks_inplace_overwrite() {
        let input = Path::new("/tmp/my_clip.mp4");
        let out_dir = Path::new("/tmp");
        let iv = CutInterval {
            source_segment_index: Some(0),
            start: 1.5,
            end: 5.25,
            label: "Intro: Scene <1>/final?".to_string(),
            tags: Default::default(),
        };
        let paths = render_batch_output_paths(
            DEFAULT_FILENAME_TEMPLATE,
            input,
            out_dir,
            ".mp4",
            std::slice::from_ref(&iv),
            1,
        )
        .unwrap();
        let fname = paths[0].file_name().unwrap().to_string_lossy();
        assert!(!fname.contains(':'));
        assert!(!fname.contains('/'));
        assert!(!fname.contains('<'));
        assert!(fname.ends_with(".mp4"));
        assert!(fname.contains("00.00.01.500"));

        // Blocking in-place overwrite
        assert!(matches!(
            render_batch_output_paths("{FILENAME}{EXT}", input, out_dir, ".mp4", &[iv], 1),
            Err(CoreError::OutputMatchesInput { .. })
        ));

        // Middle UTF-8 truncation preserves multibyte chars & extension
        let long_name = format!("{}ação_final_seg01.mkv", "é".repeat(200));
        let trunc = middle_truncate_utf8(&long_name, ".mkv", 250);
        assert!(trunc.len() <= 250);
        assert!(trunc.ends_with("seg01.mkv"));
        assert!(trunc.contains('…'));
    }
}
