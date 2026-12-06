import QtQuick
import FinnUI 1.0

// Archive — Ark-grade native archive inspector, extractor, and creator.
FinnApplicationWindow {
    id: win
    width: FinnLaunchWidth > 0 ? FinnLaunchWidth : 880
    height: FinnLaunchHeight > 0 ? FinnLaunchHeight : 560
    appTitle: qsTranslate("FinnOS", "Archive")
    pageTitle: activeNavId === "contents" ? ArchiveCtrl.archiveName : "Local Archives"
    activeNavId: "local"
    showSidebarSearch: false

    navItems: [
        { id: "local", label: qsTranslate("FinnOS", "Local Archives"), icon: "folder", badgeColor: "#D97706", section: "archive" },
        { id: "contents", label: qsTranslate("FinnOS", "Archive Contents"), icon: "layers", badgeColor: "#007BFF", section: "archive" }
    ]

    Connections {
        target: ArchiveCtrl
        function onToastRequested(msg, sev) { win.showToast(msg, sev) }
    }

    headerActions: [
        FinnButton {
            text: qsTranslate("FinnOS", "Create Backup")
            iconName: "plus"
            implicitHeight: 28
            enabled: !ArchiveCtrl.busy
            onClicked: {
                ArchiveCtrl.createArchiveFromHome("Documents-backup")
                win.activeNavId = "contents"
            }
        },
        FinnButton {
            text: qsTranslate("FinnOS", "Extract")
            variant: "primary"
            enabled: ArchiveCtrl.archivePath.length > 0 && !ArchiveCtrl.busy
            implicitHeight: 28
            onClicked: ArchiveCtrl.extractToDownloads()
        },
        FinnIconButton {
            iconName: "refresh"
            buttonSize: 28
            iconSize: 15
            onClicked: ArchiveCtrl.scanLocalArchives()
        }
    ]

    // Local Archives Browser
    FinnCard {
        visible: win.activeNavId === "local"
        anchors.fill: parent
        radius: FinnTheme.radiusSm

        ListView {
            visible: ArchiveCtrl.recentArchives.length > 0
            anchors.fill: parent
            anchors.margins: 6
            model: ArchiveCtrl.recentArchives
            spacing: 0
            clip: true

            delegate: Item {
                width: ListView.view.width
                height: 40

                Rectangle {
                    anchors.fill: parent
                    radius: FinnTheme.radiusSm
                    color: aMa.containsPress ? FinnTheme.surfacePressed
                         : (aMa.containsMouse ? FinnTheme.surfaceHover : "transparent")
                    Behavior on color {
                        enabled: !FinnTheme.reducedMotion
                        ColorAnimation { duration: FinnTheme.motionHoverIn; easing.type: Easing.OutCubic }
                    }
                }

                Row {
                    anchors.fill: parent
                    anchors.leftMargin: 12
                    anchors.rightMargin: 12
                    spacing: 12

                    FinnIcon { name: "layers"; size: 16; tint: FinnTheme.warning; anchors.verticalCenter: parent.verticalCenter }
                    Text {
                        text: modelData.name
                        color: FinnTheme.ink
                        font.family: FinnTheme.fontFamily
                        font.pixelSize: 13
                        font.weight: Font.Normal
                        width: Math.max(80, parent.width - 110)
                        elide: Text.ElideRight
                        anchors.verticalCenter: parent.verticalCenter
                    }
                    Text {
                        text: modelData.sizeText
                        color: FinnTheme.mute
                        font.family: FinnTheme.fontMono
                        font.pixelSize: 11
                        width: 72
                        horizontalAlignment: Text.AlignRight
                        anchors.verticalCenter: parent.verticalCenter
                    }
                }

                FinnDivider {
                    anchors.left: parent.left
                    anchors.right: parent.right
                    anchors.bottom: parent.bottom
                }

                MouseArea {
                    id: aMa
                    anchors.fill: parent
                    hoverEnabled: true
                    cursorShape: Qt.PointingHandCursor
                    onClicked: {
                        ArchiveCtrl.openArchive(modelData.path)
                        win.activeNavId = "contents"
                    }
                }
            }
        }

        FinnEmptyState {
            visible: ArchiveCtrl.recentArchives.length === 0
            anchors.fill: parent
            iconName: "layers"
            headline: qsTranslate("FinnOS", "No archives found")
            description: qsTranslate("FinnOS", "Click Create Backup or open any .zip or .tar archive")
        }
    }

    // Opened Archive Entries
    FinnCard {
        visible: win.activeNavId === "contents"
        anchors.fill: parent
        radius: FinnTheme.radiusSm

        ListView {
            visible: ArchiveCtrl.entries.length > 0
            anchors.fill: parent
            anchors.margins: 8
            model: ArchiveCtrl.entries
            spacing: 2
            clip: true

            delegate: Item {
                width: ListView.view.width
                height: 32
                Rectangle {
                    anchors.fill: parent
                    radius: FinnTheme.radiusSm
                    color: entryHover.hovered ? FinnTheme.surfaceHover : "transparent"
                    Behavior on color {
                        enabled: !FinnTheme.reducedMotion
                        ColorAnimation { duration: FinnTheme.motionHoverIn; easing.type: Easing.OutCubic }
                    }
                }
                HoverHandler { id: entryHover }
                Row {
                    anchors.fill: parent
                    anchors.leftMargin: 12
                    spacing: 8
                    FinnIcon {
                        name: modelData.isDir ? "folder" : "file-text"
                        size: 16
                        tint: modelData.isDir ? FinnTheme.accent : FinnTheme.dim
                        anchors.verticalCenter: parent.verticalCenter
                    }
                    Text {
                        text: modelData.name
                        color: FinnTheme.ink
                        font.family: FinnTheme.fontMono
                        font.pixelSize: 12
                        elide: Text.ElideMiddle
                        width: parent.width - 36
                        anchors.verticalCenter: parent.verticalCenter
                    }
                }
            }
        }

        FinnEmptyState {
            visible: ArchiveCtrl.entries.length === 0
            anchors.fill: parent
            iconName: "layers"
            headline: qsTranslate("FinnOS", "No archive opened")
            description: qsTranslate("FinnOS", "Select an archive from Local Archives to inspect its contents")
        }
    }
}
