import { useEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { getCurrentWindow } from "@tauri-apps/api/window";
import type { Snapshot } from "./types";
import { bytes, heat, temp, watts } from "./format";

const HISTORY = 60;

/**
 * Компактный поповер меню-бара: четыре метрики + топ-5 процессов.
 *
 * Отдельный компонент от основного окна: здесь важно glance-уровня
 * «что сейчас происходит с макбуком», без графиков на пол-экрана.
 */
export default function Popover() {
  const [snap, setSnap] = useState<Snapshot | null>(null);
  const [err, setErr] = useState<string | null>(null);
  const [cpuHist, setCpuHist] = useState<number[]>([]);
  const [ramHist, setRamHist] = useState<number[]>([]);
  const [netHist, setNetHist] = useState<number[]>([]);
  const prevNet = useRef<{ t: number; i: number; o: number } | null>(null);

  useEffect(() => {
    let alive = true;
    let timer: number | undefined;

    const tick = async () => {
      try {
        const s = await invoke<Snapshot>("snapshot");
        if (!alive) return;
        setSnap(s);
        setErr(null);

        setCpuHist((h) => [...h, s.cpu_active].slice(-HISTORY));
        setRamHist((h) =>
          [
            ...h,
            s.ram_total > 0 ? (s.ram_used / s.ram_total) * 100 : 0,
          ].slice(-HISTORY),
        );

        const now = Date.now();
        const prev = prevNet.current;
        if (prev && now > prev.t) {
          const dt = (now - prev.t) / 1000;
          const dIn = Math.max(0, s.net_in - prev.i);
          const dOut = Math.max(0, s.net_out - prev.o);
          setNetHist((h) =>
            [...h, (dIn + dOut) / 1048576 / dt].slice(-HISTORY),
          );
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
  }, []);

  // Клик мимо поповера — закрыть. На macOS это blur окна.
  useEffect(() => {
    const win = getCurrentWindow();
    let unlisten: (() => void) | undefined;
    win.onFocusChanged(({ payload: focused }) => {
      if (!focused) {
        win.hide().catch(() => {});
      }
    }).then((fn) => {
      unlisten = fn;
    }).catch(() => {});
    return () => unlisten?.();
  }, []);

  if (!snap) {
    return (
      <div className="pop boot">
        <p>{err ? `Ошибка: ${err}` : "Собираю метрики…"}</p>
      </div>
    );
  }

  const ramPct = snap.ram_total > 0 ? (snap.ram_used / snap.ram_total) * 100 : 0;
  const netNow = netHist.length ? netHist[netHist.length - 1] : 0;

  const metrics = [
    {
      label: "CPU",
      value: `${snap.cpu_active.toFixed(0)}%`,
      sub:
        snap.cpu_temp != null
          ? `${temp(snap.cpu_temp)} · ${watts(snap.power_cpu)}`
          : watts(snap.power_cpu),
      color: heat(snap.cpu_active),
      hist: cpuHist,
    },
    {
      label: "GPU",
      value: `${snap.gpu_active.toFixed(0)}%`,
      sub:
        snap.gpu_temp != null
          ? `${temp(snap.gpu_temp)} · ${watts(snap.power_gpu)}`
          : `${snap.gpu_freq_mhz} МГц`,
      color: heat(snap.gpu_active),
      hist: [],
    },
    {
      label: "Память",
      value: `${ramPct.toFixed(0)}%`,
      sub: `${bytes(snap.ram_used)} / ${bytes(snap.ram_total)}`,
      color: heat(ramPct),
      hist: ramHist,
    },
    {
      label: "Сеть",
      value: `${netNow.toFixed(1)}`,
      sub: "МБ/с",
      color: "#4fc3d9",
      hist: netHist,
    },
  ];

  const topProcs = snap.procs.slice(0, 5);

  return (
    <div className="pop">
      <header className="pop-head">
        <span className="pulse-dot" />
        <span className="pop-title">Pulse</span>
        <span className="pop-power">{watts(snap.power_total)}</span>
      </header>

      <div className="pop-grid">
        {metrics.map((m) => (
          <div className="pop-metric" key={m.label}>
            <div className="pop-metric-head">
              <span className="pop-metric-label">{m.label}</span>
              <span className="pop-metric-value" style={{ color: m.color }}>
                {m.value}
              </span>
            </div>
            <div className="pop-metric-sub">{m.sub}</div>
            {m.hist.length > 1 && (
              <MiniBar data={m.hist} color={m.color} />
            )}
          </div>
        ))}
      </div>

      <div className="pop-procs">
        {topProcs.map((p) => (
          <div className="pop-proc" key={p.pid}>
            <span className="pop-proc-name">{p.name}</span>
            <span className="pop-proc-cpu" style={{ color: heat(p.cpu) }}>
              {p.cpu.toFixed(1)}%
            </span>
            <span className="pop-proc-mem">{p.mem_mb} МБ</span>
          </div>
        ))}
        {topProcs.length === 0 && (
          <div className="pop-proc">
            <span className="pop-proc-name dim">процессов нет</span>
          </div>
        )}
      </div>

      {snap.macmon_error && (
        <div className="pop-err">Температура недоступна: {snap.macmon_error}</div>
      )}
    </div>
  );
}

/** Тонкая полоска-гистограмма — без canvas, дёшево и читаемо в 1 px. */
function MiniBar({ data, color }: { data: number[]; color: string }) {
  const last = data[data.length - 1] ?? 0;
  return (
    <div className="pop-bar">
      <div
        className="pop-bar-fill"
        style={{ width: `${Math.min(100, Math.max(0, last))}%`, background: color }}
      />
    </div>
  );
}
