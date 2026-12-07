import { Command } from "cmdk";
import {
  Download,
  FolderOpen,
  FolderOutput,
  GitMerge,
  Magnet,
  PanelRight,
  Redo2,
  RotateCw,
  Save,
  Scissors,
  Sparkles,
  Undo2,
  VolumeX,
} from "lucide-react";

interface CommandPaletteProps {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  hasMedia: boolean;
  onAction: (action: string) => void;
}

/**
 * Keyboard-first Command Palette (Ctrl/Cmd+K).
 * Zero open/close animation per emil-design-eng (100+ times/day shortcut utility).
 */
export function CommandPalette({
  open,
  onOpenChange,
  hasMedia,
  onAction,
}: CommandPaletteProps) {
  if (!open) return null;

  const fire = (action: string) => {
    onOpenChange(false);
    onAction(action);
  };

  return (
    <div
      className="fixed inset-0 z-50 flex items-start justify-center pt-[14vh]"
      style={{ backgroundColor: "rgba(4, 5, 7, 0.68)" }}
      onMouseDown={(e) => {
        if (e.target === e.currentTarget) onOpenChange(false);
      }}
    >
      <Command
        label="BladeCut Command Palette"
        onKeyDown={(e) => {
          if (e.key === "Escape") onOpenChange(false);
        }}
        className="w-[500px] max-w-[92vw] overflow-hidden rounded-[var(--radius-xl)]"
        style={{
          backgroundColor: "var(--studio-panel)",
          border: "1px solid var(--studio-border-strong)",
          boxShadow: "0 24px 64px rgba(0, 0, 0, 0.7)",
        }}
      >
        <div
          className="flex items-center px-3.5"
          style={{ borderBottom: "1px solid var(--studio-border)" }}
        >
          <Command.Input
            autoFocus
            placeholder="Type a command (cut, smart cut, merge, silence, rotate…)"
            className="h-11 w-full bg-transparent text-[13px] outline-none placeholder:text-[var(--ink-meta)]"
            style={{ color: "var(--ink-primary)" }}
          />
        </div>

        <Command.List className="studio-scroll max-h-[320px] overflow-y-auto p-1.5">
          <Command.Empty
            className="py-6 text-center text-[12px]"
            style={{ color: "var(--ink-meta)" }}
          >
            No matching commands.
          </Command.Empty>

          <Command.Group
            heading="File & Project"
            className="mb-1 text-[10.5px] font-semibold uppercase tracking-[0.05em] text-[var(--ink-meta)] [&_[cmdk-group-heading]]:px-2.5 [&_[cmdk-group-heading]]:py-1.5"
          >
            <CmdRow icon={FolderOpen} label="Open Media File…" shortcut="Ctrl+O" onSelect={() => fire("open")} />
            <CmdRow icon={GitMerge} label="Merge / Concatenate Files…" onSelect={() => fire("merge")} />
            {hasMedia && (
              <>
                <CmdRow icon={Download} label="Export Segments…" shortcut="Ctrl+E" onSelect={() => fire("export")} />
                <CmdRow icon={Save} label="Save Project (.bladecut.json)…" onSelect={() => fire("save_project")} />
              </>
            )}
          </Command.Group>

          {hasMedia && (
            <Command.Group
              heading="Timeline & Media"
              className="text-[10.5px] font-semibold uppercase tracking-[0.05em] text-[var(--ink-meta)] [&_[cmdk-group-heading]]:px-2.5 [&_[cmdk-group-heading]]:py-1.5"
            >
              <CmdRow icon={Scissors} label="Split Segment at Playhead" shortcut="S" onSelect={() => fire("split")} />
              <CmdRow icon={Sparkles} label="Toggle Lossless / Smart Cut" onSelect={() => fire("toggle_smart_cut")} />
              <CmdRow icon={Magnet} label="Toggle Snap to Keyframe" onSelect={() => fire("toggle_snap")} />
              <CmdRow icon={VolumeX} label="Detect Silences Automatically" onSelect={() => fire("detect_silence")} />
              <CmdRow icon={Sparkles} label="Detect Visual Scene Changes" onSelect={() => fire("detect_scenes")} />
              <CmdRow icon={FolderOutput} label="Extract All Selected Tracks" onSelect={() => fire("extract_tracks")} />
              <CmdRow icon={RotateCw} label="Rotate Video 90° Clockwise (Lossless)" onSelect={() => fire("rotate_90")} />
              <CmdRow icon={PanelRight} label="Toggle Segments & Tracks Inspector" onSelect={() => fire("toggle_inspector")} />
              <CmdRow icon={Undo2} label="Undo" shortcut="Ctrl+Z" onSelect={() => fire("undo")} />
              <CmdRow icon={Redo2} label="Redo" shortcut="Ctrl+Shift+Z" onSelect={() => fire("redo")} />
            </Command.Group>
          )}
        </Command.List>
      </Command>
    </div>
  );
}

function CmdRow({
  icon: Icon,
  label,
  shortcut,
  onSelect,
}: {
  icon: React.ComponentType<{ className?: string; strokeWidth?: number }>;
  label: string;
  shortcut?: string;
  onSelect: () => void;
}) {
  return (
    <Command.Item
      onSelect={onSelect}
      className="flex cursor-pointer items-center justify-between rounded-[var(--radius-md)] px-2.5 py-2 text-[12.5px] font-medium text-[var(--ink-primary)] aria-selected:bg-[var(--studio-control)]"
    >
      <span className="flex items-center gap-2.5">
        <Icon className="h-3.5 w-3.5 text-[var(--ink-secondary)]" strokeWidth={1.5} />
        <span>{label}</span>
      </span>
      {shortcut && <kbd className="studio-kbd">{shortcut}</kbd>}
    </Command.Item>
  );
}
