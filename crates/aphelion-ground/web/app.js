/* APHELION ground dashboard - vanilla JS, no frameworks, no build step. */
"use strict";

const POLL_MS = 1000;
const MAX_CHART_POINTS = 120;

const $ = (id) => document.getElementById(id);

const isNum = (v) => typeof v === "number" && Number.isFinite(v);
const fmtInt = (v) => (isNum(v) ? Math.round(v).toLocaleString("en-US") : "—");
const fmtPct = (permille) => (isNum(permille) ? (permille / 10).toFixed(1) + "%" : "—");
const fmtUs = (us) => {
  if (!isNum(us)) return "—";
  if (us >= 1_000_000) return (us / 1_000_000).toFixed(2) + " s";
  if (us >= 1_000) return (us / 1_000).toFixed(2) + " ms";
  return us + " µs";
};
const fmtMission = (us) => {
  if (!isNum(us)) return "--:--:--.---";
  const ms = Math.floor(us / 1000);
  const pad = (n, w = 2) => String(n).padStart(w, "0");
  return `${pad(Math.floor(ms / 3600000))}:${pad(Math.floor(ms / 60000) % 60)}:${pad(Math.floor(ms / 1000) % 60)}.${pad(ms % 1000, 3)}`;
};

let lastPollOk = false;

async function poll() {
  try {
    const res = await fetch("/api/state", { cache: "no-store" });
    if (!res.ok) throw new Error("HTTP " + res.status);
    const state = await res.json();
    render(state);
    lastPollOk = true;
  } catch (err) {
    lastPollOk = false;
  }
  const pill = $("link-status");
  pill.textContent = lastPollOk ? "live" : "stale";
  pill.className = "pill " + (lastPollOk ? "live" : "stale");
  $("updated").textContent = new Date().toLocaleTimeString("en-GB");
}

function render(s) {
  $("mission-time").textContent = fmtMission(s.mission_time_us);

  const g = s.ground || {};
  $("stat-received").textContent = fmtInt(g.packets_received);
  $("stat-bytes").textContent = fmtInt(g.bytes_received) + " bytes";
  $("stat-invalid").textContent = fmtInt(g.invalid_packets);
  $("stat-frame-errors").textContent = fmtInt(g.frame_crc_errors) + " frame CRC errors";
  $("stat-duplicates").textContent = fmtInt(g.duplicates);
  $("stat-gaps").textContent = fmtInt(g.sequence_gaps);
  $("stat-missed").textContent = fmtInt(g.missed_numbers) + " numbers never received";

  const lat = s.latency_us || {};
  $("stat-latency").textContent = fmtUs(lat.p95);
  $("stat-latency-max").textContent = "max " + fmtUs(lat.max);

  const hk = s.housekeeping;
  if (hk) {
    $("stat-queue").textContent = `${fmtInt(hk.queue_depth)} / ${fmtInt(hk.queue_capacity)}`;
    $("stat-queue-age").textContent = "as of " + fmtUs(hk.age_us) + " ago";
    $("stat-cpu").textContent = fmtPct(hk.cpu_permille);
    $("stat-uptime").textContent = "uptime " + fmtUs(hk.uptime_us);
    $("stat-misses").textContent = fmtInt(hk.deadline_misses);
  } else {
    $("stat-queue").textContent = "—";
    $("stat-queue-age").textContent = "no housekeeping yet";
    $("stat-cpu").textContent = "—";
    $("stat-uptime").textContent = "uptime —";
    $("stat-misses").textContent = "—";
  }

  renderStreams(s.streams || []);
  renderTasks(s.tasks || []);
  renderHousekeeping(hk);
  renderFaults(s.faults || []);
  renderCharts(s.history || []);
}

function cell(row, text, className) {
  const td = document.createElement("td");
  td.textContent = text;
  if (className) td.className = className;
  row.appendChild(td);
  return td;
}

function renderStreams(streams) {
  const body = $("streams");
  body.replaceChildren();
  if (!streams.length) {
    const row = document.createElement("tr");
    const td = cell(row, "No streams yet", "muted");
    td.colSpan = 7;
    body.appendChild(row);
    return;
  }
  for (const st of streams) {
    const row = document.createElement("tr");
    cell(row, st.kind);
    cell(row, st.apid);
    cell(row, st.expected == null ? "—" : st.expected);
    cell(row, st.gaps, st.gaps ? "warn" : "");
    cell(row, st.missed, st.missed ? "warn" : "");
    cell(row, st.duplicates);
    cell(row, st.late);
    body.appendChild(row);
  }
}

function renderTasks(tasks) {
  const body = $("tasks");
  body.replaceChildren();
  if (!tasks.length) {
    const row = document.createElement("tr");
    const td = cell(row, "No task events yet", "muted");
    td.colSpan = 5;
    body.appendChild(row);
    return;
  }
  for (const t of tasks) {
    const row = document.createElement("tr");
    cell(row, "T" + t.task_id);
    cell(row, t.events);
    cell(row, t.missed, t.missed ? "warn" : "");
    cell(row, fmtUs(t.mean_response_us));
    cell(row, fmtUs(t.max_response_us));
    body.appendChild(row);
  }
}

function renderHousekeeping(hk) {
  const box = $("housekeeping");
  box.replaceChildren();
  if (!hk) {
    const p = document.createElement("p");
    p.className = "muted";
    p.textContent = "No housekeeping received yet.";
    box.appendChild(p);
    return;
  }
  const rows = [
    ["CPU utilization", fmtPct(hk.cpu_permille)],
    ["Telemetry queue", `${fmtInt(hk.queue_depth)} / ${fmtInt(hk.queue_capacity)}`],
    ["Queue rejections", fmtInt(hk.queue_rejected)],
    ["Kernel deadline misses", fmtInt(hk.deadline_misses)],
    ["Onboard uptime", fmtUs(hk.uptime_us)],
    ["Packet timestamp", fmtMission(hk.packet_timestamp)],
    ["Data age", fmtUs(hk.age_us) + " ago"],
  ];
  for (const [k, v] of rows) {
    const div = document.createElement("div");
    div.className = "kv-row";
    const key = document.createElement("span");
    key.className = "label";
    key.textContent = k;
    const val = document.createElement("span");
    val.className = "mono";
    val.textContent = v;
    div.append(key, val);
    box.appendChild(div);
  }
}

function renderFaults(faults) {
  const list = $("faults");
  list.replaceChildren();
  if (!faults.length) {
    const li = document.createElement("li");
    li.className = "muted";
    li.textContent = "No fault events received.";
    list.appendChild(li);
    return;
  }
  for (const f of faults.slice().reverse()) {
    const li = document.createElement("li");
    const t = document.createElement("span");
    t.className = "mono";
    t.textContent = fmtMission(f.detected_at);
    const desc = document.createElement("span");
    desc.textContent = ` class ${f.class} · recovery ${fmtUs(f.recovery_us)} · outcome ${f.outcome}`;
    li.append(t, desc);
    list.appendChild(li);
  }
}

function drawChart(canvas, values, color, formatter) {
  const dpr = window.devicePixelRatio || 1;
  const cssW = canvas.clientWidth || 300;
  const cssH = canvas.getAttribute("height") ? Number(canvas.getAttribute("height")) : 150;
  canvas.width = Math.round(cssW * dpr);
  canvas.height = Math.round(cssH * dpr);
  const ctx = canvas.getContext("2d");
  ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
  ctx.clearRect(0, 0, cssW, cssH);

  const pad = { l: 44, r: 8, t: 10, b: 18 };
  const w = cssW - pad.l - pad.r;
  const h = cssH - pad.t - pad.b;
  const pts = values.filter(isNum);
  const max = pts.length ? Math.max(...pts) : 1;
  const min = 0;
  const range = max - min || 1;

  ctx.strokeStyle = "rgba(125, 211, 252, 0.10)";
  ctx.lineWidth = 1;
  for (let i = 0; i <= 4; i++) {
    const y = pad.t + (h * i) / 4;
    ctx.beginPath();
    ctx.moveTo(pad.l, y);
    ctx.lineTo(pad.l + w, y);
    ctx.stroke();
  }

  ctx.fillStyle = "#6f8299";
  ctx.font = "10px ui-monospace, SFMono-Regular, Menlo, monospace";
  ctx.textAlign = "right";
  ctx.textBaseline = "middle";
  ctx.fillText(formatter(max), pad.l - 6, pad.t);
  ctx.fillText(formatter(0), pad.l - 6, pad.t + h);

  if (values.length < 2) return;
  const n = values.length;
  const x = (i) => pad.l + (w * i) / (n - 1);
  const y = (v) => pad.t + h - (h * (v - min)) / range;

  ctx.beginPath();
  ctx.strokeStyle = color;
  ctx.lineWidth = 1.6;
  let started = false;
  values.forEach((v, i) => {
    if (!isNum(v)) { started = false; return; }
    if (!started) { ctx.moveTo(x(i), y(v)); started = true; }
    else ctx.lineTo(x(i), y(v));
  });
  ctx.stroke();

  const grad = ctx.createLinearGradient(0, pad.t, 0, pad.t + h);
  grad.addColorStop(0, color + "33");
  grad.addColorStop(1, color + "00");
  ctx.lineTo(x(n - 1), pad.t + h);
  ctx.lineTo(x(0), pad.t + h);
  ctx.closePath();
  ctx.fillStyle = grad;
  ctx.fill();
}

function renderCharts(history) {
  const recent = history.slice(-MAX_CHART_POINTS);
  drawChart($("chart-received"), recent.map((h) => h.received), "#4fd1c5", (v) => fmtInt(v));
  drawChart($("chart-latency"), recent.map((h) => h.latency_p95_us), "#7dd3fc", (v) => fmtInt(v));
  drawChart($("chart-queue"), recent.map((h) => h.queue_depth), "#f6ad55", (v) => fmtInt(v));
}

window.addEventListener("resize", () => {
  for (const id of ["chart-received", "chart-latency", "chart-queue"]) {
    const c = $(id);
    if (c) c.width = 0; // force redraw on next poll
  }
});

poll();
setInterval(poll, POLL_MS);
