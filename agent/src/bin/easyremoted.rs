// The background agent. On Windows it is a GUI-subsystem binary so that no console window appears
// when it starts at login; errors go to agent.log in the config directory.
#![cfg_attr(windows, windows_subsystem = "windows")]

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mock = args.iter().any(|a| a == "--mock");
    let foreground = args.iter().any(|a| a == "--foreground" || a == "-f") || mock;
    if args.iter().any(|a| a == "--help" || a == "-h") {
        println!("easyremoted [--foreground] [--mock] [--pair]\n  --pair        (Windows) show the pairing window of the running agent\n  --foreground  also log to the terminal\n  --mock        do not touch the PC, just log the events (for testing)");
        return;
    }
    #[cfg(windows)]
    {
        // the optional lock-screen helper runs from the same program (see secure.rs)
        if args.iter().any(|a| a == "--secure-launcher") {
            let _ = easyremote::secure::run_launcher();
            return;
        }
        if let Some(i) = args.iter().position(|a| a == "--secure-helper") {
            let session = args.get(i + 1).and_then(|s| s.parse().ok()).unwrap_or(1);
            let _ = easyremote::secure::run_helper(session);
            return;
        }
    }
    if let Err(e) = easyremote::daemon::run(mock, foreground) {
        easyremote::log::write(&format!("fatal: {e}"));
        eprintln!("easyremoted: {e}");
        std::process::exit(1);
    }
}
