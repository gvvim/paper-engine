// Small on-demand helper for the PaperEngine Plasma wallpaper.
// `index` lists the Wallpaper Engine library, `scene <dir>` converts a scene into
// cached PNG layers plus a layout description. Both print JSON and exit.

mod audio;
mod control;
mod effects;
mod tex;
mod web;

use serde_json::{json, Map, Value};
use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{BufWriter, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, UNIX_EPOCH};

const WE_APP_ID: &str = "431960";

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let result = match args.get(1).map(String::as_str) {
        Some("index") => Ok(index()),
        Some("scene") if args.len() > 2 => scene(Path::new(&args[2]), args.get(3).map(String::as_str).unwrap_or("scene.json")),
        Some("playlist") if args.len() > 2 => playlist(&args[2]),
        Some("properties") if args.len() > 2 => web::properties(Path::new(&args[2])),
        Some("files") if args.len() > 2 => web::files(Path::new(&args[2])),
        Some("web-setup") => web::setup(),
        Some("playlists") => Ok(json!({
            "names": control::load_playlists().iter().filter_map(|p| p["name"].as_str().map(str::to_string)).collect::<Vec<_>>()
        })),
        Some("start") => control::set_paused(false).map(|_| json!({ "ok": true })),
        Some("stop") => control::set_paused(true).map(|_| json!({ "ok": true })),
        Some("toggle") => control::status()
            .and_then(|s| control::set_paused(!s["paused"].as_bool().unwrap_or(false)))
            .map(|_| json!({ "ok": true })),
        Some("next") => control::bump("NextRequest").map(|_| json!({ "ok": true })),
        Some("mute") => control::set_muted(true).map(|_| json!({ "ok": true })),
        Some("unmute") => control::set_muted(false).map(|_| json!({ "ok": true })),
        Some("volume") if args.len() > 2 => args[2]
            .parse()
            .map_err(|_| "volume must be 0-100".to_string())
            .and_then(control::set_volume)
            .map(|_| json!({ "ok": true })),
        Some("volume-window") => {
            let window = home().join(".local/share/paperengine/VolumeWindow.qml");
            std::process::Command::new("/usr/lib/qt6/bin/qml")
                .arg(&window)
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .spawn()
                .map(|_| json!({ "ok": true }))
                .map_err(|e| format!("cannot open the volume window: {e}"))
        }
        Some("audio-busy") => audio_busy().map(|b| json!({ "busy": b })),
        Some("black") => control::set_black().map(|_| json!({ "ok": true })),
        Some("restore") => control::restore().map(|_| json!({ "ok": true })),
        Some("status") => control::status(),
        Some("outputs") => control::outputs_json(),
        Some("activate") if args.len() > 2 => {
            control::activate(&args[2], args.get(3).map(String::as_str)).map(|_| json!({ "ok": true }))
        }
        Some("playlists-json") => Ok(json!({ "playlists": control::load_playlists() })),
        Some("playlist-save") if args.len() > 2 => control::save_playlists(&args[2]).map(|_| json!({ "ok": true })),
        Some("edit") => {
            let editor = home().join(".local/share/paperengine/PlaylistEditor.qml");
            std::process::Command::new("/usr/lib/qt6/bin/qml")
                .arg(&editor)
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .spawn()
                .map(|_| json!({ "ok": true }))
                .map_err(|e| format!("cannot open the playlist editor: {e}"))
        }
        Some("serve") => {
            let port = args.iter().position(|a| a == "--port").and_then(|i| args.get(i + 1)).and_then(|p| p.parse().ok()).unwrap_or(8765);
            if let Err(e) = control::serve(port) {
                eprintln!("{e}");
                std::process::exit(1);
            }
            return;
        }
        _ => Err("usage: paperengine-helper index | scene <dir> [file] | properties <dir> | files <dir> | web-setup | playlist <name> | playlists | playlists-json | \
             playlist-save <json> | start | stop | toggle | next | mute | unmute | volume <0-100> | volume-window | audio-busy | black | restore | status | outputs | activate <playlist> [output] | edit | serve [--port N]".to_string()),
    };
    println!("{}", result.unwrap_or_else(|e| json!({ "error": e })));
}

/// True when an app other than Plasma itself is playing audible sound.
fn audio_busy() -> Result<bool, String> {
    let out = std::process::Command::new("pactl")
        .args(["-f", "json", "list", "sink-inputs"])
        .output()
        .map_err(|e| format!("pactl: {e}"))?;
    let streams: Value = serde_json::from_slice(&out.stdout).map_err(|_| "pactl output unreadable".to_string())?;
    let ours = |p: &Value| {
        ["application.process.binary", "application.name", "node.name", "media.name"].iter().any(|k| {
            p[*k].as_str().is_some_and(|v| v.contains("plasmashell") || v.contains("QtWebEngine"))
        })
    };
    let open: Vec<u64> = streams
        .as_array()
        .into_iter()
        .flatten()
        .filter(|s| s["corked"].as_bool() == Some(false) && s["mute"].as_bool() != Some(true) && !ours(&s["properties"]))
        .filter_map(|s| s["index"].as_u64())
        .collect();
    any_audible(&open)
}

const LISTEN_TIME: Duration = Duration::from_millis(350);
/// About -60 dB of full scale.
const AUDIBLE_PEAK: u16 = 32;

/// Samples the streams briefly, since many apps keep a silent stream open.
fn any_audible(streams: &[u64]) -> Result<bool, String> {
    let mut recorders = Vec::new();
    for index in streams {
        // Plasma shows its microphone indicator for recordings that are not marked virtual.
        let child = Command::new("parec")
            .arg(format!("--monitor-stream={index}"))
            .args(["--property=node.virtual=true", "--latency-msec=30", "--format=s16le", "--rate=8000", "--channels=1"])
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn();
        match child {
            Ok(c) => recorders.push(c),
            Err(e) => eprintln!("parec: {e}"),
        }
    }
    if recorders.is_empty() {
        return Ok(false);
    }
    std::thread::sleep(LISTEN_TIME);
    let mut audible = false;
    for mut child in recorders {
        let _ = child.kill();
        let out = child.wait_with_output().map_err(|e| format!("parec: {e}"))?;
        audible |= out.stdout.chunks_exact(2).any(|b| i16::from_le_bytes([b[0], b[1]]).unsigned_abs() > AUDIBLE_PEAK);
    }
    Ok(audible)
}

pub(crate) fn home() -> PathBuf {
    PathBuf::from(std::env::var("HOME").unwrap_or_default())
}

pub(crate) fn steam_libraries() -> Vec<PathBuf> {
    let roots = [
        ".steam/debian-installation",
        ".local/share/Steam",
        ".steam/steam",
        ".steam/root",
        ".var/app/com.valvesoftware.Steam/.local/share/Steam",
    ];
    let mut libs = Vec::new();
    for r in roots {
        let root = home().join(r);
        if let Ok(text) = fs::read_to_string(root.join("steamapps/libraryfolders.vdf")) {
            for line in text.lines() {
                if let Some(rest) = line.trim().strip_prefix("\"path\"") {
                    libs.push(PathBuf::from(rest.trim().trim_matches('"').replace("\\\\", "\\")));
                }
            }
        }
        libs.push(root);
    }
    let mut seen = Vec::new();
    libs.into_iter()
        .filter_map(|p| fs::canonicalize(p).ok())
        .filter(|p| p.join("steamapps").is_dir())
        .filter(|p| {
            let fresh = !seen.contains(p);
            seen.push(p.clone());
            fresh
        })
        .collect()
}

pub(crate) fn subdirs(path: PathBuf) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = fs::read_dir(path)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_dir())
        .collect();
    v.sort();
    v
}

fn read_json_bytes(b: &[u8]) -> Option<Value> {
    let b = b.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(b);
    serde_json::from_slice(b).ok()
}

pub(crate) fn read_json(p: &Path) -> Option<Value> {
    read_json_bytes(&fs::read(p).ok()?)
}

fn dir_name(p: &Path) -> String {
    p.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default()
}

fn user_properties(project: &Value) -> Map<String, Value> {
    let mut m = Map::new();
    if let Some(props) = project.pointer("/general/properties").and_then(Value::as_object) {
        for (k, v) in props {
            if let Some(val) = v.get("value") {
                m.insert(k.clone(), val.clone());
            }
        }
    }
    m
}

fn index() -> Value {
    let mut dirs = Vec::new();
    let mut workshop: HashMap<String, PathBuf> = HashMap::new();
    for lib in steam_libraries() {
        for d in subdirs(lib.join("steamapps/workshop/content").join(WE_APP_ID)) {
            workshop.insert(dir_name(&d), d.clone());
            dirs.push(("workshop", d));
        }
        let projects = lib.join("steamapps/common/wallpaper_engine/projects");
        for (src, sub) in [("local", "myprojects"), ("default", "defaultprojects")] {
            for d in subdirs(projects.join(sub)) {
                dirs.push((src, d));
            }
        }
    }

    let mut items: Vec<Value> = dirs
        .iter()
        .filter_map(|(src, d)| read_item(d, src, &workshop))
        .collect();
    items.sort_by_key(|v| v["title"].as_str().unwrap_or("").to_lowercase());
    json!({ "items": items })
}

fn read_item(dir: &Path, source: &str, workshop: &HashMap<String, PathBuf>) -> Option<Value> {
    let project = read_json(&dir.join("project.json"))?;
    let id = dir_name(dir);
    let title = project["title"].as_str().map(str::to_string).unwrap_or_else(|| id.clone());
    let preview = project["preview"]
        .as_str()
        .map(|p| dir.join(p))
        .filter(|p| p.is_file())
        .map(|p| p.to_string_lossy().into_owned());

    let mut content_dir = dir.to_path_buf();
    let mut base = project.clone();
    let mut kind = project["type"].as_str().unwrap_or("").to_lowercase();
    let mut props = user_properties(&project);

    // Presets carry no content of their own, only property overrides for a dependency.
    if kind.is_empty() {
        let dep_dir = workshop.get(project["dependency"].as_str()?)?;
        base = read_json(&dep_dir.join("project.json"))?;
        content_dir = dep_dir.clone();
        kind = base["type"].as_str().unwrap_or("").to_lowercase();
        props = user_properties(&base);
        if let Some(preset) = project["preset"].as_object() {
            for (k, v) in preset {
                props.insert(k.clone(), v.clone());
            }
        }
    }
    // File values are relative to the project that sets them, which for a preset is not the
    // folder the page is loaded from.
    for (key, value) in props.iter_mut() {
        if base.pointer("/general/properties").is_some_and(|p| p[key.as_str()]["type"] == "file") {
            let path = value.as_str().filter(|v| !v.is_empty()).map(|v| dir.join(v)).filter(|p| p.is_file());
            if let Some(path) = path {
                *value = json!(path.to_string_lossy());
            }
        }
    }
    if kind.is_empty() {
        return None;
    }

    Some(json!({
        "id": format!("{source}:{id}"),
        "title": title,
        "type": kind,
        "dir": content_dir.to_string_lossy(),
        "file": base["file"].as_str().unwrap_or(""),
        "preview": preview,
        "properties": props,
    }))
}

struct Pkg {
    path: PathBuf,
    entries: HashMap<String, (u64, usize)>,
}

impl Pkg {
    fn open(path: &Path) -> Result<Pkg, String> {
        let mut f = File::open(path).map_err(|e| e.to_string())?;
        let read_u32 = |f: &mut File| -> Result<u32, String> {
            let mut b = [0u8; 4];
            f.read_exact(&mut b).map_err(|e| e.to_string())?;
            Ok(u32::from_le_bytes(b))
        };
        let read_str = |f: &mut File, n: u32| -> Result<String, String> {
            if n > 4096 {
                return Err("corrupt package".into());
            }
            let mut b = vec![0u8; n as usize];
            f.read_exact(&mut b).map_err(|e| e.to_string())?;
            Ok(String::from_utf8_lossy(&b).into_owned())
        };

        let n = read_u32(&mut f)?;
        let magic = read_str(&mut f, n)?;
        if !magic.starts_with("PKGV") {
            return Err("not a scene package".into());
        }
        let count = read_u32(&mut f)?;
        let mut raw = Vec::with_capacity(count as usize);
        for _ in 0..count {
            let n = read_u32(&mut f)?;
            let name = read_str(&mut f, n)?;
            let offset = read_u32(&mut f)?;
            let len = read_u32(&mut f)?;
            raw.push((name, offset, len));
        }
        let base = f.stream_position().map_err(|e| e.to_string())?;
        let entries = raw
            .into_iter()
            .map(|(name, off, len)| (name, (base + off as u64, len as usize)))
            .collect();
        Ok(Pkg { path: path.to_path_buf(), entries })
    }

    fn get(&self, name: &str) -> Option<Vec<u8>> {
        let &(off, len) = self.entries.get(name)?;
        let mut f = File::open(&self.path).ok()?;
        f.seek(SeekFrom::Start(off)).ok()?;
        let mut b = vec![0u8; len];
        f.read_exact(&mut b).ok()?;
        Some(b)
    }
}

pub(crate) struct Source {
    pkg: Option<Pkg>,
    dir: PathBuf,
    assets: Vec<PathBuf>,
}

impl Source {
    pub(crate) fn get(&self, name: &str) -> Option<Vec<u8>> {
        if let Some(b) = self.pkg.as_ref().and_then(|p| p.get(name)) {
            return Some(b);
        }
        std::iter::once(&self.dir)
            .chain(self.assets.iter())
            .find_map(|d| fs::read(d.join(name)).ok())
    }

    pub(crate) fn json(&self, name: &str) -> Option<Value> {
        read_json_bytes(&self.get(name)?)
    }
}

/// A field that is either a plain value or `{ "value": ..., "user": ... }`.
pub(crate) fn field<'a>(obj: &'a Value, key: &str) -> &'a Value {
    let v = &obj[key];
    if v.is_object() && v.get("value").is_some() {
        &v["value"]
    } else {
        v
    }
}

pub(crate) fn floats(v: &Value) -> Vec<f64> {
    match v {
        Value::String(s) => s.split_whitespace().filter_map(|x| x.parse().ok()).collect(),
        Value::Number(n) => n.as_f64().into_iter().collect(),
        _ => Vec::new(),
    }
}

fn vec_or(v: &Value, default: &[f64]) -> Vec<f64> {
    let mut f = floats(v);
    if f.is_empty() {
        return default.to_vec();
    }
    while f.len() < default.len() {
        f.push(*f.last().unwrap());
    }
    f
}

fn mtime(p: &Path) -> u64 {
    fs::metadata(p)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

pub(crate) fn write_png(path: &Path, w: u32, h: u32, rgba: &[u8]) -> Result<(), String> {
    let f = File::create(path).map_err(|e| e.to_string())?;
    let mut enc = png::Encoder::new(BufWriter::new(f), w, h);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    enc.set_compression(png::Compression::Fast);
    let mut writer = enc.write_header().map_err(|e| e.to_string())?;
    writer.write_image_data(rgba).map_err(|e| e.to_string())
}

#[derive(Clone)]
pub(crate) struct TexFile {
    pub path: String,
    pub w: f64,
    pub h: f64,
}

/// Converts `materials/<name>.tex` files into cached images, once per name.
pub(crate) struct Textures<'a> {
    pub src: &'a Source,
    dir: PathBuf,
    map: HashMap<String, Option<TexFile>>,
}

impl<'a> Textures<'a> {
    pub fn get(&mut self, name: &str) -> Option<TexFile> {
        if let Some(t) = self.map.get(name) {
            return t.clone();
        }
        let n = self.map.len();
        let t = self.convert(name, n);
        self.map.insert(name.to_string(), t.clone());
        t
    }

    fn convert(&self, name: &str, n: usize) -> Option<TexFile> {
        let bytes = self.src.get(&format!("materials/{name}.tex"))?;
        let t = tex::decode(&bytes).map_err(|e| eprintln!("texture {name}: {e}")).ok()?;
        let path = match t.data {
            tex::TexData::Encoded(data, ext) => {
                let p = self.dir.join(format!("t{n}.{ext}"));
                fs::write(&p, data).ok()?;
                p
            }
            tex::TexData::Rgba(data) => {
                let p = self.dir.join(format!("t{n}.png"));
                write_png(&p, t.width, t.height, &data).ok()?;
                p
            }
        };
        Some(TexFile { path: path.to_string_lossy().into_owned(), w: t.width as f64, h: t.height as f64 })
    }

    pub fn white(&mut self) -> TexFile {
        let p = self.dir.join("white.png");
        if !p.exists() {
            let _ = write_png(&p, 1, 1, &[255, 255, 255, 255]);
        }
        TexFile { path: p.to_string_lossy().into_owned(), w: 1.0, h: 1.0 }
    }
}

pub(crate) fn file_url(path: &str) -> String {
    let mut out = String::from("file://");
    for b in path.bytes() {
        if b.is_ascii_alphanumeric() || b"/-._~".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

const CACHE_VERSION: u32 = 3;

fn scene(dir: &Path, scene_file: &str) -> Result<Value, String> {
    let pkg_path = dir.join("scene.pkg");
    let scene_file = if scene_file.is_empty() { "scene.json" } else { scene_file };
    let stamp = mtime(&pkg_path).max(mtime(&dir.join(scene_file)));
    let cache = home()
        .join(".cache/paperengine/scenes")
        .join(format!("{}-{stamp}-v{CACHE_VERSION}", dir_name(dir)));
    let result_path = cache.join("result.json");
    if let Some(v) = read_json(&result_path) {
        return Ok(v);
    }

    let mut assets: Vec<PathBuf> = steam_libraries()
        .into_iter()
        .map(|l| l.join("steamapps/common/wallpaper_engine/assets"))
        .filter(|p| p.is_dir())
        .collect();
    let effect_roots: Vec<PathBuf> = assets.iter().flat_map(|a| subdirs(a.join("effects"))).collect();
    assets.extend(effect_roots);
    let src = Source {
        pkg: if pkg_path.is_file() { Some(Pkg::open(&pkg_path)?) } else { None },
        dir: dir.to_path_buf(),
        assets,
    };
    let sc = src.json(scene_file).ok_or(format!("{scene_file} not found"))?;
    let general = &sc["general"];
    let width = general.pointer("/orthogonalprojection/width").and_then(Value::as_f64).unwrap_or(1920.0);
    let height = general.pointer("/orthogonalprojection/height").and_then(Value::as_f64).unwrap_or(1080.0);
    let clear = vec_or(&general["clearcolor"], &[0.0, 0.0, 0.0]);
    let ambient = vec_or(&general["ambientcolor"], &[0.2, 0.2, 0.2]);

    fs::create_dir_all(cache.join("shaders")).map_err(|e| e.to_string())?;
    let mut textures = Textures { src: &src, dir: cache.clone(), map: HashMap::new() };
    let mut transforms: HashMap<i64, (f64, f64, f64, f64)> = HashMap::new();
    let mut layers = Vec::new();

    for obj in sc["objects"].as_array().into_iter().flatten() {
        let origin = vec_or(field(obj, "origin"), &[width / 2.0, height / 2.0]);
        let scale = vec_or(field(obj, "scale"), &[1.0, 1.0]);
        let angles = vec_or(field(obj, "angles"), &[0.0, 0.0, 0.0]);
        let (mut x, mut y, mut sx, mut sy) = (origin[0], origin[1], scale[0], scale[1]);
        if let Some(&(px, py, psx, psy)) = obj["parent"].as_i64().and_then(|p| transforms.get(&p)) {
            x = px + x * psx;
            y = py + y * psy;
            sx *= psx;
            sy *= psy;
        }
        if let Some(id) = obj["id"].as_i64() {
            transforms.insert(id, (x, y, sx, sy));
        }

        let Some(model_name) = obj["image"].as_str() else { continue };
        if field(obj, "visible").as_bool() == Some(false) {
            continue;
        }
        let Some(model) = src.json(model_name) else { continue };
        if model["passthrough"].as_bool() == Some(true) {
            continue;
        }
        let Some(material) = model["material"].as_str().and_then(|m| src.json(m)) else { continue };
        let pass = &material["passes"][0];
        // Additive layers are glows meant for effects; drawn normally they become dark boxes.
        if pass["blending"].as_str() == Some("additive") {
            continue;
        }
        let Some(tex_name) = pass["textures"][0].as_str() else { continue };
        if tex_name.is_empty() || tex_name.starts_with("_rt") {
            continue;
        }
        let Some(tex) = textures.get(tex_name) else { continue };

        let fullscreen = model["fullscreen"].as_bool() == Some(true);
        let size = floats(field(obj, "size"));
        let (w, h) = if fullscreen {
            (width, height)
        } else if size.len() >= 2 {
            (size[0], size[1])
        } else if let (Some(mw), Some(mh)) = (model["width"].as_f64(), model["height"].as_f64()) {
            (mw, mh)
        } else {
            (tex.w, tex.h)
        };
        let (cx, cy) = if fullscreen { (width / 2.0, height / 2.0) } else { (x, y) };

        layers.push(effects::LayerSpec {
            name: obj["name"].as_str().unwrap_or("").to_string(),
            tex,
            cx,
            cy: height - cy,
            w,
            h,
            sx,
            sy,
            rot: -angles[2].to_degrees(),
            alpha: field(obj, "alpha").as_f64().unwrap_or(1.0),
            parallax_depth: {
                let d = vec_or(field(obj, "parallaxDepth"), &[0.0, 0.0]);
                (d[0], d.get(1).copied().unwrap_or(d[0]))
            },
            effects: obj["effects"].as_array().cloned().unwrap_or_default(),
        });
    }

    let mut gen = effects::Gen::new(&mut textures, &cache, width, height, [ambient[0], ambient[1], ambient[2]]);
    if general["cameraparallax"].as_bool() == Some(true) {
        gen.parallax = Some(effects::Parallax {
            amount: general["cameraparallaxamount"].as_f64().unwrap_or(0.5),
            delay: general["cameraparallaxdelay"].as_f64().unwrap_or(0.1),
            mouse_influence: general["cameraparallaxmouseinfluence"].as_f64().unwrap_or(1.0),
        });
    }
    for l in &layers {
        gen.layer(l);
    }
    let animated = gen.animated;
    let effects_ok = gen.effects_ok;
    let failures = std::mem::take(&mut gen.failures);
    let qml = gen.finish([clear[0], clear[1], clear[2]]);
    let qml_path = cache.join("Scene.qml");
    fs::write(&qml_path, qml).map_err(|e| e.to_string())?;

    let result = json!({
        "qml": file_url(&qml_path.to_string_lossy()),
        "width": width,
        "height": height,
        "layers": layers.len(),
        "effects": effects_ok,
        "animated": animated,
        "failed": failures,
    });
    let tmp = cache.join("result.json.tmp");
    fs::write(&tmp, result.to_string()).map_err(|e| e.to_string())?;
    fs::rename(&tmp, &result_path).map_err(|e| e.to_string())?;
    Ok(result)
}

const IMAGE_EXTS: &[&str] = &["jpg", "jpeg", "png", "webp", "bmp", "gif"];

/// Resolves a playlist's entries into wallpapers the plugin can show.
fn playlist(name: &str) -> Result<Value, String> {
    let p = control::load_playlists()
        .into_iter()
        .find(|p| p["name"].as_str() == Some(name))
        .ok_or(format!("no playlist named {name}"))?;
    let mut workshop = HashMap::new();
    for lib in steam_libraries() {
        for d in subdirs(lib.join("steamapps/workshop/content").join(WE_APP_ID)) {
            workshop.insert(dir_name(&d), d);
        }
    }
    let mut items = Vec::new();
    for it in p["items"].as_array().into_iter().flatten() {
        let path = PathBuf::from(it["path"].as_str().unwrap_or(""));
        let dir = if path.is_dir() { path.clone() } else { path.parent().map(Path::to_path_buf).unwrap_or_default() };
        if dir.join("project.json").is_file() {
            if let Some(v) = read_item(&dir, "playlist", &workshop) {
                items.push(v);
                continue;
            }
        }
        let ext = path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
        if path.is_file() && IMAGE_EXTS.contains(&ext.as_str()) {
            let file = path.to_string_lossy().into_owned();
            items.push(json!({
                "id": format!("image:{file}"),
                "title": it["title"].as_str().unwrap_or(""),
                "type": "image",
                "dir": dir.to_string_lossy(),
                "file": dir_name(&path),
                "preview": file,
                "properties": {},
            }));
        } else {
            eprintln!("playlist {name}: skipping {}", path.display());
        }
    }
    Ok(json!({
        "name": name,
        "mode": p["mode"].as_str().unwrap_or("sequential"),
        "interval_secs": p["interval_secs"].as_u64().unwrap_or(0),
        "items": items,
    }))
}
