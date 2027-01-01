import QtQuick
import FinnUI 1.0

// Figma 144:169. Centre the search field independently of the two unequal pills.
FocusScope {
    id: root
    property bool shown: false
    property real outputScale: 1
    property real dockTop: height - 59
    property string powerRequest: ""
    readonly property real unit: Math.min(outputScale, width / 600, height / 420)
    readonly property var apps: {
        ShellApps.catalogVersion
        Qt.uiLanguage
        if (!shown && !visible) return []
        const query = search.text.trim().toLowerCase()
        const order = ["phone","viewer","messages","notes","calendar","calculator","settings","store","files","terminal"]
        const rank = a => order.includes(a.appId) ? order.indexOf(a.appId) : order.length
        return ShellApps.appsInCategory("").filter(a =>
            a.name.toLowerCase().includes(query) || a.appId.toLowerCase().includes(query)
        ).sort((a,b) => rank(a) - rank(b) || a.name.localeCompare(b.name))
    }
    function launch(id) {
        ShellCorona.closePanels()
        ShellCorona.launchApp(id)
    }
    PanelMotion { id: motion; shown: root.shown; travel: 14 }
    visible: shown || motion.fraction > 0
    enabled: shown
    focus: shown
    opacity: motion.fade
    onShownChanged: {
        powerRequest = ""
        context.close()
        if (shown) search.clear()
        if (shown) Qt.callLater(() => { if (root.shown) search.forceActiveFocus() })
    }
    Keys.onEscapePressed: event => {
        if (powerRequest) powerRequest = ""
        else ShellCorona.closePanels()
        event.accepted = true
    }
    Rectangle {
        anchors.fill: parent
        color: FinnTheme.withAlpha(FinnTheme.tile, FinnTheme.highContrast ? 1 : (FinnTheme.dark ? 0.60 : 0.28))
        id: backdrop
        Component.onCompleted: ShellCorona.registerPopoverBlur(root, backdrop, 0)
        MouseArea { anchors.fill: parent; onClicked: ShellCorona.closePanels() }
    }
    Item {
        width: root.width / root.unit
        height: root.height / root.unit
        scale: root.unit
        transform: Translate { y: motion.offset }
        transformOrigin: Item.TopLeft
        Rectangle {
            id: field
            anchors.horizontalCenter: parent.horizontalCenter
            y: Math.min(128, parent.height * 128 / 832)
            width: 300; height: 44; radius: 22
            color: FinnTheme.notifGlass
            FinnIcon {
                x: 8; y: 8; size: 28
                name: "search-01"; tint: FinnTheme.ink
            }
            TextInput {
                id: search
                x: 46; width: 242; height: 44
                verticalAlignment: TextInput.AlignVCenter
                color: FinnTheme.ink; clip: true
                font.family: FinnTheme.fontFamily; font.pixelSize: 16
                Accessible.name: qsTranslate("FinnOS", "Search installed apps")
                onTextChanged: grid.currentIndex = 0
                onAccepted: if (root.apps.length) root.launch(root.apps[Math.max(0,grid.currentIndex)].appId)
                Keys.onDownPressed: grid.forceActiveFocus()
                Text {
                    anchors.verticalCenter: parent.verticalCenter
                    visible: search.text.length === 0
                    text: qsTranslate("FinnOS", "Search installed apps")
                    font: search.font; color: FinnTheme.mute
                }
            }
        }
        Rectangle {
            anchors.right: field.left; anchors.rightMargin: 15
            y: field.y; height: 44; radius: 22
            width: Math.min(field.x - 31, Math.max(92, Math.ceil(profileName.implicitWidth) + 59))
            color: field.color
            FinnAvatar { x: 7; y: 7; width: 30; height: 30 }
            Text {
                id: profileName
                x: 47; width: parent.width - 57; height: 44; verticalAlignment: Text.AlignVCenter
                text: ShellCorona.currentDisplayName; color: FinnTheme.ink
                font.family: FinnTheme.fontFamily; font.pixelSize: 16
                elide: Text.ElideRight
            }
        }
        Rectangle {
            anchors.left: field.right; anchors.leftMargin: 15
            y: field.y; width: 118; height: 44; radius: 22; color: field.color
            Row {
                anchors.centerIn: parent; spacing: 15
                Repeater {
                    model: ["moon-02","restart","power"]
                    delegate: FinnIcon {
                        required property string modelData
                        required property int index
                        size: 22
                        name: modelData === "moon-02" ? "moon" : modelData
                        tint: FinnTheme.ink
                        HoverHandler { id: powerHover }
                        scale: powerHover.hovered && !FinnTheme.reducedMotion ? 1.10 : 1
                        Behavior on scale {
                            enabled: !FinnTheme.reducedMotion
                            NumberAnimation { duration: FinnTheme.motionHoverIn; easing.type: Easing.OutCubic }
                        }
                        Accessible.role: Accessible.Button
                        Accessible.name: [qsTranslate("FinnOS","Sleep"),qsTranslate("FinnOS","Restart"),qsTranslate("FinnOS","Shut down")][index]
                        Accessible.onPressAction: root.powerRequest = modelData
                        TapHandler { onTapped: root.powerRequest = parent.modelData }
                    }
                }
            }
        }
        GridView {
            id: grid
            anchors.horizontalCenter: parent.horizontalCenter
            y: field.y + field.height + 30
            width: Math.min(9, Math.max(1, Math.floor(parent.width / 99))) * 99
            height: Math.max(0, root.dockTop / root.unit - y - 16)
            cellWidth: 99; cellHeight: 100; clip: true
            boundsBehavior: Flickable.StopAtBounds
            model: root.apps
            Keys.onReturnPressed: if (currentItem) root.launch(currentItem.modelData.appId)
            Keys.onUpPressed: event => {
                if (currentIndex < width / cellWidth) search.forceActiveFocus()
                else moveCurrentIndexUp()
                event.accepted = true
            }
            delegate: Rectangle {
                id: tile
                required property var modelData
                required property int index
                readonly property real lag: Math.min(4, Math.floor(index / Math.max(1, Math.floor(grid.width / grid.cellWidth)))) * 0.045
                readonly property real reveal: Math.max(0, (motion.fraction - lag) / (1 - lag))
                opacity: reveal
                scale: 0.96 + reveal * 0.04
                width: 99; height: 94; radius: 14
                color: hover.hovered || (grid.activeFocus && GridView.isCurrentItem) ? FinnTheme.notifGlass : "transparent"
                border.width: grid.activeFocus && GridView.isCurrentItem ? 2 : 0
                border.color: FinnTheme.accent
                Behavior on color {
                    enabled: !FinnTheme.reducedMotion
                    ColorAnimation { duration: FinnTheme.motionHoverIn; easing.type: Easing.OutCubic }
                }
                Accessible.name: modelData.name
                Accessible.role: Accessible.Button
                Accessible.onPressAction: root.launch(modelData.appId)
                FinnIcon {
                    name: tile.modelData.icon; size: 64; monochrome: false
                    scale: FinnTheme.reducedMotion ? 1 : (tap.pressed ? 0.93 : (hover.hovered ? 1.07 : 1))
                    Behavior on scale {
                        enabled: !FinnTheme.reducedMotion
                        NumberAnimation { duration: FinnTheme.motionHoverIn; easing.type: Easing.OutCubic }
                    }
                    anchors.horizontalCenter: parent.horizontalCenter
                }
                Text {
                    y: 69; height: 22; width: parent.width
                    horizontalAlignment: Text.AlignHCenter; verticalAlignment: Text.AlignVCenter
                    text: tile.modelData.name; elide: Text.ElideRight
                    font.family: FinnTheme.fontFamily; font.pixelSize: 16; color: FinnTheme.ink
                }
                HoverHandler { id: hover }
                TapHandler { id: tap; onTapped: root.launch(tile.modelData.appId) }
                TapHandler {
                    acceptedButtons: Qt.RightButton
                    onTapped: {
                        const pt = tile.mapToItem(root, 49, 80)
                        const pinned = ShellCorona.isAppPinned(tile.modelData.appId)
                        context.targetId = tile.modelData.appId
                        context.openAt(pt.x,pt.y,[
                            {id:"open",label:qsTranslate("FinnOS","Open"),icon:"play"},
                            {id:"pin",label:pinned ? qsTranslate("FinnOS","Unpin from Dock") : qsTranslate("FinnOS","Pin to Dock")}
                        ])
                    }
                }
            }
        }
        Text {
            anchors.centerIn: grid; visible: grid.count === 0
            text: qsTranslate("FinnOS","No matching installed apps")
            font.family: FinnTheme.fontFamily; font.pixelSize: 16; color: FinnTheme.ink
        }
    }
    FinnContextMenu {
        id: context
        property string targetId
        scaleFactor: root.unit
        onTriggered: itemId => {
            if (itemId === "open") root.launch(targetId)
            else if (itemId === "pin") ShellCorona.togglePinApp(targetId)
        }
    }
    Rectangle {
        anchors.fill: parent; visible: root.powerRequest !== ""
        color: "#66000000"
        MouseArea { anchors.fill: parent; onClicked: root.powerRequest = "" }
        Row {
            anchors.centerIn: parent; spacing: 12
            Repeater {
                model: [qsTranslate("FinnOS","Cancel"),root.powerRequest === "power" ? qsTranslate("FinnOS","Shut down") : root.powerRequest === "restart" ? qsTranslate("FinnOS","Restart") : qsTranslate("FinnOS","Sleep")]
                delegate: Rectangle {
                    required property int index
                    required property string modelData
                    width: 150; height: 44; radius: 22; color: FinnTheme.tile
                    Text { anchors.centerIn: parent; text: parent.modelData; color: FinnTheme.ink; font.family: FinnTheme.fontFamily }
                    MouseArea {
                        anchors.fill: parent
                        onClicked: {
                            const action = root.powerRequest
                            root.powerRequest = ""
                            if (parent.index === 0) return
                            ShellCorona.closePanels()
                            if (action === "power") ShellCorona.powerOff()
                            else if (action === "restart") ShellCorona.reboot()
                            else if (action === "moon-02") ShellCorona.suspendSystem()
                        }
                    }
                }
            }
        }
    }
}
