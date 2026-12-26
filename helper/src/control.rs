// Control server compatible with the subset of waywallen's control API (protobuf over a
// binary WebSocket) used by playlist scripts: list playlists, list displays, activate a
// playlist on displays. Activation sets the `Playlist` key of the matching Plasma desktop.
//
// Under systemd socket activation it serves the inherited socket and exits when idle.

use serde_json::Value;
use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::process::Command;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const REQ_DISPLAY_LIST: u64 = 23;
const REQ_PLAYLIST_LIST: u64 = 30;
const REQ_PLAYLIST_ACTIVATE: u64 = 37;
const STATUS_OK: u64 = 1;
const STATUS_ERROR: u64 = 2;
const IDLE_EXIT_SECS: u64 = 60;
const PLUGIN_ID: &str = "org.paperengine.wallpaper";

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

pub fn serve(port: u16) -> Result<(), String> {
    let activated = std::env::var("LISTEN_FDS").ok().as_deref() == Some("1")
        && std::env::var("LISTEN_PID").ok() == Some(std::process::id().to_string());
    let listener = if activated {
        use std::os::fd::FromRawFd;
        // SAFETY: systemd passes the listening socket as fd 3 (SD_LISTEN_FDS_START).
        unsafe { TcpListener::from_raw_fd(3) }
    } else {
        TcpListener::bind(("127.0.0.1", port)).map_err(|e| format!("cannot listen on {port}: {e}"))?
    };

    let last = Arc::new(AtomicU64::new(now()));
    let clients = Arc::new(AtomicUsize::new(0));
    if activated {
        let (last, clients) = (last.clone(), clients.clone());
        std::thread::spawn(move || loop {
            std::thread::sleep(Duration::from_secs(5));
            if clients.load(Ordering::SeqCst) == 0 && now() - last.load(Ordering::SeqCst) > IDLE_EXIT_SECS {
                std::process::exit(0);
            }
        });
    }

    for stream in listener.incoming().flatten() {
        last.store(now(), Ordering::SeqCst);
        clients.fetch_add(1, Ordering::SeqCst);
        let (last, clients) = (last.clone(), clients.clone());
        std::thread::spawn(move || {
            if let Err(e) = handle(stream, &last) {
                eprintln!("control client: {e}");
            }
            last.store(now(), Ordering::SeqCst);
            clients.fetch_sub(1, Ordering::SeqCst);
        });
    }
    Ok(())
}

fn handle(mut s: TcpStream, last: &AtomicU64) -> Result<(), String> {
    s.set_read_timeout(Some(Duration::from_secs(300))).ok();
    let mut buf = Vec::new();
    let mut chunk = [0u8; 4096];
    while !buf.windows(4).any(|w| w == b"\r\n\r\n") {
        let n = s.read(&mut chunk).map_err(|e| e.to_string())?;
        if n == 0 || buf.len() > 16384 {
            return Err("bad handshake".into());
        }
        buf.extend_from_slice(&chunk[..n]);
    }
    let head = String::from_utf8_lossy(&buf);
    let key = header(&head, "sec-websocket-key").ok_or("missing Sec-WebSocket-Key")?;
    let wants_audio = head.starts_with("GET /audio");
    if wants_audio && !head.starts_with(&format!("GET /audio?{} ", crate::web::audio_token()?)) {
        let _ = s.write_all(b"HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\n\r\n");
        return Err("audio refused: wrong token".into());
    }
    let accept = base64(&sha1(format!("{key}258EAFA5-E914-47DA-95CA-C5AB0DC85B11").as_bytes()));
    write!(s, "HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: {accept}\r\n\r\n")
        .map_err(|e| e.to_string())?;

    if wants_audio {
        s.set_write_timeout(Some(Duration::from_secs(2))).ok();
        return crate::audio::stream(|frame| send_frame(&mut s, 2, frame));
    }

    loop {
        let (opcode, payload) = read_frame(&mut s)?;
        last.store(now(), Ordering::SeqCst);
        match opcode {
            8 => {
                let _ = send_frame(&mut s, 8, &payload);
                return Ok(());
            }
            9 => send_frame(&mut s, 10, &payload)?,
            1 | 2 => {
                let reply = respond(&payload);
                send_frame(&mut s, 2, &reply)?;
            }
            _ => {}
        }
    }
}

fn header<'a>(head: &'a str, name: &str) -> Option<&'a str> {
    head.lines().find_map(|l| {
        let (k, v) = l.split_once(':')?;
        k.trim().eq_ignore_ascii_case(name).then(|| v.trim())
    })
}

fn read_exact(s: &mut TcpStream, n: usize) -> Result<Vec<u8>, String> {
    let mut b = vec![0u8; n];
    s.read_exact(&mut b).map_err(|e| e.to_string())?;
    Ok(b)
}

fn read_frame(s: &mut TcpStream) -> Result<(u8, Vec<u8>), String> {
    let h = read_exact(s, 2)?;
    let opcode = h[0] & 0x0F;
    let masked = h[1] & 0x80 != 0;
    let mut len = (h[1] & 0x7F) as u64;
    if len == 126 {
        let b = read_exact(s, 2)?;
        len = u16::from_be_bytes([b[0], b[1]]) as u64;
    } else if len == 127 {
        let b = read_exact(s, 8)?;
        len = u64::from_be_bytes(b.try_into().unwrap());
    }
    if len > 16 << 20 {
        return Err("frame too large".into());
    }
    let mask = if masked { read_exact(s, 4)? } else { vec![0; 4] };
    let mut payload = read_exact(s, len as usize)?;
    for (i, b) in payload.iter_mut().enumerate() {
        *b ^= mask[i % 4];
    }
    Ok((opcode, payload))
}

fn send_frame(s: &mut TcpStream, opcode: u8, payload: &[u8]) -> Result<(), String> {
    let mut out = vec![0x80 | opcode];
    let n = payload.len();
    if n < 126 {
        out.push(n as u8);
    } else if n < 65536 {
        out.push(126);
        out.extend_from_slice(&(n as u16).to_be_bytes());
    } else {
        out.push(127);
        out.extend_from_slice(&(n as u64).to_be_bytes());
    }
    out.extend_from_slice(payload);
    s.write_all(&out).map_err(|e| e.to_string())
}

// --- protobuf ---------------------------------------------------------------

fn varint(mut n: u64, out: &mut Vec<u8>) {
    loop {
        let b = (n & 0x7F) as u8;
        n >>= 7;
        if n == 0 {
            out.push(b);
            return;
        }
        out.push(b | 0x80);
    }
}

fn f_var(field: u64, v: u64, out: &mut Vec<u8>) {
    varint(field << 3, out);
    varint(v, out);
}

fn f_bytes(field: u64, v: &[u8], out: &mut Vec<u8>) {
    varint((field << 3) | 2, out);
    varint(v.len() as u64, out);
    out.extend_from_slice(v);
}

enum Field {
    Var(u64),
    Bytes(Vec<u8>),
}

fn parse(b: &[u8]) -> HashMap<u64, Vec<Field>> {
    let mut out: HashMap<u64, Vec<Field>> = HashMap::new();
    let mut i = 0;
    let read_var = |b: &[u8], i: &mut usize| -> Option<u64> {
        let mut v = 0u64;
        let mut shift = 0;
        loop {
            let c = *b.get(*i)?;
            *i += 1;
            v |= ((c & 0x7F) as u64) << shift;
            shift += 7;
            if c & 0x80 == 0 {
                return Some(v);
            }
            if shift > 63 {
                return None;
            }
        }
    };
    while i < b.len() {
        let Some(key) = read_var(b, &mut i) else { break };
        let (field, wire) = (key >> 3, key & 7);
        let value = match wire {
            0 => match read_var(b, &mut i) {
                Some(v) => Field::Var(v),
                None => break,
            },
            2 => {
                let Some(n) = read_var(b, &mut i) else { break };
                let end = i + n as usize;
                if end > b.len() {
                    break;
                }
                let v = b[i..end].to_vec();
                i = end;
                Field::Bytes(v)
            }
            5 => {
                i += 4;
                continue;
            }
            1 => {
                i += 8;
                continue;
            }
            _ => break,
        };
        out.entry(field).or_default().push(value);
    }
    out
}

fn first_var(m: &HashMap<u64, Vec<Field>>, f: u64) -> Option<u64> {
    m.get(&f)?.iter().find_map(|v| match v {
        Field::Var(n) => Some(*n),
        _ => None,
    })
}

// --- requests ---------------------------------------------------------------

fn respond(req: &[u8]) -> Vec<u8> {
    let m = parse(req);
    let id = first_var(&m, 1).unwrap_or(0);
    let mut resp = Vec::new();
    f_var(1, id, &mut resp);

    let field = m.keys().copied().find(|k| *k != 1);
    let body = match (field, field.and_then(|f| m.get(&f))) {
        (Some(f), Some(v)) => {
            let raw = v.iter().find_map(|x| match x {
                Field::Bytes(b) => Some(b.clone()),
                _ => None,
            });
            Some((f, raw.unwrap_or_default()))
        }
        _ => None,
    };
    let result = match body {
        Some((REQ_PLAYLIST_LIST, _)) => playlist_list().map(|b| (REQ_PLAYLIST_LIST, b)),
        Some((REQ_DISPLAY_LIST, _)) => display_list().map(|b| (REQ_DISPLAY_LIST, b)),
        Some((REQ_PLAYLIST_ACTIVATE, b)) => playlist_activate(&b).map(|b| (REQ_PLAYLIST_ACTIVATE, b)),
        Some((f, _)) => Err(format!("request {f} is not supported by PaperEngine")),
        None => Err("empty request".into()),
    };
    match result {
        Ok((f, b)) => {
            f_var(2, STATUS_OK, &mut resp);
            f_bytes(f, &b, &mut resp);
        }
        Err(e) => {
            f_var(2, STATUS_ERROR, &mut resp);
            f_bytes(3, e.as_bytes(), &mut resp);
        }
    }
    let mut frame = Vec::new();
    f_bytes(1, &resp, &mut frame);
    frame
}

fn config_dir() -> std::path::PathBuf {
    crate::home().join(".config/paperengine")
}

pub fn load_playlists() -> Vec<Value> {
    crate::read_json(&config_dir().join("playlists.json"))
        .and_then(|v| v["playlists"].as_array().cloned())
        .unwrap_or_default()
}

fn playlist_list() -> Result<Vec<u8>, String> {
    let mut body = Vec::new();
    for p in load_playlists() {
        let mut entry = Vec::new();
        f_var(1, p["id"].as_u64().unwrap_or(0), &mut entry);
        f_bytes(2, p["name"].as_str().unwrap_or("").as_bytes(), &mut entry);
        f_bytes(1, &entry, &mut body);
    }
    Ok(body)
}

struct Output {
    id: u64,
    name: String,
    x: i64,
    y: i64,
}

fn outputs() -> Result<Vec<Output>, String> {
    let out = Command::new("kscreen-doctor")
        .arg("-o")
        .env("NO_COLOR", "1")
        .output()
        .map_err(|e| format!("kscreen-doctor: {e}"))?;
    let text = String::from_utf8_lossy(&out.stdout);
    let mut clean = String::new();
    let mut esc = false;
    for c in text.chars() {
        if c == '\x1b' {
            esc = true;
        } else if esc {
            if c.is_ascii_alphabetic() {
                esc = false;
            }
        } else {
            clean.push(c);
        }
    }
    let mut list: Vec<Output> = Vec::new();
    for line in clean.lines() {
        let t = line.trim();
        if let Some(rest) = t.strip_prefix("Output:") {
            let mut parts = rest.split_whitespace();
            if let (Some(id), Some(name)) = (parts.next(), parts.next()) {
                list.push(Output { id: id.parse().unwrap_or(0), name: name.to_string(), x: i64::MIN, y: i64::MIN });
            }
        } else if let Some(rest) = t.strip_prefix("Geometry:") {
            if let (Some(o), Some(pos)) = (list.last_mut(), rest.split_whitespace().next()) {
                if let Some((x, y)) = pos.split_once(',') {
                    o.x = x.parse().unwrap_or(i64::MIN);
                    o.y = y.parse().unwrap_or(i64::MIN);
                }
            }
        }
    }
    list.retain(|o| o.x != i64::MIN);
    Ok(list)
}

fn display_list() -> Result<Vec<u8>, String> {
    let names = crate::read_json(&config_dir().join("displays.json")).unwrap_or(Value::Null);
    let mut body = Vec::new();
    for o in outputs()? {
        let extra = &names[&o.name];
        let key = extra["key"].as_str().map(str::to_string).unwrap_or_else(|| format!("pe-{}", o.name));
        let alias = extra["alias"].as_str().unwrap_or("");
        let mut entry = Vec::new();
        f_var(1, o.id, &mut entry);
        f_bytes(2, o.name.as_bytes(), &mut entry);
        if !alias.is_empty() {
            f_bytes(11, alias.as_bytes(), &mut entry);
        }
        f_bytes(16, key.as_bytes(), &mut entry);
        f_bytes(1, &entry, &mut body);
    }
    Ok(body)
}

fn playlist_activate(body: &[u8]) -> Result<Vec<u8>, String> {
    let m = parse(body);
    let pid = first_var(&m, 1).ok_or("missing playlist id")?;
    let playlist = load_playlists()
        .into_iter()
        .find(|p| p["id"].as_u64() == Some(pid))
        .ok_or(format!("no playlist with id {pid}"))?;
    let name = playlist["name"].as_str().unwrap_or("").to_string();

    let mut targets: Vec<u64> = m
        .get(&2)
        .into_iter()
        .flatten()
        .filter_map(|f| match f {
            Field::Bytes(b) => first_var(&parse(b), 1),
            _ => None,
        })
        .collect();
    let outs = outputs()?;
    if targets.is_empty() {
        targets = outs.iter().map(|o| o.id).collect();
    }
    for t in targets {
        let o = outs.iter().find(|o| o.id == t).ok_or(format!("no display with id {t}"))?;
        set_playlist(o.x, o.y, &name)?;
    }
    Ok(Vec::new())
}

fn set_playlist(x: i64, y: i64, name: &str) -> Result<(), String> {
    let name_js = serde_json::to_string(name).unwrap();
    let script = format!(
        "var hit = 0;\
         desktops().forEach(function (d) {{\
             if (d.screen < 0) return;\
             var g = screenGeometry(d.screen);\
             if (Math.round(g.x) !== {x} || Math.round(g.y) !== {y}) return;\
             d.wallpaperPlugin = '{PLUGIN_ID}';\
             d.currentConfigGroup = ['Wallpaper', '{PLUGIN_ID}', 'General'];\
             d.writeConfig('Playlist', {name_js});\
             d.reloadConfig();\
             hit++;\
         }});\
         print(hit);"
    );
    let out = Command::new("busctl")
        .args(["--user", "call", "org.kde.plasmashell", "/PlasmaShell", "org.kde.PlasmaShell", "evaluateScript", "s"])
        .arg(&script)
        .output()
        .map_err(|e| format!("busctl: {e}"))?;
    let text = String::from_utf8_lossy(&out.stdout);
    if !out.status.success() {
        return Err(format!("Plasma refused the change: {}", String::from_utf8_lossy(&out.stderr).trim()));
    }
    if text.contains("\"0") {
        return Err(format!("no Plasma desktop found at screen position {x},{y}"));
    }
    Ok(())
}

// --- handshake helpers ------------------------------------------------------

fn sha1(data: &[u8]) -> [u8; 20] {
    let mut h: [u32; 5] = [0x67452301, 0xEFCDAB89, 0x98BADCFE, 0x10325476, 0xC3D2E1F0];
    let mut msg = data.to_vec();
    let bits = (data.len() as u64) * 8;
    msg.push(0x80);
    while msg.len() % 64 != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bits.to_be_bytes());
    for chunk in msg.chunks(64) {
        let mut w = [0u32; 80];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([chunk[4 * i], chunk[4 * i + 1], chunk[4 * i + 2], chunk[4 * i + 3]]);
        }
        for i in 16..80 {
            w[i] = (w[i - 3] ^ w[i - 8] ^ w[i - 14] ^ w[i - 16]).rotate_left(1);
        }
        let [mut a, mut b, mut c, mut d, mut e] = h;
        for (i, wi) in w.iter().enumerate() {
            let (f, k) = match i {
                0..=19 => ((b & c) | (!b & d), 0x5A827999),
                20..=39 => (b ^ c ^ d, 0x6ED9EBA1),
                40..=59 => ((b & c) | (b & d) | (c & d), 0x8F1BBCDC),
                _ => (b ^ c ^ d, 0xCA62C1D6),
            };
            let t = a.rotate_left(5).wrapping_add(f).wrapping_add(e).wrapping_add(k).wrapping_add(*wi);
            e = d;
            d = c;
            c = b.rotate_left(30);
            b = a;
            a = t;
        }
        for (x, y) in h.iter_mut().zip([a, b, c, d, e]) {
            *x = x.wrapping_add(y);
        }
    }
    let mut out = [0u8; 20];
    for (i, v) in h.iter().enumerate() {
        out[4 * i..4 * i + 4].copy_from_slice(&v.to_be_bytes());
    }
    out
}

fn base64(data: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for c in data.chunks(3) {
        let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
        out.push(T[(n >> 18) as usize & 63] as char);
        out.push(T[(n >> 12) as usize & 63] as char);
        out.push(if c.len() > 1 { T[(n >> 6) as usize & 63] as char } else { '=' });
        out.push(if c.len() > 2 { T[n as usize & 63] as char } else { '=' });
    }
    out
}

// --- commands shared by the CLI and the tray ---------------------------------

fn plasma_eval(script: &str) -> Result<String, String> {
    let out = Command::new("busctl")
        .args(["--user", "call", "org.kde.plasmashell", "/PlasmaShell", "org.kde.PlasmaShell", "evaluateScript", "s"])
        .arg(script)
        .output()
        .map_err(|e| format!("busctl: {e}"))?;
    if !out.status.success() {
        return Err(format!("Plasma refused the script: {}", String::from_utf8_lossy(&out.stderr).trim()));
    }
    let text = String::from_utf8_lossy(&out.stdout).trim().to_string();
    let inner = text.strip_prefix("s \"").and_then(|t| t.strip_suffix('"')).unwrap_or(&text);
    Ok(inner.replace("\\\"", "\"").replace("\\\\", "\\"))
}

/// Runs `body` for every desktop that uses the PaperEngine wallpaper, with `d` bound
/// to the desktop and its config group selected. `out` collects printed results.
fn for_our_desktops(body: &str) -> Result<String, String> {
    plasma_eval(&format!(
        "var out = [];\
         desktops().forEach(function (d) {{\
             if (d.screen < 0 || d.wallpaperPlugin !== '{PLUGIN_ID}') return;\
             d.currentConfigGroup = ['Wallpaper', '{PLUGIN_ID}', 'General'];\
             {body}\
         }});\
         print(out.join(';'));"
    ))
}

pub fn set_paused(paused: bool) -> Result<(), String> {
    for_our_desktops(&format!("d.writeConfig('ManualPause', {paused}); d.reloadConfig();")).map(|_| ())
}

/// Switches every desktop to the plain color wallpaper set to black. The PaperEngine
/// settings stay in their own config group, so `restore` brings them back unchanged.
pub fn set_black() -> Result<(), String> {
    plasma_eval(
        "desktops().forEach(function (d) {\
             if (d.screen < 0) return;\
             d.wallpaperPlugin = 'org.kde.color';\
             d.currentConfigGroup = ['Wallpaper', 'org.kde.color', 'General'];\
             d.writeConfig('Color', '0,0,0');\
             d.reloadConfig();\
         });",
    )
    .map(|_| ())
}

pub fn restore() -> Result<(), String> {
    plasma_eval(&format!(
        "desktops().forEach(function (d) {{\
             if (d.screen >= 0) d.wallpaperPlugin = '{PLUGIN_ID}';\
         }});"
    ))
    .map(|_| ())
}

pub fn set_muted(muted: bool) -> Result<(), String> {
    for_our_desktops(&format!("d.writeConfig('Muted', {muted}); d.reloadConfig();")).map(|_| ())
}

/// Sets the volume (0-100) and unmutes, since moving the volume means sound is wanted.
pub fn set_volume(volume: u32) -> Result<(), String> {
    let v = volume.min(100);
    for_our_desktops(&format!("d.writeConfig('Volume', {v}); d.writeConfig('Muted', false); d.reloadConfig();")).map(|_| ())
}

pub fn bump(key: &str) -> Result<(), String> {
    for_our_desktops(&format!("d.writeConfig('{key}', Date.now() % 1000000000); d.reloadConfig();")).map(|_| ())
}

pub fn status() -> Result<Value, String> {
    let raw = for_our_desktops(
        "var g = screenGeometry(d.screen);\
         out.push([Math.round(g.x), Math.round(g.y), d.readConfig('ManualPause', false), d.readConfig('Muted', true),\
                   d.readConfig('Volume', 50), d.readConfig('Playlist', '')].join('|'));",
    )?;
    let outs = outputs().unwrap_or_default();
    let mut screens = Vec::new();
    let mut all_paused = true;
    let (mut muted, mut volume) = (true, 50);
    for row in raw.split(';').filter(|r| !r.is_empty()) {
        let parts: Vec<&str> = row.splitn(6, '|').collect();
        if parts.len() < 6 {
            continue;
        }
        let (x, y) = (parts[0].parse::<i64>().unwrap_or(0), parts[1].parse::<i64>().unwrap_or(0));
        let paused = parts[2] == "true";
        all_paused &= paused;
        if screens.is_empty() {
            muted = parts[3] == "true";
            volume = parts[4].parse::<i64>().unwrap_or(50);
        }
        let output = outs.iter().find(|o| o.x == x && o.y == y).map(|o| o.name.clone()).unwrap_or_default();
        screens.push(serde_json::json!({ "output": output, "paused": paused, "playlist": parts[5] }));
    }
    Ok(serde_json::json!({
        "active": !screens.is_empty(),
        "paused": all_paused && !screens.is_empty(),
        "muted": muted,
        "volume": volume,
        "screens": screens,
    }))
}

pub fn outputs_json() -> Result<Value, String> {
    let names = crate::read_json(&config_dir().join("displays.json")).unwrap_or(Value::Null);
    Ok(Value::Array(
        outputs()?
            .into_iter()
            .map(|o| {
                let alias = names[&o.name]["alias"].as_str().unwrap_or("").to_string();
                serde_json::json!({ "id": o.id, "name": o.name, "alias": alias })
            })
            .collect(),
    ))
}

/// Sets (or with an empty name clears) the playlist on one output, or on all of them.
pub fn activate(name: &str, output: Option<&str>) -> Result<(), String> {
    if !name.is_empty() && !load_playlists().iter().any(|p| p["name"].as_str() == Some(name)) {
        return Err(format!("no playlist named {name}"));
    }
    let outs = outputs()?;
    let mut hit = false;
    for o in outs.iter().filter(|o| output.is_none_or(|n| o.name == n)) {
        set_playlist(o.x, o.y, name)?;
        hit = true;
    }
    if hit { Ok(()) } else { Err(format!("no output named {}", output.unwrap_or(""))) }
}

pub fn save_playlists(json: &str) -> Result<(), String> {
    let v: Value = serde_json::from_str(json).map_err(|e| format!("invalid playlist JSON: {e}"))?;
    let list = v["playlists"].as_array().ok_or("missing playlists array")?;
    let mut ids = std::collections::HashSet::new();
    for p in list {
        let name = p["name"].as_str().ok_or("playlist without name")?;
        if name.trim().is_empty() {
            return Err("playlist name is empty".into());
        }
        if !ids.insert(p["id"].as_u64().ok_or("playlist without id")?) {
            return Err("duplicate playlist id".into());
        }
        if !p["items"].is_array() {
            return Err(format!("playlist {name} has no items array"));
        }
    }
    let path = config_dir().join("playlists.json");
    std::fs::create_dir_all(config_dir()).map_err(|e| e.to_string())?;
    if path.exists() {
        let _ = std::fs::copy(&path, config_dir().join("playlists.json.bak"));
    }
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, serde_json::to_string_pretty(&v).unwrap()).map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, &path).map_err(|e| e.to_string())?;
    let _ = bump("PlaylistRevision");
    Ok(())
}
