import QtQuick
import FinnUI 1.0
import FinnTerminal 1.0

// Terminal — Full-space KDE Konsole-style tabbed terminal (NO sidebar).
// Translucent themed glass window over real-time compositor backdrop blur,
// with multi-tab persistent PTY sessions and integrated top tab strip.
FinnApplicationWindow {
    id: win
    width: FinnLaunchWidth > 0 ? FinnLaunchWidth : 880
    height: FinnLaunchHeight > 0 ? FinnLaunchHeight : 540
    appTitle: qsTranslate("FinnOS", "Terminal")
    pageTitle: ""
    navItems: []
    showSidebarSearch: false
    fullBleedContent: true
    windowContentColor: FinnTheme.withAlpha(FinnTheme.bone, FinnTheme.dark ? 0.78 : 0.94)

    property int nextTabId: 2
    property int activeTabIndex: 0
    property int termFontSize: 13
    property bool splitView: false
    property bool confirmCloseOpen: false
    property bool forceClose: false

    onClosing: function(close) {
        if (!forceClose && (tabsModel.count > 1 || splitView)) {
            close.accepted = false
            confirmCloseOpen = true
            confirmCloseOverlay.forceActiveFocus()
        }
    }

    function openTermContextMenu(termItem, localX, localY) {
        win.showContextMenuFor(termItem, localX, localY, [
            { id: "copy", label: qsTranslate("FinnOS", "Copy"), shortcut: "Ctrl+Shift+C", enabled: termItem.hasSelection },
            { id: "paste", label: qsTranslate("FinnOS", "Paste"), shortcut: "Ctrl+Shift+V" },
            { id: "select_all", label: qsTranslate("FinnOS", "Select All") },
            { separator: true },
            { id: "new_tab", label: qsTranslate("FinnOS", "New Tab"), icon: "plus", shortcut: "Ctrl+Shift+T" },
            { id: "split", label: win.splitView ? qsTranslate("FinnOS", "Unsplit View") : qsTranslate("FinnOS", "Split View") },
            { separator: true },
            { id: "clear", label: qsTranslate("FinnOS", "Clear Terminal") }
        ], function(act) {
            if (act === "copy") termItem.copySelection()
            else if (act === "paste") termItem.pasteClipboard()
            else if (act === "select_all") termItem.selectAll()
            else if (act === "new_tab") win.addTab()
            else if (act === "split") win.splitView = !win.splitView
            else if (act === "clear") termItem.clearScreen()
        })
    }

    Shortcut {
        sequence: "Ctrl+Shift+T"
        onActivated: win.addTab()
    }
    Shortcut {
        sequence: "Ctrl+Shift+W"
        onActivated: win.closeTab(win.activeTabIndex)
    }

    ListModel {
        id: tabsModel
        ListElement { tabId: 1; label: qsTranslate("FinnOS", "Shell 1") }
    }

    function addTab() {
        const id = nextTabId++
        tabsModel.append({ tabId: id, label: "Shell " + id })
        activeTabIndex = tabsModel.count - 1
    }

    function closeTab(idx) {
        if (tabsModel.count <= 1) {
            win.close()
            return
        }
        tabsModel.remove(idx)
        if (activeTabIndex >= tabsModel.count) {
            activeTabIndex = tabsModel.count - 1
        }
    }

    Column {
        anchors.fill: parent
        spacing: 0

        // Integrated KDE Konsole-style Top Tab Bar (sits cleanly left of floating WindowOptions pill)
        Item {
            id: tabBar
            width: parent.width
            height: 40

            Rectangle {
                anchors.fill: parent
                color: FinnTheme.withAlpha(FinnTheme.ink, 0.12)
                opacity: 0.25
            }

            Row {
                anchors.left: parent.left
                anchors.leftMargin: 10
                anchors.right: tabActions.left
                anchors.rightMargin: 8
                anchors.verticalCenter: parent.verticalCenter
                spacing: 4
                clip: true

                Repeater {
                    model: tabsModel
                    delegate: Item {
                        width: Math.min(168, Math.max(96, tabLabel.implicitWidth + 46))
                        height: 28
                        readonly property bool isSel: index === win.activeTabIndex

                        FinnSquircle {
                            anchors.fill: parent
                            radius: 8
                            color: isSel ? FinnTheme.withAlpha(FinnTheme.ink, 0.14) : (tabMa.containsMouse ? FinnTheme.withAlpha(FinnTheme.ink, 0.08) : "transparent")
                            borderColor: isSel ? FinnTheme.hair : "transparent"
                            borderWidth: isSel ? 0.6 : 0
                        }

                        MouseArea {
                            id: tabMa
                            anchors.fill: parent
                            hoverEnabled: true
                            cursorShape: Qt.PointingHandCursor
                            onClicked: win.activeTabIndex = index
                        }

                        Row {
                            anchors.fill: parent
                            anchors.leftMargin: 10
                            anchors.rightMargin: 6
                            spacing: 6

                            Rectangle {
                                width: 6
                                height: 6
                                radius: 3
                                color: isSel ? FinnTheme.accent : FinnTheme.mute
                                anchors.verticalCenter: parent.verticalCenter
                            }

                            Text {
                                id: tabLabel
                                text: model.label
                                color: isSel ? FinnTheme.ink : FinnTheme.dim
                                font.family: FinnTheme.fontFamily
                                font.pixelSize: 12
                                font.weight: isSel ? Font.Medium : Font.Normal
                                elide: Text.ElideRight
                                width: Math.max(40, parent.width - 30)
                                anchors.verticalCenter: parent.verticalCenter
                            }

                            Item {
                                width: 18
                                height: 18
                                anchors.verticalCenter: parent.verticalCenter
                                visible: tabsModel.count > 1

                                Rectangle {
                                    anchors.fill: parent
                                    radius: 4
                                    color: closeMa.containsPress ? FinnTheme.withAlpha(FinnTheme.ink, 0.16)
                                         : (closeMa.containsMouse ? FinnTheme.withAlpha(FinnTheme.ink, 0.10) : "transparent")
                                }

                                FinnIcon {
                                    anchors.centerIn: parent
                                    name: "x"
                                    size: 11
                                    tint: closeMa.containsMouse ? FinnTheme.ink : FinnTheme.dim
                                }

                                MouseArea {
                                    id: closeMa
                                    anchors.fill: parent
                                    hoverEnabled: true
                                    cursorShape: Qt.PointingHandCursor
                                    onClicked: win.closeTab(index)
                                }
                            }
                        }
                    }
                }

                // New Tab (+) button
                Item {
                    width: 28
                    height: 28
                    anchors.verticalCenter: parent.verticalCenter

                    FinnSquircle {
                        anchors.fill: parent
                        radius: FinnTheme.radiusSm
                        color: addMa.containsPress ? FinnTheme.withAlpha(FinnTheme.ink, 0.20)
                             : (addMa.containsMouse ? FinnTheme.withAlpha(FinnTheme.ink, 0.12) : "transparent")
                        borderWidth: 0
                    }

                    FinnIcon {
                        anchors.centerIn: parent
                        name: "plus"
                        size: 14
                        tint: addMa.containsMouse ? FinnTheme.ink : FinnTheme.dim
                    }

                    MouseArea {
                        id: addMa
                        anchors.fill: parent
                        hoverEnabled: true
                        cursorShape: Qt.PointingHandCursor
                        onClicked: win.addTab()
                    }
                }
            }

            // Compact split, font & clear controls right next to the floating WindowOptions pill
            Row {
                id: tabActions
                anchors.right: parent.right
                anchors.rightMargin: 104
                anchors.verticalCenter: parent.verticalCenter
                spacing: 4

                Rectangle {
                    width: splitLbl.implicitWidth + 12
                    height: 24
                    radius: FinnTheme.radiusSm
                    color: splitMa.containsPress ? FinnTheme.withAlpha(FinnTheme.ink, 0.16)
                         : (splitMa.containsMouse ? FinnTheme.withAlpha(FinnTheme.ink, 0.08) : "transparent")
                    anchors.verticalCenter: parent.verticalCenter
                    Text {
                        id: splitLbl
                        anchors.centerIn: parent
                        text: win.splitView ? qsTranslate("FinnOS", "Unsplit") : qsTranslate("FinnOS", "Split")
                        color: win.splitView ? FinnTheme.on : FinnTheme.dim
                        font.family: FinnTheme.fontFamily
                        font.pixelSize: 11
                        font.weight: win.splitView ? Font.Medium : Font.Normal
                    }
                    MouseArea {
                        id: splitMa
                        anchors.fill: parent
                        hoverEnabled: true
                        cursorShape: Qt.PointingHandCursor
                        onClicked: win.splitView = !win.splitView
                    }
                }

                Rectangle {
                    width: 26
                    height: 24
                    radius: FinnTheme.radiusSm
                    color: decMa.containsPress ? FinnTheme.withAlpha(FinnTheme.ink, 0.16)
                         : (decMa.containsMouse ? FinnTheme.withAlpha(FinnTheme.ink, 0.08) : "transparent")
                    anchors.verticalCenter: parent.verticalCenter
                    Text {
                        anchors.centerIn: parent
                        text: "A-"
                        color: decMa.containsMouse ? FinnTheme.ink : FinnTheme.dim
                        font.family: FinnTheme.fontFamily
                        font.pixelSize: 11
                    }
                    MouseArea {
                        id: decMa
                        anchors.fill: parent
                        hoverEnabled: true
                        cursorShape: Qt.PointingHandCursor
                        onClicked: win.termFontSize = Math.max(9, win.termFontSize - 1)
                    }
                }

                Rectangle {
                    width: 26
                    height: 24
                    radius: FinnTheme.radiusSm
                    color: incMa.containsPress ? FinnTheme.withAlpha(FinnTheme.ink, 0.16)
                         : (incMa.containsMouse ? FinnTheme.withAlpha(FinnTheme.ink, 0.08) : "transparent")
                    anchors.verticalCenter: parent.verticalCenter
                    Text {
                        anchors.centerIn: parent
                        text: "A+"
                        color: incMa.containsMouse ? FinnTheme.ink : FinnTheme.dim
                        font.family: FinnTheme.fontFamily
                        font.pixelSize: 11
                    }
                    MouseArea {
                        id: incMa
                        anchors.fill: parent
                        hoverEnabled: true
                        cursorShape: Qt.PointingHandCursor
                        onClicked: win.termFontSize = Math.min(24, win.termFontSize + 1)
                    }
                }

                Rectangle {
                    width: clearLbl.implicitWidth + 12
                    height: 24
                    radius: FinnTheme.radiusSm
                    color: clearMa.containsPress ? FinnTheme.withAlpha(FinnTheme.ink, 0.16)
                         : (clearMa.containsMouse ? FinnTheme.withAlpha(FinnTheme.ink, 0.08) : "transparent")
                    anchors.verticalCenter: parent.verticalCenter
                    Text {
                        id: clearLbl
                        anchors.centerIn: parent
                        text: qsTranslate("FinnOS", "Clear")
                        color: clearMa.containsMouse ? FinnTheme.ink : FinnTheme.dim
                        font.family: FinnTheme.fontFamily
                        font.pixelSize: 11
                    }
                    MouseArea {
                        id: clearMa
                        anchors.fill: parent
                        hoverEnabled: true
                        cursorShape: Qt.PointingHandCursor
                        onClicked: {
                            const item = termRepeater.itemAt(win.activeTabIndex)
                            if (item) item.clearScreen()
                        }
                    }
                }
            }

            Rectangle {
                anchors.left: parent.left
                anchors.right: parent.right
                anchors.bottom: parent.bottom
                height: 1
                color: FinnTheme.hair
            }
        }

        // Full-space Terminal Viewport (100% of remaining window area, with optional Konsole Split Pane)
        Row {
            width: parent.width
            height: parent.height - tabBar.height
            spacing: 0

            Item {
                width: win.splitView ? parent.width * 0.5 : parent.width
                height: parent.height

                Repeater {
                    id: termRepeater
                    model: tabsModel
                    delegate: FinnTerminalView {
                        anchors.fill: parent
                        anchors.margins: 8
                        visible: index === win.activeTabIndex
                        focus: index === win.activeTabIndex
                        foreground: FinnTheme.ink
                        accent: FinnTheme.accent
                        fontSize: win.termFontSize
                        Component.onCompleted: startShell(TerminalDirectory)
                        onContextMenuRequested: function(mx, my) {
                            win.openTermContextMenu(this, mx, my)
                        }
                        onTitleChanged: {
                            if (title.length > 0) {
                                tabsModel.setProperty(index, "label", title)
                            }
                        }
                    }
                }
            }

            Rectangle {
                visible: win.splitView
                width: 1
                height: parent.height
                color: FinnTheme.hair
            }

            Item {
                visible: win.splitView
                width: win.splitView ? (parent.width * 0.5 - 1) : 0
                height: parent.height

                FinnTerminalView {
                    id: splitTermView
                    anchors.fill: parent
                    anchors.margins: 8
                    fontSize: win.termFontSize
                    foreground: FinnTheme.ink
                    accent: FinnTheme.accent
                    property bool started: false
                    onVisibleChanged: {
                        if (visible && !started) {
                            started = true
                            startShell(TerminalDirectory)
                        }
                    }
                    onContextMenuRequested: function(mx, my) {
                        win.openTermContextMenu(splitTermView, mx, my)
                    }
                }
            }
        }
    }

    // Multi-tab close confirmation overlay (in-window modal matching FinnOS design)
    Item {
        id: confirmCloseOverlay
        anchors.fill: parent
        z: 70
        visible: win.confirmCloseOpen

        Keys.onEscapePressed: function(event) {
            if (win.confirmCloseOpen) {
                event.accepted = true
                win.confirmCloseOpen = false
            }
        }
        Keys.onReturnPressed: function(event) {
            if (win.confirmCloseOpen) {
                event.accepted = true
                win.forceClose = true
                win.confirmCloseOpen = false
                win.close()
            }
        }

        Rectangle {
            anchors.fill: parent
            color: "#88000000"
        }

        MouseArea {
            anchors.fill: parent
            acceptedButtons: Qt.LeftButton | Qt.RightButton
            onClicked: win.confirmCloseOpen = false
        }

        FinnSquircle {
            anchors.centerIn: parent
            width: Math.min(390, parent.width - 40)
            height: confirmCol.implicitHeight + 40
            radius: FinnTheme.radiusLg
            color: FinnTheme.tile
            borderColor: FinnTheme.hair
            borderWidth: 0.7
            shadow: true
            shadowAlpha: 44

            MouseArea {
                anchors.fill: parent
                onClicked: function(mouse) { mouse.accepted = true }
            }

            Column {
                id: confirmCol
                anchors.left: parent.left
                anchors.right: parent.right
                anchors.top: parent.top
                anchors.margins: 20
                spacing: 12

                Row {
                    spacing: 10
                    width: parent.width

                    FinnIcon {
                        name: "terminal"
                        size: 20
                        tint: FinnTheme.warning
                        anchors.verticalCenter: parent.verticalCenter
                    }

                    Text {
                        text: qsTranslate("FinnOS", "Close Terminal?")
                        color: FinnTheme.ink
                        font.family: FinnTheme.fontFamily
                        font.pixelSize: 15
                        font.weight: Font.Medium
                        anchors.verticalCenter: parent.verticalCenter
                    }
                }

                Text {
                    width: parent.width
                    text: {
                        const n = tabsModel.count + (win.splitView ? 1 : 0)
                        return qsTranslate("FinnOS", "There are %1 active terminal sessions open. Closing this window will end all of them.").arg(n)
                    }
                    color: FinnTheme.dim
                    font.family: FinnTheme.fontFamily
                    font.pixelSize: 13
                    lineHeight: 1.4
                    wrapMode: Text.WordWrap
                }

                Item { width: 1; height: 4 }

                Row {
                    anchors.right: parent.right
                    spacing: 8

                    FinnButton {
                        text: qsTranslate("FinnOS", "Cancel")
                        variant: "secondary"
                        onClicked: win.confirmCloseOpen = false
                    }

                    FinnButton {
                        text: qsTranslate("FinnOS", "Close All")
                        variant: "danger"
                        onClicked: {
                            win.forceClose = true
                            win.confirmCloseOpen = false
                            win.close()
                        }
                    }
                }
            }
        }
    }
}
