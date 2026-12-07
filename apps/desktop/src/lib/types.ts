export interface Rational {
  num: number;
  den: number;
}

export type StreamType = "video" | "audio" | "subtitle" | "data" | "attachment" | "unknown";

export interface StreamDisposition {
  default: boolean;
  forced: boolean;
  attached_pic: boolean;
  hearing_impaired: boolean;
  visual_impaired: boolean;
}

export interface StreamInfo {
  index: number;
  codec_type: StreamType;
  codec_name: string;
  codec_tag_string: string | null;
  profile: string | null;
  level: number | null;
  time_base: Rational;
  start_time: number | null;
  duration: number | null;
  bit_rate: number | null;
  width: number | null;
  height: number | null;
  pix_fmt: string | null;
  avg_frame_rate: Rational | null;
  r_frame_rate: Rational | null;
  has_b_frames: number;
  rotation_cw_deg: number;
  is_vfr: boolean;
  sample_fmt: string | null;
  sample_rate: number | null;
  channels: number | null;
  channel_layout: string | null;
  disposition: StreamDisposition;
  tags: Record<string, string>;
}

export interface ChapterInfo {
  id: number;
  start_sec: number;
  end_sec: number;
  title: string;
}

export interface KeyframeEntry {
  pts_sec: number;
  pts: number;
  dts: number;
  byte_offset: number;
  frame_index: number | null;
  is_closed_gop: boolean | null;
}

export interface MediaInfo {
  path: string;
  format_name: string;
  canonical_muxer: string;
  duration_sec: number | null;
  start_time_sec: number | null;
  bit_rate: number | null;
  size_bytes: number;
  streams: StreamInfo[];
  chapters: ChapterInfo[];
  tags: Record<string, string>;
}

export type CutMode = "lossless" | "smart_cut";
export type SnapPolicy = "before" | "after" | "nearest" | "opposing" | "none";
export type ExportMode = "separate" | "merge" | "merge_and_separate" | "segments_to_chapters";
export type MetadataMode = "default" | "non_global" | "strip_all";

export interface Segment {
  id: string;
  start: number;
  end: number | null;
  label: string;
  color_index: number;
  selected: boolean;
  tags: Record<string, string>;
}

export interface StreamOverride {
  enabled: boolean;
  custom_title: string | null;
  language: string | null;
  disposition_override: string | null;
}

export interface ProjectState {
  schema_version: number;
  source_path: string;
  duration_sec: number | null;
  segments: Segment[];
  active_segment_id: string | null;
  stream_overrides: Record<number, StreamOverride>;
  rotation_cw_deg: number;
  cut_mode: CutMode;
  snap_policy: SnapPolicy;
  export_mode: ExportMode;
  invert_cut: boolean;
  preserve_chapters: boolean;
  metadata_mode: MetadataMode;
  filename_template: string;
}

export interface SessionSnapshot {
  state: ProjectState;
  can_undo: boolean;
  can_redo: boolean;
  undo_label: string | null;
  redo_label: string | null;
}

export interface PlayerStatus {
  loaded: boolean;
  playing: boolean;
  pts_sec: number;
  duration_sec: number;
  rate: number;
  volume: number;
  muted: boolean;
  frame_seq: number;
  width: number;
  height: number;
  rotation_cw_deg: number;
  hw_backend: string;
  active_audio_stream: number | null;
}

export interface OpenMediaResponse {
  media: MediaInfo;
  keyframes: KeyframeEntry[];
  session: SessionSnapshot;
  player: PlayerStatus;
}

export interface WaveformPeak {
  min: number;
  max: number;
  rms: number;
}

export interface WaveformData {
  sample_rate: number;
  duration_sec: number;
  samples_per_bin: number;
  peaks: WaveformPeak[];
  overview: WaveformPeak[];
}

export interface ThumbnailDto {
  timestamp_sec: number;
  width: number;
  height: number;
  data_url: string;
}

export interface DetectedInterval {
  start_sec: number;
  end_sec: number;
  label: string;
}

export interface ExportPlanPreview {
  output_paths: string[];
  segment_count: number;
  mode: CutMode;
  export_mode: ExportMode;
  estimated_seconds: number;
  warnings: string[];
}

export interface VerificationReport {
  valid: boolean;
  duration_sec: number | null;
  stream_count: number;
  video_codec: string | null;
  rotation_cw_deg: number;
  min_dts_sec: number | null;
  has_negative_dts: boolean;
  audio_video_duration_delta_sec: number | null;
  size_bytes: number;
  notes: string[];
}

export interface ExportReport {
  output_paths: string[];
  elapsed_ms: number;
  used_smart_cut: boolean;
  command_preview: string[];
  warnings: string[];
  verification: VerificationReport | null;
}

export interface MergeCompatibilityIssue {
  file_index: number;
  stream_index: number | null;
  field: string;
  expected: string;
  found: string;
}

export type EditCommand =
  | { type: "add_segment"; segment: Segment }
  | { type: "remove_segment"; id: string }
  | { type: "update_segment_bounds"; id: string; start: number; end: number | null }
  | { type: "split_at"; time_sec: number }
  | { type: "rename_segment"; id: string; label: string }
  | { type: "toggle_segment_selected"; id: string; selected: boolean }
  | { type: "reorder_segments"; ordered_ids: string[] }
  | { type: "replace_segments"; segments: Segment[] }
  | { type: "toggle_stream"; stream_index: number; enabled: boolean }
  | {
      type: "set_stream_metadata";
      stream_index: number;
      custom_title: string | null;
      language: string | null;
    }
  | { type: "set_rotation"; rotation_cw_deg: number }
  | { type: "set_cut_mode"; cut_mode: CutMode }
  | { type: "set_snap_policy"; snap_policy: SnapPolicy }
  | { type: "set_export_mode"; export_mode: ExportMode }
  | { type: "set_invert_cut"; invert_cut: boolean }
  | { type: "set_filename_template"; template: string };
