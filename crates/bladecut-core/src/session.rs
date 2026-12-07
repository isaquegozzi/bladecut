use crate::error::{CoreError, CoreResult};
use crate::segment::Segment;
use crate::types::{CutMode, ExportMode, MetadataMode, SnapPolicy};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::Path;
use uuid::Uuid;

pub const PROJECT_SCHEMA_VERSION: u32 = 1;
pub const DEFAULT_FILENAME_TEMPLATE: &str = "{FILENAME}-{CUT_FROM}-{CUT_TO}{SEG_SUFFIX}{EXT}";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StreamOverride {
    pub enabled: bool,
    pub custom_title: Option<String>,
    pub language: Option<String>,
    pub disposition_override: Option<String>,
}

impl Default for StreamOverride {
    fn default() -> Self {
        Self {
            enabled: true,
            custom_title: None,
            language: None,
            disposition_override: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProjectState {
    pub schema_version: u32,
    pub source_path: String,
    pub duration_sec: Option<f64>,
    pub segments: Vec<Segment>,
    pub active_segment_id: Option<Uuid>,
    pub stream_overrides: BTreeMap<usize, StreamOverride>,
    pub rotation_cw_deg: u16,
    pub cut_mode: CutMode,
    pub snap_policy: SnapPolicy,
    pub export_mode: ExportMode,
    pub invert_cut: bool,
    pub preserve_chapters: bool,
    pub metadata_mode: MetadataMode,
    pub filename_template: String,
}

impl ProjectState {
    pub fn new(source_path: impl Into<String>, duration_sec: Option<f64>) -> Self {
        let mut segments = Vec::new();
        let mut active_segment_id = None;
        if let Some(dur) = duration_sec
            && dur.is_finite()
            && dur > 0.0
            && let Ok(initial) = Segment::new(0.0, Some(dur), "Segment 1", 0)
        {
            active_segment_id = Some(initial.id);
            segments.push(initial);
        }
        Self {
            schema_version: PROJECT_SCHEMA_VERSION,
            source_path: source_path.into(),
            duration_sec,
            segments,
            active_segment_id,
            stream_overrides: BTreeMap::new(),
            rotation_cw_deg: 0,
            cut_mode: CutMode::Lossless,
            snap_policy: SnapPolicy::Before,
            export_mode: ExportMode::Separate,
            invert_cut: false,
            preserve_chapters: true,
            metadata_mode: MetadataMode::Default,
            filename_template: DEFAULT_FILENAME_TEMPLATE.to_string(),
        }
    }

    pub fn save_to_file(&self, path: &Path) -> CoreResult<()> {
        let json = serde_json::to_string_pretty(self)?;
        std::fs::write(path, json)?;
        Ok(())
    }

    pub fn load_from_file(path: &Path) -> CoreResult<Self> {
        let raw = std::fs::read_to_string(path)?;
        let parsed: Self = serde_json::from_str(&raw)?;
        if parsed.schema_version != PROJECT_SCHEMA_VERSION {
            return Err(CoreError::UnsupportedSchemaVersion {
                found: parsed.schema_version,
                supported: PROJECT_SCHEMA_VERSION,
            });
        }
        Ok(parsed)
    }
}

/// Reversible edit commands for the unlimited Undo/Redo engine.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum EditCommand {
    AddSegment {
        segment: Segment,
    },
    RemoveSegment {
        id: Uuid,
    },
    UpdateSegmentBounds {
        id: Uuid,
        start: f64,
        end: Option<f64>,
    },
    SplitAt {
        time_sec: f64,
    },
    RenameSegment {
        id: Uuid,
        label: String,
    },
    ToggleSegmentSelected {
        id: Uuid,
        selected: bool,
    },
    ReorderSegments {
        ordered_ids: Vec<Uuid>,
    },
    ReplaceSegments {
        segments: Vec<Segment>,
    },
    ToggleStream {
        stream_index: usize,
        enabled: bool,
    },
    SetStreamMetadata {
        stream_index: usize,
        custom_title: Option<String>,
        language: Option<String>,
    },
    SetRotation {
        rotation_cw_deg: u16,
    },
    SetCutMode {
        cut_mode: CutMode,
    },
    SetSnapPolicy {
        snap_policy: SnapPolicy,
    },
    SetExportMode {
        export_mode: ExportMode,
    },
    SetInvertCut {
        invert_cut: bool,
    },
    SetFilenameTemplate {
        template: String,
    },
}

#[derive(Debug, Clone)]
struct HistoryEntry {
    label: String,
    coalesce_key: Option<String>,
    before: ProjectState,
    after: ProjectState,
}

/// Manages the live project state with unlimited undo/redo and gesture coalescing.
#[derive(Debug, Clone)]
pub struct Session {
    state: ProjectState,
    undo_stack: Vec<HistoryEntry>,
    redo_stack: Vec<HistoryEntry>,
}

impl Session {
    pub fn new(state: ProjectState) -> Self {
        Self {
            state,
            undo_stack: Vec::new(),
            redo_stack: Vec::new(),
        }
    }

    pub fn state(&self) -> &ProjectState {
        &self.state
    }

    pub fn can_undo(&self) -> bool {
        !self.undo_stack.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo_stack.is_empty()
    }

    pub fn undo_depth(&self) -> usize {
        self.undo_stack.len()
    }

    pub fn redo_depth(&self) -> usize {
        self.redo_stack.len()
    }

    pub fn next_undo_label(&self) -> Option<&str> {
        self.undo_stack.last().map(|e| e.label.as_str())
    }

    pub fn next_redo_label(&self) -> Option<&str> {
        self.redo_stack.last().map(|e| e.label.as_str())
    }

    /// Applies a command, recording an undo entry.
    ///
    /// If `coalesce_key` matches the top undo entry (e.g., `"drag_seg:<uuid>"`),
    /// the top entry's `after` state is updated in place so dragging a timeline handle
    /// creates a single clean undo step instead of hundreds.
    pub fn apply(&mut self, cmd: EditCommand, coalesce_key: Option<String>) -> CoreResult<()> {
        let before = self.state.clone();
        let (mut next, label) = apply_to_state(&self.state, cmd)?;
        // Keep active_segment_id valid
        if let Some(active) = next.active_segment_id
            && !next.segments.iter().any(|s| s.id == active)
        {
            next.active_segment_id = next.segments.first().map(|s| s.id);
        }

        if next == before {
            return Ok(());
        }

        self.redo_stack.clear();
        if let (Some(key), Some(top)) = (coalesce_key.as_ref(), self.undo_stack.last_mut())
            && top.coalesce_key.as_deref() == Some(key.as_str())
        {
            top.after = next.clone();
            self.state = next;
            return Ok(());
        }

        self.undo_stack.push(HistoryEntry {
            label,
            coalesce_key,
            before,
            after: next.clone(),
        });
        self.state = next;
        Ok(())
    }

    pub fn undo(&mut self) -> CoreResult<()> {
        let entry = self.undo_stack.pop().ok_or(CoreError::NothingToUndo)?;
        self.state = entry.before.clone();
        self.redo_stack.push(entry);
        Ok(())
    }

    pub fn redo(&mut self) -> CoreResult<()> {
        let entry = self.redo_stack.pop().ok_or(CoreError::NothingToRedo)?;
        self.state = entry.after.clone();
        self.undo_stack.push(entry);
        Ok(())
    }

    pub fn set_active_segment(&mut self, id: Option<Uuid>) {
        if let Some(target) = id {
            if self.state.segments.iter().any(|s| s.id == target) {
                self.state.active_segment_id = Some(target);
            }
        } else {
            self.state.active_segment_id = None;
        }
    }
}

fn apply_to_state(state: &ProjectState, cmd: EditCommand) -> CoreResult<(ProjectState, String)> {
    let mut next = state.clone();
    let label = match cmd {
        EditCommand::AddSegment { segment } => {
            next.active_segment_id = Some(segment.id);
            next.segments.push(segment);
            "Add segment".to_string()
        }
        EditCommand::RemoveSegment { id } => {
            let orig_len = next.segments.len();
            next.segments.retain(|s| s.id != id);
            if next.segments.len() == orig_len {
                return Err(CoreError::SegmentNotFound { id });
            }
            "Remove segment".to_string()
        }
        EditCommand::UpdateSegmentBounds { id, start, end } => {
            if !start.is_finite() {
                return Err(CoreError::InvalidSegmentBounds {
                    start,
                    end: end.unwrap_or(start),
                });
            }
            let clamped_start = start.max(0.0);
            if let Some(e) = end
                && (!e.is_finite() || e < clamped_start)
            {
                return Err(CoreError::InvalidSegmentBounds {
                    start: clamped_start,
                    end: e,
                });
            }
            let seg = next
                .segments
                .iter_mut()
                .find(|s| s.id == id)
                .ok_or(CoreError::SegmentNotFound { id })?;
            seg.start = clamped_start;
            seg.end = end;
            "Adjust segment bounds".to_string()
        }
        EditCommand::SplitAt { time_sec } => {
            let idx = next.segments.iter().position(|s| {
                s.end
                    .is_some_and(|e| time_sec > s.start + 1e-4 && time_sec < e - 1e-4)
            });
            if let Some(pos) = idx {
                let target = next.segments[pos].clone();
                if let Some(orig_end) = target.end {
                    let right_color = (target.color_index + 1) % 6;
                    let right_label = format!("Segment {}", next.segments.len() + 1);
                    let right = Segment::new(time_sec, Some(orig_end), right_label, right_color)?;
                    let right_id = right.id;
                    next.segments[pos].end = Some(time_sec);
                    next.segments.insert(pos + 1, right);
                    next.active_segment_id = Some(right_id);
                }
            }
            "Split segment".to_string()
        }
        EditCommand::RenameSegment { id, label } => {
            let seg = next
                .segments
                .iter_mut()
                .find(|s| s.id == id)
                .ok_or(CoreError::SegmentNotFound { id })?;
            seg.label = label;
            "Rename segment".to_string()
        }
        EditCommand::ToggleSegmentSelected { id, selected } => {
            let seg = next
                .segments
                .iter_mut()
                .find(|s| s.id == id)
                .ok_or(CoreError::SegmentNotFound { id })?;
            seg.selected = selected;
            "Toggle segment selection".to_string()
        }
        EditCommand::ReorderSegments { ordered_ids } => {
            let mut reordered = Vec::with_capacity(next.segments.len());
            for id in ordered_ids {
                if !reordered.iter().any(|r: &Segment| r.id == id)
                    && let Some(seg) = next.segments.iter().find(|s| s.id == id).cloned()
                {
                    reordered.push(seg);
                }
            }
            for seg in &next.segments {
                if !reordered.iter().any(|r| r.id == seg.id) {
                    reordered.push(seg.clone());
                }
            }
            next.segments = reordered;
            "Reorder segments".to_string()
        }
        EditCommand::ReplaceSegments { segments } => {
            next.active_segment_id = segments.first().map(|s| s.id);
            next.segments = segments;
            "Replace segments".to_string()
        }
        EditCommand::ToggleStream {
            stream_index,
            enabled,
        } => {
            next.stream_overrides
                .entry(stream_index)
                .or_default()
                .enabled = enabled;
            "Toggle stream".to_string()
        }
        EditCommand::SetStreamMetadata {
            stream_index,
            custom_title,
            language,
        } => {
            let entry = next.stream_overrides.entry(stream_index).or_default();
            entry.custom_title = custom_title;
            entry.language = language;
            "Edit stream metadata".to_string()
        }
        EditCommand::SetRotation { rotation_cw_deg } => {
            next.rotation_cw_deg = (rotation_cw_deg / 90 * 90) % 360;
            "Rotate video".to_string()
        }
        EditCommand::SetCutMode { cut_mode } => {
            next.cut_mode = cut_mode;
            "Change cut mode".to_string()
        }
        EditCommand::SetSnapPolicy { snap_policy } => {
            next.snap_policy = snap_policy;
            "Change keyframe snap policy".to_string()
        }
        EditCommand::SetExportMode { export_mode } => {
            next.export_mode = export_mode;
            "Change export mode".to_string()
        }
        EditCommand::SetInvertCut { invert_cut } => {
            next.invert_cut = invert_cut;
            "Toggle invert cut mode".to_string()
        }
        EditCommand::SetFilenameTemplate { template } => {
            next.filename_template = template;
            "Update filename template".to_string()
        }
    };
    Ok((next, label))
}
