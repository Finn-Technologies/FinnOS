import QtQuick
import FinnUI 1.0

Item {
    id: root
    property string avatar: ""
    property string fallbackName: "FinnIntelligence"
    property int size: 36

    implicitWidth: size
    implicitHeight: size
    width: size
    height: size

    readonly property string trimmed: (avatar || "").trim()
    readonly property string lower: trimmed.toLowerCase()
    readonly property bool isPreset: lower === "blue" || lower === "indigo" || lower === "mint"
                                     || lower === "amber" || lower === "coral" || lower === "pink"
                                     || lower === "teal" || lower === "slate"
    readonly property bool isImageSource: trimmed.indexOf("file://") === 0
                                          || trimmed.indexOf("qrc:/") === 0
                                          || trimmed.indexOf("http://") === 0
                                          || trimmed.indexOf("https://") === 0
                                          || trimmed.indexOf("/") === 0
    readonly property string resolvedImageUrl: trimmed.indexOf("/") === 0
                                               ? ("file://" + trimmed)
                                               : trimmed
    readonly property bool imageReady: isImageSource && avatarImage.status === Image.Ready

    readonly property string glyphText: {
        if (trimmed.length === 0 || isPreset || isImageSource) return ""
        return Array.from(trimmed).slice(0, 2).join("")
    }

    Rectangle {
        visible: root.trimmed.length === 0 || (root.isImageSource && !root.imageReady)
        anchors.fill: parent
        color: FinnTheme.dark ? "#83E2CD" : "#12655D"
        radius: width * 0.39
        Row {
            anchors.centerIn: parent
            spacing: root.size * 0.105
            Repeater {
                model: [0.18, 0.36, 0.54, 0.30]
                Rectangle {
                    anchors.verticalCenter: parent.verticalCenter
                    width: Math.max(1.5, root.size * 0.075)
                    height: root.size * modelData
                    radius: width / 2
                    color: FinnTheme.dark ? "#103E38" : "#F1FFFC"
                }
            }
        }
    }

    FinnAvatar {
        visible: root.isPreset
        anchors.fill: parent
        colorId: root.lower
    }

    Rectangle {
        visible: root.glyphText.length > 0
        anchors.fill: parent
        radius: width / 2
        color: FinnTheme.surfaceInput
        Text {
            anchors.centerIn: parent
            text: root.glyphText
            textFormat: Text.PlainText
            color: FinnTheme.ink
            font.family: FinnTheme.fontFamily
            font.pixelSize: Math.max(12, Math.round(root.size * 0.4))
            font.weight: Font.Medium
        }
    }

    // 3. Local / URL image avatar
    Rectangle {
        visible: root.imageReady
        anchors.fill: parent
        radius: width / 2
        clip: true
        color: FinnTheme.surfaceInput
        border.color: FinnTheme.hairSoft
        border.width: 0.75

        Image {
            id: avatarImage
            anchors.fill: parent
            source: root.isImageSource ? root.resolvedImageUrl : ""
            fillMode: Image.PreserveAspectCrop
            smooth: true
            mipmap: true
            asynchronous: true
        }
    }
}
