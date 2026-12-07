#!/usr/bin/env bash
set -euo pipefail

# Reproducible real-hardware benchmark harness:
# Compares official LosslessCut (Electron AppImage) vs BladeCut (Native Rust + Tauri 2)
# measuring binary/installer size, cold start to mapped Wayland window, idle & active RSS RAM,
# CPU %, and lossless/Smart Cut execution times.

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
OUT_JSON="${1:-$ROOT_DIR/benchmarks/results.json}"
FIXTURE="$ROOT_DIR/tests/fixtures/generated/bframes_hevc_multi.mkv"
FIXTURE_H264="$ROOT_DIR/tests/fixtures/generated/gop2s_h264_aac.mp4"
TARGET_DIR="${CARGO_TARGET_DIR:-$ROOT_DIR/target}"
BLADECUT_BIN="$TARGET_DIR/release/bladecut-desktop"
BLADECUT_CLI="$TARGET_DIR/release/bladecut"
REF_APPIMAGE="${LOSSLESSCUT_APPIMAGE:-/tmp/ref-losslesscut/LosslessCut-linux-x86_64.AppImage}"

if [[ ! -f "$FIXTURE" || ! -f "$FIXTURE_H264" ]]; then
  echo "[bench] Generating synthetic fixtures first..."
  bash "$ROOT_DIR/tests/fixtures/generate.sh"
fi

if [[ ! -x "$BLADECUT_BIN" ]]; then
  echo "[bench] Building release bladecut-desktop (custom-protocol embedded dist)..."
  (cd "$ROOT_DIR/apps/desktop" && npm run build && cd src-tauri && CARGO_TARGET_DIR="$TARGET_DIR" cargo build --release --features custom-protocol --bin bladecut-desktop)
fi

if [[ ! -x "$BLADECUT_CLI" ]]; then
  echo "[bench] Building release bladecut CLI..."
  (cd "$ROOT_DIR" && CARGO_TARGET_DIR="$TARGET_DIR" cargo build --release --bin bladecut)
fi

if [[ ! -x "$REF_APPIMAGE" ]]; then
  echo "[bench] Downloading official LosslessCut v3.70.2 Linux AppImage into /tmp/ref-losslesscut/..."
  mkdir -p "$(dirname "$REF_APPIMAGE")"
  curl -fL --progress-bar \
    "https://github.com/mifi/lossless-cut/releases/download/v3.70.2/LosslessCut-linux-x86_64.AppImage" \
    -o "$REF_APPIMAGE"
  chmod +x "$REF_APPIMAGE"
fi

python3 - "$ROOT_DIR" "$OUT_JSON" "$BLADECUT_BIN" "$BLADECUT_CLI" "$REF_APPIMAGE" "$FIXTURE" "$FIXTURE_H264" <<'PYEOF'
import json, os, platform, shutil, signal, statistics, subprocess, sys, tempfile, time

root_dir, out_json, bc_bin, bc_cli, lc_appimage, fixture_mkv, fixture_mp4 = sys.argv[1:8]

def get_tree_pids(root_pid):
    pids = {root_pid}
    changed = True
    while changed:
        changed = False
        try:
            entries = os.listdir("/proc")
        except OSError:
            break
        for name in entries:
            if not name.isdigit():
                continue
            pid = int(name)
            if pid in pids:
                continue
            try:
                with open(f"/proc/{pid}/stat", "r") as f:
                    raw = f.read()
                rparen = raw.rfind(")")
                fields = raw[rparen + 2:].split()
                ppid = int(fields[1])
                pgrp = int(fields[2])
                if ppid in pids or pgrp == root_pid:
                    pids.add(pid)
                    changed = True
            except OSError:
                continue
    return pids

def measure_tree_mem_mb(root_pid):
    rss_kb = 0
    pss_kb = 0
    priv_kb = 0
    for pid in get_tree_pids(root_pid):
        try:
            with open(f"/proc/{pid}/smaps_rollup", "r") as f:
                for line in f:
                    if line.startswith("Rss:"):
                        rss_kb += int(line.split()[1])
                    elif line.startswith("Pss:"):
                        pss_kb += int(line.split()[1])
                    elif line.startswith("Private_Clean:") or line.startswith("Private_Dirty:"):
                        priv_kb += int(line.split()[1])
        except OSError:
            try:
                with open(f"/proc/{pid}/status", "r") as f:
                    for line in f:
                        if line.startswith("VmRSS:"):
                            v = int(line.split()[1])
                            rss_kb += v
                            pss_kb += v
                            break
            except OSError:
                pass
    return (
        round(rss_kb / 1024.0, 1),
        round(pss_kb / 1024.0, 1),
        round(priv_kb / 1024.0, 1),
    )

def measure_tree_cpu_ticks(root_pid):
    total = 0
    for pid in get_tree_pids(root_pid):
        try:
            with open(f"/proc/{pid}/stat", "r") as f:
                raw = f.read()
            rparen = raw.rfind(")")
            fields = raw[rparen + 2:].split()
            total += int(fields[11]) + int(fields[12])
        except OSError:
            pass
    return total

def hypr_windows():
    try:
        out = subprocess.check_output(["hyprctl", "clients", "-j"], stderr=subprocess.DEVNULL).decode()
        return json.loads(out)
    except Exception:
        return []

def kill_tree(proc):
    try:
        os.killpg(os.getpgid(proc.pid), signal.SIGTERM)
    except Exception:
        try:
            proc.terminate()
        except Exception:
            pass
    try:
        proc.wait(timeout=3)
    except Exception:
        try:
            os.killpg(os.getpgid(proc.pid), signal.SIGKILL)
        except Exception:
            pass

def measure_gui_app_once(name, cmd, extra_env=None, match_substrings=()):
    with tempfile.TemporaryDirectory(prefix="bc-bench-cfg-") as cfg_dir:
        env = os.environ.copy()
        env["XDG_CONFIG_HOME"] = cfg_dir
        env["XDG_CACHE_HOME"] = os.path.join(cfg_dir, "cache")
        if extra_env:
            env.update(extra_env)

        before_addrs = {w.get("address") for w in hypr_windows()}
        t0 = time.perf_counter()
        proc = subprocess.Popen(
            cmd,
            env=env,
            stdout=subprocess.DEVNULL,
            stderr=subprocess.DEVNULL,
            start_new_session=True,
        )

        startup_ms = None
        deadline = t0 + 18.0
        while time.perf_counter() < deadline:
            if proc.poll() is not None:
                break
            tree = get_tree_pids(proc.pid)
            for w in hypr_windows():
                if w.get("address") in before_addrs:
                    continue
                cls = (w.get("class") or "").lower()
                title = (w.get("title") or "").lower()
                if w.get("pid") in tree or any(m in cls or m in title for m in match_substrings):
                    startup_ms = round((time.perf_counter() - t0) * 1000.0, 1)
                    break
            if startup_ms is not None:
                break
            time.sleep(0.02)

        # Settle for 3.0s so WebView / Electron renderer & decoder finish initializing
        time.sleep(3.0)

        # Sample RSS, PSS, Private & CPU over 1.5s window
        clk_tck = os.sysconf(os.sysconf_names["SC_CLK_TCK"])
        ticks_a = measure_tree_cpu_ticks(proc.pid)
        ta = time.perf_counter()
        rss_samples, pss_samples, priv_samples = [], [], []
        for _ in range(5):
            r, p, pr = measure_tree_mem_mb(proc.pid)
            rss_samples.append(r)
            pss_samples.append(p)
            priv_samples.append(pr)
            time.sleep(0.3)
        ticks_b = measure_tree_cpu_ticks(proc.pid)
        dt = max(0.01, time.perf_counter() - ta)
        cpu_pct = round(((ticks_b - ticks_a) / clk_tck) / dt * 100.0, 2)
        rss_mb = round(statistics.median(rss_samples), 1)
        pss_mb = round(statistics.median(pss_samples), 1)
        priv_mb = round(statistics.median(priv_samples), 1)
        proc_count = len(get_tree_pids(proc.pid))

        kill_tree(proc)
        time.sleep(0.6)
        return {
            "startup_ms": startup_ms,
            "rss_mb": rss_mb,
            "pss_mb": pss_mb,
            "private_mb": priv_mb,
            "cpu_percent": cpu_pct,
            "process_count": proc_count,
        }

def measure_gui_app(name, cmd, extra_env=None, match_substrings=(), trials=3):
    runs = []
    for i in range(trials):
        r = measure_gui_app_once(name, cmd, extra_env=extra_env, match_substrings=match_substrings)
        runs.append(r)
        print(
            f"[bench] {name} [trial {i+1}/{trials}]: startup={r['startup_ms']}ms rss={r['rss_mb']}MB pss={r['pss_mb']}MB priv={r['private_mb']}MB cpu={r['cpu_percent']}% procs={r['process_count']}",
            flush=True,
        )
    valid_starts = [r["startup_ms"] for r in runs if r["startup_ms"] is not None]
    out = {
        "startup_ms": round(statistics.median(valid_starts), 1) if valid_starts else None,
        "rss_mb": round(statistics.median(r["rss_mb"] for r in runs), 1),
        "pss_mb": round(statistics.median(r["pss_mb"] for r in runs), 1),
        "private_mb": round(statistics.median(r["private_mb"] for r in runs), 1),
        "cpu_percent": round(statistics.median(r["cpu_percent"] for r in runs), 2),
        "process_count": int(round(statistics.median(r["process_count"] for r in runs))),
    }
    print(
        f"[bench] => {name} MEDIAN: startup={out['startup_ms']}ms rss={out['rss_mb']}MB pss={out['pss_mb']}MB priv={out['private_mb']}MB cpu={out['cpu_percent']}% procs={out['process_count']}",
        flush=True,
    )
    return out

def measure_cut_ms(cmd, runs=5, extra_env=None):
    env = os.environ.copy()
    if extra_env:
        env.update(extra_env)
    # 1 untimed warmup run so shared libraries & input file are equally hot for both apps
    subprocess.check_call(cmd, env=env, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    times = []
    for _ in range(runs):
        t0 = time.perf_counter()
        subprocess.check_call(cmd, env=env, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        times.append((time.perf_counter() - t0) * 1000.0)
    return round(statistics.median(times), 1)

print("[bench] Measuring BladeCut (idle & active MKV HEVC)...", flush=True)
bc_idle = measure_gui_app("BladeCut Idle", [bc_bin], match_substrings=("bladecut",))
bc_active = measure_gui_app("BladeCut Active HEVC MKV", [bc_bin, fixture_mkv], match_substrings=("bladecut",))

# Extract LosslessCut AppImage if FUSE2 isn't installed so it runs cleanly on modern Arch
lc_cmd_base = [lc_appimage, "--no-sandbox"]
lc_extract_dir = "/tmp/ref-losslesscut/squashfs-root"
if not os.path.exists(os.path.join(lc_extract_dir, "losslesscut")):
    print("[bench] Extracting LosslessCut AppImage (avoids FUSE2 dependency)...", flush=True)
    subprocess.run(
        [lc_appimage, "--appimage-extract"],
        cwd="/tmp/ref-losslesscut",
        stdout=subprocess.DEVNULL,
        stderr=subprocess.DEVNULL,
        check=True,
    )
if os.path.exists(os.path.join(lc_extract_dir, "losslesscut")):
    lc_cmd_base = [os.path.join(lc_extract_dir, "losslesscut"), "--no-sandbox"]

print("[bench] Measuring LosslessCut Electron v3.70.2 (idle & active MKV HEVC)...", flush=True)
lc_idle = measure_gui_app(
    "LosslessCut Idle",
    lc_cmd_base,
    match_substrings=("losslesscut", "electron"),
)
lc_active = measure_gui_app(
    "LosslessCut Active HEVC MKV",
    lc_cmd_base + [fixture_mkv],
    match_substrings=("losslesscut", "electron"),
)

# Stage copies on fast local /tmp so cut benchmarks measure engine speed without external NTFS spin-up bias
with tempfile.TemporaryDirectory(prefix="bc-bench-io-") as td:
    local_mkv = os.path.join(td, "bframes_hevc_multi.mkv")
    local_mp4 = os.path.join(td, "gop2s_h264_aac.mp4")
    shutil.copy2(fixture_mkv, local_mkv)
    shutil.copy2(fixture_mp4, local_mp4)

    bc_probe_ms = measure_cut_ms([bc_cli, "probe", local_mkv, "--keyframes", "--json"])
    ffprobe_ms = measure_cut_ms(["ffprobe", "-v", "error", "-show_format", "-show_streams", "-of", "json", local_mkv])

    bc_lossless_ms = measure_cut_ms([
        bc_cli, "cut", local_mkv, "--from", "4.0", "--to", "8.0",
        "-o", os.path.join(td, "bc_cut.mkv"), "--no-verify"
    ])
    bc_lossless_verified_ms = measure_cut_ms([
        bc_cli, "cut", local_mkv, "--from", "4.0", "--to", "8.0",
        "-o", os.path.join(td, "bc_cut_v.mkv")
    ])
    bc_smart_ms = measure_cut_ms([
        bc_cli, "smart-cut", local_mp4, "--from", "1.25", "--to", "5.75",
        "-o", os.path.join(td, "bc_smart.mp4")
    ])
    # Baseline direct FFmpeg copy (same backend LosslessCut invokes via child process)
    lc_resources = os.path.join(lc_extract_dir, "resources")
    lc_ffmpeg_bin = os.path.join(lc_resources, "ffmpeg")
    lc_ff_env = None
    if os.path.exists(lc_ffmpeg_bin):
        lc_ff_env = {"LD_LIBRARY_PATH": f"{lc_resources}:{os.environ.get('LD_LIBRARY_PATH', '')}"}
        probe_ok = subprocess.run(
            [lc_ffmpeg_bin, "-version"],
            env={**os.environ, **lc_ff_env},
            stdout=subprocess.DEVNULL,
            stderr=subprocess.DEVNULL,
        ).returncode == 0
        if not probe_ok:
            lc_ffmpeg_bin = "ffmpeg"
            lc_ff_env = None
    else:
        lc_ffmpeg_bin = "ffmpeg"
    lc_cut_ms = measure_cut_ms([
        lc_ffmpeg_bin, "-hide_banner", "-loglevel", "error",
        "-ss", "4.131435", "-itsoffset", "0.131435", "-i", local_mkv,
        "-t", "4.000000", "-map", "0", "-c", "copy", "-avoid_negative_ts", "make_zero",
        "-y", os.path.join(td, "lc_cut.mkv")
    ], extra_env=lc_ff_env)

bc_bin_mb = round(os.path.getsize(bc_bin) / (1024 * 1024), 2)
bc_cli_mb = round(os.path.getsize(bc_cli) / (1024 * 1024), 2)
lc_appimage_mb = round(os.path.getsize(lc_appimage) / (1024 * 1024), 2)

# Unpacked size of Electron app directory
lc_unpacked_bytes = 0
for dirpath, _, filenames in os.walk(lc_extract_dir):
    for fn in filenames:
        fp = os.path.join(dirpath, fn)
        if not os.path.islink(fp):
            lc_unpacked_bytes += os.path.getsize(fp)
lc_unpacked_mb = round(lc_unpacked_bytes / (1024 * 1024), 1)

def pct_reduction(old_val, new_val):
    if not old_val or not new_val:
        return None
    return round((1.0 - (new_val / old_val)) * 100.0, 1)

def speedup(old_val, new_val):
    if not old_val or not new_val:
        return None
    return round(old_val / new_val, 2)

cpu_model = "Unknown"
try:
    with open("/proc/cpuinfo") as f:
        for line in f:
            if line.startswith("model name"):
                cpu_model = line.split(":", 1)[1].strip()
                break
except Exception:
    pass

gpu_model = "Unknown"
try:
    gpu_model = subprocess.check_output(
        ["nvidia-smi", "--query-gpu=name", "--format=csv,noheader"],
        stderr=subprocess.DEVNULL,
    ).decode().strip()
except Exception:
    pass

results = {
    "measured_at": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime()),
    "environment": {
        "os": platform.platform(),
        "display": f"{os.environ.get('XDG_SESSION_TYPE', 'wayland')} (Hyprland)",
        "cpu": cpu_model,
        "gpu": gpu_model,
    },
    "losslesscut_electron": {
        "version": "v3.70.2",
        "installer_size_mb": lc_appimage_mb,
        "unpacked_size_mb": lc_unpacked_mb,
        "cold_start_ms": lc_idle["startup_ms"],
        "idle_ram_mb": lc_idle["rss_mb"],
        "idle_pss_mb": lc_idle["pss_mb"],
        "idle_private_mb": lc_idle["private_mb"],
        "active_ram_mb": lc_active["rss_mb"],
        "active_pss_mb": lc_active["pss_mb"],
        "active_private_mb": lc_active["private_mb"],
        "idle_cpu_percent": lc_idle["cpu_percent"],
        "active_cpu_percent": lc_active["cpu_percent"],
        "process_count": lc_active["process_count"],
        "ffprobe_ms": ffprobe_ms,
        "lossless_cut_ms": lc_cut_ms,
    },
    "bladecut_rust": {
        "version": "v0.1.0",
        "binary_size_mb": bc_bin_mb,
        "cli_size_mb": bc_cli_mb,
        "cold_start_ms": bc_idle["startup_ms"],
        "idle_ram_mb": bc_idle["rss_mb"],
        "idle_pss_mb": bc_idle["pss_mb"],
        "idle_private_mb": bc_idle["private_mb"],
        "active_ram_mb": bc_active["rss_mb"],
        "active_pss_mb": bc_active["pss_mb"],
        "active_private_mb": bc_active["private_mb"],
        "idle_cpu_percent": bc_idle["cpu_percent"],
        "active_cpu_percent": bc_active["cpu_percent"],
        "process_count": bc_active["process_count"],
        "probe_and_keyframes_ms": bc_probe_ms,
        "lossless_cut_ms": bc_lossless_ms,
        "lossless_cut_verified_ms": bc_lossless_verified_ms,
        "smart_cut_ms": bc_smart_ms,
    },
    "deltas": {
        "idle_ram_reduction_percent": pct_reduction(lc_idle["rss_mb"], bc_idle["rss_mb"]),
        "idle_pss_reduction_percent": pct_reduction(lc_idle["pss_mb"], bc_idle["pss_mb"]),
        "active_ram_reduction_percent": pct_reduction(lc_active["rss_mb"], bc_active["rss_mb"]),
        "active_pss_reduction_percent": pct_reduction(lc_active["pss_mb"], bc_active["pss_mb"]),
        "startup_speedup_x": speedup(lc_idle["startup_ms"], bc_idle["startup_ms"]),
        "binary_size_reduction_percent": pct_reduction(lc_appimage_mb, bc_bin_mb),
        "unpacked_size_reduction_percent": pct_reduction(lc_unpacked_mb, bc_bin_mb),
    },
}

os.makedirs(os.path.dirname(out_json), exist_ok=True)
with open(out_json, "w") as f:
    json.dump(results, f, indent=2)

print("\n=== BENCHMARK SUMMARY ===")
print(json.dumps(results, indent=2))
PYEOF
