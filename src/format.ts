/**
 * Форматирование значений для интерфейса.
 *
 * Вынесено из App.tsx, чтобы можно было покрыть тестами: это чистые функции
 * без React и без обращения к железу.
 */

/** Байты в человекочитаемое: 1536 → "1.5 КБ". */
export function bytes(n: number): string {
  if (!Number.isFinite(n) || n < 0) return "—";
  if (n < 1024) return `${Math.round(n)} Б`;
  const units = ["КБ", "МБ", "ГБ", "ТБ"];
  let v = n / 1024;
  let i = 0;
  while (v >= 1024 && i < units.length - 1) {
    v /= 1024;
    i++;
  }
  return `${v.toFixed(v < 10 ? 1 : 0)} ${units[i]}`;
}

/** Мощность: меньше 0.01 Вт считаем нулём, иначе два знака до 10 Вт. */
export function watts(w: number): string {
  if (!Number.isFinite(w) || w < 0.01) return "0 Вт";
  return `${w.toFixed(w < 10 ? 2 : 1)} Вт`;
}

/** Температура: отсутствие данных — прочерк, а не «0°». */
export function temp(t: number | null | undefined): string {
  if (t == null || !Number.isFinite(t)) return "—";
  return `${t.toFixed(1)}°`;
}

/** Аптайм: «3д 4ч» / «4ч 12м» / «12м». */
export function uptime(secs: number): string {
  if (!Number.isFinite(secs) || secs < 0) return "—";
  const total = Math.floor(secs);
  const d = Math.floor(total / 86400);
  const h = Math.floor((total % 86400) / 3600);
  const m = Math.floor((total % 3600) / 60);
  if (d > 0) return `${d}д ${h}ч`;
  if (h > 0) return `${h}ч ${m}м`;
  return `${m}м`;
}

/** Цвет по нагрузке: зелёный → жёлтый → красный. */
export function heat(pct: number): string {
  if (!Number.isFinite(pct)) return "#3ecf8e";
  if (pct < 40) return "#3ecf8e";
  if (pct < 70) return "#e8c25a";
  return "#e8635a";
}
