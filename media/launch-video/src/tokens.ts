// Locked studio tokens mirroring root DESIGN.md (zero neon gradients, zero AI slop)
export const STUDIO = {
  canvas: "#0B0C0E",
  panel: "#121417",
  control: "#1B1E23",
  inset: "#08090B",
  border: "rgba(255, 255, 255, 0.085)",
  borderStrong: "rgba(255, 255, 255, 0.16)",
  inkPrimary: "#ECEEF2",
  inkSecondary: "#8B929E",
  inkMeta: "#7C8492",
  inkMuted: "#565D6A",
  amber: "#F59E0B",
  amberSoft: "rgba(245, 158, 11, 0.14)",
  amberBorder: "rgba(245, 158, 11, 0.36)",
  emerald: "#34D399",
  emeraldSoft: "rgba(52, 211, 153, 0.12)",
  emeraldBorder: "rgba(52, 211, 153, 0.32)",
  danger: "#F87171",
  dangerSoft: "rgba(248, 113, 113, 0.12)",
  dangerBorder: "rgba(248, 113, 113, 0.30)",
  blue: "#60A5FA",
  fontSans: '"Inter", -apple-system, BlinkMacSystemFont, sans-serif',
  fontMono: '"JetBrains Mono", ui-monospace, SFMono-Regular, monospace',
} as const;

export const SPRING_CRISP = {
  damping: 26,
  stiffness: 190,
  mass: 0.9,
} as const;

export const SPRING_SMOOTH = {
  damping: 28,
  stiffness: 135,
  mass: 1.0,
} as const;
