import QtQuick
import QtQuick.Window
import FinnUI 1.0

// Kirigami-inspired unified adaptive FinnOS Application Window.
// Automatically adapts chrome, navigation, and spacing across:
//   - Desktop: Figma split-pane (250px glass sidebar + floating 88x28 WindowOptions pill, zero 48px waste)
//   - Tablet:  Collapsible 68px NavRail + split content pane + touch-friendly controls
//   - Mobile:  Single-column master/detail stack + 56dp bottom navigation bar
//   - TV:      10-foot overscan-safe header + 1.5x typography + D-pad focus navigation
Window {
    id: root
    width: FinnLaunchWidth > 0 ? FinnLaunchWidth : 880
    height: FinnLaunchHeight > 0 ? FinnLaunchHeight : 540
    minimumWidth: (navItems.length > 0 && !isMobile && !isTv) ? 540 : 380
    minimumHeight: (navItems.length > 0 && !isMobile && !isTv) ? 400 : 280
    visible: true
    color: "transparent"
    flags: Qt.Window | Qt.FramelessWindowHint

    property string appTitle: "FinnOS App"
    property string pageTitle: ""
    property string pageIcon: ""
    property bool splitChrome: true
    property bool showSidebarSectionDividers: false
    property var navItems: [] // [{ id, label, icon, badgeColor, section }]
    property string activeNavId: navItems.length > 0 ? navItems[0].id : ""
    property bool showSidebarSearch: true
    property string sidebarSearchText: ""
    property bool mobileDetailOpen: false
    property bool fullBleedContent: false
    property real customSidebarWidth: 0
    property real sidebarWidthOverride: 0
    property color accentColor: FinnTheme.accent
    property color windowContentColor: FinnTheme.withAlpha(FinnTheme.dark ? FinnTheme.bone : "#FFFFFF",
        isEdgeToEdge ? 1 : (FinnTheme.dark ? 0.86 : 0.90))
    property color windowSidebarTint: FinnTheme.dark
        ? FinnTheme.withAlpha(FinnTheme.tile, 0.64)
        : FinnTheme.withAlpha(FinnTheme.surfaceCanvas, 0.74)

    default property alias pageContent: contentArea.data
    property alias headerActions: headerActionRow.data

    signal navSelected(string id)

    readonly property string formFactor: (FinnTheme.formFactorSetting === "tablet" || FinnTheme.formFactorSetting === "mobile" || FinnTheme.formFactorSetting === "tv")
        ? FinnTheme.formFactorSetting
        : "desktop"
    readonly property var ffMetrics: FinnTheme.formFactorMetrics(formFactor, width, height)
    readonly property bool isDesktop: formFactor === "desktop"
    readonly property bool isTablet: formFactor === "tablet"
    readonly property bool isMobile: formFactor === "mobile"
    readonly property bool isTv: formFactor === "tv"
    // Live UI scale relative to the process's launch QT_SCALE_FACTOR so running
    // FinnUI windows rescale smoothly on the fly without relaunching or double-scaling.
    readonly property real targetLiveScale: Math.max(0.5, Math.min(3.0, FinnTheme.scale / Math.max(0.5, FinnTheme.launchScale)))
    property real liveScale: targetLiveScale
    Behavior on liveScale {
        enabled: !FinnTheme.reducedMotion
        NumberAnimation { duration: 240; easing.type: Easing.OutQuint }
    }
    readonly property real logicalWidth: Math.max(1, root.width / Math.max(0.5, root.liveScale))
    readonly property real logicalHeight: Math.max(1, root.height / Math.max(0.5, root.liveScale))
    readonly property bool isEdgeToEdge: isMobile || isTv || root.visibility === Window.Maximized || root.visibility === Window.FullScreen
    readonly property bool compactSidebar: !isMobile && !isTv && (root.logicalWidth < 700 || (isTablet && root.logicalWidth < 840))

    function showToast(msg, sev) {
        toast.showToast(msg, sev || "info", 2800)
    }

    property var _contextMenuCallback: null
    property point lastContextPoint: Qt.point(width / 2, 80)
    property var activeWritingInput: null
    property string activeWritingText: ""
    property bool activeWritingEditable: true
    property bool activeWritingFromSelection: false

    function showContextMenu(x, y, items, callback) {
        // Snapshot the window before the menu and bubble cover it, so the
        // writing/reading bubble can blur the real content behind it.
        if (typeof FinnAssistant !== "undefined" && FinnAssistant.captureBackdrop)
            FinnAssistant.captureBackdrop(root)
        lastContextPoint = Qt.point(x, y)
        _contextMenuCallback = callback || null
        contextMenu.openAt(x, y, items)
    }

    function showContextMenuFor(sourceItem, localX, localY, items, callback) {
        var pt = sourceItem ? sourceItem.mapToItem(contextMenu, localX, localY) : Qt.point(localX, localY)
        showContextMenu(pt.x, pt.y, items, callback)
    }

    function closeContextMenu() {
        contextMenu.close()
    }

    // FinnIntelligence writing tools. Right-click on selected text opens one
    // compact glass bubble (FinnIntelligenceBubble) in the Apple rhythm:
    // editable text gets Proofread/Rewrite/tones/formats/Translate/Ask and can
    // Replace inline; read-only text gets Ask and Summarize directly in the
    // menu and opens the bubble in its read-only layout.
    function assistantAvailable() {
        return typeof FinnAssistant !== "undefined" && FinnAssistant.available()
    }

    function assistantTextSelected(targetInput) {
        if (!targetInput || targetInput.selectedText === undefined || targetInput.selectedText === null) return ""
        return String(targetInput.selectedText)
    }

    function assistantWritingEntry(text) {
        if (!assistantAvailable()) return []
        if (String(text || "").trim().length === 0) return []
        return [
            { id: "assistant_open", label: qsTranslate("FinnOS", "FinnIntelligence"), icon: "deepsystem", intelligence: true },
            { separator: true }
        ]
    }

    // Read-only text opens the Reading Bubble: summarize first, then follow-up
    // questions. Same highlighted entry as editable text.
    function assistantReadOnlyMenuItems(text) {
        if (!assistantAvailable()) return []
        if (String(text || "").trim().length === 0) return []
        return [
            { id: "assistant_read", label: qsTranslate("FinnOS", "FinnIntelligence"), icon: "deepsystem", intelligence: true },
            { separator: true }
        ]
    }

    // Legacy alias: read-only hosts still get only Ask and Summarize.
    function assistantTextMenuItems(text) {
        return assistantReadOnlyMenuItems(text)
    }

    function copyPlainText(text) {
        clipboardProxy.text = String(text || "")
        clipboardProxy.selectAll()
        clipboardProxy.copy()
        clipboardProxy.deselect()
    }

    function openAssistantBubble(mode, text, editableFlag, targetInput, fromSelection) {
        var body = String(text || "")
        if (body.trim().length === 0) {
            showToast(qsTranslate("FinnOS", "Nothing to write"), "info")
            return
        }
        if (!assistantAvailable()) {
            showToast(qsTranslate("FinnOS", "FinnIntelligence unavailable"), "error")
            return
        }
        activeWritingInput = targetInput || null
        activeWritingText = body
        activeWritingEditable = editableFlag !== false
        activeWritingFromSelection = fromSelection === true
        writingBubble.openAt(lastContextPoint.x, lastContextPoint.y, body, activeWritingEditable, mode || "tools")
    }

    // Notes toolbar strip: run one action on the whole note right away.
    function openAssistantAction(actionId, label, text, editableFlag) {
        var body = String(text || "")
        if (body.trim().length === 0) {
            showToast(qsTranslate("FinnOS", "Nothing to write"), "info")
            return
        }
        if (!assistantAvailable()) {
            showToast(qsTranslate("FinnOS", "FinnIntelligence unavailable"), "error")
            return
        }
        if (typeof FinnAssistant !== "undefined" && FinnAssistant.captureBackdrop)
            FinnAssistant.captureBackdrop(root)
        activeWritingInput = null
        activeWritingText = body
        activeWritingEditable = editableFlag !== false
        activeWritingFromSelection = false
        writingBubble.openActionAt(actionId, label, Math.round(root.width * 0.5), 96, body, activeWritingEditable)
    }

    function openAssistantTools(targetInput, text, editableFlag) {
        openAssistantBubble("tools", text, editableFlag !== false, targetInput, false)
    }

    function handleAssistantTextAction(act, selectionText, targetInput, editableFlag, fromSelection) {
        if (typeof act !== "string" || act.indexOf("assistant_") !== 0) return false
        var text = String(selectionText || "")
        if (text.trim().length === 0) return true
        if (act === "assistant_open" || act === "assistant_read") {
            if (editableFlag === true)
                openAssistantBubble("tools", text, true, targetInput, fromSelection)
            else
                openAssistantBubble("read", text, false, targetInput, false)
            return true
        }
        // Legacy ids (ask/summarize) and follow-up entry both open the Reading
        // Bubble, which summarizes first.
        if (act === "assistant_ask" || act === "assistant_summarize") {
            openAssistantBubble("read", text, false, targetInput, false)
            return true
        }
        return false
    }

    function handleReadOnlyAssistantAction(act, text) {
        if (act !== "assistant_read" && act !== "assistant_ask"
                && act !== "assistant_summarize" && act !== "assistant_open") return false
        return handleAssistantTextAction(act, text, null, false, false)
    }

    function textContextMenuItems(targetInput, selectionText, allowAssistant, overrideText) {
        var selected = (selectionText !== undefined && selectionText !== null)
            ? String(selectionText) : assistantTextSelected(targetInput)
        var full = (targetInput && targetInput.text !== undefined && targetInput.text !== null)
            ? String(targetInput.text) : ""
        var text = (overrideText !== undefined && overrideText !== null)
            ? String(overrideText) : (selected.length > 0 ? selected : full)
        var sensitive = targetInput && targetInput.echoMode !== undefined && targetInput.echoMode !== TextInput.Normal
        var editable = !targetInput || targetInput.readOnly !== true
        var hasSel = selected.length > 0
        var items = []
        if (allowAssistant !== false && !sensitive) {
            items = editable ? assistantWritingEntry(text) : assistantReadOnlyMenuItems(text)
        }
        if (targetInput) {
            items.push({ id: "cut", label: qsTranslate("FinnOS", "Cut"), shortcut: "Ctrl+X", enabled: hasSel && !targetInput.readOnly })
            items.push({ id: "copy", label: qsTranslate("FinnOS", "Copy"), shortcut: "Ctrl+C", enabled: hasSel })
            items.push({ id: "paste", label: qsTranslate("FinnOS", "Paste"), shortcut: "Ctrl+V", enabled: targetInput.canPaste && !targetInput.readOnly })
            items.push({ separator: true })
            items.push({ id: "select_all", label: qsTranslate("FinnOS", "Select All"), shortcut: "Ctrl+A", enabled: full.length > 0 })
        }
        return items
    }

    function handleTextContextAction(act, targetInput, selectionText, overrideText) {
        var selected = (selectionText !== undefined && selectionText !== null)
            ? String(selectionText) : assistantTextSelected(targetInput)
        var full = (targetInput && targetInput.text !== undefined && targetInput.text !== null)
            ? String(targetInput.text) : ""
        var text = (overrideText !== undefined && overrideText !== null)
            ? String(overrideText) : (selected.length > 0 ? selected : full)
        var editable = !targetInput || targetInput.readOnly !== true
        if (handleAssistantTextAction(act, text, targetInput, editable, selected.length > 0)) return true
        if (!targetInput) return false
        if (act === "cut") targetInput.cut()
        else if (act === "copy") targetInput.copy()
        else if (act === "paste") targetInput.paste()
        else if (act === "select_all") targetInput.selectAll()
        else return false
        return true
    }

    // Replace inline only when the source selection is still unchanged.
    // Everything else copies the full result and says so honestly.
    function applyAssistantResult(resultText) {
        var out = String(resultText || "")
        var input = activeWritingInput
        if (input && activeWritingEditable) {
            var liveSel = (input.selectedText !== undefined && input.selectedText !== null)
                ? String(input.selectedText) : ""
            if (activeWritingFromSelection && liveSel.length > 0 && liveSel === activeWritingText) {
                var start = input.selectionStart
                var end = input.selectionEnd
                input.remove(start, end)
                input.insert(start, out)
                input.selectionStart = start
                input.selectionEnd = start + out.length
                return
            }
            if (!activeWritingFromSelection && String(input.text) === activeWritingText) {
                input.text = out
                return
            }
        }
        copyPlainText(out)
        showToast(qsTranslate("FinnOS", "Selection changed — copied the result instead."), "info")
    }

    function selectNav(id) {
        if (activeNavId !== id && !FinnTheme.reducedMotion)
            pageEntrance.restart()
        activeNavId = id
        if (isMobile) mobileDetailOpen = true
        navSelected(id)
    }

    // All 4 corners strictly rounded (r=12); finn-comp provides real-time behind-window Liquid Glass
    FinnSquircle {
        id: frameBg
        anchors.fill: parent
        radius: root.isEdgeToEdge ? 0 : FinnTheme.radiusLg
        color: root.windowContentColor
        borderColor: root.isEdgeToEdge
            ? "transparent"
            : (FinnTheme.dark ? FinnTheme.withAlpha("#FFFFFF", 0.10) : FinnTheme.withAlpha("#0F141A", 0.09))
        borderWidth: root.isEdgeToEdge ? 0 : 0.75
        specularRim: false
        shadow: false
        sidebarWidth: (sidebarPane.visible ? sidebarPane.width : root.customSidebarWidth) * root.liveScale
        sidebarColor: root.isMobile
            ? (FinnTheme.dark ? FinnTheme.bone : FinnTheme.surfaceCanvas)
            : root.windowSidebarTint
        sidebarBlur: !FinnTheme.waylandSession && !root.isMobile
        backdropBlur: !FinnTheme.waylandSession && root.windowContentColor.a < 0.99
    }

    Item {
        id: frameBody
        x: 0
        y: 0
        width: root.logicalWidth
        height: root.logicalHeight
        scale: root.liveScale
        transformOrigin: Item.TopLeft
        clip: true

        // Top 40px interactive drag region for moving frameless CSD windows across the desktop
        // Sits at z: -1 so interactive top-bar controls always receive clicks first.
        MouseArea {
            anchors.top: parent.top
            anchors.left: parent.left
            anchors.right: parent.right
            anchors.rightMargin: 104
            height: 40
            z: -1
            onPressed: root.startSystemMove()
            onDoubleClicked: {
                if (root.visibility === Window.Maximized) {
                    root.showNormal()
                } else {
                    root.showMaximized()
                }
            }
        }

        // ---- Desktop & Tablet & TV Split Sidebar / NavRail ----
        Item {
            id: sidebarPane
            visible: root.navItems.length > 0 && (!root.isMobile || !root.mobileDetailOpen)
            anchors.top: parent.top
            anchors.bottom: mobileBottomBar.visible ? mobileBottomBar.top : parent.bottom
            anchors.left: parent.left
            width: root.isMobile
                ? parent.width
                : (root.compactSidebar
                    ? 64
                    : (root.isTv
                        ? 300
                        : (root.sidebarWidthOverride > 0
                            ? root.sidebarWidthOverride
                            : (root.logicalWidth < 820 ? 204 : 240))))

            Behavior on width {
                enabled: !FinnTheme.reducedMotion
                NumberAnimation { duration: 220; easing.type: Easing.OutCubic }
            }

            Column {
                anchors.fill: parent
                anchors.leftMargin: root.compactSidebar ? 8 : (root.isMobile ? 16 : 12)
                anchors.rightMargin: anchors.leftMargin
                anchors.topMargin: root.isTv ? 28 : (root.isMobile ? 14 : 40)
                anchors.bottomMargin: root.isMobile ? 12 : 14
                spacing: 0

                // App header title — vertically aligned with mainPane headerRow pageTitle
                Text {
                    visible: !root.compactSidebar
                    text: root.appTitle
                    textFormat: Text.PlainText
                    width: parent.width
                    leftPadding: root.isMobile ? 4 : 8
                    rightPadding: 8
                    maximumLineCount: 1
                    elide: Text.ElideRight
                    color: FinnTheme.ink
                    font.family: FinnTheme.fontFamily
                    font.pixelSize: root.isTv ? 28 : (root.isMobile ? 20 : 22)
                    font.weight: Font.Normal
                    font.letterSpacing: root.isTv ? -0.4 : -0.3
                    height: root.isTv ? 38 : (root.isMobile ? 34 : 32)
                    verticalAlignment: Text.AlignVCenter
                }

                Item {
                    visible: !root.compactSidebar
                    width: 1
                    height: root.isMobile ? 12 : 10
                }

                // Sidebar search field
                FinnSearchField {
                    visible: root.showSidebarSearch && !root.compactSidebar
                    width: parent.width
                    height: root.isTv ? 44 : (root.isMobile ? 36 : 30)
                    fontSize: root.isTv ? 16 : (root.isMobile ? 14 : 13)
                    placeholderText: qsTranslate("FinnOS", "Search")
                    onTextEdited: (t) => root.sidebarSearchText = t
                }

                Item {
                    visible: root.showSidebarSearch && !root.compactSidebar
                    width: 1
                    height: root.isMobile ? 16 : 14
                }

                Flickable {
                    width: parent.width
                    height: Math.max(40, parent.height - y)
                    id: navScroll
                    // Section headers settle after the repeater creates its rows.
                    function revealSelection() {
                        if (moving || !visible || height <= 0) return
                        for (let i = 0; i < navRows.count; ++i) {
                            const row = navRows.itemAt(i)
                            if (!row || !row.visible || row.itemData.id !== root.activeNavId) continue
                            const bottom = row.y + row.height
                            if (row.y < contentY) contentY = row.y
                            else if (bottom > contentY + height) contentY = bottom - height
                            return
                        }
                    }
                    onHeightChanged: Qt.callLater(revealSelection)
                    Connections {
                        target: root
                        function onActiveNavIdChanged() { Qt.callLater(navScroll.revealSelection) }
                    }
                    contentHeight: navCol.implicitHeight
                    clip: true
                    boundsBehavior: Flickable.DragOverBounds

                    Column {
                        id: navCol
                        onPositioningComplete: Qt.callLater(navScroll.revealSelection)
                        width: parent.width
                        spacing: root.isTv ? 6 : (root.isMobile ? 4 : (root.showSidebarSectionDividers && navScroll.height < 450 ? 2 : 3))

                        Repeater {
                            id: navRows
                            model: root.navItems
                            delegate: Column {
                                width: navCol.width
                                readonly property var itemData: modelData
                                readonly property bool matchesFilter: root.sidebarSearchText.trim().length === 0 ||
                                    itemData.label.toLowerCase().indexOf(root.sidebarSearchText.trim().toLowerCase()) >= 0
                                visible: matchesFilter

                                Item {
                                    visible: index > 0 && itemData.section !== undefined &&
                                             root.navItems[index - 1].section !== itemData.section &&
                                             (!root.showSidebarSectionDividers || !root.sidebarSearchText.trim().length)
                                    width: parent.width
                                    height: root.isTv ? 18 : 14

                                    FinnDivider {
                                        visible: root.showSidebarSectionDividers
                                        anchors.left: parent.left
                                        anchors.right: parent.right
                                        anchors.leftMargin: 10
                                        anchors.rightMargin: 10
                                        anchors.verticalCenter: parent.verticalCenter
                                    }
                                }

                                Text {
                                    visible: itemData.sectionLabel !== undefined &&
                                             !root.compactSidebar &&
                                             (index === 0 || root.navItems[index - 1].section !== itemData.section)
                                    text: itemData.sectionLabel || ""
                                    textFormat: Text.PlainText
                                    color: FinnTheme.mute
                                    font.family: FinnTheme.fontFamily
                                    font.pixelSize: 11
                                    font.weight: Font.Normal
                                    font.letterSpacing: 0.2
                                    leftPadding: root.isMobile ? 8 : 10
                                    topPadding: 6
                                    bottomPadding: 4
                                }

                                FinnNavItem {
                                    width: parent.width
                                    label: itemData.label
                                    iconName: itemData.icon || "info"
                                    accentColor: itemData.accentColor !== undefined ? itemData.accentColor : root.accentColor
                                    badgeColor: itemData.badgeColor || FinnTheme.accent
                                    iconTint: itemData.iconTint !== undefined ? itemData.iconTint : "transparent"
                                    useBadgeCircle: itemData.badgeColor !== undefined
                                    useAvatar: itemData.useAvatar === true
                                    avatarColorId: itemData.avatarColorId || ""
                                    selected: root.activeNavId === itemData.id
                                    compactRail: root.compactSidebar
                                    tvMode: root.isTv
                                    mobileMode: root.isMobile
                                    onClicked: root.selectNav(itemData.id)
                                }
                            }
                        }
                    }
                }
            }

            // Hairline right divider
            FinnDivider {
                visible: !root.isMobile
                vertical: true
                anchors.top: parent.top
                anchors.bottom: parent.bottom
                anchors.right: parent.right
            }
        }

        // ---- Main Content Pane ----
        Item {
            id: mainPane
            readonly property real pageInset: root.isTv
                ? 32
                : (root.isMobile ? 16 : (root.logicalWidth < 680 ? 16 : 24))

            visible: !root.isMobile || root.mobileDetailOpen || root.navItems.length === 0
            anchors.top: parent.top
            anchors.bottom: mobileBottomBar.visible ? mobileBottomBar.top : parent.bottom
            anchors.left: (sidebarPane.visible && !root.isMobile) ? sidebarPane.right : parent.left
            anchors.right: parent.right

            // Window drag area on Desktop/Tablet top band (z: -1 so fullBleedContent controls receive clicks)
            MouseArea {
                visible: !root.isMobile && !root.isTv
                anchors.top: parent.top
                anchors.left: parent.left
                anchors.right: parent.right
                height: 40
                z: -1
                onPressed: root.startSystemMove()
                onDoubleClicked: {
                    if (root.visibility === Window.Maximized) root.showNormal()
                    else root.showMaximized()
                }
            }

            // Quiet floating Window Controls Pill in the top drag band
            FinnWindowControls {
                id: winControls
                visible: root.isDesktop || root.isTablet
                anchors.top: parent.top
                anchors.topMargin: 8
                anchors.right: parent.right
                anchors.rightMargin: 10
                z: 20
                maximized: root.visibility === Window.Maximized || root.visibility === Window.FullScreen
                onMinimizeRequested: root.showMinimized()
                onSnapLayoutRequested: function(preset) {
                    // The click that chose the tile already focused this
                    // window in the compositor; ask it to snap us (and to
                    // offer the remaining sides for split screen).
                    root.requestActivate()
                    FinnTheme.requestSnapLayout(root.title.length > 0 ? root.title : root.appTitle, preset)
                }
                onMaximizeRequested: {
                    if (root.visibility === Window.Maximized || root.visibility === Window.FullScreen) {
                        root.showNormal()
                    } else {
                        root.showMaximized()
                    }
                }
                onCloseRequested: root.close()
            }

            // Editorial page header: sits cleanly below the top controls band so
            // right-aligned actions never collide with window controls and never
            // wrap into double-height button stacks.
            Item {
                id: headerRow
                visible: !root.fullBleedContent
                anchors.top: parent.top
                anchors.topMargin: root.isTv ? 28 : (root.isMobile ? 14 : 40)
                anchors.left: parent.left
                anchors.right: parent.right
                anchors.leftMargin: mainPane.pageInset
                anchors.rightMargin: mainPane.pageInset

                readonly property real naturalActionsWidth: Math.ceil(headerActionRow.implicitWidth)
                readonly property bool hasActions: naturalActionsWidth > 0
                readonly property real titleIconOffset: root.pageIcon.length > 0 ? (root.isMobile ? 26 : 29) : 0
                readonly property real titleStart: backButton.visible ? backButton.width + 8 : 0
                readonly property bool stacked: hasActions && width < titleStart + titleIconOffset + 128 + naturalActionsWidth
                readonly property real actionsHeight: hasActions ? Math.max(28, headerActionRow.implicitHeight) : 0
                readonly property real titleRowHeight: Math.max(
                    root.isTv ? 38 : (root.isMobile ? 34 : 32),
                    backButton.visible ? backButton.height : 0,
                    (!stacked && hasActions) ? actionsHeight : 0)
                height: stacked ? titleRowHeight + 8 + actionsHeight : titleRowHeight

                FinnIconButton {
                    id: backButton
                    visible: root.isMobile && root.mobileDetailOpen && root.navItems.length > 0
                    iconName: "chevron-left"
                    buttonSize: 34
                    iconSize: 18
                    radius: FinnTheme.radiusMd
                    y: Math.round((headerRow.titleRowHeight - height) / 2)
                    onClicked: root.mobileDetailOpen = false
                }

                FinnIcon {
                    visible: root.pageIcon.length > 0
                    x: headerRow.titleStart
                    y: Math.round((headerRow.titleRowHeight - height) / 2)
                    name: root.pageIcon
                    size: root.isMobile ? 20 : 22
                    tint: root.accentColor
                }

                Text {
                    x: headerRow.titleStart + headerRow.titleIconOffset
                    height: headerRow.titleRowHeight
                    width: Math.max(0, headerRow.width - x - (!headerRow.stacked && headerRow.hasActions
                        ? headerActionScroll.width + 16
                        : 0))
                    text: root.pageTitle.length > 0 ? root.pageTitle : root.appTitle
                    textFormat: Text.PlainText
                    maximumLineCount: 1
                    elide: Text.ElideRight
                    verticalAlignment: Text.AlignVCenter
                    color: FinnTheme.ink
                    font.family: FinnTheme.fontFamily
                    font.pixelSize: root.isTv ? 28 : (root.isMobile ? 20 : 22)
                    font.weight: Font.Normal
                    font.letterSpacing: root.isTv ? -0.4 : -0.3
                }

                Flickable {
                    id: headerActionScroll
                    // Row needs to measure children as pages change. Hiding
                    // its parent when empty can keep later actions at zero width.
                    width: Math.max(0, Math.min(headerRow.width, headerRow.naturalActionsWidth))
                    height: headerRow.actionsHeight
                    x: headerRow.stacked
                        ? (headerRow.naturalActionsWidth <= headerRow.width ? headerRow.width - width : 0)
                        : (headerRow.width - width)
                    y: headerRow.stacked
                        ? headerRow.titleRowHeight + 8
                        : Math.round((headerRow.titleRowHeight - height) / 2)
                    contentWidth: headerActionRow.implicitWidth
                    contentHeight: height
                    clip: contentWidth > width
                    interactive: contentWidth > width
                    flickableDirection: Flickable.HorizontalFlick
                    boundsBehavior: Flickable.StopAtBounds

                    Row {
                        id: headerActionRow
                        spacing: 8
                        anchors.verticalCenter: parent.verticalCenter
                    }
                }
            }

            // Application Page Body
            Item {
                id: contentArea
                NumberAnimation on opacity {
                    id: pageEntrance
                    running: false
                    from: 0.72
                    to: 1
                    duration: FinnTheme.motionHoverIn
                    easing.type: Easing.OutCubic
                }
                Connections {
                    target: FinnTheme
                    function onChanged() {
                        if (FinnTheme.reducedMotion) pageEntrance.complete()
                    }
                }
                anchors.top: root.fullBleedContent ? parent.top : headerRow.bottom
                anchors.topMargin: root.fullBleedContent ? 0 : (root.isTv ? 20 : (root.isMobile ? 12 : 16))
                anchors.left: parent.left
                anchors.leftMargin: root.fullBleedContent ? 0 : mainPane.pageInset
                anchors.right: parent.right
                anchors.rightMargin: root.fullBleedContent ? 0 : mainPane.pageInset
                anchors.bottom: parent.bottom
                anchors.bottomMargin: root.fullBleedContent ? 0 : (root.isTv ? 24 : (root.isMobile ? 14 : 20))
            }
        }

        // ---- Mobile Bottom Navigation Bar ----
        Rectangle {
            id: mobileBottomBar
            visible: root.isMobile && root.navItems.length > 0
            anchors.left: parent.left
            anchors.right: parent.right
            anchors.bottom: parent.bottom
            height: 60
            color: FinnTheme.dark ? FinnTheme.surfaceCanvas : FinnTheme.tile

            FinnDivider {
                anchors.top: parent.top
                anchors.left: parent.left
                anchors.right: parent.right
            }

            Row {
                anchors.fill: parent
                anchors.leftMargin: 4
                anchors.rightMargin: 4
                Repeater {
                    model: root.navItems.slice(0, 5)
                    delegate: Item {
                        width: (mobileBottomBar.width - 8) / Math.max(1, Math.min(5, root.navItems.length))
                        height: mobileBottomBar.height
                        readonly property bool isSel: root.activeNavId === modelData.id

                        Column {
                            anchors.centerIn: parent
                            width: parent.width - 6
                            spacing: 3
                            opacity: tabMa.containsPress ? 0.65 : 1.0

                            Item {
                                anchors.horizontalCenter: parent.horizontalCenter
                                width: 44
                                height: 26

                                Rectangle {
                                    anchors.fill: parent
                                    radius: 13
                                    color: isSel
                                        ? FinnTheme.withAlpha(root.accentColor, FinnTheme.dark ? 0.22 : 0.12)
                                        : "transparent"
                                    Behavior on color {
                                        enabled: !FinnTheme.reducedMotion
                                        ColorAnimation { duration: FinnTheme.motionHoverIn; easing.type: Easing.OutCubic }
                                    }
                                }

                                FinnIcon {
                                    visible: modelData.useAvatar !== true
                                    anchors.centerIn: parent
                                    name: modelData.icon || "info"
                                    size: 19
                                    tint: isSel ? FinnTheme.on : FinnTheme.mute
                                }

                                FinnAvatar {
                                    visible: modelData.useAvatar === true
                                    anchors.centerIn: parent
                                    width: 20
                                    height: 20
                                    colorId: modelData.avatarColorId || ""
                                }
                            }

                            Text {
                                width: parent.width
                                horizontalAlignment: Text.AlignHCenter
                                text: modelData.label
                                textFormat: Text.PlainText
                                color: isSel ? FinnTheme.on : FinnTheme.mute
                                font.family: FinnTheme.fontFamily
                                font.pixelSize: 10
                                font.weight: isSel ? Font.Medium : Font.Normal
                                maximumLineCount: 1
                                elide: Text.ElideRight
                            }
                        }

                        MouseArea {
                            id: tabMa
                            anchors.fill: parent
                            onClicked: root.selectNav(modelData.id)
                        }
                    }
                }
            }
        }

        // ---- Floating Toast Notification ----
        FinnToast {
            id: toast
            width: Math.max(0, Math.min(implicitWidth, parent.width - 32))
            anchors.horizontalCenter: parent.horizontalCenter
            anchors.bottom: mobileBottomBar.visible ? mobileBottomBar.top : parent.bottom
            anchors.bottomMargin: 16
            z: 50
        }

        // ---- FinnIntelligence writing bubble ----
        FinnIntelligenceBubble {
            id: writingBubble
            onApplyRequested: function(resultText) {
                root.applyAssistantResult(resultText)
            }
            onOpenAppRequested: function(draft) {
                if (typeof FinnAssistant === "undefined" || !FinnAssistant.open("chat", draft))
                    root.showToast(qsTranslate("FinnOS", "FinnIntelligence unavailable"), "error")
            }
        }

        TextEdit {
            id: clipboardProxy
            visible: false
            width: 0
            height: 0
        }

        // ---- In-Window Context Menu ----
        FinnContextMenu {
            id: contextMenu
            onTriggered: function(itemId) {
                var cb = root._contextMenuCallback
                root._contextMenuCallback = null
                if (cb) cb(itemId)
            }
            onClosed: {
                root._contextMenuCallback = null
            }
        }

        // ---- Interactive 8-Direction Edge & Corner Resize Handles ----
        // Sits above content (z: 15) and below floating window controls (z: 20)
        // so every edge and corner shows directional resize pointers and resizes smoothly.
        Item {
            id: resizeHandles
            anchors.fill: parent
            z: 15
            visible: !root.isEdgeToEdge && !root.isMobile && !root.isTv

            readonly property int edgeThickness: 5
            readonly property int cornerSize: 12

            // Left edge
            MouseArea {
                anchors.left: parent.left
                anchors.top: parent.top
                anchors.bottom: parent.bottom
                anchors.topMargin: resizeHandles.cornerSize
                anchors.bottomMargin: resizeHandles.cornerSize
                width: resizeHandles.edgeThickness
                hoverEnabled: true
                cursorShape: Qt.SizeHorCursor
                onPressed: root.startSystemResize(Qt.LeftEdge)
            }
            // Right edge
            MouseArea {
                anchors.right: parent.right
                anchors.top: parent.top
                anchors.bottom: parent.bottom
                anchors.topMargin: resizeHandles.cornerSize
                anchors.bottomMargin: resizeHandles.cornerSize
                width: resizeHandles.edgeThickness
                hoverEnabled: true
                cursorShape: Qt.SizeHorCursor
                onPressed: root.startSystemResize(Qt.RightEdge)
            }
            // Top edge
            MouseArea {
                anchors.top: parent.top
                anchors.left: parent.left
                anchors.right: parent.right
                anchors.leftMargin: resizeHandles.cornerSize
                anchors.rightMargin: resizeHandles.cornerSize
                height: resizeHandles.edgeThickness
                hoverEnabled: true
                cursorShape: Qt.SizeVerCursor
                onPressed: root.startSystemResize(Qt.TopEdge)
            }
            // Bottom edge
            MouseArea {
                anchors.bottom: parent.bottom
                anchors.left: parent.left
                anchors.right: parent.right
                anchors.leftMargin: resizeHandles.cornerSize
                anchors.rightMargin: resizeHandles.cornerSize
                height: resizeHandles.edgeThickness
                hoverEnabled: true
                cursorShape: Qt.SizeVerCursor
                onPressed: root.startSystemResize(Qt.BottomEdge)
            }
            // Top-Left corner
            MouseArea {
                anchors.left: parent.left
                anchors.top: parent.top
                width: resizeHandles.cornerSize
                height: resizeHandles.cornerSize
                hoverEnabled: true
                cursorShape: Qt.SizeFDiagCursor
                onPressed: root.startSystemResize(Qt.TopEdge | Qt.LeftEdge)
            }
            // Top-Right corner
            MouseArea {
                anchors.right: parent.right
                anchors.top: parent.top
                width: resizeHandles.cornerSize
                height: resizeHandles.cornerSize
                hoverEnabled: true
                cursorShape: Qt.SizeBDiagCursor
                onPressed: root.startSystemResize(Qt.TopEdge | Qt.RightEdge)
            }
            // Bottom-Left corner
            MouseArea {
                anchors.left: parent.left
                anchors.bottom: parent.bottom
                width: resizeHandles.cornerSize
                height: resizeHandles.cornerSize
                hoverEnabled: true
                cursorShape: Qt.SizeBDiagCursor
                onPressed: root.startSystemResize(Qt.BottomEdge | Qt.LeftEdge)
            }
            // Bottom-Right corner
            MouseArea {
                anchors.right: parent.right
                anchors.bottom: parent.bottom
                width: resizeHandles.cornerSize
                height: resizeHandles.cornerSize
                hoverEnabled: true
                cursorShape: Qt.SizeFDiagCursor
                onPressed: root.startSystemResize(Qt.BottomEdge | Qt.RightEdge)
            }
        }
    }
}
