# PaperEngine

PaperEngine plays wallpapers from your local Wallpaper Engine library on KDE Plasma 6. It scans your Steam libraries for downloaded Workshop items and local Wallpaper Engine projects.

Choose an image, video, scene, or web wallpaper in Plasma's desktop settings. Use **PaperEngine Playlists** in the application launcher to organize playlists, and the system tray to pause playback or adjust volume. Scene effects and web features may vary by wallpaper.

## Requirements

- KDE Plasma 6 with `kpackagetool6` and a systemd user session
- Rust and Cargo to build the helper and tray app
- Qt 6 with Qt Quick, Qt Multimedia, Qt WebEngine, Kirigami, and Plasma 5 Support. The playlist and volume windows use `/usr/lib/qt6/bin/qml`.
- `pactl` and `parec` for audio visualization, and Qt's `qsb` for compiling scene shaders

## Install or update

Run these commands from the project directory as your desktop user.

```bash
bash install.sh
systemctl --user restart plasma-plasmashell
```

The installer builds the Rust binaries, installs the wallpaper plugin and desktop tools for your account, and enables the control socket and tray service. The second command restarts the Plasma shell so it picks up the plugin.

Right-click the desktop, open **Configure Desktop and Wallpaper**, and set **Wallpaper type** to **PaperEngine**. Choose a wallpaper and click **Apply**.

## Playback controls

You can also control playback from a terminal.

```bash
~/.local/bin/paperengine-helper toggle
~/.local/bin/paperengine-helper status
```

If a wallpaper is missing, run `~/.local/bin/paperengine-helper index` to see what PaperEngine found. Steam Workshop wallpapers are stored under `steamapps/workshop/content/431960/` in each Steam library.
