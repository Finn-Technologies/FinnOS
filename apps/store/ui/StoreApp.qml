// Store — Redesigned FinnOS Software Center.
// Seamless FinnOS + Linux app experience following FinnUI design tokens,
// with zero platform tags, editorial Discover shelves, category exploration,
// full-space app detail views, and local .exe / .apk / .finnapp / .flatpak sideloading.

import QtQuick
import QtQuick.Layouts
import FinnUI 1.0

FinnApplicationWindow {
    id: win
    width: FinnLaunchWidth > 0 ? FinnLaunchWidth : 1080
    height: FinnLaunchHeight > 0 ? FinnLaunchHeight : 700
    appTitle: qsTranslate("FinnOS", "Store")
    pageTitle: StoreCtrl.detailOpen
        ? ""
        : (StoreCtrl.searchQuery.trim().length > 0
            ? qsTranslate("FinnOS", "Results for \"%1\"").arg(StoreCtrl.searchQuery.trim())
            : tabTitle(StoreCtrl.activeTab))
    activeNavId: StoreCtrl.activeTab
    showSidebarSearch: true
    mobileDetailOpen: true

    property int heroIndex: 0

    readonly property var categoryPills: [
        { id: "popular",     label: qsTranslate("FinnOS", "Popular") },
        { id: "trending",    label: qsTranslate("FinnOS", "Trending") },
        { id: "recently-updated", label: qsTranslate("FinnOS", "New & Updated") },
        { id: "Office",      label: qsTranslate("FinnOS", "Productivity") },
        { id: "Development", label: qsTranslate("FinnOS", "Developer") },
        { id: "Graphics",    label: qsTranslate("FinnOS", "Graphics") },
        { id: "AudioVideo",  label: qsTranslate("FinnOS", "Audio & Video") },
        { id: "Game",        label: qsTranslate("FinnOS", "Games") },
        { id: "Utility",     label: qsTranslate("FinnOS", "Utilities") }
    ]

    navItems: [
        { id: "discover",  label: qsTranslate("FinnOS", "Discover"),  icon: "compass",  badgeColor: "#007BFF", section: "browse" },
        { id: "apps",      label: qsTranslate("FinnOS", "Apps"),      icon: "grid",     badgeColor: "#0A84FF", section: "browse" },
        { id: "installed", label: qsTranslate("FinnOS", "Installed"), icon: "package",  badgeColor: "#16A34A", section: "library" },
        { id: "updates",   label: qsTranslate("FinnOS", "Updates"),   icon: "download", badgeColor: "#D97706", section: "library" }
    ]

    function tabTitle(tabId) {
        for (var i = 0; i < navItems.length; ++i) {
            if (navItems[i].id === tabId) return navItems[i].label
        }
        return "Discover"
    }

    function iconSourceFor(iconName) {
        if (!iconName || iconName.length === 0) return "image://finn-icon/files"
        if (iconName.indexOf("https://") === 0 || iconName.indexOf("http://") === 0) return iconName
        if (iconName.indexOf("file://") === 0 || iconName.indexOf("image://") === 0) return iconName
        if (iconName.indexOf("/") === 0) return "file://" + iconName
        var clean = iconName.replace(/\.svg$/i, "")
        return "image://finn-icon/" + clean
    }

    onNavSelected: (id) => {
        if (StoreCtrl.detailOpen) StoreCtrl.closeAppDetail()
        StoreCtrl.activeTab = id
        StoreCtrl.searchQuery = ""
    }
    onSidebarSearchTextChanged: {
        if (StoreCtrl.detailOpen && sidebarSearchText.trim().length > 0) {
            StoreCtrl.closeAppDetail()
        }
        StoreCtrl.searchQuery = sidebarSearchText
    }

    Connections {
        target: StoreCtrl
        function onToastRequested(message, severity) {
            win.showToast(message, severity || "info")
        }
    }

    Timer {
        interval: 6500
        running: !StoreCtrl.detailOpen && StoreCtrl.activeTab === "discover" &&
                 StoreCtrl.searchQuery.trim().length === 0 && StoreCtrl.heroItems.length > 1
        repeat: true
        onTriggered: win.heroIndex = (win.heroIndex + 1) % Math.max(1, StoreCtrl.heroItems.length)
    }

    headerActions: [
        FinnButton {
            visible: !StoreCtrl.detailOpen && StoreCtrl.activeTab === "updates"
            text: qsTranslate("FinnOS", "Check Updates")
            variant: "secondary"
            implicitHeight: 28
            radius: 6
            onClicked: StoreCtrl.checkForUpdates()
        },
        FinnButton {
            visible: !StoreCtrl.detailOpen && StoreCtrl.activeTab === "updates" && StoreCtrl.updatesCount > 0
            text: "Update All (" + StoreCtrl.updatesCount + ")"
            variant: "primary"
            implicitHeight: 28
            radius: 6
            onClicked: StoreCtrl.updateAll()
        },
        FinnButton {
            visible: !StoreCtrl.detailOpen && StoreCtrl.searchQuery.trim().length >= 2
            text: StoreCtrl.busy ? qsTranslate("FinnOS", "Searching...") : qsTranslate("FinnOS", "Search Online")
            variant: "primary"
            implicitHeight: 28
            radius: 6
            enabled: !StoreCtrl.busy
            onClicked: StoreCtrl.searchOnline(StoreCtrl.searchQuery)
        },
        FinnButton {
            visible: !StoreCtrl.detailOpen
            text: qsTranslate("FinnOS", "Install File")
            variant: "secondary"
            implicitHeight: 28
            radius: 6
            onClicked: StoreCtrl.browseLocalPackage()
        }
    ]

    // ── REUSABLE APP ICON COMPONENT ─────────────────────────────────────────
    component StoreAppIcon: FinnSquircle {
        id: iconWrap
        property string iconName: ""
        property string accentHex: "#007BFF"
        property real iconRadius: FinnTheme.radiusMd
        radius: iconRadius
        color: FinnTheme.dark ? FinnTheme.surfaceInput : FinnTheme.surfaceCanvas
        borderColor: FinnTheme.hairSoft
        borderWidth: 0.5
        specularRim: false
        clip: true

        Image {
            id: img
            anchors.fill: parent
            anchors.margins: (iconWrap.iconName.indexOf("http") === 0 || iconWrap.iconName.indexOf("/") === 0) ? 4 : 8
            source: win.iconSourceFor(iconWrap.iconName)
            fillMode: Image.PreserveAspectFit
            smooth: true
            asynchronous: true
            cache: true
        }

        FinnIcon {
            visible: img.status === Image.Error || img.status === Image.Null
            anchors.centerIn: parent
            name: "grid"
            size: Math.round(parent.width * 0.45)
            tint: FinnTheme.dim
        }
    }

    function categoryLabel(category) {
        const labels = {
            "audio": qsTranslate("FinnOS", "Audio"),
            "development": qsTranslate("FinnOS", "Development"),
            "education": qsTranslate("FinnOS", "Education"),
            "game": qsTranslate("FinnOS", "Games"),
            "graphics": qsTranslate("FinnOS", "Graphics"),
            "network": qsTranslate("FinnOS", "Internet"),
            "office": qsTranslate("FinnOS", "Productivity"),
            "science": qsTranslate("FinnOS", "Science"),
            "system": qsTranslate("FinnOS", "System"),
            "utility": qsTranslate("FinnOS", "Utilities"),
            "video": qsTranslate("FinnOS", "Video")
        }
        const key = category.toLowerCase()
        return Object.prototype.hasOwnProperty.call(labels, key) ? labels[key] : qsTranslate("FinnOS", category)
    }

    // ── REUSABLE ACTION PILL (GET / OPEN / UPDATE / PROGRESS) ───────────────
    component StoreActionButton: Item {
        id: actRoot
        property string appId: ""
        property bool installed: false
        property bool updateAvailable: false
        property bool canRetry: false
        readonly property var task: StoreCtrl.taskStates[appId]
        readonly property real taskProgress: task ? task.progress : -1
        readonly property bool taskActive: !!task
        implicitWidth: taskActive ? 104 : 74
        implicitHeight: 28

        FinnSquircle {
            id: actPill
            anchors.fill: parent
            radius: FinnTheme.radiusPill
            color: actRoot.taskActive
                ? (FinnTheme.dark ? FinnTheme.surfaceInput : FinnTheme.surfaceCanvas)
                : (actRoot.updateAvailable
                    ? FinnTheme.accent
                    : (actRoot.installed
                        ? (actMouse.containsMouse ? FinnTheme.surfaceHover : (FinnTheme.dark ? FinnTheme.surfaceInput : FinnTheme.surfaceCanvas))
                        : (actMouse.containsMouse ? FinnTheme.on : FinnTheme.accent)))
            borderColor: actRoot.taskActive
                ? FinnTheme.withAlpha(FinnTheme.accent, 0.24)
                : (actRoot.installed && !actRoot.updateAvailable
                    ? FinnTheme.hair : "transparent")
            borderWidth: 0.5
            specularRim: false

            // Progress fill clipped cleanly to the pill capsule
            Item {
                visible: actRoot.taskProgress > 0
                anchors.left: parent.left
                anchors.top: parent.top
                anchors.bottom: parent.bottom
                width: parent.width * Math.max(0, Math.min(1, actRoot.taskProgress))
                clip: true

                Behavior on width {
                    enabled: !FinnTheme.reducedMotion
                    NumberAnimation { duration: 160; easing.type: Easing.OutCubic }
                }

                Rectangle {
                    width: actPill.width
                    height: actPill.height
                    radius: height / 2
                    color: FinnTheme.withAlpha(FinnTheme.accent, 0.22)
                }
            }

            Text {
                anchors.centerIn: parent
                width: parent.width - 12
                horizontalAlignment: Text.AlignHCenter
                elide: Text.ElideRight
                text: actRoot.taskActive
                    ? (actRoot.taskProgress >= 0 ? qsTranslate("FinnOS", "%1%").arg(Math.round(actRoot.taskProgress * 100)) : actRoot.task.state)
                    : (actRoot.canRetry ? qsTranslate("FinnOS", "Retry") : (actRoot.updateAvailable ? qsTranslate("FinnOS", "Update") : (actRoot.installed ? qsTranslate("FinnOS", "Open") : qsTranslate("FinnOS", "Get"))))
                color: actRoot.taskActive
                    ? FinnTheme.accent
                    : (actRoot.installed && !actRoot.updateAvailable ? FinnTheme.ink : "#FFFFFF")
                font.family: FinnTheme.fontFamily
                font.pixelSize: 12
                font.weight: Font.Medium
            }

            MouseArea {
                id: actMouse
                anchors.fill: parent
                hoverEnabled: true
                enabled: !actRoot.taskActive
                cursorShape: Qt.PointingHandCursor
                onClicked: (mouse) => {
                    mouse.accepted = true
                    if (actRoot.installed && !actRoot.updateAvailable) {
                        StoreCtrl.launchApp(actRoot.appId)
                    } else {
                        StoreCtrl.installApp(actRoot.appId)
                    }
                }
            }
        }
    }

    // ── REUSABLE APP ROW CARD ───────────────────────────────────────────────
    component StoreAppCard: FinnSquircle {
        id: card
        property var appData: ({})
        readonly property var liveTask: StoreCtrl.taskStates[appData.appId || ""]
        height: 76
        radius: FinnTheme.radiusLg
        color: cardMouse.containsMouse
            ? (FinnTheme.dark ? FinnTheme.withAlpha("#FFFFFF", 0.06) : "#FFFFFF")
            : (FinnTheme.dark ? FinnTheme.tile : "#FFFFFF")
        borderColor: cardMouse.containsMouse ? FinnTheme.hair : FinnTheme.hairSoft
        borderWidth: 0.75
        specularRim: false

        Behavior on color {
            enabled: !FinnTheme.reducedMotion
            ColorAnimation { duration: 120 }
        }

        MouseArea {
            id: cardMouse
            anchors.fill: parent
            hoverEnabled: true
            cursorShape: Qt.PointingHandCursor
            onClicked: StoreCtrl.openAppDetail(card.appData.appId || "")
        }

        RowLayout {
            anchors.fill: parent
            anchors.leftMargin: 12
            anchors.rightMargin: 14
            spacing: 12

            StoreAppIcon {
                Layout.preferredWidth: 48
                Layout.preferredHeight: 48
                iconName: card.appData.iconName || ""
                accentHex: card.appData.accentHex || "#007BFF"
                iconRadius: 11
            }

            ColumnLayout {
                Layout.fillWidth: true
                spacing: 2

                RowLayout {
                    Layout.fillWidth: true
                    spacing: 5

                    Text {
                        Layout.fillWidth: true
                        text: card.appData.name || ""
                        color: FinnTheme.ink
                        font.family: FinnTheme.fontFamily
                        font.pixelSize: 13
                        font.weight: Font.Medium
                        elide: Text.ElideRight
                    }
                }

                Text {
                    Layout.fillWidth: true
                    text: card.appData.subtitle || ""
                    color: FinnTheme.dim
                    font.family: FinnTheme.fontFamily
                    font.pixelSize: 11
                    elide: Text.ElideRight
                }

                Text {
                    Layout.fillWidth: true
                    visible: !!card.liveTask || (card.appData.category || "").length > 0
                    text: card.liveTask
                        ? card.liveTask.state
                        : ((card.appData.category || "") + ((card.appData.developer || "").length > 0 ? (" · " + card.appData.developer) : ""))
                    color: card.liveTask ? FinnTheme.accent : FinnTheme.mute
                    font.family: FinnTheme.fontFamily
                    font.pixelSize: 10
                    elide: Text.ElideRight
                }
            }

            StoreActionButton {
                appId: card.appData.appId || ""
                installed: !!card.appData.installed
                updateAvailable: !!card.appData.updateAvailable
            }
        }
    }

    // ── MAIN CONTENT AREA ───────────────────────────────────────────────────
    Item {
        id: storeRoot
        anchors.fill: parent
        clip: true

        Keys.onEscapePressed: {
            if (StoreCtrl.localPackageOpen) StoreCtrl.closeLocalPackage()
            else if (StoreCtrl.detailOpen) StoreCtrl.closeAppDetail()
        }

        // ── BROWSE & DISCOVER VIEW ──────────────────────────────────────────
        Flickable {
            id: scroller
            anchors.fill: parent
            contentWidth: width
            contentHeight: contentCol.implicitHeight + 32
            clip: true
            boundsBehavior: Flickable.StopAtBounds
            enabled: !StoreCtrl.detailOpen
            opacity: StoreCtrl.detailOpen ? 0.0 : 1.0
            scale: StoreCtrl.detailOpen ? 0.985 : 1.0
            transformOrigin: Item.Center

            Behavior on opacity {
                enabled: !FinnTheme.reducedMotion
                NumberAnimation { duration: 180; easing.type: Easing.OutCubic }
            }
            Behavior on scale {
                enabled: !FinnTheme.reducedMotion
                NumberAnimation { duration: 220; easing.type: Easing.OutCubic }
            }

            Column {
                id: contentCol
                width: parent.width
                spacing: 22

                // ── DISCOVER VIEW ───────────────────────────────────────────
                Column {
                    width: parent.width
                    spacing: 22
                    visible: StoreCtrl.activeTab === "discover" && StoreCtrl.searchQuery.trim().length === 0

                    // Editorial Hero Showcase
                    FinnSquircle {
                        id: heroCard
                        readonly property var hero: StoreCtrl.heroItems.length > 0
                            ? StoreCtrl.heroItems[Math.min(win.heroIndex, StoreCtrl.heroItems.length - 1)]
                            : null
                        visible: hero !== null
                        width: parent.width
                        height: 192
                        radius: FinnTheme.radiusLg + 4
                        color: heroMa.containsPress ? FinnTheme.surfacePressed
                             : (heroMa.containsMouse ? Qt.tint(FinnTheme.tile, FinnTheme.surfaceHover) : FinnTheme.tile)
                        borderColor: heroMa.containsMouse ? FinnTheme.withAlpha(FinnTheme.accent, 0.45) : FinnTheme.hair
                        borderWidth: 0.75
                        specularRim: false
                        clip: true

                        MouseArea {
                            id: heroMa
                            anchors.fill: parent
                            hoverEnabled: true
                            cursorShape: Qt.PointingHandCursor
                            onClicked: if (heroCard.hero) StoreCtrl.openAppDetail(heroCard.hero.appId)
                        }

                        RowLayout {
                            anchors.fill: parent
                            anchors.margins: 24
                            spacing: 20

                            ColumnLayout {
                                Layout.fillWidth: true
                                spacing: 8

                                Text {
                                    text: (heroCard.hero && heroCard.hero.editorialTag && heroCard.hero.editorialTag.length > 0)
                                        ? heroCard.hero.editorialTag
                                        : "Featured"
                                    color: heroCard.hero ? (heroCard.hero.accentHex || FinnTheme.accent) : FinnTheme.accent
                                    font.family: FinnTheme.fontFamily
                                    font.pixelSize: 12
                                    font.weight: Font.Medium
                                }

                                Text {
                                    Layout.fillWidth: true
                                    text: heroCard.hero ? heroCard.hero.name : ""
                                    color: FinnTheme.ink
                                    font.family: FinnTheme.fontFamily
                                    font.pixelSize: 24
                                    font.weight: Font.DemiBold
                                    elide: Text.ElideRight
                                }

                                Text {
                                    Layout.fillWidth: true
                                    text: heroCard.hero ? heroCard.hero.subtitle : ""
                                    color: FinnTheme.dim
                                    font.family: FinnTheme.fontFamily
                                    font.pixelSize: 13
                                    wrapMode: Text.WordWrap
                                    maximumLineCount: 2
                                    elide: Text.ElideRight
                                }

                                Item { Layout.preferredHeight: 6 }

                                RowLayout {
                                    spacing: 10

                                    StoreActionButton {
                                        appId: heroCard.hero ? (heroCard.hero.appId || "") : ""
                                        installed: heroCard.hero ? !!heroCard.hero.installed : false
                                        updateAvailable: heroCard.hero ? !!heroCard.hero.updateAvailable : false
                                    }

                                    // Hero carousel dot switcher
                                    Row {
                                        visible: StoreCtrl.heroItems.length > 1
                                        spacing: 6
                                        Layout.leftMargin: 8

                                        Repeater {
                                            model: StoreCtrl.heroItems.length
                                            delegate: Rectangle {
                                                width: index === win.heroIndex ? 18 : 6
                                                height: 6
                                                radius: 3
                                                color: index === win.heroIndex
                                                    ? FinnTheme.accent
                                                    : FinnTheme.withAlpha(FinnTheme.ink, 0.22)
                                                Behavior on width {
                                                    enabled: !FinnTheme.reducedMotion
                                                    NumberAnimation { duration: 180; easing.type: Easing.OutCubic }
                                                }
                                                MouseArea {
                                                    anchors.fill: parent
                                                    anchors.margins: -4
                                                    cursorShape: Qt.PointingHandCursor
                                                    onClicked: (m) => { m.accepted = true; win.heroIndex = index }
                                                }
                                            }
                                        }
                                    }
                                }
                            }

                            StoreAppIcon {
                                Layout.preferredWidth: 88
                                Layout.preferredHeight: 88
                                iconName: heroCard.hero ? (heroCard.hero.iconName || "") : ""
                                accentHex: heroCard.hero ? (heroCard.hero.accentHex || "#007BFF") : "#007BFF"
                                iconRadius: 20
                            }
                        }
                    }

                    // Quick Category Chips
                    Flickable {
                        width: parent.width
                        height: 34
                        contentWidth: catRow.implicitWidth
                        clip: true
                        boundsBehavior: Flickable.StopAtBounds

                        Row {
                            id: catRow
                            spacing: 8

                            Repeater {
                                model: win.categoryPills
                                delegate: FinnSquircle {
                                    height: 30
                                    width: catLbl.implicitWidth + 24
                                    radius: FinnTheme.radiusPill
                                    color: catMouse.containsMouse
                                        ? FinnTheme.surfaceHover
                                        : (FinnTheme.dark ? FinnTheme.tile : "#FFFFFF")
                                    borderColor: FinnTheme.hair
                                    borderWidth: 0.5
                                    specularRim: false

                                    Text {
                                        id: catLbl
                                        anchors.centerIn: parent
                                        text: modelData.label
                                        color: FinnTheme.ink
                                        font.family: FinnTheme.fontFamily
                                        font.pixelSize: 12
                                        font.weight: Font.Medium
                                    }

                                    MouseArea {
                                        id: catMouse
                                        anchors.fill: parent
                                        hoverEnabled: true
                                        cursorShape: Qt.PointingHandCursor
                                        onClicked: {
                                            StoreCtrl.flathubCollection = modelData.id
                                            StoreCtrl.activeTab = "apps"
                                        }
                                    }
                                }
                            }
                        }
                    }

                    // Editorial Shelves (Popular Now, Essentials, Create & Code)
                    Repeater {
                        model: StoreCtrl.discoverShelves
                        delegate: Column {
                            width: contentCol.width
                            spacing: 12

                            RowLayout {
                                width: parent.width

                                Column {
                                    Layout.fillWidth: true
                                    spacing: 2

                                    Text {
                                        text: modelData.title || ""
                                        color: FinnTheme.ink
                                        font.family: FinnTheme.fontFamily
                                        font.pixelSize: 17
                                        font.weight: Font.DemiBold
                                    }

                                    Text {
                                        text: modelData.subtitle || ""
                                        color: FinnTheme.dim
                                        font.family: FinnTheme.fontFamily
                                        font.pixelSize: 12
                                    }
                                }

                                FinnButton {
                                    text: qsTranslate("FinnOS", "See All")
                                    variant: "ghost"
                                    implicitHeight: 28
                                    onClicked: StoreCtrl.activeTab = modelData.tabId || "apps"
                                }
                            }

                            Grid {
                                width: parent.width
                                columns: width >= 620 ? 2 : 1
                                columnSpacing: 12
                                rowSpacing: 10

                                Repeater {
                                    model: modelData.items || []
                                    delegate: StoreAppCard {
                                        width: parent.columns === 2
                                            ? Math.floor((parent.width - parent.columnSpacing) / 2)
                                            : parent.width
                                        appData: modelData
                                    }
                                }
                            }
                        }
                    }
                }

                // ── APPS / INSTALLED / UPDATES / SEARCH GRID ────────────────
                Column {
                    width: parent.width
                    spacing: 14
                    visible: StoreCtrl.activeTab !== "discover" || StoreCtrl.searchQuery.trim().length > 0

                    // Category filter bar on Apps tab
                    Flickable {
                        visible: StoreCtrl.activeTab === "apps" && StoreCtrl.searchQuery.trim().length === 0
                        width: parent.width
                        height: 34
                        contentWidth: filterRow.implicitWidth
                        clip: true
                        boundsBehavior: Flickable.StopAtBounds

                        Row {
                            id: filterRow
                            spacing: 8

                            Repeater {
                                model: win.categoryPills
                                delegate: FinnSquircle {
                                    readonly property bool selected: StoreCtrl.flathubCollection === modelData.id
                                    height: 30
                                    width: fLbl.implicitWidth + 24
                                    radius: FinnTheme.radiusPill
                                    color: selected
                                        ? FinnTheme.accent
                                        : (fMouse.containsMouse ? FinnTheme.surfaceHover : (FinnTheme.dark ? FinnTheme.tile : "#FFFFFF"))
                                    borderColor: selected ? FinnTheme.accent : FinnTheme.hair
                                    borderWidth: 0.5
                                    specularRim: false

                                    Text {
                                        id: fLbl
                                        anchors.centerIn: parent
                                        text: modelData.label
                                        color: selected ? "#FFFFFF" : FinnTheme.ink
                                        font.family: FinnTheme.fontFamily
                                        font.pixelSize: 12
                                        font.weight: Font.Medium
                                    }

                                    MouseArea {
                                        id: fMouse
                                        anchors.fill: parent
                                        hoverEnabled: true
                                        cursorShape: Qt.PointingHandCursor
                                        onClicked: StoreCtrl.flathubCollection = modelData.id
                                    }
                                }
                            }
                        }
                    }

                    // Busy indicator strip
                    Text {
                        visible: StoreCtrl.busy && StoreCtrl.busyMessage.length > 0
                        text: StoreCtrl.busyMessage
                        color: FinnTheme.accent
                        font.family: FinnTheme.fontFamily
                        font.pixelSize: 12
                    }

                    // 2-Column App Grid
                    Grid {
                        width: parent.width
                        columns: width >= 620 ? 2 : 1
                        columnSpacing: 12
                        rowSpacing: 10

                        Repeater {
                            model: StoreCtrl
                            delegate: StoreAppCard {
                                width: parent.columns === 2
                                    ? Math.floor((parent.width - parent.columnSpacing) / 2)
                                    : parent.width
                                appData: ({
                                    appId: model.appId,
                                    name: model.name,
                                    subtitle: model.subtitle,
                                    developer: model.developer,
                                    category: model.category,
                                    iconName: model.iconName,
                                    accentHex: model.accentHex,
                                    installed: model.installed,
                                    updateAvailable: model.updateAvailable
                                })
                            }
                        }
                    }

                    // Empty state
                    FinnSquircle {
                        visible: StoreCtrl.totalCount === 0 && !StoreCtrl.busy
                        width: parent.width
                        height: 140
                        radius: FinnTheme.radiusLg
                        color: FinnTheme.dark ? FinnTheme.tile : "#FFFFFF"
                        borderColor: FinnTheme.hairSoft
                        borderWidth: 0.5
                        specularRim: false

                        Column {
                            anchors.centerIn: parent
                            spacing: 6

                            Text {
                                anchors.horizontalCenter: parent.horizontalCenter
                                text: StoreCtrl.activeTab === "updates"
                                    ? "Everything is up to date"
                                    : "No matching apps found"
                                color: FinnTheme.ink
                                font.family: FinnTheme.fontFamily
                                font.pixelSize: 15
                                font.weight: Font.Medium
                            }

                            Text {
                                anchors.horizontalCenter: parent.horizontalCenter
                                text: StoreCtrl.searchQuery.trim().length > 0
                                    ? "Try a different keyword or click Search Online."
                                    : "You can also install local packages using Install File."
                                color: FinnTheme.dim
                                font.family: FinnTheme.fontFamily
                                font.pixelSize: 12
                            }
                        }
                    }

                    // Load More button
                    Item {
                        visible: StoreCtrl.activeTab === "apps" &&
                                 StoreCtrl.searchQuery.trim().length === 0 &&
                                 StoreCtrl.flathubHasMore
                        width: parent.width
                        height: 44

                        FinnButton {
                            anchors.centerIn: parent
                            text: StoreCtrl.busy ? qsTranslate("FinnOS", "Loading...") : qsTranslate("FinnOS", "Load More Apps")
                            variant: "secondary"
                            enabled: !StoreCtrl.busy
                            onClicked: StoreCtrl.loadMoreFlathub()
                        }
                    }
                }
            }
        }

        // ── FULL-SPACE APP DETAIL VIEW ──────────────────────────────────────
        Flickable {
            id: detailView
            anchors.fill: parent
            contentWidth: width
            contentHeight: detailCol.implicitHeight + 36
            clip: true
            boundsBehavior: Flickable.StopAtBounds
            visible: opacity > 0.01
            opacity: StoreCtrl.detailOpen ? 1.0 : 0.0
            y: StoreCtrl.detailOpen ? 0 : 18

            Behavior on opacity {
                enabled: !FinnTheme.reducedMotion
                NumberAnimation { duration: 180; easing.type: Easing.OutCubic }
            }
            Behavior on y {
                enabled: !FinnTheme.reducedMotion
                NumberAnimation { duration: 220; easing.type: Easing.OutCubic }
            }

            readonly property var app: StoreCtrl.selectedApp

            Column {
                id: detailCol
                width: parent.width
                spacing: 20

                FinnButton {
                    text: qsTranslate("FinnOS", "Back")
                    iconName: "chevron-left"
                    variant: "ghost"
                    implicitHeight: 32
                    onClicked: StoreCtrl.closeAppDetail()
                }

                // Header Hero
                RowLayout {
                    width: parent.width
                    spacing: 18

                    StoreAppIcon {
                        Layout.preferredWidth: 76
                        Layout.preferredHeight: 76
                        iconName: detailView.app.iconName || ""
                        accentHex: detailView.app.accentHex || "#007BFF"
                        iconRadius: 18
                    }

                    ColumnLayout {
                        Layout.fillWidth: true
                        spacing: 4

                        Text {
                            Layout.fillWidth: true
                            text: detailView.app.name || ""
                            color: FinnTheme.ink
                            font.family: FinnTheme.fontFamily
                            font.pixelSize: 22
                            font.weight: Font.DemiBold
                            elide: Text.ElideRight
                        }

                        Text {
                            Layout.fillWidth: true
                            text: detailView.app.subtitle || ""
                            color: FinnTheme.dim
                            font.family: FinnTheme.fontFamily
                            font.pixelSize: 13
                            wrapMode: Text.WordWrap
                        }

                        Text {
                            text: (detailView.app.developer || "") +
                                  (detailView.app.verified ? " · " + qsTranslate("FinnOS", "Verified Publisher") : "")
                            color: detailView.app.verified ? FinnTheme.accent : FinnTheme.mute
                            font.family: FinnTheme.fontFamily
                            font.pixelSize: 11
                            font.weight: Font.Medium
                        }
                    }

                    ColumnLayout {
                        spacing: 8
                        Layout.alignment: Qt.AlignVCenter

                        StoreActionButton {
                            implicitWidth: 104
                            implicitHeight: 32
                            appId: detailView.app.appId || ""
                            installed: !!detailView.app.installed
                            updateAvailable: !!detailView.app.updateAvailable
                            canRetry: !!detailView.app.taskError && (!installed || updateAvailable)
                        }

                        FinnButton {
                            visible: !!detailView.app.installed &&
                                     (detailView.app.ecosystemId || "") !== "native"
                            text: qsTranslate("FinnOS", "Uninstall")
                            enabled: !detailView.app.taskState
                            variant: "ghost"
                            implicitHeight: 28
                            onClicked: StoreCtrl.uninstallApp(detailView.app.appId || "")
                        }
                    }
                }

                Text {
                    visible: !!detailView.app.taskError
                    width: parent.width
                    wrapMode: Text.Wrap
                    text: detailView.app.taskError || ""
                    color: FinnTheme.danger
                    font.family: FinnTheme.fontFamily
                    font.pixelSize: 12
                }

                // Clean Metrics Strip (expands with live download speed & ETA while installing)
                FinnSquircle {
                    width: parent.width
                    height: metricsCol.implicitHeight + 24
                    radius: FinnTheme.radiusLg
                    color: FinnTheme.tile
                    borderColor: FinnTheme.hairSoft
                    borderWidth: 0.75
                    specularRim: false

                    Column {
                        id: metricsCol
                        anchors.left: parent.left
                        anchors.right: parent.right
                        anchors.top: parent.top
                        anchors.margins: 12
                        spacing: 12

                        RowLayout {
                            width: parent.width
                            spacing: 8

                            Repeater {
                                model: [
                                    { label: qsTranslate("FinnOS", "Category"), val: (detailView.app.category ? win.categoryLabel(detailView.app.category) : qsTranslate("FinnOS", "App")), weight: 1.0 },
                                    { label: qsTranslate("FinnOS", "Version"),  val: detailView.app.version || qsTranslate("FinnOS", "Latest"), weight: 0.9 },
                                    { label: qsTranslate("FinnOS", "Size"),     val: detailView.app.sizeLabel || "—", weight: 0.7 },
                                    { label: qsTranslate("FinnOS", "Status"), val: detailView.app.taskState || (detailView.app.taskError ? qsTranslate("FinnOS", "Operation failed")
                                        : (detailView.app.installed ? qsTranslate("FinnOS", "Installed") : qsTranslate("FinnOS", "Available"))), weight: 1.6 }
                                ]
                                delegate: ColumnLayout {
                                    Layout.fillWidth: true
                                    Layout.preferredWidth: modelData.weight * 100
                                    spacing: 4

                                    Text {
                                        Layout.fillWidth: true
                                        horizontalAlignment: Text.AlignHCenter
                                        text: modelData.label
                                        color: FinnTheme.mute
                                        font.family: FinnTheme.fontFamily
                                        font.pixelSize: 11
                                        font.weight: Font.Normal
                                    }
                                    Text {
                                        Layout.fillWidth: true
                                        horizontalAlignment: Text.AlignHCenter
                                        text: modelData.val
                                        color: FinnTheme.ink
                                        font.family: FinnTheme.fontFamily
                                        font.pixelSize: 13
                                        font.weight: Font.Medium
                                        elide: Text.ElideRight
                                    }
                                }
                            }
                        }

                        Rectangle {
                            visible: !!detailView.app.taskState
                            width: parent.width
                            height: 1
                            color: FinnTheme.hairSoft
                        }

                        RowLayout {
                            visible: !!detailView.app.taskState
                            width: parent.width
                            spacing: 8

                            ColumnLayout {
                                Layout.fillWidth: true
                                Layout.preferredWidth: 1
                                spacing: 4

                                Text {
                                    Layout.fillWidth: true
                                    horizontalAlignment: Text.AlignHCenter
                                    text: qsTranslate("FinnOS", "Download Speed")
                                    color: FinnTheme.mute
                                    font.family: FinnTheme.fontFamily
                                    font.pixelSize: 11
                                    font.weight: Font.Normal
                                }
                                Text {
                                    Layout.fillWidth: true
                                    horizontalAlignment: Text.AlignHCenter
                                    text: detailView.app.taskSpeed || "—"
                                    color: detailView.app.taskSpeed ? FinnTheme.accent : FinnTheme.dim
                                    font.family: FinnTheme.fontFamily
                                    font.pixelSize: 13
                                    font.weight: Font.Medium
                                }
                            }

                            ColumnLayout {
                                Layout.fillWidth: true
                                Layout.preferredWidth: 1
                                spacing: 4

                                Text {
                                    Layout.fillWidth: true
                                    horizontalAlignment: Text.AlignHCenter
                                    text: qsTranslate("FinnOS", "ETA")
                                    color: FinnTheme.mute
                                    font.family: FinnTheme.fontFamily
                                    font.pixelSize: 11
                                    font.weight: Font.Normal
                                }
                                Text {
                                    Layout.fillWidth: true
                                    horizontalAlignment: Text.AlignHCenter
                                    text: detailView.app.taskEta || "—"
                                    color: detailView.app.taskEta ? FinnTheme.ink : FinnTheme.dim
                                    font.family: FinnTheme.fontFamily
                                    font.pixelSize: 13
                                    font.weight: Font.Medium
                                }
                            }
                        }
                    }
                }

                // Screenshots Carousel
                Flickable {
                    visible: !!(detailView.app.screenshots && detailView.app.screenshots.length > 0)
                    width: parent.width
                    height: 220
                    contentWidth: shotRow.implicitWidth
                    clip: true
                    boundsBehavior: Flickable.StopAtBounds

                    Row {
                        id: shotRow
                        spacing: 12

                        Repeater {
                            model: detailView.app.screenshots || []
                            delegate: FinnSquircle {
                                width: 340
                                height: 214
                                radius: FinnTheme.radiusLg
                                color: FinnTheme.dark ? FinnTheme.surfaceInput : FinnTheme.surfaceCanvas
                                borderColor: FinnTheme.hair
                                borderWidth: 0.5
                                specularRim: false
                                clip: true

                                Image {
                                    anchors.fill: parent
                                    source: modelData
                                    fillMode: Image.PreserveAspectCrop
                                    asynchronous: true
                                    smooth: true
                                }
                            }
                        }
                    }
                }

                // Description Card
                FinnSquircle {
                    width: parent.width
                    height: descInner.implicitHeight + 28
                    radius: FinnTheme.radiusLg
                    color: FinnTheme.dark ? FinnTheme.tile : "#FFFFFF"
                    borderColor: FinnTheme.hairSoft
                    borderWidth: 0.75
                    specularRim: false

                    Column {
                        id: descInner
                        anchors.left: parent.left
                        anchors.right: parent.right
                        anchors.top: parent.top
                        anchors.margins: 14
                        spacing: 8

                        Text {
                            text: qsTranslate("FinnOS", "About")
                            color: FinnTheme.ink
                            font.family: FinnTheme.fontFamily
                            font.pixelSize: 14
                            font.weight: Font.DemiBold
                        }

                        Text {
                            width: parent.width
                            text: detailView.app.description || detailView.app.subtitle || ""
                            color: FinnTheme.dim
                            font.family: FinnTheme.fontFamily
                            font.pixelSize: 13
                            lineHeight: 1.45
                            wrapMode: Text.WordWrap
                        }
                    }
                }
            }
        }

        // ── LOCAL PACKAGE INSTALL SHEET (.exe, .msi, .apk, .flatpak, .finnapp) ──
        Rectangle {
            visible: StoreCtrl.localPackageOpen
            anchors.fill: parent
            z: 200
            color: FinnTheme.withAlpha("#000000", 0.38)

            MouseArea {
                anchors.fill: parent
                onClicked: StoreCtrl.closeLocalPackage()
            }

            FinnSquircle {
                anchors.centerIn: parent
                width: Math.min(460, parent.width - 40)
                height: pkgCol.implicitHeight + 40
                radius: FinnTheme.radiusLg + 4
                color: FinnTheme.bone
                borderColor: FinnTheme.hair
                borderWidth: 1
                specularRim: true
                shadow: true

                MouseArea { anchors.fill: parent }

                ColumnLayout {
                    id: pkgCol
                    anchors.left: parent.left
                    anchors.right: parent.right
                    anchors.top: parent.top
                    anchors.margins: 20
                    spacing: 12

                    Text {
                        text: qsTranslate("FinnOS", "Install Package")
                        color: FinnTheme.ink
                        font.family: FinnTheme.fontFamily
                        font.pixelSize: 17
                        font.weight: Font.DemiBold
                    }

                    FinnSquircle {
                        Layout.fillWidth: true
                        implicitHeight: pkgMetaCol.implicitHeight + 24
                        radius: FinnTheme.radiusMd
                        color: FinnTheme.dark ? FinnTheme.tile : "#FFFFFF"
                        borderColor: FinnTheme.hairSoft
                        borderWidth: 0.75
                        specularRim: false

                        ColumnLayout {
                            id: pkgMetaCol
                            anchors.left: parent.left
                            anchors.right: parent.right
                            anchors.top: parent.top
                            anchors.margins: 12
                            spacing: 4

                            Text {
                                Layout.fillWidth: true
                                text: StoreCtrl.localPackage.appName || StoreCtrl.localPackage.filename || ""
                                color: FinnTheme.ink
                                font.family: FinnTheme.fontFamily
                                font.pixelSize: 15
                                font.weight: Font.DemiBold
                                elide: Text.ElideRight
                            }

                            Text {
                                Layout.fillWidth: true
                                text: StoreCtrl.localPackage.formatLabel || ""
                                color: FinnTheme.accent
                                font.family: FinnTheme.fontFamily
                                font.pixelSize: 11
                                font.weight: Font.Medium
                            }

                            Text {
                                Layout.fillWidth: true
                                text: StoreCtrl.localPackage.summary || ""
                                color: FinnTheme.dim
                                font.family: FinnTheme.fontFamily
                                font.pixelSize: 12
                                wrapMode: Text.WordWrap
                            }

                            Text {
                                Layout.fillWidth: true
                                visible: (StoreCtrl.localPackage.runtimeNote || "").length > 0
                                text: StoreCtrl.localPackage.runtimeNote || ""
                                color: StoreCtrl.localPackage.runtimeReady ? FinnTheme.success : FinnTheme.warning
                                font.family: FinnTheme.fontFamily
                                font.pixelSize: 11
                                wrapMode: Text.WordWrap
                            }

                            Text {
                                Layout.fillWidth: true
                                visible: (StoreCtrl.localPackage.error || "").length > 0
                                text: StoreCtrl.localPackage.error || ""
                                color: FinnTheme.danger
                                font.family: FinnTheme.fontFamily
                                font.pixelSize: 11
                                wrapMode: Text.WordWrap
                            }
                        }
                    }

                    RowLayout {
                        Layout.fillWidth: true
                        spacing: 10

                        Item { Layout.fillWidth: true }

                        FinnButton {
                            text: qsTranslate("FinnOS", "Cancel")
                            variant: "secondary"
                            onClicked: StoreCtrl.closeLocalPackage()
                        }

                        FinnButton {
                            text: qsTranslate("FinnOS", "Install")
                            variant: "primary"
                            enabled: !!StoreCtrl.localPackage.valid && !!StoreCtrl.localPackage.runtimeReady
                            onClicked: StoreCtrl.confirmInstallLocalPackage()
                        }
                    }
                }
            }
        }
    }
}
