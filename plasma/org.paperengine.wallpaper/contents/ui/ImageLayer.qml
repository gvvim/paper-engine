import QtQuick

Item {
    readonly property string path: wallpaper.kind === "preview" || wallpaper.kind === "web"
        ? wallpaper.wpPreview
        : wallpaper.wpDir + "/" + wallpaper.wpFile

    AnimatedImage {
        anchors.fill: parent
        source: wallpaper.fileUrl(parent.path)
        playing: !wallpaper.paused
        asynchronous: true
        cache: false
        fillMode: [Image.PreserveAspectCrop, Image.PreserveAspectFit, Image.Stretch][wallpaper.cfg.FillMode] ?? Image.PreserveAspectCrop
    }
}
