// Standalone suggestion dialog for a local Windows installer.
// Opened by finn-session when Files double-clicks a known .exe/.msi.
// It is its own centred window; the Store page is never loaded.

import QtQuick
import QtQuick.Window
import QtQuick.Layouts
import FinnUI 1.0

Window {
    id: win
    width: 480
    height: Math.min(cardContent.implicitHeight + 52,
                     (screen ? screen.height : 800) - 80)
    visible: false
    color: "transparent"
    flags: Qt.Dialog | Qt.FramelessWindowHint
    title: qsTranslate("FinnOS", "Windows Installer")

    readonly property var installTask: StoreCtrl.taskStates["__windows_installer__"] || ({})
    readonly property bool installing: (installTask.state || "").length > 0
    property string feedbackText: ""
    property string feedbackTone: "info"

    function centerOnScreen() {
        if (!win.screen) return
        win.x = Math.round((win.screen.width - win.width) / 2)
        win.y = Math.round((win.screen.height - win.height) / 2)
    }

    // Flatpak writes carriage-return progress output. The toast is a single
    // line, so keep the last error-like line instead of growing the card with
    // the whole terminal transcript.
    function sanitizeFeedback(raw) {
        const text = String(raw || "").replace(/\r/g, "\n")
        const lines = text.split("\n")
            .map(line => line.trim())
            .filter(line => line.length > 0)
        let result = ""
        for (let i = lines.length - 1; i >= 0; --i) {
            if (/error|failed|cannot|not available|denied/i.test(lines[i])) {
                result = lines[i]
                break
            }
        }
        if (!result.length && lines.length)
            result = lines[lines.length - 1]
        return result.length > 220 ? result.substring(0, 217) + "…" : result
    }

    Component.onCompleted: {
        centerOnScreen()
        visible = true
        requestActivate()
    }
    // The card grows when a wrapped note appears; keep the final dialog centred.
    onHeightChanged: centerOnScreen()
    onWidthChanged: centerOnScreen()

    Shortcut {
        // StandardKey.Cancel maps several bindings; this dialog only needs Esc.
        sequence: "Escape"
        onActivated: if (!win.installing) Qt.quit()
    }

    onClosing: function(close) {
        if (installing) {
            close.accepted = false
            return
        }
        Qt.quit()
    }

    Connections {
        target: StoreCtrl
        function onWindowsInstallerChanged() {
            if (!StoreCtrl.windowsInstallerOpen) Qt.quit()
        }
        function onToastRequested(message, severity) {
            win.feedbackText = win.sanitizeFeedback(message)
            win.feedbackTone = severity
        }
    }

    FinnSquircle {
        anchors.fill: parent
        anchors.margins: 8
        radius: FinnTheme.radiusLg
        color: FinnTheme.glass
        borderColor: FinnTheme.hair
        borderWidth: 0.75
        specularRim: true
        shadow: true
        shadowAlpha: 28
        backdropBlur: true

        MouseArea { anchors.fill: parent }

        ColumnLayout {
            id: cardContent
            anchors.left: parent.left
            anchors.right: parent.right
            anchors.top: parent.top
            anchors.margins: 20
            spacing: 12

            Text {
                text: qsTranslate("FinnOS", "Windows Installer")
                color: FinnTheme.ink
                font.family: FinnTheme.fontFamily
                font.pixelSize: 16
                font.weight: Font.DemiBold
            }

            FinnSquircle {
                Layout.fillWidth: true
                implicitHeight: bannerContent.implicitHeight + 22
                radius: FinnTheme.radiusMd
                color: StoreCtrl.windowsInstaller["class"] === "skip"
                           ? FinnTheme.withAlpha(FinnTheme.warning, 0.10)
                           : FinnTheme.withAlpha(FinnTheme.accent, 0.08)
                borderColor: FinnTheme.hairSoft
                borderWidth: 0.5
                specularRim: false

                ColumnLayout {
                    id: bannerContent
                    anchors.left: parent.left
                    anchors.right: parent.right
                    anchors.top: parent.top
                    anchors.margins: 12
                    spacing: 3

                    Text {
                        Layout.fillWidth: true
                        text: StoreCtrl.windowsInstaller.bannerTitle || ""
                        color: FinnTheme.ink
                        font.family: FinnTheme.fontFamily
                        font.pixelSize: 13
                        font.weight: Font.DemiBold
                        wrapMode: Text.WordWrap
                    }

                    Text {
                        Layout.fillWidth: true
                        text: StoreCtrl.windowsInstaller.bannerText || ""
                        color: FinnTheme.dim
                        font.family: FinnTheme.fontFamily
                        font.pixelSize: 12
                        lineHeight: 1.35
                        wrapMode: Text.WordWrap
                    }
                }
            }

            ColumnLayout {
                Layout.fillWidth: true
                spacing: 3

                Text {
                    Layout.fillWidth: true
                    text: {
                        const name = StoreCtrl.windowsInstaller.windowsName || ""
                        const repl = StoreCtrl.windowsInstaller.replacementName || ""
                        const cls = StoreCtrl.windowsInstaller["class"] || ""
                        const useful = cls !== "skip" && repl.length > 0 &&
                                       repl.toLowerCase() !== name.toLowerCase()
                        return useful ? name + "  →  " + repl : name
                    }
                    color: FinnTheme.ink
                    font.family: FinnTheme.fontFamily
                    font.pixelSize: 13
                    font.weight: Font.Medium
                    wrapMode: Text.WordWrap
                }

                Text {
                    Layout.fillWidth: true
                    text: StoreCtrl.windowsInstaller.filename || ""
                    color: FinnTheme.mute
                    font.family: FinnTheme.fontMono
                    font.pixelSize: 11
                    elide: Text.ElideMiddle
                }
            }

            Text {
                Layout.fillWidth: true
                visible: (StoreCtrl.windowsInstaller.note || "").length > 0
                         && StoreCtrl.windowsInstaller.note !== StoreCtrl.windowsInstaller.bannerText
                text: StoreCtrl.windowsInstaller.note || ""
                color: FinnTheme.dim
                font.family: FinnTheme.fontFamily
                font.pixelSize: 11
                wrapMode: Text.WordWrap
            }

            Text {
                Layout.fillWidth: true
                visible: !StoreCtrl.windowsInstaller.canRunWindows
                         && (StoreCtrl.windowsInstaller.runWindowsNote || "").length > 0
                text: StoreCtrl.windowsInstaller.runWindowsNote || ""
                color: FinnTheme.warning
                font.family: FinnTheme.fontFamily
                font.pixelSize: 11
                wrapMode: Text.WordWrap
            }

            Text {
                Layout.fillWidth: true
                visible: win.installing
                text: win.installTask.state || qsTranslate("FinnOS", "Installing…")
                color: FinnTheme.accent
                font.family: FinnTheme.fontFamily
                font.pixelSize: 11
                wrapMode: Text.WordWrap
            }

            Text {
                Layout.fillWidth: true
                visible: win.feedbackText.length > 0
                text: win.feedbackText
                color: win.feedbackTone === "error" ? FinnTheme.danger
                       : (win.feedbackTone === "warning" ? FinnTheme.warning : FinnTheme.dim)
                font.family: FinnTheme.fontFamily
                font.pixelSize: 11
                wrapMode: Text.WordWrap
            }

            RowLayout {
                Layout.fillWidth: true
                Layout.topMargin: 4
                spacing: 8

                Item { Layout.fillWidth: true }

                FinnButton {
                    text: qsTranslate("FinnOS", "Cancel")
                    variant: "secondary"
                    // Closing the process would kill the flatpak child.
                    enabled: !win.installing
                    onClicked: Qt.quit()
                }

                FinnButton {
                    text: qsTranslate("FinnOS", "Run Windows App")
                    variant: "secondary"
                    enabled: !win.installing && !!StoreCtrl.windowsInstaller.canRunWindows
                    onClicked: StoreCtrl.runWindowsInstaller()
                }

                FinnButton {
                    text: StoreCtrl.windowsInstaller.actionLabel || ""
                    variant: "primary"
                    visible: (StoreCtrl.windowsInstaller.actionLabel || "").length > 0
                    enabled: !win.installing
                    onClicked: {
                        if (StoreCtrl.windowsInstaller.actionKind === "install")
                            StoreCtrl.installWindowsSuggestion()
                        else
                            StoreCtrl.openWindowsSuggestion()
                    }
                }
            }
        }
    }
}
