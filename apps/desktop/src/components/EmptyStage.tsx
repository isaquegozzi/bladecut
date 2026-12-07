import { useState } from "react";
import { Clock, FileVideo, FolderOpen, Scissors } from "lucide-react";
import { basename } from "@/lib/utils";

interface EmptyStageProps {
  recentFiles: string[];
  onOpenPicker: () => void;
  onOpenPath: (path: string) => void;
  onLoadDemo?: () => void;
  showDemoOption?: boolean;
}

export function EmptyStage({
  recentFiles,
  onOpenPicker,
  onOpenPath,
  onLoadDemo,
  showDemoOption,
}: EmptyStageProps) {
  const [isDragOver, setIsDragOver] = useState(false);

  return (
    <main
      className="flex flex-1 min-h-0 flex-col items-center justify-center px-6 py-8"
      style={{ backgroundColor: "var(--studio-canvas)" }}
      onDragOver={(e) => {
        e.preventDefault();
        setIsDragOver(true);
      }}
      onDragLeave={() => setIsDragOver(false)}
      onDrop={(e) => {
        e.preventDefault();
        setIsDragOver(false);
      }}
    >
      <div
        className="flex w-full max-w-[520px] flex-col items-center rounded-[var(--radius-xl)] px-8 py-9 text-center"
        style={{
          backgroundColor: "var(--studio-panel)",
          border: isDragOver
            ? "1px dashed var(--razor-amber)"
            : "1px solid var(--studio-border)",
          transition:
            "border-color var(--dur-press) var(--ease-out), background-color var(--dur-press) var(--ease-out)",
        }}
      >
        <div
          className="mb-5 flex h-11 w-11 items-center justify-center rounded-[var(--radius-lg)]"
          style={{
            backgroundColor: "var(--studio-control)",
            border: "1px solid var(--studio-border-strong)",
          }}
        >
          <Scissors
            className="h-5 w-5"
            strokeWidth={1.5}
            style={{ color: "var(--razor-amber)" }}
            aria-hidden="true"
          />
        </div>

        <h1
          className="m-0 text-[18px] font-semibold tracking-[-0.02em]"
          style={{ color: "var(--ink-primary)" }}
        >
          Drop media to begin cutting
        </h1>
        <p
          className="mt-2 mb-6 max-w-[380px] text-[13px] leading-[1.5]"
          style={{ color: "var(--ink-secondary)" }}
        >
          Instant lossless stream-copy, Smart Cut, and track extraction for MKV, MP4, MOV, WebM, TS,
          HEVC, ProRes, and multi-track audio.
        </p>

        <div className="flex flex-wrap items-center justify-center gap-2.5">
          <button
            type="button"
            onClick={onOpenPicker}
            className="studio-btn studio-btn-amber h-9 px-4"
          >
            <FolderOpen className="h-4 w-4" strokeWidth={1.75} aria-hidden="true" />
            <span>Open Media File</span>
          </button>

          {showDemoOption && onLoadDemo && (
            <button
              type="button"
              onClick={onLoadDemo}
              className="studio-btn studio-btn-surface h-9 px-3.5"
            >
              <FileVideo className="h-4 w-4" strokeWidth={1.5} aria-hidden="true" />
              <span>Inspect Studio Fixture</span>
            </button>
          )}
        </div>

        {/* Recent files */}
        {recentFiles.length > 0 && (
          <div
            className="mt-7 w-full pt-5 text-left"
            style={{ borderTop: "1px solid var(--studio-border)" }}
          >
            <div
              className="mb-2 flex items-center gap-1.5 text-[11px] font-semibold uppercase tracking-[0.05em]"
              style={{ color: "var(--ink-meta)" }}
            >
              <Clock className="h-3 w-3" strokeWidth={1.5} aria-hidden="true" />
              <span>Recent Files</span>
            </div>
            <ul className="m-0 flex list-none flex-col gap-1 p-0">
              {recentFiles.slice(0, 4).map((file) => (
                <li key={file}>
                  <button
                    type="button"
                    onClick={() => onOpenPath(file)}
                    className="studio-btn studio-btn-ghost w-full justify-between px-2.5 py-1.5 text-left"
                  >
                    <span
                      className="truncate text-[12.5px] font-medium"
                      style={{ color: "var(--ink-primary)" }}
                    >
                      {basename(file)}
                    </span>
                    <span
                      className="ml-3 max-w-[200px] truncate font-mono-tabular text-[11px]"
                      style={{ color: "var(--ink-meta)" }}
                    >
                      {file}
                    </span>
                  </button>
                </li>
              ))}
            </ul>
          </div>
        )}

        {/* Essential NLE shortcut strip */}
        <div
          className="mt-6 flex w-full flex-wrap items-center justify-center gap-x-5 gap-y-2 pt-5 text-[11.5px]"
          style={{
            borderTop: "1px solid var(--studio-border)",
            color: "var(--ink-secondary)",
          }}
        >
          <span className="inline-flex items-center gap-1.5">
            <kbd className="studio-kbd">Space</kbd> Play
          </span>
          <span className="inline-flex items-center gap-1.5">
            <kbd className="studio-kbd">I</kbd>
            <kbd className="studio-kbd">O</kbd> Mark In/Out
          </span>
          <span className="inline-flex items-center gap-1.5">
            <kbd className="studio-kbd">S</kbd> Split
          </span>
          <span className="inline-flex items-center gap-1.5">
            <kbd className="studio-kbd">Ctrl+E</kbd> Export
          </span>
        </div>
      </div>
    </main>
  );
}
