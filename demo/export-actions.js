/* ── top Export: targets grouped by the writers' maturity (Formats owns it) ── */
const ZIP_TARGET = "__zip";
// Display order of the standard formats; anything else keeps the catalogue order.
const FORMAT_ORDER = ["csv", "xlsx", "jcamp-dx", "galactic-spc", "foss-winisi-nir", "records-json"];
const MATURITY_GROUPS = [
  { id: "standard", title: "File formats", note: "" },
  { id: "experimental", title: "Experimental", note: "reverse-engineered layouts, no published specification" },
  { id: "other", title: "Other formats", note: "" },
];

function exportCatalog() {
  const targets = WASM.exportTargets();
  // The round-tripped WinISI NIR layout is also offered in the main menu group.
  const menuGroup = new Map(targets.formats.map((f) => [f.format, f.format === "foss-winisi-nir" ? "standard" : f.maturity || "other"]));
  const rank = (f) => { const i = FORMAT_ORDER.indexOf(f.format); return i < 0 ? FORMAT_ORDER.length : i; };
  const groups = Object.fromEntries(MATURITY_GROUPS.map((g) => [g.id, { formats: [], software: [] }]));
  for (const f of [...targets.formats].sort((a, b) => rank(a) - rank(b))) (groups[menuGroup.get(f.format)] || groups.other).formats.push(f);
  for (const p of targets.software) (groups[menuGroup.get(p.format)] || groups.other).software.push(p);
  return { targets, groups };
}

function targetName(id) {
  if (id === ZIP_TARGET) return "ZIP archive";
  const { software, formats } = WASM.exportTargets();
  const profile = software.find((p) => p.id === id);
  if (profile) return profile.label;
  return formats.find((f) => f.format === id)?.label || id;
}

function exportMenuHtml() {
  const { targets, groups } = exportCatalog();
  const formatLabel = new Map(targets.formats.map((f) => [f.format, f.label]));
  const item = (target, label, sub) =>
    `<button class="menu-item" type="button" role="menuitem" data-target="${esc(target)}"><span class="mi-label">${esc(label)}</span><span class="mi-sub">${esc(sub)}</span></button>`;
  return MATURITY_GROUPS.map((g) => {
    const { formats, software } = groups[g.id];
    if (!formats.length && !software.length) return "";
    const headId = `menu-h-${g.id}`;
    let html = `<div class="menu-group" role="group" aria-labelledby="${headId}"><div class="menu-head${g.id === "experimental" ? " exp" : ""}" id="${headId}">${esc(g.title)}${g.note ? ` <small>${esc(g.note)}</small>` : ""}</div><div class="menu-items">`;
    html += formats.map((f) => item(f.format, f.label, `.${f.extension}`)).join("");
    if (g.id === "standard") html += item(ZIP_TARGET, "ZIP archive", "every signal as CSV · .zip");
    html += "</div>";
    if (software.length) {
      html += `<div class="menu-sub">For software</div><div class="menu-items">`
        + software.map((p) => item(p.id, `For ${p.label}`, `.${p.extension} · ${formatLabel.get(p.format) || p.format}`)).join("")
        + "</div>";
    }
    return html + "</div>";
  }).join("");
}

function wireExportMenu(head) {
  const button = $("#export-btn", head), pop = $("#export-menu", head);
  if (!state.signalNames.length) { button.disabled = true; button.title = "No spectral signal to export"; return; }
  pop.innerHTML = exportMenuHtml();
  wireMenu(button, pop, (target) => exportTarget(target));
}

// strip directory + extension from the source name for a sensible download name
const exportBaseName = () => (state.fileName || "spectra").replace(/^.*[\\/]/, "").replace(/\.[^.]+$/, "") || "spectra";

function axisTolerance() {
  const value = Number($("#conv-tolerance")?.value);
  return value > 0 ? value : 0;
}

const lossLine = (loss) =>
  `${loss.message} (${loss.count}×${loss.max_error === undefined ? "" : `, largest error ${loss.max_error.toPrecision(3)}`}).`;

function untestedLine(target) {
  const profile = WASM.exportTargets().software.find((p) => p.id === target);
  return profile && !profile.tested ? `Not tested in ${profile.label} yet. Basis: ${profile.evidence}. ${profile.notes}`.trim() : null;
}

// One report under the header for every export: what was converted, what the target lost.
function showReport(title, lines, alert = false) {
  $("#export-report")?.remove();
  const box = el("div", `report${alert ? " alert" : ""}`); box.id = "export-report";
  box.setAttribute("role", alert ? "alert" : "status");
  const body = el("div", "r-body");
  const strong = el("strong"); strong.textContent = title; body.appendChild(strong);
  if (lines.length) {
    const list = el("ul");
    for (const line of lines) { const li = el("li"); li.textContent = line; list.appendChild(li); }
    body.appendChild(list);
  }
  const close = el("button", "r-close", "×"); close.type = "button"; close.setAttribute("aria-label", "Dismiss");
  close.addEventListener("click", () => box.remove());
  box.append(body, close);
  $(".results-head")?.after(box);
  setStatus([title, ...lines].join(" "));
}

function download(filename, bytes, mime) {
  const url = URL.createObjectURL(new Blob([bytes], { type: mime }));
  const a = el("a"); a.href = url; a.download = filename;
  document.body.appendChild(a); a.click();
  setTimeout(() => { URL.revokeObjectURL(url); a.remove(); }, 0);
}

// Writing happens in Rust; several files are always delivered as one ZIP.
function writeAndDownload(records, target, options) {
  let output = WASM.writeRecords(records, target, options);
  if (output.files.length > 1) output = WASM.writeRecords(records, target, { ...options, zip: true });
  const file = output.files[0];
  download(file.name, file.bytes, file.media_type);
  return { output, file };
}

// Plan for an export target: the converted signal when there is one, else the
// signal on screen, else the planner's own choice.
function planExport(records, target, answers, preferred, allowFallback) {
  const base = { ...answers, axis_tolerance: axisTolerance() };
  if (!allowFallback) return WASM.planConversion(records, target, { ...base, signal: preferred });
  let plan = null;
  if (preferred) {
    try { plan = WASM.planConversion(records, target, { ...base, signal: preferred }); } catch (_) { plan = null; }
  }
  if (!plan || plan.status === "refused") {
    const auto = WASM.planConversion(records, target, base);
    if (!plan || auto.status !== "refused") plan = auto;
  }
  return plan;
}

// Export to a format or a software preset. The planner says what the target needs;
// questions are asked in a dialog, any export-specific conversion runs on a copy,
// then the Rust writer produces the file and lists what it could not carry.
async function exportTarget(id, { records = state.records, signal, baseName = exportBaseName() } = {}) {
  const source = signal || conv.result?.name || state.active;
  const allowFallback = !signal && !conv.result;
  const header = $(".results-head");
  const name = targetName(id);
  const options = { base_name: baseName, axis_tolerance: axisTolerance() };
  try {
    if (id === ZIP_TARGET) {
      const { file, output } = writeAndDownload(records, "csv", { ...options, zip: true });
      showReport(`Exported ${file.name}: every signal as CSV.`, output.losses.map(lossLine));
      return;
    }
    const lines = [];
    if (id !== "records-json") {
      let answers = {};
      let plan = planExport(records, id, answers, source, allowFallback);
      while (plan.status === "needs_answers") {
        answers = await askQuestions(name, plan, answers);
        if (!answers) { setStatus(`Export for ${name} cancelled.`); return; }
        plan = planExport(records, id, answers, source, allowFallback);
      }
      if (plan.status === "refused") { showRefusal(name, plan); return; }
      if (plan.status === "ready") {
        setStatus(`Converting for ${name}…`);
        const methods = await loadMethods();
        if (!header.isConnected) return;
        const converted = computeConversion(plan, records, methods);
        records = converted.records;
        lines.push(`Converted first: ${plan.steps.map((step) => step.description).join(" ")}`);
      }
      options.signal = plan.status === "ready" ? plan.output.name : plan.source_signal;
    }
    const { output, file } = writeAndDownload(records, id, options);
    if (output.conversions.length && !lines.length) {
      lines.push(`Conversions of '${options.signal}', recorded with the export: ${[...new Set(output.conversions.map((c) => STEP_LABEL[c.step] || c.step))].join(", ").toLowerCase()}.`);
    }
    lines.push(...output.losses.map(lossLine));
    const untested = untestedLine(id);
    if (untested) lines.push(untested);
    showReport(`Exported ${file.name} for ${name}${options.signal ? ` from '${options.signal}'` : ""}.`, lines);
  } catch (e) {
    showReport(String(e?.message || e), ["Nothing was downloaded."], true);
  }
}

function dialogShell(title, lead) {
  const dlg = $("#export-dialog");
  dlg.innerHTML = `<div class="dlg-head"><h3 id="dlg-title">${esc(title)}</h3>${lead ? `<p>${esc(lead)}</p>` : ""}</div><div class="dlg-body"></div><div class="dlg-actions"></div>`;
  return { dlg, body: $(".dlg-body", dlg), actions: $(".dlg-actions", dlg) };
}

// The planner's questions, answered in a small dialog; resolves to the answers or null.
function askQuestions(name, plan, answers) {
  return new Promise((resolve) => {
    const { dlg, body, actions } = dialogShell(`Export for ${name}`, "The file does not say this. Answer, and the conversion runs before the download.");
    const listener = new AbortController();
    let settled = false;
    const finish = (value) => {
      if (settled) return;
      settled = true;
      listener.abort();
      if (dlg.open) dlg.close();
      resolve(value);
    };
    for (const question of plan.questions) {
      body.appendChild(questionNode(question, plan, answers[question.id], (value) => finish({ ...answers, [question.id]: value })));
    }
    const cancel = el("button", "btn-export", "Cancel"); cancel.type = "button";
    cancel.addEventListener("click", () => finish(null));
    actions.appendChild(cancel);
    dlg.addEventListener("cancel", () => finish(null), { once: true, signal: listener.signal });
    dlg.showModal();
    body.querySelector(".choice")?.focus();
  });
}

function showRefusal(name, plan) {
  const { dlg, body, actions } = dialogShell(`${name} cannot be written from this file`, "Why, and how to fix it:");
  for (const refusal of plan.refusals) body.appendChild(refusalNode(refusal));
  const close = el("button", "btn-primary", "Close"); close.type = "button";
  close.addEventListener("click", () => dlg.close());
  actions.appendChild(close);
  dlg.showModal();
  close.focus();
  showReport(`Not exported for ${name}.`, plan.refusals.map((r) => `${r.reason}. Fix: ${r.fix}`), true);
}

/* ── chart export: exactly the spectra on screen ──────────────────────── */
const unitSlug = (u) => String(u || "").replace(/[^\w]+/g, "") || "axis";

// Records restricted to the visible signals. In the overlay, an original shown on the
// converted axis is written on that axis (computed by Methods), as its own signal.
function overlayRecords() {
  const r = conv.result;
  const names = [r.source, r.name];
  let derived = null;
  if (r.beforeView) {
    derived = `${r.source}_${unitSlug(r.outUnit)}`;
    while (state.signalNames.includes(derived)) derived += "_view";
  }
  const records = [];
  state.records.forEach((rec, i) => {
    const signals = {};
    for (const n of names) if (rec.signals && rec.signals[n]) signals[n] = rec.signals[n];
    if (!Object.keys(signals).length) return;
    let metadata = rec.metadata;
    const view = derived && signals[r.source] ? r.beforeView.get(i) : null;
    if (view) {
      const src = signals[r.source];
      delete signals[r.source];
      signals[derived] = { ...src, axis: { values: view.axis, unit: r.outUnit, kind: view.kind, order: "ascending" }, values: view.values, shape: [view.values.length] };
      const prior = Array.isArray(rec.metadata?.conversions) ? rec.metadata.conversions.filter((c) => c.signal !== derived) : [];
      metadata = { ...(rec.metadata || {}), conversions: [...prior, conversionEntry(r.axisStep, derived, r.version)] };
    }
    records.push({ ...rec, signals, metadata });
  });
  return records;
}

function spectraDialog() {
  const { dlg, body, actions } = dialogShell("Export spectra");
  const both = state.view === "both";
  const names = state.signalNames;
  const source = el("select"); source.id = "spectra-source";
  names.forEach((name, i) => source.add(new Option(name === conv.result?.name ? `Converted · ${name}` : name, String(i))));
  if (both) source.add(new Option("Original and converted", "both"));
  source.value = both ? "both" : String(names.indexOf(state.active));
  const format = el("select"); format.id = "spectra-format";
  const addField = (label, control) => {
    const field = el("div", "field"), title = el("label", null, label);
    title.htmlFor = control.id;
    field.append(title, control); body.appendChild(field);
  };
  if (names.length > 1) addField("Spectra", source);
  addField("File format", format);
  const setFormats = () => {
    const previous = format.value;
    format.replaceChildren();
    for (const f of WASM.exportTargets().formats) {
      if (source.value !== "both" || ["csv", "records-json"].includes(f.format))
        format.add(new Option(`${f.label} (.${f.extension})`, f.format));
    }
    format.value = [...format.options].some((o) => o.value === previous) ? previous : "csv";
  };
  setFormats();
  source.addEventListener("change", setFormats);
  const cancel = el("button", "btn-export", "Cancel"), submit = el("button", "btn-primary", "Export");
  actions.append(cancel, submit);
  cancel.onclick = () => dlg.close();
  submit.onclick = () => {
    dlg.close();
    const signal = names[Number(source.value)];
    const inputs = signal === conv.result?.name ? state.records : conv.records;
    const baseName = `${exportBaseName()}__spectra`;
    if (source.value === "both" || ["csv", "records-json"].includes(format.value)) {
      try {
        const records = source.value === "both" ? overlayRecords() : inputs
          .filter((r) => r.signals?.[signal])
          .map((r) => ({ ...r, signals: { [signal]: r.signals[signal] } }));
        const { file, output } = writeAndDownload(records, format.value, { base_name: baseName });
        showReport(`Exported spectra as ${file.name}.`, output.losses.map(lossLine));
      } catch (e) { showReport(String(e?.message || e), [], true); }
    } else {
      exportTarget(format.value, { records: inputs.filter((r) => r.signals?.[signal]), signal, baseName });
    }
  };
  dlg.showModal();
}

function activateResult() {
  mountConvert();
  if (!state.signalNames.length) selectSignal(null);
}

function resetView() {
  conv = newConversion();
  DATASETS = [];
  state.records = [];
  state.signalNames = [];
  state.active = null;
  setStatus("File cleared.");
  unmountAll();
  results.classList.remove("show");
  results.innerHTML = "";
  fileInput.value = "";
  $("#pick").focus({ preventScroll: true });
  window.scrollTo({ top: 0, behavior: "smooth" });
}
