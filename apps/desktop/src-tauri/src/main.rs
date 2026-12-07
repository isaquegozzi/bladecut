#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

/// Linux / Wayland / NVIDIA / WebKitGTK 2.54+ Startup Guard (ADR-001 §2).
///
/// - Never sets `WEBKIT_DISABLE_DMABUF_RENDERER=1` (triggers SIGSEGV regression on WebKitGTK 2.52-2.54).
/// - Defaults `__NV_DISABLE_EXPLICIT_SYNC=1` when Wayland + NVIDIA are detected to prevent
///   Wayland protocol Error 71 disconnects while retaining GPU-accelerated Skia & WebGL2.
/// - Supports `--safe-gpu` CLI escape hatch using `WEBKIT_DMABUF_RENDERER_FORCE_SHM=1`.
#[cfg(target_os = "linux")]
fn apply_linux_wayland_nvidia_guard() {
    let args: Vec<String> = std::env::args().collect();
    if args.iter().any(|a| a == "--safe-gpu")
        && std::env::var_os("WEBKIT_DMABUF_RENDERER_FORCE_SHM").is_none()
    {
        // SAFETY: Called at process start before any worker threads or GTK/WebKit initialization.
        unsafe {
            std::env::set_var("WEBKIT_DMABUF_RENDERER_FORCE_SHM", "1");
        }
    }

    let is_wayland = std::env::var_os("WAYLAND_DISPLAY").is_some();
    let has_nvidia = std::path::Path::new("/proc/driver/nvidia/version").exists();
    if is_wayland && has_nvidia && std::env::var_os("__NV_DISABLE_EXPLICIT_SYNC").is_none() {
        // SAFETY: Called at process start before any worker threads or GTK/WebKit initialization.
        unsafe {
            std::env::set_var("__NV_DISABLE_EXPLICIT_SYNC", "1");
        }
    }
}

fn main() {
    #[cfg(target_os = "linux")]
    apply_linux_wayland_nvidia_guard();

    bladecut_desktop_lib::run();
}
