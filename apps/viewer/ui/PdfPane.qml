import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import QtQuick.Window
import QtQuick.Pdf
import FinnUI 1.0

Item {
    id: root
    property bool consent: !ViewerCtrl.largePdf
    property bool locked: false
    property bool details: false
    property bool wasMaximized: false
    property string fitMode: "width"
    readonly property bool ready: pdf.status === PdfDocument.Ready && pdf.pageCount > 0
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
        onStatusChanged: if (status === PdfDocument.Ready) {
            root.locked = false
            Qt.callLater(root.applyFit)
        }
    }
    Shortcut { sequence: StandardKey.Copy; enabled: root.ready && pages.selectedText.length > 0; onActivated: ViewerCtrl.copyPdfSelection(pages.selectedText) }
    Shortcut { sequence: "F11"; onActivated: root.toggleFullscreen() }
    Shortcut { sequence: "Escape"; enabled: root.fullscreen; onActivated: root.toggleFullscreen() }
    Shortcut { sequence: StandardKey.Find; enabled: root.ready; onActivated: search.focusInput() }

    ColumnLayout {
        anchors.fill: parent
        spacing: 8
        Flow {
            Layout.fillWidth: true
            Layout.preferredHeight: implicitHeight
            spacing: 5
            FinnButton { text: qsTr("Pages"); checked: thumbs.visible; enabled: root.ready; onClicked: thumbs.shown = !thumbs.shown }
            FinnButton { text: "−"; enabled: root.ready && pages.renderScale > 0.2; onClicked: root.zoom(1 / 1.25) }
            FinnButton { text: "+"; enabled: root.ready && pages.renderScale < 5; onClicked: root.zoom(1.25) }
            FinnButton { text: qsTr("Fit page"); enabled: root.ready; onClicked: root.fit("page") }
            FinnButton { text: qsTr("Fit width"); enabled: root.ready; onClicked: root.fit("width") }
            FinnButton { text: qsTr("Copy"); enabled: root.ready && pages.selectedText.length > 0; onClicked: ViewerCtrl.copyPdfSelection(pages.selectedText) }
            FinnButton { text: qsTr("Details"); checked: root.details; onClicked: root.details = !root.details }
            FinnButton { text: root.fullscreen ? qsTr("Exit fullscreen") : qsTr("Fullscreen"); onClicked: root.toggleFullscreen() }
        }
        Text {
            visible: root.details
            Layout.fillWidth: true
            wrapMode: Text.Wrap
            color: FinnTheme.ink
            font.family: FinnTheme.fontFamily
            textFormat: Text.PlainText
            text: [ViewerCtrl.currentName, ViewerCtrl.fileSizeText, root.ready ? qsTr("%1 pages").arg(pdf.pageCount) : "",
                   pdf.title, pdf.author].filter(Boolean).join("  ·  ")
        }
        RowLayout {
            Layout.fillWidth: true
            enabled: root.ready
            opacity: enabled ? 1 : 0.45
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
                font.family: FinnTheme.fontFamily
            }
            FinnButton { text: qsTr("Previous"); enabled: pages.searchModel.count > 0; onClicked: pages.searchBack() }
            FinnButton { text: qsTr("Next"); enabled: pages.searchModel.count > 0; onClicked: pages.searchForward() }
        }
        Rectangle {
            Layout.fillWidth: true
            Layout.fillHeight: true
            color: FinnTheme.surfaceCanvas
            radius: FinnTheme.radiusMd
            clip: true
            RowLayout {
                anchors.fill: parent
                spacing: 6
                ListView {
                    id: thumbs
                    property bool shown: true
                    visible: shown && root.ready
                    Layout.preferredWidth: root.width < 600 ? 80 : 112
                    Layout.fillHeight: true
                    spacing: 6
                    clip: true
                    model: root.ready ? pdf.pageCount : 0
                    currentIndex: pages.currentPage
                    highlightRangeMode: ListView.ApplyRange
                    delegate: Rectangle {
                        required property int index
                        width: ListView.view.width
                        height: width * 1.28
                        color: index === pages.currentPage ? FinnTheme.accent : FinnTheme.tile
                        radius: FinnTheme.radiusSm
                        PdfPageImage {
                            anchors.fill: parent
                            anchors.margins: 5
                            anchors.bottomMargin: 20
                            document: pdf
                            currentFrame: index
                            sourceSize.width: 128
                            asynchronous: true
                            fillMode: Image.PreserveAspectFit
                        }
                        Text {
                            anchors.horizontalCenter: parent.horizontalCenter
                            anchors.bottom: parent.bottom
                            text: index + 1
                            color: FinnTheme.ink
                            font.family: FinnTheme.fontFamily
                        }
                        TapHandler { onTapped: pages.goToPage(index) }
                        Accessible.role: Accessible.Button
                        Accessible.name: qsTr("Page %1").arg(index + 1)
                        Accessible.onPressAction: pages.goToPage(index)
                    }
                }
                PdfMultiPageView {
                    id: pages
                    visible: root.ready
                    Layout.fillWidth: true
                    Layout.fillHeight: true
                    document: pdf
                    searchString: search.text
                    onSelectedTextChanged: if (selectedText.length > 0) forceActiveFocus()
                    onWidthChanged: Qt.callLater(root.applyFit)
                    onHeightChanged: Qt.callLater(root.applyFit)
                }
            }
            ColumnLayout {
                anchors.centerIn: parent
                width: Math.min(parent.width - 24, 360)
                visible: !root.ready
                Text {
                    Layout.fillWidth: true
                    horizontalAlignment: Text.AlignHCenter
                    wrapMode: Text.Wrap
                    textFormat: Text.PlainText
                    color: FinnTheme.ink
                    font.family: FinnTheme.fontFamily
                    text: ViewerCtrl.pdfError || (!root.consent ? qsTr("Large PDF (%1)").arg(ViewerCtrl.fileSizeText)
                        : root.locked ? qsTr("This PDF requires a password.")
                        : pdf.status === PdfDocument.Error ? qsTr("Could not read this PDF. %1").arg(pdf.error)
                        : pdf.status === PdfDocument.Ready ? qsTr("This PDF contains no pages.") : qsTr("Opening PDF…"))
                }
                FinnButton {
                    Layout.alignment: Qt.AlignHCenter
                    visible: !root.consent && !ViewerCtrl.pdfError
                    text: qsTr("Open large PDF")
                    onClicked: root.consent = true
                }
                TextField {
                    id: password
                    Layout.fillWidth: true
                    visible: root.locked
                    placeholderText: qsTr("Document password")
                    echoMode: TextInput.Password
                    onAccepted: if (text.length) { pdf.password = text; clear() }
                }
                FinnButton {
                    Layout.alignment: Qt.AlignHCenter
                    visible: root.locked
                    enabled: password.text.length > 0
                    text: qsTr("Open PDF")
                    onClicked: { pdf.password = password.text; password.clear() }
                }
            }
        }
        RowLayout {
            visible: root.ready
            Layout.fillWidth: true
            Text { text: qsTr("Page"); color: FinnTheme.ink; font.family: FinnTheme.fontFamily }
            TextField {
                id: pageNumber
                Layout.preferredWidth: 62
                implicitHeight: 28
                selectByMouse: true
                Accessible.name: qsTr("Jump to page")
                validator: IntValidator { bottom: 1; top: pdf.pageCount }
                Binding { target: pageNumber; property: "text"; value: String(pages.currentPage + 1); when: !pageNumber.activeFocus }
                onAccepted: if (acceptableInput) { pages.goToPage(Number(text) - 1); pages.forceActiveFocus() }
            }
            Text { text: qsTr("of %1").arg(pdf.pageCount); color: FinnTheme.mute; font.family: FinnTheme.fontFamily }
            Item { Layout.fillWidth: true }
            Text { text: Math.round(pages.renderScale * 100) + "%"; color: FinnTheme.mute; font.family: FinnTheme.fontFamily }
        }
    }
}
