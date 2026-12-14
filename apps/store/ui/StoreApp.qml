// Store — redesigned FinnOS software centre.
//
// Discover leads with an editorial hero, browsable canonical
// categories ("Productivity", "Games", ...) and horizontal shelves.
// Apps is a virtualised grid with collection + category chips,
// relevance-ranked search (local instantly, online behind it) and
// infinite scrolling over both. Every app shows its real provider
// rating when one is reported (Flathub reports none — never faked);
// there is no Ratings & Reviews section and no star widget anywhere,
// because no provider reports reviews.
// Downloads run through a parallel/resumable engine: active tasks
// collect in the Downloads panel with speed, ETA and Cancel.

import QtQuick
import QtQuick.Layouts
import FinnUI 1.0

FinnApplicationWindow {
    id: win
    width: FinnLaunchWidth > 0 ? FinnLaunchWidth : 1080
    height: FinnLaunchHeight > 0 ? FinnLaunchHeight : 700
    appTitle: qsTranslate("FinnOS", "Store")
    fullBleedContent: true
    activeNavId: StoreCtrl.activeTab
    showSidebarSearch: true
    mobileDetailOpen: true

    property int heroIndex: 0
    property bool heroHovered: false
    property bool downloadsOpen: false
    property int shotIndex: 0
    property int shotViewerIndex: 0
    property bool shotViewerOpen: false
    property int _dlCount: 0

    readonly property var collections: [
        { id: "popular",          label: qsTranslate("FinnOS", "Popular") },
        { id: "trending",         label: qsTranslate("FinnOS", "Trending") },
        { id: "recently-updated", label: qsTranslate("FinnOS", "New") }
    ]
    readonly property var sortModes: [
        { id: "relevance", label: qsTranslate("FinnOS", "Relevance") },
        { id: "name",      label: qsTranslate("FinnOS", "Name") }
    ]

    navItems: [
        { id: "discover",  label: qsTranslate("FinnOS", "Discover"),  icon: "compass",  section: "browse" },
        { id: "apps",      label: qsTranslate("FinnOS", "Apps"),      icon: "grid",     section: "browse" },
        { id: "installed", label: qsTranslate("FinnOS", "Installed"), icon: "package",  section: "library" },
        { id: "updates",   label: StoreCtrl.updatesCount > 0
            ? qsTranslate("FinnOS", "Updates (%1)").arg(StoreCtrl.updatesCount)
            : qsTranslate("FinnOS", "Updates"), icon: "download", section: "library" }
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

    // Canonical category id -> storefront label. Falls back to the raw
    // provider string only when no canonical id is known.
    function categoryLabel(categoryId, rawCategory) {
        const labels = {
            "productivity": qsTranslate("FinnOS", "Productivity"),
            "development":  qsTranslate("FinnOS", "Developer"),
            "graphics":     qsTranslate("FinnOS", "Graphics"),
            "audio-video":  qsTranslate("FinnOS", "Audio & Video"),
            "games":        qsTranslate("FinnOS", "Games"),
            "internet":     qsTranslate("FinnOS", "Internet"),
            "utilities":    qsTranslate("FinnOS", "Utilities"),
            "system":       qsTranslate("FinnOS", "System"),
            "education":    qsTranslate("FinnOS", "Education"),
            "science":      qsTranslate("FinnOS", "Science"),
            "apps":         qsTranslate("FinnOS", "Apps")
        }
        if (categoryId && Object.prototype.hasOwnProperty.call(labels, categoryId))
            return labels[categoryId]
        return rawCategory && rawCategory.length > 0 ? qsTranslate("FinnOS", rawCategory)
                                                     : qsTranslate("FinnOS", "App")
    }

    function fmtCount(n) {
        n = Number(n) || 0
        if (n >= 1000000) return (n / 1000000).toFixed(1).replace(/\.0$/, "") + "M"
        if (n >= 1000) return (n / 1000).toFixed(1).replace(/\.0$/, "") + "k"
        return "" + n
    }

    function gridColumns(w) {
        return w >= 960 ? 3 : (w >= 620 ? 2 : 1)
    }

    function scrollShotsTo(i) {
        var n = StoreCtrl.selectedApp && StoreCtrl.selectedApp.screenshots
            ? StoreCtrl.selectedApp.screenshots.length : 0
        if (n === 0 || typeof shotsFlick === "undefined") return
        i = Math.max(0, Math.min(n - 1, i))
        shotScrollAnim.from = shotsFlick.contentX
        shotScrollAnim.to = i * 352
        shotScrollAnim.restart()
    }

    function searching() {
        return StoreCtrl.searchQuery.trim().length > 0
    }

    onNavSelected: (id) => {
        if (StoreCtrl.detailOpen) StoreCtrl.closeAppDetail()
        StoreCtrl.activeTab = id
        win.sidebarSearchText = ""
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
        function onSelectedAppChanged() {
            win.shotIndex = 0
            win.shotViewerIndex = 0
            win.shotViewerOpen = false
            if (typeof shotsFlick !== "undefined") shotsFlick.contentX = 0
        }
        function onActiveDownloadsChanged() {
            var n = StoreCtrl.activeDownloadIds.length
            if (n > 0 && win._dlCount === 0) win.downloadsOpen = true
            if (n === 0) win.downloadsOpen = false
            win._dlCount = n
        }

    }

    Timer {
        interval: 6500
        running: !StoreCtrl.detailOpen && !win.heroHovered && StoreCtrl.activeTab === "discover" &&
                 StoreCtrl.searchQuery.trim().length === 0 && StoreCtrl.heroItems.length > 1
        repeat: true
        onTriggered: win.heroIndex = (win.heroIndex + 1) % Math.max(1, StoreCtrl.heroItems.length)
    }


    // ── APP ICON ────────────────────────────────────────────────────────────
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
            // Decode near display size, not at the provider's full size.
            sourceSize.width: Math.max(32, Math.round(Math.max(iconWrap.width, iconWrap.height) * 2))
            sourceSize.height: Math.max(32, Math.round(Math.max(iconWrap.width, iconWrap.height) * 2))
            opacity: status === Image.Ready ? 1.0 : 0.0

            Behavior on opacity {
                enabled: !FinnTheme.reducedMotion
                NumberAnimation { duration: 180; easing.type: Easing.OutCubic }
            }
        }

        FinnIcon {
            visible: img.status === Image.Error || img.status === Image.Null
            anchors.centerIn: parent
            name: "grid"
            size: Math.round(parent.width * 0.45)
            tint: FinnTheme.dim
        }
    }

    // ── GET / OPEN / UPDATE / PROGRESS PILL ────────────────────────────────
    component StoreActionButton: Item {
        id: actRoot
        property string appId: ""
        property bool installed: false
        property bool updateAvailable: false
        property bool canRetry: false
        readonly property var task: StoreCtrl.taskStates[appId]
        readonly property real taskProgress: task ? task.progress : -1
        readonly property bool taskActive: !!task
        implicitWidth: taskActive ? 106 : 74
        implicitHeight: 28

        Behavior on implicitWidth {
            enabled: !FinnTheme.reducedMotion
            NumberAnimation { duration: 200; easing.type: Easing.OutCubic }
        }

        FinnSpring {
            id: pressSpring
            preset: "snappy"
        }
        Component.onCompleted: pressSpring.snap(1.0)

        FinnSquircle {
            id: actPill
            anchors.fill: parent
            radius: FinnTheme.radiusPill
            scale: pressSpring.value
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
                onPressed: { pressSpring.preset = "snappy"; pressSpring.target = 0.94 }
                onReleased: { pressSpring.preset = "snappy"; pressSpring.target = 1.0 }
                onCanceled: { pressSpring.preset = "snappy"; pressSpring.target = 1.0 }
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

    // ── FILTER CHIP ─────────────────────────────────────────────────────────
    component Chip: Item {
        id: chipRoot
        property string label: ""
        property string iconName: ""
        property bool selected: false
        property int fontPx: 12
        signal clicked()

        implicitWidth: chipRow.implicitWidth + 22
        implicitHeight: 28

        FinnSpring {
            id: chipSpring
            preset: "snappy"
        }
        Component.onCompleted: chipSpring.snap(1.0)

        FinnSquircle {
            anchors.fill: parent
            radius: FinnTheme.radiusPill
            scale: chipSpring.value
            color: chipRoot.selected
                ? FinnTheme.accent
                : (chipMouse.containsMouse ? FinnTheme.surfaceHover : FinnTheme.withAlpha(FinnTheme.ink, FinnTheme.dark ? 0.05 : 0.04))

            Behavior on color {
                enabled: !FinnTheme.reducedMotion
                ColorAnimation { duration: 140 }
            }

            borderColor: chipRoot.selected ? "transparent" : FinnTheme.hairSoft
            borderWidth: chipRoot.selected ? 0 : 0.5
            specularRim: false

            Row {
                id: chipRow
                anchors.centerIn: parent
                spacing: 5

                FinnIcon {
                    visible: chipRoot.iconName.length > 0
                    anchors.verticalCenter: parent.verticalCenter
                    name: chipRoot.iconName
                    fallbackName: "grid"
                    size: 13
                    tint: chipRoot.selected ? "#FFFFFF" : FinnTheme.dim
                }

                Text {
                    anchors.verticalCenter: parent.verticalCenter
                    text: chipRoot.label
                    color: chipRoot.selected ? "#FFFFFF" : FinnTheme.ink
                    font.family: FinnTheme.fontFamily
                    font.pixelSize: chipRoot.fontPx
                    font.weight: Font.Medium
                }
            }

            MouseArea {
                id: chipMouse
                anchors.fill: parent
                hoverEnabled: true
                cursorShape: Qt.PointingHandCursor
                onPressed: { chipSpring.preset = "snappy"; chipSpring.target = 0.96 }
                onReleased: { chipSpring.preset = "snappy"; chipSpring.target = 1.0 }
                onCanceled: { chipSpring.preset = "snappy"; chipSpring.target = 1.0 }
                onClicked: chipRoot.clicked()
            }
        }
    }

    // ── APP CARD (grid + shelves) ───────────────────────────────────────────
    component GridAppCard: Item {
        id: gcardRoot
        property var appData: ({})
        readonly property var liveTask: StoreCtrl.taskStates[appData.appId || ""]
        property bool entered: false
        activeFocusOnTab: true

        FinnSpring {
            id: cardPressSpring
            preset: "snappy"
        }

        Component.onCompleted: {
            cardPressSpring.snap(1.0)
            if (FinnTheme.reducedMotion) entered = true
            else Qt.callLater(function() { gcardRoot.entered = true })
        }
        Keys.onReturnPressed: StoreCtrl.openAppDetail(gcardRoot.appData.appId || "")
        Keys.onSpacePressed: StoreCtrl.openAppDetail(gcardRoot.appData.appId || "")

        FinnSquircle {
            id: gcard
            anchors.fill: parent
            anchors.margins: 5
            radius: FinnTheme.radiusMd
            color: gcardMouse.containsMouse
                ? FinnTheme.surfaceHover
                : (FinnTheme.dark ? FinnTheme.tile : "#FFFFFF")
            borderColor: FinnTheme.hairSoft
            borderWidth: 0.5
            specularRim: false
            scale: cardPressSpring.value
            opacity: gcardRoot.entered ? 1.0 : 0.0
            transform: Translate {
                y: gcardRoot.entered ? 0 : 8
                Behavior on y {
                    enabled: !FinnTheme.reducedMotion
                    NumberAnimation { duration: 240; easing.type: Easing.OutCubic }
                }
            }

            Behavior on opacity {
                enabled: !FinnTheme.reducedMotion
                NumberAnimation { duration: 220; easing.type: Easing.OutCubic }
            }
            Behavior on color {
                enabled: !FinnTheme.reducedMotion
                ColorAnimation { duration: 120 }
            }

            FinnFocusRing {
                shown: gcardRoot.activeFocus
                radiusValue: FinnTheme.radiusMd
                ringWidth: 2
            }

            MouseArea {
                id: gcardMouse
                anchors.fill: parent
                hoverEnabled: true
                cursorShape: Qt.PointingHandCursor
                onPressed: { cardPressSpring.preset = "snappy"; cardPressSpring.target = 0.98 }
                onReleased: { cardPressSpring.preset = "snappy"; cardPressSpring.target = 1.0 }
                onCanceled: { cardPressSpring.preset = "snappy"; cardPressSpring.target = 1.0 }
                onClicked: StoreCtrl.openAppDetail(gcardRoot.appData.appId || "")
            }

            ColumnLayout {
                anchors.fill: parent
                anchors.margins: 12
                spacing: 8

                RowLayout {
                    Layout.fillWidth: true
                    spacing: 11

                    StoreAppIcon {
                        Layout.preferredWidth: 50
                        Layout.preferredHeight: 50
                        iconName: gcardRoot.appData.iconName || ""
                        iconRadius: 12
                    }

                    ColumnLayout {
                        Layout.fillWidth: true
                        spacing: 2

                        Text {
                            Layout.fillWidth: true
                            text: gcardRoot.appData.name || ""
                            color: FinnTheme.ink
                            font.family: FinnTheme.fontFamily
                            font.pixelSize: 13
                            font.weight: Font.DemiBold
                            elide: Text.ElideRight
                        }
                        Text {
                            Layout.fillWidth: true
                            text: gcardRoot.liveTask
                                ? gcardRoot.liveTask.state
                                : (gcardRoot.appData.subtitle || gcardRoot.appData.developer || "")
                            color: gcardRoot.liveTask ? FinnTheme.accent : FinnTheme.dim
                            font.family: FinnTheme.fontFamily
                            font.pixelSize: 11
                            maximumLineCount: 2
                            wrapMode: Text.WordWrap
                            elide: Text.ElideRight
                        }
                    }
                }

                Item { Layout.fillHeight: true }

                RowLayout {
                    Layout.fillWidth: true
                    spacing: 8

                    Text {
                        Layout.fillWidth: true
                        text: {
                            const cat = win.categoryLabel(gcardRoot.appData.categoryId, gcardRoot.appData.category)
                            const sz = gcardRoot.appData.sizeLabel || ""
                            return sz.length > 0 ? (cat + " · " + sz) : cat
                        }
                        color: FinnTheme.mute
                        font.family: FinnTheme.fontFamily
                        font.pixelSize: 11
                        elide: Text.ElideRight
                    }

                    StoreActionButton {
                        appId: gcardRoot.appData.appId || ""
                        installed: !!gcardRoot.appData.installed
                        updateAvailable: !!gcardRoot.appData.updateAvailable
                    }
                }
            }
        }
    }

    // ── SKELETON CARD (while first results load) ───────────────────────────
    component SkeletonCard: FinnSquircle {
        id: skel
        radius: FinnTheme.radiusLg
        color: FinnTheme.dark ? FinnTheme.tile : "#FFFFFF"
        borderColor: FinnTheme.hairSoft
        borderWidth: 0.5
        specularRim: false

            ColumnLayout {
                id: skelCol
                anchors.fill: parent
                anchors.margins: 12
                spacing: 8

                RowLayout {
                    spacing: 11
                    Rectangle {
                        width: 50; height: 50; radius: 12
                        color: FinnTheme.withAlpha(FinnTheme.ink, 0.08)
                    }
                    ColumnLayout {
                        spacing: 6
                        Rectangle { width: 110; height: 10; radius: 5; color: FinnTheme.withAlpha(FinnTheme.ink, 0.09) }
                        Rectangle { width: 80; height: 9; radius: 4.5; color: FinnTheme.withAlpha(FinnTheme.ink, 0.06) }
                    }
                }
                Item { Layout.fillHeight: true }
                RowLayout {
                    Layout.fillWidth: true
                    Rectangle { width: 72; height: 9; radius: 4.5; color: FinnTheme.withAlpha(FinnTheme.ink, 0.06) }
                    Item { Layout.fillWidth: true }
                    Rectangle { width: 68; height: 26; radius: 13; color: FinnTheme.withAlpha(FinnTheme.ink, 0.09) }
                }
            }

        SequentialAnimation on opacity {
            running: skel.visible && !FinnTheme.reducedMotion
            loops: Animation.Infinite
            NumberAnimation { from: 0.55; to: 1.0; duration: 700; easing.type: Easing.InOutQuad }
            NumberAnimation { from: 1.0; to: 0.55; duration: 700; easing.type: Easing.InOutQuad }
        }
    }

    // ── MAIN CONTENT ────────────────────────────────────────────────────────
    Item {
        id: storeRoot
        anchors.fill: parent
        clip: true

        Keys.onEscapePressed: {
            if (win.shotViewerOpen) win.shotViewerOpen = false
            else if (StoreCtrl.localPackageOpen) StoreCtrl.closeLocalPackage()
            else if (StoreCtrl.detailOpen) StoreCtrl.closeAppDetail()
            else if (win.downloadsOpen) win.downloadsOpen = false
        }

        // Custom header row. fullBleedContent hides the window-chrome
        // title (the sidebar already says "Store"), so this bar owns
        // the page title + actions, and on the detail page the Back
        // button takes the top slot instead.
        Item {
            id: headerBar
            anchors.top: parent.top
            anchors.left: parent.left
            anchors.right: parent.right
            anchors.topMargin: 20
            anchors.leftMargin: 20
            anchors.rightMargin: win.isMobile || win.isTv ? 20 : 108
            height: StoreCtrl.detailOpen ? 0 : 36
            visible: !StoreCtrl.detailOpen

            RowLayout {
                anchors.fill: parent
                spacing: 8

                Text {
                    Layout.alignment: Qt.AlignVCenter
                    text: win.searching()
                        ? qsTranslate("FinnOS", "“%1”").arg(StoreCtrl.searchQuery.trim())
                        : win.tabTitle(StoreCtrl.activeTab)
                    color: FinnTheme.ink
                    font.family: FinnTheme.fontFamily
                    font.pixelSize: 22
                    font.weight: Font.DemiBold
                    elide: Text.ElideRight
                }

                Item { Layout.fillWidth: true }

                FinnButton {
                    visible: StoreCtrl.activeTab === "updates"
                    text: qsTranslate("FinnOS", "Check")
                    variant: "secondary"
                    implicitHeight: 28
                    onClicked: StoreCtrl.checkForUpdates()
                }
                FinnButton {
                    visible: StoreCtrl.activeTab === "updates" && StoreCtrl.updatesCount > 0
                    text: qsTranslate("FinnOS", "Update All")
                    variant: "primary"
                    implicitHeight: 28
                    onClicked: StoreCtrl.updateAll()
                }
                FinnButton {
                    text: qsTranslate("FinnOS", "Install File")
                    variant: "secondary"
                    implicitHeight: 28
                    onClicked: StoreCtrl.browseLocalPackage()
                }
            }
        }

        // ══ DISCOVER ════════════════════════════════════════════════════════
        Flickable {
            id: discoverScroller
            anchors.top: headerBar.bottom
            anchors.left: parent.left
            anchors.right: parent.right
            anchors.bottom: parent.bottom
            anchors.topMargin: 12
            anchors.leftMargin: 20
            anchors.rightMargin: 20
            contentWidth: width
            contentHeight: discoverCol.implicitHeight + 36
            clip: true
            boundsBehavior: Flickable.StopAtBounds
            visible: opacity > 0.01
            enabled: !StoreCtrl.detailOpen && StoreCtrl.activeTab === "discover" && !win.searching()
            opacity: (!StoreCtrl.detailOpen && StoreCtrl.activeTab === "discover" && !win.searching()) ? 1.0 : 0.0
            transform: Translate {
                y: (!StoreCtrl.detailOpen && StoreCtrl.activeTab === "discover" && !win.searching()) ? 0 : 12
                Behavior on y {
                    enabled: !FinnTheme.reducedMotion
                    NumberAnimation { duration: 240; easing.type: Easing.OutCubic }
                }
            }

            Behavior on opacity {
                enabled: !FinnTheme.reducedMotion
                NumberAnimation { duration: 200; easing.type: Easing.OutCubic }
            }

            Column {
                id: discoverCol
                width: parent.width
                spacing: 24

                // Editorial hero — single system accent, calm tonal card
                FinnSquircle {
                    id: heroCard
                    readonly property var hero: StoreCtrl.heroItems.length > 0
                        ? StoreCtrl.heroItems[Math.min(win.heroIndex, StoreCtrl.heroItems.length - 1)]
                        : null
                    visible: hero !== null
                    width: parent.width
                    height: 196
                    radius: FinnTheme.radiusLg
                    borderColor: FinnTheme.hairSoft
                    borderWidth: 0.75
                    specularRim: false
                    clip: true

                    Rectangle {
                        anchors.fill: parent
                        gradient: Gradient {
                            GradientStop { position: 0.0; color: FinnTheme.withAlpha(FinnTheme.accent, FinnTheme.dark ? 0.12 : 0.06) }
                            GradientStop { position: 1.0; color: FinnTheme.dark ? FinnTheme.tile : "#FFFFFF" }
                        }
                    }

                    MouseArea {
                        id: heroMa
                        anchors.fill: parent
                        hoverEnabled: true
                        cursorShape: Qt.PointingHandCursor
                        onEntered: win.heroHovered = true
                        onExited: win.heroHovered = false
                        onClicked: if (heroCard.hero) StoreCtrl.openAppDetail(heroCard.hero.appId)
                    }

                    SequentialAnimation {
                        id: heroInAnim
                        ParallelAnimation {
                            NumberAnimation { target: heroInner; property: "opacity"; from: 0.4; to: 1.0; duration: 220; easing.type: Easing.OutCubic }
                            NumberAnimation { target: heroInner; property: "x"; from: 12; to: 0; duration: 240; easing.type: Easing.OutCubic }
                        }
                    }
                    Connections {
                        target: win
                        function onHeroIndexChanged() {
                            if (!FinnTheme.reducedMotion) heroInAnim.restart()
                        }
                    }

                    RowLayout {
                        id: heroInner
                        anchors.fill: parent
                        anchors.margins: 24
                        spacing: 20

                        ColumnLayout {
                            Layout.fillWidth: true
                            spacing: 6

                            Text {
                                text: ((heroCard.hero && heroCard.hero.editorialTag && heroCard.hero.editorialTag.length > 0)
                                    ? heroCard.hero.editorialTag
                                    : qsTranslate("FinnOS", "Featured")).toUpperCase()
                                color: FinnTheme.accent
                                font.family: FinnTheme.fontFamily
                                font.pixelSize: 10
                                font.weight: Font.DemiBold
                                font.letterSpacing: 0.8
                            }

                            Text {
                                Layout.fillWidth: true
                                text: heroCard.hero ? heroCard.hero.name : ""
                                color: FinnTheme.ink
                                font.family: FinnTheme.fontFamily
                                font.pixelSize: 25
                                font.weight: Font.DemiBold
                                elide: Text.ElideRight
                            }

                            Text {
                                Layout.fillWidth: true
                                text: heroCard.hero ? heroCard.hero.subtitle : ""
                                color: FinnTheme.dim
                                font.family: FinnTheme.fontFamily
                                font.pixelSize: 13
                                lineHeight: 1.3
                                wrapMode: Text.WordWrap
                                maximumLineCount: 2
                                elide: Text.ElideRight
                            }

                            Item { Layout.fillHeight: true }

                            RowLayout {
                                spacing: 10

                                StoreActionButton {
                                    appId: heroCard.hero ? (heroCard.hero.appId || "") : ""
                                    installed: heroCard.hero ? !!heroCard.hero.installed : false
                                    updateAvailable: heroCard.hero ? !!heroCard.hero.updateAvailable : false
                                }

                                Item { Layout.fillWidth: true }

                                Row {
                                    visible: StoreCtrl.heroItems.length > 1
                                    spacing: 5
                                    Layout.alignment: Qt.AlignVCenter

                                    Repeater {
                                        model: StoreCtrl.heroItems.length
                                        delegate: Rectangle {
                                            width: index === win.heroIndex ? 16 : 5
                                            height: 5
                                            radius: 2.5
                                            color: index === win.heroIndex
                                                ? FinnTheme.accent
                                                : FinnTheme.withAlpha(FinnTheme.ink, 0.20)
                                            anchors.verticalCenter: parent.verticalCenter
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

                                FinnIconButton {
                                    visible: StoreCtrl.heroItems.length > 1
                                    iconName: "chevron-left"
                                    buttonSize: 26
                                    iconSize: 14
                                    onClicked: win.heroIndex = (win.heroIndex - 1 + StoreCtrl.heroItems.length) % StoreCtrl.heroItems.length
                                }
                                FinnIconButton {
                                    visible: StoreCtrl.heroItems.length > 1
                                    iconName: "chevron-right"
                                    buttonSize: 26
                                    iconSize: 14
                                    onClicked: win.heroIndex = (win.heroIndex + 1) % StoreCtrl.heroItems.length
                                }
                            }
                        }

                        StoreAppIcon {
                            Layout.preferredWidth: 88
                            Layout.preferredHeight: 88
                            Layout.alignment: Qt.AlignVCenter
                            iconName: heroCard.hero ? (heroCard.hero.iconName || "") : ""
                            iconRadius: 20
                        }
                    }
                }

                // Category strip — compact horizontal tiles
                Column {
                    width: parent.width
                    spacing: 10
                    visible: StoreCtrl.categories.length > 1

                    Text {
                        text: qsTranslate("FinnOS", "Categories")
                        color: FinnTheme.ink
                        font.family: FinnTheme.fontFamily
                        font.pixelSize: 16
                        font.weight: Font.DemiBold
                    }

                    Flickable {
                        width: parent.width
                        height: 62
                        contentWidth: catTileRow.implicitWidth
                        clip: true
                        boundsBehavior: Flickable.StopAtBounds

                        Row {
                            id: catTileRow
                            spacing: 8

                            Repeater {
                                model: StoreCtrl.categories.filter(function(c) { return c.id !== "all" })
                                delegate: Item {
                                    id: tileRoot
                                    width: 152
                                    height: 60

                                    FinnSpring {
                                        id: tileSpring
                                        preset: "snappy"
                                    }
                                    Component.onCompleted: tileSpring.snap(1.0)

                                    FinnSquircle {
                                        anchors.fill: parent
                                        radius: FinnTheme.radiusMd
                                        scale: tileSpring.value
                                        color: tileMouse.containsMouse
                                            ? FinnTheme.surfaceHover
                                            : (FinnTheme.dark ? FinnTheme.tile : "#FFFFFF")
                                        borderColor: FinnTheme.hairSoft
                                        borderWidth: 0.5
                                        specularRim: false

                                        RowLayout {
                                            anchors.fill: parent
                                            anchors.leftMargin: 12
                                            anchors.rightMargin: 12
                                            spacing: 10

                                            FinnIcon {
                                                name: modelData.icon || "grid"
                                                fallbackName: "grid"
                                                size: 18
                                                tint: FinnTheme.accent
                                            }

                                            ColumnLayout {
                                                Layout.fillWidth: true
                                                spacing: 1

                                                Text {
                                                    Layout.fillWidth: true
                                                    text: modelData.label
                                                    color: FinnTheme.ink
                                                    font.family: FinnTheme.fontFamily
                                                    font.pixelSize: 12
                                                    font.weight: Font.Medium
                                                    elide: Text.ElideRight
                                                }
                                                Text {
                                                    Layout.fillWidth: true
                                                    visible: Number(modelData.count || 0) > 0
                                                    text: win.fmtCount(modelData.count)
                                                    color: FinnTheme.mute
                                                    font.family: FinnTheme.fontMono
                                                    font.pixelSize: 11
                                                }
                                            }
                                        }

                                        MouseArea {
                                            id: tileMouse
                                            anchors.fill: parent
                                            hoverEnabled: true
                                            cursorShape: Qt.PointingHandCursor
                                            onPressed: { tileSpring.preset = "snappy"; tileSpring.target = 0.97 }
                                            onReleased: { tileSpring.preset = "snappy"; tileSpring.target = 1.0 }
                                            onCanceled: { tileSpring.preset = "snappy"; tileSpring.target = 1.0 }
                                            onClicked: {
                                                StoreCtrl.selectedCategory = modelData.id
                                                StoreCtrl.activeTab = "apps"
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }

                // Editorial shelves — horizontal, hairline-separated
                Repeater {
                    model: StoreCtrl.discoverShelves
                    delegate: Column {
                        width: discoverCol.width
                        spacing: 10

                        FinnDivider { width: parent.width }

                        RowLayout {
                            width: parent.width

                            Column {
                                Layout.fillWidth: true
                                spacing: 1

                                Text {
                                    text: modelData.title || ""
                                    color: FinnTheme.ink
                                    font.family: FinnTheme.fontFamily
                                    font.pixelSize: 16
                                    font.weight: Font.DemiBold
                                }

                                Text {
                                    visible: (modelData.subtitle || "").length > 0
                                    text: modelData.subtitle || ""
                                    color: FinnTheme.mute
                                    font.family: FinnTheme.fontFamily
                                    font.pixelSize: 12
                                }
                            }

                            FinnButton {
                                text: qsTranslate("FinnOS", "See All")
                                variant: "ghost"
                                implicitHeight: 26
                                onClicked: {
                                    if (modelData.categoryId && modelData.categoryId !== "all")
                                        StoreCtrl.selectedCategory = modelData.categoryId
                                    StoreCtrl.activeTab = modelData.tabId || "apps"
                                }
                            }
                        }

                        Flickable {
                            width: parent.width
                            height: 146
                            contentWidth: shelfRow.implicitWidth
                            contentHeight: 146
                            boundsBehavior: Flickable.StopAtBounds
                            clip: true

                            Row {
                                id: shelfRow
                                spacing: 0

                                Repeater {
                                    model: modelData.items || []
                                    delegate: GridAppCard {
                                        width: 244
                                        height: 146
                                        appData: modelData
                                    }
                                }
                            }
                        }
                    }
                }

                Item { width: 1; height: 6 }
            }
        }

        // ══ APPS / INSTALLED / UPDATES / SEARCH RESULTS ════════════════════
        ColumnLayout {
            id: gridSurface
            anchors.top: headerBar.bottom
            anchors.left: parent.left
            anchors.right: parent.right
            anchors.bottom: parent.bottom
            anchors.topMargin: 10
            anchors.leftMargin: 20
            anchors.rightMargin: 20
            spacing: 10
            visible: opacity > 0.01
            enabled: !StoreCtrl.detailOpen &&
                     (StoreCtrl.activeTab !== "discover" || win.searching())
            opacity: (!StoreCtrl.detailOpen &&
                      (StoreCtrl.activeTab !== "discover" || win.searching())) ? 1.0 : 0.0

            Behavior on opacity {
                enabled: !FinnTheme.reducedMotion
                NumberAnimation { duration: 200; easing.type: Easing.OutCubic }
            }

            // Collection segmented control + category chips (Apps tab browsing only)
            ColumnLayout {
                Layout.fillWidth: true
                spacing: 8
                visible: StoreCtrl.activeTab === "apps" && !win.searching()

                RowLayout {
                    Layout.fillWidth: true
                    spacing: 8

                    // Quiet Apple-style segmented control for collections
                    FinnSquircle {
                        implicitWidth: segRow.implicitWidth + 6
                        implicitHeight: 30
                        radius: FinnTheme.radiusSm
                        color: FinnTheme.withAlpha(FinnTheme.ink, FinnTheme.dark ? 0.07 : 0.05)
                        borderColor: FinnTheme.hairSoft
                        borderWidth: 0.5
                        specularRim: false

                        Row {
                            id: segRow
                            anchors.centerIn: parent
                            spacing: 2

                            Repeater {
                                model: win.collections
                                delegate: FinnSquircle {
                                    readonly property bool isSel: StoreCtrl.selectedCategory === "all" &&
                                                                  StoreCtrl.flathubCollection === modelData.id
                                    implicitWidth: segLbl.implicitWidth + 20
                                    implicitHeight: 24
                                    radius: FinnTheme.radiusSm - 2
                                    color: isSel
                                        ? (FinnTheme.dark ? FinnTheme.tile : "#FFFFFF")
                                        : (segMa.containsMouse ? FinnTheme.withAlpha(FinnTheme.ink, 0.05) : "transparent")
                                    borderColor: isSel ? FinnTheme.hairSoft : "transparent"
                                    borderWidth: isSel ? 0.5 : 0
                                    specularRim: false

                                    Text {
                                        id: segLbl
                                        anchors.centerIn: parent
                                        text: modelData.label
                                        color: isSel ? FinnTheme.ink : FinnTheme.dim
                                        font.family: FinnTheme.fontFamily
                                        font.pixelSize: 12
                                        font.weight: isSel ? Font.Medium : Font.Normal
                                    }

                                    MouseArea {
                                        id: segMa
                                        anchors.fill: parent
                                        hoverEnabled: true
                                        cursorShape: Qt.PointingHandCursor
                                        onClicked: StoreCtrl.flathubCollection = modelData.id
                                    }
                                }
                            }
                        }
                    }

                    Item { Layout.fillWidth: true }
                    Text {
                        visible: StoreCtrl.flathubTotalHits > 0
                        text: qsTranslate("FinnOS", "%1 apps").arg(win.fmtCount(StoreCtrl.flathubTotalHits))
                        color: FinnTheme.mute
                        font.family: FinnTheme.fontMono
                        font.pixelSize: 11
                    }
                }

                Flickable {
                    Layout.fillWidth: true
                    Layout.preferredHeight: 30
                    contentWidth: catChipRow.implicitWidth
                    clip: true
                    boundsBehavior: Flickable.StopAtBounds

                    Row {
                        id: catChipRow
                        spacing: 6

                        Repeater {
                            model: StoreCtrl.categories
                            delegate: Chip {
                                label: modelData.id === "all"
                                    ? modelData.label
                                    : (Number(modelData.count || 0) > 0
                                        ? modelData.label + " · " + win.fmtCount(modelData.count)
                                        : modelData.label)
                                iconName: modelData.icon || ""
                                selected: StoreCtrl.selectedCategory === modelData.id
                                onClicked: StoreCtrl.selectedCategory = modelData.id
                            }
                        }
                    }
                }
            }

            // Results / sort header
            RowLayout {
                Layout.fillWidth: true
                spacing: 8
                visible: win.searching() || StoreCtrl.activeTab === "installed" || StoreCtrl.activeTab === "updates"

                Text {
                    Layout.fillWidth: true
                    visible: !win.searching()
                    text: win.searching()
                        ? (StoreCtrl.busy && StoreCtrl.loadingKind === "search"
                            ? qsTranslate("FinnOS", "Searching…")
                            : qsTranslate("FinnOS", "%1 results for \"%2\"").arg(StoreCtrl.totalCount).arg(StoreCtrl.searchQuery.trim()))
                        : (StoreCtrl.activeTab === "updates"
                            ? (StoreCtrl.updatesCount > 0
                                ? qsTranslate("FinnOS", "%1 updates available").arg(StoreCtrl.updatesCount)
                                : qsTranslate("FinnOS", "Everything is up to date"))
                            : qsTranslate("FinnOS", "%1 installed").arg(StoreCtrl.installedCount))
                    color: FinnTheme.ink
                    font.family: FinnTheme.fontFamily
                    font.pixelSize: 13
                    font.weight: Font.Medium
                    elide: Text.ElideRight
                }

                Repeater {
                    model: win.sortModes
                    delegate: Chip {
                        label: modelData.label
                        fontPx: 11
                        implicitHeight: 26
                        selected: StoreCtrl.sortMode === modelData.id
                        onClicked: StoreCtrl.sortMode = modelData.id
                    }
                }
            }

            // Loading strip (previous results stay visible underneath)
            RowLayout {
                id: loadStripRow
                Layout.fillWidth: true
                spacing: 10
                visible: StoreCtrl.busy && StoreCtrl.busyMessage.length > 0

                Rectangle {
                    Layout.preferredWidth: 140
                    Layout.preferredHeight: 3
                    radius: 1.5
                    color: FinnTheme.hair
                    clip: true

                    Rectangle {
                        width: 44
                        height: parent.height
                        radius: 1.5
                        color: FinnTheme.accent
                        x: -44

                        SequentialAnimation on x {
                            running: loadStripRow.visible && !FinnTheme.reducedMotion
                            loops: Animation.Infinite
                            NumberAnimation { from: -44; to: 140; duration: 1100; easing.type: Easing.InOutQuad }
                        }
                    }
                }

                Text {
                    text: StoreCtrl.busyMessage
                    color: FinnTheme.accent
                    font.family: FinnTheme.fontFamily
                    font.pixelSize: 12
                    elide: Text.ElideRight
                }
            }

            // Virtualised results grid — only on-screen delegates exist.
            GridView {
                id: appGrid
                Layout.fillWidth: true
                Layout.fillHeight: true
                visible: StoreCtrl.totalCount > 0
                clip: true
                boundsBehavior: Flickable.StopAtBounds
                reuseItems: true
                cacheBuffer: 600
                cellWidth: Math.floor(width / Math.max(1, win.gridColumns(width)))
                cellHeight: 146
                model: StoreCtrl
                onAtYEndChanged: {
                    if (atYEnd && StoreCtrl.hasMoreResults && !StoreCtrl.busy)
                        StoreCtrl.loadMore()
                }

                delegate: GridAppCard {
                    width: appGrid.cellWidth
                    height: appGrid.cellHeight
                    appData: ({
                        appId: model.appId,
                        name: model.name,
                        subtitle: model.subtitle,
                        developer: model.developer,
                        category: model.category,
                        categoryId: model.categoryId,
                        iconName: model.iconName,
                        accentHex: model.accentHex,
                        installed: model.installed,
                        updateAvailable: model.updateAvailable,
                        rating: model.rating,
                        reviewCount: model.reviewCount,
                        sizeLabel: model.sizeLabel,
                        version: model.version
                    })
                }

                footer: Item {
                    visible: StoreCtrl.hasMoreResults || (StoreCtrl.busy && StoreCtrl.loadingKind === "more")
                    width: appGrid.width
                    height: 52

                    FinnButton {
                        anchors.centerIn: parent
                        text: StoreCtrl.busy ? qsTranslate("FinnOS", "Loading…") : qsTranslate("FinnOS", "Load More Apps")
                        variant: "secondary"
                        enabled: !StoreCtrl.busy
                        onClicked: StoreCtrl.loadMore()
                    }
                }
            }

            // Skeleton grid while the first page loads
            Grid {
                Layout.fillWidth: true
                visible: StoreCtrl.busy && StoreCtrl.totalCount === 0
                columns: win.gridColumns(parent.width)
                columnSpacing: 10
                rowSpacing: 10

                Repeater {
                    model: 6
                    delegate: SkeletonCard {
                        width: Math.floor((gridSurface.width - 10 * Math.max(0, win.gridColumns(gridSurface.width) - 1)) / Math.max(1, win.gridColumns(gridSurface.width)))
                        height: 136
                    }
                }
            }

            FinnEmptyState {
                Layout.fillWidth: true
                Layout.fillHeight: true
                visible: !StoreCtrl.busy && StoreCtrl.totalCount === 0
                iconName: StoreCtrl.activeTab === "updates" ? "download" : "search-01"
                headline: StoreCtrl.activeTab === "updates"
                    ? qsTranslate("FinnOS", "Everything is up to date")
                    : (win.searching()
                        ? qsTranslate("FinnOS", "No results for \"%1\"").arg(StoreCtrl.searchQuery.trim())
                        : qsTranslate("FinnOS", "No apps here yet"))
                description: StoreCtrl.activeTab === "updates"
                    ? qsTranslate("FinnOS", "Installed apps will appear here when an update is available.")
                    : (win.searching()
                        ? qsTranslate("FinnOS", "Try fewer or different words — results update as you type.")
                        : qsTranslate("FinnOS", "You can also install a local package with Install File."))
                actionText: win.searching() ? qsTranslate("FinnOS", "Clear Search")
                    : (StoreCtrl.activeTab === "updates" ? qsTranslate("FinnOS", "Check for Updates") : "")
                onActionClicked: {
                    if (win.searching()) {
                        win.sidebarSearchText = ""
                        StoreCtrl.searchQuery = ""
                    } else {
                        StoreCtrl.checkForUpdates()
                    }
                }
            }
        }

        // ══ APP DETAIL ══════════════════════════════════════════════════════
        Flickable {
            id: detailView
            anchors.top: headerBar.bottom
            anchors.left: parent.left
            anchors.right: parent.right
            anchors.bottom: parent.bottom
            anchors.topMargin: 14
            anchors.leftMargin: 20
            anchors.rightMargin: 20
            contentWidth: width
            contentHeight: detailCol.implicitHeight + 36
            clip: true
            boundsBehavior: Flickable.StopAtBounds
            visible: opacity > 0.01
            enabled: StoreCtrl.detailOpen
            opacity: StoreCtrl.detailOpen ? 1.0 : 0.0
            transform: Translate {
                y: StoreCtrl.detailOpen ? 0 : 14
                Behavior on y {
                    enabled: !FinnTheme.reducedMotion
                    NumberAnimation { duration: 220; easing.type: Easing.OutCubic }
                }
            }

            Behavior on opacity {
                enabled: !FinnTheme.reducedMotion
                NumberAnimation { duration: 180; easing.type: Easing.OutCubic }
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
                    implicitHeight: 30
                    onClicked: StoreCtrl.closeAppDetail()
                }

                // Apple App Store-style Header (Icon + Title + Inline Action Row)
                RowLayout {
                    width: parent.width
                    spacing: 18

                    StoreAppIcon {
                        Layout.preferredWidth: 92
                        Layout.preferredHeight: 92
                        Layout.alignment: Qt.AlignTop
                        iconName: detailView.app.iconName || ""
                        iconRadius: 21
                    }

                    ColumnLayout {
                        Layout.fillWidth: true
                        spacing: 4

                        Text {
                            Layout.fillWidth: true
                            text: detailView.app.name || ""
                            color: FinnTheme.ink
                            font.family: FinnTheme.fontFamily
                            font.pixelSize: 24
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

                        RowLayout {
                            spacing: 5
                            Layout.topMargin: 1

                            FinnIcon {
                                visible: !!detailView.app.verified
                                name: "shield"
                                fallbackName: "grid"
                                size: 12
                                tint: FinnTheme.accent
                                Layout.alignment: Qt.AlignVCenter
                            }
                            Text {
                                text: (detailView.app.developer || "") +
                                      (detailView.app.verified ? " · " + qsTranslate("FinnOS", "Verified") : "")
                                color: detailView.app.verified ? FinnTheme.accent : FinnTheme.mute
                                font.family: FinnTheme.fontFamily
                                font.pixelSize: 12
                                font.weight: Font.Medium
                            }
                        }

                        RowLayout {
                            Layout.fillWidth: true
                            Layout.topMargin: 8
                            spacing: 8

                            StoreActionButton {
                                implicitWidth: 108
                                implicitHeight: 32
                                appId: detailView.app.appId || ""
                                installed: !!detailView.app.installed
                                updateAvailable: !!detailView.app.updateAvailable
                                canRetry: !!detailView.app.taskError && (!installed || updateAvailable)
                            }

                            FinnButton {
                                visible: !!detailView.app.taskState
                                text: qsTranslate("FinnOS", "Cancel")
                                variant: "danger"
                                implicitHeight: 32
                                onClicked: StoreCtrl.cancelTask(detailView.app.appId || "")
                            }

                            FinnButton {
                                visible: !!detailView.app.installed &&
                                         (detailView.app.ecosystemId || "") !== "native" &&
                                         !detailView.app.taskState
                                text: qsTranslate("FinnOS", "Uninstall")
                                variant: "secondary"
                                implicitHeight: 32
                                onClicked: StoreCtrl.uninstallApp(detailView.app.appId || "")
                            }

                            Item { Layout.fillWidth: true }
                        }
                    }
                }

                // Live download progress (speed + ETA while a task runs)
                FinnSquircle {
                    visible: !!detailView.app.taskState
                    width: parent.width
                    implicitHeight: progressCol.implicitHeight + 24
                    radius: FinnTheme.radiusMd
                    color: FinnTheme.dark ? FinnTheme.tile : "#FFFFFF"
                    borderColor: FinnTheme.hairSoft
                    borderWidth: 0.75
                    specularRim: false

                    ColumnLayout {
                        id: progressCol
                        anchors.left: parent.left
                        anchors.right: parent.right
                        anchors.top: parent.top
                        anchors.margins: 12
                        spacing: 8

                        RowLayout {
                            Layout.fillWidth: true
                            spacing: 10

                            Text {
                                Layout.fillWidth: true
                                text: detailView.app.taskState || ""
                                color: FinnTheme.ink
                                font.family: FinnTheme.fontFamily
                                font.pixelSize: 12
                                font.weight: Font.Medium
                                elide: Text.ElideRight
                            }
                            Text {
                                visible: !!detailView.app.taskSpeed
                                text: detailView.app.taskSpeed || ""
                                color: FinnTheme.accent
                                font.family: FinnTheme.fontMono
                                font.pixelSize: 12
                                font.weight: Font.Medium
                            }
                            Text {
                                visible: !!detailView.app.taskEta
                                text: qsTranslate("FinnOS", "%1 left").arg(detailView.app.taskEta || "")
                                color: FinnTheme.mute
                                font.family: FinnTheme.fontMono
                                font.pixelSize: 12
                            }
                        }

                        Rectangle {
                            Layout.fillWidth: true
                            Layout.preferredHeight: 5
                            radius: 2.5
                            color: FinnTheme.track

                            Rectangle {
                                visible: Number(detailView.app.taskProgress || 0) > 0
                                height: parent.height
                                radius: 2.5
                                width: parent.width * Math.max(0, Math.min(1, Number(detailView.app.taskProgress || 0)))
                                color: FinnTheme.accent

                                Behavior on width {
                                    enabled: !FinnTheme.reducedMotion
                                    NumberAnimation { duration: 200; easing.type: Easing.OutCubic }
                                }
                            }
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

                // Hairline-delimited App Store metadata strip (no heavy boxed tiles)
                Column {
                    width: parent.width
                    spacing: 12

                    FinnDivider { width: parent.width }

                    RowLayout {
                        width: parent.width
                        spacing: 0

                        Repeater {
                            model: [
                                { label: qsTranslate("FinnOS", "Category"),
                                  val: win.categoryLabel(detailView.app.categoryId, detailView.app.category) },
                                { label: qsTranslate("FinnOS", "Size"),
                                  val: detailView.app.sizeLabel && detailView.app.sizeLabel.length > 0 ? detailView.app.sizeLabel : "—" },
                                { label: qsTranslate("FinnOS", "Version"),
                                  val: detailView.app.version && detailView.app.version.length > 0 ? detailView.app.version : "—" },
                                { label: qsTranslate("FinnOS", "Status"),
                                  val: detailView.app.taskState || (detailView.app.taskError ? qsTranslate("FinnOS", "Failed")
                                      : (detailView.app.installed ? qsTranslate("FinnOS", "Installed") : qsTranslate("FinnOS", "Available"))) }
                            ]
                            delegate: Item {
                                Layout.fillWidth: true
                                implicitHeight: 40

                                Rectangle {
                                    visible: index > 0
                                    anchors.left: parent.left
                                    anchors.top: parent.top
                                    anchors.bottom: parent.bottom
                                    anchors.topMargin: 4
                                    anchors.bottomMargin: 4
                                    width: 1
                                    color: FinnTheme.hairSoft
                                }

                                Column {
                                    anchors.centerIn: parent
                                    width: parent.width - 16
                                    spacing: 3

                                    Text {
                                        width: parent.width
                                        horizontalAlignment: Text.AlignHCenter
                                        text: modelData.label.toUpperCase()
                                        color: FinnTheme.mute
                                        font.family: FinnTheme.fontFamily
                                        font.pixelSize: 10
                                        font.weight: Font.Medium
                                        font.letterSpacing: 0.4
                                    }
                                    Text {
                                        width: parent.width
                                        horizontalAlignment: Text.AlignHCenter
                                        text: modelData.val
                                        color: FinnTheme.ink
                                        font.family: FinnTheme.fontFamily
                                        font.pixelSize: 13
                                        font.weight: Font.DemiBold
                                        elide: Text.ElideRight
                                    }
                                }
                            }
                        }
                    }

                    FinnDivider { width: parent.width }
                }

                // Screenshots — scrollable carousel; press one to view it full size
                Column {
                    width: parent.width
                    spacing: 10
                    visible: !!(detailView.app.screenshots && detailView.app.screenshots.length > 0)

                    RowLayout {
                        width: parent.width
                        spacing: 8

                        Text {
                            text: qsTranslate("FinnOS", "Screenshots")
                            color: FinnTheme.ink
                            font.family: FinnTheme.fontFamily
                            font.pixelSize: 16
                            font.weight: Font.DemiBold
                        }
                        Item { Layout.fillWidth: true }
                        Text {
                            visible: !!(detailView.app.screenshots && detailView.app.screenshots.length > 1)
                            text: (win.shotIndex + 1) + " / " + (detailView.app.screenshots ? detailView.app.screenshots.length : 0)
                            color: FinnTheme.mute
                            font.family: FinnTheme.fontFamily
                            font.pixelSize: 11
                        }
                        FinnIconButton {
                            visible: !!(detailView.app.screenshots && detailView.app.screenshots.length > 1)
                            iconName: "chevron-left"
                            buttonSize: 28
                            iconSize: 16
                            onClicked: {
                                var n = detailView.app.screenshots.length
                                win.scrollShotsTo((win.shotIndex - 1 + n) % n)
                            }
                        }
                        FinnIconButton {
                            visible: !!(detailView.app.screenshots && detailView.app.screenshots.length > 1)
                            iconName: "chevron-right"
                            buttonSize: 28
                            iconSize: 16
                            onClicked: {
                                var n = detailView.app.screenshots.length
                                win.scrollShotsTo((win.shotIndex + 1) % n)
                            }
                        }
                    }

                    NumberAnimation {
                        id: shotScrollAnim
                        target: shotsFlick
                        property: "contentX"
                        duration: 240
                        easing.type: Easing.OutCubic
                    }

                    Flickable {
                        id: shotsFlick
                        width: parent.width
                        height: 214
                        contentWidth: shotRow.implicitWidth
                        contentHeight: 214
                        clip: true
                        boundsBehavior: Flickable.StopAtBounds
                        onContentXChanged: {
                            var n = detailView.app.screenshots ? detailView.app.screenshots.length : 0
                            if (n > 0)
                                win.shotIndex = Math.max(0, Math.min(n - 1, Math.round(contentX / 352)))
                        }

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
                                        sourceSize.width: 680
                                        sourceSize.height: 428
                                    }

                                    MouseArea {
                                        anchors.fill: parent
                                        cursorShape: Qt.PointingHandCursor
                                        onClicked: {
                                            win.shotViewerIndex = index
                                            win.shotViewerOpen = true
                                        }
                                    }
                                }
                            }
                        }
                    }

                    Row {
                        anchors.horizontalCenter: parent.horizontalCenter
                        spacing: 6
                        visible: !!(detailView.app.screenshots && detailView.app.screenshots.length > 1)

                        Repeater {
                            model: detailView.app.screenshots ? detailView.app.screenshots.length : 0
                            delegate: Rectangle {
                                width: index === win.shotIndex ? 18 : 6
                                height: 6
                                radius: 3
                                anchors.verticalCenter: parent.verticalCenter
                                color: index === win.shotIndex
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
                                    onClicked: win.scrollShotsTo(index)
                                }
                            }
                        }
                    }
                }

                // About
                Column {
                    width: parent.width
                    spacing: 8

                    Text {
                        text: qsTranslate("FinnOS", "About")
                        color: FinnTheme.ink
                        font.family: FinnTheme.fontFamily
                        font.pixelSize: 16
                        font.weight: Font.DemiBold
                    }

                    Text {
                        width: parent.width
                        text: detailView.app.description || detailView.app.subtitle || ""
                        color: FinnTheme.dim
                        font.family: FinnTheme.fontFamily
                        font.pixelSize: 13
                        lineHeight: 1.5
                        wrapMode: Text.WordWrap
                        horizontalAlignment: Text.AlignLeft
                    }
                }

                FinnDivider { width: parent.width }

                // ── INFORMATION ────────────────────────────────────────────
                ColumnLayout {
                    id: infoCol
                    width: parent.width
                    spacing: 8

                    Text {
                        text: qsTranslate("FinnOS", "Information")
                        color: FinnTheme.ink
                        font.family: FinnTheme.fontFamily
                        font.pixelSize: 16
                        font.weight: Font.DemiBold
                    }

                    Repeater {
                        model: [
                            { label: qsTranslate("FinnOS", "Developer"), val: detailView.app.developer || "—", show: true },
                            { label: qsTranslate("FinnOS", "Category"), val: win.categoryLabel(detailView.app.categoryId, detailView.app.category), show: true },
                            { label: qsTranslate("FinnOS", "Version"), val: detailView.app.version || "", show: !!(detailView.app.version) },
                            { label: qsTranslate("FinnOS", "Size"), val: detailView.app.sizeLabel || "", show: !!(detailView.app.sizeLabel) },
                            { label: qsTranslate("FinnOS", "Source"), val: detailView.app.ecosystemLabel || "", show: !!(detailView.app.ecosystemLabel) },
                            { label: qsTranslate("FinnOS", "Publisher"), val: detailView.app.verifiedSource || "", show: !!(detailView.app.verifiedSource) },
                            { label: qsTranslate("FinnOS", "Age Rating"), val: detailView.app.contentRating || "", show: !!(detailView.app.contentRating) }
                        ].filter(function(r) { return r.show })
                        delegate: ColumnLayout {
                            Layout.fillWidth: true
                            spacing: 8

                            RowLayout {
                                Layout.fillWidth: true
                                spacing: 12

                                Text {
                                    Layout.preferredWidth: 120
                                    text: modelData.label
                                    color: FinnTheme.mute
                                    font.family: FinnTheme.fontFamily
                                    font.pixelSize: 12
                                }
                                Text {
                                    Layout.fillWidth: true
                                    horizontalAlignment: Text.AlignRight
                                    text: modelData.val
                                    color: FinnTheme.ink
                                    font.family: FinnTheme.fontFamily
                                    font.pixelSize: 12
                                    elide: Text.ElideRight
                                }
                            }

                            Rectangle {
                                Layout.fillWidth: true
                                height: 1
                                color: FinnTheme.hairSoft
                                opacity: 0.5
                            }
                        }
                    }

                    ColumnLayout {
                        Layout.fillWidth: true
                        Layout.topMargin: 4
                        spacing: 6
                        visible: !!(detailView.app.permissions && detailView.app.permissions.length > 0)

                        Text {
                            text: qsTranslate("FinnOS", "Permissions")
                            color: FinnTheme.mute
                            font.family: FinnTheme.fontFamily
                            font.pixelSize: 12
                        }

                        Flow {
                            Layout.fillWidth: true
                            spacing: 6

                            Repeater {
                                model: detailView.app.permissions || []
                                delegate: FinnSquircle {
                                    radius: FinnTheme.radiusPill
                                    color: FinnTheme.dark ? FinnTheme.surfaceInput : FinnTheme.surfaceCanvas
                                    borderColor: FinnTheme.hairSoft
                                    borderWidth: 0.5
                                    specularRim: false
                                    implicitWidth: permLbl.implicitWidth + 18
                                    implicitHeight: 24

                                    Text {
                                        id: permLbl
                                        anchors.centerIn: parent
                                        text: modelData
                                        color: FinnTheme.dim
                                        font.family: FinnTheme.fontFamily
                                        font.pixelSize: 11
                                    }
                                }
                            }
                        }
                    }
                }

                // ── SIMILAR APPS ────────────────────────────────────────────
                Column {
                    width: parent.width
                    spacing: 12
                    visible: !!(detailView.app.similarApps && detailView.app.similarApps.length > 0)

                    Text {
                        text: qsTranslate("FinnOS", "Similar Apps")
                        color: FinnTheme.ink
                        font.family: FinnTheme.fontFamily
                        font.pixelSize: 16
                        font.weight: Font.DemiBold
                    }

                    Flickable {
                        width: parent.width
                        height: 146
                        contentWidth: similarRow.implicitWidth
                        contentHeight: 146
                        boundsBehavior: Flickable.StopAtBounds
                        clip: true

                        Row {
                            id: similarRow
                            spacing: 0

                            Repeater {
                                model: detailView.app.similarApps || []
                                delegate: GridAppCard {
                                    width: 244
                                    height: 146
                                    appData: modelData
                                }
                            }
                        }
                    }
                }

                Item { width: 1; height: 8 }
            }
        }

        // ══ SCREENSHOT VIEWER (press a screenshot to open) ═════════════════
        Rectangle {
            id: shotViewer
            anchors.fill: parent
            z: 400
            color: FinnTheme.withAlpha("#000000", 0.92)
            visible: opacity > 0.01
            opacity: win.shotViewerOpen ? 1.0 : 0.0
            activeFocusOnTab: win.shotViewerOpen

            Behavior on opacity {
                enabled: !FinnTheme.reducedMotion
                NumberAnimation { duration: 180; easing.type: Easing.OutCubic }
            }
            onVisibleChanged: if (visible) forceActiveFocus()
            Keys.onEscapePressed: win.shotViewerOpen = false
            Keys.onLeftPressed: {
                var n = detailView.app.screenshots ? detailView.app.screenshots.length : 0
                if (n > 1) win.shotViewerIndex = (win.shotViewerIndex - 1 + n) % n
            }
            Keys.onRightPressed: {
                var n = detailView.app.screenshots ? detailView.app.screenshots.length : 0
                if (n > 1) win.shotViewerIndex = (win.shotViewerIndex + 1) % n
            }

            MouseArea {
                anchors.fill: parent
                onClicked: win.shotViewerOpen = false
            }

            Image {
                anchors.centerIn: parent
                width: Math.min(parent.width - 48, 1180)
                height: Math.min(parent.height - 96, 760)
                source: (detailView.app.screenshots && win.shotViewerIndex >= 0 &&
                         win.shotViewerIndex < detailView.app.screenshots.length)
                    ? detailView.app.screenshots[win.shotViewerIndex] : ""
                fillMode: Image.PreserveAspectFit
                asynchronous: true
                smooth: true
                cache: true
                sourceSize.width: 1920
                sourceSize.height: 1200
                transformOrigin: Item.Center
                scale: win.shotViewerOpen ? 1.0 : 0.96

                Behavior on scale {
                    enabled: !FinnTheme.reducedMotion
                    NumberAnimation { duration: 220; easing.type: Easing.OutCubic }
                }
            }

            FinnIconButton {
                visible: !!(detailView.app.screenshots && detailView.app.screenshots.length > 1)
                anchors.left: parent.left
                anchors.leftMargin: 16
                anchors.verticalCenter: parent.verticalCenter
                iconName: "chevron-left"
                buttonSize: 36
                iconSize: 20
                onClicked: {
                    var n = detailView.app.screenshots.length
                    win.shotViewerIndex = (win.shotViewerIndex - 1 + n) % n
                }
            }
            FinnIconButton {
                visible: !!(detailView.app.screenshots && detailView.app.screenshots.length > 1)
                anchors.right: parent.right
                anchors.rightMargin: 16
                anchors.verticalCenter: parent.verticalCenter
                iconName: "chevron-right"
                buttonSize: 36
                iconSize: 20
                onClicked: {
                    var n = detailView.app.screenshots.length
                    win.shotViewerIndex = (win.shotViewerIndex + 1) % n
                }
            }
            FinnIconButton {
                anchors.top: parent.top
                anchors.right: parent.right
                anchors.margins: 16
                iconName: "x"
                buttonSize: 32
                iconSize: 18
                onClicked: win.shotViewerOpen = false
            }
            Text {
                anchors.horizontalCenter: parent.horizontalCenter
                anchors.bottom: parent.bottom
                anchors.bottomMargin: 20
                visible: !!(detailView.app.screenshots && detailView.app.screenshots.length > 1)
                text: (win.shotViewerIndex + 1) + " / " + (detailView.app.screenshots ? detailView.app.screenshots.length : 0)
                color: "#FFFFFF"
                font.family: FinnTheme.fontFamily
                font.pixelSize: 12
            }
        }

        // ══ DOWNLOADS PANEL ═════════════════════════════════════════════════
        Item {
            id: downloadsPanel
            anchors.right: parent.right
            anchors.bottom: parent.bottom
            anchors.rightMargin: 16
            anchors.bottomMargin: 16
            width: 330
            z: 300
            visible: StoreCtrl.activeDownloadIds.length > 0

            // Collapsed pill
            FinnSquircle {
                anchors.right: parent.right
                anchors.bottom: parent.bottom
                visible: !win.downloadsOpen
                implicitWidth: dlPillRow.implicitWidth + 28
                implicitHeight: 38
                radius: FinnTheme.radiusPill
                color: FinnTheme.dark ? FinnTheme.tile : "#FFFFFF"
                borderColor: FinnTheme.hair
                borderWidth: 0.75
                specularRim: false
                shadow: true

                Row {
                    id: dlPillRow
                    anchors.centerIn: parent
                    spacing: 8

                    FinnIcon {
                        anchors.verticalCenter: parent.verticalCenter
                        name: "download"
                        size: 16
                        tint: FinnTheme.accent
                    }
                    Text {
                        anchors.verticalCenter: parent.verticalCenter
                        text: qsTranslate("FinnOS", "%1 downloading").arg(StoreCtrl.activeDownloadIds.length)
                        color: FinnTheme.ink
                        font.family: FinnTheme.fontFamily
                        font.pixelSize: 12
                        font.weight: Font.Medium
                    }
                }

                MouseArea {
                    anchors.fill: parent
                    hoverEnabled: true
                    cursorShape: Qt.PointingHandCursor
                    onClicked: win.downloadsOpen = true
                }
            }

            // Expanded panel
            FinnSquircle {
                anchors.right: parent.right
                anchors.bottom: parent.bottom
                width: parent.width
                implicitHeight: dlPanelCol.implicitHeight + 28
                radius: FinnTheme.radiusLg + 2
                color: FinnTheme.dark ? FinnTheme.tile : "#FFFFFF"
                borderColor: FinnTheme.hair
                borderWidth: 0.75
                specularRim: true
                shadow: true
                visible: opacity > 0.01
                opacity: win.downloadsOpen ? 1.0 : 0.0
                transform: Translate {
                    y: win.downloadsOpen ? 0 : 12
                    Behavior on y {
                        enabled: !FinnTheme.reducedMotion
                        NumberAnimation { duration: 220; easing.type: Easing.OutCubic }
                    }
                }

                Behavior on opacity {
                    enabled: !FinnTheme.reducedMotion
                    NumberAnimation { duration: 180; easing.type: Easing.OutCubic }
                }

                ColumnLayout {
                    id: dlPanelCol
                    anchors.left: parent.left
                    anchors.right: parent.right
                    anchors.top: parent.top
                    anchors.margins: 14
                    spacing: 10

                    RowLayout {
                        Layout.fillWidth: true
                        spacing: 8

                        Text {
                            text: qsTranslate("FinnOS", "Downloads")
                            color: FinnTheme.ink
                            font.family: FinnTheme.fontFamily
                            font.pixelSize: 14
                            font.weight: Font.DemiBold
                        }
                        FinnSquircle {
                            radius: FinnTheme.radiusPill
                            color: FinnTheme.accent
                            borderColor: "transparent"
                            borderWidth: 0
                            specularRim: false
                            implicitWidth: dlCountLbl.implicitWidth + 14
                            implicitHeight: 18

                            Text {
                                id: dlCountLbl
                                anchors.centerIn: parent
                                text: StoreCtrl.activeDownloadIds.length + ""
                                color: "#FFFFFF"
                                font.family: FinnTheme.fontFamily
                                font.pixelSize: 10
                                font.weight: Font.DemiBold
                            }
                        }
                        Item { Layout.fillWidth: true }
                        FinnIconButton {
                            iconName: "x"
                            buttonSize: 26
                            iconSize: 14
                            onClicked: win.downloadsOpen = false
                        }
                    }

                    Repeater {
                        model: StoreCtrl.activeDownloadIds
                        delegate: ColumnLayout {
                            id: downloadRow
                            required property string modelData
                            readonly property var task: StoreCtrl.taskStates[modelData] || ({})
                            Layout.fillWidth: true
                            spacing: 5

                            RowLayout {
                                Layout.fillWidth: true
                                spacing: 8

                                Text {
                                    Layout.fillWidth: true
                                    text: downloadRow.task.name || ""
                                    color: FinnTheme.ink
                                    font.family: FinnTheme.fontFamily
                                    font.pixelSize: 12
                                    font.weight: Font.Medium
                                    elide: Text.ElideRight
                                }
                                Text {
                                    visible: Number(downloadRow.task.progress || 0) >= 0
                                    text: qsTranslate("FinnOS", "%1%").arg(Math.round(Number(downloadRow.task.progress || 0) * 100))
                                    color: FinnTheme.accent
                                    font.family: FinnTheme.fontFamily
                                    font.pixelSize: 11
                                    font.weight: Font.Medium
                                }
                            }

                            Rectangle {
                                Layout.fillWidth: true
                                Layout.preferredHeight: 5
                                radius: 2.5
                                color: FinnTheme.withAlpha(FinnTheme.ink, 0.10)

                                Rectangle {
                                    height: parent.height
                                    radius: 2.5
                                    width: parent.width * Math.max(0, Math.min(1, Number(downloadRow.task.progress || 0)))
                                    color: FinnTheme.accent

                                    Behavior on width {
                                        enabled: !FinnTheme.reducedMotion
                                        NumberAnimation { duration: 180; easing.type: Easing.OutCubic }
                                    }
                                }
                            }

                            RowLayout {
                                Layout.fillWidth: true
                                spacing: 8

                                Text {
                                    Layout.fillWidth: true
                                    text: (downloadRow.task.state || "") +
                                          ((downloadRow.task.speed || "").length > 0 ? " · " + downloadRow.task.speed : "") +
                                          ((downloadRow.task.eta || "").length > 0 ? " · " + qsTranslate("FinnOS", "%1 left").arg(downloadRow.task.eta) : "")
                                    color: FinnTheme.mute
                                    font.family: FinnTheme.fontFamily
                                    font.pixelSize: 11
                                    elide: Text.ElideRight
                                }

                                FinnButton {
                                    text: qsTranslate("FinnOS", "Cancel")
                                    variant: "ghost"
                                    implicitHeight: 24
                                    onClicked: StoreCtrl.cancelTask(downloadRow.modelData)
                                }
                            }
                        }
                    }
                }
            }
        }

        // ══ LOCAL PACKAGE SHEET ════════════════════════════════════════════
        Rectangle {
            anchors.fill: parent
            z: 200
            color: FinnTheme.withAlpha("#000000", 0.38)
            visible: opacity > 0.01
            opacity: StoreCtrl.localPackageOpen ? 1.0 : 0.0

            Behavior on opacity {
                enabled: !FinnTheme.reducedMotion
                NumberAnimation { duration: 180; easing.type: Easing.OutCubic }
            }

            MouseArea {
                anchors.fill: parent
                onClicked: StoreCtrl.closeLocalPackage()
            }

            FinnSquircle {
                anchors.centerIn: parent
                width: Math.min(460, parent.width - 40)
                implicitHeight: pkgCol.implicitHeight + 40
                radius: FinnTheme.radiusLg + 4
                color: FinnTheme.bone
                borderColor: FinnTheme.hair
                borderWidth: 1
                specularRim: true
                shadow: true
                transformOrigin: Item.Center
                scale: StoreCtrl.localPackageOpen ? 1.0 : 0.96

                Behavior on scale {
                    enabled: !FinnTheme.reducedMotion
                    NumberAnimation { duration: 220; easing.type: Easing.OutBack }
                }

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

        // ══ WINDOWS INSTALLER SUGGESTION ══════════════════════════════════
        Rectangle {
            anchors.fill: parent
            z: 210
            color: FinnTheme.withAlpha("#000000", 0.38)
            visible: opacity > 0.01
            opacity: StoreCtrl.windowsInstallerOpen ? 1.0 : 0.0

            Behavior on opacity {
                enabled: !FinnTheme.reducedMotion
                NumberAnimation { duration: 180; easing.type: Easing.OutCubic }
            }

            MouseArea {
                anchors.fill: parent
                onClicked: StoreCtrl.closeWindowsInstaller()
            }

            FinnSquircle {
                anchors.centerIn: parent
                width: Math.min(480, parent.width - 40)
                implicitHeight: winCol.implicitHeight + 40
                radius: FinnTheme.radiusLg + 4
                color: FinnTheme.bone
                borderColor: FinnTheme.hair
                borderWidth: 1
                specularRim: true
                shadow: true
                transformOrigin: Item.Center
                scale: StoreCtrl.windowsInstallerOpen ? 1.0 : 0.96

                Behavior on scale {
                    enabled: !FinnTheme.reducedMotion
                    NumberAnimation { duration: 220; easing.type: Easing.OutBack }
                }

                MouseArea { anchors.fill: parent }

                ColumnLayout {
                    id: winCol
                    anchors.left: parent.left
                    anchors.right: parent.right
                    anchors.top: parent.top
                    anchors.margins: 20
                    spacing: 12

                    Text {
                        text: qsTranslate("FinnOS", "Windows installer")
                        color: FinnTheme.ink
                        font.family: FinnTheme.fontFamily
                        font.pixelSize: 17
                        font.weight: Font.DemiBold
                    }

                    FinnSquircle {
                        Layout.fillWidth: true
                        implicitHeight: winBannerCol.implicitHeight + 24
                        radius: FinnTheme.radiusMd
                        color: StoreCtrl.windowsInstaller["class"] === "skip"
                                   ? FinnTheme.withAlpha(FinnTheme.warning, 0.14)
                                   : FinnTheme.withAlpha(FinnTheme.accent, 0.12)
                        borderColor: FinnTheme.hairSoft
                        borderWidth: 0.75
                        specularRim: false

                        ColumnLayout {
                            id: winBannerCol
                            anchors.left: parent.left
                            anchors.right: parent.right
                            anchors.top: parent.top
                            anchors.margins: 12
                            spacing: 4

                            Text {
                                Layout.fillWidth: true
                                text: StoreCtrl.windowsInstaller.bannerTitle || ""
                                color: FinnTheme.ink
                                font.family: FinnTheme.fontFamily
                                font.pixelSize: 14
                                font.weight: Font.DemiBold
                            }

                            Text {
                                Layout.fillWidth: true
                                text: StoreCtrl.windowsInstaller.bannerText || ""
                                color: FinnTheme.dim
                                font.family: FinnTheme.fontFamily
                                font.pixelSize: 12
                                wrapMode: Text.WordWrap
                            }
                        }
                    }

                    Text {
                        Layout.fillWidth: true
                        text: (StoreCtrl.windowsInstaller.windowsName || "") +
                              (StoreCtrl.windowsInstaller.replacementName
                                   ? "  →  " + StoreCtrl.windowsInstaller.replacementName : "")
                        color: FinnTheme.ink
                        font.family: FinnTheme.fontFamily
                        font.pixelSize: 13
                        font.weight: Font.Medium
                        wrapMode: Text.WordWrap
                    }

                    Text {
                        Layout.fillWidth: true
                        text: StoreCtrl.windowsInstaller.filename || ""
                        color: FinnTheme.dim
                        font.family: FinnTheme.fontFamily
                        font.pixelSize: 11
                        elide: Text.ElideMiddle
                    }

                    Text {
                        Layout.fillWidth: true
                        visible: (StoreCtrl.windowsInstaller.note || "").length > 0
                                 && StoreCtrl.windowsInstaller.note !== StoreCtrl.windowsInstaller.bannerText
                        text: StoreCtrl.windowsInstaller.note || ""
                        color: FinnTheme.dim
                        font.family: FinnTheme.fontFamily
                        font.pixelSize: 11
                        wrapMode: Text.WordWrap
                    }

                    Text {
                        Layout.fillWidth: true
                        visible: !StoreCtrl.windowsInstaller.canRunWindows
                                 && (StoreCtrl.windowsInstaller.runWindowsNote || "").length > 0
                        text: StoreCtrl.windowsInstaller.runWindowsNote || ""
                        color: FinnTheme.warning
                        font.family: FinnTheme.fontFamily
                        font.pixelSize: 11
                        wrapMode: Text.WordWrap
                    }

                    RowLayout {
                        Layout.fillWidth: true
                        spacing: 10

                        Item { Layout.fillWidth: true }

                        FinnButton {
                            text: qsTranslate("FinnOS", "Cancel")
                            variant: "secondary"
                            onClicked: StoreCtrl.closeWindowsInstaller()
                        }

                        FinnButton {
                            text: qsTranslate("FinnOS", "Run Windows App")
                            variant: "secondary"
                            enabled: !!StoreCtrl.windowsInstaller.canRunWindows
                            onClicked: StoreCtrl.runWindowsInstaller()
                        }

                        FinnButton {
                            text: StoreCtrl.windowsInstaller.actionLabel || ""
                            variant: "primary"
                            visible: (StoreCtrl.windowsInstaller.actionLabel || "").length > 0
                            onClicked: {
                                if (StoreCtrl.windowsInstaller.actionKind === "install")
                                    StoreCtrl.installWindowsSuggestion()
                                else
                                    StoreCtrl.openWindowsSuggestion()
                            }
                        }
                    }
                }
            }
        }
    }
}
