//! TLS + WebSocket server: handshake (pair / auth), then binary input frames.

use crate::config::{self, Identity};
use crate::input::InputHandle;
use crate::pairing::{self, PairError};
use crate::proto::{self, PROTO_VERSION};
use futures_util::{SinkExt, StreamExt};
use serde::Deserialize;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;
use std::pin::Pin;
use std::task::{Context, Poll};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, ReadBuf};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::mpsc::unbounded_channel;
use tokio::time::{timeout, Instant};
use tokio_rustls::rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer};
use tokio_rustls::rustls::ServerConfig;
use tokio_rustls::TlsAcceptor;
use tokio_tungstenite::tungstenite::protocol::WebSocketConfig;
use tokio_tungstenite::tungstenite::Message;

const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(10);
const IDLE_TIMEOUT: Duration = Duration::from_secs(45);
const STATE_POLL: Duration = Duration::from_secs(2);
const MAX_CONNECTIONS: usize = 8;
const MAX_FRAME: usize = 4096;

/// Number of phones that are connected and authenticated right now (shown by the Windows tray icon).
pub static CONNECTED: AtomicUsize = AtomicUsize::new(0);

/// Something the person at the PC should see (the Windows tray shows it as a balloon): title and text.
static NOTIFIER: std::sync::OnceLock<fn(&str, &str)> = std::sync::OnceLock::new();

pub fn set_notifier(f: fn(&str, &str)) {
    let _ = NOTIFIER.set(f);
}

fn notify_user(title: &str, text: &str) {
    if let Some(f) = NOTIFIER.get() {
        f(title, text);
    }
}

struct ConnGuard;

impl ConnGuard {
    fn new() -> Self {
        CONNECTED.fetch_add(1, Ordering::Relaxed);
        ConnGuard
    }
}

impl Drop for ConnGuard {
    fn drop(&mut self) {
        CONNECTED.fetch_sub(1, Ordering::Relaxed);
    }
}

pub struct Shared {
    pub dir: PathBuf,
    pub name: String,
    pub fingerprint: String,
    pub input: InputHandle,
}

pub fn tls_acceptor(id: &Identity) -> Result<TlsAcceptor, String> {
    let cert = CertificateDer::from(id.cert_der.clone());
    let key = PrivateKeyDer::from(PrivatePkcs8KeyDer::from(id.key_der.clone()));
    let provider = Arc::new(tokio_rustls::rustls::crypto::ring::default_provider());
    let cfg = ServerConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .map_err(|e| e.to_string())?
        .with_no_client_auth()
        .with_single_cert(vec![cert], key)
        .map_err(|e| e.to_string())?;
    Ok(TlsAcceptor::from(Arc::new(cfg)))
}

pub async fn serve(listener: TcpListener, acceptor: TlsAcceptor, shared: Arc<Shared>) {
    let active = Arc::new(AtomicUsize::new(0));
    loop {
        let (tcp, peer) = match listener.accept().await {
            Ok(x) => x,
            Err(e) => {
                info!("accept failed: {e}");
                tokio::time::sleep(Duration::from_millis(200)).await;
                continue;
            }
        };
        crate::selfupdate::restart_if_replaced();
        if active.load(Ordering::Relaxed) >= MAX_CONNECTIONS {
            drop(tcp);
            continue;
        }
        active.fetch_add(1, Ordering::Relaxed);
        let acceptor = acceptor.clone();
        let shared = shared.clone();
        let active = active.clone();
        tokio::spawn(async move {
            let _ = tcp.set_nodelay(true);
            let result = handle(tcp, acceptor, &shared).await;
            if let Err(e) = result {
                // A phone that leaves the screen or loses Wi-Fi just drops the socket: not worth logging.
                let routine = e.contains("close_notify") || e.contains("reset by peer") || e.contains("Broken pipe");
                if !routine {
                    info!("connection {peer}: {e}");
                }
            }
            shared.input.release_all();
            active.fetch_sub(1, Ordering::Relaxed);
        });
    }
}

#[derive(Deserialize)]
struct ClientMsg {
    t: String,
    #[serde(default)]
    v: u32,
    #[serde(default)]
    device: String,
    #[serde(default)]
    proof: String,
    #[serde(default)]
    id: String,
    #[serde(default)]
    token: String,
}

/// `{"t":"rename","pc":"…","phone":"…"}` from a paired phone: new name for this PC and / or for that phone.
/// Anything else (or a name that is empty after cleaning) is ignored.
fn apply_rename(dir: &std::path::Path, device_id: &str, text: &str) {
    #[derive(Deserialize)]
    struct Rename {
        t: String,
        #[serde(default)]
        pc: Option<String>,
        #[serde(default)]
        phone: Option<String>,
    }
    let Ok(r) = serde_json::from_str::<Rename>(text) else { return };
    if r.t != "rename" || device_id.is_empty() {
        return;
    }
    if let Some(name) = r.pc {
        if let Ok(n) = config::set_pc_name(dir, &name) {
            info!("this PC was renamed to '{}' from a phone", n);
        }
    }
    if let Some(name) = r.phone {
        if let Ok(1..) = config::rename_device(dir, device_id, &name) {
            info!("phone {} renamed itself to '{}'", device_id, name.chars().take(48).collect::<String>());
        }
    }
}

/// The PC's current name: the saved one (it can be changed while the agent runs), else the name it started with.
fn pc_name(shared: &Shared) -> String {
    config::stored_name(&shared.dir).unwrap_or_else(|| shared.name.clone())
}

fn esc(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '"' => o.push_str("\\\""),
            '\\' => o.push_str("\\\\"),
            c if (c as u32) < 0x20 => o.push(' '),
            c => o.push(c),
        }
    }
    o
}

fn err_json(code: &str, msg: &str) -> String {
    format!(r#"{{"t":"error","code":"{}","msg":"{}"}}"#, code, esc(msg))
}

async fn handle(tcp: TcpStream, acceptor: TlsAcceptor, shared: &Shared) -> Result<(), String> {
    let tls = timeout(HANDSHAKE_TIMEOUT, acceptor.accept(tcp))
        .await
        .map_err(|_| "TLS handshake timed out".to_string())?
        .map_err(|e| format!("TLS handshake failed: {e}"))?;

    // The same port also serves the browser remote (for phones without the app, e.g. iPhone): read the
    // request head first, and only hand WebSocket upgrades to the WebSocket layer.
    let mut tls = tls;
    let head = timeout(HANDSHAKE_TIMEOUT, read_head(&mut tls))
        .await
        .map_err(|_| "no request".to_string())??;
    if !is_ws_upgrade(&head) {
        return serve_page(&mut tls, &head, shared).await;
    }
    let stream = Prefixed { prefix: head, pos: 0, inner: tls };

    let mut ws_cfg = WebSocketConfig::default();
    ws_cfg.max_message_size = Some(MAX_FRAME);
    ws_cfg.max_frame_size = Some(MAX_FRAME);
    let ws = timeout(
        HANDSHAKE_TIMEOUT,
        tokio_tungstenite::accept_async_with_config(stream, Some(ws_cfg)),
    )
    .await
    .map_err(|_| "WebSocket handshake timed out".to_string())?
    .map_err(|e| format!("WebSocket handshake failed: {e}"))?;

    let (mut tx, mut rx) = ws.split();
    let nonce = config::random_nonce();
    let os = if cfg!(windows) { "windows" } else if cfg!(target_os = "linux") { "linux" } else { "other" };
    let hello = format!(
        r#"{{"t":"hello","v":{},"name":"{}","os":"{}","nonce":"{}"}}"#,
        PROTO_VERSION,
        esc(&pc_name(&shared)),
        os,
        nonce
    );
    tx.send(Message::text(hello)).await.map_err(|e| e.to_string())?;

    // ---- first message: pair or auth
    let first = timeout(HANDSHAKE_TIMEOUT, rx.next())
        .await
        .map_err(|_| "no auth message".to_string())?
        .ok_or("closed before auth")?
        .map_err(|e| e.to_string())?;
    let text = match first {
        Message::Text(t) => t.to_string(),
        _ => {
            let _ = tx.send(Message::text(err_json("bad_request", "expected a JSON text message"))).await;
            return Err("first frame was not text".into());
        }
    };
    let msg: ClientMsg = match serde_json::from_str(&text) {
        Ok(m) => m,
        Err(_) => {
            let _ = tx.send(Message::text(err_json("bad_request", "invalid JSON"))).await;
            return Err("invalid first message".into());
        }
    };
    if msg.v != PROTO_VERSION {
        let _ = tx
            .send(Message::text(err_json("version", "unsupported protocol version")))
            .await;
        return Err(format!("client protocol version {}", msg.v));
    }

    let device_id: String;
    match msg.t.as_str() {
        "pair" => match pairing::verify(&shared.dir, &nonce, &shared.fingerprint, &msg.proof) {
            Ok(()) => {
                let (id, token) = config::add_device(&shared.dir, &msg.device).map_err(|e| e.to_string())?;
                device_id = id.clone();
                let shown: String = msg.device.chars().filter(|c| !c.is_control()).take(48).collect();
                info!("paired new device '{}' ({})", shown, id);
                notify_user(
                    "New phone paired",
                    &format!("“{shown}” can now control this PC. Not you? Tray menu → Paired phones → Revoke."),
                );
                let reply = format!(
                    r#"{{"t":"paired","id":"{}","token":"{}","name":"{}"}}"#,
                    id,
                    token,
                    esc(&pc_name(&shared))
                );
                tx.send(Message::text(reply)).await.map_err(|e| e.to_string())?;
            }
            Err(PairError::NoWindow) => {
                let _ = tx
                    .send(Message::text(err_json(
                        "no_pairing_window",
                        "run `easyremote pair` on the PC first",
                    )))
                    .await;
                return Err("pair attempt without an open window".into());
            }
            Err(PairError::Failed) => {
                let _ = tx
                    .send(Message::text(err_json("pairing_failed", "wrong pairing code")))
                    .await;
                return Err("pairing proof rejected".into());
            }
        },
        "auth" => match config::verify_device(&shared.dir, &msg.id, &msg.token) {
            Some(dev) => {
                info!("device '{}' connected", dev.name);
                device_id = dev.id;
            }
            None => {
                // small fixed delay to slow down token guessing
                tokio::time::sleep(Duration::from_millis(300)).await;
                let _ = tx
                    .send(Message::text(err_json("bad_token", "this phone is not paired (any more)")))
                    .await;
                return Err("bad token".into());
            }
        },
        _ => {
            let _ = tx.send(Message::text(err_json("bad_request", "unknown message type"))).await;
            return Err("unknown first message".into());
        }
    }

    tx.send(Message::text(ready_json())).await.map_err(|e| e.to_string())?;
    let _conn = ConnGuard::new();

    // state updates (volume) are produced on the input thread and forwarded here
    let (state_tx, mut state_rx) = unbounded_channel::<String>();
    shared.input.query(state_tx.clone());

    // Keep the phone's volume / mute display in step with the PC even when the change was made on
    // the PC itself (system tray, keyboard keys): ask the input thread every couple of seconds
    // and forward only what changed. Only runs while a phone is connected.
    let mut poll = tokio::time::interval(STATE_POLL);
    poll.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    let mut last_state = String::new();

    let mut deadline = Instant::now() + IDLE_TIMEOUT;
    loop {
        tokio::select! {
            incoming = rx.next() => {
                let Some(incoming) = incoming else { return Ok(()); };
                let incoming = incoming.map_err(|e| e.to_string())?;
                deadline = Instant::now() + IDLE_TIMEOUT;
                match incoming {
                    Message::Binary(data) => match proto::parse(&data) {
                        Ok(cmd) => shared.input.send(cmd, Some(state_tx.clone())),
                        Err(_) => {} // ignore malformed frames
                    },
                    Message::Text(t) => apply_rename(&shared.dir, &device_id, &t),
                    Message::Ping(_) | Message::Pong(_) => {} // tungstenite answers pings itself
                    Message::Close(_) => return Ok(()),
                    _ => {}
                }
            }
            Some(state) = state_rx.recv() => {
                if state != last_state {
                    last_state = state.clone();
                    tx.send(Message::text(state)).await.map_err(|e| e.to_string())?;
                }
            }
            _ = poll.tick() => {
                shared.input.query(state_tx.clone());
            }
            _ = tokio::time::sleep_until(deadline) => {
                return Err("idle timeout".into());
            }
        }
    }
}

// ------------------------------------------------------------------ browser remote (plain HTTPS GET)

const MAX_HEAD: usize = 8192;
const PAGE: &str = include_str!("web/index.html");
const MANIFEST: &str = r##"{"name":"EasyRemote","short_name":"Remote","start_url":".","display":"standalone","background_color":"#101418","theme_color":"#101418"}"##;

/// Reads the HTTP request head (up to the blank line) and returns exactly the bytes read so far.
async fn read_head<S: AsyncRead + Unpin>(s: &mut S) -> Result<Vec<u8>, String> {
    let mut buf = Vec::with_capacity(1024);
    let mut chunk = [0u8; 1024];
    while !buf.windows(4).any(|w| w == b"\r\n\r\n") {
        if buf.len() > MAX_HEAD {
            return Err("request head too large".into());
        }
        let n = s.read(&mut chunk).await.map_err(|e| e.to_string())?;
        if n == 0 {
            return Err("closed before the request".into());
        }
        buf.extend_from_slice(&chunk[..n]);
    }
    Ok(buf)
}

fn is_ws_upgrade(head: &[u8]) -> bool {
    String::from_utf8_lossy(head)
        .lines()
        .any(|l| l.to_ascii_lowercase().replace(' ', "").starts_with("upgrade:websocket"))
}

/// `GET <path> HTTP/1.1` -> the path without query string.
fn request_path(head: &[u8]) -> Option<String> {
    let text = String::from_utf8_lossy(head);
    let line = text.lines().next()?;
    let mut parts = line.split_whitespace();
    if parts.next()? != "GET" {
        return None;
    }
    Some(parts.next()?.split(['?', '#']).next()?.to_string())
}

fn http_response(status: &str, content_type: &str, body: &str) -> Vec<u8> {
    format!(
        "HTTP/1.1 {status}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\
         X-Content-Type-Options: nosniff\r\nReferrer-Policy: no-referrer\r\n\
         Content-Security-Policy: default-src 'none'; script-src 'unsafe-inline'; style-src 'unsafe-inline'; connect-src 'self' wss:; manifest-src 'self'; img-src data:\r\n\r\n{body}",
        body.len()
    )
    .into_bytes()
}

async fn serve_page<S: AsyncWrite + Unpin>(s: &mut S, head: &[u8], shared: &Shared) -> Result<(), String> {
    let reply = match request_path(head).as_deref() {
        Some("/") | Some("/index.html") => {
            http_response("200 OK", "text/html; charset=utf-8", &PAGE.replace("__FP__", &shared.fingerprint))
        }
        Some("/manifest.webmanifest") => http_response("200 OK", "application/manifest+json", MANIFEST),
        Some(_) => http_response("404 Not Found", "text/plain; charset=utf-8", "not found"),
        None => http_response("405 Method Not Allowed", "text/plain; charset=utf-8", "method not allowed"),
    };
    s.write_all(&reply).await.map_err(|e| e.to_string())?;
    let _ = s.shutdown().await;
    Ok(())
}

/// A stream that first yields bytes that were already read, then continues with the inner stream.
struct Prefixed<S> {
    prefix: Vec<u8>,
    pos: usize,
    inner: S,
}

impl<S: AsyncRead + Unpin> AsyncRead for Prefixed<S> {
    fn poll_read(mut self: Pin<&mut Self>, cx: &mut Context<'_>, buf: &mut ReadBuf<'_>) -> Poll<std::io::Result<()>> {
        if self.pos < self.prefix.len() {
            let n = (self.prefix.len() - self.pos).min(buf.remaining());
            let start = self.pos;
            buf.put_slice(&self.prefix[start..start + n]);
            self.pos += n;
            return Poll::Ready(Ok(()));
        }
        Pin::new(&mut self.inner).poll_read(cx, buf)
    }
}

impl<S: AsyncWrite + Unpin> AsyncWrite for Prefixed<S> {
    fn poll_write(mut self: Pin<&mut Self>, cx: &mut Context<'_>, data: &[u8]) -> Poll<std::io::Result<usize>> {
        Pin::new(&mut self.inner).poll_write(cx, data)
    }
    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        Pin::new(&mut self.inner).poll_flush(cx)
    }
    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        Pin::new(&mut self.inner).poll_shutdown(cx)
    }
}

#[cfg(test)]
mod web_tests {
    use super::*;

    #[test]
    fn detects_upgrades_and_paths() {
        let ws = b"GET / HTTP/1.1\r\nHost: x\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n\r\n";
        let page = b"GET /?a=1 HTTP/1.1\r\nHost: x\r\n\r\n";
        assert!(is_ws_upgrade(ws));
        assert!(!is_ws_upgrade(page));
        assert_eq!(request_path(page).as_deref(), Some("/"));
        assert_eq!(request_path(b"POST / HTTP/1.1\r\n\r\n"), None);
    }
}

/// `{"t":"ready","build":"...","addrs":["192.168.1.5","100.101.102.103"]}`: the addresses let the phone
/// remember how else to reach this PC (for instance over Tailscale); `macs` are the network cards' hardware
/// addresses, for Wake-on-LAN. Older phones ignore both fields.
fn ready_json() -> String {
    let addrs: Vec<String> = crate::discovery::host_addresses().iter().map(|a| a.ip.to_string()).collect();
    let macs = crate::discovery::lan_macs();
    serde_json::json!({"t": "ready", "build": crate::build_id(), "addrs": addrs, "macs": macs}).to_string()
}

#[cfg(test)]
mod ready_tests {
    #[test]
    fn ready_is_valid_json_with_addrs() {
        let v: serde_json::Value = serde_json::from_str(&super::ready_json()).unwrap();
        assert_eq!(v["t"], "ready");
        assert!(v["build"].is_string());
        assert!(v["addrs"].is_array());
        assert!(v["macs"].is_array());
    }
}
