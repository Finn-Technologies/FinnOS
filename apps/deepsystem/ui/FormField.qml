import QtQuick
import FinnUI 1.0

// FinnUI-native single-line or multi-line text input with focus styling,
// optional password mask toggle, monospace font mode, and safe value sync.
Item {
    id: root
    property string text: ""
    property string placeholder: ""
    property bool multiline: false
    property bool secret: false
    property bool monospace: false
    property bool readOnly: false
    property bool tvMode: false
    property int minHeight: multiline ? (tvMode ? 116 : 86) : (tvMode ? 44 : 34)
    property int maxHeight: multiline ? (tvMode ? 220 : 168) : minHeight
    property var hostWindow: null

    signal edited(string newText)
    signal submitted()

    property bool _revealSecret: false
    property bool _syncing: false

    readonly property bool fieldFocused: multiline ? multiInput.activeFocus : singleInput.activeFocus

    implicitWidth: 260
    implicitHeight: multiline
        ? Math.max(minHeight, Math.min(maxHeight, multiInput.contentHeight + 18))
        : minHeight

    function focusField() {
        if (multiline) multiInput.forceActiveFocus()
        else singleInput.forceActiveFocus()
    }

    function openContextMenu(targetInput, localX, localY) {
        if (!root.hostWindow || typeof root.hostWindow.showContextMenuFor !== "function") return
        targetInput.forceActiveFocus()
        var hasSel = targetInput.selectedText.length > 0
        var items = [
            { id: "cut", label: "Cut", shortcut: "Ctrl+X", enabled: hasSel && !root.readOnly },
            { id: "copy", label: "Copy", shortcut: "Ctrl+C", enabled: hasSel },
            { id: "paste", label: "Paste", shortcut: "Ctrl+V", enabled: targetInput.canPaste && !root.readOnly },
            { separator: true },
            { id: "select_all", label: "Select All", shortcut: "Ctrl+A", enabled: targetInput.text.length > 0 }
        ]
        root.hostWindow.showContextMenuFor(targetInput, localX, localY, items, function(act) {
            if (act === "cut") targetInput.cut()
            else if (act === "copy") targetInput.copy()
            else if (act === "paste") targetInput.paste()
            else if (act === "select_all") targetInput.selectAll()
        })
    }

    onTextChanged: {
        _syncing = true
        if (multiline) {
            if (multiInput.text !== text) multiInput.text = text
        } else {
            if (singleInput.text !== text) singleInput.text = text
        }
        _syncing = false
    }

    Component.onCompleted: {
        _syncing = true
        if (multiline) multiInput.text = text
        else singleInput.text = text
        _syncing = false
    }

    FinnSquircle {
        anchors.fill: parent
        radius: FinnTheme.radiusSm
        color: root.readOnly ? FinnTheme.surfaceCanvas : FinnTheme.surfaceInput
        borderColor: root.fieldFocused ? FinnTheme.accent : FinnTheme.hair
        borderWidth: root.fieldFocused ? 1.4 : 0.75
        specularRim: false

        Behavior on borderColor {
            enabled: !FinnTheme.reducedMotion
            ColorAnimation { duration: FinnTheme.motionHoverIn; easing.type: Easing.OutCubic }
        }
    }

    // Single-line input
    Item {
        visible: !root.multiline
        anchors.fill: parent
        anchors.leftMargin: 10
        anchors.rightMargin: root.secret ? 34 : 10

        TextInput {
            id: singleInput
            anchors.fill: parent
            verticalAlignment: TextInput.AlignVCenter
            color: FinnTheme.ink
            selectionColor: FinnTheme.withAlpha(FinnTheme.accent, 0.30)
            selectedTextColor: FinnTheme.ink
            font.family: root.monospace ? FinnTheme.monoFontFamily : FinnTheme.fontFamily
            font.pixelSize: root.tvMode ? 17 : 12
            clip: true
            selectByMouse: true
            activeFocusOnTab: true
            readOnly: root.readOnly
            echoMode: (root.secret && !root._revealSecret) ? TextInput.Password : TextInput.Normal
            onTextChanged: {
                if (!root._syncing && text !== root.text) {
                    root.edited(text)
                }
            }
            onAccepted: root.submitted()

            Text {
                anchors.left: parent.left
                anchors.right: parent.right
                anchors.verticalCenter: parent.verticalCenter
                text: root.placeholder
                color: FinnTheme.mute
                font: parent.font
                elide: Text.ElideRight
                visible: parent.text.length === 0
            }

            MouseArea {
                anchors.fill: parent
                acceptedButtons: Qt.RightButton
                onPressed: (mouse) => {
                    mouse.accepted = true
                    root.openContextMenu(singleInput, mouse.x, mouse.y)
                }
            }
        }
    }

    // Password reveal toggle
    FinnIconButton {
        visible: !root.multiline && root.secret
        anchors.right: parent.right
        anchors.rightMargin: 3
        anchors.verticalCenter: parent.verticalCenter
        buttonSize: root.tvMode ? 36 : 26
        iconSize: root.tvMode ? 18 : 14
        iconName: "eye"
        active: root._revealSecret
        tooltipText: root._revealSecret ? "Hide key" : "Show key"
        onClicked: root._revealSecret = !root._revealSecret
    }

    // Multi-line input
    Flickable {
        id: multiFlick
        visible: root.multiline
        anchors.fill: parent
        anchors.margins: 8
        contentWidth: width
        contentHeight: Math.max(height, multiInput.contentHeight)
        clip: true
        flickableDirection: Flickable.VerticalFlick
        boundsBehavior: Flickable.StopAtBounds

        TextEdit {
            id: multiInput
            width: multiFlick.width
            height: Math.max(multiFlick.height, contentHeight)
            wrapMode: TextEdit.Wrap
            color: FinnTheme.ink
            selectionColor: FinnTheme.withAlpha(FinnTheme.accent, 0.30)
            selectedTextColor: FinnTheme.ink
            font.family: root.monospace ? FinnTheme.monoFontFamily : FinnTheme.fontFamily
            font.pixelSize: root.tvMode ? 17 : 12
            selectByMouse: true
            activeFocusOnTab: true
            readOnly: root.readOnly
            onTextChanged: {
                if (!root._syncing && text !== root.text) {
                    root.edited(text)
                }
            }
            onCursorRectangleChanged: {
                if (cursorRectangle.y < multiFlick.contentY) {
                    multiFlick.contentY = cursorRectangle.y
                } else if (cursorRectangle.y + cursorRectangle.height > multiFlick.contentY + multiFlick.height) {
                    multiFlick.contentY = Math.max(0, cursorRectangle.y + cursorRectangle.height - multiFlick.height)
                }
            }

            Text {
                anchors.left: parent.left
                anchors.right: parent.right
                anchors.top: parent.top
                text: root.placeholder
                color: FinnTheme.mute
                font: parent.font
                wrapMode: Text.WordWrap
                visible: parent.text.length === 0
            }

            MouseArea {
                anchors.fill: parent
                acceptedButtons: Qt.RightButton
                onPressed: (mouse) => {
                    mouse.accepted = true
                    root.openContextMenu(multiInput, mouse.x, mouse.y)
                }
            }
        }
    }
}
