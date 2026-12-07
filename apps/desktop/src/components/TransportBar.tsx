import * as Tooltip from "@radix-ui/react-tooltip";
import {
  ChevronLeft,
  ChevronRight,
  Magnet,
  Maximize2,
  Pause,
  Play,
  Scissors,
  SkipBack,
  SkipForward,
  Sparkles,
  Volume2,
  VolumeX,
  ZoomIn,
  ZoomOut,
} from "lucide-react";
import type { CutMode } from "@/lib/types";
import { formatTimecode } from "@/lib/utils";

interface TransportBarProps {
  playheadSec: number;
  durationSec: number;
  fps: number;
  playing: boolean;
  rate: number;
  muted: boolean;
  volume: number;
  cutMode: CutMode;
  snapToKeyframe: boolean;
  zoom: number;
  onTogglePlay: () => void;
  onStepFrame: (delta: number) => void;
  onJumpKeyframe: (dir: -1 | 1) => void;
  onMarkIn: () => void;
  onMarkOut: () => void;
  onSplit: () => void;
  onCutModeChange: (mode: CutMode) => void;
  onToggleSnap: () => void;
  onToggleMute: () => void;
  onVolumeChange: (v: number) => void;
  onZoomChange: (nextZoom: number) => void;
  onZoomFit: () => void;
}

function ToolTipBtn({
  label,
  shortcut,
  onClick,
  active,
  accent,
  children,
  className = "",
}: {
  label: string;
  shortcut?: string;
  onClick: () => void;
  active?: boolean;
  accent?: "amber" | "blue";
  children: React.ReactNode;
  className?: string;
}) {
  const activeStyle = active
    ? accent === "amber"
      ? {
          backgroundColor: "var(--razor-amber-soft)",
          borderColor: "rgba(245, 158, 11, 0.42)",
          color: "var(--razor-amber)",
        }
      : {
          backgroundColor: "var(--select-blue-soft)",
          borderColor: "rgba(59, 130, 246, 0.45)",
          color: "var(--select-blue-ink)",
        }
    : undefined;

  return (
    <Tooltip.Root>
      <Tooltip.Trigger asChild>
        <button
          type="button"
          aria-label={label}
          aria-pressed={active}
          onClick={onClick}
          className={`studio-btn studio-btn-ghost h-8 min-w-8 px-2 ${className}`}
          style={activeStyle}
        >
          {children}
        </button>
      </Tooltip.Trigger>
      <Tooltip.Portal>
        <Tooltip.Content sideOffset={6} className="studio-tooltip-content flex items-center gap-2">
          <span>{label}</span>
          {shortcut && <kbd className="studio-kbd">{shortcut}</kbd>}
        </Tooltip.Content>
      </Tooltip.Portal>
    </Tooltip.Root>
  );
}

export function TransportBar({
  playheadSec,
  durationSec,
  fps,
  playing,
  rate,
  muted,
  volume,
  cutMode,
  snapToKeyframe,
  zoom,
  onTogglePlay,
  onStepFrame,
  onJumpKeyframe,
  onMarkIn,
  onMarkOut,
  onSplit,
  onCutModeChange,
  onToggleSnap,
  onToggleMute,
  onVolumeChange,
  onZoomChange,
  onZoomFit,
}: TransportBarProps) {
  const frameIndex = Math.max(0, Math.floor((playheadSec + 1e-6) * (fps || 30)));

  return (
    <section
      aria-label="Transport and cut controls"
      className="flex h-12 shrink-0 items-center justify-between gap-3 px-3.5"
      style={{
        backgroundColor: "var(--studio-panel)",
        borderTop: "1px solid var(--studio-border)",
        borderBottom: "1px solid var(--studio-border)",
      }}
    >
      {/* Left: Surgical Tabular Timecode */}
      <div className="flex min-w-0 items-baseline gap-2.5">
        <span
          className="font-mono-tabular text-[16px] font-semibold tracking-[-0.02em]"
          style={{ color: "var(--ink-primary)" }}
        >
          {formatTimecode(playheadSec)}
        </span>
        <span
          className="font-mono-tabular text-[11.5px]"
          style={{ color: "var(--ink-meta)" }}
        >
          / {formatTimecode(durationSec)}
        </span>
        <span
          className="hidden font-mono-tabular text-[11px] xl:inline"
          style={{ color: "var(--ink-meta)" }}
        >
          F{String(frameIndex).padStart(5, "0")}
        </span>
        {Math.abs(rate - 1.0) > 0.05 && (
          <span
            className="rounded-[var(--radius-sm)] px-1.5 py-0.5 font-mono-tabular text-[10.5px] font-semibold"
            style={{
              backgroundColor: "var(--razor-amber-soft)",
              color: "var(--razor-amber)",
            }}
          >
            {rate.toFixed(1)}×
          </span>
        )}
      </div>

      {/* Center: Transport + Razor Cut Tools */}
      <div className="flex items-center gap-1">
        <ToolTipBtn
          label="Previous keyframe"
          shortcut="Shift+←"
          onClick={() => onJumpKeyframe(-1)}
        >
          <SkipBack className="h-3.5 w-3.5" strokeWidth={1.5} aria-hidden="true" />
        </ToolTipBtn>
        <ToolTipBtn label="Step back 1 frame" shortcut="←" onClick={() => onStepFrame(-1)}>
          <ChevronLeft className="h-4 w-4" strokeWidth={1.5} aria-hidden="true" />
        </ToolTipBtn>

        <Tooltip.Root>
          <Tooltip.Trigger asChild>
            <button
              type="button"
              aria-label={playing ? "Pause" : "Play"}
              onClick={onTogglePlay}
              className="studio-btn studio-btn-surface mx-0.5 h-8 w-9"
            >
              {playing ? (
                <Pause className="h-3.5 w-3.5" strokeWidth={1.8} aria-hidden="true" />
              ) : (
                <Play
                  className="h-3.5 w-3.5 translate-x-[1px]"
                  strokeWidth={1.8}
                  aria-hidden="true"
                />
              )}
            </button>
          </Tooltip.Trigger>
          <Tooltip.Portal>
            <Tooltip.Content sideOffset={6} className="studio-tooltip-content flex items-center gap-2">
              <span>{playing ? "Pause" : "Play"}</span>
              <kbd className="studio-kbd">Space</kbd>
            </Tooltip.Content>
          </Tooltip.Portal>
        </Tooltip.Root>

        <ToolTipBtn label="Step forward 1 frame" shortcut="→" onClick={() => onStepFrame(1)}>
          <ChevronRight className="h-4 w-4" strokeWidth={1.5} aria-hidden="true" />
        </ToolTipBtn>
        <ToolTipBtn label="Next keyframe" shortcut="Shift+→" onClick={() => onJumpKeyframe(1)}>
          <SkipForward className="h-3.5 w-3.5" strokeWidth={1.5} aria-hidden="true" />
        </ToolTipBtn>

        <div
          className="mx-2 h-4 w-px"
          style={{ backgroundColor: "var(--studio-border-strong)" }}
          aria-hidden="true"
        />

        <ToolTipBtn label="Set segment start (In)" shortcut="I" onClick={onMarkIn}>
          <span className="font-mono-tabular text-[11.5px] font-semibold">[ In</span>
        </ToolTipBtn>
        <ToolTipBtn label="Set segment end (Out)" shortcut="O" onClick={onMarkOut}>
          <span className="font-mono-tabular text-[11.5px] font-semibold">Out ]</span>
        </ToolTipBtn>
        <ToolTipBtn label="Split segment at playhead" shortcut="S" onClick={onSplit}>
          <Scissors className="h-3.5 w-3.5" strokeWidth={1.5} aria-hidden="true" />
          <span className="hidden text-[12px] lg:inline">Split</span>
        </ToolTipBtn>

        <div
          className="mx-2 h-4 w-px"
          style={{ backgroundColor: "var(--studio-border-strong)" }}
          aria-hidden="true"
        />

        {/* Cut Mode Segmented Control: Lossless vs Smart Cut */}
        <div
          role="group"
          aria-label="Cut engine mode"
          className="flex items-center rounded-[var(--radius-md)] p-0.5"
          style={{
            backgroundColor: "var(--studio-inset)",
            border: "1px solid var(--studio-border)",
          }}
        >
          <button
            type="button"
            aria-pressed={cutMode === "lossless"}
            onClick={() => onCutModeChange("lossless")}
            className="studio-btn h-6.5 rounded-[4px] px-2.5 text-[11.5px]"
            style={
              cutMode === "lossless"
                ? {
                    backgroundColor: "var(--studio-control)",
                    color: "var(--ink-primary)",
                  }
                : { color: "var(--ink-secondary)" }
            }
          >
            Lossless
          </button>
          <button
            type="button"
            aria-pressed={cutMode === "smart_cut"}
            onClick={() => onCutModeChange("smart_cut")}
            className="studio-btn h-6.5 rounded-[4px] px-2.5 text-[11.5px]"
            style={
              cutMode === "smart_cut"
                ? {
                    backgroundColor: "var(--razor-amber-soft)",
                    color: "var(--razor-amber)",
                  }
                : { color: "var(--ink-secondary)" }
            }
          >
            <Sparkles className="h-3 w-3" strokeWidth={1.5} aria-hidden="true" />
            <span>Smart Cut</span>
          </button>
        </div>
      </div>

      {/* Right: Keyframe Magnet + Audio + Timeline Zoom */}
      <div className="flex items-center gap-1.5">
        <ToolTipBtn
          label="Snap to Keyframe"
          shortcut="K-Snap"
          onClick={onToggleSnap}
          active={snapToKeyframe}
          accent="amber"
          className="px-2.5"
        >
          <Magnet className="h-3.5 w-3.5" strokeWidth={1.5} aria-hidden="true" />
          <span className="hidden text-[11.5px] font-medium xl:inline">Snap KF</span>
        </ToolTipBtn>

        <div className="hidden items-center gap-1 lg:flex">
          <ToolTipBtn label={muted ? "Unmute audio" : "Mute audio"} onClick={onToggleMute}>
            {muted || volume === 0 ? (
              <VolumeX className="h-3.5 w-3.5" strokeWidth={1.5} aria-hidden="true" />
            ) : (
              <Volume2 className="h-3.5 w-3.5" strokeWidth={1.5} aria-hidden="true" />
            )}
          </ToolTipBtn>
          <input
            type="range"
            aria-label="Audio volume"
            min={0}
            max={1}
            step={0.05}
            value={muted ? 0 : volume}
            onChange={(e) => onVolumeChange(Number(e.target.value))}
            className="studio-slider w-14"
          />
        </div>

        <div
          className="mx-1 hidden h-4 w-px sm:block"
          style={{ backgroundColor: "var(--studio-border-strong)" }}
          aria-hidden="true"
        />

        <div className="flex items-center gap-0.5">
          <ToolTipBtn
            label="Zoom out timeline"
            onClick={() => onZoomChange(Math.max(1, zoom / 1.4))}
          >
            <ZoomOut className="h-3.5 w-3.5" strokeWidth={1.5} aria-hidden="true" />
          </ToolTipBtn>
          <span
            className="w-9 text-center font-mono-tabular text-[11px]"
            style={{ color: "var(--ink-secondary)" }}
          >
            {zoom.toFixed(1)}×
          </span>
          <ToolTipBtn
            label="Zoom in timeline"
            onClick={() => onZoomChange(Math.min(40, zoom * 1.4))}
          >
            <ZoomIn className="h-3.5 w-3.5" strokeWidth={1.5} aria-hidden="true" />
          </ToolTipBtn>
          <ToolTipBtn label="Fit timeline to window" onClick={onZoomFit}>
            <Maximize2 className="h-3 w-3" strokeWidth={1.5} aria-hidden="true" />
          </ToolTipBtn>
        </div>
      </div>
    </section>
  );
}
