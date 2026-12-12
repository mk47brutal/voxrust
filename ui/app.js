// VoxRust UI. Every control maps to a Tauri command; nothing here fakes state.
const tauri = window.__TAURI__;
const invoke = tauri?.core.invoke;
const $ = (id) => document.getElementById(id);

// ---- Effect definitions: what the UI shows for each ChainParams section ----
const pct = (v) => `${Math.round(v * 100)}%`;
const db = (v) => `${v > 0 ? "+" : ""}${Number(v).toFixed(1)} dB`;
const st = (v) => `${v > 0 ? "+" : ""}${v} st`;
const EFFECTS = [
  { key: "robot", name: "Robot", desc: "Ring modulator and metallic comb", params: [
    { key: "frequencyHz", label: "Tone", min: 20, max: 400, step: 1, fmt: (v) => `${v} Hz` },
    { key: "metallic", label: "Metal", min: 0, max: 1, step: 0.01, fmt: pct }] },
  { key: "vocoder", name: "Vocoder", desc: "Your words on a synth note", params: [
    { key: "carrierHz", label: "Note", min: 40, max: 800, step: 1, fmt: (v) => `${v} Hz` },
    { key: "mix", label: "Mix", min: 0, max: 1, step: 0.01, fmt: pct }] },
  { key: "radio", name: "Radio", desc: "Walkie-talkie band", params: [
    { key: "drive", label: "Grit", min: 0, max: 1, step: 0.01, fmt: pct }] },
  { key: "megaphone", name: "Megaphone", desc: "Horn speaker, hard clipped", params: [
    { key: "drive", label: "Drive", min: 0, max: 1, step: 0.01, fmt: pct }] },
  { key: "distortion", name: "Distortion", desc: "Overdrive", params: [
    { key: "drive", label: "Drive", min: 0, max: 1, step: 0.01, fmt: pct },
    { key: "tone", label: "Tone", min: 0, max: 1, step: 0.01, fmt: pct },
    { key: "mix", label: "Mix", min: 0, max: 1, step: 0.01, fmt: pct }] },
  { key: "chorus", name: "Chorus", desc: "Several of you at once", params: [
    { key: "rateHz", label: "Rate", min: 0.05, max: 5, step: 0.05, fmt: (v) => `${v} Hz` },
    { key: "depth", label: "Depth", min: 0, max: 1, step: 0.01, fmt: pct },
    { key: "mix", label: "Mix", min: 0, max: 1, step: 0.01, fmt: pct }] },
  { key: "flanger", name: "Flanger", desc: "Sweeping jet sound", params: [
    { key: "rateHz", label: "Rate", min: 0.05, max: 5, step: 0.05, fmt: (v) => `${v} Hz` },
    { key: "depth", label: "Depth", min: 0, max: 1, step: 0.01, fmt: pct },
    { key: "feedback", label: "Feedback", min: 0, max: 0.9, step: 0.01, fmt: pct },
    { key: "mix", label: "Mix", min: 0, max: 1, step: 0.01, fmt: pct }] },
  { key: "echo", name: "Echo", desc: "Repeats", params: [
    { key: "timeMs", label: "Time", min: 20, max: 1000, step: 5, fmt: (v) => `${v} ms` },
    { key: "feedback", label: "Repeats", min: 0, max: 0.9, step: 0.01, fmt: pct },
    { key: "mix", label: "Mix", min: 0, max: 1, step: 0.01, fmt: pct }] },
  { key: "reverb", name: "Reverb", desc: "Room or hall", params: [
    { key: "size", label: "Size", min: 0, max: 1, step: 0.01, fmt: pct },
    { key: "damping", label: "Damping", min: 0, max: 1, step: 0.01, fmt: pct },
    { key: "mix", label: "Mix", min: 0, max: 1, step: 0.01, fmt: pct }] },
];
const DYNAMICS = [
  { path: ["gate"], name: "Noise gate", desc: "Mutes background noise between words", params: [
    { key: "thresholdDb", label: "Threshold", min: -90, max: 0, step: 1, fmt: db },
    { key: "releaseMs", label: "Release", min: 10, max: 2000, step: 10, fmt: (v) => `${v} ms` }] },
  { path: ["eq"], name: "EQ", desc: "Bass, presence and air", params: [
    { key: "lowDb", label: "Low", min: -15, max: 15, step: 0.5, fmt: db },
    { key: "midDb", label: "Mid", min: -15, max: 15, step: 0.5, fmt: db },
    { key: "highDb", label: "High", min: -15, max: 15, step: 0.5, fmt: db }] },
  { path: ["compressor"], name: "Compressor", desc: "Evens out loud and quiet words", params: [
    { key: "thresholdDb", label: "Threshold", min: -60, max: 0, step: 1, fmt: db },
    { key: "ratio", label: "Ratio", min: 1, max: 20, step: 0.5, fmt: (v) => `${v}:1` },
    { key: "makeupDb", label: "Makeup", min: 0, max: 24, step: 0.5, fmt: db }] },
];

// ---- State ----
const S = { snapshot: null, params: null, voices: [], devices: { inputs: [], outputs: [] }, status: null, mic: null, models: [] };
let clipHold = { in: 0, out: 0 };

function banner(text, kind = "info") {
  const b = $("banner");
  if (!text) { b.hidden = true; return; }
  b.textContent = text;
  b.className = `banner ${kind === "error" ? "error" : ""}`;
  b.hidden = false;
}

async function call(cmd, args) {
  try { return await invoke(cmd, args); }
  catch (e) { banner(String(e), "error"); throw e; }
}

// ---- Presets sidebar ----
function hotkeyFor(presetId) {
  const h = S.snapshot.settings.hotkeys.find((k) => k.action.type === "preset" && k.action.preset === presetId);
  return S.snapshot.settings.hotkeysEnabled && h ? h.shortcut : "";
}

function renderPresets() {
  const list = $("presetList");
  const cur = S.snapshot.current.presetId;
  const items = [];
  const builtins = S.snapshot.presets.filter((p) => p.builtin);
  const custom = S.snapshot.presets.filter((p) => !p.builtin);
  const make = (p) => {
    const li = document.createElement("li");
    li.className = "preset-item";
    li.setAttribute("role", "option");
    li.setAttribute("aria-selected", String(p.id === cur));
    li.tabIndex = 0;
    li.dataset.id = p.id;
    const name = Object.assign(document.createElement("span"), { className: "name", textContent: p.name });
    li.append(name);
    if (!p.builtin) {
      const acts = Object.assign(document.createElement("span"), { className: "item-actions" });
      const ren = Object.assign(document.createElement("button"), { type: "button", textContent: "Rename", title: "Rename" });
      ren.onclick = (e) => { e.stopPropagation(); renamePreset(p); };
      const del = Object.assign(document.createElement("button"), { type: "button", textContent: "Delete", title: "Delete" });
      del.onclick = (e) => { e.stopPropagation(); deletePreset(p); };
      acts.append(ren, del);
      li.append(acts);
    }
    const key = hotkeyFor(p.id);
    if (key) li.append(Object.assign(document.createElement("kbd"), { textContent: key }));
    li.onclick = () => loadPreset(p.id);
    li.onkeydown = (e) => { if (e.key === "Enter" || e.key === " ") { e.preventDefault(); loadPreset(p.id); } };
    return li;
  };
  items.push(...builtins.map(make));
  if (custom.length) {
    items.push(Object.assign(document.createElement("li"), { className: "list-label", textContent: "Your presets" }));
    items.push(...custom.map(make));
  }
  list.replaceChildren(...items);
}

async function loadPreset(id) {
  const cur = await call("load_preset", { id });
  S.snapshot.current = cur;
  S.params = structuredClone(cur.params);
  renderAll();
}

function promptName(label, initial) {
  const dlg = $("nameDialog");
  $("nameDialogLabel").textContent = label;
  $("nameInput").value = initial;
  dlg.returnValue = "";
  dlg.showModal();
  $("nameInput").select();
  return new Promise((resolve) => {
    dlg.addEventListener("close", () => resolve(dlg.returnValue === "ok" ? $("nameInput").value.trim() : null), { once: true });
  });
}

async function refreshPresets() {
  S.snapshot.presets = await call("list_presets");
  renderPresets();
}

async function saveAs() {
  const base = currentPreset()?.name ?? "My voice";
  const name = await promptName("Save as a new preset", currentPreset()?.builtin ? `${base} (mine)` : base);
  if (!name) return;
  const p = await call("save_preset_as", { name });
  S.snapshot.current = { presetId: p.id, params: S.params, dirty: false };
  await refreshPresets();
  renderTopbar();
}

async function save() {
  await call("save_preset");
  S.snapshot.current.dirty = false;
  await refreshPresets();
  renderTopbar();
}

async function renamePreset(p) {
  const name = await promptName("Rename preset", p.name);
  if (!name) return;
  await call("rename_preset", { id: p.id, name });
  await refreshPresets();
  renderTopbar();
}

async function deletePreset(p) {
  if (!confirm(`Delete "${p.name}"? This can't be undone.`)) return;
  await call("delete_preset", { id: p.id });
  const snap = await call("get_snapshot");
  S.snapshot = snap;
  S.params = structuredClone(snap.current.params);
  renderAll();
}

async function resetPreset() {
  const cur = await call("reset_preset");
  S.snapshot.current = cur;
  S.params = structuredClone(cur.params);
  renderAll();
}

const currentPreset = () => S.snapshot.presets.find((p) => p.id === S.snapshot.current.presetId);

// ---- Parameter editing ----
let sendTimer = null;
function paramsChanged() {
  clearTimeout(sendTimer);
  sendTimer = setTimeout(async () => {
    const cur = await call("set_params", { params: S.params });
    S.snapshot.current = cur;
    renderTopbar();
  }, 40);
}

function slider(def, obj, onChange) {
  const label = document.createElement("label");
  label.className = "slider-row";
  const name = Object.assign(document.createElement("span"), { textContent: def.label });
  const input = Object.assign(document.createElement("input"), { type: "range", min: def.min, max: def.max, step: def.step });
  input.value = obj[def.key];
  const out = Object.assign(document.createElement("output"), { textContent: def.fmt(Number(obj[def.key])) });
  input.oninput = () => {
    obj[def.key] = Number(input.value);
    out.textContent = def.fmt(obj[def.key]);
    onChange?.();
    paramsChanged();
  };
  label.append(name, input, out);
  return label;
}

function effectRow(def, section) {
  const li = document.createElement("li");
  li.className = `row ${section.enabled ? "on" : ""}`;
  const head = Object.assign(document.createElement("div"), { className: "row-head" });
  const sw = document.createElement("label");
  sw.className = "switch";
  const box = Object.assign(document.createElement("input"), { type: "checkbox", checked: section.enabled });
  box.setAttribute("aria-label", `${def.name} on`);
  sw.append(box, document.createElement("span"));
  box.onchange = () => {
    section.enabled = box.checked;
    li.classList.toggle("on", box.checked);
    paramsChanged();
  };
  head.append(sw,
    Object.assign(document.createElement("span"), { className: "title", textContent: def.name }),
    Object.assign(document.createElement("span"), { className: "desc", textContent: def.desc }));
  if (def.extra) head.append(def.extra);
  const body = Object.assign(document.createElement("div"), { className: "row-body" });
  body.append(...def.params.map((p) => slider(p, section)));
  li.append(head, body);
  return li;
}

function renderControls() {
  const p = S.params;
  // Gains and voice sliders (static in HTML).
  const bind = (id, get, set, fmt) => {
    const el = $(id), out = $(`${id}Out`);
    el.value = get();
    out.textContent = fmt(get());
    el.oninput = () => { set(Number(el.value)); out.textContent = fmt(Number(el.value)); paramsChanged(); };
  };
  bind("inputGain", () => p.inputGainDb, (v) => (p.inputGainDb = v), db);
  bind("outputGain", () => p.outputGainDb, (v) => (p.outputGainDb = v), db);
  bind("pitch", () => p.voice.pitchSemitones, (v) => (p.voice.pitchSemitones = v), st);
  bind("formant", () => p.voice.formantSemitones, (v) => (p.voice.formantSemitones = v), st);
  bind("mix", () => p.mix, (v) => (p.mix = v), (v) => `${Math.round(v * 100)}%`);

  const chips = S.voices.map((v) => {
    const b = Object.assign(document.createElement("button"), { type: "button", className: "chip", textContent: v.label, title: v.description });
    b.setAttribute("role", "radio");
    b.setAttribute("aria-checked", String(p.voice.preset === v.id));
    b.onclick = () => {
      p.voice.preset = v.id;
      for (const c of $("voiceChips").children) c.setAttribute("aria-checked", String(c === b));
      paramsChanged();
    };
    return b;
  });
  $("voiceChips").replaceChildren(...chips);

  $("effectRows").replaceChildren(...EFFECTS.map((d) => effectRow(d, p.effects[d.key])));
  const gateLamp = Object.assign(document.createElement("span"), { className: "extra", id: "gateLamp" });
  const compLamp = Object.assign(document.createElement("span"), { className: "extra", id: "compLamp" });
  $("dynamicsRows").replaceChildren(...DYNAMICS.map((d) => {
    const extra = d.path[0] === "gate" ? gateLamp : d.path[0] === "compressor" ? compLamp : null;
    return effectRow({ ...d, extra }, p[d.path[0]]);
  }));
}

function renderTopbar() {
  const cur = S.snapshot.current;
  const preset = currentPreset();
  $("presetName").textContent = preset?.name ?? "Unsaved preset";
  $("dirtyMark").hidden = !cur.dirty;
  $("saveBtn").disabled = !preset || preset.builtin || !cur.dirty;
  $("saveBtn").title = preset?.builtin ? "Built-in presets can't be overwritten; use Save as" : "";
  $("resetBtn").disabled = !preset || !cur.dirty;
  const running = S.snapshot.running;
  $("powerBtn").setAttribute("aria-pressed", String(running));
  $("powerLabel").textContent = running ? "Processing" : "Start processing";
  $("bypassBtn").setAttribute("aria-pressed", String(S.snapshot.bypass));
  for (const li of $("presetList").querySelectorAll(".preset-item")) {
    li.setAttribute("aria-selected", String(li.dataset.id === cur.presetId));
  }
}

function renderAll() {
  renderPresets();
  renderControls();
  renderTopbar();
}

// ---- Devices ----
function fillSelect(sel, items, first, value) {
  sel.replaceChildren(...(first ? [new Option(first, "")] : []), ...items.map((i) => new Option(i.label, i.value)));
  if (value != null && [...sel.options].some((o) => o.value === value)) sel.value = value;
}

function outputOptions() {
  const feed = S.mic?.feedDevice;
  const opts = S.devices.outputs.map((d) => ({ label: d.name === feed ? "VoxRust Mic" : d.name, value: d.name }));
  // Put the virtual mic first: it's where the voice should normally go.
  opts.sort((a, b) => (b.value === feed) - (a.value === feed));
  return opts;
}

function renderDevices() {
  const s = S.snapshot.settings;
  const ins = S.devices.inputs.map((d) => ({ label: d.isDefault ? `${d.name} (default)` : d.name, value: d.name }))
    .filter((o) => o.value !== S.mic?.micDevice);
  fillSelect($("inputDevice"), ins, "System default microphone", s.inputDevice ?? "");
  fillSelect($("outputDevice"), outputOptions(), "System default output", s.outputDevice ?? "");
  fillSelect($("setInput"), ins, "System default microphone", s.inputDevice ?? "");
  fillSelect($("setOutput"), outputOptions(), "System default output", s.outputDevice ?? "");
  const mons = S.devices.outputs.filter((d) => d.name !== S.mic?.feedDevice).map((d) => ({ label: d.name, value: d.name }));
  fillSelect($("setMonitor"), mons, "None", s.monitorDevice ?? "");
  $("monitorToggle").checked = s.monitorEnabled;
  $("monitorWrap").title = s.monitorDevice ? `Plays on ${s.monitorDevice}` : "Choose a monitor device in Settings first";
  $("monitorToggle").disabled = !s.monitorDevice;
}

async function saveDevicePatch(patch) {
  const settings = { ...S.snapshot.settings, ...patch };
  S.snapshot.settings = await call("update_settings", { settings });
  renderDevices();
}

// ---- Virtual mic ----
const MIC_STATE_LABEL = {
  ready: "VoxRust Mic ready",
  notRenamed: "VoxRust Mic needs renaming",
  disabled: "VoxRust Mic is disabled",
  rebootRequired: "Reboot to finish setup",
  notPresent: "VoxRust Mic not showing up",
  notInstalled: "VoxRust Mic not installed",
  unsupported: "Virtual mic: Windows only",
};

async function refreshMic() {
  const [status, dx] = await Promise.all([
    call("virtual_mic_status"),
    call("diagnose_virtual_mic"),
  ]);
  S.mic = status;
  S.mic.ready = status.installed && status.named;
  S.micDx = dx;
  const outName = S.snapshot.settings.outputDevice;
  const sendingToMic = S.mic.feedDevice && outName === S.mic.feedDevice;

  const el = $("micState");
  el.className = "mic-state";
  if (dx.state === "ready" && sendingToMic) {
    el.textContent = "Sending to VoxRust Mic";
    el.classList.add("ready");
  } else {
    el.textContent = MIC_STATE_LABEL[dx.state] ?? "VoxRust Mic";
    if (dx.state === "ready") el.classList.add("ready");
    else if (["disabled", "rebootRequired", "notPresent"].includes(dx.state)) el.classList.add("warn");
  }

  // The verdict carries both what's wrong and the exact fix.
  $("micDetail").textContent = dx.fix ? `${dx.detail} ${dx.fix}` : dx.detail;
  const btn = $("micSetupBtn");
  btn.hidden = !dx.canSetup;
  btn.textContent = dx.state === "notRenamed" ? "Rename to VoxRust Mic" : "Set up VoxRust Mic";
}

async function setupMic() {
  $("micSetupBtn").disabled = true;
  $("micDetail").textContent = "Approve the Windows prompts to continue…";
  try {
    const status = await call("setup_virtual_mic");
    S.devices = await call("list_devices");
    if (status.installed && status.named && status.feedDevice) {
      await saveDevicePatch({ outputDevice: status.feedDevice });
    }
  } catch { /* banner shows the error */ }
  $("micSetupBtn").disabled = false;
  await refreshMic();
  renderDevices();
}

// ---- Mic test & auto-tune ----
const wait = (ms) => new Promise((r) => setTimeout(r, ms));

async function countdown(prefix, secs) {
  for (let i = secs; i >= 1; i--) {
    $("micTestStatus").textContent = `${prefix} ${i}…`;
    await wait(1000);
  }
}

async function runMicTest() {
  if (S.status?.running) {
    $("micTestStatus").textContent = "Stop processing first, then run the test.";
    return;
  }
  const btn = $("micTestBtn");
  btn.disabled = true;
  $("micTestResults").hidden = true;
  const device = S.snapshot.settings.inputDevice || null;
  const devName =
    S.snapshot.settings.inputDevice ||
    S.devices?.inputs?.find((d) => d.default)?.name ||
    "";
  try {
    await countdown("Stay silent —", 3);
    $("micTestStatus").textContent = "Measuring the room…";
    const noise = await call("measure_input", { device, seconds: 1.5 });

    await countdown("Now talk normally in", 3);
    $("micTestStatus").textContent = "Listening — keep talking…";
    const speech = await call("measure_input", { device, seconds: 3.5 });

    const rec = await call("recommend_audio", {
      noise,
      speech,
      deviceName: devName,
      latency: S.snapshot.settings.audio.latency,
    });
    S.micRec = rec;
    renderMicTest(rec);
    $("micTestStatus").textContent = "Done. Review and apply.";
  } catch (e) {
    $("micTestStatus").textContent = String(e);
  } finally {
    btn.disabled = false;
  }
}

function renderMicTest(rec) {
  const notes = $("micTestNotes");
  const warns = $("micTestWarnings");
  notes.innerHTML = "";
  warns.innerHTML = "";
  for (const n of rec.notes) {
    const li = document.createElement("li");
    li.textContent = n;
    notes.appendChild(li);
  }
  for (const w of rec.warnings) {
    const li = document.createElement("li");
    li.textContent = w;
    warns.appendChild(li);
  }
  $("micTestResults").hidden = false;
}

async function applyMicTest() {
  const rec = S.micRec;
  if (!rec) return;
  // Input stage lives in the current preset's parameters.
  S.params.inputGainDb = rec.inputGainDb;
  S.params.gate.enabled = rec.gateEnabled;
  if (rec.gateEnabled) S.params.gate.thresholdDb = rec.gateThresholdDb;
  if (rec.eqEnabled) {
    S.params.eq.enabled = true;
    S.params.eq.lowDb = rec.eqLowDb;
  }
  S.snapshot.current = await call("set_params", { params: S.params });

  // Sample rate and latency are device-wide settings.
  const settings = {
    ...S.snapshot.settings,
    audio: {
      ...S.snapshot.settings.audio,
      sampleRate: rec.sampleRate ?? S.snapshot.settings.audio.sampleRate,
      latency: rec.latency,
    },
  };
  S.snapshot.settings = await call("update_settings", { settings });

  renderAll();
  renderSettings();
  renderDevices();
  $("micTestStatus").textContent =
    "Applied to the current preset and your audio settings. Start processing to hear it.";
  $("micTestResults").hidden = true;
}

// ---- Engine ----
const toDb = (peak) => 20 * Math.log10(Math.max(peak, 1e-6));
// -60 dB .. 0 dB across the meter; -12 dB at 80%, -3 dB at 95%.
const meterPos = (peak) => {
  const d = toDb(peak);
  if (d <= -60) return 0;
  if (d <= -12) return ((d + 60) / 48) * 80;
  if (d <= -3) return 80 + ((d + 12) / 9) * 15;
  return Math.min(100, 95 + ((d + 3) / 3) * 5);
};

function renderStatus(s) {
  const now = performance.now();
  $("inMeter").style.clipPath = `inset(0 ${100 - meterPos(s.meters.inputPeak)}% 0 0)`;
  $("outMeter").style.clipPath = `inset(0 ${100 - meterPos(s.meters.outputPeak)}% 0 0)`;
  if (s.meters.inputClipped) clipHold.in = now + 1500;
  if (s.meters.outputClipped) clipHold.out = now + 1500;
  $("inClip").classList.toggle("on", now < clipHold.in);
  $("outClip").classList.toggle("on", now < clipHold.out);

  const gate = $("gateLamp"), comp = $("compLamp");
  if (gate) gate.textContent = S.params.gate.enabled && s.running ? (s.meters.gateOpen ? "Open" : "Closed") : "";
  if (comp) comp.textContent = S.params.compressor.enabled && s.running ? `${s.meters.compressorDb.toFixed(1)} dB` : "";

  const power = $("powerBtn");
  power.classList.toggle("reconnecting", s.state === "reconnecting");
  if (s.state === "reconnecting") {
    $("powerLabel").textContent = "Reconnecting";
    banner(s.message ?? "An audio device disconnected. Reconnecting…");
  } else if ($("banner").textContent.startsWith("Waiting") || $("banner").textContent.includes("disconnected")) {
    banner(null);
  }

  if (!s.running) { $("statusLine").textContent = "Stopped"; return; }
  const i = s.info;
  const parts = [
    `${i.inputDevice} → ${i.outputDevice}`,
    `${(i.inputRate / 1000).toFixed(1)} kHz`,
    `~${Math.round(s.latencyMs)} ms latency`,
  ];
  if (s.underrunMs > 0) parts.push(`${Math.round(s.underrunMs)} ms gaps`);
  if (s.reconnects > 0) parts.push(`reconnected ${s.reconnects}×`);
  if (s.muted) parts.push("push-to-talk: silent");
  $("statusLine").textContent = parts.join("   ");
}

let pollTimer = null;
async function poll() {
  try {
    const s = await invoke("engine_status");
    S.status = s;
    if (s.running !== S.snapshot.running) { S.snapshot.running = s.running; renderTopbar(); }
    renderStatus(s);
  } catch { /* ignore transient */ }
}

function startPolling() {
  clearInterval(pollTimer);
  pollTimer = setInterval(poll, 80);
}

async function togglePower() {
  $("powerBtn").disabled = true;
  try {
    if (S.snapshot.running) {
      await call("stop_engine");
      S.snapshot.running = false;
      renderStatus({ running: false, meters: { inputPeak: 0, outputPeak: 0 }, state: "stopped" });
    } else {
      const model = $("modelSelect").value ? { path: $("modelSelect").value } : null;
      const st = await call("start_engine", { model });
      S.snapshot.running = st.running;
      banner(st.info?.notes?.length ? st.info.notes.join(". ") : null);
    }
  } finally {
    $("powerBtn").disabled = false;
    renderTopbar();
  }
}

// ---- Preview ----
async function preview() {
  const btn = $("previewBtn");
  btn.disabled = true;
  try {
    const r = await call("preview_voice", { seconds: 3 });
    $("previewStatus").textContent = r.inputPeak < 0.01 ? "Your microphone was silent. Check the input device." : `Played on ${r.playedOn}.`;
  } catch { $("previewStatus").textContent = ""; }
  btn.disabled = false;
  btn.textContent = "Preview 3 s";
}

// ---- Settings ----
const ACTIONS = () => [
  ...S.snapshot.presets.map((p) => ({ label: `Preset: ${p.name}`, value: JSON.stringify({ type: "preset", preset: p.id }) })),
  { label: "Bypass on/off", value: JSON.stringify({ type: "bypass" }) },
  { label: "Push-to-talk (hold)", value: JSON.stringify({ type: "pushToTalk" }) },
  { label: "Start/stop processing", value: JSON.stringify({ type: "toggleProcessing" }) },
];

let draftHotkeys = [];
function keyName(e) {
  const mods = [];
  if (e.ctrlKey) mods.push("Ctrl");
  if (e.altKey) mods.push("Alt");
  if (e.shiftKey) mods.push("Shift");
  if (e.metaKey) mods.push("Super");
  if (["Control", "Alt", "Shift", "Meta"].includes(e.key)) return null;
  let code = e.code;
  if (code.startsWith("Key")) code = code.slice(3);
  else if (code.startsWith("Digit")) code = code.slice(5);
  return [...mods, code].join("+");
}

function renderHotkeys() {
  const rows = draftHotkeys.map((h, i) => {
    const tr = document.createElement("tr");
    const sel = document.createElement("select");
    fillSelect(sel, ACTIONS(), null, JSON.stringify(h.action));
    sel.onchange = () => (h.action = JSON.parse(sel.value));
    const keyBtn = Object.assign(document.createElement("button"), { type: "button", className: "key-btn", textContent: h.shortcut || "Set key" });
    keyBtn.onclick = () => {
      keyBtn.classList.add("listening");
      keyBtn.textContent = "Press a key…";
      const onKey = (e) => {
        e.preventDefault();
        if (e.key === "Escape") { done(); return; }
        const name = keyName(e);
        if (!name) return;
        h.shortcut = name;
        done();
      };
      const done = () => { window.removeEventListener("keydown", onKey, true); keyBtn.classList.remove("listening"); keyBtn.textContent = h.shortcut || "Set key"; };
      window.addEventListener("keydown", onKey, true);
    };
    const del = Object.assign(document.createElement("button"), { type: "button", className: "icon-btn", textContent: "×", title: "Remove hotkey" });
    del.setAttribute("aria-label", "Remove hotkey");
    del.onclick = () => { draftHotkeys.splice(i, 1); renderHotkeys(); };
    tr.append(...[sel, keyBtn, del].map((el) => { const td = document.createElement("td"); td.append(el); return td; }));
    return tr;
  });
  $("hotkeyRows").replaceChildren(...rows);
}

function renderSettings() {
  const s = S.snapshot.settings;
  $("setRate").value = s.audio.sampleRate ?? "";
  $("setBuffer").value = s.audio.bufferFrames ?? "";
  $("setLatency").value = s.audio.latency;
  $("setHotkeysOn").checked = s.hotkeysEnabled;
  $("setPtt").checked = s.pushToTalk;
  $("setAutostart").checked = s.startWithWindows;
  $("setTray").checked = s.minimizeToTray;
  $("setAutoProcess").checked = s.autoStartProcessing;
  $("setRememberPreset").checked = s.rememberPreset;
  $("setRememberDevices").checked = s.rememberDevices;
  $("presetDir").textContent = S.snapshot.presetDir;
  draftHotkeys = structuredClone(s.hotkeys);
  renderHotkeys();
  const notes = S.status?.info?.notes ?? [];
  $("audioNotes").textContent = notes.join(". ");
}

async function saveSettings() {
  const num = (v) => (v === "" ? null : Number(v));
  const settings = {
    ...S.snapshot.settings,
    inputDevice: $("setInput").value || null,
    outputDevice: $("setOutput").value || null,
    monitorDevice: $("setMonitor").value || null,
    audio: { sampleRate: num($("setRate").value), bufferFrames: num($("setBuffer").value), latency: $("setLatency").value },
    hotkeys: draftHotkeys,
    hotkeysEnabled: $("setHotkeysOn").checked,
    pushToTalk: $("setPtt").checked,
    startWithWindows: $("setAutostart").checked,
    minimizeToTray: $("setTray").checked,
    autoStartProcessing: $("setAutoProcess").checked,
    rememberPreset: $("setRememberPreset").checked,
    rememberDevices: $("setRememberDevices").checked,
  };
  try {
    S.snapshot.settings = await call("update_settings", { settings });
    $("settingsMsg").textContent = S.snapshot.running ? "Saved. Audio restarted with the new settings." : "Saved.";
    banner(null);
    renderDevices();
    renderPresets();
    await refreshMic();
  } catch (e) {
    $("settingsMsg").textContent = String(e);
  }
}

async function refreshModels(extra) {
  const models = await call("list_models");
  const items = models.map((m) => ({ label: m.name, value: m.path }));
  if (extra && !items.some((i) => i.value === extra)) items.push({ label: extra.split(/[\\/]/).pop(), value: extra });
  fillSelect($("modelSelect"), items, "None: built-in processing only", extra ?? $("modelSelect").value);
}

// ---- Wiring ----
function showView(name) {
  for (const t of document.querySelectorAll(".view-tab")) t.classList.toggle("active", t.dataset.view === name);
  $("studioView").hidden = name !== "studio";
  $("settingsView").hidden = name !== "settings";
  if (name === "settings") { renderSettings(); $("settingsMsg").textContent = ""; }
}

async function presetMenu(act) {
  $("presetMenu").hidden = true;
  if (act === "import" ) {
    const added = await call("import_presets");
    if (added.length) { await refreshPresets(); banner(`Imported ${added.length} preset${added.length > 1 ? "s" : ""}.`); }
  } else if (act === "export") {
    const n = await call("export_presets", { ids: [] });
    if (n != null) banner(`Exported ${n} preset${n === 1 ? "" : "s"}.`);
  } else if (act === "folder") {
    await call("open_preset_folder");
  }
}

async function refreshFromBackend() {
  const snap = await call("get_snapshot");
  const presetChanged = snap.current.presetId !== S.snapshot.current.presetId || JSON.stringify(snap.current.params) !== JSON.stringify(S.params);
  S.snapshot = snap;
  if (presetChanged) { S.params = structuredClone(snap.current.params); renderControls(); renderPresets(); }
  renderTopbar();
}

async function init() {
  if (!invoke) {
    document.body.innerHTML = "<p style='padding:24px'>Open VoxRust in the desktop app.</p>";
    return;
  }
  S.snapshot = await call("get_snapshot");
  S.params = structuredClone(S.snapshot.current.params);
  [S.voices, S.devices] = await Promise.all([call("list_voices"), call("list_devices")]);
  await refreshMic();
  renderAll();
  renderDevices();
  refreshModels();
  startPolling();

  $("powerBtn").onclick = togglePower;
  $("bypassBtn").onclick = async () => { const on = !S.snapshot.bypass; await call("set_bypass", { on }); S.snapshot.bypass = on; renderTopbar(); };
  $("saveAsBtn").onclick = saveAs;
  $("saveBtn").onclick = save;
  $("resetBtn").onclick = resetPreset;
  $("previewBtn").onclick = preview;
  $("nameCancel").onclick = () => $("nameDialog").close("cancel");
  $("inputDevice").onchange = (e) => saveDevicePatch({ inputDevice: e.target.value || null });
  $("outputDevice").onchange = async (e) => { await saveDevicePatch({ outputDevice: e.target.value || null }); refreshMic(); };
  $("monitorToggle").onchange = (e) => { S.snapshot.settings.monitorEnabled = e.target.checked; call("set_monitor", { on: e.target.checked }); };
  $("micSetupBtn").onclick = setupMic;
  $("micTestBtn").onclick = runMicTest;
  $("micTestApply").onclick = applyMicTest;
  $("micTestRetry").onclick = runMicTest;
  $("cableLink").onclick = () => call("open_cable_homepage");
  $("saveSettings").onclick = saveSettings;
  $("addHotkey").onclick = () => { draftHotkeys.push({ shortcut: "", action: { type: "bypass" } }); renderHotkeys(); };
  $("changePresetDir").onclick = async () => {
    const dir = await call("pick_folder");
    if (dir) { S.snapshot.settings.presetDir = dir; await saveSettings(); S.snapshot = await call("get_snapshot"); renderSettings(); renderPresets(); }
  };
  $("importBtn2").onclick = () => presetMenu("import");
  $("exportBtn2").onclick = () => presetMenu("export");
  $("browseModel").onclick = async () => { const p = await call("pick_model"); if (p) refreshModels(p); };
  for (const t of document.querySelectorAll(".view-tab")) t.onclick = () => showView(t.dataset.view);

  $("presetMenuBtn").onclick = (e) => { e.stopPropagation(); $("presetMenu").hidden = !$("presetMenu").hidden; };
  for (const b of $("presetMenu").querySelectorAll("button")) b.onclick = () => presetMenu(b.dataset.act);
  document.addEventListener("click", () => ($("presetMenu").hidden = true));

  // Keyboard: Ctrl+S save, Ctrl+B bypass, Space start/stop (when not typing).
  document.addEventListener("keydown", (e) => {
    const typing = ["INPUT", "SELECT", "TEXTAREA"].includes(document.activeElement?.tagName) && document.activeElement.type !== "range";
    if (e.ctrlKey && e.key.toLowerCase() === "s") { e.preventDefault(); $("saveBtn").disabled ? saveAs() : save(); }
    else if (e.ctrlKey && e.key.toLowerCase() === "b") { e.preventDefault(); $("bypassBtn").click(); }
  });

  tauri.event.listen("state-changed", refreshFromBackend);
  tauri.event.listen("preview", (e) => {
    const rec = e.payload.phase === "recording";
    $("previewBtn").textContent = rec ? "Recording…" : "Playing…";
    $("previewStatus").textContent = rec ? "Speak now" : "";
  });
}

init();
