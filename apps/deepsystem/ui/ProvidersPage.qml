import QtQuick.Controls as Controls
import QtQuick
import QtQuick.Layouts
import FinnUI 1.0

// Providers settings: choose between managed local GGUF (empty endpoint) and
// any OpenAI-compatible /v1 API endpoint with presets and session-only API key.
Flickable {
    id: root
    property var hostWindow: null
    property string draftEndpoint: ""
    property string draftModel: ""
    property string draftApiKey: ""
    property string draftModelPath: ""
    property bool isMobile: false
    property bool isTv: false

    signal endpointEdited(string value)
    signal modelEdited(string value)
    signal apiKeyEdited(string value)
    signal chooseModelRequested()
    signal openModelsRequested()
    signal saveRequested()

    readonly property bool isLocalMode: (draftEndpoint || "").trim().length === 0
    readonly property real pageMaxWidth: isTv ? 880 : 680
    readonly property int pageInset: isTv ? 24 : (isMobile ? 8 : 16)

    property bool custom: false

    function fileBaseName(path) {
        var s = (path || "").trim()
        if (s.length === 0) return ""
        var slash = Math.max(s.lastIndexOf("/"), s.lastIndexOf("\\"))
        return slash >= 0 ? s.slice(slash + 1) : s
    }

    contentWidth: width
    contentHeight: contentCol.implicitHeight + pageInset * 2
    clip: true
    boundsBehavior: Flickable.DragOverBounds

    Column {
        id: contentCol
        width: Math.min(root.width - root.pageInset * 2, root.pageMaxWidth)
        anchors.horizontalCenter: parent.horizontalCenter
        y: root.pageInset
        spacing: root.isTv ? 22 : 16

        SectionCard {
            title: "Connection"
            innerPadding: 14
            Column {
                width: parent.width
                spacing: 14
                Controls.ComboBox {
                    id: service
                    width: parent.width
                    Accessible.name: "Provider"
                    textRole: "label"
                    model: presets
                    currentIndex: {
                        const index = presets.findIndex(p => p.url === root.draftEndpoint.trim())
                        return index < 0 ? presets.length - 1 : index
                    }
                    onActivated: function(index) {
                        if (index === presets.length - 1) {
                            root.custom = true
                            endpointField.focusField()
                        } else {
                            root.custom = false
                            root.endpointEdited(presets[index].url)
                        }
                    }
                    displayText: root.custom ? "Custom" : currentText
                    palette.button: FinnTheme.surfaceInput
                    palette.buttonText: FinnTheme.ink
                    palette.window: FinnTheme.tile
                    palette.text: FinnTheme.ink
                    palette.base: FinnTheme.tile
                    palette.highlight: FinnTheme.accent
                    palette.highlightedText: "white"
                        readonly property var presets: [
                            { label: "On Device",  url: "" },
                            { label: "OpenAI",      url: "https://api.openai.com/v1" },
                            { label: "Ollama",      url: "http://127.0.0.1:11434/v1" },
                            { label: "LM Studio",   url: "http://127.0.0.1:1234/v1" },
                            { label: "OpenRouter",  url: "https://openrouter.ai/api/v1" },
                            { label: "OpenCode Zen", url: "https://opencode.ai/zen/v1" },
                            { label: "OpenCode Go", url: "https://opencode.ai/zen/go/v1" },
                            { label: "NVIDIA NIM", url: "https://integrate.api.nvidia.com/v1" },
                            { label: "Command Code (MOAT/GOAT+)", url: "https://api.commandcode.ai/provider/v1" },
                            { label: "Groq",        url: "https://api.groq.com/openai/v1" },
                            { label: "Together",    url: "https://api.together.xyz/v1" },
                            { label: "AI API (aiapi.network)", url: "https://api.aiapi.network/v1" },
                            { label: "Custom", url: null }
                        ]

                }
                RowLayout {
                    width: parent.width
                    visible: root.isLocalMode && !root.custom
                    Text {
                        Layout.fillWidth: true
                        text: root.fileBaseName(root.draftModelPath) || "No model selected"
                        textFormat: Text.PlainText
                        font.family: FinnTheme.fontFamily
                        color: FinnTheme.dim
                        elide: Text.ElideMiddle
                    }
                    FinnButton {
                        text: "Models"
                        onClicked: root.openModelsRequested()
                    }
                }
            }
        }

        SectionCard {
            visible: !root.isLocalMode || root.custom
            title: "API"
            innerPadding: 14
            Column {
                width: parent.width
                spacing: 14
                // API Base URL
                Column {
                    width: parent.width
                    spacing: 5

                    Text {
                        text: "Base URL"
                        color: FinnTheme.ink
                        font.family: FinnTheme.fontFamily
                        font.pixelSize: root.isTv ? 16 : 12
                        font.weight: Font.Medium
                    }

                    FormField {
                        id: endpointField
                        width: parent.width
                        monospace: true
                        text: root.draftEndpoint
                        placeholder: "https://example.com/v1"
                        tvMode: root.isTv
                        hostWindow: root.hostWindow
                        onEdited: (val) => root.endpointEdited(val)
                        onSubmitted: root.saveRequested()
                    }
                }

                // Remote Model ID
                Column {
                    width: parent.width
                    spacing: 5

                    Text {
                        text: "Model ID"
                        color: FinnTheme.ink
                        font.family: FinnTheme.fontFamily
                        font.pixelSize: root.isTv ? 16 : 12
                        font.weight: Font.Medium
                    }

                    FormField {
                        width: parent.width
                        monospace: true
                        text: root.draftModel
                        placeholder: "Model ID"
                        tvMode: root.isTv
                        hostWindow: root.hostWindow
                        onEdited: (val) => root.modelEdited(val)
                        onSubmitted: root.saveRequested()
                    }
                }

                // API Key (session-only)
                Column {
                    width: parent.width
                    spacing: 5

                    RowLayout {
                        width: parent.width
                        spacing: 6

                        Text {
                            text: "API Key"
                            color: FinnTheme.ink
                            font.family: FinnTheme.fontFamily
                            font.pixelSize: root.isTv ? 16 : 12
                            font.weight: Font.Medium
                        }

                        FinnBadge {
                            text: "Session only"
                            tone: "neutral"
                        }

                        Item { Layout.fillWidth: true }
                    }

                    FormField {
                        width: parent.width
                        secret: true
                        monospace: true
                        text: root.draftApiKey
                        placeholder: "Optional"
                        tvMode: root.isTv
                        hostWindow: root.hostWindow
                        onEdited: (val) => root.apiKeyEdited(val)
                        onSubmitted: root.saveRequested()
                    }

                    Text {
                        width: parent.width
                        text: "Changing providers clears this chat and key."
                        color: FinnTheme.mute
                        font.family: FinnTheme.fontFamily
                        font.pixelSize: root.isTv ? 13 : 11
                        wrapMode: Text.WordWrap
                    }
                }
            }
        }

    }
}
