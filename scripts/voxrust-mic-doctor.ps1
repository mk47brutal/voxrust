<#
  voxrust-mic-doctor.ps1
  Figures out why "VoxRust Mic" (or the VB-CABLE recording device) didn't
  appear after the drivers were installed, and tells you the exact fix.

  Run it on the machine with the problem:
      1. Right-click -> "Run with PowerShell", OR
      2. Open PowerShell and run:
         powershell -ExecutionPolicy Bypass -File .\voxrust-mic-doctor.ps1

  Read-only: it inspects the driver and the audio endpoints, changes nothing.
#>

$ErrorActionPreference = 'SilentlyContinue'
function Say($c,$t){ Write-Host $t -ForegroundColor $c }

Say Cyan  "`nVoxRust Mic Doctor"
Say DarkGray "==================="

$verdict = @()

# ---------------------------------------------------------------------------
# 1. Is the VB-Audio virtual cable driver actually installed and running?
# ---------------------------------------------------------------------------
$drv = Get-PnpDevice -Class MEDIA -ErrorAction SilentlyContinue |
       Where-Object { $_.FriendlyName -match 'VB-Audio|CABLE' }

Say Cyan "`n1) Virtual cable driver"
if ($drv) {
    foreach ($d in $drv) {
        $ok = $d.Status -eq 'OK'
        Say ($(if($ok){'Green'}else{'Yellow'})) ("   [{0}] {1}  (status: {2})" -f $(if($ok){'OK'}else{'! '}), $d.FriendlyName, $d.Status)
        if (-not $ok) {
            $pc = (Get-PnpDeviceProperty -InstanceId $d.InstanceId -KeyName 'DEVPKEY_Device_ProblemCode').Data
            Say Yellow ("        problem code: {0}" -f $pc)
            $verdict += "Driver is installed but not running (problem code $pc) - uninstall VB-CABLE, reboot, reinstall as administrator."
        }
    }
} else {
    Say Red "   [X] No VB-Audio / CABLE driver found."
    $verdict += "The driver never actually installed. Run the VB-CABLE setup (VBCABLE_Setup_x64.exe) as administrator, click 'Install Driver', then REBOOT."
}

# ---------------------------------------------------------------------------
# 2. Enumerate EVERY recording endpoint, including disabled / not-present ones
# ---------------------------------------------------------------------------
$stateName = @{ 1='active'; 2='DISABLED'; 4='NOT PRESENT'; 8='unplugged' }
$fnKey = '{a45c254e-df1c-4efd-8020-67d146a850e0},2'   # PKEY_Device_FriendlyName
$dnKey = '{b3f8fa53-0004-438e-9003-51a46e139bfc},6'   # device description (fallback)

function Get-Endpoints($flow) {
    $root = "HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\MMDevices\Audio\$flow"
    Get-ChildItem $root -ErrorAction SilentlyContinue | ForEach-Object {
        $st   = Get-ItemPropertyValue -Path $_.PSPath -Name DeviceState -ErrorAction SilentlyContinue
        $name = Get-ItemPropertyValue -Path "$($_.PSPath)\Properties" -Name $fnKey -ErrorAction SilentlyContinue
        if (-not $name) { $name = Get-ItemPropertyValue -Path "$($_.PSPath)\Properties" -Name $dnKey -ErrorAction SilentlyContinue }
        [pscustomobject]@{ Name = ($name ? $name : '(unnamed)'); State = $stateName[[int]$st]; Raw = [int]$st }
    }
}

Say Cyan "`n2) Recording devices Windows knows about (a mic must appear here)"
$caps = Get-Endpoints 'Capture'
if ($caps) {
    foreach ($e in $caps) {
        $col = switch ($e.Raw) { 1 {'Green'} 2 {'Yellow'} default {'DarkGray'} }
        Say $col ("   - {0,-45} {1}" -f $e.Name, $e.State)
    }
} else {
    Say Red "   (none found - the audio service or registry is in a bad state)"
}

# The cable's recording side is "CABLE Output", renamed to "VoxRust Mic" by VoxRust.
$mic = $caps | Where-Object { $_.Name -match 'VoxRust Mic|CABLE Output' } | Select-Object -First 1

Say Cyan "`n3) The VoxRust / CABLE microphone"
if (-not $mic) {
    if ($drv) {
        Say Yellow "   Driver is present but its recording endpoint has not been created yet."
        $verdict += "Driver installed but no endpoint: this is the #1 case - you MUST reboot once after installing VB-CABLE. Reboot and run this again."
    } else {
        Say Red "   Not present (because the driver isn't installed - see step 1)."
    }
} else {
    switch ($mic.Raw) {
        1 {
            Say Green ("   [OK] '{0}' exists and is ACTIVE." -f $mic.Name)
            if ($mic.Name -notmatch 'VoxRust') {
                $verdict += "The mic works but is still called '$($mic.Name)'. Either pick that name directly in Discord/OBS, or run VoxRust -> Set up VoxRust Mic to rename it to 'VoxRust Mic'."
            } else {
                $verdict += "'$($mic.Name)' is active and ready. Pick it as the Input device in Discord/OBS/your game, and set it as VoxRust's Output device."
            }
        }
        2 {
            Say Yellow ("   [!] '{0}' exists but is DISABLED." -f $mic.Name)
            $verdict += "The mic is disabled. Open Sound settings -> More sound settings -> Recording tab, right-click empty space -> 'Show Disabled Devices', right-click '$($mic.Name)' -> Enable."
        }
        default {
            Say Yellow ("   [!] '{0}' is '{1}'." -f $mic.Name, $mic.State)
            $verdict += "The endpoint exists but is '$($mic.State)'. A reboot after install usually brings it fully online - reboot and run this again."
        }
    }
}

# ---------------------------------------------------------------------------
# 4. Pending reboot? VB-CABLE needs one and people skip it.
# ---------------------------------------------------------------------------
$pending = $false
if (Test-Path 'HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Component Based Servicing\RebootPending') { $pending = $true }
if (Test-Path 'HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\WindowsUpdate\Auto Update\RebootRequired') { $pending = $true }
$pfro = (Get-ItemProperty 'HKLM:\SYSTEM\CurrentControlSet\Control\Session Manager' -Name PendingFileRenameOperations -ErrorAction SilentlyContinue).PendingFileRenameOperations
if ($pfro) { $pending = $true }

Say Cyan "`n4) Pending reboot"
if ($pending) {
    Say Yellow "   [!] Windows has a reboot pending. The cable endpoint often won't appear until you do it."
    $verdict += "Reboot Windows now - a reboot is pending and the virtual mic frequently needs it."
} else {
    Say Green "   [OK] No reboot pending."
}

# ---------------------------------------------------------------------------
# Verdict
# ---------------------------------------------------------------------------
Say Cyan "`n================ WHAT TO DO ================"
if ($verdict.Count -eq 0) {
    Say Green "Everything checks out. If an app still can't hear you, make sure VoxRust is running with Output set to the mic feed."
} else {
    $i = 1
    foreach ($v in $verdict) { Say White ("  {0}. {1}" -f $i, $v); $i++ }
}
Say DarkGray "`nTip: open the Recording tab directly with:  rundll32 shell32.dll,Control_RunDLL mmsys.cpl,,1`n"
