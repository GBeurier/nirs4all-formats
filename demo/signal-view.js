/* ── signal selection ────────────────────────────────────────────────── */
function firstSignal(name) {
  for (const r of state.records) if (r.signals && r.signals[name]) return r.signals[name];
  return null;
}

function selectSignal(name) {
  // New signal → new axis geometry: release every island before touching the DOM,
  // then remount (the explorer keeps hover/band state that a shorter axis would strand).
  unmountAll();
  state.active = name;
  state.view = "signal";
  const plan = planSignal(name);
  drawSignal(name, plan);
  syncViewSwitch();
}

/* ── axis grouping ────────────────────────────────────────────────────────
   Records carrying the active signal are split into
   • shared groups: valid 1-D spectra whose axes match EXACTLY (kind, unit, native
     order, length and every value ===; no tolerance, resampling, reversal or
     flattening) and whose kind the shared chart orients correctly;
   • legacy groups: everything the shared chart must not draw. They stay on the
     original canvas renderer (one canvas per kind/unit) with an explicit note;
   • multidimensional signals, which neither renderer draws (as before), listed
     in a note. */
const SHARED_KINDS = new Set(["wavelength", "index", "time"]);
const LEGACY_WHY = {
  "reversed-orientation": "wavenumber, frequency and energy axes are drawn high-to-low by the original canvas; the shared chart draws ascending only, and arrays are never reversed",
  "unsupported-orientation": "the axis kind has no declared orientation in the shared chart",
  "nonfinite-axis": "the axis holds non-finite values",
  "length-mismatch": "the axis length differs from the number of values (the canvas plots the shared prefix)",
  "empty-axis": "the axis is empty",
  "missing-axis": "the signal has no axis",
  "missing-values": "the signal has no values",
};

function legacyReason(sig) {
  const ax = sig.axis;
  if (!ax || !ax.values) return "missing-axis";
  if (!sig.values) return "missing-values";
  if (ax.values.length !== sig.values.length) return "length-mismatch";
  if (ax.values.length === 0) return "empty-axis";
  for (let i = 0; i < ax.values.length; i++) if (typeof ax.values[i] !== "number" || !Number.isFinite(ax.values[i])) return "nonfinite-axis";
  if (!SHARED_KINDS.has(ax.kind)) return REVERSED_KIND.has(ax.kind) ? "reversed-orientation" : "unsupported-orientation";
  return null;
}

function sameAxis(a, b) {
  if (a.kind !== b.kind || a.unit !== b.unit || a.order !== b.order || a.values.length !== b.values.length) return false;
  for (let i = 0; i < a.values.length; i++) if (a.values[i] !== b.values[i]) return false;
  return true;
}

function planSignal(name) {
  const groups = [], legacy = new Map(), multi = [];
  state.records.forEach((rec, i) => {
    const sig = rec.signals && rec.signals[name];
    if (!sig) return;
    if (!sig.dims || sig.dims.length !== 1 || sig.dims[0] !== "x") { multi.push({ i, sig }); return; }
    const reason = legacyReason(sig);
    if (reason) {
      const ax = sig.axis || null;
      const key = ax ? `${ax.kind}|${ax.unit}` : "none";
      if (!legacy.has(key)) legacy.set(key, { axis: ax, members: [] });
      legacy.get(key).members.push({ i, sig, reason });
      return;
    }
    let g = groups.find((c) => sameAxis(c.axis, sig.axis));
    if (!g) { g = { axis: sig.axis, members: [] }; groups.push(g); }
    g.members.push({ i, sig });
  });
  return { groups, legacy: [...legacy.values()], multi };
}

const displayId = (i, name) => `record ${i + 1} · ${name}`;
const kindLabel = (ax) => (ax ? KIND[ax.kind] || ax.kind || "unknown kind" : "no axis");
const axisLabel = (ax) => (ax ? `${kindLabel(ax)}${ax.unit ? " / " + prettyUnit(ax.unit) : ""}` : "no axis");
function sampleLabel(rec) {
  const m = rec && rec.metadata;
  if (!m) return undefined;
  for (const k of ["sample_id", "sample_name", "name"]) {
    if (typeof m[k] === "string" && m[k]) return m[k];
    if (typeof m[k] === "number") return String(m[k]);
  }
  return undefined;
}
function seriesColors(count, base) {
  if (count <= 8) return (k) => (count === 1 ? base : PALETTE[k % PALETTE.length]);
  return (k) => ramp(k / (count - 1)); // teal→cyan→indigo stack
}
function commonSignalType(members) {
  const types = new Set(members.map((m) => m.sig.signal_type || state.records[m.i].signal_type));
  return types.size === 1 ? [...types][0] : null;
}

// teal → cyan → indigo ramp
function ramp(t) {
  const stops = [[13, 148, 136], [6, 182, 212], [79, 70, 229]];
  const seg = t < 0.5 ? 0 : 1, lt = t < 0.5 ? t / 0.5 : (t - 0.5) / 0.5;
  const a = stops[seg], b = stops[seg + 1];
  const c = a.map((v, k) => Math.round(v + (b[k] - v) * lt));
  return `rgb(${c[0]},${c[1]},${c[2]})`;
}

function drawSignal(name, plan) {
  const host = $("#plot-groups"); if (!host) return;
  host.replaceChildren(); // islands were already unmounted by selectSignal
  const total = plan.groups.length + plan.legacy.length;
  plan.groups.forEach((g, k) => appendSharedGroup(host, g, k, total, name));
  plan.legacy.forEach((g, k) => appendLegacyGroup(host, g, plan.groups.length + k, total, name));
  if (plan.multi.length) host.appendChild(multiNote(plan.multi));
  if (!total) host.appendChild(el("div", "plot-legend", `<span class="leg-note">No 1-D spectra to plot for this signal.</span>`));
}

function legendInto(host, items) {
  if (items.length <= 8) {
    for (const it of items) host.appendChild(el("span", "leg-item", `<span class="sw" style="background:${it.color}"></span>${esc(it.label)}`));
  } else if (items.length) {
    const grad = el("span", "leg-item");
    grad.innerHTML = `<span class="leg-grad" style="background:linear-gradient(90deg,#0d9488,#06b6d4,#4f46e5)"></span><b>${items.length} spectra</b> overlaid`;
    host.appendChild(grad);
  }
}

function groupHead(k, total, declared, count) {
  return el("div", "ugroup-head", `${total > 1 ? `<h4>Axis group ${k + 1} of ${total}</h4>` : ""}<span class="ugroup-meta">${esc(declared)} · ${fmtInt(count)} record${count === 1 ? "" : "s"}</span>`);
}

function appendSharedGroup(host, g, k, total, name) {
  const { axis, members } = g;
  const declared = axisLabel(axis);
  const node = el("section", "ugroup"); node.dataset.route = "shared";
  node.setAttribute("aria-label", `Axis group ${k + 1} of ${total}: ${declared}`);
  node.appendChild(groupHead(k, total, declared, members.length));
  const chartHost = el("div", "ugroup-chart"); node.appendChild(chartHost);
  const legend = el("div", "plot-legend"); node.appendChild(legend);
  host.appendChild(node);

  const colorAt = seriesColors(members.length, sigColor(members[0].sig.signal_type, state.signalNames.indexOf(name)));
  const series = members.map(({ i, sig }, c) => {
    const id = displayId(i, name);
    const s = { id, values: Array.from(sig.values, (v) => (v === undefined ? null : v)), color: colorAt(c) };
    const label = sampleLabel(state.records[i]);
    if (label !== undefined) s.label = label;
    return s;
  });
  legendInto(legend, members.map(({ i, sig }, c) => ({ color: colorAt(c), label: state.records.length > 1 ? `#${i + 1}` : sigLabel(sig.signal_type || name) })));

  const axisArr = Array.from(axis.values);
  const yType = commonSignalType(members);
  const title = `${fileBaseName(state.fileName)} · ${name} · ${declared}${total > 1 ? ` · group ${k + 1} of ${total}` : ""}`;
  mountChart("mountSpectraExplorer", chartHost, { axis: axisArr, series, axisUnit: prettyUnit(axis.unit) || kindLabel(axis), yLabel: yType ? sigLabel(yType) : name, title, locale: "en" });
}

function appendLegacyGroup(host, g, k, total, name) {
  const { axis, members } = g;
  const declared = axisLabel(axis);
  const node = el("section", "ugroup"); node.dataset.route = "legacy";
  node.setAttribute("aria-label", `Axis group ${k + 1} of ${total}: ${declared} (original canvas)`);
  node.appendChild(groupHead(k, total, declared, members.length));
  const note = el("p", "legacy-note"); note.setAttribute("role", "note"); node.appendChild(note);
  const wrap = el("div", "plot-wrap");
  const canvas = el("canvas", "spectra");
  const readout = el("div", "plot-readout");
  wrap.append(canvas, readout); node.appendChild(wrap);
  const legend = el("div", "plot-legend"); node.appendChild(legend);
  host.appendChild(node);

  const colorAt = seriesColors(members.length, sigColor(members[0].sig.signal_type, state.signalNames.indexOf(name)));
  const series = members.map(({ i, sig }, c) => ({
    x: sig.axis ? sig.axis.values : undefined, y: sig.values, _i: i, color: colorAt(c),
    label: state.records.length > 1 ? `#${i + 1}` : sigLabel(sig.signal_type || name),
  }));
  const plot = new SpectralPlot(canvas, readout);
  plot.setData(series, axis);
  state.legacy.push(plot);

  const counts = {};
  for (const m of members) counts[m.reason] = (counts[m.reason] || 0) + 1;
  const why = Object.entries(counts).map(([r, c]) => `${c} record${c === 1 ? "" : "s"}: ${LEGACY_WHY[r]}`).join("; ");
  const drawn = plot.series.length;
  note.textContent = `Original canvas renderer, ${drawn} of ${members.length} record${members.length === 1 ? "" : "s"} drawn. ${why}.`;
  canvas.setAttribute("role", "img");
  canvas.setAttribute("aria-label", `${name}, ${declared}: ${drawn} spectra drawn on the original canvas`);
  legendInto(legend, series.filter((s) => s.x && s.y && s.x.length));
}

function multiNote(multi) {
  const shown = multi.slice(0, 12).map((m) => m.i + 1).join(", ") + (multi.length > 12 ? `, … +${multi.length - 12} more` : "");
  const dims = [...new Set(multi.map((m) => (m.sig.dims || []).join("·") || "no dims"))].join(", ");
  const p = el("p", "legacy-note");
  p.setAttribute("role", "note");
  p.textContent = `${multi.length} record${multi.length === 1 ? "" : "s"} carry a multidimensional signal (dims ${dims}); the 1-D charts do not draw them. Records: ${shown}.`;
  return p;
}

/* ── canvas spectral plot (original renderer) ─────────────────────────── */

class SpectralPlot {
  constructor(canvas, readout) {
    this.cv = canvas; this.ctx = canvas.getContext("2d"); this.readout = readout;
    this.base = document.createElement("canvas");
    this.series = []; this.axis = null;
    this.pad = { l: 56, r: 16, t: 16, b: 34 };
    this.dpr = Math.max(1, window.devicePixelRatio || 1);
    this._ro = new ResizeObserver(() => this.resize());
    this._ro.observe(canvas);
    canvas.addEventListener("pointermove", (e) => this.onMove(e));
    canvas.addEventListener("pointerleave", () => this.clearCursor());
  }

  destroy() { this._ro.disconnect(); }

  setData(series, axis) {
    this.series = series.filter((s) => s.x && s.y && s.x.length);
    this.axis = axis;
    this.reversed = axis ? REVERSED_KIND.has(axis.kind) : false;
    this.computeDomain();
    this.resize();
  }

  computeDomain() {
    let xmin = Infinity, xmax = -Infinity, ymin = Infinity, ymax = -Infinity;
    for (const s of this.series) {
      const { x, y } = s; const n = Math.min(x.length, y.length);
      for (let i = 0; i < n; i++) {
        const xv = x[i], yv = y[i];
        if (Number.isFinite(xv)) { if (xv < xmin) xmin = xv; if (xv > xmax) xmax = xv; }
        if (Number.isFinite(yv)) { if (yv < ymin) ymin = yv; if (yv > ymax) ymax = yv; }
      }
    }
    if (!Number.isFinite(xmin)) { xmin = 0; xmax = 1; }
    if (!Number.isFinite(ymin)) { ymin = 0; ymax = 1; }
    if (xmin === xmax) { xmin -= 0.5; xmax += 0.5; }
    const yPad = (ymax - ymin) * 0.06 || 0.5;
    this.dom = { xmin, xmax, ymin: ymin - yPad, ymax: ymax + yPad };
  }

  resize() {
    const w = this.cv.clientWidth || 600, h = this.cv.clientHeight || 380;
    this.dpr = Math.max(1, window.devicePixelRatio || 1);
    for (const c of [this.cv, this.base]) { c.width = Math.round(w * this.dpr); c.height = Math.round(h * this.dpr); }
    this.w = w; this.h = h;
    this.plotW = w - this.pad.l - this.pad.r;
    this.plotH = h - this.pad.t - this.pad.b;
    this.renderBase();
    this.paint();
  }

  xToPx(v) { let t = (v - this.dom.xmin) / (this.dom.xmax - this.dom.xmin); if (this.reversed) t = 1 - t; return this.pad.l + t * this.plotW; }
  yToPx(v) { const t = (v - this.dom.ymin) / (this.dom.ymax - this.dom.ymin); return this.pad.t + (1 - t) * this.plotH; }
  pxToX(px) { let t = (px - this.pad.l) / this.plotW; if (this.reversed) t = 1 - t; return this.dom.xmin + t * (this.dom.xmax - this.dom.xmin); }

  // per-column representative points (decimation + hover cache)
  columns(s) {
    const cols = Math.max(2, Math.round(this.plotW));
    const rep = new Array(cols + 1).fill(null);
    const { x, y } = s; const n = Math.min(x.length, y.length);
    for (let i = 0; i < n; i++) {
      const xv = x[i], yv = y[i];
      if (!Number.isFinite(xv) || !Number.isFinite(yv)) continue;
      const px = this.xToPx(xv);
      let col = Math.round(px - this.pad.l);
      if (col < 0 || col > cols) continue;
      const center = this.pad.l + col;
      const d = Math.abs(px - center);
      const cur = rep[col];
      if (!cur || d < cur.d) rep[col] = { d, px, py: this.yToPx(yv), x: xv, y: yv };
    }
    const pts = [];
    for (let c = 0; c <= cols; c++) if (rep[c]) pts.push(rep[c]);
    return pts;
  }

  renderBase() {
    const ctx = this.base.getContext("2d");
    ctx.setTransform(this.dpr, 0, 0, this.dpr, 0, 0);
    ctx.clearRect(0, 0, this.w, this.h);
    const { l, t } = this.pad, pw = this.plotW, ph = this.plotH;

    // plot bg
    ctx.fillStyle = "#fcfdfe"; ctx.fillRect(l, t, pw, ph);

    if (!this.series.length || !this.axis) {
      ctx.fillStyle = "#94a3b8"; ctx.font = "13px ui-monospace, monospace"; ctx.textAlign = "center";
      ctx.fillText("no plottable spectrum", l + pw / 2, t + ph / 2);
      ctx.strokeStyle = "#e2e8f0"; ctx.strokeRect(l + .5, t + .5, pw, ph);
      this.drawn = []; return;
    }

    const xticks = niceTicks(this.dom.xmin, this.dom.xmax, 6);
    const yticks = niceTicks(this.dom.ymin, this.dom.ymax, 5);

    // grid
    ctx.lineWidth = 1; ctx.font = "11px 'JetBrains Mono', ui-monospace, monospace";
    ctx.strokeStyle = "#eef2f6"; ctx.fillStyle = "#94a3b8";
    ctx.textAlign = "center"; ctx.textBaseline = "top";
    for (const xt of xticks) {
      const px = this.xToPx(xt); if (px < l - 1 || px > l + pw + 1) continue;
      ctx.beginPath(); ctx.moveTo(px, t); ctx.lineTo(px, t + ph); ctx.stroke();
      ctx.fillText(fmtNum(xt, 5), px, t + ph + 7);
    }
    ctx.textAlign = "right"; ctx.textBaseline = "middle";
    for (const yt of yticks) {
      const py = this.yToPx(yt); if (py < t - 1 || py > t + ph + 1) continue;
      ctx.beginPath(); ctx.moveTo(l, py); ctx.lineTo(l + pw, py); ctx.stroke();
      ctx.fillStyle = "#94a3b8"; ctx.fillText(fmtNum(yt, 4), l - 9, py);
    }

    // axis frame
    ctx.strokeStyle = "#cbd5e1"; ctx.strokeRect(l + .5, t + .5, pw, ph);

    // axis title
    ctx.fillStyle = "#64748b"; ctx.textAlign = "right"; ctx.textBaseline = "bottom"; ctx.font = "11px 'JetBrains Mono', ui-monospace, monospace";
    ctx.fillText(`${KIND[this.axis.kind] || this.axis.kind} / ${prettyUnit(this.axis.unit)}${this.reversed ? "  ◂" : "  ▸"}`, l + pw, t + ph + 30);

    // lines
    this.drawn = [];
    const many = this.series.length > 8;
    for (const s of this.series) {
      const pts = this.columns(s);
      if (!pts.length) continue;
      // area fill for single spectrum
      if (this.series.length === 1) {
        const g = ctx.createLinearGradient(0, t, 0, t + ph);
        g.addColorStop(0, hexA(s.color, 0.16)); g.addColorStop(1, hexA(s.color, 0));
        ctx.beginPath(); ctx.moveTo(pts[0].px, t + ph);
        for (const p of pts) ctx.lineTo(p.px, p.py);
        ctx.lineTo(pts[pts.length - 1].px, t + ph); ctx.closePath();
        ctx.fillStyle = g; ctx.fill();
      }
      ctx.beginPath();
      pts.forEach((p, i) => (i ? ctx.lineTo(p.px, p.py) : ctx.moveTo(p.px, p.py)));
      ctx.lineWidth = this.series.length === 1 ? 2 : 1.3;
      ctx.strokeStyle = many ? hexA(s.color, 0.78) : s.color;
      ctx.lineJoin = "round"; ctx.lineCap = "round";
      ctx.stroke();
      this.drawn.push({ label: s.label, color: s.color, pts });
    }
  }

  paint() {
    const ctx = this.ctx;
    ctx.setTransform(1, 0, 0, 1, 0, 0);
    ctx.clearRect(0, 0, this.cv.width, this.cv.height);
    ctx.drawImage(this.base, 0, 0);
  }

  onMove(e) {
    if (!this.drawn || !this.drawn.length) return;
    const rect = this.cv.getBoundingClientRect();
    const mx = e.clientX - rect.left, my = e.clientY - rect.top;
    const { l, t } = this.pad;
    if (mx < l || mx > l + this.plotW || my < t || my > t + this.plotH) { this.clearCursor(); return; }

    // nearest drawn point across series
    let best = null;
    for (const d of this.drawn) {
      // binary-ish: pts are column-ordered by px; find closest by px then check py
      let lo = 0, hi = d.pts.length - 1, mid;
      while (lo < hi) { mid = (lo + hi) >> 1; if (d.pts[mid].px < mx) lo = mid + 1; else hi = mid; }
      for (const j of [lo - 1, lo, lo + 1]) {
        const p = d.pts[j]; if (!p) continue;
        const dist = Math.abs(p.px - mx) + Math.abs(p.py - my) * 0.25;
        if (!best || dist < best.dist) best = { dist, p, d };
      }
    }
    this.paint();
    const ctx = this.ctx; ctx.setTransform(this.dpr, 0, 0, this.dpr, 0, 0);
    // crosshair
    ctx.strokeStyle = "rgba(15,23,42,.22)"; ctx.lineWidth = 1; ctx.setLineDash([4, 4]);
    ctx.beginPath(); ctx.moveTo(mx, t); ctx.lineTo(mx, t + this.plotH); ctx.stroke();
    ctx.setLineDash([]);
    if (best) {
      ctx.beginPath(); ctx.arc(best.p.px, best.p.py, 4.5, 0, 7); ctx.fillStyle = best.d.color; ctx.fill();
      ctx.lineWidth = 2; ctx.strokeStyle = "#fff"; ctx.stroke();
      const ro = this.readout;
      ro.classList.add("on");
      ro.innerHTML = `<div class="ro-series"><span class="sw" style="background:${best.d.color}"></span>${esc(best.d.label)}</div>
        <div><span class="muted">x</span> <span class="ro-x">${fmtNum(best.p.x, 6)}</span> ${prettyUnit(this.axis.unit)}</div>
        <div><span class="muted">y</span> <span class="ro-y">${fmtNum(best.p.y, 6)}</span></div>`;
      // keep readout inside the plot. The readout is positioned relative to
      // .plot-wrap, whose padding insets the canvas by (8px left, 6px top),
      // so offset canvas-relative coords by that padding and clamp both edges.
      const padL = 8, padT = 6, roW = 170;
      let left = best.p.px > this.w * 0.6 ? mx - roW : mx + 18;
      left = Math.max(0, Math.min(this.w - roW, left)) + padL;
      ro.style.left = left + "px";
      ro.style.top = Math.max(0, my - 10) + padT + "px";
    }
    ctx.setTransform(1, 0, 0, 1, 0, 0);
  }

  clearCursor() { this.readout.classList.remove("on"); this.paint(); }
}

/* nice axis ticks */
function niceTicks(min, max, count) {
  if (!(max > min)) return [min];
  const span = max - min, step0 = span / count, mag = Math.pow(10, Math.floor(Math.log10(step0)));
  const norm = step0 / mag, step = (norm >= 5 ? 5 : norm >= 2 ? 2 : norm >= 1 ? 1 : 0.5) * mag;
  const start = Math.ceil(min / step) * step, out = [];
  for (let v = start; v <= max + step * 1e-6; v += step) out.push(Math.round(v / step) * step);
  return out;
}

/* colour helpers */
function hexA(c, a) {
  if (c.startsWith("rgb")) return c.replace("rgb(", "rgba(").replace(")", `,${a})`);
  const h = c.replace("#", "");
  const r = parseInt(h.slice(0, 2), 16), g = parseInt(h.slice(2, 4), 16), b = parseInt(h.slice(4, 6), 16);
  return `rgba(${r},${g},${b},${a})`;
}

function fmtBytes(n) {
  if (n < 1024) return `${n} B`;
  if (n < 1024 * 1024) return `${(n / 1024).toFixed(1)} KB`;
  return `${(n / 1024 / 1024).toFixed(2)} MB`;
}
