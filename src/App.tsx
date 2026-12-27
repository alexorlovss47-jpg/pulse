import { useEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import type { Snapshot } from "./types";
import { bytes, heat, temp, uptime, watts } from "./format";
import { clipboardText } from "./export";

const HISTORY = 60; // секунд на графике

/** Мини-график на canvas — без библиотек, чтобы не тянуть зависимости. */
function Spark({
  data,
  max = 100,
  color = "#5b9dff",
  height = 46,
  fill = true,
}: {
  data: number[];
  max?: number;
  color?: string;
  height?: number;
  fill?: boolean;
}) {
  const ref = useRef<HTMLCanvasElement | null>(null);

  useEffect(() => {
    const cv = ref.current;
    if (!cv) return;
    const dpr = window.devicePixelRatio || 1;
    const w = cv.clientWidth;
    const h = height;
    cv.width = w * dpr;
    cv.height = h * dpr;
    const ctx = cv.getContext("2d");
    if (!ctx) return;
    ctx.scale(dpr, dpr);
    ctx.clearRect(0, 0, w, h);

    if (data.length < 2) return;

    const stepX = w / (HISTORY - 1);
    const yOf = (v: number) => h - 2 - (Math.min(v, max) / max) * (h - 4);

    // линия
    ctx.beginPath();
    ctx.lineWidth = 1.6;
    ctx.strokeStyle = color;
    ctx.lineJoin = "round";
    data.forEach((v, i) => {
      const x = i * stepX;
      const y = yOf(v);
      if (i === 0) ctx.moveTo(x, y);
      else ctx.lineTo(x, y);
    });
    ctx.stroke();

    // заливка под линией
    if (fill) {
      const grad = ctx.createLinearGradient(0, 0, 0, h);
      grad.addColorStop(0, `${color}44`);
      grad.addColorStop(1, `${color}00`);
      ctx.lineTo((data.length - 1) * stepX, h);
      ctx.lineTo(0, h);
      ctx.closePath();
      ctx.fillStyle = grad;
      ctx.fill();
    }
  }, [data, max, color, height, fill]);

  return <canvas ref={ref} className="spark" style={{ height }} />;
}

function ramPctCalc(s: Snapshot): number {
  return s.ram_total > 0 ? (s.ram_used / s.ram_total) * 100 : 0;
}

interface CardProps {
  title: string;
  value: string;
  sub?: string;
  accent?: string;
  children?: React.ReactNode;
}

function Card({ title, value, sub, accent, children }: CardProps) {
  return (
    <section className="card">
      <header>
        <span className="card-title">{title}</span>
        <span className="card-value" style={accent ? { color: accent } : undefined}>
          {value}
        </span>
      </header>
      {sub && <span className="card-sub">{sub}</span>}
      {children}
    </section>
  );
}

export default function App() {
  const [snap, setSnap] = useState<Snapshot | null>(null);
  const [err, setErr] = useState<string | null>(null);
  const [cpuHist, setCpuHist] = useState<number[]>([]);
  const [gpuHist, setGpuHist] = useState<number[]>([]);
  const [ramHist, setRamHist] = useState<number[]>([]);
  const [netHist, setNetHist] = useState<number[]>([]);
  const [powerHist, setPowerHist] = useState<number[]>([]);
  const [paused, setPaused] = useState(false);
  const [notice, setNotice] = useState<string | null>(null);
  const prevNet = useRef<{ t: number; i: number; o: number } | null>(null);

  const flash = (msg: string) => {
    setNotice(msg);
    window.setTimeout(() => setNotice(null), 3000);
  };

  /** Скачивание снапшота: диалог «Сохранить как…» (tauri-plugin-dialog), затем запись в файл. */
  const exportJson = async () => {
    if (!snap) return;
    try {
      const saved = await invoke<string | null>("export_metrics_dialog");
      flash(saved ? `Сохранено: ${saved}` : "Экспорт отменён");
    } catch (e) {
      flash(`Ошибка экспорта: ${String(e)}`);
    }
  };

  /** Текущие метрики — в буфер обмена (navigator.clipboard). */
  const copyMetrics = async () => {
    if (!snap) return;
    const text = clipboardText(snap, ramPctCalc(snap));
    try {
      await navigator.clipboard.writeText(text);
      flash("Метрики скопированы в буфер обмена");
    } catch {
      flash("Не удалось скопировать — буфер обмена недоступен");
    }
  };

  useEffect(() => {
    if (paused) return;
    let alive = true;
    let timer: number | undefined;

    const tick = async () => {
      try {
        const s = await invoke<Snapshot>("snapshot");
        if (!alive) return;
        setSnap(s);
        setErr(null);

        setCpuHist((h) => [...h, s.cpu_active].slice(-HISTORY));
        setGpuHist((h) => [...h, s.gpu_active].slice(-HISTORY));
        setPowerHist((h) => [...h, s.power_total].slice(-HISTORY));
        setRamHist((h) =>
          [
            ...h,
            s.ram_total > 0 ? (s.ram_used / s.ram_total) * 100 : 0,
          ].slice(-HISTORY),
        );

        // сеть: macmon отдаёт накопленные байты — считаем дельту в МБ/с
        const now = Date.now();
        const prev = prevNet.current;
        if (prev && now > prev.t) {
          const dt = (now - prev.t) / 1000;
          const dIn = Math.max(0, s.net_in - prev.i);
          const dOut = Math.max(0, s.net_out - prev.o);
          const mbps = (dIn + dOut) / 1048576 / dt;
          setNetHist((h) => [...h, mbps].slice(-HISTORY));
        }
        prevNet.current = { t: now, i: s.net_in, o: s.net_out };
      } catch (e) {
        if (alive) setErr(String(e));
      }
      if (alive) timer = window.setTimeout(tick, 1000);
    };

    tick();
    return () => {
      alive = false;
      if (timer) window.clearTimeout(timer);
    };
  }, [paused]);

  if (!snap) {
    return (
      <div className="app boot">
        <span className="pulse-dot" />
        <p>{err ? `Не удалось получить метрики: ${err}` : "Собираю метрики…"}</p>
      </div>
    );
  }

  const ramPct = snap.ram_total > 0 ? (snap.ram_used / snap.ram_total) * 100 : 0;
  const netNow = netHist.length ? netHist[netHist.length - 1] : 0;
  const maxPower = Math.max(12, ...powerHist, snap.power_total * 1.15);

  return (
    <div className="app">
      <header className="topbar">
        <div className="brand">
          <span className="pulse-dot" />
          <div>
            <h1>Pulse</h1>
            <p>
              {snap.chip || "Apple Silicon"}
              {snap.model ? ` · ${snap.model}` : ""} · {snap.cores_p + snap.cores_e} ядер
              {snap.cores_gpu ? ` · ${snap.cores_gpu} GPU` : ""}
            </p>
          </div>
        </div>
        <div className="topbar-right">
          <span className="uptime">аптайм {uptime(snap.uptime_secs)}</span>
          <button className="ghost" onClick={copyMetrics}>
            Копировать
          </button>
          <button className="ghost" onClick={exportJson}>
            Экспорт JSON
          </button>
          <button className="ghost" onClick={() => setPaused((p) => !p)}>
            {paused ? "▶ Продолжить" : "❚❚ Пауза"}
          </button>
        </div>
      </header>

      {notice && (
        <div className="banner" role="status">
          {notice}
        </div>
      )}

      {snap.macmon_error && (
        <div className="banner">
          Температура и энергопотребление недоступны: {snap.macmon_error}
        </div>
      )}

      <main className="grid">
        <Card
          title="Процессор"
          value={`${snap.cpu_active.toFixed(1)}%`}
          sub={
            snap.cpu_temp != null
              ? `${temp(snap.cpu_temp)} · ${watts(snap.power_cpu)}`
              : watts(snap.power_cpu)
          }
          accent={heat(snap.cpu_active)}
        >
          <Spark data={cpuHist} color={heat(snap.cpu_active)} />
          <div className="tiers">
            {snap.tiers.map((t) => (
              <div className="tier" key={t.label}>
                <span className="tier-label">
                  {t.label}
                  <em>×{t.cores}</em>
                </span>
                <div className="bar">
                  <div
                    className="bar-fill"
                    style={{ width: `${Math.min(t.active, 100)}%`, background: heat(t.active) }}
                  />
                </div>
                <span className="tier-num">{t.active.toFixed(0)}%</span>
                <span className="tier-freq">{t.freq_mhz} МГц</span>
              </div>
            ))}
          </div>
        </Card>

        <Card
          title="Графика"
          value={`${snap.gpu_active.toFixed(1)}%`}
          sub={`${snap.gpu_freq_mhz} МГц · ${watts(snap.power_gpu)}${
            snap.gpu_temp != null ? ` · ${temp(snap.gpu_temp)}` : ""
          }`}
          accent={heat(snap.gpu_active)}
        >
          <Spark data={gpuHist} color={heat(snap.gpu_active)} />
        </Card>

        <Card
          title="Память"
          value={`${ramPct.toFixed(1)}%`}
          sub={`${bytes(snap.ram_used)} из ${bytes(snap.ram_total)}${
            snap.mem_pressure != null ? ` · давление ${snap.mem_pressure}%` : ""
          }`}
          accent={heat(ramPct)}
        >
          <Spark data={ramHist} color={heat(ramPct)} />
          {snap.swap_total > 0 && (
            <div className="swap">
              swap: {bytes(snap.swap_used)} / {bytes(snap.swap_total)}
            </div>
          )}
        </Card>

        <Card
          title="Питание"
          value={watts(snap.power_total)}
          sub={`CPU ${watts(snap.power_cpu)} · GPU ${watts(snap.power_gpu)} · ANE ${watts(
            snap.power_ane,
          )}`}
          accent="#c08cff"
        >
          <Spark data={powerHist} max={maxPower} color="#c08cff" />
          {snap.fans.length > 0 && (
            <div className="fans">
              {snap.fans.map(([name, rpm]) => (
                <span key={name}>
                  {name}: {rpm} об/мин
                </span>
              ))}
            </div>
          )}
        </Card>

        <Card title="Сеть" value={`${netNow.toFixed(2)} МБ/с`} sub="суммарный трафик">
          <Spark data={netHist} max={Math.max(1, ...netHist)} color="#4fc3d9" />
        </Card>

        <section className="card wide">
          <header>
            <span className="card-title">Ядра</span>
            <span className="card-sub">загрузка по каждому ядру</span>
          </header>
          <div className="cores">
            {snap.cores.map((c) => (
              <div className="core" key={`${c.label}-${c.core_id}`}>
                <span className="core-name">
                  {c.label}
                  {c.core_id}
                </span>
                <div className="bar">
                  <div
                    className="bar-fill"
                    style={{ width: `${Math.min(c.active, 100)}%`, background: heat(c.active) }}
                  />
                </div>
                <span className="core-num">{c.active.toFixed(0)}%</span>
              </div>
            ))}
          </div>
        </section>

        <section className="card half">
          <header>
            <span className="card-title">Процессы</span>
            <span className="card-sub">топ по загрузке CPU</span>
          </header>
          <table className="procs">
            <thead>
              <tr>
                <th>PID</th>
                <th>Имя</th>
                <th className="num">CPU</th>
                <th className="num">Память</th>
              </tr>
            </thead>
            <tbody>
              {snap.procs.map((p) => (
                <tr key={p.pid}>
                  <td className="dim">{p.pid}</td>
                  <td className="name">{p.name}</td>
                  <td className="num" style={{ color: heat(p.cpu) }}>
                    {p.cpu.toFixed(1)}%
                  </td>
                  <td className="num">{p.mem_mb} МБ</td>
                </tr>
              ))}
            </tbody>
          </table>
        </section>

        <section className="card half">
          <header>
            <span className="card-title">Диски</span>
          </header>
          <div className="disks">
            {snap.disks.map((d) => {
              const usedPct = d.total > 0 ? ((d.total - d.available) / d.total) * 100 : 0;
              return (
                <div className="disk" key={d.mount}>
                  <div className="disk-head">
                    <span className="disk-name">{d.name}</span>
                    <span className="disk-meta">
                      {bytes(d.total - d.available)} из {bytes(d.total)} · свободно{" "}
                      {bytes(d.available)}
                    </span>
                  </div>
                  <div className="bar">
                    <div
                      className="bar-fill"
                      style={{ width: `${usedPct}%`, background: heat(usedPct) }}
                    />
                  </div>
                </div>
              );
            })}
          </div>
        </section>
      </main>
    </div>
  );
}
