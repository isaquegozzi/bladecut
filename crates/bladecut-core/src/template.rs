use crate::error::{CoreError, CoreResult};
use crate::segment::CutInterval;
use crate::session::DEFAULT_FILENAME_TEMPLATE;
use crate::types::format_timecode;
use std::collections::HashSet;
use std::path::{Path, PathBuf};

const MAX_FILENAME_BYTES: usize = 250;
const MAX_LABEL_CHARS: usize = 100;

/// Context for rendering a single export segment filename from a template.
#[derive(Debug, Clone)]
pub struct TemplateContext<'a> {
    pub input_path: &'a Path,
    pub output_dir: &'a Path,
    pub output_ext: &'a str,
    pub interval: &'a CutInterval,
    pub segment_number_1based: usize,
    pub total_segments: usize,
    pub export_count: usize,
}

/// Renders and validates output paths for an entire export batch,
/// ensuring OS-safe sanitization, middle truncation, no duplicates, and no in-place input overwrite.
pub fn render_batch_output_paths(
    template: &str,
    input_path: &Path,
    output_dir: &Path,
    output_ext: &str,
    intervals: &[CutInterval],
    export_count: usize,
) -> CoreResult<Vec<PathBuf>> {
    let mut paths = Vec::with_capacity(intervals.len());
    let mut seen = HashSet::with_capacity(intervals.len());
    let canonical_input = std::fs::canonicalize(input_path).ok();

    for (i, interval) in intervals.iter().enumerate() {
        let ctx = TemplateContext {
            input_path,
            output_dir,
            output_ext,
            interval,
            segment_number_1based: i + 1,
            total_segments: intervals.len(),
            export_count,
        };
        let rendered = render_single_filename(template, &ctx)
            .or_else(|_| render_single_filename(DEFAULT_FILENAME_TEMPLATE, &ctx))?;
        let full = output_dir.join(&rendered);

        if full == input_path
            || canonical_input
                .as_ref()
                .is_some_and(|ci| std::fs::canonicalize(&full).ok().as_ref() == Some(ci))
        {
            return Err(CoreError::OutputMatchesInput {
                path: full.display().to_string(),
            });
        }

        let norm_key = full.to_string_lossy().to_lowercase();
        if !seen.insert(norm_key) {
            return Err(CoreError::DuplicateOutputPath {
                path: full.display().to_string(),
            });
        }

        paths.push(full);
    }

    Ok(paths)
}

pub fn render_single_filename(template: &str, ctx: &TemplateContext<'_>) -> CoreResult<String> {
    let stem = ctx
        .input_path
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| "output".to_string());

    let ext = if ctx.output_ext.starts_with('.') {
        ctx.output_ext.to_string()
    } else if ctx.output_ext.is_empty() {
        String::new()
    } else {
        format!(".{}", ctx.output_ext)
    };

    let digits = ctx.total_segments.max(1).to_string().len().max(2);
    let seg_num = format!("{:0width$}", ctx.segment_number_1based, width = digits);
    let clean_label = sanitize_field(&ctx.interval.label, MAX_LABEL_CHARS);
    let seg_suffix = if !clean_label.is_empty() {
        format!("-{clean_label}")
    } else if ctx.total_segments > 1 {
        format!("-seg{seg_num}")
    } else {
        String::new()
    };

    let cut_from = format_timecode(ctx.interval.start, true);
    let cut_to = format_timecode(ctx.interval.end, true);
    let cut_dur = format_timecode(ctx.interval.duration(), true);

    let raw = template
        .replace("{FILENAME}", &stem)
        .replace("{EXT}", &ext)
        .replace("{SEG_NUM}", &seg_num)
        .replace("{SEG_LABEL}", &clean_label)
        .replace("{SEG_SUFFIX}", &seg_suffix)
        .replace("{CUT_FROM}", &cut_from)
        .replace("{CUT_TO}", &cut_to)
        .replace("{CUT_DURATION}", &cut_dur)
        .replace("{EXPORT_COUNT}", &ctx.export_count.to_string());

    let sanitized = sanitize_filename_component(&raw);
    let truncated = middle_truncate_utf8(&sanitized, &ext, MAX_FILENAME_BYTES);
    validate_filename_component(&truncated)?;
    Ok(truncated)
}

pub fn sanitize_field(input: &str, max_chars: usize) -> String {
    let mut out = String::new();
    for ch in input.trim().chars().take(max_chars) {
        if ch.is_alphanumeric() || matches!(ch, ' ' | '.' | '_' | '-') {
            out.push(ch);
        } else {
            out.push('_');
        }
    }
    out.trim_matches([' ', '.']).to_string()
}

fn sanitize_filename_component(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        if ch.is_control() || matches!(ch, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*') {
            out.push('_');
        } else {
            out.push(ch);
        }
    }
    out.trim_end_matches([' ', '.']).to_string()
}

fn validate_filename_component(name: &str) -> CoreResult<()> {
    if name.is_empty() || name == "." || name == ".." {
        return Err(CoreError::InvalidFilename {
            reason: "filename is empty or reserved".to_string(),
        });
    }
    if name.ends_with(' ') || name.ends_with('.') {
        return Err(CoreError::InvalidFilename {
            reason: "filename ends with forbidden space or dot".to_string(),
        });
    }
    if name.len() > MAX_FILENAME_BYTES {
        return Err(CoreError::InvalidFilename {
            reason: format!("filename exceeds {MAX_FILENAME_BYTES} bytes"),
        });
    }
    Ok(())
}

/// Truncates the middle of a filename in UTF-8 bytes without splitting codepoints,
/// preserving the extension (if <= 10 bytes) and trailing discriminators.
pub fn middle_truncate_utf8(name: &str, ext: &str, max_bytes: usize) -> String {
    if name.len() <= max_bytes {
        return name.to_string();
    }

    let preserved_ext = if !ext.is_empty() && ext.len() <= 10 && name.ends_with(ext) {
        ext
    } else {
        ""
    };
    let stem = &name[..name.len() - preserved_ext.len()];
    let ellipsis = "…";
    let budget = max_bytes.saturating_sub(preserved_ext.len() + ellipsis.len());
    if budget < 2 {
        return format!("{ellipsis}{preserved_ext}");
    }

    let head_budget = budget / 2;
    let tail_budget = budget - head_budget;

    let mut head_end = 0;
    for (idx, ch) in stem.char_indices() {
        let next = idx + ch.len_utf8();
        if next <= head_budget {
            head_end = next;
        } else {
            break;
        }
    }

    let mut tail_start = stem.len();
    let mut acc = 0;
    for (idx, ch) in stem.char_indices().rev() {
        let len = ch.len_utf8();
        if acc + len <= tail_budget {
            acc += len;
            tail_start = idx;
        } else {
            break;
        }
    }

    format!(
        "{}{ellipsis}{}{preserved_ext}",
        &stem[..head_end],
        &stem[tail_start..]
    )
}
