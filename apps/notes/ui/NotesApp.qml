import QtQuick
import FinnUI 1.0
import FinnPrinting 1.0

// Notes — native FinnOS text & Markdown editor:
// frosted notes sidebar, line numbers gutter, Find & Replace bar,
// Monospace Code / Prose toggle, live Markdown preview, and atomic local save.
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
    property bool matchCase: false
    property string findQuery: ""
    property string replaceQuery: ""
    property bool syncingEditor: false
    property string lastDocumentKey: ""
    property string pendingAction: ""
    property string pendingNoteId: ""
    property bool allowClose: false
    property bool confirmDelete: false
    property bool showWritingTools: false
    // FinnIntelligence tools in Notes act on the whole note, never only on a selection.
    readonly property bool hasWritingText: noteEdit.text.trim().length > 0
    readonly property bool hasWritingSelection: hasWritingText
    readonly property var writingActions: [
        { id: "proofread", label: qsTranslate("FinnOS", "Proofread") },
        { id: "rewrite", label: qsTranslate("FinnOS", "Rewrite") },
        { id: "concise", label: qsTranslate("FinnOS", "Concise") },
        { id: "summary", label: qsTranslate("FinnOS", "Summary") },
        { id: "keypoints", label: qsTranslate("FinnOS", "Key Points") },
        { id: "table", label: qsTranslate("FinnOS", "Table") },
        { id: "list", label: qsTranslate("FinnOS", "List") },
        { id: "translate", label: qsTranslate("FinnOS", "Translate") }
    ]

    // Read NotesCtrl.activeContent in the binding expression so QML re-evaluates
    // whenever activeChanged fires, while delegating matching to C++.
    readonly property int currentMatchCount: (NotesCtrl.activeContent.length >= 0 && win.findQuery.length > 0)
        ? NotesCtrl.countMatches(win.findQuery, win.matchCase)
        : 0

    function syncEditorFromController() {
        win.activeNavId = NotesCtrl.activeId
        if (!NotesCtrl.dirty && win.pendingAction.length > 0) {
            win.pendingAction = ""
            win.pendingNoteId = ""
        }
        const docKey = NotesCtrl.activeFilePath
        const docChanged = win.lastDocumentKey !== docKey
        if (docChanged) {
            win.lastDocumentKey = docKey
            win.confirmDelete = false
        }
        if (noteEdit.text !== NotesCtrl.activeContent) {
            win.syncingEditor = true
            noteEdit.text = NotesCtrl.activeContent
            if (docChanged) {
                noteEdit.cursorPosition = 0
                noteFlick.contentY = 0
            }
            win.syncingEditor = false
        } else if (docChanged) {
            noteEdit.cursorPosition = 0
            noteFlick.contentY = 0
        }
    }

    function requestOpenNote(id) {
        if (!NotesCtrl.isExternal && id === NotesCtrl.activeId) {
            win.activeNavId = NotesCtrl.activeId
            return
        }
        if (NotesCtrl.dirty) {
            win.pendingAction = "open"
            win.pendingNoteId = id
            win.confirmDelete = false
            win.activeNavId = NotesCtrl.activeId
            return
        }
        if (!NotesCtrl.openNote(id)) {
            win.activeNavId = NotesCtrl.activeId
        }
    }

    function requestCreateNote() {
        if (NotesCtrl.dirty) {
            win.pendingAction = "create"
            win.pendingNoteId = ""
            win.confirmDelete = false
            return
        }
        NotesCtrl.createNote()
    }

    function executeAction(action, targetId) {
        if (action === "open") {
            if (!NotesCtrl.openNote(targetId)) {
                win.activeNavId = NotesCtrl.activeId
            }
        } else if (action === "create") {
            NotesCtrl.createNote()
        } else if (action === "close") {
            win.allowClose = true
            win.close()
        }
    }

    function saveAndContinue() {
        const action = win.pendingAction
        const targetId = win.pendingNoteId
        if (NotesCtrl.saveActive()) {
            win.pendingAction = ""
            win.pendingNoteId = ""
            win.executeAction(action, targetId)
        }
    }

    function discardAndContinue() {
        const action = win.pendingAction
        const targetId = win.pendingNoteId
        win.pendingAction = ""
        win.pendingNoteId = ""
        win.executeAction(action, targetId)
    }

    function cancelPendingAction() {
        win.pendingAction = ""
        win.pendingNoteId = ""
        win.activeNavId = NotesCtrl.activeId
    }

    onNavSelected: (id) => win.requestOpenNote(id)

    onClosing: function(close) {
        if (printSheet.visible) return
        if (NotesCtrl.dirty && !win.allowClose) {
            close.accepted = false
            win.pendingAction = "close"
            win.pendingNoteId = ""
            win.confirmDelete = false
        }
    }

    Connections {
        target: NotesCtrl
        function onToastRequested(msg, sev) { win.showToast(msg, sev) }
        function onActiveChanged() { win.syncEditorFromController() }
    }

    Shortcut {
        enabled: !printSheet.visible
        sequences: [StandardKey.Save]
        onActivated: NotesCtrl.saveActive()
    }
    Shortcut {
        enabled: !printSheet.visible
        sequences: [StandardKey.Find]
        onActivated: {
            win.showFindBar = !win.showFindBar
            if (win.showFindBar) findInput.forceActiveFocus()
        }
    }
    Shortcut {
        enabled: !printSheet.visible
        sequences: [StandardKey.New]
        onActivated: win.requestCreateNote()
    }
    Shortcut {
        enabled: !printSheet.visible
        sequence: "Escape"
        onActivated: {
            if (win.pendingAction.length > 0) win.cancelPendingAction()
            else if (win.confirmDelete) win.confirmDelete = false
            else if (win.showFindBar) win.showFindBar = false
        }
    }

    function openTextContextMenu(targetInput, sourceItem, localX, localY, overrideText) {
        targetInput.forceActiveFocus()
        win.showContextMenuFor(sourceItem, localX, localY,
            win.textContextMenuItems(targetInput, undefined, true, overrideText), function(act) {
                win.handleTextContextAction(act, targetInput, undefined, overrideText)
            })
    }

    function runWritingAction(action) {
        var whole = noteEdit.text
        var label = action
        for (var i = 0; i < win.writingActions.length; ++i)
            if (win.writingActions[i].id === action) label = win.writingActions[i].label
        win.openAssistantAction(action, label, whole, true)
    }

    function replaceAllMatches() {
        if (win.findQuery.length === 0) return
        const replaced = NotesCtrl.replaceAll(win.findQuery, win.replaceQuery, win.matchCase)
        if (replaced <= 0) return
        win.showToast("Replaced " + replaced + " occurrence(s)", "success")
    }

    function printNote() {
        printSheet.showNote(NotesCtrl.activeTitle, NotesCtrl.activeContent, win.previewMode, win.codeMode && !win.previewMode)
    }
    PrintSheet { id: printSheet; host: win }
    Shortcut {
        sequences: [StandardKey.Print]
        enabled: !printSheet.visible && printButton.enabled
        onActivated: win.printNote()
    }

    headerActions: [
        FinnIconButton {
            iconName: "deepsystem"
            tooltipText: qsTranslate("FinnOS", "FinnIntelligence")
            Accessible.name: tooltipText
            iconColor: win.showWritingTools ? FinnTheme.intelligence : FinnTheme.ink
            active: win.showWritingTools
            enabled: !win.previewMode
            onClicked: {
                if (!win.showWritingTools && !win.hasWritingText) {
                    win.showToast(qsTranslate("FinnOS", "Nothing to write"), "info")
                    return
                }
                win.showWritingTools = !win.showWritingTools
            }
        },
        FinnIconButton {
            id: printButton
            iconName: "printer"
            tooltipText: qsTranslate("FinnOS", "Print…")
            Accessible.name: tooltipText
            enabled: NotesCtrl.activeContent.trim().length > 0 && !win.pendingAction && !win.confirmDelete
            onClicked: win.printNote()
        },
        FinnIconButton {
            iconName: win.previewMode ? "edit-01" : "eye"
            tooltipText: win.previewMode ? "Edit" : "Preview"
            onClicked: win.previewMode = !win.previewMode
        },
        FinnIconButton {
            visible: !win.previewMode
            iconName: "code-01"
            tooltipText: win.codeMode ? "Prose" : "Code"
            onClicked: win.codeMode = !win.codeMode
        },
        FinnIconButton {
            iconName: "search-01"
            tooltipText: "Find"
            onClicked: {
                win.showFindBar = !win.showFindBar
                if (win.showFindBar) findInput.forceActiveFocus()
            }
        },
        FinnIconButton {
            iconName: "plus"
            tooltipText: "New note"
            onClicked: win.requestCreateNote()
        },
        FinnIconButton {
            iconName: "save"
            tooltipText: "Save"
            enabled: NotesCtrl.dirty
            onClicked: NotesCtrl.saveActive()
        }
    ]

    Column {
        anchors.fill: parent
        spacing: 8

        // Unsaved Changes Guard Banner
        FinnSquircle {
            id: unsavedBar
            visible: win.pendingAction.length > 0
            width: parent.width
            height: 40
            radius: FinnTheme.radiusMd
            color: FinnTheme.surfaceCanvas
            borderColor: FinnTheme.warning
            borderWidth: 0.9

            Row {
                anchors.fill: parent
                anchors.leftMargin: 12
                anchors.rightMargin: 12
                spacing: 8

                Text {
                    width: Math.max(0, parent.width - saveContinueBtn.width - discardBtn.width - cancelPendingBtn.width - 24)
                    anchors.verticalCenter: parent.verticalCenter
                    elide: Text.ElideRight
                    textFormat: Text.PlainText
                    text: qsTranslate("FinnOS", "Unsaved changes in ") + "\"" +
                          (NotesCtrl.activeTitle.length > 0 ? NotesCtrl.activeTitle : qsTranslate("FinnOS", "Untitled Note")) + "\""
                    color: FinnTheme.ink
                    font.family: FinnTheme.fontFamily
                    font.pixelSize: 12
                }

                FinnButton {
                    id: saveContinueBtn
                    anchors.verticalCenter: parent.verticalCenter
                    text: qsTranslate("FinnOS", "Save")
                    variant: "primary"
                    implicitHeight: 26
                    onClicked: win.saveAndContinue()
                }

                FinnButton {
                    id: discardBtn
                    anchors.verticalCenter: parent.verticalCenter
                    text: qsTranslate("FinnOS", "Discard")
                    variant: "danger"
                    implicitHeight: 26
                    onClicked: win.discardAndContinue()
                }

                FinnButton {
                    id: cancelPendingBtn
                    anchors.verticalCenter: parent.verticalCenter
                    text: qsTranslate("FinnOS", "Cancel")
                    variant: "secondary"
                    implicitHeight: 26
                    onClicked: win.cancelPendingAction()
                }
            }
        }

        // Delete Confirmation Banner
        FinnSquircle {
            id: deleteConfirmBar
            visible: win.confirmDelete
            width: parent.width
            height: 40
            radius: FinnTheme.radiusMd
            color: FinnTheme.surfaceCanvas
            borderColor: FinnTheme.danger
            borderWidth: 0.9

            Row {
                anchors.fill: parent
                anchors.leftMargin: 12
                anchors.rightMargin: 12
                spacing: 8

                Text {
                    width: Math.max(0, parent.width - confirmDeleteBtn.width - cancelDeleteBtn.width - 16)
                    anchors.verticalCenter: parent.verticalCenter
                    elide: Text.ElideRight
                    textFormat: Text.PlainText
                    text: qsTranslate("FinnOS", "Delete ") + "\"" + NotesCtrl.activeTitle + "\"" + qsTranslate("FinnOS", " permanently?")
                    color: FinnTheme.ink
                    font.family: FinnTheme.fontFamily
                    font.pixelSize: 12
                }

                FinnButton {
                    id: confirmDeleteBtn
                    anchors.verticalCenter: parent.verticalCenter
                    text: qsTranslate("FinnOS", "Delete")
                    variant: "danger"
                    implicitHeight: 26
                    onClicked: {
                        win.confirmDelete = false
                        NotesCtrl.deleteActive()
                    }
                }

                FinnButton {
                    id: cancelDeleteBtn
                    anchors.verticalCenter: parent.verticalCenter
                    text: qsTranslate("FinnOS", "Cancel")
                    variant: "secondary"
                    implicitHeight: 26
                    onClicked: win.confirmDelete = false
                }
            }
        }

        // Find & Replace Strip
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
                readonly property real toolsWidth: caseButton.width + matchBadge.width + replaceButton.width + 3 * spacing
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

                FinnButton {
                    id: caseButton
                    text: "Aa"
                    checked: win.matchCase
                    implicitHeight: 28
                    onClicked: win.matchCase = !win.matchCase
                }

                FinnBadge {
                    id: matchBadge
                    height: 28
                    text: win.currentMatchCount === 1 ? "1 match" : (win.currentMatchCount + " matches")
                    tone: win.currentMatchCount > 0 ? "accent" : "neutral"
                }

                FinnButton {
                    text: qsTranslate("FinnOS", "Replace All")
                    id: replaceButton
                    implicitHeight: 28
                    enabled: win.currentMatchCount > 0
                    onClicked: win.replaceAllMatches()
                }
            }
        }

        // Writing Tools Strip — acts on the whole note, turquoise intelligence accent
        FinnSquircle {
            id: writingToolsBar
            visible: win.showWritingTools
            width: parent.width
            height: writingToolsFlow.childrenRect.height + 12
            radius: FinnTheme.radiusMd
            color: FinnTheme.surfaceCanvas
            borderColor: FinnTheme.withAlpha(FinnTheme.intelligence, 0.35)
            borderWidth: 0.8

            Flow {
                id: writingToolsFlow
                x: 12
                y: 6
                width: parent.width - 24
                spacing: 8

                Item {
                    width: writingToolsLabel.implicitWidth + 22
                    height: 28

                    FinnIcon {
                        id: writingToolsIcon
                        name: "deepsystem"
                        size: 15
                        tint: FinnTheme.intelligence
                        anchors.verticalCenter: parent.verticalCenter
                    }

                    Text {
                        id: writingToolsLabel
                        anchors.left: writingToolsIcon.right
                        anchors.leftMargin: 6
                        anchors.verticalCenter: parent.verticalCenter
                        text: qsTranslate("FinnOS", "FinnIntelligence")
                        color: FinnTheme.intelligence
                        font.family: FinnTheme.fontFamily
                        font.pixelSize: 12
                        font.weight: Font.Medium
                    }
                }

                Repeater {
                    model: win.writingActions

                    delegate: FinnButton {
                        required property var modelData
                        text: modelData.label
                        variant: "secondary"
                        implicitHeight: 28
                        enabled: win.hasWritingText
                        onClicked: win.runWritingAction(modelData.id)
                    }
                }

                Text {
                    visible: !win.hasWritingText
                    height: 28
                    verticalAlignment: Text.AlignVCenter
                    text: qsTranslate("FinnOS", "Nothing to write")
                    color: FinnTheme.mute
                    font.family: FinnTheme.fontFamily
                    font.pixelSize: 12
                }

                FinnIconButton {
                    iconName: "x"
                    buttonSize: 24
                    iconSize: 12
                    radius: FinnTheme.radiusSm
                    iconColor: FinnTheme.mute
                    tooltipText: qsTranslate("FinnOS", "Close")
                    onClicked: win.showWritingTools = false
                }
            }
        }

        Item {
            width: parent.width
            height: Math.max(0,
                parent.height - 30
                - (unsavedBar.visible ? unsavedBar.height + parent.spacing : 0)
                - (deleteConfirmBar.visible ? deleteConfirmBar.height + parent.spacing : 0)
                - (findBar.visible ? findBar.height + parent.spacing : 0)
                - (writingToolsBar.visible ? writingToolsBar.height + parent.spacing : 0))

            Flickable {
                id: noteFlick
                anchors.fill: parent
                anchors.leftMargin: win.codeMode ? 12 : Math.max(16, (parent.width - 660) / 2)
                anchors.rightMargin: win.codeMode ? 12 : 20
                anchors.topMargin: 24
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

                    // Line Numbers Gutter
                    Column {
                        visible: win.codeMode && !win.previewMode
                        width: 32
                        spacing: 0

                        Repeater {
                            model: Math.max(1, Math.min(NotesCtrl.lineCount, 2000))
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
                        visible: win.codeMode && !win.previewMode
                        width: 1
                        height: Math.max(noteFlick.height, editorItem.implicitHeight)
                        color: FinnTheme.hairSoft
                    }

                    Item {
                        id: editorItem
                        width: win.previewMode || !win.codeMode ? parent.width : Math.max(120, parent.width - 57)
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
                            font.pixelSize: win.codeMode ? 13 : 17
                            wrapMode: TextEdit.Wrap
                            Component.onCompleted: {
                                win.syncEditorFromController()
                            }
                            onTextChanged: {
                                if (!win.syncingEditor && text !== NotesCtrl.activeContent) {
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
                            font.pixelSize: 17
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
                text: NotesCtrl.wordCount + (NotesCtrl.wordCount === 1 ? " word" : " words") + (win.codeMode ? " · " + NotesCtrl.lineCount + " lines" : "")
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
                enabled: !NotesCtrl.isExternal && NotesCtrl.activeId.length > 0
                onClicked: {
                    win.pendingAction = ""
                    win.confirmDelete = true
                }
            }
        }
    }
}
