// Data web wallpapers need from outside the page: property definitions, folder listings
// and stand-ins for Windows fonts.

use serde_json::{json, Value};
use std::fs;
use std::io::{Read, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;
use std::process::Command;

use crate::{file_url, read_json, steam_libraries};

const MEDIA_EXTS: &[&str] = &["jpg", "jpeg", "png", "webp", "bmp", "gif", "svg", "webm", "mp4", "ogg", "mp3"];

/// The raw definitions for the page, plus an ordered list with readable labels for the settings.
pub fn properties(dir: &Path) -> Result<Value, String> {
    let project = read_json(&dir.join("project.json")).ok_or("project.json not found")?;
    let general = &project["general"];
    let defs = general["properties"].as_object().cloned().unwrap_or_default();
    let strings = &general["localization"]["en-us"];

    let mut fields: Vec<Value> = defs
        .iter()
        .filter_map(|(key, def)| {
            let text = |v: &Value| {
                let raw = v.as_str().unwrap_or("");
                plain_text(strings[raw].as_str().unwrap_or(raw))
            };
            let kind = def["type"].as_str().unwrap_or("text");
            let label = match def["text"].as_str() {
                Some("ui_browse_properties_scheme_color") => "Scheme color".to_string(),
                _ => text(&def["text"]),
            };
            if kind == "text" && label.is_empty() {
                return None;
            }
            let options: Vec<Value> = def["options"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|o| json!({ "label": text(&o["label"]), "value": o["value"] }))
                .collect();
            Some(json!({
                "key": key,
                "type": kind,
                "label": if label.is_empty() { key.clone() } else { label },
                "condition": def["condition"].as_str().unwrap_or(""),
                "order": def["order"].as_f64().unwrap_or(0.0),
                "min": def["min"].as_f64().unwrap_or(0.0),
                "max": def["max"].as_f64().unwrap_or(100.0),
                "step": def["step"].as_f64().unwrap_or(0.0),
                "fraction": def["fraction"].as_bool().unwrap_or(false),
                "precision": def["precision"].as_u64().unwrap_or(2),
                "fileType": def["fileType"].as_str().unwrap_or(""),
                "options": options,
            }))
        })
        .collect();
    fields.sort_by(|a, b| a["order"].as_f64().unwrap_or(0.0).total_cmp(&b["order"].as_f64().unwrap_or(0.0)));
    Ok(json!({ "definitions": defs, "fields": fields }))
}

/// Property labels are HTML written for Wallpaper Engine's own settings page.
fn plain_text(html: &str) -> String {
    let mut out = String::new();
    let mut in_tag = false;
    for c in html.chars() {
        match c {
            '<' => in_tag = true,
            '>' if in_tag => {
                in_tag = false;
                out.push(' ');
            }
            _ if !in_tag => out.push(c),
            _ => {}
        }
    }
    let out = out
        .replace("&nbsp;", " ")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&amp;", "&");
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

pub fn files(dir: &Path) -> Result<Value, String> {
    let mut found: Vec<String> = fs::read_dir(dir)
        .map_err(|e| format!("{}: {e}", dir.display()))?
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            let ext = p.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
            p.is_file() && MEDIA_EXTS.contains(&ext.as_str())
        })
        .map(|p| p.to_string_lossy().into_owned())
        .collect();
    found.sort();
    Ok(json!({ "files": found }))
}

/// Windows font, then replacements in order of preference. Names ending in .ttf are looked
/// up among the fonts bundled with Proton.
const FONT_STANDINS: &[(&str, &[&str])] = &[
    ("Tahoma", &["tahoma.ttf", "DejaVu Sans Condensed", "Noto Sans"]),
    ("Verdana", &["DejaVu Sans", "Noto Sans"]),
    ("Segoe UI", &["Selawik", "Open Sans", "Noto Sans"]),
    ("Trebuchet MS", &["Fira Sans", "Noto Sans"]),
    ("Calibri", &["Carlito", "Noto Sans"]),
    ("Cambria", &["Caladea", "Noto Serif"]),
    ("Georgia", &["Gelasio", "georgia.ttf", "Noto Serif"]),
    ("Impact", &["Anton", "Oswald", "Noto Sans Condensed Black", "Noto Sans Black", "Noto Sans"]),
    ("Consolas", &["Inconsolata", "Hack", "DejaVu Sans Mono"]),
    ("Lucida Console", &["lucon.ttf", "DejaVu Sans Mono"]),
    ("Comic Sans MS", &["Comic Neue", "Comic Relief", "Noto Sans"]),
    ("Monotype Corsiva", &["Z003", "URW Chancery L"]),
    ("Corsiva", &["Z003", "URW Chancery L"]),
    ("Script MT", &["Z003", "URW Chancery L"]),
    ("Microsoft YaHei", &["Noto Sans CJK SC", "msyh.ttf"]),
    ("Microsoft JhengHei", &["Noto Sans CJK TC", "msyh.ttf"]),
    ("SimHei", &["Noto Sans CJK SC", "msyh.ttf"]),
    ("SimSun", &["Noto Serif CJK SC", "Noto Sans CJK SC", "msyh.ttf"]),
    ("NSimSun", &["Noto Serif CJK SC", "Noto Sans CJK SC", "msyh.ttf"]),
    ("KaiTi", &["AR PL UKai CN", "Noto Serif CJK SC", "Noto Sans CJK SC", "msyh.ttf"]),
    ("FangSong", &["Noto Serif CJK SC", "Noto Sans CJK SC", "msyh.ttf"]),
    ("Segoe UI Light", &["Selawik Light", "Open Sans Light", "Noto Sans Light", "Noto Sans"]),
    ("Microsoft YaHei Light", &["Noto Sans CJK SC Light", "Noto Sans CJK SC", "msyh.ttf"]),
    ("DengXian", &["Noto Sans CJK SC", "msyh.ttf"]),
    ("DengXian Light", &["Noto Sans CJK SC Light", "Noto Sans CJK SC", "msyh.ttf"]),
    // Chinese wallpapers often use the fonts' native names.
    ("微软雅黑", &["Noto Sans CJK SC", "msyh.ttf"]),
    ("微软雅黑 Light", &["Noto Sans CJK SC Light", "Noto Sans CJK SC", "msyh.ttf"]),
    ("等线", &["Noto Sans CJK SC", "msyh.ttf"]),
    ("等线 Light", &["Noto Sans CJK SC Light", "Noto Sans CJK SC", "msyh.ttf"]),
    ("微軟正黑體", &["Noto Sans CJK TC", "msyh.ttf"]),
    ("黑体", &["Noto Sans CJK SC", "msyh.ttf"]),
    ("宋体", &["Noto Serif CJK SC", "Noto Sans CJK SC", "msyh.ttf"]),
    ("楷体", &["AR PL UKai CN", "Noto Serif CJK SC", "Noto Sans CJK SC", "msyh.ttf"]),
    ("仿宋", &["Noto Serif CJK SC", "Noto Sans CJK SC", "msyh.ttf"]),
];

/// What every page is given at start.
pub fn setup() -> Result<Value, String> {
    Ok(json!({ "css": font_css(), "audioToken": audio_token()? }))
}

/// Secret that lets our pages listen to the audio spectrum. Any website can reach a local
/// port, what is playing is private, and local pages have no origin that tells them apart.
pub fn audio_token() -> Result<String, String> {
    let dir = std::env::var("XDG_RUNTIME_DIR").map_err(|_| "XDG_RUNTIME_DIR is not set")?;
    let path = Path::new(&dir).join("paperengine-audio-token");
    if let Ok(token) = fs::read_to_string(&path) {
        if token.len() == 32 {
            return Ok(token);
        }
    }
    let mut bytes = [0u8; 16];
    fs::File::open("/dev/urandom").and_then(|mut f| f.read_exact(&mut bytes)).map_err(|e| e.to_string())?;
    let token: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
    let mut file = fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(&path)
        .map_err(|e| format!("{}: {e}", path.display()))?;
    file.write_all(token.as_bytes()).map_err(|e| e.to_string())?;
    Ok(token)
}

/// @font-face rules for the Windows fonts that are not installed here.
fn font_css() -> String {
    let proton: Vec<_> = steam_libraries()
        .into_iter()
        .flat_map(|l| crate::subdirs(l.join("steamapps/common")))
        .filter(|d| d.file_name().is_some_and(|n| n.to_string_lossy().starts_with("Proton")))
        .flat_map(|d| [d.join("files/share/fonts"), d.join("files/share/wine/fonts")])
        .collect();
    let mut css = String::new();
    for (family, standins) in FONT_STANDINS {
        if installed(family).is_some() {
            continue;
        }
        let source = standins.iter().find_map(|s| {
            if s.ends_with(".ttf") {
                let path = proton.iter().map(|d| d.join(s)).find(|p| p.is_file())?;
                Some(format!("url(\"{}\")", file_url(&path.to_string_lossy())))
            } else {
                installed(s).map(|name| format!("local(\"{name}\")"))
            }
        });
        if let Some(source) = source {
            css.push_str(&format!("@font-face{{font-family:\"{family}\";src:{source}}}\n"));
        }
    }
    css
}

/// PostScript name of a font, if fontconfig has exactly that family or full name.
fn installed(name: &str) -> Option<String> {
    ["family", "fullname"].iter().find_map(|kind| {
        let out = Command::new("fc-list")
            .arg(format!(":{kind}={name}"))
            .arg("--format=%{style}|%{postscriptname}\n")
            .output()
            .ok()?;
        let text = String::from_utf8_lossy(&out.stdout).into_owned();
        let mut found: Vec<(&str, &str)> = text.lines().filter_map(|l| l.split_once('|')).collect();
        found.retain(|(_, ps)| !ps.is_empty() && !ps.contains(['"', '\\']));
        found
            .iter()
            .find(|(style, _)| style.split(',').any(|s| matches!(s, "Regular" | "Book" | "Medium Italic")))
            .or(found.first())
            .map(|(_, ps)| ps.to_string())
    })
}
