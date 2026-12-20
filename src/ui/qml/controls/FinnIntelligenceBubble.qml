import QtQuick
import FinnUI 1.0

// FinnIntelligence writing bubble: one compact frosted surface in the Apple
// Writing Tools rhythm, built from FinnOS material (tile, hairline, Fixel
// Display, turquoise intelligence accent). Opens from the context menu on
// selected text, inline for editable and read-only text. Long results scroll
// inside a bounded viewport; Copy/Replace always act on the full text.
// Spec: Deep System/writing-bubble-design.md
Item {
    id: root
    anchors.fill: parent
    z: 89
    visible: opened || cardItem.opacity > 0.01

    property bool opened: false
    property real anchorX: 0
    property real anchorY: 0
    property string sourceText: ""
    property bool editable: true
    // tools | result | ask
    property string stage: "tools"
    property string activeAction: ""
    property string activeLabel: ""
    property string question: ""
    property string answer: ""
    property string errorText: ""
    property bool busy: false
    property bool showOriginal: false
    property bool copied: false
    property int requestId: -1

    signal closed()
    signal applyRequested(string resultText)
    signal openAppRequested(string draft)

    property string backdropUrl: ""

    readonly property int panelWidth: 276
    // Glass surface: glass_light #FBFBFD / glass_dark #171B24. With a real
    // blurred window backdrop the design's 82% is exact; without it (capture
    // failed) fall back to 97% so text behind never ghosts through.
    readonly property color surfaceBase: FinnTheme.dark ? "#171B24" : "#FBFBFD"
    readonly property color surfaceColor: FinnTheme.withAlpha(surfaceBase, root.backdropUrl.length > 0 ? 0.80 : 0.97)
    readonly property color recessColor: FinnTheme.withAlpha(FinnTheme.ink, FinnTheme.dark ? 0.07 : 0.05)
    readonly property color tint: FinnTheme.intelligence
    // Primary action uses the normal FinnOS accent blue, not the AI tint.
    readonly property color primaryBg: FinnTheme.accent
    readonly property color primaryFg: "#FFFFFF"
    readonly property color tintSoft: FinnTheme.withAlpha(tint, FinnTheme.dark ? 0.15 : 0.10)
    readonly property color dividerColor: FinnTheme.dark ? "#1AFFFFFF" : "#12000000"
    readonly property color rowHover: FinnTheme.withAlpha(FinnTheme.ink, FinnTheme.dark ? 0.12 : 0.08)

    readonly property var primaryActions: [
        { id: "proofread", label: qsTranslate("FinnOS", "Proofread"), icon: "ds-proofread" },
        { id: "rewrite", label: qsTranslate("FinnOS", "Rewrite"), icon: "ds-rewrite" }
    ]
    readonly property var toneActions: [
        { id: "friendly", label: qsTranslate("FinnOS", "Friendly"), icon: "ds-friendly" },
        { id: "professional", label: qsTranslate("FinnOS", "Professional"), icon: "ds-professional" },
        { id: "concise", label: qsTranslate("FinnOS", "Concise"), icon: "ds-concise" }
    ]
    readonly property var formatActions: [
        { id: "summary", label: qsTranslate("FinnOS", "Summary"), icon: "ds-summary" },
        { id: "keypoints", label: qsTranslate("FinnOS", "Key Points"), icon: "ds-keypoints" },
        { id: "table", label: qsTranslate("FinnOS", "Table"), icon: "ds-table" },
        { id: "list", label: qsTranslate("FinnOS", "List"), icon: "ds-list" }
    ]
    readonly property var extraActions: [
        { id: "translate", label: qsTranslate("FinnOS", "Translate"), icon: "ds-translate" },
        { id: "ask_entry", label: qsTranslate("FinnOS", "Ask FinnIntelligence"), icon: "ds-ask" }
    ]

    function clamp(v, lo, hi) { return Math.max(lo, Math.min(hi, v)) }

    function toCss(col) {
        return "rgba(" + Math.round(col.r * 255) + "," + Math.round(col.g * 255) + ","
            + Math.round(col.b * 255) + "," + Number(col.a).toFixed(3) + ")"
    }

    // One continuous silhouette: rounded rect + the 10x16 speech-bubble tail on
    // the edge nearest the anchor. Matches the C++ backdrop mask exactly.
    function buildBubblePath(ctx, w, h, r, side, tx, ty) {
        var half = 8
        var depth = 10
        var kv = 0.5522847498
        var c = r * (1 - kv)
        ctx.beginPath()
        ctx.moveTo(r, 0)
        if (side === "top") { ctx.lineTo(tx - half, 0); ctx.lineTo(tx, -depth); ctx.lineTo(tx + half, 0) }
        ctx.lineTo(w - r, 0)
        ctx.bezierCurveTo(w - c, 0, w, c, w, r)
        if (side === "right") { ctx.lineTo(w, ty - half); ctx.lineTo(w + depth, ty); ctx.lineTo(w, ty + half) }
        ctx.lineTo(w, h - r)
        ctx.bezierCurveTo(w, h - c, w - c, h, w - r, h)
        if (side === "bottom") { ctx.lineTo(tx + half, h); ctx.lineTo(tx, h + depth); ctx.lineTo(tx - half, h) }
        ctx.lineTo(r, h)
        ctx.bezierCurveTo(c, h, 0, h - c, 0, h - r)
        if (side === "left") { ctx.lineTo(0, ty + half); ctx.lineTo(-depth, ty); ctx.lineTo(0, ty - half) }
        ctx.lineTo(0, r)
        ctx.bezierCurveTo(0, c, c, 0, r, 0)
        ctx.closePath()
    }

    // Ask the bridge for the blurred window backdrop behind the bubble.
    function refreshBackdrop() {
        if (!root.opened) return
        if (typeof FinnAssistant === "undefined" || !FinnAssistant.backdropFor) {
            root.backdropUrl = ""
            return
        }
        var url = FinnAssistant.backdropFor(root.panelX, root.panelY, root.panelWidth, cardItem.height,
            root.tailSide, root.tailX, root.tailY, FinnTheme.radiusLg, 18)
        root.backdropUrl = url || ""
    }

    function previewOf(text, limit) {
        var s = String(text || "").replace(/\s+/g, " ").trim()
        var max = limit || 140
        if (s.length <= max) return s
        return s.slice(0, max - 1) + "…"
    }

    function hasAssistant() {
        return typeof FinnAssistant !== "undefined" && FinnAssistant.available()
    }

    function openAt(x, y, text, editableFlag, mode) {
        root.anchorX = x
        root.anchorY = y
        root.sourceText = String(text || "")
        root.editable = editableFlag !== false
        root.stage = "tools"
        root.activeAction = ""
        root.activeLabel = ""
        root.question = ""
        root.answer = ""
        root.errorText = ""
        root.busy = false
        root.showOriginal = false
        root.copied = false
        root.requestId = -1
        mainInput.text = ""
        followInput.text = ""
        root.backdropUrl = ""
        root.opened = true
        backdropTimer.restart()
        if (!root.editable) {
            // Reading bubble: summarize first, follow-up questions afterwards.
            root.runAction("summary", qsTranslate("FinnOS", "Summary"))
        } else if (mode === "summarize") {
            root.runAction("summary", qsTranslate("FinnOS", "Summary"))
        } else if (mode === "ask") {
            root.beginAsk()
        } else {
            Qt.callLater(function() { mainInput.forceActiveFocus() })
        }
    }

    // Used by the Notes toolbar strip: open at an explicit anchor and run one
    // action right away.
    function openActionAt(actionId, label, x, y, text, editableFlag) {
        root.openAt(x, y, text, editableFlag, "tools")
        root.runAction(actionId, label)
    }

    function close() {
        if (!root.opened) return
        root.opened = false
        root.busy = false
        root.requestId = -1
        root.closed()
    }

    function submitToolsInput() {
        var text = mainInput.text.trim()
        if (text.length === 0) return
        mainInput.text = ""
        if (root.editable) root.runAction("custom", qsTranslate("FinnOS", "Your change"), text)
        else root.runAsk(text)
    }

    function runAction(actionId, label, instruction) {
        if (root.busy) return
        root.stage = "result"
        root.activeAction = actionId
        root.activeLabel = label || ""
        root.showOriginal = false
        root.answer = ""
        root.errorText = ""
        root.busy = true
        if (!root.hasAssistant()) {
            root.busy = false
            root.errorText = qsTranslate("FinnOS", "FinnIntelligence unavailable")
            return
        }
        root.requestId = FinnAssistant.quickAction(actionId, root.sourceText, instruction || "")
    }

    function beginAsk() {
        root.stage = "ask"
        root.question = ""
        root.answer = ""
        root.errorText = ""
        root.busy = false
        root.requestId = -1
        Qt.callLater(function() { followInput.forceActiveFocus() })
    }

    function runAsk(text) {
        var body = String(text || "").trim()
        if (body.length === 0) return
        if (root.busy) return
        root.stage = "ask"
        root.question = body
        root.answer = ""
        root.errorText = ""
        root.busy = true
        if (!root.hasAssistant()) {
            root.busy = false
            root.errorText = qsTranslate("FinnOS", "FinnIntelligence unavailable")
            return
        }
        root.requestId = FinnAssistant.quickAction("ask", root.sourceText, body)
    }

    function submitFollowUp() {
        var text = followInput.text.trim()
        if (text.length === 0) return
        followInput.text = ""
        root.runAsk(text)
    }

    function handleAction(actionId, label) {
        if (actionId === "ask_entry") {
            root.beginAsk()
            return
        }
        root.runAction(actionId, label)
    }

    function copyText(text) {
        if (String(text || "").length === 0) return
        clipboardProxy.text = String(text)
        clipboardProxy.selectAll()
        clipboardProxy.copy()
        clipboardProxy.deselect()
        root.copied = true
        copiedReset.restart()
    }

    function applyResult() {
        if (root.busy || root.errorText.length > 0 || root.answer.length === 0) return
        root.applyRequested(root.answer)
        root.close()
    }

    function draftForApp() {
        var text = root.sourceText.trim()
        if (root.stage === "ask") {
            var out = ""
            if (root.question.length > 0) out += root.question + "\n\n"
            out += text
            if (root.answer.length > 0) out += "\n\n" + root.answer
            return out
        }
        if (root.answer.length > 0)
            return text + "\n\n" + (root.activeLabel || qsTranslate("FinnOS", "Result")) + ":\n" + root.answer
        return text
    }

    function openInApp() {
        var draft = draftForApp()
        root.openAppRequested(draft)
        root.close()
    }

    Connections {
        target: typeof FinnAssistant !== "undefined" ? FinnAssistant : null
        function onQuickFinished(id, answer) {
            if (id !== root.requestId) return
            root.answer = String(answer || "")
            root.busy = false
        }
        function onQuickFailed(id, message) {
            if (id !== root.requestId) return
            root.errorText = String(message || "")
            root.busy = false
        }
    }

    Shortcut {
        sequences: ["Escape"]
        enabled: root.opened
        onActivated: root.close()
    }

    // ---- Inline building blocks ----

    component ActionRow: Item {
        id: rowRoot
        property string label: ""
        property string iconName: ""
        signal triggered()
        width: parent ? parent.width : 0
        height: 24

        Rectangle {
            anchors.fill: parent
            radius: FinnTheme.radiusSm
            color: rowMa.containsMouse ? root.rowHover : "transparent"
        }

        Row {
            anchors.left: parent.left
            anchors.leftMargin: 6
            anchors.verticalCenter: parent.verticalCenter
            spacing: 7

            FinnIcon {
                name: rowRoot.iconName
                size: 13
                tint: FinnTheme.dim
                anchors.verticalCenter: parent.verticalCenter
            }

            Text {
                text: rowRoot.label
                textFormat: Text.PlainText
                color: FinnTheme.ink
                font.family: FinnTheme.fontFamily
                font.pixelSize: 13
                font.weight: Font.Normal
                anchors.verticalCenter: parent.verticalCenter
            }
        }

        MouseArea {
            id: rowMa
            anchors.fill: parent
            hoverEnabled: true
            cursorShape: Qt.PointingHandCursor
            onClicked: rowRoot.triggered()
        }
    }

    component Hairline: Item {
        width: parent ? parent.width : 0
        height: 9

        Rectangle {
            x: 6
            width: parent.width - 12
            height: 1
            anchors.verticalCenter: parent.verticalCenter
            color: root.dividerColor
        }
    }

    component BubbleButton: Rectangle {
        id: btnRoot
        property string label: ""
        // soft | primary | ghost
        property string kind: "soft"
        signal clicked()
        width: btnLabel.implicitWidth + 24
        height: 28
        radius: FinnTheme.radiusMd
        color: kind === "primary"
            ? root.primaryBg
            : (kind === "soft" ? root.recessColor : (btnMa.containsMouse ? FinnTheme.surfaceHover : "transparent"))

        Text {
            id: btnLabel
            anchors.centerIn: parent
            text: btnRoot.label
            textFormat: Text.PlainText
            color: btnRoot.kind === "primary"
                ? root.primaryFg
                : (btnRoot.kind === "ghost" ? FinnTheme.dim : FinnTheme.ink)
            font.family: FinnTheme.fontFamily
            font.pixelSize: 12
            font.weight: btnRoot.kind === "primary" ? Font.DemiBold : Font.Medium
        }

        MouseArea {
            id: btnMa
            anchors.fill: parent
            hoverEnabled: true
            cursorShape: Qt.PointingHandCursor
            onClicked: btnRoot.clicked()
        }
    }

    // Dismiss on any click outside the card.
    MouseArea {
        anchors.fill: parent
        enabled: root.opened
        acceptedButtons: Qt.LeftButton | Qt.RightButton | Qt.MiddleButton
        onPressed: function(mouse) {
            root.close()
            mouse.accepted = true
        }
    }

    readonly property real panelX: {
        var x = root.anchorX + 8
        if (x + root.panelWidth > root.width - 8) x = root.anchorX - root.panelWidth - 8
        return root.clamp(x, 8, Math.max(8, root.width - root.panelWidth - 8))
    }
    readonly property real panelY: {
        var y = root.anchorY + 10
        if (y + cardItem.height > root.height - 8) y = root.anchorY - cardItem.height - 10
        return root.clamp(y, 8, Math.max(8, root.height - cardItem.height - 8))
    }
    readonly property string tailSide: {
        if (root.anchorX < root.panelX) return "left"
        if (root.anchorX > root.panelX + cardItem.width) return "right"
        if (root.anchorY < root.panelY) return "top"
        return "bottom"
    }
    readonly property real tailX: root.clamp(root.anchorX - root.panelX, 22, Math.max(22, cardItem.width - 22))
    readonly property real tailY: root.clamp(root.anchorY - root.panelY, 22, Math.max(22, cardItem.height - 22))

    onWidthChanged: if (opened) { bubbleCanvas.requestPaint(); backdropTimer.restart() }
    onHeightChanged: if (opened) { bubbleCanvas.requestPaint(); backdropTimer.restart() }
    onTailSideChanged: if (opened) { bubbleCanvas.requestPaint(); backdropTimer.restart() }
    onTailXChanged: if (opened) { bubbleCanvas.requestPaint(); backdropTimer.restart() }
    onTailYChanged: if (opened) { bubbleCanvas.requestPaint(); backdropTimer.restart() }
    onStageChanged: if (opened) { bubbleCanvas.requestPaint(); backdropTimer.restart() }
    onBackdropUrlChanged: bubbleCanvas.requestPaint()

    Item {
        id: cardItem
        x: root.panelX
        y: root.panelY
        width: root.panelWidth
        height: col.implicitHeight + 24
        opacity: root.opened ? 1.0 : 0.0
        scale: root.opened || FinnTheme.reducedMotion ? 1.0 : 0.97
        transformOrigin: Item.TopLeft

        onHeightChanged: if (root.opened) { bubbleCanvas.requestPaint(); backdropTimer.restart() }
        onWidthChanged: if (root.opened) { bubbleCanvas.requestPaint(); backdropTimer.restart() }

        Behavior on opacity {
            NumberAnimation { duration: FinnTheme.reducedMotion ? 60 : (root.opened ? 120 : 90); easing.type: Easing.OutCubic }
        }
        Behavior on scale {
            enabled: !FinnTheme.reducedMotion
            NumberAnimation { duration: 130; easing.type: Easing.OutCubic }
        }

        // Shadow only: the visible silhouette (rounded rect + tail) is one
        // continuous path below so the outline flows around the tail.
        FinnSquircle {
            anchors.fill: parent
            radius: FinnTheme.radiusLg
            color: "transparent"
            borderWidth: 0
            shadow: true
            shadowAlpha: FinnTheme.dark ? 44 : 22
            specularRim: false
        }

        // Blurred window content behind the bubble (snapshotted before opening).
        Image {
            visible: root.backdropUrl.length > 0
            x: -12
            y: -12
            width: cardItem.width + 24
            height: cardItem.height + 24
            source: root.backdropUrl
            fillMode: Image.Stretch
            cache: false
            smooth: true
        }

        // Bubble surface: frosted fill + hairline border incl. the speech tail.
        Canvas {
            id: bubbleCanvas
            x: -12
            y: -12
            width: cardItem.width + 24
            height: cardItem.height + 24
            onPaint: {
                var ctx = getContext("2d")
                ctx.clearRect(0, 0, width, height)
                ctx.save()
                ctx.translate(12, 12)
                root.buildBubblePath(ctx, cardItem.width, cardItem.height,
                    FinnTheme.radiusLg, root.tailSide, root.tailX, root.tailY)
                ctx.fillStyle = root.toCss(root.surfaceColor)
                ctx.fill()
                ctx.strokeStyle = root.toCss(FinnTheme.hair)
                ctx.lineWidth = 0.75
                ctx.lineJoin = "round"
                ctx.stroke()
                ctx.restore()
            }
        }

        // Absorb clicks on the card so they never dismiss the bubble.
        MouseArea {
            anchors.fill: parent
            acceptedButtons: Qt.LeftButton | Qt.RightButton
            onPressed: function(mouse) { mouse.accepted = true }
        }

        Column {
            id: col
            x: 12
            y: 12
            width: parent.width - 24
            spacing: 6

            // ---------- tools: Describe / Ask field ----------
            Rectangle {
                id: toolsField
                visible: root.stage === "tools"
                width: parent.width
                height: 30
                radius: FinnTheme.radiusMd
                color: root.recessColor

                Row {
                    anchors.fill: parent
                    anchors.leftMargin: 9
                    anchors.rightMargin: 9
                    spacing: 7

                    FinnIcon {
                        name: "deepsystem"
                        size: 14
                        tint: root.tint
                        anchors.verticalCenter: parent.verticalCenter
                    }

                    Item {
                        width: parent.width - 20
                        height: parent.height

                        TextInput {
                            id: mainInput
                            anchors.fill: parent
                            verticalAlignment: TextInput.AlignVCenter
                            color: FinnTheme.ink
                            selectionColor: FinnTheme.withAlpha(root.tint, 0.30)
                            selectedTextColor: FinnTheme.ink
                            font.family: FinnTheme.fontFamily
                            font.pixelSize: 13
                            selectByMouse: true
                            clip: true
                            onAccepted: root.submitToolsInput()
                            Keys.onEscapePressed: function(event) { event.accepted = true; root.close() }
                        }

                        Text {
                            visible: mainInput.text.length === 0
                            anchors.verticalCenter: parent.verticalCenter
                            text: root.editable
                                ? qsTranslate("FinnOS", "Describe your change")
                                : qsTranslate("FinnOS", "Ask about this text…")
                            textFormat: Text.PlainText
                            color: FinnTheme.mute
                            font.family: FinnTheme.fontFamily
                            font.pixelSize: 13
                        }
                    }
                }
            }

            // ---------- tools: Proofread / Rewrite tiles ----------
            Row {
                visible: root.stage === "tools" && root.editable
                width: parent.width
                spacing: 6

                Repeater {
                    model: root.primaryActions

                    delegate: Item {
                        id: bigTile
                        required property var modelData
                        width: (col.width - 6) / 2
                        height: 46

                        Rectangle {
                            anchors.fill: parent
                            radius: FinnTheme.radiusMd
                            color: bigMa.containsMouse ? FinnTheme.surfacePressed : root.recessColor
                        }

                        Column {
                            anchors.centerIn: parent
                            spacing: 3

                            FinnIcon {
                                anchors.horizontalCenter: parent.horizontalCenter
                                name: bigTile.modelData.icon
                                size: 18
                                tint: FinnTheme.ink
                            }

                            Text {
                                anchors.horizontalCenter: parent.horizontalCenter
                                text: bigTile.modelData.label
                                textFormat: Text.PlainText
                                color: FinnTheme.ink
                                font.family: FinnTheme.fontFamily
                                font.pixelSize: 13
                                font.weight: Font.Medium
                            }
                        }

                        MouseArea {
                            id: bigMa
                            anchors.fill: parent
                            hoverEnabled: true
                            cursorShape: Qt.PointingHandCursor
                            onClicked: root.runAction(bigTile.modelData.id, bigTile.modelData.label)
                        }
                    }
                }
            }

            // ---------- tools: tones (contiguous, no spacing) ----------
            Column {
                visible: root.stage === "tools" && root.editable
                width: parent.width
                spacing: 0

                Repeater {
                    model: root.toneActions

                    delegate: ActionRow {
                        required property var modelData
                        label: modelData.label
                        iconName: modelData.icon
                        onTriggered: root.handleAction(modelData.id, modelData.label)
                    }
                }
            }

            Hairline { visible: root.stage === "tools" && root.editable }

            // ---------- tools: Summary / Key Points / Table / List ----------
            Column {
                visible: root.stage === "tools"
                width: parent.width
                spacing: 0

                Repeater {
                    model: root.formatActions

                    delegate: ActionRow {
                        required property var modelData
                        label: modelData.label
                        iconName: modelData.icon
                        onTriggered: root.handleAction(modelData.id, modelData.label)
                    }
                }
            }

            // ---------- tools: Translate / Ask FinnIntelligence tiles ----------
            Row {
                visible: root.stage === "tools"
                width: parent.width
                spacing: 6

                Repeater {
                    model: root.extraActions

                    delegate: Rectangle {
                        id: extraTile
                        required property var modelData
                        // The Ask tile carries the FinnIntelligence name, so it
                        // gets the wider share; Translate keeps a compact tile.
                        width: extraTile.modelData.id === "ask_entry" ? 162 : col.width - 6 - 162
                        height: 26
                        radius: FinnTheme.radiusSm + 1
                        color: tileMa.containsMouse ? FinnTheme.surfacePressed : root.recessColor

                        Row {
                            anchors.centerIn: parent
                            spacing: 5

                            FinnIcon {
                                name: extraTile.modelData.icon
                                size: 13
                                tint: FinnTheme.dim
                                anchors.verticalCenter: parent.verticalCenter
                            }

                            Text {
                                text: extraTile.modelData.label
                                textFormat: Text.PlainText
                                color: FinnTheme.ink
                                font.family: FinnTheme.fontFamily
                                font.pixelSize: 12
                                font.weight: Font.Medium
                                anchors.verticalCenter: parent.verticalCenter
                            }
                        }

                        MouseArea {
                            id: tileMa
                            anchors.fill: parent
                            hoverEnabled: true
                            cursorShape: Qt.PointingHandCursor
                            onClicked: root.handleAction(extraTile.modelData.id, extraTile.modelData.label)
                        }
                    }
                }
            }

            // ---------- result header ----------
            Item {
                visible: root.stage === "result"
                width: parent.width
                height: 18

                FinnIcon {
                    id: resOrb
                    name: "deepsystem"
                    size: 16
                    tint: root.tint
                    anchors.verticalCenter: parent.verticalCenter
                }

                Text {
                    anchors.left: resOrb.right
                    anchors.leftMargin: 6
                    anchors.verticalCenter: parent.verticalCenter
                    text: root.activeLabel
                    textFormat: Text.PlainText
                    color: FinnTheme.ink
                    font.family: FinnTheme.fontFamily
                    font.pixelSize: 13
                    font.weight: Font.Medium
                }

                Item {
                    width: 18
                    height: 18
                    anchors.right: parent.right
                    anchors.verticalCenter: parent.verticalCenter

                    FinnIcon {
                        anchors.centerIn: parent
                        name: "ds-close"
                        size: 12
                        tint: FinnTheme.mute
                    }

                    MouseArea {
                        anchors.fill: parent
                        cursorShape: Qt.PointingHandCursor
                        onClicked: root.close()
                    }
                }
            }

            // ---------- result body ----------
            Column {
                visible: root.stage === "result"
                width: parent.width
                spacing: 6

                Text {
                    visible: root.busy
                    text: qsTranslate("FinnOS", "Writing…")
                    textFormat: Text.PlainText
                    color: root.tint
                    font.family: FinnTheme.fontFamily
                    font.pixelSize: 13
                }

                Text {
                    visible: !root.busy && root.errorText.length > 0
                    width: parent.width
                    text: root.errorText
                    textFormat: Text.PlainText
                    wrapMode: Text.Wrap
                    color: FinnTheme.danger
                    font.family: FinnTheme.fontFamily
                    font.pixelSize: 13
                }

                Item {
                    id: resultViewport
                    visible: !root.busy && root.errorText.length === 0
                    width: parent.width
                    height: Math.min(bodyFlick.contentHeight, 206)
                    clip: true

                    Flickable {
                        id: bodyFlick
                        anchors.fill: parent
                        contentWidth: width
                        contentHeight: bodyText.implicitHeight
                        interactive: contentHeight > height
                        boundsBehavior: Flickable.StopAtBounds
                        flickableDirection: Flickable.VerticalFlick

                        TextEdit {
                            id: bodyText
                            width: bodyFlick.width - 6
                            text: root.showOriginal ? root.sourceText : root.answer
                            // Results are Markdown: tables, lists, headings and bold render.
                            textFormat: root.showOriginal ? TextEdit.PlainText : TextEdit.MarkdownText
                            wrapMode: TextEdit.Wrap
                            readOnly: true
                            selectByMouse: true
                            color: FinnTheme.ink
                            selectionColor: FinnTheme.withAlpha(root.tint, 0.30)
                            selectedTextColor: FinnTheme.ink
                            font.family: FinnTheme.fontFamily
                            font.pixelSize: 13
                        }
                    }

                    Rectangle {
                        visible: bodyFlick.contentHeight > resultViewport.height + 1
                        anchors.bottom: parent.bottom
                        width: parent.width
                        height: 44
                        gradient: Gradient {
                            GradientStop { position: 0.0; color: FinnTheme.withAlpha(root.surfaceBase, 0.0) }
                            GradientStop { position: 0.6; color: FinnTheme.withAlpha(root.surfaceBase, 0.88) }
                            GradientStop { position: 1.0; color: FinnTheme.withAlpha(root.surfaceBase, 0.95) }
                        }
                    }

                    FinnIcon {
                        visible: bodyFlick.contentHeight > resultViewport.height + 1
                        anchors.horizontalCenter: parent.horizontalCenter
                        anchors.bottom: parent.bottom
                        anchors.bottomMargin: 2
                        name: "ds-chevron-down"
                        size: 12
                        tint: FinnTheme.mute
                    }
                }
            }

            Hairline { visible: root.stage === "result" }

            // ---------- result actions ----------
            Item {
                visible: root.stage === "result"
                width: parent.width
                height: 28

                Row {
                    anchors.left: parent.left
                    anchors.verticalCenter: parent.verticalCenter
                    spacing: 6

                    BubbleButton {
                        visible: root.editable && !root.busy && root.errorText.length === 0
                        label: root.showOriginal ? qsTranslate("FinnOS", "Result") : qsTranslate("FinnOS", "Original")
                        kind: "ghost"
                        onClicked: root.showOriginal = !root.showOriginal
                    }

                    BubbleButton {
                        visible: !root.busy && root.errorText.length === 0
                        label: root.copied ? qsTranslate("FinnOS", "Copied") : qsTranslate("FinnOS", "Copy")
                        kind: "soft"
                        onClicked: root.copyText(root.showOriginal ? root.sourceText : root.answer)
                    }
                }

                BubbleButton {
                    visible: root.editable && !root.busy && root.errorText.length === 0
                    anchors.right: parent.right
                    anchors.verticalCenter: parent.verticalCenter
                    label: qsTranslate("FinnOS", "Replace")
                    kind: "primary"
                    onClicked: root.applyResult()
                }

                BubbleButton {
                    visible: !root.editable && !root.busy && root.errorText.length === 0
                    anchors.right: parent.right
                    anchors.verticalCenter: parent.verticalCenter
                    label: qsTranslate("FinnOS", "Open FinnIntelligence")
                    kind: "primary"
                    onClicked: root.openInApp()
                }
            }

            // ---------- ask header ----------
            Item {
                visible: root.stage === "ask"
                width: parent.width
                height: 18

                FinnIcon {
                    id: askOrb
                    name: "deepsystem"
                    size: 16
                    tint: root.tint
                    anchors.verticalCenter: parent.verticalCenter
                }

                Text {
                    anchors.left: askOrb.right
                    anchors.leftMargin: 6
                    anchors.verticalCenter: parent.verticalCenter
                    text: qsTranslate("FinnOS", "Ask FinnIntelligence")
                    textFormat: Text.PlainText
                    color: FinnTheme.ink
                    font.family: FinnTheme.fontFamily
                    font.pixelSize: 13
                    font.weight: Font.Medium
                }

                Item {
                    width: 18
                    height: 18
                    anchors.right: parent.right
                    anchors.verticalCenter: parent.verticalCenter

                    FinnIcon {
                        anchors.centerIn: parent
                        name: "ds-close"
                        size: 12
                        tint: FinnTheme.mute
                    }

                    MouseArea {
                        anchors.fill: parent
                        cursorShape: Qt.PointingHandCursor
                        onClicked: root.close()
                    }
                }
            }

            // ---------- ask body ----------
            Column {
                visible: root.stage === "ask"
                width: parent.width
                spacing: 6

                Rectangle {
                    width: parent.width
                    height: quoteText.implicitHeight + 14
                    radius: FinnTheme.radiusMd
                    color: root.recessColor

                    Text {
                        id: quoteText
                        x: 7
                        y: 7
                        width: parent.width - 14
                        text: "“" + root.sourceText.trim() + "”"
                        textFormat: Text.PlainText
                        wrapMode: Text.Wrap
                        maximumLineCount: 2
                        elide: Text.ElideRight
                        color: FinnTheme.dim
                        font.family: FinnTheme.fontFamily
                        font.pixelSize: 11
                    }
                }

                Item {
                    visible: root.question.length > 0
                    width: parent.width
                    height: qBubble.height

                    Rectangle {
                        id: qBubble
                        anchors.right: parent.right
                        width: qText.width + 18
                        height: qText.implicitHeight + 10
                        radius: 10
                        color: root.tintSoft

                        Text {
                            id: qText
                            x: 9
                            y: 5
                            width: Math.min(qText.implicitWidth, parent.parent.width - 18)
                            text: root.question
                            textFormat: Text.PlainText
                            wrapMode: Text.Wrap
                            color: FinnTheme.ink
                            font.family: FinnTheme.fontFamily
                            font.pixelSize: 12
                            font.weight: Font.Medium
                        }
                    }
                }

                Text {
                    visible: root.busy
                    text: qsTranslate("FinnOS", "Thinking…")
                    textFormat: Text.PlainText
                    color: root.tint
                    font.family: FinnTheme.fontFamily
                    font.pixelSize: 13
                }

                Text {
                    visible: !root.busy && root.errorText.length > 0
                    width: parent.width
                    text: root.errorText
                    textFormat: Text.PlainText
                    wrapMode: Text.Wrap
                    color: FinnTheme.danger
                    font.family: FinnTheme.fontFamily
                    font.pixelSize: 13
                }

                Item {
                    id: answerViewport
                    visible: !root.busy && root.errorText.length === 0 && root.answer.length > 0
                    width: parent.width
                    height: Math.min(answerFlick.contentHeight, 190)
                    clip: true

                    Flickable {
                        id: answerFlick
                        anchors.fill: parent
                        contentWidth: width
                        contentHeight: answerText.implicitHeight
                        interactive: contentHeight > height
                        boundsBehavior: Flickable.StopAtBounds
                        flickableDirection: Flickable.VerticalFlick

                        TextEdit {
                            id: answerText
                            width: answerFlick.width - 6
                            text: root.answer
                            textFormat: TextEdit.MarkdownText
                            wrapMode: TextEdit.Wrap
                            readOnly: true
                            selectByMouse: true
                            color: FinnTheme.ink
                            selectionColor: FinnTheme.withAlpha(root.tint, 0.30)
                            selectedTextColor: FinnTheme.ink
                            font.family: FinnTheme.fontFamily
                            font.pixelSize: 13
                        }
                    }

                    Rectangle {
                        visible: answerFlick.contentHeight > answerViewport.height + 1
                        anchors.bottom: parent.bottom
                        width: parent.width
                        height: 40
                        gradient: Gradient {
                            GradientStop { position: 0.0; color: FinnTheme.withAlpha(root.surfaceBase, 0.0) }
                            GradientStop { position: 0.6; color: FinnTheme.withAlpha(root.surfaceBase, 0.88) }
                            GradientStop { position: 1.0; color: FinnTheme.withAlpha(root.surfaceBase, 0.95) }
                        }
                    }

                    FinnIcon {
                        visible: answerFlick.contentHeight > answerViewport.height + 1
                        anchors.horizontalCenter: parent.horizontalCenter
                        anchors.bottom: parent.bottom
                        anchors.bottomMargin: 2
                        name: "ds-chevron-down"
                        size: 12
                        tint: FinnTheme.mute
                    }
                }
            }

            Hairline { visible: root.stage === "ask" }

            // ---------- ask actions ----------
            Item {
                visible: root.stage === "ask"
                width: parent.width
                height: 28

                BubbleButton {
                    visible: !root.busy && root.answer.length > 0
                    anchors.left: parent.left
                    anchors.verticalCenter: parent.verticalCenter
                    label: root.copied ? qsTranslate("FinnOS", "Copied") : qsTranslate("FinnOS", "Copy")
                    kind: "soft"
                    onClicked: root.copyText(root.answer)
                }

                BubbleButton {
                    anchors.right: parent.right
                    anchors.verticalCenter: parent.verticalCenter
                    label: qsTranslate("FinnOS", "Open FinnIntelligence")
                    kind: "primary"
                    onClicked: root.openInApp()
                }
            }

            // ---------- follow-up field (result + ask) ----------
            Rectangle {
                id: followField
                visible: root.stage !== "tools"
                width: parent.width
                height: 30
                radius: FinnTheme.radiusMd
                color: root.recessColor

                Row {
                    anchors.fill: parent
                    anchors.leftMargin: 9
                    anchors.rightMargin: 9
                    spacing: 7

                    FinnIcon {
                        name: "deepsystem"
                        size: 14
                        tint: root.tint
                        anchors.verticalCenter: parent.verticalCenter
                    }

                    Item {
                        width: parent.width - 20
                        height: parent.height

                        TextInput {
                            id: followInput
                            anchors.fill: parent
                            verticalAlignment: TextInput.AlignVCenter
                            color: FinnTheme.ink
                            selectionColor: FinnTheme.withAlpha(root.tint, 0.30)
                            selectedTextColor: FinnTheme.ink
                            font.family: FinnTheme.fontFamily
                            font.pixelSize: 13
                            selectByMouse: true
                            clip: true
                            onAccepted: root.submitFollowUp()
                            Keys.onEscapePressed: function(event) { event.accepted = true; root.close() }
                        }

                        Text {
                            visible: followInput.text.length === 0
                            anchors.verticalCenter: parent.verticalCenter
                            text: root.editable
                                ? qsTranslate("FinnOS", "Ask a follow-up…")
                                : qsTranslate("FinnOS", "Ask about this text…")
                            textFormat: Text.PlainText
                            color: FinnTheme.mute
                            font.family: FinnTheme.fontFamily
                            font.pixelSize: 13
                        }
                    }
                }
            }
        }
    }

    TextEdit {
        id: clipboardProxy
        visible: false
        width: 0
        height: 0
    }

    Timer {
        id: copiedReset
        interval: 1500
        onTriggered: root.copied = false
    }

    Timer {
        id: backdropTimer
        interval: 28
        repeat: false
        onTriggered: root.refreshBackdrop()
    }
}
