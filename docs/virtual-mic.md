# The VoxRust virtual microphone

VoxRust's whole point is to make your processed voice available to *other*
apps — Discord, OBS, games, Zoom — as if it were a normal microphone. On
Windows that means those apps have to see a capture ("recording") endpoint in
the system device list and read audio from it. This document explains what
VoxRust ships today, why a microphone endpoint can't be conjured from user-mode
code, and exactly what a self-contained "VoxRust Virtual Microphone" driver
would require if we ever build one.

## What ships today (real, not faked)

VoxRust routes its output into a **virtual audio cable** and relabels that
cable's endpoints so they read as a VoxRust device:

```
VoxRust engine ──playback──▶ "VoxRust Mic Feed"  (render endpoint)
                                     │  (virtual cable, in kernel)
                                     ▼
Discord / OBS / game ◀──capture── "VoxRust Mic"   (capture endpoint)
```

- The cable is **VB-Audio VB-CABLE**, a signed, WHQL-class virtual audio driver
  that is free (donationware). The installer bundles its redistributable
  package and runs VB-Audio's own installer; VoxRust never ships an unsigned
  driver of its own.
- After install, VoxRust renames the two endpoints via the Windows Core Audio
  `IPropertyStore` API (`PKEY_Device_FriendlyName`) under an elevation prompt
  (`voxrust-app --setup-mic`):
  - capture side `CABLE Output` → **VoxRust Mic** — select this in Discord
  - render side `CABLE Input` → **VoxRust Mic Feed** — VoxRust outputs here
- When processing is running and Output is set to "VoxRust Mic Feed", any app
  that picks "VoxRust Mic" hears the processed voice. This is a genuine system
  microphone to every other application; nothing about the status, the meters,
  or the device is simulated.

`src/virtual_mic.rs` detects the endpoints by name (cross-platform, so it is
unit-tested on Linux) and reports real `MicStatus { installed, named,
mic_device, feed_device, supported }`. The Settings → Virtual microphone panel
shows that real status and surfaces the VB-Audio licensing/donation link, as
VB-CABLE's redistribution terms require.

### Why a dependency instead of our own driver

A microphone endpoint in Windows is created by a **kernel-mode audio driver**.
User-mode code — which is all a Tauri/Rust desktop app is — cannot register a
capture endpoint, no matter what APIs it calls. There is no user-mode WASAPI,
MMDevice, or AudioGraph call that adds a recording device to the system list.
So the choice is: depend on an existing signed virtual-cable driver (what we
do), or author, sign, and install our own kernel driver (below). Faking it —
showing a "VoxRust Mic" in our own UI that other apps can't actually select —
is exactly what the spec forbids, so we don't.

## What a true "VoxRust Virtual Microphone" driver requires

If we want a single endpoint literally named *VoxRust Virtual Microphone*,
installed by our own installer with no third-party cable, this is the required
architecture. It is a substantial, separately-signed deliverable — not
something that can live inside the current Rust/Tauri project.

### 1. Driver architecture

- A **kernel-mode WaveRT audio miniport driver** built on the Windows Driver
  Kit (WDK) PortCls/AVStream model. The canonical starting point is Microsoft's
  **SysVAD** sample (Simple Audio Sample / virtual audio device), which already
  implements a virtual render+capture topology.
- Implement it as a **loopback/virtual endpoint**: expose a capture pin whose
  data is fed from a render pin (or from a shared ring buffer written by a
  user-mode service). The driver owns the endpoint; VoxRust's user-mode engine
  writes PCM frames into it across the user/kernel boundary.
- Decide the transport for feeding audio in: a shared-memory ring written by
  the app and drained in the driver's DPC, or a paired render endpoint the app
  plays to (same idea as the cable, but ours end to end).

### 2. Signing and distribution (the hard part)

- The driver must be a **64-bit, properly signed** package. Since Windows 10
  1607, kernel drivers for retail machines must be signed through the
  **Microsoft Partner Center "attestation signing"** path (or full WHQL/HLK
  certification), not just an Authenticode signature.
- That requires:
  - A registered **Microsoft Partner Center hardware/dashboard account**.
  - An **EV (Extended Validation) code-signing certificate** from an approved CA
    to authenticate to the dashboard (hardware token; annual cost).
  - Submitting the `.cab` of the driver package for attestation signing; the
    returned, Microsoft-signed package is what the installer deploys.
- The installer must stage the signed package to the driver store and install it
  with `pnputil /add-driver <inf> /install` (elevated), and cleanly uninstall it
  on removal.

### 3. Why we don't just test-sign it

- Test-signed drivers load **only** when the machine is in test-signing mode
  (`bcdedit /set testsigning on` + reboot), which shows a desktop watermark,
  weakens Secure Boot guarantees, and is a non-starter for ordinary users
  (gamers, streamers) who just want to pick a mic in Discord.
- So test-signing is fine for our own development, useless for shipping.

### 4. Rough effort

- WDK toolchain + SysVAD-derived miniport: non-trivial C kernel work, plus a
  user/kernel audio transport.
- Partner Center enrollment + EV cert procurement: external, days-to-weeks of
  lead time and recurring cost.
- HLK testing if we ever want full WHQL logo certification (optional for
  attestation signing, required for the logo).

## Summary

| | Bundled VB-CABLE (shipping) | Own WaveRT driver (future) |
|---|---|---|
| Other apps see a VoxRust mic | Yes ("VoxRust Mic") | Yes ("VoxRust Virtual Microphone") |
| Third-party dependency | VB-Audio VB-CABLE | None |
| Code we maintain | User-mode only | + kernel-mode driver |
| Signing needed | None (VB-CABLE is pre-signed) | EV cert + Partner Center attestation |
| User friction | One bundled install, one rename prompt | One signed-driver install |
| Ships today | ✅ | ❌ (design documented here) |

The current build delivers a working, selectable virtual microphone through a
signed driver (VB-CABLE) rather than a faked status line. Replacing that
dependency with a first-party endpoint is a signing-and-kernel-driver project,
scoped above, not a user-mode feature we withheld.
