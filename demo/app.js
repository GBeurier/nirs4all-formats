// nirs4all-formats — in-browser demo.
//
// The Rust reader registry is compiled to WebAssembly (`./pkg/`). This module
// only drives the UI: it reads dropped files into byte buffers, calls the WASM
// `probeBytes` / `openBytes` / `openWithSidecars` entry points, and renders the
// returned `SpectralRecord[]`. No format parsing happens here — that is the
// whole point of the library (parsers live only in Rust).

/* ── WASM access (dual-mode) ───────────────────────────────────────────
   This page runs two ways:
   • Served over http(s): the wasm-pack `--target web` ES module in ./pkg/ is
     imported lazily, and samples are fetched from ./samples/.
   • Opened directly from a file:// path (the standalone single-file build):
     the wasm, the no-modules glue and the samples are all embedded in
     `window.__N4F_EMBED__`, so there is NO module import and NO fetch — both
     of which browsers block on file://.
   `WASM` ends up holding {version, features, probeBytes, openBytes,
   openWithSidecars, sidecarRequirements, defaultSignal} either way. */
let WASM = null;
const EMBED = (typeof window !== "undefined") ? window.__N4F_EMBED__ : null;

function b64ToBytes(b64) {
  const bin = atob(b64);
  const out = new Uint8Array(bin.length);
  for (let i = 0; i < bin.length; i++) out[i] = bin.charCodeAt(i);
  return out;
}

async function initWasm() {
  if (EMBED) {
    // no-modules build: global `wasm_bindgen` init fn; instantiate from the
    // embedded bytes directly (no fetch). Exports hang off the function.
    await wasm_bindgen(b64ToBytes(EMBED.wasm)); // eslint-disable-line no-undef
    WASM = wasm_bindgen; // eslint-disable-line no-undef
  } else {
    const mod = await import("./pkg/nirs4all_formats_wasm.js");
    await mod.default();
    WASM = mod;
  }
}

async function getManifest() {
  if (EMBED) return EMBED.manifest;
  return (await fetch("./samples/manifest.json")).json();
}

async function sampleFile(name) {
  const logicalName = String(name);
  const fileName = fileBaseName(logicalName);
  if (EMBED) {
    const b64 = EMBED.samples[logicalName];
    if (!b64) throw new Error(`unknown sample: ${logicalName}`);
    const file = new File([b64ToBytes(b64)], fileName);
    file.n4fName = logicalName;
    return file;
  }
  const buf = await (await fetch(`./samples/${logicalName}`)).arrayBuffer();
  const file = new File([buf], fileName);
  file.n4fName = logicalName;
  return file;
}

async function sampleFiles(sample) {
  const entry = typeof sample === "string" ? { file: sample } : sample;
  const names = [entry.file, ...(entry.sidecars || [])];
  return Promise.all(names.map(sampleFile));
}

async function getFormats() {
  if (EMBED) return EMBED.formats || null;
  try { return await (await fetch("./formats.json")).json(); }
  catch (_) { return null; }
}

/* ── palette ─────────────────────────────────────────────────────────── */
const PALETTE = ["#0d9488", "#06b6d4", "#4f46e5", "#d97706", "#10b981", "#0891b2", "#7c3aed", "#e11d48"];
const SIG_COLORS = {
  absorbance: "#0d9488", reflectance: "#06b6d4", transmittance: "#0891b2",
  raw_counts: "#d97706", raw: "#d97706", single_beam: "#4f46e5",
  kubelka_munk: "#7c3aed", radiance: "#10b981", interferogram: "#e11d48",
  derivative: "#4338ca", preprocessed: "#0f766e", unknown: "#64748b",
};
const sigColor = (t, i = 0) => SIG_COLORS[t] || PALETTE[i % PALETTE.length];

/* ── tiny helpers ────────────────────────────────────────────────────── */
const $ = (sel, root = document) => root.querySelector(sel);
const el = (tag, cls, html) => { const n = document.createElement(tag); if (cls) n.className = cls; if (html != null) n.innerHTML = html; return n; };
const esc = (s) => String(s).replace(/[&<>"']/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" }[c]));
const setStatus = (m) => { const s = document.getElementById("status"); if (s) s.textContent = m; };
const confRank = { definite: 3, likely: 2, possible: 1, no: 0 };

const UNIT = { "cm-1": "cm⁻¹", um: "µm", nm: "nm", thz: "THz", index: "index", hz: "Hz", ev: "eV", s: "s" };
const prettyUnit = (u) => (u ? (UNIT[String(u).toLowerCase()] || u) : "");
const KIND = { wavelength: "Wavelength", wavenumber: "Wavenumber", frequency: "Frequency", energy: "Energy", time: "Time", index: "Index" };
const titleCase = (s) => String(s || "").replace(/_/g, " ").replace(/\b\w/g, (c) => c.toUpperCase());
const SIG_LABEL = { kubelka_munk: "Kubelka–Munk", raw_counts: "Raw counts", single_beam: "Single-beam", raw_dn: "Raw DN" };
const sigLabel = (t) => SIG_LABEL[t] || titleCase(t);
const REVERSED_KIND = new Set(["wavenumber", "frequency", "energy"]);

function fmtNum(v, sig = 4) {
  if (!Number.isFinite(v)) return "—";
  const a = Math.abs(v);
  if (a !== 0 && (a < 1e-3 || a >= 1e6)) return v.toExponential(2);
  let s = Number(v.toPrecision(sig)).toString();
  return s;
}
const fmtInt = (n) => n.toLocaleString("en-US");

async function copy(text, btn) {
  try {
    await navigator.clipboard.writeText(text);
    if (btn) { const o = btn.innerHTML; btn.innerHTML = "✓"; setTimeout(() => (btn.innerHTML = o), 1100); }
  } catch (_) { /* clipboard may be blocked on file:// */ }
}

/* ── boot ────────────────────────────────────────────────────────────── */
const drop = $("#drop"), fileInput = $("#file"), results = $("#results");

// `run()` awaits this so a file dropped before the (multi-MB) wasm finishes
// loading is still decoded once it's ready — instead of being dropped silently.
let wasmReady = null;

(function boot() {
  // Arm the dropzone and the page-wide drag guards FIRST — synchronously, before
  // the wasm load — so a drop is never missed and (critically on file://) never
  // navigates the browser away to the dropped file.
  wireDropzone();
  initDropWave();
  loadSamples();
  renderFormats();
  initCodeTabs();
  wireMenusGlobally();

  wasmReady = initWasm();
  wasmReady.then(() => {
    try { $("#stat-version").textContent = WASM.version(); } catch (_) {}
    try { const f = WASM.features(); $("#stat-hdf5").style.display = f && f.hdf5 ? "" : "none"; } catch (_) {}
    maybeAutoLoad();
  }).catch((e) => {
    results.classList.add("show");
    results.replaceChildren(statusError("WebAssembly failed to load", String(e),
      EMBED ? "" : "Open <code>demo/nirs4all-formats-demo.html</code> instead: it embeds the WASM and samples, so no server is needed."));
  });
})();

// Deep link: `…/#sample=PE1800.DX` auto-loads a bundled sample on open,
// so a particular decode can be linked or embedded directly.
async function maybeAutoLoad() {
  const m = /(?:^|[#&])sample=([^&]+)/.exec(location.hash);
  if (!m) return;
  const file = decodeURIComponent(m[1]);
  try {
    const man = await getManifest();
    const sample = man.samples.find((s) => s.file === file) || { file };
    run(await sampleFiles(sample));
  } catch (_) {
    try { run([await sampleFile(file)]); } catch (_) { /* unknown sample name — ignore */ }
  }
}

/* ── dropzone wiring ─────────────────────────────────────────────────── */
function wireDropzone() {
  $("#pick").addEventListener("click", (e) => { e.stopPropagation(); fileInput.click(); });
  drop.addEventListener("click", () => fileInput.click());
  drop.addEventListener("keydown", (e) => { if (e.key === "Enter" || e.key === " ") { e.preventDefault(); fileInput.click(); } });
  fileInput.addEventListener("change", () => { if (fileInput.files.length) run([...fileInput.files]); });

  const hasFiles = (e) => {
    const t = e.dataTransfer && e.dataTransfer.types;
    return !!t && Array.prototype.indexOf.call(t, "Files") !== -1;
  };

  // Drop ANYWHERE on the page. The whole window is the drop target (a veil
  // shows while dragging), so the user never has to aim at the small zone — and
  // because these guards are armed at boot (before the wasm finishes loading),
  // a dropped file is never missed nor allowed to navigate the page away.
  let depth = 0;
  window.addEventListener("dragenter", (e) => { if (!hasFiles(e)) return; e.preventDefault(); if (depth++ === 0) document.body.classList.add("dragging"); });
  window.addEventListener("dragover", (e) => { if (hasFiles(e)) e.preventDefault(); });
  window.addEventListener("dragleave", (e) => { if (!hasFiles(e)) return; if (--depth <= 0) { depth = 0; document.body.classList.remove("dragging"); } });
  window.addEventListener("drop", (e) => {
    if (!hasFiles(e)) return;
    e.preventDefault();
    depth = 0; document.body.classList.remove("dragging");
    const fs = [...(e.dataTransfer.files || [])];
    if (fs.length) run(fs);
  });

  // extra highlight on the zone itself when the cursor is over it
  drop.addEventListener("dragenter", () => drop.classList.add("drag"));
  drop.addEventListener("dragover", () => drop.classList.add("drag"));
  drop.addEventListener("dragleave", (e) => { if (!drop.contains(e.relatedTarget)) drop.classList.remove("drag"); });
  drop.addEventListener("drop", () => drop.classList.remove("drag"));
}

/* ── drop-zone spectral wave ──────────────────────────────────────────
   Ported from the nirs4all.org hero animation (overlapping Math.sin spectral
   curves with short-lived dots that ride them and dotted cross-wave
   connectors), scaled down to the drop-zone band and the demo's teal/cyan
   palette. Pure DOM/SVG — runs in both the served and standalone builds. */
function initDropWave() {
  const svg = document.querySelector(".drop-wave");
  const dotsGroup = document.getElementById("dw-dots");
  const lines = [0, 1, 2].map((i) => document.getElementById("dw-line" + i));
  const areas = [0, 1, 2].map((i) => document.getElementById("dw-area" + i));
  if (!svg || !dotsGroup || !lines[0]) return;

  const W = 600, H = 160, STEP = 4;
  const waves = [
    { baseY: 100, amp: 34, freq: 0.0125, phase: 0,   speed: 0.00034, color: "#0f766e", dotColor: "rgba(15,118,110,0.95)" },
    { baseY: 116, amp: 26, freq: 0.0108, phase: 2.1, speed: 0.00027, color: "#0891b2", dotColor: "rgba(8,145,178,0.85)" },
    { baseY: 86,  amp: 20, freq: 0.0150, phase: 4.2, speed: 0.00021, color: "#059669", dotColor: "rgba(5,150,105,0.75)" },
  ];

  const getY = (wave, x, now) =>
    wave.baseY
    + Math.sin(x * wave.freq + wave.phase + now * wave.speed) * wave.amp
    + Math.sin(x * wave.freq * 1.7 + wave.phase * 0.6 + now * wave.speed * 0.7) * wave.amp * 0.2;

  const drawCurves = (now) => {
    waves.forEach((wave, i) => {
      let d = "";
      for (let x = 0; x <= W; x += STEP) d += (x === 0 ? "M" : "L") + x.toFixed(1) + "," + getY(wave, x, now).toFixed(1);
      lines[i].setAttribute("d", d);
      areas[i].setAttribute("d", d + " L" + W + "," + H + " L0," + H + " Z");
    });
  };

  // Respect reduced-motion: render one static frame, no loop, no dots.
  if (window.matchMedia && window.matchMedia("(prefers-reduced-motion: reduce)").matches) {
    drawCurves(0);
    return;
  }

  // Dots ride the curves; ellipses counter preserveAspectRatio="none" scaling.
  const MAX_DOTS = 9, DOT_SPAWN_INTERVAL = 360, MAX_CONN_DX = 95;
  const dots = [];
  let lastSpawn = 0, invSx = 1, invSy = 1;
  const updateScale = () => {
    const r = svg.getBoundingClientRect();
    if (r.width > 0 && r.height > 0) { invSx = W / r.width; invSy = H / r.height; }
  };
  updateScale();
  window.addEventListener("resize", updateScale);

  const spawnDot = (now) => {
    if (dots.length >= MAX_DOTS) return;
    const waveIdx = Math.floor(Math.random() * waves.length);
    const wave = waves[waveIdx];
    const x = 30 + Math.random() * (W - 60);
    const el = document.createElementNS("http://www.w3.org/2000/svg", "ellipse");
    el.setAttribute("cx", x.toFixed(1));
    el.setAttribute("cy", getY(wave, x, now).toFixed(1));
    el.setAttribute("rx", (2.6 * invSx).toFixed(2));
    el.setAttribute("ry", (2.6 * invSy).toFixed(2));
    el.setAttribute("fill", wave.dotColor);
    el.setAttribute("opacity", "0");
    el.classList.add("wave-dot");
    el.style.color = wave.color;
    dotsGroup.appendChild(el);
    dots.push({ el, waveIdx, x, born: now, lifetime: 2200 + Math.random() * 800, connectors: [] });
  };

  // Connectors link dots living on DIFFERENT waves within a proximity window,
  // so the dotted traces read as cross-spectral correlations.
  const updateConnectors = (now) => {
    dots.forEach((d) => { d.connectors.forEach((c) => c.remove()); d.connectors = []; });
    const pos = dots.map((d) => ({ d, op: parseFloat(d.el.getAttribute("opacity") || "0"), y: getY(waves[d.waveIdx], d.x, now) }));
    const seen = new Set();
    for (let i = 0; i < pos.length; i++) {
      const a = pos[i];
      if (a.op < 0.18) continue;
      let best = null;
      for (let j = 0; j < pos.length; j++) {
        if (i === j) continue;
        const b = pos[j];
        if (b.d.waveIdx === a.d.waveIdx || b.op < 0.18) continue;
        const dx = Math.abs(a.d.x - b.d.x);
        if (dx > MAX_CONN_DX) continue;
        if (!best || dx < best.dx) best = { b, j, dx };
      }
      if (!best) continue;
      const key = i < best.j ? i + ":" + best.j : best.j + ":" + i;
      if (seen.has(key)) continue;
      seen.add(key);
      const b = best.b;
      const op = Math.min(a.op, b.op) * 0.55 * (0.35 + 0.65 * (1 - best.dx / MAX_CONN_DX));
      if (op < 0.03) continue;
      const line = document.createElementNS("http://www.w3.org/2000/svg", "path");
      line.setAttribute("d", "M" + a.d.x.toFixed(1) + "," + a.y.toFixed(1) + " L" + b.d.x.toFixed(1) + "," + b.y.toFixed(1));
      line.setAttribute("stroke", waves[a.d.waveIdx].color);
      line.setAttribute("stroke-width", "0.75");
      line.setAttribute("opacity", op.toFixed(3));
      line.classList.add("wave-connector");
      dotsGroup.insertBefore(line, dotsGroup.firstChild);
      a.d.connectors.push(line);
    }
  };

  const updateDots = (now) => {
    for (let i = dots.length - 1; i >= 0; i--) {
      const dot = dots[i];
      const progress = (now - dot.born) / dot.lifetime;
      if (progress >= 1) { dot.el.remove(); dot.connectors.forEach((c) => c.remove()); dots.splice(i, 1); continue; }
      dot.el.setAttribute("cy", getY(waves[dot.waveIdx], dot.x, now).toFixed(1));
      let op;
      if (progress < 0.15) op = progress / 0.15;
      else if (progress < 0.7) op = 1;
      else op = 1 - (progress - 0.7) / 0.3;
      dot.el.setAttribute("opacity", (op * 0.9).toFixed(3));
      const r = 2.1 + op * 1.3;
      dot.el.setAttribute("rx", (r * invSx).toFixed(2));
      dot.el.setAttribute("ry", (r * invSy).toFixed(2));
    }
  };

  let frameId = 0;
  const animate = (now) => {
    drawCurves(now);
    if (now - lastSpawn > DOT_SPAWN_INTERVAL) { spawnDot(now); lastSpawn = now; }
    updateDots(now);
    updateConnectors(now);
    frameId = requestAnimationFrame(animate);
  };
  frameId = requestAnimationFrame(animate);
  window.addEventListener("pagehide", () => cancelAnimationFrame(frameId), { once: true });
}

async function loadSamples() {
  const host = $("#samples");
  try {
    const man = await getManifest();
    for (const s of man.samples) {
      const chip = el("button", `s-chip acc-${s.accent || "teal"}`);
      chip.type = "button";
      chip.innerHTML = `<span class="dot"></span>${esc(s.label)}`;
      chip.title = `${s.format} — ${s.blurb}`;
      chip.addEventListener("click", async (e) => {
        e.stopPropagation();
        try {
          run(await sampleFiles(s));
        } catch (err) {
          showResult(statusError("Could not load sample", String(err)));
        }
      });
      host.appendChild(chip);
    }
  } catch (_) {
    host.innerHTML = `<span class="leg-note">Bundled samples unavailable here. Open the standalone HTML to use them without a server.</span>`;
  }
}

/* ── formats coverage table ──────────────────────────────────────────── */
const FMT_META = {
  supported: { label: "Supported", cls: "st-supported", dot: "var(--green)",  desc: "Main documented profiles are qualified." },
  targeted:  { label: "Scoped",    cls: "st-targeted",  dot: "var(--cyan)",   desc: "Supported for this format's common variants; rarer or exotic files of it may not decode." },
  partial:   { label: "Partial",   cls: "st-partial",   dot: "var(--amber)",  desc: "Partly supported: the file opens, but some variants or columns aren't decoded yet." },
  adjacent:  { label: "Adjacent",  cls: "st-adjacent",  dot: "var(--indigo)", desc: "A neighboring format with documented decoding or deliberate refusal." },
  sourcing:  { label: "Sourcing",  cls: "st-sourcing",  dot: "var(--text-3)", desc: "Not supported yet: building the reader needs real sample files or the format spec." },
  outscope:  { label: "Out of scope", cls: "st-outscope", dot: "#cbd5e1",     desc: "Intentionally not supported: outside what this library aims to read." },
};
const FMT_ORDER = ["supported", "targeted", "partial", "adjacent", "sourcing", "outscope"];
let FORMATS = null;
const fmtFilter = { q: "", status: new Set() };
// Column sort: null keeps the matrix order; dir 1 ascending, -1 descending.
const fmtSort = { key: null, dir: 1 };
const fmtCoverage = (f) => {
  const total = f.variants || (f.ok + f.partial + f.planned + f.blocked) || 1;
  return f.ok / total;
};
const FMT_SORTS = {
  name: (a, b) => a.name.localeCompare(b.name, "en", { sensitivity: "base" }),
  coverage: (a, b) => fmtCoverage(a) - fmtCoverage(b) || a.ok - b.ok,
  status: (a, b) => FMT_ORDER.indexOf(a.status) - FMT_ORDER.indexOf(b.status),
};
const SORT_LABEL = { name: "format name", coverage: "coverage", status: "status" };

function wireFormatSort() {
  document.querySelectorAll(".fmt-sort").forEach((button) => button.addEventListener("click", () => {
    const key = button.dataset.sort;
    fmtSort.dir = fmtSort.key === key ? -fmtSort.dir : 1;
    fmtSort.key = key;
    document.querySelectorAll(".fmt-table th[aria-sort]").forEach((th) => {
      const own = th.querySelector(".fmt-sort").dataset.sort === key;
      th.setAttribute("aria-sort", own ? (fmtSort.dir === 1 ? "ascending" : "descending") : "none");
      th.querySelector(".arr").textContent = own ? (fmtSort.dir === 1 ? "↑" : "↓") : "↕";
    });
    drawFormatRows();
    setStatus(`Formats sorted by ${SORT_LABEL[key]}, ${fmtSort.dir === 1 ? "ascending" : "descending"}.`);
  }));
}

async function renderFormats() {
  const section = $("#formats");
  const data = await getFormats();
  if (!data || !Array.isArray(data.formats) || !data.formats.length) { if (section) section.style.display = "none"; return; }
  FORMATS = data.formats;
  const s = data.summary || {};

  const stats = [
    { n: s.families ?? FORMATS.length, l: "format families", a: "var(--teal)" },
    { n: s.validated_variants ?? "—", l: "validated variants", c: "c-ok", a: "var(--teal-d)" },
    { n: s.supported ?? "—", l: "supported families", c: "c-ok", a: "var(--teal-d)" },
    { n: s.partial_variants ?? "—", l: "partial variants", c: "c-part", a: "var(--amber)" },
    { n: s.sourcing ?? 0, l: "need samples", c: "c-src", a: "var(--text-3)" },
  ];
  $("#fmt-stats").innerHTML = stats.map((x) => `<div class="fmt-stat" style="--accent:${x.a}"><div class="n ${x.c || ""}">${esc(x.n)}</div><div class="l">${esc(x.l)}</div></div>`).join("");

  const counts = {};
  for (const f of FORMATS) counts[f.status] = (counts[f.status] || 0) + 1;
  const legend = $("#fmt-legend");
  legend.innerHTML = FMT_ORDER.filter((k) => counts[k]).map((k) =>
    `<button class="fmt-fl" type="button" data-st="${k}" title="${esc(FMT_META[k].desc + " · click to filter")}"><span class="d" style="background:${FMT_META[k].dot}"></span>${esc(FMT_META[k].label)} <span style="color:var(--text-3)">${counts[k]}</span></button>`).join("");
  legend.querySelectorAll(".fmt-fl").forEach((b) => b.addEventListener("click", () => {
    const st = b.dataset.st;
    if (fmtFilter.status.has(st)) fmtFilter.status.delete(st); else fmtFilter.status.add(st);
    drawFormatRows();
  }));
  $("#fmt-search").addEventListener("input", (e) => { fmtFilter.q = e.target.value.toLowerCase().trim(); drawFormatRows(); });
  wireFormatSort();
  drawFormatRows();
}

function drawFormatRows() {
  const body = $("#fmt-body"); if (!body) return;
  const { q, status } = fmtFilter;
  $("#fmt-legend").querySelectorAll(".fmt-fl").forEach((b) => b.classList.toggle("off", status.size > 0 && !status.has(b.dataset.st)));
  const rows = FORMATS.filter((f) => {
    if (status.size && !status.has(f.status)) return false;
    if (!q) return true;
    return `${f.name} ${f.vendor} ${f.ext} ${FMT_META[f.status].label}`.toLowerCase().includes(q);
  });
  if (fmtSort.key) {
    const compare = FMT_SORTS[fmtSort.key];
    // Stable: equal rows keep the matrix order.
    rows.sort((a, b) => fmtSort.dir * compare(a, b) || FORMATS.indexOf(a) - FORMATS.indexOf(b));
  }
  body.innerHTML = rows.length
    ? rows.map(formatRow).join("")
    : `<tr><td colspan="4" class="fmt-empty">No format matches “${esc(q)}”.</td></tr>`;
  $("#fmt-foot").textContent = `Showing ${rows.length} of ${FORMATS.length} families · generated from the supported-format catalogue`;
}

function formatRow(f) {
  const m = FMT_META[f.status] || FMT_META.sourcing;
  const total = f.variants || (f.ok + f.partial + f.planned + f.blocked) || 1;
  // Bar shows what works: validated (teal) + partial (amber); everything else
  // (planned/blocked) is left as the empty track so a 0-validated row reads as
  // "nothing yet" instead of an arbitrary mix of colours.
  const rest = Math.max(0, total - f.ok - f.partial);
  const seg = (n, col) => (n > 0 ? `<span style="flex:${n};background:${col}"></span>` : "");
  const covTip = `${f.ok} of ${total} variants validated`
    + (f.partial ? ` · ${f.partial} partial` : "")
    + (rest ? ` · ${rest} not yet` : "");
  const parts = f.ext.split(",").map((e) => e.trim()).filter(Boolean);
  const exts = parts.slice(0, 5).map((e) => `<code>${esc(e)}</code>`).join("") + (parts.length > 5 ? `<code>+${parts.length - 5}</code>` : "");
  return `<tr style="--rc:${m.dot}">
    <td><div class="f-name">${esc(f.name)}${f.access === "rust" ? " · Rust API only" : ""}</div><div class="f-vendor">${esc(f.vendor)}</div></td>
    <td><div class="f-ext">${exts}</div></td>
    <td><div class="cov" title="${esc(covTip)}">
      <div class="cov-bar" aria-hidden="true">${seg(f.ok, "var(--teal)")}${seg(f.partial, "var(--amber)")}${seg(rest, "transparent")}</div>
      <span class="cov-num" aria-hidden="true"><b>${f.ok}</b>/${total}</span>
      <span class="sr-only">${esc(covTip)}</span></div></td>
    <td><span class="st ${m.cls}" title="${esc(m.desc)}"><span class="d"></span>${esc(m.label)}</span></td>
  </tr>`;
}

/* ── library code tabs ───────────────────────────────────────────────── */
function initCodeTabs() {
  const tabs = [...document.querySelectorAll(".code-tab")];
  const select = (tab, focus) => {
    for (const other of tabs) {
      const on = other === tab;
      other.setAttribute("aria-selected", String(on));
      other.tabIndex = on ? 0 : -1;
      document.getElementById(other.getAttribute("aria-controls")).hidden = !on;
    }
    if (focus) tab.focus();
  };
  tabs.forEach((tab, index) => {
    tab.addEventListener("click", () => select(tab, false));
    tab.addEventListener("keydown", (event) => {
      const next = { ArrowRight: index + 1, ArrowLeft: index - 1, Home: 0, End: tabs.length - 1 }[event.key];
      if (next === undefined) return;
      event.preventDefault();
      select(tabs[(next + tabs.length) % tabs.length], true);
    });
  });
  document.querySelectorAll(".code-block pre[data-lang]").forEach(highlightCode);
  document.querySelectorAll(".code-block .copy-btn").forEach((button) => {
    button.addEventListener("click", () => copy(button.parentElement.querySelector("code").textContent, button));
  });
  document.querySelectorAll(".code-install .ci-copy").forEach((button) => {
    button.addEventListener("click", () => copy(button.parentElement.querySelector("code").textContent, button));
  });
}

function highlightCode(pre) {
  const marker = ["rust", "js", "c", "java", "csharp"].includes(pre.dataset.lang) ? "//" : "#";
  const code = pre.querySelector("code");
  code.innerHTML = code.textContent.split("\n").map((line) => {
    let out = "", quoted = false;
    for (let i = 0; i < line.length; i++) {
      if (!quoted && line.startsWith(marker, i)) return `${out}<span class="c">${esc(line.slice(i))}</span>`;
      if (line[i] === '"') { out += quoted ? '"</span>' : '<span class="s">"'; quoted = !quoted; continue; }
      out += esc(line[i]);
    }
    return quoted ? `${out}</span>` : out;
  }).join("\n");
}

/* ── decode pipeline ─────────────────────────────────────────────────── */
async function run(files) {
  drop.classList.add("busy");
  const names = files.map((f) => f.name).join(", ");
  setStatus(`Decoding ${names}…`);
  showResult(statusLoading(names));
  // let the spinner paint before the (synchronous) WASM decode (with a timeout
  // fallback so it never hangs if rAF doesn't fire, e.g. a backgrounded tab)
  await new Promise((r) => { requestAnimationFrame(() => requestAnimationFrame(r)); setTimeout(r, 80); });

  try {
    // a file may be dropped before the wasm module has finished loading
    await wasmReady;
    const bufs = await Promise.all(files.map(async (f) => ({ name: fileLogicalName(f), bytes: new Uint8Array(await f.arrayBuffer()), size: f.size })));

    // Partition the dropped files into datasets: sidecar sets (ENVI .img+.hdr,
    // FGI .xml+.h5, …) are grouped; everything else is an independent dataset.
    const groups = groupFiles(bufs);
    const datasets = groups.map((g) => {
      const size = g.reduce((a, b) => a + (b.size || b.bytes.length), 0);
      try {
        const { probes, records, primaryName } = decodeGroup(g);
        return { ok: true, name: primaryName, size, probes, records, fileCount: g.length };
      } catch (e) {
        return { ok: false, name: g[0].name, size, error: String(e?.message || e), code: e?.code, fileCount: g.length };
      }
    });
    renderDatasets(datasets);
  } catch (e) {
    const msg = String(e?.message || e);
    showResult(statusError("Could not decode", msg.length ? msg : "No registered reader recognised this file.", hintFor(e?.code)));
  } finally {
    drop.classList.remove("busy");
  }
}

function hintFor(code) {
  if (code === "unsupported_sidecar") return "Select the primary file and its companion files together.";
  if (code === "unsupported_format") return 'See the <a href="#formats">format catalogue</a> for supported variants.';
  return "";
}

/* ── status cards ────────────────────────────────────────────────────── */
function showResult(node) {
  unmountAll();
  results.innerHTML = "";
  results.appendChild(node);
  results.classList.add("show");
  results.scrollIntoView({ behavior: "smooth", block: "start" });
}
function statusLoading(name) {
  const c = el("div", "status-card");
  c.innerHTML = `<div class="spinner"></div><h3>Decoding…</h3><p>${esc(name)}</p>`;
  return c;
}
function statusError(title, detail, hint) {
  setStatus(title);
  const c = el("div", "status-card");
  c.innerHTML = `<div class="err-ico"><svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M10.3 3.9 1.8 18a2 2 0 0 0 1.7 3h17a2 2 0 0 0 1.7-3L13.7 3.9a2 2 0 0 0-3.4 0z"/><path d="M12 9v4m0 4h.01"/></svg></div>
    <h3>${esc(title)}</h3><p>${hint || ""}</p>${detail ? `<div class="detail">${esc(detail)}</div>` : ""}
    <div style="margin-top:16px"><button class="btn-reset" id="err-reset"><svg viewBox="0 0 24 24" width="14" height="14" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M3 12a9 9 0 1 0 3-6.7L3 8"/><path d="M3 3v5h5"/></svg> Try another file</button></div>`;
  setTimeout(() => $("#err-reset", c)?.addEventListener("click", () => fileInput.click()), 0);
  return c;
}

/* ── main render ─────────────────────────────────────────────────────── */
const state = { records: [], fileName: "", signalNames: [], active: null, view: "signal", mounts: [], legacy: [] };

function mountChart(method, host, props) {
  // Match the SVG coordinate system to its container so axis labels stay legible on phones.
  const size = (width) => ({ ...props, width, height: width < 500 ? 260 : 340 });
  let width = host.clientWidth;
  const chart = window.Nirs4allUIBrowser[method](host, size(width));
  const observer = new ResizeObserver(([entry]) => {
    const next = Math.round(entry.contentRect.width);
    if (next > 0 && next !== width) {
      width = next;
      chart.update(size(width));
    }
  });
  observer.observe(host);
  state.mounts.push({ unmount() { observer.disconnect(); chart.unmount(); } });
}
function unmountAll() {
  for (const h of state.mounts.splice(0)) {
    try { h.unmount(); } catch (e) { console.error(e); }
  }
  for (const p of state.legacy.splice(0)) p.destroy();
}

let DATASETS = [], dsActive = 0;

function renderDatasets(datasets) {
  DATASETS = datasets;
  dsActive = Math.max(0, datasets.findIndex((d) => d.ok));
  unmountAll();
  results.innerHTML = "";
  results.classList.add("show");

  if (datasets.length === 1) {
    const ds = datasets[0];
    if (ds.ok) {
      results.appendChild(buildResult(ds, true));
      $("#reset").addEventListener("click", resetView);
      activateResult();
      setStatus(datasetSummary(ds));
      $("#result-heading")?.focus({ preventScroll: true });
    } else {
      results.appendChild(statusError("Could not decode this file", ds.error, hintFor(ds.code)));
    }
    results.scrollIntoView({ behavior: "smooth", block: "start" });
    return;
  }

  // multiple datasets → one tab each
  const okCount = datasets.filter((d) => d.ok).length;
  const bar = el("div", "ds-tabbar");
  bar.innerHTML = `<div class="ds-tabs" id="ds-tabs" role="tablist"></div>
    <button class="btn-reset" id="reset"><svg viewBox="0 0 24 24" width="14" height="14" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M3 12a9 9 0 1 0 3-6.7L3 8"/><path d="M3 3v5h5"/></svg> Clear</button>`;
  results.appendChild(bar);
  const content = el("div"); content.id = "ds-content"; results.appendChild(content);

  const tabsEl = $("#ds-tabs");
  datasets.forEach((ds, i) => {
    const fmt = ds.ok ? (ds.records[0].provenance?.format || "") : "error";
    const t = el("button", "ds-tab" + (i === dsActive ? " active" : ""));
    t.dataset.i = i; t.setAttribute("role", "tab");
    t.innerHTML = `<span class="ds-dot ${ds.ok ? "ok" : "err"}"></span><span class="ds-name">${esc(ds.name)}</span><span class="ds-fmt">${esc(fmt)}</span>`;
    t.addEventListener("click", () => showDataset(i));
    tabsEl.appendChild(t);
  });
  $("#reset").addEventListener("click", resetView);
  showDataset(dsActive);
  setStatus(`Decoded ${datasets.length} datasets (${okCount} ok) from ${datasets.length} file group${datasets.length > 1 ? "s" : ""}.`);
  results.scrollIntoView({ behavior: "smooth", block: "start" });
}

function showDataset(i) {
  dsActive = i;
  document.querySelectorAll(".ds-tab").forEach((t) => t.classList.toggle("active", +t.dataset.i === i));
  const content = $("#ds-content"); if (!content) return;
  unmountAll();
  content.innerHTML = "";
  const ds = DATASETS[i];
  if (ds.ok) { content.appendChild(buildResult(ds, false)); activateResult(); }
  else content.appendChild(statusError(`Could not decode ${ds.name}`, ds.error, hintFor(ds.code)));
}

const datasetSummary = (ds) => {
  const fmt = ds.records[0].provenance?.format || "unknown";
  const nSig = state.signalNames.length;
  return `Decoded ${ds.name}: ${fmt}, ${ds.records.length} record${ds.records.length > 1 ? "s" : ""}, ${nSig} channel${nSig > 1 ? "s" : ""}.`;
};

// Only the active file has a mounted workspace.
const ICON_DOWNLOAD = `<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M21 15v4a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2v-4"/><path d="M7 10l5 5 5-5"/><path d="M12 15V3"/></svg>`;
const ICON_CARET = `<svg class="caret" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="m6 9 6 6 6-6"/></svg>`;

function buildResult(ds, withReset) {
  const { records, name: fileName, probes, size, fileCount } = ds;
  const names = [];
  for (const r of records) for (const k of Object.keys(r.signals || {})) if (!names.includes(k)) names.push(k);
  state.records = records; state.fileName = fileName; state.signalNames = names; state.active = WASM.defaultSignal(records) || null; state.view = "signal";
  const prov = records[0].provenance || {};

  const wrap = el("div");
  const head = el("div", "results-head");
  head.innerHTML = `
    <div class="file-id">
      <div class="file-ico"><svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round"><path d="M14 2H6a2 2 0 0 0-2 2v16a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V8z"/><path d="M14 2v6h6"/><path d="M8 13h8M8 17h5"/></svg></div>
      <div><div class="file-name" id="result-heading" tabindex="-1">${esc(fileName)}</div>
      <div class="file-sub">${fmtBytes(size)}${fileCount > 1 ? ` · ${fileCount} files (with sidecars)` : ""} · decoded locally</div></div>
    </div>
    <div class="results-actions">
      <div class="menu-wrap">
        <button class="btn-primary" id="export-btn" type="button" aria-haspopup="menu" aria-expanded="false" aria-controls="export-menu">${ICON_DOWNLOAD} Export ${ICON_CARET}</button>
        <div class="menu-pop" id="export-menu" role="menu" aria-labelledby="export-btn" hidden></div>
      </div>
      ${withReset ? `<button class="btn-reset" id="reset"><svg viewBox="0 0 24 24" width="14" height="14" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M3 12a9 9 0 1 0 3-6.7L3 8"/><path d="M3 3v5h5"/></svg> Clear</button>` : ""}
    </div>`;
  wrap.appendChild(head);
  conv = newConversion(records, names);
  wireExportMenu(head);

  const grid = el("section", "file-properties");
  grid.setAttribute("aria-label", "File properties");
  const provenance = renderProvenancePanel(prov, records[0].quality_flags || []);
  if (probes.length) {
    const details = el("details", "file-details");
    details.append(el("summary", null, "Format detection"), renderDetect(probes, prov));
    $(".panel-body", provenance).appendChild(details);
  }
  grid.append(renderSignalsPanel(), provenance);
  wrap.append(grid, renderPlotPanel(), renderMetaPanel(records));
  return wrap;
}

/* ── menus: one open at a time, keyboard and outside-click aware ───────── */
function openMenu(button, pop) {
  closeMenus();
  pop.hidden = false;
  button.setAttribute("aria-expanded", "true");
  pop.querySelector("[role=menuitem]")?.focus();
}
function closeMenus(returnFocus) {
  document.querySelectorAll(".menu-pop:not([hidden])").forEach((pop) => {
    pop.hidden = true;
    const button = document.querySelector(`[aria-controls="${pop.id}"]`);
    button?.setAttribute("aria-expanded", "false");
    if (returnFocus) button?.focus();
  });
}
function wireMenusGlobally() {
  document.addEventListener("click", (e) => {
    if (!e.target.closest(".menu-wrap")) closeMenus(false);
  });
}
// Disclosure button + role=menu list: Enter/Space/↓ open, ↑/↓/Home/End move, Esc/Tab close.
function wireMenu(button, pop, onPick) {
  const items = () => [...pop.querySelectorAll("[role=menuitem]")];
  button.addEventListener("click", (e) => {
    e.stopPropagation();
    if (pop.hidden) openMenu(button, pop); else closeMenus(true);
  });
  button.addEventListener("keydown", (e) => {
    if (e.key === "ArrowDown" && pop.hidden) { e.preventDefault(); openMenu(button, pop); }
  });
  pop.addEventListener("keydown", (e) => {
    const list = items(), at = list.indexOf(document.activeElement);
    const move = { ArrowDown: at + 1, ArrowUp: at - 1, Home: 0, End: list.length - 1 }[e.key];
    if (move !== undefined) { e.preventDefault(); list[(move + list.length) % list.length].focus(); }
    else if (e.key === "Escape") { e.preventDefault(); closeMenus(true); }
    else if (e.key === "Tab") closeMenus(false);
  });
  pop.addEventListener("click", (e) => {
    const item = e.target.closest("[role=menuitem]");
    if (!item) return;
    closeMenus(true);
    onPick(item.dataset.target);
  });
}

/* detection bar */
function renderDetect(probes, prov) {
  const top = probes[0];
  const fmt = (top && top.format) || prov.format || "unknown";
  const conf = (top && top.confidence) || "likely";
  const reader = (prov.reader || (top && top.reader) || "").replace(/^nirs4all_formats::readers::/, "");
  const node = el("div", "detect");
  node.innerHTML = `
    <div class="lead-fmt">
      <span class="conf conf-${conf}"><span class="d"></span>${esc(conf)}</span>
      <div>
        <div class="fmt-name">${esc(fmt)}</div>
        <div class="fmt-reader">reader · ${esc(reader || "—")}${prov.reader_version ? " v" + esc(prov.reader_version) : ""}</div>
      </div>
    </div>`;
  if (probes.length > 1) {
    const btn = el("button", "alt-toggle", `${probes.length - 1} other candidate${probes.length > 2 ? "s" : ""} <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.4" stroke-linecap="round" stroke-linejoin="round"><path d="m6 9 6 6 6-6"/></svg>`);
    const list = el("div", "alt-list");
    probes.forEach((p, i) => {
      const row = el("div", "alt-row");
      row.innerHTML = `<span class="conf conf-${p.confidence}" style="min-width:84px"><span class="d"></span>${esc(p.confidence)}</span><span class="a-fmt">${esc(p.format)}</span><span class="a-reason">${esc(p.reason || "")}</span>`;
      list.appendChild(row);
    });
    btn.addEventListener("click", () => { btn.classList.toggle("open"); list.classList.toggle("open"); });
    node.appendChild(btn);
    node.appendChild(list);
  }
  return node;
}

function renderPlotPanel() {
  const p = el("div", "panel plot-panel");
  p.innerHTML = `
    <div class="panel-head">
      <span class="ph-ico"><svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M3 3v18h18"/><path d="M4 15c3-1 4-9 7-9s3 7 5 7 2-4 4-5"/></svg></span>
      <h3>Spectra</h3>
      <div class="view-tools">
        <div class="seg hidden" id="view-switch" role="group" aria-label="Show the original spectra, the converted spectra or both">
          <button type="button" data-view="before" aria-pressed="false">Original</button><button type="button" data-view="after" aria-pressed="false">Converted</button><button type="button" data-view="both" aria-pressed="false">Both</button>
        </div>
        <button class="btn-export" id="spectra-export" type="button" aria-haspopup="dialog">${ICON_DOWNLOAD} Export spectra</button>
      </div>
    </div>
    <div id="convert-host"></div><div id="plot-groups"></div>`;
  p.querySelectorAll("#view-switch button").forEach((b) => b.addEventListener("click", () => setView(b.dataset.view)));
  $("#spectra-export", p).disabled = !state.signalNames.length;
  $("#spectra-export", p).addEventListener("click", spectraDialog);
  return p;
}

function setView(mode) {
  const r = conv.result;
  if (!r) return;
  if (mode === "before") selectSignal(r.source);
  else if (mode === "after") selectSignal(r.name);
  else drawCompare();
}

function syncViewSwitch() {
  const r = conv.result, host = $("#view-switch");
  if (!host) return;
  host.classList.toggle("hidden", !r);
  if (!r) return;
  const mode = state.view === "both" ? "both" : state.active === r.source ? "before" : state.active === r.name ? "after" : null;
  host.querySelectorAll("button").forEach((b) => b.setAttribute("aria-pressed", String(b.dataset.view === mode)));
}

/* signals table */
function renderSignalsPanel() {
  const p = el("div", "panel"); p.id = "signals-panel";
  p.innerHTML = `<div class="panel-head"><span class="ph-ico"><svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M4 4v16M4 20h16"/><path d="M7 14l3-4 3 3 4-6"/></svg></span><h3>Signal channels</h3><span class="ph-meta">${fmtInt(state.records.length)} record${state.records.length === 1 ? "" : "s"}</span></div>`;
  const body = el("div", "panel-body");
  const r0 = state.records[0];
  const channels = el("ul", "channel-list");
  const details = el("details", "file-details");
  details.appendChild(el("summary", null, "Channel details"));
  const tbl = el("table", "sig-table");
  tbl.innerHTML = `<thead><tr><th>Name</th><th>Role</th><th>Type</th><th>Dims · shape</th><th>Axis</th></tr></thead>`;
  const tb = el("tbody");
  state.signalNames.forEach((name, i) => {
    const s = r0.signals[name] || firstSignal(name);
    const ax = s ? s.axis : null;
    const col = sigColor(s && s.signal_type, i);
    const item = el("li");
    item.innerHTML = `<span class="sw" style="background:${col}"></span>${esc(name)}`;
    channels.appendChild(item);
    let lo = Infinity, hi = -Infinity;
    for (const x of ax?.values || []) if (Number.isFinite(x)) { lo = Math.min(lo, x); hi = Math.max(hi, x); }
    const range = lo <= hi ? `${fmtNum(lo, 5)}–${fmtNum(hi, 5)} ${prettyUnit(ax.unit)}` : "—";
    const tr = el("tr");
    tr.innerHTML = `
      <td><span class="s-name"><span class="sw" style="background:${col}"></span>${esc(name)}</span>${s && s.unit ? `<div class="mono-sub">${esc(prettyUnit(s.unit))}</div>` : ""}</td>
      <td><span class="pill-s">${esc(s ? s.role || "—" : "—")}</span><div class="mono-sub">${esc(s ? s.source || "" : "")}</div></td>
      <td>${esc(sigLabel(s && s.signal_type))}</td>
      <td><span class="pill-s">${esc(s ? (s.dims || []).join("·") : "")}</span><div class="mono-sub">[${s ? (s.shape || []).join(", ") : ""}]</div></td>
      <td>${ax ? `${esc(KIND[ax.kind] || ax.kind)}<div class="mono-sub">${esc(range)} · ${esc(ax.order || "")}</div>` : "—"}</td>`;
    tb.appendChild(tr);
  });
  tbl.appendChild(tb); details.appendChild(tbl); body.append(channels, details); p.appendChild(body);
  return p;
}

/* provenance */
function renderProvenancePanel(prov, qflags) {
  const p = el("div", "panel");
  p.innerHTML = `<div class="panel-head"><span class="ph-ico"><svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M12 2 4 6v6c0 5 8 8 8 8s8-3 8-8V6z"/></svg></span><h3>Provenance</h3></div>`;
  const body = el("div", "panel-body");
  const dl = el("dl", "kv");
  const add = (k, v) => { dl.appendChild(el("dt", null, esc(k))); const dd = el("dd"); dd.innerHTML = v; dl.appendChild(dd); };
  add("Format", esc(prov.format || "—"));
  const reader = (prov.reader || "—").replace(/^nirs4all_formats::readers::/, "");
  add("Reader", esc(`${reader}${prov.reader_version ? " v" + prov.reader_version : ""}`));
  body.appendChild(dl);

  const details = el("details", "file-details");
  details.appendChild(el("summary", null, `Sources and diagnostics${prov.warnings?.length ? ` · ${prov.warnings.length} warnings` : ""}`));
  if (prov.record_schema_version) details.appendChild(el("p", null, `Record schema ${esc(prov.record_schema_version)}`));
  const sources = prov.sources || [];
  for (const src of sources) {
    if (!src.sha256) continue;
    const short = src.sha256.slice(0, 10) + "…" + src.sha256.slice(-6);
    const row = el("div"); row.style.marginTop = "12px";
    row.innerHTML = `<div class="k-label" style="font-size:.66rem;text-transform:uppercase;letter-spacing:.1em;color:var(--text-3);font-weight:600;margin-bottom:5px">SHA-256${src.role ? " · " + esc(src.role) : ""}</div>
      <span class="hash"><code title="${esc(src.sha256)}">${esc(short)}</code><button class="copy-btn" title="Copy full hash"><svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><rect x="9" y="9" width="11" height="11" rx="2"/><path d="M5 15V5a2 2 0 0 1 2-2h10"/></svg></button></span>`;
    row.querySelector(".copy-btn").addEventListener("click", (e) => copy(src.sha256, e.currentTarget));
    details.appendChild(row);
  }

  const warnings = prov.warnings || [];
  if (warnings.length) {
    const wh = el("div"); wh.style.marginTop = "14px";
    wh.innerHTML = `<div class="k-label" style="font-size:.66rem;text-transform:uppercase;letter-spacing:.1em;color:var(--amber);font-weight:600;margin-bottom:6px">${warnings.length} reader warning${warnings.length > 1 ? "s" : ""}</div>`;
    for (const w of warnings) {
      const [code, ...rest] = String(w).split(":");
      wh.appendChild(el("div", "warn", `<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M12 9v4m0 4h.01M10.3 3.9 1.8 18a2 2 0 0 0 1.7 3h16.9a2 2 0 0 0 1.7-3L13.7 3.9a2 2 0 0 0-3.4 0z"/></svg><span><code>${esc(code)}</code>${rest.length ? " " + esc(rest.join(":").trim()) : ""}</span>`));
    }
    details.appendChild(wh);
  }

  if (qflags && qflags.length) {
    const q = el("div"); q.style.marginTop = "12px";
    q.innerHTML = `<div class="k-label" style="font-size:.66rem;text-transform:uppercase;letter-spacing:.1em;color:var(--rose);font-weight:600;margin-bottom:6px">Quality flags</div>`;
    for (const f of qflags) q.appendChild(el("span", "pill-s", esc(typeof f === "string" ? f : JSON.stringify(f))));
    details.appendChild(q);
  }

  if (details.childElementCount > 1) body.appendChild(details);
  p.appendChild(body);
  return p;
}

/* Metadata and targets belong to individual decoded records. */
const METADATA_CATEGORIES = [
  ["Sample", /^(sample(?:_|$)|replicate(?:s|_|$)|record_index$|row_index$)/],
  ["Instrument", /^(instrument(?:_|$)|spectrometer(?:_|$)|device(?:_|$)|serial_number$)/],
  ["Acquisition", /^(acquisition(?:_|$)|acquired(?:_|$)|integration_time(?:_|$)|scan(?:s|_|$)|timestamp(?:_|$)|measurement(?:_|$))/],
  ["File and format", /^(file(?:_|$)|source(?:_|$)|vendor(?:_|$)|archive(?:_|$))/],
];

function renderMetaPanel(records) {
  const panel = el("section", "panel metadata-panel");
  panel.setAttribute("aria-labelledby", "metadata-title");
  const head = el("div", "panel-head", '<h3 id="metadata-title">Metadata</h3>');
  const body = el("div", "metadata-groups");
  panel.append(head, body);

  let index = 0;
  const renderRecord = () => {
    const { metadata, targets } = records[index];
    const groups = new Map([...METADATA_CATEGORIES.map(([label]) => [label, []]), ["Other metadata", []]]);
    for (const field of Object.entries(metadata || {})) {
      const [key] = field;
      const category = METADATA_CATEGORIES.find(([, pattern]) => pattern.test(key.toLowerCase()));
      groups.get(category?.[0] || "Other metadata").push(field);
    }
    body.replaceChildren();
    for (const [label, entries] of [["Reference targets", Object.entries(targets || {})], ...groups]) {
      if (!entries.length) continue;
      const group = el("section", "metadata-group");
      if (entries.length > 4 || entries.some(([, value]) => value && typeof value === "object" && !Array.isArray(value))) {
        group.classList.add("wide");
      }
      const heading = el("h4");
      heading.textContent = label;
      group.append(heading, metadataPreview(entries, true));
      body.appendChild(group);
    }
    if (!body.childElementCount) body.appendChild(el("p", "empty-note", "No metadata or reference targets for this record."));
  };

  if (records.length > 1) {
    const picker = el("div", "metadata-record");
    const label = el("label", null, "Record");
    const input = el("input");
    input.id = "metadata-record";
    input.type = "number"; input.min = 1; input.max = records.length; input.step = 1;
    label.htmlFor = input.id;
    const count = el("span", null, `of ${fmtInt(records.length)}`);
    input.setAttribute("aria-label", `Metadata record (1–${records.length})`);
    const previous = el("button", null, "‹"), next = el("button", null, "›");
    previous.type = next.type = "button";
    previous.setAttribute("aria-label", "Previous metadata record");
    next.setAttribute("aria-label", "Next metadata record");
    const showRecord = (selected) => {
      index = selected;
      input.value = index + 1;
      previous.disabled = index === 0;
      next.disabled = index === records.length - 1;
      renderRecord();
    };
    input.addEventListener("change", () => {
      if (input.validity.valid && Number.isInteger(input.valueAsNumber)) showRecord(input.valueAsNumber - 1);
      else input.value = index + 1;
    });
    previous.addEventListener("click", () => showRecord(index - 1));
    next.addEventListener("click", () => showRecord(index + 1));
    picker.append(label, previous, input, next, count);
    head.appendChild(picker);
    showRecord(0);
  } else {
    renderRecord();
  }
  return panel;
}

function metadataDetails(label, count, render, preview) {
  const details = el("details");
  const summary = el("summary");
  const name = el("span");
  name.textContent = label;
  summary.appendChild(name);
  if (count != null) summary.appendChild(el("span", "metadata-count", fmtInt(count)));
  if (preview !== undefined) {
    const excerpt = el("code", "metadata-excerpt");
    excerpt.textContent = preview + "…";
    summary.appendChild(excerpt);
  }
  details.appendChild(summary);
  const populate = () => {
    if (!details.open) return;
    details.appendChild(render());
    details.removeEventListener("toggle", populate);
  };
  details.addEventListener("toggle", populate);
  return details;
}

function metadataPreview(entries, showObjects = false) {
  const visible = 8;
  const fields = renderMetadataFields(entries.slice(0, visible), showObjects);
  if (entries.length > visible) {
    const more = metadataDetails("More fields", entries.length - visible,
      () => renderMetadataFields(entries.slice(visible)));
    more.classList.add("metadata-more");
    fields.appendChild(more);
  }
  return fields;
}

function renderMetadataFields(entries, showObjects = false) {
  const fields = el("div", "metadata-fields");
  if (entries.length > 100) {
    const size = Math.max(100, Math.ceil(entries.length / 20));
    for (let start = 0; start < entries.length; start += size) {
      const end = Math.min(start + size, entries.length);
      fields.appendChild(metadataDetails(`Entries ${fmtInt(start + 1)}–${fmtInt(end)}`, end - start,
        () => renderMetadataFields(entries.slice(start, end))));
    }
    return fields;
  }

  for (const [key, value] of entries) {
    if (value !== null && typeof value === "object") {
      const children = Object.entries(value);
      if (children.length) {
        if (showObjects && !Array.isArray(value)) {
          const group = el("div", "metadata-nested");
          const heading = el("h5");
          heading.textContent = key;
          group.append(heading, metadataPreview(children));
          fields.appendChild(group);
        } else {
          fields.appendChild(metadataDetails(key, children.length, () => renderMetadataFields(children)));
        }
        continue;
      }
    }
    if (typeof value === "string" && (value.length > 64 || value.includes("\n"))) {
      const preview = value.split("\n", 1)[0].slice(0, 36);
      fields.appendChild(metadataDetails(key, null, () => {
        const full = el("code", "metadata-full");
        full.textContent = value;
        return full;
      }, preview));
      continue;
    }
    const cell = el("div", "metadata-field");
    const name = el("span"), display = el("code");
    name.textContent = key;
    display.textContent = value == null ? "null" : Array.isArray(value) ? "[]" : typeof value === "object" ? "{}" : String(value);
    cell.append(name, display);
    fields.appendChild(cell);
  }
  return fields;
}
