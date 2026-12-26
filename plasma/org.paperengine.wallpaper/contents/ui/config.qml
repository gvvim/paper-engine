import QtQuick
import QtQuick.Controls as QQC2
import QtQuick.Layouts
import org.kde.kirigami as Kirigami
import org.kde.plasma.plasma5support as P5Support
import "properties.js" as Properties

ColumnLayout {
    id: page
    spacing: Kirigami.Units.smallSpacing

    property var configDialog
    property var wallpaperConfiguration

    property string cfg_WallpaperId
    property string cfg_WallpaperTitle
    property string cfg_WallpaperType
    property string cfg_WallpaperDir
    property string cfg_WallpaperFile
    property string cfg_WallpaperPreview
    property string cfg_Properties
    property string cfg_PropertyOverrides
    property string cfg_Playlist
    property var playlistNames: []
    property int cfg_PauseMode
    property string cfg_PauseProcesses
    property bool cfg_PauseOnSteamGame
    property int cfg_DeepPauseSeconds
    property int cfg_SceneMode
    property int cfg_SceneFps
    property int cfg_FillMode
    property bool cfg_TrueBlack
    property int cfg_TrueBlackLevel
    property int cfg_WebFps
    property bool cfg_Muted
    property int cfg_Volume
    property bool cfg_YieldAudio
    property string cfg_HelperPath

    property var items: []
    property string status: "Loading library..."

    function fileUrl(path) {
        if (!path)
            return "";
        return "file://" + path.split("/").map(encodeURIComponent).join("/");
    }

    function refresh() {
        status = "Loading library...";
        // Unique suffix: the executable engine does not rerun a repeated command.
        const n = Date.now();
        exec.connectSource(cfg_HelperPath + " index #" + n);
        exec.connectSource(cfg_HelperPath + " playlists #" + n);
    }

    function rebuild() {
        shown.clear();
        const q = search.text.toLowerCase();
        const t = typeFilter.currentValue;
        for (const it of items) {
            if (t !== "all" && it.type !== t)
                continue;
            if (q && !it.title.toLowerCase().includes(q))
                continue;
            shown.append({
                wid: it.id,
                title: it.title,
                type: it.type,
                dir: it.dir,
                file: it.file,
                preview: it.preview || "",
                props: JSON.stringify(it.properties || {})
            });
        }
    }

    function select(m) {
        cfg_WallpaperId = m.wid;
        cfg_WallpaperTitle = m.title;
        cfg_WallpaperType = m.type;
        cfg_WallpaperDir = m.dir;
        cfg_WallpaperFile = m.file;
        cfg_WallpaperPreview = m.preview;
        cfg_Properties = m.props;
        cfg_Playlist = "";
        if (m.type !== "web")
            tabs.currentIndex = 0;
    }

    P5Support.DataSource {
        id: exec
        engine: "executable"
        connectedSources: []
        onNewData: (source, data) => {
            disconnectSource(source);
            try {
                const v = JSON.parse(data["stdout"]);
                if (v.names) {
                    page.playlistNames = v.names;
                    return;
                }
                if (v.error) {
                    page.status = v.error;
                    return;
                }
                page.items = v.items;
                page.status = v.items.length + " wallpapers";
                page.rebuild();
            } catch (e) {
                page.status = "Could not run the helper (" + source + "). Is it installed? " + (data["stderr"] || "");
            }
        }
    }

    Kirigami.FormLayout {
        Layout.fillWidth: true

        QQC2.ComboBox {
            Kirigami.FormData.label: "Playlist:"
            model: ["(none, use the wallpaper picked below)"].concat(page.playlistNames)
            currentIndex: Math.max(0, page.playlistNames.indexOf(page.cfg_Playlist) + 1)
            onActivated: page.cfg_Playlist = currentIndex > 0 ? page.playlistNames[currentIndex - 1] : ""
        }
        QQC2.ComboBox {
            Kirigami.FormData.label: "Pause when:"
            model: ["A window is maximized or fullscreen on this screen",
                    "A window is maximized or fullscreen on any screen",
                    "Never (only process rules below)"]
            currentIndex: page.cfg_PauseMode
            onActivated: page.cfg_PauseMode = currentIndex
        }
        QQC2.CheckBox {
            text: "Pause while a Steam game is running"
            checked: page.cfg_PauseOnSteamGame
            onToggled: page.cfg_PauseOnSteamGame = checked
        }
        QQC2.TextField {
            Kirigami.FormData.label: "Pause while running:"
            placeholderText: "godot*--remote-debug, blender"
            text: page.cfg_PauseProcesses
            onTextEdited: page.cfg_PauseProcesses = text
            Layout.fillWidth: true
        }
        RowLayout {
            Kirigami.FormData.label: "Free GPU memory after:"
            QQC2.SpinBox {
                from: 0
                to: 3600
                value: page.cfg_DeepPauseSeconds
                onValueModified: page.cfg_DeepPauseSeconds = value
            }
            QQC2.Label { text: "seconds paused (immediately while a game or listed process runs)" }
        }
        QQC2.ComboBox {
            Kirigami.FormData.label: "Scaling:"
            model: ["Fill (crop)", "Fit", "Stretch"]
            currentIndex: page.cfg_FillMode
            onActivated: page.cfg_FillMode = currentIndex
        }
        RowLayout {
            Kirigami.FormData.label: "OLED:"
            QQC2.CheckBox {
                text: "Make dark backgrounds true black"
                checked: page.cfg_TrueBlack
                onToggled: page.cfg_TrueBlack = checked
            }
            QQC2.Slider {
                enabled: page.cfg_TrueBlack
                from: 2
                to: 30
                stepSize: 1
                value: page.cfg_TrueBlackLevel
                onMoved: page.cfg_TrueBlackLevel = value
            }
            QQC2.Label { text: "up to " + page.cfg_TrueBlackLevel + "% brightness" }
        }
        QQC2.ComboBox {
            Kirigami.FormData.label: "Scenes:"
            model: ["Animated effects", "Static (effects frozen)", "Animated preview image"]
            currentIndex: page.cfg_SceneMode
            onActivated: page.cfg_SceneMode = currentIndex
        }
        QQC2.SpinBox {
            Kirigami.FormData.label: "Scene FPS:"
            from: 1
            to: 240
            value: page.cfg_SceneFps
            onValueModified: page.cfg_SceneFps = value
        }
        QQC2.SpinBox {
            Kirigami.FormData.label: "Web wallpaper FPS:"
            from: 1
            to: 240
            value: page.cfg_WebFps
            onValueModified: page.cfg_WebFps = value
        }
        RowLayout {
            Kirigami.FormData.label: "Audio:"
            QQC2.CheckBox {
                text: "Mute"
                checked: page.cfg_Muted
                onToggled: page.cfg_Muted = checked
            }
            QQC2.Slider {
                enabled: !page.cfg_Muted
                from: 0
                to: 100
                value: page.cfg_Volume
                onMoved: page.cfg_Volume = value
            }
        }
        QQC2.CheckBox {
            text: "Mute while other apps play sound"
            enabled: !page.cfg_Muted
            checked: page.cfg_YieldAudio
            onToggled: page.cfg_YieldAudio = checked
        }
        QQC2.TextField {
            Kirigami.FormData.label: "Helper:"
            text: page.cfg_HelperPath
            onTextEdited: page.cfg_HelperPath = text
            Layout.fillWidth: true
        }
    }

    QQC2.TabBar {
        id: tabs
        Layout.fillWidth: true
        QQC2.TabButton { text: "Wallpapers" }
        QQC2.TabButton {
            text: "Options for this wallpaper"
            enabled: page.cfg_WallpaperType === "web"
        }
    }

    WebOptions {
        visible: tabs.currentIndex === 1
        Layout.fillWidth: true
        helperPath: page.cfg_HelperPath
        wallpaperKey: Properties.wallpaperKey(page.cfg_WallpaperId)
        wallpaperDir: page.cfg_WallpaperType === "web" ? page.cfg_WallpaperDir : ""
        baseJson: page.cfg_Properties
        overridesJson: page.cfg_PropertyOverrides
        onEdited: json => page.cfg_PropertyOverrides = json
    }

    RowLayout {
        visible: tabs.currentIndex === 0
        Layout.fillWidth: true
        QQC2.TextField {
            id: search
            Layout.fillWidth: true
            placeholderText: "Search"
            onTextChanged: page.rebuild()
        }
        QQC2.ComboBox {
            id: typeFilter
            textRole: "text"
            valueRole: "value"
            model: [
                { text: "All types", value: "all" },
                { text: "Video", value: "video" },
                { text: "Scene", value: "scene" },
                { text: "Web", value: "web" }
            ]
            onActivated: page.rebuild()
        }
        QQC2.Button {
            icon.name: "view-refresh"
            text: "Rescan"
            onClicked: page.refresh()
        }
    }

    QQC2.Label {
        text: (page.cfg_Playlist ? "Playlist: " + page.cfg_Playlist + "   "
               : page.cfg_WallpaperTitle ? "Current: " + page.cfg_WallpaperTitle + "   " : "") + page.status
        opacity: 0.7
        elide: Text.ElideRight
        Layout.fillWidth: true
    }

    ListModel { id: shown }

    QQC2.ScrollView {
        Layout.fillWidth: true
        Layout.fillHeight: true
        visible: tabs.currentIndex === 0
        // Without a fixed size the grid grows to its full content height inside the
        // dialog's own scroll area, which leaves nothing to scroll here.
        Layout.minimumHeight: Kirigami.Units.gridUnit * 24
        Layout.preferredHeight: Kirigami.Units.gridUnit * 24

        GridView {
            id: grid
            clip: true
            model: shown
            cellWidth: Kirigami.Units.gridUnit * 11
            cellHeight: Kirigami.Units.gridUnit * 8

            delegate: QQC2.ItemDelegate {
                required property var model
                width: grid.cellWidth
                height: grid.cellHeight
                highlighted: model.wid === page.cfg_WallpaperId
                onClicked: page.select(model)

                contentItem: ColumnLayout {
                    spacing: 2
                    Image {
                        Layout.fillWidth: true
                        Layout.fillHeight: true
                        source: page.fileUrl(model.preview)
                        sourceSize.width: 256
                        fillMode: Image.PreserveAspectCrop
                        asynchronous: true
                        clip: true
                    }
                    QQC2.Label {
                        text: model.title
                        elide: Text.ElideRight
                        horizontalAlignment: Text.AlignHCenter
                        Layout.fillWidth: true
                    }
                    QQC2.Label {
                        text: model.type
                        opacity: 0.6
                        font.pointSize: Kirigami.Theme.smallFont.pointSize
                        horizontalAlignment: Text.AlignHCenter
                        Layout.fillWidth: true
                    }
                }
            }
        }
    }

    Component.onCompleted: refresh()
}
