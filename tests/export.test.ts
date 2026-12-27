/**
 * Тесты чистых хелперов экспорта (без Tauri и без окна).
 * Запуск: node --test --experimental-strip-types tests/export.test.ts
 */
import test from "node:test";
import assert from "node:assert/strict";
import { exportFileName, clipboardText } from "../src/export.ts";
import type { Snapshot } from "../src/types.ts";

/** Минимальный валидный снапшот для тестов. */
function snap(over: Partial<Snapshot> = {}): Snapshot {
  return {
    chip: "Apple M4",
    model: "MacBookPro16,1",
    cores_e: 0,
    cores_p: 10,
    cores_gpu: 10,
    cpu_active: 12.34,
    cpu_scaled: 90.1,
    gpu_active: 5.6,
    gpu_freq_mhz: 400,
    cpu_temp: 46.5,
    gpu_temp: 39.9,
    power_cpu: 0.32,
    power_gpu: 0.09,
    power_ane: 0.0,
    power_total: 0.41,
    ram_total: 17179869184,
    ram_used: 13598507008,
    swap_total: 0,
    swap_used: 0,
    net_rx: 1024,
    net_tx: 2048,
    disk_read: 512,
    disk_write: 256,
    uptime_secs: 3600,
    procs: [
      { pid: 1, name: "kernel_task", cpu: 3.2, mem: 100 },
      { pid: 2, name: "launchd", cpu: 0.1, mem: 10 },
      { pid: 3, name: "Finder", cpu: 0.05, mem: 20 },
    ],
    macmon_error: null,
    ...over,
  } as Snapshot;
}

test("имя файла экспорта детерминированное", () => {
  const a = exportFileName(1700000000000);
  assert.equal(a, exportFileName(1700000000000));
  assert.match(a, /^pulse-\d{8}-\d{6}\.json$/);
});

test("имя файла экспорта валидное для граничных значений", () => {
  assert.match(exportFileName(0), /^pulse-\d{8}-\d{6}\.json$/);
  // отрицательное и NaN не должны ломать имя
  assert.match(exportFileName(-1), /^pulse-\d{8}-\d{6}\.json$/);
  assert.match(exportFileName(NaN), /^pulse-\d{8}-\d{6}\.json$/);
});

test("имя файла экспорта содержит дату и время в UTC", () => {
  // 2023-11-14T22:13:20Z
  assert.equal(exportFileName(1700000000000), "pulse-20231114-221320.json");
});

test("текст для буфера содержит ключевые метрики", () => {
  const text = clipboardText(snap(), 79.2);
  assert.match(text, /Apple M4/);
  assert.match(text, /CPU: 12\.3%/);
  assert.match(text, /GPU: 5\.6%/);
  assert.match(text, /RAM: 79\.2%/);
  assert.match(text, /Power: 0\.4 W/);
  assert.match(text, /kernel_task/);
});

test("текст для буфера не падает без процессов", () => {
  const text = clipboardText(snap({ procs: [] } as Partial<Snapshot>), 0);
  assert.match(text, /Top: —/);
});
