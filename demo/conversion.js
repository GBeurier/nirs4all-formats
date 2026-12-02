/* ── Conversion toolbar ───────────────────────────────────────────────
   nirs4all-formats (this page's WASM) decides WHAT a target needs and plans
   the steps (planConversion). Every value is computed by nirs4all-methods
   (its own WASM, vendored in ./vendor/methods/ and loaded only when a
   conversion runs). This file only moves arrays between the two: it selects
   points, builds the grid axis the planner names and counts what the
   validation summary reports. It never computes a spectrum. */
const METHODS_URL = "./vendor/methods/index.js";
let methodsLoading;
async function loadMethods() {
  if (EMBED) {
    throw new Error("Conversions need the hosted page (https://formats.nirs4all.org/) or a local server: the single-file build does not include nirs4all-methods.");
  }
  if (!methodsLoading) {
    methodsLoading = import(METHODS_URL).then(async (module) => {
      await module.loadModule();
      return module;
    }).catch((error) => {
      methodsLoading = null;
      throw error;
    });
  }
  return methodsLoading;
}

const CONVERT_LIMITS = [
  "Absorbance computed as log10(1/R) is apparent absorbance; it is not corrected for scattering.",
  "Whether reflectance is stored in percent or as a fraction must be known: a wrong answer shifts absorbance by 2.",
  "Values are never extrapolated: grids always lie inside the measured range.",
  "Interpolation smooths, and down-sampling high-resolution spectra (FTIR) can alias narrow bands.",
  "nm and cm-1 are converted as vacuum wavelengths (nm = 10^7 / cm-1), without air correction.",
  "Raw counts need white (and dark) references measured with the sample; vendor-computed reflectance is preferred when the file holds it.",
  "Files written for vendor software have not been tested in that software yet.",
];
const STEP_LABEL = {
  reflectance_from_references: "Ratio to references",
  declare_signal_type: "Declared signal type",
  signal_conversion: "Signal conversion",
  select_points: "Point selection",
  splice_correction: "Detector splice correction",
  axis_unit_conversion: "Axis conversion",
  resample: "Resampling",
};
// n4m_signal_type_t codes of utilities.signal_type_detector.
const DETECTED = {
  1: ["absorbance", null], 2: ["reflectance", "fraction"], 3: ["reflectance", "percent"],
  4: ["transmittance", "fraction"], 5: ["transmittance", "percent"], 6: ["kubelka_munk", null],
  7: ["absorbance", null], 8: ["absorbance", null],
};

const CONVERSION_SELECTS = {
  "#conv-type": "signal_type",
  "#conv-unit": "axis_unit",
  "#conv-grid": "grid",
};

let conv = newConversion();
function newConversion(records = [], names = []) {
  return { records, names, answers: {}, result: null, revision: 0, plans: new Map() };
}

function mountConvert() {
  const host = $("#convert-host");
  if (!host || !conv.names.length) return;
  host.appendChild(convertPanel());
  replan();
}

function convertPanel() {
  const panel = el("section", "convert-panel");
  panel.id = "convert-panel";
  panel.setAttribute("aria-labelledby", "conv-title");
  const select = (id, label, options) => `<label>${label}<select id="${id}">${options}</select></label>`;
  const types = ["absorbance", "reflectance", "transmittance", "kubelka_munk"]
    .map((t) => `<option value="${t}">${esc(sigLabel(t))}</option>`).join("");
  const signals = conv.names.map((name) => `<option value="${esc(name)}">${esc(name)}</option>`).join("");
  const units = '<option value="nm">nm</option><option value="um">µm</option><option value="cm-1">cm⁻¹</option>';
  const number = (id, label, placeholder) => `<div class="field"><label for="${id}">${label}</label><input id="${id}" type="number" step="any" placeholder="${placeholder}"></div>`;
  panel.innerHTML = `<div class="convert-row">
    <h4 id="conv-title">Convert</h4>
    <button type="button" class="conv-help" aria-label="Conversion settings and limits" aria-haspopup="dialog">?</button>
    <div class="convert-controls">
      ${conv.names.length > 1 ? select("conv-signal", "From", signals) : ""}
      ${select("conv-type", "Signal type", '<option value="">Original</option>' + types)}
      ${select("conv-unit", "Axis unit", '<option value="">Original</option>' + units)}
      ${select("conv-grid", "Grid", '<option value="">Measured</option><option value="even">Even</option>')}
    </div>
    </div><div id="conv-plan" aria-live="polite"></div>
    <dialog class="exp-dialog" id="conv-dialog" aria-labelledby="conv-settings-title">
      <div class="dlg-head"><h3 id="conv-settings-title">Conversion settings and limits</h3></div>
      <div class="dlg-body">
        <div class="conv-even hidden">
          <h4>Even grid</h4><div class="field-row">
          ${number("conv-step", "Step", "Default")}${number("conv-min", "From", "Start")}${number("conv-max", "To", "End")}</div>
          <div class="field">${select("conv-interp", "Interpolation", '<option value="linear">Linear</option><option value="nearest">Nearest</option><option value="cubic">Cubic</option>')}</div>
        </div>
        <div class="field conv-splices hidden"><label for="conv-splices">Detector splice wavelengths (nm)</label><input id="conv-splices" placeholder="1001, 1801"></div>
        ${number("conv-tolerance", "Axis tolerance for export", "0")}
        ${EMBED ? "<p>Conversion is available on the hosted page.</p>" : ""}
        <h4>Limits</h4><ul class="limits-list">${CONVERT_LIMITS.map((l) => `<li>${esc(l)}</li>`).join("")}</ul>
        <div id="conv-result"></div>
      </div><form method="dialog" class="dlg-actions"><button class="btn-export">Close</button></form>
    </dialog>`;
  const signal = $("#conv-signal", panel);
  if (signal) {
    try {
      const preferred = WASM.planConversion(conv.records, null, {}).source_signal;
      if (conv.names.includes(preferred)) signal.value = preferred;
    } catch (_) { /* Every decoded channel remains available to view. */ }
  }
  $(".conv-help", panel).onclick = () => $("#conv-dialog", panel).showModal();
  panel.addEventListener("change", (event) => {
    if (event.target === signal) {
      conv.answers = {};
      conv.plans.clear();
      for (const id of [...Object.keys(CONVERSION_SELECTS), "#conv-step", "#conv-min", "#conv-max", "#conv-splices"]) {
        $(id, panel).value = "";
      }
    }
    replan(event.target);
  });
  return panel;
}

function convOptions(overrides = {}) {
  const value = (id) => (overrides[id] ?? $(id)?.value ?? "").trim();
  const options = { ...conv.answers };
  options.signal = value("#conv-signal") || conv.names[0];
  for (const [id, key] of Object.entries(CONVERSION_SELECTS)) {
    if (value(id)) options[key] = value(id);
  }
  if (options.grid === "even") {
    for (const [id, key] of [["#conv-step", "grid_step"], ["#conv-min", "grid_min"], ["#conv-max", "grid_max"]]) {
      if (value(id)) options[key] = Number(value(id));
    }
  }
  if (options.grid === "even" && value("#conv-interp") !== "linear") options.interpolation = value("#conv-interp");
  if (value("#conv-splices")) {
    const splices = value("#conv-splices").split(/[\s,;]+/).filter(Boolean).map(Number);
    if (splices.some((x) => !Number.isFinite(x))) throw new Error("Detector splices must be numbers separated by commas, for example 1001, 1801.");
    options.splices = splices;
  }
  const tolerance = axisTolerance();
  if (tolerance > 0) options.axis_tolerance = tolerance;
  return options;
}

function planToolbar(options) {
  if (!options.signal_type && !options.axis_unit && !options.grid) return null;
  const key = JSON.stringify(options);
  if (!conv.plans.has(key)) {
    if (conv.plans.size >= 32) conv.plans.clear();
    conv.plans.set(key, WASM.planConversion(conv.records, null, options));
  }
  return conv.plans.get(key);
}

function updateConversionChoices(source) {
  // Multidimensional signals cannot be converted. Avoid sending cube values to WASM for every choice.
  const available = !EMBED && !conv.records.some((record) => record.signals?.[source]?.dims?.length > 1);
  for (const id of Object.keys(CONVERSION_SELECTS)) {
    const select = $(id);
    for (const option of select.options) {
      if (!option.value) continue;
      try {
        option.disabled = !available || planToolbar(convOptions({ [id]: option.value }))?.status === "refused";
      } catch (_) {
        option.disabled = true;
      }
    }
    select.disabled = !select.value && [...select.options].slice(1).every((option) => option.disabled);
  }
}

async function replan(changed) {
  const workspace = conv;
  const revision = ++workspace.revision;
  const host = $("#conv-plan");
  const current = () => host.isConnected && workspace.revision === revision;
  const source = $("#conv-signal")?.value || workspace.names[0];
  const display = (records, result) => {
    state.records = records;
    state.signalNames = result ? [...workspace.names, result.name] : workspace.names;
    workspace.result = result;
    selectSignal(result?.name || source);
  };
  host.replaceChildren();
  $("#conv-result").replaceChildren();
  try {
    let options = convOptions();
    let plan = planToolbar(options);
    // Clearing a setting must always be possible, including when the other settings depend on it.
    if (plan?.status === "refused" && changed && Object.hasOwn(CONVERSION_SELECTS, `#${changed.id}`) && !changed.value) {
      for (const id of Object.keys(CONVERSION_SELECTS)) $(id).value = "";
      options = convOptions();
      plan = null;
    }
    updateConversionChoices(source);
    $(".conv-even").classList.toggle("hidden", options.grid !== "even");
    if (!plan) {
      $(".conv-splices").classList.add("hidden");
      display(workspace.records, null);
      return;
    }
    $(".conv-splices").classList.toggle("hidden", !plan.steps.some((s) => s.step === "reflectance_from_references") && !options.splices);
    if (plan.status !== "ready") {
      display(workspace.records, null);
      for (const question of plan.questions) {
        host.appendChild(questionNode(question, plan, workspace.answers[question.id], (answer) => {
          workspace.answers[question.id] = answer;
          replan();
        }));
      }
      for (const refusal of plan.refusals) host.appendChild(refusalNode(refusal));
      return;
    }
    host.textContent = "Converting…";
    $("#export-btn").disabled = $("#spectra-export").disabled = true;
    const methods = await loadMethods();
    if (!current()) return;
    const result = computeConversion(plan, workspace.records, methods);
    display(result.records, result);
    renderResult();
    host.replaceChildren();
    setStatus(`Showing ${result.name}.`);
  } catch (e) {
    if (!current()) return;
    display(workspace.records, null);
    host.replaceChildren(convNote(String(e?.message || e), `Showing original signal '${source}'.`, "alert"));
  } finally {
    if (current()) $("#export-btn").disabled = $("#spectra-export").disabled = false;
  }
}

function convNote(title, detail, role) {
  const note = el("div", "conv-note"); note.setAttribute("role", role);
  const head = el("strong"); head.textContent = title; note.appendChild(head);
  if (detail) { const p = el("div"); p.textContent = detail; note.appendChild(p); }
  return note;
}

function refusalNode(refusal) {
  const node = el("div", "conv-refusal");
  const why = el("strong"); why.textContent = `${refusal.reason}.`;
  const fix = el("div"); fix.textContent = `How to fix it: ${refusal.fix}`;
  node.append(why, fix);
  return node;
}

const plural = (n, one, many) => `${n} ${n === 1 ? one : many}`;
// Method ids and parameters stay available, collapsed.
function techDetails(steps, version) {
  const box = el("details", "tech");
  box.innerHTML = `<summary>Technical details</summary><ul>${steps.map((step) =>
    `<li><code>${esc(step.method_id || "selection, no computation")}</code>${Object.keys(step.params || {}).length ? ` <code>${esc(JSON.stringify(step.params))}</code>` : ""}</li>`).join("")}</ul>`
    + (version ? `<p>Computed in the browser by nirs4all-methods ${esc(version)}; planned by nirs4all-formats.</p>` : `<p>Planned by nirs4all-formats; the values are computed in the browser by nirs4all-methods.</p>`);
  return box;
}

// A planner question with its choices as buttons; `onChoose(value)` records the answer.
function questionNode(question, plan, answered, onChoose) {
  const node = el("fieldset", "conv-q");
  const legend = el("legend"); legend.textContent = question.prompt; node.appendChild(legend);
  const choices = el("div", "choices");
  for (const choice of question.choices) {
    const b = el("button", "choice"); b.type = "button"; b.textContent = choice.label;
    b.setAttribute("aria-pressed", String(answered === choice.value));
    b.addEventListener("click", () => onChoose(choice.value));
    choices.appendChild(b);
  }
  const out = el("div", "suggest"); out.setAttribute("role", "status");
  if (question.id !== "absorbance_origin") {
    const suggest = el("button", "choice ghost"); suggest.type = "button"; suggest.textContent = "Suggest from the values";
    suggest.addEventListener("click", () => suggestAnswer(question, plan, out));
    choices.appendChild(suggest);
  }
  node.appendChild(choices);
  const why = el("div", "why"); why.textContent = question.why; node.appendChild(why);
  node.appendChild(out);
  return node;
}

// utilities.signal_type_detector only suggests; the answer stays the user's.
async function suggestAnswer(question, plan, out) {
  out.textContent = "Looking at the values…";
  try {
    const M = await loadMethods();
    const record = state.records.find((r) => r.signals && r.signals[plan.source_signal]);
    const sig = record.signals[plan.source_signal];
    const X = { data: Float64Array.from(sig.values), rows: 1, cols: sig.values.length };
    const axis = Array.from(sig.axis.values);
    const ascending = axis.every((x, i) => i === 0 || x > axis[i - 1]);
    const found = new M.SignalTypeDetector({}).run(X, undefined, ascending ? { axis } : {});
    const [type, scale] = DETECTED[found.signal_type] || [null, null];
    const confidence = Number(found.confidence).toFixed(2);
    if (!type) out.textContent = `The values do not tell (confidence ${confidence}). Answer from what you know about the file.`;
    else out.textContent = `The values look like ${sigLabel(type)}${scale ? ` in ${scale}` : ""} (confidence ${confidence}). This is only a suggestion: answer from what you know about the file.`;
  } catch (e) {
    out.textContent = String(e?.message || e);
  }
}

function sliceKept(values, keep) {
  const out = [];
  for (const [start, end] of keep) for (let i = start; i < end; i++) out.push(values[i]);
  return out;
}

function countIf(values, test) {
  let n = 0;
  for (const v of values) if (test(v)) n++;
  return n;
}

const newSummary = () => ({ records: 0, points: 0, clamped: 0, nan: 0, dropped: 0, axis: null, resampled: null });

// One plan step on one record. Methods computes; this moves arrays.
function runStep(step, grid, record, axis, values, classes, summary) {
  const matrix = (v) => ({ data: Float64Array.from(v), rows: 1, cols: v.length });
  const inputs = step.inputs || {};
  if (step.step === "declare_signal_type") return { axis, values };
  if (step.step === "select_points") {
    const kept = sliceKept(values, inputs.keep);
    summary.dropped += values.length - kept.length;
    return { axis: sliceKept(axis, inputs.keep), values: kept };
  }
  const params = { ...step.params };
  if (step.step === "reflectance_from_references") {
    params.white_reference = Array.from(record.signals[inputs.white_reference].values);
    params.dark_reference = inputs.dark_reference ? Array.from(record.signals[inputs.dark_reference].values) : [];
  }
  const estimator = new classes[step.method_id](params);
  try {
    estimator.fit(matrix(values), undefined, inputs.axis ? { axis } : {});
    const out = Array.from(estimator.transform(matrix(values)).data);
    // Validation counts: comparisons of the input with the domain Methods clamps.
    if (step.method_id.endsWith(".to_absorbance") || step.method_id.endsWith(".kubelka_munk")) {
      const scale = step.params.is_percent ? 100 : 1, eps = 1e-10 * scale;
      const high = step.method_id.endsWith(".kubelka_munk") ? scale - eps : Infinity;
      summary.clamped += countIf(values, (v) => Number.isFinite(v) && (v <= eps || v >= high));
    }
    let nextAxis = axis;
    if (step.step === "axis_unit_conversion") {
      nextAxis = Array.from(estimator.fitResult().axis.data);
      summary.axis = `${step.params.source_unit} → ${step.params.target_unit}, put in increasing order`;
    } else if (step.step === "resample") {
      nextAxis = Array.from({ length: grid.points }, (_, i) => grid.first + grid.step * i);
      summary.resampled = `${grid.label}, inside the measured ${fmtNum(Math.min(...axis), 6)}–${fmtNum(Math.max(...axis), 6)} ${prettyUnit(grid.unit)}`;
    }
    const before = countIf(values, (v) => !Number.isFinite(v));
    summary.nan += Math.max(0, countIf(out, (v) => !Number.isFinite(v)) - before);
    return { axis: nextAxis, values: out };
  } finally {
    estimator.dispose();
  }
}

// Run a ready plan on every record and add the result as a derived signal. Used by
// the Convert panel and by Export when a target needs conversions. When the axis unit
// changes, the original values are also put on the converted axis (by the same Methods
// AxisUnitConversion step) so the overlay can draw both on one x-axis.
function computeConversion(plan, records, M) {
  const version = M.version().split("+")[0];
  const classes = {};
  for (const step of plan.steps) {
    if (!step.method_id) continue;
    try { classes[step.method_id] = M.methodClass(step.method_id); }
    catch (_) {
      throw new Error(`${STEP_LABEL[step.step] || step.step} needs ${step.method_id}, which the nirs4all-methods ${version} loaded here does not provide yet. It comes with a later Methods release; until then choose another source signal or target.`);
    }
  }
  const out = plan.output, source = plan.source_signal;
  const summary = newSummary();
  const axisChanged = plan.steps.some((s) => s.step === "axis_unit_conversion" || s.step === "resample");
  const axisStep = plan.steps.find((s) => s.step === "axis_unit_conversion") || null;
  const outKind = (sig) => (out.axis_unit === sig.axis.unit ? sig.axis.kind : out.axis_unit === "cm-1" ? "wavenumber" : "wavelength");
  // Compute every record first: the page state changes only when all succeed.
  const computed = [];
  records.forEach((record, i) => {
    const sig = record.signals && record.signals[source];
    if (!sig) return;
    let axis = Array.from(sig.axis.values), values = Array.from(sig.values);
    for (const step of plan.steps) ({ axis, values } = runStep(step, plan.grid, record, axis, values, classes, summary));
    let view = null;
    if (axisStep) {
      try { view = runStep(axisStep, null, record, Array.from(sig.axis.values), Array.from(sig.values), classes, newSummary()); }
      catch (_) { view = null; }
    }
    computed.push({ i, sig, axis, values, view });
  });
  const converted = [...records];
  for (const { i, sig, axis, values } of computed) {
    const record = records[i];
    const ordered = axisChanged || plan.steps.some((s) => s.step === "select_points");
    const derived = {
      axis: { values: axis, unit: out.axis_unit, kind: outKind(sig), order: ordered ? "ascending" : sig.axis.order },
      values, shape: [values.length], dims: ["x"], signal_type: out.signal_type, unit: out.unit ?? null,
      role: "converted", source: `from ${source}`,
    };
    const prior = record.metadata?.conversions || [];
    converted[i] = {
      ...record, signals: { ...record.signals, [out.name]: derived },
      metadata: { ...record.metadata, conversions: [...prior, ...plan.steps.map((step) => conversionEntry(step, out.name, version))] },
    };
    summary.records++; summary.points = values.length;
  }
  const beforeView = axisStep && computed.length && computed.every((c) => c.view)
    ? new Map(computed.map((c) => [c.i, { axis: c.view.axis, values: c.view.values, kind: outKind(c.sig) }]))
    : null;
  return { records: converted, source, name: out.name, version, summary, steps: plan.steps, outUnit: out.axis_unit, axisStep, beforeView };
}

// Conversion history the Formats writers report and embed (record metadata "conversions").
function conversionEntry(step, signal, version) {
  const entry = { signal, step: step.step, params: { ...step.params, ...(step.inputs || {}) } };
  if (step.method_id) { entry.method_id = step.method_id; entry.methods_version = version; }
  if (step.notes && step.notes.length) entry.notes = step.notes;
  return entry;
}

function renderResult() {
  const r = conv.result, s = r.summary;
  const host = $("#conv-result");
  if (!host) return;
  const box = el("div", "conv-summary"); box.setAttribute("role", "status");
  const lines = [
    `${plural(s.records, "spectrum", "spectra")} of ${s.points} points added as '${r.name}', next to '${r.source}'.`,
    `Points clamped before a logarithm or Kubelka-Munk: ${s.clamped}.`,
    `Missing values produced: ${s.nan}${s.nan ? " (for example white − dark ≤ 0); formats without missing values refuse them, so narrow the grid range" : ""}.`,
  ];
  if (s.dropped) lines.push(`Overlapping detector points dropped: ${s.dropped}.`);
  lines.push(s.axis ? `Axis converted: ${s.axis}.` : "Axis unit unchanged.");
  lines.push(s.resampled ? `Interpolated onto ${s.resampled}; nothing extrapolated.` : "Not resampled.");
  box.innerHTML = `<strong>Current conversion</strong><ul>${lines.map((l) => `<li>${esc(l)}</li>`).join("")}</ul>`;
  box.appendChild(techDetails(r.steps, r.version));
  host.replaceChildren(box);
  syncViewSwitch();
}

// Original and converted spectra overlaid on one chart: shared x-axis, a right
// y-axis when the units differ. The original is drawn on the converted axis
// computed by Methods when the unit changed; otherwise on its own axis values.
function compareProps(r) {
  const before = [], after = [];
  state.records.forEach((rec, i) => {
    const src = rec.signals && rec.signals[r.source], out = rec.signals && rec.signals[r.name];
    if (!src || !out) return;
    const view = r.beforeView ? r.beforeView.get(i) : null;
    before.push({ i, sig: src, axis: view ? view.axis : Array.from(src.axis.values), values: view ? view.values : Array.from(src.values) });
    after.push({ i, sig: out, axis: Array.from(out.axis.values), values: Array.from(out.values) });
  });
  if (!before.length) return null;
  const shared = (list) => list.every((m) => m.values.length === m.axis.length
    && m.axis.length === list[0].axis.length && m.axis.every((v, k) => v === list[0].axis[k]));
  if (!shared(before) || !shared(after)) return null;
  const outAxis = after[0].sig.axis;
  if ((r.beforeView ? r.outUnit : before[0].sig.axis.unit) !== outAxis.unit) return null;
  const yLabel = (sig) => `${sigLabel(sig.signal_type || "unknown")}${sig.unit ? ` (${sig.unit})` : ""}`;
  const colorAt = seriesColors(after.length, sigColor(after[0].sig.signal_type, 0));
  const series = (list, name, color) => list.map((m, k) => {
    const s = { id: displayId(m.i, name), values: m.values.map((v) => (v === undefined ? null : v)), color: color(k) };
    const label = sampleLabel(state.records[m.i]);
    if (label !== undefined) s.label = label;
    return s;
  });
  return {
    title: `${fileBaseName(state.fileName)} · '${r.source}' and '${r.name}' overlaid`,
    axisUnit: `${kindLabel(outAxis)} (${prettyUnit(outAxis.unit)})`,
    xDescending: REVERSED_KIND.has(outAxis.kind),
    before: { id: "before", label: `Original: ${r.source}`, yLabel: yLabel(before[0].sig), axis: before[0].axis, series: series(before, r.source, () => (before.length === 1 ? "#64748b" : "#94a3b8")), dashed: true },
    after: { id: "after", label: `Converted: ${r.name}`, yLabel: yLabel(after[0].sig), axis: after[0].axis, series: series(after, r.name, colorAt) },
    locale: "en",
  };
}

function drawCompare() {
  const r = conv.result;
  if (!r) return;
  unmountAll();
  state.active = r.name;
  state.view = "both";
  const host = $("#plot-groups"); if (!host) return;
  host.replaceChildren();
  const props = compareProps(r);
  const node = el("section", "ugroup"); node.dataset.route = "compare";
  node.appendChild(el("div", "ugroup-head", `<h4>Original and converted, overlaid</h4><span class="ugroup-meta">${esc(r.source)} → ${esc(r.name)}</span>`));
  host.appendChild(node);
  if (props) {
    const chartHost = el("div", "compare-host"); node.appendChild(chartHost);
    mountChart("mountSpectraCompare", chartHost, props);
  } else {
    // Records on several axes cannot share one overlay: show them one above the other.
    const note = el("p", "legacy-note"); note.setAttribute("role", "note");
    note.textContent = "The records do not share one axis, so the original and converted spectra are shown one above the other.";
    node.appendChild(note);
    for (const [label, name] of [["Original", r.source], ["Converted", r.name]]) {
      const plan = planSignal(name);
      const head = el("h4", "conv-compare-head"); head.textContent = `${label}: ${name}`; host.appendChild(head);
      const total = plan.groups.length + plan.legacy.length;
      plan.groups.forEach((g, k) => appendSharedGroup(host, g, k, total, name));
      plan.legacy.forEach((g, k) => appendLegacyGroup(host, g, plan.groups.length + k, total, name));
    }
  }
  syncViewSwitch();
}
