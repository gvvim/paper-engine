import QtQuick
import QtQuick.Controls as QQC2
import QtQuick.Layouts
import org.kde.kirigami as Kirigami
import org.kde.plasma.plasma5support as P5Support

QQC2.ApplicationWindow {
    id: win
    title: "PaperEngine Volume"
    width: Kirigami.Units.gridUnit * 20
    height: Kirigami.Units.gridUnit * 5
    flags: Qt.Dialog
    visible: true

    readonly property string helper: "$HOME/.local/bin/paperengine-helper"
    property bool loaded: false
    property int commandSeq: 0
    property var pending: ({})

    // The executable engine does not rerun a repeated command, so each call is made unique.
    function run(args, callback) {
        const cmd = helper + " " + args.join(" ") + " #" + (++commandSeq);
        pending[cmd] = callback || null;
        exec.connectSource(cmd);
    }

    P5Support.DataSource {
        id: exec
        engine: "executable"
        onNewData: (source, data) => {
            const cb = win.pending[source];
            delete win.pending[source];
            disconnectSource(source);
            if (cb)
                cb(data["stdout"] || "");
        }
    }

    Timer {
        id: apply
        interval: 150
        onTriggered: win.run(["volume", Math.round(slider.value)])
    }

    Shortcut {
        sequence: "Escape"
        onActivated: win.close()
    }

    RowLayout {
        anchors.fill: parent
        anchors.margins: Kirigami.Units.largeSpacing

        QQC2.ToolButton {
            id: mute
            checkable: true
            icon.name: checked ? "audio-volume-muted" : "audio-volume-high"
            QQC2.ToolTip.text: checked ? "Unmute" : "Mute"
            QQC2.ToolTip.visible: hovered
            onToggled: win.run([checked ? "mute" : "unmute"])
        }
        QQC2.Slider {
            id: slider
            Layout.fillWidth: true
            enabled: win.loaded
            from: 0
            to: 100
            stepSize: 1
            onMoved: {
                mute.checked = false;
                apply.restart();
            }
        }
        QQC2.Label {
            text: Math.round(slider.value) + "%"
            Layout.minimumWidth: Kirigami.Units.gridUnit * 2.5
            horizontalAlignment: Text.AlignRight
        }
    }

    Component.onCompleted: run(["status"], out => {
        try {
            const s = JSON.parse(out);
            slider.value = s.volume ?? 50;
            mute.checked = s.muted ?? true;
        } catch (e) {
            console.warn("PaperEngine: status unreadable:", out);
        }
        loaded = true;
    })
}
