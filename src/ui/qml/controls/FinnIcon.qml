import QtQuick

Item {
    id: root
    property string name: ""
    property string fallbackName: ""
    property color tint: FinnTheme.ink
    property int size: 20
    property bool monochrome: true

    implicitWidth: size
    implicitHeight: size
    width: size
    height: size

    readonly property int rasterSize: Math.min(256, Math.max(32, Math.round(root.size * 2)))

    Image {
        id: img
        anchors.fill: parent
        source: root.name.length > 0
            ? FinnTheme.iconUrl(root.name, root.monochrome ? root.tint : "#00000000", root.rasterSize)
            : ""
        sourceSize.width: root.rasterSize
        sourceSize.height: root.rasterSize
        fillMode: Image.PreserveAspectFit
        smooth: true
        mipmap: root.size >= 32
        asynchronous: root.name.indexOf("http://") === 0 || root.name.indexOf("https://") === 0
        visible: status !== Image.Error
    }

    Image {
        anchors.fill: parent
        visible: img.status === Image.Error && root.fallbackName.length > 0
        source: (img.status === Image.Error && root.fallbackName.length > 0)
            ? FinnTheme.iconUrl(root.fallbackName, root.monochrome ? root.tint : "#00000000", root.rasterSize)
            : ""
        sourceSize.width: root.rasterSize
        sourceSize.height: root.rasterSize
        fillMode: Image.PreserveAspectFit
        smooth: true
        mipmap: root.size >= 32
    }
}
