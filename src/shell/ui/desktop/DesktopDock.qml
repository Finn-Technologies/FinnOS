import QtQuick
import FinnUI 1.0

// Exact Figma Desktop Taskbar (4:58):
// Four frosted-glass pills separated by 15px gaps, height 44px, radius 12px, cornerSmoothing 0.6:
//   [Apps 254x44]  [Home Buttons 130x44]  [Hardware Options 130x44]  [Time 154x44]
Row {
    id: root
    spacing: 15
    height: 44

    readonly property var dockList: ShellCorona.dockItems
    required property real glassTop
    property string contextAppId: ""
    property int pinnedCount: {
        let count = 0
        for (let i = 0; i < dockList.length; ++i) {
            if (dockList[i].pinned === true) count += 1
        }
        return count
    }

    // A tile's children can paint beyond the 44 px row, but Qt may skip
    // those children when hit-testing the preview above it. Keep the same
    // lifetime as the delegate and give the popup a desktop visual parent.
    component DockPopup: FinnGlassPanel {
        id: popup
        required property Item dock
        required property real centerX
        parent: dock.parent
        readonly property real available: parent ? Math.max(1, parent.width - 24) : width
        scale: Math.min(dock.scale, available / Math.max(1, width))
        transformOrigin: Item.Bottom
        x: Math.max(12 + width * scale / 2,
                    Math.min(12 + available - width * scale / 2, centerX)) - width / 2
        y: dock.glassTop - 10 * dock.scale - height
        shadow: false
        backdropBlur: !ShellCorona.waylandSession
        visible: opacity > 0.01
        Component.onCompleted: ShellCorona.registerDockHover(popup, radius)
    }

    function closeContextMenu() {
        contextAppId = ""
        if (ShellCorona.activePanel === "dock-menu") ShellCorona.closePanels()
    }

    onDockListChanged: {
        if (contextAppId.length && !dockList.some(item => item.appId === contextAppId))
            closeContextMenu()
    }

    // Single liquid transition progress (0 = 4 separate floating pills,
    // 1 = full-width docked bar). Drives both QML glass morphing and
    // ShellCorona's compositor blur-rects.tsv in 1:1 frame lockstep.
    readonly property bool unified: ShellCorona.dockDocked
    readonly property int dockInset: 4
    property real dockProgress: unified ? 1.0 : 0.0

    function smoothstep(e0, e1, x) {
        if (x <= e0) return 0.0
        if (x >= e1) return 1.0
        const t = (x - e0) / (e1 - e0)
        return t * t * (3.0 - 2.0 * t)
    }

    Behavior on dockProgress {
        enabled: !FinnTheme.reducedMotion
        NumberAnimation { duration: 245; easing.type: Easing.InOutCubic }
    }

    Component.onCompleted: ShellCorona.trackDock(root, appsRow)

    // Stage A (0..0.42): pills stretch across the 15px gaps until they kiss.
    // Surface-tension handoff (0.32..0.42): unified capsule takes over seamlessly.
    // Stage B (0.42..1.0): unified capsule expands to full screen width & docks.
    readonly property real mergeT: smoothstep(0.0, 0.42, dockProgress)
    readonly property real expandT: smoothstep(0.42, 1.0, dockProgress)
    readonly property real fuseBlend: smoothstep(0.32, 0.42, dockProgress)
    readonly property real halfGapGrow: 7.5 * mergeT

    readonly property color pillFill: FinnTheme.notifGlass
    readonly property color pillBorder: FinnTheme.dark
        ? FinnTheme.withAlpha("#FFFFFF", 0.16) : "#1C000000"
    readonly property real pillGlassOpacity: 1.0 - fuseBlend
    readonly property bool pillBackdropBlur: !ShellCorona.waylandSession && dockProgress < 0.42

    // Shared low-opacity grey hover & solid active colors for dock controls
    readonly property color segmentHoverFill: FinnTheme.dark
        ? FinnTheme.withAlpha("#FFFFFF", 0.11)
        : FinnTheme.withAlpha("#000000", 0.08)
    readonly property color segmentPressFill: FinnTheme.dark
        ? FinnTheme.withAlpha("#FFFFFF", 0.16)
        : FinnTheme.withAlpha("#000000", 0.13)
    readonly property color segmentActiveFill: FinnTheme.dark
        ? FinnTheme.withAlpha("#FFFFFF", 0.25)
        : "#FFFFFF"
    readonly property color segmentActiveBorder: FinnTheme.dark
        ? FinnTheme.withAlpha("#FFFFFF", 0.12)
        : "#0D000000"

    // 1. Pinned & Live Open/Minimized Apps Taskbar Pill (254x44 base, expands strictly left)
    Item {
        id: appsPill
        width: Math.max(60, appsRow.implicitWidth + 4)
        height: 44
        anchors.verticalCenter: parent.verticalCenter

        Behavior on width {
            enabled: !FinnTheme.reducedMotion
            NumberAnimation { duration: 195; easing.type: Easing.OutQuart }
        }

        FinnGlassPanel {
            anchors.fill: parent
            anchors.rightMargin: -root.halfGapGrow
            radius: FinnTheme.radiusLg
            shadow: false
            fillColor: root.pillFill
            borderColor: root.pillBorder
            borderWidth: FinnTheme.highContrast ? 1 : 0
            specularRim: false
            backdropBlur: root.pillBackdropBlur
            opacity: root.pillGlassOpacity
            visible: opacity > 0.01
        }

        Row {
            id: appsRow
            anchors.centerIn: parent
            spacing: 2

            property int dragFrom: -1
            property int dragTo: -1
            readonly property int slotPitch: 42

            function finishDrag() {
                dragFrom = -1
                dragTo = -1
            }

            Repeater {
                model: root.dockList
                onModelChanged: appsRow.finishDrag()
                delegate: Row {
                    id: slotRow
                    spacing: 2
                    height: 44
                    anchors.verticalCenter: parent.verticalCenter

                    readonly property int itemIndex: index
                    z: tileWrap.dragging ? 1 : 0
                    readonly property bool isFirstItem: index === 0
                    readonly property bool isLastItem: index === root.dockList.length - 1

                    // Subtle vertical hairline divider separating pinned apps from dynamically-opened unpinned apps
                    Item {
                        visible: modelData.separatorBefore === true
                        width: 9
                        height: 44
                        anchors.verticalCenter: parent.verticalCenter

                        Rectangle {
                            width: 1
                            height: 22
                            radius: 0.5
                            anchors.centerIn: parent
                            color: FinnTheme.dark ? FinnTheme.withAlpha("#FFFFFF", 0.22) : FinnTheme.withAlpha("#000000", 0.16)
                        }
                    }

                    Item {
                        id: tileWrap
                        width: appsRow.slotPitch - appsRow.spacing
                        height: 44
                        anchors.verticalCenter: parent.verticalCenter

                        transform: Translate {
                            x: {
                                if (slotRow.itemIndex > appsRow.dragFrom && slotRow.itemIndex <= appsRow.dragTo)
                                    return -appsRow.slotPitch
                                if (slotRow.itemIndex < appsRow.dragFrom && slotRow.itemIndex >= appsRow.dragTo)
                                    return appsRow.slotPitch
                                return 0
                            }
                            Behavior on x {
                                enabled: !FinnTheme.reducedMotion && appsRow.dragFrom >= 0
                                NumberAnimation { duration: FinnTheme.motionHoverIn; easing.type: Easing.OutCubic }
                            }
                        }

                        readonly property var appWindows: modelData.windows || []
                        readonly property int winCount: modelData.windowCount || appWindows.length
                        readonly property int openCount: modelData.openCount || 0
                        readonly property int minCount: modelData.minimizedCount || 0
                        readonly property bool hasWindows: winCount > 0
                        readonly property bool isPinned: modelData.pinned === true
                        readonly property bool ctxOpen: root.contextAppId === modelData.appId

                        readonly property real popupCenter: root.x + root.width / 2 +
                            (appsPill.x + appsRow.x + slotRow.x + tileWrap.x + width / 2 - root.width / 2) * root.scale
                        property bool hoverOpen: false
                        property bool popupHovered: false
                        property int thumbEpoch: 0
                        property real dragOffsetX: 0
                        readonly property bool dragging: slotRow.itemIndex === appsRow.dragFrom

                        readonly property bool wantHover: (iconMa.containsMouse || popupHovered) &&
                            ShellCorona.activePanel.length === 0 && root.contextAppId.length === 0 && appsRow.dragFrom < 0
                        readonly property bool showTooltip: hoverOpen && !hasWindows &&
                            ShellCorona.activePanel.length === 0 && root.contextAppId.length === 0 &&
                            (modelData.name || "").length > 0
                        readonly property bool showPreview: hoverOpen && hasWindows &&
                            ShellCorona.activePanel.length === 0 && root.contextAppId.length === 0

                        onWantHoverChanged: {
                            if (wantHover) {
                                hideTimer.stop()
                                hoverOpen = true
                                thumbEpoch += 1
                            } else {
                                hideTimer.restart()
                            }
                        }

                        Timer {
                            id: liveThumbTimer
                            interval: 700
                            repeat: true
                            running: tileWrap.showPreview
                            onTriggered: tileWrap.thumbEpoch += 1
                        }

                        // Generous hover-intent grace period when moving from dock icon to window preview
                        Timer {
                            id: hideTimer
                            interval: tileWrap.hasWindows ? 420 : 100
                            onTriggered: {
                                if (!tileWrap.wantHover) {
                                    tileWrap.hoverOpen = false
                                }
                            }
                        }

                        // Floating app-name bubble (for pinned apps with no open windows)
                        DockPopup {
                            id: tooltipBubble
                            dock: root
                            centerX: tileWrap.popupCenter
                            width: tooltipText.implicitWidth + 20
                            height: 28
                            radius: FinnTheme.radiusMd
                            fillColor: FinnTheme.dark ? "#D6161922" : "#E6F8FAFC"
                            borderColor: FinnTheme.dark ? FinnTheme.withAlpha("#FFFFFF", 0.16) : "#1A000000"
                            borderWidth: 0.6
                            z: 50
                            opacity: tileWrap.showTooltip ? 1.0 : 0.0
                            transform: Translate {
                                y: (FinnTheme.reducedMotion || tileWrap.showTooltip) ? 0 : 4
                                Behavior on y {
                                    enabled: !FinnTheme.reducedMotion
                                    NumberAnimation {
                                        duration: tileWrap.showTooltip ? FinnTheme.motionHoverIn : FinnTheme.motionPressIn
                                        easing.type: tileWrap.showTooltip ? Easing.OutCubic : Easing.InCubic
                                    }
                                }
                            }

                            Behavior on opacity {
                                enabled: !FinnTheme.reducedMotion
                                NumberAnimation {
                                    duration: tileWrap.showTooltip ? FinnTheme.motionHoverIn : FinnTheme.motionPressIn
                                    easing.type: tileWrap.showTooltip ? Easing.OutCubic : Easing.InCubic
                                }
                            }

                            Text {
                                id: tooltipText
                                anchors.centerIn: parent
                                text: modelData.name || ""
                                color: FinnTheme.ink
                                font.family: FinnTheme.fontFamily
                                font.pixelSize: 12
                                font.weight: Font.Medium
                            }
                        }

                        // Right-click Dock App Context Menu (Pin/Unpin, Reorder Left/Right, Open, Close)
                        DockPopup {
                            id: ctxMenu
                            dock: root
                            centerX: tileWrap.popupCenter
                            width: 176
                            height: ctxCol.implicitHeight + 12
                            radius: FinnTheme.radiusLg
                            fillColor: FinnTheme.dark ? "#E4141824" : "#F2F8FAFC"
                            borderColor: FinnTheme.dark ? FinnTheme.withAlpha("#FFFFFF", 0.16) : "#1A000000"
                            borderWidth: 0.75
                            z: 75
                            opacity: tileWrap.ctxOpen ? 1.0 : 0.0
                            transform: Translate {
                                y: (FinnTheme.reducedMotion || tileWrap.ctxOpen) ? 0 : 6
                                Behavior on y {
                                    enabled: !FinnTheme.reducedMotion
                                    NumberAnimation {
                                        duration: tileWrap.ctxOpen ? FinnTheme.motionNote : FinnTheme.motionSurfaceClose
                                        easing.type: tileWrap.ctxOpen ? Easing.OutCubic : Easing.InCubic
                                    }
                                }
                            }
                            Behavior on opacity {
                                enabled: !FinnTheme.reducedMotion
                                NumberAnimation {
                                    duration: tileWrap.ctxOpen ? FinnTheme.motionNote : FinnTheme.motionSurfaceClose
                                    easing.type: tileWrap.ctxOpen ? Easing.OutCubic : Easing.InCubic
                                }
                            }

                            MouseArea { anchors.fill: parent }

                            Column {
                                id: ctxCol
                                anchors.left: parent.left
                                anchors.right: parent.right
                                anchors.top: parent.top
                                anchors.margins: 6
                                spacing: 2

                                // App header label
                                Text {
                                    width: parent.width - 12
                                    x: 6
                                    height: 22
                                    verticalAlignment: Text.AlignVCenter
                                    text: modelData.name || ""
                                    color: FinnTheme.dim
                                    font.family: FinnTheme.fontFamily
                                    font.pixelSize: 11
                                    font.weight: Font.Medium
                                    elide: Text.ElideRight
                                }

                                // Launch / New Window
                                Item {
                                    width: parent.width
                                    height: 28
                                    FinnSquircle {
                                        anchors.fill: parent
                                        radius: 6
                                        borderWidth: 0
                                        color: openCtxMa.containsMouse ? root.segmentHoverFill : "transparent"
                                    }
                                    Text {
                                        anchors.left: parent.left
                                        anchors.leftMargin: 8
                                        anchors.verticalCenter: parent.verticalCenter
                                        text: tileWrap.hasWindows ? qsTranslate("FinnOS", "New Window") : qsTranslate("FinnOS", "Open")
                                        color: FinnTheme.ink
                                        font.family: FinnTheme.fontFamily
                                        font.pixelSize: 12
                                    }
                                    MouseArea {
                                        id: openCtxMa
                                        anchors.fill: parent
                                        hoverEnabled: true
                                        cursorShape: Qt.PointingHandCursor
                                        onClicked: {
                                            root.closeContextMenu()
                                            ShellCorona.launchApp(modelData.appId)
                                        }
                                    }
                                }

                                // Pin / Unpin to Dock
                                Item {
                                    width: parent.width
                                    height: 28
                                    FinnSquircle {
                                        anchors.fill: parent
                                        radius: 6
                                        borderWidth: 0
                                        color: pinCtxMa.containsMouse ? root.segmentHoverFill : "transparent"
                                    }
                                    Text {
                                        anchors.left: parent.left
                                        anchors.leftMargin: 8
                                        anchors.verticalCenter: parent.verticalCenter
                                        text: tileWrap.isPinned ? qsTranslate("FinnOS", "Unpin from Dock") : qsTranslate("FinnOS", "Pin to Dock")
                                        color: FinnTheme.ink
                                        font.family: FinnTheme.fontFamily
                                        font.pixelSize: 12
                                    }
                                    MouseArea {
                                        id: pinCtxMa
                                        anchors.fill: parent
                                        hoverEnabled: true
                                        cursorShape: Qt.PointingHandCursor
                                        onClicked: {
                                            root.closeContextMenu()
                                            ShellCorona.togglePinApp(modelData.appId)
                                        }
                                    }
                                }

                                // Move Left (for pinned apps)
                                Item {
                                    visible: tileWrap.isPinned && slotRow.itemIndex > 0
                                    width: parent.width
                                    height: visible ? 28 : 0
                                    FinnSquircle {
                                        anchors.fill: parent
                                        radius: 6
                                        borderWidth: 0
                                        color: leftCtxMa.containsMouse ? root.segmentHoverFill : "transparent"
                                    }
                                    Text {
                                        anchors.left: parent.left
                                        anchors.leftMargin: 8
                                        anchors.verticalCenter: parent.verticalCenter
                                        text: qsTranslate("FinnOS", "Move Left")
                                        color: FinnTheme.ink
                                        font.family: FinnTheme.fontFamily
                                        font.pixelSize: 12
                                    }
                                    MouseArea {
                                        id: leftCtxMa
                                        anchors.fill: parent
                                        hoverEnabled: true
                                        cursorShape: Qt.PointingHandCursor
                                        onClicked: {
                                            root.closeContextMenu()
                                            ShellCorona.movePinnedApp(slotRow.itemIndex, slotRow.itemIndex - 1)
                                        }
                                    }
                                }

                                // Move Right (for pinned apps)
                                Item {
                                    visible: tileWrap.isPinned && slotRow.itemIndex < root.pinnedCount - 1
                                    width: parent.width
                                    height: visible ? 28 : 0
                                    FinnSquircle {
                                        anchors.fill: parent
                                        radius: 6
                                        borderWidth: 0
                                        color: rightCtxMa.containsMouse ? root.segmentHoverFill : "transparent"
                                    }
                                    Text {
                                        anchors.left: parent.left
                                        anchors.leftMargin: 8
                                        anchors.verticalCenter: parent.verticalCenter
                                        text: qsTranslate("FinnOS", "Move Right")
                                        color: FinnTheme.ink
                                        font.family: FinnTheme.fontFamily
                                        font.pixelSize: 12
                                    }
                                    MouseArea {
                                        id: rightCtxMa
                                        anchors.fill: parent
                                        hoverEnabled: true
                                        cursorShape: Qt.PointingHandCursor
                                        onClicked: {
                                            root.closeContextMenu()
                                            ShellCorona.movePinnedApp(slotRow.itemIndex, slotRow.itemIndex + 1)
                                        }
                                    }
                                }

                                // Close Window(s)
                                Item {
                                    visible: tileWrap.hasWindows
                                    width: parent.width
                                    height: visible ? 28 : 0
                                    FinnSquircle {
                                        anchors.fill: parent
                                        radius: 6
                                        borderWidth: 0
                                        color: closeCtxMa.containsMouse ? FinnTheme.dangerHover : "transparent"
                                    }
                                    Text {
                                        anchors.left: parent.left
                                        anchors.leftMargin: 8
                                        anchors.verticalCenter: parent.verticalCenter
                                        text: tileWrap.winCount > 1 ? qsTranslate("FinnOS", "Close All Windows") : qsTranslate("FinnOS", "Close Window")
                                        color: closeCtxMa.containsMouse ? "#FFFFFF" : FinnTheme.danger
                                        font.family: FinnTheme.fontFamily
                                        font.pixelSize: 12
                                    }
                                    MouseArea {
                                        id: closeCtxMa
                                        anchors.fill: parent
                                        hoverEnabled: true
                                        cursorShape: Qt.PointingHandCursor
                                        onClicked: {
                                            root.closeContextMenu()
                                            ShellCorona.closeAllAppWindows(modelData.appId)
                                        }
                                    }
                                }
                            }
                        }

                        // Window hover preview strip showing live contents of open & minimized windows
                        DockPopup {
                            id: previewPopup
                            dock: root
                            centerX: tileWrap.popupCenter
                            width: Math.max(132, previewRow.implicitWidth + 16)
                            height: 148
                            radius: FinnTheme.radiusLg
                            fillColor: FinnTheme.dark ? "#D8121722" : "#EBF7FAFE"
                            borderColor: FinnTheme.dark ? FinnTheme.withAlpha("#FFFFFF", 0.16) : "#1A000000"
                            borderWidth: 0.75
                            z: 60
                            opacity: tileWrap.showPreview ? 1.0 : 0.0

                            Behavior on opacity {
                                enabled: !FinnTheme.reducedMotion
                                NumberAnimation { duration: 120; easing.type: Easing.OutCubic }
                            }

                            // Observe the gap and card without intercepting button clicks.
                            Item {
                                anchors.left: parent.left
                                anchors.right: parent.right
                                anchors.top: parent.top
                                anchors.bottom: parent.bottom
                                anchors.leftMargin: -6
                                anchors.rightMargin: -6
                                anchors.bottomMargin: (previewPopup.y + previewPopup.height -
                                    root.y - root.height * (1 - root.scale) / 2) / previewPopup.scale
                                z: 100
                                HoverHandler {
                                    id: previewHoverHandler
                                    onHoveredChanged: {
                                        tileWrap.popupHovered = hovered
                                        if (hovered) hideTimer.stop()
                                    }
                                }
                            }

                            Row {
                                id: previewRow
                                anchors.centerIn: parent
                                spacing: 8

                                Repeater {
                                    model: tileWrap.appWindows.slice(0, 5)
                                    delegate: Item {
                                        id: winCard
                                        readonly property int previewH: 102
                                        readonly property int previewW: (thumbImg.implicitWidth > 0 && thumbImg.implicitHeight > 0)
                                            ? Math.max(116, Math.min(220, Math.round(previewH * (thumbImg.implicitWidth / thumbImg.implicitHeight))))
                                            : 164
                                        width: previewW + 14
                                        height: 132

                                        readonly property var winData: modelData
                                        readonly property bool isMin: winData.minimized === true
                                        readonly property bool isAct: winData.activated === true && !isMin
                                        readonly property string thumbSrc: (tileWrap.thumbEpoch >= 0 && winData.id)
                                            ? ShellCorona.windowThumbUrl(winData.id) : ""

                                        Rectangle {
                                            anchors.fill: parent
                                            radius: 9
                                            color: cardMa.containsPress
                                                ? FinnTheme.surfacePressed
                                                : (cardMa.containsMouse
                                                    ? (FinnTheme.dark ? FinnTheme.withAlpha("#FFFFFF", 0.12) : FinnTheme.withAlpha("#FFFFFF", 0.85))
                                                    : (FinnTheme.dark ? FinnTheme.withAlpha("#FFFFFF", 0.05) : FinnTheme.withAlpha("#FFFFFF", 0.45)))
                                            border.color: winCard.isAct
                                                ? FinnTheme.accent
                                                : (cardMa.containsMouse
                                                    ? (FinnTheme.dark ? FinnTheme.withAlpha("#FFFFFF", 0.22) : "#28000000")
                                                    : (FinnTheme.dark ? FinnTheme.withAlpha("#FFFFFF", 0.10) : "#12000000"))
                                            border.width: winCard.isAct ? 1.25 : 0.6

                                            Behavior on color {
                                                enabled: !FinnTheme.reducedMotion
                                                ColorAnimation { duration: 100 }
                                            }
                                        }

                                        MouseArea {
                                            id: cardMa
                                            anchors.fill: parent
                                            z: 5
                                            hoverEnabled: true
                                            cursorShape: Qt.PointingHandCursor
                                            onContainsMouseChanged: if (containsMouse) hideTimer.stop()
                                            onClicked: {
                                                const wid = winData.id
                                                tileWrap.hoverOpen = false
                                                tileWrap.popupHovered = false
                                                ShellCorona.activateWindow(wid)
                                            }
                                        }

                                        // Card header: window title + close button
                                        Item {
                                            id: cardHeader
                                            anchors.top: parent.top
                                            anchors.topMargin: 5
                                            anchors.left: parent.left
                                            anchors.leftMargin: 8
                                            anchors.right: parent.right
                                            anchors.rightMargin: 6
                                            height: 18
                                            z: 10

                                            Text {
                                                anchors.left: parent.left
                                                anchors.right: closeWinBtn.left
                                                anchors.rightMargin: 4
                                                anchors.verticalCenter: parent.verticalCenter
                                                text: winData.title || ""
                                                color: FinnTheme.ink
                                                opacity: winCard.isMin ? 0.62 : 1.0
                                                font.family: FinnTheme.fontFamily
                                                font.pixelSize: 11
                                                font.weight: winCard.isAct ? Font.DemiBold : Font.Medium
                                                elide: Text.ElideRight
                                            }

                                            FinnIconButton {
                                                id: closeWinBtn
                                                anchors.right: parent.right
                                                anchors.verticalCenter: parent.verticalCenter
                                                iconName: "x"
                                                buttonSize: 18
                                                iconSize: 10
                                                radius: 5
                                                dangerHover: true
                                                opacity: cardMa.containsMouse ? 1.0 : 0.55
                                                onClicked: {
                                                    ShellCorona.closeWindow(winData.id)
                                                }
                                            }
                                        }

                                        // Live window content preview sized to exact window aspect ratio
                                        Item {
                                            anchors.top: cardHeader.bottom
                                            anchors.topMargin: 4
                                            anchors.horizontalCenter: parent.horizontalCenter
                                            width: winCard.previewW
                                            height: winCard.previewH
                                            opacity: winCard.isMin ? 0.48 : 1.0

                                            Behavior on opacity {
                                                enabled: !FinnTheme.reducedMotion
                                                NumberAnimation { duration: 120; easing.type: Easing.OutCubic }
                                            }

                                            Image {
                                                id: thumbImg
                                                anchors.fill: parent
                                                source: winCard.thumbSrc
                                                fillMode: Image.PreserveAspectCrop
                                                smooth: true
                                                cache: false
                                                asynchronous: true
                                            }

                                            Text {
                                                visible: thumbImg.status !== Image.Ready
                                                anchors.centerIn: parent
                                                text: winData.title || ""
                                                color: FinnTheme.dim
                                                font.family: FinnTheme.fontFamily
                                                font.pixelSize: 11
                                                elide: Text.ElideRight
                                                width: parent.width - 12
                                                horizontalAlignment: Text.AlignHCenter
                                            }
                                        }
                                    }
                                }
                            }
                        }

                        // Full-height dock hover highlight (40x44, zero overlap with adjacent icons)
                        FinnSquircle {
                            anchors.fill: parent
                            topLeftRadius: slotRow.isFirstItem ? Math.max(8, FinnTheme.radiusLg - 1) : 8
                            bottomLeftRadius: slotRow.isFirstItem ? Math.max(8, FinnTheme.radiusLg - 1) : 8
                            topRightRadius: slotRow.isLastItem ? Math.max(8, FinnTheme.radiusLg - 1) : 8
                            bottomRightRadius: slotRow.isLastItem ? Math.max(8, FinnTheme.radiusLg - 1) : 8
                            borderWidth: 0
                            specularRim: false
                            color: iconMa.containsPress ? root.segmentPressFill : root.segmentHoverFill
                            opacity: (iconMa.containsMouse || tileWrap.ctxOpen || tileWrap.dragging) ? 1.0 : 0.0
                            Behavior on opacity {
                                enabled: !FinnTheme.reducedMotion
                                NumberAnimation { duration: FinnTheme.motionHoverIn; easing.type: Easing.OutCubic }
                            }
                        }

                        // Centre the resting icon so the indicator fits in the lower inset.
                        Item {
                            width: 32
                            height: 32
                            x: Math.round((parent.width - width) / 2) + tileWrap.dragOffsetX
                            y: tileWrap.dragging && !FinnTheme.reducedMotion ? -17 : Math.round((parent.height - height) / 2)
                            z: tileWrap.dragging ? 20 : 1
                            scale: tileWrap.dragging || FinnTheme.reducedMotion ? 1 : (iconMa.containsPress ? 0.95 : (iconMa.containsMouse ? 1.085 : 1))
                            transform: Translate {
                                y: !FinnTheme.reducedMotion && !tileWrap.dragging && iconMa.containsMouse && !iconMa.containsPress ? -2 : 0
                                Behavior on y {
                                    enabled: !FinnTheme.reducedMotion
                                    NumberAnimation { duration: 135; easing.type: Easing.OutQuart }
                                }
                            }
                            Behavior on scale {
                                enabled: !FinnTheme.reducedMotion
                                NumberAnimation { duration: iconMa.containsPress ? 75 : 155; easing.type: Easing.OutQuart }
                            }

                            FinnIcon {
                                anchors.centerIn: parent
                                name: modelData.icon
                                size: 32
                                monochrome: false
                            }
                        }

                        // Taskbar indicator dots/pills inside the bottom of the 44px container
                        Row {
                            id: indicatorRow
                            visible: tileWrap.hasWindows
                            anchors.horizontalCenter: parent.horizontalCenter
                            anchors.bottom: parent.bottom
                            anchors.bottomMargin: 1
                            spacing: 3

                            readonly property color blueColor: FinnTheme.accent
                            readonly property color greyColor: FinnTheme.mute
                            readonly property bool singleOpen: tileWrap.openCount === 1 && tileWrap.minCount === 0
                            readonly property bool multiOpen: tileWrap.openCount >= 2 && tileWrap.minCount === 0
                            readonly property bool singleMin: tileWrap.openCount === 0 && tileWrap.minCount === 1
                            readonly property bool multiMin: tileWrap.openCount === 0 && tileWrap.minCount >= 2
                            readonly property bool mixedOpenMin: tileWrap.openCount >= 1 && tileWrap.minCount >= 1

                            Rectangle {
                                visible: indicatorRow.singleOpen || indicatorRow.singleMin
                                width: 12
                                height: 3
                                radius: 1.5
                                color: indicatorRow.singleOpen ? indicatorRow.blueColor : indicatorRow.greyColor
                            }

                            Rectangle {
                                visible: indicatorRow.multiOpen || indicatorRow.multiMin || indicatorRow.mixedOpenMin
                                width: 4
                                height: 4
                                radius: 2
                                color: (indicatorRow.multiOpen || indicatorRow.mixedOpenMin)
                                    ? indicatorRow.blueColor : indicatorRow.greyColor
                            }
                            Rectangle {
                                visible: indicatorRow.multiOpen || indicatorRow.multiMin || indicatorRow.mixedOpenMin
                                width: 4
                                height: 4
                                radius: 2
                                color: indicatorRow.multiOpen
                                    ? indicatorRow.blueColor : indicatorRow.greyColor
                            }
                        }

                        MouseArea {
                            id: iconMa
                            anchors.fill: parent
                            hoverEnabled: true
                            acceptedButtons: Qt.LeftButton | Qt.RightButton
                            cursorShape: tileWrap.dragging ? Qt.ClosedHandCursor : Qt.PointingHandCursor
                            property real pressGlobalX: 0
                            property bool movedEnough: false

                            onPressed: function(mouse) {
                                if (mouse.button === Qt.RightButton) {
                                    tileWrap.hoverOpen = false
                                    if (root.contextAppId === modelData.appId) {
                                        root.closeContextMenu()
                                    } else {
                                        ShellCorona.openPanel("dock-menu")
                                        root.contextAppId = modelData.appId
                                    }
                                    return
                                }
                                root.closeContextMenu()
                                pressGlobalX = mapToItem(appsRow, mouse.x, 0).x
                                movedEnough = false
                                tileWrap.dragOffsetX = 0
                            }

                            onPositionChanged: function(mouse) {
                                if (!(mouse.buttons & Qt.LeftButton) || !tileWrap.isPinned || root.pinnedCount < 2) {
                                    return
                                }
                                const curX = mapToItem(appsRow, mouse.x, 0).x
                                const dx = curX - pressGlobalX
                                if (!movedEnough && Math.abs(dx) >= 8) {
                                    movedEnough = true
                                    appsRow.dragTo = slotRow.itemIndex
                                    appsRow.dragFrom = slotRow.itemIndex
                                    tileWrap.hoverOpen = false
                                }
                                if (!tileWrap.dragging) return

                                const pitch = appsRow.slotPitch
                                const from = slotRow.itemIndex
                                tileWrap.dragOffsetX = Math.max(-from * pitch,
                                    Math.min((root.pinnedCount - 1 - from) * pitch, dx))
                                const crossedSlots = Math.sign(dx)
                                    * Math.floor(Math.abs(tileWrap.dragOffsetX) / pitch + 0.5)
                                appsRow.dragTo = from + crossedSlots
                            }

                            onReleased: function(mouse) {
                                if (mouse.button !== Qt.LeftButton) return
                                const wasDrag = movedEnough
                                const from = appsRow.dragFrom
                                const to = appsRow.dragTo
                                const withinDock = mouse.y >= 0 && mouse.y < height
                                tileWrap.dragOffsetX = 0
                                movedEnough = false
                                appsRow.finishDrag()
                                if (wasDrag) {
                                    // Changing the model can replace the delegate holding the mouse grab.
                                    if (withinDock && from >= 0 && from !== to)
                                        ShellCorona.movePinnedApp(from, to)
                                } else {
                                    tileWrap.hoverOpen = false
                                    ShellCorona.handleDockAppClick(modelData.appId, modelData.windowId || "")
                                }
                            }

                            onCanceled: {
                                tileWrap.dragOffsetX = 0
                                movedEnough = false
                                appsRow.finishDrag()
                            }
                        }
                    }
                }
            }
        }
    }

    // 2. Navigation / Home Buttons Pill (130x44: Search 43px | Home 44px | Open Windows 43px)
    // Instant active switching (no sliding background), full-height segmented hover & active states:
    //   - Search (left):     rounded top-left & bottom-left, square (0px) top-right & bottom-right
    //   - Home (middle):     square (0px) on all 4 corners
    //   - Overview (right):  square (0px) top-left & bottom-left, rounded top-right & bottom-right
    Item {
        id: navPill
        width: 130
        height: 44
        anchors.verticalCenter: parent.verticalCenter

        readonly property real outerCornerR: FinnTheme.radiusLg * (1.0 - root.expandT)

        FinnGlassPanel {
            anchors.fill: parent
            anchors.leftMargin: -root.halfGapGrow
            anchors.rightMargin: -root.halfGapGrow
            radius: FinnTheme.radiusLg
            shadow: false
            fillColor: root.pillFill
            borderColor: root.pillBorder
            borderWidth: FinnTheme.highContrast ? 1 : 0
            specularRim: false
            backdropBlur: root.pillBackdropBlur
            opacity: root.pillGlassOpacity
            visible: opacity > 0.01
        }

        Row {
            anchors.fill: parent
            spacing: 0

            // Leftmost: Search (rounded left corners, 0px right corners)
            Item {
                id: searchSeg
                width: 43
                height: 44
                readonly property bool isActive: ShellCorona.activePanel === "search"

                Accessible.role: Accessible.Button
                Accessible.name: qsTranslate("FinnOS", "Search")
                Accessible.checked: isActive
                Accessible.onPressAction: {
                    root.closeContextMenu()
                    ShellCorona.togglePanel("search")
                }

                FinnSquircle {
                    anchors.fill: parent
                    topLeftRadius: navPill.outerCornerR
                    bottomLeftRadius: navPill.outerCornerR
                    topRightRadius: 0
                    bottomRightRadius: 0
                    color: searchSeg.isActive
                        ? root.segmentActiveFill
                        : (searchMa.containsPress ? root.segmentPressFill
                            : (searchMa.containsMouse ? root.segmentHoverFill : "transparent"))
                    borderColor: searchSeg.isActive ? root.segmentActiveBorder : "transparent"
                    borderWidth: searchSeg.isActive ? 0.5 : 0
                    specularRim: false
                }

                FinnIcon {
                    anchors.centerIn: parent
                    name: "search-01"
                    size: 28
                    scale: FinnTheme.reducedMotion ? 1 : (searchMa.containsPress ? 0.90 : (searchMa.containsMouse ? 1.08 : 1))
                    Behavior on scale {
                        enabled: !FinnTheme.reducedMotion
                        NumberAnimation { duration: FinnTheme.motionHoverIn; easing.type: Easing.OutCubic }
                    }
                    tint: FinnTheme.ink
                }

                MouseArea {
                    id: searchMa
                    anchors.fill: parent
                    hoverEnabled: true
                    cursorShape: Qt.PointingHandCursor
                    onClicked: {
                        root.closeContextMenu()
                        ShellCorona.togglePanel("search")
                    }
                }
            }

            // Middle: Home (all 4 corners square 0px)
            Item {
                id: homeSeg
                width: 44
                height: 44
                readonly property bool isActive: ShellCorona.activePanel === "home"

                FinnSquircle {
                    anchors.fill: parent
                    radius: 0
                    color: homeSeg.isActive
                        ? root.segmentActiveFill
                        : (homeMa.containsPress ? root.segmentPressFill
                            : (homeMa.containsMouse ? root.segmentHoverFill : "transparent"))
                    borderColor: homeSeg.isActive ? root.segmentActiveBorder : "transparent"
                    borderWidth: homeSeg.isActive ? 0.5 : 0
                    specularRim: false
                }

                FinnIcon {
                    anchors.centerIn: parent
                    name: "home-filled"
                    size: 28
                    scale: FinnTheme.reducedMotion ? 1 : (homeMa.containsPress ? 0.90 : (homeMa.containsMouse ? 1.08 : 1))
                    Behavior on scale {
                        enabled: !FinnTheme.reducedMotion
                        NumberAnimation { duration: FinnTheme.motionHoverIn; easing.type: Easing.OutCubic }
                    }
                    tint: FinnTheme.ink
                }

                MouseArea {
                    id: homeMa
                    anchors.fill: parent
                    hoverEnabled: true
                    cursorShape: Qt.PointingHandCursor
                    onClicked: {
                        root.closeContextMenu()
                        ShellCorona.togglePanel("home")
                    }
                }
            }

            // Rightmost: Open Windows / Overview (0px left corners, rounded right corners)
            Item {
                id: overviewSeg
                width: 43
                height: 44
                readonly property bool isActive: ShellCorona.activePanel === "windows"

                FinnSquircle {
                    anchors.fill: parent
                    topLeftRadius: 0
                    bottomLeftRadius: 0
                    topRightRadius: navPill.outerCornerR
                    bottomRightRadius: navPill.outerCornerR
                    color: overviewSeg.isActive
                        ? root.segmentActiveFill
                        : (overviewMa.containsPress ? root.segmentPressFill
                            : (overviewMa.containsMouse ? root.segmentHoverFill : "transparent"))
                    borderColor: overviewSeg.isActive ? root.segmentActiveBorder : "transparent"
                    borderWidth: overviewSeg.isActive ? 0.5 : 0
                    specularRim: false
                }

                FinnIcon {
                    anchors.centerIn: parent
                    name: "view-open-windows"
                    size: 28
                    scale: FinnTheme.reducedMotion ? 1 : (overviewMa.containsPress ? 0.90 : (overviewMa.containsMouse ? 1.08 : 1))
                    Behavior on scale {
                        enabled: !FinnTheme.reducedMotion
                        NumberAnimation { duration: FinnTheme.motionHoverIn; easing.type: Easing.OutCubic }
                    }
                    tint: FinnTheme.ink
                }

                MouseArea {
                    id: overviewMa
                    anchors.fill: parent
                    hoverEnabled: true
                    cursorShape: Qt.PointingHandCursor
                    onClicked: {
                        root.closeContextMenu()
                        ShellCorona.togglePanel("windows")
                    }
                }
            }
        }
    }

    // 3. Hardware Options Pill (Live Volume, Network/Ethernet/Wi-Fi, Battery/AC -> Control Center)
    Item {
        id: hwPill
        width: ShellCorona.batteryAvailable ? 164 : 130
        height: 44
        anchors.verticalCenter: parent.verticalCenter
        readonly property bool isActive: ShellCorona.activePanel === "control"

        Accessible.role: Accessible.Button
        Accessible.name: qsTranslate("FinnOS", "Quick Settings")
        Accessible.description: ShellCorona.networkTitle + ", " + ShellCorona.networkSubtitle + ", " + ShellCorona.batteryText
        Accessible.checked: isActive
        Accessible.onPressAction: {
            root.closeContextMenu()
            ShellCorona.togglePanel("control")
        }

        FinnGlassPanel {
            anchors.fill: parent
            anchors.leftMargin: -root.halfGapGrow
            anchors.rightMargin: -root.halfGapGrow
            radius: FinnTheme.radiusLg
            shadow: false
            fillColor: root.pillFill
            borderColor: root.pillBorder
            borderWidth: FinnTheme.highContrast ? 1 : 0
            specularRim: false
            backdropBlur: root.pillBackdropBlur
            opacity: root.pillGlassOpacity
            visible: opacity > 0.01
        }

        // Full-pill hover & active state matching navPill
        FinnSquircle {
            anchors.fill: parent
            radius: FinnTheme.radiusLg * (1.0 - root.expandT)
            color: hwPill.isActive
                ? root.segmentActiveFill
                : (hwMa.containsPress ? root.segmentPressFill
                    : (hwMa.containsMouse ? root.segmentHoverFill : "transparent"))
            borderColor: hwPill.isActive ? root.segmentActiveBorder : "transparent"
            borderWidth: hwPill.isActive ? 0.5 : 0
            specularRim: false
        }

        Row {
            anchors.centerIn: parent
            spacing: ShellCorona.batteryAvailable ? 13 : 15

            FinnIcon {
                name: ShellCorona.volumeIcon
                size: 28
                tint: FinnTheme.ink
                opacity: (!ShellCorona.audioAvailable || ShellCorona.audioMuted) ? 0.50 : 1.0
                anchors.verticalCenter: parent.verticalCenter
            }

            FinnIcon {
                name: ShellCorona.networkIcon
                size: 28
                tint: FinnTheme.ink
                opacity: ShellCorona.networkActive ? 1.0 : 0.50
                anchors.verticalCenter: parent.verticalCenter
            }

            Row {
                spacing: 4
                anchors.verticalCenter: parent.verticalCenter

                FinnIcon {
                    name: ShellCorona.batteryIcon
                    size: 28
                    tint: (ShellCorona.batteryAvailable && !ShellCorona.batteryCharging && ShellCorona.batteryPercent <= 15)
                        ? FinnTheme.danger
                        : FinnTheme.ink
                    anchors.verticalCenter: parent.verticalCenter
                }

                Text {
                    visible: ShellCorona.batteryAvailable
                    text: ShellCorona.batteryPercent + "%"
                    color: FinnTheme.ink
                    font.family: FinnTheme.fontFamily
                    font.pixelSize: 13
                    font.weight: Font.Medium
                    anchors.verticalCenter: parent.verticalCenter
                }
            }
        }

        MouseArea {
            id: hwMa
            anchors.fill: parent
            hoverEnabled: true
            cursorShape: Qt.PointingHandCursor
            onClicked: {
                root.closeContextMenu()
                ShellCorona.togglePanel("control")
            }
        }
    }

    // 4. Date & Time Pill (154x44 -> Notification Center)
    Item {
        id: timePill
        width: 154
        height: 44
        anchors.verticalCenter: parent.verticalCenter
        readonly property bool isActive: ShellCorona.activePanel === "notifications"

        FinnGlassPanel {
            anchors.fill: parent
            anchors.leftMargin: -root.halfGapGrow
            radius: FinnTheme.radiusLg
            shadow: false
            fillColor: root.pillFill
            borderColor: root.pillBorder
            borderWidth: FinnTheme.highContrast ? 1 : 0
            specularRim: false
            backdropBlur: root.pillBackdropBlur
            opacity: root.pillGlassOpacity
            visible: opacity > 0.01
        }

        // Full-pill hover & active state matching navPill
        FinnSquircle {
            anchors.fill: parent
            radius: FinnTheme.radiusLg * (1.0 - root.expandT)
            color: timePill.isActive
                ? root.segmentActiveFill
                : (timeMa.containsPress ? root.segmentPressFill
                    : (timeMa.containsMouse ? root.segmentHoverFill : "transparent"))
            borderColor: timePill.isActive ? root.segmentActiveBorder : "transparent"
            borderWidth: timePill.isActive ? 0.5 : 0
            specularRim: false
        }

        Row {
            anchors.centerIn: parent
            spacing: 8

            Text {
                text: ShellCorona.dockDateText
                opacity: FinnTheme.highContrast ? 1 : 0.7
                color: FinnTheme.ink
                font.family: FinnTheme.fontFamily
                font.pixelSize: 16
                font.weight: Font.Normal
            }

            Text {
                text: ShellCorona.dockTimeText
                color: FinnTheme.ink
                font.family: FinnTheme.fontFamily
                font.pixelSize: 16
                font.weight: Font.Normal
            }
        }

        MouseArea {
            id: timeMa
            anchors.fill: parent
            hoverEnabled: true
            cursorShape: Qt.PointingHandCursor
            onClicked: {
                root.closeContextMenu()
                ShellCorona.togglePanel("notifications")
            }
        }
    }
}
