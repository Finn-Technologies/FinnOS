import QtQuick
import FinnUI 1.0
import FinnShell 1.0

// macOS-style global menu bar: when a finn-darwin window is focused, its
// published NSMenu tree (ShellCorona.macosMenuItems) renders here at the
// top of the screen instead of in the guest window chrome, exactly as
// macOS puts the front app's menus in the screen menu bar. Picking an item
// writes the action file finn-darwin polls and dispatches. Submenus open
// on click (hover-open flickers through qml rows), nested three deep at
// most; deeper levels stay unopened rather than pretending to work.
Item {
    id: root
    anchors.left: parent.left
    anchors.right: parent.right
    anchors.top: parent.top
    height: (ShellCorona.macosMenuVisible || ShellCorona.macosStatusVisible
             || ShellCorona.macosPopupVisible)
            ? (openTop >= 0 || statusOpenIndex >= 0 || ShellCorona.macosPopupVisible
               ? parent.height : barHeight) : 0
    visible: height > 0
    z: 40

    property real scaleFactor: 1.0
    readonly property int barHeight: Math.max(22, Math.round(30 * scaleFactor))
    readonly property int maxDropHeight: Math.round(340 * scaleFactor)
    property int openTop: -1
    property int statusOpenIndex: -1
    property real statusBtnX: 0
    property real statusBtnW: 0
    property string openSubPath: ""
    property real openX: 0

    function syncOpenState() {
        ShellCorona.setMacosMenuOpen(openTop >= 0 || statusOpenIndex >= 0)
    }
    onOpenTopChanged: syncOpenState()
    onStatusOpenIndexChanged: syncOpenState()
    onOpenSubPathChanged: ShellCorona.setMacosMenuOpen(openTop >= 0 || statusOpenIndex >= 0 || openSubPath.length > 0)

    // Live menu updates (app rebuilds its menus) refresh the open dropdown.
    Connections {
        target: ShellCorona
        function onMacosMenuChanged() {
            if (root.openTop >= ShellCorona.macosMenuItems.length) root.closeAll()
            else if (dropLoader.item && root.openTop >= 0)
                dropLoader.item.itemsModel = ShellCorona.macosMenuItems[root.openTop].children || []
        }
        function onMacosStatusChanged() {
            if (root.statusOpenIndex >= ShellCorona.macosStatusItems.length) root.statusOpenIndex = -1
            else if (statusDropLoader.item && root.statusOpenIndex >= 0)
                statusDropLoader.item.itemsModel = ShellCorona.macosStatusItems[root.statusOpenIndex].children || []
        }
        function onMacosPopupChanged() {
            if (popupDropLoader.item && ShellCorona.macosPopupVisible)
                popupDropLoader.item.itemsModel = ShellCorona.macosPopupItems || []
        }
    }

    function closeAll() {
        openTop = -1
        statusOpenIndex = -1
        openSubPath = ""
        if (ShellCorona.macosPopupVisible) ShellCorona.dismissMacosPopup()
        ShellCorona.setMacosMenuOpen(false)
    }

    // Click elsewhere dismisses the open menu (the shell mask includes the
    // dropdown band while open, see ShellCorona::updateInputRegion).
    MouseArea {
        anchors.fill: parent
        enabled: root.openTop >= 0 || root.statusOpenIndex >= 0 || ShellCorona.macosPopupVisible
        acceptedButtons: Qt.LeftButton | Qt.RightButton
        z: 0
        onClicked: root.closeAll()
    }

    // Bar surface
    Rectangle {
        anchors.left: parent.left
        anchors.right: parent.right
        anchors.top: parent.top
        height: root.barHeight
        color: FinnTheme.withAlpha(FinnTheme.tile, FinnTheme.dark ? 0.82 : 0.88)
        z: 10

        Rectangle {
            anchors.left: parent.left
            anchors.right: parent.right
            anchors.bottom: parent.bottom
            height: 1
            color: FinnTheme.hair
        }

        Row {
            id: topRow
            anchors.left: parent.left
            anchors.leftMargin: Math.round(8 * root.scaleFactor)
            anchors.top: parent.top
            anchors.bottom: parent.bottom
            spacing: Math.round(2 * root.scaleFactor)

            Repeater {
                model: ShellCorona.macosMenuItems

                Item {
                    id: topBtn
                    required property var modelData
                    required property int index
                    width: topLabel.implicitWidth + Math.round(20 * root.scaleFactor)
                    height: root.barHeight

                    readonly property bool isOpen: root.openTop === index
                    readonly property bool isHovered: topMa.containsMouse

                    Rectangle {
                        anchors.fill: parent
                        anchors.margins: Math.round(3 * root.scaleFactor)
                        radius: FinnTheme.radiusSm
                        color: topBtn.isOpen
                               ? FinnTheme.withAlpha(FinnTheme.accent, 0.85)
                               : (topBtn.isHovered
                                  ? FinnTheme.withAlpha(FinnTheme.ink, FinnTheme.dark ? 0.10 : 0.07)
                                  : "transparent")
                    }

                    Text {
                        id: topLabel
                        anchors.centerIn: parent
                        text: topBtn.modelData.label || ""
                        color: topBtn.isOpen ? FinnTheme.on : FinnTheme.ink
                        font.family: FinnTheme.fontFamily
                        font.pixelSize: 13
                        font.weight: topBtn.index === 0 ? Font.Bold : Font.Normal
                        elide: Text.ElideRight
                    }

                    MouseArea {
                        id: topMa
                        anchors.fill: parent
                        hoverEnabled: true
                        cursorShape: Qt.PointingHandCursor
                        onContainsMouseChanged: {
                            if (containsMouse && (root.openTop >= 0 || root.statusOpenIndex >= 0) && root.openTop !== topBtn.index) {
                                root.openTop = topBtn.index
                                root.openX = topBtn.x + topRow.x
                                root.statusOpenIndex = -1
                                root.openSubPath = ""
                            }
                        }
                        onClicked: {
                            if (root.openTop === topBtn.index) {
                                root.closeAll()
                            } else {
                                root.openTop = topBtn.index
                                root.openX = topBtn.x + topRow.x
                                root.statusOpenIndex = -1
                                root.openSubPath = ""
                            }
                        }
                    }
                }
            }
        }

        Text {
            id: clockText
            anchors.right: parent.right
            anchors.rightMargin: Math.round(14 * root.scaleFactor)
            anchors.verticalCenter: parent.verticalCenter
            text: (ShellCorona.dockDateText.length > 0 ? ShellCorona.dockDateText + "  " : "") + ShellCorona.dockTimeText
            color: FinnTheme.ink
            font.family: FinnTheme.fontFamily
            font.pixelSize: 12
            visible: text.length > 0
        }

        // NSStatusItem buttons (menu-bar apps), right side left of the clock.
        Row {
            id: statusRow
            anchors.right: clockText.left
            anchors.rightMargin: Math.round(10 * root.scaleFactor)
            anchors.top: parent.top
            anchors.bottom: parent.bottom
            spacing: Math.round(2 * root.scaleFactor)

            Repeater {
                model: ShellCorona.macosStatusItems

                Item {
                    id: statusBtn
                    required property var modelData
                    required property int index
                    readonly property bool hasTitle: (modelData.label || "").length > 0
                    readonly property bool hasImage: modelData.hasImage === true
                    readonly property string imagePath: modelData.imagePath || ""
                    readonly property bool hasMenu: (modelData.children || []).length > 0
                    readonly property bool isOpen: root.statusOpenIndex === index
                    readonly property real iconSlot: Math.round(16 * root.scaleFactor)
                    width: hasTitle
                           ? statusLabel.implicitWidth + Math.round(16 * root.scaleFactor)
                               + (hasImage ? iconSlot + Math.round(6 * root.scaleFactor) : 0)
                           : hasImage ? iconSlot + Math.round(16 * root.scaleFactor) : 0
                    height: root.barHeight
                    visible: hasTitle || hasImage

                    Rectangle {
                        anchors.fill: parent
                        anchors.margins: Math.round(3 * root.scaleFactor)
                        radius: FinnTheme.radiusSm
                        color: statusBtn.isOpen
                               ? FinnTheme.withAlpha(FinnTheme.accent, 0.85)
                               : (statusMa.containsMouse && (statusBtn.hasMenu || statusBtn.hasImage)
                                  ? FinnTheme.withAlpha(FinnTheme.ink, FinnTheme.dark ? 0.10 : 0.07)
                                  : "transparent")
                    }

                    // Button image: the guest's own file when it has one;
                    // custom-drawn images have no raster here, so a generic
                    // glyph marks the item's presence instead of faking it.
                    Image {
                        id: statusPathImage
                        anchors.verticalCenter: parent.verticalCenter
                        x: Math.round((parent.width - (statusBtn.hasTitle ? statusLabel.implicitWidth + statusBtn.iconSlot + Math.round(6 * root.scaleFactor) : statusBtn.iconSlot)) / 2)
                        width: statusBtn.iconSlot
                        height: statusBtn.iconSlot
                        visible: statusBtn.hasImage && statusBtn.imagePath.length > 0
                        source: visible ? "file://" + statusBtn.imagePath : ""
                        fillMode: Image.PreserveAspectFit
                        smooth: true
                    }

                    FinnIcon {
                        anchors.verticalCenter: parent.verticalCenter
                        x: statusPathImage.x
                        width: statusBtn.iconSlot
                        height: statusBtn.iconSlot
                        visible: statusBtn.hasImage && statusBtn.imagePath.length === 0
                        name: "grid"
                        size: Math.round(16 * root.scaleFactor)
                        tint: statusBtn.isOpen ? FinnTheme.on : FinnTheme.ink
                    }

                    Text {
                        id: statusLabel
                        anchors.centerIn: parent
                        text: statusBtn.modelData.label || ""
                        color: statusBtn.isOpen ? FinnTheme.on : FinnTheme.ink
                        font.family: FinnTheme.fontFamily
                        font.pixelSize: 12
                        elide: Text.ElideRight
                    }

                    MouseArea {
                        id: statusMa
                        anchors.fill: parent
                        hoverEnabled: true
                        enabled: statusBtn.hasMenu || statusBtn.hasImage
                        cursorShape: enabled ? Qt.PointingHandCursor : Qt.ArrowCursor
                        onContainsMouseChanged: {
                            if (containsMouse && statusBtn.hasMenu && (root.openTop >= 0 || root.statusOpenIndex >= 0) && root.statusOpenIndex !== statusBtn.index) {
                                root.statusOpenIndex = statusBtn.index
                                root.statusBtnX = statusBtn.x + statusRow.x
                                root.statusBtnW = statusBtn.width
                                root.openTop = -1
                                root.openSubPath = ""
                            }
                        }
                        onClicked: {
                            if (statusBtn.hasMenu) {
                                if (root.statusOpenIndex === statusBtn.index) {
                                    root.closeAll()
                                } else {
                                    root.statusOpenIndex = statusBtn.index
                                    root.statusBtnX = statusBtn.x + statusRow.x
                                    root.statusBtnW = statusBtn.width
                                    root.openTop = -1
                                    root.openSubPath = ""
                                }
                            } else if (statusBtn.hasImage) {
                                ShellCorona.triggerMacosMenuItem("b:" + statusBtn.index)
                            }
                        }
                    }
                }
            }
        }
    }

    // Recursive dropdown column (one level per component instance).
    // Geometry mirrors FinnContextMenu: the card sizes from the column's
    // implicit size, delegates fill the column width, and no width binding
    // feeds back into an implicitWidth it is derived from.
    Component {
        id: menuColumnComp

        Item {
            id: wrapRoot
            property var itemsModel: []
            property int depth: 0
            width: Math.max(200, col.implicitWidth + 12)
            height: col.implicitHeight + 12

            Rectangle {
                anchors.fill: parent
                radius: FinnTheme.radiusMd
                color: FinnTheme.tile
                border.color: FinnTheme.hair
                border.width: 0.7
            }

            Column {
                id: col
                anchors.left: parent.left
                anchors.right: parent.right
                anchors.top: parent.top
                anchors.margins: 6
                spacing: 2

                Repeater {
                    model: wrapRoot.itemsModel

                    Item {
                        id: rowWrap
                        required property var modelData
                        required property int index
                        readonly property bool isSep: modelData.separator === true
                        readonly property bool isEnabled: modelData.enabled !== false
                        readonly property bool hasChildren: (modelData.children || []).length > 0
                        readonly property bool subOpen: hasChildren && root.openSubPath === modelData.id
                        width: col.width
                        height: isSep ? 9 : 28
                        implicitWidth: isSep ? 100 : (rowContent.implicitWidth + 24)

                        Rectangle {
                            visible: rowWrap.isSep
                            anchors.verticalCenter: parent.verticalCenter
                            anchors.left: parent.left
                            anchors.right: parent.right
                            anchors.leftMargin: 10
                            anchors.rightMargin: 10
                            height: 1
                            color: FinnTheme.hairSoft
                        }

                        FinnSquircle {
                            visible: !rowWrap.isSep
                            anchors.fill: parent
                            radius: FinnTheme.radiusSm
                            borderWidth: 0
                            specularRim: false
                            color: {
                                if (!rowWrap.isEnabled) return "transparent"
                                if (rowWrap.subOpen) return FinnTheme.withAlpha(FinnTheme.accent, 0.16)
                                if (rowMa.containsMouse) return FinnTheme.withAlpha(FinnTheme.ink, FinnTheme.dark ? 0.09 : 0.06)
                                return "transparent"
                            }

                            Row {
                                id: rowContent
                                anchors.left: parent.left
                                anchors.leftMargin: 12
                                anchors.right: shortcutText.left
                                anchors.rightMargin: 8
                                anchors.verticalCenter: parent.verticalCenter
                                spacing: 8

                                Text {
                                    text: rowWrap.modelData.label || ""
                                    color: rowWrap.isEnabled ? FinnTheme.ink : FinnTheme.mute
                                    font.family: FinnTheme.fontFamily
                                    font.pixelSize: 13
                                    elide: Text.ElideRight
                                }
                            }

                            Text {
                                id: shortcutText
                                anchors.right: parent.right
                                anchors.rightMargin: rowWrap.hasChildren ? 30 : 12
                                anchors.verticalCenter: parent.verticalCenter
                                visible: (rowWrap.modelData.shortcut || "").length > 0
                                text: rowWrap.modelData.shortcut || ""
                                color: FinnTheme.mute
                                font.family: FinnTheme.fontFamily
                                font.pixelSize: 11
                            }

                            Text {
                                visible: rowWrap.hasChildren
                                anchors.right: parent.right
                                anchors.rightMargin: 10
                                anchors.verticalCenter: parent.verticalCenter
                                text: "▸"
                                color: FinnTheme.dim
                                font.pixelSize: 12
                            }

                            MouseArea {
                                id: rowMa
                                anchors.fill: parent
                                hoverEnabled: true
                                enabled: !rowWrap.isSep && rowWrap.isEnabled
                                cursorShape: enabled ? Qt.PointingHandCursor : Qt.ArrowCursor
                                onClicked: {
                                    if (rowWrap.hasChildren) {
                                        root.openSubPath = rowWrap.subOpen ? "" : rowWrap.modelData.id
                                    } else {
                                        const id = rowWrap.modelData.id || ""
                                        root.closeAll()
                                        if (id.length > 0) ShellCorona.triggerMacosMenuItem(id)
                                    }
                                }
                            }
                        }

                        Loader {
                            active: rowWrap.subOpen && wrapRoot.depth < 2
                            sourceComponent: menuColumnComp
                            x: rowWrap.width - 4
                            y: -4
                            z: 20
                            onLoaded: {
                                item.itemsModel = rowWrap.modelData.children || []
                                item.depth = wrapRoot.depth + 1
                            }
                        }
                    }
                }
            }
        }
    }

    // Open top-level dropdown at the clicked button's x.
    Loader {
        id: dropLoader
        active: root.openTop >= 0 && root.openTop < ShellCorona.macosMenuItems.length
        sourceComponent: menuColumnComp
        x: Math.max(4, Math.min(root.openX, root.width - 230))
        y: root.barHeight + 2
        z: 11
        onLoaded: {
            item.itemsModel = ShellCorona.macosMenuItems[root.openTop].children || []
            item.depth = 0
        }
    }

    // Open status-item dropdown, right-aligned under its button.
    Loader {
        id: statusDropLoader
        active: root.statusOpenIndex >= 0 && root.statusOpenIndex < ShellCorona.macosStatusItems.length
        sourceComponent: menuColumnComp
        x: {
            const w = item ? item.width : 220
            return Math.max(4, Math.min(root.statusBtnX + root.statusBtnW - w,
                                        root.width - w - 4))
        }
        y: root.barHeight + 2
        z: 11
        onLoaded: {
            item.itemsModel = ShellCorona.macosStatusItems[root.statusOpenIndex].children || []
            item.depth = 0
        }
    }

    // Transient popUpMenu* popup at the guest-requested position.
    Loader {
        id: popupDropLoader
        active: ShellCorona.macosPopupVisible
        sourceComponent: menuColumnComp
        x: {
            const w = item ? item.width : 220
            return Math.max(4, Math.min(ShellCorona.macosPopupX, root.width - w - 4))
        }
        y: {
            const h = item ? item.height : 120
            return Math.max(4, Math.min(ShellCorona.macosPopupY, root.height - h - 4))
        }
        z: 12
        onLoaded: {
            item.itemsModel = ShellCorona.macosPopupItems || []
            item.depth = 0
        }
    }
}
