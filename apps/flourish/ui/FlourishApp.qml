// Flourish — Fluid Chromium web browser for FinnOS.
// Features persistent profile, smooth scroll & spring UI transitions,
// multi-tab sidebar, split view, built-in Downloads manager, and full
// Chrome Extension support via Qt WebEngineExtensionManager.

import QtQuick
import QtQuick.Layouts
import QtWebEngine
import FinnUI 1.0

FinnApplicationWindow {
    id: win
    width: FinnLaunchWidth > 0 ? FinnLaunchWidth : 1180
    height: FinnLaunchHeight > 0 ? FinnLaunchHeight : 760
    appTitle: "Flourish"
    pageTitle: ""
    navItems: []
    showSidebarSearch: false
    fullBleedContent: true

    property bool sidebarVisible: true
    property bool splitView: false
    property bool showFindBar: false
    property bool showCommandBar: false
    property bool showDownloads: false
    property bool showExtensions: false
    property string activePopupUrl: ""
    property string activePopupTitle: ""
    property int activeTabIdx: 0
    property int tabCounter: 1
    property var currentView: null

    readonly property var essentials: [
        { title: "DuckDuckGo", url: "https://duckduckgo.com",  icon: "search",  accent: "#DE5833" },
        { title: "GitHub",     url: "https://github.com",      icon: "code",    accent: "#24292F" },
        { title: qsTranslate("FinnOS", "Web Store"),  url: "https://chromewebstore.google.com", icon: "grid", accent: "#007BFF" }
    ]

    WebEngineProfile {
        id: browserProfile
        storageName: "FlourishProfile"
        offTheRecord: false
        httpCacheType: WebEngineProfile.DiskHttpCache
        persistentCookiesPolicy: WebEngineProfile.AllowPersistentCookies
        Component.onCompleted: FlourishCtrl.attachProfile(browserProfile)
    }

    Connections {
        target: FlourishCtrl
        function onToastRequested(message, severity) {
            win.showToast(message, severity || "info")
        }
    }

    ListModel { id: tabsModel }

    function syncCurrentView() {
        currentView = (activeTabIdx >= 0 && activeTabIdx < webRepeater.count)
            ? webRepeater.itemAt(activeTabIdx)
            : null
        if (currentView && !urlInput.activeFocus) {
            urlInput.text = currentView.url.toString()
        }
    }

    Component.onCompleted: {
        // The delegate starts loading at creation. Seed it with the requested
        // destination so the default page never races a command-line URL.
        tabsModel.append({
            tabId: 1, title: qsTranslate("FinnOS", "Start"),
            url: normalizeUrl(FlourishInitialUrl), iconUrl: ""
        })
        Qt.callLater(syncCurrentView)
    }

    onActiveTabIdxChanged: syncCurrentView()

    function normalizeUrl(raw) {
        var s = (raw || "").trim()
        if (s.length === 0) return "https://duckduckgo.com"
        if (/^[a-zA-Z][a-zA-Z0-9+.-]*:/.test(s)) return s
        if (s.indexOf(".") > 0 && s.indexOf(" ") < 0) return "https://" + s
        return "https://duckduckgo.com/?q=" + encodeURIComponent(s)
    }

    function openTab(rawUrl, initialTitle) {
        var u = normalizeUrl(rawUrl)
        tabCounter += 1
        tabsModel.append({
            tabId: tabCounter,
            title: initialTitle && initialTitle.length > 0 ? initialTitle : u,
            url: u,
            iconUrl: ""
        })
        activeTabIdx = tabsModel.count - 1
        Qt.callLater(syncCurrentView)
    }

    function closeTab(idx) {
        if (idx < 0 || idx >= tabsModel.count) return
        if (tabsModel.count === 1) {
            tabsModel.setProperty(0, "url", "https://duckduckgo.com")
            tabsModel.setProperty(0, "title", "Start")
            tabsModel.setProperty(0, "iconUrl", "")
            if (currentView) currentView.url = "https://duckduckgo.com"
            return
        }
        tabsModel.remove(idx)
        if (activeTabIdx >= tabsModel.count) activeTabIdx = tabsModel.count - 1
        else if (idx < activeTabIdx) activeTabIdx -= 1
        Qt.callLater(syncCurrentView)
    }

    function navigateActive(rawUrl) {
        var u = normalizeUrl(rawUrl)
        if (currentView) {
            currentView.url = u
        } else {
            tabsModel.setProperty(activeTabIdx, "url", u)
        }
    }

    function closeAllPopovers() {
        showCommandBar = false
        showFindBar = false
        showDownloads = false
        showExtensions = false
        activePopupUrl = ""
    }

    // Keyboard shortcuts
    Shortcut { sequence: "Ctrl+T"; onActivated: { closeAllPopovers(); showCommandBar = true; cmdInput.text = ""; cmdInput.forceActiveFocus() } }
    Shortcut { sequence: "Ctrl+K"; onActivated: { closeAllPopovers(); showCommandBar = true; cmdInput.text = ""; cmdInput.forceActiveFocus() } }
    Shortcut { sequence: "Ctrl+L"; onActivated: { urlInput.forceActiveFocus(); urlInput.selectAll() } }
    Shortcut { sequence: "Ctrl+S"; onActivated: sidebarVisible = !sidebarVisible }
    Shortcut { sequence: "Ctrl+W"; onActivated: closeTab(activeTabIdx) }
    Shortcut { sequence: "Ctrl+F"; onActivated: { showFindBar = !showFindBar; if (showFindBar) findInput.forceActiveFocus() } }
    Shortcut { sequence: "Ctrl+R"; onActivated: if (currentView) currentView.reload() }
    Shortcut { sequence: "Ctrl+J"; onActivated: { var next = !showDownloads; closeAllPopovers(); showDownloads = next } }
    Shortcut { sequence: "Ctrl+Shift+E"; onActivated: { var next = !showExtensions; closeAllPopovers(); showExtensions = next; if (next) FlourishCtrl.refreshExtensions() } }
    Shortcut { sequence: "Ctrl+Tab"; onActivated: if (tabsModel.count > 1) activeTabIdx = (activeTabIdx + 1) % tabsModel.count }
    Shortcut { sequence: "Ctrl+="; onActivated: if (currentView) currentView.zoomFactor = Math.min(3.0, currentView.zoomFactor + 0.1) }
    Shortcut { sequence: "Ctrl+-"; onActivated: if (currentView) currentView.zoomFactor = Math.max(0.5, currentView.zoomFactor - 0.1) }
    Shortcut { sequence: "Ctrl+0"; onActivated: if (currentView) currentView.zoomFactor = 1.0 }
    Shortcut { sequence: "Escape"; onActivated: closeAllPopovers() }

    Item {
        id: browserRoot
        anchors.fill: parent

        // ── TOP CHROME BAR (44px, clears FinnWindowControls on right) ───────
        Item {
            id: topBar
            anchors.top: parent.top
            anchors.left: parent.left
            anchors.right: parent.right
            height: 44
            z: 20

            // Window drag area behind controls
            MouseArea {
                anchors.fill: parent
                onPressed: win.startSystemMove()
                onDoubleClicked: win.toggleMaximize()
            }

            RowLayout {
                anchors.fill: parent
                anchors.leftMargin: 10
                anchors.rightMargin: 102
                spacing: 6

                FinnIconButton {
                    iconName: "layers"
                    iconSize: 15
                    buttonSize: 28
                    onClicked: win.sidebarVisible = !win.sidebarVisible
                }

                FinnIconButton {
                    iconName: "arrow-left"
                    iconSize: 14
                    buttonSize: 28
                    enabled: win.currentView ? win.currentView.canGoBack : false
                    opacity: enabled ? 1.0 : 0.35
                    onClicked: if (win.currentView) win.currentView.goBack()
                }

                FinnIconButton {
                    iconName: "arrow-right"
                    iconSize: 14
                    buttonSize: 28
                    enabled: win.currentView ? win.currentView.canGoForward : false
                    opacity: enabled ? 1.0 : 0.35
                    onClicked: if (win.currentView) win.currentView.goForward()
                }

                FinnIconButton {
                    iconName: (win.currentView && win.currentView.loading) ? "x" : "refresh"
                    iconSize: 14
                    buttonSize: 28
                    onClicked: {
                        if (!win.currentView) return
                        if (win.currentView.loading) win.currentView.stop()
                        else win.currentView.reload()
                    }
                }

                // Centered URL Pill
                Item {
                    Layout.fillWidth: true
                    Layout.preferredHeight: 30

                    FinnSquircle {
                        id: urlPill
                        anchors.centerIn: parent
                        width: Math.min(540, parent.width)
                        height: 30
                        radius: FinnTheme.radiusPill
                        color: urlInput.activeFocus
                            ? (FinnTheme.dark ? FinnTheme.tile : "#FFFFFF")
                            : (FinnTheme.dark ? FinnTheme.surfaceInput : FinnTheme.surfaceCanvas)
                        borderColor: urlInput.activeFocus ? FinnTheme.accent : FinnTheme.hair
                        borderWidth: urlInput.activeFocus ? 1.2 : 0.75
                        specularRim: false

                        Behavior on borderColor {
                            enabled: !FinnTheme.reducedMotion
                            ColorAnimation { duration: 120 }
                        }

                        RowLayout {
                            anchors.fill: parent
                            anchors.leftMargin: 11
                            anchors.rightMargin: 11
                            spacing: 7

                            FinnIcon {
                                name: (win.currentView && win.currentView.url.toString().indexOf("https://") === 0)
                                    ? "lock" : "globe"
                                size: 12
                                tint: (win.currentView && win.currentView.url.toString().indexOf("https://") === 0)
                                    ? FinnTheme.success : FinnTheme.mute
                            }

                            TextInput {
                                id: urlInput
                                Layout.fillWidth: true
                                color: FinnTheme.ink
                                selectionColor: FinnTheme.accent
                                selectedTextColor: "#FFFFFF"
                                font.family: FinnTheme.fontFamily
                                font.pixelSize: 12
                                verticalAlignment: TextInput.AlignVCenter
                                clip: true
                                selectByMouse: true
                                onAccepted: {
                                    win.navigateActive(text)
                                    focus = false
                                }
                                Keys.onEscapePressed: {
                                    if (win.currentView) text = win.currentView.url.toString()
                                    focus = false
                                }
                            }
                        }

                        // Subtle load progress hairline
                        Rectangle {
                            visible: win.currentView && win.currentView.loading && win.currentView.loadProgress < 100
                            anchors.left: parent.left
                            anchors.bottom: parent.bottom
                            anchors.leftMargin: 10
                            height: 2
                            radius: 1
                            color: FinnTheme.accent
                            width: Math.max(12, (parent.width - 20) * ((win.currentView ? win.currentView.loadProgress : 0) / 100.0))
                            Behavior on width {
                                enabled: !FinnTheme.reducedMotion
                                NumberAnimation { duration: 120; easing.type: Easing.OutCubic }
                            }
                        }
                    }
                }

                // Downloads toolbar button with active badge
                Item {
                    Layout.preferredWidth: 30
                    Layout.preferredHeight: 30

                    FinnIconButton {
                        anchors.centerIn: parent
                        iconName: "download"
                        iconSize: 15
                        buttonSize: 28
                        onClicked: {
                            var next = !win.showDownloads
                            win.closeAllPopovers()
                            win.showDownloads = next
                        }
                    }

                    Rectangle {
                        visible: FlourishCtrl.activeDownloadCount > 0
                        anchors.right: parent.right
                        anchors.top: parent.top
                        width: 14
                        height: 14
                        radius: 7
                        color: FinnTheme.accent
                        Text {
                            anchors.centerIn: parent
                            text: FlourishCtrl.activeDownloadCount
                            color: FinnTheme.fill
                            font.family: FinnTheme.fontFamily
                            font.pixelSize: 9
                            font.weight: Font.Medium
                        }
                    }
                }

                // Chrome Extensions toolbar button
                Item {
                    Layout.preferredWidth: 30
                    Layout.preferredHeight: 30

                    FinnIconButton {
                        anchors.centerIn: parent
                        iconName: "package"
                        iconSize: 15
                        buttonSize: 28
                        onClicked: {
                            var next = !win.showExtensions
                            win.closeAllPopovers()
                            win.showExtensions = next
                            if (next) FlourishCtrl.refreshExtensions()
                        }
                    }

                    Rectangle {
                        visible: FlourishCtrl.extensions.length > 0
                        anchors.right: parent.right
                        anchors.top: parent.top
                        width: 14
                        height: 14
                        radius: 7
                        color: FinnTheme.success
                        Text {
                            anchors.centerIn: parent
                            text: FlourishCtrl.extensions.length
                            color: FinnTheme.fill
                            font.family: FinnTheme.fontFamily
                            font.pixelSize: 9
                            font.weight: Font.Medium
                        }
                    }
                }
            }

            FinnDivider {
                anchors.left: parent.left
                anchors.right: parent.right
                anchors.bottom: parent.bottom
            }
        }

        // ── MAIN BODY: COLLAPSIBLE SIDEBAR + WEB VIEWPORT ───────────────────
        Item {
            anchors.top: topBar.bottom
            anchors.left: parent.left
            anchors.right: parent.right
            anchors.bottom: parent.bottom

            // Smooth Sidebar container (inner column stays fixed 236px so children never squeeze)
            Item {
                id: sidebarClip
                anchors.top: parent.top
                anchors.bottom: parent.bottom
                anchors.left: parent.left
                width: win.sidebarVisible ? 236 : 0
                clip: true

                Behavior on width {
                    enabled: !FinnTheme.reducedMotion
                    NumberAnimation { duration: 160; easing.type: Easing.OutCubic }
                }

                Item {
                    width: 236
                    height: parent.height

                    ColumnLayout {
                        anchors.fill: parent
                        anchors.margins: 10
                        spacing: 10

                        // Essentials quick tiles
                        RowLayout {
                            Layout.fillWidth: true
                            spacing: 6

                            Repeater {
                                model: win.essentials
                                delegate: FinnSquircle {
                                    Layout.fillWidth: true
                                    Layout.preferredHeight: 50
                                    radius: FinnTheme.radiusMd
                                    color: essMouse.containsPress
                                        ? FinnTheme.surfacePressed
                                        : (essMouse.containsMouse ? FinnTheme.surfaceHover : FinnTheme.tile)
                                    borderColor: FinnTheme.hairSoft
                                    borderWidth: 0.75
                                    specularRim: false
                                    scale: essMouse.containsPress ? 0.97 : 1.0
                                    Behavior on scale {
                                        enabled: !FinnTheme.reducedMotion
                                        NumberAnimation { duration: FinnTheme.motionPressIn; easing.type: Easing.OutCubic }
                                    }

                                    Column {
                                        anchors.centerIn: parent
                                        spacing: 3

                                        FinnIcon {
                                            anchors.horizontalCenter: parent.horizontalCenter
                                            name: modelData.icon
                                            size: 15
                                            tint: modelData.accent
                                        }
                                        Text {
                                            anchors.horizontalCenter: parent.horizontalCenter
                                            text: modelData.title
                                            color: FinnTheme.ink
                                            font.family: FinnTheme.fontFamily
                                            font.pixelSize: 10
                                            font.weight: Font.Medium
                                        }
                                    }

                                    MouseArea {
                                        id: essMouse
                                        anchors.fill: parent
                                        hoverEnabled: true
                                        cursorShape: Qt.PointingHandCursor
                                        onClicked: win.navigateActive(modelData.url)
                                    }
                                }
                            }
                        }

                        // New Tab button
                        FinnButton {
                            Layout.fillWidth: true
                            text: qsTranslate("FinnOS", "New Tab")
                            iconName: "plus"
                            variant: "secondary"
                            implicitHeight: 32
                            onClicked: {
                                win.closeAllPopovers()
                                win.showCommandBar = true
                                cmdInput.text = ""
                                cmdInput.forceActiveFocus()
                            }
                        }

                        // Tabs List
                        ListView {
                            id: tabListView
                            Layout.fillWidth: true
                            Layout.fillHeight: true
                            clip: true
                            spacing: 4
                            model: tabsModel

                            delegate: FinnSquircle {
                                readonly property bool isActive: index === win.activeTabIdx
                                width: tabListView.width
                                height: 34
                                radius: FinnTheme.radiusSm
                                color: isActive
                                    ? (FinnTheme.dark ? FinnTheme.navSel : FinnTheme.tileOn)
                                    : (tabMouse.containsMouse ? FinnTheme.surfaceHover : "transparent")
                                borderColor: isActive ? FinnTheme.hairSoft : "transparent"
                                borderWidth: 0.5
                                specularRim: false

                                MouseArea {
                                    id: tabMouse
                                    anchors.fill: parent
                                    hoverEnabled: true
                                    cursorShape: Qt.PointingHandCursor
                                    onClicked: win.activeTabIdx = index
                                }

                                RowLayout {
                                    anchors.fill: parent
                                    anchors.leftMargin: 8
                                    anchors.rightMargin: 6
                                    spacing: 8

                                    Image {
                                        visible: (model.iconUrl || "").length > 0
                                        Layout.preferredWidth: 15
                                        Layout.preferredHeight: 15
                                        source: model.iconUrl || ""
                                        smooth: true
                                    }

                                    FinnIcon {
                                        visible: (model.iconUrl || "").length === 0
                                        name: "globe"
                                        size: 13
                                        tint: isActive ? FinnTheme.accent : FinnTheme.mute
                                    }

                                    Text {
                                        Layout.fillWidth: true
                                        text: model.title || model.url
                                        color: isActive ? FinnTheme.ink : FinnTheme.dim
                                        font.family: FinnTheme.fontFamily
                                        font.pixelSize: 12
                                        font.weight: isActive ? Font.Medium : Font.Normal
                                        elide: Text.ElideRight
                                    }

                                    FinnIconButton {
                                        visible: isActive || tabMouse.containsMouse
                                        iconName: "x"
                                        iconSize: 11
                                        buttonSize: 20
                                        onClicked: win.closeTab(index)
                                    }
                                }
                            }
                        }

                        // Bottom utility pill
                        FinnSquircle {
                            Layout.fillWidth: true
                            Layout.preferredHeight: 34
                            radius: FinnTheme.radiusMd
                            color: FinnTheme.dark ? FinnTheme.tile : "#FFFFFF"
                            borderColor: FinnTheme.hairSoft
                            borderWidth: 0.5
                            specularRim: false

                            RowLayout {
                                anchors.fill: parent
                                anchors.leftMargin: 8
                                anchors.rightMargin: 8
                                spacing: 4

                                FinnIconButton {
                                    iconName: "search"
                                    iconSize: 14
                                    buttonSize: 26
                                    onClicked: { win.showFindBar = !win.showFindBar; if (win.showFindBar) findInput.forceActiveFocus() }
                                }
                                FinnIconButton {
                                    iconName: "columns"
                                    iconSize: 14
                                    buttonSize: 26
                                    onClicked: win.splitView = !win.splitView
                                }
                                FinnIconButton {
                                    iconName: "download"
                                    iconSize: 14
                                    buttonSize: 26
                                    onClicked: { var n = !win.showDownloads; win.closeAllPopovers(); win.showDownloads = n }
                                }
                                FinnIconButton {
                                    iconName: "package"
                                    iconSize: 14
                                    buttonSize: 26
                                    onClicked: { var n = !win.showExtensions; win.closeAllPopovers(); win.showExtensions = n; if (n) FlourishCtrl.refreshExtensions() }
                                }
                                Item { Layout.fillWidth: true }
                            }
                        }
                    }

                    Rectangle {
                        width: 1
                        color: FinnTheme.hair
                        anchors.top: parent.top
                        anchors.bottom: parent.bottom
                        anchors.right: parent.right
                    }
                }
            }

            // ── WEB VIEWPORT AREA ───────────────────────────────────────────
            Item {
                id: webArea
                anchors.top: parent.top
                anchors.bottom: parent.bottom
                anchors.left: sidebarClip.right
                anchors.right: parent.right

                RowLayout {
                    anchors.fill: parent
                    spacing: 0

                    Item {
                        Layout.fillWidth: true
                        Layout.fillHeight: true

                        Repeater {
                            id: webRepeater
                            model: tabsModel
                            delegate: WebEngineView {
                                id: tabWebView
                                anchors.fill: parent
                                visible: index === win.activeTabIdx
                                profile: browserProfile
                                backgroundColor: FinnTheme.bone

                                settings.accelerated2dCanvasEnabled: true
                                settings.webGLEnabled: true
                                settings.fullScreenSupportEnabled: true
                                settings.localStorageEnabled: true
                                settings.javascriptCanOpenWindows: true
                                settings.scrollAnimatorEnabled: true
                                settings.forceDarkMode: FinnTheme.dark

                                Component.onCompleted: {
                                    url = model.url
                                    if (index === win.activeTabIdx) win.syncCurrentView()
                                }

                                onTitleChanged: {
                                    if (index >= 0 && index < tabsModel.count && title.length > 0) {
                                        tabsModel.setProperty(index, "title", title)
                                    }
                                }
                                onUrlChanged: {
                                    var u = url.toString()
                                    if (index >= 0 && index < tabsModel.count) {
                                        tabsModel.setProperty(index, "url", u)
                                    }
                                    if (index === win.activeTabIdx && !urlInput.activeFocus) {
                                        urlInput.text = u
                                    }
                                }
                                onIconChanged: {
                                    if (index >= 0 && index < tabsModel.count) {
                                        tabsModel.setProperty(index, "iconUrl", icon.toString())
                                    }
                                }
                                onNewWindowRequested: (request) => {
                                    win.openTab(request.requestedUrl.toString(), "")
                                }
                            }
                        }

                        Text {
                            anchors.centerIn: parent
                            visible: !!win.currentView && win.currentView.loading
                                     && !win.currentView.title && win.currentView.loadProgress < 50
                            text: qsTranslate("FinnOS", "Loading...")
                            color: FinnTheme.dim
                            font.family: FinnTheme.fontFamily
                            font.pixelSize: 14
                        }
                    }

                    // Optional Split View pane (loaded lazily only when splitView is enabled)
                    Loader {
                        active: win.splitView
                        visible: win.splitView
                        Layout.fillWidth: true
                        Layout.fillHeight: true
                        sourceComponent: Item {
                            Rectangle {
                                width: 1
                                color: FinnTheme.hair
                                anchors.top: parent.top
                                anchors.bottom: parent.bottom
                                anchors.left: parent.left
                                z: 5
                            }
                            WebEngineView {
                                anchors.fill: parent
                                anchors.leftMargin: 1
                                profile: browserProfile
                                url: "https://duckduckgo.com"
                                settings.scrollAnimatorEnabled: true
                                settings.forceDarkMode: FinnTheme.dark
                            }
                        }
                    }
                }

                // ── FIND IN PAGE BAR (Ctrl+F) ───────────────────────────────
                FinnSquircle {
                    visible: win.showFindBar
                    anchors.top: parent.top
                    anchors.right: parent.right
                    anchors.margins: 12
                    width: 290
                    height: 38
                    z: 40
                    radius: FinnTheme.radiusMd
                    color: FinnTheme.bone
                    borderColor: FinnTheme.hair
                    borderWidth: 1
                    shadow: true

                    RowLayout {
                        anchors.fill: parent
                        anchors.leftMargin: 10
                        anchors.rightMargin: 6
                        spacing: 6

                        TextInput {
                            selectByMouse: true
                            id: findInput
                            Layout.fillWidth: true
                            color: FinnTheme.ink
                            font.family: FinnTheme.fontFamily
                            font.pixelSize: 12
                            verticalAlignment: TextInput.AlignVCenter
                            onTextChanged: if (win.currentView) win.currentView.findText(text)
                            onAccepted: if (win.currentView) win.currentView.findText(text)
                            Keys.onEscapePressed: {
                                win.showFindBar = false
                                if (win.currentView) win.currentView.findText("")
                            }
                        }
                        FinnIconButton {
                            iconName: "x"
                            iconSize: 12
                            buttonSize: 24
                            onClicked: {
                                win.showFindBar = false
                                if (win.currentView) win.currentView.findText("")
                            }
                        }
                    }
                }

                // ── DOWNLOADS POPOVER (Ctrl+J) ──────────────────────────────
                FinnSquircle {
                    visible: win.showDownloads
                    anchors.top: parent.top
                    anchors.right: parent.right
                    anchors.margins: 12
                    width: 360
                    height: Math.min(440, Math.max(156, dlList.contentHeight + 88))
                    z: 60
                    radius: FinnTheme.radiusLg
                    color: FinnTheme.bone
                    borderColor: FinnTheme.hair
                    borderWidth: 1
                    shadow: true

                    ColumnLayout {
                        anchors.fill: parent
                        anchors.margins: 14
                        spacing: 10

                        RowLayout {
                            Layout.fillWidth: true
                            Text {
                                Layout.fillWidth: true
                                text: qsTranslate("FinnOS", "Downloads")
                                color: FinnTheme.ink
                                font.family: FinnTheme.fontFamily
                                font.pixelSize: 14
                                font.weight: Font.DemiBold
                            }
                            FinnButton {
                                visible: FlourishCtrl.downloads.length > 0
                                text: qsTranslate("FinnOS", "Clear")
                                variant: "ghost"
                                implicitHeight: 24
                                onClicked: FlourishCtrl.clearCompletedDownloads()
                            }
                            FinnIconButton {
                                iconName: "x"
                                iconSize: 12
                                buttonSize: 24
                                onClicked: win.showDownloads = false
                            }
                        }

                        ListView {
                            id: dlList
                            Layout.fillWidth: true
                            Layout.fillHeight: true
                            clip: true
                            spacing: 8
                            model: FlourishCtrl.downloads

                            delegate: FinnSquircle {
                                width: dlList.width
                                height: 64
                                radius: FinnTheme.radiusMd
                                color: FinnTheme.dark ? FinnTheme.tile : "#FFFFFF"
                                borderColor: FinnTheme.hairSoft
                                borderWidth: 0.75
                                specularRim: false

                                ColumnLayout {
                                    anchors.fill: parent
                                    anchors.margins: 10
                                    spacing: 4

                                    RowLayout {
                                        Layout.fillWidth: true
                                        spacing: 6

                                        Text {
                                            Layout.fillWidth: true
                                            text: modelData.fileName || ""
                                            color: FinnTheme.ink
                                            font.family: FinnTheme.fontFamily
                                            font.pixelSize: 12
                                            font.weight: Font.Medium
                                            elide: Text.ElideMiddle
                                        }

                                        FinnButton {
                                            visible: modelData.state === "completed"
                                            text: qsTranslate("FinnOS", "Open")
                                            variant: "primary"
                                            implicitHeight: 22
                                            radius: 4
                                            onClicked: FlourishCtrl.openDownload(modelData.id)
                                        }
                                        FinnIconButton {
                                            visible: modelData.state === "completed"
                                            iconName: "folder"
                                            iconSize: 12
                                            buttonSize: 22
                                            onClicked: FlourishCtrl.showDownloadInFiles(modelData.id)
                                        }
                                        FinnIconButton {
                                            visible: modelData.state === "downloading" || modelData.state === "paused"
                                            iconName: "x"
                                            iconSize: 12
                                            buttonSize: 22
                                            onClicked: FlourishCtrl.cancelDownload(modelData.id)
                                        }
                                    }

                                    Text {
                                        Layout.fillWidth: true
                                        text: (modelData.state === "completed" ? "Completed · " :
                                               modelData.state === "cancelled" ? "Cancelled · " :
                                               modelData.state === "interrupted" ? "Failed · " : "") +
                                              (modelData.sizeText || "")
                                        color: modelData.state === "interrupted" ? FinnTheme.danger : FinnTheme.dim
                                        font.family: FinnTheme.fontFamily
                                        font.pixelSize: 10
                                        elide: Text.ElideRight
                                    }

                                    Rectangle {
                                        visible: modelData.state === "downloading" || modelData.state === "paused"
                                        Layout.fillWidth: true
                                        height: 4
                                        radius: 2
                                        color: FinnTheme.track
                                        Rectangle {
                                            width: parent.width * Math.max(0.05, Math.min(1.0, modelData.progress || 0))
                                            height: parent.height
                                            radius: 2
                                            color: FinnTheme.accent
                                        }
                                    }
                                }
                            }
                        }

                        Text {
                            visible: FlourishCtrl.downloads.length === 0
                            Layout.alignment: Qt.AlignHCenter
                            text: qsTranslate("FinnOS", "No downloads yet")
                            color: FinnTheme.dim
                            font.family: FinnTheme.fontFamily
                            font.pixelSize: 12
                        }
                    }
                }

                // ── CHROME EXTENSIONS POPOVER (Ctrl+Shift+E) ────────────────
                FinnSquircle {
                    visible: win.showExtensions
                    anchors.top: parent.top
                    anchors.right: parent.right
                    anchors.margins: 12
                    width: 400
                    height: Math.min(520, Math.max(250, extList.contentHeight + 178))
                    z: 60
                    radius: FinnTheme.radiusLg
                    color: FinnTheme.bone
                    borderColor: FinnTheme.hair
                    borderWidth: 1
                    shadow: true

                    ColumnLayout {
                        anchors.fill: parent
                        anchors.margins: 14
                        spacing: 10

                        RowLayout {
                            Layout.fillWidth: true
                            Text {
                                Layout.fillWidth: true
                                text: qsTranslate("FinnOS", "Chrome Extensions")
                                color: FinnTheme.ink
                                font.family: FinnTheme.fontFamily
                                font.pixelSize: 14
                                font.weight: Font.DemiBold
                            }
                            FinnButton {
                                text: qsTranslate("FinnOS", "Web Store")
                                variant: "ghost"
                                implicitHeight: 24
                                onClicked: {
                                    win.showExtensions = false
                                    win.openTab("https://chromewebstore.google.com", "Chrome Web Store")
                                }
                            }
                            FinnIconButton {
                                iconName: "x"
                                iconSize: 12
                                buttonSize: 24
                                onClicked: win.showExtensions = false
                            }
                        }

                        // Paste Chrome Web Store URL or Extension ID
                        RowLayout {
                            Layout.fillWidth: true
                            spacing: 6

                            FinnSquircle {
                                Layout.fillWidth: true
                                Layout.preferredHeight: 30
                                radius: FinnTheme.radiusSm
                                color: FinnTheme.dark ? FinnTheme.surfaceInput : FinnTheme.surfaceCanvas
                                borderColor: extUrlInput.activeFocus ? FinnTheme.accent : FinnTheme.hair
                                borderWidth: 0.75
                                specularRim: false

                                TextInput {
                                    id: extUrlInput
                                    anchors.fill: parent
                                    anchors.leftMargin: 8
                                    anchors.rightMargin: 8
                                    color: FinnTheme.ink
                                    font.family: FinnTheme.fontFamily
                                    font.pixelSize: 11
                                    verticalAlignment: TextInput.AlignVCenter
                                    clip: true
                                    selectByMouse: true
                                    onAccepted: {
                                        FlourishCtrl.installExtensionFromStore(text)
                                        text = ""
                                    }

                                    Text {
                                        visible: parent.text.length === 0
                                        anchors.verticalCenter: parent.verticalCenter
                                        text: qsTranslate("FinnOS", "Chrome Web Store URL or ID")
                                        color: FinnTheme.mute
                                        font.family: FinnTheme.fontFamily
                                        font.pixelSize: 11
                                    }
                                }
                            }

                            FinnButton {
                                text: FlourishCtrl.extensionBusy ? "…" : qsTranslate("FinnOS", "Add")
                                variant: "primary"
                                implicitHeight: 30
                                enabled: !FlourishCtrl.extensionBusy && extUrlInput.text.trim().length > 0
                                onClicked: {
                                    FlourishCtrl.installExtensionFromStore(extUrlInput.text)
                                    extUrlInput.text = ""
                                }
                            }
                        }

                        RowLayout {
                            Layout.fillWidth: true
                            spacing: 6

                            FinnButton {
                                Layout.fillWidth: true
                                text: qsTranslate("FinnOS", "Install .crx / .zip")
                                variant: "secondary"
                                implicitHeight: 28
                                onClicked: FlourishCtrl.installExtensionFromFile()
                            }
                            FinnButton {
                                Layout.fillWidth: true
                                text: qsTranslate("FinnOS", "Load Unpacked")
                                variant: "secondary"
                                implicitHeight: 28
                                onClicked: FlourishCtrl.loadUnpackedExtension()
                            }
                        }

                        Text {
                            visible: FlourishCtrl.extensionBusy && FlourishCtrl.extensionStatus.length > 0
                            text: FlourishCtrl.extensionStatus
                            color: FinnTheme.accent
                            font.family: FinnTheme.fontFamily
                            font.pixelSize: 11
                        }

                        ListView {
                            id: extList
                            Layout.fillWidth: true
                            Layout.fillHeight: true
                            clip: true
                            spacing: 8
                            model: FlourishCtrl.extensions

                            delegate: FinnSquircle {
                                width: extList.width
                                height: 66
                                radius: FinnTheme.radiusMd
                                color: FinnTheme.dark ? FinnTheme.tile : "#FFFFFF"
                                borderColor: FinnTheme.hairSoft
                                borderWidth: 0.75
                                specularRim: false

                                RowLayout {
                                    anchors.fill: parent
                                    anchors.margins: 10
                                    spacing: 8

                                    ColumnLayout {
                                        Layout.fillWidth: true
                                        spacing: 2

                                        Text {
                                            Layout.fillWidth: true
                                            text: modelData.name || modelData.id
                                            color: FinnTheme.ink
                                            font.family: FinnTheme.fontFamily
                                            font.pixelSize: 12
                                            font.weight: Font.Medium
                                            elide: Text.ElideRight
                                        }
                                        Text {
                                            Layout.fillWidth: true
                                            text: (modelData.description || "").length > 0
                                                ? modelData.description : modelData.id
                                            color: FinnTheme.dim
                                            font.family: FinnTheme.fontFamily
                                            font.pixelSize: 10
                                            elide: Text.ElideRight
                                        }
                                    }

                                    FinnButton {
                                        visible: (modelData.popupUrl || "").length > 0 && modelData.enabled
                                        text: qsTranslate("FinnOS", "Open")
                                        variant: "secondary"
                                        implicitHeight: 24
                                        onClicked: {
                                            win.activePopupTitle = modelData.name || "Extension"
                                            win.activePopupUrl = modelData.popupUrl
                                            win.showExtensions = false
                                        }
                                    }

                                    FinnButton {
                                        text: modelData.enabled ? qsTranslate("FinnOS", "On") : qsTranslate("FinnOS", "Off")
                                        variant: modelData.enabled ? "primary" : "secondary"
                                        implicitHeight: 24
                                        onClicked: FlourishCtrl.setExtensionEnabled(modelData.id, !modelData.enabled)
                                    }

                                    FinnIconButton {
                                        iconName: "x"
                                        iconSize: 12
                                        buttonSize: 24
                                        onClicked: FlourishCtrl.uninstallExtension(modelData.id)
                                    }
                                }
                            }
                        }

                        Text {
                            visible: FlourishCtrl.extensions.length === 0
                            Layout.alignment: Qt.AlignHCenter
                            text: qsTranslate("FinnOS", "No Chrome extensions installed yet")
                            color: FinnTheme.dim
                            font.family: FinnTheme.fontFamily
                            font.pixelSize: 12
                        }
                    }
                }

                // ── EXTENSION ACTION POPUP VIEW ─────────────────────────────
                FinnSquircle {
                    visible: win.activePopupUrl.length > 0
                    anchors.top: parent.top
                    anchors.right: parent.right
                    anchors.margins: 12
                    width: 380
                    height: 460
                    z: 65
                    radius: FinnTheme.radiusLg
                    color: FinnTheme.bone
                    borderColor: FinnTheme.hair
                    borderWidth: 1
                    shadow: true
                    clip: true

                    ColumnLayout {
                        anchors.fill: parent
                        spacing: 0

                        RowLayout {
                            Layout.fillWidth: true
                            Layout.margins: 10
                            Text {
                                Layout.fillWidth: true
                                text: win.activePopupTitle
                                color: FinnTheme.ink
                                font.family: FinnTheme.fontFamily
                                font.pixelSize: 13
                                font.weight: Font.DemiBold
                            }
                            FinnIconButton {
                                iconName: "x"
                                iconSize: 12
                                buttonSize: 24
                                onClicked: win.activePopupUrl = ""
                            }
                        }

                        FinnDivider { Layout.fillWidth: true }

                        Loader {
                            Layout.fillWidth: true
                            Layout.fillHeight: true
                            active: win.activePopupUrl.length > 0
                            sourceComponent: WebEngineView {
                                profile: browserProfile
                                url: win.activePopupUrl
                            }
                        }
                    }
                }
            }
        }

        // ── COMMAND BAR MODAL (Ctrl+T / Ctrl+K) ─────────────────────────────
        Rectangle {
            visible: win.showCommandBar
            anchors.fill: parent
            z: 80
            color: FinnTheme.withAlpha("#000000", 0.34)

            MouseArea {
                anchors.fill: parent
                onClicked: win.showCommandBar = false
            }

            FinnSquircle {
                anchors.horizontalCenter: parent.horizontalCenter
                y: 96
                width: Math.min(540, parent.width - 48)
                height: 54
                radius: FinnTheme.radiusLg
                color: FinnTheme.bone
                borderColor: FinnTheme.accent
                borderWidth: 1.2
                shadow: true

                RowLayout {
                    anchors.fill: parent
                    anchors.leftMargin: 16
                    anchors.rightMargin: 16
                    spacing: 10

                    FinnIcon {
                        name: "search"
                        size: 16
                        tint: FinnTheme.accent
                    }

                    TextInput {
                        id: cmdInput
                        Layout.fillWidth: true
                        color: FinnTheme.ink
                        font.family: FinnTheme.fontFamily
                        font.pixelSize: 15
                        verticalAlignment: TextInput.AlignVCenter
                        selectByMouse: true
                        onAccepted: {
                            win.showCommandBar = false
                            win.openTab(text, "")
                        }
                        Keys.onEscapePressed: win.showCommandBar = false

                        Text {
                            visible: parent.text.length === 0
                            anchors.verticalCenter: parent.verticalCenter
                            text: qsTranslate("FinnOS", "Search or enter website URL to open in a new tab...")
                            color: FinnTheme.mute
                            font.family: FinnTheme.fontFamily
                            font.pixelSize: 14
                        }
                    }
                }
            }
        }
    }
}
