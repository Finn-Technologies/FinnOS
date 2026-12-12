import QtQuick
import QtQuick.Window
import FinnUI 1.0

// Exact Figma pill search bar:
// - Settings sidebar 21:132: 226x30, r=pill, glass fill + hair border
// - Spotlight 5:16: 300x44, r=pill, glass fill
Item {
    id: root
    property alias text: input.text
    property string placeholderText: qsTranslate("FinnOS", "Search")
    property int fontSize: 12
    property bool glassStyle: true
    property bool backdropBlur: false
    property bool showClear: true

    signal accepted()
    signal textEdited(string text)

    implicitWidth: 226
    implicitHeight: 30

    function focusInput() {
        input.forceActiveFocus()
    }

    HoverHandler {
        id: searchHover
    }

    FinnSquircle {
        anchors.fill: parent
        radius: root.height / 2
        backdropBlur: root.backdropBlur
        specularRim: root.glassStyle
        color: root.glassStyle
            ? FinnTheme.withAlpha(FinnTheme.glass, FinnTheme.dark ? 0.52 : 0.42)
            : FinnTheme.surfaceInput
        borderColor: input.activeFocus
            ? FinnTheme.accent
            : (searchHover.hovered ? FinnTheme.hair : FinnTheme.hairSoft)
        borderWidth: input.activeFocus ? 1.2 : 0.5
    }

    FinnFocusRing {
        shown: input.activeFocus
        radiusValue: root.height / 2
    }

    Row {
        anchors.fill: parent
        anchors.leftMargin: Math.round(root.height * 0.28)
        anchors.rightMargin: Math.round(root.height * 0.25)
        spacing: 8

        FinnIcon {
            id: searchIcon
            name: "search-01"
            size: Math.min(22, Math.round(root.height * 0.56))
            tint: FinnTheme.ink
            anchors.verticalCenter: parent.verticalCenter
        }

        Item {
            width: Math.max(0, parent.width - searchIcon.width - parent.spacing
                            - (clearBtn.visible ? clearBtn.width + parent.spacing : 0))
            height: parent.height

            Text {
                visible: input.text.length === 0
                anchors.verticalCenter: parent.verticalCenter
                anchors.left: parent.left
                anchors.right: parent.right
                text: root.placeholderText
                color: FinnTheme.dim
                font.family: FinnTheme.fontFamily
                font.pixelSize: root.fontSize
                elide: Text.ElideRight
            }

            TextInput {
                id: input
                anchors.verticalCenter: parent.verticalCenter
                anchors.left: parent.left
                anchors.right: parent.right
                color: FinnTheme.ink
                selectionColor: FinnTheme.accent
                selectedTextColor: FinnTheme.fill
                font.family: FinnTheme.fontFamily
                font.pixelSize: root.fontSize
                selectByMouse: true
                cursorVisible: activeFocus
                clip: true
                onAccepted: root.accepted()
                onTextEdited: root.textEdited(text)

                MouseArea {
                    anchors.fill: parent
                    acceptedButtons: Qt.RightButton
                    onPressed: function(mouse) {
                        mouse.accepted = true
                        input.forceActiveFocus()
                        var w = root.Window.window
                        if (!w || typeof w.showContextMenuFor !== "function") return
                        var hasSel = input.selectedText.length > 0
                        w.showContextMenuFor(this, mouse.x, mouse.y, [
                            { id: "cut", label: qsTranslate("FinnOS", "Cut"), shortcut: "Ctrl+X", enabled: hasSel },
                            { id: "copy", label: qsTranslate("FinnOS", "Copy"), shortcut: "Ctrl+C", enabled: hasSel },
                            { id: "paste", label: qsTranslate("FinnOS", "Paste"), shortcut: "Ctrl+V", enabled: input.canPaste },
                            { separator: true },
                            { id: "select_all", label: qsTranslate("FinnOS", "Select All"), shortcut: "Ctrl+A", enabled: input.text.length > 0 }
                        ], function(act) {
                            if (act === "cut") input.cut()
                            else if (act === "copy") input.copy()
                            else if (act === "paste") input.paste()
                            else if (act === "select_all") input.selectAll()
                        })
                    }
                }
            }
        }

        FinnIconButton {
            id: clearBtn
            visible: root.showClear && input.text.length > 0
            iconName: "x"
            buttonSize: 20
            iconSize: 12
            radius: 10
            anchors.verticalCenter: parent.verticalCenter
            onClicked: {
                input.text = ""
                root.textEdited("")
            }
        }
    }
}
