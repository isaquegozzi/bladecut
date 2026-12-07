use thiserror::Error;

/// Domain-level errors produced by `bladecut-core`.
#[derive(Debug, Error)]
pub enum CoreError {
    #[error("invalid segment bounds: start ({start:.6}s) must be >= 0 and <= end ({end:.6}s)")]
    InvalidSegmentBounds { start: f64, end: f64 },

    #[error("segment {id} not found")]
    SegmentNotFound { id: uuid::Uuid },

    #[error(
        "invert mode requires non-overlapping segments (overlap between segment {first} and {second})"
    )]
    OverlappingSegmentsForInvert { first: usize, second: usize },

    #[error("media duration is missing or non-positive; operation requires finite duration")]
    MissingDuration,

    #[error("nothing to undo")]
    NothingToUndo,

    #[error("nothing to redo")]
    NothingToRedo,

    #[error("unsupported project schema version {found} (supported: {supported})")]
    UnsupportedSchemaVersion { found: u32, supported: u32 },

    #[error("invalid output filename: {reason}")]
    InvalidFilename { reason: String },

    #[error("output path '{path}' matches input file; refusing in-place overwrite")]
    OutputMatchesInput { path: String },

    #[error("duplicate output path '{path}' generated within export batch")]
    DuplicateOutputPath { path: String },

    #[error("project serialization error: {0}")]
    Serialization(#[from] serde_json::Error),

    #[error("project I/O error: {0}")]
    Io(#[from] std::io::Error),
}

pub type CoreResult<T> = Result<T, CoreError>;
