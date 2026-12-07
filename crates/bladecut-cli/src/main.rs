use bladecut_core::{AvoidNegativeTs, MetadataMode, SnapPolicy, format_timecode};
use bladecut_media::{
    CutRequest, ExtractTracksRequest, MergeRequest, SilenceSplitMode, SmartCutRequest,
    detect_scene_changes, detect_silence, export_lossless_cut, export_merge, export_smart_cut,
    extract_tracks, index_keyframes, init_media, probe_media,
};
use clap::{Parser, Subcommand, ValueEnum};
use std::path::PathBuf;
use std::process::ExitCode;

#[derive(Parser, Debug)]
#[command(
    name = "bladecut",
    version,
    about = "BladeCut — Surgical native Rust lossless video/audio cutter, Smart Cut, and track extractor"
)]
struct Cli {
    #[command(subcommand)]
    command: Commands,
}

#[derive(Debug, Clone, Copy, ValueEnum)]
enum CliSnapPolicy {
    Before,
    After,
    Nearest,
    Opposing,
    None,
}

impl From<CliSnapPolicy> for SnapPolicy {
    fn from(v: CliSnapPolicy) -> Self {
        match v {
            CliSnapPolicy::Before => SnapPolicy::Before,
            CliSnapPolicy::After => SnapPolicy::After,
            CliSnapPolicy::Nearest => SnapPolicy::Nearest,
            CliSnapPolicy::Opposing => SnapPolicy::Opposing,
            CliSnapPolicy::None => SnapPolicy::None,
        }
    }
}

#[derive(Subcommand, Debug)]
enum Commands {
    /// Probe container, streams, rotation Display Matrix, chapters, and optional keyframe index.
    Probe {
        input: PathBuf,
        #[arg(long)]
        json: bool,
        #[arg(long)]
        keyframes: bool,
    },

    /// Perform an instant lossless stream-copy cut.
    Cut {
        input: PathBuf,
        #[arg(long)]
        from: f64,
        #[arg(long)]
        to: f64,
        #[arg(short, long)]
        output: PathBuf,
        #[arg(long, value_enum, default_value = "before")]
        snap: CliSnapPolicy,
        /// Comma-separated stream indices to keep (e.g. 0,1,3).
        #[arg(long, value_delimiter = ',')]
        streams: Option<Vec<usize>>,
        /// Clockwise rotation override in degrees (0, 90, 180, 270).
        #[arg(long)]
        rotate: Option<u16>,
        /// Skip post-export verification pass.
        #[arg(long)]
        no_verify: bool,
        #[arg(long)]
        no_overwrite: bool,
        #[arg(long)]
        json: bool,
    },

    /// Perform a frame-accurate Smart Cut (re-encodes head GOP only; continuous audio copy).
    SmartCut {
        input: PathBuf,
        #[arg(long)]
        from: f64,
        #[arg(long)]
        to: f64,
        #[arg(short, long)]
        output: PathBuf,
        #[arg(long, value_delimiter = ',')]
        streams: Option<Vec<usize>>,
        /// Skip post-export verification pass.
        #[arg(long)]
        no_verify: bool,
        #[arg(long)]
        fallback_reencode: bool,
        #[arg(long)]
        json: bool,
    },

    /// Losslessly merge/concatenate multiple compatible media files.
    Merge {
        #[arg(required = true, num_args = 2..)]
        inputs: Vec<PathBuf>,
        #[arg(short, long)]
        output: PathBuf,
        #[arg(long)]
        chapters: bool,
        #[arg(long)]
        force: bool,
        /// Skip post-export verification pass.
        #[arg(long)]
        no_verify: bool,
        #[arg(long)]
        json: bool,
    },

    /// Extract individual video, audio, subtitle, data, or attachment tracks losslessly.
    Tracks {
        input: PathBuf,
        /// Comma-separated stream indices to extract (omit to extract all streams).
        #[arg(long, value_delimiter = ',')]
        extract: Option<Vec<usize>>,
        #[arg(short = 'd', long)]
        out_dir: PathBuf,
        #[arg(long)]
        json: bool,
    },

    /// Detect silent spans or visual scene changes for automated segment creation.
    Detect {
        input: PathBuf,
        #[arg(long, conflicts_with = "scenes")]
        silence: bool,
        #[arg(long, conflicts_with = "silence")]
        scenes: bool,
        /// Noise threshold in dB for silence (default -50.0) or scene threshold (default 0.3).
        #[arg(long, allow_hyphen_values = true)]
        threshold: Option<f64>,
        /// Minimum silence duration in seconds (default 1.5).
        #[arg(long, default_value_t = 1.5)]
        min_duration: f64,
        #[arg(long)]
        midpoint_split: bool,
        #[arg(long)]
        json: bool,
    },
}

fn main() -> ExitCode {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("warn")),
        )
        .with_writer(std::io::stderr)
        .init();

    let cli = Cli::parse();
    if let Err(err) = run(cli) {
        eprintln!("error: {err}");
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}

fn run(cli: Cli) -> Result<(), Box<dyn std::error::Error>> {
    init_media()?;

    match cli.command {
        Commands::Probe {
            input,
            json,
            keyframes,
        } => {
            let info = probe_media(&input)?;
            let kfs = if keyframes {
                Some(index_keyframes(&input, None)?)
            } else {
                None
            };
            if json {
                let payload = serde_json::json!({
                    "media": info,
                    "keyframes": kfs,
                });
                println!("{}", serde_json::to_string_pretty(&payload)?);
            } else {
                let dur = info
                    .duration_sec
                    .map(|d| format_timecode(d, false))
                    .unwrap_or_else(|| "unknown".to_string());
                println!(
                    "{} | muxer={} | duration={} | size={} B | rot={}°",
                    info.path,
                    info.canonical_muxer,
                    dur,
                    info.size_bytes,
                    info.display_rotation_cw()
                );
                for s in &info.streams {
                    let dims = match (s.width, s.height) {
                        (Some(w), Some(h)) => format!("{w}x{h}"),
                        _ => String::new(),
                    };
                    let audio = match (s.sample_rate, s.channels) {
                        (Some(sr), Some(ch)) => format!("{sr}Hz {ch}ch"),
                        _ => String::new(),
                    };
                    println!(
                        "  #{} {:?} {} {} {} lang={}",
                        s.index,
                        s.codec_type,
                        s.codec_name,
                        dims,
                        audio,
                        s.language().unwrap_or("-")
                    );
                }
                if !info.chapters.is_empty() {
                    println!("  chapters: {}", info.chapters.len());
                }
                if let Some(list) = kfs {
                    println!("  keyframes: {} indexed", list.len());
                }
            }
        }
        Commands::Cut {
            input,
            from,
            to,
            output,
            snap,
            streams,
            rotate,
            no_verify,
            no_overwrite,
            json,
        } => {
            let req = CutRequest {
                input_path: input,
                output_path: output,
                cut_from: from,
                cut_to: to,
                snap_policy: snap.into(),
                selected_streams: streams,
                avoid_negative_ts: AvoidNegativeTs::MakeZero,
                use_output_seeking: false,
                preserve_chapters: true,
                metadata_mode: MetadataMode::Default,
                rotation_cw_override: rotate,
                output_muxer_override: None,
                overwrite: !no_overwrite,
                verify_output: !no_verify,
                faststart: false,
            };
            let report = export_lossless_cut(&req, None)?;
            print_report(&report, json)?;
        }
        Commands::SmartCut {
            input,
            from,
            to,
            output,
            streams,
            no_verify,
            fallback_reencode,
            json,
        } => {
            let req = SmartCutRequest {
                input_path: input,
                output_path: output,
                cut_from: from,
                cut_to: to,
                selected_streams: streams,
                preserve_chapters: true,
                metadata_mode: MetadataMode::Default,
                overwrite: true,
                verify_output: !no_verify,
                allow_full_reencode_fallback: fallback_reencode,
            };
            let report = export_smart_cut(&req, None)?;
            print_report(&report, json)?;
        }
        Commands::Merge {
            inputs,
            output,
            chapters,
            force,
            no_verify,
            json,
        } => {
            let req = MergeRequest {
                input_paths: inputs,
                output_path: output,
                include_all_streams: true,
                generate_chapters: chapters,
                chapter_titles: None,
                overwrite: true,
                verify_output: !no_verify,
                force_incompatible: force,
            };
            let report = export_merge(&req, None)?;
            print_report(&report, json)?;
        }
        Commands::Tracks {
            input,
            extract,
            out_dir,
            json,
        } => {
            let req = ExtractTracksRequest {
                input_path: input,
                output_dir: out_dir,
                stream_indices: extract,
                overwrite: true,
            };
            let report = extract_tracks(&req, None)?;
            print_report(&report, json)?;
        }
        Commands::Detect {
            input,
            silence,
            scenes,
            threshold,
            min_duration,
            midpoint_split,
            json,
        } => {
            let intervals = if scenes {
                detect_scene_changes(&input, threshold.unwrap_or(0.3), None)?
            } else {
                let _ = silence;
                let mode = if midpoint_split {
                    SilenceSplitMode::MidpointSplit
                } else {
                    SilenceSplitMode::Bounding
                };
                detect_silence(
                    &input,
                    None,
                    threshold.unwrap_or(-50.0),
                    min_duration,
                    mode,
                    None,
                )?
            };
            if json {
                println!("{}", serde_json::to_string_pretty(&intervals)?);
            } else {
                for iv in &intervals {
                    println!(
                        "{} -> {} ({})",
                        format_timecode(iv.start_sec, false),
                        format_timecode(iv.end_sec, false),
                        iv.label
                    );
                }
            }
        }
    }

    Ok(())
}

fn print_report(
    report: &bladecut_media::ExportReport,
    json: bool,
) -> Result<(), serde_json::Error> {
    if json {
        println!("{}", serde_json::to_string_pretty(report)?);
    } else {
        for p in &report.output_paths {
            println!("wrote {} ({} ms)", p.display(), report.elapsed_ms);
        }
        for w in &report.warnings {
            eprintln!("warning: {w}");
        }
    }
    Ok(())
}
