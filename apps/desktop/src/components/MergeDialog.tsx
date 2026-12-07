import { useState } from "react";
import * as Dialog from "@radix-ui/react-dialog";
import {
  AlertTriangle,
  CheckCircle2,
  FolderOpen,
  GitMerge,
  Plus,
  Trash2,
  X,
} from "lucide-react";
import { backend } from "@/lib/backend";
import type { ExportReport, MergeCompatibilityIssue } from "@/lib/types";
import { basename, dirname } from "@/lib/utils";

interface MergeDialogProps {
  open: boolean;
  onOpenChange: (open: boolean) => void;
}

export function MergeDialog({ open, onOpenChange }: MergeDialogProps) {
  const [files, setFiles] = useState<string[]>([]);
  const [issues, setIssues] = useState<MergeCompatibilityIssue[]>([]);
  const [generateChapters, setGenerateChapters] = useState<boolean>(true);
  const [running, setRunning] = useState<boolean>(false);
  const [error, setError] = useState<string | null>(null);
  const [report, setReport] = useState<ExportReport | null>(null);

  const addFiles = async () => {
    const picked = await backend.pickMultipleMediaFiles();
    if (picked.length === 0) return;
    const next = [...files, ...picked];
    setFiles(next);
    setReport(null);
    setError(null);
    if (next.length >= 2) {
      try {
        setIssues(await backend.checkMergeFiles(next));
      } catch (err) {
        setError(err instanceof Error ? err.message : String(err));
      }
    }
  };

  const removeFile = async (idx: number) => {
    const next = files.filter((_, i) => i !== idx);
    setFiles(next);
    if (next.length >= 2) {
      try {
        setIssues(await backend.checkMergeFiles(next));
      } catch {
        setIssues([]);
      }
    } else {
      setIssues([]);
    }
  };

  const runMerge = async (force: boolean) => {
    if (files.length < 2) return;
    setRunning(true);
    setError(null);
    try {
      const first = files[0];
      const extMatch = first.match(/\.[^.]+$/);
      const ext = extMatch ? extMatch[0] : ".mp4";
      const stem = basename(first).replace(/\.[^.]+$/, "");
      const outPath = `${dirname(first)}/${stem}-merged${ext}`;
      const rep = await backend.mergeFiles(files, outPath, generateChapters, force);
      setReport(rep);
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    } finally {
      setRunning(false);
    }
  };

  return (
    <Dialog.Root open={open} onOpenChange={(next) => !running && onOpenChange(next)}>
      <Dialog.Portal>
        <Dialog.Overlay className="studio-dialog-overlay" />
        <Dialog.Content className="studio-dialog-content flex max-h-[82vh] w-[540px] max-w-[92vw] flex-col overflow-hidden">
          <div
            className="flex items-center justify-between px-5 py-4"
            style={{ borderBottom: "1px solid var(--studio-border)" }}
          >
            <div>
              <Dialog.Title className="m-0 text-[15px] font-semibold">
                Lossless Merge / Concatenate
              </Dialog.Title>
              <Dialog.Description className="mt-0.5 text-[12px]" style={{ color: "var(--ink-secondary)" }}>
                Validates codec, resolution, pixel format, and timebase before concatenating.
              </Dialog.Description>
            </div>
            <Dialog.Close asChild>
              <button type="button" aria-label="Close merge dialog" className="studio-btn studio-btn-ghost h-7.5 w-7.5">
                <X className="h-4 w-4" strokeWidth={1.5} aria-hidden="true" />
              </button>
            </Dialog.Close>
          </div>

          <div className="studio-scroll flex flex-1 flex-col gap-3 overflow-y-auto px-5 py-4">
            <div className="flex items-center justify-between">
              <span className="text-[11px] font-semibold uppercase tracking-[0.05em]" style={{ color: "var(--ink-meta)" }}>
                Input Queue ({files.length})
              </span>
              <button
                type="button"
                onClick={() => void addFiles()}
                className="studio-btn studio-btn-surface h-7.5 px-2.5 text-[12px]"
              >
                <Plus className="h-3.5 w-3.5" strokeWidth={1.6} aria-hidden="true" />
                <span>Add Files</span>
              </button>
            </div>

            {files.length === 0 ? (
              <div
                className="rounded-[var(--radius-lg)] py-8 text-center text-[12px]"
                style={{
                  backgroundColor: "var(--studio-inset)",
                  border: "1px dashed var(--studio-border-strong)",
                  color: "var(--ink-meta)",
                }}
              >
                Select 2 or more media files to merge without re-encoding.
              </div>
            ) : (
              <ol className="m-0 flex list-none flex-col gap-1.5 p-0">
                {files.map((f, idx) => (
                  <li
                    key={`${f}-${idx}`}
                    className="flex items-center justify-between gap-2 rounded-[var(--radius-md)] px-2.5 py-2"
                    style={{
                      backgroundColor: "var(--studio-inset)",
                      border: "1px solid var(--studio-border)",
                    }}
                  >
                    <span className="font-mono-tabular truncate text-[12px]" style={{ color: "var(--ink-primary)" }}>
                      {idx + 1}. {basename(f)}
                    </span>
                    <button
                      type="button"
                      aria-label={`Remove ${basename(f)}`}
                      onClick={() => void removeFile(idx)}
                      className="studio-btn studio-btn-ghost h-6 w-6"
                    >
                      <Trash2 className="h-3 w-3" strokeWidth={1.5} aria-hidden="true" />
                    </button>
                  </li>
                ))}
              </ol>
            )}

            {files.length >= 2 && issues.length === 0 && (
              <div
                className="flex items-center gap-2 rounded-[var(--radius-md)] px-3 py-2 text-[12px]"
                style={{
                  backgroundColor: "rgba(52, 211, 153, 0.08)",
                  border: "1px solid rgba(52, 211, 153, 0.3)",
                  color: "var(--status-success)",
                }}
              >
                <CheckCircle2 className="h-4 w-4 shrink-0" strokeWidth={1.6} aria-hidden="true" />
                <span>All streams match cleanly — safe for instant lossless merge.</span>
              </div>
            )}

            {issues.length > 0 && (
              <div
                className="rounded-[var(--radius-md)] p-2.5 text-[11.5px]"
                style={{
                  backgroundColor: "var(--razor-amber-soft)",
                  border: "1px solid rgba(245, 158, 11, 0.35)",
                  color: "var(--razor-amber)",
                }}
              >
                <div className="mb-1 flex items-center gap-1.5 font-semibold">
                  <AlertTriangle className="h-3.5 w-3.5" strokeWidth={1.6} aria-hidden="true" />
                  <span>{issues.length} stream mismatch(es) detected:</span>
                </div>
                <ul className="m-0 list-disc pl-4 font-mono-tabular text-[11px]">
                  {issues.slice(0, 5).map((iss, i) => (
                    <li key={i}>
                      File #{iss.file_index + 1} {iss.field}: {iss.expected} vs {iss.found}
                    </li>
                  ))}
                </ul>
              </div>
            )}

            <label className="flex cursor-pointer items-center gap-2 text-[12px]" style={{ color: "var(--ink-secondary)" }}>
              <input
                type="checkbox"
                checked={generateChapters}
                onChange={(e) => setGenerateChapters(e.target.checked)}
                className="accent-[var(--razor-amber)]"
              />
              <span>Generate chapter marker per merged clip</span>
            </label>

            {error && (
              <div role="alert" className="rounded-[var(--radius-md)] p-2.5 text-[12px]" style={{ backgroundColor: "var(--status-danger-bg)", color: "var(--status-danger)" }}>
                {error}
              </div>
            )}

            {report && (
              <div
                className="flex items-center justify-between rounded-[var(--radius-md)] px-3 py-2 text-[12px]"
                style={{
                  backgroundColor: "rgba(52, 211, 153, 0.08)",
                  border: "1px solid rgba(52, 211, 153, 0.3)",
                }}
              >
                <span>Merged in <span className="font-mono-tabular font-semibold">{report.elapsed_ms} ms</span></span>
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
            )}
          </div>

          <div
            className="flex items-center justify-end gap-2 px-5 py-3.5"
            style={{ borderTop: "1px solid var(--studio-border)" }}
          >
            <Dialog.Close asChild>
              <button type="button" className="studio-btn studio-btn-ghost h-8.5 px-3.5">
                Close
              </button>
            </Dialog.Close>
            <button
              type="button"
              disabled={running || files.length < 2}
              onClick={() => void runMerge(issues.length > 0)}
              className="studio-btn studio-btn-amber h-8.5 px-4"
            >
              <GitMerge className="h-3.5 w-3.5" strokeWidth={1.7} aria-hidden="true" />
              <span>{running ? "Merging…" : issues.length > 0 ? "Force Merge" : "Merge Lossless"}</span>
            </button>
          </div>
        </Dialog.Content>
      </Dialog.Portal>
    </Dialog.Root>
  );
}
