import QtQuick
import FinnUI 1.0

// Exact Figma Spotlight Search (4:226):
// - Top floating pill 300x44 (5:16, r=pill)
// - Below: 350x228 frosted card (5:2, r=12) with Recommendations (up to 5 apps)
//   & Quick actions (2x2), switching seamlessly to live search + math results.
Column {
    id: root
    property bool shown: false
    property string queryText: ""
    property int selectedIndex: 0
    property string copiedMathTitle: ""

    readonly property bool hasQuery: queryText.trim().length > 0
    readonly property color hoverClear: FinnTheme.withAlpha(FinnTheme.surfaceHover, 0.0)

    spacing: 14
    width: 350
    enabled: shown
    visible: openSpring.value > 0.01
    opacity: Math.max(0.0, Math.min(1.0, openSpring.value))
    transform: Translate { y: (1.0 - openSpring.value) * -8 }
    scale: 0.978 + 0.022 * openSpring.value

    Accessible.role: Accessible.Pane
    Accessible.name: qsTranslate("FinnOS", "Search")

    FinnSpring {
        id: openSpring
        preset: "popover"
        onValueChanged: {
            const topLeft = root.mapToItem(null, 0, 0)
            const bottomRight = root.mapToItem(null, root.width, root.height)
            const scale = Math.abs(bottomRight.x - topLeft.x) / root.width
            ShellCorona.setPopoverBlurGeometry("search", topLeft.x, topLeft.y,
                Math.abs(bottomRight.x - topLeft.x), Math.abs(bottomRight.y - topLeft.y),
                12 * scale, value)
        }
    }
    Timer {
        id: copiedResetTimer
        interval: 1800
        onTriggered: root.copiedMathTitle = ""
    }
    Component.onCompleted: openSpring.snap(shown ? 1.0 : 0.0)
    onShownChanged: {
        openSpring.target = shown ? 1.0 : 0.0
        copiedResetTimer.stop()
        copiedMathTitle = ""
        if (shown) {
            searchInput.text = ""
            queryText = ""
            selectedIndex = 0
            Qt.callLater(searchInput.focusInput)
        }
    }

    readonly property var liveResults: {
        Qt.uiLanguage
        ShellApps.catalogVersion
        return hasQuery ? ShellApps.searchQuery(queryText) : []
    }
    onLiveResultsChanged: {
        if (liveResults.length === 0) {
            selectedIndex = 0
        } else if (selectedIndex >= liveResults.length) {
            selectedIndex = liveResults.length - 1
        } else if (selectedIndex < 0) {
            selectedIndex = 0
        }
    }

    readonly property var recApps: {
        Qt.uiLanguage
        ShellApps.catalogVersion
        return ShellApps.favoriteApps(5)
    }

    readonly property var quickActionsModel: {
        Qt.uiLanguage
        return [
            {
                label: qsTranslate("FinnOS", "Dark / Light mode"),
                icon: FinnTheme.dark ? "sun-01" : "moon",
                action: "theme",
                description: FinnTheme.dark
                    ? qsTranslate("FinnOS", "Switch to Light appearance")
                    : qsTranslate("FinnOS", "Switch to Dark appearance")
            },
            {
                label: qsTranslate("FinnOS", "Settings"),
                icon: "settings-app",
                action: "settings",
                description: qsTranslate("FinnOS", "Open Settings")
            },
            {
                label: qsTranslate("FinnOS", "Terminal"),
                icon: "terminal",
                action: "terminal",
                description: qsTranslate("FinnOS", "Open Terminal")
            },
            {
                label: qsTranslate("FinnOS", "Monitor"),
                icon: "monitor",
                action: "monitor",
                description: qsTranslate("FinnOS", "Open Monitor")
            }
        ]
    }

    function actionHintFor(item) {
        if (!item) return ""
        if (item.kind === "ask") return ""
        if (item.kind === "math") {
            return root.copiedMathTitle === item.title
                ? qsTranslate("FinnOS", "Copied")
                : qsTranslate("FinnOS", "Copy")
        }
        if (item.kind === "toggle_theme") return qsTranslate("FinnOS", "Toggle")
        if (item.kind === "lock_screen") return qsTranslate("FinnOS", "Lock")
        return qsTranslate("FinnOS", "Open")
    }

    function activateResult(item) {
        if (!item) return
        if (item.kind === "ask") {
            if (FinnAssistant.open("chat", item.target || "")) ShellCorona.closePanels()
        } else if (item.kind === "app") {
            ShellCorona.launchApp(item.appId)
        } else if (item.kind === "math") {
            if (ShellCorona.copyToClipboard(item.title)) {
                root.copiedMathTitle = item.title
                copiedResetTimer.restart()
            }
        } else if (item.kind === "toggle_theme") {
            FinnTheme.dark = !FinnTheme.dark
            ShellCorona.closePanels()
        } else if (item.kind === "open_panel" && item.target) {
            ShellCorona.openPanel(item.target)
        } else if (item.kind === "open_settings") {
            ShellCorona.openSettings(item.target || "")
        } else if (item.kind === "lock_screen") {
            ShellCorona.lockNow()
        }
    }

    function activateQuickAction(actionId) {
        if (actionId === "theme") {
            FinnTheme.dark = !FinnTheme.dark
            ShellCorona.closePanels()
        } else {
            ShellCorona.launchApp(actionId)
        }
    }

    function focusRecItem(index) {
        if (recRepeater.count <= 0) return false
        const clamped = Math.max(0, Math.min(recRepeater.count - 1, index))
        const item = recRepeater.itemAt(clamped)
        if (item) {
            item.forceActiveFocus()
            return true
        }
        return false
    }

    function focusQuickAction(index) {
        if (qaRepeater.count <= 0) return false
        const clamped = Math.max(0, Math.min(qaRepeater.count - 1, index))
        const item = qaRepeater.itemAt(clamped)
        if (item) {
            item.forceActiveFocus()
            return true
        }
        return false
    }

    function moveSelection(delta) {
        if (root.liveResults.length === 0) return false
        const n = root.liveResults.length
        root.selectedIndex = ((root.selectedIndex + delta) % n + n) % n
        return true
    }

    Keys.onUpPressed: function(event) {
        if (root.hasQuery && root.moveSelection(-1)) {
            event.accepted = true
        }
    }
    Keys.onDownPressed: function(event) {
        if (root.hasQuery) {
            if (root.moveSelection(1)) event.accepted = true
        } else if (root.focusRecItem(0) || root.focusQuickAction(0)) {
            event.accepted = true
        }
    }
    Keys.onPressed: function(event) {
        if (root.hasQuery && root.liveResults.length > 0) {
            if (event.key === Qt.Key_PageUp) {
                root.selectedIndex = Math.max(0, root.selectedIndex - 4)
                event.accepted = true
                return
            }
            if (event.key === Qt.Key_PageDown) {
                root.selectedIndex = Math.min(root.liveResults.length - 1, root.selectedIndex + 4)
                event.accepted = true
                return
            }
            if ((event.modifiers & Qt.ControlModifier) && event.key === Qt.Key_N) {
                root.moveSelection(1)
                event.accepted = true
                return
            }
            if ((event.modifiers & Qt.ControlModifier) && event.key === Qt.Key_P) {
                root.moveSelection(-1)
                event.accepted = true
                return
            }
        }
    }
    Keys.onEscapePressed: function(event) {
        ShellCorona.closePanels()
        event.accepted = true
    }

    // Search Pill (Figma 5:16: 300x44)
    FinnSearchField {
        id: searchInput
        anchors.horizontalCenter: parent.horizontalCenter
        width: 300
        height: 44
        fontSize: 15
        backdropBlur: !ShellCorona.waylandSession
        placeholderText: qsTranslate("FinnOS", "Search")
        Accessible.role: Accessible.EditableText
        Accessible.name: qsTranslate("FinnOS", "Search apps, settings, and calculations")
        Keys.onTabPressed: function(event) {
            if (root.hasQuery) {
                root.moveSelection(1)
            } else if (!root.focusRecItem(0)) {
                root.focusQuickAction(0)
            }
            event.accepted = true
        }
        Keys.onBacktabPressed: function(event) {
            if (root.hasQuery) {
                root.moveSelection(-1)
            } else if (!root.focusQuickAction(qaRepeater.count - 1)) {
                root.focusRecItem(recRepeater.count - 1)
            }
            event.accepted = true
        }
        onTextEdited: (t) => {
            root.queryText = t
            root.selectedIndex = 0
            root.copiedMathTitle = ""
            copiedResetTimer.stop()
            if (t.length === 0 && root.shown) {
                Qt.callLater(searchInput.focusInput)
            }
        }
        onAccepted: {
            if (root.liveResults.length > 0) {
                root.activateResult(root.liveResults[Math.min(root.selectedIndex, root.liveResults.length - 1)])
            }
        }
    }

    // Recommendations / Live Results Card (Figma 5:2: 350x228, r=12, zero drop shadow)
    FinnGlassPanel {
        id: resultsCard
        anchors.horizontalCenter: parent.horizontalCenter
        width: 350
        height: 228
        radius: FinnTheme.radiusLg
        shadow: false
        outerShadow: true
        backdropBlur: !ShellCorona.waylandSession

        MouseArea { anchors.fill: parent }

        // Empty-query Recommendations & Quick actions view
        Item {
            visible: !root.hasQuery
            anchors.fill: parent
            anchors.margins: 12
            clip: true

            Column {
                anchors.fill: parent
                spacing: 10

                Text {
                    text: qsTranslate("FinnOS", "Recommendations")
                    color: FinnTheme.dim
                    font.family: FinnTheme.fontFamily
                    font.pixelSize: 13
                    font.weight: Font.Medium
                    Accessible.role: Accessible.Heading
                    Accessible.name: text
                }

                Row {
                    id: recRow
                    width: parent.width
                    height: 58
                    spacing: 0

                    Text {
                        visible: root.recApps.length === 0
                        width: parent.width
                        height: parent.height
                        verticalAlignment: Text.AlignVCenter
                        text: qsTranslate("FinnOS", "Try typing a calculation, like 24 * 7.")
                        font.family: FinnTheme.fontFamily
                        font.pixelSize: 13
                        color: FinnTheme.dim
                    }
                    Repeater {
                        id: recRepeater
                        model: root.recApps
                        delegate: Item {
                            id: recTile
                            readonly property int itemIndex: index
                            readonly property string cleanName: (modelData.name || "").replace(/^Finn /, "")
                            width: Math.floor(recRow.width / Math.max(1, Math.min(5, root.recApps.length)))
                            height: 58
                            activeFocusOnTab: root.shown && !root.hasQuery

                            Accessible.role: Accessible.Button
                            Accessible.name: cleanName
                            Accessible.description: qsTranslate("FinnOS", "Launch %1").arg(cleanName)
                            Accessible.onPressAction: ShellCorona.launchApp(modelData.appId)

                            Keys.onTabPressed: function(event) {
                                if (itemIndex + 1 < recRepeater.count) {
                                    root.focusRecItem(itemIndex + 1)
                                } else if (!root.focusQuickAction(0)) {
                                    searchInput.focusInput()
                                }
                                event.accepted = true
                            }
                            Keys.onBacktabPressed: function(event) {
                                if (itemIndex > 0) {
                                    root.focusRecItem(itemIndex - 1)
                                } else {
                                    searchInput.focusInput()
                                }
                                event.accepted = true
                            }

                            Keys.onLeftPressed: function(event) {
                                if (itemIndex > 0) root.focusRecItem(itemIndex - 1)
                                else root.focusRecItem(recRepeater.count - 1)
                                event.accepted = true
                            }
                            Keys.onRightPressed: function(event) {
                                if (itemIndex + 1 < recRepeater.count) root.focusRecItem(itemIndex + 1)
                                else root.focusRecItem(0)
                                event.accepted = true
                            }
                            Keys.onUpPressed: function(event) {
                                searchInput.focusInput()
                                event.accepted = true
                            }
                            Keys.onDownPressed: function(event) {
                                root.focusQuickAction(itemIndex >= 2 ? 1 : 0)
                                event.accepted = true
                            }
                            Keys.onReturnPressed: function(event) {
                                ShellCorona.launchApp(modelData.appId)
                                event.accepted = true
                            }
                            Keys.onSpacePressed: function(event) {
                                ShellCorona.launchApp(modelData.appId)
                                event.accepted = true
                            }
                            Keys.onEscapePressed: function(event) {
                                ShellCorona.closePanels()
                                event.accepted = true
                            }

                            FinnSquircle {
                                anchors.fill: parent
                                anchors.margins: 2
                                radius: FinnTheme.radiusMd
                                color: recAppMa.containsPress
                                    ? FinnTheme.surfacePressed
                                    : ((recAppMa.containsMouse || recTile.activeFocus) ? FinnTheme.surfaceHover : root.hoverClear)
                                borderWidth: 0
                                specularRim: false

                                Behavior on color {
                                    enabled: !FinnTheme.reducedMotion
                                    ColorAnimation { duration: FinnTheme.motionHoverIn; easing.type: Easing.OutCubic }
                                }
                            }

                            FinnFocusRing {
                                anchors.fill: parent
                                anchors.margins: 0
                                shown: recTile.activeFocus
                                radiusValue: FinnTheme.radiusMd
                            }

                            Column {
                                anchors.centerIn: parent
                                width: parent.width - 8
                                spacing: 4

                                FinnIcon {
                                    anchors.horizontalCenter: parent.horizontalCenter
                                    name: modelData.icon
                                    size: 30
                                    monochrome: false
                                }

                                Text {
                                    width: parent.width
                                    horizontalAlignment: Text.AlignHCenter
                                    text: recTile.cleanName
                                    color: FinnTheme.ink
                                    font.family: FinnTheme.fontFamily
                                    font.pixelSize: 12
                                    font.weight: Font.Normal
                                    elide: Text.ElideRight
                                    maximumLineCount: 1
                                }
                            }

                            MouseArea {
                                id: recAppMa
                                anchors.fill: parent
                                hoverEnabled: true
                                cursorShape: Qt.PointingHandCursor
                                onClicked: ShellCorona.launchApp(modelData.appId)
                            }
                        }
                    }
                }

                Text {
                    text: qsTranslate("FinnOS", "Quick actions")
                    color: FinnTheme.dim
                    font.family: FinnTheme.fontFamily
                    font.pixelSize: 13
                    font.weight: Font.Medium
                    Accessible.role: Accessible.Heading
                    Accessible.name: text
                }

                Grid {
                    id: quickActionsGrid
                    columns: 2
                    columnSpacing: 8
                    rowSpacing: 8
                    width: parent.width

                    Repeater {
                        id: qaRepeater
                        model: root.quickActionsModel
                        delegate: Item {
                            id: qaTile
                            readonly property int itemIndex: index
                            width: Math.floor((quickActionsGrid.width - quickActionsGrid.columnSpacing) / 2)
                            height: 30
                            activeFocusOnTab: root.shown && !root.hasQuery

                            Accessible.role: Accessible.Button
                            Accessible.name: modelData.label
                            Accessible.description: modelData.description
                            Accessible.onPressAction: root.activateQuickAction(modelData.action)

                            Keys.onTabPressed: function(event) {
                                if (itemIndex + 1 < qaRepeater.count) {
                                    root.focusQuickAction(itemIndex + 1)
                                } else {
                                    searchInput.focusInput()
                                }
                                event.accepted = true
                            }
                            Keys.onBacktabPressed: function(event) {
                                if (itemIndex > 0) {
                                    root.focusQuickAction(itemIndex - 1)
                                } else if (!root.focusRecItem(recRepeater.count - 1)) {
                                    searchInput.focusInput()
                                }
                                event.accepted = true
                            }

                            Keys.onLeftPressed: function(event) {
                                if (itemIndex % 2 === 1) root.focusQuickAction(itemIndex - 1)
                                else if (itemIndex + 1 < qaRepeater.count) root.focusQuickAction(itemIndex + 1)
                                event.accepted = true
                            }
                            Keys.onRightPressed: function(event) {
                                if (itemIndex % 2 === 0 && itemIndex + 1 < qaRepeater.count) root.focusQuickAction(itemIndex + 1)
                                else if (itemIndex % 2 === 1) root.focusQuickAction(itemIndex - 1)
                                event.accepted = true
                            }
                            Keys.onUpPressed: function(event) {
                                if (itemIndex >= 2) {
                                    root.focusQuickAction(itemIndex - 2)
                                } else if (!root.focusRecItem(itemIndex === 0 ? 0 : Math.min(2, recRepeater.count - 1))) {
                                    searchInput.focusInput()
                                }
                                event.accepted = true
                            }
                            Keys.onDownPressed: function(event) {
                                if (itemIndex + 2 < qaRepeater.count) {
                                    root.focusQuickAction(itemIndex + 2)
                                }
                                event.accepted = true
                            }
                            Keys.onReturnPressed: function(event) {
                                root.activateQuickAction(modelData.action)
                                event.accepted = true
                            }
                            Keys.onSpacePressed: function(event) {
                                root.activateQuickAction(modelData.action)
                                event.accepted = true
                            }
                            Keys.onEscapePressed: function(event) {
                                ShellCorona.closePanels()
                                event.accepted = true
                            }

                            FinnSquircle {
                                anchors.fill: parent
                                anchors.margins: 1
                                radius: FinnTheme.radiusMd
                                color: qaMa.containsPress
                                    ? FinnTheme.surfacePressed
                                    : ((qaMa.containsMouse || qaTile.activeFocus) ? FinnTheme.surfaceHover : root.hoverClear)
                                borderWidth: 0
                                specularRim: false

                                Behavior on color {
                                    enabled: !FinnTheme.reducedMotion
                                    ColorAnimation { duration: FinnTheme.motionHoverIn; easing.type: Easing.OutCubic }
                                }
                            }

                            FinnFocusRing {
                                anchors.fill: parent
                                anchors.margins: 0
                                shown: qaTile.activeFocus
                                radiusValue: FinnTheme.radiusMd
                            }

                            Row {
                                anchors.fill: parent
                                anchors.leftMargin: 8
                                anchors.rightMargin: 8
                                spacing: 8

                                FinnIcon {
                                    id: qaIcon
                                    name: modelData.icon
                                    size: 18
                                    monochrome: modelData.action === "theme"
                                    tint: FinnTheme.ink
                                    anchors.verticalCenter: parent.verticalCenter
                                }

                                Text {
                                    text: modelData.label
                                    color: FinnTheme.ink
                                    font.family: FinnTheme.fontFamily
                                    font.pixelSize: 13
                                    font.weight: Font.Normal
                                    elide: Text.ElideRight
                                    maximumLineCount: 1
                                    width: Math.max(0, parent.width - qaIcon.width - parent.spacing)
                                    anchors.verticalCenter: parent.verticalCenter
                                }
                            }

                            MouseArea {
                                id: qaMa
                                anchors.fill: parent
                                hoverEnabled: true
                                cursorShape: Qt.PointingHandCursor
                                onClicked: root.activateQuickAction(modelData.action)
                            }
                        }
                    }
                }
            }
        }

        // A broad query returns up to eight matches. Keep the panel inside
        // its input mask and scroll the keyboard selection into view.
        ListView {
            id: results
            visible: root.hasQuery
            anchors.fill: parent
            anchors.margins: 10
            spacing: 4
            clip: true
            boundsBehavior: Flickable.StopAtBounds
            model: root.liveResults
            currentIndex: root.selectedIndex
            highlightMoveDuration: FinnTheme.reducedMotion ? 0 : FinnTheme.motionHoverIn

            Accessible.role: Accessible.List
            Accessible.name: qsTranslate("FinnOS", "Search results")

            onCurrentIndexChanged: {
                if (currentIndex >= 0) positionViewAtIndex(currentIndex, ListView.Contain)
            }

            delegate: Item {
                id: resRow
                readonly property bool isSelected: index === root.selectedIndex
                readonly property bool isCopiedMath: modelData.kind === "math" && root.copiedMathTitle === modelData.title
                readonly property string hintLabel: root.actionHintFor(modelData)

                width: ListView.view ? ListView.view.width : 330
                height: 40

                Accessible.role: Accessible.ListItem
                Accessible.name: modelData.title || ""
                Accessible.description: {
                    const sub = modelData.subtitle || ""
                    return sub.length > 0 ? (sub + " · " + hintLabel) : hintLabel
                }
                Accessible.selected: isSelected
                Accessible.onPressAction: root.activateResult(modelData)

                FinnSquircle {
                    anchors.fill: parent
                    anchors.margins: 1
                    radius: FinnTheme.radiusMd
                    color: resMa.containsPress
                        ? FinnTheme.surfacePressed
                        : (resRow.isSelected
                            ? FinnTheme.tileOn
                            : (resMa.containsMouse ? FinnTheme.surfaceHover : root.hoverClear))
                    borderColor: resRow.isSelected ? FinnTheme.withAlpha(FinnTheme.accent, 0.35) : "transparent"
                    borderWidth: resRow.isSelected ? 0.75 : 0
                    specularRim: false

                    Behavior on color {
                        enabled: !FinnTheme.reducedMotion
                        ColorAnimation { duration: FinnTheme.motionHoverIn; easing.type: Easing.OutCubic }
                    }
                }

                Item {
                    anchors.fill: parent
                    anchors.leftMargin: 10
                    anchors.rightMargin: 10

                    FinnIcon {
                        id: resIcon
                        name: modelData.icon
                        size: 24
                        monochrome: modelData.kind !== "app" && modelData.kind !== "math"
                        tint: FinnTheme.ink
                        anchors.left: parent.left
                        anchors.verticalCenter: parent.verticalCenter
                    }

                    Column {
                        anchors.left: resIcon.right
                        anchors.leftMargin: 10
                        anchors.right: hintBadge.visible ? hintBadge.left : parent.right
                        anchors.rightMargin: hintBadge.visible ? 8 : 0
                        anchors.verticalCenter: parent.verticalCenter
                        spacing: 1

                        Text {
                            text: modelData.title || ""
                            color: FinnTheme.ink
                            font.family: FinnTheme.fontFamily
                            font.pixelSize: 13
                            font.weight: resRow.isSelected ? Font.Medium : Font.Normal
                            elide: Text.ElideRight
                            maximumLineCount: 1
                            width: parent.width
                        }
                        Text {
                            visible: (modelData.subtitle || "").length > 0
                            text: modelData.subtitle || ""
                            color: FinnTheme.dim
                            font.family: FinnTheme.fontFamily
                            font.pixelSize: 11
                            elide: Text.ElideRight
                            maximumLineCount: 1
                            width: parent.width
                        }
                    }

                    Rectangle {
                        id: hintBadge
                        visible: resRow.isSelected || resMa.containsMouse || resRow.isCopiedMath
                        anchors.right: parent.right
                        anchors.verticalCenter: parent.verticalCenter
                        width: hintText.implicitWidth + 12
                        height: 20
                        radius: 6
                        color: resRow.isCopiedMath
                            ? FinnTheme.withAlpha(FinnTheme.success, FinnTheme.dark ? 0.25 : 0.16)
                            : FinnTheme.withAlpha(FinnTheme.ink, FinnTheme.dark ? 0.12 : 0.08)

                        Text {
                            id: hintText
                            anchors.centerIn: parent
                            text: resRow.hintLabel
                            color: resRow.isCopiedMath ? FinnTheme.success : FinnTheme.dim
                            font.family: FinnTheme.fontFamily
                            font.pixelSize: 10
                            font.weight: Font.Medium
                        }
                    }
                }

                MouseArea {
                    id: resMa
                    anchors.fill: parent
                    hoverEnabled: true
                    cursorShape: Qt.PointingHandCursor
                    onEntered: root.selectedIndex = index
                    onClicked: root.activateResult(modelData)
                }
            }

            FinnEmptyState {
                visible: root.liveResults.length === 0
                anchors.centerIn: parent
                width: results.width
                height: 180
                iconName: "search-01"
                headline: qsTranslate("FinnOS", "No matches found")
                description: qsTranslate("FinnOS", "Try an app name, setting, or arithmetic expression")
                Accessible.role: Accessible.StaticText
                Accessible.name: headline + ". " + description
            }
        }
    }
}
