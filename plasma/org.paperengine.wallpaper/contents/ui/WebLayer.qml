import QtQuick
import QtWebEngine
import "properties.js" as Properties

Item {
    id: layer

    property var definitions: null
    property var setup: null
    property bool loaded: false
    // Serialized values the page already has, to send only what changed.
    property var sent: ({})

    function callPage(name, ...args) {
        web.runJavaScript("window.__pe && window.__pe." + name + "(" + args.map(a => JSON.stringify(a)).join(", ") + ");");
    }

    function pageReady() {
        loaded = true;
        sent = {};
        if (setup)
            callPage("setup", setup);
        callPage("paused", wallpaper.paused);
        applyProperties();
    }

    function applyProperties() {
        if (!loaded || !definitions)
            return;
        const props = Properties.forPage(definitions, Properties.parse(wallpaper.wpProperties), wallpaper.wpOverrides);
        const changed = {};
        for (const k in props) {
            const text = JSON.stringify(props[k]);
            if (sent[k] === text)
                continue;
            sent[k] = text;
            changed[k] = props[k];
            if (props[k].type === "directory" && props[k].value)
                sendFolder(k);
        }
        callPage("apply", changed, { fps: wallpaper.cfg.WebFps });
    }

    function sendFolder(key) {
        const path = wallpaper.wpOverrides[key] || Properties.parse(wallpaper.wpProperties)[key];
        wallpaper.runHelper(["files", path], out => {
            const files = Properties.parse(out).files || [];
            layer.callPage("folder", key, files.map(Properties.pagePath), layer.definitions[key].mode === "fetchall");
        });
    }

    // Synthetic mouse events, at most one move per frame.
    function dispatchMouse(kind) {
        if (!wallpaper.paused && web.visible)
            callPage("mouse", wallpaper.pointerX, wallpaper.pointerY, kind);
    }

    Timer {
        id: moveTimer
        interval: 16
        onTriggered: layer.dispatchMouse("move")
    }

    function sync() {
        if (wallpaper.paused) {
            callPage("paused", true);
            if (web.visible) {
                snapshot.captured = false;
                snapshot.scheduleUpdate();
                freezeTimer.restart();
            } else {
                freeze();
            }
        } else {
            freezeTimer.stop();
            web.lifecycleState = WebEngineView.LifecycleState.Active;
            web.visible = true;
            callPage("paused", false);
        }
    }

    // Chromium only freezes or discards pages that are hidden.
    function freeze() {
        if (!wallpaper.paused)
            return;
        web.visible = false;
        web.lifecycleState = wallpaper.deepPaused
            ? WebEngineView.LifecycleState.Discarded
            : WebEngineView.LifecycleState.Frozen;
        // A page paused before it loaded never reports success.
        if (!loaded)
            startedTimer.start();
    }

    Timer {
        id: startedTimer
        interval: 5000
        onTriggered: wallpaper.webStarted()
    }

    Timer {
        id: freezeTimer
        interval: 1000
        onTriggered: layer.freeze()
    }

    Image {
        anchors.fill: parent
        visible: !web.visible && !snapshot.captured
        source: wallpaper.fileUrl(wallpaper.wpPreview)
        fillMode: Image.PreserveAspectCrop
        asynchronous: true
    }

    // Not grabToImage: its result is freed with the item, even while the render thread
    // is still writing to it. An update only runs while this item is visible.
    ShaderEffectSource {
        id: snapshot
        property bool captured: false
        anchors.fill: parent
        sourceItem: web
        live: false
        visible: wallpaper.paused && (web.visible || captured)
        onScheduledUpdateCompleted: {
            captured = true;
            layer.freeze();
        }
    }

    WebEngineView {
        id: web
        anchors.fill: parent
        backgroundColor: "black"
        audioMuted: wallpaper.audioMuted
        settings.localContentCanAccessFileUrls: true
        settings.localContentCanAccessRemoteUrls: true
        settings.playbackRequiresUserGesture: false
        settings.showScrollBars: false
        settings.focusOnNavigationEnabled: false
        onContextMenuRequested: request => request.accepted = true
        onLoadingChanged: request => {
            if (request.status === WebEngineView.LoadStartedStatus) {
                layer.loaded = false;
            } else if (request.status === WebEngineView.LoadSucceededStatus) {
                layer.pageReady();
                startedTimer.start();
            }
        }
    }

    Connections {
        target: wallpaper
        function onWpOverridesChanged() { layer.applyProperties(); }
        function onPausedChanged() { layer.sync(); }
        function onDeepPausedChanged() { layer.sync(); }
        function onPointerXChanged() { if (!moveTimer.running) moveTimer.start(); }
        function onPointerYChanged() { if (!moveTimer.running) moveTimer.start(); }
        function onPointerPressedChanged() { layer.dispatchMouse(wallpaper.pointerPressed ? "down" : "up"); }
    }

    Connections {
        target: wallpaper.cfg
        ignoreUnknownSignals: true
        function onWebFpsChanged() { layer.applyProperties(); }
    }

    Component.onCompleted: {
        try {
            const script = WebEngine.script();
            script.name = "paperengine-stubs";
            script.sourceUrl = Qt.resolvedUrl("page.js");
            script.injectionPoint = WebEngineScript.DocumentCreation;
            script.worldId = WebEngineScript.MainWorld;
            web.userScripts.insert(script);
        } catch (e) {
            console.warn("PaperEngine: could not install web wallpaper stubs:", e);
        }
        wallpaper.runHelper(["properties", wallpaper.wpDir], out => {
            layer.definitions = Properties.parse(out).definitions || {};
            layer.applyProperties();
        });
        wallpaper.runHelper(["web-setup"], out => {
            const v = Properties.parse(out);
            if (v.error || !v.audioToken) {
                console.warn("PaperEngine: web-setup failed:", v.error);
                return;
            }
            layer.setup = v;
            if (layer.loaded)
                layer.callPage("setup", v);
        });
        web.url = wallpaper.fileUrl(wallpaper.wpDir + "/" + wallpaper.wpFile);
        sync();
    }
}
