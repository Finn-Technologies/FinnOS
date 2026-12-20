import QtQuick
import QtQuick.Layouts
import QtQuick.Window
import QtQuick.Pdf
import FinnUI 1.0

Item {
    id: root
    property bool consent: !ViewerCtrl.largePdf
    property bool locked: false
    property bool details: false
    property bool showSearch: false
    property bool wasMaximized: false
    property string fitMode: "width"
    readonly property bool ready: pdf.status === PdfDocument.Ready && pdf.pageCount > 0
    readonly property int currentPageNumber: pages.currentPage + 1
    property bool printSheetOpen: false
    readonly property bool fullscreen: Window.window.visibility === Window.FullScreen

    function toggleFullscreen() {
        const window = root.Window.window
        if (fullscreen) {
            if (wasMaximized) window.showMaximized()
            else window.showNormal()
        } else {
            wasMaximized = window.visibility === Window.Maximized
            window.showFullScreen()
        }
    }

    function applyFit() {
        if (!ready || pages.width <= 16 || pages.height <= 8) return
        if (fitMode === "width") pages.scaleToWidth(pages.width - 16, pages.height)
        else if (fitMode === "page") pages.scaleToPage(pages.width - 16, pages.height - 8)
    }

    function fit(mode) {
        fitMode = mode
        applyFit()
    }

    function zoom(factor) {
        fitMode = "manual"
        pages.renderScale = Math.min(5, Math.max(0.2, pages.renderScale * factor))
    }

    PdfDocument {
        id: pdf
        source: root.consent && ViewerCtrl.pdfError.length === 0 ? ViewerCtrl.currentUrl : ""
        onPasswordRequired: root.locked = true
        onStatusChanged: if (pdf.status === PdfDocument.Ready) {
            root.locked = false
            Qt.callLater(root.applyFit)
        }
    }

    Shortcut {
        sequences: [StandardKey.Copy]
        enabled: !root.printSheetOpen && root.ready && pages.selectedText.length > 0
        onActivated: ViewerCtrl.copyPdfSelection(pages.selectedText)
    }
    Shortcut {
        sequence: "F11"
        enabled: !root.printSheetOpen
        onActivated: root.toggleFullscreen()
    }
    Shortcut {
        sequence: "Escape"
        enabled: !root.printSheetOpen && (root.showSearch || root.fullscreen)
        onActivated: {
            if (root.showSearch) {
                search.text = ""
                root.showSearch = false
            } else if (root.fullscreen) {
                root.toggleFullscreen()
            }
        }
    }
    Shortcut {
        sequences: [StandardKey.Find]
        enabled: !root.printSheetOpen && root.ready
        onActivated: {
            root.showSearch = true
            Qt.callLater(function() { search.focusInput() })
        }
    }

    ColumnLayout {
        anchors.fill: parent
        spacing: 8

        // ---- Unified Compact PDF Toolbar ----
        Flow {
            Layout.fillWidth: true
            Layout.preferredHeight: implicitHeight
            spacing: 6

            FinnIconButton {
                iconName: "sidebar-toggle"
                buttonSize: 28
                iconSize: 15
                radius: FinnTheme.radiusSm
                enabled: root.ready
                opacity: enabled ? 1.0 : 0.35
                iconColor: thumbs.shown && root.ready ? FinnTheme.accent : FinnTheme.dim
                tooltipText: qsTr("Pages")
                onClicked: thumbs.shown = !thumbs.shown
            }

            // Compact Page Jumper
            Row {
                visible: root.ready
                height: 28
                spacing: 5

                FinnSquircle {
                    width: 48
                    height: 26
                    anchors.verticalCenter: parent.verticalCenter
                    radius: FinnTheme.radiusSm
                    color: FinnTheme.surfaceInput
                    borderColor: pageNumber.activeFocus ? FinnTheme.accent : FinnTheme.hairSoft
                    borderWidth: pageNumber.activeFocus ? 1 : 0.6
                    specularRim: false

                    TextInput {
                        id: pageNumber
                        anchors.fill: parent
                        anchors.leftMargin: 6
                        anchors.rightMargin: 6
                        horizontalAlignment: TextInput.AlignHCenter
                        verticalAlignment: TextInput.AlignVCenter
                        color: FinnTheme.ink
                        selectionColor: FinnTheme.accent
                        selectedTextColor: FinnTheme.fill
                        selectByMouse: true
                        font.family: FinnTheme.fontMono
                        font.pixelSize: 11
                        Accessible.name: qsTr("Jump to page")
                        validator: IntValidator { bottom: 1; top: Math.max(1, pdf.pageCount) }
                        Binding {
                            target: pageNumber
                            property: "text"
                            value: String(pages.currentPage + 1)
                            when: !pageNumber.activeFocus
                        }
                        onAccepted: if (acceptableInput) {
                            pages.goToPage(Number(text) - 1)
                            pages.forceActiveFocus()
                        }

                        MouseArea {
                            anchors.fill: parent
                            acceptedButtons: Qt.RightButton
                            onPressed: function(mouse) {
                                mouse.accepted = true
                                var w = root.Window.window
                                if (!w || typeof w.textContextMenuItems !== "function") return
                                pageNumber.forceActiveFocus()
                                w.showContextMenuFor(this, mouse.x, mouse.y,
                                    w.textContextMenuItems(pageNumber), function(act) {
                                        w.handleTextContextAction(act, pageNumber)
                                    })
                            }
                        }
                    }
                }

                Text {
                    text: "/ " + pdf.pageCount
                    color: FinnTheme.mute
                    font.family: FinnTheme.fontMono
                    font.pixelSize: 11
                    anchors.verticalCenter: parent.verticalCenter
                }
            }

            // Zoom Controls
            Row {
                height: 28
                spacing: 2

                FinnIconButton {
                    iconName: "zoom-out"
                    buttonSize: 28
                    iconSize: 14
                    radius: FinnTheme.radiusSm
                    enabled: root.ready && pages.renderScale > 0.2
                    opacity: enabled ? 1.0 : 0.35
                    tooltipText: qsTr("Zoom Out")
                    onClicked: root.zoom(1 / 1.25)
                }

                Text {
                    width: 44
                    height: 28
                    horizontalAlignment: Text.AlignHCenter
                    verticalAlignment: Text.AlignVCenter
                    text: Math.round(pages.renderScale * 100) + "%"
                    color: root.ready ? FinnTheme.dim : FinnTheme.mute
                    font.family: FinnTheme.fontMono
                    font.pixelSize: 11
                }

                FinnIconButton {
                    iconName: "zoom-in"
                    buttonSize: 28
                    iconSize: 14
                    radius: FinnTheme.radiusSm
                    enabled: root.ready && pages.renderScale < 5
                    opacity: enabled ? 1.0 : 0.35
                    tooltipText: qsTr("Zoom In")
                    onClicked: root.zoom(1.25)
                }
            }

            // Fit Mode Segmented Track (Width / Page)
            FinnSquircle {
                width: fitRow.implicitWidth + 4
                height: 28
                radius: FinnTheme.radiusSm
                color: FinnTheme.surfaceCanvas
                borderColor: FinnTheme.hairSoft
                borderWidth: 0.6
                specularRim: false
                opacity: root.ready ? 1.0 : 0.45

                Row {
                    id: fitRow
                    anchors.centerIn: parent
                    spacing: 2

                    Repeater {
                        model: [
                            { id: "width", label: qsTr("Width") },
                            { id: "page", label: qsTr("Page") }
                        ]
                        delegate: FinnSquircle {
                            width: 48
                            height: 24
                            radius: 5
                            readonly property bool active: root.fitMode === modelData.id
                            color: active
                                ? (FinnTheme.dark ? FinnTheme.tileOn : FinnTheme.tile)
                                : (fMa.containsMouse ? FinnTheme.surfaceHover : "transparent")
                            borderColor: active ? FinnTheme.hairSoft : "transparent"
                            borderWidth: active ? 0.5 : 0
                            specularRim: false

                            Text {
                                anchors.centerIn: parent
                                text: modelData.label
                                color: active ? FinnTheme.ink : FinnTheme.mute
                                font.family: FinnTheme.fontFamily
                                font.pixelSize: 11
                                font.weight: active ? Font.Medium : Font.Normal
                            }

                            MouseArea {
                                id: fMa
                                anchors.fill: parent
                                enabled: root.ready
                                hoverEnabled: true
                                cursorShape: Qt.PointingHandCursor
                                onClicked: root.fit(modelData.id)
                            }
                        }
                    }
                }
            }

            FinnIconButton {
                iconName: "copy"
                buttonSize: 28
                iconSize: 14
                radius: FinnTheme.radiusSm
                enabled: root.ready && pages.selectedText.length > 0
                opacity: enabled ? 1.0 : 0.35
                tooltipText: qsTr("Copy Selection")
                onClicked: ViewerCtrl.copyPdfSelection(pages.selectedText)
            }

            FinnIconButton {
                iconName: "search-01"
                buttonSize: 28
                iconSize: 14
                radius: FinnTheme.radiusSm
                enabled: root.ready
                opacity: enabled ? 1.0 : 0.35
                iconColor: root.showSearch ? FinnTheme.accent : FinnTheme.dim
                tooltipText: qsTr("Find")
                onClicked: {
                    root.showSearch = !root.showSearch
                    if (root.showSearch) Qt.callLater(function() { search.focusInput() })
                    else search.text = ""
                }
            }

            FinnIconButton {
                iconName: "info"
                buttonSize: 28
                iconSize: 14
                radius: FinnTheme.radiusSm
                iconColor: root.details ? FinnTheme.accent : FinnTheme.dim
                tooltipText: qsTr("Details")
                onClicked: root.details = !root.details
            }

            FinnIconButton {
                iconName: root.fullscreen ? "collapse" : "expand"
                buttonSize: 28
                iconSize: 14
                radius: FinnTheme.radiusSm
                tooltipText: root.fullscreen ? qsTr("Exit Fullscreen") : qsTr("Fullscreen")
                onClicked: root.toggleFullscreen()
            }
        }

        // ---- Quiet Collapsible Document Details Strip ----
        FinnSquircle {
            visible: root.details
            Layout.fillWidth: true
            Layout.preferredHeight: detailText.implicitHeight + 14
            radius: FinnTheme.radiusSm
            color: FinnTheme.surfaceCanvas
            borderColor: FinnTheme.hairSoft
            borderWidth: 0.6
            specularRim: false

            Text {
                id: detailText
                anchors.left: parent.left
                anchors.right: parent.right
                anchors.verticalCenter: parent.verticalCenter
                anchors.leftMargin: 10
                anchors.rightMargin: 10
                wrapMode: Text.Wrap
                color: FinnTheme.dim
                font.family: FinnTheme.fontFamily
                font.pixelSize: 11
                textFormat: Text.PlainText
                text: [
                    ViewerCtrl.currentName,
                    ViewerCtrl.fileSizeText,
                    root.ready ? qsTr("%1 pages").arg(pdf.pageCount) : "",
                    pdf.title,
                    pdf.author
                ].filter(Boolean).join("  ·  ")
            }
        }

        // ---- Collapsible Find Bar (Ctrl+F or Find icon) ----
        RowLayout {
            visible: root.ready && (root.showSearch || search.text.length > 0)
            Layout.fillWidth: true
            spacing: 6

            FinnSearchField {
                id: search
                Layout.fillWidth: true
                placeholderText: qsTr("Find in document")
                onAccepted: if (pages.searchModel.count > 0) pages.searchForward()
            }

            Text {
                visible: search.text.length > 0
                text: qsTr("%1 matches").arg(pages.searchModel.count)
                color: FinnTheme.mute
                font.family: FinnTheme.fontMono
                font.pixelSize: 11
            }

            FinnIconButton {
                iconName: "chevron-left"
                buttonSize: 28
                iconSize: 14
                radius: FinnTheme.radiusSm
                enabled: pages.searchModel.count > 0
                opacity: enabled ? 1.0 : 0.35
                tooltipText: qsTr("Previous Match")
                onClicked: pages.searchBack()
            }

            FinnIconButton {
                iconName: "chevron-right"
                buttonSize: 28
                iconSize: 14
                radius: FinnTheme.radiusSm
                enabled: pages.searchModel.count > 0
                opacity: enabled ? 1.0 : 0.35
                tooltipText: qsTr("Next Match")
                onClicked: pages.searchForward()
            }

            FinnIconButton {
                iconName: "x"
                buttonSize: 26
                iconSize: 13
                radius: FinnTheme.radiusSm
                iconColor: FinnTheme.mute
                tooltipText: qsTr("Close Find")
                onClicked: {
                    search.text = ""
                    root.showSearch = false
                }
            }
        }

        // ---- Main Reading Canvas + Thumbnail Rail ----
        FinnSquircle {
            Layout.fillWidth: true
            Layout.fillHeight: true
            color: FinnTheme.surfaceCanvas
            borderColor: FinnTheme.hairSoft
            borderWidth: 0.6
            radius: FinnTheme.radiusMd
            specularRim: false
            clip: true

            RowLayout {
                anchors.fill: parent
                spacing: 0

                Item {
                    visible: thumbs.shown && root.ready
                    Layout.preferredWidth: root.width < 600 ? 84 : 114
                    Layout.fillHeight: true

                    ListView {
                        id: thumbs
                        property bool shown: true
                        anchors.fill: parent
                        anchors.margins: 8
                        spacing: 10
                        clip: true
                        model: root.ready ? pdf.pageCount : 0
                        currentIndex: pages.currentPage
                        highlightRangeMode: ListView.ApplyRange

                        delegate: Item {
                            required property int index
                            readonly property bool isCurrent: index === pages.currentPage
                            width: ListView.view.width
                            height: width * 1.24 + 20

                            FinnSquircle {
                                anchors.top: parent.top
                                anchors.left: parent.left
                                anchors.right: parent.right
                                height: parent.width * 1.24
                                color: "#FFFFFF"
                                borderColor: isCurrent ? FinnTheme.accent : FinnTheme.hairSoft
                                borderWidth: isCurrent ? 2 : 0.6
                                radius: FinnTheme.radiusSm
                                specularRim: false
                                clip: true

                                PdfPageImage {
                                    anchors.fill: parent
                                    anchors.margins: 3
                                    document: pdf
                                    currentFrame: index
                                    sourceSize.width: 160
                                    asynchronous: true
                                    fillMode: Image.PreserveAspectFit
                                }
                            }

                            Rectangle {
                                anchors.horizontalCenter: parent.horizontalCenter
                                anchors.bottom: parent.bottom
                                width: Math.max(22, pageIdxTxt.implicitWidth + 10)
                                height: 16
                                radius: 8
                                color: isCurrent ? FinnTheme.accent : "transparent"

                                Text {
                                    id: pageIdxTxt
                                    anchors.centerIn: parent
                                    text: index + 1
                                    color: isCurrent ? FinnTheme.on : FinnTheme.mute
                                    font.family: FinnTheme.fontMono
                                    font.pixelSize: 10
                                    font.weight: isCurrent ? Font.Medium : Font.Normal
                                }
                            }

                            TapHandler { onTapped: pages.goToPage(index) }
                            Accessible.role: Accessible.Button
                            Accessible.name: qsTr("Page %1").arg(index + 1)
                            Accessible.onPressAction: pages.goToPage(index)
                        }
                    }

                    FinnDivider {
                        vertical: true
                        anchors.top: parent.top
                        anchors.bottom: parent.bottom
                        anchors.right: parent.right
                    }
                }

                Item {
                    Layout.fillWidth: true
                    Layout.fillHeight: true

                    PdfMultiPageView {
                        id: pages
                        anchors.fill: parent
                        visible: root.ready
                        document: pdf
                        searchString: search.text
                        onSelectedTextChanged: if (selectedText.length > 0) forceActiveFocus()
                        onWidthChanged: Qt.callLater(root.applyFit)
                        onHeightChanged: Qt.callLater(root.applyFit)
                    }

                    MouseArea {
                        anchors.fill: parent
                        acceptedButtons: Qt.RightButton
                        enabled: root.ready
                        onPressed: function(mouse) {
                            mouse.accepted = true
                            var selection = pages.selectedText || ""
                            if (selection.trim().length === 0) return
                            var w = root.Window.window
                            if (!w || typeof w.assistantReadOnlyMenuItems !== "function") return
                            var items = w.assistantReadOnlyMenuItems(selection)
                            items.push({ id: "pdf_copy", label: qsTranslate("FinnOS", "Copy"), shortcut: "Ctrl+C" })
                            w.showContextMenuFor(pages, mouse.x, mouse.y, items, function(act) {
                                if (typeof w.handleReadOnlyAssistantAction === "function" && w.handleReadOnlyAssistantAction(act, selection)) return
                                if (act === "pdf_copy") ViewerCtrl.copyPdfSelection(selection)
                            })
                        }
                    }
                }
            }

            // Password / Large PDF / Error State
            ColumnLayout {
                anchors.centerIn: parent
                width: Math.min(parent.width - 32, 320)
                visible: !root.ready
                spacing: 12

                Text {
                    Layout.fillWidth: true
                    horizontalAlignment: Text.AlignHCenter
                    wrapMode: Text.Wrap
                    textFormat: Text.PlainText
                    color: FinnTheme.ink
                    font.family: FinnTheme.fontFamily
                    font.pixelSize: 13
                    text: ViewerCtrl.pdfError || (!root.consent ? qsTr("Large PDF (%1)").arg(ViewerCtrl.fileSizeText)
                        : root.locked ? qsTr("This PDF is password protected.")
                        : pdf.status === PdfDocument.Error ? qsTr("Could not read this PDF. %1").arg(pdf.error)
                        : pdf.status === PdfDocument.Ready ? qsTr("This PDF has no pages.") : qsTr("Opening PDF…"))
                }

                FinnButton {
                    Layout.alignment: Qt.AlignHCenter
                    visible: !root.consent && !ViewerCtrl.pdfError
                    variant: "primary"
                    text: qsTr("Open PDF")
                    onClicked: root.consent = true
                }

                FinnSquircle {
                    Layout.fillWidth: true
                    Layout.preferredHeight: 32
                    visible: root.locked
                    radius: FinnTheme.radiusSm
                    color: FinnTheme.surfaceInput
                    borderColor: password.activeFocus ? FinnTheme.accent : FinnTheme.hair
                    borderWidth: password.activeFocus ? 1 : 0.6
                    specularRim: false

                    TextInput {
                        id: password
                        anchors.fill: parent
                        anchors.leftMargin: 10
                        anchors.rightMargin: 10
                        verticalAlignment: TextInput.AlignVCenter
                        color: FinnTheme.ink
                        selectionColor: FinnTheme.accent
                        selectedTextColor: FinnTheme.fill
                        font.family: FinnTheme.fontFamily
                        font.pixelSize: 12
                        echoMode: TextInput.Password
                        onAccepted: if (text.length) { pdf.password = text; clear() }

                        Text {
                            visible: password.text.length === 0
                            anchors.verticalCenter: parent.verticalCenter
                            text: qsTr("Password")
                            color: FinnTheme.mute
                            font.family: FinnTheme.fontFamily
                            font.pixelSize: 12
                        }
                    }
                }

                FinnButton {
                    Layout.alignment: Qt.AlignHCenter
                    visible: root.locked
                    enabled: password.text.length > 0
                    variant: "primary"
                    text: qsTr("Unlock")
                    onClicked: { pdf.password = password.text; password.clear() }
                }
            }
        }
    }
}
