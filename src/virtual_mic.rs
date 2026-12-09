//! "VoxRust Mic": a virtual microphone other apps can select.
//!
//! Creating a microphone in Windows needs a signed kernel audio driver.
//! VoxRust uses VB-Audio's VB-CABLE (a signed, donationware virtual cable,
//! bundled with the installer) and renames its two endpoints:
//!
//! * recording side `CABLE Output` → **VoxRust Mic** (pick this in Discord)
//! * playback side  `CABLE Input`  → **VoxRust Mic Feed** (VoxRust plays here)
//!
//! Windows shows them as e.g. "VoxRust Mic (VB-Audio Virtual Cable)".
//! Detection works on device names, so it is cross-platform and testable;
//! installing and renaming are Windows-only and need administrator rights.

use serde::Serialize;

/// Name shown for the recording endpoint other apps select.
pub const MIC_NAME: &str = "VoxRust Mic";
/// Name of the playback endpoint VoxRust writes to.
pub const FEED_NAME: &str = "VoxRust Mic Feed";
/// Adapter name VB-CABLE gives its endpoints (shown in parentheses).
pub const CABLE_ADAPTER: &str = "VB-Audio Virtual Cable";
/// VB-CABLE donation / licensing page (shown in the UI as required by its
/// donationware terms).
pub const CABLE_HOMEPAGE: &str = "https://vb-audio.com/Cable/";

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MicStatus {
    /// VB-CABLE is installed (both endpoints present).
    pub installed: bool,
    /// Its recording side has been renamed to "VoxRust Mic".
    pub named: bool,
    /// Full name of the recording endpoint, as other apps list it.
    pub mic_device: Option<String>,
    /// Full name of the playback endpoint VoxRust should output to.
    pub feed_device: Option<String>,
    /// Setup can run on this platform.
    pub supported: bool,
}

impl MicStatus {
    pub fn ready(&self) -> bool {
        self.installed && self.named
    }
}

fn is_cable(name: &str) -> bool {
    name.contains(CABLE_ADAPTER)
}

/// Works out the virtual mic's state from input (recording) and output
/// (playback) device names.
pub fn classify<'a>(
    inputs: impl IntoIterator<Item = &'a str>,
    outputs: impl IntoIterator<Item = &'a str>,
) -> MicStatus {
    let mic = inputs.into_iter().find(|n| is_cable(n)).map(str::to_string);
    let feed = outputs
        .into_iter()
        .find(|n| is_cable(n))
        .map(str::to_string);
    MicStatus {
        installed: mic.is_some() && feed.is_some(),
        named: mic.as_deref().is_some_and(|n| n.starts_with(MIC_NAME)),
        mic_device: mic,
        feed_device: feed,
        supported: cfg!(windows),
    }
}

/// Current state, from the live device list.
pub fn status() -> MicStatus {
    let inputs = crate::audio::list_input_devices().unwrap_or_default();
    let outputs = crate::audio::list_output_devices().unwrap_or_default();
    classify(
        inputs.iter().map(|d| d.name.as_str()),
        outputs.iter().map(|d| d.name.as_str()),
    )
}

/// The name VoxRust should rename an endpoint to, given its data flow.
pub fn target_name(is_capture: bool) -> &'static str {
    if is_capture {
        MIC_NAME
    } else {
        FEED_NAME
    }
}

#[cfg(windows)]
pub use windows_impl::{install_cable, rename_endpoints, run_elevated};

#[cfg(windows)]
mod windows_impl {
    use super::{target_name, CABLE_ADAPTER};
    use anyhow::{bail, Context, Result};
    use std::os::windows::ffi::OsStrExt;
    use std::path::Path;
    use windows::core::{PCWSTR, PWSTR};
    use windows::Win32::Devices::FunctionDiscovery::{
        PKEY_DeviceInterface_FriendlyName, PKEY_Device_DeviceDesc,
    };
    use windows::Win32::Foundation::{CloseHandle, WAIT_OBJECT_0};
    use windows::Win32::Media::Audio::{
        eAll, eCapture, IMMDeviceEnumerator, IMMEndpoint, MMDeviceEnumerator, DEVICE_STATE_ACTIVE,
    };
    use windows::Win32::System::Com::StructuredStorage::{
        PropVariantClear, PropVariantToStringAlloc, PROPVARIANT,
    };
    use windows::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, CoTaskMemAlloc, CoTaskMemFree, CLSCTX_ALL,
        COINIT_MULTITHREADED, STGM_READWRITE,
    };
    use windows::Win32::System::Threading::{GetExitCodeProcess, WaitForSingleObject, INFINITE};
    use windows::Win32::System::Variant::VT_LPWSTR;
    use windows::Win32::UI::Shell::{
        ShellExecuteExW, SEE_MASK_NOASYNC, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW,
    };
    use windows::Win32::UI::WindowsAndMessaging::SW_HIDE;

    fn wide(s: impl AsRef<std::ffi::OsStr>) -> Vec<u16> {
        s.as_ref().encode_wide().chain(std::iter::once(0)).collect()
    }

    /// PROPVARIANT holding a CoTaskMem-allocated wide string (VT_LPWSTR).
    fn string_propvariant(value: &str) -> PROPVARIANT {
        let w = wide(value);
        unsafe {
            let buf = CoTaskMemAlloc(w.len() * 2) as *mut u16;
            std::ptr::copy_nonoverlapping(w.as_ptr(), buf, w.len());
            let mut pv = PROPVARIANT::default();
            let inner = &mut *pv.Anonymous.Anonymous;
            inner.vt = VT_LPWSTR;
            inner.Anonymous.pwszVal = PWSTR(buf);
            pv
        }
    }

    fn read_string(
        store: &windows::Win32::UI::Shell::PropertiesSystem::IPropertyStore,
        key: &windows::Win32::Foundation::PROPERTYKEY,
    ) -> Option<String> {
        unsafe {
            let mut pv = store.GetValue(key).ok()?;
            let text = PropVariantToStringAlloc(&pv).ok().map(|p| {
                let s = p.to_string().unwrap_or_default();
                CoTaskMemFree(Some(p.0 as _));
                s
            });
            let _ = PropVariantClear(&mut pv);
            text
        }
    }

    /// Renames every active VB-CABLE endpoint to the VoxRust names.
    /// Needs administrator rights. Returns how many endpoints changed.
    pub fn rename_endpoints() -> Result<usize> {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            let enumerator: IMMDeviceEnumerator =
                CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)
                    .context("failed to open the Windows audio device list")?;
            let devices = enumerator
                .EnumAudioEndpoints(eAll, DEVICE_STATE_ACTIVE)
                .context("failed to enumerate audio endpoints")?;

            let mut renamed = 0;
            for i in 0..devices.GetCount()? {
                let device = devices.Item(i)?;
                let store = device.OpenPropertyStore(STGM_READWRITE).context(
                    "access denied while opening an audio endpoint (run as administrator)",
                )?;

                let adapter =
                    read_string(&store, &PKEY_DeviceInterface_FriendlyName).unwrap_or_default();
                if !adapter.contains(CABLE_ADAPTER) {
                    continue;
                }

                let endpoint: IMMEndpoint = windows::core::Interface::cast(&device)?;
                let is_capture = endpoint.GetDataFlow()? == eCapture;
                let wanted = target_name(is_capture);
                if read_string(&store, &PKEY_Device_DeviceDesc).as_deref() == Some(wanted) {
                    continue;
                }

                let mut value = string_propvariant(wanted);
                let result = store
                    .SetValue(&PKEY_Device_DeviceDesc, &value)
                    .and_then(|_| store.Commit());
                let _ = PropVariantClear(&mut value);
                result.with_context(|| format!("failed to rename endpoint to {wanted}"))?;
                renamed += 1;
            }
            Ok(renamed)
        }
    }

    /// Runs the bundled VB-CABLE installer (expects administrator rights).
    /// Windows still shows its own driver-trust prompt.
    pub fn install_cable(cable_dir: &Path) -> Result<()> {
        let setup = cable_dir.join("VBCABLE_Setup_x64.exe");
        if !setup.is_file() {
            bail!("VB-CABLE installer not found at {}", setup.display());
        }
        let status = std::process::Command::new(&setup)
            .args(["-i", "-h"])
            .current_dir(cable_dir)
            .status()
            .with_context(|| format!("failed to start {}", setup.display()))?;
        if !status.success() {
            bail!("VB-CABLE installer exited with {status}");
        }
        Ok(())
    }

    /// Re-launches `exe` with `args` through the UAC prompt and waits.
    /// Returns the child's exit code, or an error if the user declined.
    pub fn run_elevated(exe: &Path, args: &str) -> Result<u32> {
        let verb = wide("runas");
        let file = wide(exe);
        let params = wide(args);
        let mut info = SHELLEXECUTEINFOW {
            cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
            fMask: SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC,
            lpVerb: PCWSTR(verb.as_ptr()),
            lpFile: PCWSTR(file.as_ptr()),
            lpParameters: PCWSTR(params.as_ptr()),
            nShow: SW_HIDE.0,
            ..Default::default()
        };
        unsafe {
            ShellExecuteExW(&mut info).context("administrator permission was not granted")?;
            if info.hProcess.is_invalid() {
                bail!("elevated setup did not start");
            }
            let wait = WaitForSingleObject(info.hProcess, INFINITE);
            let mut code = 1u32;
            let _ = GetExitCodeProcess(info.hProcess, &mut code);
            let _ = CloseHandle(info.hProcess);
            if wait != WAIT_OBJECT_0 {
                bail!("failed waiting for elevated setup");
            }
            Ok(code)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn not_installed_without_cable() {
        let s = classify(["Microphone (Realtek)"], ["Speakers (Realtek)"]);
        assert!(!s.installed && !s.named && !s.ready());
        assert_eq!(s.mic_device, None);
    }

    #[test]
    fn installed_but_not_renamed() {
        let s = classify(
            [
                "Microphone (Realtek)",
                "CABLE Output (VB-Audio Virtual Cable)",
            ],
            ["CABLE Input (VB-Audio Virtual Cable)"],
        );
        assert!(s.installed && !s.named);
        assert_eq!(
            s.feed_device.as_deref(),
            Some("CABLE Input (VB-Audio Virtual Cable)")
        );
    }

    #[test]
    fn ready_after_rename() {
        let s = classify(
            ["VoxRust Mic (VB-Audio Virtual Cable)"],
            ["Speakers", "VoxRust Mic Feed (VB-Audio Virtual Cable)"],
        );
        assert!(s.ready());
        assert_eq!(
            s.mic_device.as_deref(),
            Some("VoxRust Mic (VB-Audio Virtual Cable)")
        );
        assert_eq!(
            s.feed_device.as_deref(),
            Some("VoxRust Mic Feed (VB-Audio Virtual Cable)")
        );
    }

    #[test]
    fn half_installed_is_not_installed() {
        let s = classify(["CABLE Output (VB-Audio Virtual Cable)"], ["Speakers"]);
        assert!(!s.installed);
    }

    #[test]
    fn target_names() {
        assert_eq!(target_name(true), "VoxRust Mic");
        assert_eq!(target_name(false), "VoxRust Mic Feed");
    }
}
