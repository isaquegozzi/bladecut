import type { OpenMediaResponse, WaveformData } from "./types";

/**
 * Deterministic studio inspection payload matching the real `bframes_hevc_multi.mkv` fixture
 * so Chrome DevTools visual & a11y audits can inspect loaded states outside Tauri runtime.
 */
export function buildDevtoolsInspectionState(): {
  open: OpenMediaResponse;
  waveform: WaveformData;
} {
  const seg1Id = "11111111-1111-4111-8111-111111111111";
  const seg2Id = "22222222-2222-4222-8222-222222222222";

  const open: OpenMediaResponse = {
    media: {
      path: "/media/bframes_hevc_multi.mkv",
      format_name: "matroska,webm",
      canonical_muxer: "matroska",
      duration_sec: 12.021,
      start_time_sec: 0,
      bit_rate: 3142000,
      size_bytes: 4721408,
      streams: [
        {
          index: 0,
          codec_type: "video",
          codec_name: "hevc",
          codec_tag_string: "hvc1",
          profile: "Main",
          level: 93,
          time_base: { num: 1, den: 1000 },
          start_time: 0,
          duration: 12.0,
          bit_rate: 2850000,
          width: 1280,
          height: 720,
          pix_fmt: "yuv420p",
          avg_frame_rate: { num: 30, den: 1 },
          r_frame_rate: { num: 30, den: 1 },
          has_b_frames: 2,
          rotation_cw_deg: 0,
          is_vfr: false,
          sample_fmt: null,
          sample_rate: null,
          channels: null,
          channel_layout: null,
          disposition: {
            default: true,
            forced: false,
            attached_pic: false,
            hearing_impaired: false,
            visual_impaired: false,
          },
          tags: { title: "Main HEVC Video" },
        },
        {
          index: 1,
          codec_type: "audio",
          codec_name: "aac",
          codec_tag_string: null,
          profile: "LC",
          level: null,
          time_base: { num: 1, den: 1000 },
          start_time: 0,
          duration: 12.021,
          bit_rate: 128000,
          width: null,
          height: null,
          pix_fmt: null,
          avg_frame_rate: null,
          r_frame_rate: null,
          has_b_frames: 0,
          rotation_cw_deg: 0,
          is_vfr: false,
          sample_fmt: "fltp",
          sample_rate: 48000,
          channels: 2,
          channel_layout: "stereo",
          disposition: {
            default: true,
            forced: false,
            attached_pic: false,
            hearing_impaired: false,
            visual_impaired: false,
          },
          tags: { language: "eng", title: "English 440Hz" },
        },
        {
          index: 2,
          codec_type: "audio",
          codec_name: "opus",
          codec_tag_string: null,
          profile: null,
          level: null,
          time_base: { num: 1, den: 1000 },
          start_time: 0,
          duration: 12.0,
          bit_rate: 96000,
          width: null,
          height: null,
          pix_fmt: null,
          avg_frame_rate: null,
          r_frame_rate: null,
          has_b_frames: 0,
          rotation_cw_deg: 0,
          is_vfr: false,
          sample_fmt: "flt",
          sample_rate: 48000,
          channels: 2,
          channel_layout: "stereo",
          disposition: {
            default: false,
            forced: false,
            attached_pic: false,
            hearing_impaired: false,
            visual_impaired: false,
          },
          tags: { language: "por", title: "Portuguese 660Hz" },
        },
        {
          index: 3,
          codec_type: "subtitle",
          codec_name: "subrip",
          codec_tag_string: null,
          profile: null,
          level: null,
          time_base: { num: 1, den: 1000 },
          start_time: 0,
          duration: 12.0,
          bit_rate: null,
          width: null,
          height: null,
          pix_fmt: null,
          avg_frame_rate: null,
          r_frame_rate: null,
          has_b_frames: 0,
          rotation_cw_deg: 0,
          is_vfr: false,
          sample_fmt: null,
          sample_rate: null,
          channels: null,
          channel_layout: null,
          disposition: {
            default: false,
            forced: false,
            attached_pic: false,
            hearing_impaired: false,
            visual_impaired: false,
          },
          tags: { language: "eng", title: "English Subtitles" },
        },
      ],
      chapters: [
        { id: 0, start_sec: 0, end_sec: 4, title: "Intro" },
        { id: 1, start_sec: 4, end_sec: 8, title: "Middle Section" },
        { id: 2, start_sec: 8, end_sec: 12, title: "Outro" },
      ],
      tags: { title: "BladeCut HEVC Multi-Track Fixture" },
    },
    keyframes: [0, 2, 4, 6, 8, 10].map((t, i) => ({
      pts_sec: t,
      pts: t * 1000,
      dts: t * 1000,
      byte_offset: i * 750_000,
      frame_index: t * 30,
      is_closed_gop: true,
    })),
    session: {
      state: {
        schema_version: 1,
        source_path: "/media/bframes_hevc_multi.mkv",
        duration_sec: 12.021,
        segments: [
          {
            id: seg1Id,
            start: 0.0,
            end: 4.0,
            label: "Intro Sequence",
            color_index: 0,
            selected: true,
            tags: {},
          },
          {
            id: seg2Id,
            start: 6.0,
            end: 10.0,
            label: "Core Demo Clip",
            color_index: 1,
            selected: true,
            tags: {},
          },
        ],
        active_segment_id: seg1Id,
        stream_overrides: {
          0: { enabled: true, custom_title: null, language: null, disposition_override: null },
          1: { enabled: true, custom_title: null, language: "eng", disposition_override: null },
          2: { enabled: true, custom_title: null, language: "por", disposition_override: null },
          3: { enabled: true, custom_title: null, language: "eng", disposition_override: null },
        },
        rotation_cw_deg: 0,
        cut_mode: "lossless",
        snap_policy: "before",
        export_mode: "separate",
        invert_cut: false,
        preserve_chapters: true,
        metadata_mode: "default",
        filename_template: "{FILENAME}-{CUT_FROM}-{CUT_TO}{SEG_SUFFIX}{EXT}",
      },
      can_undo: true,
      can_redo: false,
      undo_label: "Split segment",
      redo_label: null,
    },
    player: {
      loaded: true,
      playing: false,
      pts_sec: 2.0,
      duration_sec: 12.021,
      rate: 1.0,
      volume: 1.0,
      muted: false,
      frame_seq: 1,
      width: 1280,
      height: 720,
      rotation_cw_deg: 0,
      hw_backend: "cuda",
      active_audio_stream: 1,
    },
  };

  // Deterministic musical envelope waveform matching 12s fixture
  const peaks = Array.from({ length: 720 }, (_, i) => {
    const t = (i / 720) * 12;
    const phrase =
      Math.abs(Math.sin(t * 1.9)) * 0.52 +
      Math.abs(Math.cos(t * 7.3)) * 0.24 +
      0.12;
    const pauseDip = t > 4.2 && t < 5.7 ? 0.08 : 1.0;
    const amp = Math.min(0.95, phrase * pauseDip);
    return { min: -amp, max: amp, rms: amp * 0.62 };
  });

  return {
    open,
    waveform: {
      sample_rate: 16000,
      duration_sec: 12.021,
      samples_per_bin: 266,
      peaks,
      overview: peaks,
    },
  };
}
