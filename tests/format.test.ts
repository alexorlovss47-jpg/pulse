/** Тесты форматирования: значения показываются в интерфейсе, врать они не должны. */

import test from "node:test";
import assert from "node:assert/strict";
import { bytes, heat, temp, uptime, watts } from "../src/format.ts";

// ---------- байты ----------

test("байты: мелочь печатается в байтах", () => {
  assert.equal(bytes(0), "0 Б");
  assert.equal(bytes(1), "1 Б");
  assert.equal(bytes(1023), "1023 Б");
});

test("байты: переходы по единицам", () => {
  assert.equal(bytes(1024), "1.0 КБ");
  assert.equal(bytes(1536), "1.5 КБ");
  assert.equal(bytes(1024 * 1024), "1.0 МБ");
  assert.equal(bytes(1024 ** 3), "1.0 ГБ");
  assert.equal(bytes(1024 ** 4), "1.0 ТБ");
});

test("байты: от 10 и выше теряют десятую, как в макетах", () => {
  assert.equal(bytes(15 * 1024), "15 КБ");
  assert.equal(bytes(9.9 * 1024), "9.9 КБ");
});

test("байты: мусор на входе даёт прочерк, а не NaN", () => {
  assert.equal(bytes(NaN), "—");
  assert.equal(bytes(-5), "—");
  assert.equal(bytes(Infinity), "—");
});

// ---------- ватты ----------

test("ватты: почти ноль печатается как ноль", () => {
  assert.equal(watts(0), "0 Вт");
  assert.equal(watts(0.009), "0 Вт");
});

test("ватты: два знака до 10 Вт, один после", () => {
  assert.equal(watts(0.01), "0.01 Вт");
  assert.equal(watts(7.5), "7.50 Вт");
  assert.equal(watts(12.34), "12.3 Вт");
});

test("ватты: отрицательное и NaN не ломают вывод", () => {
  assert.equal(watts(-1), "0 Вт");
  assert.equal(watts(NaN), "0 Вт");
});

// ---------- температура ----------

test("температура: нет данных — прочерк, а не ноль", () => {
  assert.equal(temp(null), "—");
  assert.equal(temp(undefined), "—");
  assert.equal(temp(NaN), "—");
});

test("температура: всегда один знак после запятой", () => {
  assert.equal(temp(0), "0.0°");
  assert.equal(temp(42.15), "42.1°");
  assert.equal(temp(99.99), "100.0°");
});

// ---------- аптайм ----------

test("аптайм: минуты, часы, дни в нужной форме", () => {
  assert.equal(uptime(0), "0м");
  assert.equal(uptime(59), "0м");
  assert.equal(uptime(60), "1м");
  assert.equal(uptime(3600), "1ч 0м");
  assert.equal(uptime(3660), "1ч 1м");
  assert.equal(uptime(86400), "1д 0ч");
  assert.equal(uptime(90000), "1д 1ч");
});

test("аптайм: отрицательное и NaN дают прочерк", () => {
  assert.equal(uptime(-1), "—");
  assert.equal(uptime(NaN), "—");
});

// ---------- цвет нагрузки ----------

test("цвет: пороги 40 и 70", () => {
  assert.equal(heat(0), "#3ecf8e");
  assert.equal(heat(39.9), "#3ecf8e");
  assert.equal(heat(40), "#e8c25a", "ровно 40 уже жёлтый");
  assert.equal(heat(69.9), "#e8c25a");
  assert.equal(heat(70), "#e8635a", "ровно 70 уже красный");
  assert.equal(heat(100), "#e8635a");
});

test("цвет: NaN не красит в красный", () => {
  assert.equal(heat(NaN), "#3ecf8e");
});
