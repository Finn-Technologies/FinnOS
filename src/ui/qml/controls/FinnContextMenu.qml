import QtQuick
import FinnUI 1.0

// In-window / desktop overlay context menu matching FinnOS design tokens.
// Items format:
//   { id: "copy", label: "Copy", icon: "copy", shortcut: "Ctrl+C", enabled: true, danger: false }
//   { separator: true }
//
// Pointer users pick an item with the mouse. A keyboard user who opened the
// menu (its trigger or a key) moves the selection with Up/Down and activates it
// with Return or Space; Escape closes without acting. A disabled item is
// skipped, exactly as its MouseArea is disabled.
Item {
    id: root
    anchors.fill: parent
    z: 80
    visible: opened || card.opacity > 0.01

    property bool opened: false
    property real menuX: 0
    property real menuY: 0
    property var items: []
    // Keyboard selection. -1 means "nothing selected yet"; the highlight is
    // only drawn after a key was used, so a mouse-opened menu looks unchanged.
    property int selectedIndex: -1
    property bool keyboardNav: false
    property int minMenuWidth: 184
    property int maxMenuWidth: 260
    // Display-scale factor for hosts that are not already scaled by a
    // scaled ancestor (the desktop shell and the compositor set this from
    // the live UI scale; FinnApplicationWindow leaves it at 1 because its
    // frame already applies the scale). The card scales about its
    // top-left click point and stays clamped on screen at any scale.
    property real scaleFactor: 1.0
    readonly property real effectiveScaleFactor: Math.max(0.5, Math.min(3.0, scaleFactor))
    readonly property real animatedScaleFactor: {
        if (FinnTheme.reducedMotion) return effectiveScaleFactor
        return effectiveScaleFactor * (opened ? 1.0 : 0.96)
    }

    signal triggered(string itemId)
    signal closed()

    function openAt(x, y, menuItems) {
        if (menuItems !== undefined) {
            items = menuItems
        }
        menuX = x
        menuY = y
        selectedIndex = -1
        keyboardNav = false
        opened = true
        root.forceActiveFocus()
    }

    function close() {
        if (!opened) return
        opened = false
        closed()
    }

    function isSelectable(index) {
        if (index < 0 || index >= root.items.length) return false
        const item = root.items[index]
        return item.separator !== true && item.enabled !== false
    }

    function firstSelectableIndex() {
        for (let i = 0; i < root.items.length; ++i) {
            if (root.isSelectable(i)) return i
        }
        return -1
    }

    function lastSelectableIndex() {
        for (let i = root.items.length - 1; i >= 0; --i) {
            if (root.isSelectable(i)) return i
        }
        return -1
    }

    function moveSelection(delta) {
        if (root.items.length === 0) return
        root.keyboardNav = true
        if (root.selectedIndex < 0) {
            root.selectedIndex = delta > 0 ? root.firstSelectableIndex()
                                           : root.lastSelectableIndex()
            return
        }
        let index = root.selectedIndex
        for (let step = 0; step < root.items.length; ++step) {
            index = (index + delta + root.items.length) % root.items.length
            if (root.isSelectable(index)) {
                root.selectedIndex = index
                return
            }
        }
    }

    function activateSelection() {
        let index = root.selectedIndex
        if (!root.isSelectable(index)) index = root.firstSelectableIndex()
        if (index < 0) return
        const actionId = root.items[index].id || ""
        if (actionId.length === 0) return
        // Emit before closing, for the same reason the pointer path does.
        root.triggered(actionId)
        root.close()
    }

    Keys.onEscapePressed: function(event) {
        if (root.opened) {
            event.accepted = true
            root.close()
        }
    }

    Keys.onUpPressed: function(event) {
        if (!root.opened) return
        event.accepted = true
        root.moveSelection(-1)
    }

    Keys.onDownPressed: function(event) {
        if (!root.opened) return
        event.accepted = true
        root.moveSelection(1)
    }

    Keys.onReturnPressed: function(event) {
        if (!root.opened) return
        event.accepted = true
        root.activateSelection()
    }

    Keys.onEnterPressed: function(event) {
        if (!root.opened) return
        event.accepted = true
        root.activateSelection()
    }

    Keys.onSpacePressed: function(event) {
        if (!root.opened) return
        event.accepted = true
        root.activateSelection()
    }

    // Dismiss on any click outside the menu card.
    MouseArea {
        anchors.fill: parent
        enabled: root.opened
        acceptedButtons: Qt.LeftButton | Qt.RightButton | Qt.MiddleButton
        onPressed: function(mouse) {
            root.close()
            mouse.accepted = true
        }
    }

    readonly property real cardWidth: Math.min(root.maxMenuWidth, Math.max(root.minMenuWidth, menuCol.implicitWidth + 12))
    readonly property real cardHeight: menuCol.implicitHeight + 12
    readonly property real scaledCardWidth: cardWidth * effectiveScaleFactor
    readonly property real scaledCardHeight: cardHeight * effectiveScaleFactor
    readonly property real clampedX: Math.max(8, Math.min(root.width - scaledCardWidth - 8, root.menuX))
    readonly property real clampedY: Math.max(8, Math.min(root.height - scaledCardHeight - 8, root.menuY))

    FinnSquircle {
        id: card
        x: root.clampedX
        y: root.clampedY
        width: root.cardWidth
        height: root.cardHeight
        radius: FinnTheme.radiusMd
        color: FinnTheme.tile
        borderColor: FinnTheme.hair
        borderWidth: 0.7
        shadow: true
        shadowAlpha: FinnTheme.dark ? 44 : 22
        opacity: root.opened ? 1.0 : 0.0
        scale: root.animatedScaleFactor
        transformOrigin: Item.TopLeft

        Behavior on opacity {
            NumberAnimation {
                duration: FinnTheme.reducedMotion ? 60 : (root.opened ? 110 : 80)
                easing.type: root.opened ? Easing.OutCubic : Easing.InCubic
            }
        }
        Behavior on scale {
            enabled: !FinnTheme.reducedMotion
            NumberAnimation {
                duration: root.opened ? 130 : 80
                easing.type: Easing.OutCubic
            }
        }

        // Absorb clicks on card padding so they don't dismiss unintentionally.
        MouseArea {
            anchors.fill: parent
            acceptedButtons: Qt.LeftButton | Qt.RightButton
            onPressed: function(mouse) { mouse.accepted = true }
        }

        Column {
            id: menuCol
            anchors.fill: parent
            anchors.margins: 6
            spacing: 2

            Repeater {
                model: root.items

                delegate: Item {
                    id: rowWrap
                    required property var modelData
                    required property int index

                    readonly property bool isSep: modelData.separator === true
                    readonly property bool isEnabled: modelData.enabled !== false
                    readonly property bool isDanger: modelData.danger === true
                    readonly property bool isIntel: modelData.intelligence === true

                    width: menuCol.width
                    height: isSep ? 9 : 30
                    implicitWidth: isSep ? 100 : (rowContent.implicitWidth + 20)

                    // Separator line
                    Rectangle {
                        visible: rowWrap.isSep
                        anchors.verticalCenter: parent.verticalCenter
                        anchors.left: parent.left
                        anchors.right: parent.right
                        anchors.leftMargin: 8
                        anchors.rightMargin: 8
                        height: 1
                        color: FinnTheme.hairSoft
                    }

                    // Menu action row
                    FinnSquircle {
                        visible: !rowWrap.isSep
                        anchors.fill: parent
                        radius: FinnTheme.radiusSm
                        specularRim: false
                        color: {
                            if (!rowWrap.isEnabled) return "transparent"
                            if (rowWrap.isIntel) {
                                if (rowMa.pressed) return FinnTheme.withAlpha(FinnTheme.intelligence, 0.30)
                                if (rowMa.containsMouse
                                        || (root.keyboardNav && root.opened && index === root.selectedIndex))
                                    return FinnTheme.withAlpha(FinnTheme.intelligence, 0.20)
                                return FinnTheme.withAlpha(FinnTheme.intelligence, FinnTheme.dark ? 0.14 : 0.10)
                            }
                            if (rowMa.pressed) {
                                return rowWrap.isDanger
                                    ? FinnTheme.withAlpha(FinnTheme.danger, 0.18)
                                    : FinnTheme.withAlpha(FinnTheme.accent, 0.16)
                            }
                            if (rowMa.containsMouse
                                    || (root.keyboardNav
                                        && root.opened
                                        && index === root.selectedIndex)) {
                                return rowWrap.isDanger
                                    ? FinnTheme.withAlpha(FinnTheme.danger, 0.11)
                                    : FinnTheme.withAlpha(FinnTheme.ink, FinnTheme.dark ? 0.08 : 0.06)
                            }
                            return "transparent"
                        }
                        borderColor: rowWrap.isIntel ? FinnTheme.withAlpha(FinnTheme.intelligence, 0.28) : "transparent"
                        borderWidth: rowWrap.isIntel ? 0.75 : 0

                        Row {
                            id: rowContent
                            anchors.left: parent.left
                            anchors.leftMargin: 10
                            anchors.right: shortcutText.visible ? shortcutText.left : parent.right
                            anchors.rightMargin: 10
                            anchors.verticalCenter: parent.verticalCenter
                            spacing: 8

                            FinnIcon {
                                visible: (rowWrap.modelData.icon || "").length > 0
                                name: rowWrap.modelData.icon || ""
                                size: 14
                                tint: {
                                    if (!rowWrap.isEnabled) return FinnTheme.mute
                                    if (rowWrap.isDanger) return FinnTheme.danger
                                    if (rowWrap.isIntel) return FinnTheme.intelligence
                                    return FinnTheme.dim
                                }
                                anchors.verticalCenter: parent.verticalCenter
                            }

                            Text {
                                text: rowWrap.modelData.label || ""
                                color: {
                                    if (!rowWrap.isEnabled) return FinnTheme.mute
                                    if (rowWrap.isDanger) return FinnTheme.danger
                                    if (rowWrap.isIntel) return FinnTheme.intelligence
                                    return FinnTheme.ink
                                }
                                font.family: FinnTheme.fontFamily
                                font.pixelSize: 13
                                font.weight: rowWrap.isIntel ? Font.Medium : Font.Normal
                                elide: Text.ElideRight
                                anchors.verticalCenter: parent.verticalCenter
                            }
                        }

                        Text {
                            id: shortcutText
                            visible: (rowWrap.modelData.shortcut || "").length > 0
                            anchors.right: parent.right
                            anchors.rightMargin: 10
                            anchors.verticalCenter: parent.verticalCenter
                            text: rowWrap.modelData.shortcut || ""
                            color: FinnTheme.mute
                            font.family: FinnTheme.fontFamily
                            font.pixelSize: 11
                        }

                        MouseArea {
                            id: rowMa
                            anchors.fill: parent
                            hoverEnabled: true
                            enabled: !rowWrap.isSep && rowWrap.isEnabled
                            cursorShape: enabled ? Qt.PointingHandCursor : Qt.ArrowCursor
                            onClicked: {
                                const actionId = rowWrap.modelData.id || ""
                                // Emit triggered BEFORE close(): close()
                                // emits closed(), and hosts clear their
                                // pending callback on closed() — closing
                                // first silently ate every menu action.
                                if (actionId.length > 0) {
                                    root.triggered(actionId)
                                }
                                root.close()
                            }
                        }
                    }
                }
            }
        }
    }
}
