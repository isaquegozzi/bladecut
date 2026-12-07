export interface BenchmarkResults extends Record<string, unknown> {
  measured_at: string;
  environment: {
    os: string;
    display: string;
    cpu: string;
    gpu: string;
  };
  losslesscut_electron: {
    version: string;
    installer_size_mb: number;
    unpacked_size_mb: number;
    cold_start_ms: number;
    idle_ram_mb: number;
    idle_pss_mb: number;
    idle_private_mb: number;
    active_ram_mb: number;
    active_pss_mb: number;
    active_private_mb: number;
    idle_cpu_percent: number;
    active_cpu_percent: number;
    process_count: number;
    ffprobe_ms: number;
    lossless_cut_ms: number;
  };
  bladecut_rust: {
    version: string;
    binary_size_mb: number;
    cli_size_mb: number;
    cold_start_ms: number;
    idle_ram_mb: number;
    idle_pss_mb: number;
    idle_private_mb: number;
    active_ram_mb: number;
    active_pss_mb: number;
    active_private_mb: number;
    idle_cpu_percent: number;
    active_cpu_percent: number;
    process_count: number;
    probe_and_keyframes_ms: number;
    lossless_cut_ms: number;
    lossless_cut_verified_ms: number;
    smart_cut_ms: number;
  };
  deltas: {
    idle_ram_reduction_percent: number;
    idle_pss_reduction_percent: number;
    active_ram_reduction_percent: number;
    active_pss_reduction_percent: number;
    startup_speedup_x: number;
    binary_size_reduction_percent: number;
    unpacked_size_reduction_percent: number;
  };
}
