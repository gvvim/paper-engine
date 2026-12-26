import QtQuick
import QtQuick.Window
import org.kde.plasma.plasmoid
import org.kde.plasma.plasma5support as P5Support
import org.kde.taskmanager as TaskManager
import "properties.js" as Properties

WallpaperItem {
    id: wallpaper

    readonly property var cfg: configuration

    // With a playlist set, the current playlist entry replaces the single configured wallpaper.
    readonly property string playlistName: cfg.Playlist || ""
    property var playlist: null
    property int playlistIndex: -1
    readonly property var current: playlist && playlistIndex >= 0 ? playlist.items[playlistIndex] : null

    readonly property string wpId: current ? current.id : cfg.WallpaperId
    readonly property string wpType: current ? current.type : cfg.WallpaperType
    readonly property string wpDir: current ? current.dir : cfg.WallpaperDir
    readonly property string wpFile: current ? current.file : cfg.WallpaperFile
    readonly property string wpPreview: current ? (current.preview || "") : cfg.WallpaperPreview
    readonly property string wpProperties: current ? JSON.stringify(current.properties || {}) : cfg.Properties
    // User changes to the wallpaper's own settings, on top of wpProperties.
    readonly property var wpOverrides:
        Properties.parse(cfg.PropertyOverrides)[Properties.wallpaperKey(wpId)] || {}
    readonly property string kind: kindOf(wpType, wpFile)

    function loadPlaylist() {
        if (!playlistName) {
            playlist = null;
            playlistIndex = -1;
            return;
        }
        const name = playlistName;
        runHelper(["playlist", name], out => {
            if (name !== playlistName)
                return;
            try {
                const v = JSON.parse(out);
                if (v.error || !v.items || v.items.length === 0) {
                    console.warn("PaperEngine: playlist", name, "unusable:", v.error || "no playable items");
                    playlist = null;
                    playlistIndex = -1;
                    return;
                }
                console.log("PaperEngine: playlist", name, v.mode, "every", v.interval_secs, "s,", v.items.length, "items");
                // After an edit, keep showing the current wallpaper if it is still listed.
                const keep = current ? current.dir + "/" + current.file : "";
                const i = v.items.findIndex(it => it.dir + "/" + it.file === keep);
                playlistIndex = -1;
                playlist = v;
                if (i >= 0)
                    playlistIndex = i;
                else
                    advancePlaylist();
            } catch (e) {
                console.warn("PaperEngine: playlist output unreadable:", out);
            }
        });
    }

    function advancePlaylist() {
        const n = playlist ? playlist.items.length : 0;
        if (n === 0)
            return;
        if (playlist.mode === "random") {
            let i = Math.floor(Math.random() * n);
            if (n > 1 && i === playlistIndex)
                i = (i + 1) % n;
            playlistIndex = i;
        } else {
            playlistIndex = (playlistIndex + 1) % n;
        }
    }

    onPlaylistNameChanged: loadPlaylist()

    readonly property int nextRequest: cfg.NextRequest
    readonly property int playlistRevision: cfg.PlaylistRevision
    onNextRequestChanged: advancePlaylist()
    onPlaylistRevisionChanged: loadPlaylist()

    Timer {
        interval: Math.max(1, wallpaper.playlist ? wallpaper.playlist.interval_secs : 1) * 1000
        repeat: true
        running: wallpaper.playlist !== null && wallpaper.playlist.interval_secs > 0
                 && wallpaper.playlist.items.length > 1 && !wallpaper.paused
        onTriggered: wallpaper.advancePlaylist()
    }

    // Ubuntu's plasmashell AppArmor profile blocks the Qt6 web engine unless a local rule
    // allows it, and the blocked launch aborts plasmashell. Only load web content once allowed.
    property bool webAllowed: false

    // Pointer in wallpaper space (0..1). The desktop icon view sits above the wallpaper and
    // takes the mouse, so passive handlers on the window's root item watch it instead.
    property real pointerX: 0.5
    property real pointerY: 0.5
    property bool pointerPressed: false
    property var pointerHandlers: []

    property bool pointerSeen: false

    function trackPointer(item, pos) {
        if (!pointerSeen) {
            pointerSeen = true;
            console.log("PaperEngine: first pointer event received");
        }
        const p = item.mapToItem(wallpaper, pos.x, pos.y);
        if (width > 0 && height > 0) {
            pointerX = p.x / width;
            pointerY = p.y / height;
        }
    }

    function attachPointer() {
        let top = wallpaper;
        while (top.parent)
            top = top.parent;
        if (top === wallpaper) {
            attachRetry.start();
            return;
        }
        const hover = Qt.createQmlObject("import QtQuick; HoverHandler {}", top, "PaperEngineHover");
        hover.pointChanged.connect(() => trackPointer(top, hover.point.position));
        // Presses go to the topmost item first, and the icon view keeps them. An empty item
        // above everything sees them before that, and its passive handler lets them through.
        const overlay = Qt.createQmlObject("import QtQuick; Item { anchors.fill: parent; z: 1000000; "
            + "property alias press: handler; PointHandler { id: handler; acceptedButtons: Qt.LeftButton } }",
            top, "PaperEnginePress");
        const press = overlay.press;
        press.activeChanged.connect(() => {
            if (press.active)
                trackPointer(top, press.point.position);
            pointerPressed = press.active;
        });
        press.pointChanged.connect(() => {
            if (press.active)
                trackPointer(top, press.point.position);
        });
        pointerHandlers = [hover, overlay];
        pointerRoot = top;
        hoverScan.start();
        console.log("PaperEngine: pointer tracking attached to", top);
    }

    // Hover stops at the first item that accepts it, such as the desktop icon view's
    // MouseArea, so the root handler never sees it. Large hover areas get their own handler.
    property Item pointerRoot: null
    property var hoverTargets: []

    function attachHoverAreas(item) {
        if (!item || item === wallpaper)
            return;
        if (item.hoverEnabled === true && item.width * item.height > pointerRoot.width * pointerRoot.height / 4
                && !hoverTargets.includes(item)) {
            const h = Qt.createQmlObject("import QtQuick; HoverHandler {}", item, "PaperEngineAreaHover");
            h.pointChanged.connect(() => trackPointer(item, h.point.position));
            hoverTargets.push(item);
            pointerHandlers.push(h);
            console.log("PaperEngine: pointer tracking attached to", item);
        }
        for (const c of item.children)
            attachHoverAreas(c);
    }

    Timer {
        id: hoverScan
        interval: 5000
        repeat: true
        triggeredOnStart: true
        onTriggered: wallpaper.attachHoverAreas(wallpaper.pointerRoot)
    }

    Component.onDestruction: pointerHandlers.forEach(h => h && h.destroy())

    readonly property rect screenRect: Qt.rect(Screen.virtualX, Screen.virtualY, Screen.width, Screen.height)

    property int coverCount: 0
    property bool processBlocked: false
    readonly property bool manualPaused: cfg.ManualPause === true
    readonly property bool paused: (cfg.PauseMode !== 2 && coverCount > 0) || processBlocked || manualPaused
    // Deep pause releases decoders, browser pages and textures so games get the VRAM back.
    property bool deepPaused: false

    function kindOf(type, file) {
        const ext = file.split(".").pop().toLowerCase();
        if (type === "video") {
            if (ext === "gif")
                return "image";
            return ["png", "jpg", "jpeg", "webp", "bmp"].includes(ext) ? "image" : "video";
        }
        if (type === "image")
            return "image";
        if (type === "web" || type === "scene")
            return type;
        return wpDir ? "preview" : "none";
    }

    function fileUrl(path) {
        if (!path)
            return "";
        return "file://" + path.split("/").map(encodeURIComponent).join("/");
    }

    function shellQuote(s) {
        return "'" + String(s).replace(/'/g, "'\\''") + "'";
    }

    function runHelper(args, callback) {
        run(cfg.HelperPath + " " + args.map(shellQuote).join(" "), callback);
    }

    property int commandSeq: 0

    // The executable engine does not rerun a repeated command, so each call gets a unique
    // trailing shell comment.
    function run(cmd, callback) {
        const job = commandJob.createObject(wallpaper, { callback: callback });
        job.connectSource(cmd + " #" + (++commandSeq));
    }

    function updateDeepPause() {
        if (!paused) {
            deepTimer.stop();
            deepPaused = false;
        } else if (processBlocked || manualPaused || cfg.DeepPauseSeconds <= 0) {
            deepTimer.stop();
            deepPaused = true;
        } else if (!deepPaused && !deepTimer.running) {
            deepTimer.start();
        }
    }

    onPausedChanged: {
        console.log("PaperEngine:", screenRect, paused ? "paused" : "playing",
                    "- covering windows:", coverCount, "process rule:", processBlocked);
        updateDeepPause();
    }
    onProcessBlockedChanged: updateDeepPause()
    onManualPausedChanged: updateDeepPause()

    Timer {
        id: deepTimer
        interval: Math.max(1, wallpaper.cfg.DeepPauseSeconds) * 1000
        onTriggered: wallpaper.deepPaused = wallpaper.paused
    }

    // A DataSource never drops finished entries from its data map and slows down as the map
    // grows, so each command gets its own short-lived one.
    Component {
        id: commandJob
        P5Support.DataSource {
            id: job
            property var callback
            engine: "executable"
            onNewData: (source, data) => {
                disconnectSource(source);
                job.destroy();
                if (callback)
                    callback(data["stdout"] || "", data["exit code"]);
            }
        }
    }

    // Process check: one short shell call every few seconds, only when enabled.
    function processCheckCommand() {
        const parts = [];
        if (cfg.PauseOnSteamGame)
            parts.push("pgrep -f '[r]eaper SteamLaunch' >/dev/null");
        // Patterns match anywhere in the full command line, so "godot*--remote-debug" finds a
        // game started from the Godot editor but not the editor itself. Bracketing the first
        // character keeps the pattern from matching this shell's own command line.
        const patterns = cfg.PauseProcesses.split(",")
            .map(s => s.trim().replace(/[^A-Za-z0-9._* -]/g, "").replace(/\./g, "\\.").replace(/\*/g, ".*"))
            .filter(s => s.length > 0)
            .map(s => /[A-Za-z0-9]/.test(s[0]) ? "[" + s[0] + "]" + s.slice(1) : s);
        if (patterns.length > 0)
            parts.push("pgrep -i -f '" + patterns.join("|") + "' >/dev/null");
        return parts.length ? "(" + parts.join(" || ") + ") && echo 1 || echo 0" : "";
    }

    Timer {
        interval: 5000
        repeat: true
        triggeredOnStart: true
        running: wallpaper.processCheckCommand() !== ""
        onRunningChanged: if (!running) wallpaper.processBlocked = false
        onTriggered: {
            const cmd = wallpaper.processCheckCommand();
            if (cmd)
                wallpaper.run(cmd, out => wallpaper.processBlocked = out.trim() === "1");
        }
    }

    // Muted while another app plays sound, and for a moment after it stops.
    property bool otherAudio: false
    readonly property bool audioMuted: cfg.Muted || otherAudio

    Timer {
        id: audioQuiet
        interval: 1500
        onTriggered: wallpaper.otherAudio = false
    }

    Timer {
        interval: 1000
        repeat: true
        triggeredOnStart: true
        running: wallpaper.cfg.YieldAudio && !wallpaper.cfg.Muted && !wallpaper.paused
                 && (wallpaper.kind === "video" || wallpaper.kind === "web")
        onRunningChanged: if (!running) {
            audioQuiet.stop();
            wallpaper.otherAudio = false;
        }
        onTriggered: wallpaper.runHelper(["audio-busy"], out => {
            let busy = false;
            try {
                busy = JSON.parse(out).busy === true;
            } catch (e) {
            }
            if (busy) {
                wallpaper.otherAudio = true;
                audioQuiet.stop();
            } else if (wallpaper.otherAudio && !audioQuiet.running) {
                audioQuiet.start();
            }
        })
    }

    TaskManager.VirtualDesktopInfo { id: desktopInfo }
    TaskManager.ActivityInfo { id: activityInfo }

    TaskManager.TasksModel {
        id: tasks
        groupMode: TaskManager.TasksModel.GroupDisabled
        filterByScreen: wallpaper.cfg.PauseMode === 0
        filterByVirtualDesktop: true
        filterByActivity: true
        filterMinimized: true
        screenGeometry: wallpaper.screenRect
        virtualDesktop: desktopInfo.currentDesktop
        activity: activityInfo.currentActivity
    }

    function recountCovering() {
        let n = 0;
        for (let i = 0; i < coverers.count; i++) {
            const o = coverers.objectAt(i);
            if (o && o.covers)
                n++;
        }
        coverCount = n;
    }

    Instantiator {
        id: coverers
        model: wallpaper.cfg.PauseMode === 2 ? null : tasks
        delegate: QtObject {
            readonly property bool covers: model.IsMaximized || model.IsFullScreen
            onCoversChanged: Qt.callLater(wallpaper.recountCovering)
        }
        onObjectAdded: Qt.callLater(wallpaper.recountCovering)
        onObjectRemoved: Qt.callLater(wallpaper.recountCovering)
    }

    Rectangle {
        anchors.fill: parent
        color: "black"
    }

    Loader {
        id: content
        anchors.fill: parent
        layer.enabled: wallpaper.cfg.TrueBlack === true && wallpaper.kind !== "none"
        layer.effect: ShaderEffect {
            property real threshold: wallpaper.cfg.TrueBlackLevel / 100
            fragmentShader: Qt.resolvedUrl("trueblack.frag.qsb")
        }
        source: ({
            video: "VideoLayer.qml",
            image: "ImageLayer.qml",
            preview: "ImageLayer.qml",
            web: wallpaper.webAllowed ? "WebLayer.qml" : "ImageLayer.qml",
            scene: "SceneLayer.qml"
        })[wallpaper.kind] || ""
    }

    function reload() {
        content.active = false;
        content.active = true;
    }

    Timer {
        id: attachRetry
        interval: 1000
        onTriggered: wallpaper.attachPointer()
    }

    Component.onCompleted: {
        attachRetry.start();
        checkWebEngine();
        loadPlaylist();
    }

    // A marker file is written before the web engine starts and removed once a page has
    // loaded or been paused. If Plasma dies while starting Chromium, the marker survives and
    // web wallpapers stay disabled instead of crashing Plasma on every start.
    // It holds Plasma's process ID, so a start still in progress on another screen is no crash.
    readonly property string webMarker: "$HOME/.cache/paperengine/web-starting"
    property bool webCrashed: false

    function checkWebEngine() {
        run("if [ -e " + webMarker + " ] && [ \"$(cat " + webMarker + ")\" != $PPID ]; then echo crashed; "
            + "elif [ ! -e /etc/apparmor.d/plasmashell ] || grep -qs 'qt6/libexec/QtWebEngineProcess' "
            + "/etc/apparmor.d/plasmashell /etc/apparmor.d/local/plasmashell; then echo ok; fi", out => {
            const r = out.trim();
            webCrashed = r === "crashed";
            if (webCrashed)
                console.warn("PaperEngine: web engine crashed Plasma last time; web wallpapers disabled. Delete ~/.cache/paperengine/web-starting to retry.");
            else if (r !== "ok")
                console.warn("PaperEngine: web wallpapers disabled until the AppArmor rule is added");
            else if (kind === "web")
                startWeb();
            else
                webAllowed = true;
        });
    }

    function startWeb() {
        run("mkdir -p $HOME/.cache/paperengine && echo $PPID > " + webMarker, () => webAllowed = true);
    }

    function webStarted() {
        run("rm -f " + webMarker, () => {});
    }

    onKindChanged: {
        if (kind === "web" && webAllowed) {
            webAllowed = false;
            startWeb();
        }
    }

    // Presets share the folder and file of the wallpaper they are based on.
    onWpIdChanged: Qt.callLater(reload)
    onWpDirChanged: Qt.callLater(reload)
    onWpFileChanged: Qt.callLater(reload)
}
