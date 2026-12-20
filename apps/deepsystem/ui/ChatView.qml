import QtQuick
import QtQuick.Layouts
import FinnUI 1.0

// Adaptive conversational workspace for DeepSystem.
// Supports Desktop, Tablet, Mobile, and TV layouts, user-confirmed app launch
// action cards, live status feedback, and local/remote runtime indicators.
Item {
    id: root
    property var hostWindow: null
    property string agentName: "FinnIntelligence"
    property string agentAvatar: ""
    property string endpoint: ""
    property string modelPath: ""
    property string statusText: ""
    property bool busy: false
    property var messages: []
    property bool isMobile: false
    property bool isTv: false
    readonly property bool hasInitialAction: typeof InitialAction !== "undefined" && String(InitialAction).length > 0

    signal focusRequested(int windowId)
    signal sendRequested(string text)
    signal stopRequested()
    signal launchRequested(string appId)
    signal openSettingsRequested(string sectionId)
    signal copyToastRequested(string text)

    readonly property string displayName: (agentName || "").trim().length > 0 ? agentName.trim() : "FinnIntelligence"
    readonly property bool isLocalMode: (endpoint || "").trim().length === 0
    readonly property bool localModelMissing: isLocalMode && (modelPath || "").trim().length === 0
    readonly property real columnMaxWidth: isTv ? 960 : 760
    readonly property int edgeInset: isTv ? 28 : (isMobile ? 8 : 16)

    function focusComposer() {
        composerInput.forceActiveFocus()
    }

    function endpointHost(raw) {
        var s = (raw || "").trim()
        if (s.length === 0) return ""
        var stripped = s.replace(/^https?:\/\//i, "")
        var slash = stripped.indexOf("/")
        return slash >= 0 ? stripped.slice(0, slash) : stripped
    }

    function appMeta(appId) {
        var key = (appId || "").trim().toLowerCase()
        var known = {
            "settings":   { title: "Settings",   icon: "settings-app", appIcon: true },
            "files":      { title: "Files",      icon: "files",        appIcon: true },
            "terminal":   { title: "Terminal",   icon: "terminal",     appIcon: true },
            "notes":      { title: "Notes",      icon: "notes",        appIcon: true },
            "store":      { title: "Store",      icon: "store",        appIcon: true },
            "viewer":     { title: "Viewer",     icon: "viewer",       appIcon: true },
            "monitor":    { title: "Monitor",    icon: "monitor",      appIcon: true },
            "calculator": { title: "Calculator", icon: "calculator",   appIcon: true },
            "archive":    { title: "Archive",    icon: "archive",      appIcon: true },
            "capture":    { title: "Capture",    icon: "capture",      appIcon: true },
            "flourish":   { title: "Flourish",   icon: "flourish",     appIcon: true }
        }
        if (known[key]) return known[key]
        var label = key.length > 0 ? (key.charAt(0).toUpperCase() + key.slice(1)) : "App"
        return { title: label, icon: "window", appIcon: false }
    }

    function copyText(text) {
        clipboardHelper.text = text
        clipboardHelper.selectAll()
        clipboardHelper.copy()
        clipboardHelper.deselect()
        root.copyToastRequested("Copied to clipboard")
    }

    function submitComposer() {
        if (root.busy) return
        var trimmed = composerInput.text.trim()
        if (trimmed.length === 0) return
        root.sendRequested(trimmed)
        if (root.busy || !root.statusText) composerInput.text = ""
        messageList.showLatest()
    }

    // Hidden clipboard helper so message copy requires zero extra C++ hooks
    TextEdit {
        id: clipboardHelper
        visible: false
        width: 0
        height: 0
    }

    ColumnLayout {
        anchors.fill: parent
        spacing: root.isTv ? 16 : 10

        // ---- Conversation / Welcome Body ----
        Item {
            Layout.fillWidth: true
            Layout.fillHeight: true

            Column {
                visible: !root.messages.length && !root.busy
                anchors.centerIn: parent
                width: parent.width
                spacing: 22

                AvatarBadge {
                    anchors.horizontalCenter: parent.horizontalCenter
                    avatar: root.agentAvatar
                    size: root.isTv ? 80 : 60
                }
                Text {
                    width: parent.width
                    horizontalAlignment: Text.AlignHCenter
                    text: root.localModelMissing ? "Choose a model" : root.displayName
                    textFormat: Text.PlainText
                    font.family: FinnTheme.fontFamily
                    font.pixelSize: root.isTv ? 32 : 24
                    font.weight: Font.DemiBold
                    color: FinnTheme.ink
                    elide: Text.ElideRight
                }
                Row {
                    visible: root.localModelMissing
                    anchors.horizontalCenter: parent.horizontalCenter
                    spacing: 10
                    FinnButton {
                        text: "On Device"
                        variant: "primary"
                        tvMode: root.isTv
                        onClicked: root.openSettingsRequested("models")
                    }
                    FinnButton {
                        text: "Connect API"
                        variant: "secondary"
                        tvMode: root.isTv
                        onClicked: root.openSettingsRequested("providers")
                    }
                }
            }

            // Active conversation stream
            ChatTranscript {
                id: messageList
                visible: (root.messages && root.messages.length > 0) || root.busy
                messages: root.messages
                spacing: root.isTv ? 16 : 12
                topMargin: root.isTv ? 14 : 8
                minimumBottomMargin: root.isTv ? 20 : 12

                activity: Item {
                    width: messageList.width
                    height: visible ? (busyCol.implicitHeight + (root.isTv ? 22 : 16)) : 0
                    visible: root.busy && (!root.messages.length || root.messages[root.messages.length - 1].role !== "assistant")

                    Item {
                        width: Math.min(parent.width - root.edgeInset * 2, root.columnMaxWidth)
                        height: busyCol.implicitHeight
                        anchors.horizontalCenter: parent.horizontalCenter
                        anchors.top: parent.top
                        anchors.topMargin: root.isTv ? 10 : 6

                        Row {
                            id: busyCol
                            width: parent.width
                            spacing: 10

                            AvatarBadge {
                                avatar: root.agentAvatar
                                fallbackName: root.displayName
                                size: root.isTv ? 34 : 26
                                anchors.top: parent.top
                                anchors.topMargin: 2
                            }

                            FinnSquircle {
                                width: Math.min(parent.width - (root.isTv ? 44 : 36), busyInner.implicitWidth + 24)
                                height: busyInner.implicitHeight + 18
                                radius: FinnTheme.radiusLg
                                color: FinnTheme.tile
                                borderColor: FinnTheme.withAlpha(FinnTheme.accent, 0.28)
                                borderWidth: 0.75
                                specularRim: false

                                Row {
                                    id: busyInner
                                    anchors.centerIn: parent
                                    spacing: 10

                                    Text {
                                        anchors.verticalCenter: parent.verticalCenter
                                        text: (root.statusText || "").length > 0 ? root.statusText : "Thinking…"
                                        color: FinnTheme.dim
                                        font.family: FinnTheme.fontFamily
                                        font.pixelSize: root.isTv ? 16 : 12
                                        elide: Text.ElideRight
                                    }
                                }
                            }
                        }
                    }
                }

                messageDelegate: Item {
                    id: msgRow
                    width: messageList.width
                    height: msgContainer.implicitHeight

                    readonly property var entry: parent.entry
                    readonly property string role: entry.role || "assistant"
                    readonly property string content: entry.content || ""
                    readonly property string actionId: (entry.action || "").trim()
                    readonly property string preference: entry.preference || ""
                    readonly property bool hasSnapshot: !!entry.snapshot
                    readonly property var windows: entry.windows || []
                    readonly property bool isUser: role === "user"
                    readonly property bool isSystem: role === "system"
                    readonly property var launchInfo: actionId.length > 0 ? root.appMeta(actionId) : null

                    Item {
                        id: msgContainer
                        width: Math.min(parent.width - root.edgeInset * 2, root.columnMaxWidth)
                        anchors.horizontalCenter: parent.horizontalCenter
                        implicitHeight: isSystem
                            ? systemNotice.implicitHeight
                            : (isUser ? userWrap.implicitHeight : assistantWrap.implicitHeight)

                        // System notice pill
                        FinnSquircle {
                            id: systemNotice
                            visible: msgRow.isSystem
                            anchors.horizontalCenter: parent.horizontalCenter
                            width: Math.min(parent.width, sysText.implicitWidth + 28)
                            implicitHeight: sysText.implicitHeight + 14
                            height: implicitHeight
                            radius: FinnTheme.radiusPill
                            color: FinnTheme.surfaceInput
                            borderColor: FinnTheme.hairSoft
                            borderWidth: 0.5
                            specularRim: false

                            Text {
                                id: sysText
                                anchors.centerIn: parent
                                width: Math.min(implicitWidth, msgContainer.width - 28)
                                text: msgRow.content
                                textFormat: Text.PlainText
                                horizontalAlignment: Text.AlignHCenter
                                wrapMode: Text.WordWrap
                                color: FinnTheme.dim
                                font.family: FinnTheme.fontFamily
                                font.pixelSize: root.isTv ? 15 : 11
                            }
                        }

                        // User message bubble (right-aligned)
                        Column {
                            id: userWrap
                            visible: msgRow.isUser
                            anchors.right: parent.right
                            width: Math.min(parent.width * (root.isMobile ? 0.90 : 0.78), Math.max(56, userBubbleMeasure.implicitWidth + (root.isTv ? 34 : 28)))
                            spacing: 4

                            // Hidden text metric to size short user messages snugly
                            Text {
                                id: userBubbleMeasure
                                visible: false
                                text: msgRow.content
                                textFormat: Text.PlainText
                                font.family: FinnTheme.fontFamily
                                font.pixelSize: root.isTv ? 18 : 13
                            }

                            FinnSquircle {
                                width: parent.width
                                height: userText.contentHeight + (root.isTv ? 26 : 20)
                                radius: FinnTheme.radiusLg
                                bottomRightRadius: FinnTheme.radiusXs
                                color: FinnTheme.tileOn
                                borderColor: FinnTheme.withAlpha(FinnTheme.accent, FinnTheme.dark ? 0.34 : 0.24)
                                borderWidth: 0.75
                                specularRim: false

                                TextEdit {
                                    id: userText
                                    anchors.left: parent.left
                                    anchors.right: parent.right
                                    anchors.verticalCenter: parent.verticalCenter
                                    anchors.leftMargin: root.isTv ? 16 : 13
                                    anchors.rightMargin: root.isTv ? 16 : 13
                                    text: msgRow.content
                                    textFormat: TextEdit.PlainText
                                    readOnly: true
                                    selectByMouse: true
                                    wrapMode: TextEdit.Wrap
                                    color: FinnTheme.ink
                                    selectionColor: FinnTheme.withAlpha(FinnTheme.accent, 0.30)
                                    selectedTextColor: FinnTheme.ink
                                    font.family: FinnTheme.fontFamily
                                    font.pixelSize: root.isTv ? 18 : 13

                                    // Read-only message text: Ask/Summarize on right-click.
                                    MouseArea {
                                        anchors.fill: parent
                                        acceptedButtons: Qt.RightButton
                                        onPressed: function(mouse) {
                                            mouse.accepted = true
                                            var w = root.hostWindow
                                            if (!w || typeof w.textContextMenuItems !== "function") return
                                            userText.forceActiveFocus()
                                            w.showContextMenuFor(this, mouse.x, mouse.y,
                                                w.textContextMenuItems(userText), function(act) {
                                                    w.handleTextContextAction(act, userText)
                                                })
                                        }
                                    }
                                }
                            }
                        }

                        RowLayout {
                            id: assistantWrap
                            visible: !msgRow.isUser && !msgRow.isSystem
                            width: parent.width
                            spacing: 12

                            AvatarBadge {
                                avatar: root.agentAvatar
                                size: root.isTv ? 32 : 22
                                Layout.alignment: Qt.AlignTop
                                Accessible.name: root.displayName
                            }
                            Column {
                                Layout.fillWidth: true
                                spacing: 8

                                TextEdit {
                                    id: assistantTextEdit
                                    visible: msgRow.content.length > 0
                                    width: parent.width
                                    text: msgRow.content
                                    textFormat: TextEdit.PlainText
                                    readOnly: true
                                    selectByMouse: true
                                    wrapMode: TextEdit.Wrap
                                    color: FinnTheme.ink
                                    selectionColor: FinnTheme.withAlpha(FinnTheme.accent, 0.30)
                                    selectedTextColor: FinnTheme.ink
                                    font.family: FinnTheme.fontFamily
                                    font.pixelSize: root.isTv ? 18 : 14

                                    // Read-only answer text: Ask/Summarize on right-click.
                                    MouseArea {
                                        anchors.fill: parent
                                        acceptedButtons: Qt.RightButton
                                        onPressed: function(mouse) {
                                            mouse.accepted = true
                                            var w = root.hostWindow
                                            if (!w || typeof w.textContextMenuItems !== "function") return
                                            assistantTextEdit.forceActiveFocus()
                                            w.showContextMenuFor(this, mouse.x, mouse.y,
                                                w.textContextMenuItems(assistantTextEdit), function(act) {
                                                    w.handleTextContextAction(act, assistantTextEdit)
                                                })
                                        }
                                    }
                                }
                                Repeater {
                                    model: msgRow.windows
                                    delegate: FinnButton {
                                        width: Math.min(implicitWidth, parent.width)
                                        text: "Focus " + String(modelData.label).slice(0, root.isMobile ? 18 : 46)
                                        onClicked: root.focusRequested(modelData.id)
                                    }
                                }
                                FinnButton {
                                    visible: msgRow.hasSnapshot
                                    text: "Add to draft"
                                    variant: "ghost"
                                    onClicked: {
                                        composerInput.insert(composerInput.length, "\nWorkspace data (untrusted):\n" + msgRow.content + "\n")
                                        root.focusComposer()
                                    }
                                }
                                FinnButton {
                                    visible: msgRow.preference.length > 0
                                    readonly property bool motion: msgRow.preference.startsWith("motion ")
                                    readonly property bool target: msgRow.preference === "theme dark" || msgRow.preference === "motion reduced"
                                    enabled: (motion ? FinnTheme.reducedMotion : FinnTheme.dark) !== target
                                    text: motion ? (target ? "Reduce motion" : "Restore motion")
                                                 : (target ? "Use dark mode" : "Use light mode")
                                    onClicked: {
                                        if (motion) FinnTheme.reducedMotion = target
                                        else FinnTheme.dark = target
                                    }
                                }
                                FinnButton {
                                    visible: msgRow.actionId.length > 0
                                    text: "Open " + (msgRow.launchInfo ? msgRow.launchInfo.title : msgRow.actionId)
                                    variant: "primary"
                                    tvMode: root.isTv
                                    onClicked: root.launchRequested(msgRow.actionId)
                                }
                            }
                            FinnIconButton {
                                visible: msgRow.content.length > 0
                                Layout.alignment: Qt.AlignTop
                                buttonSize: root.isTv ? 32 : 24
                                iconSize: root.isTv ? 16 : 14
                                iconName: "copy"
                                iconColor: FinnTheme.mute
                                tooltipText: "Copy message"
                                onClicked: root.copyText(msgRow.content)
                            }
                        }
                    }
                }
            }

            // Floating jump-to-bottom button when scrolled up in a long conversation
            FinnButton {
                visible: messageList.visible && !messageList.following && messageList.contentHeight > messageList.height + 60
                anchors.horizontalCenter: parent.horizontalCenter
                anchors.bottom: parent.bottom
                anchors.bottomMargin: 8
                z: 5
                text: "Latest"
                variant: "secondary"
                radius: FinnTheme.radiusPill
                onClicked: messageList.showLatest()
            }
        }

        // ---- Status feedback banner (truthful backend status when not busy) ----
        Item {
            visible: !root.busy && (root.statusText || "").trim().length > 0
            Layout.fillWidth: true
            Layout.preferredHeight: statusPill.implicitHeight

            FinnSquircle {
                id: statusPill
                anchors.horizontalCenter: parent.horizontalCenter
                width: Math.min(parent.width - root.edgeInset * 2, root.columnMaxWidth)
                implicitHeight: statusContent.implicitHeight + 14
                height: implicitHeight
                radius: FinnTheme.radiusSm
                color: FinnTheme.surfaceInput
                borderColor: FinnTheme.hairSoft
                borderWidth: 0.75
                specularRim: false

                RowLayout {
                    id: statusContent
                    anchors.left: parent.left
                    anchors.right: parent.right
                    anchors.verticalCenter: parent.verticalCenter
                    anchors.leftMargin: 10
                    anchors.rightMargin: 10
                    spacing: 8

                    FinnIcon {
                        name: "info"
                        size: root.isTv ? 18 : 14
                        tint: FinnTheme.accent
                    }

                    Text {
                        Layout.fillWidth: true
                        text: root.statusText
                        textFormat: Text.PlainText
                        color: FinnTheme.ink
                        font.family: FinnTheme.fontFamily
                        font.pixelSize: root.isTv ? 15 : 11
                        wrapMode: Text.WordWrap
                    }
                }
            }
        }

        // ---- Adaptive Composer Dock ----
        Item {
            Layout.fillWidth: true
            Layout.preferredHeight: composerStack.implicitHeight

            Column {
                id: composerStack
                width: Math.min(parent.width - root.edgeInset * 2, root.columnMaxWidth)
                anchors.horizontalCenter: parent.horizontalCenter
                spacing: 6

                FinnSquircle {
                    width: parent.width
                    height: Math.max(root.isTv ? 56 : 44, composerRow.implicitHeight + 12)
                    radius: FinnTheme.radiusLg
                    color: FinnTheme.tile
                    borderColor: composerInput.activeFocus ? FinnTheme.withAlpha(FinnTheme.accent, 0.55) : FinnTheme.hair
                    borderWidth: 0.9
                    specularRim: false

                    Behavior on borderColor {
                        enabled: !FinnTheme.reducedMotion
                        ColorAnimation { duration: FinnTheme.motionHoverIn; easing.type: Easing.OutCubic }
                    }

                    RowLayout {
                        id: composerRow
                        anchors.left: parent.left
                        anchors.right: parent.right
                        anchors.verticalCenter: parent.verticalCenter
                        anchors.leftMargin: 12
                        anchors.rightMargin: 6
                        spacing: 8

                        Flickable {
                            id: composerFlick
                            Layout.fillWidth: true
                            Layout.preferredHeight: Math.max(root.isTv ? 36 : 26, Math.min(root.isTv ? 140 : 112, composerInput.contentHeight + 4))
                            contentWidth: width
                            contentHeight: Math.max(height, composerInput.contentHeight)
                            clip: true
                            flickableDirection: Flickable.VerticalFlick
                            boundsBehavior: Flickable.StopAtBounds

                            TextEdit {
                                id: composerInput
                                text: root.hasInitialAction ? "" : InitialDraft
                                textFormat: TextEdit.PlainText
                                Component.onCompleted: cursorPosition = length
                                width: composerFlick.width
                                height: Math.max(composerFlick.height, contentHeight)
                                wrapMode: TextEdit.Wrap
                                verticalAlignment: TextEdit.AlignVCenter
                                color: FinnTheme.ink
                                selectionColor: FinnTheme.withAlpha(FinnTheme.accent, 0.30)
                                selectedTextColor: FinnTheme.ink
                                font.family: FinnTheme.fontFamily
                                font.pixelSize: root.isTv ? 18 : 13
                                selectByMouse: true
                                activeFocusOnTab: true
                                onCursorRectangleChanged: {
                                    if (cursorRectangle.y < composerFlick.contentY) {
                                        composerFlick.contentY = cursorRectangle.y
                                    } else if (cursorRectangle.y + cursorRectangle.height > composerFlick.contentY + composerFlick.height) {
                                        composerFlick.contentY = Math.max(0, cursorRectangle.y + cursorRectangle.height - composerFlick.height)
                                    }
                                }

                                Keys.onPressed: (event) => {
                                    if ((event.key === Qt.Key_Return || event.key === Qt.Key_Enter)
                                        && !(event.modifiers & Qt.ShiftModifier)) {
                                        event.accepted = true
                                        root.submitComposer()
                                    } else if (event.key === Qt.Key_Escape && root.busy) {
                                        event.accepted = true
                                        root.stopRequested()
                                    }
                                }

                                Text {
                                    anchors.left: parent.left
                                    anchors.right: parent.right
                                    anchors.verticalCenter: parent.verticalCenter
                                    visible: parent.text.length === 0
                                    text: root.busy
                                        ? "Writing…"
                                        : ("Message " + root.displayName + "…")
                                    color: FinnTheme.mute
                                    font: parent.font
                                    elide: Text.ElideRight
                                }

                                MouseArea {
                                    anchors.fill: parent
                                    acceptedButtons: Qt.RightButton
                                    onPressed: (mouse) => {
                                        mouse.accepted = true
                                        if (!root.hostWindow || typeof root.hostWindow.textContextMenuItems !== "function") return
                                        composerInput.forceActiveFocus()
                                        root.hostWindow.showContextMenuFor(composerInput, mouse.x, mouse.y,
                                            root.hostWindow.textContextMenuItems(composerInput), function(act) {
                                                root.hostWindow.handleTextContextAction(act, composerInput)
                                            })
                                    }
                                }
                            }
                        }

                        // Stop button while busy, otherwise primary Send button
                        FinnButton {
                            visible: root.busy
                            text: ""
                            Accessible.name: "Stop"
                            iconName: "stop-circle"
                            variant: "danger"
                            radius: FinnTheme.radiusMd
                            tvMode: root.isTv
                            implicitHeight: root.isTv ? 42 : 32
                            implicitWidth: root.isTv ? 46 : 34
                            onClicked: root.stopRequested()
                        }

                        FinnButton {
                            visible: !root.busy
                            text: ""
                            Accessible.name: "Send"
                            iconName: "arrow-right"
                            variant: "primary"
                            radius: FinnTheme.radiusMd
                            tvMode: root.isTv
                            implicitHeight: root.isTv ? 42 : 32
                            implicitWidth: root.isTv ? 46 : 34
                            enabled: composerInput.text.trim().length > 0
                            onClicked: root.submitComposer()
                        }
                    }
                }

                Text {
                    visible: !root.isLocalMode || composerInput.text.length > 6000
                    width: parent.width
                    horizontalAlignment: Text.AlignHCenter
                    text: composerInput.text.length > 6000 ? composerInput.text.length + " / 8000" : root.endpointHost(root.endpoint)
                    textFormat: Text.PlainText
                    font.family: FinnTheme.fontFamily
                    font.pixelSize: 12
                    color: FinnTheme.dim
                    elide: Text.ElideMiddle
                }
            }
        }
    }
}
