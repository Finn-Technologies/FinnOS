import QtQuick
import QtQuick.Controls as Controls
import FinnUI 1.0
import FinnPrinting 1.0

// Files — Native FinnOS file manager with monochrome sidebar, unified toolbar,
// icon and list views, drag-and-drop, and collapsible inspector.
FinnApplicationWindow {
    id: win
    width: FinnLaunchWidth > 0 ? FinnLaunchWidth : 980
    height: FinnLaunchHeight > 0 ? FinnLaunchHeight : 620
    appTitle: qsTranslate("FinnOS", "Files")
    pageTitle: ""
    activeNavId: "home"
    mobileDetailOpen: true
    fullBleedContent: true
    showSidebarSearch: true
    sidebarWidthOverride: 212

    property bool gridView: true
    property bool showInspector: false
    property string inlinePromptMode: "" // "", "mkdir", "rename"
    property string inlinePromptText: ""

    // Drag-and-drop state for moving files/folders into folders
    property bool isDraggingItem: false
    property string dragSourcePath: ""
    property string dragSourceName: ""
    property bool dragSourceIsDir: false
    property string dragSourceIcon: "file-text"
    property real dragPosX: 0
    property real dragPosY: 0
    property string dropTargetPath: ""

    function updateDropTarget(canvasX, canvasY) {
        if (!isDraggingItem) { dropTargetPath = ""; return }
        var target = ""
        if (win.gridView) {
            var gx = canvasX - fileGrid.x
            var gy = canvasY - fileGrid.y + fileGrid.contentY
            var idx = fileGrid.indexAt(gx, gy)
            if (idx >= 0) {
                var item = fileGrid.itemAtIndex(idx)
                if (item && item.itemIsDir && item.itemPath !== win.dragSourcePath) {
                    target = item.itemPath
                }
            }
        } else {
            var lx = canvasX - fileListCol.x - fileList.x
            var ly = canvasY - fileListCol.y - fileList.y + fileList.contentY
            var lidx = fileList.indexAt(lx, ly)
            if (lidx >= 0) {
                var litem = fileList.itemAtIndex(lidx)
                if (litem && litem.itemIsDir && litem.itemPath !== win.dragSourcePath) {
                    target = litem.itemPath
                }
            }
        }
        dropTargetPath = target
    }

    function finishItemDrag() {
        var src = dragSourcePath
        var dst = dropTargetPath
        isDraggingItem = false
        dragSourcePath = ""
        dragSourceName = ""
        dropTargetPath = ""
        if (src.length > 0 && dst.length > 0 && src !== dst) {
            FilesCtrl.moveItem(src, dst)
        }
    }

    readonly property bool canPrintSelection: !!FilesCtrl.selectedItem.path && !FilesCtrl.selectedItem.isDir
                                               && PrintCtrl.supports(FilesCtrl.selectedItem.path)
    PrintSheet { id: printSheet; host: win }
    Shortcut {
        sequences: [StandardKey.Print]
        enabled: !printSheet.visible && win.canPrintSelection && !win.inlinePromptMode
        onActivated: printSheet.showFile(FilesCtrl.selectedItem.path)
    }

    function openItemContextMenu(idx, itemIsDir, itemName, sourceItem, localX, localY) {
        FilesCtrl.selectedIndex = idx
        var menuItems = [
            { id: "open", label: qsTranslate("FinnOS", "Open"), icon: itemIsDir ? "folder" : "arrow-right" },
            { id: "rename", label: qsTranslate("FinnOS", "Rename"), icon: "edit-01", shortcut: "F2" },
            { separator: true },
            { id: "cut", label: qsTranslate("FinnOS", "Cut"), shortcut: "Ctrl+X" },
            { id: "copy", label: qsTranslate("FinnOS", "Copy"), shortcut: "Ctrl+C" },
            { id: "copy_path", label: qsTranslate("FinnOS", "Copy Path") },
            { separator: true },
            { id: "properties", label: qsTranslate("FinnOS", "Get Info"), icon: "info" },
            { separator: true },
            { id: "delete", label: qsTranslate("FinnOS", "Delete"), icon: "trash", shortcut: "Del", danger: true }
        ]
        const path = FilesCtrl.selectedItem.path
        if (win.canPrintSelection)
            menuItems.splice(1, 0, { id: "print", label: qsTranslate("FinnOS", "Print…"), icon: "printer", shortcut: "Ctrl+P" })
        win.showContextMenuFor(sourceItem, localX, localY, menuItems, function(act) {
            if (act === "open") {
                FilesCtrl.activateIndex(idx)
            } else if (act === "print") {
                printSheet.showFile(path)
            } else if (act === "rename") {
                win.inlinePromptText = itemName
                win.inlinePromptMode = "rename"
                promptField.forceActiveFocus()
                promptField.selectAll()
            } else if (act === "cut") {
                FilesCtrl.cutSelected()
            } else if (act === "copy") {
                FilesCtrl.copySelected()
            } else if (act === "copy_path") {
                FilesCtrl.copySelectedPath()
            } else if (act === "properties") {
                win.showInspector = true
            } else if (act === "delete") {
                FilesCtrl.deleteSelected()
            }
        })
    }

    function openCanvasContextMenu(sourceItem, localX, localY) {
        win.showContextMenuFor(sourceItem, localX, localY, [
            { id: "mkdir", label: qsTranslate("FinnOS", "New Folder"), icon: "folder-plus", shortcut: "Ctrl+Shift+N" },
            { id: "paste", label: qsTranslate("FinnOS", "Paste"), shortcut: "Ctrl+V", enabled: FilesCtrl.hasClipboard },
            { separator: true },
            { id: "toggle_view", label: win.gridView ? qsTranslate("FinnOS", "List View") : qsTranslate("FinnOS", "Grid View") },
            { id: "refresh", label: qsTranslate("FinnOS", "Refresh"), icon: "refresh", shortcut: "F5" },
            { separator: true },
            { id: "terminal", label: qsTranslate("FinnOS", "Open in Terminal"), icon: "terminal-square" }
        ], function(act) {
            if (act === "mkdir") {
                win.inlinePromptText = qsTranslate("FinnOS", "New Folder")
                win.inlinePromptMode = "mkdir"
                promptField.forceActiveFocus()
                promptField.selectAll()
            } else if (act === "paste") {
                FilesCtrl.pasteHere()
            } else if (act === "toggle_view") {
                win.gridView = !win.gridView
            } else if (act === "refresh") {
                FilesCtrl.refresh()
            } else if (act === "terminal") {
                FilesCtrl.openInTerminal()
            }
        })
    }

    Shortcut {
        sequences: [StandardKey.Copy]
        enabled: !printSheet.visible && win.inlinePromptMode.length === 0
        onActivated: FilesCtrl.copySelected()
    }
    Shortcut {
        sequences: [StandardKey.Cut]
        enabled: !printSheet.visible && win.inlinePromptMode.length === 0
        onActivated: FilesCtrl.cutSelected()
    }
    Shortcut {
        sequences: [StandardKey.Paste]
        enabled: !printSheet.visible && win.inlinePromptMode.length === 0
        onActivated: FilesCtrl.pasteHere()
    }
    Shortcut {
        sequence: "F2"
        enabled: !printSheet.visible && win.inlinePromptMode.length === 0 && FilesCtrl.selectedIndex >= 0
        onActivated: {
            var sel = FilesCtrl.selectedItem
            if (sel && sel.name) {
                win.inlinePromptText = sel.name
                win.inlinePromptMode = "rename"
                promptField.forceActiveFocus()
                promptField.selectAll()
            }
        }
    }
    Shortcut {
        sequence: "Ctrl+Shift+N"
        enabled: !printSheet.visible && win.inlinePromptMode.length === 0
        onActivated: {
            win.inlinePromptText = qsTranslate("FinnOS", "New Folder")
            win.inlinePromptMode = "mkdir"
            promptField.forceActiveFocus()
            promptField.selectAll()
        }
    }
    Shortcut {
        sequence: "F5"
        enabled: !printSheet.visible
        onActivated: FilesCtrl.refresh()
    }
    Shortcut {
        sequence: "Escape"
        enabled: !printSheet.visible && win.inlinePromptMode.length > 0
        onActivated: win.inlinePromptMode = ""
    }
    Shortcut {
        sequence: "Ctrl+I"
        enabled: !printSheet.visible && win.inlinePromptMode.length === 0
        onActivated: win.showInspector = !win.showInspector
    }

    readonly property var folderColors: [
        "#007BFF", "#6366F1", "#8B5CF6", "#EC4899",
        "#F43F5E", "#F59E0B", "#10B981", "#64748B"
    ]

    readonly property var folderEmblems: [
        "none", "home-09", "desktop", "file-text", "download",
        "image", "volume-02", "code-01", "briefcase-01", "lock",
        "globe", "layers", "cog", "compass", "package"
    ]

    // Restrained monochrome sidebar items using one system accent on selection
    navItems: [
        { id: "home",      label: qsTranslate("FinnOS", "Home"),       icon: "home-09",    section: "favorites", sectionLabel: qsTranslate("FinnOS", "Favorites") },
        { id: "desktop",   label: qsTranslate("FinnOS", "Desktop"),    icon: "desktop",    section: "favorites" },
        { id: "documents", label: qsTranslate("FinnOS", "Documents"),  icon: "file-text",  section: "favorites" },
        { id: "downloads", label: qsTranslate("FinnOS", "Downloads"),  icon: "download",   section: "favorites" },
        { id: "pictures",  label: qsTranslate("FinnOS", "Pictures"),   icon: "image",      section: "favorites" },
        { id: "music",     label: qsTranslate("FinnOS", "Music"),      icon: "volume-02",  section: "favorites" },
        { id: "videos",    label: qsTranslate("FinnOS", "Videos"),     icon: "play",       section: "favorites" },
        { id: "root",      label: qsTranslate("FinnOS", "Filesystem"), icon: "hard-drive", section: "locations", sectionLabel: qsTranslate("FinnOS", "Locations") }
    ].concat(Array.from(FilesCtrl.volumes))

    onClosing: function(close) {
        if (FilesCtrl.transferring) {
            close.accepted = false
            win.showToast(qsTr("Wait for the transfer to finish"), "info")
        }
    }
    onNavSelected: (id) => id.startsWith("/") ? FilesCtrl.navigateTo(id) : FilesCtrl.navigatePlace(id)
    onSidebarSearchTextChanged: FilesCtrl.filterText = sidebarSearchText

    Connections {
        target: FilesCtrl
        function onToastRequested(msg, sev) { win.showToast(msg, sev) }
    }

    Column {
        anchors.fill: parent
        spacing: 0

        // ---- Top Toolbar aligned with FinnWindowControls ----
        Item {
            id: toolbar
            width: parent.width
            height: 44

            // Left: Navigation + Current Folder Title
            Row {
                id: navLeftRow
                anchors.left: parent.left
                anchors.leftMargin: 12
                anchors.right: toolbarRightRow.left
                anchors.rightMargin: 12
                y: 8
                height: 28
                spacing: 10

                // Compact Back/Forward pair
                Row {
                    height: 28
                    spacing: 2
                    anchors.verticalCenter: parent.verticalCenter

                    FinnIconButton {
                        iconName: "chevron-left"
                        buttonSize: 28
                        iconSize: 15
                        radius: FinnTheme.radiusSm
                        enabled: FilesCtrl.canGoBack
                        opacity: enabled ? 1.0 : 0.32
                        tooltipText: qsTranslate("FinnOS", "Back")
                        onClicked: FilesCtrl.goBack()
                    }

                    FinnIconButton {
                        iconName: "chevron-right"
                        buttonSize: 28
                        iconSize: 15
                        radius: FinnTheme.radiusSm
                        enabled: FilesCtrl.canGoForward
                        opacity: enabled ? 1.0 : 0.32
                        tooltipText: qsTranslate("FinnOS", "Forward")
                        onClicked: FilesCtrl.goForward()
                    }
                }

                Text {
                    text: FilesCtrl.currentFolderName
                    textFormat: Text.PlainText
                    color: FinnTheme.ink
                    font.family: FinnTheme.fontFamily
                    font.pixelSize: 15
                    font.weight: Font.DemiBold
                    anchors.verticalCenter: parent.verticalCenter
                    elide: Text.ElideRight
                    width: Math.max(40, navLeftRow.width - 70)
                }
            }

            // Right: View Switcher + Quiet Action Icons
            Row {
                id: toolbarRightRow
                anchors.right: parent.right
                anchors.rightMargin: (win.isDesktop || win.isTablet) ? 100 : 12
                y: 8
                height: 28
                spacing: 8

                // Grid / List segmented track
                FinnSquircle {
                    width: 58
                    height: 28
                    radius: FinnTheme.radiusSm
                    color: FinnTheme.surfaceCanvas
                    borderColor: FinnTheme.hairSoft
                    borderWidth: 0.6
                    specularRim: false

                    Row {
                        anchors.fill: parent
                        anchors.margins: 2
                        spacing: 2

                        Repeater {
                            model: [
                                { icon: "grid", isGrid: true },
                                { icon: "list", isGrid: false }
                            ]
                            delegate: FinnSquircle {
                                width: 26
                                height: 24
                                radius: 5
                                color: win.gridView === modelData.isGrid
                                    ? (FinnTheme.dark ? FinnTheme.tileOn : FinnTheme.tile)
                                    : (segMa.containsMouse ? FinnTheme.surfaceHover : "transparent")
                                borderColor: win.gridView === modelData.isGrid ? FinnTheme.hairSoft : "transparent"
                                borderWidth: win.gridView === modelData.isGrid ? 0.5 : 0
                                specularRim: false

                                FinnIcon {
                                    anchors.centerIn: parent
                                    name: modelData.icon
                                    size: 14
                                    tint: win.gridView === modelData.isGrid ? FinnTheme.ink : FinnTheme.mute
                                }

                                MouseArea {
                                    id: segMa
                                    anchors.fill: parent
                                    hoverEnabled: true
                                    cursorShape: Qt.PointingHandCursor
                                    onClicked: win.gridView = modelData.isGrid
                                }
                            }
                        }
                    }
                }

                Row {
                    spacing: 2
                    anchors.verticalCenter: parent.verticalCenter

                    FinnIconButton {
                        iconName: "folder-plus"
                        buttonSize: 28
                        iconSize: 15
                        radius: FinnTheme.radiusSm
                        tooltipText: qsTranslate("FinnOS", "New Folder")
                        onClicked: {
                            win.inlinePromptMode = "mkdir"
                            win.inlinePromptText = ""
                            promptField.forceActiveFocus()
                        }
                    }

                    FinnIconButton {
                        iconName: "sliders"
                        buttonSize: 28
                        iconSize: 15
                        radius: FinnTheme.radiusSm
                        tooltipText: qsTranslate("FinnOS", "Sort: %1").arg(FilesCtrl.sortBy)
                        onClicked: {
                            FilesCtrl.sortBy = (FilesCtrl.sortBy === "name") ? "date"
                                             : (FilesCtrl.sortBy === "date") ? "size" : "name"
                            win.showToast(qsTranslate("FinnOS", "Sorted by %1").arg(FilesCtrl.sortBy), "info")
                        }
                    }

                    FinnIconButton {
                        iconName: "eye"
                        buttonSize: 28
                        iconSize: 15
                        radius: FinnTheme.radiusSm
                        iconColor: FilesCtrl.showHidden ? FinnTheme.accent : FinnTheme.dim
                        tooltipText: qsTranslate("FinnOS", "Show Hidden")
                        onClicked: FilesCtrl.showHidden = !FilesCtrl.showHidden
                    }

                    FinnIconButton {
                        iconName: "info"
                        buttonSize: 28
                        iconSize: 15
                        radius: FinnTheme.radiusSm
                        iconColor: win.showInspector ? FinnTheme.accent : FinnTheme.dim
                        tooltipText: qsTranslate("FinnOS", "Inspector")
                        onClicked: win.showInspector = !win.showInspector
                    }

                    FinnIconButton {
                        visible: toolbar.width >= 460
                        iconName: "terminal-square"
                        buttonSize: 28
                        iconSize: 15
                        radius: FinnTheme.radiusSm
                        iconColor: FinnTheme.dim
                        tooltipText: qsTranslate("FinnOS", "Terminal")
                        onClicked: FilesCtrl.openInTerminal()
                    }
                }
            }

            FinnDivider {
                anchors.left: parent.left
                anchors.right: parent.right
                anchors.bottom: parent.bottom
            }
        }

        // ---- Inline New Folder / Rename Bar ----
        Item {
            visible: win.inlinePromptMode.length > 0
            width: parent.width
            height: visible ? 40 : 0

            Rectangle {
                anchors.fill: parent
                color: FinnTheme.surfaceCanvas
            }

            Row {
                anchors.fill: parent
                anchors.leftMargin: 16
                anchors.rightMargin: 12
                spacing: 10

                Text {
                    text: win.inlinePromptMode === "mkdir" ? qsTranslate("FinnOS", "New folder") : qsTranslate("FinnOS", "Rename")
                    color: FinnTheme.mute
                    font.family: FinnTheme.fontFamily
                    font.pixelSize: 12
                    font.weight: Font.Medium
                    anchors.verticalCenter: parent.verticalCenter
                }

                FinnSquircle {
                    width: Math.max(120, parent.width - 224)
                    height: 26
                    anchors.verticalCenter: parent.verticalCenter
                    radius: FinnTheme.radiusSm
                    color: FinnTheme.surfaceInput
                    borderColor: promptField.activeFocus ? FinnTheme.accent : FinnTheme.hair
                    borderWidth: promptField.activeFocus ? 1 : 0.6
                    specularRim: false

                    TextInput {
                        id: promptField
                        anchors.fill: parent
                        anchors.leftMargin: 8
                        anchors.rightMargin: 8
                        verticalAlignment: TextInput.AlignVCenter
                        color: FinnTheme.ink
                        selectionColor: FinnTheme.accent
                        selectedTextColor: FinnTheme.fill
                        selectByMouse: true
                        clip: true
                        font.family: FinnTheme.fontFamily
                        font.pixelSize: 12
                        text: win.inlinePromptText
                        onTextChanged: win.inlinePromptText = text
                        onAccepted: {
                            if (win.inlinePromptMode === "mkdir") FilesCtrl.createFolder(text)
                            else FilesCtrl.renameSelected(text)
                            win.inlinePromptMode = ""
                        }

                        MouseArea {
                            anchors.fill: parent
                            acceptedButtons: Qt.RightButton
                            onPressed: function(mouse) {
                                mouse.accepted = true
                                promptField.forceActiveFocus()
                                win.showContextMenuFor(this, mouse.x, mouse.y,
                                    win.textContextMenuItems(promptField), function(act) {
                                        win.handleTextContextAction(act, promptField)
                                    })
                            }
                        }
                    }
                }

                FinnButton {
                    text: win.inlinePromptMode === "mkdir" ? qsTranslate("FinnOS", "Create") : qsTranslate("FinnOS", "Rename")
                    variant: "primary"
                    implicitHeight: 26
                    anchors.verticalCenter: parent.verticalCenter
                    onClicked: {
                        if (win.inlinePromptMode === "mkdir") FilesCtrl.createFolder(win.inlinePromptText)
                        else FilesCtrl.renameSelected(win.inlinePromptText)
                        win.inlinePromptMode = ""
                    }
                }

                FinnButton {
                    text: qsTranslate("FinnOS", "Cancel")
                    variant: "ghost"
                    implicitHeight: 26
                    anchors.verticalCenter: parent.verticalCenter
                    onClicked: win.inlinePromptMode = ""
                }
            }

            FinnDivider {
                anchors.left: parent.left
                anchors.right: parent.right
                anchors.bottom: parent.bottom
            }
        }

        // ---- Main Spacious File Canvas + Collapsible Inspector Drawer ----
        Row {
            id: bodyRow
            readonly property bool inspectorVisible: !win.isMobile && win.showInspector && width >= 540
            width: parent.width
            height: parent.height - toolbar.height - (win.inlinePromptMode.length > 0 ? 40 : 0) - pathBar.height
            spacing: 0

            Item {
                id: fileCanvas
                width: bodyRow.inspectorVisible ? parent.width - 244 : parent.width
                height: parent.height

                // Empty canvas right-click & click-to-deselect handler
                MouseArea {
                    anchors.fill: parent
                    acceptedButtons: Qt.LeftButton | Qt.RightButton
                    onPressed: function(mouse) {
                        if (mouse.button === Qt.RightButton) {
                            mouse.accepted = true
                            win.openCanvasContextMenu(fileCanvas, mouse.x, mouse.y)
                        } else {
                            FilesCtrl.selectedIndex = -1
                        }
                    }
                }

                // Spacious Grid View with Filled Hugeicons Folders (empty vs non-empty + custom color & emblem)
                GridView {
                    id: fileGrid
                    visible: win.gridView && FilesCtrl.itemCount > 0
                    anchors.fill: parent
                    anchors.leftMargin: 16
                    anchors.rightMargin: 16
                    anchors.topMargin: 12
                    anchors.bottomMargin: 10
                    cellWidth: 112
                    cellHeight: 108
                    model: FilesCtrl
                    interactive: !win.isDesktop
                    boundsBehavior: Flickable.StopAtBounds
                    clip: true

                    WheelHandler {
                        onWheel: function(event) {
                            var delta = event.pixelDelta.y !== 0 ? event.pixelDelta.y : (event.angleDelta.y / 120) * 56
                            var maxY = Math.max(0, fileGrid.contentHeight - fileGrid.height)
                            fileGrid.contentY = Math.max(0, Math.min(maxY, fileGrid.contentY - delta))
                        }
                    }

                    delegate: Item {
                        id: gridDelegate
                        width: GridView.view.cellWidth - 6
                        height: GridView.view.cellHeight - 6
                        readonly property bool isSel: FilesCtrl.selectedIndex === index
                        readonly property string itemPath: path
                        readonly property bool itemIsDir: isDir
                        readonly property bool isDropTarget: win.isDraggingItem && isDir && win.dropTargetPath === path
                        opacity: (win.isDraggingItem && win.dragSourcePath === path) ? 0.45 : 1.0

                        Column {
                            anchors.centerIn: parent
                            width: parent.width - 4
                            spacing: 5

                            Item {
                                width: 66
                                height: 60
                                anchors.horizontalCenter: parent.horizontalCenter

                                // Subtle selection/hover/drop-target backdrop behind icon
                                Rectangle {
                                    anchors.centerIn: parent
                                    width: 64
                                    height: 56
                                    radius: 8
                                    color: isDropTarget
                                        ? FinnTheme.withAlpha(FinnTheme.accent, 0.24)
                                        : (isSel
                                            ? FinnTheme.withAlpha(FinnTheme.accent, 0.12)
                                            : (gMa.containsMouse ? FinnTheme.surfaceHover : "transparent"))
                                    border.width: isDropTarget ? 1.5 : 0
                                    border.color: FinnTheme.accent
                                }

                                // Actual Hugeicons Filled Folder (no outline, no box!)
                                Item {
                                    visible: isDir
                                    anchors.centerIn: parent
                                    width: 58
                                    height: 58

                                    FinnIcon {
                                        anchors.centerIn: parent
                                        name: hasItems ? "folder-filled-items" : "folder-filled"
                                        size: 56
                                        tint: folderColor && folderColor.length > 0 ? folderColor : FinnTheme.accent
                                    }

                                    // Optional Hugeicons emblem inside the folder body
                                    FinnIcon {
                                        visible: folderEmblem && folderEmblem.length > 0
                                        anchors.horizontalCenter: parent.horizontalCenter
                                        anchors.verticalCenter: parent.verticalCenter
                                        anchors.verticalCenterOffset: 5
                                        name: folderEmblem || ""
                                        size: 18
                                        tint: "#FFFFFF"
                                        opacity: 0.88
                                    }
                                }

                                // File Document Sheet (Hugeicons glyph)
                                FinnSquircle {
                                    visible: !isDir
                                    anchors.centerIn: parent
                                    width: 44
                                    height: 50
                                    radius: 6
                                    color: FinnTheme.dark ? "#1B202C" : "#FAFAFC"
                                    borderColor: FinnTheme.dark ? FinnTheme.withAlpha("#FFFFFF", 0.10) : "#14000000"
                                    borderWidth: 0.5
                                    specularRim: false

                                    Column {
                                        anchors.centerIn: parent
                                        spacing: 3

                                        FinnIcon {
                                            anchors.horizontalCenter: parent.horizontalCenter
                                            name: iconName
                                            size: 20
                                            tint: FinnTheme.dim
                                        }

                                        Text {
                                            visible: extension.length > 0 && extension.length <= 5
                                            anchors.horizontalCenter: parent.horizontalCenter
                                            text: extension
                                            color: FinnTheme.mute
                                            font.family: FinnTheme.fontFamily
                                            font.pixelSize: 8
                                            font.weight: Font.Medium
                                        }
                                    }
                                }
                            }

                            // Filename with selection pill (12px Regular matching Settings)
                            Rectangle {
                                anchors.horizontalCenter: parent.horizontalCenter
                                width: Math.min(parent.width, nameTxt.implicitWidth + 12)
                                height: nameTxt.implicitHeight + 4
                                radius: 5
                                color: isSel ? FinnTheme.accent : "transparent"

                                Text {
                                    id: nameTxt
                                    anchors.centerIn: parent
                                    width: Math.min(implicitWidth, parent.parent.width - 10)
                                    horizontalAlignment: Text.AlignHCenter
                                    text: name
                                    textFormat: Text.PlainText
                                    color: isSel ? FinnTheme.on : FinnTheme.ink
                                    font.family: FinnTheme.fontFamily
                                    font.pixelSize: 12
                                    font.weight: isSel ? Font.Medium : Font.Normal
                                    wrapMode: Text.WrapAtWordBoundaryOrAnywhere
                                    maximumLineCount: 2
                                    elide: Text.ElideMiddle
                                }
                            }
                        }

                        MouseArea {
                            id: gMa
                            anchors.fill: parent
                            hoverEnabled: true
                            acceptedButtons: Qt.LeftButton | Qt.RightButton
                            cursorShape: win.isDraggingItem ? Qt.ClosedHandCursor : Qt.PointingHandCursor
                            property real pressX: 0
                            property real pressY: 0
                            property bool dragStarted: false

                            onPressed: function(mouse) {
                                FilesCtrl.selectedIndex = index
                                if (mouse.button === Qt.RightButton) {
                                    mouse.accepted = true
                                    win.openItemContextMenu(index, isDir, name, gMa, mouse.x, mouse.y)
                                    return
                                }
                                pressX = mouse.x
                                pressY = mouse.y
                                dragStarted = false
                            }

                            onPositionChanged: function(mouse) {
                                if (!(mouse.buttons & Qt.LeftButton)) return
                                if (!dragStarted && (Math.abs(mouse.x - pressX) >= 8 || Math.abs(mouse.y - pressY) >= 8)) {
                                    dragStarted = true
                                    win.isDraggingItem = true
                                    win.dragSourcePath = path
                                    win.dragSourceName = name
                                    win.dragSourceIsDir = isDir
                                    win.dragSourceIcon = isDir ? "folder-filled" : iconName
                                }
                                if (dragStarted) {
                                    var pt = mapToItem(fileCanvas, mouse.x, mouse.y)
                                    win.dragPosX = pt.x
                                    win.dragPosY = pt.y
                                    win.updateDropTarget(pt.x, pt.y)
                                }
                            }

                            onReleased: function(mouse) {
                                if (mouse.button !== Qt.LeftButton) return
                                if (dragStarted) {
                                    dragStarted = false
                                    win.finishItemDrag()
                                }
                            }

                            onCanceled: {
                                if (dragStarted) {
                                    dragStarted = false
                                    win.finishItemDrag()
                                }
                            }

                            onDoubleClicked: function(mouse) {
                                if (mouse.button === Qt.LeftButton) {
                                    FilesCtrl.activateIndex(index)
                                }
                            }
                        }
                    }
                }

                // Clean Borderless List View with clickable sort columns
                Column {
                    id: fileListCol
                    visible: !win.gridView && FilesCtrl.itemCount > 0
                    anchors.fill: parent
                    anchors.leftMargin: 12
                    anchors.rightMargin: 12
                    spacing: 0
                    readonly property bool showModifiedCol: width >= 440

                    Item {
                        width: parent.width
                        height: 30

                        Row {
                            anchors.fill: parent
                            anchors.leftMargin: 10
                            anchors.rightMargin: 10
                            spacing: 10

                            Text {
                                text: FilesCtrl.sortBy === "name" ? qsTranslate("FinnOS", "Name") + " ▾" : qsTranslate("FinnOS", "Name")
                                color: FilesCtrl.sortBy === "name" ? FinnTheme.ink : FinnTheme.mute
                                font.family: FinnTheme.fontFamily
                                font.pixelSize: 11
                                font.weight: Font.Medium
                                width: Math.max(80, parent.width - (fileListCol.showModifiedCol ? 206 : 76))
                                anchors.verticalCenter: parent.verticalCenter

                                MouseArea {
                                    anchors.fill: parent
                                    cursorShape: Qt.PointingHandCursor
                                    onClicked: FilesCtrl.sortBy = "name"
                                }
                            }
                            Text {
                                visible: fileListCol.showModifiedCol
                                text: FilesCtrl.sortBy === "date" ? qsTranslate("FinnOS", "Modified") + " ▾" : qsTranslate("FinnOS", "Modified")
                                color: FilesCtrl.sortBy === "date" ? FinnTheme.ink : FinnTheme.mute
                                font.family: FinnTheme.fontFamily
                                font.pixelSize: 11
                                font.weight: Font.Medium
                                width: 120
                                horizontalAlignment: Text.AlignRight
                                anchors.verticalCenter: parent.verticalCenter

                                MouseArea {
                                    anchors.fill: parent
                                    cursorShape: Qt.PointingHandCursor
                                    onClicked: FilesCtrl.sortBy = "date"
                                }
                            }
                            Text {
                                text: FilesCtrl.sortBy === "size" ? qsTranslate("FinnOS", "Size") + " ▾" : qsTranslate("FinnOS", "Size")
                                color: FilesCtrl.sortBy === "size" ? FinnTheme.ink : FinnTheme.mute
                                font.family: FinnTheme.fontFamily
                                font.pixelSize: 11
                                font.weight: Font.Medium
                                width: 66
                                horizontalAlignment: Text.AlignRight
                                anchors.verticalCenter: parent.verticalCenter

                                MouseArea {
                                    anchors.fill: parent
                                    cursorShape: Qt.PointingHandCursor
                                    onClicked: FilesCtrl.sortBy = "size"
                                }
                            }
                        }

                        FinnDivider {
                            anchors.left: parent.left
                            anchors.right: parent.right
                            anchors.bottom: parent.bottom
                        }
                    }

                    ListView {
                        id: fileList
                        width: parent.width
                        height: parent.height - 30
                        model: FilesCtrl
                        interactive: !win.isDesktop
                        boundsBehavior: Flickable.StopAtBounds
                        clip: true
                        topMargin: 4
                        bottomMargin: 4
                        spacing: 1

                        WheelHandler {
                            onWheel: function(event) {
                                var delta = event.pixelDelta.y !== 0 ? event.pixelDelta.y : (event.angleDelta.y / 120) * 56
                                var maxY = Math.max(0, fileList.contentHeight - fileList.height)
                                fileList.contentY = Math.max(0, Math.min(maxY, fileList.contentY - delta))
                            }
                        }

                        delegate: Item {
                            width: ListView.view.width
                            height: 32
                            readonly property bool isSel: FilesCtrl.selectedIndex === index
                            readonly property string itemPath: path
                            readonly property bool itemIsDir: isDir
                            readonly property bool isDropTarget: win.isDraggingItem && isDir && win.dropTargetPath === path
                            opacity: (win.isDraggingItem && win.dragSourcePath === path) ? 0.45 : 1.0

                            Rectangle {
                                anchors.fill: parent
                                radius: FinnTheme.radiusSm
                                color: isDropTarget
                                    ? FinnTheme.withAlpha(FinnTheme.accent, 0.24)
                                    : (isSel ? FinnTheme.accent
                                             : (rowMa.containsMouse ? FinnTheme.surfaceHover : "transparent"))
                                border.width: isDropTarget ? 1.5 : 0
                                border.color: FinnTheme.accent
                            }

                            Row {
                                anchors.fill: parent
                                anchors.leftMargin: 10
                                anchors.rightMargin: 10
                                spacing: 10

                                FinnIcon {
                                    name: isDir ? (hasItems ? "folder-filled-items" : "folder-filled") : iconName
                                    size: 17
                                    tint: isSel ? FinnTheme.on : (isDir ? (folderColor || FinnTheme.accent) : FinnTheme.dim)
                                    anchors.verticalCenter: parent.verticalCenter
                                }

                                Text {
                                    text: name
                                    textFormat: Text.PlainText
                                    color: isSel ? FinnTheme.on : FinnTheme.ink
                                    font.family: FinnTheme.fontFamily
                                    font.pixelSize: 13
                                    font.weight: Font.Normal
                                    elide: Text.ElideRight
                                    width: Math.max(80, parent.width - (fileListCol.showModifiedCol ? 233 : 103))
                                    anchors.verticalCenter: parent.verticalCenter
                                }

                                Text {
                                    visible: fileListCol.showModifiedCol
                                    text: modifiedText
                                    color: isSel ? FinnTheme.withAlpha(FinnTheme.on, 0.82) : FinnTheme.mute
                                    font.family: FinnTheme.fontFamily
                                    font.pixelSize: 12
                                    width: 120
                                    horizontalAlignment: Text.AlignRight
                                    anchors.verticalCenter: parent.verticalCenter
                                }

                                Text {
                                    text: sizeText
                                    color: isSel ? FinnTheme.withAlpha(FinnTheme.on, 0.82) : FinnTheme.mute
                                    font.family: FinnTheme.fontMono
                                    font.pixelSize: 11
                                    width: 66
                                    horizontalAlignment: Text.AlignRight
                                    anchors.verticalCenter: parent.verticalCenter
                                }
                            }

                            MouseArea {
                                id: rowMa
                                anchors.fill: parent
                                hoverEnabled: true
                                acceptedButtons: Qt.LeftButton | Qt.RightButton
                                cursorShape: win.isDraggingItem ? Qt.ClosedHandCursor : Qt.PointingHandCursor
                                property real pressX: 0
                                property real pressY: 0
                                property bool dragStarted: false

                                onPressed: function(mouse) {
                                    FilesCtrl.selectedIndex = index
                                    if (mouse.button === Qt.RightButton) {
                                        mouse.accepted = true
                                        win.openItemContextMenu(index, isDir, name, rowMa, mouse.x, mouse.y)
                                        return
                                    }
                                    pressX = mouse.x
                                    pressY = mouse.y
                                    dragStarted = false
                                }

                                onPositionChanged: function(mouse) {
                                    if (!(mouse.buttons & Qt.LeftButton)) return
                                    if (!dragStarted && (Math.abs(mouse.x - pressX) >= 8 || Math.abs(mouse.y - pressY) >= 8)) {
                                        dragStarted = true
                                        win.isDraggingItem = true
                                        win.dragSourcePath = path
                                        win.dragSourceName = name
                                        win.dragSourceIsDir = isDir
                                        win.dragSourceIcon = isDir ? "folder-filled" : iconName
                                    }
                                    if (dragStarted) {
                                        var pt = mapToItem(fileCanvas, mouse.x, mouse.y)
                                        win.dragPosX = pt.x
                                        win.dragPosY = pt.y
                                        win.updateDropTarget(pt.x, pt.y)
                                    }
                                }

                                onReleased: function(mouse) {
                                    if (mouse.button !== Qt.LeftButton) return
                                    if (dragStarted) {
                                        dragStarted = false
                                        win.finishItemDrag()
                                    }
                                }

                                onCanceled: {
                                    if (dragStarted) {
                                        dragStarted = false
                                        win.finishItemDrag()
                                    }
                                }

                                onDoubleClicked: function(mouse) {
                                    if (mouse.button === Qt.LeftButton) {
                                        FilesCtrl.activateIndex(index)
                                    }
                                }
                            }
                        }
                    }
                }

                // Floating drag-and-drop badge following cursor
                FinnSquircle {
                    visible: win.isDraggingItem
                    x: Math.max(8, Math.min(fileCanvas.width - width - 8, win.dragPosX + 12))
                    y: Math.max(8, Math.min(fileCanvas.height - height - 8, win.dragPosY - 14))
                    width: Math.min(220, dragBadgeRow.implicitWidth + 20)
                    height: 30
                    radius: FinnTheme.radiusMd
                    color: FinnTheme.tile
                    borderColor: win.dropTargetPath.length > 0 ? FinnTheme.accent : FinnTheme.hair
                    borderWidth: win.dropTargetPath.length > 0 ? 1.2 : 0.7
                    shadow: true
                    shadowAlpha: 28
                    z: 40

                    Row {
                        id: dragBadgeRow
                        anchors.centerIn: parent
                        spacing: 6

                        FinnIcon {
                            name: win.dragSourceIcon
                            size: 15
                            tint: win.dragSourceIsDir ? FinnTheme.accent : FinnTheme.dim
                            anchors.verticalCenter: parent.verticalCenter
                        }

                        Text {
                            text: win.dragSourceName
                            color: FinnTheme.ink
                            font.family: FinnTheme.fontFamily
                            font.pixelSize: 12
                            elide: Text.ElideMiddle
                            width: Math.min(170, implicitWidth)
                            anchors.verticalCenter: parent.verticalCenter
                        }
                    }
                }

                FinnEmptyState {
                    visible: FilesCtrl.itemCount === 0
                    anchors.fill: parent
                    iconName: FilesCtrl.filterText.length > 0 ? "search-01" : "folder"
                    headline: FilesCtrl.filterText.length > 0
                        ? qsTranslate("FinnOS", "No matches")
                        : qsTranslate("FinnOS", "Empty folder")
                    description: FilesCtrl.filterText.length > 0
                        ? qsTranslate("FinnOS", "No items match “%1”").arg(FilesCtrl.filterText)
                        : ""
                }
            }

            // ---- Collapsible Inspector Drawer ----
            Item {
                visible: bodyRow.inspectorVisible
                width: visible ? 244 : 0
                height: parent.height

                Rectangle {
                    anchors.fill: parent
                    color: FinnTheme.surfaceCanvas
                }

                FinnDivider {
                    vertical: true
                    anchors.top: parent.top
                    anchors.bottom: parent.bottom
                    anchors.left: parent.left
                }

                Item {
                    id: inspectorHeader
                    anchors.top: parent.top
                    anchors.left: parent.left
                    anchors.right: parent.right
                    height: 36

                    Text {
                        anchors.left: parent.left
                        anchors.leftMargin: 16
                        anchors.verticalCenter: parent.verticalCenter
                        text: qsTranslate("FinnOS", "Info")
                        color: FinnTheme.mute
                        font.family: FinnTheme.fontFamily
                        font.pixelSize: 11
                        font.weight: Font.DemiBold
                    }

                    FinnIconButton {
                        anchors.right: parent.right
                        anchors.rightMargin: 8
                        anchors.verticalCenter: parent.verticalCenter
                        iconName: "x"
                        buttonSize: 24
                        iconSize: 13
                        radius: FinnTheme.radiusSm
                        iconColor: FinnTheme.mute
                        onClicked: win.showInspector = false
                    }
                }

                Flickable {
                    anchors.top: inspectorHeader.bottom
                    anchors.left: parent.left
                    anchors.right: parent.right
                    anchors.bottom: parent.bottom
                    anchors.leftMargin: 16
                    anchors.rightMargin: 16
                    anchors.bottomMargin: 14
                    contentWidth: width
                    contentHeight: propsCol.implicitHeight + 12
                    clip: true
                    visible: FilesCtrl.selectedIndex >= 0

                    Column {
                        id: propsCol
                        width: parent.width
                        spacing: 14

                        // Live Icon / Filled Folder Preview
                        Column {
                            width: parent.width
                            spacing: 6

                            Item {
                                width: 64
                                height: 60
                                anchors.horizontalCenter: parent.horizontalCenter

                                Item {
                                    visible: !!FilesCtrl.selectedItem.isDir
                                    anchors.centerIn: parent
                                    width: 60
                                    height: 60

                                    FinnIcon {
                                        anchors.centerIn: parent
                                        name: FilesCtrl.selectedItem.hasItems ? "folder-filled-items" : "folder-filled"
                                        size: 58
                                        tint: FilesCtrl.selectedItem.folderColor || FinnTheme.accent
                                    }

                                    FinnIcon {
                                        visible: (FilesCtrl.selectedItem.folderEmblem || "").length > 0
                                        anchors.horizontalCenter: parent.horizontalCenter
                                        anchors.verticalCenter: parent.verticalCenter
                                        anchors.verticalCenterOffset: 5
                                        name: FilesCtrl.selectedItem.folderEmblem || ""
                                        size: 18
                                        tint: "#FFFFFF"
                                        opacity: 0.90
                                    }
                                }

                                FinnSquircle {
                                    visible: !FilesCtrl.selectedItem.isDir
                                    anchors.centerIn: parent
                                    width: 48
                                    height: 54
                                    radius: 6
                                    color: FinnTheme.tile
                                    borderColor: FinnTheme.hairSoft
                                    borderWidth: 0.6
                                    specularRim: false

                                    FinnIcon {
                                        anchors.centerIn: parent
                                        name: FilesCtrl.selectedItem.iconName || "file-text"
                                        size: 24
                                        tint: FinnTheme.dim
                                    }
                                }
                            }

                            Text {
                                width: parent.width
                                horizontalAlignment: Text.AlignHCenter
                                text: FilesCtrl.selectedItem.name || ""
                                textFormat: Text.PlainText
                                color: FinnTheme.ink
                                font.family: FinnTheme.fontFamily
                                font.pixelSize: 13
                                font.weight: Font.DemiBold
                                wrapMode: Text.WrapAnywhere
                                maximumLineCount: 2
                                elide: Text.ElideMiddle
                            }

                            Text {
                                width: parent.width
                                horizontalAlignment: Text.AlignHCenter
                                text: FilesCtrl.selectedItem.isDir
                                    ? (FilesCtrl.selectedItem.hasItems ? qsTranslate("FinnOS", "Folder") : qsTranslate("FinnOS", "Empty folder"))
                                    : (FilesCtrl.selectedItem.sizeText || qsTranslate("FinnOS", "Document"))
                                color: FinnTheme.mute
                                font.family: FinnTheme.fontFamily
                                font.pixelSize: 11
                            }
                        }

                        FinnDivider { width: parent.width }

                        // Metadata
                        Column {
                            width: parent.width
                            spacing: 7

                            Row {
                                width: parent.width
                                Text { text: qsTranslate("FinnOS", "Kind"); color: FinnTheme.mute; font.family: FinnTheme.fontFamily; font.pixelSize: 11; width: 68 }
                                Text {
                                    text: FilesCtrl.selectedItem.isDir ? qsTranslate("FinnOS", "Folder") : qsTranslate("FinnOS", "Document")
                                    color: FinnTheme.ink
                                    font.family: FinnTheme.fontFamily
                                    font.pixelSize: 11
                                    width: parent.width - 68
                                    horizontalAlignment: Text.AlignRight
                                    elide: Text.ElideRight
                                }
                            }

                            Row {
                                width: parent.width
                                Text { text: qsTranslate("FinnOS", "Size"); color: FinnTheme.mute; font.family: FinnTheme.fontFamily; font.pixelSize: 11; width: 68 }
                                Text {
                                    text: FilesCtrl.selectedItem.sizeText || "—"
                                    color: FinnTheme.ink
                                    font.family: FinnTheme.fontMono
                                    font.pixelSize: 11
                                    width: parent.width - 68
                                    horizontalAlignment: Text.AlignRight
                                }
                            }

                            Row {
                                width: parent.width
                                Text { text: qsTranslate("FinnOS", "Modified"); color: FinnTheme.mute; font.family: FinnTheme.fontFamily; font.pixelSize: 11; width: 68 }
                                Text {
                                    text: FilesCtrl.selectedItem.modifiedText || "—"
                                    color: FinnTheme.ink
                                    font.family: FinnTheme.fontFamily
                                    font.pixelSize: 11
                                    width: parent.width - 68
                                    horizontalAlignment: Text.AlignRight
                                    elide: Text.ElideRight
                                }
                            }

                            Row {
                                width: parent.width
                                Text { text: qsTranslate("FinnOS", "Access"); color: FinnTheme.mute; font.family: FinnTheme.fontFamily; font.pixelSize: 11; width: 68 }
                                Text {
                                    text: FilesCtrl.selectedItem.permissions || "—"
                                    color: FinnTheme.dim
                                    font.family: FinnTheme.fontMono
                                    font.pixelSize: 11
                                    width: parent.width - 68
                                    horizontalAlignment: Text.AlignRight
                                }
                            }
                        }

                        FinnDivider { width: parent.width }

                        // Folder Appearance Customization (Color + Emblem Icon)
                        Column {
                            visible: !!FilesCtrl.selectedItem.isDir
                            width: parent.width
                            spacing: 10

                            Text {
                                text: qsTranslate("FinnOS", "Color")
                                color: FinnTheme.mute
                                font.family: FinnTheme.fontFamily
                                font.pixelSize: 11
                                font.weight: Font.Medium
                            }

                            Flow {
                                width: parent.width
                                spacing: 7

                                Repeater {
                                    model: win.folderColors
                                    delegate: Item {
                                        width: 20
                                        height: 20
                                        readonly property bool active: (FilesCtrl.selectedItem.folderColor || "#007BFF").toLowerCase() === modelData.toLowerCase()

                                        Rectangle {
                                            anchors.centerIn: parent
                                            width: active ? 20 : 16
                                            height: active ? 20 : 16
                                            radius: width / 2
                                            color: modelData
                                            border.width: active ? 2 : 0
                                            border.color: FinnTheme.ink
                                        }

                                        MouseArea {
                                            anchors.fill: parent
                                            cursorShape: Qt.PointingHandCursor
                                            onClicked: FilesCtrl.setFolderStyle(
                                                FilesCtrl.selectedItem.path,
                                                modelData,
                                                FilesCtrl.selectedItem.folderEmblem || "none"
                                            )
                                        }
                                    }
                                }
                            }

                            Text {
                                text: qsTranslate("FinnOS", "Icon")
                                color: FinnTheme.mute
                                font.family: FinnTheme.fontFamily
                                font.pixelSize: 11
                                font.weight: Font.Medium
                            }

                            Grid {
                                width: parent.width
                                columns: 5
                                columnSpacing: 6
                                rowSpacing: 6

                                Repeater {
                                    model: win.folderEmblems
                                    delegate: FinnSquircle {
                                        width: 36
                                        height: 28
                                        radius: 6
                                        readonly property string curEmblem: FilesCtrl.selectedItem.folderEmblem || ""
                                        readonly property bool active: (modelData === "none" && curEmblem.length === 0) || (curEmblem === modelData)
                                        color: active ? FinnTheme.withAlpha(FinnTheme.accent, 0.14) : FinnTheme.tile
                                        borderColor: active ? FinnTheme.accent : FinnTheme.hairSoft
                                        borderWidth: active ? 1 : 0.5
                                        specularRim: false

                                        Text {
                                            visible: modelData === "none"
                                            anchors.centerIn: parent
                                            text: "—"
                                            color: active ? FinnTheme.accent : FinnTheme.mute
                                            font.family: FinnTheme.fontFamily
                                            font.pixelSize: 12
                                        }

                                        FinnIcon {
                                            visible: modelData !== "none"
                                            anchors.centerIn: parent
                                            name: modelData === "none" ? "" : modelData
                                            size: 14
                                            tint: active ? FinnTheme.accent : FinnTheme.dim
                                        }

                                        MouseArea {
                                            anchors.fill: parent
                                            cursorShape: Qt.PointingHandCursor
                                            onClicked: FilesCtrl.setFolderStyle(
                                                FilesCtrl.selectedItem.path,
                                                FilesCtrl.selectedItem.folderColor || "#007BFF",
                                                modelData
                                            )
                                        }
                                    }
                                }
                            }

                            FinnDivider { width: parent.width }
                        }

                        FinnButton {
                            width: parent.width
                            text: qsTranslate("FinnOS", "Open")
                            variant: "primary"
                            implicitHeight: 28
                            onClicked: FilesCtrl.activateIndex(FilesCtrl.selectedIndex)
                        }

                        Grid {
                            width: parent.width
                            columns: 2
                            columnSpacing: 6
                            rowSpacing: 6
                            readonly property real bw: (width - 6) / 2

                            FinnButton { width: parent.bw; text: qsTranslate("FinnOS", "Copy"); implicitHeight: 26; onClicked: FilesCtrl.copySelected() }
                            FinnButton { width: parent.bw; text: qsTranslate("FinnOS", "Cut"); implicitHeight: 26; onClicked: FilesCtrl.cutSelected() }
                            FinnButton {
                                width: parent.bw
                                text: qsTranslate("FinnOS", "Rename")
                                implicitHeight: 26
                                onClicked: {
                                    win.inlinePromptMode = "rename"
                                    win.inlinePromptText = FilesCtrl.selectedItem.name || ""
                                    promptField.forceActiveFocus()
                                }
                            }
                            FinnButton { width: parent.bw; text: qsTranslate("FinnOS", "Delete"); variant: "danger"; implicitHeight: 26; onClicked: FilesCtrl.deleteSelected() }
                        }
                    }
                }

                FinnEmptyState {
                    visible: FilesCtrl.selectedIndex < 0
                    anchors.top: inspectorHeader.bottom
                    anchors.left: parent.left
                    anchors.right: parent.right
                    anchors.bottom: parent.bottom
                    iconName: "info"
                    headline: qsTranslate("FinnOS", "No selection")
                }
            }
        }

        // ---- Bottom Path Bar ----
        Item {
            id: pathBar
            width: parent.width
            height: 28

            FinnDivider {
                anchors.top: parent.top
                anchors.left: parent.left
                anchors.right: parent.right
            }

            Row {
                anchors.left: parent.left
                anchors.leftMargin: 12
                anchors.right: rightPathRow.left
                anchors.rightMargin: 12
                anchors.verticalCenter: parent.verticalCenter
                spacing: 4
                clip: true

                Repeater {
                    model: FilesCtrl.breadcrumbs
                    delegate: Row {
                        spacing: 4
                        anchors.verticalCenter: parent.verticalCenter

                        FinnIcon {
                            visible: index > 0 && FilesCtrl.breadcrumbs[index - 1].label !== "/"
                            name: "chevron-right"
                            size: 11
                            tint: FinnTheme.mute
                            anchors.verticalCenter: parent.verticalCenter
                        }

                        Text {
                            text: modelData.label
                            textFormat: Text.PlainText
                            color: (index === FilesCtrl.breadcrumbs.length - 1 || crumbMa.containsMouse) ? FinnTheme.ink : FinnTheme.mute
                            font.family: FinnTheme.fontFamily
                            font.pixelSize: 11
                            font.weight: index === FilesCtrl.breadcrumbs.length - 1 ? Font.Medium : Font.Normal
                            anchors.verticalCenter: parent.verticalCenter

                            MouseArea {
                                id: crumbMa
                                anchors.fill: parent
                                hoverEnabled: true
                                cursorShape: Qt.PointingHandCursor
                                onClicked: FilesCtrl.navigateTo(modelData.path)
                            }
                        }
                    }
                }
            }

            Row {
                id: rightPathRow
                anchors.right: parent.right
                anchors.rightMargin: 12
                anchors.verticalCenter: parent.verticalCenter
                spacing: 10

                Controls.ProgressBar {
                    visible: FilesCtrl.transferring
                    anchors.verticalCenter: parent.verticalCenter
                    width: 110
                    indeterminate: visible && FilesCtrl.progress < 0
                    value: Math.max(0, FilesCtrl.progress)
                    Accessible.name: qsTr("File transfer")
                }

                Text {
                    visible: FilesCtrl.hasClipboard
                    text: FilesCtrl.clipboardIsCut ? qsTranslate("FinnOS", "Move here") : qsTranslate("FinnOS", "Paste here")
                    color: FinnTheme.accent
                    font.family: FinnTheme.fontFamily
                    font.pixelSize: 11
                    font.weight: Font.Medium
                    anchors.verticalCenter: parent.verticalCenter

                    MouseArea {
                        anchors.fill: parent
                        cursorShape: Qt.PointingHandCursor
                        onClicked: FilesCtrl.pasteHere()
                    }
                }

                Text {
                    text: FilesCtrl.itemCount + (FilesCtrl.itemCount === 1 ? " item" : " items")
                    color: FinnTheme.mute
                    font.family: FinnTheme.fontFamily
                    font.pixelSize: 11
                    anchors.verticalCenter: parent.verticalCenter
                }
            }
        }
    }
}
