import { invoke } from "@tauri-apps/api/core";
import { open as openFileDialog, save as saveFileDialog } from "@tauri-apps/plugin-dialog";
import { revealItemInDir } from "@tauri-apps/plugin-opener";
import type {
  DetectedInterval,
  EditCommand,
  ExportPlanPreview,
  ExportReport,
  MergeCompatibilityIssue,
  OpenMediaResponse,
  PlayerStatus,
  SessionSnapshot,
  ThumbnailDto,
  WaveformData,
} from "./types";

export interface DecodedPreviewPacket {
  seq: number;
  ptsSec: number;
  width: number;
  height: number;
  colorMatrix: 0 | 1 | 2;
  rotationCwDeg: 0 | 90 | 180 | 270;
  isFullRange: boolean;
  yPlane: Uint8Array;
  uPlane: Uint8Array;
  vPlane: Uint8Array;
}

export function isTauriRuntime(): boolean {
  return typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;
}

/**
 * Unpacks the 32-byte little-endian header + tight planar YUV420P payload
 * produced by `bladecut-media::PreviewFrame::to_binary_packet()`.
 */
export function parsePreviewBinaryPacket(buf: ArrayBuffer): DecodedPreviewPacket | null {
  if (buf.byteLength < 32) return null;
  const view = new DataView(buf);
  const seqLo = view.getUint32(0, true);
  const seqHi = view.getUint32(4, true);
  const seq = seqHi * 4294967296 + seqLo;

  const ptsLo = view.getUint32(8, true);
  const ptsHi = view.getInt32(12, true);
  const ptsUs = ptsHi * 4294967296 + ptsLo;

  const width = view.getUint32(16, true);
  const height = view.getUint32(20, true);
  const flags = view.getUint32(28, true);

  const colorMatrix = (flags & 0b11) as 0 | 1 | 2;
  const rotQuad = ((flags >> 2) & 0b11) as 0 | 1 | 2 | 3;
  const rotationCwDeg = (rotQuad * 90) as 0 | 90 | 180 | 270;
  const isFullRange = ((flags >> 6) & 1) === 1;

  const yLen = width * height;
  const uvLen = (width >> 1) * (height >> 1);
  if (width === 0 || height === 0 || buf.byteLength < 32 + yLen + uvLen * 2) {
    return null;
  }

  return {
    seq,
    ptsSec: ptsUs / 1_000_000,
    width,
    height,
    colorMatrix,
    rotationCwDeg,
    isFullRange,
    yPlane: new Uint8Array(buf, 32, yLen),
    uPlane: new Uint8Array(buf, 32 + yLen, uvLen),
    vPlane: new Uint8Array(buf, 32 + yLen + uvLen, uvLen),
  };
}

export const backend = {
  async takeInitialCliFile(): Promise<string | null> {
    if (!isTauriRuntime()) return null;
    return invoke<string | null>("take_initial_cli_file");
  },

  async getProcessTelemetry(): Promise<{ rss_mb: number; pid: number }> {
    if (!isTauriRuntime()) return { rss_mb: 0, pid: 0 };
    return invoke<{ rss_mb: number; pid: number }>("get_process_telemetry");
  },

  async pickMediaFile(): Promise<string | null> {
    if (!isTauriRuntime()) return null;
    const selected = await openFileDialog({
      multiple: false,
      title: "Open Media File",
      filters: [
        {
          name: "Video & Audio",
          extensions: [
            "mp4",
            "mkv",
            "mov",
            "webm",
            "ts",
            "m2ts",
            "avi",
            "flv",
            "m4v",
            "m4a",
            "mp3",
            "wav",
            "flac",
            "opus",
            "ogg",
            "aac",
          ],
        },
        { name: "All Files", extensions: ["*"] },
      ],
    });
    return typeof selected === "string" ? selected : null;
  },

  async pickMultipleMediaFiles(): Promise<string[]> {
    if (!isTauriRuntime()) return [];
    const selected = await openFileDialog({
      multiple: true,
      title: "Select Files to Merge",
    });
    if (Array.isArray(selected)) return selected;
    if (typeof selected === "string") return [selected];
    return [];
  },

  async pickOutputDirectory(defaultPath?: string): Promise<string | null> {
    if (!isTauriRuntime()) return defaultPath ?? null;
    const selected = await openFileDialog({
      directory: true,
      multiple: false,
      defaultPath,
      title: "Choose Export Folder",
    });
    return typeof selected === "string" ? selected : null;
  },

  async pickSaveProjectPath(defaultName: string): Promise<string | null> {
    if (!isTauriRuntime()) return null;
    return saveFileDialog({
      title: "Save BladeCut Project",
      defaultPath: defaultName,
      filters: [{ name: "BladeCut Project", extensions: ["bladecut.json", "json"] }],
    });
  },

  async revealInFolder(path: string): Promise<void> {
    if (!isTauriRuntime()) return;
    await revealItemInDir(path);
  },

  async openMedia(path: string): Promise<OpenMediaResponse> {
    return invoke<OpenMediaResponse>("open_media", { path });
  },

  async closeMedia(): Promise<void> {
    if (!isTauriRuntime()) return;
    await invoke("close_media");
  },

  async pullPreviewFrame(lastSeq: number): Promise<DecodedPreviewPacket | null> {
    if (!isTauriRuntime()) return null;
    const raw = await invoke<ArrayBuffer>("pull_preview_frame", { lastSeq });
    if (!(raw instanceof ArrayBuffer) || raw.byteLength < 32) return null;
    return parsePreviewBinaryPacket(raw);
  },

  async getPlayerStatus(): Promise<PlayerStatus | null> {
    if (!isTauriRuntime()) return null;
    return invoke<PlayerStatus | null>("get_player_status");
  },

  async play(): Promise<void> {
    if (!isTauriRuntime()) return;
    await invoke("player_play");
  },

  async pause(): Promise<void> {
    if (!isTauriRuntime()) return;
    await invoke("player_pause");
  },

  async togglePlay(): Promise<boolean> {
    if (!isTauriRuntime()) return false;
    return invoke<boolean>("player_toggle");
  },

  async seek(seconds: number): Promise<void> {
    if (!isTauriRuntime()) return;
    await invoke("player_seek", { seconds });
  },

  async stepFrame(delta: number): Promise<void> {
    if (!isTauriRuntime()) return;
    await invoke("player_step_frame", { delta });
  },

  async setRate(rate: number): Promise<void> {
    if (!isTauriRuntime()) return;
    await invoke("player_set_rate", { rate });
  },

  async setVolume(volume: number): Promise<void> {
    if (!isTauriRuntime()) return;
    await invoke("player_set_volume", { volume });
  },

  async setMuted(muted: boolean): Promise<void> {
    if (!isTauriRuntime()) return;
    await invoke("player_set_muted", { muted });
  },

  async setAudioStream(streamIndex: number | null): Promise<void> {
    if (!isTauriRuntime()) return;
    await invoke("player_set_audio_stream", { streamIndex });
  },

  async sessionApply(
    command: EditCommand,
    coalesceKey?: string,
  ): Promise<SessionSnapshot> {
    return invoke<SessionSnapshot>("session_apply", {
      command,
      coalesceKey: coalesceKey ?? null,
    });
  },

  async sessionUndo(): Promise<SessionSnapshot> {
    return invoke<SessionSnapshot>("session_undo");
  },

  async sessionRedo(): Promise<SessionSnapshot> {
    return invoke<SessionSnapshot>("session_redo");
  },

  async sessionSetActiveSegment(id: string | null): Promise<SessionSnapshot> {
    return invoke<SessionSnapshot>("session_set_active_segment", { id });
  },

  async saveProject(path: string): Promise<void> {
    await invoke("save_project", { path });
  },

  async getWaveform(audioStreamIndex: number | null): Promise<WaveformData> {
    return invoke<WaveformData>("get_waveform", { audioStreamIndex });
  },

  async getThumbnails(
    startSec: number,
    endSec: number,
    count: number,
  ): Promise<ThumbnailDto[]> {
    return invoke<ThumbnailDto[]>("get_thumbnails", { startSec, endSec, count });
  },

  async detectSilence(
    noiseDb: number,
    minDurationSec: number,
    midpointSplit: boolean,
  ): Promise<DetectedInterval[]> {
    return invoke<DetectedInterval[]>("detect_silence_cmd", {
      noiseDb,
      minDurationSec,
      midpointSplit,
    });
  },

  async detectScenes(threshold: number): Promise<DetectedInterval[]> {
    return invoke<DetectedInterval[]>("detect_scenes_cmd", { threshold });
  },

  async previewExportPlan(outputDir: string): Promise<ExportPlanPreview> {
    return invoke<ExportPlanPreview>("preview_export_plan", { outputDir });
  },

  async executeExport(params: {
    output_dir: string;
    overwrite: boolean;
    faststart: boolean;
    verify_output: boolean;
  }): Promise<ExportReport> {
    return invoke<ExportReport>("execute_export", { params });
  },

  async cancelExport(): Promise<void> {
    if (!isTauriRuntime()) return;
    await invoke("cancel_active_export");
  },

  async extractTracks(
    outputDir: string,
    streamIndices: number[] | null,
  ): Promise<ExportReport> {
    return invoke<ExportReport>("extract_tracks_cmd", {
      outputDir,
      streamIndices,
    });
  },

  async checkMergeFiles(paths: string[]): Promise<MergeCompatibilityIssue[]> {
    return invoke<MergeCompatibilityIssue[]>("check_merge_files", { paths });
  },

  async mergeFiles(
    paths: string[],
    outputPath: string,
    generateChapters: boolean,
    forceIncompatible: boolean,
  ): Promise<ExportReport> {
    return invoke<ExportReport>("merge_files_cmd", {
      paths,
      outputPath,
      generateChapters,
      forceIncompatible,
    });
  },
};
