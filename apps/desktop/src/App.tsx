import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { getCurrentWebview } from "@tauri-apps/api/webview";
import {
  Command as CommandIcon,
  Download,
  FolderOpen,
  GitMerge,
  PanelRight,
  Redo2,
  Scissors,
  Undo2,
  X,
} from "lucide-react";
import { backend, isTauriRuntime } from "@/lib/backend";
import { buildDevtoolsInspectionState } from "@/lib/devtoolsFixture";
import type {
  CutMode,
  EditCommand,
  KeyframeEntry,
  MediaInfo,
  Segment,
  SessionSnapshot,
  ThumbnailDto,
  WaveformData,
} from "@/lib/types";
import { basename, dirname, formatBytes } from "@/lib/utils";
import { CommandPalette } from "@/components/CommandPalette";
import { EmptyStage } from "@/components/EmptyStage";
import { ExportDialog } from "@/components/ExportDialog";
import { InspectorDrawer } from "@/components/InspectorDrawer";
import { MergeDialog } from "@/components/MergeDialog";
import { TimelineCanvas } from "@/components/TimelineCanvas";
import { TransportBar } from "@/components/TransportBar";
import { VideoViewport } from "@/components/VideoViewport";

const RECENT_STORAGE_KEY = "bladecut:recent-files";

function loadRecentFiles(): string[] {
  try {
    const raw = localStorage.getItem(RECENT_STORAGE_KEY);
    if (!raw) return [];
    const parsed = JSON.parse(raw);
    return Array.isArray(parsed) ? parsed.filter((x): x is string => typeof x === "string") : [];
  } catch {
    return [];
  }
}

function saveRecentFile(path: string): string[] {
  const prev = loadRecentFiles().filter((p) => p !== path);
  const next = [path, ...prev].slice(0, 8);
  try {
    localStorage.setItem(RECENT_STORAGE_KEY, JSON.stringify(next));
  } catch {
    // ignore storage errors
  }
  return next;
}

export function App() {
  const [media, setMedia] = useState<MediaInfo | null>(null);
  const [keyframes, setKeyframes] = useState<KeyframeEntry[]>([]);
  const [session, setSession] = useState<SessionSnapshot | null>(null);
  const [waveform, setWaveform] = useState<WaveformData | null>(null);
  const [thumbnails, setThumbnails] = useState<ThumbnailDto[]>([]);
  const [recentFiles, setRecentFiles] = useState<string[]>(() => loadRecentFiles());

  const [playheadSec, setPlayheadSec] = useState<number>(0);
  const [playing, setPlaying] = useState<boolean>(false);
  const [frameTrigger, setFrameTrigger] = useState<number>(0);
  const [rate, setRate] = useState<number>(1.0);
  const [volume, setVolume] = useState<number>(1.0);
  const [muted, setMuted] = useState<boolean>(false);
  const [activeAudioStream, setActiveAudioStream] = useState<number | null>(null);
  const [hwBackend, setHwBackend] = useState<string>("software");
  const [snapToKeyframe, setSnapToKeyframe] = useState<boolean>(true);
  const [zoom, setZoom] = useState<number>(1.0);
  const [viewStartSec, setViewStartSec] = useState<number>(0);

  const [drawerOpen, setDrawerOpen] = useState<boolean>(false);
  const [exportOpen, setExportOpen] = useState<boolean>(false);
  const [mergeOpen, setMergeOpen] = useState<boolean>(false);
  const [paletteOpen, setPaletteOpen] = useState<boolean>(false);

  const [loadingMsg, setLoadingMsg] = useState<string | null>(null);
  const [busyTask, setBusyTask] = useState<string | null>(null);
  const [errorBanner, setErrorBanner] = useState<string | null>(null);
  const [statusToast, setStatusToast] = useState<string | null>(null);

  const thumbDebounceRef = useRef<number | null>(null);

  const durationSec = media?.duration_sec ?? 0;
  const primaryVideo = useMemo(
    () =>
      media?.streams.find((s) => s.codec_type === "video" && !s.disposition.attached_pic) ?? null,
    [media],
  );
  const fps = useMemo(() => {
    const r = primaryVideo?.avg_frame_rate ?? primaryVideo?.r_frame_rate;
    return r && r.den > 0 && r.num > 0 ? r.num / r.den : 30;
  }, [primaryVideo]);

  const showToast = useCallback((msg: string) => {
    setStatusToast(msg);
    window.setTimeout(() => {
      setStatusToast((cur) => (cur === msg ? null : cur));
    }, 3400);
  }, []);

  const openPath = useCallback(async (filePath: string) => {
    setLoadingMsg(`Opening ${basename(filePath)}…`);
    setErrorBanner(null);
    setWaveform(null);
    setThumbnails([]);
    setZoom(1.0);
    setViewStartSec(0);
    try {
      const resp = await backend.openMedia(filePath);
      setMedia(resp.media);
      setKeyframes(resp.keyframes);
      setSession(resp.session);
      setPlayheadSec(resp.player.pts_sec);
      setPlaying(resp.player.playing);
      setFrameTrigger((n) => n + 1);
      setRate(resp.player.rate);
      setHwBackend(resp.player.hw_backend);
      setActiveAudioStream(resp.player.active_audio_stream);
      setRecentFiles(saveRecentFile(filePath));
      setLoadingMsg(null);

      const firstAudio = resp.media.streams.find((s) => s.codec_type === "audio");
      if (firstAudio) {
        backend
          .getWaveform(firstAudio.index)
          .then((wf) => setWaveform(wf))
          .catch(() => {});
      }
    } catch (err) {
      setLoadingMsg(null);
      setErrorBanner(err instanceof Error ? err.message : String(err));
    }
  }, []);

  const loadDevtoolsFixture = useCallback(() => {
    const { open, waveform: wf } = buildDevtoolsInspectionState();
    setMedia(open.media);
    setKeyframes(open.keyframes);
    setSession(open.session);
    setPlayheadSec(open.player.pts_sec);
    setPlaying(false);
    setRate(1.0);
    setHwBackend(open.player.hw_backend);
    setActiveAudioStream(open.player.active_audio_stream);
    setWaveform(wf);
    setThumbnails([]);
    setZoom(1.0);
    setViewStartSec(0);
    setErrorBanner(null);
  }, []);

  // Auto-load CLI file in Tauri OR URL query flags when auditing in DevTools
  useEffect(() => {
    if (isTauriRuntime()) {
      backend
        .takeInitialCliFile()
        .then((cliPath) => {
          if (cliPath) void openPath(cliPath);
        })
        .catch(() => {});
    } else {
      const qs = new URLSearchParams(window.location.search);
      if (qs.get("fixture") === "1") {
        loadDevtoolsFixture();
        if (qs.get("drawer") === "1") setDrawerOpen(true);
        if (qs.get("export") === "1") setExportOpen(true);
      }
    }
  }, [openPath, loadDevtoolsFixture]);

  // Native Tauri 2 drag-and-drop
  useEffect(() => {
    if (!isTauriRuntime()) return;
    let unlisten: (() => void) | undefined;
    getCurrentWebview()
      .onDragDropEvent((event) => {
        if (event.payload.type === "drop" && event.payload.paths.length > 0) {
          void openPath(event.payload.paths[0]);
        }
      })
      .then((fn) => {
        unlisten = fn;
      })
      .catch(() => {});
    return () => {
      if (unlisten) unlisten();
    };
  }, [openPath]);

  // Debounced thumbnail refresh on zoom/pan
  useEffect(() => {
    if (!media || !primaryVideo || !isTauriRuntime() || durationSec <= 0) return;
    if (thumbDebounceRef.current !== null) {
      window.clearTimeout(thumbDebounceRef.current);
    }
    const visDur = durationSec / Math.max(1, zoom);
    const start = viewStartSec;
    const end = Math.min(durationSec, viewStartSec + visDur);
    const delayMs = zoom === 1 && viewStartSec === 0 ? 0 : 220;
    thumbDebounceRef.current = window.setTimeout(() => {
      backend
        .getThumbnails(start, end, 12)
        .then((tiles) => setThumbnails(tiles))
        .catch(() => {});
    }, delayMs);
    return () => {
      if (thumbDebounceRef.current !== null) {
        window.clearTimeout(thumbDebounceRef.current);
      }
    };
  }, [media, primaryVideo, durationSec, zoom, viewStartSec]);

  useEffect(() => {
    if (!playing || !isTauriRuntime()) return;
    const id = window.setInterval(() => {
      backend
        .getPlayerStatus()
        .then((st) => {
          if (st) {
            setPlaying(st.playing);
            setPlayheadSec(st.pts_sec);
          }
        })
        .catch(() => {});
    }, 180);
    return () => window.clearInterval(id);
  }, [playing]);

  const applyCommand = useCallback(
    async (cmd: EditCommand, coalesceKey?: string) => {
      if (!session) return;
      if (!isTauriRuntime()) {
        setSession((prev) => {
          if (!prev) return prev;
          const next = structuredClone(prev);
          switch (cmd.type) {
            case "add_segment":
              next.state.segments.push(cmd.segment);
              next.state.active_segment_id = cmd.segment.id;
              break;
            case "remove_segment":
              next.state.segments = next.state.segments.filter((s) => s.id !== cmd.id);
              if (next.state.active_segment_id === cmd.id) {
                next.state.active_segment_id = next.state.segments[0]?.id ?? null;
              }
              break;
            case "update_segment_bounds": {
              const seg = next.state.segments.find((s) => s.id === cmd.id);
              if (seg) {
                seg.start = cmd.start;
                seg.end = cmd.end;
              }
              break;
            }
            case "split_at": {
              const idx = next.state.segments.findIndex(
                (s) =>
                  s.end !== null && cmd.time_sec > s.start + 0.01 && cmd.time_sec < s.end - 0.01,
              );
              if (idx >= 0) {
                const target = next.state.segments[idx];
                const origEnd = target.end;
                target.end = cmd.time_sec;
                const right: Segment = {
                  id: crypto.randomUUID(),
                  start: cmd.time_sec,
                  end: origEnd,
                  label: `Segment ${next.state.segments.length + 1}`,
                  color_index: (target.color_index + 1) % 6,
                  selected: true,
                  tags: {},
                };
                next.state.segments.splice(idx + 1, 0, right);
                next.state.active_segment_id = right.id;
              }
              break;
            }
            case "rename_segment": {
              const seg = next.state.segments.find((s) => s.id === cmd.id);
              if (seg) seg.label = cmd.label;
              break;
            }
            case "toggle_segment_selected": {
              const seg = next.state.segments.find((s) => s.id === cmd.id);
              if (seg) seg.selected = cmd.selected;
              break;
            }
            case "replace_segments":
              next.state.segments = cmd.segments;
              next.state.active_segment_id = cmd.segments[0]?.id ?? null;
              break;
            case "toggle_stream":
              next.state.stream_overrides[cmd.stream_index] = {
                ...(next.state.stream_overrides[cmd.stream_index] ?? {
                  enabled: true,
                  custom_title: null,
                  language: null,
                  disposition_override: null,
                }),
                enabled: cmd.enabled,
              };
              break;
            case "set_rotation":
              next.state.rotation_cw_deg = cmd.rotation_cw_deg;
              break;
            case "set_cut_mode":
              next.state.cut_mode = cmd.cut_mode;
              break;
            case "set_export_mode":
              next.state.export_mode = cmd.export_mode;
              break;
            case "set_invert_cut":
              next.state.invert_cut = cmd.invert_cut;
              break;
          }
          return next;
        });
        return;
      }
      try {
        const snap = await backend.sessionApply(cmd, coalesceKey);
        setSession(snap);
      } catch (err) {
        setErrorBanner(err instanceof Error ? err.message : String(err));
      }
    },
    [session],
  );

  const handleSeek = useCallback((sec: number) => {
    setPlayheadSec(sec);
    void backend.seek(sec);
    setFrameTrigger((n) => n + 1);
  }, []);

  const handleTogglePlay = useCallback(async () => {
    if (!media) return;
    if (!isTauriRuntime()) {
      setPlaying((p) => !p);
      return;
    }
    const next = await backend.togglePlay();
    setPlaying(next);
    setFrameTrigger((n) => n + 1);
    if (!next) setRate(1.0);
  }, [media]);

  const handleStepFrame = useCallback(
    (delta: number) => {
      if (!media) return;
      setPlaying(false);
      if (!isTauriRuntime()) {
        setPlayheadSec((cur) => Math.max(0, Math.min(durationSec, cur + delta / fps)));
        return;
      }
      void backend.stepFrame(delta);
      setFrameTrigger((n) => n + 1);
    },
    [media, durationSec, fps],
  );

  const handleJumpKeyframe = useCallback(
    (dir: -1 | 1) => {
      if (keyframes.length === 0) return;
      if (dir < 0) {
        const prev = [...keyframes].reverse().find((kf) => kf.pts_sec < playheadSec - 0.02);
        handleSeek(prev ? prev.pts_sec : 0);
      } else {
        const next = keyframes.find((kf) => kf.pts_sec > playheadSec + 0.02);
        handleSeek(next ? next.pts_sec : durationSec);
      }
    },
    [keyframes, playheadSec, durationSec, handleSeek],
  );

  const handleMarkIn = useCallback(() => {
    if (!session) return;
    const active = session.state.segments.find((s) => s.id === session.state.active_segment_id);
    if (!active) return;
    const end = active.end ?? durationSec;
    const nextStart = Math.min(playheadSec, end - 0.05);
    void applyCommand({
      type: "update_segment_bounds",
      id: active.id,
      start: Math.max(0, nextStart),
      end,
    });
  }, [session, durationSec, playheadSec, applyCommand]);

  const handleMarkOut = useCallback(() => {
    if (!session) return;
    const active = session.state.segments.find((s) => s.id === session.state.active_segment_id);
    if (!active) return;
    const nextEnd = Math.max(playheadSec, active.start + 0.05);
    void applyCommand({
      type: "update_segment_bounds",
      id: active.id,
      start: active.start,
      end: Math.min(durationSec, nextEnd),
    });
  }, [session, durationSec, playheadSec, applyCommand]);

  const handleSplit = useCallback(() => {
    if (!session) return;
    void applyCommand({ type: "split_at", time_sec: playheadSec });
  }, [session, playheadSec, applyCommand]);

  const handleUndo = useCallback(async () => {
    if (!session?.can_undo || !isTauriRuntime()) return;
    try {
      setSession(await backend.sessionUndo());
    } catch {
      // ignore
    }
  }, [session]);

  const handleRedo = useCallback(async () => {
    if (!session?.can_redo || !isTauriRuntime()) return;
    try {
      setSession(await backend.sessionRedo());
    } catch {
      // ignore
    }
  }, [session]);

  const handleOpenPicker = useCallback(async () => {
    const picked = await backend.pickMediaFile();
    if (picked) await openPath(picked);
  }, [openPath]);

  const handleDetectSilence = useCallback(
    async (noiseDb: number, minDur: number, midpointSplit: boolean) => {
      if (!media || !isTauriRuntime()) {
        showToast("Silence detection runs on native media files");
        return;
      }
      setBusyTask("silence");
      try {
        const intervals = await backend.detectSilence(noiseDb, minDur, midpointSplit);
        if (intervals.length === 0) {
          showToast("No silence pauses matched threshold");
          return;
        }
        const segs: Segment[] = intervals.map((iv, idx) => ({
          id: crypto.randomUUID(),
          start: iv.start_sec,
          end: iv.end_sec,
          label: iv.label,
          color_index: idx % 6,
          selected: true,
          tags: {},
        }));
        await applyCommand({ type: "replace_segments", segments: segs });
        if (!midpointSplit) {
          await applyCommand({ type: "set_invert_cut", invert_cut: true });
        }
        showToast(`Detected ${segs.length} silence interval(s)`);
      } catch (err) {
        setErrorBanner(err instanceof Error ? err.message : String(err));
      } finally {
        setBusyTask(null);
      }
    },
    [media, applyCommand, showToast],
  );

  const handleDetectScenes = useCallback(
    async (threshold: number) => {
      if (!media || !isTauriRuntime()) {
        showToast("Scene detection runs on native media files");
        return;
      }
      setBusyTask("scenes");
      try {
        const intervals = await backend.detectScenes(threshold);
        if (intervals.length === 0) {
          showToast("No scene cuts detected");
          return;
        }
        const segs: Segment[] = intervals.map((iv, idx) => ({
          id: crypto.randomUUID(),
          start: iv.start_sec,
          end: iv.end_sec,
          label: iv.label,
          color_index: idx % 6,
          selected: true,
          tags: {},
        }));
        await applyCommand({ type: "replace_segments", segments: segs });
        showToast(`Detected ${segs.length} scene segment(s)`);
      } catch (err) {
        setErrorBanner(err instanceof Error ? err.message : String(err));
      } finally {
        setBusyTask(null);
      }
    },
    [media, applyCommand, showToast],
  );

  const handleExtractTracks = useCallback(async () => {
    if (!media || !session || !isTauriRuntime()) {
      showToast("Track extraction runs on native media files");
      return;
    }
    const dir = await backend.pickOutputDirectory(dirname(media.path));
    if (!dir) return;
    setBusyTask("extract");
    try {
      const enabledIndices = media.streams
        .filter((s) => session.state.stream_overrides[s.index]?.enabled ?? true)
        .map((s) => s.index);
      const rep = await backend.extractTracks(dir, enabledIndices);
      showToast(`Extracted ${rep.output_paths.length} track(s) in ${rep.elapsed_ms} ms`);
    } catch (err) {
      setErrorBanner(err instanceof Error ? err.message : String(err));
    } finally {
      setBusyTask(null);
    }
  }, [media, session, showToast]);

  const handleSaveProject = useCallback(async () => {
    if (!media || !isTauriRuntime()) return;
    const defaultName = `${basename(media.path).replace(/\.[^.]+$/, "")}.bladecut.json`;
    const target = await backend.pickSaveProjectPath(defaultName);
    if (!target) return;
    try {
      await backend.saveProject(target);
      showToast(`Saved project ${basename(target)}`);
    } catch (err) {
      setErrorBanner(err instanceof Error ? err.message : String(err));
    }
  }, [media, showToast]);

  const handlePaletteAction = useCallback(
    (action: string) => {
      switch (action) {
        case "open":
          void handleOpenPicker();
          break;
        case "merge":
          setMergeOpen(true);
          break;
        case "export":
          if (media) setExportOpen(true);
          break;
        case "save_project":
          void handleSaveProject();
          break;
        case "split":
          handleSplit();
          break;
        case "toggle_smart_cut":
          if (session) {
            void applyCommand({
              type: "set_cut_mode",
              cut_mode: session.state.cut_mode === "lossless" ? "smart_cut" : "lossless",
            });
          }
          break;
        case "toggle_snap":
          setSnapToKeyframe((s) => !s);
          break;
        case "detect_silence":
          setDrawerOpen(true);
          void handleDetectSilence(-48, 1.5, false);
          break;
        case "detect_scenes":
          setDrawerOpen(true);
          void handleDetectScenes(0.3);
          break;
        case "extract_tracks":
          void handleExtractTracks();
          break;
        case "rotate_90":
          if (session) {
            void applyCommand({
              type: "set_rotation",
              rotation_cw_deg: (session.state.rotation_cw_deg + 90) % 360,
            });
          }
          break;
        case "toggle_inspector":
          setDrawerOpen((o) => !o);
          break;
        case "undo":
          void handleUndo();
          break;
        case "redo":
          void handleRedo();
          break;
      }
    },
    [
      media,
      session,
      handleOpenPicker,
      handleSaveProject,
      handleSplit,
      applyCommand,
      handleDetectSilence,
      handleDetectScenes,
      handleExtractTracks,
      handleUndo,
      handleRedo,
    ],
  );

  // Native NLE Keyboard Shortcuts (0ms instant response)
  useEffect(() => {
    const onKeyDown = (e: KeyboardEvent) => {
      const mod = e.ctrlKey || e.metaKey;
      if (mod && e.key.toLowerCase() === "k") {
        e.preventDefault();
        setPaletteOpen((o) => !o);
        return;
      }
      if (mod && e.key.toLowerCase() === "e" && media) {
        e.preventDefault();
        setExportOpen(true);
        return;
      }
      if (mod && e.key.toLowerCase() === "o") {
        e.preventDefault();
        void handleOpenPicker();
        return;
      }

      const target = e.target as HTMLElement | null;
      if (
        paletteOpen ||
        exportOpen ||
        mergeOpen ||
        (target &&
          (target.tagName === "INPUT" ||
            target.tagName === "TEXTAREA" ||
            target.isContentEditable))
      ) {
        return;
      }

      if (mod && e.key.toLowerCase() === "z") {
        e.preventDefault();
        if (e.shiftKey) void handleRedo();
        else void handleUndo();
        return;
      }

      if (!media) return;

      switch (e.key) {
        case " ":
          e.preventDefault();
          void handleTogglePlay();
          break;
        case "k":
        case "K":
          e.preventDefault();
          setPlaying(false);
          setRate(1.0);
          void backend.pause();
          void backend.setRate(1.0);
          break;
        case "l":
        case "L": {
          e.preventDefault();
          const nextR = playing && rate >= 1 ? Math.min(4, rate * 2) : 1;
          setRate(nextR);
          setPlaying(true);
          void backend.setRate(nextR);
          void backend.play();
          break;
        }
        case "j":
        case "J": {
          e.preventDefault();
          const nextR = playing && rate <= -1 ? Math.max(-4, rate * 2) : -1;
          setRate(nextR);
          setPlaying(true);
          void backend.setRate(nextR);
          void backend.play();
          break;
        }
        case "i":
        case "I":
          e.preventDefault();
          handleMarkIn();
          break;
        case "o":
        case "O":
          e.preventDefault();
          handleMarkOut();
          break;
        case "s":
        case "S":
          e.preventDefault();
          handleSplit();
          break;
        case "ArrowLeft":
          e.preventDefault();
          if (e.shiftKey) handleJumpKeyframe(-1);
          else handleStepFrame(-1);
          break;
        case "ArrowRight":
          e.preventDefault();
          if (e.shiftKey) handleJumpKeyframe(1);
          else handleStepFrame(1);
          break;
        case "Delete":
        case "Backspace":
          if (session && session.state.segments.length > 1 && session.state.active_segment_id) {
            e.preventDefault();
            void applyCommand({
              type: "remove_segment",
              id: session.state.active_segment_id,
            });
          }
          break;
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [
    media,
    playing,
    rate,
    session,
    paletteOpen,
    exportOpen,
    mergeOpen,
    handleOpenPicker,
    handleTogglePlay,
    handleMarkIn,
    handleMarkOut,
    handleSplit,
    handleStepFrame,
    handleJumpKeyframe,
    handleUndo,
    handleRedo,
    applyCommand,
  ]);

  return (
    <div
      className="flex h-full w-full flex-col overflow-hidden"
      style={{ backgroundColor: "var(--studio-canvas)", color: "var(--ink-primary)" }}
    >
      {/* Top Studio Header (44px) */}
      <header
        className="flex h-11 shrink-0 items-center justify-between gap-3 px-3.5"
        style={{
          backgroundColor: "var(--studio-panel)",
          borderBottom: "1px solid var(--studio-border)",
        }}
      >
        <div className="flex min-w-0 flex-1 items-center gap-2.5 overflow-hidden">
          <div className="flex shrink-0 items-center gap-2">
            <span
              className="flex h-6 w-6 items-center justify-center rounded-[5px]"
              style={{
                backgroundColor: "var(--studio-canvas)",
                border: "1px solid var(--studio-border-strong)",
              }}
              aria-hidden="true"
            >
              <Scissors
                className="h-3.5 w-3.5"
                strokeWidth={1.75}
                style={{ color: "var(--razor-amber)" }}
              />
            </span>
            <span className="text-[13px] font-semibold tracking-[-0.02em]">BladeCut</span>
          </div>

          {media && (
            <>
              <span aria-hidden="true" style={{ color: "var(--ink-disabled)" }}>
                /
              </span>
              <span
                className="max-w-[240px] truncate text-[13px] font-medium"
                style={{ color: "var(--ink-primary)" }}
                title={media.path}
              >
                {basename(media.path)}
              </span>

              <div
                className="hidden shrink-0 items-center gap-1.5 rounded-[var(--radius-sm)] px-2 py-0.5 font-mono-tabular text-[11px] xl:flex"
                style={{
                  backgroundColor: "var(--studio-inset)",
                  border: "1px solid var(--studio-border)",
                  color: "var(--ink-secondary)",
                }}
              >
                <span>{media.canonical_muxer.toUpperCase()}</span>
                {primaryVideo && (
                  <>
                    <span style={{ color: "var(--ink-disabled)" }}>·</span>
                    <span>{primaryVideo.codec_name.toUpperCase()}</span>
                    {primaryVideo.width && primaryVideo.height && (
                      <>
                        <span style={{ color: "var(--ink-disabled)" }}>·</span>
                        <span>
                          {primaryVideo.width}×{primaryVideo.height}
                        </span>
                      </>
                    )}
                    <span style={{ color: "var(--ink-disabled)" }}>·</span>
                    <span>{fps.toFixed(fps % 1 === 0 ? 0 : 2)}fps</span>
                  </>
                )}
                <span style={{ color: "var(--ink-disabled)" }}>·</span>
                <span>{formatBytes(media.size_bytes)}</span>
              </div>
            </>
          )}
        </div>

        <div className="flex shrink-0 items-center gap-1.5">
          <button
            type="button"
            onClick={() => setMergeOpen(true)}
            aria-label="Merge media files"
            className="studio-btn studio-btn-ghost h-7.5 px-2.5 text-[12px]"
          >
            <GitMerge className="h-3.5 w-3.5" strokeWidth={1.5} aria-hidden="true" />
            <span className="hidden sm:inline">Merge</span>
          </button>

          {media && (
            <>
              <button
                type="button"
                onClick={() => void handleOpenPicker()}
                aria-label="Open another media file"
                className="studio-btn studio-btn-ghost h-7.5 px-2.5 text-[12px]"
              >
                <FolderOpen className="h-3.5 w-3.5" strokeWidth={1.5} aria-hidden="true" />
                <span className="hidden sm:inline">Open</span>
              </button>

              <button
                type="button"
                aria-label="Undo"
                disabled={!session?.can_undo}
                onClick={() => void handleUndo()}
                className="studio-btn studio-btn-ghost h-7.5 w-7.5"
              >
                <Undo2 className="h-3.5 w-3.5" strokeWidth={1.5} aria-hidden="true" />
              </button>
              <button
                type="button"
                aria-label="Redo"
                disabled={!session?.can_redo}
                onClick={() => void handleRedo()}
                className="studio-btn studio-btn-ghost h-7.5 w-7.5"
              >
                <Redo2 className="h-3.5 w-3.5" strokeWidth={1.5} aria-hidden="true" />
              </button>

              <button
                type="button"
                aria-label="Open command palette"
                onClick={() => setPaletteOpen(true)}
                className="studio-btn studio-btn-surface hidden h-7.5 px-2 text-[11.5px] sm:inline-flex"
              >
                <CommandIcon className="h-3 w-3" strokeWidth={1.5} aria-hidden="true" />
                <span style={{ color: "var(--ink-secondary)" }}>K</span>
              </button>

              <button
                type="button"
                aria-label="Toggle segments and tracks inspector"
                aria-pressed={drawerOpen}
                onClick={() => setDrawerOpen((o) => !o)}
                className="studio-btn studio-btn-surface h-7.5 px-2.5 text-[12px]"
                style={
                  drawerOpen
                    ? {
                        borderColor: "rgba(59, 130, 246, 0.45)",
                        color: "var(--select-blue-ink)",
                      }
                    : undefined
                }
              >
                <PanelRight className="h-3.5 w-3.5" strokeWidth={1.5} aria-hidden="true" />
                <span className="hidden md:inline">Inspector</span>
              </button>

              <button
                type="button"
                onClick={() => setExportOpen(true)}
                className="studio-btn studio-btn-amber h-7.5 px-3 text-[12px]"
              >
                <Download className="h-3.5 w-3.5" strokeWidth={1.8} aria-hidden="true" />
                <span>Export</span>
              </button>
            </>
          )}
        </div>
      </header>

      {errorBanner && (
        <div
          role="alert"
          className="flex items-center justify-between gap-3 px-4 py-2 text-[12px]"
          style={{
            backgroundColor: "var(--status-danger-bg)",
            borderBottom: "1px solid rgba(248, 113, 113, 0.3)",
            color: "var(--status-danger)",
          }}
        >
          <span className="truncate">{errorBanner}</span>
          <button
            type="button"
            aria-label="Dismiss error"
            onClick={() => setErrorBanner(null)}
            className="studio-btn studio-btn-ghost h-6 w-6"
          >
            <X className="h-3.5 w-3.5" strokeWidth={1.5} aria-hidden="true" />
          </button>
        </div>
      )}

      {loadingMsg ? (
        <main className="flex flex-1 items-center justify-center">
          <div className="flex flex-col items-center gap-2">
            <span className="text-[13px] font-medium" style={{ color: "var(--ink-primary)" }}>
              {loadingMsg}
            </span>
            <span className="font-mono-tabular text-[11px]" style={{ color: "var(--ink-meta)" }}>
              Indexing container & keyframes via libavformat…
            </span>
          </div>
        </main>
      ) : !media || !session ? (
        <EmptyStage
          recentFiles={recentFiles}
          onOpenPicker={() => void handleOpenPicker()}
          onOpenPath={(p) => void openPath(p)}
          showDemoOption={!isTauriRuntime()}
          onLoadDemo={loadDevtoolsFixture}
        />
      ) : (
        <div className="flex flex-1 min-h-0 flex-col overflow-hidden">
          {/* Upper Stage: Video Monitor + Optional Retractable Inspector Drawer */}
          <div className="flex flex-1 min-h-0 overflow-hidden">
            <main className="flex flex-1 min-w-0 min-h-0 overflow-hidden">
              <VideoViewport
                mediaLoaded={true}
                isAudioOnly={!primaryVideo}
                playing={playing}
                frameTrigger={frameTrigger}
                rotationCwDeg={session.state.rotation_cw_deg}
                playheadSec={playheadSec}
                durationSec={durationSec}
                videoWidth={primaryVideo?.width ?? 1280}
                videoHeight={primaryVideo?.height ?? 720}
                hwBackend={hwBackend}
                onPtsUpdate={setPlayheadSec}
              />
            </main>

            {drawerOpen && (
              <InspectorDrawer
                media={media}
                session={session}
                playheadSec={playheadSec}
                activeAudioStream={activeAudioStream}
                busyTask={busyTask}
                onApply={(cmd) => void applyCommand(cmd)}
                onSelectSegment={(id) => {
                  if (isTauriRuntime()) {
                    void backend.sessionSetActiveSegment(id).then(setSession);
                  } else {
                    setSession((prev) =>
                      prev ? { ...prev, state: { ...prev.state, active_segment_id: id } } : prev,
                    );
                  }
                }}
                onSeek={handleSeek}
                onSelectPreviewAudio={(idx) => {
                  setActiveAudioStream(idx);
                  void backend.setAudioStream(idx);
                  if (isTauriRuntime()) {
                    backend
                      .getWaveform(idx)
                      .then((wf) => setWaveform(wf))
                      .catch(() => {});
                  }
                }}
                onDetectSilence={(db, minD, mid) => void handleDetectSilence(db, minD, mid)}
                onDetectScenes={(th) => void handleDetectScenes(th)}
                onExtractTracks={() => void handleExtractTracks()}
              />
            )}
          </div>

          <TransportBar
            playheadSec={playheadSec}
            durationSec={durationSec}
            fps={fps}
            playing={playing}
            rate={rate}
            muted={muted}
            volume={volume}
            cutMode={session.state.cut_mode}
            snapToKeyframe={snapToKeyframe}
            zoom={zoom}
            onTogglePlay={() => void handleTogglePlay()}
            onStepFrame={handleStepFrame}
            onJumpKeyframe={handleJumpKeyframe}
            onMarkIn={handleMarkIn}
            onMarkOut={handleMarkOut}
            onSplit={handleSplit}
            onCutModeChange={(mode: CutMode) =>
              void applyCommand({ type: "set_cut_mode", cut_mode: mode })
            }
            onToggleSnap={() => setSnapToKeyframe((s) => !s)}
            onToggleMute={() => {
              const next = !muted;
              setMuted(next);
              void backend.setMuted(next);
            }}
            onVolumeChange={(v) => {
              setVolume(v);
              if (muted && v > 0) {
                setMuted(false);
                void backend.setMuted(false);
              }
              void backend.setVolume(v);
            }}
            onZoomChange={(nextZ) => {
              const vis = durationSec / nextZ;
              const centered = Math.max(0, Math.min(durationSec - vis, playheadSec - vis / 2));
              setZoom(nextZ);
              setViewStartSec(centered);
            }}
            onZoomFit={() => {
              setZoom(1.0);
              setViewStartSec(0);
            }}
          />

          <TimelineCanvas
            durationSec={durationSec}
            playheadSec={playheadSec}
            segments={session.state.segments}
            activeSegmentId={session.state.active_segment_id}
            keyframes={keyframes}
            chapters={media.chapters}
            waveform={waveform}
            thumbnails={thumbnails}
            snapToKeyframe={snapToKeyframe}
            snapPolicy={session.state.snap_policy}
            invertCut={session.state.invert_cut}
            zoom={zoom}
            viewStartSec={viewStartSec}
            onViewChange={(z, s) => {
              setZoom(z);
              setViewStartSec(s);
            }}
            onSeek={handleSeek}
            onSelectSegment={(id) => {
              if (isTauriRuntime()) {
                void backend.sessionSetActiveSegment(id).then(setSession);
              } else {
                setSession((prev) =>
                  prev ? { ...prev, state: { ...prev.state, active_segment_id: id } } : prev,
                );
              }
            }}
            onUpdateSegmentBounds={(id, start, end, key) =>
              void applyCommand({ type: "update_segment_bounds", id, start, end }, key)
            }
          />
        </div>
      )}

      {media && session && (
        <ExportDialog
          open={exportOpen}
          onOpenChange={setExportOpen}
          media={media}
          session={session}
          onApply={(cmd) => void applyCommand(cmd)}
        />
      )}

      <MergeDialog open={mergeOpen} onOpenChange={setMergeOpen} />

      <CommandPalette
        open={paletteOpen}
        onOpenChange={setPaletteOpen}
        hasMedia={Boolean(media)}
        onAction={handlePaletteAction}
      />

      {statusToast && (
        <div
          role="status"
          aria-live="polite"
          className="fixed right-4 bottom-4 z-40 rounded-[var(--radius-md)] px-3 py-2 text-[12px] font-medium"
          style={{
            backgroundColor: "var(--studio-control)",
            border: "1px solid var(--studio-border-strong)",
            color: "var(--ink-primary)",
            boxShadow: "0 10px 30px rgba(0,0,0,0.45)",
          }}
        >
          {statusToast}
        </div>
      )}
    </div>
  );
}
