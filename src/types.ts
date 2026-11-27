// Типы зеркалят структуры из src-tauri/src/lib.rs

export interface CoreLoad {
  label: string;
  core_id: number;
  freq_mhz: number;
  active: number;
}

export interface TierLoad {
  label: string;
  cores: number;
  freq_mhz: number;
  active: number;
}

export interface ProcRow {
  pid: number;
  name: string;
  cpu: number;
  mem_mb: number;
}

export interface DiskRow {
  name: string;
  mount: string;
  total: number;
  available: number;
}

export interface Snapshot {
  chip: string;
  model: string;
  cores_e: number;
  cores_p: number;
  cores_gpu: number;
  uptime_secs: number;

  cpu_active: number;
  cpu_scaled: number;
  gpu_active: number;
  gpu_freq_mhz: number;
  tiers: TierLoad[];
  cores: CoreLoad[];

  cpu_temp: number | null;
  gpu_temp: number | null;
  power_cpu: number;
  power_gpu: number;
  power_ane: number;
  power_total: number;
  fans: [string, number][];

  ram_used: number;
  ram_total: number;
  swap_used: number;
  swap_total: number;
  mem_pressure: number | null;

  net_in: number;
  net_out: number;
  disk_read: number;
  disk_write: number;

  procs: ProcRow[];
  disks: DiskRow[];
  macmon_error: string | null;
  sampled_at: number;
}
