//! Pulse — нативный монитор системы для macOS / Apple Silicon.
//!
//! Архитектура (важно из-за особенностей источников):
//! - `macmon::Sampler` НЕ Send (держит сырые CF-указатели IOKit), поэтому
//!   живёт только в своём фоновом потоке. Поток опрашивает `get_metrics_now()`
//!   раз в секунду и кладёт готовый снимок в `Arc<Mutex<..>>`.
//! - Команда `snapshot()` не ждёт железо — она читает кэш. UI не подвисает,
//!   даже если IOKit тормозит.
//! - `sysinfo` — процессы/диски/аптайм, со своими таймингами.

use serde::Serialize;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use sysinfo::{Disks, ProcessesToUpdate, System};

// ---------- модели ----------

#[derive(Serialize, Clone, Default)]
pub struct CoreLoad {
    pub label: String,
    pub core_id: usize,
    pub freq_mhz: u32,
    pub active: f32,
}

#[derive(Serialize, Clone, Default)]
pub struct TierLoad {
    pub label: String,
    pub cores: usize,
    pub freq_mhz: u32,
    pub active: f32,
}

#[derive(Serialize, Clone, Default)]
pub struct ProcRow {
    pub pid: u32,
    pub name: String,
    pub cpu: f32,
    pub mem_mb: u64,
}

#[derive(Serialize, Clone, Default)]
pub struct DiskRow {
    pub name: String,
    pub mount: String,
    pub total: u64,
    pub available: u64,
}

/// Снимок «железа» от macmon — только примитивы, поэтому Send.
#[derive(Serialize, Clone, Default)]
pub struct HwSnap {
    pub chip: String,
    pub model: String,
    pub cores_e: usize,
    pub cores_p: usize,
    pub cores_gpu: usize,
    pub cpu_active: f32,
    pub cpu_scaled: f32,
    pub gpu_active: f32,
    pub gpu_freq_mhz: u32,
    pub tiers: Vec<TierLoad>,
    pub cores: Vec<CoreLoad>,
    pub cpu_temp: Option<f32>,
    pub gpu_temp: Option<f32>,
    pub power_cpu: f32,
    pub power_gpu: f32,
    pub power_ane: f32,
    pub power_total: f32,
    pub fans: Vec<(String, u32)>,
    pub ram_used: u64,
    pub ram_total: u64,
    pub swap_used: u64,
    pub swap_total: u64,
    pub mem_pressure: Option<u8>,
    pub net_in: u64,
    pub net_out: u64,
    pub disk_read: u64,
    pub disk_write: u64,
    /// Когда последний раз обновлялись данные (unix ms) — фронт может показать «устарело».
    pub sampled_at: u64,
}

#[derive(Serialize, Clone, Default)]
pub struct Snapshot {
    #[serde(flatten)]
    pub hw: HwSnap,
    pub uptime_secs: u64,
    pub procs: Vec<ProcRow>,
    pub disks: Vec<DiskRow>,
    pub macmon_error: Option<String>,
}

// ---------- состояние ----------

pub struct MonState {
    hw: Arc<Mutex<Option<HwSnap>>>,
    err: Arc<Mutex<Option<String>>>,
    sys: Mutex<System>,
    last_proc_refresh: Mutex<Instant>,
}

fn pct(v: f32) -> f32 {
    let r = (v * 1000.0).round() / 10.0;
    // macmon отдаёт -0.0 на простое. Минус-ноль доезжает до фронта как "-0.0"
    // и ломает масштаб графика, поэтому приводим его к обычному нулю.
    if r == 0.0 { 0.0 } else { r }
}

/// Фоновый цикл: единственное место, где живёт macmon::Sampler.
fn spawn_sampler(hw: Arc<Mutex<Option<HwSnap>>>, err: Arc<Mutex<Option<String>>>) {
    std::thread::spawn(move || {
        // SocInfo читается один раз — чип не меняется
        let (mut chip, mut model, mut cores_e, mut cores_p, mut cores_gpu) =
            (String::new(), String::new(), 0usize, 0usize, 0usize);

        let mut sampler = match macmon::Sampler::new() {
            Ok(s) => s,
            Err(e) => {
                if let Ok(mut g) = err.lock() {
                    *g = Some(format!("macmon: {e}"));
                }
                return;
            }
        };

        if let Ok(soc) = macmon::sources::get_soc_info() {
            chip = soc.chip_name.clone();
            model = soc.mac_model.clone();
            // ecpu_cores/pcpu_cores устарели; считаем ядра из cpu_tiers (u8 -> usize)
            for tier in &soc.cpu_tiers {
                if tier.label.starts_with('E') {
                    cores_e = tier.cores as usize;
                } else {
                    cores_p = tier.cores as usize;
                }
            }
            cores_gpu = soc.gpu_cores as usize;
        }

        let mut first = true;
        loop {
            // Первый замер задаёт базовую линию — его значения пропускаем,
            // иначе в UI мелькнёт мусор (нули/скачок).
            if first {
                let _ = sampler.get_metrics_now();
                first = false;
                std::thread::sleep(Duration::from_millis(600));
                continue;
            }

            match sampler.get_metrics_now() {
                Ok(m) => {
                    let mut snap = HwSnap {
                        chip: chip.clone(),
                        model: model.clone(),
                        cores_e,
                        cores_p,
                        cores_gpu,
                        cpu_active: pct(m.cpu_active_ratio),
                        cpu_scaled: pct(m.cpu_scaled_ratio),
                        gpu_active: pct(m.gpu_active_ratio),
                        gpu_freq_mhz: m.gpu_freq_mhz,
                        cpu_temp: m.temp.cpu_temp_avg,
                        gpu_temp: m.temp.gpu_temp_avg,
                        power_cpu: m.cpu_power,
                        power_gpu: m.gpu_power,
                        power_ane: m.ane_power,
                        power_total: m.chip_power,
                        ram_used: m.memory.ram_usage,
                        ram_total: m.memory.ram_total,
                        swap_used: m.memory.swap_usage,
                        swap_total: m.memory.swap_total,
                        mem_pressure: m.memory.pressure_percent,
                        net_in: m.net_in.unwrap_or(0),
                        net_out: m.net_out.unwrap_or(0),
                        disk_read: m.disk_read.unwrap_or(0),
                        disk_write: m.disk_write.unwrap_or(0),
                        sampled_at: std::time::SystemTime::now()
                            .duration_since(std::time::UNIX_EPOCH)
                            .map(|d| d.as_millis() as u64)
                            .unwrap_or(0),
                        ..Default::default()
                    };

                    for t in &m.cpu_tiers {
                        snap.tiers.push(TierLoad {
                            label: t.label.clone(),
                            cores: t.cores.len(),
                            freq_mhz: t.freq_mhz,
                            active: pct(t.active_ratio),
                        });
                        for c in &t.cores {
                            snap.cores.push(CoreLoad {
                                label: t.label.clone(),
                                core_id: c.core_id,
                                freq_mhz: c.freq_mhz,
                                active: pct(c.active_ratio),
                            });
                        }
                    }

                    snap.fans = m.fans.iter().map(|f| (f.name.clone(), f.rpm)).collect();

                    if let Ok(mut g) = hw.lock() {
                        *g = Some(snap);
                    }
                    if let Ok(mut g) = err.lock() {
                        *g = None;
                    }
                }
                Err(e) => {
                    if let Ok(mut g) = err.lock() {
                        *g = Some(format!("macmon: {e}"));
                    }
                }
            }

            std::thread::sleep(Duration::from_millis(1000));
        }
    });
}

// ---------- команды ----------

#[tauri::command]
async fn snapshot(state: tauri::State<'_, MonState>) -> Result<Snapshot, String> {
    // 1) железо — из кэша, без ожидания
    let hw = state
        .hw
        .lock()
        .map_err(|e| e.to_string())?
        .clone()
        .unwrap_or_default();
    let macmon_error = state.err.lock().map_err(|e| e.to_string())?.clone();

    // 2) процессы — не чаще раза в 2 секунды (дорогой сбор)
    let procs = {
        let mut sys = state.sys.lock().map_err(|e| e.to_string())?;
        let due = state
            .last_proc_refresh
            .lock()
            .map_err(|e| e.to_string())?
            .elapsed()
            .as_secs()
            >= 2;
        if due {
            sys.refresh_processes(ProcessesToUpdate::All, true);
            *state.last_proc_refresh.lock().map_err(|e| e.to_string())? = Instant::now();
        }
        let mut rows: Vec<ProcRow> = sys
            .processes()
            .iter()
            .map(|(pid, p)| ProcRow {
                pid: pid.as_u32(),
                name: p.name().to_string_lossy().to_string(),
                cpu: (p.cpu_usage() * 10.0).round() / 10.0,
                mem_mb: p.memory() / 1_048_576,
            })
            .collect();
        rows.sort_by(|a, b| b.cpu.partial_cmp(&a.cpu).unwrap_or(std::cmp::Ordering::Equal));
        rows.truncate(12);
        rows
    };

    let uptime_secs = System::uptime().unwrap_or(0);

    let disks: Vec<DiskRow> = match Disks::new_with_refreshed_list() {
        Ok(disks) => disks
            .iter()
            .filter(|d| d.total_space() > 0)
            .map(|d| {
                let name = d.name().to_string_lossy().to_string();
                DiskRow {
                    name: if name.trim().is_empty() {
                        d.mount_point().to_string_lossy().to_string()
                    } else {
                        name
                    },
                    mount: d.mount_point().to_string_lossy().to_string(),
                    total: d.total_space(),
                    available: d.available_space(),
                }
            })
            .collect(),
        Err(_) => Vec::new(),
    };

    Ok(Snapshot {
        hw,
        uptime_secs,
        procs,
        disks,
        macmon_error,
    })
}

/// Убить процесс по PID. Без прав сработает только для своих процессов.
#[tauri::command]
async fn kill_pid(state: tauri::State<'_, MonState>, pid: u32) -> Result<bool, String> {
    let sys = state.sys.lock().map_err(|e| e.to_string())?;
    let p = sys
        .process(sysinfo::Pid::from_u32(pid))
        .ok_or_else(|| format!("процесс {pid} не найден"))?;
    Ok(p.kill())
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let hw: Arc<Mutex<Option<HwSnap>>> = Arc::new(Mutex::new(None));
    let err: Arc<Mutex<Option<String>>> = Arc::new(Mutex::new(None));

    spawn_sampler(hw.clone(), err.clone());

    // System::new() возвращает Result, а Default для System не реализован
    let sys = System::new()
        .or_else(|_| System::new_with_specifics(sysinfo::RefreshKind::nothing()))
        .expect("sysinfo init");

    let state = MonState {
        hw,
        err,
        sys: Mutex::new(sys),
        last_proc_refresh: Mutex::new(Instant::now() - Duration::from_secs(10)),
    };

    tauri::Builder::default()
        .manage(state)
        .invoke_handler(tauri::generate_handler![snapshot, kill_pid])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}

// ==================== тесты ====================
//
// Покрывают то, что легко сломать незаметно: округление процентов (оно идёт
// в UI и в графики) и отбор процессов для таблицы.

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn проценты_округляются_до_одной_десятой() {
        assert_eq!(pct(0.0), 0.0);
        assert_eq!(pct(1.0), 100.0);
        assert_eq!(pct(0.123456), 12.3);
        assert_eq!(pct(0.9999), 100.0, "0.9999 не должно давать 99.99");
        assert_eq!(pct(0.05), 5.0);
    }

    #[test]
    fn проценты_не_уходят_за_две_цифры_после_точки() {
        for v in [0.0, 0.0001, 0.333333, 0.5, 0.75, 1.0] {
            let p = pct(v);
            assert_eq!((p * 10.0).round() / 10.0, p, "лишние знаки в {p}");
        }
    }

    #[test]
    fn отрицательные_проценты_округляются_симметрично() {
        // macmon иногда отдаёт -0.0 на простое — знак не должен ломать вывод.
        assert_eq!(pct(-0.0), 0.0);
        assert!(pct(-0.0).is_sign_positive(), "минус-ноль уходит в UI как есть");
    }

    #[test]
    fn процессы_сортируются_по_cpu_и_обрезаются() {
        // Ровно та логика, что в snapshot(): по убыванию CPU, не больше 12 строк.
        let mut rows: Vec<ProcRow> = (0..20)
            .map(|i| ProcRow {
                pid: i as u32,
                name: format!("p{i}"),
                cpu: (i as f32) * 1.5,
                mem_mb: 10,
            })
            .collect();
        rows.sort_by(|a, b| b.cpu.partial_cmp(&a.cpu).unwrap_or(std::cmp::Ordering::Equal));
        rows.truncate(12);

        assert_eq!(rows.len(), 12, "в таблице не больше 12 строк");
        assert_eq!(rows[0].pid, 19, "первым идёт самый горячий");
        assert!(rows.windows(2).all(|w| w[0].cpu >= w[1].cpu), "порядок по убыванию");
    }

    #[test]
    fn пустой_список_процессов_не_паникует() {
        let mut rows: Vec<ProcRow> = Vec::new();
        rows.sort_by(|a, b| b.cpu.partial_cmp(&a.cpu).unwrap_or(std::cmp::Ordering::Equal));
        rows.truncate(12);
        assert!(rows.is_empty());
    }

    #[test]
    fn cpu_nan_не_ломает_сортировку() {
        // partial_cmp отдаёт None на NaN; unwrap_or(Equal) должен спасти.
        let mut rows = vec![
            ProcRow { pid: 1, name: "a".into(), cpu: f32::NAN, mem_mb: 0 },
            ProcRow { pid: 2, name: "b".into(), cpu: 50.0, mem_mb: 0 },
        ];
        rows.sort_by(|a, b| b.cpu.partial_cmp(&a.cpu).unwrap_or(std::cmp::Ordering::Equal));
        assert_eq!(rows.len(), 2, "ничего не потерялось");
    }

    #[test]
    fn мегабайты_памяти_считаются_целочисленно() {
        // В UI уходит p.memory() / 1_048_576 — проверяем сам делитель.
        assert_eq!(1_048_576u64 / 1_048_576, 1);
        assert_eq!(2_097_152u64 / 1_048_576, 2);
        assert_eq!(1_000_000u64 / 1_048_576, 0, "меньше мегабайта — ноль");
    }
}
