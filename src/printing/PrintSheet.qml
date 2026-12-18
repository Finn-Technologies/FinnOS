import QtQuick
import QtQuick.Controls
import FinnUI 1.0

Popup {
    id: sheet
    required property var host
    property bool waitingForWeb: false
    property bool refreshOnReturn: false
    property int webRequest: 0
    readonly property real contentScale: Math.max(0.5, Math.min(host.liveScale, host.width / 356, host.height / 270))
    readonly property real logicalWidth: host.width / contentScale
    readonly property bool compact: logicalWidth < 716 || host.isMobile
    readonly property bool touch: compact || host.isTablet
    readonly property int fieldHeight: touch ? 38 : 30
    readonly property int rowHeight: fieldHeight + 12
    readonly property bool hasPreview: proof.status === Image.Ready && PrintCtrl.selectedCount > 0
    readonly property bool canSubmit: hasPreview && !PrintCtrl.submitting && !PrintCtrl.refreshing && !waitingForWeb
    readonly property bool badRange: !PrintCtrl.preparing && PrintCtrl.pageCount > 0 && !PrintCtrl.selectedCount
    readonly property string problem: PrintCtrl.error || (badRange
        ? qsTranslate("FinnOS", "Enter pages from 1 to %1 in ascending order.").arg(PrintCtrl.pageCount)
        : proof.status === Image.Error ? qsTranslate("FinnOS", "Could not preview this page.") : "")

    parent: Overlay.overlay
    anchors.centerIn: parent
    width: Math.max(1, Math.round(Math.min(820, logicalWidth - (compact ? 12 : 48)) * contentScale))
    height: Math.max(1, Math.round(Math.min(compact ? 820 : 600, host.height / contentScale - (compact ? 12 : 32)) * contentScale))
    padding: 0
    modal: true
    dim: true
    focus: true
    closePolicy: PrintCtrl.submitting ? Popup.NoAutoClose : Popup.CloseOnEscape
    Overlay.modal: Rectangle { color: Qt.rgba(0, 0, 0, FinnTheme.dark ? 0.5 : 0.24) }
    background: FinnGlassPanel {
        fillColor: FinnTheme.bone
        radius: FinnTheme.radiusLg
        outerShadow: true
        borderColor: FinnTheme.hair
        specularRim: false
    }

    function showFile(path, current = 1, rotation = 0, flipH = false, flipV = false) {
        if (visible) return
        PrintCtrl.openFile(path, current, rotation, flipH, flipV)
        open()
    }

    function showNote(title, text, markdown, code) {
        if (visible) return
        PrintCtrl.openNote(title, text, markdown, code)
        open()
    }

    function showWeb(view) {
        if (visible || !view) return
        const request = ++webRequest
        const title = view.title
        waitingForWeb = true
        open()
        view.printToPdf(function(bytes) {
            if (request !== webRequest || !visible) return
            waitingForWeb = false
            PrintCtrl.openWeb(title, bytes)
        })
    }

    onAboutToShow: {
        settings.contentY = 0
        devices.pdfOnly = false
        refreshOnReturn = false
        copies.text = "1"
        pageMode.currentIndex = 0
        range.text = ""
        duplex.currentIndex = 0
    }
    onClosed: {
        largePreview.close()
        ++webRequest
        waitingForWeb = false
        PrintCtrl.clear()
    }
    Connections {
        target: sheet.host
        function onActiveChanged() {
            if (!sheet.visible || !sheet.refreshOnReturn || !sheet.host.active) return
            sheet.refreshOnReturn = false
            PrintCtrl.refresh(false, devices.pdfOnly)
        }
        function onClosing(event) {
            if (!sheet.visible) return
            event.accepted = false
            if (largePreview.visible) largePreview.close()
            else if (!PrintCtrl.submitting) sheet.close()
        }
    }
    Connections {
        target: PrintCtrl
        function onFinished(message) {
            sheet.close()
            sheet.host.showToast(message, "success")
        }
        function onDeviceChanged() {
            duplex.currentIndex = 0
            if (Number(copies.text) > PrintCtrl.maxCopies) copies.text = "1"
        }
    }

    component LabelText: Text {
        textFormat: Text.PlainText
        color: FinnTheme.ink
        font.family: FinnTheme.fontFamily
        font.pixelSize: sheet.touch ? 15 : 13
        elide: Text.ElideRight
        verticalAlignment: Text.AlignVCenter
    }

    component Group: Rectangle {
        default property alias rows: stack.data
        width: parent.width
        height: stack.implicitHeight + 4
        radius: FinnTheme.radiusMd
        color: FinnTheme.tile
        border.color: FinnTheme.hairSoft
        Column {
            id: stack
            x: 13
            y: 2
            width: parent.width - 26
        }
    }

    component Setting: Item {
        id: setting
        property string label
        property bool divider: true
        property bool fitLabel: false
        default property alias controls: field.data
        width: parent.width
        height: sheet.rowHeight
        LabelText {
            id: fieldLabel
            text: setting.label
            anchors.left: parent.left
            anchors.right: field.left
            anchors.rightMargin: 6
            anchors.verticalCenter: parent.verticalCenter
        }
        Item {
            id: field
            width: setting.fitLabel ? parent.width - fieldLabel.implicitWidth - 14 : parent.width * 0.65
            height: sheet.fieldHeight
            anchors.right: parent.right
            anchors.verticalCenter: parent.verticalCenter
        }
        FinnDivider {
            visible: setting.divider
            width: parent.width
            anchors.bottom: parent.bottom
        }
    }

    component Picker: ComboBox {
        id: picker
        property bool deviceList: false
        width: parent.width
        height: sheet.fieldHeight
        font.family: FinnTheme.fontFamily
        font.pixelSize: sheet.touch ? 14 : 13
        leftPadding: 10
        rightPadding: enabled ? 26 : 10
        contentItem: LabelText {
            text: picker.displayText
            font: picker.font
            color: picker.enabled ? FinnTheme.ink : FinnTheme.dim
        }
        background: Rectangle {
            radius: FinnTheme.radiusSm
            color: picker.down ? FinnTheme.surfacePressed : picker.hovered ? FinnTheme.surfaceHover : FinnTheme.surfaceInput
            border.width: picker.visualFocus ? 2 : 0
            border.color: FinnTheme.accent
        }
        indicator: FinnIcon {
            visible: picker.enabled
            name: "chevrons-up-down"
            size: 16
            tint: FinnTheme.dim
            anchors.right: parent.right
            anchors.rightMargin: 6
            anchors.verticalCenter: parent.verticalCenter
        }
        delegate: ItemDelegate {
            id: choice
            required property int index
            readonly property var device: picker.deviceList ? picker.model[index] : null
            readonly property string details: device && device.name
                ? [device.location || device.name, device.state].filter(Boolean).join("  ·  ") : ""
            width: picker.popup.availableWidth
            height: (sheet.touch ? 42 : 32) + (details ? 16 : 0)
            highlighted: index === picker.highlightedIndex
            Accessible.name: picker.textAt(index) + (details ? ", " + details : "")
            background: Rectangle {
                radius: FinnTheme.radiusXs
                color: choice.highlighted ? FinnTheme.surfaceHover : "transparent"
            }
            contentItem: Item {
                Column {
                    width: parent.width
                    anchors.verticalCenter: parent.verticalCenter
                    LabelText {
                        width: parent.width
                        text: picker.textAt(choice.index)
                        font: picker.font
                        color: choice.index === picker.currentIndex ? FinnTheme.on : FinnTheme.ink
                    }
                    LabelText {
                        width: parent.width
                        visible: !!choice.details
                        text: choice.details
                        font.pixelSize: 12
                        color: FinnTheme.dim
                    }
                }
            }
        }
        popup: Popup {
            y: picker.height + 3
            width: picker.deviceList ? picker.parent.width : picker.width
            padding: 4
            margins: 8
            implicitHeight: Math.min(list.contentHeight + 8, sheet.host.height - 32, 278)
            contentItem: ListView {
                id: list
                clip: true
                implicitHeight: contentHeight
                model: picker.popup.visible ? picker.delegateModel : null
                currentIndex: picker.highlightedIndex
                boundsBehavior: Flickable.StopAtBounds
                ScrollIndicator.vertical: ScrollIndicator {}
            }
            background: FinnGlassPanel {
                fillColor: FinnTheme.tile
                borderColor: FinnTheme.hair
                radius: FinnTheme.radiusMd
                outerShadow: true
                specularRim: false
            }
        }
    }

    component Entry: TextField {
        height: sheet.fieldHeight
        selectByMouse: true
        leftPadding: 8
        rightPadding: 8
        color: FinnTheme.ink
        placeholderTextColor: FinnTheme.mute
        selectionColor: FinnTheme.accent
        selectedTextColor: FinnTheme.fill
        font.family: FinnTheme.fontFamily
        font.pixelSize: sheet.touch ? 15 : 13
        background: Rectangle {
            color: FinnTheme.surfaceInput
            radius: FinnTheme.radiusSm
            border.width: parent.activeFocus ? 2 : 1
            border.color: parent.activeFocus ? FinnTheme.accent : FinnTheme.hairSoft
        }
    }

    component Action: FinnButton {
        id: action
        Accessible.name: text
        Accessible.role: Accessible.Button
        Accessible.onPressAction: if (enabled) clicked()
        implicitHeight: sheet.touch ? 38 : 30
        implicitWidth: Math.max(80, labelMeasure.advanceWidth + 30)
        TextMetrics { id: labelMeasure; text: action.text; font.family: FinnTheme.fontFamily; font.pixelSize: 13 }
    }

    component Pager: Row {
        spacing: 8
        visible: PrintCtrl.selectedCount > 0
        FinnIconButton {
            iconName: "arrow-left"
            buttonSize: sheet.fieldHeight
            iconSize: 17
            enabled: !PrintCtrl.submitting && PrintCtrl.previewIndex > 0
            tooltipText: qsTranslate("FinnOS", "Previous page")
            Accessible.name: tooltipText
            onClicked: PrintCtrl.previewIndex--
        }
        LabelText {
            anchors.verticalCenter: parent.verticalCenter
            text: qsTranslate("FinnOS", "Page %1 of %2").arg(PrintCtrl.previewPage).arg(PrintCtrl.pageCount)
            font.pixelSize: 13
            color: FinnTheme.dim
        }
        FinnIconButton {
            iconName: "arrow-right"
            buttonSize: sheet.fieldHeight
            iconSize: 17
            enabled: !PrintCtrl.submitting && PrintCtrl.previewIndex + 1 < PrintCtrl.selectedCount
            tooltipText: qsTranslate("FinnOS", "Next page")
            Accessible.name: tooltipText
            onClicked: PrintCtrl.previewIndex++
        }
    }

    component Submit: Action {
        text: PrintCtrl.submitting ? qsTranslate("FinnOS", "Sending…") : qsTranslate("FinnOS", "Print")
        variant: "primary"
        enabled: sheet.canSubmit && PrintCtrl.canPrint && copies.acceptableInput
        onClicked: PrintCtrl.print(Number(copies.text), duplex.currentIndex)
    }
    component Dismiss: Action {
        text: qsTranslate("FinnOS", "Cancel")
        enabled: !PrintCtrl.submitting
        variant: sheet.compact ? "ghost" : "secondary"
        onClicked: sheet.close()
    }

    // Overlay coordinates are in window units. Scaling the Popup itself
    // makes Qt constrain an already-scaled rectangle a second time.
    contentItem: Item {
        Item {
            id: surface
            width: parent.width / sheet.contentScale
            height: parent.height / sheet.contentScale
            scale: sheet.contentScale
            transformOrigin: Item.TopLeft

            Item {
                id: header
                width: parent.width
                height: sheet.touch ? 60 : 52

                Row {
                    visible: !sheet.compact
                    x: 20
                    anchors.verticalCenter: parent.verticalCenter
                    spacing: 10
                    FinnIcon {
                        name: "printer"
                        size: 20
                        tint: FinnTheme.ink
                        anchors.verticalCenter: parent.verticalCenter
                    }
                    LabelText {
                        text: qsTranslate("FinnOS", "Print")
                        font.pixelSize: 17
                        font.weight: Font.DemiBold
                    }
                }
                LabelText {
                    anchors.centerIn: parent
                    width: Math.max(0, parent.width - 232)
                    horizontalAlignment: Text.AlignHCenter
                    text: sheet.compact ? qsTranslate("FinnOS", "Options") : PrintCtrl.title
                    color: sheet.compact ? FinnTheme.ink : FinnTheme.dim
                    font.weight: Font.Medium
                    elide: Text.ElideMiddle
                }
                Dismiss {
                    visible: sheet.compact
                    x: 8
                    anchors.verticalCenter: parent.verticalCenter
                }
                Submit {
                    visible: sheet.compact
                    anchors.right: parent.right
                    anchors.rightMargin: 12
                    anchors.verticalCenter: parent.verticalCenter
                }
                FinnDivider { width: parent.width; anchors.bottom: parent.bottom }
            }

            Item {
                id: body
                anchors.top: header.bottom
                anchors.bottom: status.top
                width: parent.width
                readonly property int previewWidth: sheet.compact ? 0 : Math.floor(width * 0.448)

                Flickable {
                    id: settings
                    x: body.previewWidth
                    width: parent.width - x
                    height: parent.height
                    clip: true
                    contentWidth: width
                    contentHeight: form.y + form.implicitHeight + (sheet.compact ? pagePreview.height + 14 : 0) + 14
                    boundsBehavior: Flickable.StopAtBounds
                    ScrollBar.vertical: ScrollBar {}
                    Column {
                        id: form
                        x: sheet.compact ? 12 : 18
                        y: 14
                        width: settings.width - x * 2
                        spacing: 12
                        enabled: !PrintCtrl.submitting && !sheet.waitingForWeb

                        Group {
                            Setting {
                                label: qsTranslate("FinnOS", "Printer")
                                divider: false
                                fitLabel: sheet.compact || width < 364
                                Picker {
                                    id: devices
                                    property bool pdfOnly: false
                                    deviceList: true
                                    width: parent.width - refresh.width - printerSettings.width - 4
                                    model: PrintCtrl.printers.length
                                        ? Array.from(PrintCtrl.printers).concat([{ label: qsTranslate("FinnOS", "PDF only") }]) : []
                                    textRole: "label"
                                    currentIndex: PrintCtrl.printerIndex >= 0 ? PrintCtrl.printerIndex : pdfOnly ? count - 1 : -1
                                    displayText: currentIndex >= 0 ? currentText
                                        : PrintCtrl.refreshing ? qsTranslate("FinnOS", "Searching…")
                                        : count ? qsTranslate("FinnOS", "Select printer") : qsTranslate("FinnOS", "PDF only")
                                    enabled: count > 0 && !PrintCtrl.refreshing
                                    Accessible.name: qsTranslate("FinnOS", "Printer")
                                    onActivated: (i) => {
                                        pdfOnly = i === count - 1
                                        PrintCtrl.selectPrinter(pdfOnly ? -1 : i)
                                    }
                                }
                                FinnIconButton {
                                    id: refresh
                                    iconName: "refresh"
                                    buttonSize: sheet.fieldHeight
                                    iconSize: 16
                                    anchors.right: printerSettings.left
                                    enabled: !PrintCtrl.refreshing
                                    tooltipText: qsTranslate("FinnOS", "Refresh printers")
                                    Accessible.name: tooltipText
                                    onClicked: PrintCtrl.refresh(false, devices.pdfOnly)
                                }
                                FinnIconButton {
                                    id: printerSettings
                                    iconName: "cog"
                                    buttonSize: sheet.fieldHeight
                                    iconSize: 16
                                    anchors.right: parent.right
                                    enabled: !PrintCtrl.refreshing
                                    tooltipText: qsTranslate("FinnOS", "Printer settings")
                                    Accessible.name: tooltipText
                                    onClicked: {
                                        sheet.refreshOnReturn = PrintCtrl.openPrinterSettings()
                                        if (!sheet.refreshOnReturn)
                                            sheet.host.showToast(qsTranslate("FinnOS", "Could not open Settings."), "error")
                                    }
                                }
                            }
                            LabelText {
                                visible: text.length > 0
                                width: parent.width
                                bottomPadding: 10
                                text: PrintCtrl.printerError || (!PrintCtrl.refreshing && !devices.count
                                    ? qsTranslate("FinnOS", "Connect a printer in Settings or save a PDF.") : "")
                                color: PrintCtrl.printerError ? FinnTheme.danger : FinnTheme.dim
                                wrapMode: Text.Wrap
                                font.pixelSize: 12
                            }
                        }

                        Group {
                            Setting {
                                visible: PrintCtrl.canPrint
                                label: qsTranslate("FinnOS", "Copies")
                                Row {
                                    anchors.right: parent.right
                                    spacing: 4
                                    FinnIconButton {
                                        iconName: "minus-sign"
                                        iconSize: 15
                                        buttonSize: sheet.fieldHeight
                                        enabled: copies.acceptableInput && Number(copies.text) > 1
                                        Accessible.name: qsTranslate("FinnOS", "Fewer copies")
                                        onClicked: copies.text = String(Number(copies.text) - 1)
                                    }
                                    Entry {
                                        id: copies
                                        width: 60
                                        text: "1"
                                        horizontalAlignment: TextInput.AlignHCenter
                                        inputMethodHints: Qt.ImhDigitsOnly
                                        validator: IntValidator { bottom: 1; top: PrintCtrl.maxCopies; locale: "C" }
                                        maximumLength: 4
                                        enabled: PrintCtrl.maxCopies > 1
                                        Accessible.name: qsTranslate("FinnOS", "Copies")
                                    }
                                    FinnIconButton {
                                        iconName: "plus"
                                        iconSize: 15
                                        buttonSize: sheet.fieldHeight
                                        enabled: copies.acceptableInput && Number(copies.text) < PrintCtrl.maxCopies
                                        Accessible.name: qsTranslate("FinnOS", "More copies")
                                        onClicked: copies.text = String(Number(copies.text) + 1)
                                    }
                                }
                            }
                            Setting {
                                label: qsTranslate("FinnOS", "Pages")
                                divider: rangeRow.visible
                                Picker {
                                    id: pageMode
                                    model: [PrintCtrl.pageCount > 1 ? qsTranslate("FinnOS", "All %1 pages").arg(PrintCtrl.pageCount)
                                                                     : qsTranslate("FinnOS", "All pages"),
                                            qsTranslate("FinnOS", "Current page (%1)").arg(PrintCtrl.currentPage),
                                            qsTranslate("FinnOS", "Range…")]
                                    enabled: PrintCtrl.pageCount > 1
                                    Accessible.name: qsTranslate("FinnOS", "Pages")
                                    onActivated: (i) => {
                                        PrintCtrl.setRange(i === 0 ? "" : i === 1 ? String(PrintCtrl.currentPage) : range.text || " ")
                                        if (i === 2) range.forceActiveFocus()
                                    }
                                }
                            }
                            Setting {
                                id: rangeRow
                                label: qsTranslate("FinnOS", "Range")
                                visible: pageMode.currentIndex === 2
                                divider: false
                                Entry {
                                    id: range
                                    width: parent.width
                                    maximumLength: 1024
                                    placeholderText: "1–3, 5, 8"
                                    Accessible.name: qsTranslate("FinnOS", "Page range")
                                    onTextEdited: PrintCtrl.setRange(text || " ")
                                }
                            }
                        }

                        Group {
                            Setting {
                                label: qsTranslate("FinnOS", "Paper size")
                                Picker {
                                    model: PrintCtrl.papers
                                    currentIndex: PrintCtrl.paperIndex
                                    enabled: count > 1 && !PrintCtrl.refreshing
                                    Accessible.name: qsTranslate("FinnOS", "Paper size")
                                    onActivated: (i) => PrintCtrl.paperIndex = i
                                }
                            }
                            Setting {
                                label: qsTranslate("FinnOS", "Orientation")
                                Row {
                                    anchors.fill: parent
                                    spacing: 4
                                    Repeater {
                                        model: [qsTranslate("FinnOS", "Portrait"), qsTranslate("FinnOS", "Landscape")]
                                        delegate: FinnButton {
                                            required property int index
                                            required property string modelData
                                            width: (parent.width - 4) / 2
                                            height: sheet.fieldHeight
                                            text: modelData
                                            checked: PrintCtrl.landscape === (index === 1)
                                            Accessible.name: text
                                            Accessible.role: Accessible.RadioButton
                                            Accessible.checked: checked
                                            Accessible.onPressAction: if (enabled) clicked()
                                            onClicked: PrintCtrl.landscape = index === 1
                                        }
                                    }
                                }
                            }
                            Setting {
                                label: qsTranslate("FinnOS", "Scale")
                                divider: false
                                Picker {
                                    model: [qsTranslate("FinnOS", "Fit to page"), qsTranslate("FinnOS", "Actual size")]
                                    currentIndex: PrintCtrl.fit ? 0 : 1
                                    Accessible.name: qsTranslate("FinnOS", "Scale")
                                    onActivated: (i) => PrintCtrl.fit = i === 0
                                }
                            }
                        }
                        Group {
                            visible: !PrintCtrl.refreshing && (PrintCtrl.colors.length > 0 || PrintCtrl.sides.length > 0)
                            Setting {
                                id: colorsRow
                                label: qsTranslate("FinnOS", "Color")
                                visible: PrintCtrl.colors.length > 0
                                divider: sidesRow.visible
                                Picker {
                                    model: Array.from(PrintCtrl.colors, value => value === "color" ? qsTranslate("FinnOS", "Color")
                                        : value === "monochrome" ? qsTranslate("FinnOS", "Black & white")
                                        : qsTranslate("FinnOS", "Automatic"))
                                    currentIndex: PrintCtrl.colorIndex
                                    enabled: count > 1
                                    Accessible.name: qsTranslate("FinnOS", "Color")
                                    onActivated: (i) => PrintCtrl.colorIndex = i
                                }
                            }
                            Setting {
                                id: sidesRow
                                visible: PrintCtrl.sides.length > 0
                                label: qsTranslate("FinnOS", "Two-sided")
                                divider: false
                                Picker {
                                    id: duplex
                                    model: Array.from(PrintCtrl.sides, value => value === "two-sided-long-edge"
                                           ? qsTranslate("FinnOS", "Long edge") : value === "two-sided-short-edge"
                                           ? qsTranslate("FinnOS", "Short edge") : qsTranslate("FinnOS", "Off"))
                                    enabled: count > 1
                                    Accessible.name: qsTranslate("FinnOS", "Two-sided")
                                }
                            }
                        }
                    }
                }

                Item {
                    id: pagePreview
                    parent: sheet.compact ? settings.contentItem : body
                    y: sheet.compact ? form.y + form.implicitHeight + 14 : 0
                    width: sheet.compact ? settings.width : body.previewWidth
                    height: sheet.compact ? Math.max(270, Math.min(420, width)) : body.height

                    Rectangle {
                        anchors.fill: parent
                        color: FinnTheme.surfaceCanvas
                    }
                    FinnDivider {
                        visible: !sheet.compact
                        anchors.right: parent.right
                        height: parent.height
                        vertical: true
                    }
                    Item {
                        id: canvas
                        anchors.fill: parent
                        anchors.margins: 22
                        anchors.bottomMargin: 54
                        FinnSquircle {
                            visible: proof.status === Image.Ready
                            width: proof.paintedWidth + 28
                            height: proof.paintedHeight + 28
                            anchors.centerIn: parent
                            // Paper is white in either appearance.
                            color: "white"
                            radius: 1
                            shadow: true
                            shadowAlpha: FinnTheme.dark ? 80 : 42
                            shadowPadding: 14
                            borderColor: FinnTheme.hairSoft
                            borderWidth: 0.5
                            specularRim: false
                        }
                        Image {
                            id: proof
                            anchors.fill: parent
                            source: PrintCtrl.previewUrl
                            fillMode: Image.PreserveAspectFit
                            cache: false
                            asynchronous: true
                            mipmap: true
                            Accessible.name: qsTranslate("FinnOS", "Print preview")
                            Accessible.role: Accessible.Graphic
                        }
                        LabelText {
                            anchors.centerIn: parent
                            visible: sheet.waitingForWeb || PrintCtrl.preparing || proof.status === Image.Loading
                            text: qsTranslate("FinnOS", "Preparing preview…")
                            color: FinnTheme.dim
                        }
                        TapHandler {
                            onDoubleTapped: if (sheet.hasPreview && !PrintCtrl.submitting) largePreview.open()
                        }
                    }

                    Pager {
                        anchors.bottom: parent.bottom
                        anchors.bottomMargin: 10
                        anchors.horizontalCenter: parent.horizontalCenter
                    }
                    FinnIconButton {
                        anchors.right: parent.right
                        anchors.rightMargin: 12
                        anchors.bottom: parent.bottom
                        anchors.bottomMargin: 10
                        buttonSize: sheet.fieldHeight
                        iconName: "expand"
                        iconSize: 16
                        enabled: sheet.hasPreview && !PrintCtrl.submitting
                        tooltipText: qsTranslate("FinnOS", "Enlarge preview")
                        Accessible.name: tooltipText
                        onClicked: largePreview.open()
                    }
                }
            }

            Item {
                id: status
                anchors.bottom: footer.top
                x: 18
                width: parent.width - 36
                height: sheet.problem ? problemText.implicitHeight + 12 : 0
                LabelText {
                    id: problemText
                    text: sheet.problem
                    color: FinnTheme.danger
                    width: parent.width
                    anchors.verticalCenter: parent.verticalCenter
                    font.pixelSize: 13
                    wrapMode: Text.Wrap
                    maximumLineCount: 3
                }
            }

            Item {
                id: footer
                width: parent.width
                anchors.bottom: parent.bottom
                height: sheet.touch ? 62 : 56
                FinnDivider { width: parent.width }
                Action {
                    id: pdfAction
                    x: 18
                    anchors.verticalCenter: parent.verticalCenter
                    text: qsTranslate("FinnOS", "Save as PDF…")
                    enabled: sheet.canSubmit
                    onClicked: PrintCtrl.choosePdf(sheet.host)
                }
                LabelText {
                    anchors.left: pdfAction.right
                    anchors.leftMargin: 14
                    anchors.right: sheet.compact ? compactPreview.left : actions.left
                    anchors.rightMargin: 8
                    anchors.verticalCenter: parent.verticalCenter
                    visible: PrintCtrl.selectedCount > 0
                    text: PrintCtrl.selectedCount === 1 ? qsTranslate("FinnOS", "1 page")
                         : qsTranslate("FinnOS", "%1 pages").arg(PrintCtrl.selectedCount)
                    color: FinnTheme.dim
                    font.pixelSize: 12
                }
                Action {
                    id: compactPreview
                    anchors.right: parent.right
                    anchors.rightMargin: 14
                    anchors.verticalCenter: parent.verticalCenter
                    text: qsTranslate("FinnOS", "Preview")
                    visible: sheet.compact
                    enabled: sheet.hasPreview && !PrintCtrl.submitting
                    onClicked: largePreview.open()
                }
                Row {
                    id: actions
                    anchors.right: parent.right
                    anchors.rightMargin: 18
                    anchors.verticalCenter: parent.verticalCenter
                    spacing: 10
                    visible: !sheet.compact
                    Dismiss {}
                    Submit {}
                }
            }
        }
    }

    Popup {
        id: largePreview
        parent: Overlay.overlay
        anchors.centerIn: parent
        width: parent.width - 20
        height: parent.height - 20
        padding: 12
        modal: true
        focus: true
        background: Rectangle { color: FinnTheme.surfaceCanvas; radius: FinnTheme.radiusLg }
        contentItem: Item {
            Image {
                id: fullPage
                anchors.fill: parent
                anchors.bottomMargin: (sheet.fieldHeight + 14) * sheet.contentScale
                source: largePreview.visible ? PrintCtrl.previewUrl : ""
                fillMode: Image.PreserveAspectFit
                asynchronous: true
                cache: false
                Rectangle {
                    anchors.centerIn: parent
                    z: -1
                    width: parent.paintedWidth
                    height: parent.paintedHeight
                    color: "white"
                }
                TapHandler { onTapped: largePreview.close() }
            }
            Row {
                anchors.bottom: parent.bottom
                anchors.horizontalCenter: parent.horizontalCenter
                spacing: 16
                scale: Math.min(sheet.contentScale, parent.width / Math.max(1, implicitWidth))
                transformOrigin: Item.Bottom
                Pager {}
                Action {
                    text: qsTranslate("FinnOS", "Done")
                    onClicked: largePreview.close()
                }
            }
        }
    }
}
