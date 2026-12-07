import React from "react";
import { AbsoluteFill, OffthreadVideo, staticFile, useCurrentFrame, useVideoConfig } from "remotion";
import { BladeMark, StudioPill } from "../components/StudioMotion";
import { STUDIO } from "../tokens";
import type { BenchmarkResults } from "../types";

export const BladeCutReadmePreview: React.FC<BenchmarkResults> = (props) => {
  const frame = useCurrentFrame();
  const { fps } = useVideoConfig();
  const sec = frame / fps;
  const bc = props.bladecut_rust;

  const caption =
    sec < 3.7
      ? "Native HEVC B-Frame Playback · WebGL2 YUV420P"
      : sec < 6.1
        ? "Magnetic Keyframe Rail · Instant Shift+→ Snap & Split"
        : sec < 8.4
          ? "Multi-Track Inspector · HEVC + AAC + Opus + SRT"
          : "3 Lossless MKV Segments Exported & Verified in 564 ms";

  return (
    <AbsoluteFill
      style={{
        backgroundColor: STUDIO.canvas,
        padding: "20px 28px 22px",
        display: "flex",
        flexDirection: "column",
        justifyContent: "space-between",
        gap: 14,
      }}
    >
      <div
        style={{
          display: "flex",
          alignItems: "center",
          justifyContent: "space-between",
        }}
      >
        <div style={{ display: "flex", alignItems: "center", gap: 12 }}>
          <BladeMark size={30} />
          <span
            style={{
              fontFamily: STUDIO.fontSans,
              fontSize: 18,
              fontWeight: 600,
              color: STUDIO.inkPrimary,
              letterSpacing: "-0.02em",
            }}
          >
            BladeCut
          </span>
          <span style={{ color: STUDIO.inkMuted }}>·</span>
          <span
            style={{
              fontFamily: STUDIO.fontSans,
              fontSize: 15,
              color: STUDIO.inkSecondary,
            }}
          >
            {caption}
          </span>
        </div>

        <StudioPill
          label={`${bc.binary_size_mb.toFixed(1)} MB RUST · ${Math.round(bc.cold_start_ms)} MS START · ${bc.active_cpu_percent.toFixed(1)}% CPU`}
          dotColor={sec >= 8.4 ? STUDIO.emerald : STUDIO.amber}
          fontSize={12}
        />
      </div>

      <div
        style={{
          flex: 1,
          borderRadius: 10,
          overflow: "hidden",
          border: `1px solid ${STUDIO.borderStrong}`,
          backgroundColor: STUDIO.inset,
        }}
      >
        <OffthreadVideo
          src={staticFile("bladecut-demo-60fps.mp4")}
          muted
          style={{ width: "100%", height: "100%", objectFit: "cover" }}
        />
      </div>
    </AbsoluteFill>
  );
};
