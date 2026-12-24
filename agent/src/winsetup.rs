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

/// Allow incoming connections to the agent on private and domain networks (home / work Wi-Fi).
/// Public networks (cafés) stay closed.
fn firewall() -> Result<String, String> {
    let daemon = daemon_exe()?;
    // idempotent: remove an older rule (also one that points at the previous install folder) first
    let _ = hidden(Command::new("netsh")).args(["advfirewall", "firewall", "delete", "rule", &format!("name={RULE}")]).output();
    let out = hidden(Command::new("netsh"))
        .args(["advfirewall", "firewall", "add", "rule", &format!("name={RULE}"), "dir=in", "action=allow"])
        .arg(format!("program={}", daemon.display()))
        .args(["profile=private,domain", "enable=yes"])
        .output()
        .map_err(|e| e.to_string())?;
    if out.status.success() {
        Ok("Firewall: phones on private / domain networks may connect.".into())
    } else {
        Err(format!("Firewall rule failed: {}", String::from_utf8_lossy(&out.stdout).trim()))
    }
}

/// Runs the setup. Not elevated → asks for administrator permission and runs itself again, elevated.
pub fn run(args: &[String]) -> Result<(), String> {
    let elevated_child = args.iter().any(|a| a == "--elevated");
    if !elevated_child && !is_admin() {
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        let ps = format!(
            "$p = Start-Process -FilePath '{}' -ArgumentList 'network-setup','--elevated' -Verb RunAs -Wait -PassThru; exit $p.ExitCode",
            exe.display().to_string().replace('\'', "''")
        );
        let st = hidden(Command::new("powershell.exe"))
            .args(["-NoProfile", "-NonInteractive", "-Command", &ps])
            .status()
            .map_err(|e| e.to_string())?;
        return if st.success() { Ok(()) } else { Err("administrator permission was not given, or the setup failed (see agent.log)".into()) };
    }
    let mut failed = None;
    for step in [firewall] {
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
