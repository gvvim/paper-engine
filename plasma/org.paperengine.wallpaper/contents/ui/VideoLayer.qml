import QtQuick
import QtMultimedia

Item {
    id: layer

    readonly property url videoUrl: wallpaper.fileUrl(wallpaper.wpDir + "/" + wallpaper.wpFile)
    property real resumePosition: 0
    // Sound fades in when unmuted or resumed, and the stream closes once fully faded out.
    readonly property real targetVolume: wallpaper.audioMuted || wallpaper.paused ? 0 : wallpaper.cfg.Volume / 100

    function sync() {
        if (wallpaper.deepPaused) {
            if (player.source.toString() !== "") {
                player.pause();
                snapshot.scheduleUpdate();
                // The snapshot never completes while the desktop is not being drawn.
                releaseTimer.restart();
            }
        } else {
            releaseTimer.stop();
            if (player.source.toString() === "")
                player.source = videoUrl;
            if (wallpaper.paused)
                player.pause();
            else
                player.play();
        }
    }

    function release() {
        if (!wallpaper.deepPaused || player.source.toString() === "")
            return;
        resumePosition = player.position;
        player.stop();
        player.source = "";
    }

    Timer {
        id: releaseTimer
        interval: 1000
        onTriggered: layer.release()
    }

    MediaPlayer {
        id: player
        source: layer.videoUrl
        loops: MediaPlayer.Infinite
        videoOutput: output
        audioOutput: wallpaper.cfg.Muted && audio.volume <= 0 ? null : audio
        onMediaStatusChanged: {
            if (layer.resumePosition > 0 && seekable
                    && (mediaStatus === MediaPlayer.LoadedMedia || mediaStatus === MediaPlayer.BufferedMedia)) {
                setPosition(layer.resumePosition);
                layer.resumePosition = 0;
            }
        }
    }

    MediaDevices { id: mediaDevices }

    // AudioOutput stays on the device it started with unless one is assigned.
    AudioOutput {
        id: audio
        device: mediaDevices.defaultAudioOutput
        volume: layer.targetVolume
        Behavior on volume {
            NumberAnimation {
                duration: layer.targetVolume > 0 ? 1500 : 400
                easing.type: Easing.InQuad
            }
        }
    }

    VideoOutput {
        id: output
        anchors.fill: parent
        fillMode: [VideoOutput.PreserveAspectCrop, VideoOutput.PreserveAspectFit, VideoOutput.Stretch][wallpaper.cfg.FillMode] ?? VideoOutput.PreserveAspectCrop
    }

    // Not grabToImage: its result is freed with the item, even while the render thread
    // is still writing to it. An update only runs while this item is visible.
    ShaderEffectSource {
        id: snapshot
        property bool captured: false
        anchors.fill: parent
        sourceItem: output
        live: false
        visible: wallpaper.deepPaused || (captured && player.mediaStatus !== MediaPlayer.BufferedMedia)
        onScheduledUpdateCompleted: {
            captured = true;
            layer.release();
        }
    }

    Connections {
        target: wallpaper
        function onPausedChanged() { layer.sync(); }
        function onDeepPausedChanged() { layer.sync(); }
    }

    Component.onCompleted: sync()
}
