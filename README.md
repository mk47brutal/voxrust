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

## Development stages

- [x] Rust project and audio-host scaffold
- [x] Real-time audio transport abstraction
- [x] Voice-conversion interface
- [ ] Device enumeration and selectable input/output
- [ ] Sample-rate conversion
- [ ] Worker-thread inference pipeline
- [ ] Local ONNX/model backend
- [ ] Voice-profile import and management
- [ ] Windows virtual microphone integration
- [ ] Latency/CPU monitoring
- [ ] Desktop UI
- [ ] Automated Windows builds

## Privacy

The intended architecture is local-first: microphone audio is processed on the user's machine. Voice profiles should only be created from voices the user has permission to use.

## License

MIT
