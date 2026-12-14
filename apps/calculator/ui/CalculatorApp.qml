import QtQuick
import FinnUI 1.0

// Calculator — Standard & Scientific calculator with frosted
// sidebar mode switcher, memory register, keyboard entry, and expression history.
FinnApplicationWindow {
    id: win
    width: FinnLaunchWidth > 0 ? FinnLaunchWidth : 760
    sidebarWidthOverride: 186
    height: FinnLaunchHeight > 0 ? FinnLaunchHeight : 540
    appTitle: qsTranslate("FinnOS", "Calculator")
    pageTitle: activeNavId === "scientific" ? qsTranslate("FinnOS", "Scientific") : (activeNavId === "history" ? qsTranslate("FinnOS", "History") : qsTranslate("FinnOS", "Standard"))
    activeNavId: "standard"
    showSidebarSearch: false
    property string lastKeypadMode: "standard"

    navItems: [
        { id: "standard", label: qsTranslate("FinnOS", "Standard"), icon: "grid", section: "mode" },
        { id: "scientific", label: qsTranslate("FinnOS", "Scientific"), icon: "code-01", section: "mode" },
        { id: "history", label: qsTranslate("FinnOS", "History"), icon: "activity", section: "tape" }
    ]

    onActiveNavIdChanged: {
        if (activeNavId === "standard" || activeNavId === "scientific") {
            lastKeypadMode = activeNavId
            Qt.callLater(function() { keypad.forceActiveFocus() })
        }
    }

    headerActions: [
        FinnBadge {
            visible: CalcCtrl.hasMemory
            height: 26
            text: "M: " + CalcCtrl.memoryText
            tone: CalcCtrl.hasMemory ? "accent" : "neutral"
        },
        FinnButton {
            text: "MC"
            implicitHeight: 26
            onClicked: {
                CalcCtrl.memoryClear()
                if (keypad.visible) keypad.forceActiveFocus()
            }
        },
        FinnButton {
            text: "MR"
            implicitHeight: 26
            onClicked: {
                CalcCtrl.memoryRecall()
                if (keypad.visible) keypad.forceActiveFocus()
            }
        },
        FinnButton {
            text: "M+"
            implicitHeight: 26
            onClicked: {
                if (!CalcCtrl.memoryAdd()) {
                    win.showToast(qsTranslate("FinnOS", "Cannot store error or overflow in memory"), "warning")
                }
                if (keypad.visible) keypad.forceActiveFocus()
            }
        }
    ]

    // Standard & Scientific Keypad View
    Column {
        id: keypad
        visible: win.activeNavId !== "history"
        anchors.fill: parent
        readonly property bool compact: height < (scientific.visible ? 454 : 370)
        spacing: compact ? 6 : 12
        focus: true

        Keys.onPressed: (ev) => {
            if (ev.modifiers & (Qt.ControlModifier | Qt.AltModifier | Qt.MetaModifier)) return
            if (ev.text.length === 1 && ev.text >= "0" && ev.text <= "9") {
                CalcCtrl.pressDigit(ev.text)
                ev.accepted = true
            } else if (ev.text === ".") {
                CalcCtrl.pressDigit(".")
                ev.accepted = true
            } else if (ev.text === "+") {
                CalcCtrl.applyOp("+")
                ev.accepted = true
            } else if (ev.text === "-") {
                CalcCtrl.applyOp("−")
                ev.accepted = true
            } else if (ev.text === "*") {
                CalcCtrl.applyOp("×")
                ev.accepted = true
            } else if (ev.text === "/") {
                CalcCtrl.applyOp("÷")
                ev.accepted = true
            } else if (ev.text === "^") {
                CalcCtrl.applyOp("^")
                ev.accepted = true
            } else if (ev.text === "%") {
                CalcCtrl.applyUnary("%")
                ev.accepted = true
            } else if (ev.key === Qt.Key_Return || ev.key === Qt.Key_Enter || ev.text === "=") {
                CalcCtrl.evaluate()
                ev.accepted = true
            } else if (ev.key === Qt.Key_Backspace) {
                CalcCtrl.backspace()
                ev.accepted = true
            } else if (ev.key === Qt.Key_Escape || ev.key === Qt.Key_Delete || ev.text === "c" || ev.text === "C") {
                CalcCtrl.clearAll()
                ev.accepted = true
            }
        }

        Item {
            width: parent.width
            id: readout
            height: keypad.compact ? 76 : 116

            Column {
                anchors.fill: parent
                anchors.margins: keypad.compact ? 8 : 16
                spacing: 4

                Text {
                    width: parent.width
                    horizontalAlignment: Text.AlignRight
                    text: CalcCtrl.exprText
                    color: FinnTheme.mute
                    font.family: FinnTheme.fontMono
                    font.pixelSize: 13
                    elide: Text.ElideLeft
                }

                Text {
                    width: parent.width
                    horizontalAlignment: Text.AlignRight
                    text: CalcCtrl.display
                    color: CalcCtrl.hasError ? FinnTheme.danger : FinnTheme.ink
                    font.family: FinnTheme.fontMono
                    font.pixelSize: keypad.compact ? 34 : 50
                    minimumPixelSize: 18
                    fontSizeMode: Text.HorizontalFit
                    font.weight: Font.Medium
                    elide: Text.ElideLeft
                }
            }
        }

        // Scientific Function Strip
        Grid {
            id: scientific
            visible: win.activeNavId === "scientific"
            width: parent.width
            columns: 5
            columnSpacing: 8
            rowSpacing: keypad.compact ? 4 : 8
            readonly property real bw: (width - 32) / 5

            Repeater {
                model: ["sin", "cos", "tan", "ln", "log", "√", "x²", "1/x", "π", "e"]
                delegate: FinnButton {
                    width: parent.bw
                    implicitHeight: keypad.compact ? 26 : 36
                    text: modelData
                    onClicked: {
                        CalcCtrl.applyUnary(modelData)
                        keypad.forceActiveFocus()
                    }
                }
            }
        }

        // Core 4x5 Keypad
        Grid {
            width: parent.width
            height: parent.height - readout.height - keypad.spacing
                    - (scientific.visible ? scientific.height + keypad.spacing : 0)
            columns: 4
            columnSpacing: 8
            rowSpacing: keypad.compact ? 4 : 8
            readonly property real bw: (width - 24) / 4
            readonly property real bh: Math.max(1, (height - 4 * rowSpacing) / 5)

            Repeater {
                model: [
                    { t: "C", kind: "clear" }, { t: "⌫", kind: "bs" }, { t: "%", kind: "unary" }, { t: "÷", kind: "op" },
                    { t: "7", kind: "num" },   { t: "8", kind: "num" }, { t: "9", kind: "num" },   { t: "×", kind: "op" },
                    { t: "4", kind: "num" },   { t: "5", kind: "num" }, { t: "6", kind: "num" },   { t: "−", kind: "op" },
                    { t: "1", kind: "num" },   { t: "2", kind: "num" }, { t: "3", kind: "num" },   { t: "+", kind: "op" },
                    { t: "±", kind: "unary" }, { t: "0", kind: "num" }, { t: ".", kind: "num" },   { t: "=", kind: "eq" }
                ]
                delegate: FinnButton {
                    width: parent.bw
                    implicitHeight: parent.bh
                    text: ""
                    Accessible.name: modelData.t
                    radius: Math.min(20, height / 3)
                    Text {
                        anchors.centerIn: parent
                        text: modelData.t
                        font.family: FinnTheme.fontFamily
                        font.pixelSize: Math.min(26, Math.max(15, parent.height * 0.46))
                        font.weight: modelData.kind === "num" ? Font.Normal : Font.Medium
                        color: modelData.kind === "eq" ? "white"
                            : modelData.kind === "op" ? FinnTheme.accent
                            : modelData.kind === "num" ? FinnTheme.ink : FinnTheme.dim
                    }
                    variant: modelData.kind === "eq" ? "primary" : "secondary"
                    onClicked: {
                        if (modelData.kind === "num") CalcCtrl.pressDigit(modelData.t)
                        else if (modelData.kind === "op") CalcCtrl.applyOp(modelData.t)
                        else if (modelData.kind === "unary") CalcCtrl.applyUnary(modelData.t)
                        else if (modelData.kind === "clear") CalcCtrl.clearAll()
                        else if (modelData.kind === "bs") CalcCtrl.backspace()
                        else if (modelData.kind === "eq") CalcCtrl.evaluate()
                        keypad.forceActiveFocus()
                    }
                }
            }
        }
    }

    // Calculation History Tape
    FinnCard {
        visible: win.activeNavId === "history"
        anchors.fill: parent
        radius: FinnTheme.radiusLg

        ListView {
            visible: CalcCtrl.historyList.length > 0
            anchors.fill: parent
            anchors.margins: 12
            model: CalcCtrl.historyList
            spacing: 4
            clip: true

            delegate: Rectangle {
                width: ListView.view.width
                height: 36
                radius: FinnTheme.radiusMd
                color: histMa.containsPress ? FinnTheme.surfacePressed
                     : (histMa.containsMouse ? FinnTheme.surfaceHover : FinnTheme.surfaceCanvas)
                Behavior on color {
                    enabled: !FinnTheme.reducedMotion
                    ColorAnimation { duration: FinnTheme.motionHoverIn; easing.type: Easing.OutCubic }
                }

                Text {
                    anchors.verticalCenter: parent.verticalCenter
                    anchors.left: parent.left
                    anchors.leftMargin: 12
                    anchors.right: parent.right
                    anchors.rightMargin: 12
                    elide: Text.ElideLeft
                    text: modelData
                    color: FinnTheme.ink
                    font.family: FinnTheme.fontMono
                    font.pixelSize: 13
                }

                MouseArea {
                    id: histMa
                    anchors.fill: parent
                    hoverEnabled: true
                    cursorShape: Qt.PointingHandCursor
                    onClicked: {
                        if (CalcCtrl.recallHistory(index)) {
                            win.activeNavId = win.lastKeypadMode
                            Qt.callLater(function() { keypad.forceActiveFocus() })
                        } else {
                            win.showToast(qsTranslate("FinnOS", "Cannot recall an error result"), "warning")
                        }
                    }
                }
            }
        }

        FinnEmptyState {
            visible: CalcCtrl.historyList.length === 0
            anchors.fill: parent
            iconName: "activity"
            headline: qsTranslate("FinnOS", "No calculations yet")
        }
    }
}
