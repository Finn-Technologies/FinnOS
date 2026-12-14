import QtQuick
import FinnUI 1.0

// Exact Figma Home Menu (4:24 / 4:60: 585x460, r=12, glass panel + 50px frosted footer)
Item {
    id: root
    property bool shown: false
    property string activeCategory: ""
    property string displayedCategory: ""
    property string menuAppId: ""
    property string menuAppName: ""
    property real menuX: 0
    property real menuY: 0

    function openAppContextMenu(appId, appName, anchorItem) {
        if (!appId || appId.length === 0) return
        const pt = anchorItem.mapToItem(root, anchorItem.width * 0.5, anchorItem.height)
        menuAppId = appId
        menuAppName = appName || appId
        menuX = Math.max(10, Math.min(root.width - 176 - 10, Math.round(pt.x - 88)))
        menuY = Math.max(10, Math.min(root.height - 96 - 10, Math.round(pt.y + 4)))
    }

    function closeAppContextMenu() {
        menuAppId = ""
        menuAppName = ""
    }

    readonly property int folderPageSize: 6
    readonly property color hoverClear: FinnTheme.withAlpha(FinnTheme.surfaceHover, 0.0)
    readonly property color folderTileBase: FinnTheme.withAlpha(FinnTheme.tile, FinnTheme.dark ? 0.72 : 0.85)
    readonly property color folderTileHover: FinnTheme.dark
        ? FinnTheme.withAlpha("#2C3240", 0.84)
        : FinnTheme.withAlpha("#E4E7EC", 0.90)
    readonly property color folderTilePressed: FinnTheme.dark
        ? FinnTheme.withAlpha("#373E4F", 0.90)
        : FinnTheme.withAlpha("#D5DAE2", 0.94)

    width: 585
    height: 460
    focus: shown
    visible: openSpring.value > 0.01
    opacity: Math.max(0.0, Math.min(1.0, openSpring.value))
    transform: Translate { y: (1.0 - openSpring.value) * 10 }
    scale: 0.975 + 0.025 * openSpring.value

    function prevFolderPage() {
        if (root.activeCategory.length === 0 || folderPager.count <= 1) return false
        if (folderPager.currentIndex > 0) {
            folderPager.currentIndex -= 1
            return true
        }
        return false
    }

    function nextFolderPage() {
        if (root.activeCategory.length === 0 || folderPager.count <= 1) return false
        if (folderPager.currentIndex < folderPager.count - 1) {
            folderPager.currentIndex += 1
            return true
        }
        return false
    }

    Keys.onLeftPressed: function(event) {
        if (root.activeCategory.length > 0 && folderPager.count > 1) {
            root.prevFolderPage()
            event.accepted = true
        }
    }
    Keys.onRightPressed: function(event) {
        if (root.activeCategory.length > 0 && folderPager.count > 1) {
            root.nextFolderPage()
            event.accepted = true
        }
    }
    Keys.onEscapePressed: function(event) {
        if (root.activeCategory.length > 0) {
            root.activeCategory = ""
        } else {
            ShellCorona.closePanels()
        }
        event.accepted = true
    }
    Keys.onPressed: function(event) {
        if (root.activeCategory.length > 0 && folderPager.count > 1) {
            if (event.key === Qt.Key_PageUp) {
                root.prevFolderPage()
                event.accepted = true
            } else if (event.key === Qt.Key_PageDown) {
                root.nextFolderPage()
                event.accepted = true
            }
        }
    }

    FinnSpring {
        id: openSpring
        preset: "popover"
        onValueChanged: {
            const topLeft = root.mapToItem(null, 0, 0)
            const bottomRight = root.mapToItem(null, root.width, root.height)
            const scale = Math.abs(bottomRight.x - topLeft.x) / root.width
            ShellCorona.setPopoverBlurGeometry("home", topLeft.x, topLeft.y,
                Math.abs(bottomRight.x - topLeft.x), Math.abs(bottomRight.y - topLeft.y),
                12 * scale, value)
        }
    }
    FinnSpring {
        id: folderSpring
        preset: "popover"
    }
    Component.onCompleted: {
        openSpring.snap(shown ? 1.0 : 0.0)
        folderSpring.snap(0.0)
    }
    onShownChanged: {
        if (!shown) {
            activeCategory = ""
            closeAppContextMenu()
        } else {
            root.forceActiveFocus()
        }
        openSpring.target = shown ? 1.0 : 0.0
    }
    onActiveCategoryChanged: {
        folderWheelH.accum = 0
        wheelResetTimer.stop()
        if (activeCategory.length > 0) {
            displayedCategory = activeCategory
            folderPager.currentIndex = 0
            folderPager.positionViewAtBeginning()
            folderSpring.target = 1.0
            root.forceActiveFocus()
        } else {
            folderSpring.target = 0.0
        }
    }

    readonly property var favorites: {
        Qt.uiLanguage
        ShellApps.catalogVersion
        return ShellApps.favoriteApps(10)
    }
    readonly property var folders: {
        ShellApps.catalogVersion
        return ShellApps.categoryFolders()
    }
    readonly property var recents: {
        Qt.uiLanguage
        ShellApps.catalogVersion
        return ShellApps.recentApps(8)
    }
    readonly property var activeCategoryApps: {
        Qt.uiLanguage
        ShellApps.catalogVersion
        return root.displayedCategory.length > 0 ? ShellApps.appsInCategory(root.displayedCategory) : []
    }
    readonly property var activeCategoryPages: {
        var apps = root.activeCategoryApps
        if (!apps || apps.length === 0) return []
        var pages = []
        for (var i = 0; i < apps.length; i += root.folderPageSize) {
            pages.push(apps.slice(i, i + root.folderPageSize))
        }
        return pages
    }

    FinnGlassPanel {
        anchors.fill: parent
        radius: FinnTheme.radiusLg
        shadow: false
        outerShadow: true
        backdropBlur: !ShellCorona.waylandSession

        // Consume clicks inside popover so backdrop doesn't close it
        MouseArea {
            anchors.fill: parent
            onClicked: root.closeAppContextMenu()
        }

        // Main content area (height 410px above 50px footer)
        Item {
            anchors.top: parent.top
            anchors.left: parent.left
            anchors.right: parent.right
            height: 410

            // ---- Top-Left: Your favorite apps (Figma 4:109, 4:196) ----
            Text {
                x: 15
                y: 16
                text: qsTranslate("FinnOS", "Your favorite apps")
                color: FinnTheme.ink
                font.family: FinnTheme.fontFamily
                font.pixelSize: 15
            }

            Grid {
                x: 15
                y: 44
                width: 270
                columns: 2
                columnSpacing: 10
                rowSpacing: 10

                Repeater {
                    model: root.favorites
                    delegate: Item {
                        width: 130
                        height: 32

                        FinnSquircle {
                            anchors.fill: parent
                            radius: FinnTheme.radiusMd
                            color: favMa.containsPress ? FinnTheme.surfacePressed : (favMa.containsMouse ? FinnTheme.surfaceHover : root.hoverClear)
                            borderWidth: 0

                            Behavior on color {
                                enabled: !FinnTheme.reducedMotion
                                ColorAnimation {
                                    duration: favMa.containsMouse ? FinnTheme.motionHoverIn : 180
                                    easing.type: Easing.OutCubic
                                }
                            }
                        }

                        Row {
                            anchors.fill: parent
                            spacing: 10

                            FinnIcon {
                                name: modelData.icon
                                size: 32
                                monochrome: false
                                anchors.verticalCenter: parent.verticalCenter
                            }

                            Text {
                                text: modelData.name
                                color: FinnTheme.ink
                                font.family: FinnTheme.fontFamily
                                font.pixelSize: 13
                                font.weight: Font.Normal
                                elide: Text.ElideRight
                                width: 96
                                anchors.verticalCenter: parent.verticalCenter
                            }
                        }

                        MouseArea {
                            id: favMa
                            anchors.fill: parent
                            hoverEnabled: true
                            acceptedButtons: Qt.LeftButton | Qt.RightButton
                            cursorShape: Qt.PointingHandCursor
                            onClicked: function(mouse) {
                                if (mouse.button === Qt.RightButton) {
                                    root.openAppContextMenu(modelData.appId, modelData.name, parent)
                                } else {
                                    root.closeAppContextMenu()
                                    ShellCorona.launchApp(modelData.appId)
                                }
                            }
                        }
                    }
                }
            }

            // ---- Vertical Divider (Figma 4:100: x=293, y=96, h=100) ----
            Rectangle {
                x: 293
                y: 96
                width: 1
                height: 100
                color: FinnTheme.dark ? FinnTheme.withAlpha("#FFFFFF", 0.35) : FinnTheme.withAlpha("#000000", 0.35)
            }

            // ---- Top-Right: All Apps category folders (Figma 4:69, 4:187) ----
            Row {
                x: 310
                y: 16
                height: 22
                spacing: 6

                FinnIconButton {
                    visible: root.activeCategory.length > 0
                    iconName: "chevron-left"
                    buttonSize: 22
                    iconSize: 14
                    anchors.verticalCenter: parent.verticalCenter
                    onClicked: root.activeCategory = ""
                }

                Text {
                    text: root.activeCategory.length > 0
                        ? qsTranslate("FinnOS", root.activeCategory) : qsTranslate("FinnOS", "All Apps")
                    color: FinnTheme.ink
                    font.family: FinnTheme.fontFamily
                    font.pixelSize: 15
                    anchors.verticalCenter: parent.verticalCenter

                    MouseArea {
                        anchors.fill: parent
                        enabled: root.activeCategory.length > 0
                        cursorShape: enabled ? Qt.PointingHandCursor : Qt.ArrowCursor
                        onClicked: root.activeCategory = ""
                    }
                }
            }

            // Folder grid (3x2, 80x80 tiles r=14, Figma 4:132)
            Grid {
                visible: folderSpring.value < 0.99
                enabled: root.activeCategory.length === 0
                opacity: Math.max(0.0, Math.min(1.0, 1.0 - folderSpring.value))
                scale: 1.0 + 0.04 * folderSpring.value
                x: 310
                y: 44
                columns: 3
                columnSpacing: 10
                rowSpacing: 10

                Repeater {
                    model: root.folders
                    delegate: Column {
                        id: folderDelegate
                        readonly property var folderIcons: modelData.icons
                        readonly property string folderName: modelData.name
                        width: 80
                        spacing: 5

                        Item {
                            width: 80
                            height: 80

                            FinnSquircle {
                                anchors.fill: parent
                                radius: FinnTheme.radiusFolder
                                color: fMa.containsPress
                                    ? root.folderTilePressed
                                    : (fMa.containsMouse ? root.folderTileHover : root.folderTileBase)
                                borderWidth: 0
                                specularRim: false

                                Behavior on color {
                                    enabled: !FinnTheme.reducedMotion
                                    ColorAnimation {
                                        duration: fMa.containsMouse ? FinnTheme.motionHoverIn : 180
                                        easing.type: Easing.OutCubic
                                    }
                                }
                            }

                            // Empty category subtle glyph (never fake/pad unrelated app icons)
                            FinnIcon {
                                visible: folderDelegate.folderIcons.length === 0
                                anchors.centerIn: parent
                                size: 26
                                name: folderDelegate.folderName === "Internet" ? "globe" : "grid"
                                tint: FinnTheme.mute
                                opacity: 0.45
                            }

                            // Exact Figma 4:133 folder layout: 3x 32x32 icons at (6,6), (42,6), (6,42) + 2x2 15x15 cluster at (42,42)
                            FinnIcon {
                                visible: folderDelegate.folderIcons.length > 0
                                x: 6; y: 6; size: 32; monochrome: false
                                name: folderDelegate.folderIcons.length > 0 ? folderDelegate.folderIcons[0] : ""
                            }
                            FinnIcon {
                                visible: folderDelegate.folderIcons.length > 1
                                x: 42; y: 6; size: 32; monochrome: false
                                name: folderDelegate.folderIcons.length > 1 ? folderDelegate.folderIcons[1] : ""
                            }
                            FinnIcon {
                                visible: folderDelegate.folderIcons.length > 2
                                x: 6; y: 42; size: 32; monochrome: false
                                name: folderDelegate.folderIcons.length > 2 ? folderDelegate.folderIcons[2] : ""
                            }
                            Repeater {
                                model: Math.max(0, Math.min(4, folderDelegate.folderIcons.length - 3))
                                delegate: FinnIcon {
                                    x: 42 + (index % 2) * 17
                                    y: 42 + Math.floor(index / 2) * 17
                                    size: 15
                                    monochrome: false
                                    name: folderDelegate.folderIcons[3 + index]
                                }
                            }

                            MouseArea {
                                id: fMa
                                anchors.fill: parent
                                hoverEnabled: true
                                cursorShape: Qt.PointingHandCursor
                                onClicked: root.activeCategory = folderDelegate.folderName
                            }
                        }

                        Text {
                            width: 80
                            horizontalAlignment: Text.AlignHCenter
                            text: qsTranslate("FinnOS", folderDelegate.folderName)
                            color: FinnTheme.ink
                            font.family: FinnTheme.fontFamily
                            font.pixelSize: 11
                            elide: Text.ElideRight
                        }
                    }
                }
            }

            // Enlarged gridded folder with horizontally paged apps (3x2 per page, clipped inside bounds)
            Item {
                id: enlargedFolder
                visible: folderSpring.value > 0.01
                enabled: root.activeCategory.length > 0
                opacity: Math.max(0.0, Math.min(1.0, folderSpring.value))
                scale: 0.92 + 0.08 * folderSpring.value
                x: 310
                y: 44
                width: 260
                height: 208

                FinnSquircle {
                    anchors.fill: parent
                    radius: FinnTheme.radiusFolder
                    color: root.folderTileBase
                    borderColor: FinnTheme.hairSoft
                    borderWidth: 0.5
                    specularRim: false
                }

                Item {
                    anchors.fill: parent
                    clip: true

                    Timer {
                        id: wheelCooldown
                        interval: 220
                    }

                    Timer {
                        id: wheelResetTimer
                        interval: 180
                        onTriggered: folderWheelH.accum = 0
                    }

                    // Overlay horizontal trackpad gesture handler above ListView.
                    // Qt 6 WheelHandler defaults to Qt.Vertical, so setting
                    // orientation: Qt.Horizontal explicitly captures two-finger
                    // left/right trackpad swipes (pixelDelta.x / angleDelta.x)
                    // without reacting to vertical up/down scrolling or blocking clicks.
                    Item {
                        anchors.fill: parent
                        z: 10

                        WheelHandler {
                            id: folderWheelH
                            orientation: Qt.Horizontal
                            enabled: root.activeCategory.length > 0 && folderPager.count > 1
                            acceptedDevices: PointerDevice.AllDevices
                            property real accum: 0
                            onWheel: function(event) {
                                var usePixel = Math.abs(event.pixelDelta.x) > 0
                                var delta = usePixel ? event.pixelDelta.x : event.angleDelta.x
                                if (delta === 0) return

                                wheelResetTimer.restart()
                                if (wheelCooldown.running) {
                                    event.accepted = true
                                    return
                                }

                                if ((accum > 0 && delta < 0) || (accum < 0 && delta > 0)) {
                                    accum = 0
                                }
                                accum += delta

                                var threshold = usePixel ? 24 : 45
                                if (accum <= -threshold) {
                                    accum = 0
                                    if (root.nextFolderPage()) wheelCooldown.restart()
                                } else if (accum >= threshold) {
                                    accum = 0
                                    if (root.prevFolderPage()) wheelCooldown.restart()
                                }
                                event.accepted = true
                            }
                        }
                    }

                    // Empty category state
                    Column {
                        visible: root.activeCategoryPages.length === 0
                        anchors.centerIn: parent
                        spacing: 8

                        FinnIcon {
                            anchors.horizontalCenter: parent.horizontalCenter
                            size: 28
                            name: root.displayedCategory === "Internet" ? "globe" : "grid"
                            tint: FinnTheme.mute
                            opacity: 0.5
                        }

                        Text {
                            anchors.horizontalCenter: parent.horizontalCenter
                            text: qsTranslate("FinnOS", "No apps in %1").arg(qsTranslate("FinnOS", root.displayedCategory))
                            color: FinnTheme.mute
                            font.family: FinnTheme.fontFamily
                            font.pixelSize: 12
                        }
                    }

                    // Horizontally scrollable pages of 3x2 app tiles
                    ListView {
                        id: folderPager
                        visible: root.activeCategoryPages.length > 0
                        anchors.top: parent.top
                        anchors.left: parent.left
                        anchors.right: parent.right
                        anchors.bottom: parent.bottom
                        anchors.topMargin: 8
                        anchors.bottomMargin: count > 1 ? 22 : 8
                        clip: true
                        orientation: ListView.Horizontal
                        snapMode: ListView.SnapOneItem
                        highlightRangeMode: ListView.StrictlyEnforceRange
                        highlightMoveDuration: FinnTheme.reducedMotion ? 0 : 220
                        boundsBehavior: Flickable.DragOverBounds
                        interactive: count > 1
                        model: root.activeCategoryPages

                        delegate: Item {
                            width: folderPager.width
                            height: folderPager.height

                            Grid {
                                anchors.left: parent.left
                                anchors.leftMargin: 10
                                anchors.right: parent.right
                                anchors.rightMargin: 10
                                anchors.top: parent.top
                                columns: 3
                                columnSpacing: 4
                                rowSpacing: 6

                                Repeater {
                                    model: modelData
                                    delegate: Item {
                                        width: 77
                                        height: 84

                                        FinnSquircle {
                                            anchors.fill: parent
                                            radius: FinnTheme.radiusMd
                                            color: catAppMa.containsPress
                                                ? FinnTheme.surfacePressed
                                                : (catAppMa.containsMouse ? FinnTheme.surfaceHover : root.hoverClear)
                                            borderWidth: 0
                                            specularRim: false

                                            Behavior on color {
                                                enabled: !FinnTheme.reducedMotion
                                                ColorAnimation {
                                                    duration: catAppMa.containsMouse ? FinnTheme.motionHoverIn : 180
                                                    easing.type: Easing.OutCubic
                                                }
                                            }
                                        }

                                        Column {
                                            anchors.centerIn: parent
                                            width: parent.width - 6
                                            spacing: 5

                                            FinnIcon {
                                                name: modelData.icon
                                                size: 38
                                                monochrome: false
                                                anchors.horizontalCenter: parent.horizontalCenter
                                            }

                                            Text {
                                                width: parent.width
                                                horizontalAlignment: Text.AlignHCenter
                                                text: modelData.name
                                                color: FinnTheme.ink
                                                font.family: FinnTheme.fontFamily
                                                font.pixelSize: 11
                                                elide: Text.ElideRight
                                                maximumLineCount: 1
                                            }
                                        }

                                        MouseArea {
                                            id: catAppMa
                                            anchors.fill: parent
                                            hoverEnabled: true
                                            acceptedButtons: Qt.LeftButton | Qt.RightButton
                                            cursorShape: Qt.PointingHandCursor
                                            onClicked: function(mouse) {
                                                if (mouse.button === Qt.RightButton) {
                                                    root.openAppContextMenu(modelData.appId, modelData.name, parent)
                                                } else {
                                                    root.closeAppContextMenu()
                                                    ShellCorona.launchApp(modelData.appId)
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }

                    // Page indicator pills (shown when a category spans multiple pages)
                    Row {
                        id: pageDots
                        visible: folderPager.count > 1
                        anchors.horizontalCenter: parent.horizontalCenter
                        anchors.bottom: parent.bottom
                        anchors.bottomMargin: 8
                        spacing: 6

                        Repeater {
                            model: folderPager.count
                            delegate: Rectangle {
                                readonly property bool isCurrent: index === folderPager.currentIndex
                                width: isCurrent ? 14 : 6
                                height: 6
                                radius: 3
                                color: isCurrent
                                    ? FinnTheme.withAlpha(FinnTheme.ink, 0.55)
                                    : FinnTheme.withAlpha(FinnTheme.mute, 0.35)

                                Behavior on width {
                                    enabled: !FinnTheme.reducedMotion
                                    NumberAnimation { duration: 160; easing.type: Easing.OutCubic }
                                }
                                Behavior on color {
                                    enabled: !FinnTheme.reducedMotion
                                    ColorAnimation { duration: 160; easing.type: Easing.OutCubic }
                                }

                                MouseArea {
                                    anchors.fill: parent
                                    anchors.margins: -4
                                    cursorShape: Qt.PointingHandCursor
                                    onClicked: folderPager.currentIndex = index
                                }
                            }
                        }
                    }
                }
            }

            // ---- Bottom Section: Recent activity (Figma 4:369: y=268, 4x2 grid) ----
            Text {
                x: 15
                y: 268
                text: qsTranslate("FinnOS", "Recent activity")
                color: FinnTheme.ink
                font.family: FinnTheme.fontFamily
                font.pixelSize: 15
            }

            Grid {
                x: 15
                y: 296
                width: 555
                columns: 4
                columnSpacing: 10
                rowSpacing: 10

                Repeater {
                    model: root.recents
                    delegate: Item {
                        width: 131
                        height: 36

                        FinnSquircle {
                            anchors.fill: parent
                            radius: FinnTheme.radiusMd
                            color: recMa.containsPress ? FinnTheme.surfacePressed : (recMa.containsMouse ? FinnTheme.surfaceHover : root.hoverClear)
                            borderWidth: 0

                            Behavior on color {
                                enabled: !FinnTheme.reducedMotion
                                ColorAnimation {
                                    duration: recMa.containsMouse ? FinnTheme.motionHoverIn : 180
                                    easing.type: Easing.OutCubic
                                }
                            }
                        }

                        Row {
                            anchors.fill: parent
                            anchors.leftMargin: 4
                            spacing: 8

                            FinnIcon {
                                name: modelData.icon
                                size: 28
                                monochrome: false
                                anchors.verticalCenter: parent.verticalCenter
                            }

                            Column {
                                anchors.verticalCenter: parent.verticalCenter
                                width: 88
                                spacing: 1

                                Text {
                                    text: modelData.name
                                    color: FinnTheme.ink
                                    font.family: FinnTheme.fontFamily
                                    font.pixelSize: 12
                                    elide: Text.ElideRight
                                    width: parent.width
                                }

                                Text {
                                    text: qsTranslate("FinnOS", modelData.category)
                                    color: FinnTheme.mute
                                    font.family: FinnTheme.fontFamily
                                    font.pixelSize: 10
                                    elide: Text.ElideRight
                                    width: parent.width
                                }
                            }
                        }

                        MouseArea {
                            id: recMa
                            anchors.fill: parent
                            hoverEnabled: true
                            acceptedButtons: Qt.LeftButton | Qt.RightButton
                            cursorShape: Qt.PointingHandCursor
                            onClicked: function(mouse) {
                                if (mouse.button === Qt.RightButton) {
                                    root.openAppContextMenu(modelData.appId, modelData.name, parent)
                                } else {
                                    root.closeAppContextMenu()
                                    ShellCorona.launchApp(modelData.appId)
                                }
                            }
                        }
                    }
                }
            }
        }

        // ---- Exact 50px Frosted Footer Bar with rounded bottom corners matching panel ----
        FinnSquircle {
            anchors.left: parent.left
            anchors.right: parent.right
            anchors.bottom: parent.bottom
            height: 50
            topLeftRadius: 0
            topRightRadius: 0
            bottomLeftRadius: FinnTheme.radiusLg
            bottomRightRadius: FinnTheme.radiusLg
            borderWidth: 0
            specularRim: false
            color: FinnTheme.glassFooter

            Row {
                anchors.left: parent.left
                anchors.leftMargin: 15
                anchors.verticalCenter: parent.verticalCenter
                spacing: 10

                FinnAvatar {
                    width: 30
                    height: 30
                    anchors.verticalCenter: parent.verticalCenter
                }

                Text {
                    text: ShellCorona.currentDisplayName
                    color: FinnTheme.ink
                    font.family: FinnTheme.fontFamily
                    font.pixelSize: 15
                    font.weight: Font.Normal
                    anchors.verticalCenter: parent.verticalCenter
                }
            }

            Row {
                anchors.right: parent.right
                anchors.rightMargin: 15
                anchors.verticalCenter: parent.verticalCenter
                spacing: 15

                FinnIconButton {
                    iconName: "restart"
                    buttonSize: 28
                    iconSize: 22
                    onClicked: ShellCorona.reboot()
                }

                FinnIconButton {
                    iconName: "power"
                    buttonSize: 28
                    iconSize: 22
                    dangerHover: true
                    onClicked: ShellCorona.powerOff()
                }
            }
        }

        // Right-click app context menu (Open / Pin or Unpin from Dock)
        FinnGlassPanel {
            visible: opacity > 0.01
            opacity: root.menuAppId.length > 0 ? 1.0 : 0.0
            transform: Translate {
                y: (FinnTheme.reducedMotion || root.menuAppId.length > 0) ? 0 : 4
                Behavior on y {
                    enabled: !FinnTheme.reducedMotion
                    NumberAnimation {
                        duration: root.menuAppId.length > 0 ? FinnTheme.motionNote : FinnTheme.motionSurfaceClose
                        easing.type: root.menuAppId.length > 0 ? Easing.OutCubic : Easing.InCubic
                    }
                }
            }
            Behavior on opacity {
                enabled: !FinnTheme.reducedMotion
                NumberAnimation {
                    duration: root.menuAppId.length > 0 ? FinnTheme.motionNote : FinnTheme.motionSurfaceClose
                    easing.type: root.menuAppId.length > 0 ? Easing.OutCubic : Easing.InCubic
                }
            }
            x: root.menuX
            y: root.menuY
            width: 176
            height: startCtxCol.implicitHeight + 12
            radius: FinnTheme.radiusMd
            fillColor: FinnTheme.dark ? "#EC151A26" : "#F6FFFFFF"
            borderColor: FinnTheme.hair
            borderWidth: 0.75
            shadow: false
            z: 40

            MouseArea { anchors.fill: parent }

            Column {
                id: startCtxCol
                anchors.left: parent.left
                anchors.right: parent.right
                anchors.top: parent.top
                anchors.margins: 6
                spacing: 2

                Item {
                    width: parent.width
                    height: 28
                    FinnSquircle {
                        anchors.fill: parent
                        radius: 6
                        borderWidth: 0
                        color: startOpenMa.containsMouse ? FinnTheme.surfaceHover : "transparent"
                    }
                    Text {
                        anchors.left: parent.left
                        anchors.leftMargin: 8
                        anchors.verticalCenter: parent.verticalCenter
                        text: qsTranslate("FinnOS", "Open ") + root.menuAppName
                        color: FinnTheme.ink
                        font.family: FinnTheme.fontFamily
                        font.pixelSize: 12
                        elide: Text.ElideRight
                        width: parent.width - 16
                    }
                    MouseArea {
                        id: startOpenMa
                        anchors.fill: parent
                        hoverEnabled: true
                        cursorShape: Qt.PointingHandCursor
                        onClicked: {
                            const id = root.menuAppId
                            root.closeAppContextMenu()
                            ShellCorona.launchApp(id)
                        }
                    }
                }

                Item {
                    width: parent.width
                    height: 28
                    FinnSquircle {
                        anchors.fill: parent
                        radius: 6
                        borderWidth: 0
                        color: startPinMa.containsMouse ? FinnTheme.surfaceHover : "transparent"
                    }
                    Text {
                        anchors.left: parent.left
                        anchors.leftMargin: 8
                        anchors.verticalCenter: parent.verticalCenter
                        text: ShellCorona.isAppPinned(root.menuAppId) ? qsTranslate("FinnOS", "Unpin from Dock") : qsTranslate("FinnOS", "Pin to Dock")
                        color: FinnTheme.ink
                        font.family: FinnTheme.fontFamily
                        font.pixelSize: 12
                    }
                    MouseArea {
                        id: startPinMa
                        anchors.fill: parent
                        hoverEnabled: true
                        cursorShape: Qt.PointingHandCursor
                        onClicked: {
                            const id = root.menuAppId
                            root.closeAppContextMenu()
                            ShellCorona.togglePinApp(id)
                        }
                    }
                }
            }
        }
    }
}
