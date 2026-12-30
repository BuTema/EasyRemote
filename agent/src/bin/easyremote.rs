//! `easyremote` — command-line control for the EasyRemote agent.

use easyremote::{autostart, config, discovery, hostenv, pairing};

const HELP: &str = "\
EasyRemote — control this PC from your phone

USAGE:
  easyremote pair [--host <ip>]   Show a QR code + code to pair a phone (valid 5 minutes)
  easyremote devices              List paired phones
  easyremote rename <name>        Give this PC a new name (phones show it)
  easyremote rename-phone <id|name> <new name>   Rename a paired phone
  easyremote revoke <id|name|all> Remove a paired phone
  easyremote status               Show name, address, fingerprint
  easyremote autostart on|off     Start the agent automatically at login
  easyremote secure-setup on|off|status
                                  (Windows) optional: control the sign-in / lock screen from the phone; asks for administrator permission
  easyremote network-setup        (Windows) allow phones through the firewall and enable wake-up; asks for administrator permission
  easyremote host-setup           Print the one-time computer setup script (use:  easyremote host-setup | sudo sh)
  easyremote run                  Run the agent in this terminal (same as easyremoted -f)
  easyremote update [--apply]     Check for a newer build; with --apply download, install it and restart the agent
  easyremote type-test [text]     Type a test text into the window that has focus after 4 seconds (troubleshooting keyboard input)
  easyremote audio-debug          Print what the audio system reports (for troubleshooting volume / mute)
";

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let code = match run(&args) {
        Ok(()) => 0,
        Err(e) => {
            eprintln!("error: {e}");
            1
        }
    };
    std::process::exit(code);
}

/// The name other devices on the network can use for this PC (`<hostname>.local`).
fn mdns_name() -> String {
    let h = gethostname::gethostname().to_string_lossy().trim().to_lowercase().replace(' ', "-");
    if h.is_empty() { "pc".to_string() } else { h }
}

fn run(args: &[String]) -> Result<(), String> {
    let dir = config::dir();
    let cmd = args.first().map(|s| s.as_str()).unwrap_or("help");
    match cmd {
        "pair" => {
            let cfg = config::load_config(&dir).map_err(|e| e.to_string())?;
            let id = config::load_identity(&dir).map_err(|e| e.to_string())?;
            let host = match args.iter().position(|a| a == "--host") {
                Some(i) => args.get(i + 1).cloned().ok_or("--host needs a value")?,
                None => discovery::local_ip()
                    .map(|ip| ip.to_string())
                    .ok_or("could not detect the LAN address; pass it with --host <ip>")?,
            };
            let secret = pairing::start(&dir).map_err(|e| e.to_string())?;
            let running = autostart::ensure_running(cfg.port);
            let uri = pairing::uri(&host, cfg.port, &id.fingerprint, &secret, &cfg.name);
            println!("{}", pairing::qr(&uri));
            println!("In the EasyRemote app on your phone: Add PC → scan this QR code.");
            println!();
            println!("No camera? Choose \"Enter code\" and type:");
            println!("    Code:  {}", pairing::group(&secret));
            println!("    Address: {}:{}", host, cfg.port);
            println!();
            let code = pairing::group(&secret);
            println!("No app (iPhone, or any phone with a browser)? Open this link on the phone, same Wi-Fi:");
            println!("    https://{}:{}/#{}", host, cfg.port, code);
            println!("The browser warns about the certificate (it is this PC's own): choose Show Details / Advanced and continue.");
            println!("On iPhone then use Share → Add to Home Screen. If the PC's address keeps changing, pair using this link instead:");
            println!("    https://{}.local:{}/#{}", mdns_name(), cfg.port, code);
            if let Some(ts) = discovery::tailscale_ip() {
                println!("Away from home (Tailscale is on this PC), the same link through Tailscale:");
                println!("    https://{}:{}/#{}", ts, cfg.port, code);
            }
            println!();
            println!("Valid for {} minutes, one phone.", pairing::WINDOW_SECS / 60);
            if !running {
                println!();
                println!("WARNING: the agent still is not running, so phones cannot connect. Run `easyremote autostart on`, then look at {} for the reason.", dir.join("agent.log").display());
            }
            Ok(())
        }
        "devices" => {
            let devices = config::load_devices(&dir);
            if devices.is_empty() {
                println!("No paired phones. Run `easyremote pair`.");
            }
            for d in devices {
                println!("{}  {}", d.id, d.name);
            }
            Ok(())
        }
        "rename" => {
            let name = args[1..].join(" ");
            if name.trim().is_empty() {
                return Err("usage: easyremote rename <new name of this PC>".into());
            }
            let n = config::set_pc_name(&dir, &name).map_err(|e| e.to_string())?;
            println!("This PC is now called “{n}”. Phones show the new name the next time they connect.");
            Ok(())
        }
        "rename-phone" => {
            let which = args.get(1).ok_or("usage: easyremote rename-phone <id|name> <new name>")?;
            let name = args[2..].join(" ");
            if name.trim().is_empty() {
                return Err("usage: easyremote rename-phone <id|name> <new name>".into());
            }
            let n = config::rename_device(&dir, which, &name).map_err(|e| e.to_string())?;
            if n == 0 {
                return Err(format!("no paired phone with the id or name “{which}” (see `easyremote devices`)"));
            }
            println!("Renamed {n} phone(s).");
            Ok(())
        }
        "revoke" => {
            let which = args.get(1).ok_or("usage: easyremote revoke <id|name|all>")?;
            let n = config::revoke(&dir, which).map_err(|e| e.to_string())?;
            println!("Removed {} device(s).", n);
            Ok(())
        }
        "status" => {
            let cfg = config::load_config(&dir).map_err(|e| e.to_string())?;
            let id = config::load_identity(&dir).map_err(|e| e.to_string())?;
            println!("Name:         {}", cfg.name);
            println!(
                "Address:      {}:{}",
                discovery::local_ip().map(|i| i.to_string()).unwrap_or_else(|| "?".into()),
                cfg.port
            );
            match discovery::tailscale_ip() {
                Some(ip) => println!("Tailscale:    {}:{} (remote access)", ip, cfg.port),
                None => println!("Tailscale:    not detected (install it on this PC for access from other networks)"),
            }
            println!("Fingerprint:  {}", id.fingerprint);
            {
                let macs = discovery::compute_lan_macs();
                if macs.is_empty() {
                    println!("Wake-up MAC:  none found (a phone cannot wake this PC; needs a network card with a private LAN address)");
                } else {
                    println!("Wake-up MAC:  {} (sent to paired phones so they can wake this PC)", macs.join(", "));
                }
            }
            println!("Build:        {} ({})", easyremote::build_id(), env!("CARGO_PKG_VERSION"));
            #[cfg(windows)]
            println!("Firewall:     {}", easyremote::winsetup::firewall_status());
            #[cfg(windows)]
            println!("Lock screen:  {}", easyremote::winsetup::secure_status());
            println!("Agent:        {}", if autostart::is_running(cfg.port) { "running" } else { "NOT running (start it: easyremote autostart on)" });
            println!("Paired:       {}", config::load_devices(&dir).len());
            println!("Pairing open: {}", if pairing::is_open(&dir) { "yes" } else { "no" });
            println!("Config dir:   {}", dir.display());
            Ok(())
        }
        "autostart" => match args.get(1).map(|s| s.as_str()) {
            Some("on") => autostart::enable().map(|m| println!("{m}")),
            Some("off") => autostart::disable().map(|m| println!("{m}")),
            _ => Err("usage: easyremote autostart on|off".into()),
        },
        "host-setup" => {
            // plain script on stdout only, so that it can be piped straight into `sudo sh`
            print!("{}", hostenv::HOST_SETUP_SCRIPT);
            Ok(())
        }
        "audio-debug" => {
            println!("{}", easyremote::input::audio_debug());
            Ok(())
        }
        "update" => easyremote::update::run(&args[1..]),
        "type-test" => {
            let text = args.get(1).cloned().unwrap_or_else(|| "Привіт, hello! 123 ёжик".to_string());
            let mut backend = easyremote::input::create_real()?;
            eprintln!("click into a text field now: typing in 4 seconds...");
            std::thread::sleep(std::time::Duration::from_secs(4));
            backend.text(&text);
            std::thread::sleep(std::time::Duration::from_millis(300));
            Ok(())
        }
        #[cfg(windows)]
        "network-setup" => easyremote::winsetup::run(&args[1..]),
        #[cfg(windows)]
        "update-window-test" => easyremote::updateui::window_selftest(),
        #[cfg(windows)]
        "secure-setup" => easyremote::winsetup::secure(&args[1..]),
        "run" => easyremote::daemon::run(false, true),
        _ => {
            print!("{HELP}");
            Ok(())
        }
    }
}
