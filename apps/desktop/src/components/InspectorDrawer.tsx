import { useState } from "react";
import * as Switch from "@radix-ui/react-switch";
import * as Tabs from "@radix-ui/react-tabs";
import {
  AudioWaveform,
  Check,
  Film,
  FileText,
  FolderOutput,
  Headphones,
  Layers,
  Plus,
  RotateCw,
  Scissors,
  Sparkles,
  Trash2,
  VolumeX,
} from "lucide-react";
import type {
  EditCommand,
  MediaInfo,
  Segment,
  SessionSnapshot,
  StreamInfo,
} from "@/lib/types";
import { formatTimecode } from "@/lib/utils";

interface InspectorDrawerProps {
  media: MediaInfo;
  session: SessionSnapshot;
  playheadSec: number;
  activeAudioStream: number | null;
  busyTask: string | null;
  onApply: (cmd: EditCommand) => void;
  onSelectSegment: (id: string) => void;
  onSeek: (sec: number) => void;
  onSelectPreviewAudio: (idx: number) => void;
  onDetectSilence: (noiseDb: number, minDur: number, midpointSplit: boolean) => void;
  onDetectScenes: (threshold: number) => void;
  onExtractTracks: () => void;
}

export function InspectorDrawer({
  media,
  session,
  playheadSec,
  activeAudioStream,
  busyTask,
  onApply,
  onSelectSegment,
  onSeek,
  onSelectPreviewAudio,
  onDetectSilence,
  onDetectScenes,
  onExtractTracks,
}: InspectorDrawerProps) {
  const [editingSegId, setEditingSegId] = useState<string | null>(null);
  const [draftLabel, setDraftLabel] = useState<string>("");
  const [silenceDb, setSilenceDb] = useState<number>(-48);
  const [silenceMinDur, setSilenceMinDur] = useState<number>(1.5);
  const [silenceMidpoint, setSilenceMidpoint] = useState<boolean>(false);

  const { state } = session;
  const durationSec = media.duration_sec ?? 0;

  const startRename = (seg: Segment) => {
    setEditingSegId(seg.id);
    setDraftLabel(seg.label);
  };

  const commitRename = (id: string) => {
    setEditingSegId(null);
    onApply({ type: "rename_segment", id, label: draftLabel.trim() });
  };

  const addSegmentAtPlayhead = () => {
    const start = Math.max(0, Math.min(playheadSec, Math.max(0, durationSec - 0.5)));
    const end = Math.min(durationSec, start + Math.max(2, durationSec * 0.15));
    onApply({
      type: "add_segment",
      segment: {
        id: crypto.randomUUID(),
        start,
        end: end > start ? end : durationSec,
        label: `Segment ${state.segments.length + 1}`,
        color_index: state.segments.length % 6,
        selected: true,
        tags: {},
      },
    });
  };

  const isStreamEnabled = (s: StreamInfo): boolean => {
    const ov = state.stream_overrides[s.index];
    if (ov !== undefined) return ov.enabled;
    return s.codec_type !== "data" && s.codec_type !== "unknown";
  };

  return (
    <aside
      aria-label="Segments and tracks inspector"
      className="flex h-full w-[308px] shrink-0 flex-col overflow-hidden"
      style={{
        backgroundColor: "var(--studio-panel)",
        borderLeft: "1px solid var(--studio-border)",
      }}
    >
      <Tabs.Root defaultValue="segments" className="flex h-full flex-col overflow-hidden">
        <Tabs.List
          aria-label="Inspector views"
          className="grid shrink-0 grid-cols-2 p-1.5"
          style={{ borderBottom: "1px solid var(--studio-border)" }}
        >
          <Tabs.Trigger
            value="segments"
            className="studio-btn h-7.5 text-[12px] data-[state=active]:bg-[var(--studio-control)] data-[state=active]:text-[var(--ink-primary)] data-[state=inactive]:text-[var(--ink-secondary)]"
          >
            <Scissors className="h-3.5 w-3.5" strokeWidth={1.5} aria-hidden="true" />
            <span>Segments ({state.segments.length})</span>
          </Tabs.Trigger>
          <Tabs.Trigger
            value="tracks"
            className="studio-btn h-7.5 text-[12px] data-[state=active]:bg-[var(--studio-control)] data-[state=active]:text-[var(--ink-primary)] data-[state=inactive]:text-[var(--ink-secondary)]"
          >
            <Layers className="h-3.5 w-3.5" strokeWidth={1.5} aria-hidden="true" />
            <span>Tracks ({media.streams.length})</span>
          </Tabs.Trigger>
        </Tabs.List>

        {/* ── TAB 1: SEGMENTS & SMART DETECTORS ───────────────────────── */}
        <Tabs.Content
          value="segments"
          className="studio-scroll flex flex-1 min-h-0 flex-col overflow-y-auto p-3"
        >
          {/* Mode toggle: Keep vs Discard (Invert) */}
          <div
            className="mb-3 flex items-center justify-between rounded-[var(--radius-md)] px-2.5 py-2"
            style={{
              backgroundColor: "var(--studio-inset)",
              border: "1px solid var(--studio-border)",
            }}
          >
            <div className="flex flex-col">
              <span className="text-[12px] font-medium" style={{ color: "var(--ink-primary)" }}>
                {state.invert_cut ? "Discard Selected" : "Keep Selected"}
              </span>
              <span className="text-[10.5px]" style={{ color: "var(--ink-meta)" }}>
                {state.invert_cut
                  ? "Removes marked ranges (pauses)"
                  : "Exports marked ranges"}
              </span>
            </div>
            <Switch.Root
              aria-label="Invert cut mode (discard selected segments)"
              checked={state.invert_cut}
              onCheckedChange={(checked) =>
                onApply({ type: "set_invert_cut", invert_cut: checked })
              }
              className="relative h-5 w-9 shrink-0 cursor-pointer rounded-full border border-[var(--studio-border-strong)] bg-[var(--studio-control)] transition-[background-color] duration-150 data-[state=checked]:bg-[var(--status-danger)]"
            >
              <Switch.Thumb className="block h-3.5 w-3.5 translate-x-[2px] rounded-full bg-[var(--ink-primary)] transition-transform duration-150 data-[state=checked]:translate-x-[17px]" />
            </Switch.Root>
          </div>

          <div className="mb-2 flex items-center justify-between">
            <span
              className="text-[11px] font-semibold uppercase tracking-[0.05em]"
              style={{ color: "var(--ink-meta)" }}
            >
              Cut List
            </span>
            <button
              type="button"
              onClick={addSegmentAtPlayhead}
              className="studio-btn studio-btn-surface h-6.5 px-2 text-[11px]"
            >
              <Plus className="h-3 w-3" strokeWidth={1.75} aria-hidden="true" />
              <span>Add</span>
            </button>
          </div>

          <ul className="m-0 flex list-none flex-col gap-1.5 p-0">
            {state.segments.map((seg, idx) => {
              const isActive = seg.id === state.active_segment_id;
              const segDur = seg.end !== null ? Math.max(0, seg.end - seg.start) : 0;
              return (
                <li
                  key={seg.id}
                  className="rounded-[var(--radius-md)] p-2"
                  style={{
                    backgroundColor: isActive ? "var(--studio-control)" : "var(--studio-inset)",
                    border: isActive
                      ? "1px solid rgba(245, 158, 11, 0.45)"
                      : "1px solid var(--studio-border)",
                  }}
                >
                  <div className="flex items-center gap-1.5">
                    <button
                      type="button"
                      aria-label={seg.selected ? `Exclude segment ${idx + 1}` : `Include segment ${idx + 1}`}
                      aria-pressed={seg.selected}
                      onClick={() =>
                        onApply({
                          type: "toggle_segment_selected",
                          id: seg.id,
                          selected: !seg.selected,
                        })
                      }
                      className="flex h-4 w-4 shrink-0 cursor-pointer items-center justify-center rounded-[3px]"
                      style={{
                        backgroundColor: seg.selected ? "var(--razor-amber)" : "transparent",
                        border: seg.selected
                          ? "1px solid var(--razor-amber)"
                          : "1px solid var(--studio-border-strong)",
                        color: "var(--ink-on-amber)",
                      }}
                    >
                      {seg.selected && <Check className="h-3 w-3" strokeWidth={2.5} aria-hidden="true" />}
                    </button>

                    {editingSegId === seg.id ? (
                      <input
                        type="text"
                        aria-label="Segment name"
                        autoFocus
                        value={draftLabel}
                        onChange={(e) => setDraftLabel(e.target.value)}
                        onBlur={() => commitRename(seg.id)}
                        onKeyDown={(e) => {
                          if (e.key === "Enter") commitRename(seg.id);
                          if (e.key === "Escape") setEditingSegId(null);
                        }}
                        className="h-6 min-w-0 flex-1 rounded-[4px] px-1.5 text-[12px]"
                        style={{
                          backgroundColor: "var(--studio-canvas)",
                          border: "1px solid var(--select-blue)",
                          color: "var(--ink-primary)",
                        }}
                      />
                    ) : (
                      <button
                        type="button"
                        onClick={() => {
                          onSelectSegment(seg.id);
                          onSeek(seg.start);
                        }}
                        onDoubleClick={() => startRename(seg)}
                        className="min-w-0 flex-1 cursor-pointer truncate bg-transparent p-0 text-left text-[12.5px] font-medium"
                        style={{
                          color: seg.selected ? "var(--ink-primary)" : "var(--ink-meta)",
                        }}
                        title="Click to select · Double-click to rename"
                      >
                        {seg.label || `Segment ${idx + 1}`}
                      </button>
                    )}

                    <button
                      type="button"
                      aria-label={`Remove ${seg.label || `segment ${idx + 1}`}`}
                      disabled={state.segments.length <= 1}
                      onClick={() => onApply({ type: "remove_segment", id: seg.id })}
                      className="studio-btn studio-btn-ghost h-6 w-6 shrink-0"
                    >
                      <Trash2 className="h-3 w-3" strokeWidth={1.5} aria-hidden="true" />
                    </button>
                  </div>

                  <div
                    className="mt-1.5 flex items-center justify-between font-mono-tabular text-[10.5px]"
                    style={{ color: "var(--ink-secondary)" }}
                  >
                    <span>
                      {formatTimecode(seg.start)} →{" "}
                      {seg.end !== null ? formatTimecode(seg.end) : "Marker"}
                    </span>
                    <span style={{ color: isActive ? "var(--razor-amber)" : "var(--ink-meta)" }}>
                      {segDur.toFixed(2)}s
                    </span>
                  </div>
                </li>
              );
            })}
          </ul>

          {/* Automated Analysis: Silence & Scene Detection */}
          <div
            className="mt-4 pt-4"
            style={{ borderTop: "1px solid var(--studio-border)" }}
          >
            <div
              className="mb-2.5 text-[11px] font-semibold uppercase tracking-[0.05em]"
              style={{ color: "var(--ink-meta)" }}
            >
              Auto-Detect Cuts
            </div>

            <div
              className="flex flex-col gap-2.5 rounded-[var(--radius-md)] p-2.5"
              style={{
                backgroundColor: "var(--studio-inset)",
                border: "1px solid var(--studio-border)",
              }}
            >
              <div className="grid grid-cols-2 gap-2">
                <div className="flex flex-col gap-1 text-[11px]" style={{ color: "var(--ink-secondary)" }}>
                  <label htmlFor="silence-threshold-db">Threshold (dB)</label>
                  <input
                    id="silence-threshold-db"
                    name="silenceThresholdDb"
                    type="number"
                    min={-80}
                    max={-10}
                    step={2}
                    value={silenceDb}
                    onChange={(e) => setSilenceDb(Number(e.target.value))}
                    className="font-mono-tabular h-7 rounded-[4px] px-2 text-[12px]"
                    style={{
                      backgroundColor: "var(--studio-panel)",
                      border: "1px solid var(--studio-border-strong)",
                      color: "var(--ink-primary)",
                    }}
                  />
                </div>
                <div className="flex flex-col gap-1 text-[11px]" style={{ color: "var(--ink-secondary)" }}>
                  <label htmlFor="silence-min-pause">Min Pause (s)</label>
                  <input
                    id="silence-min-pause"
                    name="silenceMinPause"
                    type="number"
                    min={0.1}
                    max={15}
                    step={0.1}
                    value={silenceMinDur}
                    onChange={(e) => setSilenceMinDur(Number(e.target.value))}
                    className="font-mono-tabular h-7 rounded-[4px] px-2 text-[12px]"
                    style={{
                      backgroundColor: "var(--studio-panel)",
                      border: "1px solid var(--studio-border-strong)",
                      color: "var(--ink-primary)",
                    }}
                  />
                </div>
              </div>

              <div className="flex items-center gap-2 text-[11.5px]" style={{ color: "var(--ink-secondary)" }}>
                <input
                  id="silence-midpoint-split"
                  name="silenceMidpointSplit"
                  type="checkbox"
                  checked={silenceMidpoint}
                  onChange={(e) => setSilenceMidpoint(e.target.checked)}
                  className="cursor-pointer accent-[var(--razor-amber)]"
                />
                <label htmlFor="silence-midpoint-split" className="cursor-pointer">
                  Split clips at pause midpoints
                </label>
              </div>

              <div className="grid grid-cols-2 gap-1.5">
                <button
                  type="button"
                  disabled={busyTask !== null}
                  onClick={() => onDetectSilence(silenceDb, silenceMinDur, silenceMidpoint)}
                  className="studio-btn studio-btn-surface h-7.5 px-2 text-[11.5px]"
                >
                  <VolumeX className="h-3.5 w-3.5" strokeWidth={1.5} aria-hidden="true" />
                  <span>{busyTask === "silence" ? "Scanning…" : "Silences"}</span>
                </button>
                <button
                  type="button"
                  disabled={busyTask !== null}
                  onClick={() => onDetectScenes(0.3)}
                  className="studio-btn studio-btn-surface h-7.5 px-2 text-[11.5px]"
                >
                  <Sparkles className="h-3.5 w-3.5" strokeWidth={1.5} aria-hidden="true" />
                  <span>{busyTask === "scenes" ? "Scanning…" : "Scenes"}</span>
                </button>
              </div>
            </div>
          </div>
        </Tabs.Content>

        {/* ── TAB 2: STREAMS, ROTATION & TRACK EXTRACTION ─────────────── */}
        <Tabs.Content
          value="tracks"
          className="studio-scroll flex flex-1 min-h-0 flex-col overflow-y-auto p-3"
        >
          <div className="mb-2 flex items-center justify-between">
            <span
              className="text-[11px] font-semibold uppercase tracking-[0.05em]"
              style={{ color: "var(--ink-meta)" }}
            >
              Stream Matrix
            </span>
            <button
              type="button"
              disabled={busyTask !== null}
              onClick={onExtractTracks}
              className="studio-btn studio-btn-surface h-6.5 px-2 text-[11px]"
            >
              <FolderOutput className="h-3 w-3" strokeWidth={1.5} aria-hidden="true" />
              <span>Extract</span>
            </button>
          </div>

          <ul className="m-0 flex list-none flex-col gap-1.5 p-0">
            {media.streams.map((s) => {
              const enabled = isStreamEnabled(s);
              const isPreviewAudio = s.codec_type === "audio" && activeAudioStream === s.index;
              const Icon =
                s.codec_type === "video"
                  ? Film
                  : s.codec_type === "audio"
                    ? AudioWaveform
                    : FileText;

              const specLine =
                s.codec_type === "video"
                  ? `${s.codec_name.toUpperCase()} · ${s.width ?? "?"}×${s.height ?? "?"}${s.has_b_frames > 0 ? ` · ${s.has_b_frames}B` : ""}`
                  : s.codec_type === "audio"
                    ? `${s.codec_name.toUpperCase()} · ${s.sample_rate ? `${Math.round(s.sample_rate / 1000)}kHz` : ""} ${s.channels ? `${s.channels}ch` : ""}`
                    : `${s.codec_name.toUpperCase()} · ${s.codec_type.toUpperCase()}`;

              return (
                <li
                  key={s.index}
                  className="flex items-start justify-between gap-2 rounded-[var(--radius-md)] p-2"
                  style={{
                    backgroundColor: enabled ? "var(--studio-inset)" : "transparent",
                    border: "1px solid var(--studio-border)",
                    opacity: enabled ? 1 : 0.55,
                  }}
                >
                  <div className="flex min-w-0 items-start gap-2">
                    <button
                      type="button"
                      aria-label={`${enabled ? "Disable" : "Enable"} stream #${s.index} ${s.codec_name}`}
                      aria-pressed={enabled}
                      onClick={() =>
                        onApply({
                          type: "toggle_stream",
                          stream_index: s.index,
                          enabled: !enabled,
                        })
                      }
                      className="mt-0.5 flex h-4 w-4 shrink-0 cursor-pointer items-center justify-center rounded-[3px]"
                      style={{
                        backgroundColor: enabled ? "var(--select-blue-solid)" : "transparent",
                        border: enabled
                          ? "1px solid var(--select-blue-solid)"
                          : "1px solid var(--studio-border-strong)",
                        color: "#ffffff",
                      }}
                    >
                      {enabled && <Check className="h-3 w-3" strokeWidth={2.5} aria-hidden="true" />}
                    </button>

                    <div className="min-w-0">
                      <div className="flex items-center gap-1.5">
                        <Icon
                          className="h-3 w-3 shrink-0"
                          strokeWidth={1.5}
                          style={{ color: "var(--ink-secondary)" }}
                          aria-hidden="true"
                        />
                        <span
                          className="font-mono-tabular text-[11.5px] font-semibold"
                          style={{ color: "var(--ink-primary)" }}
                        >
                          #{s.index} {specLine}
                        </span>
                      </div>
                      <div
                        className="mt-0.5 flex flex-wrap items-center gap-1.5 text-[11px]"
                        style={{ color: "var(--ink-meta)" }}
                      >
                        {s.tags.language && (
                          <span className="font-mono-tabular uppercase">{s.tags.language}</span>
                        )}
                        {s.tags.title && <span className="truncate">{s.tags.title}</span>}
                        {s.disposition.attached_pic && (
                          <span style={{ color: "var(--razor-amber)" }}>Cover Art</span>
                        )}
                      </div>
                    </div>
                  </div>

                  {s.codec_type === "audio" && (
                    <button
                      type="button"
                      aria-label={`Monitor audio track #${s.index}`}
                      aria-pressed={isPreviewAudio}
                      onClick={() => onSelectPreviewAudio(s.index)}
                      className="studio-btn studio-btn-ghost h-6.5 w-6.5 shrink-0"
                      style={
                        isPreviewAudio
                          ? {
                              color: "var(--razor-amber)",
                              backgroundColor: "var(--razor-amber-soft)",
                            }
                          : undefined
                      }
                      title="Monitor this audio track in preview"
                    >
                      <Headphones className="h-3.5 w-3.5" strokeWidth={1.5} aria-hidden="true" />
                    </button>
                  )}
                </li>
              );
            })}
          </ul>

          {/* Lossless Rotation (Display Matrix) */}
          <div
            className="mt-4 pt-4"
            style={{ borderTop: "1px solid var(--studio-border)" }}
          >
            <div className="mb-2 flex items-center justify-between">
              <span
                className="text-[11px] font-semibold uppercase tracking-[0.05em]"
                style={{ color: "var(--ink-meta)" }}
              >
                Lossless Rotation
              </span>
              <span
                className="font-mono-tabular text-[11px]"
                style={{ color: "var(--ink-secondary)" }}
              >
                {state.rotation_cw_deg}° CW
              </span>
            </div>
            <div className="grid grid-cols-4 gap-1.5">
              {[0, 90, 180, 270].map((deg) => {
                const active = state.rotation_cw_deg === deg;
                return (
                  <button
                    key={deg}
                    type="button"
                    aria-pressed={active}
                    onClick={() =>
                      onApply({ type: "set_rotation", rotation_cw_deg: deg })
                    }
                    className="studio-btn h-7.5 font-mono-tabular text-[11.5px]"
                    style={
                      active
                        ? {
                            backgroundColor: "var(--razor-amber-soft)",
                            borderColor: "rgba(245, 158, 11, 0.45)",
                            color: "var(--razor-amber)",
                          }
                        : {
                            backgroundColor: "var(--studio-inset)",
                            borderColor: "var(--studio-border)",
                            color: "var(--ink-secondary)",
                          }
                    }
                  >
                    <RotateCw className="h-3 w-3" strokeWidth={1.5} aria-hidden="true" />
                    <span>{deg}°</span>
                  </button>
                );
              })}
            </div>
          </div>
        </Tabs.Content>
      </Tabs.Root>
    </aside>
  );
}
