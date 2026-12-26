//! Windows lock screen / sign-in / UAC support (optional, installed with `easyremote secure-setup on`).
//!
//! A normal program cannot send input to the lock screen: it lives on a separate "secure desktop" that
//! only SYSTEM processes may use. So there are three pieces:
//!
//! * **launcher** (`easyremote-secure.exe --secure-launcher`, a SYSTEM scheduled task started at boot):
//!   watches which session is on the console and keeps a helper running in it;
//! * **helper** (`--secure-helper <session>`, SYSTEM, in the console session): listens on 127.0.0.1,
//!   follows the *input desktop* (sign-in screen, lock screen, UAC prompt or the normal desktop) and
//!   injects the mouse / keyboard input it receives;
//! * the **agent** (normal user process): [`LockAware`] wraps its input backend. While the input
//!   desktop is a secure one it forwards mouse and keyboard to the helper instead of injecting itself.
//!
//! The helper deliberately does **nothing on the normal desktop** (the agent does that itself, with the
//! user's own rights) and **nothing while a UAC prompt is up**: otherwise any program of the signed-in user
//! could use the SYSTEM helper to drive elevated windows or click "Yes" on its own elevation request.
//! It acts only on the sign-in / lock screen.
//!
//! The helper only accepts a connection that starts with the secret in the signed-in user's
//! `%APPDATA%\EasyRemote\secure.token` (readable by that user and by SYSTEM only). Its program file is
//! a copy in `%ProgramData%\EasyRemote\secure`, which ordinary users cannot modify (SYSTEM never runs
//! code from a folder a user can write to).

use crate::input::{windows::WindowsInput, InputBackend, VolumeState};
use crate::proto::{Button, Key, Media};
use crate::securewire::{self, Op};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use windows::core::{PCWSTR, PWSTR};
use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::Security::{
    DuplicateTokenEx, SecurityImpersonation, SetTokenInformation, TokenPrimary, TokenSessionId, TOKEN_ACCESS_MASK,
};
use windows::Win32::System::RemoteDesktop::{WTSGetActiveConsoleSessionId, WTSQueryUserToken};
use windows::Win32::System::StationsAndDesktops::{
    CloseDesktop, GetUserObjectInformationW, OpenInputDesktop, SetThreadDesktop, DESKTOP_ACCESS_FLAGS, DESKTOP_CONTROL_FLAGS,
    HDESK, UOI_NAME,
};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::Threading::{
    CreateProcessAsUserW, GetCurrentProcess, GetExitCodeProcess, OpenProcessToken, TerminateProcess, CREATE_NO_WINDOW,
    PROCESS_INFORMATION, STARTUPINFOW,
};

pub const HELPER_PORT: u16 = 47823;
pub const SECURE_EXE: &str = "easyremote-secure.exe";
const TOKEN_FILE: &str = "secure.token";
const DESKTOP_SWITCHDESKTOP: u32 = 0x0100;
const GENERIC_ALL: u32 = 0x1000_0000;
const STILL_ACTIVE: u32 = 259;

/// `%ProgramData%\EasyRemote\secure`
pub fn secure_dir() -> PathBuf {
    PathBuf::from(std::env::var("ProgramData").unwrap_or_else(|_| "C:\\ProgramData".into())).join("EasyRemote").join("secure")
}

fn slog(msg: &str) {
    let path = secure_dir().join("secure.log");
    if std::fs::metadata(&path).map(|m| m.len() > 200_000).unwrap_or(false) {
        let _ = std::fs::remove_file(&path);
    }
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(path) {
        let _ = writeln!(f, "[{}] {msg}", crate::config::now_secs());
    }
}

// ------------------------------------------------------------------ the agent's side

/// The secret the helper expects from the agent; created on first use.
pub fn ensure_token(dir: &Path) -> String {
    let path = dir.join(TOKEN_FILE);
    if let Ok(t) = std::fs::read_to_string(&path) {
        let t = t.trim().to_string();
        if t.len() == 64 {
            return t;
        }
    }
    let mut bytes = [0u8; 32];
    rand::RngCore::fill_bytes(&mut rand::thread_rng(), &mut bytes);
    let t = hex::encode(bytes);
    let _ = std::fs::create_dir_all(dir);
    let _ = std::fs::write(&path, &t);
    t
}

/// Is the input desktop one this (non-SYSTEM) process may not use: the lock screen, the sign-in screen
/// or a UAC prompt? Opening it for switching only succeeds for the normal desktop.
pub fn input_desktop_is_secure() -> bool {
    unsafe {
        match OpenInputDesktop(DESKTOP_CONTROL_FLAGS(0), false, DESKTOP_ACCESS_FLAGS(DESKTOP_SWITCHDESKTOP)) {
            Ok(h) => {
                let _ = CloseDesktop(h);
                false
            }
            Err(_) => true,
        }
    }
}

struct HelperClient {
    token: String,
    stream: Option<TcpStream>,
    retry_at: Instant,
}

impl HelperClient {
    fn send(&mut self, op: &Op) -> bool {
        if self.stream.is_none() && Instant::now() >= self.retry_at {
            let addr = SocketAddr::from((Ipv4Addr::LOCALHOST, HELPER_PORT));
            self.stream = TcpStream::connect_timeout(&addr, Duration::from_millis(300)).ok().and_then(|mut s| {
                s.set_nodelay(true).ok()?;
                s.write_all(format!("AUTH {}\n", self.token).as_bytes()).ok()?;
                Some(s)
            });
            if self.stream.is_none() {
                self.retry_at = Instant::now() + Duration::from_secs(2);
            }
        }
        let Some(s) = self.stream.as_mut() else { return false };
        if s.write_all(securewire::encode(op).as_bytes()).is_err() {
            self.stream = None;
            self.retry_at = Instant::now() + Duration::from_secs(1);
            return false;
        }
        true
    }
}

/// The agent's input backend: the normal one, except on the lock screen where the helper is used.
pub struct LockAware {
    local: WindowsInput,
    client: HelperClient,
    secure: bool,
    checked: Instant,
}

impl LockAware {
    pub fn new(local: WindowsInput) -> Self {
        let token = ensure_token(&crate::config::dir());
        LockAware {
            local,
            client: HelperClient { token, stream: None, retry_at: Instant::now() },
            secure: false,
            checked: Instant::now() - Duration::from_secs(1),
        }
    }

    /// Forward this operation to the helper? (Only while a secure desktop is shown and the helper answers.)
    fn forward(&mut self, op: Op) -> bool {
        if self.checked.elapsed() > Duration::from_millis(250) {
            self.secure = input_desktop_is_secure();
            self.checked = Instant::now();
        }
        self.secure && self.client.send(&op)
    }
}

impl InputBackend for LockAware {
    fn mouse_move(&mut self, dx: i32, dy: i32) {
        if !self.forward(Op::Move(dx, dy)) {
            self.local.mouse_move(dx, dy);
        }
    }
    fn scroll(&mut self, dx: i32, dy: i32) {
        if !self.forward(Op::Scroll(dx, dy)) {
            self.local.scroll(dx, dy);
        }
    }
    fn button(&mut self, b: Button, down: bool) {
        if !self.forward(Op::Button(b, down)) {
            self.local.button(b, down);
        }
    }
    fn key(&mut self, k: Key, down: bool) {
        if !self.forward(Op::Key(k, down)) {
            self.local.key(k, down);
        }
    }
    fn text(&mut self, s: &str) {
        if !self.forward(Op::Text(s.to_string())) {
            self.local.text(s);
        }
    }
    fn media(&mut self, m: Media) {
        self.local.media(m);
    }
    fn volume_step(&mut self, steps: i8) -> Option<VolumeState> {
        self.local.volume_step(steps)
    }
    fn mute_toggle(&mut self) -> Option<VolumeState> {
        self.local.mute_toggle()
    }
    fn volume_state(&mut self) -> Option<VolumeState> {
        self.local.volume_state()
    }
}

// ------------------------------------------------------------------ the helper (SYSTEM, console session)

/// Is a UAC consent prompt (consent.exe) on screen?
fn uac_prompt_open() -> bool {
    unsafe {
        let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else { return true }; // unsure: stay out
        let mut e = PROCESSENTRY32W { dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        let mut found = false;
        let mut more = Process32FirstW(snap, &mut e).is_ok();
        while more {
            let len = e.szExeFile.iter().position(|c| *c == 0).unwrap_or(e.szExeFile.len());
            if String::from_utf16_lossy(&e.szExeFile[..len]).eq_ignore_ascii_case("consent.exe") {
                found = true;
                break;
            }
            more = Process32NextW(snap, &mut e).is_ok();
        }
        let _ = CloseHandle(snap);
        found
    }
}

/// The name of a desktop ("Default" = the user's, "Winlogon" = sign-in / lock screen / UAC).
fn desktop_name(h: HDESK) -> String {
    let mut buf = [0u16; 128];
    unsafe {
        let mut needed = 0u32;
        if GetUserObjectInformationW(HANDLE(h.0), UOI_NAME, Some(buf.as_mut_ptr() as *mut _), (buf.len() * 2) as u32, Some(&mut needed)).is_err() {
            return String::new();
        }
    }
    let len = buf.iter().position(|c| *c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..len])
}

/// Input that goes to the sign-in / lock screen, and only there.
struct DesktopInput {
    inner: WindowsInput,
    current: Option<HDESK>,
    allowed: bool,
    checked: Instant,
}

impl DesktopInput {
    fn new() -> Self {
        DesktopInput { inner: WindowsInput::new(), current: None, allowed: false, checked: Instant::now() - Duration::from_secs(1) }
    }

    /// Follow the input desktop (lock screen <-> desktop) and decide whether input may be sent to it now.
    fn refresh(&mut self) {
        unsafe {
            let Ok(h) = OpenInputDesktop(DESKTOP_CONTROL_FLAGS(0), false, DESKTOP_ACCESS_FLAGS(GENERIC_ALL)) else {
                self.allowed = false;
                return;
            };
            let name = desktop_name(h);
            if SetThreadDesktop(h).is_ok() {
                if let Some(old) = self.current.replace(h) {
                    let _ = CloseDesktop(old); // the thread has left it, so this works
                }
            } else {
                let _ = CloseDesktop(h);
                self.allowed = false;
                return;
            }
            self.allowed = name.eq_ignore_ascii_case("Winlogon") && !uac_prompt_open();
        }
    }

    fn apply(&mut self, op: Op) {
        if self.checked.elapsed() > Duration::from_millis(200) {
            self.refresh();
            self.checked = Instant::now();
        }
        let release = matches!(op, Op::Key(_, false) | Op::Button(_, false));
        if !self.allowed && !release {
            return;
        }
        match op {
            Op::Move(x, y) => self.inner.mouse_move(x, y),
            Op::Scroll(x, y) => self.inner.scroll(x, y),
            Op::Button(b, d) => self.inner.button(b, d),
            Op::Key(k, d) => self.inner.key(k, d),
            Op::Text(t) => self.inner.text(&t),
        }
    }
}

/// The token of the user signed in to `session`, from that user's profile (None: nobody is signed in).
fn expected_token(session: u32) -> Option<String> {
    use windows::Win32::System::Com::CoTaskMemFree;
    use windows::Win32::UI::Shell::{SHGetKnownFolderPath, FOLDERID_RoamingAppData, KF_FLAG_DEFAULT};
    unsafe {
        let mut user = HANDLE::default();
        WTSQueryUserToken(session, &mut user).ok()?;
        let folder = SHGetKnownFolderPath(&FOLDERID_RoamingAppData, KF_FLAG_DEFAULT, Some(user));
        let _ = CloseHandle(user);
        let folder = folder.ok()?;
        let path = folder.to_string().ok();
        CoTaskMemFree(Some(folder.0 as *const _));
        let text = std::fs::read_to_string(PathBuf::from(path?).join("EasyRemote").join(TOKEN_FILE)).ok()?;
        let t = text.trim().to_string();
        (t.len() == 64).then_some(t)
    }
}

fn serve_connection(stream: TcpStream, session: u32) {
    let mut reader = BufReader::new(stream);
    let mut first = String::new();
    if reader.by_ref().take(200).read_line(&mut first).is_err() {
        return;
    }
    let sent = first.trim().strip_prefix("AUTH ").unwrap_or("");
    match expected_token(session) {
        Some(t) if constant_time_eq(t.as_bytes(), sent.as_bytes()) => {}
        _ => {
            slog("a connection with the wrong or an unreadable secret was refused");
            return;
        }
    }
    let mut input = DesktopInput::new();
    let mut held_keys: Vec<Key> = Vec::new();
    let mut held_buttons: Vec<Button> = Vec::new();
    let mut line = String::new();
    loop {
        line.clear();
        match reader.by_ref().take(1024).read_line(&mut line) {
            Ok(0) | Err(_) => break,
            Ok(_) => {}
        }
        let Some(op) = securewire::parse(&line) else { continue };
        match &op {
            Op::Key(k, true) => held_keys.push(*k),
            Op::Key(k, false) => held_keys.retain(|h| h != k),
            Op::Button(b, true) => held_buttons.push(*b),
            Op::Button(b, false) => held_buttons.retain(|h| h != b),
            _ => {}
        }
        input.apply(op);
    }
    // the agent went away: do not leave anything pressed
    for k in held_keys {
        input.apply(Op::Key(k, false));
    }
    for b in held_buttons {
        input.apply(Op::Button(b, false));
    }
}

fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

/// `easyremote-secure.exe --secure-helper <session>`
pub fn run_helper(session: u32) -> Result<(), String> {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, HELPER_PORT)).map_err(|e| format!("helper cannot listen: {e}"))?;
    slog(&format!("helper started for session {session}"));
    for conn in listener.incoming().flatten() {
        let _ = conn.set_nodelay(true);
        std::thread::spawn(move || serve_connection(conn, session));
    }
    Ok(())
}

// ------------------------------------------------------------------ the launcher (SYSTEM, session 0)

struct Child {
    process: HANDLE,
    session: u32,
}

fn is_alive(p: HANDLE) -> bool {
    let mut code = 0u32;
    unsafe { GetExitCodeProcess(p, &mut code).is_ok() && code == STILL_ACTIVE }
}

/// Start this program as `--secure-helper` with a SYSTEM token placed in `session`.
unsafe fn spawn_in_session(exe: &Path, session: u32) -> Result<HANDLE, String> {
    let mut own = HANDLE::default();
    // TOKEN_DUPLICATE | TOKEN_QUERY; the copy below is made with MAXIMUM_ALLOWED
    OpenProcessToken(GetCurrentProcess(), TOKEN_ACCESS_MASK(0x0002 | 0x0008), &mut own).map_err(|e| format!("OpenProcessToken: {e}"))?;
    let mut dup = HANDLE::default();
    let r = DuplicateTokenEx(own, TOKEN_ACCESS_MASK(0x0200_0000), None, SecurityImpersonation, TokenPrimary, &mut dup);
    let _ = CloseHandle(own);
    r.map_err(|e| format!("DuplicateTokenEx: {e}"))?;
    if let Err(e) = SetTokenInformation(dup, TokenSessionId, &session as *const u32 as *const _, 4) {
        let _ = CloseHandle(dup);
        return Err(format!("SetTokenInformation: {e}"));
    }
    let mut cmd: Vec<u16> = format!("\"{}\" --secure-helper {}", exe.display(), session).encode_utf16().chain([0]).collect();
    let mut desktop: Vec<u16> = "winsta0\\default".encode_utf16().chain([0]).collect();
    let si = STARTUPINFOW { cb: std::mem::size_of::<STARTUPINFOW>() as u32, lpDesktop: PWSTR(desktop.as_mut_ptr()), ..Default::default() };
    let mut pi = PROCESS_INFORMATION::default();
    let r = CreateProcessAsUserW(
        Some(dup),
        PCWSTR::null(),
        Some(PWSTR(cmd.as_mut_ptr())),
        None,
        None,
        false,
        CREATE_NO_WINDOW,
        None,
        PCWSTR::null(),
        &si,
        &mut pi,
    );
    let _ = CloseHandle(dup);
    r.map_err(|e| format!("CreateProcessAsUserW: {e}"))?;
    let _ = CloseHandle(pi.hThread);
    Ok(pi.hProcess)
}

/// `easyremote-secure.exe --secure-launcher`: never returns.
pub fn run_launcher() -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    slog("launcher started");
    let mut child: Option<Child> = None;
    let mut last_error = String::new();
    loop {
        let session = unsafe { WTSGetActiveConsoleSessionId() };
        if session != 0xFFFF_FFFF {
            let alive = child.as_ref().map(|c| c.session == session && is_alive(c.process)).unwrap_or(false);
            if !alive {
                if let Some(c) = child.take() {
                    unsafe {
                        let _ = TerminateProcess(c.process, 0);
                        let _ = CloseHandle(c.process);
                    }
                }
                match unsafe { spawn_in_session(&exe, session) } {
                    Ok(process) => {
                        slog(&format!("helper started in session {session}"));
                        child = Some(Child { process, session });
                    }
                    Err(e) => {
                        if e != last_error {
                            slog(&format!("cannot start the helper in session {session}: {e}"));
                            last_error = e;
                        }
                    }
                }
            }
        }
        std::thread::sleep(Duration::from_secs(2));
    }
}
