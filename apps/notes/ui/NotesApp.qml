import QtQuick
import FinnUI 1.0

// Notes — Kate-grade native FinnOS text & Markdown editor:
// frosted notes sidebar, line numbers gutter, Find & Replace bar,
// Monospace Code / Prose toggle, live Markdown preview, and instant local save.
FinnApplicationWindow {
    id: win
    width: FinnLaunchWidth > 0 ? FinnLaunchWidth : 940
    height: FinnLaunchHeight > 0 ? FinnLaunchHeight : 590
    appTitle: qsTranslate("FinnOS", "Notes")
    pageTitle: NotesCtrl.activeTitle.length > 0 ? (NotesCtrl.activeTitle + (NotesCtrl.dirty ? " •" : "")) : qsTranslate("FinnOS", "Untitled Note")
    navItems: NotesCtrl.notesList
    activeNavId: NotesCtrl.activeId
    mobileDetailOpen: true
    property bool previewMode: false
    property bool codeMode: false
    property bool showFindBar: false
    property string findQuery: ""
    property string replaceQuery: ""

    onNavSelected: (id) => NotesCtrl.openNote(id)

    Connections {
        target: NotesCtrl
        function onToastRequested(msg, sev) { win.showToast(msg, sev) }
        function onActiveContentChanged() {
            if (noteEdit.text !== NotesCtrl.activeContent) {
                noteEdit.text = NotesCtrl.activeContent
            }
        }
    }

    Shortcut {
        sequence: StandardKey.Save
        onActivated: NotesCtrl.saveActive()
    }
    Shortcut {
        sequence: StandardKey.Find
        onActivated: {
            win.showFindBar = !win.showFindBar
            if (win.showFindBar) findInput.forceActiveFocus()
        }
    }
    Shortcut {
        sequence: StandardKey.New
        onActivated: NotesCtrl.createNote()
    }

    function openTextContextMenu(targetInput, sourceItem, localX, localY) {
        targetInput.forceActiveFocus()
        var hasSel = targetInput.selectedText.length > 0
        win.showContextMenuFor(sourceItem, localX, localY, [
            { id: "cut", label: qsTranslate("FinnOS", "Cut"), shortcut: "Ctrl+X", enabled: hasSel },
            { id: "copy", label: qsTranslate("FinnOS", "Copy"), shortcut: "Ctrl+C", enabled: hasSel },
            { id: "paste", label: qsTranslate("FinnOS", "Paste"), shortcut: "Ctrl+V", enabled: targetInput.canPaste },
            { separator: true },
            { id: "select_all", label: qsTranslate("FinnOS", "Select All"), shortcut: "Ctrl+A", enabled: targetInput.text.length > 0 }
        ], function(act) {
            if (act === "cut") targetInput.cut()
            else if (act === "copy") targetInput.copy()
            else if (act === "paste") targetInput.paste()
            else if (act === "select_all") targetInput.selectAll()
        })
    }

    function matchCount() {
        if (findQuery.length === 0) return 0
        const src = NotesCtrl.activeContent.toLowerCase()
        const q = findQuery.toLowerCase()
        let count = 0, pos = 0
        while ((pos = src.indexOf(q, pos)) !== -1) {
            count++
            pos += q.length
        }
        return count
    }

    function replaceAllMatches() {
        if (findQuery.length === 0) return
        const parts = NotesCtrl.activeContent.split(findQuery)
        if (parts.length <= 1) return
        NotesCtrl.activeContent = parts.join(replaceQuery)
        win.showToast("Replaced " + (parts.length - 1) + " occurrence(s)", "success")
    }

    headerActions: [
        FinnSquircle {
            width: 118
            height: 28
            radius: 6
            color: FinnTheme.dark ? FinnTheme.tile : "#FFFFFF"
            borderColor: FinnTheme.dark ? FinnTheme.withAlpha("#FFFFFF", 0.08) : "#0D000000"
            borderWidth: 0.5
            specularRim: false

            Row {
                anchors.fill: parent
                anchors.margins: 2
                spacing: 2

                Repeater {
                    model: [
                        { label: qsTranslate("FinnOS", "Edit"), isPrev: false },
                        { label: qsTranslate("FinnOS", "Preview"), isPrev: true }
                    ]
                    delegate: FinnSquircle {
                        width: (parent.width - 2) / 2
                        height: parent.height
                        radius: 4
                        color: win.previewMode === modelData.isPrev ? FinnTheme.navSel : "transparent"
                        borderWidth: 0
                        specularRim: false

                        Text {
                            anchors.centerIn: parent
                            text: modelData.label
                            color: win.previewMode === modelData.isPrev ? FinnTheme.ink : FinnTheme.dim
                            font.family: FinnTheme.fontFamily
                            font.pixelSize: 11
                            font.weight: win.previewMode === modelData.isPrev ? Font.Medium : Font.Normal
                        }

                        MouseArea {
                            anchors.fill: parent
                            cursorShape: Qt.PointingHandCursor
                            onClicked: win.previewMode = modelData.isPrev
                        }
                    }
                }
            }
        },
        FinnButton {
            text: win.codeMode ? qsTranslate("FinnOS", "Prose") : qsTranslate("FinnOS", "Code")
            implicitHeight: 28
            onClicked: win.codeMode = !win.codeMode
        },
        FinnButton {
            text: qsTranslate("FinnOS", "Find")
            implicitHeight: 28
            variant: win.showFindBar ? "primary" : "secondary"
            onClicked: win.showFindBar = !win.showFindBar
        },
        FinnButton {
            text: qsTranslate("FinnOS", "New")
            iconName: "plus"
            implicitHeight: 28
            onClicked: NotesCtrl.createNote()
        },
        FinnButton {
            text: qsTranslate("FinnOS", "Save")
            iconName: "save"
            variant: NotesCtrl.dirty ? "primary" : "secondary"
            implicitHeight: 28
            onClicked: NotesCtrl.saveActive()
        }
    ]

    Column {
        anchors.fill: parent
        spacing: 8

        // Kate-style Find & Replace Strip
        FinnSquircle {
            id: findBar
            visible: win.showFindBar
            width: parent.width
            height: findControls.implicitHeight + 12
            radius: FinnTheme.radiusMd
            color: FinnTheme.surfaceCanvas
            borderColor: FinnTheme.hairSoft
            borderWidth: 0.7

            Flow {
                id: findControls
                x: 12
                y: 6
                width: parent.width - 24
                spacing: 8
                readonly property real fieldsWidth: width - 1 - 2 * spacing
                readonly property real toolsWidth: matchBadge.width + replaceButton.width + 2 * spacing
                readonly property real fieldWidth: Math.max(0, Math.floor(
                    (fieldsWidth - (fieldsWidth >= toolsWidth + 240 ? toolsWidth : 0)) / 2))

                TextInput {
                    id: findInput
                    width: findControls.fieldWidth
                    clip: true
                    height: 28
                    verticalAlignment: TextInput.AlignVCenter
                    color: FinnTheme.ink
                    selectionColor: FinnTheme.accent
                    selectedTextColor: FinnTheme.fill
                    selectByMouse: true
                    font.family: FinnTheme.fontFamily
                    font.pixelSize: 12
                    text: win.findQuery
                    onTextChanged: win.findQuery = text

                    MouseArea {
                        anchors.fill: parent
                        acceptedButtons: Qt.RightButton
                        onPressed: function(mouse) {
                            mouse.accepted = true
                            win.openTextContextMenu(findInput, this, mouse.x, mouse.y)
                        }
                    }

                    Text {
                        visible: findInput.text.length === 0
                        text: qsTranslate("FinnOS", "Find")
                        color: FinnTheme.mute
                        font: findInput.font
                        anchors.verticalCenter: parent.verticalCenter
                    }
                }

                Rectangle { width: 1; height: 28; color: FinnTheme.hairSoft }

                TextInput {
                    id: replaceInput
                    width: findControls.fieldWidth
                    clip: true
                    height: 28
                    verticalAlignment: TextInput.AlignVCenter
                    color: FinnTheme.ink
                    selectionColor: FinnTheme.accent
                    selectedTextColor: FinnTheme.fill
                    selectByMouse: true
                    font.family: FinnTheme.fontFamily
                    font.pixelSize: 12
                    text: win.replaceQuery
                    onTextChanged: win.replaceQuery = text

                    MouseArea {
                        anchors.fill: parent
                        acceptedButtons: Qt.RightButton
                        onPressed: function(mouse) {
                            mouse.accepted = true
                            win.openTextContextMenu(replaceInput, this, mouse.x, mouse.y)
                        }
                    }

                    Text {
                        visible: replaceInput.text.length === 0
                        text: qsTranslate("FinnOS", "Replace")
                        color: FinnTheme.mute
                        font: replaceInput.font
                        anchors.verticalCenter: parent.verticalCenter
                    }
                }

                FinnBadge {
                    id: matchBadge
                    height: 28
                    text: {
                        var n = win.findQuery.length > 0 ? win.matchCount() : 0
                        return n === 1 ? "1 match" : (n + " matches")
                    }
                    tone: win.matchCount() > 0 ? "accent" : "neutral"
                }

                FinnButton {
                    text: qsTranslate("FinnOS", "Replace All")
                    id: replaceButton
                    implicitHeight: 28
                    enabled: win.matchCount() > 0
                    onClicked: win.replaceAllMatches()
                }
            }
        }

        // Clean Editor / Markdown Canvas with subtle Line Numbers Gutter
        FinnCard {
            width: parent.width
            height: Math.max(0, parent.height - 30 - (findBar.visible ? findBar.height + parent.spacing : 0))
            radius: FinnTheme.radiusSm

            Flickable {
                id: noteFlick
                anchors.fill: parent
                anchors.leftMargin: 14
                anchors.rightMargin: 20
                anchors.topMargin: 14
                anchors.bottomMargin: 14
                contentWidth: width
                contentHeight: Math.max(height, editorRow.implicitHeight + 32)
                interactive: !win.isDesktop
                boundsBehavior: Flickable.StopAtBounds
                clip: true

                WheelHandler {
                    onWheel: function(event) {
                        var delta = event.pixelDelta.y !== 0 ? event.pixelDelta.y : (event.angleDelta.y / 120) * 48
                        var maxY = Math.max(0, noteFlick.contentHeight - noteFlick.height)
                        noteFlick.contentY = Math.max(0, Math.min(maxY, noteFlick.contentY - delta))
                    }
                }

                Row {
                    id: editorRow
                    width: parent.width
                    spacing: 12

                    // Kate-style Line Numbers Gutter
                    Column {
                        visible: !win.previewMode
                        width: 32
                        spacing: 0

                        Repeater {
                            model: Math.max(1, NotesCtrl.lineCount)
                            delegate: Text {
                                width: 32
                                horizontalAlignment: Text.AlignRight
                                text: (index + 1)
                                color: FinnTheme.mute
                                font.family: FinnTheme.fontMono
                                font.pixelSize: 12
                                height: 19
                                verticalAlignment: Text.AlignVCenter
                            }
                        }
                    }

                    Rectangle {
                        visible: !win.previewMode
                        width: 1
                        height: Math.max(noteFlick.height, editorItem.implicitHeight)
                        color: FinnTheme.hairSoft
                    }

                    Item {
                        id: editorItem
                        width: win.previewMode ? parent.width : Math.max(120, parent.width - 57)
                        implicitHeight: win.previewMode ? previewTxt.implicitHeight : Math.max(noteFlick.height, noteEdit.implicitHeight)

                        TextEdit {
                            id: noteEdit
                            visible: !win.previewMode
                            width: parent.width
                            height: Math.max(noteFlick.height, implicitHeight)
                            color: FinnTheme.ink
                            selectionColor: FinnTheme.withAlpha(FinnTheme.accent, 0.28)
                            selectedTextColor: FinnTheme.ink
                            selectByMouse: true
                            persistentSelection: true
                            font.family: win.codeMode ? FinnTheme.fontMono : FinnTheme.fontFamily
                            font.pixelSize: win.codeMode ? 13 : 14
                            wrapMode: TextEdit.Wrap
                            Component.onCompleted: {
                                text = NotesCtrl.activeContent
                            }
                            onTextChanged: {
                                if (text !== NotesCtrl.activeContent) {
                                    NotesCtrl.activeContent = text
                                }
                            }

                            MouseArea {
                                anchors.fill: parent
                                acceptedButtons: Qt.RightButton
                                onPressed: function(mouse) {
                                    mouse.accepted = true
                                    win.openTextContextMenu(noteEdit, this, mouse.x, mouse.y)
                                }
                            }
                        }

                        Text {
                            id: previewTxt
                            visible: win.previewMode
                            width: parent.width
                            textFormat: Text.MarkdownText
                            text: NotesCtrl.activeContent
                            color: FinnTheme.ink
                            font.family: FinnTheme.fontFamily
                            font.pixelSize: 14
                            lineHeight: 1.45
                            wrapMode: Text.WordWrap
                        }
                    }
                }
            }
        }

        // Minimal Understated Status Strip
        Item {
            width: parent.width
            height: 22

            Text {
                anchors.left: parent.left
                anchors.verticalCenter: parent.verticalCenter
                anchors.right: deleteButton.left
                anchors.rightMargin: 8
                elide: Text.ElideRight
                text: NotesCtrl.wordCount + " words · " + NotesCtrl.lineCount + " lines · " +
                      (win.codeMode ? "Monospace" : "Prose") + " · " +
                      (NotesCtrl.dirty ? "Unsaved" : "Saved")
                color: FinnTheme.mute
                font.family: FinnTheme.fontFamily
                font.pixelSize: 11
            }

            FinnButton {
                anchors.right: parent.right
                anchors.verticalCenter: parent.verticalCenter
                id: deleteButton
                text: qsTranslate("FinnOS", "Delete")
                variant: "ghost"
                implicitHeight: 22
                onClicked: NotesCtrl.deleteActive()
            }
        }
    }
}
