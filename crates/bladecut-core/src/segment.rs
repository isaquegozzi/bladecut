use crate::error::{CoreError, CoreResult};
use crate::types::{KeyframeEntry, SnapPolicy};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use uuid::Uuid;

/// A timeline segment or point marker (when `end` is `None`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Segment {
    pub id: Uuid,
    pub start: f64,
    /// `None` denotes a zero-length point marker (used for split boundaries or chapters).
    pub end: Option<f64>,
    pub label: String,
    pub color_index: u8,
    pub selected: bool,
    pub tags: BTreeMap<String, String>,
}

impl Segment {
    pub fn new(
        start: f64,
        end: Option<f64>,
        label: impl Into<String>,
        color_index: u8,
    ) -> CoreResult<Self> {
        if !start.is_finite() {
            return Err(CoreError::InvalidSegmentBounds {
                start,
                end: end.unwrap_or(start),
            });
        }
        let start = start.max(0.0);
        if let Some(e) = end
            && (!e.is_finite() || e < start)
        {
            return Err(CoreError::InvalidSegmentBounds { start, end: e });
        }
        Ok(Self {
            id: Uuid::new_v4(),
            start,
            end,
            label: label.into(),
            color_index,
            selected: true,
            tags: BTreeMap::new(),
        })
    }

    pub fn is_marker(&self) -> bool {
        match self.end {
            None => true,
            Some(e) => e <= self.start,
        }
    }

    pub fn duration(&self) -> f64 {
        match self.end {
            Some(e) if e > self.start => e - self.start,
            _ => 0.0,
        }
    }
}

/// Concrete export interval `[start, end]` resolved after inclusion/exclusion (invert) mode.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CutInterval {
    pub source_segment_index: Option<usize>,
    pub start: f64,
    pub end: f64,
    pub label: String,
    pub tags: BTreeMap<String, String>,
}

impl CutInterval {
    pub fn duration(&self) -> f64 {
        (self.end - self.start).max(0.0)
    }
}

/// Resolves selected segments into concrete `[start, end]` export intervals.
///
/// - When `invert_mode == false` (keep selected segments): emits every selected non-marker segment clamped to `[0, duration]`.
/// - When `invert_mode == true` (discard selected segments / keep complements):
///   enforces non-overlapping segments, treats markers (`end == None`) as zero-length split points,
///   suppresses segment labels (SPEC §6.2), and discards zero-length intervals (`end <= start`).
pub fn resolve_cut_intervals(
    segments: &[Segment],
    duration: Option<f64>,
    invert_mode: bool,
) -> CoreResult<Vec<CutInterval>> {
    let selected: Vec<(usize, &Segment)> = segments
        .iter()
        .enumerate()
        .filter(|(_, s)| s.selected)
        .collect();

    if !invert_mode {
        let mut out = Vec::new();
        for (idx, seg) in selected {
            let Some(raw_end) = seg.end else {
                continue;
            };
            let clamped_start = seg.start.max(0.0);
            let clamped_end = match duration {
                Some(d) if d.is_finite() && d > 0.0 => raw_end.min(d),
                _ => raw_end,
            };
            if clamped_end > clamped_start + 1e-6 {
                out.push(CutInterval {
                    source_segment_index: Some(idx),
                    start: clamped_start,
                    end: clamped_end,
                    label: seg.label.clone(),
                    tags: seg.tags.clone(),
                });
            }
        }
        return Ok(out);
    }

    let total_dur = match duration {
        Some(d) if d.is_finite() && d > 0.0 => d,
        _ => return Err(CoreError::MissingDuration),
    };

    if selected.is_empty() {
        return Ok(vec![CutInterval {
            source_segment_index: None,
            start: 0.0,
            end: total_dur,
            label: String::new(),
            tags: BTreeMap::new(),
        }]);
    }

    let mut sorted: Vec<(usize, f64, f64)> = selected
        .iter()
        .map(|(orig_idx, s)| {
            let start = s.start.clamp(0.0, total_dur);
            let end = s.end.map_or(start, |e| e.clamp(start, total_dur));
            (*orig_idx, start, end)
        })
        .collect();
    sorted.sort_by(|a, b| a.1.total_cmp(&b.1).then_with(|| a.2.total_cmp(&b.2)));

    // Enforce non-overlapping invariant (SPEC §6.2).
    for pair in sorted.windows(2) {
        let (idx_a, _, end_a) = pair[0];
        let (idx_b, start_b, _) = pair[1];
        if start_b + 1e-6 < end_a {
            return Err(CoreError::OverlappingSegmentsForInvert {
                first: idx_a,
                second: idx_b,
            });
        }
    }

    let mut out = Vec::new();
    let mut cursor = 0.0_f64;
    for (_, s_start, s_end) in sorted {
        if s_start > cursor + 1e-6 {
            out.push(CutInterval {
                source_segment_index: None,
                start: cursor,
                end: s_start,
                label: String::new(),
                tags: BTreeMap::new(),
            });
        }
        cursor = cursor.max(s_end);
    }
    if total_dur > cursor + 1e-6 {
        out.push(CutInterval {
            source_segment_index: None,
            start: cursor,
            end: total_dur,
            label: String::new(),
            tags: BTreeMap::new(),
        });
    }

    Ok(out)
}

/// Snaps a single timestamp to a sorted keyframe list according to `SnapPolicy`.
pub fn snap_timestamp(
    ts: f64,
    keyframes: &[KeyframeEntry],
    policy: SnapPolicy,
    is_end: bool,
) -> f64 {
    if keyframes.is_empty() || policy == SnapPolicy::None {
        return ts;
    }

    let effective_policy = match policy {
        SnapPolicy::Opposing => {
            if is_end {
                SnapPolicy::After
            } else {
                SnapPolicy::Before
            }
        }
        other => other,
    };

    // Binary search for first keyframe with pts_sec >= ts.
    let pos = keyframes.partition_point(|kf| kf.pts_sec < ts - 1e-6);

    match effective_policy {
        SnapPolicy::Before => {
            if let Some(kf) = keyframes.get(pos)
                && (kf.pts_sec - ts).abs() <= 1e-6
            {
                return kf.pts_sec;
            }
            if pos > 0 {
                keyframes[pos - 1].pts_sec
            } else {
                keyframes[0].pts_sec
            }
        }
        SnapPolicy::After => {
            if let Some(kf) = keyframes.get(pos) {
                kf.pts_sec
            } else {
                keyframes[keyframes.len() - 1].pts_sec
            }
        }
        SnapPolicy::Nearest => {
            let before = if pos > 0 {
                keyframes.get(pos - 1)
            } else {
                None
            };
            let after = keyframes.get(pos);
            match (before, after) {
                (Some(b), Some(a)) => {
                    if (ts - b.pts_sec).abs() <= (a.pts_sec - ts).abs() {
                        b.pts_sec
                    } else {
                        a.pts_sec
                    }
                }
                (Some(b), None) => b.pts_sec,
                (None, Some(a)) => a.pts_sec,
                (None, None) => ts,
            }
        }
        SnapPolicy::None | SnapPolicy::Opposing => ts,
    }
}

/// Returns a warning if sparse keyframes will inflate a lossless cut by more than 1.5× (SPEC §3.1).
pub fn sparse_keyframe_inflation_ratio(
    cut_start: f64,
    cut_end: f64,
    keyframes: &[KeyframeEntry],
) -> Option<f64> {
    let requested_dur = cut_end - cut_start;
    if requested_dur <= 1e-6 || keyframes.is_empty() {
        return None;
    }
    let snapped_start = snap_timestamp(cut_start, keyframes, SnapPolicy::Before, false);
    let actual_dur = cut_end - snapped_start;
    let ratio = actual_dur / requested_dur;
    if ratio > 1.5 { Some(ratio) } else { None }
}
