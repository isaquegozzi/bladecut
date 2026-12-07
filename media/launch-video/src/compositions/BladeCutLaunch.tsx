import React from "react";
import {
  AbsoluteFill,
  Audio,
  Easing,
  OffthreadVideo,
  Sequence,
  interpolate,
  spring,
  staticFile,
  useCurrentFrame,
  useVideoConfig,
} from "remotion";
import {
  BladeMark,
  MaskedLine,
  MetricComparisonRow,
  StudioPill,
  TabularCounter,
} from "../components/StudioMotion";
import { SPRING_CRISP, SPRING_SMOOTH, STUDIO } from "../tokens";
import type { BenchmarkResults } from "../types";

export interface BladeCutLaunchProps extends BenchmarkResults {
  orientation?: "16x9" | "9x16";
}

// 5-Beat Timing (60fps, total = 38s = 2280 frames)
const BEAT1_START = 0;
const BEAT1_DUR = 240; // 0.0s - 4.0s: Hook
const BEAT2_START = 240;
const BEAT2_DUR = 420; // 4.0s - 11.0s: The Pain (LosslessCut Electron real measurements)
const BEAT3_START = 660;
const BEAT3_DUR = 540; // 11.0s - 20.0s: The Reveal (Head-to-head BladeCut Rust deltas)
const BEAT4_START = 1200;
const BEAT4_DUR = 840; // 20.0s - 34.0s: Real 60fps Product in Action
const BEAT5_START = 2040;
const BEAT5_DUR = 240; // 34.0s - 38.0s: Clean Studio Outro

const BeatFade: React.FC<{
  durationInFrames: number;
  fadeIn?: number;
  fadeOut?: number;
  children: React.ReactNode;
}> = ({ durationInFrames, fadeIn = 14, fadeOut = 16, children }) => {
  const frame = useCurrentFrame();
  const inOp =
    fadeIn > 0
      ? interpolate(frame, [0, fadeIn], [0, 1], {
          extrapolateLeft: "clamp",
          extrapolateRight: "clamp",
        })
      : 1;
  const outOp =
    fadeOut > 0
      ? interpolate(frame, [durationInFrames - fadeOut, durationInFrames], [1, 0], {
          extrapolateLeft: "clamp",
          extrapolateRight: "clamp",
        })
      : 1;

  return (
    <AbsoluteFill style={{ opacity: Math.min(inOp, outOp) }}>
      {children}
    </AbsoluteFill>
  );
};

// Beat 1: Hook — "46k★ Electron video cutter. Rebuilt in Rust."
const Beat1Hook: React.FC<{ vertical: boolean }> = ({ vertical }) => {
  const frame = useCurrentFrame();
  const { fps } = useVideoConfig();

  const lineProg = interpolate(frame, [8, 42], [0, 1], {
    extrapolateLeft: "clamp",
    extrapolateRight: "clamp",
    easing: Easing.out(Easing.cubic),
  });
  const badgeEnter = spring({
    frame: Math.max(0, frame - 4),
    fps,
    config: SPRING_CRISP,
  });
  const footerOp = interpolate(frame, [70, 96], [0, 1], {
    extrapolateLeft: "clamp",
    extrapolateRight: "clamp",
  });

  return (
    <BeatFade durationInFrames={BEAT1_DUR} fadeIn={8} fadeOut={18}>
      <AbsoluteFill
        style={{
          backgroundColor: STUDIO.canvas,
          padding: vertical ? "140px 64px" : "96px 128px",
          justifyContent: "center",
        }}
      >
        {/* Subtle technical studio hairline frame */}
        <div
          style={{
            position: "absolute",
            inset: vertical ? "72px 36px" : "44px 56px",
            border: `1px solid ${STUDIO.border}`,
            borderRadius: 14,
            pointerEvents: "none",
          }}
        />

        <div
          style={{
            display: "flex",
            flexDirection: "column",
            gap: vertical ? 32 : 26,
            maxWidth: vertical ? 950 : 1480,
          }}
        >
          <div
            style={{
              display: "flex",
              alignItems: "center",
              gap: 16,
              opacity: badgeEnter,
              transform: `translateY(${interpolate(badgeEnter, [0, 1], [12, 0])}px)`,
            }}
          >
            <BladeMark size={vertical ? 48 : 44} />
            <StudioPill
              label="CLEAN-ROOM REWRITE · MIT / APACHE-2.0"
              dotColor={STUDIO.amber}
              fontSize={vertical ? 15 : 14}
            />
          </div>

          {/* Crisp razor cut rule */}
          <div
            style={{
              width: vertical ? "100%" : 720,
              height: 2,
              backgroundColor: STUDIO.border,
              overflow: "hidden",
            }}
          >
            <div
              style={{
                width: `${lineProg * 100}%`,
                height: "100%",
                backgroundColor: STUDIO.amber,
              }}
            />
          </div>

          <div style={{ display: "flex", flexDirection: "column", gap: 6 }}>
            <MaskedLine
              delay={18}
              style={{
                fontFamily: STUDIO.fontSans,
                fontSize: vertical ? 72 : 84,
                fontWeight: 700,
                lineHeight: 1.06,
                letterSpacing: "-0.035em",
                color: STUDIO.inkPrimary,
              }}
            >
              46k★ Electron video cutter.
            </MaskedLine>

            <MaskedLine
              delay={36}
              style={{
                fontFamily: STUDIO.fontSans,
                fontSize: vertical ? 72 : 84,
                fontWeight: 700,
                lineHeight: 1.06,
                letterSpacing: "-0.035em",
                color: STUDIO.inkPrimary,
              }}
            >
              Rebuilt in{" "}
              <span style={{ color: STUDIO.amber }}>Rust.</span>
            </MaskedLine>
          </div>

          <div
            style={{
              opacity: footerOp,
              display: "flex",
              flexWrap: "wrap",
              alignItems: "center",
              gap: 16,
              marginTop: 10,
              fontFamily: STUDIO.fontMono,
              fontSize: vertical ? 17 : 16,
              color: STUDIO.inkMeta,
              letterSpacing: "0.02em",
            }}
          >
            <span>IN-PROCESS LIBAVFORMAT</span>
            <span style={{ color: STUDIO.inkMuted }}>·</span>
            <span>WEBGL2 YUV420P</span>
            <span style={{ color: STUDIO.inkMuted }}>·</span>
            <span>SURGICAL SMART CUT</span>
          </div>
        </div>
      </AbsoluteFill>
    </BeatFade>
  );
};

// Beat 2: The Pain — Real LosslessCut Electron v3.70.2 benchmarks
const Beat2Pain: React.FC<{ data: BenchmarkResults; vertical: boolean }> = ({
  data,
  vertical,
}) => {
  const frame = useCurrentFrame();
  const { fps } = useVideoConfig();
  const lc = data.losslesscut_electron;

  const cards = [
    {
      label: "UNPACKED FOOTPRINT",
      value: lc.unpacked_size_mb,
      decimals: 1,
      suffix: " MB",
      detail: `${lc.installer_size_mb.toFixed(1)} MB AppImage · Bundled Chromium + FFmpeg`,
      barPct: 95,
    },
    {
      label: "COLD START TO WINDOW",
      value: lc.cold_start_ms,
      decimals: 0,
      suffix: " ms",
      detail: "3-trial median · Isolated fresh launch on Wayland",
      barPct: 88,
    },
    {
      label: "HEVC MKV PREVIEW CPU",
      value: lc.active_cpu_percent,
      decimals: 1,
      suffix: "%",
      detail: "Chromium cannot decode MKV/HEVC -> HTML5 transcode load",
      barPct: 82,
    },
    {
      label: "PROCESS TREE MEMORY",
      value: lc.idle_ram_mb,
      decimals: 1,
      suffix: " MB",
      detail: `${lc.idle_pss_mb.toFixed(1)} MB PSS · ${lc.process_count} OS processes spawned`,
      barPct: 90,
    },
  ];

  const footOp = interpolate(frame, [90, 115], [0, 1], {
    extrapolateLeft: "clamp",
    extrapolateRight: "clamp",
  });

  return (
    <BeatFade durationInFrames={BEAT2_DUR} fadeIn={14} fadeOut={18}>
      <AbsoluteFill
        style={{
          backgroundColor: STUDIO.canvas,
          padding: vertical ? "115px 56px 96px" : "74px 104px 64px",
          justifyContent: "space-between",
        }}
      >
        <div style={{ display: "flex", flexDirection: "column", gap: 14 }}>
          <StudioPill
            label={`BASELINE · LOSSLESSCUT ${lc.version.toUpperCase()} (ELECTRON)`}
            dotColor={STUDIO.danger}
            borderColor={STUDIO.dangerBorder}
            bgColor={STUDIO.dangerSoft}
            textColor={STUDIO.danger}
            fontSize={vertical ? 15 : 14}
          />
          <MaskedLine
            delay={8}
            style={{
              fontFamily: STUDIO.fontSans,
              fontSize: vertical ? 50 : 54,
              fontWeight: 700,
              letterSpacing: "-0.03em",
              lineHeight: 1.1,
              color: STUDIO.inkPrimary,
            }}
          >
            The cost of shipping Chromium for a media cutter.
          </MaskedLine>
        </div>

        <div
          style={{
            display: "grid",
            gridTemplateColumns: vertical ? "1fr" : "1fr 1fr",
            gap: vertical ? 22 : 24,
            marginTop: vertical ? 24 : 18,
            marginBottom: vertical ? 24 : 18,
          }}
        >
          {cards.map((card, idx) => {
            const delay = 20 + idx * 14;
            const enter = spring({
              frame: Math.max(0, frame - delay),
              fps,
              config: SPRING_CRISP,
            });
            const barP = interpolate(frame - (delay + 8), [0, 44], [0, 1], {
              extrapolateLeft: "clamp",
              extrapolateRight: "clamp",
              easing: Easing.out(Easing.cubic),
            });

            return (
              <div
                key={card.label}
                style={{
                  opacity: enter,
                  transform: `translateY(${interpolate(enter, [0, 1], [20, 0])}px)`,
                  backgroundColor: STUDIO.panel,
                  border: `1px solid ${STUDIO.border}`,
                  borderRadius: 12,
                  padding: vertical ? "28px 30px" : "30px 32px",
                  display: "flex",
                  flexDirection: "column",
                  gap: vertical ? 12 : 14,
                }}
              >
                <span
                  style={{
                    fontFamily: STUDIO.fontMono,
                    fontSize: vertical ? 15 : 13.5,
                    fontWeight: 600,
                    letterSpacing: "0.07em",
                    color: STUDIO.inkMeta,
                  }}
                >
                  {card.label}
                </span>

                <TabularCounter
                  to={card.value}
                  delay={delay + 4}
                  durationFrames={44}
                  decimals={card.decimals}
                  suffix={card.suffix}
                  style={{
                    fontSize: vertical ? 56 : 60,
                    fontWeight: 700,
                    letterSpacing: "-0.03em",
                    lineHeight: 1.05,
                    color: STUDIO.inkPrimary,
                  }}
                />

                <div
                  style={{
                    width: "100%",
                    height: 6,
                    borderRadius: 3,
                    backgroundColor: STUDIO.inset,
                    overflow: "hidden",
                  }}
                >
                  <div
                    style={{
                      width: `${barP * card.barPct}%`,
                      height: "100%",
                      backgroundColor: STUDIO.danger,
                      opacity: 0.78,
                      borderRadius: 3,
                    }}
                  />
                </div>

                <span
                  style={{
                    fontFamily: STUDIO.fontSans,
                    fontSize: vertical ? 17 : 15,
                    color: STUDIO.inkSecondary,
                  }}
                >
                  {card.detail}
                </span>
              </div>
            );
          })}
        </div>

        <div
          style={{
            opacity: footOp,
            display: "flex",
            justifyContent: "space-between",
            alignItems: "center",
            flexWrap: "wrap",
            gap: 12,
            borderTop: `1px solid ${STUDIO.border}`,
            paddingTop: 18,
            fontFamily: STUDIO.fontMono,
            fontSize: vertical ? 14 : 13.5,
            color: STUDIO.inkMeta,
          }}
        >
          <span>
            HARDWARE: {data.environment.cpu.replace(" with Radeon Graphics", "")} ·{" "}
            {data.environment.gpu}
          </span>
          <span>SOURCE: benchmarks/results.json</span>
        </div>
      </AbsoluteFill>
    </BeatFade>
  );
};

// Beat 3: The Reveal — BladeCut Rust vs LosslessCut Electron side-by-side
const Beat3Reveal: React.FC<{ data: BenchmarkResults; vertical: boolean }> = ({
  data,
  vertical,
}) => {
  const frame = useCurrentFrame();
  const lc = data.losslesscut_electron;
  const bc = data.bladecut_rust;
  const d = data.deltas;

  const cpuRatio = lc.active_cpu_percent / Math.max(0.01, bc.active_cpu_percent);
  const unpackedRatio = lc.unpacked_size_mb / Math.max(0.01, bc.binary_size_mb);

  const footOp = interpolate(frame, [110, 140], [0, 1], {
    extrapolateLeft: "clamp",
    extrapolateRight: "clamp",
  });

  return (
    <BeatFade durationInFrames={BEAT3_DUR} fadeIn={14} fadeOut={18}>
      <AbsoluteFill
        style={{
          backgroundColor: STUDIO.canvas,
          padding: vertical ? "110px 52px 92px" : "64px 96px 56px",
          justifyContent: "space-between",
        }}
      >
        <div style={{ display: "flex", flexDirection: "column", gap: 12 }}>
          <div style={{ display: "flex", alignItems: "center", gap: 14 }}>
            <BladeMark size={vertical ? 40 : 36} />
            <StudioPill
              label={`BLADECUT ${bc.version.toUpperCase()} · NATIVE RUST ENGINE`}
              dotColor={STUDIO.amber}
              borderColor={STUDIO.amberBorder}
              bgColor={STUDIO.amberSoft}
              textColor={STUDIO.amber}
              fontSize={vertical ? 15 : 13.5}
            />
          </div>
          <MaskedLine
            delay={8}
            style={{
              fontFamily: STUDIO.fontSans,
              fontSize: vertical ? 48 : 50,
              fontWeight: 700,
              letterSpacing: "-0.03em",
              lineHeight: 1.08,
              color: STUDIO.inkPrimary,
            }}
          >
            Same machine. Same HEVC MKV. Measured side-by-side.
          </MaskedLine>
        </div>

        <div
          style={{
            display: "flex",
            flexDirection: "column",
            gap: vertical ? 20 : 16,
            marginTop: 14,
            marginBottom: 14,
          }}
        >
          <MetricComparisonRow
            label="Unpacked Binary Size"
            sublabel={`Single stripped binary vs ${lc.installer_size_mb.toFixed(1)} MB AppImage (${lc.unpacked_size_mb.toFixed(1)} MB unpacked)`}
            oldValueLabel={`${lc.unpacked_size_mb.toFixed(1)} MB`}
            newValueLabel={`${bc.binary_size_mb.toFixed(2)} MB`}
            deltaBadge={`-${d.unpacked_size_reduction_percent.toFixed(1)}% · ${unpackedRatio.toFixed(1)}× smaller`}
            newRatio={bc.binary_size_mb / lc.unpacked_size_mb}
            delay={18}
            vertical={vertical}
          />
          <MetricComparisonRow
            label="Cold Start to Mapped Window"
            sublabel="Fresh launch with isolated XDG config (3-trial median)"
            oldValueLabel={`${Math.round(lc.cold_start_ms).toLocaleString("en-US")} ms`}
            newValueLabel={`${Math.round(bc.cold_start_ms).toLocaleString("en-US")} ms`}
            deltaBadge={`${d.startup_speedup_x.toFixed(2)}× faster`}
            newRatio={bc.cold_start_ms / lc.cold_start_ms}
            delay={34}
            vertical={vertical}
          />
          <MetricComparisonRow
            label="Active HEVC B-Frame MKV CPU"
            sublabel="Native libavcodec + WebGL2 YUV420P vs Chromium HTML5 transcode"
            oldValueLabel={`${lc.active_cpu_percent.toFixed(1)}% CPU`}
            newValueLabel={`${bc.active_cpu_percent.toFixed(2)}% CPU`}
            deltaBadge={`${cpuRatio.toFixed(0)}× less CPU`}
            newRatio={bc.active_cpu_percent / lc.active_cpu_percent}
            delay={50}
            vertical={vertical}
          />
          <MetricComparisonRow
            label="Idle Memory & Process Footprint"
            sublabel={`${bc.process_count} processes (${bc.idle_pss_mb.toFixed(0)} MB PSS, ${bc.idle_cpu_percent.toFixed(1)}% CPU) vs ${lc.process_count} Electron processes`}
            oldValueLabel={`${lc.idle_ram_mb.toFixed(1)} MB`}
            newValueLabel={`${bc.idle_ram_mb.toFixed(1)} MB`}
            deltaBadge={`-${d.idle_ram_reduction_percent.toFixed(1)}% RAM`}
            newRatio={bc.idle_ram_mb / lc.idle_ram_mb}
            delay={66}
            vertical={vertical}
          />
        </div>

        {/* Verified engineering strip */}
        <div
          style={{
            opacity: footOp,
            display: "flex",
            alignItems: "center",
            justifyContent: "space-between",
            flexWrap: "wrap",
            gap: 14,
            backgroundColor: STUDIO.panel,
            border: `1px solid ${STUDIO.borderStrong}`,
            borderRadius: 10,
            padding: vertical ? "18px 22px" : "14px 24px",
            fontFamily: STUDIO.fontMono,
            fontSize: vertical ? 15 : 14,
            fontVariantNumeric: "tabular-nums",
          }}
        >
          <span style={{ color: STUDIO.inkPrimary }}>
            Smart Cut (non-KF GOP + verify):{" "}
            <strong style={{ color: STUDIO.amber }}>{Math.round(bc.smart_cut_ms)} ms</strong>
          </span>
          <span style={{ color: STUDIO.inkSecondary }}>
            Headless CLI:{" "}
            <strong style={{ color: STUDIO.inkPrimary }}>{bc.cli_size_mb.toFixed(2)} MB</strong>
          </span>
          <span style={{ color: STUDIO.inkSecondary }}>
            Probe + Keyframe Index:{" "}
            <strong style={{ color: STUDIO.inkPrimary }}>
              {bc.probe_and_keyframes_ms.toFixed(1)} ms
            </strong>
          </span>
        </div>
      </AbsoluteFill>
    </BeatFade>
  );
};

// Beat 4: Real Product in Action — 60fps native capture inside studio frame
const Beat4ProductDemo: React.FC<{ vertical: boolean }> = ({ vertical }) => {
  const frame = useCurrentFrame();
  const { fps } = useVideoConfig();

  const sec = frame / fps;
  const frameEnter = spring({
    frame,
    fps,
    config: SPRING_SMOOTH,
  });

  // Synchronized captions matching exact real timestamps of `bladecut-demo-60fps.mp4`
  const stage =
    sec < 3.7
      ? {
          tag: "01 · UNIVERSAL NATIVE PREVIEW",
          title: "Real-time HEVC B-frames via libavcodec + WebGL2 YUV420P",
          detail: "Zero transcoding · 1.0 ms GPU texture upload · 48 kHz PipeWire audio",
          verified: false,
        }
      : sec < 6.1
        ? {
            tag: "02 · KEYFRAME RAIL & MAGNETIC SNAPPING",
            title: "Snap & split on exact keyframe boundaries with Shift+→ and S",
            detail: "Closed-GOP IDR vs Open-GOP CRA markers · Unlimited Undo/Redo",
            verified: false,
          }
        : sec < 8.15
          ? {
              tag: "03 · MULTI-TRACK STREAM INSPECTOR",
              title: "Segments, Silence/Scene auto-detect & full stream matrix",
              detail: "HEVC Video · AAC + Opus Audio · SRT Subtitles · Chapters preserved",
              verified: false,
            }
          : sec < 10.65
            ? {
                tag: "04 · SURGICAL EXPORT PLAN",
                title: "Lossless Stream Copy or Smart Cut with transparent output files",
                detail: "Atomic sibling writes · DTS/PTS verification · Exact FFmpeg command preview",
                verified: false,
              }
            : {
                tag: "04 · VERIFIED LOSSLESS EXPORT",
                title: "3 HEVC MKV segments exported & DTS-verified in 564 ms",
                detail: "Zero re-encode · 4 streams preserved · DTS monotonic & verified OK",
                verified: true,
              };

  const windowScale = interpolate(frameEnter, [0, 1], [0.965, 1]);

  return (
    <BeatFade durationInFrames={BEAT4_DUR} fadeIn={14} fadeOut={18}>
      <AbsoluteFill
        style={{
          backgroundColor: STUDIO.canvas,
          padding: vertical ? "115px 40px 100px" : "34px 64px 36px",
          display: "flex",
          flexDirection: "column",
          alignItems: "center",
          justifyContent: "space-between",
          gap: vertical ? 36 : 18,
        }}
      >
        {/* Top studio stage header */}
        <div
          style={{
            width: "100%",
            maxWidth: vertical ? 1000 : 1460,
            display: "flex",
            flexDirection: vertical ? "column" : "row",
            alignItems: vertical ? "flex-start" : "center",
            justifyContent: "space-between",
            gap: vertical ? 14 : 20,
          }}
        >
          <div style={{ display: "flex", flexDirection: "column", gap: 6 }}>
            <StudioPill
              label={stage.tag}
              dotColor={stage.verified ? STUDIO.emerald : STUDIO.amber}
              borderColor={stage.verified ? STUDIO.emeraldBorder : STUDIO.amberBorder}
              bgColor={stage.verified ? STUDIO.emeraldSoft : STUDIO.amberSoft}
              textColor={stage.verified ? STUDIO.emerald : STUDIO.amber}
              fontSize={vertical ? 15 : 13}
            />
            <span
              style={{
                fontFamily: STUDIO.fontSans,
                fontSize: vertical ? 36 : 26,
                fontWeight: 600,
                letterSpacing: "-0.025em",
                lineHeight: 1.15,
                color: STUDIO.inkPrimary,
                marginTop: 4,
              }}
            >
              {stage.title}
            </span>
          </div>

          {!vertical && (
            <span
              style={{
                fontFamily: STUDIO.fontMono,
                fontSize: 13.5,
                color: STUDIO.inkMeta,
                whiteSpace: "nowrap",
              }}
            >
              LIVE 60 FPS LINUX CAPTURE · ZERO MOCKUPS
            </span>
          )}
        </div>

        {/* Real 1440x900 60fps native BladeCut capture inside crisp matte bezel */}
        <div
          style={{
            width: vertical ? 992 : 1408,
            height: vertical ? 620 : 880,
            transform: `scale(${windowScale})`,
            borderRadius: 12,
            overflow: "hidden",
            border: `1px solid ${STUDIO.borderStrong}`,
            backgroundColor: STUDIO.inset,
            boxShadow: "0 28px 72px rgba(0, 0, 0, 0.72)",
            position: "relative",
            flexShrink: 0,
          }}
        >
          <OffthreadVideo
            src={staticFile("bladecut-demo-60fps.mp4")}
            muted
            style={{
              width: "100%",
              height: "100%",
              objectFit: "cover",
            }}
          />
        </div>

        {/* Bottom concise detail bar (gives vertical 9:16 rich breathing balance too) */}
        <div
          style={{
            width: "100%",
            maxWidth: vertical ? 992 : 1408,
            backgroundColor: vertical ? STUDIO.panel : "transparent",
            border: vertical ? `1px solid ${STUDIO.border}` : "none",
            borderRadius: vertical ? 12 : 0,
            padding: vertical ? "24px 28px" : "0 4px",
            display: "flex",
            flexDirection: vertical ? "column" : "row",
            alignItems: vertical ? "flex-start" : "center",
            justifyContent: "space-between",
            gap: vertical ? 12 : 16,
          }}
        >
          <span
            style={{
              fontFamily: STUDIO.fontSans,
              fontSize: vertical ? 21 : 15,
              color: STUDIO.inkSecondary,
              lineHeight: 1.35,
            }}
          >
            {stage.detail}
          </span>
          <span
            style={{
              fontFamily: STUDIO.fontMono,
              fontSize: vertical ? 15 : 13.5,
              color: STUDIO.inkMeta,
              fontVariantNumeric: "tabular-nums",
            }}
          >
            {vertical
              ? "NATIVE LINUX 60 FPS CAPTURE · 1440×900 · ZERO MOCKUPS"
              : "1440×900 · bladecut-demo-clip.mkv (HEVC B-frames + AAC + Opus + SRT)"}
          </span>
        </div>
      </AbsoluteFill>
    </BeatFade>
  );
};

// Beat 5: Clean Studio Outro
const Beat5Outro: React.FC<{ vertical: boolean }> = ({ vertical }) => {
  const frame = useCurrentFrame();
  const { fps } = useVideoConfig();

  const logoEnter = spring({
    frame: Math.max(0, frame - 4),
    fps,
    config: SPRING_CRISP,
  });
  const repoEnter = spring({
    frame: Math.max(0, frame - 28),
    fps,
    config: SPRING_CRISP,
  });
  const sweep = interpolate(frame, [38, 86], [0, 1], {
    extrapolateLeft: "clamp",
    extrapolateRight: "clamp",
    easing: Easing.out(Easing.cubic),
  });

  return (
    <BeatFade durationInFrames={BEAT5_DUR} fadeIn={14} fadeOut={20}>
      <AbsoluteFill
        style={{
          backgroundColor: STUDIO.canvas,
          alignItems: "center",
          justifyContent: "center",
          padding: vertical ? "120px 64px" : "80px 120px",
        }}
      >
        <div
          style={{
            position: "absolute",
            inset: vertical ? "72px 36px" : "44px 56px",
            border: `1px solid ${STUDIO.border}`,
            borderRadius: 14,
            pointerEvents: "none",
          }}
        />

        <div
          style={{
            display: "flex",
            flexDirection: "column",
            alignItems: "center",
            textAlign: "center",
            gap: vertical ? 28 : 24,
            maxWidth: vertical ? 900 : 1120,
          }}
        >
          <div
            style={{
              display: "flex",
              alignItems: "center",
              gap: 20,
              opacity: logoEnter,
              transform: `scale(${interpolate(logoEnter, [0, 1], [0.92, 1])})`,
            }}
          >
            <BladeMark size={vertical ? 72 : 68} />
            <span
              style={{
                fontFamily: STUDIO.fontSans,
                fontSize: vertical ? 72 : 76,
                fontWeight: 700,
                letterSpacing: "-0.04em",
                color: STUDIO.inkPrimary,
              }}
            >
              BladeCut
            </span>
          </div>

          <MaskedLine
            delay={16}
            style={{
              fontFamily: STUDIO.fontSans,
              fontSize: vertical ? 28 : 26,
              fontWeight: 500,
              letterSpacing: "-0.015em",
              color: STUDIO.inkSecondary,
              lineHeight: 1.45,
            }}
          >
            {vertical ? (
              <>
                Zero Electron · Open Source (MIT / Apache-2.0)
                <br />
                Linux · Windows · macOS
              </>
            ) : (
              "Zero Electron · Open Source (MIT / Apache-2.0) · Linux · Windows · macOS"
            )}
          </MaskedLine>

          <div
            style={{
              opacity: repoEnter,
              transform: `translateY(${interpolate(repoEnter, [0, 1], [14, 0])}px)`,
              marginTop: 8,
              padding: vertical ? "16px 32px" : "14px 28px",
              borderRadius: 10,
              backgroundColor: STUDIO.panel,
              border: `1px solid ${STUDIO.amberBorder}`,
              fontFamily: STUDIO.fontMono,
              fontSize: vertical ? 26 : 24,
              fontWeight: 600,
              color: STUDIO.inkPrimary,
              letterSpacing: "-0.01em",
            }}
          >
            github.com/isaquegozzi/<span style={{ color: STUDIO.amber }}>bladecut</span>
          </div>

          <div
            style={{
              width: vertical ? 380 : 440,
              height: 2,
              backgroundColor: STUDIO.border,
              marginTop: 6,
              overflow: "hidden",
            }}
          >
            <div
              style={{
                width: `${sweep * 100}%`,
                height: "100%",
                backgroundColor: STUDIO.amber,
              }}
            />
          </div>
        </div>
      </AbsoluteFill>
    </BeatFade>
  );
};

export const BladeCutLaunch: React.FC<BladeCutLaunchProps> = (props) => {
  const { width, height } = useVideoConfig();
  const vertical = props.orientation === "9x16" || height > width;

  return (
    <AbsoluteFill style={{ backgroundColor: STUDIO.canvas }}>
      {/* Beat 1: Hook */}
      <Sequence from={BEAT1_START} durationInFrames={BEAT1_DUR}>
        <Beat1Hook vertical={vertical} />
      </Sequence>
      <Sequence from={10} durationInFrames={30}>
        <Audio src={staticFile("sfx/tick.wav")} volume={0.42} />
      </Sequence>

      {/* Beat 2: The Pain */}
      <Sequence from={BEAT2_START} durationInFrames={BEAT2_DUR}>
        <Beat2Pain data={props} vertical={vertical} />
      </Sequence>
      <Sequence from={BEAT2_START} durationInFrames={45}>
        <Audio src={staticFile("sfx/whoosh.wav")} volume={0.34} />
      </Sequence>

      {/* Beat 3: The Reveal */}
      <Sequence from={BEAT3_START} durationInFrames={BEAT3_DUR}>
        <Beat3Reveal data={props} vertical={vertical} />
      </Sequence>
      <Sequence from={BEAT3_START} durationInFrames={45}>
        <Audio src={staticFile("sfx/whoosh.wav")} volume={0.36} />
      </Sequence>
      <Sequence from={BEAT3_START + 16} durationInFrames={60}>
        <Audio src={staticFile("sfx/reveal.wav")} volume={0.34} />
      </Sequence>

      {/* Beat 4: Real Product in Action (14s real 60fps footage) */}
      <Sequence from={BEAT4_START} durationInFrames={BEAT4_DUR}>
        <Beat4ProductDemo vertical={vertical} />
      </Sequence>
      <Sequence from={BEAT4_START} durationInFrames={40}>
        <Audio src={staticFile("sfx/whoosh.wav")} volume={0.3} />
      </Sequence>
      <Sequence from={BEAT4_START + 595} durationInFrames={50}>
        <Audio src={staticFile("sfx/reveal.wav")} volume={0.32} />
      </Sequence>

      {/* Beat 5: Clean Studio Outro */}
      <Sequence from={BEAT5_START} durationInFrames={BEAT5_DUR}>
        <Beat5Outro vertical={vertical} />
      </Sequence>
      <Sequence from={BEAT5_START + 8} durationInFrames={55}>
        <Audio src={staticFile("sfx/reveal.wav")} volume={0.36} />
      </Sequence>
    </AbsoluteFill>
  );
};
