import QtQuick

// The helper translates the scene into a generated QML file (image layers plus
// ShaderEffect passes for effects). Its timer only runs while the wallpaper is active.
Item {
    id: layer
    clip: true

    property var info: null
    property bool failed: false
    readonly property int mode: wallpaper.cfg.SceneMode
    readonly property bool usePreview: mode === 2 || failed
    readonly property bool showScene: !usePreview && info !== null && !wallpaper.deepPaused

    readonly property real sceneW: info ? info.width : 1
    readonly property real sceneH: info ? info.height : 1
    readonly property real scaleX: fit(width / sceneW, height / sceneH, true)
    readonly property real scaleY: fit(width / sceneW, height / sceneH, false)

    function fit(sx, sy, horizontal) {
        switch (wallpaper.cfg.FillMode) {
        case 1: return Math.min(sx, sy);
        case 2: return horizontal ? sx : sy;
        default: return Math.max(sx, sy);
        }
    }

    Loader {
        id: scene
        active: layer.showScene
        asynchronous: true
        source: layer.info ? layer.info.qml : ""
        x: (layer.width - layer.sceneW * layer.scaleX) / 2
        y: (layer.height - layer.sceneH * layer.scaleY) / 2
        transform: Scale { xScale: layer.scaleX; yScale: layer.scaleY }
        onStatusChanged: {
            if (status === Loader.Error) {
                console.warn("PaperEngine: generated scene failed to load:", source);
                layer.failed = true;
            }
        }
    }

    Binding {
        when: scene.item !== null
        target: scene.item
        property: "running"
        value: layer.mode === 0 && !wallpaper.paused
    }
    Binding {
        when: scene.item !== null
        target: scene.item
        property: "fps"
        value: wallpaper.cfg.SceneFps
    }
    Binding {
        when: scene.item !== null
        target: scene.item
        property: "pressed"
        value: wallpaper.pointerPressed
    }
    Binding {
        when: scene.item !== null
        target: scene.item
        property: "pointer"
        value: Qt.vector2d((wallpaper.pointerX * layer.width - scene.x) / (layer.sceneW * layer.scaleX),
                           (wallpaper.pointerY * layer.height - scene.y) / (layer.sceneH * layer.scaleY))
    }

    AnimatedImage {
        anchors.fill: parent
        visible: !layer.showScene || scene.status !== Loader.Ready
        source: visible ? wallpaper.fileUrl(wallpaper.wpPreview) : ""
        playing: layer.usePreview && !wallpaper.paused
        fillMode: Image.PreserveAspectCrop
        asynchronous: true
        cache: false
    }

    Component.onCompleted: {
        if (mode === 2)
            return;
        wallpaper.runHelper(["scene", wallpaper.wpDir, wallpaper.wpFile], out => {
            if (!layer)
                return;
            try {
                const v = JSON.parse(out);
                if (v.error || !v.qml || v.layers === 0) {
                    console.warn("PaperEngine: scene falls back to preview:", v.error || "no drawable layers");
                    layer.failed = true;
                } else {
                    if (v.failed && v.failed.length)
                        console.warn("PaperEngine: skipped effects:", v.failed.join("; "));
                    layer.info = v;
                }
            } catch (e) {
                console.warn("PaperEngine: helper output unreadable:", out);
                layer.failed = true;
            }
        });
    }
}
