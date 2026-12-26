//! `easyremote network-setup` (Windows): the one-time settings that need administrator rights.
//!
//! * a Windows Firewall rule so phones on the home / office network can reach the agent without the
//!   "allow access" prompt;
//! * (see [`wake`]) the network adapter's "wake on magic packet" switch, so a phone can wake the sleeping PC.
//!
//! The command asks for administrator permission itself (UAC prompt) when it is not elevated, so the
//! installer and the user can simply run it.

use std::path::PathBuf;
use std::process::Command;

const RULE: &str = "EasyRemote";

fn daemon_exe() -> Result<PathBuf, String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let d = exe.with_file_name("easyremoted.exe");
    if d.exists() {
        Ok(d)
    } else {
        Err(format!("{} not found", d.display()))
    }
}

fn hidden(mut c: Command) -> Command {
    use std::os::windows::process::CommandExt;
    c.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    c
}

fn is_admin() -> bool {
    // `net session` only works for an elevated process
    hidden(Command::new("net")).arg("session").output().map(|o| o.status.success()).unwrap_or(false)
}

fn connected_public_network() -> bool {
    hidden(Command::new("powershell.exe"))
        .args(["-NoProfile", "-NonInteractive", "-Command", "(Get-NetConnectionProfile | ForEach-Object { $_.NetworkCategory }) -join ','"])
        .output()
        .map(|o| String::from_utf8_lossy(&o.stdout).contains("Public"))
        .unwrap_or(false)
}

/// What `easyremote status` says about the firewall: is there a rule for the program that is installed now?
pub fn firewall_status() -> String {
    let Ok(daemon) = daemon_exe() else { return "unknown".into() };
    let out = hidden(Command::new("netsh")).args(["advfirewall", "firewall", "show", "rule", &format!("name={RULE}"), "verbose"]).output();
    let Ok(out) = out else { return "unknown".into() };
    let text = String::from_utf8_lossy(&out.stdout).to_string();
    if !out.status.success() || !text.contains("Rule Name") {
        return "no EasyRemote rule (run `easyremote network-setup`; without it Windows may block phones)".into();
    }
    let here = daemon.display().to_string().to_lowercase();
    if text.to_lowercase().contains(&here) {
        "rule present for this install".into()
    } else {
        "a rule exists but for another folder (run `easyremote network-setup`)".into()
    }
}

/// Allow incoming connections to the agent on private and domain networks (home / work Wi-Fi).
/// Public networks (cafés) stay closed.
fn firewall() -> Result<String, String> {
    let daemon = daemon_exe()?;
    // idempotent: remove an older rule (also one that points at the previous install folder) first
    let _ = hidden(Command::new("netsh")).args(["advfirewall", "firewall", "delete", "rule", &format!("name={RULE}")]).output();
    // Windows calls a home Wi-Fi "Public" until someone changes it, and then blocks the phone: if a connected
    // network is Public, the rule covers Public too (the agent still needs pairing and checks the certificate).
    let public = connected_public_network();
    let profile = if public { "profile=any" } else { "profile=private,domain" };
    let out = hidden(Command::new("netsh"))
        .args(["advfirewall", "firewall", "add", "rule", &format!("name={RULE}"), "dir=in", "action=allow"])
        .arg(format!("program={}", daemon.display()))
        .args([profile, "enable=yes"])
        .output()
        .map_err(|e| e.to_string())?;
    if out.status.success() {
        Ok(if public {
            "Firewall: phones may connect. This PC's current network is set to \"Public\"; if it is your home network, \
             switch it to Private (Settings > Network & internet > Wi-Fi / Ethernet > network properties) and run this again."
                .into()
        } else {
            "Firewall: phones on private / domain networks may connect.".into()
        })
    } else {
        Err(format!("Firewall rule failed: {}", String::from_utf8_lossy(&out.stdout).trim()))
    }
}

/// Switch on "wake on magic packet" for every physical network card (the Windows equivalent of the
/// "Allow this device to wake the computer / Only allow a magic packet to wake the computer" check boxes
/// in the adapter's power-management tab).
fn wake() -> Result<String, String> {
    let script = r#"
$adapters = @(Get-NetAdapter -Physical -ErrorAction SilentlyContinue)
foreach ($a in $adapters) {
  $state = 'not supported by the driver'
  try { Set-NetAdapterPowerManagement -Name $a.Name -WakeOnMagicPacket Enabled -ErrorAction Stop; $state = 'enabled' } catch { }
  try { Set-NetAdapterAdvancedProperty -Name $a.Name -DisplayName 'Wake on Magic Packet' -DisplayValue 'Enabled' -ErrorAction Stop; $state = 'enabled' } catch { }
  try { powercfg /deviceenablewake "$($a.InterfaceDescription)" | Out-Null } catch { }
  "$($a.Name)|$($a.InterfaceDescription)|$state"
}
"#;
    let out = hidden(Command::new("powershell.exe"))
        .args(["-NoProfile", "-NonInteractive", "-Command", script])
        .output()
        .map_err(|e| e.to_string())?;
    let text = String::from_utf8_lossy(&out.stdout).to_string();
    let (message, any) = summarize_wake(&text);
    if any {
        Ok(message)
    } else {
        Err(message)
    }
}

/// Turns the adapter listing of [`wake`] into a message; the flag says whether any card now wakes the PC.
fn summarize_wake(text: &str) -> (String, bool) {
    let mut lines = Vec::new();
    let mut any = false;
    for l in text.lines().map(str::trim).filter(|l| !l.is_empty()) {
        let mut p = l.splitn(3, '|');
        let (Some(name), Some(desc), Some(state)) = (p.next(), p.next(), p.next()) else { continue };
        any |= state == "enabled";
        lines.push(format!("  {name} ({desc}): wake-up {state}"));
    }
    if lines.is_empty() {
        return ("Wake-up: no network card found.".into(), false);
    }
    let mut m = format!("Wake-up (Wake-on-LAN):\n{}", lines.join("\n"));
    m.push_str(if any {
        "\n  Also make sure \"Wake on LAN\" is on in the PC's BIOS / UEFI settings. A card connected by cable is the most reliable; Wi-Fi cards often cannot wake a PC."
    } else {
        "\n  No card accepted the setting, so this PC cannot be woken over the network (Wi-Fi cards often cannot)."
    });
    (m, any)
}

/// Runs `easyremote <args> --elevated` with administrator rights (UAC prompt) and waits for it.
fn relaunch_elevated(args: &[&str]) -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let list = args.iter().map(|a| format!("'{a}'")).collect::<Vec<_>>().join(",");
    let ps = format!(
        "$p = Start-Process -FilePath '{}' -ArgumentList {list},'--elevated' -Verb RunAs -Wait -PassThru; exit $p.ExitCode",
        exe.display().to_string().replace('\'', "''")
    );
    let st = hidden(Command::new("powershell.exe")).args(["-NoProfile", "-NonInteractive", "-Command", &ps]).status().map_err(|e| e.to_string())?;
    if st.success() {
        Ok(())
    } else {
        Err("administrator permission was not given, or the setup failed (see agent.log)".into())
    }
}

/// Runs the setup. Not elevated → asks for administrator permission and runs itself again, elevated.
pub fn run(args: &[String]) -> Result<(), String> {
    let elevated_child = args.iter().any(|a| a == "--elevated");
    if !elevated_child && !is_admin() {
        return relaunch_elevated(&["network-setup"]);
    }
    let mut failed = None;
    for step in [firewall, wake] {
        match step() {
            Ok(m) => {
                crate::log::write(&m);
                println!("{m}");
            }
            Err(e) => {
                crate::log::write(&e);
                println!("{e}");
                failed = Some(e);
            }
        }
    }
    failed.map_or(Ok(()), Err)
}

// ------------------------------------------------------------------ lock screen helper (opt-in)

const TASK: &str = "EasyRemoteSecure";

fn powershell(script: &str) -> Result<String, String> {
    let out = hidden(Command::new("powershell.exe")).args(["-NoProfile", "-NonInteractive", "-Command", script]).output().map_err(|e| e.to_string())?;
    let text = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr)).trim().to_string();
    if out.status.success() {
        Ok(text)
    } else {
        Err(text)
    }
}

fn ps_quote(p: &std::path::Path) -> String {
    p.display().to_string().replace('\'', "''")
}

fn helper_listening() -> bool {
    use std::net::{Ipv4Addr, SocketAddr, TcpStream};
    let addr = SocketAddr::from((Ipv4Addr::LOCALHOST, crate::secure::HELPER_PORT));
    TcpStream::connect_timeout(&addr, std::time::Duration::from_millis(300)).is_ok()
}

fn task_registered() -> bool {
    hidden(Command::new("schtasks")).args(["/Query", "/TN", TASK]).output().map(|o| o.status.success()).unwrap_or(false)
}

/// What `easyremote status` says about the lock screen helper.
pub fn secure_status() -> String {
    let installed = crate::secure::secure_dir().join(crate::secure::SECURE_EXE);
    if !installed.exists() && !task_registered() {
        return "off (enable with `easyremote secure-setup on` to control the sign-in / lock screen)".into();
    }
    let mut parts = vec![if task_registered() { "scheduled task present".to_string() } else { "scheduled task MISSING".to_string() }];
    parts.push(if helper_listening() { "helper running".into() } else { "helper NOT running (it starts at boot; try `easyremote secure-setup on` again)".into() });
    if let (Ok(here), Ok(there)) = (daemon_exe().and_then(|d| std::fs::read(d).map_err(|e| e.to_string())), std::fs::read(&installed)) {
        if here != there {
            parts.push("older than this install (run `easyremote secure-setup on` to refresh)".into());
        }
    }
    format!("on, {}", parts.join(", "))
}

fn secure_on() -> Result<String, String> {
    let dir = crate::secure::secure_dir();
    let target = dir.join(crate::secure::SECURE_EXE);
    // stop a running older copy first (it locks the file)
    let _ = hidden(Command::new("schtasks")).args(["/End", "/TN", TASK]).output();
    let _ = hidden(Command::new("taskkill")).args(["/F", "/IM", crate::secure::SECURE_EXE]).output();
    std::thread::sleep(std::time::Duration::from_millis(700));
    // start from an empty folder: the permissions are set on the folder first, and the program copied in
    // afterwards inherits them (setting them on the file afterwards with /T leaves it with an empty list)
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).map_err(|e| format!("cannot create {}: {e}", dir.display()))?;
    // only SYSTEM and administrators may change this folder; SYSTEM runs the program in it
    let acl = hidden(Command::new("icacls"))
        .arg(&dir)
        .args(["/inheritance:r", "/grant:r", "*S-1-5-18:(OI)(CI)F", "*S-1-5-32-544:(OI)(CI)F", "*S-1-5-32-545:(OI)(CI)RX", "/C", "/Q"])
        .output()
        .map_err(|e| e.to_string())?;
    if !acl.status.success() {
        let _ = std::fs::remove_dir_all(&dir);
        return Err(format!("cannot restrict access to {}: {}", dir.display(), String::from_utf8_lossy(&acl.stdout).trim()));
    }
    std::fs::copy(daemon_exe()?, &target).map_err(|e| format!("cannot copy the program to {}: {e}", target.display()))?;
    let script = format!(
        r#"$ErrorActionPreference = 'Stop'
$a = New-ScheduledTaskAction -Execute '{exe}' -Argument '--secure-launcher'
$t = New-ScheduledTaskTrigger -AtStartup
$p = New-ScheduledTaskPrincipal -UserId 'SYSTEM' -LogonType ServiceAccount -RunLevel Highest
$s = New-ScheduledTaskSettingsSet -AllowStartIfOnBatteries -DontStopIfGoingOnBatteries -StartWhenAvailable -ExecutionTimeLimit (New-TimeSpan -Seconds 0) -RestartCount 99 -RestartInterval (New-TimeSpan -Minutes 1)
Register-ScheduledTask -TaskName '{TASK}' -Action $a -Trigger $t -Principal $p -Settings $s -Force | Out-Null
Start-ScheduledTask -TaskName '{TASK}'"#,
        exe = ps_quote(&target)
    );
    powershell(&script).map_err(|e| format!("cannot register the scheduled task: {e}"))?;
    for _ in 0..20 {
        if helper_listening() {
            return Ok("Lock screen: on. The sign-in / lock screen can now be controlled from the phone.".into());
        }
        std::thread::sleep(std::time::Duration::from_millis(500));
    }
    Ok(format!(
        "Lock screen: installed, but the helper is not answering yet. It starts by itself at the next boot. Log: {}",
        dir.join("secure.log").display()
    ))
}

fn secure_off() -> Result<String, String> {
    let dir = crate::secure::secure_dir();
    let _ = hidden(Command::new("schtasks")).args(["/End", "/TN", TASK]).output();
    let _ = powershell(&format!("Unregister-ScheduledTask -TaskName '{TASK}' -Confirm:$false -ErrorAction SilentlyContinue"));
    let _ = hidden(Command::new("taskkill")).args(["/F", "/IM", crate::secure::SECURE_EXE]).output();
    for _ in 0..10 {
        std::thread::sleep(std::time::Duration::from_millis(300));
        if !dir.exists() || std::fs::remove_dir_all(&dir).is_ok() {
            return Ok("Lock screen: off. The helper and its files are removed.".into());
        }
    }
    Err(format!("Lock screen: switched off, but {} could not be deleted (delete it by hand)", dir.display()))
}

/// `easyremote secure-setup on|off|status`
pub fn secure(args: &[String]) -> Result<(), String> {
    let what = args.first().map(String::as_str).unwrap_or("status");
    if what == "status" {
        println!("Lock screen: {}", secure_status());
        return Ok(());
    }
    if what != "on" && what != "off" {
        return Err("usage: easyremote secure-setup on|off|status".into());
    }
    let elevated_child = args.iter().any(|a| a == "--elevated");
    if !elevated_child && !is_admin() {
        return relaunch_elevated(&["secure-setup", what]);
    }
    let r = if what == "on" { secure_on() } else { secure_off() };
    match &r {
        Ok(m) => {
            crate::log::write(m);
            println!("{m}");
        }
        Err(e) => {
            crate::log::write(e);
            println!("{e}");
        }
    }
    r.map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wake_summary() {
        let (m, any) = summarize_wake("Ethernet|Realtek PCIe GbE|enabled\r\nWi-Fi|Intel AX200|not supported by the driver\r\n");
        assert!(any);
        assert!(m.contains("Ethernet (Realtek PCIe GbE): wake-up enabled"));
        assert!(m.contains("Wi-Fi (Intel AX200): wake-up not supported by the driver"));
        let (m, any) = summarize_wake("");
        assert!(!any && m.contains("no network card"));
        let (_, any) = summarize_wake("Wi-Fi|Intel|not supported by the driver");
        assert!(!any);
    }
}
