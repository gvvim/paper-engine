import QtQuick
import QtQuick.Controls as QQC2
import QtQuick.Layouts
import org.kde.kirigami as Kirigami
import org.kde.plasma.plasma5support as P5Support

QQC2.ApplicationWindow {
    id: win
    title: "PaperEngine Playlists" + (dirty ? " *" : "")
    width: 1200
    height: 800
    visible: true

    readonly property string helper: "$HOME/.local/bin/paperengine-helper"
    property var playlists: []
    property var library: []
    property int selected: -1
    property bool dirty: false
    property string status: "Loading..."
    readonly property var current: selected >= 0 && selected < playlists.length ? playlists[selected] : null

    function fileUrl(path) {
        return path ? "file://" + path.split("/").map(encodeURIComponent).join("/") : "";
    }

    function shellQuote(s) {
        return "'" + String(s).replace(/'/g, "'\\''") + "'";
    }

    property var pending: ({})
    property int commandSeq: 0

    // The executable engine does not rerun a repeated command, so each call is made unique.
    function run(args, callback) {
        const cmd = helper + " " + args.map(shellQuote).join(" ") + " #" + (++commandSeq);
        pending[cmd] = callback;
        exec.connectSource(cmd);
    }

    P5Support.DataSource {
        id: exec
        engine: "executable"
        connectedSources: []
        onNewData: (source, data) => {
            const cb = win.pending[source];
            delete win.pending[source];
            disconnectSource(source);
            let v = null;
            try {
                v = JSON.parse(data["stdout"]);
            } catch (e) {
                win.status = "Helper failed: " + (data["stderr"] || data["stdout"] || "no output");
                return;
            }
            if (v.error) {
                win.status = v.error;
                return;
            }
            if (cb)
                cb(v);
        }
    }

    // A WE item is identified by its project folder, a loose image by its own path.
    function keyOfPlaylistItem(it) {
        if (it.type === "image")
            return it.path;
        const p = it.path;
        const last = p.substring(p.lastIndexOf("/") + 1);
        return last.indexOf(".") >= 0 ? p.substring(0, p.lastIndexOf("/")) : p;
    }

    function keyOfLibraryItem(it) {
        return it.dir;
    }

    function memberKeys() {
        const keys = {};
        if (current)
            for (const it of current.items)
                keys[keyOfPlaylistItem(it)] = true;
        return keys;
    }

    function touch() {
        playlists = playlists.slice();
        dirty = true;
        rebuild();
    }

    function load() {
        run(["playlists-json"], v => {
            playlists = v.playlists || [];
            if (selected >= playlists.length || selected < 0)
                selected = playlists.length ? 0 : -1;
            dirty = false;
            run(["index"], lib => {
                library = lib.items || [];
                status = playlists.length + " playlists, " + library.length + " wallpapers";
                rebuild();
            });
        });
    }

    function save() {
        run(["playlist-save", JSON.stringify({ playlists: playlists })], () => {
            dirty = false;
            status = "Saved. Running playlists were reloaded.";
        });
    }

    function newPlaylist() {
        let id = 1;
        for (const p of playlists)
            id = Math.max(id, p.id + 1);
        let name = "New playlist";
        let n = 2;
        while (playlists.some(p => p.name === name))
            name = "New playlist " + n++;
        playlists.push({ id: id, name: name, mode: "random", interval_secs: 900, items: [] });
        selected = playlists.length - 1;
        touch();
        nameField.forceActiveFocus();
        nameField.selectAll();
    }

    function deletePlaylist() {
        if (!current)
            return;
        playlists.splice(selected, 1);
        selected = Math.min(selected, playlists.length - 1);
        touch();
    }

    function toggleItem(m) {
        if (!current)
            return;
        const idx = current.items.findIndex(it => keyOfPlaylistItem(it) === m.key);
        if (idx >= 0)
            current.items.splice(idx, 1);
        else
            current.items.push({ path: m.path, type: m.type, title: m.title });
        touch();
    }

    ListModel { id: shown }

    function rebuild() {
        const keep = grid.contentY;
        shown.clear();
        const keys = memberKeys();
        const q = search.text.toLowerCase();
        const t = typeFilter.currentValue;
        const seen = {};
        const add = (key, title, type, path, preview) => {
            seen[key] = true;
            if (onlyMembers.checked && !keys[key])
                return;
            if (t !== "all" && type !== t)
                return;
            if (q && !title.toLowerCase().includes(q))
                return;
            shown.append({ key: key, title: title, type: type, path: path, preview: preview || "", member: !!keys[key] });
        };
        for (const it of library)
            add(keyOfLibraryItem(it), it.title, it.type, it.dir + "/" + it.file, it.preview);
        // Entries that are not in the Wallpaper Engine library, such as loose images.
        if (current)
            for (const it of current.items) {
                const k = keyOfPlaylistItem(it);
                if (!seen[k])
                    add(k, it.title || k.substring(k.lastIndexOf("/") + 1), it.type, it.path, it.type === "image" ? it.path : "");
            }
        grid.contentY = keep;
    }

    RowLayout {
        anchors.fill: parent
        anchors.margins: Kirigami.Units.largeSpacing
        spacing: Kirigami.Units.largeSpacing

        ColumnLayout {
            Layout.preferredWidth: Kirigami.Units.gridUnit * 16
            Layout.fillHeight: true

            Kirigami.Heading { text: "Playlists"; level: 3 }

            QQC2.ScrollView {
                Layout.fillWidth: true
                Layout.fillHeight: true
                ListView {
                    id: list
                    clip: true
                    model: win.playlists
                    currentIndex: win.selected
                    delegate: QQC2.ItemDelegate {
                        required property var modelData
                        required property int index
                        width: ListView.view.width
                        highlighted: index === win.selected
                        text: modelData.name + "  (" + modelData.items.length + ")"
                        onClicked: {
                            win.selected = index;
                            win.rebuild();
                        }
                    }
                }
            }

            RowLayout {
                QQC2.Button { text: "New"; icon.name: "list-add"; onClicked: win.newPlaylist() }
                QQC2.Button { text: "Delete"; icon.name: "list-remove"; enabled: win.current !== null; onClicked: win.deletePlaylist() }
            }

            Kirigami.FormLayout {
                Layout.fillWidth: true
                enabled: win.current !== null

                QQC2.TextField {
                    id: nameField
                    Kirigami.FormData.label: "Name:"
                    text: win.current ? win.current.name : ""
                    onTextEdited: {
                        if (win.current && text.trim()) {
                            win.current.name = text.trim();
                            win.touch();
                        }
                    }
                }
                QQC2.ComboBox {
                    Kirigami.FormData.label: "Order:"
                    model: ["random", "sequential"]
                    currentIndex: win.current && win.current.mode === "sequential" ? 1 : 0
                    onActivated: {
                        win.current.mode = currentText;
                        win.touch();
                    }
                }
                RowLayout {
                    Kirigami.FormData.label: "Change every:"
                    QQC2.SpinBox {
                        from: 0
                        to: 86400
                        stepSize: 30
                        editable: true
                        value: win.current ? win.current.interval_secs : 0
                        onValueModified: {
                            win.current.interval_secs = value;
                            win.touch();
                        }
                    }
                    QQC2.Label { text: "seconds (0 = never)" }
                }
            }

            RowLayout {
                QQC2.Button {
                    text: "Save"
                    icon.name: "document-save"
                    enabled: win.dirty
                    highlighted: win.dirty
                    onClicked: win.save()
                }
                QQC2.Button {
                    text: "Revert"
                    icon.name: "document-revert"
                    enabled: win.dirty
                    onClicked: win.load()
                }
            }
        }

        ColumnLayout {
            Layout.fillWidth: true
            Layout.fillHeight: true

            RowLayout {
                Layout.fillWidth: true
                QQC2.TextField {
                    id: search
                    Layout.fillWidth: true
                    placeholderText: "Search wallpapers"
                    onTextChanged: win.rebuild()
                }
                QQC2.ComboBox {
                    id: typeFilter
                    textRole: "text"
                    valueRole: "value"
                    model: [
                        { text: "All types", value: "all" },
                        { text: "Video", value: "video" },
                        { text: "Scene", value: "scene" },
                        { text: "Web", value: "web" },
                        { text: "Image", value: "image" }
                    ]
                    onActivated: win.rebuild()
                }
                QQC2.CheckBox {
                    id: onlyMembers
                    text: "Only in this playlist"
                    onToggled: win.rebuild()
                }
            }

            QQC2.Label {
                text: win.current ? "Click a wallpaper to add it to or remove it from \"" + win.current.name + "\"." : "Create or pick a playlist on the left."
                opacity: 0.7
            }

            QQC2.ScrollView {
                Layout.fillWidth: true
                Layout.fillHeight: true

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
                        highlighted: model.member
                        enabled: win.current !== null
                        onClicked: win.toggleItem(model)

                        contentItem: ColumnLayout {
                            spacing: 2
                            Item {
                                Layout.fillWidth: true
                                Layout.fillHeight: true
                                Image {
                                    anchors.fill: parent
                                    source: win.fileUrl(model.preview)
                                    sourceSize.width: 256
                                    fillMode: Image.PreserveAspectCrop
                                    asynchronous: true
                                    clip: true
                                    opacity: model.member ? 1 : 0.55
                                }
                                Kirigami.Icon {
                                    visible: model.member
                                    source: "checkbox-checked-symbolic"
                                    anchors.top: parent.top
                                    anchors.right: parent.right
                                    width: Kirigami.Units.iconSizes.medium
                                    height: width
                                }
                            }
                            QQC2.Label {
                                text: model.title
                                elide: Text.ElideRight
                                horizontalAlignment: Text.AlignHCenter
                                Layout.fillWidth: true
                                font.bold: model.member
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

            QQC2.Label {
                text: win.status
                opacity: 0.7
                elide: Text.ElideRight
                Layout.fillWidth: true
            }
        }
    }

    onClosing: close => {
        if (dirty) {
            close.accepted = false;
            confirm.open();
        }
    }

    QQC2.Dialog {
        id: confirm
        anchors.centerIn: parent
        modal: true
        title: "Unsaved changes"
        standardButtons: QQC2.Dialog.Save | QQC2.Dialog.Discard | QQC2.Dialog.Cancel
        QQC2.Label { text: "Save your playlist changes before closing?" }
        onAccepted: {
            win.run(["playlist-save", JSON.stringify({ playlists: win.playlists })], () => Qt.quit());
        }
        onDiscarded: Qt.quit()
    }

    Component.onCompleted: load()
}
