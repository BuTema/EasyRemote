//! Windows: "Check for updates" in the tray menu, and the pop-ups that go with it.
//!
//! * a manual check always answers (up to date / update available / could not check);
//! * the agent also checks by itself a little after it starts and then once a day (can be switched off in the
//!   menu) and only speaks up when there is a newer build;
//! * "update available" is a question with Yes / No; Yes opens a small window with a progress bar while the
//!   installer is downloaded, then the installer runs silently and restarts the agent.
//!
//! The progress window is a few lines of PowerShell (WinForms): it only draws what the agent writes to a small
//! text file (`percent|text`, then `done` or `error`), and creates `<file>.cancel` when the person cancels.

use crate::update::{self, Available};
use ::windows::core::{w, PCWSTR};
use ::windows::Win32::UI::WindowsAndMessaging::{
    MessageBoxW, IDYES, MB_ICONINFORMATION, MB_ICONQUESTION, MB_OK, MB_SETFOREGROUND, MB_TOPMOST, MB_YESNO,
};
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

static BUSY: AtomicBool = AtomicBool::new(false);
/// The build the person already said "not now" to: the daily check does not ask about it again.
static DECLINED: Mutex<String> = Mutex::new(String::new());

const PROGRESS_SCRIPT: &str = r#"
Add-Type -AssemblyName System.Windows.Forms
Add-Type -AssemblyName System.Drawing
[System.Windows.Forms.Application]::EnableVisualStyles()
$Path = $env:ER_PROGRESS
$script:finished = $false
$f = New-Object System.Windows.Forms.Form
$f.Text = 'EasyRemote update'
$f.ClientSize = New-Object System.Drawing.Size(400, 110)
$f.StartPosition = 'CenterScreen'
$f.FormBorderStyle = 'FixedDialog'
$f.MaximizeBox = $false
$f.MinimizeBox = $false
$f.TopMost = $true
$l = New-Object System.Windows.Forms.Label
$l.Location = New-Object System.Drawing.Point(15, 15)
$l.Size = New-Object System.Drawing.Size(370, 20)
$l.Text = 'Starting...'
$b = New-Object System.Windows.Forms.ProgressBar
$b.Location = New-Object System.Drawing.Point(15, 42)
$b.Size = New-Object System.Drawing.Size(370, 22)
$b.Minimum = 0
$b.Maximum = 100
$c = New-Object System.Windows.Forms.Button
$c.Text = 'Cancel'
$c.Location = New-Object System.Drawing.Point(310, 74)
$c.Size = New-Object System.Drawing.Size(75, 26)
$c.Add_Click({ New-Item -ItemType File -Force -Path ($Path + '.cancel') | Out-Null; $c.Enabled = $false; $l.Text = 'Cancelling...' })
$f.Controls.Add($l); $f.Controls.Add($b); $f.Controls.Add($c)
$t = New-Object System.Windows.Forms.Timer
$t.Interval = 200
$t.Add_Tick({
  $line = $null
  try { $line = Get-Content -Path $Path -Tail 1 -ErrorAction Stop } catch {}
  if ($line) {
    $p = $line.Split('|', 2)
    if ($p[0] -eq 'done' -or $p[0] -eq 'error') { $script:finished = $true; $t.Stop(); $f.Close() }
    else {
      $n = 0
      if ([int]::TryParse($p[0], [ref]$n)) { $b.Value = [Math]::Max(0, [Math]::Min(100, $n)) }
      if ($p.Length -gt 1) { $l.Text = $p[1] }
    }
  }
})
$f.Add_FormClosed({ $t.Stop(); if (-not $script:finished) { New-Item -ItemType File -Force -Path ($Path + '.cancel') | Out-Null } })
$t.Start()
[void]$f.ShowDialog()
"#;

fn show(kind: u32, text: &str) -> bool {
    let t: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
    unsafe {
        use ::windows::Win32::UI::WindowsAndMessaging::MESSAGEBOX_STYLE;
        MessageBoxW(None, PCWSTR(t.as_ptr()), w!("EasyRemote"), MESSAGEBOX_STYLE(kind) | MB_SETFOREGROUND | MB_TOPMOST) == IDYES
    }
}

fn notice(text: &str) {
    show(MB_OK.0 | MB_ICONINFORMATION.0, text);
}

fn ask(text: &str) -> bool {
    show(MB_YESNO.0 | MB_ICONQUESTION.0, text)
}

fn progress_file() -> PathBuf {
    std::env::temp_dir().join("easyremote-update-progress.txt")
}

fn cancel_file(p: &std::path::Path) -> PathBuf {
    let mut s = p.as_os_str().to_owned();
    s.push(".cancel");
    PathBuf::from(s)
}

/// Starts the progress window (hidden console, visible form).
fn open_progress_window(file: &std::path::Path) -> std::io::Result<std::process::Child> {
    let _ = std::fs::remove_file(cancel_file(file));
    let _ = std::fs::write(file, "0|Starting...");
    std::process::Command::new("powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-WindowStyle", "Hidden", "-Command", PROGRESS_SCRIPT])
        .env("ER_PROGRESS", file)
        .creation_flags(0x0800_0000) // CREATE_NO_WINDOW
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::piped())
        .spawn()
}

fn install(av: &Available) {
    let file = progress_file();
    let mut window = match open_progress_window(&file) {
        Ok(c) => Some(c),
        Err(_) => None, // no window: the update still goes ahead
    };
    let write = |pct: u8, text: &str| {
        let _ = std::fs::write(&file, format!("{pct}|{text}"));
    };
    let cancel = cancel_file(&file);
    let result = update::install_windows_with_progress(av, &write, &|| cancel.exists());
    let _ = std::fs::write(&file, if result.is_ok() { "done" } else { "error" });
    if let Some(w) = window.as_mut() {
        // the window closes itself on "done" / "error"; do not wait for it for long
        let t0 = Instant::now();
        while t0.elapsed() < Duration::from_secs(3) {
            if matches!(w.try_wait(), Ok(Some(_))) {
                break;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        let _ = w.kill();
    }
    match result {
        Ok(()) => crate::tray::notify("EasyRemote", "Installing the update… the agent restarts in a few seconds."),
        Err(e) if e == "cancelled" => {}
        Err(e) => notice(&format!("The update failed:\n{e}\n\nYou can also download the newest EasyRemote-Setup.exe from the GitHub Releases page.")),
    }
}

/// One check. `manual`: answer in every case; otherwise only speak up for a build the person has not declined.
pub fn check(manual: bool) {
    if BUSY.swap(true, Ordering::SeqCst) {
        if manual {
            notice("An update is already being checked or installed.");
        }
        return;
    }
    check_inner(manual);
    BUSY.store(false, Ordering::SeqCst);
}

fn check_inner(manual: bool) {
    let found = match update::check_for_update() {
        Ok(f) => f,
        Err(e) => {
            if manual {
                notice(&format!("Could not check for updates:\n{e}"));
            }
            return;
        }
    };
    let Some(av) = found else {
        if manual {
            notice(&format!("EasyRemote is up to date (build {}).", crate::build_id()));
        }
        return;
    };
    if !manual && DECLINED.lock().map(|d| *d == av.build).unwrap_or(false) {
        return;
    }
    let size = if av.asset.size > 0 { format!(" ({:.1} MB)", av.asset.size as f64 / 1_048_576.0) } else { String::new() };
    let question = format!(
        "A newer EasyRemote is available (build {}, you have {}).\n\nDownload{size} and install it now? \
         The agent restarts for a few seconds; your phones reconnect by themselves.",
        av.build,
        crate::build_id()
    );
    if ask(&question) {
        install(&av);
    } else if let Ok(mut d) = DECLINED.lock() {
        *d = av.build.clone();
    }
}

// ------------------------------------------------------------------ automatic checks

fn switch_file() -> PathBuf {
    crate::config::dir().join("no-update-check")
}

pub fn auto_enabled() -> bool {
    !switch_file().exists()
}

pub fn set_auto(on: bool) {
    if on {
        let _ = std::fs::remove_file(switch_file());
    } else {
        let _ = std::fs::write(switch_file(), "the agent does not look for new builds by itself\n");
    }
}

/// A check a little after the start and then once a day, on its own thread.
pub fn start_background() {
    let _ = std::thread::Builder::new().name("update-check".into()).spawn(|| {
        std::thread::sleep(Duration::from_secs(45));
        loop {
            if auto_enabled() {
                check(false);
            }
            std::thread::sleep(Duration::from_secs(24 * 60 * 60));
        }
    });
}

/// `easyremote update-window-test`: opens the progress window for a moment (used by the Windows CI test, which has a desktop).
pub fn window_selftest() -> Result<(), String> {
    let file = std::env::temp_dir().join("easyremote-update-selftest.txt");
    let mut child = open_progress_window(&file).map_err(|e| e.to_string())?;
    std::thread::sleep(Duration::from_millis(1500));
    let _ = std::fs::write(&file, "50|Testing...");
    std::thread::sleep(Duration::from_millis(800));
    let _ = std::fs::write(&file, "done");
    let t0 = Instant::now();
    loop {
        if let Some(st) = child.try_wait().map_err(|e| e.to_string())? {
            let mut err = String::new();
            if let Some(mut e) = child.stderr.take() {
                use std::io::Read;
                let _ = e.read_to_string(&mut err);
            }
            let _ = std::fs::remove_file(&file);
            return if st.success() { Ok(()) } else { Err(format!("the progress window failed ({st}): {}", err.trim())) };
        }
        if t0.elapsed() > Duration::from_secs(15) {
            let _ = child.kill();
            return Err("the progress window did not close on its own".into());
        }
        std::thread::sleep(Duration::from_millis(200));
    }
}
