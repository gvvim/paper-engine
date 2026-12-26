// Tray icon for PaperEngine. Holds no wallpaper state of its own: every action runs
// paperengine-helper, and the menu refreshes from it each time it opens.

use ksni::blocking::TrayMethods;
use serde_json::Value;
use std::path::PathBuf;
use std::process::Command;

fn helper() -> PathBuf {
    let sibling = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.join("paperengine-helper")));
    match sibling {
        Some(p) if p.is_file() => p,
        _ => PathBuf::from(std::env::var("HOME").unwrap_or_default()).join(".local/bin/paperengine-helper"),
    }
}

fn run(args: &[&str]) -> Result<Value, String> {
    let out = Command::new(helper()).args(args).output().map_err(|e| e.to_string())?;
    let v: Value = serde_json::from_slice(&out.stdout).map_err(|_| "helper output unreadable".to_string())?;
    match v["error"].as_str() {
        Some(e) => Err(e.to_string()),
        None => Ok(v),
    }
}

struct Screen {
    output: String,
    label: String,
    playlist: String,
}

#[derive(Default)]
struct PeTray {
    active: bool,
    paused: bool,
    muted: bool,
    volume: i64,
    playlists: Vec<String>,
    screens: Vec<Screen>,
    error: Option<String>,
}

impl PeTray {
    fn refresh(&mut self) {
        self.error = None;
        match run(&["status"]) {
            Ok(s) => {
                self.active = s["active"].as_bool().unwrap_or(true);
                self.paused = s["paused"].as_bool().unwrap_or(false);
                self.muted = s["muted"].as_bool().unwrap_or(true);
                self.volume = s["volume"].as_i64().unwrap_or(50);
                let labels = run(&["outputs"]).unwrap_or(Value::Null);
                self.screens = s["screens"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|sc| {
                        let output = sc["output"].as_str()?.to_string();
                        if output.is_empty() {
                            return None;
                        }
                        let alias = labels
                            .as_array()
                            .and_then(|a| a.iter().find(|o| o["name"].as_str() == Some(&output)))
                            .and_then(|o| o["alias"].as_str())
                            .unwrap_or("");
                        let label = if alias.is_empty() { output.clone() } else { format!("{alias} ({output})") };
                        Some(Screen { output, label, playlist: sc["playlist"].as_str().unwrap_or("").to_string() })
                    })
                    .collect();
                self.screens.dedup_by(|a, b| a.output == b.output);
            }
            Err(e) => self.error = Some(e),
        }
        if let Ok(p) = run(&["playlists"]) {
            self.playlists = p["names"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|n| n.as_str().map(str::to_string))
                .collect();
        }
    }

    fn command(&mut self, cmd: &str) {
        if let Err(e) = run(&[cmd]) {
            self.error = Some(e);
        }
        self.refresh();
    }

    fn toggle(&mut self) {
        if !self.active {
            return;
        }
        let target = !self.paused;
        match run(&[if target { "stop" } else { "start" }]) {
            Ok(_) => self.paused = target,
            Err(e) => self.error = Some(e),
        }
    }
}

impl ksni::Tray for PeTray {
    fn id(&self) -> String {
        "paperengine".into()
    }

    fn title(&self) -> String {
        "PaperEngine".into()
    }

    fn icon_name(&self) -> String {
        if self.active && !self.paused { "paperengine-active" } else { "paperengine-paused" }.into()
    }

    fn tool_tip(&self) -> ksni::ToolTip {
        ksni::ToolTip {
            title: "PaperEngine".into(),
            description: match (&self.error, self.active, self.paused) {
                (Some(e), _, _) => e.clone(),
                (None, false, _) => "PaperEngine is off".into(),
                (None, true, true) => "Wallpapers paused".into(),
                (None, true, false) => "Wallpapers playing".into(),
            },
            ..Default::default()
        }
    }

    fn activate(&mut self, _x: i32, _y: i32) {
        self.toggle();
    }

    fn menu_about_to_show(&mut self) {
        self.refresh();
    }

    fn menu(&self) -> Vec<ksni::MenuItem<Self>> {
        use ksni::menu::*;
        let mut items: Vec<ksni::MenuItem<Self>> = Vec::new();
        if let Some(e) = &self.error {
            items.push(StandardItem { label: e.clone(), enabled: false, icon_name: "dialog-warning".into(), ..Default::default() }.into());
            items.push(MenuItem::Separator);
        }
        if !self.active {
            items.push(
                StandardItem {
                    label: "Restore PaperEngine on all screens".into(),
                    icon_name: "paperengine-active".into(),
                    activate: Box::new(|t: &mut Self| t.command("restore")),
                    ..Default::default()
                }
                .into(),
            );
            items.push(MenuItem::Separator);
            items.push(edit_item());
            items.push(hide_item());
            return items;
        }
        items.push(
            StandardItem {
                label: if self.paused { "Resume wallpapers" } else { "Pause wallpapers" }.into(),
                icon_name: if self.paused { "media-playback-start" } else { "media-playback-pause" }.into(),
                activate: Box::new(|t: &mut Self| t.toggle()),
                ..Default::default()
            }
            .into(),
        );
        items.push(
            StandardItem {
                label: "Next wallpaper".into(),
                icon_name: "media-skip-forward".into(),
                activate: Box::new(|t: &mut Self| {
                    if let Err(e) = run(&["next"]) {
                        t.error = Some(e);
                    }
                }),
                ..Default::default()
            }
            .into(),
        );
        items.push(
            CheckmarkItem {
                label: "Mute".into(),
                checked: self.muted,
                activate: Box::new(|t: &mut Self| {
                    let cmd = if t.muted { "unmute" } else { "mute" };
                    t.command(cmd);
                }),
                ..Default::default()
            }
            .into(),
        );
        items.push(
            StandardItem {
                label: format!("Volume: {}%…", self.volume),
                icon_name: if self.muted { "audio-volume-muted" } else { "audio-volume-medium" }.into(),
                activate: Box::new(|t: &mut Self| t.command("volume-window")),
                ..Default::default()
            }
            .into(),
        );
        items.push(MenuItem::Separator);

        for sc in &self.screens {
            let mut options = vec![RadioItem { label: "No playlist".into(), ..Default::default() }];
            options.extend(self.playlists.iter().map(|p| RadioItem { label: p.clone(), ..Default::default() }));
            let selected = self.playlists.iter().position(|p| *p == sc.playlist).map(|i| i + 1).unwrap_or(0);
            let output = sc.output.clone();
            let names = self.playlists.clone();
            items.push(
                SubMenu {
                    label: format!("Playlist on {}", sc.label),
                    submenu: vec![RadioGroup {
                        selected,
                        select: Box::new(move |t: &mut Self, i| {
                            let name = if i == 0 { String::new() } else { names.get(i - 1).cloned().unwrap_or_default() };
                            if let Err(e) = run(&["activate", &name, &output]) {
                                t.error = Some(e);
                            }
                        }),
                        options,
                    }
                    .into()],
                    ..Default::default()
                }
                .into(),
            );
        }

        items.push(MenuItem::Separator);
        items.push(
            StandardItem {
                label: "Black background on all screens".into(),
                icon_name: "color-fill".into(),
                activate: Box::new(|t: &mut Self| t.command("black")),
                ..Default::default()
            }
            .into(),
        );
        items.push(edit_item());
        items.push(hide_item());
        items
    }
}

fn edit_item() -> ksni::MenuItem<PeTray> {
    ksni::menu::StandardItem {
        label: "Edit playlists…".into(),
        icon_name: "view-media-playlist".into(),
        activate: Box::new(|t: &mut PeTray| {
            if let Err(e) = run(&["edit"]) {
                t.error = Some(e);
            }
        }),
        ..Default::default()
    }
    .into()
}

fn hide_item() -> ksni::MenuItem<PeTray> {
    ksni::menu::StandardItem {
        label: "Hide tray icon".into(),
        icon_name: "application-exit".into(),
        activate: Box::new(|_| std::process::exit(0)),
        ..Default::default()
    }
    .into()
}

fn main() {
    // Register first: asking plasmashell for status while it is still starting can block,
    // and the icon would miss the tray host's startup scan.
    let handle = match PeTray::default().spawn() {
        Ok(h) => h,
        Err(e) => {
            eprintln!("cannot register the tray icon: {e}");
            std::process::exit(1);
        }
    };
    std::thread::sleep(std::time::Duration::from_secs(3));
    handle.update(|t: &mut PeTray| t.refresh());
    loop {
        std::thread::park();
    }
}
