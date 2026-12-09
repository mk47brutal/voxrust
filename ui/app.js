// VoxRust control surface. Talks to the Rust engine through Tauri commands.
const tauri = window.__TAURI__;
const invoke = tauri ? tauri.core.invoke : null;

const $ = (id) => document.getElementById(id);
const el = {
  start: $("startButton"), stop: $("stopButton"), refresh: $("refreshDevices"),
  input: $("inputDevice"), output: $("outputDevice"), inputRate: $("inputRate"), outputRate: $("outputRate"),
  model: $("modelSelect"), browse: $("browseModel"), modelBadge: $("modelBadge"), modelsHint: $("modelsHint"),
  modelSettings: $("modelSettings"), modelRate: $("modelRate"), modelOutRate: $("modelOutRate"), chunkMs: $("chunkMs"),
  title: $("sessionTitle"), status: $("sessionStatus"), message: $("sessionMessage"),
  level: $("level"), latency: $("latency"), inference: $("inference"), buffered: $("buffered"),
  dropped: $("dropped"), underruns: $("underruns"),
  voiceGrid: $("voiceGrid"), voiceBadge: $("voiceBadge"), pitch: $("pitch"), pitchValue: $("pitchValue"),
  pitchReset: $("pitchReset"),
  formant: $("formant"), formantValue: $("formantValue"), formantReset: $("formantReset"),
  micTitle: $("micTitle"), micMessage: $("micMessage"), micStatus: $("micStatus"), micSetup: $("micSetup"),
  cableLink: $("cableLink"),
  previewButton: $("previewButton"), previewProgress: $("previewProgress"), previewStatus: $("previewStatus"),
};

let mic = null; // MicStatus from Rust
const MIC_VALUE = "__voxrust_mic__";

let voices = [];
let currentPreset = "natural";

const SETTINGS_KEY = "voxrust.settings";
let devices = { inputs: [], outputs: [] };
let pollTimer = null;

function loadSettings() {
  try { return JSON.parse(localStorage.getItem(SETTINGS_KEY)) || {}; } catch { return {}; }
}
function saveSettings() {
  try {
    localStorage.setItem(SETTINGS_KEY, JSON.stringify({
      input: el.input.value, output: el.output.value, model: el.model.value,
      modelRate: el.modelRate.value, modelOutRate: el.modelOutRate.value, chunkMs: el.chunkMs.value,
      voice: currentPreset, pitch: el.pitch.value, formant: el.formant.value,
    }));
  } catch { /* storage unavailable */ }
}

const khz = (hz) => (hz ? `${(hz / 1000).toFixed(hz % 1000 ? 1 : 0)} kHz` : "—");
const ms = (v) => `${v.toFixed(v < 10 ? 1 : 0)} ms`;

function fillSelect(select, items, firstLabel, wanted) {
  select.replaceChildren(new Option(firstLabel, ""));
  for (const item of items) select.add(new Option(item.label, item.value));
  if (wanted && [...select.options].some((o) => o.value === wanted)) select.value = wanted;
}

function showRates() {
  const pick = (list, name) => list.find((d) => d.name === name) || list.find((d) => d.is_default);
  el.inputRate.textContent = khz(pick(devices.inputs, el.input.value)?.sample_rate);
  el.outputRate.textContent = khz(pick(devices.outputs, outputDeviceName() ?? "")?.sample_rate);
}

async function refreshDevices() {
  const saved = loadSettings();
  devices = await invoke("list_devices");
  const opts = (list) => list.map((d) => ({ label: d.is_default ? `${d.name} (default)` : d.name, value: d.name }));
  fillSelect(el.input, opts(devices.inputs), "System default", el.input.value || saved.input);
  let outputs = opts(devices.outputs.filter((d) => d.name !== mic?.feedDevice));
  if (mic?.feedDevice) outputs = [{ label: mic.named ? "VoxRust Mic (recommended)" : "VB-CABLE (rename pending)", value: MIC_VALUE }, ...outputs];
  // First run with a working mic: send output there by default.
  const wantedOut = el.output.value || saved.output || (mic?.ready ? MIC_VALUE : "");
  fillSelect(el.output, outputs, "System default", wantedOut);
  showRates();
}

async function refreshModels(extraPath) {
  const saved = loadSettings();
  const models = await invoke("list_models");
  const items = models.map((m) => ({ label: m.name, value: m.path }));
  const wanted = extraPath || el.model.value || saved.model;
  if (wanted && !items.some((i) => i.value === wanted)) {
    items.push({ label: wanted.split(/[\\/]/).pop().replace(/\.onnx$/i, ""), value: wanted });
  }
  fillSelect(el.model, items, "Passthrough (no conversion)", wanted);
  try { el.modelsHint.textContent = `Models folder: ${await invoke("models_folder")}`; } catch { /* optional */ }
  showModel();
}

function showModel() {
  const usingModel = el.model.value !== "";
  el.modelBadge.textContent = usingModel ? "ONNX" : "Passthrough";
  el.modelSettings.hidden = !usingModel;
}

function voiceSettings() {
  return {
    preset: currentPreset,
    pitchSemitones: Number(el.pitch.value) || 0,
    formantSemitones: Number(el.formant.value) || 0,
  };
}

function renderVoices() {
  el.voiceGrid.replaceChildren(...voices.map((v) => {
    const b = document.createElement("button");
    b.type = "button";
    b.className = "voice-card";
    b.setAttribute("role", "radio");
    b.dataset.id = v.id;
    const name = document.createElement("strong");
    name.textContent = v.label;
    const desc = document.createElement("span");
    desc.textContent = v.description;
    b.append(name, desc);
    b.addEventListener("click", () => selectVoice(v.id));
    return b;
  }));
  showVoice();
}

function showVoice() {
  for (const b of el.voiceGrid.children) {
    const on = b.dataset.id === currentPreset;
    b.classList.toggle("selected", on);
    b.setAttribute("aria-checked", String(on));
  }
  const label = voices.find((v) => v.id === currentPreset)?.label ?? "Natural";
  const signed = (v) => `${v > 0 ? "+" : ""}${v}`;
  const p = Number(el.pitch.value);
  const f = Number(el.formant.value);
  el.pitchValue.textContent = `${signed(p)} st`;
  el.formantValue.textContent = `${signed(f)} st`;
  const extras = [p ? `P${signed(p)}` : "", f ? `F${signed(f)}` : ""].filter(Boolean).join(" ");
  el.voiceBadge.textContent = extras ? `${label} ${extras}` : label;
}

// Push the voice to a running session; harmless when stopped.
let voiceTimer = null;
function applyVoice() {
  showVoice();
  saveSettings();
  clearTimeout(voiceTimer);
  voiceTimer = setTimeout(() => invoke("set_voice", { voice: voiceSettings() }).catch((e) => showError(String(e))), 60);
}

function selectVoice(id) {
  currentPreset = id;
  applyVoice();
}

function outputDeviceName() {
  if (el.output.value === MIC_VALUE) return mic?.feedDevice ?? null;
  return el.output.value || null;
}

async function refreshMic() {
  mic = await invoke("virtual_mic_status");
  mic.ready = mic.installed && mic.named;
  el.micSetup.hidden = true;
  el.micStatus.classList.remove("running", "error");
  if (!mic.supported) {
    el.micStatus.textContent = "Windows only";
    el.micMessage.textContent = "The virtual microphone is available on Windows.";
  } else if (mic.ready) {
    el.micStatus.textContent = "Ready";
    el.micStatus.classList.add("running");
    el.micMessage.textContent = "In Discord, OBS or Windows Sound settings, choose “VoxRust Mic” as your microphone. Keep the output below set to VoxRust Mic.";
  } else if (mic.installed) {
    el.micStatus.textContent = "Needs setup";
    el.micMessage.textContent = "VB-CABLE is installed. Set up to rename it to “VoxRust Mic” (asks for administrator permission once).";
    el.micSetup.hidden = false;
    el.micSetup.textContent = "Rename to VoxRust Mic";
  } else {
    el.micStatus.textContent = "Not installed";
    el.micMessage.textContent = "Create a “VoxRust Mic” that Discord, games and Windows can use. Windows will ask for administrator permission and to trust the VB-Audio driver.";
    el.micSetup.hidden = false;
    el.micSetup.textContent = "Set up VoxRust Mic";
  }
}

async function setupMic() {
  el.micSetup.disabled = true;
  el.micStatus.textContent = "Setting up…";
  el.micMessage.textContent = "Approve the Windows prompts to continue.";
  try {
    await invoke("setup_virtual_mic");
    await refreshMic();
    el.output.value = "";
    await refreshDevices();
    if (mic.ready) { el.output.value = MIC_VALUE; saveSettings(); showRates(); }
    else el.micMessage.textContent = "Setup finished, but VoxRust Mic is not visible yet. If VB-CABLE was just installed, restart Windows and press Set up again.";
  } catch (e) {
    el.micStatus.textContent = "Setup failed";
    el.micStatus.classList.add("error");
    el.micMessage.textContent = String(e);
  } finally {
    el.micSetup.disabled = false;
  }
}

let previewTimer = null;
async function previewVoice() {
  const seconds = 3;
  el.previewButton.disabled = true;
  try {
    const report = await invoke("preview_voice", { input: el.input.value || null, voice: voiceSettings(), seconds });
    el.previewStatus.textContent = report.inputPeak < 0.01
      ? "Your microphone was silent. Check the input device, then try again."
      : `Played on ${report.playedOn}. Press again to retry.`;
  } catch (e) {
    el.previewStatus.textContent = String(e);
  } finally {
    clearInterval(previewTimer);
    el.previewProgress.style.width = "0";
    el.previewButton.disabled = false;
    el.previewButton.textContent = "Preview voice";
  }
}

function onPreviewPhase(phase, seconds = 3) {
  clearInterval(previewTimer);
  const started = performance.now();
  const label = phase === "recording" ? "Recording… speak now" : "Playing back…";
  el.previewButton.textContent = phase === "recording" ? "Recording…" : "Playing…";
  el.previewProgress.classList.toggle("playing", phase === "playing");
  previewTimer = setInterval(() => {
    const t = Math.min(1, (performance.now() - started) / (seconds * 1000));
    el.previewProgress.style.width = `${t * 100}%`;
    el.previewStatus.textContent = phase === "recording" ? `${label} ${Math.max(0, seconds - (performance.now() - started) / 1000).toFixed(1)} s` : label;
  }, 50);
}

function buildConfig() {
  const config = { inputDevice: el.input.value || null, outputDevice: outputDeviceName(), model: null, voice: voiceSettings() };
  if (el.model.value) {
    config.model = {
      path: el.model.value,
      inputRate: Number(el.modelRate.value) || 16000,
      outputRate: Number(el.modelOutRate.value) || 16000,
      chunkMs: Number(el.chunkMs.value) || 20,
    };
  }
  return config;
}

function setRunning(running, info) {
  el.start.disabled = running;
  el.stop.disabled = !running;
  for (const c of [el.input, el.output, el.model, el.browse, el.refresh, el.modelRate, el.modelOutRate, el.chunkMs]) c.disabled = running;
  el.title.textContent = running ? info?.converter ?? "Processing" : "Not running";
  el.status.textContent = running ? "Running" : "Idle";
  el.status.classList.toggle("running", running);
  el.status.classList.remove("error");
  if (running && info) {
    el.message.textContent = `${info.inputDevice} → ${info.outputDevice}`;
    el.inputRate.textContent = khz(info.inputRate);
    el.outputRate.textContent = khz(info.outputRate);
  } else if (!running) {
    el.message.textContent = "Start a session to begin processing audio.";
    el.level.style.width = "0";
    el.latency.textContent = "— ms";
    for (const m of [el.inference, el.buffered, el.dropped, el.underruns]) m.textContent = "—";
  }
}

function showError(text) {
  el.status.textContent = "Error";
  el.status.classList.add("error");
  el.message.textContent = text;
}

async function poll() {
  try {
    const s = await invoke("engine_status");
    if (!s.running) return;
    // Perceptual level: map peak to a dB scale from -60 to 0.
    const db = 20 * Math.log10(Math.max(s.inputLevel, 1e-6));
    el.level.style.width = `${Math.max(0, Math.min(100, ((db + 60) / 60) * 100))}%`;
    el.latency.textContent = `~${Math.round(s.latencyMs)} ms`;
    el.inference.textContent = ms(s.inferenceMs);
    el.buffered.textContent = ms(s.bufferedMs);
    el.dropped.textContent = ms(s.droppedMs);
    el.underruns.textContent = ms(s.underrunMs);
    if (s.errors > 0) el.message.textContent = `${s.errors} conversion error(s) — check the model's input format.`;
  } catch (e) {
    showError(String(e));
  }
}

async function start() {
  saveSettings();
  el.start.disabled = true;
  el.message.textContent = "Starting…";
  try {
    const info = await invoke("start_engine", { config: buildConfig() });
    setRunning(true, info);
    clearInterval(pollTimer);
    pollTimer = setInterval(poll, 150);
  } catch (e) {
    setRunning(false);
    showError(String(e));
  }
}

async function stop() {
  clearInterval(pollTimer);
  try { await invoke("stop_engine"); } catch (e) { showError(String(e)); }
  setRunning(false);
}

async function browse() {
  const path = await invoke("pick_model");
  if (path) { await refreshModels(path); saveSettings(); }
}

async function init() {
  if (!invoke) {
    el.start.disabled = true;
    el.message.textContent = "Open VoxRust in the desktop app to control audio. (npm run tauri dev)";
    return;
  }
  const saved = loadSettings();
  if (saved.modelRate) el.modelRate.value = saved.modelRate;
  if (saved.modelOutRate) el.modelOutRate.value = saved.modelOutRate;
  if (saved.chunkMs) el.chunkMs.value = saved.chunkMs;
  if (saved.voice) currentPreset = saved.voice;
  if (saved.pitch) el.pitch.value = saved.pitch;
  el.pitch.addEventListener("input", applyVoice);
  el.micSetup.addEventListener("click", setupMic);
  el.cableLink.addEventListener("click", (e) => { e.preventDefault(); invoke("open_cable_homepage"); });
  el.previewButton.addEventListener("click", previewVoice);
  tauri.event.listen("preview", (e) => onPreviewPhase(e.payload.phase));
  el.pitchReset.addEventListener("click", () => { el.pitch.value = "0"; applyVoice(); });
  if (saved.formant) el.formant.value = saved.formant;
  el.formant.addEventListener("input", applyVoice);
  el.formantReset.addEventListener("click", () => { el.formant.value = "0"; applyVoice(); });

  el.start.addEventListener("click", start);
  el.stop.addEventListener("click", stop);
  el.refresh.addEventListener("click", () => refreshMic().then(refreshDevices).catch((e) => showError(String(e))));
  el.browse.addEventListener("click", () => browse().catch((e) => showError(String(e))));
  el.input.addEventListener("change", () => { showRates(); saveSettings(); });
  el.output.addEventListener("change", () => { showRates(); saveSettings(); });
  el.model.addEventListener("change", () => { showModel(); saveSettings(); });
  for (const i of [el.modelRate, el.modelOutRate, el.chunkMs]) i.addEventListener("change", saveSettings);

  try {
    voices = await invoke("list_voices");
    if (!voices.some((v) => v.id === currentPreset)) currentPreset = "natural";
    renderVoices();
    await refreshMic().catch((e) => { el.micMessage.textContent = String(e); });
    await Promise.all([refreshDevices(), refreshModels()]);
    const s = await invoke("engine_status");
    if (s.running) {
      if (s.voice) {
        currentPreset = s.voice.preset;
        el.pitch.value = s.voice.pitchSemitones;
        el.formant.value = s.voice.formantSemitones ?? 0;
        showVoice();
      }
      setRunning(true, s.info);
      pollTimer = setInterval(poll, 150);
    }
  } catch (e) {
    showError(String(e));
  }
}

init();
