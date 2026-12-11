//! "VoxRust Mic": install/rename the virtual cable (Windows), plus the
//! elevated `--setup-mic` helper mode.

#[cfg(windows)]
use crate::state::err;
use crate::state::CmdResult;
#[cfg(windows)]
use std::path::PathBuf;
#[cfg(windows)]
use tauri::Manager;
use voxrust::virtual_mic::{self, MicDiagnosis, MicStatus};

#[tauri::command(async)]
pub fn virtual_mic_status() -> MicStatus {
    virtual_mic::status()
}

/// Precise verdict on the virtual mic: installed / not renamed / disabled /
/// needs reboot / not installed, each with a one-line fix for the UI.
#[tauri::command(async)]
pub fn diagnose_virtual_mic() -> MicDiagnosis {
    virtual_mic::diagnose()
}

/// Folder holding the bundled VB-CABLE installer.
#[cfg(windows)]
fn cable_dir(app: &tauri::AppHandle) -> Option<PathBuf> {
    let dir = app.path().resource_dir().ok()?.join("vbcable");
    dir.join("VBCABLE_Setup_x64.exe").is_file().then_some(dir)
}

/// Installs VB-CABLE if needed and renames it to "VoxRust Mic". Shows one
/// UAC prompt (plus Windows' own driver prompt on first install).
#[tauri::command(async)]
pub fn setup_virtual_mic(app: tauri::AppHandle) -> CmdResult<MicStatus> {
    #[cfg(not(windows))]
    {
        let _ = app;
        Err("VoxRust Mic setup is only available on Windows.".into())
    }
    #[cfg(windows)]
    {
        let before = virtual_mic::status();
        let mut args = String::from("--setup-mic");
        if !before.installed {
            let dir = cable_dir(&app).ok_or(
                "The VB-CABLE installer is not bundled with this build. Install VB-CABLE from vb-audio.com/Cable, then press Set up again.",
            )?;
            args.push_str(&format!(" \"{}\"", dir.display()));
        }
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        let log = setup_log_path();
        let _ = std::fs::remove_file(&log);
        let code = virtual_mic::run_elevated(&exe, &args).map_err(err)?;
        if code != 0 {
            let detail = std::fs::read_to_string(&log).unwrap_or_default();
            return Err(format!(
                "VoxRust Mic setup failed (code {code}). {}",
                detail.trim()
            ));
        }
        // Windows can take a moment to publish renamed endpoints.
        for _ in 0..20 {
            let status = virtual_mic::status();
            if status.ready() {
                return Ok(status);
            }
            std::thread::sleep(std::time::Duration::from_millis(500));
        }
        Ok(virtual_mic::status())
    }
}

#[tauri::command]
pub fn open_cable_homepage() -> CmdResult<()> {
    #[cfg(windows)]
    {
        std::process::Command::new("explorer")
            .arg(virtual_mic::CABLE_HOMEPAGE)
            .spawn()
            .map_err(|e| e.to_string())?;
    }
    Ok(())
}

#[cfg(windows)]
fn setup_log_path() -> PathBuf {
    std::env::temp_dir().join("voxrust-mic-setup.log")
}

/// Elevated helper: `VoxRust.exe --setup-mic [VBCABLE_DIR]`.
#[cfg(windows)]
pub fn run_setup_mic(args: &[String]) -> i32 {
    let log = |msg: &str| {
        let _ = std::fs::write(setup_log_path(), msg);
    };
    if let Some(dir) = args.first() {
        if let Err(e) = virtual_mic::install_cable(std::path::Path::new(dir)) {
            log(&format!("{e:#}"));
            return 2;
        }
        // Wait for the new endpoints to appear.
        for _ in 0..40 {
            if virtual_mic::status().installed {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(500));
        }
        if !virtual_mic::status().installed {
            log("VB-CABLE was installed, but its devices did not appear yet. Restart Windows, then press Set up again.");
            return 4;
        }
    }
    match virtual_mic::rename_endpoints() {
        Ok(_) => 0,
        Err(e) => {
            log(&format!("{e:#}"));
            3
        }
    }
}
