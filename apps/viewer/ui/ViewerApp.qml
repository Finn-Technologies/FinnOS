import QtQuick
import FinnUI 1.0

// Viewer — Cohesive FinnOS split-pane with real-time frosted sidebar,
// spacious gallery lightbox canvas, floating glass controls, and image inspector.
FinnApplicationWindow {
    id: win
    width: FinnLaunchWidth > 0 ? FinnLaunchWidth : 940
    height: FinnLaunchHeight > 0 ? FinnLaunchHeight : 590
    appTitle: qsTranslate("FinnOS", "Viewer")
    pageTitle: ViewerCtrl.isPdf ? ViewerCtrl.currentName : activeNavId === "gallery"
        ? (ViewerCtrl.currentName.length > 0 ? ViewerCtrl.currentName : "Gallery")
        : "Image Details"
    activeNavId: "gallery"
    showSidebarSearch: false
    property bool slideshowActive: false

    Timer {
        interval: 3000
        running: win.slideshowActive && ViewerCtrl.gallery.length > 1
        repeat: true
        onTriggered: ViewerCtrl.nextImage()
    }

    navItems: ViewerCtrl.isPdf ? [] : [
        { id: "gallery", label: qsTranslate("FinnOS", "Gallery"), icon: "image", badgeColor: "#E11D48", section: "view" },
        { id: "details", label: qsTranslate("FinnOS", "Details"), icon: "info", badgeColor: "#7C3AED", section: "view" }
    ]

    headerActions: [
        FinnIconButton {
            visible: !ViewerCtrl.isPdf
            iconName: "chevron-left"
            buttonSize: 28
            iconSize: 15
            onClicked: ViewerCtrl.prevImage()
        },
        FinnIconButton {
            visible: !ViewerCtrl.isPdf
            iconName: "chevron-right"
            buttonSize: 28
            iconSize: 15
            onClicked: ViewerCtrl.nextImage()
        },
        FinnButton {
            visible: !ViewerCtrl.isPdf
            text: win.slideshowActive ? qsTranslate("FinnOS", "Stop") : qsTranslate("FinnOS", "Slideshow")
            variant: win.slideshowActive ? "primary" : "secondary"
            implicitHeight: 28
            onClicked: win.slideshowActive = !win.slideshowActive
        },
        FinnButton {
            visible: !ViewerCtrl.isPdf
            text: qsTranslate("FinnOS", "Flip")
            implicitHeight: 28
            onClicked: ViewerCtrl.toggleFlipH()
        }
    ]

    Loader {
        anchors.fill: parent
        active: ViewerCtrl.isPdf
        sourceComponent: Component { PdfPane {} }
    }

    // Gallery Lightbox View
    Column {
        visible: !ViewerCtrl.isPdf && win.activeNavId === "gallery"
        anchors.fill: parent
        spacing: 12

        // Main Image Stage with Floating Control Pill
        FinnSquircle {
            width: parent.width
            height: parent.height - 84
            radius: FinnTheme.radiusLg
            color: FinnTheme.surfaceCanvas
            borderColor: FinnTheme.hairSoft
            borderWidth: 0.7
            clip: true

            Image {
                id: mainImg
                visible: ViewerCtrl.currentUrl.length > 0
                anchors.centerIn: parent
                width: parent.width - 36
                height: parent.height - 56
                source: ViewerCtrl.isPdf ? "" : ViewerCtrl.currentUrl
                fillMode: Image.PreserveAspectFit
                smooth: true
                mirror: ViewerCtrl.flipH
                mirrorVertically: ViewerCtrl.flipV
                scale: ViewerCtrl.zoom
                rotation: ViewerCtrl.rotation

                Behavior on scale {
                    enabled: !FinnTheme.reducedMotion
                    NumberAnimation { duration: 180; easing.type: Easing.OutCubic }
                }
                Behavior on rotation {
                    enabled: !FinnTheme.reducedMotion
                    NumberAnimation { duration: 220; easing.type: Easing.OutCubic }
                }
            }

            // Gwenview-style mouse-wheel zoom on canvas
            WheelHandler {
                onWheel: (event) => {
                    if (event.angleDelta.y > 0) ViewerCtrl.zoomIn()
                    else if (event.angleDelta.y < 0) ViewerCtrl.zoomOut()
                }
            }

            FinnEmptyState {
                visible: ViewerCtrl.currentUrl.length === 0
                anchors.fill: parent
                iconName: "image"
                headline: qsTranslate("FinnOS", "No images found")
                description: qsTranslate("FinnOS", "Open an image or folder to inspect it in Viewer")
            }

            // Floating Glass Controls Pill at Bottom Center
            FinnSquircle {
                visible: ViewerCtrl.currentUrl.length > 0
                anchors.horizontalCenter: parent.horizontalCenter
                anchors.bottom: parent.bottom
                anchors.bottomMargin: 12
                width: ctrlRow.implicitWidth + 16
                height: 36
                radius: 18
                color: FinnTheme.withAlpha(FinnTheme.glass, 0.86)
                borderColor: FinnTheme.hair
                borderWidth: 0.8

                Row {
                    id: ctrlRow
                    anchors.centerIn: parent
                    spacing: 4

                    FinnButton { text: "−"; implicitHeight: 26; onClicked: ViewerCtrl.zoomOut() }
                    FinnButton { text: Math.round(ViewerCtrl.zoom * 100) + "%"; implicitHeight: 26; onClicked: ViewerCtrl.resetView() }
                    FinnButton { text: "+"; implicitHeight: 26; onClicked: ViewerCtrl.zoomIn() }
                    FinnButton { text: "90°"; implicitHeight: 26; onClicked: ViewerCtrl.rotateRight() }
                }
            }
        }

        // Bottom Thumbnail Strip + Metadata Pills (virtualized ListView)
        Row {
            width: parent.width
            height: 72
            spacing: 12

            ListView {
                width: parent.width - 178
                height: 72
                orientation: ListView.Horizontal
                spacing: 8
                clip: true
                model: ViewerCtrl.gallery

                delegate: FinnSquircle {
                    width: 88
                    height: 64
                    anchors.verticalCenter: parent ? parent.verticalCenter : undefined
                    radius: FinnTheme.radiusMd
                    color: FinnTheme.tile
                    borderColor: index === ViewerCtrl.currentIndex
                        ? FinnTheme.accent
                        : (thumbMa.containsMouse ? FinnTheme.hair : FinnTheme.hairSoft)
                    borderWidth: index === ViewerCtrl.currentIndex ? 2 : 0.8
                    scale: thumbMa.containsPress ? 0.96 : 1.0
                    Behavior on scale {
                        enabled: !FinnTheme.reducedMotion
                        NumberAnimation { duration: FinnTheme.motionPressIn; easing.type: Easing.OutCubic }
                    }

                    Image {
                        anchors.fill: parent
                        anchors.margins: 2
                        source: modelData.url
                        sourceSize.width: 176
                        sourceSize.height: 128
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

            Column {
                width: 166
                anchors.verticalCenter: parent.verticalCenter
                spacing: 6

                FinnBadge { text: ViewerCtrl.dimensionsText || "—"; tone: "accent" }
                FinnBadge { text: ViewerCtrl.fileSizeText || "—"; tone: "neutral" }
            }
        }
    }

    // Image Metadata Inspector View
    Column {
        visible: !ViewerCtrl.isPdf && win.activeNavId === "details"
        anchors.fill: parent
        spacing: 12

        FinnCard {
            width: parent.width
            implicitHeight: metaCol.implicitHeight + 16
            radius: FinnTheme.radiusLg

            Column {
                id: metaCol
                anchors.fill: parent
                anchors.margins: 8
                spacing: 2

                FinnSettingRow {
                    width: parent.width
                    title: qsTranslate("FinnOS", "File Name")
                    subtitle: ViewerCtrl.currentName || qsTranslate("FinnOS", "No image loaded")
                    iconName: "image"
                }
                FinnDivider { width: parent.width }
                FinnSettingRow {
                    width: parent.width
                    title: qsTranslate("FinnOS", "Resolution")
                    subtitle: qsTranslate("FinnOS", "Native pixel dimensions")
                    iconName: "desktop"
                    FinnBadge { text: ViewerCtrl.dimensionsText || "—"; tone: "accent" }
                }
                FinnDivider { width: parent.width }
                FinnSettingRow {
                    width: parent.width
                    title: qsTranslate("FinnOS", "File Size")
                    subtitle: qsTranslate("FinnOS", "Disk footprint")
                    iconName: "hard-drive"
                    FinnBadge { text: ViewerCtrl.fileSizeText || "—"; tone: "neutral" }
                }
                FinnDivider { width: parent.width }
                FinnSettingRow {
                    width: parent.width
                    title: qsTranslate("FinnOS", "Transform")
                    subtitle: qsTranslate("FinnOS", "Current zoom & rotation")
                    iconName: "refresh"
                    Row {
                        spacing: 6
                        FinnBadge { text: Math.round(ViewerCtrl.zoom * 100) + "%"; tone: "neutral" }
                        FinnBadge { text: ViewerCtrl.rotation + "°"; tone: "neutral" }
                    }
                }
            }
        }

        Row {
            spacing: 8
            FinnButton { text: qsTranslate("FinnOS", "Reset View"); variant: "primary"; onClicked: ViewerCtrl.resetView() }
            FinnButton { text: qsTranslate("FinnOS", "Rotate 90°"); onClicked: ViewerCtrl.rotateRight() }
        }
    }
}
