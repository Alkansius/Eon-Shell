//! Native multi-MIME Wayland clipboard persistence & file clipboard controller
//! built on `zwlr_data_control_manager_v1`.
//!
//! Replaces `wl-paste -t text --watch clipman store` (which stole live selections
//! with plain text only, wiping out Nautilus `x-special/gnome-copied-files`, cut state,
//! images, and HTML). This service:
//!   - Reads and caches clipboard offers passively WITHOUT stealing selection while
//!     the source application is still running.
//!   - Re-publishes cached multi-MIME data only after the source app exits
//!     (`Selection(None)`), so Ctrl+C / Ctrl+X survives closing apps.
//!   - Respects password-manager hints (`application/x-password`,
//!     `x-kde-passwordManagerHint=secret`) by discarding sensitive offers.
//!   - Provides full `copy`/`cut` file clipboard support for `eon-surface`.

use std::collections::{HashMap, HashSet};
use std::ffi::OsString;
use std::io::{Read, Write};
use std::os::fd::{AsFd, AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread;

use wayland_client::backend::ObjectId;
use wayland_client::protocol::{wl_registry, wl_seat};
use wayland_client::{Connection, Dispatch, Proxy, QueueHandle, event_created_child};
use wayland_protocols_wlr::data_control::v1::client::{
    zwlr_data_control_device_v1::{self, ZwlrDataControlDeviceV1},
    zwlr_data_control_manager_v1::{self, ZwlrDataControlManagerV1},
    zwlr_data_control_offer_v1::{self, ZwlrDataControlOfferV1},
    zwlr_data_control_source_v1::{self, ZwlrDataControlSourceV1},
};

const MAX_MIME_BYTES: usize = 16 * 1024 * 1024;
const MAX_TOTAL_BYTES: usize = 32 * 1024 * 1024;
const READ_TIMEOUT_MS: i32 = 300;

const TEXT_MIMES_PRIORITY: &[&str] = &[
    "text/plain;charset=utf-8",
    "UTF8_STRING",
    "text/plain",
    "STRING",
    "TEXT",
];
const TEXT_EXPAND_MIMES: &[&str] = &["text/plain;charset=utf-8", "text/plain", "UTF8_STRING"];
const IMAGE_MIMES_PRIORITY: &[&str] = &[
    "image/png",
    "image/jpeg",
    "image/webp",
    "image/svg+xml",
    "image/bmp",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileClipOp {
    Copy,
    Cut,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileClipboard {
    pub op: FileClipOp,
    pub paths: Vec<PathBuf>,
}

/// Percent-encode a local path as a standard `file://...` URI (RFC 3986).
pub fn percent_encode_path_uri(path: &Path) -> String {
    let mut out = String::from("file://");
    for &b in path.as_os_str().as_bytes() {
        let safe = b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~' | b'/');
        if safe {
            out.push(b as char);
        } else {
            out.push('%');
            out.push(hex_upper(b >> 4));
            out.push(hex_upper(b & 0x0f));
        }
    }
    out
}

fn hex_upper(n: u8) -> char {
    match n {
        0..=9 => (b'0' + n) as char,
        10..=15 => (b'A' + (n - 10)) as char,
        _ => '0',
    }
}

fn hex_digit(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

/// Decode a `file://` (or `file://localhost/`) URI into a local `PathBuf`.
pub fn percent_decode_file_uri(uri: &str) -> Option<PathBuf> {
    let trimmed = uri.trim().trim_end_matches('\r');
    let rest = trimmed.strip_prefix("file://")?;
    let raw_path = if let Some(after_localhost) = rest.strip_prefix("localhost/") {
        format!("/{after_localhost}")
    } else if rest.starts_with('/') {
        rest.to_string()
    } else {
        return None;
    };

    let bytes = raw_path.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let (Some(hi), Some(lo)) = (hex_digit(bytes[i + 1]), hex_digit(bytes[i + 2]))
        {
            out.push((hi << 4) | lo);
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    if out.is_empty() {
        return None;
    }
    Some(PathBuf::from(OsString::from_vec(out)))
}

/// Encode file copy/cut payload in standard Nautilus `x-special/gnome-copied-files` format.
pub fn encode_gnome_copied_files(op: FileClipOp, paths: &[PathBuf]) -> Vec<u8> {
    let mut lines = Vec::with_capacity(paths.len() + 1);
    lines.push(match op {
        FileClipOp::Copy => "copy".to_string(),
        FileClipOp::Cut => "cut".to_string(),
    });
    for p in paths {
        lines.push(percent_encode_path_uri(p));
    }
    lines.join("\n").into_bytes()
}

/// Decode a Nautilus `x-special/gnome-copied-files` payload.
pub fn decode_gnome_copied_files(bytes: &[u8]) -> Option<FileClipboard> {
    let text = std::str::from_utf8(bytes).ok()?;
    let mut lines = text.lines().map(|l| l.trim()).filter(|l| !l.is_empty());
    let op = match lines.next()? {
        "copy" => FileClipOp::Copy,
        "cut" => FileClipOp::Cut,
        _ => return None,
    };
    let paths: Vec<PathBuf> = lines.filter_map(percent_decode_file_uri).collect();
    if paths.is_empty() {
        return None;
    }
    Some(FileClipboard { op, paths })
}

/// Extract a `FileClipboard` from cached multi-MIME entries, preferring
/// `x-special/gnome-copied-files` and falling back to `text/uri-list` +
/// `application/x-kde-cutselection`.
pub fn parse_file_clipboard(mimes: &[(String, Vec<u8>)]) -> Option<FileClipboard> {
    if let Some((_, data)) = mimes
        .iter()
        .find(|(m, _)| m == "x-special/gnome-copied-files")
        && let Some(fc) = decode_gnome_copied_files(data)
    {
        return Some(fc);
    }

    let (_, uri_bytes) = mimes.iter().find(|(m, _)| m == "text/uri-list")?;
    let uri_text = std::str::from_utf8(uri_bytes).ok()?;
    let paths: Vec<PathBuf> = uri_text
        .lines()
        .map(|l| l.trim())
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .filter_map(percent_decode_file_uri)
        .collect();
    if paths.is_empty() {
        return None;
    }

    let is_cut = mimes
        .iter()
        .find(|(m, _)| m == "application/x-kde-cutselection")
        .is_some_and(|(_, b)| b.trim_ascii() == b"1");
    Some(FileClipboard {
        op: if is_cut {
            FileClipOp::Cut
        } else {
            FileClipOp::Copy
        },
        paths,
    })
}

/// Returns true if a MIME type indicates password/secret data that must not be cached.
pub fn is_sensitive_mime(mime: &str) -> bool {
    mime == "application/x-password"
}

fn is_ignored_mime(mime: &str) -> bool {
    matches!(
        mime,
        "TARGETS" | "TIMESTAMP" | "MULTIPLE" | "SAVE_TARGETS" | "DELETE" | "COMPOUND_TEXT"
    ) || mime.starts_with("chromium/x-internal-")
}

/// Choose up to one MIME per logical clipboard category so we preserve files, cut state,
/// HTML, plain text, and images cleanly without duplicate reads or internal X11 targets.
pub fn pick_mimes_to_read(offered: &[String]) -> Vec<String> {
    if offered.iter().any(|m| is_sensitive_mime(m)) {
        return Vec::new();
    }

    let mut picked: Vec<String> = Vec::new();
    let mut push_if_offered = |target: &str| {
        if offered.iter().any(|m| m == target && !is_ignored_mime(m))
            && !picked.iter().any(|p| p == target)
        {
            picked.push(target.to_string());
        }
    };

    push_if_offered("x-kde-passwordManagerHint");
    push_if_offered("x-special/gnome-copied-files");
    push_if_offered("application/x-kde-cutselection");
    push_if_offered("text/uri-list");
    push_if_offered("text/html");

    if let Some(text_mime) = TEXT_MIMES_PRIORITY
        .iter()
        .copied()
        .find(|cand| offered.iter().any(|m| m == cand && !is_ignored_mime(m)))
    {
        picked.push(text_mime.to_string());
    }

    if let Some(img_mime) = IMAGE_MIMES_PRIORITY
        .iter()
        .copied()
        .find(|cand| offered.iter().any(|m| m == cand && !is_ignored_mime(m)))
    {
        picked.push(img_mime.to_string());
    }

    picked
}

fn build_file_payload(op: FileClipOp, paths: &[PathBuf]) -> Vec<(String, Vec<u8>)> {
    let gnome = encode_gnome_copied_files(op, paths);
    let uri_list = paths
        .iter()
        .map(|p| percent_encode_path_uri(p))
        .collect::<Vec<_>>()
        .join("\r\n");
    let plain = paths
        .iter()
        .map(|p| p.to_string_lossy().into_owned())
        .collect::<Vec<_>>()
        .join("\n");
    let plain_bytes = plain.into_bytes();

    vec![
        ("x-special/gnome-copied-files".to_string(), gnome),
        (
            "application/x-kde-cutselection".to_string(),
            if op == FileClipOp::Cut {
                b"1".to_vec()
            } else {
                b"0".to_vec()
            },
        ),
        ("text/uri-list".to_string(), uri_list.into_bytes()),
        ("text/plain;charset=utf-8".to_string(), plain_bytes.clone()),
        ("text/plain".to_string(), plain_bytes.clone()),
        ("UTF8_STRING".to_string(), plain_bytes),
    ]
}

#[derive(Default)]
struct SharedState {
    file_clip: Option<FileClipboard>,
}

enum ClipCmd {
    SetPayload(Vec<(String, Vec<u8>)>),
    Clear,
    ReadComplete {
        generation: u64,
        entries: Vec<(String, Vec<u8>)>,
        secret: bool,
    },
}

#[derive(Clone)]
pub struct ClipboardService {
    shared: Arc<Mutex<SharedState>>,
    cmd_tx: Sender<ClipCmd>,
    wake_tx: Arc<Mutex<UnixStream>>,
}

impl ClipboardService {
    pub fn spawn<F: Fn() + Send + 'static>(on_change: F) -> Option<Self> {
        // Closed paste pipes must never terminate the desktop daemon.
        unsafe {
            libc::signal(libc::SIGPIPE, libc::SIG_IGN);
        }
        let conn = Connection::connect_to_env().ok()?;
        let shared = Arc::new(Mutex::new(SharedState::default()));
        let (cmd_tx, cmd_rx) = mpsc::channel();
        let (wake_tx, wake_rx) = UnixStream::pair().ok()?;
        let _ = wake_tx.set_nonblocking(true);
        let _ = wake_rx.set_nonblocking(true);
        let wake_tx = Arc::new(Mutex::new(wake_tx));

        let shared_t = Arc::clone(&shared);
        let cmd_tx_t = cmd_tx.clone();
        let wake_tx_t = Arc::clone(&wake_tx);
        let on_change: Box<dyn Fn() + Send + 'static> = Box::new(on_change);

        thread::Builder::new()
            .name("eon-clipboard".into())
            .spawn(move || {
                run_clipboard_loop(conn, shared_t, cmd_tx_t, cmd_rx, wake_tx_t, wake_rx, on_change)
            })
            .ok()?;

        Some(Self {
            shared,
            cmd_tx,
            wake_tx,
        })
    }

    fn send_cmd(&self, cmd: ClipCmd) {
        if self.cmd_tx.send(cmd).is_ok()
            && let Ok(mut w) = self.wake_tx.lock()
        {
            let _ = w.write_all(&[1]);
        }
    }

    pub fn set_files(&self, op: FileClipOp, paths: &[PathBuf]) {
        if paths.is_empty() {
            return;
        }
        self.send_cmd(ClipCmd::SetPayload(build_file_payload(op, paths)));
    }

    #[allow(dead_code)]
    pub fn clear(&self) {
        self.send_cmd(ClipCmd::Clear);
    }

    pub fn read_files(&self) -> Option<FileClipboard> {
        self.shared.lock().ok()?.file_clip.clone()
    }

    pub fn has_files(&self) -> bool {
        self.shared
            .lock()
            .ok()
            .is_some_and(|s| s.file_clip.is_some())
    }

    pub fn cut_paths(&self) -> HashSet<PathBuf> {
        let Ok(st) = self.shared.lock() else {
            return HashSet::new();
        };
        match &st.file_clip {
            Some(fc) if fc.op == FileClipOp::Cut => fc.paths.iter().cloned().collect(),
            _ => HashSet::new(),
        }
    }
}

struct ClipState {
    mgr: Option<ZwlrDataControlManagerV1>,
    seat: Option<wl_seat::WlSeat>,
    device: Option<ZwlrDataControlDeviceV1>,
    pending_offers: HashMap<ObjectId, Vec<String>>,
    own_sources: HashMap<ObjectId, (ZwlrDataControlSourceV1, Arc<Vec<(String, Vec<u8>)>>)>,
    cached_entries: Vec<(String, Vec<u8>)>,
    read_gen: u64,
    in_flight_gen: Option<u64>,
    pending_persist: bool,
    expect_own_selection: bool,
    expect_clear: bool,
    shared: Arc<Mutex<SharedState>>,
    cmd_tx: Sender<ClipCmd>,
    wake_tx: Arc<Mutex<UnixStream>>,
    on_change: Box<dyn Fn() + Send + 'static>,
    conn: Connection,
}

impl ClipState {
    fn maybe_bind_device(&mut self, qh: &QueueHandle<Self>) {
        if self.device.is_some() {
            return;
        }
        if let (Some(mgr), Some(seat)) = (self.mgr.as_ref(), self.seat.as_ref()) {
            self.device = Some(mgr.get_data_device(seat, qh, ()));
            let _ = self.conn.flush();
        }
    }

    fn set_file_clip(&self, entries: &[(String, Vec<u8>)]) {
        if let Ok(mut st) = self.shared.lock() {
            st.file_clip = parse_file_clipboard(entries);
        }
        (self.on_change)();
    }

    fn publish_own_source(&mut self, qh: &QueueHandle<Self>, payload: Vec<(String, Vec<u8>)>) {
        let (Some(mgr), Some(device)) = (self.mgr.as_ref(), self.device.as_ref()) else {
            return;
        };
        if payload.is_empty() {
            return;
        }
        let source = mgr.create_data_source(qh, ());
        for (mime, _) in &payload {
            source.offer(mime.clone());
        }
        let id = source.id();
        self.own_sources.insert(id, (source.clone(), Arc::new(payload)));
        self.expect_own_selection = true;
        if std::env::var_os("EON_CLIP_DEBUG").is_some() {
            eprintln!("[eon-clip] publish_own_source id={:?}", source.id());
        }
        device.set_selection(Some(&source));
        let _ = self.conn.flush();
    }

    fn handle_cmd(&mut self, cmd: ClipCmd, qh: &QueueHandle<Self>) {
        match cmd {
            ClipCmd::SetPayload(entries) => {
                self.read_gen = self.read_gen.wrapping_add(1);
                self.in_flight_gen = None;
                self.pending_persist = false;
                self.cached_entries = entries.clone();
                self.set_file_clip(&self.cached_entries);
                self.publish_own_source(qh, entries);
            }
            ClipCmd::Clear => {
                self.read_gen = self.read_gen.wrapping_add(1);
                self.in_flight_gen = None;
                self.pending_persist = false;
                self.cached_entries.clear();
                self.set_file_clip(&[]);
                if let Some(device) = self.device.as_ref() {
                    self.expect_clear = true;
                    device.set_selection(None);
                    let _ = self.conn.flush();
                }
            }
            ClipCmd::ReadComplete {
                generation,
                entries,
                secret,
            } => {
                if std::env::var_os("EON_CLIP_DEBUG").is_some() {
                    eprintln!(
                        "[eon-clip] ReadComplete gen={generation} cur={} secret={secret} entries={} pending_persist={}",
                        self.read_gen,
                        entries.len(),
                        self.pending_persist
                    );
                }
                if generation != self.read_gen {
                    return;
                }
                self.in_flight_gen = None;
                if secret || entries.is_empty() {
                    self.pending_persist = false;
                    self.cached_entries.clear();
                    self.set_file_clip(&[]);
                } else {
                    self.cached_entries = entries;
                    self.set_file_clip(&self.cached_entries);
                    if self.pending_persist {
                        self.pending_persist = false;
                        let payload = self.cached_entries.clone();
                        self.publish_own_source(qh, payload);
                    }
                }
            }
        }
    }
}

fn make_cloexec_pipe() -> Option<(OwnedFd, OwnedFd)> {
    let mut fds = [0 as libc::c_int; 2];
    if unsafe { libc::pipe2(fds.as_mut_ptr(), libc::O_CLOEXEC) } != 0 {
        return None;
    }
    unsafe { Some((OwnedFd::from_raw_fd(fds[0]), OwnedFd::from_raw_fd(fds[1]))) }
}

fn read_fd_with_timeout(fd: OwnedFd, max_bytes: usize) -> Option<Vec<u8>> {
    let raw = fd.as_raw_fd();
    unsafe {
        let flags = libc::fcntl(raw, libc::F_GETFL);
        if flags >= 0 {
            libc::fcntl(raw, libc::F_SETFL, flags | libc::O_NONBLOCK);
        }
    }

    let mut out = Vec::new();
    let mut buf = [0u8; 65536];
    let mut pfd = libc::pollfd {
        fd: raw,
        events: libc::POLLIN,
        revents: 0,
    };

    loop {
        let prc = unsafe { libc::poll(&mut pfd, 1, READ_TIMEOUT_MS) };
        if prc <= 0 {
            break;
        }
        let n = unsafe { libc::read(raw, buf.as_mut_ptr() as *mut libc::c_void, buf.len()) };
        if n > 0 {
            let take = (n as usize).min(max_bytes.saturating_sub(out.len()));
            out.extend_from_slice(&buf[..take]);
            if out.len() >= max_bytes {
                break;
            }
        } else if n == 0 {
            break;
        } else {
            let err = std::io::Error::last_os_error();
            if err.kind() == std::io::ErrorKind::WouldBlock {
                continue;
            }
            if err.kind() == std::io::ErrorKind::Interrupted {
                continue;
            }
            break;
        }
    }
    Some(out)
}

fn spawn_offer_reader(
    generation: u64,
    pipes: Vec<(String, OwnedFd)>,
    cmd_tx: Sender<ClipCmd>,
    wake_tx: Arc<Mutex<UnixStream>>,
) {
    thread::Builder::new()
        .name("eon-clip-read".into())
        .spawn(move || {
            let mut entries: Vec<(String, Vec<u8>)> = Vec::new();
            let mut total = 0usize;
            let mut secret = false;

            for (mime, rfd) in pipes {
                let remaining = MAX_TOTAL_BYTES.saturating_sub(total);
                if remaining == 0 {
                    break;
                }
                let limit = MAX_MIME_BYTES.min(remaining);
                let Some(data) = read_fd_with_timeout(rfd, limit) else {
                    continue;
                };
                if mime == "x-kde-passwordManagerHint" {
                    if data.trim_ascii().eq_ignore_ascii_case(b"secret") {
                        secret = true;
                        break;
                    }
                    continue;
                }
                if data.is_empty() {
                    continue;
                }
                total += data.len();
                if TEXT_MIMES_PRIORITY.contains(&mime.as_str()) {
                    for &alias in TEXT_EXPAND_MIMES {
                        if !entries.iter().any(|(m, _)| m == alias) {
                            entries.push((alias.to_string(), data.clone()));
                        }
                    }
                } else {
                    entries.push((mime, data));
                }
            }

            if secret {
                entries.clear();
            }
            if cmd_tx
                .send(ClipCmd::ReadComplete {
                    generation,
                    entries,
                    secret,
                })
                .is_ok()
                && let Ok(mut w) = wake_tx.lock()
            {
                let _ = w.write_all(&[1]);
            }
        })
        .ok();
}

impl Dispatch<wl_registry::WlRegistry, ()> for ClipState {
    fn event(
        state: &mut Self,
        registry: &wl_registry::WlRegistry,
        event: wl_registry::Event,
        _: &(),
        _: &Connection,
        qh: &QueueHandle<Self>,
    ) {
        if let wl_registry::Event::Global {
            name,
            interface,
            version,
        } = event
        {
            match interface.as_str() {
                "zwlr_data_control_manager_v1" if state.mgr.is_none() => {
                    let mgr = registry.bind::<ZwlrDataControlManagerV1, _, _>(
                        name,
                        version.min(2),
                        qh,
                        (),
                    );
                    state.mgr = Some(mgr);
                    state.maybe_bind_device(qh);
                }
                "wl_seat" if state.seat.is_none() => {
                    let seat = registry.bind::<wl_seat::WlSeat, _, _>(name, version.min(9), qh, ());
                    state.seat = Some(seat);
                    state.maybe_bind_device(qh);
                }
                _ => {}
            }
        }
    }
}

impl Dispatch<wl_seat::WlSeat, ()> for ClipState {
    fn event(
        _: &mut Self,
        _: &wl_seat::WlSeat,
        _: wl_seat::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<ZwlrDataControlManagerV1, ()> for ClipState {
    fn event(
        _: &mut Self,
        _: &ZwlrDataControlManagerV1,
        _: zwlr_data_control_manager_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<ZwlrDataControlOfferV1, ()> for ClipState {
    fn event(
        state: &mut Self,
        offer: &ZwlrDataControlOfferV1,
        event: zwlr_data_control_offer_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let zwlr_data_control_offer_v1::Event::Offer { mime_type } = event {
            state
                .pending_offers
                .entry(offer.id())
                .or_default()
                .push(mime_type);
        }
    }
}

impl Dispatch<ZwlrDataControlSourceV1, ()> for ClipState {
    fn event(
        state: &mut Self,
        source: &ZwlrDataControlSourceV1,
        event: zwlr_data_control_source_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            zwlr_data_control_source_v1::Event::Send { mime_type, fd } => {
                let data = state.own_sources.get(&source.id()).and_then(|(_, payload)| {
                    payload
                        .iter()
                        .find(|(m, _)| m == &mime_type)
                        .map(|(_, b)| b.clone())
                });
                if let Some(bytes) = data {
                    thread::spawn(move || {
                        let mut file = std::fs::File::from(fd);
                        let _ = file.write_all(&bytes);
                    });
                }
            }
            zwlr_data_control_source_v1::Event::Cancelled => {
                state.own_sources.remove(&source.id());
                source.destroy();
            }
            _ => {}
        }
    }
}

impl Dispatch<ZwlrDataControlDeviceV1, ()> for ClipState {
    fn event(
        state: &mut Self,
        _device: &ZwlrDataControlDeviceV1,
        event: zwlr_data_control_device_v1::Event,
        _: &(),
        _: &Connection,
        qh: &QueueHandle<Self>,
    ) {
        match event {
            zwlr_data_control_device_v1::Event::DataOffer { id } => {
                state.pending_offers.entry(id.id()).or_default();
            }
            zwlr_data_control_device_v1::Event::PrimarySelection { id } => {
                if let Some(offer) = id {
                    state.pending_offers.remove(&offer.id());
                    offer.destroy();
                }
            }
            zwlr_data_control_device_v1::Event::Selection { id } => match id {
                Some(offer) => {
                    let offered = state
                        .pending_offers
                        .remove(&offer.id())
                        .unwrap_or_default();
                    if state.expect_own_selection {
                        state.expect_own_selection = false;
                        offer.destroy();
                        return;
                    }
                    state.pending_persist = false;
                    state.read_gen = state.read_gen.wrapping_add(1);
                    let generation = state.read_gen;

                    let to_read = pick_mimes_to_read(&offered);
                    if to_read.is_empty() {
                        state.in_flight_gen = None;
                        state.cached_entries.clear();
                        state.set_file_clip(&[]);
                        offer.destroy();
                        return;
                    }

                    let mut pipes = Vec::with_capacity(to_read.len());
                    for mime in to_read {
                        if let Some((rfd, wfd)) = make_cloexec_pipe() {
                            offer.receive(mime.clone(), wfd.as_fd());
                            drop(wfd);
                            pipes.push((mime, rfd));
                        }
                    }
                    offer.destroy();
                    let _ = state.conn.flush();

                    if pipes.is_empty() {
                        state.in_flight_gen = None;
                        return;
                    }
                    state.in_flight_gen = Some(generation);
                    spawn_offer_reader(
                        generation,
                        pipes,
                        state.cmd_tx.clone(),
                        Arc::clone(&state.wake_tx),
                    );
                }
                None => {
                    if std::env::var_os("EON_CLIP_DEBUG").is_some() {
                        eprintln!(
                            "[eon-clip] Selection(None) expect_clear={} in_flight={:?} cached={}",
                            state.expect_clear,
                            state.in_flight_gen,
                            state.cached_entries.len()
                        );
                    }
                    if state.expect_clear {
                        state.expect_clear = false;
                        return;
                    }
                    if state.in_flight_gen.is_some() {
                        state.pending_persist = true;
                        return;
                    }
                    if !state.cached_entries.is_empty() {
                        let payload = state.cached_entries.clone();
                        state.publish_own_source(qh, payload);
                    }
                }
            },
            zwlr_data_control_device_v1::Event::Finished => {
                state.device = None;
            }
            _ => {}
        }
    }

    event_created_child!(ClipState, ZwlrDataControlDeviceV1, [
        zwlr_data_control_device_v1::EVT_DATA_OFFER_OPCODE => (ZwlrDataControlOfferV1, ()),
    ]);
}

fn run_clipboard_loop(
    conn: Connection,
    shared: Arc<Mutex<SharedState>>,
    cmd_tx: Sender<ClipCmd>,
    cmd_rx: Receiver<ClipCmd>,
    wake_tx: Arc<Mutex<UnixStream>>,
    mut wake_rx: UnixStream,
    on_change: Box<dyn Fn() + Send + 'static>,
) {
    let mut event_queue = conn.new_event_queue::<ClipState>();
    let qh = event_queue.handle();
    let display = conn.display();
    display.get_registry(&qh, ());

    let mut state = ClipState {
        mgr: None,
        seat: None,
        device: None,
        pending_offers: HashMap::new(),
        own_sources: HashMap::new(),
        cached_entries: Vec::new(),
        read_gen: 0,
        in_flight_gen: None,
        pending_persist: false,
        expect_own_selection: false,
        expect_clear: false,
        shared,
        cmd_tx,
        wake_tx,
        on_change,
        conn: conn.clone(),
    };

    if event_queue.roundtrip(&mut state).is_err() {
        return;
    }
    if state.mgr.is_none() {
        return;
    }
    let _ = event_queue.roundtrip(&mut state);

    let wake_fd = wake_rx.as_raw_fd();
    let mut drain = [0u8; 64];

    loop {
        while let Ok(cmd) = cmd_rx.try_recv() {
            state.handle_cmd(cmd, &qh);
        }
        if event_queue.dispatch_pending(&mut state).is_err() {
            break;
        }
        let _ = conn.flush();

        let guard = match event_queue.prepare_read() {
            Some(g) => g,
            None => {
                if event_queue.dispatch_pending(&mut state).is_err() {
                    break;
                }
                continue;
            }
        };
        let wl_fd = guard.connection_fd().as_raw_fd();
        let mut fds = [
            libc::pollfd {
                fd: wl_fd,
                events: libc::POLLIN,
                revents: 0,
            },
            libc::pollfd {
                fd: wake_fd,
                events: libc::POLLIN,
                revents: 0,
            },
        ];
        let prc = unsafe { libc::poll(fds.as_mut_ptr(), fds.len() as libc::nfds_t, -1) };
        if prc < 0 {
            drop(guard);
            if std::io::Error::last_os_error().kind() == std::io::ErrorKind::Interrupted {
                continue;
            }
            break;
        }
        if (fds[0].revents & libc::POLLIN) != 0 {
            if guard.read().is_err() {
                break;
            }
        } else {
            drop(guard);
        }
        if (fds[1].revents & libc::POLLIN) != 0 {
            while wake_rx.read(&mut drain).is_ok_and(|n| n > 0) {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodes_and_decodes_gnome_copied_files() {
        let paths = vec![
            PathBuf::from("/home/eon/Desktop/My Notes #1?.txt"),
            PathBuf::from("/home/eon/Desktop/Новий документ 100%.txt"),
        ];
        for op in [FileClipOp::Copy, FileClipOp::Cut] {
            let encoded = encode_gnome_copied_files(op, &paths);
            let s = std::str::from_utf8(&encoded).unwrap();
            assert!(s.contains("%20"));
            assert!(s.contains("%23"));
            assert!(s.contains("%3F"));
            assert!(s.contains("%25"));
            let decoded = decode_gnome_copied_files(&encoded).unwrap();
            assert_eq!(decoded.op, op);
            assert_eq!(decoded.paths, paths);
        }
    }

    #[test]
    fn parses_uri_list_with_kde_cut_marker() {
        let mimes = vec![
            (
                "text/uri-list".to_string(),
                b"# comment\r\nfile:///home/eon/Desktop/alpha%20file.txt\r\nfile://localhost/tmp/beta.png\r\n".to_vec(),
            ),
            ("application/x-kde-cutselection".to_string(), b"1".to_vec()),
        ];
        let parsed = parse_file_clipboard(&mimes).unwrap();
        assert_eq!(parsed.op, FileClipOp::Cut);
        assert_eq!(
            parsed.paths,
            vec![
                PathBuf::from("/home/eon/Desktop/alpha file.txt"),
                PathBuf::from("/tmp/beta.png"),
            ]
        );
    }

    #[test]
    fn filters_internal_and_secret_mimes() {
        let secret = vec![
            "text/plain;charset=utf-8".to_string(),
            "application/x-password".to_string(),
        ];
        assert!(pick_mimes_to_read(&secret).is_empty());

        let normal = vec![
            "TARGETS".to_string(),
            "TIMESTAMP".to_string(),
            "chromium/x-internal-source-url".to_string(),
            "x-special/gnome-copied-files".to_string(),
            "text/uri-list".to_string(),
            "UTF8_STRING".to_string(),
            "text/plain;charset=utf-8".to_string(),
            "text/plain".to_string(),
            "image/png".to_string(),
            "image/jpeg".to_string(),
        ];
        let picked = pick_mimes_to_read(&normal);
        assert!(picked.contains(&"x-special/gnome-copied-files".to_string()));
        assert!(picked.contains(&"text/uri-list".to_string()));
        assert!(picked.contains(&"text/plain;charset=utf-8".to_string()));
        assert!(!picked.contains(&"UTF8_STRING".to_string()));
        assert!(picked.contains(&"image/png".to_string()));
        assert!(!picked.contains(&"image/jpeg".to_string()));
        assert!(!picked.contains(&"TARGETS".to_string()));
        assert!(!picked.contains(&"chromium/x-internal-source-url".to_string()));
    }
}
