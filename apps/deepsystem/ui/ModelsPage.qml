import QtQuick
import QtQuick.Layouts
import FinnUI 1.0

// Models settings: local GGUF picker/path management, active model ID, and
// backend-curated Hugging Face repository recommendations.
Flickable {
    id: root
    property string draftModelPath: ""
    property var recommendations: []
    property bool isMobile: false
    property bool isTv: false

    signal modelPathEdited(string value)
    signal chooseModelRequested()
    signal copyToastRequested(string text)

    readonly property real pageMaxWidth: isTv ? 880 : 680
    readonly property int pageInset: isTv ? 24 : (isMobile ? 8 : 16)

    function fileBaseName(path) {
        var s = (path || "").trim()
        if (s.length === 0) return ""
        var slash = Math.max(s.lastIndexOf("/"), s.lastIndexOf("\\"))
        return slash >= 0 ? s.slice(slash + 1) : s
    }

    function repoOwner(repoId) {
        var s = (repoId || "").trim()
        var idx = s.indexOf("/")
        return idx > 0 ? s.slice(0, idx) : "Hugging Face"
    }

    function repoShortName(repoId) {
        var s = (repoId || "").trim()
        var idx = s.indexOf("/")
        return idx > 0 ? s.slice(idx + 1) : s
    }

    function copyText(text) {
        clipHelper.text = text
        clipHelper.selectAll()
        clipHelper.copy()
        clipHelper.deselect()
        root.copyToastRequested("Copied " + text)
    }

    contentWidth: width
    contentHeight: contentCol.implicitHeight + pageInset * 2
    clip: true
    boundsBehavior: Flickable.DragOverBounds

    TextEdit {
        id: clipHelper
        visible: false
        width: 0
        height: 0
    }

    Column {
        id: contentCol
        width: Math.min(root.width - root.pageInset * 2, root.pageMaxWidth)
        anchors.horizontalCenter: parent.horizontalCenter
        y: root.pageInset
        spacing: root.isTv ? 22 : 16

        SectionCard {
            title: "On Device"
            innerPadding: 14
            RowLayout {
                width: parent.width
                Text {
                    Layout.fillWidth: true
                    text: root.fileBaseName(root.draftModelPath) || "No model selected"
                    textFormat: Text.PlainText
                    color: FinnTheme.ink
                    font.family: FinnTheme.fontFamily
                    elide: Text.ElideMiddle
                }
                FinnButton {
                    text: "Choose GGUF…"
                    variant: "primary"
                    tvMode: root.isTv
                    onClicked: root.chooseModelRequested()
                }
                FinnIconButton {
                    visible: root.draftModelPath.length > 0
                    tooltipText: "Remove selection"
                    iconName: "trash"
                    onClicked: root.modelPathEdited("")
                }
            }
        }
        SectionCard {
            title: "Recommended"
            innerPadding: 14
            Repeater {
                model: root.recommendations
                delegate: Column {
                    width: parent.width
                    readonly property string repo: modelData
                    FinnDivider { visible: index > 0; width: parent.width }
                    RowLayout {
                        width: parent.width
                        height: root.isTv ? 84 : 64
                        spacing: 10
                        Column {
                            Layout.fillWidth: true
                            spacing: 3
                            Text {
                                width: parent.width
                                text: ["Golden Inkling 2 Mini", "Golden Qwen4 35B", "LFM3 Omni 2B"][index] || root.repoShortName(repo)
                                font.family: FinnTheme.fontFamily
                                font.pixelSize: root.isTv ? 18 : 14
                                font.weight: Font.Medium
                                color: FinnTheme.ink
                                elide: Text.ElideRight
                            }
                            Text {
                                width: parent.width
                                text: root.repoOwner(repo) + (index === 0 ? " · Default" : (index === 2 ? " · Separate runtime" : ""))
                                font.family: FinnTheme.fontFamily
                                font.pixelSize: root.isTv ? 15 : 12
                                color: FinnTheme.dim
                                elide: Text.ElideRight
                            }
                        }
                        FinnIconButton {
                            tooltipText: "Copy model ID"
                            iconName: "copy"
                            onClicked: root.copyText(repo)
                        }
                        FinnButton {
                            text: "View"
                            tvMode: root.isTv
                            onClicked: Qt.openUrlExternally("https://huggingface.co/" + repo)
                        }
                    }
                }
            }
        }
    }
}
