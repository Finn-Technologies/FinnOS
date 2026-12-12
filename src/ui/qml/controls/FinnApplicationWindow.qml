import QtQuick
import QtQuick.Window
import FinnUI 1.0

// Kirigami-inspired unified adaptive FinnOS Application Window.
// Automatically adapts chrome, navigation, and spacing across:
//   - Desktop: Figma split-pane (250px glass sidebar + floating 88x28 WindowOptions pill, zero 48px waste)
//   - Tablet:  Collapsible 68px NavRail + split content pane + touch-friendly controls
//   - Mobile:  Single-column master/detail stack + 56dp bottom navigation bar
//   - TV:      10-foot overscan-safe header + 1.5x typography + D-pad focus navigation
Window {
    id: root
    width: FinnLaunchWidth > 0 ? FinnLaunchWidth : 880
    height: FinnLaunchHeight > 0 ? FinnLaunchHeight : 540
    minimumWidth: (navItems.length > 0 && !isMobile && !isTv) ? 540 : 380
    minimumHeight: (navItems.length > 0 && !isMobile && !isTv) ? 400 : 280
    visible: true
    color: "transparent"
    flags: Qt.Window | Qt.FramelessWindowHint

    property string appTitle: "FinnOS App"
    property string pageTitle: ""
    property bool splitChrome: true
    property bool showSidebarSectionDividers: false
    property var navItems: [] // [{ id, label, icon, badgeColor, section }]
    property string activeNavId: navItems.length > 0 ? navItems[0].id : ""
    property bool showSidebarSearch: true
    property string sidebarSearchText: ""
    property bool mobileDetailOpen: false
    property bool fullBleedContent: false
    property real customSidebarWidth: 0
    property real sidebarWidthOverride: 0
    property color windowContentColor: FinnTheme.dark ? FinnTheme.bone : "#FFFFFF"
    property color windowSidebarTint: FinnTheme.dark ? "#850E121B" : "#78FFFFFF"

    default property alias pageContent: contentArea.data
    property alias headerActions: headerActionRow.data

    signal navSelected(string id)

    readonly property string formFactor: (FinnTheme.formFactorSetting === "tablet" || FinnTheme.formFactorSetting === "mobile" || FinnTheme.formFactorSetting === "tv")
        ? FinnTheme.formFactorSetting
        : "desktop"
    readonly property var ffMetrics: FinnTheme.formFactorMetrics(formFactor, width, height)
    readonly property bool isDesktop: formFactor === "desktop"
    readonly property bool isTablet: formFactor === "tablet"
    readonly property bool isMobile: formFactor === "mobile"
    readonly property bool isTv: formFactor === "tv"
    // Live UI scale relative to the process's launch QT_SCALE_FACTOR so running
    // FinnUI windows rescale smoothly on the fly without relaunching or double-scaling.
    readonly property real targetLiveScale: Math.max(0.5, Math.min(3.0, FinnTheme.scale / Math.max(0.5, FinnTheme.launchScale)))
    property real liveScale: targetLiveScale
    Behavior on liveScale {
        enabled: !FinnTheme.reducedMotion
        NumberAnimation { duration: 240; easing.type: Easing.OutQuint }
    }
    readonly property real logicalWidth: Math.max(1, root.width / Math.max(0.5, root.liveScale))
    readonly property real logicalHeight: Math.max(1, root.height / Math.max(0.5, root.liveScale))
    readonly property bool isEdgeToEdge: isMobile || isTv || root.visibility === Window.Maximized || root.visibility === Window.FullScreen
    readonly property bool compactSidebar: !isMobile && !isTv && (root.logicalWidth < 700 || (isTablet && root.logicalWidth < 840))

    function showToast(msg, sev) {
        toast.showToast(msg, sev || "info", 2800)
    }

    property var _contextMenuCallback: null

    function showContextMenu(x, y, items, callback) {
        _contextMenuCallback = callback || null
        contextMenu.openAt(x, y, items)
    }

    function showContextMenuFor(sourceItem, localX, localY, items, callback) {
        var pt = sourceItem ? sourceItem.mapToItem(contextMenu, localX, localY) : Qt.point(localX, localY)
        showContextMenu(pt.x, pt.y, items, callback)
    }

    function closeContextMenu() {
        contextMenu.close()
    }

    function selectNav(id) {
        if (activeNavId !== id && !FinnTheme.reducedMotion)
            pageEntrance.restart()
        activeNavId = id
        if (isMobile) mobileDetailOpen = true
        navSelected(id)
    }

    // All 4 corners strictly rounded (r=12); finn-comp provides real-time behind-window Liquid Glass
    FinnSquircle {
        id: frameBg
        anchors.fill: parent
        radius: root.isEdgeToEdge ? 0 : FinnTheme.radiusLg
        color: root.windowContentColor
        borderColor: root.isEdgeToEdge
            ? "transparent"
            : (FinnTheme.dark ? FinnTheme.withAlpha("#FFFFFF", 0.11) : "#16000000")
        borderWidth: root.isEdgeToEdge ? 0 : 0.75
        specularRim: false
        shadow: false
        sidebarWidth: (sidebarPane.visible ? sidebarPane.width : root.customSidebarWidth) * root.liveScale
        sidebarColor: root.windowSidebarTint
        sidebarBlur: !FinnTheme.waylandSession
        backdropBlur: !FinnTheme.waylandSession && root.windowContentColor.a < 0.99
    }

    Item {
        id: frameBody
        x: 0
        y: 0
        width: root.logicalWidth
        height: root.logicalHeight
        scale: root.liveScale
        transformOrigin: Item.TopLeft
        clip: true

        // Top 36px interactive drag region for moving frameless CSD windows across the desktop
        // Sits at z: -1 so interactive top-bar controls (URL bar, tabs, buttons) always receive clicks first!
        MouseArea {
            anchors.top: parent.top
            anchors.left: parent.left
            anchors.right: parent.right
            anchors.rightMargin: 100
            height: 36
            z: -1
            onPressed: root.startSystemMove()
            onDoubleClicked: {
                if (root.visibility === Window.Maximized) {
                    root.showNormal()
                } else {
                    root.showMaximized()
                }
            }
        }

        // ---- Desktop & Tablet & TV Split Sidebar / NavRail ----
        Item {
            id: sidebarPane
            visible: root.navItems.length > 0 && (!root.isMobile || !root.mobileDetailOpen)
            anchors.top: parent.top
            anchors.bottom: mobileBottomBar.visible ? mobileBottomBar.top : parent.bottom
            anchors.left: parent.left
            width: root.isMobile
                ? parent.width
                : (root.compactSidebar
                    ? 64
                    : (root.isTv
                        ? 300
                        : (root.sidebarWidthOverride > 0
                            ? root.sidebarWidthOverride
                            : (root.logicalWidth < 820 ? 204 : 250))))

            Behavior on width {
                enabled: !FinnTheme.reducedMotion
                NumberAnimation { duration: 220; easing.type: Easing.OutCubic }
            }

            Column {
                anchors.fill: parent
                anchors.leftMargin: root.compactSidebar ? 8 : 12
                anchors.rightMargin: root.compactSidebar ? 8 : 12
                anchors.topMargin: root.isTv ? 28 : (root.compactSidebar ? 20 : 32)
                anchors.bottomMargin: 12
                spacing: 0

                // App header title (Figma 71:172: x=12, y=32, 63x22, 16px Regular)
                Text {
                    visible: !root.compactSidebar
                    text: root.appTitle
                    width: parent.width
                    elide: Text.ElideRight
                    color: FinnTheme.ink
                    font.family: FinnTheme.fontFamily
                    font.pixelSize: root.isTv ? 26 : 16
                    font.weight: Font.Normal
                    height: root.isTv ? 34 : 22
                    verticalAlignment: Text.AlignVCenter
                }

                Item {
                    visible: !root.compactSidebar
                    width: 1
                    height: 10
                }

                // Sidebar search field (Figma 71:167: x=12, y=64, 226x30 pill)
                FinnSearchField {
                    visible: root.showSidebarSearch && !root.compactSidebar
                    width: parent.width
                    height: root.isTv ? 44 : (root.isMobile ? 40 : 30)
                    fontSize: root.isTv ? 16 : 12
                    placeholderText: qsTranslate("FinnOS", "Search anything")
                    onTextEdited: (t) => root.sidebarSearchText = t
                }

                Item {
                    visible: root.showSidebarSearch && !root.compactSidebar
                    width: 1
                    height: 20
                }

                Flickable {
                    width: parent.width
                    height: Math.max(40, parent.height - y)
                    id: navScroll
                    // Section headers settle after the repeater creates its rows.
                    function revealSelection() {
                        if (moving || !visible || height <= 0) return
                        for (let i = 0; i < navRows.count; ++i) {
                            const row = navRows.itemAt(i)
                            if (!row || !row.visible || row.itemData.id !== root.activeNavId) continue
                            const bottom = row.y + row.height
                            if (row.y < contentY) contentY = row.y
                            else if (bottom > contentY + height) contentY = bottom - height
                            return
                        }
                    }
                    onHeightChanged: Qt.callLater(revealSelection)
                    Connections {
                        target: root
                        function onActiveNavIdChanged() { Qt.callLater(navScroll.revealSelection) }
                    }
                    contentHeight: navCol.implicitHeight
                    clip: true
                    boundsBehavior: Flickable.DragOverBounds

                    Column {
                        id: navCol
                        onPositioningComplete: Qt.callLater(navScroll.revealSelection)
                        width: parent.width
                        spacing: root.isTv ? 6 : (root.showSidebarSectionDividers && navScroll.height < 450 ? 2 : 5)

                        Repeater {
                            id: navRows
                            model: root.navItems
                            delegate: Column {
                                width: navCol.width
                                readonly property var itemData: modelData
                                readonly property bool matchesFilter: root.sidebarSearchText.trim().length === 0 ||
                                    itemData.label.toLowerCase().indexOf(root.sidebarSearchText.trim().toLowerCase()) >= 0
                                visible: matchesFilter

                                Item {
                                    visible: index > 0 && itemData.section !== undefined &&
                                             root.navItems[index - 1].section !== itemData.section &&
                                             (!root.showSidebarSectionDividers || !root.sidebarSearchText.trim().length)
                                    width: parent.width
                                    height: root.isTv ? 18 : 14

                                    FinnDivider {
                                        visible: root.showSidebarSectionDividers
                                        anchors.left: parent.left
                                        anchors.right: parent.right
                                        anchors.leftMargin: 8
                                        anchors.rightMargin: 8
                                        anchors.verticalCenter: parent.verticalCenter
                                    }
                                }

                                Text {
                                    visible: itemData.sectionLabel !== undefined &&
                                             !root.compactSidebar &&
                                             (index === 0 || root.navItems[index - 1].section !== itemData.section)
                                    text: itemData.sectionLabel || ""
                                    color: FinnTheme.mute
                                    font.family: FinnTheme.fontFamily
                                    font.pixelSize: 11
                                    font.weight: Font.Medium
                                    leftPadding: 8
                                    bottomPadding: 4
                                }

                                FinnNavItem {
                                    width: parent.width
                                    label: itemData.label
                                    iconName: itemData.icon || "info"
                                    badgeColor: itemData.badgeColor || FinnTheme.accent
                                    iconTint: itemData.iconTint !== undefined ? itemData.iconTint : "transparent"
                                    useBadgeCircle: itemData.badgeColor !== undefined
                                    useAvatar: itemData.useAvatar === true
                                    avatarColorId: itemData.avatarColorId || ""
                                    selected: root.activeNavId === itemData.id
                                    compactRail: root.compactSidebar
                                    tvMode: root.isTv
                                    onClicked: root.selectNav(itemData.id)
                                }
                            }
                        }
                    }
                }
            }

            // Hairline right divider
            FinnDivider {
                visible: !root.isMobile
                vertical: true
                anchors.top: parent.top
                anchors.bottom: parent.bottom
                anchors.right: parent.right
            }
        }

        // ---- Main Content Pane ----
        Item {
            id: mainPane
            visible: !root.isMobile || root.mobileDetailOpen || root.navItems.length === 0
            anchors.top: parent.top
            anchors.bottom: mobileBottomBar.visible ? mobileBottomBar.top : parent.bottom
            anchors.left: (sidebarPane.visible && !root.isMobile) ? sidebarPane.right : parent.left
            anchors.right: parent.right

            // Window drag area on Desktop/Tablet top band (z: -1 so fullBleedContent controls receive clicks)
            MouseArea {
                visible: !root.isMobile && !root.isTv
                anchors.top: parent.top
                anchors.left: parent.left
                anchors.right: parent.right
                height: 40
                z: -1
                onPressed: root.startSystemMove()
                onDoubleClicked: {
                    if (root.visibility === Window.Maximized) root.showNormal()
                    else root.showMaximized()
                }
            }

            // Floating Window Controls Pill (Figma 20:106 at top-right: x=w-94, y=6)
            FinnWindowControls {
                id: winControls
                visible: root.isDesktop || root.isTablet
                anchors.top: parent.top
                anchors.topMargin: 6
                anchors.right: parent.right
                anchors.rightMargin: 6
                z: 20
                maximized: root.visibility === Window.Maximized || root.visibility === Window.FullScreen
                onMinimizeRequested: root.showMinimized()
                onSnapLayoutRequested: function(preset) {
                    // The click that chose the tile already focused this
                    // window in the compositor; ask it to snap us (and to
                    // offer the remaining sides for split screen).
                    root.requestActivate()
                    FinnTheme.requestSnapLayout(root.title.length > 0 ? root.title : root.appTitle, preset)
                }
                onMaximizeRequested: {
                    if (root.visibility === Window.Maximized || root.visibility === Window.FullScreen) {
                        root.showNormal()
                    } else {
                        root.showMaximized()
                    }
                }
                onCloseRequested: root.close()
            }

            // Reserve the controls band when a wide toolbar needs a second line.
            // Measure the actions before wrapping so resizing cannot oscillate
            // between stacked and inline layouts.
            Item {
                id: headerRow
                visible: !root.fullBleedContent
                anchors.top: parent.top
                anchors.topMargin: root.isTv ? 28 : (stacked ? 6 : (hasActions && winControls.visible ? 38 : 32))
                anchors.left: parent.left
                anchors.right: parent.right
                anchors.leftMargin: root.isTv ? 32 : 12
                anchors.rightMargin: anchors.leftMargin
                readonly property real naturalActionsWidth: {
                    let sum = 0
                    const items = headerActionRow.visibleChildren
                    for (let i = 0; i < items.length; ++i)
                        sum += items[i].width + (i ? headerActionRow.spacing : 0)
                    return sum
                }
                readonly property bool hasActions: naturalActionsWidth > 0
                readonly property real titleStart: backButton.visible ? backButton.width + 8 : 0
                readonly property bool stacked: hasActions && width < titleStart + 148 + naturalActionsWidth
                readonly property real lineHeight: Math.max(root.isTv ? 36 : 22,
                    backButton.visible ? backButton.height : 0,
                    stacked ? 28 : headerActionRow.implicitHeight)
                height: stacked ? headerActionRow.y + headerActionRow.implicitHeight : lineHeight

                FinnIconButton {
                    id: backButton
                    visible: root.isMobile && root.mobileDetailOpen && root.navItems.length > 0
                    iconName: "chevron-left"
                    buttonSize: 32
                    iconSize: 18
                    onClicked: root.mobileDetailOpen = false
                }

                Text {
                    x: headerRow.titleStart
                    height: headerRow.lineHeight
                    width: Math.max(0, headerRow.width - x - (headerRow.stacked || !headerRow.hasActions
                        ? (winControls.visible ? winControls.width + 4 : 0)
                        : headerRow.naturalActionsWidth + 12))
                    text: root.pageTitle.length > 0 ? root.pageTitle : root.appTitle
                    textFormat: Text.PlainText
                    elide: Text.ElideRight
                    verticalAlignment: Text.AlignVCenter
                    color: FinnTheme.ink
                    font.family: FinnTheme.fontFamily
                    font.pixelSize: root.isTv ? 28 : 16
                    font.weight: Font.Medium
                }

                Flow {
                    id: headerActionRow
                    spacing: 8
                    width: Math.max(0, Math.min(headerRow.width, headerRow.naturalActionsWidth))
                    x: headerRow.stacked ? 0 : headerRow.width - width
                    y: headerRow.stacked ? headerRow.lineHeight + 6 : (headerRow.lineHeight - implicitHeight) / 2
                }
            }

            // Application Page Body (Figma 71:88 / 20:102: x=12, y=64, w=526)
            Item {
                id: contentArea
                NumberAnimation on opacity {
                    id: pageEntrance
                    running: false
                    from: 0.72
                    to: 1
                    duration: FinnTheme.motionHoverIn
                    easing.type: Easing.OutCubic
                }
                Connections {
                    target: FinnTheme
                    function onChanged() {
                        if (FinnTheme.reducedMotion) pageEntrance.complete()
                    }
                }
                anchors.top: root.fullBleedContent ? parent.top : headerRow.bottom
                anchors.topMargin: root.fullBleedContent ? 0 : (root.isTv ? 18 : 10)
                anchors.left: parent.left
                anchors.leftMargin: root.fullBleedContent ? 0 : (root.isTv ? 32 : 12)
                anchors.right: parent.right
                anchors.rightMargin: root.fullBleedContent ? 0 : (root.isTv ? 32 : 12)
                anchors.bottom: parent.bottom
                anchors.bottomMargin: root.fullBleedContent ? 0 : (root.isTv ? 24 : 12)
            }
        }

        // ---- Mobile 56dp Bottom Navigation Bar ----
        Rectangle {
            id: mobileBottomBar
            visible: root.isMobile && root.navItems.length > 0
            anchors.left: parent.left
            anchors.right: parent.right
            anchors.bottom: parent.bottom
            height: 56
            color: FinnTheme.glassPanel

            FinnDivider {
                anchors.top: parent.top
                anchors.left: parent.left
                anchors.right: parent.right
            }

            Row {
                anchors.fill: parent
                Repeater {
                    model: root.navItems.slice(0, 5)
                    delegate: Item {
                        width: mobileBottomBar.width / Math.max(1, Math.min(5, root.navItems.length))
                        height: mobileBottomBar.height
                        readonly property bool isSel: root.activeNavId === modelData.id

                        Column {
                            anchors.centerIn: parent
                            spacing: 2

                            FinnIcon {
                                visible: modelData.useAvatar !== true
                                anchors.horizontalCenter: parent.horizontalCenter
                                name: modelData.icon || "info"
                                size: 20
                                tint: isSel ? FinnTheme.accent : FinnTheme.dim
                            }

                            FinnAvatar {
                                visible: modelData.useAvatar === true
                                anchors.horizontalCenter: parent.horizontalCenter
                                width: 20
                                height: 20
                                colorId: modelData.avatarColorId || ""
                            }

                            Text {
                                anchors.horizontalCenter: parent.horizontalCenter
                                text: modelData.label
                                color: isSel ? FinnTheme.accent : FinnTheme.dim
                                font.family: FinnTheme.fontFamily
                                font.pixelSize: 10
                                elide: Text.ElideRight
                            }
                        }

                        MouseArea {
                            anchors.fill: parent
                            onClicked: root.selectNav(modelData.id)
                        }
                    }
                }
            }
        }

        // ---- Floating Toast Notification ----
        FinnToast {
            id: toast
            width: Math.max(0, Math.min(implicitWidth, parent.width - 32))
            anchors.horizontalCenter: parent.horizontalCenter
            anchors.bottom: mobileBottomBar.visible ? mobileBottomBar.top : parent.bottom
            anchors.bottomMargin: 16
            z: 50
        }

        // ---- In-Window Context Menu ----
        FinnContextMenu {
            id: contextMenu
            onTriggered: function(itemId) {
                var cb = root._contextMenuCallback
                root._contextMenuCallback = null
                if (cb) cb(itemId)
            }
            onClosed: {
                root._contextMenuCallback = null
            }
        }

        // ---- Interactive 8-Direction Edge & Corner Resize Handles ----
        // Sits above content (z: 15) and below floating window controls (z: 20)
        // so every edge and corner shows directional resize pointers and resizes smoothly.
        Item {
            id: resizeHandles
            anchors.fill: parent
            z: 15
            visible: !root.isEdgeToEdge && !root.isMobile && !root.isTv

            readonly property int edgeThickness: 5
            readonly property int cornerSize: 12

            // Left edge
            MouseArea {
                anchors.left: parent.left
                anchors.top: parent.top
                anchors.bottom: parent.bottom
                anchors.topMargin: resizeHandles.cornerSize
                anchors.bottomMargin: resizeHandles.cornerSize
                width: resizeHandles.edgeThickness
                hoverEnabled: true
                cursorShape: Qt.SizeHorCursor
                onPressed: root.startSystemResize(Qt.LeftEdge)
            }
            // Right edge
            MouseArea {
                anchors.right: parent.right
                anchors.top: parent.top
                anchors.bottom: parent.bottom
                anchors.topMargin: resizeHandles.cornerSize
                anchors.bottomMargin: resizeHandles.cornerSize
                width: resizeHandles.edgeThickness
                hoverEnabled: true
                cursorShape: Qt.SizeHorCursor
                onPressed: root.startSystemResize(Qt.RightEdge)
            }
            // Top edge
            MouseArea {
                anchors.top: parent.top
                anchors.left: parent.left
                anchors.right: parent.right
                anchors.leftMargin: resizeHandles.cornerSize
                anchors.rightMargin: resizeHandles.cornerSize
                height: resizeHandles.edgeThickness
                hoverEnabled: true
                cursorShape: Qt.SizeVerCursor
                onPressed: root.startSystemResize(Qt.TopEdge)
            }
            // Bottom edge
            MouseArea {
                anchors.bottom: parent.bottom
                anchors.left: parent.left
                anchors.right: parent.right
                anchors.leftMargin: resizeHandles.cornerSize
                anchors.rightMargin: resizeHandles.cornerSize
                height: resizeHandles.edgeThickness
                hoverEnabled: true
                cursorShape: Qt.SizeVerCursor
                onPressed: root.startSystemResize(Qt.BottomEdge)
            }
            // Top-Left corner
            MouseArea {
                anchors.left: parent.left
                anchors.top: parent.top
                width: resizeHandles.cornerSize
                height: resizeHandles.cornerSize
                hoverEnabled: true
                cursorShape: Qt.SizeFDiagCursor
                onPressed: root.startSystemResize(Qt.TopEdge | Qt.LeftEdge)
            }
            // Top-Right corner
            MouseArea {
                anchors.right: parent.right
                anchors.top: parent.top
                width: resizeHandles.cornerSize
                height: resizeHandles.cornerSize
                hoverEnabled: true
                cursorShape: Qt.SizeBDiagCursor
                onPressed: root.startSystemResize(Qt.TopEdge | Qt.RightEdge)
            }
            // Bottom-Left corner
            MouseArea {
                anchors.left: parent.left
                anchors.bottom: parent.bottom
                width: resizeHandles.cornerSize
                height: resizeHandles.cornerSize
                hoverEnabled: true
                cursorShape: Qt.SizeBDiagCursor
                onPressed: root.startSystemResize(Qt.BottomEdge | Qt.LeftEdge)
            }
            // Bottom-Right corner
            MouseArea {
                anchors.right: parent.right
                anchors.bottom: parent.bottom
                width: resizeHandles.cornerSize
                height: resizeHandles.cornerSize
                hoverEnabled: true
                cursorShape: Qt.SizeFDiagCursor
                onPressed: root.startSystemResize(Qt.BottomEdge | Qt.RightEdge)
            }
        }
    }
}
