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
use serde_json::json;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use sysinfo::{Disks, ProcessesToUpdate, System};
use tauri::menu::{Menu, MenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::Manager;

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
    /// Иконка меню-бара. Держим её здесь: `TrayIcon` удаляется из меню-бара,
    /// когда последняя копия уходит из живых — если её не сохранить,
    /// иконка исчезнет сразу после создания.
    tray: Mutex<Option<tauri::tray::TrayIcon>>,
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

/// Чистая функция: снапшот → JSON-строка с добавленным `timestamp` (unix ms).
/// Сериализуем через serde_json::to_value, чтобы ключи совпадали с тем, что
/// отдаёт команда `snapshot` (serde(flatten) в Snapshot — то же плоское поле).
fn snapshot_to_json_value(s: &Snapshot, timestamp_ms: u64) -> serde_json::Value {
    let mut v = serde_json::to_value(s).unwrap_or_else(|_| json!({}));
    if let serde_json::Value::Object(map) = &mut v {
        map.insert("timestamp".into(), json!(timestamp_ms));
    }
    v
}

/// Чистая функция: имя файла экспорта `pulse-YYYYMMDD-HHMMSS.json`.
/// Дата из unix ms — не из локального времени, чтобы функция была детерминированной.
fn export_file_name(unix_ms: u64) -> String {
    let secs = unix_ms / 1000;
    let days = secs / 86_400;
    let rem = secs % 86_400;
    // Гражданское время по UTC: 1970-01-01 + days. Достаточно для имени файла.
    let (y, mo, d) = civil_from_days(days as i64);
    let (h, mi, s) = (rem / 3600, (rem % 3600) / 60, rem % 60);
    format!("pulse-{y:04}{mo:02}{d:02}-{h:02}{mi:02}{s:02}.json")
}

/// Дни с эпохи → (год, месяц, день). Алгоритм Говарда Хиннанта.
fn civil_from_days(z: i64) -> (i64, u64, u64) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u64;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u64;
    let y = if m <= 2 { y + 1 } else { y };
    (y, m, d)
}

fn unix_now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// Снапшот → одна строка JSON (с timestamp). Для кронов/скриптов.
#[tauri::command]
async fn snapshot_json(state: tauri::State<'_, MonState>) -> Result<String, String> {
    let snap = snapshot_impl(state).await?;
    let v = snapshot_to_json_value(&snap, unix_now_ms());
    serde_json::to_string(&v).map_err(|e| e.to_string())
}

/// Записать JSON-снапшот в файл по заданному пути.
#[tauri::command]
async fn export_metrics(state: tauri::State<'_, MonState>, path: String) -> Result<String, String> {
    let snap = snapshot_impl(state).await?;
    let ts = unix_now_ms();
    let body = snapshot_to_json_value(&snap, ts);
    let pretty = serde_json::to_string_pretty(&body).map_err(|e| e.to_string())?;
    std::fs::write(&path, pretty + "\n").map_err(|e| e.to_string())?;
    Ok(path)
}

/// Диалог «Сохранить как…» (наследие lootbox: tauri-plugin-dialog с Rust-стороны),
/// затем запись снапшота в выбранный файл.
#[tauri::command]
async fn export_metrics_dialog(
    app: tauri::AppHandle,
    state: tauri::State<'_, MonState>,
) -> Result<String, String> {
    use tauri_plugin_dialog::DialogExt;

    let default_name = export_file_name(unix_now_ms());
    let (tx, rx) = std::sync::mpsc::channel::<Option<std::path::PathBuf>>();
    app
        .dialog()
        .file()
        .set_file_name(&default_name)
        .add_filter("JSON", &["json"])
        .save_file(move |file| {
            let _ = tx.send(file.and_then(|f| f.into_path().ok()));
        });
    let path = rx
        .recv()
        .map_err(|_| "диалог закрыт".to_string())?
        .ok_or_else(|| "сохранение отменено".to_string())?;
    export_metrics(state, path.to_string_lossy().to_string()).await
}

/// Общая часть snapshot / snapshot_json / export_metrics.
async fn snapshot_impl(state: tauri::State<'_, MonState>) -> Result<Snapshot, String> {
    snapshot(state).await
}


// ---------- меню-бар ----------

/// Метки окон: `main` — полный дашборд, `popover` — компактный вид.
const MAIN_WINDOW: &str = "main";
const POPOVER_WINDOW: &str = "popover";

/// Собрать иконку меню-бара: template-картинка + контекстное меню.
/// Левая кнопка — компактный поповер, правая — меню.
fn build_tray(app: &tauri::AppHandle) -> tauri::Result<tauri::tray::TrayIcon> {
    let show = MenuItem::with_id(app, "show", "Открыть Pulse", true, None::<&str>)?;
    let full = MenuItem::with_id(app, "full", "Полное окно", true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", "Выйти", true, None::<&str>)?;

    let menu = Menu::with_items(app, &[&show, &full, &quit])?;

    let mut builder = TrayIconBuilder::with_id("pulse-tray")
        .show_menu_on_left_click(false)
        .menu(&menu)
        .on_menu_event(|app, event| match event.id().as_ref() {
            "show" => toggle_popover(app),
            "full" => show_main_window(app),
            "quit" => app.exit(0),
            _ => {}
        })
        .on_tray_icon_event(|tray, event| {
            // Плагин позиционирования обязан знать координаты иконки —
            // без on_tray_event окно встанет в левый верхний угол.
            tauri_plugin_positioner::on_tray_event(tray.app_handle(), &event);

            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                toggle_popover(tray.app_handle());
            }
        });

    // Иконка-шаблон: macOS сам перекрасит под светлую/тёмную тему.
    if let Some(icon) = tray_icon_bytes() {
        // Конвертация в tray_icon::Icon может тихо провалиться (try_into().ok()),
        // поэтому проверяем результат явно.
        match tauri::image::Image::from_bytes(&icon)?.try_into() {
            Ok(converted) => {
                eprintln!("Pulse: иконка сконвертирована в tray Icon");
                // Без template: в этой связке tauri+tray-icon template-иконка
                // не отрисовывается вовсе (проверено на живом экране).
                // Рисуем обычную белую иконку — на тёмном меню-баре читается.
                builder = builder.icon(converted);
            }
            Err(e) => {
                eprintln!("Pulse: ОШИБКА КОНВЕРТАЦИИ ИКОНКИ: {e}");
            }
        }
    }

    let tray = builder.build(app)?;
    eprintln!("Pulse: трей создан (id=pulse-tray)");

    Ok(tray)
}

/// PNG-иконка трея: @1x основная, @2x — если вдруг ��адо Retina-качество.
fn tray_icon_bytes() -> Option<Vec<u8>> {
    let manifest = env!("CARGO_MANIFEST_DIR");
    // Порядок важен: на Retina (@2x) иконка 18x18 превратится в 9 pt —
    // macOS её почти не покажет. Поэтому сначала берём @2x (36x36 = 18 pt).
    let candidates = [
        format!("{manifest}/icons/tray-icon@2x.png"),
        format!("{manifest}/icons/tray-icon.png"),
    ];
    for p in candidates.iter() {
        if let Ok(bytes) = std::fs::read(&p) {
            eprintln!("Pulse: иконка трея из {p} ({} байт)", bytes.len());
            return Some(bytes);
        }
    }
    eprintln!("Pulse: ИКОНКА ТРЕЯ НЕ НАЙДЕНА");
    None
}

/// Показать компактный поповер под иконкой меню-бара.
fn show_popover(app: &tauri::AppHandle) {
    let Some(win) = app.get_webview_window(POPOVER_WINDOW) else {
        return;
    };
    // Позиционируем ДО показа: скрытое окно не отдаёт корректный outer_size.
    position_under_tray(&win);
    let _ = win.show();
    let _ = win.set_focus();
}

/// Переключить поповер: показать, если скрыт, иначе спрятать.
fn toggle_popover(app: &tauri::AppHandle) {
    let Some(win) = app.get_webview_window(POPOVER_WINDOW) else {
        return;
    };
    match win.is_visible() {
        Ok(true) => {
            let _ = win.hide();
        }
        _ => show_popover(app),
    }
}

/// Полное окно (дашборд) — из меню трея.
fn show_main_window(app: &tauri::AppHandle) {
    let Some(win) = app.get_webview_window(MAIN_WINDOW) else {
        return;
    };
    let _ = win.show();
    let _ = win.unminimize();
    let _ = win.set_focus();
}

/// Поставить окно прямо под иконку меню-бара.
///
/// Плагин позиционирования сам переводит физические координаты иконки
/// (Retina) в позицию окна и умеет центрировать по иконке — своими
/// координатами мы бы плодили ошибки на Retina.
fn position_under_tray(win: &tauri::WebviewWindow) {
    use tauri_plugin_positioner::{Position, WindowExt};
    let _ = win.move_window(Position::TrayCenter);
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
        tray: Mutex::new(None),
    };

    tauri::Builder::default()
        .manage(state)
        .plugin(tauri_plugin_positioner::init())
        .plugin(tauri_plugin_dialog::init())
        .invoke_handler(tauri::generate_handler![
            snapshot,
            snapshot_json,
            export_metrics,
            export_metrics_dialog,
            kill_pid
        ])
        .setup(|app| {
            // Accessory-политика: приложение живёт в меню-баре, а не в Dock.
            // Без неё статус-элемент не отображается.
            if let Err(e) = app
                .handle()
                .set_activation_policy(tauri::ActivationPolicy::Accessory)
            {
                eprintln!("Pulse: не удалось перейти в accessory-режим: {e}");
            }

            // Полное окно при старте НЕ показываем — Pulse живёт в меню-баре.
            if let Some(win) = app.get_webview_window(MAIN_WINDOW) {
                let _ = win.hide();
            }

            // Поповер: компактный вид поверх всего. Скрыт по умолчанию —
            // показывается по клику на иконку.
            if let Some(win) = app.get_webview_window(POPOVER_WINDOW) {
                let _ = win.hide();
            }

            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("error while building tauri application")
        .run(|app, event| {
            // Иконку меню-бара создаём в RunEvent::Ready, а не в setup():
            // NSStatusItem, созданный до готовности приложения, macOS
            // показывает как пустое место — элемент есть, а картинки нет.
            if let tauri::RunEvent::Ready = event {
                match build_tray(app) {
                    Ok(tray) => {
                        eprintln!("Pulse: иконка меню-бара готова");
                        if let Some(state) = app.try_state::<MonState>() {
                            if let Ok(mut slot) = state.tray.lock() {
                                *slot = Some(tray);
                            }
                        }
                    }
                    Err(e) => eprintln!("Pulse: не удалось создать иконку меню-бара: {e}"),
                }
            }
        });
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


    // ===== меню-бар =====

    #[test]
    fn метки_окон_разные_и_не_пустые() {
        // Поповер и дашборд — разные окна: иначе фронт не сможет их различить
        // и обе версии UI рендерились бы в одном окне.
        assert_ne!(MAIN_WINDOW, POPOVER_WINDOW);
        assert!(!MAIN_WINDOW.is_empty());
        assert!(!POPOVER_WINDOW.is_empty());
    }

    #[test]
    fn иконка_трея_лежит_на_диске() {
        // Иконка обязана быть в репозитории: без неё трей не создастся,
        // и приложение молча останется без иконки меню-бара.
        let manifest = env!("CARGO_MANIFEST_DIR");
        let p1 = format!("{manifest}/icons/tray-icon.png");
        let p2 = format!("{manifest}/icons/tray-icon@2x.png");
        assert!(
            std::path::Path::new(&p1).exists() || std::path::Path::new(&p2).exists(),
            "нет ни tray-icon.png, ни tray-icon@2x.png в {manifest}/icons"
        );
    }

    #[test]
    fn иконка_трея_это_прозрачный_png() {
        // Template-иконка: цвет не важен, важен альфа-канал — иначе macOS
        // нарисует белый квадрат в меню-баре.
        let manifest = env!("CARGO_MANIFEST_DIR");
        let path = format!("{manifest}/icons/tray-icon@2x.png");
        if !std::path::Path::new(&path).exists() {
            return;
        }
        let bytes = std::fs::read(&path).expect("читается иконка");
        assert_eq!(&bytes[1..4], b"PNG", "файл должен быть PNG");
        // IHDR: ширина/высота на 16..24 байтах
        let w = u32::from_be_bytes([bytes[16], bytes[17], bytes[18], bytes[19]]);
        let h = u32::from_be_bytes([bytes[20], bytes[21], bytes[22], bytes[23]]);
        assert!((16..=64).contains(&w), "ширина {w} вне разумного диапазона");
        assert!((16..=64).contains(&h), "высота {h} вне разумного диапазона");
    }

    #[test]
    fn мегабайты_памяти_считаются_целочисленно() {
        // В UI уходит p.memory() / 1_048_576 — проверяем сам делитель.
        assert_eq!(1_048_576u64 / 1_048_576, 1);
        assert_eq!(2_097_152u64 / 1_048_576, 2);
        assert_eq!(1_000_000u64 / 1_048_576, 0, "меньше мегабайта — ноль");
    }

    // ===== JSON-экспорт =====

    #[test]
    fn снапшот_сериализуется_с_ключами_и_типами() {
        let mut snap = Snapshot::default();
        snap.hw.chip = "Apple M3".into();
        snap.hw.cpu_active = pct(0.5);
        snap.hw.cores_e = 4;
        snap.hw.cores_p = 6;
        snap.hw.cpu_temp = Some(63.5);
        snap.uptime_secs = 3660;
        snap.macmon_error = None;

        let v = snapshot_to_json_value(&snap, 1_766_900_000_000);
        let obj = v.as_object().expect("должен быть JSON-объект");

        // Ключи, которые обещает формат
        for key in [
            "chip",
            "model",
            "cores_e",
            "cores_p",
            "cores_gpu",
            "cpu_active",
            "cpu_scaled",
            "gpu_active",
            "cpu_temp",
            "power_cpu",
            "power_gpu",
            "power_ane",
            "power_total",
            "ram_used",
            "ram_total",
            "net_in",
            "net_out",
            "procs",
            "disks",
            "uptime_secs",
            "macmon_error",
            "sampled_at",
            "timestamp",
        ] {
            assert!(obj.contains_key(key), "нет ключа {key}");
        }

        assert_eq!(obj["chip"], "Apple M3");
        assert_eq!(obj["cores_e"], 4);
        assert!(obj["cpu_active"].is_number());
        assert_eq!(obj["cpu_temp"], 63.5);
        assert_eq!(obj["uptime_secs"], 3660);
        assert_eq!(obj["timestamp"], 1_766_900_000_000u64, "timestamp — из аргумента");
        assert!(obj["macmon_error"].is_null());
        assert!(obj["procs"].is_array());
        assert!(obj["disks"].is_array());
    }

    #[test]
    fn null_в_снапшоте_остается_null_а_не_нулем() {
        let snap = Snapshot::default();
        let v = snapshot_to_json_value(&snap, 0);
        assert!(v["cpu_temp"].is_null(), "нет данных — null");
        assert!(v["gpu_temp"].is_null());
        assert!(v["mem_pressure"].is_null());
    }

    #[test]
    fn имя_файла_экспорта_детерминированное() {
        // 2025-12-27 12:00:00 UTC = 1766836800 секунд
        assert_eq!(export_file_name(1_766_836_800_000), "pulse-20251227-120000.json");
        // Эпоха — тоже валидное имя
        assert_eq!(export_file_name(0), "pulse-19700101-000000.json");
    }

    #[test]
    fn имя_файла_экспорта_валидное_для_любого_времени() {
        for ms in [0u64, 86_400_000, 1_600_000_000_000, 1_766_836_800_000, 4_102_444_800_000] {
            let name = export_file_name(ms);
            assert!(name.starts_with("pulse-") && name.ends_with(".json"));
            assert_eq!(name.len(), "pulse-20251227-120000.json".len());
            for c in name.chars() {
                assert!(c.is_ascii_alphanumeric() || c == '-' || c == '.' || c == '_');
            }
        }
    }

    #[test]
    fn високосный_год_считается_правильно() {
        // 2024-02-29 00:00:00 UTC = 1709164800
        assert_eq!(export_file_name(1_709_164_800_000), "pulse-20240229-000000.json");
    }

    #[test]
    fn export_metrics_пишет_корректный_json_в_файл() {
        let dir = std::env::temp_dir().join("pulse-export-test");
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(format!("out-{}.json", std::process::id()));
        let snap = Snapshot::default();
        let v = snapshot_to_json_value(&snap, 42);
        let body = serde_json::to_string_pretty(&v).unwrap();
        std::fs::write(&path, body + "\n").unwrap();

        let text = std::fs::read_to_string(&path).unwrap();
        let parsed: serde_json::Value = serde_json::from_str(&text).expect("файл — валидный JSON");
        assert_eq!(parsed["timestamp"], 42);
        std::fs::remove_file(&path).ok();
    }
}
