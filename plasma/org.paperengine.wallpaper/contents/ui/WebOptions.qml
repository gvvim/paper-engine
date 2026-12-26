import QtQuick
import QtQuick.Controls as QQC2
import QtQuick.Dialogs
import QtQuick.Layouts
import org.kde.kirigami as Kirigami
import org.kde.kquickcontrols as KQuickControls
import org.kde.plasma.plasma5support as P5Support
import "properties.js" as Properties

ColumnLayout {
    id: options

    property string helperPath
    property string wallpaperKey
    property string wallpaperDir
    property string baseJson
    property string overridesJson
    signal edited(string json)

    property var definitions: ({})
    property var fields: []
    property string status: ""

    readonly property var overrides: Properties.parse(overridesJson)[wallpaperKey] || {}
    readonly property var values: Properties.mergedValues(definitions, Properties.parse(baseJson), overrides)

    function store(changes) {
        const all = Properties.parse(overridesJson);
        if (changes)
            all[wallpaperKey] = Object.assign({}, overrides, changes);
        else
            delete all[wallpaperKey];
        edited(JSON.stringify(all));
    }

    function set(key, value) {
        store({ [key]: value });
    }

    function toColor(text) {
        const c = String(text || "0 0 0").split(" ").map(Number);
        return Qt.rgba(c[0] || 0, c[1] || 0, c[2] || 0, 1);
    }

    function load() {
        fields = [];
        definitions = {};
        if (!wallpaperDir)
            return;
        status = "Loading options...";
        const dir = "'" + wallpaperDir.replace(/'/g, "'\\''") + "'";
        exec.connectSource(helperPath + " properties " + dir + " #" + Date.now());
    }

    onWallpaperDirChanged: load()

    P5Support.DataSource {
        id: exec
        engine: "executable"
        onNewData: (source, data) => {
            disconnectSource(source);
            const v = Properties.parse(data["stdout"]);
            options.definitions = v.definitions || {};
            options.fields = v.fields || [];
            options.status = v.error || (options.fields.length ? "" : "This wallpaper has no options.");
        }
    }

    RowLayout {
        Layout.fillWidth: true
        QQC2.Label {
            Layout.fillWidth: true
            text: options.status || "Saved for this wallpaper on this screen, also when a playlist shows it."
            opacity: 0.7
            wrapMode: Text.Wrap
        }
        QQC2.Button {
            icon.name: "edit-undo"
            text: "Reset to defaults"
            enabled: Object.keys(options.overrides).length > 0
            onClicked: options.store(null)
        }
    }

    Repeater {
        model: options.fields

        delegate: RowLayout {
            id: row
            required property var modelData
            readonly property string key: modelData.key
            readonly property var value: options.values[key]
            readonly property bool isHeading: modelData.type === "text"

            Layout.fillWidth: true
            visible: Properties.visible(modelData.condition, options.values)

            QQC2.Label {
                text: row.modelData.label
                font.bold: row.isHeading
                wrapMode: Text.Wrap
                horizontalAlignment: row.isHeading ? Text.AlignLeft : Text.AlignRight
                Layout.fillWidth: row.isHeading
                Layout.topMargin: row.isHeading ? Kirigami.Units.largeSpacing : 0
                Layout.preferredWidth: row.isHeading ? -1 : options.width * 0.4
            }
            Loader {
                Layout.fillWidth: true
                active: !row.isHeading
                visible: active
                sourceComponent: ({
                    bool: boolEditor, slider: sliderEditor, color: colorEditor,
                    combo: comboEditor, file: pathEditor, directory: pathEditor
                })[row.modelData.type] || textEditor
            }

            Component {
                id: boolEditor
                RowLayout {
                    QQC2.CheckBox {
                        checked: row.value === true
                        onToggled: options.set(row.key, checked)
                    }
                }
            }
            Component {
                id: sliderEditor
                RowLayout {
                    readonly property int decimals: row.modelData.fraction ? row.modelData.precision : 0
                    QQC2.Slider {
                        id: slider
                        Layout.fillWidth: true
                        from: row.modelData.min
                        to: row.modelData.max
                        stepSize: row.modelData.step || Math.pow(10, -parent.decimals)
                        value: Number(row.value) || 0
                        // Stored on release, since storing rebuilds every option's value.
                        onPressedChanged: if (!pressed) save()
                        onMoved: if (!pressed) save()
                        function save() { options.set(row.key, Number(value.toFixed(parent.decimals))); }
                    }
                    QQC2.TextField {
                        Layout.preferredWidth: Kirigami.Units.gridUnit * 4
                        text: slider.value.toFixed(parent.decimals)
                        validator: DoubleValidator {}
                        onEditingFinished: {
                            const n = Number(text.replace(",", "."));
                            if (!isNaN(n) && n !== Number(slider.value.toFixed(parent.decimals)))
                                options.set(row.key, n);
                        }
                    }
                }
            }
            Component {
                id: colorEditor
                RowLayout {
                    KQuickControls.ColorButton {
                        color: options.toColor(row.value)
                        showAlphaChannel: false
                        onAccepted: c => options.set(row.key, [c.r, c.g, c.b].map(v => Number(v.toFixed(5))).join(" "))
                    }
                }
            }
            Component {
                id: comboEditor
                QQC2.ComboBox {
                    textRole: "label"
                    model: row.modelData.options
                    currentIndex: row.modelData.options.findIndex(o => o.value == row.value)
                    onActivated: i => options.set(row.key, row.modelData.options[i].value)
                }
            }
            Component {
                id: textEditor
                QQC2.TextField {
                    text: row.value === undefined || row.value === null ? "" : row.value
                    onEditingFinished: if (text !== String(row.value ?? "")) options.set(row.key, text)
                }
            }
            Component {
                id: pathEditor
                RowLayout {
                    QQC2.TextField {
                        Layout.fillWidth: true
                        placeholderText: "None"
                        text: row.value || ""
                        onEditingFinished: if (text !== (row.value || "")) options.set(row.key, text)
                    }
                    QQC2.Button {
                        icon.name: row.modelData.type === "file" ? "document-open" : "folder-open"
                        onClicked: row.modelData.type === "file" ? fileDialog.pick(row.key) : folderDialog.pick(row.key)
                    }
                }
            }
        }
    }

    function localPath(url) {
        return decodeURIComponent(String(url).replace(/^file:\/\//, ""));
    }

    FileDialog {
        id: fileDialog
        property string key
        function pick(k) { key = k; open(); }
        onAccepted: options.set(key, options.localPath(selectedFile))
    }

    FolderDialog {
        id: folderDialog
        property string key
        function pick(k) { key = k; open(); }
        onAccepted: options.set(key, options.localPath(selectedFolder))
    }

    Component.onCompleted: load()
}
