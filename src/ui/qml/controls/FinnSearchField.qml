import QtQuick
import QtQuick.Window
import FinnUI 1.0

// Quiet recessed search field: 8px well in sidebars/toolbars, pill at >=40px (Spotlight).
Item {
    id: root
    property alias text: input.text
    property string placeholderText: qsTranslate("FinnOS", "Search")
    property int fontSize: 13
    property bool glassStyle: true
    property bool floating: false
    property bool backdropBlur: false
    property bool showClear: true

    signal accepted()
    signal textEdited(string text)

    readonly property real fieldRadius: root.height >= 40 ? root.height / 2 : FinnTheme.radiusMd

    implicitWidth: 216
    implicitHeight: 30

    function focusInput() {
        input.forceActiveFocus()
    }

    HoverHandler {
        id: searchHover
    }

    FinnSquircle {
        anchors.fill: parent
        radius: root.fieldRadius
        backdropBlur: root.backdropBlur
        specularRim: false
        color: {
            if (root.floating) return FinnTheme.notifGlass
            if (!root.glassStyle) return FinnTheme.surfaceInput
            if (FinnTheme.dark) {
                return FinnTheme.withAlpha("#FFFFFF", input.activeFocus ? 0.11 : (searchHover.hovered ? 0.09 : 0.07))
            }
            return FinnTheme.withAlpha("#0F141A", input.activeFocus ? 0.065 : (searchHover.hovered ? 0.055 : 0.045))
        }
        borderColor: input.activeFocus
            ? FinnTheme.accent
            : (searchHover.hovered ? FinnTheme.hair : (FinnTheme.dark ? FinnTheme.withAlpha("#FFFFFF", 0.08) : FinnTheme.hairSoft))
        borderWidth: root.floating && !FinnTheme.highContrast ? 0 : (input.activeFocus ? 1.0 : 0.5)

        Behavior on color {
            enabled: !FinnTheme.reducedMotion
            ColorAnimation { duration: FinnTheme.motionHoverIn; easing.type: Easing.OutCubic }
        }
        Behavior on borderColor {
            enabled: !FinnTheme.reducedMotion
            ColorAnimation { duration: FinnTheme.motionHoverIn; easing.type: Easing.OutCubic }
        }
    }

    FinnFocusRing {
        shown: input.activeFocus && (!root.floating || FinnTheme.highContrast)
        radiusValue: root.fieldRadius
    }

    MouseArea {
        anchors.fill: parent
        cursorShape: Qt.IBeamCursor
        onPressed: function(mouse) {
            input.forceActiveFocus()
            mouse.accepted = false
        }
    }

    Row {
        anchors.fill: parent
        anchors.leftMargin: root.floating ? 8 : root.height >= 40 ? Math.round(root.height * 0.30) : 10
        anchors.rightMargin: root.height >= 40 ? Math.round(root.height * 0.25) : 8
        spacing: 7

        FinnIcon {
            id: searchIcon
            name: "search-01"
            size: root.floating ? 28 : Math.min(18, Math.max(13, Math.round(root.height * 0.46)))
            tint: input.activeFocus ? FinnTheme.ink : FinnTheme.mute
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
                textFormat: Text.PlainText
                color: FinnTheme.mute
                font.family: FinnTheme.fontFamily
                font.pixelSize: root.fontSize
                maximumLineCount: 1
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
                        if (typeof w.textContextMenuItems === "function") {
                            w.showContextMenuFor(this, mouse.x, mouse.y,
                                w.textContextMenuItems(input), function(act) {
                                    w.handleTextContextAction(act, input)
                                })
                            return
                        }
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
            buttonSize: 18
            iconSize: 11
            radius: 9
            iconColor: FinnTheme.mute
            anchors.verticalCenter: parent.verticalCenter
            onClicked: {
                input.text = ""
                root.textEdited("")
            }
        }
    }
}
