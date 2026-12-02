/* Resolve dropped files using the compiled Rust registry. */
const fileBaseName = (n) => String(n || "").replace(/^.*[\\/]/, "");
const fileLogicalName = (f) => f.n4fName || f.webkitRelativePath || f.name;
const dirOf = (n) => {
  const s = String(n || "").replace(/\\/g, "/");
  const i = s.lastIndexOf("/");
  return i >= 0 ? s.slice(0, i + 1) : "";
};
function sidecarKeyAliases(name, primaryName) {
  const raw = String(name || "");
  const primaryDir = dirOf(primaryName);
  const rel = primaryDir && raw.replace(/\\/g, "/").startsWith(primaryDir)
    ? raw.replace(/\\/g, "/").slice(primaryDir.length)
    : raw;
  // Preserve real spelling. Fabricated extension-case aliases can look like
  // conflicting physical companions to readers that reject ambiguity.
  return [...new Set([raw, rel])].filter(Boolean);
}
function declaredCompanions(primary, files) {
  const requirements = WASM.sidecarRequirements(primary.name, primary.bytes);
  const names = new Set();
  for (const requirement of requirements || []) {
    for (const name of [requirement.path, ...(requirement.alternatives || [])]) {
      // Declarations are relative to the primary directory. Do not replace a
      // reference to another directory with a same-basename file beside it.
      const relative = String(name || "").replace(/\\/g, "/").replace(/^\.\//, "");
      if (relative) names.add((dirOf(primary.name) + relative).toLowerCase());
    }
  }
  return files.filter((other) => other !== primary
    && other.name.replaceAll("\\", "/").startsWith(dirOf(primary.name))
    && names.has(other.name.replaceAll("\\", "/").toLowerCase()));
}
// Sidecar lookup is exact. When no spelling a reader declares was supplied and
// exactly one companion differs only by case, expose it under the declared name.
function addDeclaredSpellings(side, primary) {
  const requirements = WASM.sidecarRequirements(primary.name, primary.bytes);
  const supplied = Object.keys(side);
  for (const requirement of requirements || []) {
    const declared = [requirement.path, ...(requirement.alternatives || [])].map(String);
    if (declared.some((name) => Object.hasOwn(side, name))) continue;
    for (const name of declared) {
      const matches = supplied.filter((key) => key.toLowerCase() === name.toLowerCase());
      if (matches.length === 1) { side[name] = side[matches[0]]; break; }
    }
  }
}
function groupFiles(files) {
  const members = new Set();
  const groups = [];
  for (const primary of files) {
    if (members.has(primary)) continue;
    const companions = declaredCompanions(primary, files);
    if (!companions.length) continue;
    const group = [primary, ...companions];
    group.forEach((file) => members.add(file));
    groups.push(group);
  }
  return groups.concat(files.filter((file) => !members.has(file)).map((file) => [file]));
}

/* decode one group (single file, or a primary + sidecars) */
function decodeGroup(bufs) {
  let primary = bufs[0], probes = [];
  if (bufs.length > 1) {
    let best = -2;
    for (const b of bufs) {
      let p = [];
      try { p = WASM.probeBytes(b.name, b.bytes); } catch (_) {}
      // A declared primary outranks a companion that happens to probe as a
      // readable standalone container (for example an HDF5 payload).
      const score = (declaredCompanions(b, bufs).length ? 10 : 0)
        + (p.length ? (confRank[p[0].confidence] ?? 0) : -1);
      if (score > best) { best = score; primary = b; probes = p; }
    }
  } else {
    try { probes = WASM.probeBytes(primary.name, primary.bytes); } catch (_) {}
  }
  let records;
  if (bufs.length > 1) {
    const side = Object.create(null);
    for (const b of bufs) {
      if (b === primary) continue;
      for (const key of sidecarKeyAliases(b.name, primary.name)) side[key] = b.bytes;
    }
    addDeclaredSpellings(side, primary);
    // Optional companions can supply targets even when the primary alone is
    // readable. Pass them on the first attempt; never discard them on success.
    records = WASM.openWithSidecars(primary.name, primary.bytes, side);
  } else {
    records = WASM.openBytes(primary.name, primary.bytes);
  }
  if (!Array.isArray(records) || records.length === 0) throw new Error("The reader returned an empty result.");
  return { probes, records, primaryName: primary.name };
}
