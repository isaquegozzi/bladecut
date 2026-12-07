import { useEffect, useState } from "react";
import * as Dialog from "@radix-ui/react-dialog";
import {
  AlertTriangle,
  CheckCircle2,
  ChevronDown,
  ChevronRight,
  Download,
  FolderOpen,
  Scissors,
  Sparkles,
  Terminal,
  X,
} from "lucide-react";
import { backend, isTauriRuntime } from "@/lib/backend";
import type {
  CutMode,
  EditCommand,
  ExportMode,
  ExportPlanPreview,
  ExportReport,
  MediaInfo,
  SessionSnapshot,
} from "@/lib/types";
import { basename, dirname } from "@/lib/utils";

interface ExportDialogProps {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  media: MediaInfo;
  session: SessionSnapshot;
  onApply: (cmd: EditCommand) => void;
}

export function ExportDialog({
  open,
  onOpenChange,
  media,
  session,
  onApply,
}: ExportDialogProps) {
  const [outputDir, setOutputDir] = useState<string>(() => dirname(media.path));
  const [overwrite, setOverwrite] = useState<boolean>(true);
  const [faststart, setFaststart] = useState<boolean>(false);
  const [verifyOutput, setVerifyOutput] = useState<boolean>(true);
  const [plan, setPlan] = useState<ExportPlanPreview | null>(null);
  const [planError, setPlanError] = useState<string | null>(null);
  const [running, setRunning] = useState<boolean>(false);
  const [report, setReport] = useState<ExportReport | null>(null);
  const [showCommands, setShowCommands] = useState<boolean>(false);

  const { state } = session;

  useEffect(() => {
    setOutputDir(dirname(media.path));
    setReport(null);
  }, [media.path]);

  useEffect(() => {
    if (!open) return;
    setReport(null);
    setPlanError(null);

    if (!isTauriRuntime()) {
      // Deterministic preview plan for DevTools visual inspection
      const selected = state.segments.filter((s) => s.selected && s.end !== null);
      const ext = media.canonical_muxer === "matroska" ? ".mkv" : `.${media.canonical_muxer}`;
      const stem = basename(media.path).replace(/\.[^.]+$/, "");
      const paths =
        state.export_mode === "merge"
          ? [`${outputDir}/${stem}-merged${ext}`]
          : selected.map((s, idx) => `${outputDir}/${stem}-${s.label || `seg0${idx + 1}`}${ext}`);
      setPlan({
        output_paths: paths,
        segment_count: selected.length,
        mode: state.cut_mode,
        export_mode: state.export_mode,
        estimated_seconds: state.cut_mode === "lossless" ? 0.3 : selected.length * 1.4,
        warnings: [],
      });
      return;
    }

    backend
      .previewExportPlan(outputDir)
      .then((p) => {
        setPlan(p);
        setPlanError(null);
      })
      .catch((err) => {
        setPlan(null);
        setPlanError(err instanceof Error ? err.message : String(err));
      });
  }, [open, outputDir, state, media.path, media.canonical_muxer]);

  const handleChooseDir = async () => {
    const picked = await backend.pickOutputDirectory(outputDir);
    if (picked) setOutputDir(picked);
  };

  const handleExport = async () => {
    if (!isTauriRuntime()) {
      setReport({
        output_paths: plan?.output_paths ?? [],
        elapsed_ms: 42,
        used_smart_cut: state.cut_mode === "smart_cut",
        command_preview: [
          `ffmpeg -ss 0.000000 -i '${media.path}' -t 4.000000 -map 0:0 -c:0 copy -map 0:1 -c:1 copy -f ${media.canonical_muxer} output`,
        ],
        warnings: [],
        verification: {
          valid: true,
          duration_sec: 4.0,
          stream_count: media.streams.length,
          video_codec: "hevc",
          rotation_cw_deg: state.rotation_cw_deg,
          min_dts_sec: 0,
          has_negative_dts: false,
          audio_video_duration_delta_sec: 0.012,
          size_bytes: 1_572_864,
          notes: [],
        },
      });
      return;
    }

    setRunning(true);
    setPlanError(null);
    try {
      const rep = await backend.executeExport({
        output_dir: outputDir,
        overwrite,
        faststart,
        verify_output: verifyOutput,
      });
      setReport(rep);
    } catch (err) {
      setPlanError(err instanceof Error ? err.message : String(err));
    } finally {
      setRunning(false);
    }
  };

  return (
    <Dialog.Root open={open} onOpenChange={(next) => !running && onOpenChange(next)}>
      <Dialog.Portal>
        <Dialog.Overlay className="studio-dialog-overlay" />
        <Dialog.Content className="studio-dialog-content flex max-h-[86vh] w-[580px] max-w-[94vw] flex-col overflow-hidden">
          {/* Header */}
          <div
            className="flex items-center justify-between px-5 py-4"
            style={{ borderBottom: "1px solid var(--studio-border)" }}
          >
            <div>
              <Dialog.Title className="m-0 text-[15px] font-semibold tracking-[-0.015em]">
                Export Media
              </Dialog.Title>
              <Dialog.Description className="mt-0.5 text-[12px]" style={{ color: "var(--ink-secondary)" }}>
                Review cut engine mode, destination files, and stream-copy safety checks before writing.
              </Dialog.Description>
            </div>
            <Dialog.Close asChild>
              <button
                type="button"
                aria-label="Close export dialog"
                disabled={running}
                className="studio-btn studio-btn-ghost h-7.5 w-7.5"
              >
                <X className="h-4 w-4" strokeWidth={1.5} aria-hidden="true" />
              </button>
            </Dialog.Close>
          </div>

          {/* Body */}
          <div className="studio-scroll flex flex-1 flex-col gap-4 overflow-y-auto px-5 py-4">
            {/* Engine Mode Selector */}
            <div className="grid grid-cols-2 gap-2.5">
              {(
                [
                  {
                    id: "lossless" as CutMode,
                    title: "Lossless Stream Copy",
                    desc: "Zero re-encode · Instant · Keyframe-aligned",
                    Icon: Scissors,
                  },
                  {
                    id: "smart_cut" as CutMode,
                    title: "Smart Cut (Hybrid)",
                    desc: "Frame-exact cut-in · Re-encodes head GOP only",
                    Icon: Sparkles,
                  },
                ] as const
              ).map(({ id, title, desc, Icon }) => {
                const active = state.cut_mode === id;
                return (
                  <button
                    key={id}
                    type="button"
                    aria-pressed={active}
                    onClick={() => onApply({ type: "set_cut_mode", cut_mode: id })}
                    className="studio-btn !items-start !justify-start flex-col gap-1 rounded-[var(--radius-lg)] p-3 text-left"
                    style={{
                      backgroundColor: active ? "var(--razor-amber-soft)" : "var(--studio-inset)",
                      borderColor: active ? "rgba(245, 158, 11, 0.5)" : "var(--studio-border)",
                    }}
                  >
                    <div className="flex items-center gap-1.5">
                      <Icon
                        className="h-3.5 w-3.5"
                        strokeWidth={1.6}
                        style={{ color: active ? "var(--razor-amber)" : "var(--ink-secondary)" }}
                        aria-hidden="true"
                      />
                      <span
                        className="text-[12.5px] font-semibold"
                        style={{ color: active ? "var(--ink-primary)" : "var(--ink-secondary)" }}
                      >
                        {title}
                      </span>
                    </div>
                    <span className="text-[11px] font-normal" style={{ color: "var(--ink-meta)" }}>
                      {desc}
                    </span>
                  </button>
                );
              })}
            </div>

            {/* Segment output mode */}
            <div className="flex items-center justify-between gap-3">
              <span className="text-[12px] font-medium" style={{ color: "var(--ink-secondary)" }}>
                Output Structure
              </span>
              <div
                className="flex rounded-[var(--radius-md)] p-0.5"
                style={{
                  backgroundColor: "var(--studio-inset)",
                  border: "1px solid var(--studio-border)",
                }}
              >
                {(
                  [
                    ["separate", "Separate"],
                    ["merge", "Cut & Merge"],
                    ["merge_and_separate", "Both"],
                  ] as [ExportMode, string][]
                ).map(([mode, label]) => (
                  <button
                    key={mode}
                    type="button"
                    aria-pressed={state.export_mode === mode}
                    onClick={() => onApply({ type: "set_export_mode", export_mode: mode })}
                    className="studio-btn h-6.5 rounded-[4px] px-2.5 text-[11.5px]"
                    style={
                      state.export_mode === mode
                        ? { backgroundColor: "var(--studio-control)", color: "var(--ink-primary)" }
                        : { color: "var(--ink-secondary)" }
                    }
                  >
                    {label}
                  </button>
                ))}
              </div>
            </div>

            {/* Destination folder */}
            <div className="flex flex-col gap-1.5">
              <label
                htmlFor="export-dir-input"
                className="text-[12px] font-medium"
                style={{ color: "var(--ink-secondary)" }}
              >
                Output Folder
              </label>
              <div className="flex gap-2">
                <input
                  id="export-dir-input"
                  type="text"
                  value={outputDir}
                  onChange={(e) => setOutputDir(e.target.value)}
                  className="font-mono-tabular h-8.5 min-w-0 flex-1 rounded-[var(--radius-md)] px-2.5 text-[12px]"
                  style={{
                    backgroundColor: "var(--studio-inset)",
                    border: "1px solid var(--studio-border-strong)",
                    color: "var(--ink-primary)",
                  }}
                />
                <button
                  type="button"
                  onClick={() => void handleChooseDir()}
                  className="studio-btn studio-btn-surface h-8.5 px-3 text-[12px]"
                >
                  <FolderOpen className="h-3.5 w-3.5" strokeWidth={1.5} aria-hidden="true" />
                  <span>Browse</span>
                </button>
              </div>
            </div>

            {/* Planned Files List & Estimate */}
            {plan && (
              <div
                className="rounded-[var(--radius-lg)] p-3"
                style={{
                  backgroundColor: "var(--studio-inset)",
                  border: "1px solid var(--studio-border)",
                }}
              >
                <div className="mb-2 flex items-center justify-between">
                  <span
                    className="text-[11px] font-semibold uppercase tracking-[0.05em]"
                    style={{ color: "var(--ink-meta)" }}
                  >
                    Files to Write ({plan.output_paths.length})
                  </span>
                  <span
                    className="font-mono-tabular text-[11px]"
                    style={{ color: "var(--status-success)" }}
                  >
                    Est. ~{plan.estimated_seconds.toFixed(1)}s
                  </span>
                </div>
                <ul className="m-0 flex max-h-28 list-none flex-col gap-1 overflow-y-auto p-0">
                  {plan.output_paths.map((p) => (
                    <li
                      key={p}
                      className="truncate font-mono-tabular text-[11.5px]"
                      style={{ color: "var(--ink-primary)" }}
                      title={p}
                    >
                      {basename(p)}
                    </li>
                  ))}
                </ul>

                {plan.warnings.length > 0 && (
                  <div
                    className="mt-2.5 flex flex-col gap-1 rounded-[var(--radius-sm)] p-2 text-[11.5px]"
                    style={{
                      backgroundColor: "var(--razor-amber-soft)",
                      color: "var(--razor-amber)",
                    }}
                  >
                    {plan.warnings.map((w, i) => (
                      <div key={i} className="flex items-start gap-1.5">
                        <AlertTriangle className="mt-0.5 h-3.5 w-3.5 shrink-0" strokeWidth={1.6} aria-hidden="true" />
                        <span>{w}</span>
                      </div>
                    ))}
                  </div>
                )}
              </div>
            )}

            {/* Safety checkboxes */}
            <div className="flex flex-wrap items-center gap-x-5 gap-y-2 text-[12px]" style={{ color: "var(--ink-secondary)" }}>
              <label className="flex cursor-pointer items-center gap-2">
                <input
                  type="checkbox"
                  checked={verifyOutput}
                  onChange={(e) => setVerifyOutput(e.target.checked)}
                  className="accent-[var(--razor-amber)]"
                />
                <span>Verify DTS & streams post-export</span>
              </label>
              <label className="flex cursor-pointer items-center gap-2">
                <input
                  type="checkbox"
                  checked={overwrite}
                  onChange={(e) => setOverwrite(e.target.checked)}
                  className="accent-[var(--razor-amber)]"
                />
                <span>Overwrite existing</span>
              </label>
              <label className="flex cursor-pointer items-center gap-2">
                <input
                  type="checkbox"
                  checked={faststart}
                  onChange={(e) => setFaststart(e.target.checked)}
                  className="accent-[var(--razor-amber)]"
                />
                <span>MP4 faststart</span>
              </label>
            </div>

            {planError && (
              <div
                role="alert"
                className="rounded-[var(--radius-md)] p-2.5 text-[12px]"
                style={{
                  backgroundColor: "var(--status-danger-bg)",
                  color: "var(--status-danger)",
                }}
              >
                {planError}
              </div>
            )}

            {/* Export Result Card */}
            {report && (
              <div
                className="rounded-[var(--radius-lg)] p-3"
                style={{
                  backgroundColor: "rgba(52, 211, 153, 0.08)",
                  border: "1px solid rgba(52, 211, 153, 0.35)",
                }}
              >
                <div className="flex items-center justify-between">
                  <div className="flex items-center gap-2">
                    <CheckCircle2
                      className="h-4 w-4"
                      strokeWidth={1.75}
                      style={{ color: "var(--status-success)" }}
                      aria-hidden="true"
                    />
                    <span className="text-[12.5px] font-semibold" style={{ color: "var(--ink-primary)" }}>
                      Exported {report.output_paths.length} file(s) in{" "}
                      <span className="font-mono-tabular">{report.elapsed_ms} ms</span>
                    </span>
                  </div>
                  {report.output_paths[0] && (
                    <button
                      type="button"
                      onClick={() => void backend.revealInFolder(report.output_paths[0])}
                      className="studio-btn studio-btn-surface h-7 px-2.5 text-[11.5px]"
                    >
                      <FolderOpen className="h-3.5 w-3.5" strokeWidth={1.5} aria-hidden="true" />
                      <span>Open Folder</span>
                    </button>
                  )}
                </div>

                {report.verification && (
                  <div
                    className="mt-2 font-mono-tabular text-[11px]"
                    style={{ color: "var(--ink-secondary)" }}
                  >
                    Verified OK · {report.verification.stream_count} streams · codec{" "}
                    {report.verification.video_codec ?? "audio"} · DTS{" "}
                    {report.verification.has_negative_dts ? "anomalous" : "clean"}
                  </div>
                )}

                <button
                  type="button"
                  onClick={() => setShowCommands((s) => !s)}
                  className="mt-2 flex cursor-pointer items-center gap-1 bg-transparent p-0 text-[11px]"
                  style={{ color: "var(--ink-secondary)" }}
                >
                  {showCommands ? (
                    <ChevronDown className="h-3 w-3" aria-hidden="true" />
                  ) : (
                    <ChevronRight className="h-3 w-3" aria-hidden="true" />
                  )}
                  <Terminal className="h-3 w-3" aria-hidden="true" />
                  <span>Inspect FFmpeg command</span>
                </button>
                {showCommands && (
                  <pre
                    className="font-mono-tabular studio-scroll mt-2 max-h-24 overflow-auto rounded-[4px] p-2 text-[10.5px] whitespace-pre-wrap break-all"
                    style={{
                      backgroundColor: "var(--studio-canvas)",
                      color: "var(--ink-secondary)",
                    }}
                  >
                    {report.command_preview.join("\n\n")}
                  </pre>
                )}
              </div>
            )}
          </div>

          {/* Footer */}
          <div
            className="flex items-center justify-end gap-2 px-5 py-3.5"
            style={{ borderTop: "1px solid var(--studio-border)" }}
          >
            {running ? (
              <button
                type="button"
                onClick={() => void backend.cancelExport()}
                className="studio-btn studio-btn-surface h-8.5 px-3.5"
              >
                Cancel Export
              </button>
            ) : (
              <Dialog.Close asChild>
                <button type="button" className="studio-btn studio-btn-ghost h-8.5 px-3.5">
                  Close
                </button>
              </Dialog.Close>
            )}

            <button
              type="button"
              disabled={running || !plan}
              onClick={() => void handleExport()}
              className="studio-btn studio-btn-amber h-8.5 px-4"
            >
              <Download className="h-3.5 w-3.5" strokeWidth={1.8} aria-hidden="true" />
              <span>
                {running
                  ? "Exporting…"
                  : state.cut_mode === "smart_cut"
                    ? "Run Smart Cut"
                    : "Export Lossless"}
              </span>
            </button>
          </div>
        </Dialog.Content>
      </Dialog.Portal>
    </Dialog.Root>
  );
}
