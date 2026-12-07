import { useCallback, useEffect, useRef, useState } from "react";
import type {
  ChapterInfo,
  KeyframeEntry,
  Segment,
  SnapPolicy,
  ThumbnailDto,
  WaveformData,
} from "@/lib/types";
import { formatTimecode } from "@/lib/utils";

interface TimelineCanvasProps {
  durationSec: number;
  playheadSec: number;
  segments: Segment[];
  activeSegmentId: string | null;
  keyframes: KeyframeEntry[];
  chapters: ChapterInfo[];
  waveform: WaveformData | null;
  thumbnails: ThumbnailDto[];
  snapToKeyframe: boolean;
  snapPolicy: SnapPolicy;
  invertCut: boolean;
  zoom: number;
  viewStartSec: number;
  onViewChange: (nextZoom: number, nextViewStart: number) => void;
  onSeek: (sec: number) => void;
  onSelectSegment: (id: string) => void;
  onUpdateSegmentBounds: (
    id: string,
    start: number,
    end: number | null,
    coalesceKey?: string,
  ) => void;
}

const RULER_H = 26;
const PAD_X = 28;
const FILMSTRIP_Y = RULER_H + 4;
const FILMSTRIP_H = 62;
const WAVEFORM_Y = FILMSTRIP_Y + FILMSTRIP_H + 6;
const WAVEFORM_H = 54;
const KF_RAIL_Y = WAVEFORM_Y + WAVEFORM_H + 6;
const KF_RAIL_H = 18;
const TOTAL_HEIGHT = KF_RAIL_Y + KF_RAIL_H + 8;

const SEGMENT_TINTS = [
  { fill: "rgba(245, 158, 11, 0.14)", border: "#F59E0B" },
  { fill: "rgba(59, 130, 246, 0.16)", border: "#60A5FA" },
  { fill: "rgba(52, 211, 153, 0.14)", border: "#34D399" },
  { fill: "rgba(248, 113, 113, 0.14)", border: "#F87171" },
  { fill: "rgba(167, 139, 250, 0.14)", border: "#A78BFA" },
  { fill: "rgba(148, 163, 184, 0.16)", border: "#94A3B8" },
];

type DragMode =
  | { kind: "scrub" }
  | { kind: "handle_start"; segId: string; origEnd: number }
  | { kind: "handle_end"; segId: string; origStart: number };

export function TimelineCanvas({
  durationSec,
  playheadSec,
  segments,
  activeSegmentId,
  keyframes,
  chapters,
  waveform,
  thumbnails,
  snapToKeyframe,
  invertCut,
  zoom,
  viewStartSec,
  onViewChange,
  onSeek,
  onSelectSegment,
  onUpdateSegmentBounds,
}: TimelineCanvasProps) {
  const containerRef = useRef<HTMLDivElement | null>(null);
  const canvasRef = useRef<HTMLCanvasElement | null>(null);
  const thumbImgCacheRef = useRef<Map<string, HTMLImageElement>>(new Map());
  const dragRef = useRef<DragMode | null>(null);
  const [widthPx, setWidthPx] = useState<number>(1000);
  const [hoverSec, setHoverSec] = useState<number | null>(null);
  const [snappedKfSec, setSnappedKfSec] = useState<number | null>(null);
  const [thumbLoadRev, setThumbLoadRev] = useState<number>(0);

  const visibleDur = durationSec > 0 ? durationSec / Math.max(1, zoom) : 10;

  const trackW = Math.max(100, widthPx - PAD_X - 10);

  const secToX = useCallback(
    (sec: number) => {
      if (visibleDur <= 0) return PAD_X;
      return PAD_X + ((sec - viewStartSec) / visibleDur) * trackW;
    },
    [viewStartSec, visibleDur, trackW],
  );

  const xToSec = useCallback(
    (x: number) => {
      if (trackW <= 0) return 0;
      const raw = viewStartSec + ((x - PAD_X) / trackW) * visibleDur;
      return Math.max(0, Math.min(durationSec, raw));
    },
    [viewStartSec, visibleDur, trackW, durationSec],
  );

  // Magnetic snap within 9px of any keyframe when `snapToKeyframe` is enabled
  const maybeSnapSec = useCallback(
    (sec: number): { sec: number; snapped: number | null } => {
      if (!snapToKeyframe || keyframes.length === 0 || trackW <= 0) {
        return { sec, snapped: null };
      }
      const thresholdSec = (9 / trackW) * visibleDur;
      let best: number | null = null;
      let bestDist = thresholdSec;
      for (const kf of keyframes) {
        const d = Math.abs(kf.pts_sec - sec);
        if (d <= bestDist) {
          bestDist = d;
          best = kf.pts_sec;
        }
      }
      return best !== null ? { sec: best, snapped: best } : { sec, snapped: null };
    },
    [snapToKeyframe, keyframes, widthPx, visibleDur],
  );

  // Track container resize cleanly
  useEffect(() => {
    const el = containerRef.current;
    if (!el) return;
    const ro = new ResizeObserver((entries) => {
      for (const entry of entries) {
        setWidthPx(Math.max(200, Math.floor(entry.contentRect.width)));
      }
    });
    ro.observe(el);
    setWidthPx(Math.max(200, Math.floor(el.getBoundingClientRect().width)));
    return () => ro.disconnect();
  }, []);

  // Preload thumbnail HTMLImageElements and trigger canvas redraw as soon as each tile decodes
  useEffect(() => {
    const map = thumbImgCacheRef.current;
    let alive = true;
    for (const tile of thumbnails) {
      if (!map.has(tile.data_url)) {
        const img = new Image();
        img.onload = () => {
          if (alive) setThumbLoadRev((n) => n + 1);
        };
        img.src = tile.data_url;
        map.set(tile.data_url, img);
      }
    }
    return () => {
      alive = false;
    };
  }, [thumbnails]);

  // Main Skia-accelerated Canvas 2D draw pass
  useEffect(() => {
    const canvas = canvasRef.current;
    if (!canvas || widthPx <= 0) return;

    const dpr = Math.min(window.devicePixelRatio || 1, 2);
    const targetW = Math.floor(widthPx * dpr);
    const targetH = Math.floor(TOTAL_HEIGHT * dpr);
    if (canvas.width !== targetW || canvas.height !== targetH) {
      canvas.width = targetW;
      canvas.height = targetH;
    }

    const ctx = canvas.getContext("2d");
    if (!ctx) return;
    ctx.save();
    ctx.scale(dpr, dpr);

    // 1. Base studio deck background
    ctx.fillStyle = "#121417";
    ctx.fillRect(0, 0, widthPx, TOTAL_HEIGHT);

    // Subtle track lanes
    ctx.fillStyle = "#0E1013";
    ctx.fillRect(0, FILMSTRIP_Y, widthPx, FILMSTRIP_H);
    ctx.fillRect(0, WAVEFORM_Y, widthPx, WAVEFORM_H);
    ctx.fillStyle = "#0B0C0E";
    ctx.fillRect(0, KF_RAIL_Y, widthPx, KF_RAIL_H);

    // 2. Adaptive Time Ruler (top 26px)
    ctx.fillStyle = "#121417";
    ctx.fillRect(0, 0, widthPx, RULER_H);
    ctx.strokeStyle = "rgba(255, 255, 255, 0.07)";
    ctx.lineWidth = 1;
    ctx.beginPath();
    ctx.moveTo(0, RULER_H - 0.5);
    ctx.lineTo(widthPx, RULER_H - 0.5);
    ctx.stroke();

    const stepSec = pickRulerStep(visibleDur, widthPx);
    const firstTick = Math.floor(viewStartSec / stepSec) * stepSec;
    const endSec = viewStartSec + visibleDur;

    ctx.font = '500 10px "JetBrains Mono", monospace';
    ctx.textBaseline = "top";
    for (let t = firstTick; t <= endSec + stepSec; t += stepSec) {
      if (t < 0 || t > durationSec + 0.01) continue;
      const x = Math.round(secToX(t)) + 0.5;
      // Major tick
      ctx.strokeStyle = "rgba(255, 255, 255, 0.18)";
      ctx.beginPath();
      ctx.moveTo(x, RULER_H - 8);
      ctx.lineTo(x, RULER_H);
      ctx.stroke();

      if (x + 38 <= widthPx) {
        ctx.fillStyle = "#7C8492";
        ctx.fillText(formatRulerLabel(t, stepSec), x + 4, 4);
      }

      // Minor ticks (4 subdivisions)
      const subStep = stepSec / 4;
      ctx.strokeStyle = "rgba(255, 255, 255, 0.07)";
      for (let m = 1; m < 4; m++) {
        const mx = Math.round(secToX(t + subStep * m)) + 0.5;
        ctx.beginPath();
        ctx.moveTo(mx, RULER_H - 4);
        ctx.lineTo(mx, RULER_H);
        ctx.stroke();
      }
    }

    // Chapter markers in ruler
    for (const ch of chapters) {
      const cx = secToX(ch.start_sec);
      if (cx < -4 || cx > widthPx + 4) continue;
      ctx.fillStyle = "#60A5FA";
      ctx.fillRect(Math.round(cx) - 1, 0, 2, 7);
    }

    // 3. Filmstrip thumbnails lane
    if (thumbnails.length > 0) {
      const tileW = trackW / thumbnails.length;
      thumbnails.forEach((tile, idx) => {
        const img = thumbImgCacheRef.current.get(tile.data_url);
        const tx = PAD_X + idx * tileW;
        if (img && img.complete && img.naturalWidth > 0) {
          ctx.save();
          ctx.globalAlpha = 0.88;
          ctx.drawImage(img, tx, FILMSTRIP_Y, Math.ceil(tileW) + 1, FILMSTRIP_H);
          ctx.restore();
        }
      });
    } else {
      // Subtle filmstrip grid texture while thumbnails decode asynchronously
      ctx.strokeStyle = "rgba(255,255,255,0.035)";
      for (let gx = PAD_X; gx < PAD_X + trackW; gx += 96) {
        ctx.beginPath();
        ctx.moveTo(gx + 0.5, FILMSTRIP_Y);
        ctx.lineTo(gx + 0.5, FILMSTRIP_Y + FILMSTRIP_H);
        ctx.stroke();
      }
    }

    // 4. Audio Peak Waveform lane (mirrored min/max + inner RMS energy with auto gain floor)
    if (waveform && waveform.peaks.length > 0 && durationSec > 0) {
      const peaks = zoom <= 2 && waveform.overview.length > 0 ? waveform.overview : waveform.peaks;
      const midY = WAVEFORM_Y + WAVEFORM_H / 2;
      const halfH = (WAVEFORM_H - 8) / 2;

      let globalMax = 0;
      for (let i = 0; i < peaks.length; i++) {
        const a = Math.max(Math.abs(peaks[i].min), Math.abs(peaks[i].max));
        if (a > globalMax) globalMax = a;
      }
      // Lift quiet mastering tracks (-18 dBFS) visually while leaving true silence flat
      const wfGain = globalMax > 0.03 ? Math.min(4.5, 0.86 / globalMax) : 1.0;

      // Center zero hairline
      ctx.strokeStyle = "rgba(255, 255, 255, 0.07)";
      ctx.beginPath();
      ctx.moveTo(PAD_X, Math.round(midY) + 0.5);
      ctx.lineTo(PAD_X + trackW, Math.round(midY) + 0.5);
      ctx.stroke();

      const startIdx = Math.max(0, Math.floor((viewStartSec / durationSec) * peaks.length));
      const endIdx = Math.min(peaks.length, Math.ceil((endSec / durationSec) * peaks.length));
      const spanBins = Math.max(1, endIdx - startIdx);
      const stepBins = Math.max(1, Math.floor(spanBins / Math.max(1, trackW)));

      for (let px = 0; px < trackW; px += 2) {
        const frac = (viewStartSec + (px / trackW) * visibleDur) / durationSec;
        const binIdx = Math.floor(frac * peaks.length);
        if (binIdx < 0 || binIdx >= peaks.length) continue;

        let maxAmp = 0;
        let maxRms = 0;
        const hi = Math.min(peaks.length, binIdx + stepBins);
        for (let b = binIdx; b < hi; b++) {
          const p = peaks[b];
          const a = Math.max(Math.abs(p.min), Math.abs(p.max));
          if (a > maxAmp) maxAmp = a;
          if (p.rms > maxRms) maxRms = p.rms;
        }

        const peakH = Math.max(1, Math.min(halfH, maxAmp * wfGain * halfH));
        const rmsH = Math.max(1, Math.min(halfH, maxRms * wfGain * halfH));

        ctx.fillStyle = "rgba(236, 238, 242, 0.28)";
        ctx.fillRect(PAD_X + px, midY - peakH, 1.5, peakH * 2);
        ctx.fillStyle = "rgba(236, 238, 242, 0.68)";
        ctx.fillRect(PAD_X + px, midY - rmsH, 1.5, rmsH * 2);
      }
    } else {
      ctx.fillStyle = "#525866";
      ctx.font = '500 10.5px "Inter", sans-serif';
      ctx.fillText("Waveform pending…", PAD_X + 8, WAVEFORM_Y + WAVEFORM_H / 2 - 5);
    }

    // 5. Segments overlay (across Filmstrip + Waveform)
    const overlayTop = FILMSTRIP_Y;
    const overlayH = WAVEFORM_Y + WAVEFORM_H - FILMSTRIP_Y;

    // Dim ONLY regions outside active kept segments in normal mode so kept filmstrip stays vivid
    if (!invertCut) {
      const kept = segments
        .filter((s) => s.selected && s.end !== null)
        .map((s) => [Math.max(PAD_X, secToX(s.start)), Math.min(PAD_X + trackW, secToX(s.end as number))])
        .filter(([a, b]) => b > a)
        .sort((a, b) => a[0] - b[0]);

      ctx.fillStyle = "rgba(11, 12, 14, 0.62)";
      let cursor = PAD_X;
      for (const [a, b] of kept) {
        if (a > cursor) {
          ctx.fillRect(cursor, overlayTop, a - cursor, overlayH);
        }
        cursor = Math.max(cursor, b);
      }
      if (cursor < PAD_X + trackW) {
        ctx.fillRect(cursor, overlayTop, PAD_X + trackW - cursor, overlayH);
      }
    }

    segments.forEach((seg, idx) => {
      if (seg.end === null) return;
      const sx = secToX(seg.start);
      const ex = secToX(seg.end);
      if (ex < 0 || sx > widthPx) return;

      const x0 = Math.max(0, sx);
      const x1 = Math.min(widthPx, ex);
      const w = Math.max(2, x1 - x0);
      const isActive = seg.id === activeSegmentId;
      const tint = SEGMENT_TINTS[seg.color_index % SEGMENT_TINTS.length];

      if (!seg.selected) {
        ctx.fillStyle = "rgba(11, 12, 14, 0.6)";
        ctx.fillRect(x0, overlayTop, w, overlayH);
        ctx.strokeStyle = "rgba(255, 255, 255, 0.12)";
        ctx.strokeRect(x0 + 0.5, overlayTop + 0.5, Math.max(1, w - 1), overlayH - 1);
        return;
      }

      if (invertCut) {
        // Marked for discard: subtle muted red wash
        ctx.fillStyle = "rgba(239, 68, 68, 0.24)";
        ctx.fillRect(x0, overlayTop, w, overlayH);
        ctx.strokeStyle = "rgba(248, 113, 113, 0.78)";
        ctx.lineWidth = isActive ? 1.5 : 1;
        ctx.strokeRect(x0 + 0.5, overlayTop + 0.5, Math.max(1, w - 1), overlayH - 1);
      } else {
        ctx.fillStyle = isActive ? "rgba(245, 158, 11, 0.08)" : tint.fill;
        ctx.fillRect(x0, overlayTop, w, overlayH);
        ctx.strokeStyle = isActive ? "#F59E0B" : tint.border;
        ctx.lineWidth = isActive ? 1.5 : 1;
        ctx.strokeRect(x0 + 0.5, overlayTop + 0.5, Math.max(1, w - 1), overlayH - 1);
      }

      // Crisp In / Out draggable edge handles on active segment
      if (isActive) {
        ctx.fillStyle = invertCut ? "#F87171" : "#F59E0B";
        if (sx >= -4 && sx <= widthPx + 4) {
          ctx.fillRect(Math.round(sx), overlayTop, 4, overlayH);
        }
        if (ex >= -4 && ex <= widthPx + 4) {
          ctx.fillRect(Math.round(ex) - 4, overlayTop, 4, overlayH);
        }
      }

      // Segment label tag inside top-left corner of range
      if (w > 48) {
        const tag = seg.label || `Seg ${idx + 1}`;
        ctx.font = '600 10.5px "Inter", sans-serif';
        const textW = Math.min(w - 14, ctx.measureText(tag).width + 10);
        ctx.fillStyle = "rgba(11, 12, 14, 0.82)";
        ctx.fillRect(x0 + 6, overlayTop + 5, textW, 18);
        ctx.fillStyle = isActive ? "#ECEEF2" : "#8B929E";
        ctx.fillText(tag, x0 + 11, overlayTop + 8, Math.max(12, w - 20));
      }
    });

    // 6. Signature Keyframe Rail (bottom 18px)
    const visibleKfs = keyframes.filter(
      (kf) => kf.pts_sec >= viewStartSec - 0.1 && kf.pts_sec <= endSec + 0.1,
    );
    const avgKfSpacingPx =
      visibleKfs.length > 1 ? widthPx / visibleKfs.length : widthPx;

    if (avgKfSpacingPx < 3.5 && visibleKfs.length > 120) {
      // SPEC §2.3 Density gate: suppress clutter on all-intra ProRes/MJPEG when zoomed out
      ctx.fillStyle = "rgba(245, 158, 11, 0.22)";
      ctx.fillRect(0, KF_RAIL_Y + 7, widthPx, 3);
      ctx.fillStyle = "#8B929E";
      ctx.font = '500 9.5px "JetBrains Mono", monospace';
      ctx.fillText("DENSE / ALL-INTRA KEYFRAMES (ZOOM IN)", 10, KF_RAIL_Y + 3);
    } else {
      for (const kf of visibleKfs) {
        const kx = Math.round(secToX(kf.pts_sec)) + 0.5;
        const isSnapped =
          snappedKfSec !== null && Math.abs(kf.pts_sec - snappedKfSec) < 1e-4;
        const isOpenGop = kf.is_closed_gop === false;

        if (isSnapped) {
          ctx.fillStyle = "#FBBF24";
          ctx.fillRect(kx - 1.5, KF_RAIL_Y + 1, 3, KF_RAIL_H - 2);
        } else if (isOpenGop) {
          // Hollow amber tick for Open-GOP CRA keyframe
          ctx.strokeStyle = "rgba(245, 158, 11, 0.65)";
          ctx.lineWidth = 1;
          ctx.strokeRect(kx - 1.5, KF_RAIL_Y + 4, 3, KF_RAIL_H - 8);
        } else {
          // Crisp 1.5px solid amber vertical tick for closed IDR keyframe
          ctx.fillStyle = "rgba(245, 158, 11, 0.82)";
          ctx.fillRect(kx - 0.75, KF_RAIL_Y + 3, 1.5, KF_RAIL_H - 6);
        }
      }
    }

    // Rail label on far left
    ctx.fillStyle = "#7C8492";
    ctx.font = '600 9px "JetBrains Mono", monospace';
    ctx.fillText("KF", 6, KF_RAIL_Y + 4);

    // 7. Subtle Hover Ghost Cursor
    if (hoverSec !== null) {
      const hx = Math.round(secToX(hoverSec)) + 0.5;
      ctx.strokeStyle = "rgba(236, 238, 242, 0.28)";
      ctx.lineWidth = 1;
      ctx.beginPath();
      ctx.moveTo(hx, RULER_H);
      ctx.lineTo(hx, TOTAL_HEIGHT);
      ctx.stroke();
    }

    // 8. Razor Playhead (1.5px #F59E0B vertical line + crisp top diamond handle)
    const px = secToX(playheadSec);
    if (px >= -8 && px <= widthPx + 8) {
      const rx = Math.round(px) + 0.5;
      ctx.strokeStyle = "#F59E0B";
      ctx.lineWidth = 1.5;
      ctx.beginPath();
      ctx.moveTo(rx, 10);
      ctx.lineTo(rx, TOTAL_HEIGHT);
      ctx.stroke();

      // Top diamond razor head in ruler
      ctx.fillStyle = "#F59E0B";
      ctx.beginPath();
      ctx.moveTo(rx, 14);
      ctx.lineTo(rx - 5.5, 4);
      ctx.lineTo(rx + 5.5, 4);
      ctx.closePath();
      ctx.fill();
    }

    ctx.restore();
  }, [
    widthPx,
    durationSec,
    playheadSec,
    segments,
    activeSegmentId,
    keyframes,
    chapters,
    waveform,
    thumbnails,
    thumbLoadRev,
    invertCut,
    zoom,
    viewStartSec,
    visibleDur,
    hoverSec,
    snappedKfSec,
    secToX,
  ]);

  const handlePointerDown = (e: React.PointerEvent<HTMLCanvasElement>) => {
    const canvas = canvasRef.current;
    if (!canvas) return;
    const rect = canvas.getBoundingClientRect();
    const x = e.clientX - rect.left;
    const y = e.clientY - rect.top;

    canvas.setPointerCapture(e.pointerId);

    // Check if grabbing active segment In/Out handles first (within 8px)
    const activeSeg = segments.find((s) => s.id === activeSegmentId && s.end !== null);
    if (activeSeg && activeSeg.end !== null && y >= FILMSTRIP_Y && y <= WAVEFORM_Y + WAVEFORM_H) {
      const sx = secToX(activeSeg.start);
      const ex = secToX(activeSeg.end);
      if (Math.abs(x - sx) <= 9) {
        dragRef.current = {
          kind: "handle_start",
          segId: activeSeg.id,
          origEnd: activeSeg.end,
        };
        return;
      }
      if (Math.abs(x - ex) <= 9) {
        dragRef.current = {
          kind: "handle_end",
          segId: activeSeg.id,
          origStart: activeSeg.start,
        };
        return;
      }
    }

    // Clicking inside another segment body selects it AND scrubs playhead
    if (y >= FILMSTRIP_Y && y <= WAVEFORM_Y + WAVEFORM_H) {
      const clickSec = xToSec(x);
      const hitSeg = segments.find(
        (s) => s.end !== null && clickSec >= s.start && clickSec <= s.end,
      );
      if (hitSeg && hitSeg.id !== activeSegmentId) {
        onSelectSegment(hitSeg.id);
      }
    }

    dragRef.current = { kind: "scrub" };
    const { sec, snapped } = maybeSnapSec(xToSec(x));
    setSnappedKfSec(snapped);
    onSeek(sec);
  };

  const handlePointerMove = (e: React.PointerEvent<HTMLCanvasElement>) => {
    const canvas = canvasRef.current;
    if (!canvas) return;
    const rect = canvas.getBoundingClientRect();
    const x = e.clientX - rect.left;
    const rawSec = xToSec(x);
    setHoverSec(rawSec);

    const drag = dragRef.current;
    if (!drag) return;

    const { sec, snapped } = maybeSnapSec(rawSec);
    setSnappedKfSec(snapped);

    if (drag.kind === "scrub") {
      onSeek(sec);
    } else if (drag.kind === "handle_start") {
      const clamped = Math.min(sec, drag.origEnd - 0.05);
      onUpdateSegmentBounds(
        drag.segId,
        Math.max(0, clamped),
        drag.origEnd,
        `drag-start:${drag.segId}`,
      );
      onSeek(Math.max(0, clamped));
    } else if (drag.kind === "handle_end") {
      const clamped = Math.max(sec, drag.origStart + 0.05);
      onUpdateSegmentBounds(
        drag.segId,
        drag.origStart,
        Math.min(durationSec, clamped),
        `drag-end:${drag.segId}`,
      );
      onSeek(Math.min(durationSec, clamped));
    }
  };

  const handlePointerUp = (e: React.PointerEvent<HTMLCanvasElement>) => {
    const canvas = canvasRef.current;
    if (canvas && canvas.hasPointerCapture(e.pointerId)) {
      canvas.releasePointerCapture(e.pointerId);
    }
    dragRef.current = null;
    setSnappedKfSec(null);
  };

  // Cursor-anchored smooth zoom (`Ctrl+Scroll`) and horizontal pan (`Scroll` / `Shift+Scroll`)
  const handleWheel = (e: React.WheelEvent<HTMLCanvasElement>) => {
    if (durationSec <= 0) return;
    e.preventDefault();
    const rect = e.currentTarget.getBoundingClientRect();
    const x = e.clientX - rect.left;
    const cursorRatio = Math.max(0, Math.min(1, x / Math.max(1, widthPx)));
    const anchorSec = viewStartSec + cursorRatio * visibleDur;

    if (e.ctrlKey || e.metaKey || Math.abs(e.deltaY) > Math.abs(e.deltaX)) {
      if (e.ctrlKey || e.metaKey || !e.shiftKey) {
        const factor = e.deltaY < 0 ? 1.25 : 0.8;
        const nextZoom = Math.max(1, Math.min(40, zoom * factor));
        const nextVisible = durationSec / nextZoom;
        const nextStart = Math.max(
          0,
          Math.min(durationSec - nextVisible, anchorSec - cursorRatio * nextVisible),
        );
        onViewChange(nextZoom, nextStart);
        return;
      }
    }

    const delta = (Math.abs(e.deltaX) > 0 ? e.deltaX : e.deltaY) * 0.0015 * visibleDur;
    const nextStart = Math.max(0, Math.min(durationSec - visibleDur, viewStartSec + delta));
    onViewChange(zoom, nextStart);
  };

  return (
    <div
      ref={containerRef}
      className="relative w-full select-none"
      style={{
        height: `${TOTAL_HEIGHT}px`,
        backgroundColor: "var(--studio-panel)",
      }}
    >
      <canvas
        ref={canvasRef}
        role="slider"
        tabIndex={0}
        aria-label="Media timeline scrubber"
        aria-valuemin={0}
        aria-valuemax={Math.round(durationSec * 1000)}
        aria-valuenow={Math.round(playheadSec * 1000)}
        aria-valuetext={formatTimecode(playheadSec)}
        style={{
          width: "100%",
          height: `${TOTAL_HEIGHT}px`,
          display: "block",
          cursor: dragRef.current ? "ew-resize" : "crosshair",
        }}
        onPointerDown={handlePointerDown}
        onPointerMove={handlePointerMove}
        onPointerUp={handlePointerUp}
        onPointerLeave={() => setHoverSec(null)}
        onWheel={handleWheel}
      />

      {/* Hover timecode pill */}
      {hoverSec !== null && (
        <div
          className="pointer-events-none absolute top-1 right-2 rounded-[var(--radius-sm)] px-1.5 py-0.5 font-mono-tabular text-[10.5px]"
          style={{
            backgroundColor: "rgba(11, 12, 14, 0.88)",
            border: "1px solid var(--studio-border)",
            color: snappedKfSec !== null ? "var(--razor-amber)" : "var(--ink-secondary)",
          }}
        >
          {snappedKfSec !== null ? `KF ${formatTimecode(snappedKfSec)}` : formatTimecode(hoverSec)}
        </div>
      )}
    </div>
  );
}

function pickRulerStep(visibleDur: number, widthPx: number): number {
  const targetTicks = Math.max(4, Math.floor(widthPx / 110));
  const raw = visibleDur / targetTicks;
  const steps = [0.1, 0.25, 0.5, 1, 2, 5, 10, 15, 30, 60, 120, 300, 600, 1800];
  for (const s of steps) {
    if (s >= raw) return s;
  }
  return 3600;
}

function formatRulerLabel(sec: number, step: number): string {
  const m = Math.floor(sec / 60);
  const s = sec % 60;
  if (step < 1) {
    return `${String(m).padStart(2, "0")}:${s.toFixed(1).padStart(4, "0")}`;
  }
  return `${String(m).padStart(2, "0")}:${String(Math.floor(s)).padStart(2, "0")}`;
}
