use bladecut_core::CoreError;
use std::path::PathBuf;
use thiserror::Error;

/// Structured, panic-free errors returned by `bladecut-media`.
#[derive(Debug, Error)]
pub enum MediaError {
    #[error("file not found: {path}")]
    FileNotFound { path: PathBuf },

    #[error("file is not readable: {path} ({reason})")]
    NotReadable { path: PathBuf, reason: String },

    #[error("media file is corrupted or unreadable ({path}): {detail}")]
    CorruptedOrUnreadable { path: PathBuf, detail: String },

    #[error("no video stream found in media")]
    NoVideoStream,

    #[error("no audio stream found in media")]
    NoAudioStream,

    #[error("invalid cut range: from={from:.6}s, to={to:.6}s")]
    InvalidCutRange { from: f64, to: f64 },

    #[error("output path '{path}' equals input path; refusing in-place overwrite")]
    OutputMatchesInput { path: PathBuf },

    #[error("output file already exists and overwrite is disabled: {path}")]
    OverwriteRefused { path: PathBuf },

    #[error("smart cut not supported for this stream: {reason}")]
    SmartCutUnsupported { reason: String },

    #[error("streams are incompatible for lossless merge: {reasons}")]
    IncompatibleMerge { reasons: String },

    #[error("ffmpeg exited with status {code:?}: {stderr}")]
    FfmpegFailed { code: Option<i32>, stderr: String },

    #[error("post-export verification failed: {reason}")]
    VerificationFailed { reason: String },

    #[error("operation cancelled by user")]
    Cancelled,

    #[error("FFmpeg native library error: {0}")]
    FfmpegLib(#[from] ffmpeg_next::Error),

    #[error("audio device error: {0}")]
    AudioDevice(String),

    #[error("core error: {0}")]
    Core(#[from] CoreError),

    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
}

pub type MediaResult<T> = Result<T, MediaError>;
