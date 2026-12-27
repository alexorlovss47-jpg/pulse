/**
 * Хелперы экспорта: текст для буфера обмена и имя файла.
 *
 * Чистые функции без Tauri — чтобы покрывались node-тестами без запуска
 * окна (см. tests/export.test.ts).
 */
import type { Snapshot } from "./types";

/** Имя файла экспорта `pulse-YYYYMMDD-HHMMSS.json` из unix ms. */
export function exportFileName(unixMs: number): string {
  if (!Number.isFinite(unixMs) || unixMs < 0) unixMs = 0;
  const d = new Date(unixMs);
  const p = (n: number, w = 2) => String(n).padStart(w, "0");
  return (
    `pulse-${p(d.getUTCFullYear(), 4)}${p(d.getUTCMonth() + 1)}${p(d.getUTCDate())}` +
    `-${p(d.getUTCHours())}${p(d.getUTCMinutes())}${p(d.getUTCSeconds())}.json`
  );
}

/** Однострочный текст всех ключевых метрик — для буфера обмена. */
export function clipboardText(s: Snapshot, ramPct: number): string {
  const lines = [
    `Pulse ${s.chip}${s.model ? ` (${s.model})` : ""}`,
    `CPU: ${s.cpu_active.toFixed(1)}%`,
    `GPU: ${s.gpu_active.toFixed(1)}%`,
    `RAM: ${ramPct.toFixed(1)}%`,
    `Power: ${s.power_total.toFixed(1)} W`,
    `Uptime: ${Math.floor(s.uptime_secs / 3600)}h`,
    `Top: ${
      s.procs
        .slice(0, 3)
        .map((p) => `${p.name} ${p.cpu.toFixed(0)}%`)
        .join(", ") || "—"
    }`,
  ];
  return lines.join("\n");
}
