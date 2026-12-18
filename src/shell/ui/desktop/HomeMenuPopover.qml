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
    readonly property var icons: ({
        "viewer": "photos", "notes": "notes", "calculator": "calculator",
        "settings": "settings", "store": "finn-store", "files": "files", "terminal": "console"
    })
    readonly property var apps: {
        ShellApps.catalogVersion
        Qt.uiLanguage
        if (!shown) return []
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
    visible: opacity > 0
    enabled: shown
    focus: shown
    opacity: shown ? 1 : 0
    Behavior on opacity {
        enabled: !FinnTheme.reducedMotion
        NumberAnimation { duration: 180; easing.type: Easing.OutCubic }
    }
    onShownChanged: {
        powerRequest = ""
        context.close()
        search.clear()
        if (shown) Qt.callLater(() => { if (root.shown) search.forceActiveFocus() })
    }
    Keys.onEscapePressed: event => {
        if (powerRequest) powerRequest = ""
        else ShellCorona.closePanels()
        event.accepted = true
    }
    Rectangle {
        anchors.fill: parent
        color: "#66000000"
        id: backdrop
        Component.onCompleted: ShellCorona.registerPopoverBlur(root, backdrop, 0)
        MouseArea { anchors.fill: parent; onClicked: ShellCorona.closePanels() }
    }
    Item {
        width: root.width / root.unit
        height: root.height / root.unit
        scale: root.unit
        transformOrigin: Item.TopLeft
        Rectangle {
            id: field
            anchors.horizontalCenter: parent.horizontalCenter
            y: Math.min(100, parent.height * 100 / 832)
            width: 300; height: 44; radius: 22
            color: "#59686868"
            Image {
                x: 8; y: 8; width: 28; height: 28
                source: "qrc:/launcher/start-search-01.svg"
            }
            TextInput {
                id: search
                x: 46; width: 242; height: 44
                verticalAlignment: TextInput.AlignVCenter
                color: "white"; clip: true
                font.family: FinnTheme.fontFamily; font.pixelSize: 16
                Accessible.name: qsTranslate("FinnOS", "Search installed apps")
                onTextChanged: grid.currentIndex = 0
                onAccepted: if (root.apps.length) root.launch(root.apps[Math.max(0,grid.currentIndex)].appId)
                Keys.onDownPressed: grid.forceActiveFocus()
                Text {
                    anchors.verticalCenter: parent.verticalCenter
                    visible: search.text.length === 0
                    text: qsTranslate("FinnOS", "Search installed apps")
                    font: search.font; color: "#B3FFFFFF"
                }
            }
        }
        Rectangle {
            anchors.right: field.left; anchors.rightMargin: 25
            y: field.y; width: 92; height: 44; radius: 22
            color: field.color
            Image { x: 7; y: 7; width: 30; height: 30; source: "qrc:/launcher/start-pfp.svg" }
            Text {
                x: 47; width: 39; height: 44; verticalAlignment: Text.AlignVCenter
                text: ShellCorona.currentDisplayName; color: "white"
                font.family: FinnTheme.fontFamily; font.pixelSize: 16
                elide: Text.ElideRight
            }
        }
        Rectangle {
            anchors.left: field.right; anchors.leftMargin: 25
            y: field.y; width: 118; height: 44; radius: 22; color: field.color
            Row {
                anchors.centerIn: parent; spacing: 15
                Repeater {
                    model: ["moon-02","restart","power"]
                    delegate: Image {
                        required property string modelData
                        required property int index
                        width: 22; height: 22
                        source: "qrc:/launcher/start-" + modelData + ".svg"
                        Accessible.role: Accessible.Button
                        Accessible.name: [qsTranslate("FinnOS","Sleep"),qsTranslate("FinnOS","Restart"),qsTranslate("FinnOS","Shut down")][index]
                        TapHandler { onTapped: root.powerRequest = parent.modelData }
                    }
                }
            }
        }
        GridView {
            id: grid
            anchors.horizontalCenter: parent.horizontalCenter
            y: field.y + 102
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
                width: 99; height: 94; radius: 14
                color: hover.hovered || (grid.activeFocus && GridView.isCurrentItem) ? "#22FFFFFF" : "transparent"
                readonly property string asset: root.icons[modelData.appId] || ""
                Accessible.name: modelData.name
                Accessible.role: Accessible.Button
                Accessible.onPressAction: root.launch(modelData.appId)
                Image {
                    visible: tile.asset !== ""
                    source: visible ? "qrc:/launcher/" + tile.asset + ".svg" : ""
                    width: 64; height: 64
                    anchors.horizontalCenter: parent.horizontalCenter
                }
                FinnIcon {
                    visible: !tile.asset
                    name: tile.modelData.icon; size: 64; monochrome: false
                    anchors.horizontalCenter: parent.horizontalCenter
                }
                Text {
                    y: 69; height: 22; width: parent.width
                    horizontalAlignment: Text.AlignHCenter; verticalAlignment: Text.AlignVCenter
                    text: tile.modelData.name; elide: Text.ElideRight
                    font.family: FinnTheme.fontFamily; font.pixelSize: 16; color: "white"
                }
                HoverHandler { id: hover }
                TapHandler { onTapped: root.launch(tile.modelData.appId) }
                TapHandler {
                    acceptedButtons: Qt.RightButton
                    onTapped: {
                        const pt = tile.mapToItem(root, 49, 80)
                        const pinned = ShellCorona.isAppPinned(tile.modelData.appId)
                        context.targetId = tile.modelData.appId
                        context.openAt(pt.x,pt.y,[
                            {id:"open",label:qsTranslate("FinnOS","Open"),icon:"folder"},
                            {id:"pin",label:pinned ? qsTranslate("FinnOS","Unpin from Dock") : qsTranslate("FinnOS","Pin to Dock")}
                        ])
                    }
                }
            }
        }
        Text {
            anchors.centerIn: parent; visible: grid.count === 0
            text: qsTranslate("FinnOS","No matching installed apps")
            font.family: FinnTheme.fontFamily; font.pixelSize: 16; color: "white"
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
