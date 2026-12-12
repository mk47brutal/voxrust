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

/// State of a single audio endpoint in the Windows device list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EndpointState {
    Active,
    Disabled,
    NotPresent,
}

/// Precise verdict on the virtual mic — what is wrong and what fixes it.
///
/// `MicStatus` (from `classify`) only sees *active* devices, so a driver
/// that is installed-but-disabled or installed-pending-reboot looks the
/// same as "not installed". This distinguishes those cases, like a
/// stand-alone audio troubleshooter would, so the UI can name the real fix.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum MicState {
    /// "VoxRust Mic" exists and is active — ready to pick in other apps.
    Ready,
    /// The cable's recording side is active but still called "CABLE Output".
    NotRenamed,
    /// The endpoint exists but is disabled in Windows Sound settings.
    Disabled,
    /// The driver is installed but the endpoint hasn't appeared, and a
    /// reboot is pending — the usual cause right after installing.
    RebootRequired,
    /// The driver is installed but the endpoint isn't present (no reboot
    /// flag) — a reboot still usually brings it online.
    NotPresent,
    /// No VB-CABLE driver found at all.
    NotInstalled,
    /// Not Windows — the virtual mic can't exist here.
    Unsupported,
}

/// Raw facts a platform gathers; [`diagnose_from`] turns them into a verdict.
#[derive(Debug, Clone)]
pub struct MicFacts {
    pub supported: bool,
    /// Any VB-CABLE endpoint exists in any state (active/disabled/absent).
    pub driver_present: bool,
    /// State of the recording-side VB-CABLE endpoint, if one exists.
    pub capture_state: Option<EndpointState>,
    /// The recording endpoint already carries the "VoxRust Mic" name.
    pub capture_renamed: bool,
    pub feed_present: bool,
    /// Windows reports a pending reboot.
    pub reboot_pending: bool,
    pub mic_device: Option<String>,
    pub feed_device: Option<String>,
}

/// Full verdict, ready to show in the UI.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MicDiagnosis {
    pub state: MicState,
    pub mic_device: Option<String>,
    pub feed_device: Option<String>,
    /// One line: what is wrong (or that it's ready).
    pub detail: String,
    /// One line: what to do about it (empty when ready).
    pub fix: String,
    /// True when pressing "Set up VoxRust Mic" is the right next action.
    /// (False for disabled / reboot cases, which setup can't fix.)
    pub can_setup: bool,
}

/// Pure mapping from gathered facts to a verdict — unit-tested on every
/// platform; the Windows gatherer is the only part that needs a real system.
pub fn diagnose_from(f: &MicFacts) -> MicDiagnosis {
    let (state, detail, fix, can_setup): (MicState, &str, String, bool) = if !f.supported {
        (
            MicState::Unsupported,
            "The virtual microphone needs Windows.",
            String::new(),
            false,
        )
    } else if f.capture_state == Some(EndpointState::Active) && f.capture_renamed {
        (
            MicState::Ready,
            "VoxRust Mic is ready.",
            format!("In Discord or a game, choose \"{MIC_NAME}\" as the microphone, and keep VoxRust's output on {MIC_NAME}."),
            false,
        )
    } else if f.capture_state == Some(EndpointState::Active) {
        (
            MicState::NotRenamed,
            "The virtual cable is installed but still named \"CABLE Output\".",
            format!("Press Set up VoxRust Mic to rename it to \"{MIC_NAME}\", or just pick \"CABLE Output\" in your app."),
            true,
        )
    } else if f.capture_state == Some(EndpointState::Disabled) {
        (
            MicState::Disabled,
            "The virtual mic exists but is disabled in Windows.",
            "Open Sound settings → More sound settings → Recording, right-click → Show Disabled Devices, then enable the VoxRust/CABLE microphone.".to_string(),
            false,
        )
    } else if f.driver_present && f.reboot_pending {
        (
            MicState::RebootRequired,
            "The driver is installed but the microphone hasn't appeared, and a reboot is pending.",
            "Restart Windows — the virtual mic almost always needs one reboot after installing."
                .to_string(),
            false,
        )
    } else if f.driver_present {
        (
            MicState::NotPresent,
            "The driver is installed but its microphone endpoint isn't present.",
            "Restart Windows, then re-check. If it still doesn't appear, reinstall VB-CABLE as administrator.".to_string(),
            false,
        )
    } else {
        (
            MicState::NotInstalled,
            "No virtual microphone is installed yet.",
            format!("Press Set up VoxRust Mic to install the driver and create \"{MIC_NAME}\". Windows asks for administrator permission and to trust the VB-Audio driver; reboot if prompted."),
            true,
        )
    };
    MicDiagnosis {
        state,
        mic_device: f.mic_device.clone(),
        feed_device: f.feed_device.clone(),
        detail: detail.to_string(),
        fix,
        can_setup,
    }
}

/// Current verdict, gathered from the live system.
pub fn diagnose() -> MicDiagnosis {
    #[cfg(windows)]
    {
        if let Ok(facts) = windows_impl::gather_facts() {
            return diagnose_from(&facts);
        }
    }
    // Non-Windows, or the Windows gather failed: fall back to the
    // active-device view (which can't see disabled/absent endpoints).
    let s = status();
    let facts = MicFacts {
        supported: s.supported,
        driver_present: s.installed,
        capture_state: s.mic_device.as_ref().map(|_| EndpointState::Active),
        capture_renamed: s.named,
        feed_present: s.feed_device.is_some(),
        reboot_pending: false,
        mic_device: s.mic_device,
        feed_device: s.feed_device,
    };
    diagnose_from(&facts)
}

#[cfg(windows)]
pub use windows_impl::{install_cable, rename_endpoints, run_elevated};

#[cfg(windows)]
mod windows_impl {
    use super::{target_name, EndpointState, MicFacts, CABLE_ADAPTER, MIC_NAME};
    use anyhow::{bail, Context, Result};
    use std::os::windows::ffi::OsStrExt;
    use std::path::Path;
    use windows::core::{PCWSTR, PWSTR};
    use windows::Win32::Devices::FunctionDiscovery::{
        PKEY_DeviceInterface_FriendlyName, PKEY_Device_DeviceDesc,
    };
    use windows::Win32::Foundation::{CloseHandle, ERROR_SUCCESS, WAIT_OBJECT_0};
    use windows::Win32::Media::Audio::{
        eAll, eCapture, IMMDeviceEnumerator, IMMEndpoint, MMDeviceEnumerator, DEVICE_STATE,
        DEVICE_STATE_ACTIVE, DEVICE_STATE_DISABLED,
    };
    use windows::Win32::System::Com::StructuredStorage::{
        PropVariantClear, PropVariantToStringAlloc, PROPVARIANT,
    };
    use windows::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, CoTaskMemAlloc, CoTaskMemFree, CLSCTX_ALL,
        COINIT_MULTITHREADED, STGM_READ, STGM_READWRITE,
    };
    use windows::Win32::System::Registry::{
        RegCloseKey, RegGetValueW, RegOpenKeyExW, HKEY, HKEY_LOCAL_MACHINE, KEY_READ, RRF_RT_ANY,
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

    /// Does a registry key exist under HKLM?
    fn hklm_key_exists(subkey: &str) -> bool {
        unsafe {
            let w = wide(subkey);
            let mut key = HKEY::default();
            let r = RegOpenKeyExW(
                HKEY_LOCAL_MACHINE,
                PCWSTR(w.as_ptr()),
                Some(0),
                KEY_READ,
                &mut key,
            );
            if r == ERROR_SUCCESS {
                let _ = RegCloseKey(key);
                true
            } else {
                false
            }
        }
    }

    /// Does a value exist under an HKLM key?
    fn hklm_value_exists(subkey: &str, value: &str) -> bool {
        unsafe {
            let ks = wide(subkey);
            let vs = wide(value);
            RegGetValueW(
                HKEY_LOCAL_MACHINE,
                PCWSTR(ks.as_ptr()),
                PCWSTR(vs.as_ptr()),
                RRF_RT_ANY,
                None,
                None,
                None,
            ) == ERROR_SUCCESS
        }
    }

    /// Windows has a reboot queued — the usual reason a freshly installed
    /// virtual-audio endpoint hasn't appeared yet.
    fn reboot_pending() -> bool {
        hklm_key_exists(
            "SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Component Based Servicing\\RebootPending",
        ) || hklm_key_exists(
            "SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\WindowsUpdate\\Auto Update\\RebootRequired",
        ) || hklm_value_exists(
            "SYSTEM\\CurrentControlSet\\Control\\Session Manager",
            "PendingFileRenameOperations",
        )
    }

    /// Inspects every VB-CABLE endpoint in *any* state (active, disabled or
    /// not-present) plus the reboot flag, so the UI can name the exact fix.
    pub fn gather_facts() -> Result<MicFacts> {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            let enumerator: IMMDeviceEnumerator =
                CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)
                    .context("failed to open the Windows audio device list")?;
            // 0x0F = active | disabled | not-present | unplugged.
            let devices = enumerator
                .EnumAudioEndpoints(eAll, DEVICE_STATE(0x0000_000F))
                .context("failed to enumerate audio endpoints")?;

            let mut driver_present = false;
            let mut feed_present = false;
            let mut capture_state: Option<EndpointState> = None;
            let mut capture_renamed = false;
            let mut mic_device: Option<String> = None;
            let mut feed_device: Option<String> = None;

            for i in 0..devices.GetCount()? {
                let device = devices.Item(i)?;
                let store = match device.OpenPropertyStore(STGM_READ) {
                    Ok(s) => s,
                    Err(_) => continue,
                };
                let adapter =
                    read_string(&store, &PKEY_DeviceInterface_FriendlyName).unwrap_or_default();
                if !adapter.contains(CABLE_ADAPTER) {
                    continue;
                }
                driver_present = true;

                let name = read_string(&store, &PKEY_Device_DeviceDesc).unwrap_or_default();
                let raw = device.GetState().unwrap_or(DEVICE_STATE(4));
                let estate = if raw == DEVICE_STATE_ACTIVE {
                    EndpointState::Active
                } else if raw == DEVICE_STATE_DISABLED {
                    EndpointState::Disabled
                } else {
                    EndpointState::NotPresent
                };

                let is_capture = windows::core::Interface::cast::<IMMEndpoint>(&device)
                    .ok()
                    .and_then(|e| e.GetDataFlow().ok())
                    == Some(eCapture);

                let label = if name.is_empty() {
                    adapter.clone()
                } else {
                    name
                };
                if is_capture {
                    // Prefer an active capture endpoint if several are present.
                    if capture_state.is_none() || estate == EndpointState::Active {
                        capture_renamed = label.starts_with(MIC_NAME);
                        capture_state = Some(estate);
                        mic_device = Some(label);
                    }
                } else {
                    feed_present = true;
                    if feed_device.is_none() {
                        feed_device = Some(label);
                    }
                }
            }

            Ok(MicFacts {
                supported: true,
                driver_present,
                capture_state,
                capture_renamed,
                feed_present,
                reboot_pending: reboot_pending(),
                mic_device,
                feed_device,
            })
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

    fn facts() -> MicFacts {
        MicFacts {
            supported: true,
            driver_present: false,
            capture_state: None,
            capture_renamed: false,
            feed_present: false,
            reboot_pending: false,
            mic_device: None,
            feed_device: None,
        }
    }

    #[test]
    fn diagnosis_ready_when_active_and_renamed() {
        let f = MicFacts {
            driver_present: true,
            capture_state: Some(EndpointState::Active),
            capture_renamed: true,
            ..facts()
        };
        let d = diagnose_from(&f);
        assert_eq!(d.state, MicState::Ready);
        assert!(!d.can_setup);
    }

    #[test]
    fn diagnosis_not_renamed_when_active_but_cable_name() {
        let f = MicFacts {
            driver_present: true,
            capture_state: Some(EndpointState::Active),
            capture_renamed: false,
            ..facts()
        };
        let d = diagnose_from(&f);
        assert_eq!(d.state, MicState::NotRenamed);
        assert!(d.can_setup);
    }

    #[test]
    fn diagnosis_disabled_endpoint() {
        let f = MicFacts {
            driver_present: true,
            capture_state: Some(EndpointState::Disabled),
            ..facts()
        };
        assert_eq!(diagnose_from(&f).state, MicState::Disabled);
    }

    #[test]
    fn diagnosis_reboot_when_installed_absent_and_pending() {
        let f = MicFacts {
            driver_present: true,
            capture_state: None,
            reboot_pending: true,
            ..facts()
        };
        assert_eq!(diagnose_from(&f).state, MicState::RebootRequired);
    }

    #[test]
    fn diagnosis_not_present_when_installed_absent_no_reboot() {
        let f = MicFacts {
            driver_present: true,
            capture_state: None,
            reboot_pending: false,
            ..facts()
        };
        assert_eq!(diagnose_from(&f).state, MicState::NotPresent);
    }

    #[test]
    fn diagnosis_not_installed_without_driver() {
        let d = diagnose_from(&facts());
        assert_eq!(d.state, MicState::NotInstalled);
        assert!(d.can_setup);
    }

    #[test]
    fn diagnosis_unsupported_off_windows() {
        let f = MicFacts {
            supported: false,
            ..facts()
        };
        assert_eq!(diagnose_from(&f).state, MicState::Unsupported);
    }

    #[test]
    fn target_names() {
        assert_eq!(target_name(true), "VoxRust Mic");
        assert_eq!(target_name(false), "VoxRust Mic Feed");
    }
}
