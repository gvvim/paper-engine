#!/usr/bin/env bash
# Builds the helper into ~/.local/bin and installs/updates the Plasma wallpaper plugin.
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"

cargo build --release --manifest-path "$here/helper/Cargo.toml"
install -Dm755 "$here/helper/target/release/paperengine-helper" "$HOME/.local/bin/paperengine-helper"
install -Dm755 "$here/helper/target/release/paperengine-tray" "$HOME/.local/bin/paperengine-tray"
install -Dm644 "$here/editor/PlaylistEditor.qml" "$HOME/.local/share/paperengine/PlaylistEditor.qml"
install -Dm644 "$here/editor/VolumeWindow.qml" "$HOME/.local/share/paperengine/VolumeWindow.qml"
for icon in paperengine-active paperengine-paused; do
    install -Dm644 "$here/icons/$icon.svg" "$HOME/.local/share/icons/hicolor/scalable/apps/$icon.svg"
done
install -Dm644 "$here/desktop/paperengine-playlists.desktop" "$HOME/.local/share/applications/paperengine-playlists.desktop"

pkg="$here/plasma/org.paperengine.wallpaper"
if kpackagetool6 -t Plasma/Wallpaper -s org.paperengine.wallpaper >/dev/null 2>&1; then
    kpackagetool6 -t Plasma/Wallpaper -u "$pkg"
else
    kpackagetool6 -t Plasma/Wallpaper -i "$pkg"
fi

units="$HOME/.config/systemd/user"
mkdir -p "$units"
install -m644 "$here/systemd/paperengine-control.socket" "$here/systemd/paperengine-control.service" \
    "$here/systemd/paperengine-tray.service" "$units/"
systemctl --user daemon-reload
systemctl --user enable --now paperengine-control.socket
systemctl --user try-restart paperengine-control.service
systemctl --user enable paperengine-tray.service
systemctl --user restart paperengine-tray.service

echo
echo "Installed. Reload Plasma to pick up changes:"
echo "  systemctl --user restart plasma-plasmashell"
echo "Then: right-click desktop > Configure Desktop and Wallpaper > Wallpaper type: PaperEngine"
