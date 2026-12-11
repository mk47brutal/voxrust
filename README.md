# VoxRust

VoxRust is a Rust-based, local real-time voice conversion application for Windows.

## Goal

Microphone input is processed locally by a voice-conversion model and exposed through a Windows virtual microphone so applications such as Discord, OBS, browsers, and games can select the converted stream.

## Architecture

```
Physical microphone
      |
      v
CPAL capture
      |
      v
Fixed-size PCM buffers
      |
      v
Local voice conversion model
      |
      v
Post-processing
      |
      v
Windows virtual microphone
      |
      v
Other applications
```

## Status

- [x] Rust project and audio-host scaffold
- [x] Real-time audio transport abstraction
- [x] Voice-conversion interface
- [x] Device enumeration and selectable input/output
- [x] Sample-rate conversion (capture → model → playback rates)
- [x] Worker-thread inference pipeline with a bounded latency budget
- [x] Local ONNX model backend (generic `[1, samples]` → `[1, samples]` models)
- [x] Latency/CPU monitoring (input level, inference time, buffering, drops, underruns)
- [x] Desktop UI wired to the engine
- [x] Built-in voice changer presets with live switching and a pitch slider
- [ ] Model adapters for real voice-conversion graphs (pitch, speaker embedding inputs)
- [ ] Voice-profile import and management
- [x] "VoxRust Mic" virtual microphone for Windows (one-click setup, based on VB-CABLE)
- [x] Voice preview (record 3 s, play back with the chosen voice)
- [ ] Automated Windows installer builds

## Getting started

Requirements: Rust (stable), Node.js 20+, and on Windows the WebView2 runtime (preinstalled on Windows 10/11).

```powershell
npm install
npm run tauri dev        # desktop app with hot-reloading UI
npm run tauri build      # NSIS/MSI installer in target/release/bundle
```

Command-line host:

```powershell
cargo run --release -- devices
cargo run --release -- run --output "CABLE Input (VB-Audio Virtual Cable)"
cargo run --release -- run --model models\voice.onnx --model-rate 16000 --chunk-ms 20
```

### Built-in voices

No model needed. Pick a voice in the app (it switches instantly while a session runs) and fine-tune it with the **Pitch** (±12 semitones) and **Formant** (±6 semitones) sliders.

| Voice | Effect |
| --- | --- |
| Natural | Your voice; use the sliders alone |
| Girl | Young girl, ~255 Hz, bright and light |
| Woman | Adult woman, ~200 Hz, softer and breathier female tone (stronger first harmonic) |
| Boy | Young boy or teen, ~165 Hz |
| Child | Small kid, ~290 Hz, much shorter vocal tract (formants +6 st) |
| Old Woman | Grandma, ~185 Hz (women's pitch drops with age): irregular ~4.5 Hz tremor, mostly in pitch, breathy and thin |
| Old Man | Grandpa, ~125 Hz (men's pitch rises slightly with age): irregular tremor, jitter, hoarse breath |
| Deep | −5 semitones with extra low end |
| Chipmunk | +8 semitones |
| Robot | Ring modulation and a metallic comb filter |
| Monster | −9 semitones, darkened and distorted |
| Alien | +4 semitones with a wobbling vibrato |
| Radio | Narrow walkie-talkie band with grit |
| Cave | Long, darkening echo |

Voices are plain DSP, so they use almost no CPU (a few percent of one core). Every voice that changes pitch or formants uses a phase-locked spectral shifter (Laroche–Dolson peak shifting), which moves pitch and formants separately without the warble or metallic sound of simpler shifters; it adds about 30 ms of latency. Playback keeps a 20 ms jitter buffer so timing hiccups don't crackle, and switching voices crossfades over 40 ms. Pitch alone makes a voice sound sped up; formants are what make it sound like a different person. **Person voices adapt to you.** Girl, Woman, Boy, Child, Old Woman and Old Man listen to your average pitch as you talk and aim at the target above, adjusting the formants for your vocal-tract size too. A man or a woman can pick Woman and get a woman's voice, and a woman using Woman sounds almost unchanged. Your own intonation is kept, because only the average is moved. The Pitch and Formant sliders fine-tune on top.

From the command line:

```powershell
cargo run --release -- voices
cargo run --release -- run --voice robot --pitch -2      # type another voice name + Enter to switch
cargo run --release -- render in.wav out.wav --voice girl --formant 1
```

### VoxRust Mic (use your voice in Discord, OBS and games)

1. In VoxRust, press **Set up VoxRust Mic**. Windows asks for administrator permission and, on first install, whether to trust the VB-Audio driver.
2. VoxRust sets its **Output device** to **VoxRust Mic** automatically.
3. In Discord (*Settings → Voice & Video → Input Device*), OBS, your game or Windows Sound settings, pick **VoxRust Mic (VB-Audio Virtual Cable)**.

Under the hood: Windows only shows a new microphone when a signed audio driver creates it, so VoxRust bundles VB-Audio's signed [VB-CABLE](https://vb-audio.com/Cable/) (donationware; please support VB-Audio if you find it useful). Setup installs it if needed and renames its recording side to **VoxRust Mic** and its playback side to **VoxRust Mic Feed**. VoxRust plays your converted voice into the feed, and apps hear it on the mic. If you already use VB-CABLE for something else, setup renames that same cable.

Use **Preview voice** to hear yourself: it records 3 seconds and plays them back with the selected voice on your speakers.

### Models and ONNX Runtime

Put `.onnx` files in the models folder shown in the app (`%APPDATA%\com.voxrust.app\models`) or in a `models` folder next to the executable, or use **Browse…**.

The built-in adapter feeds the model's first input a mono `f32` tensor shaped `[1, samples]` at the configured model rate and plays its first output. Set the model's input/output sample rates and chunk length in the app.

VoxRust loads ONNX Runtime at run time, so building needs no native download. Place `onnxruntime.dll` (1.22 or newer, from the [official releases](https://github.com/microsoft/onnxruntime/releases)) next to `voxrust.exe`/`VoxRust.exe`, or set `ORT_DYLIB_PATH`. Do not rely on the older copy Windows keeps in `System32`.

## Project layout

| Path | Contents |
| --- | --- |
| `src/audio` | Device listing, capture, playback, streaming resampler |
| `src/voice` | `VoiceConverter` trait, passthrough and ONNX converters, inference worker |
| `src/engine.rs` | Starts/stops a full session and reports live status |
| `src/main.rs` | Command-line host |
| `src-tauri` | Desktop shell and Tauri commands |
| `ui` | Desktop UI (plain HTML/CSS/JS, built with Vite) |
| `tests` | Integration tests, including a real ONNX model run |

## Privacy

The intended architecture is local-first: microphone audio is processed on the user's machine. Voice profiles should only be created from voices the user has permission to use.

## License

MIT
