import React from "react";
import { Easing, interpolate, spring, useCurrentFrame, useVideoConfig } from "remotion";
import { SPRING_CRISP, STUDIO } from "../tokens";

export const BladeMark: React.FC<{ size?: number }> = ({ size = 44 }) => (
  <div
    style={{
      width: size,
      height: size,
      borderRadius: Math.round(size * 0.22),
      backgroundColor: STUDIO.panel,
      border: `1px solid ${STUDIO.borderStrong}`,
      display: "flex",
      alignItems: "center",
      justifyContent: "center",
      flexShrink: 0,
    }}
  >
    <svg width={size * 0.56} height={size * 0.56} viewBox="0 0 32 32" fill="none">
      <path
        d="M6 26L26 6"
        stroke={STUDIO.amber}
        strokeWidth="3.2"
        strokeLinecap="round"
      />
      <path
        d="M12 6H26V20"
        stroke={STUDIO.inkPrimary}
        strokeWidth="2.2"
        strokeLinecap="round"
        strokeLinejoin="round"
        opacity="0.9"
      />
    </svg>
  </div>
);

export const MaskedLine: React.FC<{
  children: React.ReactNode;
  delay?: number;
  style?: React.CSSProperties;
}> = ({ children, delay = 0, style }) => {
  const frame = useCurrentFrame();
  const { fps } = useVideoConfig();
  const p = spring({
    frame: Math.max(0, frame - delay),
    fps,
    config: SPRING_CRISP,
  });
  const translateY = interpolate(p, [0, 1], [34, 0]);
  const opacity = interpolate(frame - delay, [0, 10], [0, 1], {
    extrapolateLeft: "clamp",
    extrapolateRight: "clamp",
  });

  return (
    <div style={{ overflow: "hidden", paddingBottom: 4 }}>
      <div
        style={{
          transform: `translateY(${translateY}px)`,
          opacity,
          ...style,
        }}
      >
        {children}
      </div>
    </div>
  );
};

export const TabularCounter: React.FC<{
  to: number;
  delay?: number;
  durationFrames?: number;
  decimals?: number;
  suffix?: string;
  prefix?: string;
  style?: React.CSSProperties;
}> = ({
  to,
  delay = 0,
  durationFrames = 42,
  decimals = 1,
  suffix = "",
  prefix = "",
  style,
}) => {
  const frame = useCurrentFrame();
  const progress = interpolate(frame - delay, [0, durationFrames], [0, 1], {
    extrapolateLeft: "clamp",
    extrapolateRight: "clamp",
    easing: Easing.out(Easing.cubic),
  });
  const val = to * progress;
  const formatted =
    decimals === 0
      ? Math.round(val).toLocaleString("en-US")
      : val.toFixed(decimals);

  return (
    <span
      style={{
        fontFamily: STUDIO.fontMono,
        fontVariantNumeric: "tabular-nums",
        ...style,
      }}
    >
      {prefix}
      {formatted}
      {suffix}
    </span>
  );
};

export const StudioPill: React.FC<{
  label: string;
  dotColor?: string;
  borderColor?: string;
  bgColor?: string;
  textColor?: string;
  fontSize?: number;
}> = ({
  label,
  dotColor = STUDIO.amber,
  borderColor = STUDIO.borderStrong,
  bgColor = STUDIO.panel,
  textColor = STUDIO.inkSecondary,
  fontSize = 14,
}) => (
  <div
    style={{
      display: "inline-flex",
      alignSelf: "flex-start",
      alignItems: "center",
      gap: 10,
      padding: "7px 14px",
      borderRadius: 7,
      backgroundColor: bgColor,
      border: `1px solid ${borderColor}`,
      fontFamily: STUDIO.fontMono,
      fontSize,
      fontWeight: 500,
      letterSpacing: "0.04em",
      color: textColor,
      fontVariantNumeric: "tabular-nums",
    }}
  >
    <span
      style={{
        width: 7,
        height: 7,
        borderRadius: 99,
        backgroundColor: dotColor,
        flexShrink: 0,
      }}
    />
    <span>{label}</span>
  </div>
);

export const MetricComparisonRow: React.FC<{
  label: string;
  sublabel: string;
  oldValueLabel: string;
  newValueLabel: string;
  deltaBadge: string;
  newRatio: number; // 0..1 width ratio of new bar relative to old bar (old bar = 100%)
  delay?: number;
  vertical?: boolean;
}> = ({
  label,
  sublabel,
  oldValueLabel,
  newValueLabel,
  deltaBadge,
  newRatio,
  delay = 0,
  vertical = false,
}) => {
  const frame = useCurrentFrame();
  const { fps } = useVideoConfig();
  const enter = spring({
    frame: Math.max(0, frame - delay),
    fps,
    config: SPRING_CRISP,
  });
  const barProgress = interpolate(frame - (delay + 8), [0, 38], [0, 1], {
    extrapolateLeft: "clamp",
    extrapolateRight: "clamp",
    easing: Easing.out(Easing.cubic),
  });
  const clampedNewRatio = Math.max(0.035, Math.min(1, newRatio));

  return (
    <div
      style={{
        opacity: enter,
        transform: `translateY(${interpolate(enter, [0, 1], [18, 0])}px)`,
        backgroundColor: STUDIO.panel,
        border: `1px solid ${STUDIO.border}`,
        borderRadius: 10,
        padding: vertical ? "20px 24px" : "20px 26px",
        display: "flex",
        flexDirection: "column",
        gap: vertical ? 14 : 12,
      }}
    >
      <div
        style={{
          display: "flex",
          alignItems: "center",
          justifyContent: "space-between",
          gap: 16,
        }}
      >
        <div style={{ display: "flex", flexDirection: "column", gap: 3 }}>
          <span
            style={{
              fontFamily: STUDIO.fontSans,
              fontSize: vertical ? 22 : 20,
              fontWeight: 600,
              color: STUDIO.inkPrimary,
              letterSpacing: "-0.02em",
            }}
          >
            {label}
          </span>
          <span
            style={{
              fontFamily: STUDIO.fontSans,
              fontSize: vertical ? 15 : 14,
              color: STUDIO.inkMeta,
            }}
          >
            {sublabel}
          </span>
        </div>

        <div
          style={{
            padding: vertical ? "6px 14px" : "5px 12px",
            borderRadius: 6,
            backgroundColor: STUDIO.emeraldSoft,
            border: `1px solid ${STUDIO.emeraldBorder}`,
            fontFamily: STUDIO.fontMono,
            fontSize: vertical ? 17 : 15,
            fontWeight: 600,
            color: STUDIO.emerald,
            fontVariantNumeric: "tabular-nums",
            whiteSpace: "nowrap",
          }}
        >
          {deltaBadge}
        </div>
      </div>

      {/* Comparison bars */}
      <div style={{ display: "flex", flexDirection: "column", gap: 9 }}>
        {/* LosslessCut Electron baseline */}
        <div style={{ display: "flex", alignItems: "center", gap: 14 }}>
          <span
            style={{
              width: vertical ? 136 : 144,
              fontFamily: STUDIO.fontMono,
              fontSize: vertical ? 14 : 13,
              color: STUDIO.inkMeta,
              flexShrink: 0,
            }}
          >
            Electron v3.70
          </span>
          <div
            style={{
              flex: 1,
              height: vertical ? 14 : 12,
              borderRadius: 4,
              backgroundColor: STUDIO.inset,
              overflow: "hidden",
            }}
          >
            <div
              style={{
                width: `${barProgress * 100}%`,
                height: "100%",
                backgroundColor: "rgba(248, 113, 113, 0.52)",
                borderRadius: 4,
              }}
            />
          </div>
          <span
            style={{
              width: vertical ? 140 : 148,
              textAlign: "right",
              fontFamily: STUDIO.fontMono,
              fontSize: vertical ? 16 : 15,
              fontVariantNumeric: "tabular-nums",
              color: STUDIO.inkSecondary,
              flexShrink: 0,
            }}
          >
            {oldValueLabel}
          </span>
        </div>

        {/* BladeCut Rust */}
        <div style={{ display: "flex", alignItems: "center", gap: 14 }}>
          <span
            style={{
              width: vertical ? 136 : 144,
              fontFamily: STUDIO.fontMono,
              fontSize: vertical ? 14 : 13,
              fontWeight: 600,
              color: STUDIO.amber,
              flexShrink: 0,
            }}
          >
            BladeCut Rust
          </span>
          <div
            style={{
              flex: 1,
              height: vertical ? 14 : 12,
              borderRadius: 4,
              backgroundColor: STUDIO.inset,
              overflow: "hidden",
            }}
          >
            <div
              style={{
                width: `${barProgress * clampedNewRatio * 100}%`,
                height: "100%",
                backgroundColor: STUDIO.amber,
                borderRadius: 4,
              }}
            />
          </div>
          <span
            style={{
              width: vertical ? 140 : 148,
              textAlign: "right",
              fontFamily: STUDIO.fontMono,
              fontSize: vertical ? 17 : 16,
              fontWeight: 600,
              fontVariantNumeric: "tabular-nums",
              color: STUDIO.inkPrimary,
              flexShrink: 0,
            }}
          >
            {newValueLabel}
          </span>
        </div>
      </div>
    </div>
  );
};
