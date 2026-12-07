use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Exact rational number (for timebases and NTSC fractional frame rates like 30000/1001).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Rational {
    pub num: i64,
    pub den: i64,
}

impl Rational {
    pub const fn new(num: i64, den: i64) -> Self {
        Self { num, den }
    }

    pub fn is_valid(&self) -> bool {
        self.den > 0 && self.num > 0
    }

    pub fn to_f64(&self) -> Option<f64> {
        if self.den == 0 {
            None
        } else {
            Some(self.num as f64 / self.den as f64)
        }
    }

    /// Converts a frame index to seconds using exact rational math.
    pub fn frame_to_sec(&self, frame_index: u64) -> Option<f64> {
        if self.num <= 0 || self.den <= 0 {
            return None;
        }
        Some((frame_index as f64) * (self.den as f64) / (self.num as f64))
    }

    /// Converts seconds to a frame index with epsilon stabilization against fractional-FPS drift.
    pub fn sec_to_frame(&self, sec: f64) -> Option<u64> {
        if self.num <= 0 || self.den <= 0 || !sec.is_finite() || sec < 0.0 {
            return None;
        }
        let exact = (sec + 1e-9) * (self.num as f64) / (self.den as f64);
        Some(exact.floor().max(0.0) as u64)
    }

    /// Returns duration of one frame in seconds when `self` represents FPS.
    pub fn frame_duration_sec(&self) -> Option<f64> {
        if self.num <= 0 || self.den <= 0 {
            return None;
        }
        Some(self.den as f64 / self.num as f64)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StreamType {
    Video,
    Audio,
    Subtitle,
    Data,
    Attachment,
    Unknown,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct StreamDisposition {
    pub default: bool,
    pub forced: bool,
    pub attached_pic: bool,
    pub hearing_impaired: bool,
    pub visual_impaired: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ColorInfo {
    pub primaries: Option<String>,
    pub transfer: Option<String>,
    pub space: Option<String>,
    pub range: Option<String>,
    pub chroma_location: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StreamInfo {
    pub index: usize,
    pub codec_type: StreamType,
    pub codec_name: String,
    pub codec_tag_string: Option<String>,
    pub profile: Option<String>,
    pub level: Option<i32>,
    pub time_base: Rational,
    pub start_time: Option<f64>,
    pub duration: Option<f64>,
    pub bit_rate: Option<u64>,

    // Video fields
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub pix_fmt: Option<String>,
    pub avg_frame_rate: Option<Rational>,
    pub r_frame_rate: Option<Rational>,
    pub sample_aspect_ratio: Option<String>,
    pub display_aspect_ratio: Option<String>,
    pub has_b_frames: u32,
    pub color: ColorInfo,
    /// Clockwise rotation degrees (0, 90, 180, 270) extracted from Display Matrix first, fallback tags.rotate.
    pub rotation_cw_deg: u16,
    pub is_vfr: bool,

    // Audio fields
    pub sample_fmt: Option<String>,
    pub sample_rate: Option<u32>,
    pub channels: Option<u32>,
    pub channel_layout: Option<String>,

    pub disposition: StreamDisposition,
    pub tags: BTreeMap<String, String>,
}

impl StreamInfo {
    /// Clean-room invariant: attached_pic (cover art) is NEVER treated as a real video stream.
    pub fn is_real_video(&self) -> bool {
        self.codec_type == StreamType::Video && !self.disposition.attached_pic
    }

    /// True if this stream should be enabled by default according to SPEC §5.2.
    pub fn default_enabled(&self) -> bool {
        match self.codec_type {
            StreamType::Video | StreamType::Audio | StreamType::Attachment => true,
            StreamType::Subtitle => self.codec_name != "dvb_teletext",
            StreamType::Data => {
                self.codec_name == "bin_data" && self.codec_tag_string.as_deref() == Some("gpmd")
            }
            StreamType::Unknown => false,
        }
    }

    /// Returns true if this is a bitmap subtitle codec that cannot be converted to text (`mov_text`/`srt`).
    pub fn is_bitmap_subtitle(&self) -> bool {
        self.codec_type == StreamType::Subtitle
            && matches!(
                self.codec_name.as_str(),
                "hdmv_pgs_subtitle" | "dvb_subtitle" | "dvd_subtitle" | "xsub"
            )
    }

    /// Returns true if this stream's audio channel layout uses a non-standard UNSD/positional description
    /// that causes `libswresample` to abort unless cleared with `channelmap`.
    pub fn has_nonstandard_channel_layout(&self) -> bool {
        if let Some(layout) = &self.channel_layout {
            layout.contains(" channels (")
        } else {
            false
        }
    }

    /// Best-effort effective frame rate for real video streams.
    pub fn effective_fps(&self) -> Option<Rational> {
        if !self.is_real_video() {
            return None;
        }
        self.avg_frame_rate
            .filter(Rational::is_valid)
            .or_else(|| self.r_frame_rate.filter(Rational::is_valid))
    }

    pub fn language(&self) -> Option<&str> {
        self.tags.get("language").map(String::as_str)
    }

    pub fn title(&self) -> Option<&str> {
        self.tags
            .get("title")
            .or_else(|| self.tags.get("handler_name"))
            .map(String::as_str)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ChapterInfo {
    pub id: i64,
    pub start_sec: f64,
    pub end_sec: f64,
    pub title: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct KeyframeEntry {
    pub pts_sec: f64,
    pub pts: i64,
    pub dts: i64,
    pub byte_offset: i64,
    pub frame_index: Option<u64>,
    /// `Some(true)` for closed IDR, `Some(false)` for Open-GOP CRA/BLA/Recovery-Point, `None` if unknown.
    pub is_closed_gop: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MediaInfo {
    pub path: String,
    pub format_name: String,
    /// Disambiguated canonical FFmpeg output muxer (e.g., `mp4`, `mov`, `ipod`, `matroska`, `webm`, `mpegts`, `adts`).
    pub canonical_muxer: String,
    pub duration_sec: Option<f64>,
    pub start_time_sec: Option<f64>,
    pub bit_rate: Option<u64>,
    pub size_bytes: u64,
    pub streams: Vec<StreamInfo>,
    pub chapters: Vec<ChapterInfo>,
    pub tags: BTreeMap<String, String>,
}

impl MediaInfo {
    pub fn real_video_streams(&self) -> Vec<&StreamInfo> {
        self.streams.iter().filter(|s| s.is_real_video()).collect()
    }

    pub fn primary_video_stream(&self) -> Option<&StreamInfo> {
        self.streams.iter().find(|s| s.is_real_video())
    }

    pub fn primary_audio_stream(&self) -> Option<&StreamInfo> {
        self.streams
            .iter()
            .find(|s| s.codec_type == StreamType::Audio)
    }

    pub fn is_audio_only(&self) -> bool {
        self.primary_video_stream().is_none() && self.primary_audio_stream().is_some()
    }

    pub fn has_attached_pic(&self) -> bool {
        self.streams.iter().any(|s| s.disposition.attached_pic)
    }

    pub fn display_rotation_cw(&self) -> u16 {
        self.primary_video_stream()
            .map(|s| s.rotation_cw_deg)
            .unwrap_or(0)
    }

    pub fn has_video_b_frames(&self) -> bool {
        self.streams
            .iter()
            .any(|s| s.is_real_video() && s.has_b_frames > 0)
    }

    pub fn is_matroska_or_webm(&self) -> bool {
        matches!(self.canonical_muxer.as_str(), "matroska" | "webm")
            || self.format_name.contains("matroska")
            || self.format_name.contains("webm")
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CutMode {
    #[default]
    Lossless,
    SmartCut,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SnapPolicy {
    #[default]
    Before,
    After,
    Nearest,
    Opposing,
    None,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExportMode {
    #[default]
    Separate,
    Merge,
    MergeAndSeparate,
    SegmentsToChapters,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AvoidNegativeTs {
    #[default]
    MakeZero,
    MakeNonNegative,
    Auto,
    Disabled,
}

impl AvoidNegativeTs {
    pub fn as_ffmpeg_arg(self) -> &'static str {
        match self {
            Self::MakeZero => "make_zero",
            Self::MakeNonNegative => "make_non_negative",
            Self::Auto => "auto",
            Self::Disabled => "disabled",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MetadataMode {
    #[default]
    Default,
    NonGlobal,
    StripAll,
}

/// Formats seconds as studio SMPTE-style millisecond timecode `HH:MM:SS.mmm` (or `.` separator for filenames).
pub fn format_timecode(seconds: f64, filename_safe: bool) -> String {
    let clamped = if seconds.is_finite() && seconds > 0.0 {
        seconds
    } else {
        0.0
    };
    let total_ms = (clamped * 1000.0).round() as u64;
    let ms = total_ms % 1000;
    let total_sec = total_ms / 1000;
    let s = total_sec % 60;
    let total_min = total_sec / 60;
    let m = total_min % 60;
    let h = total_min / 60;
    let sep = if filename_safe { '.' } else { ':' };
    format!("{h:02}{sep}{m:02}{sep}{s:02}.{ms:03}")
}
