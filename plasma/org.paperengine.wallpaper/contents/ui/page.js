// Runs inside every web wallpaper before its own scripts and provides the parts of
// Wallpaper Engine's browser API that pages rely on.
(function () {
    if (window.__pe)
        return;
    var noop = function () {};
    ['wallpaperRegisterMediaStatusListener', 'wallpaperRegisterMediaPropertiesListener',
     'wallpaperRegisterMediaThumbnailListener', 'wallpaperRegisterMediaPlaybackListener',
     'wallpaperRegisterMediaTimelineListener']
        .forEach(function (n) { if (!window[n]) window[n] = noop; });

    // Audio callbacks run 30 times a second, so each error is only logged once.
    var reported = {};

    function guarded(f, self, args) {
        try {
            f.apply(self, args);
        } catch (e) {
            var text = String(e && e.stack || e);
            if (!reported[text])
                console.error('PaperEngine: wallpaper callback failed:', text);
            reported[text] = true;
        }
    }

    // Properties

    var state = { general: null, user: {}, paused: null };
    var delivered = {};

    function deliver(name, value) {
        var l = window.wallpaperPropertyListener;
        if (!l || typeof l[name] !== 'function' || value === null)
            return;
        delivered[name] = l[name];
        guarded(l[name], l, [value]);
    }

    function deliverToNewListeners() {
        var l = window.wallpaperPropertyListener;
        if (!l || !state.general)
            return;
        if (l.applyGeneralProperties !== delivered.applyGeneralProperties)
            deliver('applyGeneralProperties', state.general);
        if (l.applyUserProperties !== delivered.applyUserProperties)
            deliver('applyUserProperties', state.user);
        if (l.userDirectoryFilesAddedOrChanged !== delivered.userDirectoryFilesAddedOrChanged)
            Object.keys(folders).forEach(deliverFolder);
    }

    // Some pages only register their listener a while after loading.
    var polls = 0;
    var poll = setInterval(function () {
        deliverToNewListeners();
        if (++polls > 60)
            clearInterval(poll);
    }, 250);

    // Folders

    var folders = {};
    var waiting = [];

    function deliverFolder(name) {
        var l = window.wallpaperPropertyListener;
        if (!folders[name].all || !l || typeof l.userDirectoryFilesAddedOrChanged !== 'function')
            return;
        delivered.userDirectoryFilesAddedOrChanged = l.userDirectoryFilesAddedOrChanged;
        guarded(l.userDirectoryFilesAddedOrChanged, l, [name, folders[name].files]);
    }

    window.wallpaperRequestRandomFileForProperty = function (name, callback) {
        var files = folders[name] && folders[name].files;
        if (!files) {
            waiting.push([name, callback]);
            return;
        }
        if (files.length)
            setTimeout(function () {
                guarded(callback, window, [name, files[Math.floor(Math.random() * files.length)]]);
            }, 0);
    };

    // Audio: 128 floats per message from the PaperEngine helper

    var audioListeners = [];
    var audioOn = true;
    var audioToken = '';
    var socket = null;

    function updateAudio() {
        var wanted = audioOn && audioToken && audioListeners.length > 0;
        if (!wanted && socket) {
            socket.onclose = null;
            socket.close();
            socket = null;
        } else if (wanted && !socket) {
            socket = new WebSocket('ws://127.0.0.1:8765/audio?' + audioToken);
            socket.binaryType = 'arraybuffer';
            socket.onmessage = function (m) {
                var levels = Array.from(new Float32Array(m.data));
                audioListeners.forEach(function (f) { guarded(f, window, [levels.slice()]); });
            };
            socket.onclose = function () {
                socket = null;
                setTimeout(updateAudio, 3000);
            };
        }
    }

    window.wallpaperRegisterAudioListener = function (callback) {
        if (typeof callback !== 'function' || audioListeners.indexOf(callback) >= 0)
            return;
        audioListeners.push(callback);
        updateAudio();
    };

    // Mouse

    var pressed = false;
    var pressTarget = null;
    var lastClick = 0;

    function mouse(fx, fy, kind) {
        var x = fx * window.innerWidth, y = fy * window.innerHeight;
        var t = document.elementFromPoint(x, y) || document.body || document.documentElement;
        if (!t)
            return;
        if (kind === 'down') {
            pressed = true;
            pressTarget = t;
        }
        if (kind === 'up')
            pressed = false;
        var base = { clientX: x, clientY: y, screenX: x, screenY: y, bubbles: true, cancelable: true,
                     composed: true, view: window, buttons: pressed ? 1 : 0 };
        function send(name, extra) {
            var o = Object.assign({}, base, extra);
            t.dispatchEvent(name.indexOf('pointer') === 0
                ? new PointerEvent(name, Object.assign({ pointerId: 1, pointerType: 'mouse', isPrimary: true }, o))
                : new MouseEvent(name, o));
        }
        if (kind === 'move') {
            send('pointermove', { button: -1 });
            send('mousemove', { button: 0 });
        } else if (kind === 'down') {
            send('pointerdown', { button: 0, detail: 1 });
            send('mousedown', { button: 0, detail: 1 });
        } else {
            send('pointerup', { button: 0, detail: 1 });
            send('mouseup', { button: 0, detail: 1 });
            if (t === pressTarget) {
                var now = Date.now(), second = now - lastClick < 400;
                send('click', { button: 0, detail: second ? 2 : 1 });
                if (second)
                    send('dblclick', { button: 0, detail: 2 });
                lastClick = second ? 0 : now;
            }
            pressTarget = null;
        }
    }

    window.__pe = {
        mouse: mouse,
        apply: function (user, general) {
            state.general = general;
            Object.assign(state.user, user);
            deliver('applyGeneralProperties', general);
            deliver('applyUserProperties', user);
        },
        folder: function (name, files, all) {
            folders[name] = { files: files, all: all };
            deliverFolder(name);
            var ready = waiting.filter(function (w) { return w[0] === name; });
            waiting = waiting.filter(function (w) { return w[0] !== name; });
            ready.forEach(function (w) { window.wallpaperRequestRandomFileForProperty(w[0], w[1]); });
        },
        paused: function (paused) {
            audioOn = !paused;
            updateAudio();
            if (state.paused !== paused && (paused || state.paused !== null))
                deliver('setPaused', paused);
            state.paused = paused;
        },
        setup: function (info) {
            audioToken = info.audioToken;
            updateAudio();
            var style = document.createElement('style');
            style.textContent = info.css;
            var root = document.head || document.documentElement;
            root.insertBefore(style, root.firstChild);
        }
    };
})();
