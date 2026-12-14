import QtQuick
import FinnUI 1.0

// Archive — Native archive browser, inspector, extractor, and creator.
FinnApplicationWindow {
    id: win
    width: FinnLaunchWidth > 0 ? FinnLaunchWidth : 860
    height: FinnLaunchHeight > 0 ? FinnLaunchHeight : 540
    appTitle: qsTranslate("FinnOS", "Archive")
    pageTitle: activeNavId === "contents"
        ? (ArchiveCtrl.archivePath.length > 0 ? ArchiveCtrl.archiveName : qsTranslate("FinnOS", "Contents"))
        : qsTranslate("FinnOS", "Archives")
    activeNavId: "local"
    showSidebarSearch: true
    sidebarWidthOverride: 204

    readonly property string query: win.sidebarSearchText.trim().toLowerCase()

    readonly property var filteredArchives: {
        const list = ArchiveCtrl.recentArchives || []
        if (win.query.length === 0) return list
        return list.filter(function(item) {
            return (item.name || "").toLowerCase().indexOf(win.query) >= 0
                || (item.path || "").toLowerCase().indexOf(win.query) >= 0
        })
    }

    readonly property var filteredEntries: {
        const list = ArchiveCtrl.entries || []
        if (win.query.length === 0) return list
        return list.filter(function(item) {
            return (item.name || "").toLowerCase().indexOf(win.query) >= 0
        })
    }

    function parentDir(fullPath) {
        if (!fullPath) return ""
        const clean = fullPath.endsWith("/") ? fullPath.slice(0, -1) : fullPath
        const idx = clean.lastIndexOf("/")
        return idx > 0 ? clean.slice(0, idx) : ""
    }

    function baseName(fullPath) {
        if (!fullPath) return ""
        const clean = fullPath.endsWith("/") ? fullPath.slice(0, -1) : fullPath
        const idx = clean.lastIndexOf("/")
        return idx >= 0 ? clean.slice(idx + 1) : clean
    }

    navItems: [
        { id: "local", label: qsTranslate("FinnOS", "Archives"), icon: "package", section: "library" },
        { id: "contents", label: qsTranslate("FinnOS", "Contents"), icon: "layers", section: "library" }
    ]

    Connections {
        target: ArchiveCtrl
        function onToastRequested(msg, sev) { win.showToast(msg, sev) }
    }

    headerActions: [
        FinnButton {
            visible: ArchiveCtrl.recentArchives.length > 0 || win.query.length > 0 || win.activeNavId === "contents"
            text: qsTranslate("FinnOS", "New Backup")
            iconName: "plus"
            implicitHeight: 28
            enabled: !ArchiveCtrl.busy
            onClicked: {
                ArchiveCtrl.createArchiveFromHome("Documents-backup")
                win.activeNavId = "contents"
            }
        },
        FinnButton {
            visible: ArchiveCtrl.archivePath.length > 0
            text: ArchiveCtrl.busy ? qsTranslate("FinnOS", "Working…") : qsTranslate("FinnOS", "Extract")
            variant: "primary"
            enabled: !ArchiveCtrl.busy
            implicitHeight: 28
            onClicked: ArchiveCtrl.extractToDownloads()
        },
        FinnIconButton {
            iconName: "refresh"
            buttonSize: 28
            iconSize: 15
            radius: FinnTheme.radiusSm
            enabled: !ArchiveCtrl.busy
            tooltipText: qsTranslate("FinnOS", "Refresh")
            onClicked: ArchiveCtrl.scanLocalArchives()
        }
    ]

    // ---- Local Archives Browser ----
    Item {
        visible: win.activeNavId === "local"
        anchors.fill: parent

        Column {
            visible: win.filteredArchives.length > 0
            anchors.fill: parent
            spacing: 0

            // Column Header
            Item {
                width: parent.width
                height: 28

                Row {
                    anchors.fill: parent
                    anchors.leftMargin: 10
                    anchors.rightMargin: 10
                    spacing: 12

                    Text {
                        text: qsTranslate("FinnOS", "Name")
                        color: FinnTheme.mute
                        font.family: FinnTheme.fontFamily
                        font.pixelSize: 11
                        font.weight: Font.Medium
                        width: Math.max(80, parent.width - 96)
                        anchors.verticalCenter: parent.verticalCenter
                    }

                    Text {
                        text: qsTranslate("FinnOS", "Size")
                        color: FinnTheme.mute
                        font.family: FinnTheme.fontFamily
                        font.pixelSize: 11
                        font.weight: Font.Medium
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
            }

            ListView {
                width: parent.width
                height: Math.max(0, parent.height - 54)
                model: win.filteredArchives
                topMargin: 4
                bottomMargin: 4
                spacing: 1
                clip: true

                delegate: Item {
                    width: ListView.view.width
                    height: 44
                    readonly property bool isOpen: modelData.path === ArchiveCtrl.archivePath

                    Rectangle {
                        anchors.fill: parent
                        radius: FinnTheme.radiusSm
                        color: aMa.containsPress ? FinnTheme.surfacePressed
                             : (isOpen ? FinnTheme.navSel
                             : (aMa.containsMouse ? FinnTheme.surfaceHover : "transparent"))
                        Behavior on color {
                            enabled: !FinnTheme.reducedMotion
                            ColorAnimation { duration: FinnTheme.motionHoverIn; easing.type: Easing.OutCubic }
                        }
                    }

                    Row {
                        anchors.fill: parent
                        anchors.leftMargin: 10
                        anchors.rightMargin: 10
                        spacing: 10

                        FinnIcon {
                            name: "package"
                            size: 17
                            tint: (isOpen || aMa.containsMouse) ? FinnTheme.accent : FinnTheme.dim
                            anchors.verticalCenter: parent.verticalCenter
                        }

                        Column {
                            width: Math.max(80, parent.width - 122)
                            anchors.verticalCenter: parent.verticalCenter
                            spacing: 1

                            Text {
                                text: modelData.name || ""
                                textFormat: Text.PlainText
                                color: FinnTheme.ink
                                font.family: FinnTheme.fontFamily
                                font.pixelSize: 13
                                font.weight: isOpen ? Font.Medium : Font.Normal
                                width: parent.width
                                elide: Text.ElideRight
                            }

                            Text {
                                visible: text.length > 0
                                text: win.parentDir(modelData.path)
                                textFormat: Text.PlainText
                                color: FinnTheme.mute
                                font.family: FinnTheme.fontFamily
                                font.pixelSize: 11
                                width: parent.width
                                elide: Text.ElideMiddle
                            }
                        }

                        Text {
                            text: modelData.sizeText || ""
                            color: FinnTheme.mute
                            font.family: FinnTheme.fontMono
                            font.pixelSize: 11
                            width: 68
                            horizontalAlignment: Text.AlignRight
                            anchors.verticalCenter: parent.verticalCenter
                        }

                        FinnIcon {
                            name: "chevron-right"
                            size: 13
                            tint: FinnTheme.mute
                            opacity: aMa.containsMouse || isOpen ? 0.9 : 0.35
                            anchors.verticalCenter: parent.verticalCenter
                        }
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

            // Quiet Footer Bar
            Item {
                width: parent.width
                height: 26

                FinnDivider {
                    anchors.left: parent.left
                    anchors.right: parent.right
                    anchors.top: parent.top
                }

                Text {
                    anchors.left: parent.left
                    anchors.leftMargin: 10
                    anchors.verticalCenter: parent.verticalCenter
                    text: win.filteredArchives.length === 1
                        ? qsTranslate("FinnOS", "1 archive")
                        : qsTranslate("FinnOS", "%1 archives").arg(win.filteredArchives.length)
                    color: FinnTheme.mute
                    font.family: FinnTheme.fontFamily
                    font.pixelSize: 11
                }

                Text {
                    visible: ArchiveCtrl.busy
                    anchors.right: parent.right
                    anchors.rightMargin: 10
                    anchors.verticalCenter: parent.verticalCenter
                    text: qsTranslate("FinnOS", "Working…")
                    color: FinnTheme.accent
                    font.family: FinnTheme.fontFamily
                    font.pixelSize: 11
                }
            }
        }

        FinnEmptyState {
            visible: win.filteredArchives.length === 0
            anchors.fill: parent
            iconName: win.query.length > 0 ? "search-01" : "package"
            headline: win.query.length > 0
                ? qsTranslate("FinnOS", "No matching archives")
                : qsTranslate("FinnOS", "No archives found")
            description: win.query.length > 0
                ? ""
                : qsTranslate("FinnOS", "Open a .zip or .tar archive, or create a backup.")
            actionText: win.query.length > 0 ? "" : qsTranslate("FinnOS", "New Backup")
            onActionClicked: {
                ArchiveCtrl.createArchiveFromHome("Documents-backup")
                win.activeNavId = "contents"
            }
        }
    }

    // ---- Opened Archive Contents ----
    Item {
        visible: win.activeNavId === "contents"
        anchors.fill: parent

        Column {
            visible: ArchiveCtrl.archivePath.length > 0 && win.filteredEntries.length > 0
            anchors.fill: parent
            spacing: 0

            // Archive Context Strip
            Item {
                width: parent.width
                height: 30

                Text {
                    anchors.left: parent.left
                    anchors.leftMargin: 10
                    anchors.right: countLbl.left
                    anchors.rightMargin: 12
                    anchors.verticalCenter: parent.verticalCenter
                    text: ArchiveCtrl.archivePath
                    textFormat: Text.PlainText
                    color: FinnTheme.mute
                    font.family: FinnTheme.fontMono
                    font.pixelSize: 11
                    elide: Text.ElideMiddle
                }

                Text {
                    id: countLbl
                    anchors.right: parent.right
                    anchors.rightMargin: 10
                    anchors.verticalCenter: parent.verticalCenter
                    text: win.filteredEntries.length === 1
                        ? qsTranslate("FinnOS", "1 item")
                        : qsTranslate("FinnOS", "%1 items").arg(win.filteredEntries.length)
                    color: FinnTheme.mute
                    font.family: FinnTheme.fontFamily
                    font.pixelSize: 11
                }

                FinnDivider {
                    anchors.left: parent.left
                    anchors.right: parent.right
                    anchors.bottom: parent.bottom
                }
            }

            ListView {
                width: parent.width
                height: Math.max(0, parent.height - 30)
                model: win.filteredEntries
                topMargin: 4
                bottomMargin: 4
                spacing: 1
                clip: true

                delegate: Item {
                    width: ListView.view.width
                    height: 32
                    readonly property string entryDir: win.parentDir(modelData.name)
                    readonly property string entryBase: win.baseName(modelData.name)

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

                    TextMetrics {
                        id: baseMetric
                        font.family: FinnTheme.fontFamily
                        font.pixelSize: 13
                        text: entryBase || modelData.name || ""
                    }

                    Row {
                        anchors.fill: parent
                        anchors.leftMargin: 10
                        anchors.rightMargin: 10
                        spacing: 9

                        FinnIcon {
                            name: modelData.isDir ? "folder-filled" : "file-text"
                            size: 16
                            tint: modelData.isDir ? FinnTheme.accent : FinnTheme.dim
                            anchors.verticalCenter: parent.verticalCenter
                        }

                        Text {
                            text: entryBase || modelData.name || ""
                            textFormat: Text.PlainText
                            color: FinnTheme.ink
                            font.family: FinnTheme.fontFamily
                            font.pixelSize: 13
                            elide: Text.ElideRight
                            width: entryDir.length > 0
                                ? Math.min(implicitWidth, parent.width * 0.52)
                                : Math.max(40, parent.width - 28)
                            anchors.verticalCenter: parent.verticalCenter
                        }

                        Text {
                            visible: entryDir.length > 0
                            text: entryDir
                            textFormat: Text.PlainText
                            color: FinnTheme.mute
                            font.family: FinnTheme.fontMono
                            font.pixelSize: 11
                            elide: Text.ElideMiddle
                            width: Math.max(24, parent.width - 38 - Math.min(parent.width * 0.52, baseMetric.advanceWidth))
                            anchors.verticalCenter: parent.verticalCenter
                        }
                    }
                }
            }
        }

        FinnEmptyState {
            visible: ArchiveCtrl.archivePath.length === 0 || win.filteredEntries.length === 0
            anchors.fill: parent
            iconName: win.query.length > 0 ? "search-01" : "layers"
            headline: win.query.length > 0
                ? qsTranslate("FinnOS", "No matching entries")
                : (ArchiveCtrl.archivePath.length > 0
                    ? qsTranslate("FinnOS", "Empty archive")
                    : qsTranslate("FinnOS", "No archive open"))
            description: win.query.length > 0
                ? ""
                : (ArchiveCtrl.archivePath.length > 0
                    ? ""
                    : qsTranslate("FinnOS", "Select an archive from Archives to inspect it."))
        }
    }
}
