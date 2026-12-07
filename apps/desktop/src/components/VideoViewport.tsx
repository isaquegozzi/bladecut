import { useEffect, useRef, useState } from "react";
import { backend, isTauriRuntime, type DecodedPreviewPacket } from "@/lib/backend";
import { formatTimecode } from "@/lib/utils";

interface VideoViewportProps {
  mediaLoaded: boolean;
  isAudioOnly: boolean;
  playing: boolean;
  frameTrigger: number;
  rotationCwDeg: number;
  playheadSec: number;
  durationSec: number;
  videoWidth: number;
  videoHeight: number;
  hwBackend: string;
  onPtsUpdate: (ptsSec: number) => void;
}

const VERTEX_SHADER = `#version 300 es
in vec2 a_pos;
out vec2 v_uv;
void main() {
  v_uv = vec2(a_pos.x * 0.5 + 0.5, 0.5 - a_pos.y * 0.5);
  gl_Position = vec4(a_pos, 0.0, 1.0);
}
`;

const FRAGMENT_SHADER = `#version 300 es
precision highp float;
in vec2 v_uv;
out vec4 outColor;

uniform sampler2D u_texY;
uniform sampler2D u_texU;
uniform sampler2D u_texV;
uniform int u_matrix;     // 0 = BT.709, 1 = BT.601, 2 = BT.2020
uniform int u_fullRange;  // 0 = TV limited, 1 = PC full
uniform int u_rotQuad;    // 0, 1 (90 CW), 2 (180), 3 (270 CW)

vec2 rotateUv(vec2 uv, int q) {
  if (q == 1) return vec2(uv.y, 1.0 - uv.x);
  if (q == 2) return vec2(1.0 - uv.x, 1.0 - uv.y);
  if (q == 3) return vec2(1.0 - uv.y, uv.x);
  return uv;
}

void main() {
  vec2 uv = rotateUv(v_uv, u_rotQuad);
  float y = texture(u_texY, uv).r;
  float u = texture(u_texU, uv).r - 0.5;
  float v = texture(u_texV, uv).r - 0.5;

  if (u_fullRange == 0) {
    y = (y - 0.0627451) * 1.16438356;
    u *= 1.13839286;
    v *= 1.13839286;
  }

  vec3 rgb;
  if (u_matrix == 1) {
    // BT.601
    rgb = vec3(
      y + 1.4020 * v,
      y - 0.344136 * u - 0.714136 * v,
      y + 1.7720 * u
    );
  } else if (u_matrix == 2) {
    // BT.2020
    rgb = vec3(
      y + 1.4746 * v,
      y - 0.164553 * u - 0.571353 * v,
      y + 1.8814 * u
    );
  } else {
    // BT.709 default
    rgb = vec3(
      y + 1.5748 * v,
      y - 0.187324 * u - 0.468124 * v,
      y + 1.8556 * u
    );
  }

  outColor = vec4(clamp(rgb, 0.0, 1.0), 1.0);
}
`;

interface GlPipeline {
  gl: WebGL2RenderingContext;
  program: WebGLProgram;
  texY: WebGLTexture;
  texU: WebGLTexture;
  texV: WebGLTexture;
  uMatrix: WebGLUniformLocation | null;
  uFullRange: WebGLUniformLocation | null;
  uRotQuad: WebGLUniformLocation | null;
  allocatedW: number;
  allocatedH: number;
}

function compileShader(
  gl: WebGL2RenderingContext,
  type: number,
  source: string,
): WebGLShader | null {
  const shader = gl.createShader(type);
  if (!shader) return null;
  gl.shaderSource(shader, source);
  gl.compileShader(shader);
  if (!gl.getShaderParameter(shader, gl.COMPILE_STATUS)) {
    gl.deleteShader(shader);
    return null;
  }
  return shader;
}

function createGlPipeline(canvas: HTMLCanvasElement): GlPipeline | null {
  const gl = canvas.getContext("webgl2", {
    alpha: false,
    antialias: false,
    depth: false,
    stencil: false,
    desynchronized: true,
    powerPreference: "high-performance",
  });
  if (!gl) return null;

  const vs = compileShader(gl, gl.VERTEX_SHADER, VERTEX_SHADER);
  const fs = compileShader(gl, gl.FRAGMENT_SHADER, FRAGMENT_SHADER);
  if (!vs || !fs) return null;

  const program = gl.createProgram();
  if (!program) return null;
  gl.attachShader(program, vs);
  gl.attachShader(program, fs);
  gl.linkProgram(program);
  gl.deleteShader(vs);
  gl.deleteShader(fs);
  if (!gl.getProgramParameter(program, gl.LINK_STATUS)) {
    gl.deleteProgram(program);
    return null;
  }

  const quad = new Float32Array([-1, -1, 1, -1, -1, 1, 1, 1]);
  const vbo = gl.createBuffer();
  gl.bindBuffer(gl.ARRAY_BUFFER, vbo);
  gl.bufferData(gl.ARRAY_BUFFER, quad, gl.STATIC_DRAW);

  const posLoc = gl.getAttribLocation(program, "a_pos");
  gl.enableVertexAttribArray(posLoc);
  gl.vertexAttribPointer(posLoc, 2, gl.FLOAT, false, 0, 0);

  const makeTex = (unit: number): WebGLTexture | null => {
    const tex = gl.createTexture();
    if (!tex) return null;
    gl.activeTexture(gl.TEXTURE0 + unit);
    gl.bindTexture(gl.TEXTURE_2D, tex);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MIN_FILTER, gl.LINEAR);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MAG_FILTER, gl.LINEAR);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_S, gl.CLAMP_TO_EDGE);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_T, gl.CLAMP_TO_EDGE);
    return tex;
  };

  const texY = makeTex(0);
  const texU = makeTex(1);
  const texV = makeTex(2);
  if (!texY || !texU || !texV) return null;

  gl.useProgram(program);
  gl.uniform1i(gl.getUniformLocation(program, "u_texY"), 0);
  gl.uniform1i(gl.getUniformLocation(program, "u_texU"), 1);
  gl.uniform1i(gl.getUniformLocation(program, "u_texV"), 2);

  return {
    gl,
    program,
    texY,
    texU,
    texV,
    uMatrix: gl.getUniformLocation(program, "u_matrix"),
    uFullRange: gl.getUniformLocation(program, "u_fullRange"),
    uRotQuad: gl.getUniformLocation(program, "u_rotQuad"),
    allocatedW: 0,
    allocatedH: 0,
  };
}

function drawYuvFrame(pipe: GlPipeline, frame: DecodedPreviewPacket, overrideRotDeg: number) {
  const { gl } = pipe;
  const rotDeg = ((overrideRotDeg ?? frame.rotationCwDeg) % 360 + 360) % 360;
  const swapped = rotDeg === 90 || rotDeg === 270;
  const canvasW = swapped ? frame.height : frame.width;
  const canvasH = swapped ? frame.width : frame.height;

  if (gl.canvas.width !== canvasW || gl.canvas.height !== canvasH) {
    gl.canvas.width = canvasW;
    gl.canvas.height = canvasH;
  }
  gl.viewport(0, 0, canvasW, canvasH);
  gl.pixelStorei(gl.UNPACK_ALIGNMENT, 1);

  const uvW = frame.width >> 1;
  const uvH = frame.height >> 1;
  const needAlloc = pipe.allocatedW !== frame.width || pipe.allocatedH !== frame.height;

  gl.activeTexture(gl.TEXTURE0);
  gl.bindTexture(gl.TEXTURE_2D, pipe.texY);
  if (needAlloc) {
    gl.texImage2D(gl.TEXTURE_2D, 0, gl.R8, frame.width, frame.height, 0, gl.RED, gl.UNSIGNED_BYTE, frame.yPlane);
  } else {
    gl.texSubImage2D(gl.TEXTURE_2D, 0, 0, 0, frame.width, frame.height, gl.RED, gl.UNSIGNED_BYTE, frame.yPlane);
  }

  gl.activeTexture(gl.TEXTURE1);
  gl.bindTexture(gl.TEXTURE_2D, pipe.texU);
  if (needAlloc) {
    gl.texImage2D(gl.TEXTURE_2D, 0, gl.R8, uvW, uvH, 0, gl.RED, gl.UNSIGNED_BYTE, frame.uPlane);
  } else {
    gl.texSubImage2D(gl.TEXTURE_2D, 0, 0, 0, uvW, uvH, gl.RED, gl.UNSIGNED_BYTE, frame.uPlane);
  }

  gl.activeTexture(gl.TEXTURE2);
  gl.bindTexture(gl.TEXTURE_2D, pipe.texV);
  if (needAlloc) {
    gl.texImage2D(gl.TEXTURE_2D, 0, gl.R8, uvW, uvH, 0, gl.RED, gl.UNSIGNED_BYTE, frame.vPlane);
    pipe.allocatedW = frame.width;
    pipe.allocatedH = frame.height;
  } else {
    gl.texSubImage2D(gl.TEXTURE_2D, 0, 0, 0, uvW, uvH, gl.RED, gl.UNSIGNED_BYTE, frame.vPlane);
  }

  gl.useProgram(pipe.program);
  gl.uniform1i(pipe.uMatrix, frame.colorMatrix);
  gl.uniform1i(pipe.uFullRange, frame.isFullRange ? 1 : 0);
  gl.uniform1i(pipe.uRotQuad, Math.round(rotDeg / 90) % 4);
  gl.drawArrays(gl.TRIANGLE_STRIP, 0, 4);
}

/**
 * Generates a deterministic SMPTE-style mastering calibration pattern directly in Canvas 2D
 * ONLY when running outside the native Tauri runtime (e.g., Chrome DevTools visual audit mode).
 */
function drawBrowserPreviewMonitor(
  canvas: HTMLCanvasElement,
  ptsSec: number,
  durationSec: number,
  w: number,
  h: number,
) {
  const cw = w || 1280;
  const ch = h || 720;
  if (canvas.width !== cw || canvas.height !== ch) {
    canvas.width = cw;
    canvas.height = ch;
  }
  const ctx = canvas.getContext("2d");
  if (!ctx) return;

  // Calibrated SMPTE RP 219 inspired studio bars (muted broadcast luminance)
  const bars = ["#b8b8b8", "#b4b418", "#18b4b4", "#18b418", "#b418b4", "#b41818", "#1818b4"];
  const barW = cw / bars.length;
  const topH = Math.floor(ch * 0.68);
  bars.forEach((col, i) => {
    ctx.fillStyle = col;
    ctx.fillRect(i * barW, 0, Math.ceil(barW), topH);
  });

  // Lower castellations & PLUGE calibration strip
  const midH = Math.floor(ch * 0.08);
  const mids = ["#1818b4", "#131313", "#b418b4", "#131313", "#18b4b4", "#131313", "#b8b8b8"];
  mids.forEach((col, i) => {
    ctx.fillStyle = col;
    ctx.fillRect(i * barW, topH, Math.ceil(barW), midH);
  });

  ctx.fillStyle = "#101216";
  ctx.fillRect(0, topH + midH, cw, ch - topH - midH);
  ctx.fillStyle = "#1a2840";
  ctx.fillRect(0, topH + midH, cw * 0.22, ch - topH - midH);
  ctx.fillStyle = "#d8dce2";
  ctx.fillRect(cw * 0.22, topH + midH, cw * 0.18, ch - topH - midH);
  ctx.fillStyle = "#261b48";
  ctx.fillRect(cw * 0.4, topH + midH, cw * 0.18, ch - topH - midH);

  // Subtle center crosshair + safe-area hairline
  ctx.strokeStyle = "rgba(255,255,255,0.22)";
  ctx.lineWidth = 1;
  ctx.strokeRect(cw * 0.05, ch * 0.05, cw * 0.9, ch * 0.9);

  // Burned-in SMPTE monitor timecode plate (matching synthetic fixture aesthetics)
  ctx.fillStyle = "rgba(11, 12, 14, 0.84)";
  ctx.fillRect(36, 36, 460, 74);
  ctx.strokeStyle = "rgba(255, 255, 255, 0.14)";
  ctx.strokeRect(36, 36, 460, 74);

  ctx.fillStyle = "#ECEEF2";
  ctx.font = '600 28px "JetBrains Mono", monospace';
  const frameNum = Math.floor(ptsSec * 30);
  ctx.fillText(`HEVC  ${formatTimecode(ptsSec)}  F=${String(frameNum).padStart(4, "0")}`, 54, 83);

  // Progress bar line inside calibration deck
  const pct = durationSec > 0 ? Math.min(1, Math.max(0, ptsSec / durationSec)) : 0;
  ctx.fillStyle = "rgba(255,255,255,0.12)";
  ctx.fillRect(36, ch - 42, cw - 72, 4);
  ctx.fillStyle = "#F59E0B";
  ctx.fillRect(36, ch - 42, (cw - 72) * pct, 4);
}

export function VideoViewport({
  mediaLoaded,
  isAudioOnly,
  playing,
  frameTrigger,
  rotationCwDeg,
  playheadSec,
  durationSec,
  videoWidth,
  videoHeight,
  hwBackend,
  onPtsUpdate,
}: VideoViewportProps) {
  const canvasRef = useRef<HTMLCanvasElement | null>(null);
  const glRef = useRef<GlPipeline | null>(null);
  const lastSeqRef = useRef<number>(0);
  const inFlightRef = useRef<boolean>(false);
  const lastFrameRef = useRef<DecodedPreviewPacket | null>(null);
  const rotRef = useRef<number>(rotationCwDeg);
  const [renderError, setRenderError] = useState<string | null>(null);
  const [uploadMs, setUploadMs] = useState<number>(0);

  rotRef.current = rotationCwDeg;

  // Redraw immediately when rotation changes on an already-decoded frame
  useEffect(() => {
    if (glRef.current && lastFrameRef.current) {
      drawYuvFrame(glRef.current, lastFrameRef.current, rotationCwDeg);
    }
  }, [rotationCwDeg]);

  // Browser preview fallback (non-Tauri Chrome DevTools mode)
  useEffect(() => {
    if (!mediaLoaded || isAudioOnly || isTauriRuntime()) return;
    if (canvasRef.current) {
      drawBrowserPreviewMonitor(
        canvasRef.current,
        playheadSec,
        durationSec,
        videoWidth,
        videoHeight,
      );
    }
  }, [mediaLoaded, isAudioOnly, playheadSec, durationSec, videoWidth, videoHeight]);

  // Initialize & dispose WebGL2 YUV420P pipeline once per loaded video
  useEffect(() => {
    if (!mediaLoaded || isAudioOnly || !isTauriRuntime()) return;
    const canvas = canvasRef.current;
    if (!canvas) return;

    const pipe = createGlPipeline(canvas);
    if (!pipe) {
      setRenderError("WebGL2 context unavailable on this WebView.");
      return;
    }
    setRenderError(null);
    glRef.current = pipe;
    lastSeqRef.current = 0;

    return () => {
      pipe.gl.deleteTexture(pipe.texY);
      pipe.gl.deleteTexture(pipe.texU);
      pipe.gl.deleteTexture(pipe.texV);
      pipe.gl.deleteProgram(pipe.program);
      glRef.current = null;
      lastFrameRef.current = null;
    };
  }, [mediaLoaded, isAudioOnly]);

  // Event-driven paused fetch + 60fps rAF loop ONLY while actively playing (0 idle IPC/CPU)
  useEffect(() => {
    if (!mediaLoaded || isAudioOnly || !isTauriRuntime()) return;

    let alive = true;
    let rafId = 0;
    const timers: number[] = [];

    const pullOnce = (): Promise<boolean> => {
      if (!alive || inFlightRef.current || !glRef.current) {
        return Promise.resolve(false);
      }
      inFlightRef.current = true;
      return backend
        .pullPreviewFrame(lastSeqRef.current)
        .then((pkt) => {
          if (!alive) return false;
          if (pkt && glRef.current) {
            const t0 = performance.now();
            drawYuvFrame(glRef.current, pkt, rotRef.current);
            const dt = performance.now() - t0;
            setUploadMs(dt);
            lastSeqRef.current = pkt.seq;
            lastFrameRef.current = pkt;
            onPtsUpdate(pkt.ptsSec);
            return true;
          }
          return false;
        })
        .catch(() => false)
        .finally(() => {
          inFlightRef.current = false;
        });
    };

    if (playing) {
      const tick = () => {
        if (!alive) return;
        void pullOnce();
        rafId = requestAnimationFrame(tick);
      };
      rafId = requestAnimationFrame(tick);
    } else {
      // Pull immediately + brief settling probes for async seek/step/initial decode, then go completely quiet
      let gotNew = false;
      const runProbe = () => {
        if (!alive || gotNew) return;
        void pullOnce().then((updated) => {
          if (updated) gotNew = true;
        });
      };
      runProbe();
      for (const delay of [20, 60, 130, 260]) {
        timers.push(window.setTimeout(runProbe, delay));
      }
    }

    return () => {
      alive = false;
      if (rafId) cancelAnimationFrame(rafId);
      for (const id of timers) window.clearTimeout(id);
    };
  }, [mediaLoaded, isAudioOnly, playing, frameTrigger, onPtsUpdate]);

  const swapped = rotationCwDeg === 90 || rotationCwDeg === 270;
  const aspectW = swapped ? videoHeight || 9 : videoWidth || 16;
  const aspectH = swapped ? videoWidth || 16 : videoHeight || 9;

  return (
    <div
      className="relative flex flex-1 min-h-0 items-center justify-center overflow-hidden p-4"
      style={{ backgroundColor: "var(--studio-canvas)" }}
    >
      {isAudioOnly ? (
        <div
          className="flex flex-col items-center justify-center gap-2 rounded-[var(--radius-lg)] px-8 py-6"
          style={{
            backgroundColor: "var(--studio-panel)",
            border: "1px solid var(--studio-border)",
          }}
        >
          <span
            className="font-mono-tabular text-[11px] uppercase tracking-[0.08em]"
            style={{ color: "var(--ink-meta)" }}
          >
            Audio-Only Mastering Mode
          </span>
          <span
            className="font-mono-tabular text-2xl font-semibold"
            style={{ color: "var(--ink-primary)" }}
          >
            {formatTimecode(playheadSec)}
          </span>
        </div>
      ) : (
        <div
          className="relative flex max-h-full max-w-full items-center justify-center"
          style={{ aspectRatio: `${aspectW} / ${aspectH}` }}
        >
          <canvas
            ref={canvasRef}
            aria-label="Video preview monitor"
            className="block max-h-full max-w-full rounded-[var(--radius-sm)] object-contain"
            style={{
              backgroundColor: "#050608",
              outline: "1px solid rgba(255, 255, 255, 0.08)",
              outlineOffset: "-1px",
            }}
          />

          {/* Subtle mastering telemetry badge (bottom-right corner, never obstructing center) */}
          <div
            className="pointer-events-none absolute right-2.5 bottom-2.5 flex items-center gap-2 rounded-[var(--radius-sm)] px-2 py-0.5 font-mono-tabular text-[10.5px]"
            style={{
              backgroundColor: "rgba(11, 12, 14, 0.78)",
              border: "1px solid var(--studio-border)",
              color: "var(--ink-secondary)",
            }}
          >
            <span>{hwBackend.toUpperCase()}</span>
            {uploadMs > 0 && (
              <>
                <span aria-hidden="true" style={{ color: "var(--ink-disabled)" }}>
                  ·
                </span>
                <span>{uploadMs.toFixed(1)}ms</span>
              </>
            )}
          </div>

          {renderError && (
            <div
              role="alert"
              className="absolute inset-0 flex items-center justify-center rounded-[var(--radius-sm)] p-4 text-center text-xs"
              style={{
                backgroundColor: "rgba(11, 12, 14, 0.9)",
                color: "var(--status-danger)",
              }}
            >
              {renderError}
            </div>
          )}
        </div>
      )}
    </div>
  );
}
