// Translates Wallpaper Engine effect shaders to Vulkan-style GLSL, bakes them with qsb
// and emits a QML scene built from ShaderEffect passes.

use crate::{field, file_url, floats, TexFile, Textures};
use serde_json::Value;
use std::collections::hash_map::DefaultHasher;
use std::collections::{BTreeMap, HashMap};
use std::fmt::Write;
use std::fs;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::process::Command;

pub struct LayerSpec {
    pub name: String,
    pub tex: TexFile,
    pub cx: f64,
    pub cy: f64,
    pub w: f64,
    pub h: f64,
    pub sx: f64,
    pub sy: f64,
    pub rot: f64,
    pub alpha: f64,
    pub parallax_depth: (f64, f64),
    pub effects: Vec<Value>,
}

/// Camera parallax settings from the scene's `general` block.
pub struct Parallax {
    pub amount: f64,
    pub delay: f64,
    pub mouse_influence: f64,
}

const MAX_FBO: f64 = 4096.0;

const PRELUDE: &str = "\
#define GLSL 1
#define HLSL 0
#define highp
#define mediump
#define lowp
#define mul(x, y) ((y) * (x))
#define frac fract
#define lerp mix
#define saturate(x) clamp(x, 0.0, 1.0)
#define CAST2(x) (vec2(x))
#define CAST3(x) (vec3(x))
#define CAST4(x) (vec4(x))
#define CAST3X3(x) (mat3(x))
#define texSample2D texture
#define texSample2DLod textureLod
#define texture2D texture
#define texture2DLod textureLod
#define atan2 atan
#define ddx dFdx
#define ddy(x) dFdy(-(x))
#define fmod(x, y) ((x) - (y) * trunc((x) / (y)))
#define log10(x) (log2(x) * 0.30102999566)
#define float1 float
#define float2 vec2
#define float3 vec3
#define float4 vec4
#define int2 ivec2
#define int3 ivec3
#define int4 ivec4
#define float2x2 mat2
#define float3x3 mat3
#define float4x4 mat4
";

const RESERVED: &[&str] = &[
    "sample", "input", "output", "filter", "common", "partition", "active", "patch",
    "subroutine", "buffer", "shared", "coherent", "resource", "precise", "superp",
];

#[derive(Clone, Debug)]
struct Decl {
    ty: String,
    name: String,
    array: String,
    meta: Value,
}

struct Compiled {
    vert: String,
    frag: String,
    uniforms: Vec<Decl>,
    samplers: Vec<Decl>,
    vertex_animated: bool,
}

#[derive(Clone)]
struct Provider {
    id: String,
    w: f64,
    h: f64,
}

pub struct Gen<'a, 's> {
    tex: &'a mut Textures<'s>,
    shader_dir: PathBuf,
    qsb: Option<PathBuf>,
    scene_w: f64,
    scene_h: f64,
    ambient: [f64; 3],
    body: String,
    aux: String,
    aux_ids: HashMap<String, Provider>,
    compiled: HashMap<u64, Option<(String, String)>>,
    next: usize,
    pub animated: bool,
    pub effects_ok: usize,
    pub failures: Vec<String>,
    pub parallax: Option<Parallax>,
}

fn find_qsb() -> Option<PathBuf> {
    for p in ["/usr/lib/qt6/bin/qsb", "/usr/lib/x86_64-linux-gnu/qt6/bin/qsb", "/usr/bin/qsb6"] {
        if Path::new(p).is_file() {
            return Some(PathBuf::from(p));
        }
    }
    std::env::var_os("PATH").and_then(|paths| {
        std::env::split_paths(&paths).map(|d| d.join("qsb")).find(|p| p.is_file())
    })
}

fn num(v: f64) -> String {
    if v.is_finite() {
        let s = format!("{v:.6}");
        let s = s.trim_end_matches('0').trim_end_matches('.');
        if s.is_empty() || s == "-" { "0".into() } else { s.to_string() }
    } else {
        "0".into()
    }
}

/// All numbers in a WE value: number, bool, "a b c", [..] or { "value": .. }.
fn value_floats(v: &Value) -> Vec<f64> {
    match v {
        Value::Bool(b) => vec![if *b { 1.0 } else { 0.0 }],
        Value::Array(a) => a.iter().filter_map(Value::as_f64).collect(),
        Value::Object(o) => o.get("value").map(value_floats).unwrap_or_default(),
        other => floats(other),
    }
}

fn literal(ty: &str, vals: &[f64]) -> Option<(String, String)> {
    let get = |i: usize| -> f64 {
        match vals.len() {
            0 => 0.0,
            1 => vals[0],
            n => vals[i.min(n - 1)],
        }
    };
    let comps = |n: usize| (0..n).map(|i| num(get(i))).collect::<Vec<_>>().join(", ");
    Some(match ty {
        "float" => ("real".into(), num(get(0))),
        "int" | "uint" => ("int".into(), format!("{}", get(0).round() as i64)),
        "bool" => ("bool".into(), (get(0) != 0.0).to_string()),
        "vec2" => ("vector2d".into(), format!("Qt.vector2d({})", comps(2))),
        "vec3" => ("vector3d".into(), format!("Qt.vector3d({})", comps(3))),
        "vec4" => ("vector4d".into(), format!("Qt.vector4d({})", comps(4))),
        _ => return None,
    })
}

fn map_idents(s: &str, f: &dyn Fn(&str) -> Option<String>) -> String {
    let b = s.as_bytes();
    let mut out = String::with_capacity(s.len() + 16);
    let mut i = 0;
    while i < b.len() {
        let c = b[i];
        if c.is_ascii_alphabetic() || c == b'_' {
            let st = i;
            while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'_') {
                i += 1;
            }
            let w = &s[st..i];
            match f(w) {
                Some(r) => out.push_str(&r),
                None => out.push_str(w),
            }
        } else if c.is_ascii_digit() {
            let st = i;
            while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'.' || b[i] == b'_') {
                i += 1;
            }
            out.push_str(&s[st..i]);
        } else {
            let ch = s[i..].chars().next().unwrap();
            out.push(ch);
            i += ch.len_utf8();
        }
    }
    out
}

fn rename(line: &str) -> String {
    map_idents(line, &|w| match w {
        "main" => Some("pe_main".into()),
        "gl_FragColor" => Some("pe_FragColor".into()),
        "sampler2DComparison" => Some("sampler2D".into()),
        w if RESERVED.contains(&w) => Some(format!("pe_{w}")),
        _ => None,
    })
}

fn parse_decl(line: &str, keyword: &str) -> Option<Decl> {
    let rest = line.trim_start().strip_prefix(keyword)?;
    if !rest.starts_with(char::is_whitespace) {
        return None;
    }
    let (code, comment) = match rest.find("//") {
        Some(i) => (&rest[..i], rest[i + 2..].trim()),
        None => (rest, ""),
    };
    let code = code.trim().trim_end_matches(';').trim();
    let code = code.replace(" [", "[");
    let toks: Vec<&str> = code
        .split_whitespace()
        .filter(|t| !matches!(*t, "highp" | "mediump" | "lowp" | "const" | "uniform"))
        .collect();
    if toks.len() < 2 {
        return None;
    }
    let ty = rename(toks[toks.len() - 2]);
    let raw = toks[toks.len() - 1];
    let (name, array) = match raw.find('[') {
        Some(i) => (&raw[..i], raw[i..].to_string()),
        None => (raw, String::new()),
    };
    Some(Decl {
        ty,
        name: name.to_string(),
        array,
        meta: serde_json::from_str(comment).unwrap_or(Value::Null),
    })
}

fn slot_of(name: &str) -> Option<usize> {
    name.strip_prefix("g_Texture")?.parse().ok()
}

fn location_slots(ty: &str) -> u32 {
    match ty {
        "mat2" => 2,
        "mat3" => 3,
        "mat4" => 4,
        _ => 1,
    }
}

fn lookup_ci<'v>(obj: &'v Value, key: &str) -> Option<&'v Value> {
    obj.as_object()?
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case(key))
        .map(|(_, v)| v)
}

impl<'a, 's> Gen<'a, 's> {
    pub fn new(tex: &'a mut Textures<'s>, cache: &Path, scene_w: f64, scene_h: f64, ambient: [f64; 3]) -> Self {
        Gen {
            tex,
            shader_dir: cache.join("shaders"),
            qsb: find_qsb(),
            scene_w,
            scene_h,
            ambient,
            body: String::new(),
            aux: String::new(),
            aux_ids: HashMap::new(),
            compiled: HashMap::new(),
            next: 0,
            animated: false,
            effects_ok: 0,
            failures: Vec::new(),
            parallax: None,
        }
    }

    fn id(&mut self, prefix: &str) -> String {
        self.next += 1;
        format!("{prefix}{}", self.next)
    }

    fn load_text(&self, path: &str, depth: u32, seen: &mut Vec<String>) -> Option<String> {
        let raw = self.tex.src.get(path)?;
        let text = String::from_utf8_lossy(&raw).replace("\r\n", "\n");
        let mut out = String::new();
        for line in text.lines() {
            let t = line.trim_start();
            if let Some(rest) = t.strip_prefix("#include") {
                let inc = rest.trim().trim_matches('"');
                if depth < 8 && !seen.iter().any(|s| s == inc) {
                    seen.push(inc.to_string());
                    if let Some(sub) = self.load_text(&format!("shaders/{inc}"), depth + 1, seen) {
                        out.push_str(&sub);
                    }
                }
                out.push('\n');
            } else {
                out.push_str(line);
                out.push('\n');
            }
        }
        Some(out)
    }

    /// Compiles one material pass. `explicit` marks texture slots the scene set on purpose,
    /// which enables the sampler's combo (e.g. MASK).
    fn compile(&mut self, shader: &str, combos_in: &[&Value], explicit: &[bool]) -> Result<Compiled, String> {
        let mut seen = Vec::new();
        let vsrc = self
            .load_text(&format!("shaders/{shader}.vert"), 0, &mut seen)
            .ok_or(format!("missing shaders/{shader}.vert"))?;
        let mut seen = Vec::new();
        let fsrc = self
            .load_text(&format!("shaders/{shader}.frag"), 0, &mut seen)
            .ok_or(format!("missing shaders/{shader}.frag"))?;

        let mut combos: BTreeMap<String, i64> = BTreeMap::new();
        let mut uniforms: Vec<Decl> = Vec::new();
        let mut samplers: Vec<Decl> = Vec::new();
        let mut varyings: Vec<Decl> = Vec::new();
        let mut attributes: Vec<Decl> = Vec::new();

        for (text, vertex) in [(&vsrc, true), (&fsrc, false)] {
            for line in text.lines() {
                let t = line.trim_start();
                if let Some(rest) = t.strip_prefix("// [COMBO]") {
                    if let Ok(j) = serde_json::from_str::<Value>(rest.trim()) {
                        if let Some(c) = j["combo"].as_str() {
                            combos.insert(c.to_string(), j["default"].as_i64().unwrap_or(0));
                        }
                    }
                } else if let Some(d) = parse_decl(line, "uniform") {
                    if d.ty.starts_with("sampler") {
                        if !samplers.iter().any(|s| s.name == d.name) {
                            if let Some(c) = d.meta["combo"].as_str() {
                                let on = slot_of(&d.name).map(|s| explicit.get(s).copied().unwrap_or(false));
                                combos.insert(c.to_string(), on.unwrap_or(false) as i64);
                            }
                            samplers.push(d);
                        }
                    } else if !uniforms.iter().any(|u| u.name == d.name) {
                        uniforms.push(d);
                    }
                } else if let Some(d) = parse_decl(line, "varying") {
                    if !varyings.iter().any(|v| v.name == d.name) {
                        varyings.push(d);
                    }
                } else if vertex {
                    if let Some(d) = parse_decl(line, "attribute") {
                        attributes.push(d);
                    }
                }
            }
        }
        for c in combos_in {
            if let Some(o) = c.as_object() {
                for (k, v) in o {
                    combos.insert(k.to_uppercase(), value_floats(v).first().copied().unwrap_or(0.0) as i64);
                }
            }
        }
        uniforms.sort_by(|a, b| a.name.cmp(&b.name));
        samplers.sort_by(|a, b| a.name.cmp(&b.name));

        let mut head = String::from("#version 440\n");
        head.push_str(PRELUDE);
        for (k, v) in &combos {
            let _ = writeln!(head, "#define {k} {v}");
        }
        head.push_str("layout(std140, binding = 0) uniform buf {\n    mat4 qt_Matrix;\n    float qt_Opacity;\n    vec2 pe_Size;\n");
        for u in &uniforms {
            let _ = writeln!(head, "    {} {}{};", u.ty, u.name, u.array);
        }
        head.push_str("};\n");
        for (i, s) in samplers.iter().enumerate() {
            let _ = writeln!(head, "layout(binding = {}) uniform sampler2D {};", i + 1, s.name);
        }

        let mut loc = 0;
        let mut vary_out = String::new();
        let mut vary_in = String::new();
        for v in &varyings {
            let _ = writeln!(vary_out, "layout(location = {loc}) out {} {}{};", v.ty, v.name, v.array);
            let _ = writeln!(vary_in, "layout(location = {loc}) in {} {}{};", v.ty, v.name, v.array);
            loc += location_slots(&v.ty);
        }

        let strip = |text: &str, vertex: bool| -> String {
            let mut out = String::new();
            for line in text.lines() {
                let t = line.trim_start();
                let drop = t.starts_with("uniform ")
                    || t.starts_with("varying ")
                    || t.starts_with("precision ")
                    || t.starts_with("#version")
                    || t.starts_with("#extension")
                    || (vertex && t.starts_with("attribute "));
                if !drop {
                    out.push_str(&rename(line));
                }
                out.push('\n');
            }
            out
        };

        let mut vert = head.clone();
        vert.push_str("layout(location = 0) in vec4 qt_Vertex;\nlayout(location = 1) in vec2 qt_MultiTexCoord0;\n");
        vert.push_str(&vary_out);
        for a in &attributes {
            let _ = writeln!(vert, "{} {};", a.ty, a.name);
        }
        vert.push_str(&strip(&vsrc, true));
        vert.push_str("void main() {\n    vec2 pe_uv = qt_MultiTexCoord0;\n    vec2 pe_pos = vec2(pe_uv.x * 2.0 - 1.0, 1.0 - pe_uv.y * 2.0);\n");
        for a in &attributes {
            let expr = match (a.name.as_str(), a.ty.as_str()) {
                ("a_Position", "vec2") => "pe_pos".to_string(),
                ("a_Position", "vec3") => "vec3(pe_pos, 0.0)".to_string(),
                ("a_Position", "vec4") => "vec4(pe_pos, 0.0, 1.0)".to_string(),
                ("a_TexCoord", "vec2") => "pe_uv".to_string(),
                ("a_TexCoord", "vec3") => "vec3(pe_uv, 0.0)".to_string(),
                ("a_TexCoord", "vec4") => "vec4(pe_uv, pe_uv)".to_string(),
                (_, ty) => format!("{ty}(0.0)"),
            };
            let _ = writeln!(vert, "    {} = {};", a.name, expr);
        }
        vert.push_str(
            "    pe_main();\n    float pe_w = gl_Position.w == 0.0 ? 1.0 : gl_Position.w;\n    vec2 pe_ndc = gl_Position.xy / pe_w;\n    gl_Position = qt_Matrix * vec4((pe_ndc.x * 0.5 + 0.5) * pe_Size.x, (0.5 - pe_ndc.y * 0.5) * pe_Size.y, 0.0, 1.0);\n}\n",
        );

        let mut frag = head;
        frag.push_str("layout(location = 0) out vec4 pe_FragColor;\n");
        frag.push_str(&vary_in);
        frag.push_str(&strip(&fsrc, false));
        frag.push_str("void main() {\n    pe_main();\n    pe_FragColor *= qt_Opacity;\n}\n");

        let mut h = DefaultHasher::new();
        vert.hash(&mut h);
        frag.hash(&mut h);
        let key = h.finish();
        let urls = match self.compiled.get(&key) {
            Some(r) => r.clone(),
            None => {
                let r = self.bake(key, &vert, &frag);
                self.compiled.insert(key, r.clone());
                r
            }
        };
        let (vert, frag) = urls.ok_or(format!("{shader}: shader compile failed"))?;
        let vertex_animated = vsrc.contains("g_Time");
        Ok(Compiled { vert, frag, uniforms, samplers, vertex_animated })
    }

    fn bake(&self, key: u64, vert: &str, frag: &str) -> Option<(String, String)> {
        let qsb = self.qsb.as_ref()?;
        let mut urls = Vec::new();
        for (ext, text) in [("vert", vert), ("frag", frag)] {
            let src = self.shader_dir.join(format!("{key:016x}.{ext}"));
            let out = self.shader_dir.join(format!("{key:016x}.{ext}.qsb"));
            fs::write(&src, text).ok()?;
            let res = Command::new(qsb)
                .args(["--glsl", "330,300 es,150", "-o"])
                .arg(&out)
                .arg(&src)
                .output()
                .ok()?;
            if !res.status.success() {
                eprintln!("qsb failed for {}:\n{}", src.display(), String::from_utf8_lossy(&res.stderr));
                return None;
            }
            urls.push(file_url(&out.to_string_lossy()));
        }
        Some((urls[0].clone(), urls[1].clone()))
    }

    fn aux_texture(&mut self, name: &str) -> Provider {
        let t = self.tex.get(name).unwrap_or_else(|| self.tex.white());
        if let Some(p) = self.aux_ids.get(&t.path) {
            return p.clone();
        }
        let img = self.id("aux_img");
        let id = self.id("aux");
        let _ = writeln!(
            self.aux,
            "    Image {{ id: {img}; source: \"{}\"; width: {}; height: {}; asynchronous: true; cache: false }}\n    \
             ShaderEffectSource {{ id: {id}; sourceItem: {img}; hideSource: true; visible: false; \
             wrapMode: ShaderEffectSource.Repeat; textureSize: Qt.size({}, {}) }}",
            file_url(&t.path), num(t.w), num(t.h), num(t.w), num(t.h)
        );
        let p = Provider { id, w: t.w, h: t.h };
        self.aux_ids.insert(t.path.clone(), p.clone());
        p
    }

    fn builtin(&mut self, d: &Decl, slots: &HashMap<usize, Provider>) -> Option<(String, String)> {
        let res = |n: usize| slots.get(&n).map(|p| (p.w, p.h)).unwrap_or((1.0, 1.0));
        if let Some(n) = d.name.strip_prefix("g_Texture").and_then(|r| r.strip_suffix("Resolution")).and_then(|n| n.parse().ok()) {
            let (w, h) = res(n);
            return literal(&d.ty, &[w, h, w, h]);
        }
        if let Some(n) = d.name.strip_prefix("g_Texture").and_then(|r| r.strip_suffix("Texel")).and_then(|n| n.parse().ok()) {
            let (w, h) = res(n);
            return literal(&d.ty, &[1.0 / w, 1.0 / h, 1.0 / w, 1.0 / h]);
        }
        let expr = match d.name.as_str() {
            "g_Time" => {
                self.animated = true;
                "root.time".to_string()
            }
            "g_Frametime" => "1 / root.fps".into(),
            "g_PointerPosition" | "g_PointerPositionLast" | "g_ParallaxPosition" => "root.pointer".into(),
            "g_PointerState" => "Qt.vector4d(root.pressed ? 1 : 0, 0, 0, 0)".into(),
            "g_Daytime" => "root.daytime".into(),
            "g_Screen" => return literal(&d.ty, &[self.scene_w, self.scene_h, self.scene_w / self.scene_h]),
            "g_LightAmbientColor" => return literal(&d.ty, &self.ambient),
            "g_TextureReductionScale" | "g_Alpha" | "g_UserAlpha" | "g_Brightness" => return literal(&d.ty, &[1.0]),
            "g_Color" => return literal(&d.ty, &[1.0, 1.0, 1.0, 1.0]),
            _ => return None,
        };
        let qml_ty = literal(&d.ty, &[0.0])?.0;
        Some((qml_ty, expr))
    }

    fn effect_passes(&mut self, effect: &Value, layer_fbo: (f64, f64), plan: &mut Vec<PassPlan>) -> Result<(), String> {
        let file = effect["file"].as_str().ok_or("effect without file")?;
        let def = self.tex.src.json(file).ok_or(format!("missing {file}"))?;
        let prefix = self.id("e");
        let mut fbos: HashMap<String, f64> = HashMap::new();
        for f in def["fbos"].as_array().into_iter().flatten() {
            if let Some(n) = f["name"].as_str() {
                fbos.insert(n.to_string(), f["scale"].as_f64().unwrap_or(1.0).max(1.0));
            }
        }
        let instance_passes = effect["passes"].as_array().cloned().unwrap_or_default();
        let mut material_index = 0;
        let mut out = Vec::new();

        for pass in def["passes"].as_array().into_iter().flatten() {
            if pass["command"].as_str() == Some("copy") {
                if let (Some(t), Some(s)) = (pass["target"].as_str(), pass["source"].as_str()) {
                    out.push(PassPlan::Copy { target: format!("{prefix}{t}"), source: if s == "previous" { s.into() } else { format!("{prefix}{s}") } });
                }
                continue;
            }
            let mat_path = pass["material"].as_str().ok_or("pass without material")?;
            let mat = self.tex.src.json(mat_path).ok_or(format!("missing {mat_path}"))?;
            let mpass = mat["passes"][0].clone();
            let inst = instance_passes.get(material_index).cloned().unwrap_or(Value::Null);
            material_index += 1;
            let shader = mpass["shader"].as_str().ok_or("material without shader")?.to_string();

            let mut binds: HashMap<usize, String> = HashMap::new();
            for b in pass["bind"].as_array().into_iter().flatten() {
                if let (Some(n), Some(i)) = (b["name"].as_str(), b["index"].as_u64()) {
                    binds.insert(i as usize, if n == "previous" { n.into() } else { format!("{prefix}{n}") });
                }
            }
            let tex_at = |v: &Value, i: usize| v["textures"].get(i).and_then(Value::as_str).map(str::to_string);
            let mut explicit = vec![false; 8];
            let mut named: HashMap<usize, String> = HashMap::new();
            for i in 0..8 {
                if binds.contains_key(&i) {
                    explicit[i] = true;
                } else if let Some(t) = tex_at(&inst, i).or_else(|| if i > 0 { tex_at(&mpass, i) } else { None }) {
                    if !t.is_empty() && !t.starts_with("_rt") {
                        explicit[i] = true;
                        named.insert(i, t);
                    }
                }
            }
            explicit[0] = true;

            let compiled = self.compile(&shader, &[&mpass["combos"], &inst["combos"]], &explicit)?;
            let target = pass["target"].as_str().map(|t| {
                let scale = fbos.get(t).copied().unwrap_or(1.0);
                (format!("{prefix}{t}"), (layer_fbo.0 / scale).max(1.0).round(), (layer_fbo.1 / scale).max(1.0).round())
            });
            out.push(PassPlan::Draw { compiled, binds, named, inst, mpass, target });
        }
        plan.extend(out);
        Ok(())
    }

    pub fn layer(&mut self, l: &LayerSpec) {
        let q = (MAX_FBO / l.w.max(l.h)).min(1.0);
        let fbo = ((l.w * q).round().max(1.0), (l.h * q).round().max(1.0));

        let mut plan = Vec::new();
        for e in &l.effects {
            if field(e, "visible").as_bool() == Some(false) {
                continue;
            }
            let mut passes = Vec::new();
            match self.effect_passes(e, fbo, &mut passes) {
                Ok(()) => {
                    self.effects_ok += 1;
                    plan.extend(passes);
                }
                Err(err) => self.failures.push(format!("{}: {err}", l.name)),
            }
        }

        let base = self.id("base");
        let mut s = String::new();
        let _ = writeln!(
            s,
            "    Item {{\n        x: {}; y: {}; width: {}; height: {}; rotation: {}; opacity: {}\n        \
             transform: [\n            Scale {{ origin.x: {}; origin.y: {}; xScale: {}; yScale: {} }},\n            \
             Translate {{ x: root.parallaxX * {}; y: root.parallaxY * {} }}\n        ]\n        \
             Image {{ id: {base}; anchors.fill: parent; source: \"{}\"; asynchronous: true; smooth: true; mipmap: true; cache: false }}",
            num(l.cx - l.w / 2.0), num(l.cy - l.h / 2.0), num(l.w), num(l.h), num(l.rot), num(l.alpha),
            num(l.w / 2.0), num(l.h / 2.0), num(l.sx), num(l.sy),
            num(l.parallax_depth.0 * self.scene_w), num(l.parallax_depth.1 * self.scene_w),
            file_url(&l.tex.path)
        );

        let draws = plan.iter().filter(|p| matches!(p, PassPlan::Draw { .. })).count();
        if draws > 0 {
            let src_id = self.id("src");
            let _ = writeln!(
                s,
                "        ShaderEffectSource {{ id: {src_id}; sourceItem: {base}; hideSource: true; visible: false; textureSize: Qt.size({}, {}) }}",
                num(fbo.0), num(fbo.1)
            );
            let mut previous = Provider { id: src_id, w: fbo.0, h: fbo.1 };
            let mut named: HashMap<String, Provider> = HashMap::new();
            let mut drawn = 0;

            for p in plan {
                match p {
                    PassPlan::Copy { target, source } => {
                        let from = if source == "previous" { Some(previous.clone()) } else { named.get(&source).cloned() };
                        if let Some(from) = from {
                            named.insert(target, from);
                        }
                    }
                    PassPlan::Draw { compiled, binds, named: tex_names, inst, mpass, target } => {
                        drawn += 1;
                        let last = drawn == draws;
                        let fx = self.id("fx");

                        let mut slots: HashMap<usize, Provider> = HashMap::new();
                        for smp in &compiled.samplers {
                            let Some(n) = slot_of(&smp.name) else { continue };
                            let prov = if let Some(b) = binds.get(&n) {
                                if b == "previous" { Some(previous.clone()) } else { named.get(b).cloned() }
                            } else if n == 0 {
                                Some(previous.clone())
                            } else if let Some(t) = tex_names.get(&n) {
                                Some(self.aux_texture(t))
                            } else {
                                smp.meta["default"].as_str().map(|d| self.aux_texture(d))
                            };
                            let prov = prov.unwrap_or_else(|| self.aux_texture("util/white"));
                            slots.insert(n, prov);
                        }

                        let mesh = if compiled.vertex_animated { "\n            mesh: GridMesh { resolution: Qt.size(32, 32) }" } else { "" };
                        let _ = writeln!(
                            s,
                            "        ShaderEffect {{\n            id: {fx}; anchors.fill: parent{mesh}\n            \
                             vertexShader: \"{}\"\n            fragmentShader: \"{}\"\n            \
                             property vector2d pe_Size: Qt.vector2d(width, height)\n            \
                             onStatusChanged: if (status === ShaderEffect.Error) console.warn(\"PaperEngine shader:\", log)",
                            compiled.vert, compiled.frag
                        );
                        for smp in &compiled.samplers {
                            if let Some(p) = slot_of(&smp.name).and_then(|n| slots.get(&n)) {
                                let _ = writeln!(s, "            property var {}: {}", smp.name, p.id);
                            }
                        }
                        for u in &compiled.uniforms {
                            if !u.array.is_empty() {
                                continue;
                            }
                            let value = if let Some(v) = self.builtin(u, &slots) {
                                Some(v)
                            } else if u.ty == "mat4" {
                                Some(("matrix4x4".to_string(), "Qt.matrix4x4()".to_string()))
                            } else {
                                let key = u.meta["material"].as_str().unwrap_or("");
                                let given = if key.is_empty() {
                                    None
                                } else {
                                    lookup_ci(&inst["constantshadervalues"], key)
                                        .or_else(|| lookup_ci(&mpass["constantshadervalues"], key))
                                };
                                let vals = given.map(value_floats).unwrap_or_else(|| value_floats(&u.meta["default"]));
                                if vals.is_empty() { None } else { literal(&u.ty, &vals) }
                            };
                            if let Some((ty, expr)) = value {
                                let _ = writeln!(s, "            property {ty} {}: {expr}", u.name);
                            }
                        }
                        s.push_str("        }\n");

                        if !last {
                            let (out_name, w, h) = match &target {
                                Some((n, w, h)) => (Some(n.clone()), *w, *h),
                                None => (None, fbo.0, fbo.1),
                            };
                            let sid = self.id("pass");
                            let _ = writeln!(
                                s,
                                "        ShaderEffectSource {{ id: {sid}; sourceItem: {fx}; hideSource: true; visible: false; textureSize: Qt.size({}, {}) }}",
                                num(w), num(h)
                            );
                            let prov = Provider { id: sid, w, h };
                            match out_name {
                                Some(n) => {
                                    named.insert(n, prov);
                                }
                                None => previous = prov,
                            }
                        }
                    }
                }
            }
        }
        s.push_str("    }\n");
        self.body.push_str(&s);
    }

    pub fn finish(self, clear: [f64; 3]) -> String {
        // Layers shift by their parallax depth times this displacement, which follows the
        // pointer's offset from the center and eases in like the scene's camera delay.
        let parallax = match &self.parallax {
            Some(p) => format!(
                "    property real parallaxX: (pointer.x - 0.5) * {k}\n    \
                 property real parallaxY: (pointer.y - 0.5) * {k}\n    \
                 Behavior on parallaxX {{ SmoothedAnimation {{ velocity: -1; duration: {ms} }} }}\n    \
                 Behavior on parallaxY {{ SmoothedAnimation {{ velocity: -1; duration: {ms} }} }}\n\n",
                k = num(p.amount * p.mouse_influence),
                ms = (30.0 / p.delay.clamp(0.02, 1.0)).round() as i64
            ),
            None => "    readonly property real parallaxX: 0\n    readonly property real parallaxY: 0\n\n".into(),
        };
        format!(
            "import QtQuick\n\n\
             Item {{\n    id: root\n    width: {}\n    height: {}\n\n    \
             property real time: 0\n    property real fps: 30\n    property bool running: false\n    \
             property vector2d pointer: Qt.vector2d(0.5, 0.5)\n    property bool pressed: false\n    \
             property real daytime: (new Date().getHours() * 60 + new Date().getMinutes()) / 1440\n\n{}    \
             Timer {{\n        interval: Math.round(1000 / root.fps)\n        repeat: true\n        running: root.running && {}\n        \
             onTriggered: root.time += interval / 1000\n    }}\n\n    \
             Rectangle {{ anchors.fill: parent; color: Qt.rgba({}, {}, {}, 1) }}\n\n{}\n{}}}\n",
            num(self.scene_w), num(self.scene_h), parallax, self.animated,
            num(clear[0]), num(clear[1]), num(clear[2]),
            self.aux, self.body
        )
    }
}

enum PassPlan {
    Copy {
        target: String,
        source: String,
    },
    Draw {
        compiled: Compiled,
        binds: HashMap<usize, String>,
        named: HashMap<usize, String>,
        inst: Value,
        mpass: Value,
        target: Option<(String, f64, f64)>,
    },
}
