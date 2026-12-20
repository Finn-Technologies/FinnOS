import QtQuick
import QtQuick.Layouts
import FinnUI 1.0
import FinnTerminal 1.0

// Terminal — Quiet, native tabbed terminal with translucent glass surface,
// multi-tab PTY sessions, optional split pane, and minimal chrome.
FinnApplicationWindow {
    id: win
    width: FinnLaunchWidth > 0 ? FinnLaunchWidth : 880
    height: FinnLaunchHeight > 0 ? FinnLaunchHeight : 540
    appTitle: qsTranslate("FinnOS", "Terminal")
    pageTitle: ""
    navItems: []
    showSidebarSearch: false
    fullBleedContent: true
    windowContentColor: FinnTheme.withAlpha(FinnTheme.bone, FinnTheme.dark ? 0.80 : 0.95)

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
        var selection = termItem.selectedText || ""
        var items = win.assistantReadOnlyMenuItems(selection).concat([
            { id: "copy", label: qsTranslate("FinnOS", "Copy"), shortcut: "Ctrl+Shift+C", enabled: termItem.hasSelection },
            { id: "paste", label: qsTranslate("FinnOS", "Paste"), shortcut: "Ctrl+Shift+V" },
            { id: "select_all", label: qsTranslate("FinnOS", "Select All") },
            { separator: true },
            { id: "new_tab", label: qsTranslate("FinnOS", "New Tab"), icon: "plus", shortcut: "Ctrl+Shift+T" },
            { id: "split", label: win.splitView ? qsTranslate("FinnOS", "Close Split") : qsTranslate("FinnOS", "Split Pane"), shortcut: "Ctrl+Shift+D" },
            { separator: true },
            { id: "clear", label: qsTranslate("FinnOS", "Clear"), shortcut: "Ctrl+Shift+K" }
        ])
        win.showContextMenuFor(termItem, localX, localY, items, function(act) {
            if (win.handleReadOnlyAssistantAction(act, selection)) return
            if (act === "copy") termItem.copySelection()
            else if (act === "paste") termItem.pasteClipboard()
            else if (act === "select_all") termItem.selectAll()
            else if (act === "new_tab") win.addTab()
            else if (act === "split") win.splitView = !win.splitView
            else if (act === "clear") termItem.clearScreen()
        })
    }

    Shortcut { sequence: "Ctrl+Shift+T"; onActivated: win.addTab() }
    Shortcut { sequence: "Ctrl+Shift+W"; onActivated: win.closeTab(win.activeTabIndex) }
    Shortcut { sequence: "Ctrl+Shift+D"; onActivated: win.splitView = !win.splitView }
    Shortcut {
        sequence: "Ctrl+Shift+K"
        onActivated: {
            const item = termRepeater.itemAt(win.activeTabIndex)
            if (item) item.clearScreen()
        }
    }
    Shortcut { sequence: "Ctrl+="; onActivated: win.termFontSize = Math.min(24, win.termFontSize + 1) }
    Shortcut { sequence: "Ctrl+-"; onActivated: win.termFontSize = Math.max(9, win.termFontSize - 1) }
    Shortcut { sequence: "Ctrl+0"; onActivated: win.termFontSize = 13 }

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

        // Unified Top Tab Strip (clears floating window controls on right)
        Item {
            id: tabBar
            width: parent.width
            height: 38

            Rectangle {
                anchors.fill: parent
                color: FinnTheme.withAlpha(FinnTheme.ink, FinnTheme.dark ? 0.04 : 0.03)
            }

            MouseArea {
                anchors.fill: parent
                onPressed: win.startSystemMove()
                onDoubleClicked: win.toggleMaximize()
            }

            RowLayout {
                anchors.fill: parent
                anchors.leftMargin: 10
                anchors.rightMargin: win.isMobile || win.isTv ? 10 : 102
                spacing: 6

                // Tab strip
                Row {
                    Layout.fillWidth: true
                    Layout.alignment: Qt.AlignVCenter
                    spacing: 3
                    clip: true

                    Repeater {
                        model: tabsModel
                        delegate: Item {
                            readonly property bool isSel: index === win.activeTabIndex
                            width: Math.min(184, Math.max(92, tabLabel.implicitWidth + 44))
                            height: 26

                            FinnSquircle {
                                anchors.fill: parent
                                radius: 7
                                color: isSel
                                    ? FinnTheme.withAlpha(FinnTheme.tile, FinnTheme.dark ? 0.90 : 0.96)
                                    : (tabMa.containsMouse ? FinnTheme.withAlpha(FinnTheme.ink, 0.06) : "transparent")
                                borderColor: isSel ? FinnTheme.hairSoft : "transparent"
                                borderWidth: isSel ? 0.6 : 0
                                specularRim: false
                            }

                            MouseArea {
                                id: tabMa
                                anchors.fill: parent
                                hoverEnabled: true
                                cursorShape: Qt.PointingHandCursor
                                onClicked: win.activeTabIndex = index
                            }

                            RowLayout {
                                anchors.fill: parent
                                anchors.leftMargin: 10
                                anchors.rightMargin: 6
                                spacing: 4

                                Text {
                                    id: tabLabel
                                    Layout.fillWidth: true
                                    text: model.label
                                    color: isSel ? FinnTheme.ink : FinnTheme.dim
                                    font.family: FinnTheme.fontFamily
                                    font.pixelSize: 12
                                    font.weight: isSel ? Font.Medium : Font.Normal
                                    elide: Text.ElideRight
                                }

                                Item {
                                    Layout.preferredWidth: 16
                                    Layout.preferredHeight: 16
                                    visible: tabsModel.count > 1 && (isSel || tabMa.containsMouse || closeMa.containsMouse)

                                    Rectangle {
                                        anchors.fill: parent
                                        radius: 4
                                        color: closeMa.containsPress ? FinnTheme.withAlpha(FinnTheme.ink, 0.16)
                                             : (closeMa.containsMouse ? FinnTheme.withAlpha(FinnTheme.ink, 0.10) : "transparent")
                                    }

                                    FinnIcon {
                                        anchors.centerIn: parent
                                        name: "x"
                                        size: 10
                                        tint: closeMa.containsMouse ? FinnTheme.ink : FinnTheme.mute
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

                    FinnIconButton {
                        iconName: "plus"
                        buttonSize: 26
                        iconSize: 13
                        anchors.verticalCenter: parent.verticalCenter
                        onClicked: win.addTab()
                    }
                }

                // Quiet right-side toolbar actions (collapses gracefully on narrow widths)
                Row {
                    visible: tabBar.width >= 480
                    Layout.alignment: Qt.AlignVCenter
                    spacing: 2

                    FinnIconButton {
                        iconName: "columns"
                        buttonSize: 26
                        iconSize: 14
                        active: win.splitView
                        onClicked: win.splitView = !win.splitView
                    }

                    FinnIconButton {
                        visible: tabBar.width >= 560
                        iconName: "zoom-out"
                        buttonSize: 26
                        iconSize: 13
                        onClicked: win.termFontSize = Math.max(9, win.termFontSize - 1)
                    }

                    FinnIconButton {
                        visible: tabBar.width >= 560
                        iconName: "zoom-in"
                        buttonSize: 26
                        iconSize: 13
                        onClicked: win.termFontSize = Math.min(24, win.termFontSize + 1)
                    }

                    FinnIconButton {
                        iconName: "trash"
                        buttonSize: 26
                        iconSize: 13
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
                color: FinnTheme.hairSoft
            }
        }

        // Terminal Viewport
        Row {
            width: parent.width
            height: parent.height - tabBar.height
            spacing: 0

            Item {
                width: win.splitView ? Math.floor(parent.width * 0.5) : parent.width
                height: parent.height

                Repeater {
                    id: termRepeater
                    model: tabsModel
                    delegate: FinnTerminalView {
                        anchors.fill: parent
                        anchors.margins: 10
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
                width: win.splitView ? (parent.width - Math.floor(parent.width * 0.5) - 1) : 0
                height: parent.height

                FinnTerminalView {
                    id: splitTermView
                    anchors.fill: parent
                    anchors.margins: 10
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

    // Close confirmation sheet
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
            color: FinnTheme.withAlpha("#000000", 0.36)
        }

        MouseArea {
            anchors.fill: parent
            acceptedButtons: Qt.LeftButton | Qt.RightButton
            onClicked: win.confirmCloseOpen = false
        }

        FinnSquircle {
            anchors.centerIn: parent
            width: Math.min(340, parent.width - 40)
            height: confirmCol.implicitHeight + 40
            radius: FinnTheme.radiusLg
            color: FinnTheme.bone
            borderColor: FinnTheme.hair
            borderWidth: 0.75
            shadow: true
            shadowAlpha: 36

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
                spacing: 10

                Text {
                    text: qsTranslate("FinnOS", "Close Terminal?")
                    color: FinnTheme.ink
                    font.family: FinnTheme.fontFamily
                    font.pixelSize: 15
                    font.weight: Font.DemiBold
                }

                Text {
                    width: parent.width
                    text: {
                        const n = tabsModel.count + (win.splitView ? 1 : 0)
                        return qsTranslate("FinnOS", "%1 active sessions will be closed.").arg(n)
                    }
                    color: FinnTheme.dim
                    font.family: FinnTheme.fontFamily
                    font.pixelSize: 13
                    lineHeight: 1.4
                    wrapMode: Text.WordWrap
                }

                Item { width: 1; height: 6 }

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
