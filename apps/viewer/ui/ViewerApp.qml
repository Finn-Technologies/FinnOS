import QtQuick
import FinnUI 1.0
import FinnPrinting 1.0

// Viewer — Native image and PDF viewer with unobstructed canvas,
// floating glass zoom controls, filmstrip navigation, and toggleable inspector.
FinnApplicationWindow {
    id: win
    width: FinnLaunchWidth > 0 ? FinnLaunchWidth : 940
    height: FinnLaunchHeight > 0 ? FinnLaunchHeight : 600
    appTitle: qsTranslate("FinnOS", "Viewer")
    pageTitle: ViewerCtrl.currentName.length > 0
        ? ViewerCtrl.currentName
        : qsTranslate("FinnOS", "Viewer")
    navItems: []
    showSidebarSearch: false

    property bool slideshowActive: false
    property bool showInspector: false
    readonly property bool hasImage: !ViewerCtrl.isPdf && ViewerCtrl.currentUrl.length > 0
    readonly property bool hasGallery: !ViewerCtrl.isPdf && ViewerCtrl.gallery.length > 1

    Timer {
        interval: 3000
        running: !printSheet.visible && win.slideshowActive && win.hasGallery
        repeat: true
        onTriggered: ViewerCtrl.nextImage()
    }

    Shortcut {
        sequence: "Left"
        enabled: !printSheet.visible && win.hasGallery
        onActivated: ViewerCtrl.prevImage()
    }
    Shortcut {
        sequence: "Right"
        enabled: !printSheet.visible && win.hasGallery
        onActivated: ViewerCtrl.nextImage()
    }
    Shortcut {
        sequence: "+"
        enabled: !printSheet.visible && win.hasImage
        onActivated: ViewerCtrl.zoomIn()
    }
    Shortcut {
        sequence: "-"
        enabled: !printSheet.visible && win.hasImage
        onActivated: ViewerCtrl.zoomOut()
    }
    Shortcut {
        sequence: "0"
        enabled: !printSheet.visible && win.hasImage
        onActivated: ViewerCtrl.resetView()
    }
    Shortcut {
        sequence: "R"
        enabled: !printSheet.visible && win.hasImage
        onActivated: ViewerCtrl.rotateRight()
    }
    Shortcut {
        sequence: "I"
        enabled: !printSheet.visible && !ViewerCtrl.isPdf
        onActivated: win.showInspector = !win.showInspector
    }

    readonly property bool printable: ViewerCtrl.isPdf
        ? !!pdfLoader.item && pdfLoader.item.ready : hasImage && mainImg.status === Image.Ready
    property bool openPrint: FinnLaunchOpenPanel === "print"
    function printDocument() {
        if (!printable) return
        printSheet.showFile(ViewerCtrl.currentUrl, ViewerCtrl.isPdf ? pdfLoader.item.currentPageNumber : 1,
                            ViewerCtrl.rotation, ViewerCtrl.flipH, ViewerCtrl.flipV)
    }
    onPrintableChanged: if (printable && openPrint) {
        openPrint = false
        Qt.callLater(win.printDocument)
    }
    PrintSheet { id: printSheet; host: win }
    Shortcut {
        sequences: [StandardKey.Print]
        enabled: win.printable && !printSheet.visible
        onActivated: win.printDocument()
    }

    headerActions: [
        FinnButton {
            text: qsTranslate("FinnOS", "Print…")
            iconName: "printer"
            enabled: win.printable
            Accessible.name: text
            onClicked: win.printDocument()
        },
        FinnIconButton {
            visible: win.hasGallery
            iconName: "chevron-left"
            buttonSize: 28
            iconSize: 15
            radius: FinnTheme.radiusSm
            tooltipText: qsTranslate("FinnOS", "Previous")
            onClicked: ViewerCtrl.prevImage()
        },
        FinnIconButton {
            visible: win.hasGallery
            iconName: "chevron-right"
            buttonSize: 28
            iconSize: 15
            radius: FinnTheme.radiusSm
            tooltipText: qsTranslate("FinnOS", "Next")
            onClicked: ViewerCtrl.nextImage()
        },
        FinnIconButton {
            visible: win.hasImage
            iconName: "rotate-cw"
            buttonSize: 28
            iconSize: 15
            radius: FinnTheme.radiusSm
            tooltipText: qsTranslate("FinnOS", "Rotate")
            onClicked: ViewerCtrl.rotateRight()
        },
        FinnButton {
            visible: win.hasImage
            text: qsTranslate("FinnOS", "Flip")
            variant: "secondary"
            implicitHeight: 28
            onClicked: ViewerCtrl.toggleFlipH()
        },
        FinnIconButton {
            visible: win.hasGallery
            iconName: win.slideshowActive ? "stop-circle" : "play"
            buttonSize: 28
            iconSize: 15
            radius: FinnTheme.radiusSm
            active: win.slideshowActive
            tooltipText: win.slideshowActive ? qsTranslate("FinnOS", "Stop Slideshow") : qsTranslate("FinnOS", "Slideshow")
            onClicked: win.slideshowActive = !win.slideshowActive
        },
        FinnIconButton {
            visible: !ViewerCtrl.isPdf
            iconName: "info"
            buttonSize: 28
            iconSize: 15
            radius: FinnTheme.radiusSm
            iconColor: win.showInspector ? FinnTheme.accent : FinnTheme.dim
            tooltipText: qsTranslate("FinnOS", "Inspector")
            onClicked: win.showInspector = !win.showInspector
        }
    ]

    Loader {
        id: pdfLoader
        anchors.fill: parent
        active: ViewerCtrl.isPdf
        source: "PdfPane.qml"
        onLoaded: item.printSheetOpen = Qt.binding(() => printSheet.visible)
        onStatusChanged: if (status === Loader.Error) win.showToast("PDF viewer unavailable", "error")
    }

    // ---- Image Workspace (Stage + Optional Side Inspector) ----
    Item {
        id: imageWorkspace
        visible: !ViewerCtrl.isPdf
        anchors.fill: parent
        readonly property bool sideBySideInspector: win.showInspector && width >= 620
        readonly property bool overlayInspector: win.showInspector && width < 620

        Column {
            id: stageColumn
            visible: !imageWorkspace.overlayInspector
            anchors.top: parent.top
            anchors.bottom: parent.bottom
            anchors.left: parent.left
            width: imageWorkspace.sideBySideInspector ? parent.width - 248 : parent.width
            spacing: 10

            // Hero Image Stage
            FinnSquircle {
                width: parent.width
                height: Math.max(140, parent.height - (win.hasGallery ? 94 : 26))
                radius: FinnTheme.radiusMd
                color: FinnTheme.surfaceCanvas
                borderColor: FinnTheme.hairSoft
                borderWidth: 0.6
                specularRim: false
                clip: true

                Image {
                    id: mainImg
                    visible: win.hasImage
                    anchors.centerIn: parent
                    width: Math.max(0, parent.width - 36)
                    height: Math.max(0, parent.height - 64)
                    source: ViewerCtrl.isPdf ? "" : ViewerCtrl.currentUrl
                    fillMode: Image.PreserveAspectFit
                    smooth: true
                    mirror: ViewerCtrl.flipH
                    mirrorVertically: ViewerCtrl.flipV
                    scale: ViewerCtrl.zoom
                    rotation: ViewerCtrl.rotation

                    Behavior on scale {
                        enabled: !FinnTheme.reducedMotion
                        NumberAnimation { duration: 160; easing.type: Easing.OutCubic }
                    }
                    Behavior on rotation {
                        enabled: !FinnTheme.reducedMotion
                        NumberAnimation { duration: 200; easing.type: Easing.OutCubic }
                    }
                }

                WheelHandler {
                    onWheel: (event) => {
                        if (event.angleDelta.y > 0) ViewerCtrl.zoomIn()
                        else if (event.angleDelta.y < 0) ViewerCtrl.zoomOut()
                    }
                }

                TapHandler {
                    onDoubleTapped: {
                        if (win.hasImage) ViewerCtrl.resetView()
                    }
                }

                FinnEmptyState {
                    visible: !win.hasImage
                    anchors.fill: parent
                    iconName: "image"
                    headline: qsTranslate("FinnOS", "No image open")
                    description: qsTranslate("FinnOS", "Open an image or folder to inspect it.")
                }

                // Quiet Floating Zoom & Rotate Pill
                FinnSquircle {
                    visible: win.hasImage
                    anchors.horizontalCenter: parent.horizontalCenter
                    anchors.bottom: parent.bottom
                    anchors.bottomMargin: 12
                    width: ctrlRow.implicitWidth + 12
                    height: 34
                    radius: 17
                    color: FinnTheme.withAlpha(FinnTheme.glass, 0.88)
                    borderColor: FinnTheme.hair
                    borderWidth: 0.7
                    specularRim: false

                    Row {
                        id: ctrlRow
                        anchors.centerIn: parent
                        spacing: 2

                        FinnIconButton {
                            iconName: "zoom-out"
                            buttonSize: 26
                            iconSize: 14
                            radius: 13
                            tooltipText: qsTranslate("FinnOS", "Zoom Out")
                            onClicked: ViewerCtrl.zoomOut()
                        }

                        Item {
                            width: Math.max(46, zoomLabel.implicitWidth + 12)
                            height: 26

                            Rectangle {
                                anchors.fill: parent
                                radius: 13
                                color: zoomResetMa.containsMouse ? FinnTheme.surfaceHover : "transparent"
                            }

                            Text {
                                id: zoomLabel
                                anchors.centerIn: parent
                                text: Math.round(ViewerCtrl.zoom * 100) + "%"
                                color: FinnTheme.ink
                                font.family: FinnTheme.fontMono
                                font.pixelSize: 11
                                font.weight: Font.Medium
                            }

                            MouseArea {
                                id: zoomResetMa
                                anchors.fill: parent
                                hoverEnabled: true
                                cursorShape: Qt.PointingHandCursor
                                onClicked: ViewerCtrl.resetView()
                            }
                        }

                        FinnIconButton {
                            iconName: "zoom-in"
                            buttonSize: 26
                            iconSize: 14
                            radius: 13
                            tooltipText: qsTranslate("FinnOS", "Zoom In")
                            onClicked: ViewerCtrl.zoomIn()
                        }

                        Rectangle {
                            width: 0.7
                            height: 14
                            anchors.verticalCenter: parent.verticalCenter
                            color: FinnTheme.hair
                        }

                        FinnIconButton {
                            iconName: "rotate-cw"
                            buttonSize: 26
                            iconSize: 14
                            radius: 13
                            tooltipText: qsTranslate("FinnOS", "Rotate 90°")
                            onClicked: ViewerCtrl.rotateRight()
                        }
                    }
                }
            }

            // Bottom Thumbnail Filmstrip (only when multiple images exist)
            ListView {
                id: filmstrip
                visible: win.hasGallery
                width: parent.width
                height: 58
                orientation: ListView.Horizontal
                spacing: 6
                clip: true
                model: ViewerCtrl.gallery
                currentIndex: ViewerCtrl.currentIndex

                Connections {
                    target: ViewerCtrl
                    function onCurrentChanged() {
                        if (ViewerCtrl.currentIndex >= 0) {
                            filmstrip.positionViewAtIndex(ViewerCtrl.currentIndex, ListView.Contain)
                        }
                    }
                }

                delegate: FinnSquircle {
                    width: 74
                    height: 54
                    anchors.verticalCenter: parent ? parent.verticalCenter : undefined
                    radius: FinnTheme.radiusSm
                    color: FinnTheme.tile
                    borderColor: index === ViewerCtrl.currentIndex
                        ? FinnTheme.accent
                        : (thumbMa.containsMouse ? FinnTheme.hair : FinnTheme.hairSoft)
                    borderWidth: index === ViewerCtrl.currentIndex ? 2 : 0.6
                    specularRim: false
                    scale: thumbMa.containsPress ? 0.96 : 1.0
                    Behavior on scale {
                        enabled: !FinnTheme.reducedMotion
                        NumberAnimation { duration: FinnTheme.motionPressIn; easing.type: Easing.OutCubic }
                    }

                    Image {
                        anchors.fill: parent
                        anchors.margins: 2
                        source: modelData.url
                        sourceSize.width: 148
                        sourceSize.height: 108
                        fillMode: Image.PreserveAspectCrop
                        asynchronous: true
                    }

                    MouseArea {
                        id: thumbMa
                        anchors.fill: parent
                        hoverEnabled: true
                        cursorShape: Qt.PointingHandCursor
                        onClicked: ViewerCtrl.currentIndex = index
                    }
                }
            }

            // Quiet Single-Line Status Metadata Strip
            Item {
                width: parent.width
                height: 16

                Text {
                    anchors.left: parent.left
                    anchors.leftMargin: 2
                    anchors.verticalCenter: parent.verticalCenter
                    text: [
                        win.hasGallery ? ((ViewerCtrl.currentIndex + 1) + " / " + ViewerCtrl.gallery.length) : "",
                        ViewerCtrl.dimensionsText || "",
                        ViewerCtrl.fileSizeText || ""
                    ].filter(Boolean).join("  ·  ")
                    color: FinnTheme.mute
                    font.family: FinnTheme.fontMono
                    font.pixelSize: 11
                }

                Text {
                    visible: win.hasImage && (ViewerCtrl.rotation !== 0 || ViewerCtrl.flipH || ViewerCtrl.flipV)
                    anchors.right: parent.right
                    anchors.rightMargin: 2
                    anchors.verticalCenter: parent.verticalCenter
                    text: [
                        ViewerCtrl.rotation !== 0 ? (ViewerCtrl.rotation + "°") : "",
                        (ViewerCtrl.flipH || ViewerCtrl.flipV) ? qsTranslate("FinnOS", "Flipped") : ""
                    ].filter(Boolean).join("  ·  ")
                    color: FinnTheme.mute
                    font.family: FinnTheme.fontFamily
                    font.pixelSize: 11
                }
            }
        }

        // ---- Collapsible Inspector Pane ----
        FinnSquircle {
            visible: win.showInspector
            anchors.top: parent.top
            anchors.bottom: parent.bottom
            anchors.right: parent.right
            width: imageWorkspace.overlayInspector ? parent.width : 236
            radius: FinnTheme.radiusMd
            color: FinnTheme.surfaceCanvas
            borderColor: FinnTheme.hairSoft
            borderWidth: 0.6
            specularRim: false

            Column {
                anchors.fill: parent
                anchors.margins: 14
                spacing: 12

                // Inspector Header
                Item {
                    width: parent.width
                    height: 22

                    Text {
                        anchors.left: parent.left
                        anchors.verticalCenter: parent.verticalCenter
                        text: qsTranslate("FinnOS", "Info")
                        color: FinnTheme.mute
                        font.family: FinnTheme.fontFamily
                        font.pixelSize: 11
                        font.weight: Font.DemiBold
                    }

                    FinnIconButton {
                        anchors.right: parent.right
                        anchors.verticalCenter: parent.verticalCenter
                        iconName: "x"
                        buttonSize: 22
                        iconSize: 13
                        radius: FinnTheme.radiusSm
                        iconColor: FinnTheme.mute
                        onClicked: win.showInspector = false
                    }
                }

                Text {
                    width: parent.width
                    text: ViewerCtrl.currentName || qsTranslate("FinnOS", "No image loaded")
                    textFormat: Text.PlainText
                    color: FinnTheme.ink
                    font.family: FinnTheme.fontFamily
                    font.pixelSize: 13
                    font.weight: Font.DemiBold
                    wrapMode: Text.WrapAnywhere
                    maximumLineCount: 2
                    elide: Text.ElideMiddle
                }

                FinnDivider { width: parent.width }

                // Compact Key-Value Metadata
                Column {
                    width: parent.width
                    spacing: 8

                    Row {
                        width: parent.width
                        Text { text: qsTranslate("FinnOS", "Dimensions"); color: FinnTheme.mute; font.family: FinnTheme.fontFamily; font.pixelSize: 11; width: 84 }
                        Text {
                            text: ViewerCtrl.dimensionsText || "—"
                            color: FinnTheme.ink
                            font.family: FinnTheme.fontMono
                            font.pixelSize: 11
                            width: parent.width - 84
                            horizontalAlignment: Text.AlignRight
                        }
                    }

                    Row {
                        width: parent.width
                        Text { text: qsTranslate("FinnOS", "Size"); color: FinnTheme.mute; font.family: FinnTheme.fontFamily; font.pixelSize: 11; width: 84 }
                        Text {
                            text: ViewerCtrl.fileSizeText || "—"
                            color: FinnTheme.ink
                            font.family: FinnTheme.fontMono
                            font.pixelSize: 11
                            width: parent.width - 84
                            horizontalAlignment: Text.AlignRight
                        }
                    }

                    Row {
                        width: parent.width
                        Text { text: qsTranslate("FinnOS", "Zoom"); color: FinnTheme.mute; font.family: FinnTheme.fontFamily; font.pixelSize: 11; width: 84 }
                        Text {
                            text: Math.round(ViewerCtrl.zoom * 100) + "%"
                            color: FinnTheme.ink
                            font.family: FinnTheme.fontMono
                            font.pixelSize: 11
                            width: parent.width - 84
                            horizontalAlignment: Text.AlignRight
                        }
                    }

                    Row {
                        width: parent.width
                        Text { text: qsTranslate("FinnOS", "Rotation"); color: FinnTheme.mute; font.family: FinnTheme.fontFamily; font.pixelSize: 11; width: 84 }
                        Text {
                            text: ViewerCtrl.rotation + "°"
                            color: FinnTheme.ink
                            font.family: FinnTheme.fontMono
                            font.pixelSize: 11
                            width: parent.width - 84
                            horizontalAlignment: Text.AlignRight
                        }
                    }
                }

                FinnDivider { width: parent.width }

                // Quick Transform Actions
                Column {
                    visible: win.hasImage
                    width: parent.width
                    spacing: 6

                    Grid {
                        width: parent.width
                        columns: 2
                        columnSpacing: 6
                        rowSpacing: 6
                        readonly property real bw: (width - 6) / 2

                        FinnButton { width: parent.bw; text: qsTranslate("FinnOS", "Rotate Left"); implicitHeight: 26; onClicked: ViewerCtrl.rotateLeft() }
                        FinnButton { width: parent.bw; text: qsTranslate("FinnOS", "Rotate Right"); implicitHeight: 26; onClicked: ViewerCtrl.rotateRight() }
                        FinnButton { width: parent.bw; text: qsTranslate("FinnOS", "Flip H"); implicitHeight: 26; onClicked: ViewerCtrl.toggleFlipH() }
                        FinnButton { width: parent.bw; text: qsTranslate("FinnOS", "Flip V"); implicitHeight: 26; onClicked: ViewerCtrl.toggleFlipV() }
                    }

                    FinnButton {
                        width: parent.width
                        text: qsTranslate("FinnOS", "Reset View")
                        variant: "primary"
                        implicitHeight: 28
                        onClicked: ViewerCtrl.resetView()
                    }
                }
            }
        }
    }
}
