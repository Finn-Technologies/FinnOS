import QtQuick
import FinnUI 1.0

// Embedded FinnOS Software Update page (opened from the About hero card).
// Inspired by One UI / ColorOS / HarmonyOS update showcases while keeping
// FinnOS's Fixel Display typography, r=6..10 hairline surfaces, HugeIcons,
// and analytic motion language.
Item {
    id: root
    property bool active: false
    property bool showBackBar: true
    property bool tvMode: false
    property color groupBg: FinnTheme.dark ? FinnTheme.tile : "#FFFFFF"
    property color groupBorder: FinnTheme.dark ? FinnTheme.withAlpha("#FFFFFF", 0.08) : "#0D000000"

    signal backRequested()

    implicitHeight: contentCol.implicitHeight

    property bool revealTriggered: false
    property bool installDrawerOpen: false
    property bool passwordWarning: false
    property int revealEpoch: 0

    function triggerReveal() {
        revealEpoch += 1
        revealTriggered = false
        if (FinnTheme.reducedMotion) {
            revealTriggered = true
        } else {
            revealTimer.restart()
        }
    }

    onActiveChanged: {
        if (active) {
            passwordWarning = false
            triggerReveal()
        } else {
            installDrawerOpen = false
        }
    }

    Connections {
        target: SettingsCtrl
        function onUpdateChanged() {
            if (root.active && !SettingsCtrl.updateChecking) {
                root.triggerReveal()
            }
            if (!SettingsCtrl.updateAvailable) {
                root.installDrawerOpen = false
                root.passwordWarning = false
            }
        }
    }

    Timer {
        id: revealTimer
        interval: 24
        repeat: false
        onTriggered: root.revealTriggered = true
    }

    // Reusable staggered entrance wrapper for update info sections
    component StaggerCard: Item {
        id: sc
        property int order: 0
        default property alias body: inner.data
        width: contentCol.width
        implicitHeight: inner.implicitHeight

        property real enterProgress: root.revealTriggered ? 1.0 : 0.0

        Behavior on enterProgress {
            enabled: !FinnTheme.reducedMotion
            SequentialAnimation {
                PauseAnimation { duration: sc.enterProgress > 0.5 ? Math.min(sc.order * 55, 320) : 0 }
                NumberAnimation { duration: 280; easing.type: Easing.OutCubic }
            }
        }

        Item {
            id: inner
            width: parent.width
            implicitHeight: childrenRect.height
            opacity: sc.enterProgress
            transform: Translate {
                y: FinnTheme.reducedMotion ? 0 : (1.0 - sc.enterProgress) * 14
            }
        }
    }

    // Reusable colored icon badge for section headers
    component SectionIconBadge: FinnSquircle {
        property string iconName: "info"
        property color badgeTint: FinnTheme.accent
        property int badgeSize: root.tvMode ? 32 : 26
        width: badgeSize
        height: badgeSize
        radius: 7
        color: FinnTheme.withAlpha(badgeTint, 0.14)
        borderColor: FinnTheme.withAlpha(badgeTint, 0.24)
        borderWidth: 0.5
        specularRim: false

        FinnIcon {
            anchors.centerIn: parent
            name: parent.iconName
            size: root.tvMode ? 18 : 14
            tint: parent.badgeTint
        }
    }

    // Reusable info row with leading icon
    component InfoIconRow: Item {
        property string iconName: "info"
        property string label: ""
        property string value: ""
        property bool showDivider: true
        property color valueColor: FinnTheme.mute
        width: parent ? parent.width : 0
        height: root.tvMode ? 40 : 34

        Row {
            x: 12
            anchors.verticalCenter: parent.verticalCenter
            spacing: 8

            FinnIcon {
                name: parent.parent.iconName
                size: root.tvMode ? 17 : 14
                tint: FinnTheme.mute
                anchors.verticalCenter: parent.verticalCenter
            }

            Text {
                text: parent.parent.label
                color: FinnTheme.ink
                font.family: FinnTheme.fontFamily
                font.pixelSize: root.tvMode ? 15 : 12
                font.weight: Font.Normal
                anchors.verticalCenter: parent.verticalCenter
            }
        }

        Text {
            anchors.right: parent.right
            anchors.rightMargin: 12
            anchors.verticalCenter: parent.verticalCenter
            width: Math.min(260, parent.width * 0.52)
            horizontalAlignment: Text.AlignRight
            elide: Text.ElideRight
            text: parent.value
            color: parent.valueColor
            font.family: FinnTheme.fontFamily
            font.pixelSize: root.tvMode ? 15 : 12
            font.weight: Font.Normal
        }

        FinnDivider {
            visible: parent.showDivider
            anchors.bottom: parent.bottom
            anchors.left: parent.left
            anchors.leftMargin: 34
            anchors.right: parent.right
        }
    }

    Column {
        id: contentCol
        width: parent.width
        spacing: 10

        // ---- Embedded Back Bar (About this device ← Software Update) ----
        Item {
            visible: root.showBackBar
            width: parent.width
            height: root.tvMode ? 36 : 28

            FinnSquircle {
                id: backPill
                height: parent.height
                width: backRow.implicitWidth + 16
                radius: height / 2
                color: backMa.containsPress
                    ? FinnTheme.surfacePressed
                    : (backMa.containsMouse ? FinnTheme.surfaceHover : "transparent")
                borderColor: backMa.containsMouse ? root.groupBorder : "transparent"
                borderWidth: 0.5
                specularRim: false

                Row {
                    id: backRow
                    anchors.centerIn: parent
                    spacing: 6

                    FinnIcon {
                        name: "backward"
                        size: root.tvMode ? 16 : 13
                        tint: FinnTheme.accent
                        anchors.verticalCenter: parent.verticalCenter
                    }

                    Text {
                        text: qsTranslate("FinnOS", "About this device")
                        color: FinnTheme.accent
                        font.family: FinnTheme.fontFamily
                        font.pixelSize: root.tvMode ? 15 : 12
                        font.weight: Font.Normal
                        anchors.verticalCenter: parent.verticalCenter
                    }
                }

                MouseArea {
                    id: backMa
                    anchors.fill: parent
                    hoverEnabled: true
                    cursorShape: Qt.PointingHandCursor
                    onClicked: root.backRequested()
                }
            }

            FinnBadge {
                anchors.right: parent.right
                anchors.verticalCenter: parent.verticalCenter
                text: SettingsCtrl.updateChannel + " channel"
                tone: SettingsCtrl.updateAvailable ? "accent" : "neutral"
            }
        }

        // ---- 1. Hero Showcase Card (One UI / ColorOS / HarmonyOS inspired, FinnOS aesthetic) ----
        StaggerCard {
            order: 0

            FinnSquircle {
                id: heroCard
                width: parent.width
                height: heroInnerCol.implicitHeight + 36
                radius: 10
                color: root.groupBg
                borderColor: SettingsCtrl.updateAvailable
                    ? FinnTheme.withAlpha(FinnTheme.accent, 0.35)
                    : root.groupBorder
                borderWidth: SettingsCtrl.updateAvailable ? 1.0 : 0.5
                specularRim: false
                clip: true

                // Subtle FinnOS vertical hero tint
                Rectangle {
                    anchors.fill: parent
                    anchors.margins: 1
                    radius: 9
                    gradient: Gradient {
                        GradientStop { position: 0.0; color: root.groupBg }
                        GradientStop { position: 1.0; color: FinnTheme.heroTint }
                    }
                }

                Column {
                    id: heroInnerCol
                    anchors.left: parent.left
                    anchors.right: parent.right
                    anchors.top: parent.top
                    anchors.topMargin: 20
                    anchors.leftMargin: 20
                    anchors.rightMargin: 20
                    spacing: 12

                    // Emblem
                    Item {
                        width: 64
                        height: 64
                        anchors.horizontalCenter: parent.horizontalCenter

                        FinnSquircle {
                            anchors.centerIn: parent
                            width: 56
                            height: 56
                            radius: 16
                            color: SettingsCtrl.updateStaged
                                ? FinnTheme.withAlpha(FinnTheme.success, 0.15)
                                : FinnTheme.withAlpha(FinnTheme.accent, 0.13)
                            borderColor: SettingsCtrl.updateStaged
                                ? FinnTheme.withAlpha(FinnTheme.success, 0.30)
                                : FinnTheme.withAlpha(FinnTheme.accent, 0.25)
                            borderWidth: 0.75
                            specularRim: false

                            FinnBootMark {
                                anchors.centerIn: parent
                                width: 28
                                height: 28
                                color: SettingsCtrl.updateStaged ? FinnTheme.success : FinnTheme.accent
                            }
                        }
                    }

                    // OS Wordmark + Version
                    Row {
                        anchors.horizontalCenter: parent.horizontalCenter
                        spacing: 6

                        Text {
                            text: SettingsCtrl.osName
                            color: FinnTheme.ink
                            font.family: FinnTheme.fontFamily
                            font.pixelSize: root.tvMode ? 26 : 20
                            font.weight: Font.Normal
                        }

                        Text {
                            text: (SettingsCtrl.updateAvailable && SettingsCtrl.availableVersion.length > 0)
                                ? SettingsCtrl.availableVersion
                                : SettingsCtrl.osVersion
                            color: SettingsCtrl.updateAvailable ? FinnTheme.accent : FinnTheme.mute
                            font.family: FinnTheme.fontFamily
                            font.pixelSize: root.tvMode ? 26 : 20
                            font.weight: Font.Normal
                        }
                    }

                    // Status subtitle
                    Text {
                        width: parent.width
                        horizontalAlignment: Text.AlignHCenter
                        wrapMode: Text.WordWrap
                        text: SettingsCtrl.updateStatus.length > 0
                            ? SettingsCtrl.updateStatus
                            : "Your system software status"
                        color: FinnTheme.dim
                        font.family: FinnTheme.fontFamily
                        font.pixelSize: root.tvMode ? 15 : 12
                        font.weight: Font.Normal
                    }

                    // Honest metadata pills (size, delta/full, staged)
                    Flow {
                        anchors.horizontalCenter: parent.horizontalCenter
                        spacing: 6
                        visible: SettingsCtrl.updateAvailable || SettingsCtrl.updateStaged || SettingsCtrl.updateLayout.length > 0

                        FinnBadge {
                            visible: SettingsCtrl.updateAvailable && SettingsCtrl.updateDownloadSize.length > 0
                            text: SettingsCtrl.updateDownloadSize
                            tone: "accent"
                        }

                        FinnBadge {
                            visible: SettingsCtrl.updateAvailable && SettingsCtrl.updateIsDelta
                            text: qsTranslate("FinnOS", "Delta update")
                            tone: "success"
                        }

                        FinnBadge {
                            visible: SettingsCtrl.updateStaged
                            text: qsTranslate("FinnOS", "Restart required")
                            tone: "success"
                        }

                        FinnBadge {
                            visible: !SettingsCtrl.updateAvailable && !SettingsCtrl.updateStaged && SettingsCtrl.updateLayout.length > 0
                            text: SettingsCtrl.updateLayout
                            tone: "neutral"
                        }
                    }

                    // Action buttons row
                    Row {
                        anchors.horizontalCenter: parent.horizontalCenter
                        spacing: 8
                        topPadding: 4

                        FinnButton {
                            visible: SettingsCtrl.updateAvailable
                            text: SettingsCtrl.updateApplying ? qsTranslate("FinnOS", "Installing...") : qsTranslate("FinnOS", "Download & install")
                            iconName: "download"
                            variant: "primary"
                            radius: 15
                            implicitHeight: root.tvMode ? 42 : 30
                            width: root.tvMode ? 210 : 158
                            enabled: !SettingsCtrl.updateApplying && !SettingsCtrl.updateChecking
                            tvMode: root.tvMode
                            onClicked: {
                                if (SettingsCtrl.sudoPasswordRequired) {
                                    root.installDrawerOpen = !root.installDrawerOpen
                                    root.passwordWarning = false
                                } else {
                                    SettingsCtrl.applyUpdate("")
                                }
                            }
                        }

                        FinnButton {
                            text: SettingsCtrl.updateChecking
                                ? "Checking..."
                                : (SettingsCtrl.updateAvailable ? "Check again" : "Check for updates")
                            iconName: "refresh"
                            variant: SettingsCtrl.updateAvailable ? "secondary" : "primary"
                            radius: 15
                            implicitHeight: root.tvMode ? 42 : 30
                            width: root.tvMode ? 200 : 148
                            enabled: !SettingsCtrl.updateChecking && !SettingsCtrl.updateApplying
                            tvMode: root.tvMode
                            onClicked: SettingsCtrl.checkForUpdates()
                        }
                    }
                }

                // Smooth indeterminate progress shimmer along bottom while checking/applying
                Item {
                    visible: SettingsCtrl.updateChecking || SettingsCtrl.updateApplying
                    anchors.left: parent.left
                    anchors.right: parent.right
                    anchors.bottom: parent.bottom
                    height: 2.5
                    clip: true

                    Rectangle {
                        anchors.fill: parent
                        color: FinnTheme.withAlpha(FinnTheme.accent, 0.14)
                    }

                    Rectangle {
                        id: shimmerBar
                        width: Math.max(80, parent.width * 0.34)
                        height: parent.height
                        radius: 1.25
                        color: FinnTheme.accent
                        x: -width

                        NumberAnimation on x {
                            running: root.active && !FinnTheme.reducedMotion && (SettingsCtrl.updateChecking || SettingsCtrl.updateApplying)
                            loops: Animation.Infinite
                            from: -shimmerBar.width
                            to: heroCard.width
                            duration: 1200
                            easing.type: Easing.InOutCubic
                        }
                    }
                }
            }
        }

        // ---- 2. Smooth Expandable Admin Install Drawer (only when update is available & password needed) ----
        Item {
            id: installDrawerWrap
            width: parent.width
            clip: true
            implicitHeight: (SettingsCtrl.updateAvailable && SettingsCtrl.sudoPasswordRequired && root.installDrawerOpen)
                ? installDrawerCard.implicitHeight
                : 0
            opacity: implicitHeight > 2 ? 1.0 : 0.0

            Behavior on implicitHeight {
                enabled: !FinnTheme.reducedMotion
                NumberAnimation { duration: 240; easing.type: Easing.OutCubic }
            }
            Behavior on opacity {
                enabled: !FinnTheme.reducedMotion
                NumberAnimation { duration: 200; easing.type: Easing.OutCubic }
            }

            FinnSquircle {
                id: installDrawerCard
                width: parent.width
                implicitHeight: installDrawerCol.implicitHeight
                height: implicitHeight
                radius: 8
                color: root.groupBg
                borderColor: FinnTheme.withAlpha(FinnTheme.accent, 0.28)
                borderWidth: 0.75
                specularRim: false

                Column {
                    id: installDrawerCol
                    width: parent.width
                    spacing: 0

                    Item {
                        width: parent.width
                        height: 40

                        Row {
                            x: 12
                            anchors.verticalCenter: parent.verticalCenter
                            spacing: 8

                            SectionIconBadge {
                                iconName: "lock"
                                badgeTint: FinnTheme.accent
                                anchors.verticalCenter: parent.verticalCenter
                            }

                            Text {
                                text: qsTranslate("FinnOS", "Authorize installation")
                                color: FinnTheme.ink
                                font.family: FinnTheme.fontFamily
                                font.pixelSize: 12
                                font.weight: Font.Normal
                                anchors.verticalCenter: parent.verticalCenter
                            }
                        }

                        FinnDivider { anchors.bottom: parent.bottom; anchors.left: parent.left; anchors.right: parent.right }
                    }

                    Item {
                        width: parent.width
                        height: 36

                        Text {
                            x: 12
                            anchors.verticalCenter: parent.verticalCenter
                            text: qsTranslate("FinnOS", "Admin password")
                            color: FinnTheme.ink
                            font.family: FinnTheme.fontFamily
                            font.pixelSize: 12
                        }

                        TextInput {
                            id: updAdminPw
                            anchors.right: parent.right
                            anchors.rightMargin: 12
                            anchors.verticalCenter: parent.verticalCenter
                            width: Math.min(240, parent.width * 0.52)
                            horizontalAlignment: TextInput.AlignRight
                            echoMode: TextInput.Password
                            color: FinnTheme.ink
                            selectByMouse: true
                            font.family: FinnTheme.fontFamily
                            font.pixelSize: 12
                            clip: true
                            onAccepted: confirmInstallBtn.clicked()

                            Text {
                                anchors.right: parent.right
                                anchors.verticalCenter: parent.verticalCenter
                                text: qsTranslate("FinnOS", "Required to write inactive A/B slot")
                                color: FinnTheme.mute
                                font: parent.font
                                visible: parent.text.length === 0
                            }
                        }

                        FinnDivider { anchors.bottom: parent.bottom; anchors.left: parent.left; anchors.right: parent.right }
                    }

                    Item {
                        width: parent.width
                        height: 38

                        Text {
                            x: 12
                            anchors.verticalCenter: parent.verticalCenter
                            text: root.passwordWarning
                                ? "Enter your administrator password above"
                                : "Stages FinnOS " + SettingsCtrl.availableVersion + " to inactive slot"
                            color: root.passwordWarning ? FinnTheme.danger : FinnTheme.mute
                            font.family: FinnTheme.fontFamily
                            font.pixelSize: 11
                        }

                        FinnButton {
                            id: confirmInstallBtn
                            anchors.right: parent.right
                            anchors.rightMargin: 10
                            anchors.verticalCenter: parent.verticalCenter
                            text: SettingsCtrl.updateApplying ? qsTranslate("FinnOS", "Installing...") : qsTranslate("FinnOS", "Confirm & install")
                            variant: "primary"
                            implicitHeight: 24
                            enabled: !SettingsCtrl.updateApplying
                            onClicked: {
                                if (updAdminPw.text.length === 0) {
                                    root.passwordWarning = true
                                } else {
                                    root.passwordWarning = false
                                    SettingsCtrl.applyUpdate(updAdminPw.text)
                                    updAdminPw.text = ""
                                }
                            }
                        }
                    }
                }
            }
        }

        // ---- 3. New Update Info / Release Notes Sections (each with its own icon & staggered motion) ----
        Repeater {
            model: SettingsCtrl.updateSections
            delegate: StaggerCard {
                id: secCard
                readonly property color secTint: modelData.tint || FinnTheme.accent
                order: index + 1

                FinnSquircle {
                    width: parent.width
                    height: secCol.implicitHeight
                    radius: 8
                    color: root.groupBg
                    borderColor: root.groupBorder
                    borderWidth: 0.5
                    specularRim: false

                    Column {
                        id: secCol
                        width: parent.width
                        spacing: 0

                        // Section header with tailored icon badge
                        Item {
                            width: parent.width
                            height: 40

                            Row {
                                x: 12
                                anchors.verticalCenter: parent.verticalCenter
                                spacing: 10

                                SectionIconBadge {
                                    iconName: modelData.icon || "update"
                                    badgeTint: modelData.tint || FinnTheme.accent
                                    anchors.verticalCenter: parent.verticalCenter
                                }

                                Text {
                                    text: modelData.title || qsTranslate("FinnOS", "What's new")
                                    color: FinnTheme.ink
                                    font.family: FinnTheme.fontFamily
                                    font.pixelSize: root.tvMode ? 16 : 13
                                    font.weight: Font.Normal
                                    anchors.verticalCenter: parent.verticalCenter
                                }
                            }

                            FinnDivider { anchors.bottom: parent.bottom; anchors.left: parent.left; anchors.right: parent.right }
                        }

                        // Bullet items inside this update section
                        Repeater {
                            model: modelData.items || []
                            delegate: Item {
                                width: secCol.width
                                height: Math.max(30, noteTxt.implicitHeight + 14)

                                Rectangle {
                                    x: 16
                                    y: 12
                                    width: 5
                                    height: 5
                                    radius: 2.5
                                    color: secCard.secTint
                                    opacity: 0.78
                                }

                                Text {
                                    id: noteTxt
                                    anchors.left: parent.left
                                    anchors.leftMargin: 30
                                    anchors.right: parent.right
                                    anchors.rightMargin: 12
                                    anchors.verticalCenter: parent.verticalCenter
                                    text: modelData
                                    color: FinnTheme.dim
                                    font.family: FinnTheme.fontFamily
                                    font.pixelSize: root.tvMode ? 15 : 12
                                    font.weight: Font.Normal
                                    wrapMode: Text.WordWrap
                                }
                            }
                        }
                    }
                }
            }
        }

        // ---- 4. System & Version Section (with icon header + per-row icons) ----
        StaggerCard {
            order: SettingsCtrl.updateSections.length + 1

            FinnSquircle {
                width: parent.width
                height: sysInfoCol.implicitHeight
                radius: 8
                color: root.groupBg
                borderColor: root.groupBorder
                borderWidth: 0.5
                specularRim: false

                Column {
                    id: sysInfoCol
                    width: parent.width
                    spacing: 0

                    Item {
                        width: parent.width
                        height: 40

                        Row {
                            x: 12
                            anchors.verticalCenter: parent.verticalCenter
                            spacing: 10

                            SectionIconBadge {
                                iconName: "info"
                                badgeTint: "#007BFF"
                                anchors.verticalCenter: parent.verticalCenter
                            }

                            Text {
                                text: qsTranslate("FinnOS", "System & version")
                                color: FinnTheme.ink
                                font.family: FinnTheme.fontFamily
                                font.pixelSize: root.tvMode ? 16 : 13
                                font.weight: Font.Normal
                                anchors.verticalCenter: parent.verticalCenter
                            }
                        }

                        FinnDivider { anchors.bottom: parent.bottom; anchors.left: parent.left; anchors.right: parent.right }
                    }

                    InfoIconRow {
                        iconName: "update"
                        label: qsTranslate("FinnOS", "Current version")
                        value: SettingsCtrl.osName + " " + SettingsCtrl.osVersion
                        valueColor: FinnTheme.ink
                    }

                    InfoIconRow {
                        iconName: "cpu"
                        label: qsTranslate("FinnOS", "Kernel")
                        value: SettingsCtrl.kernelVersion
                    }

                    InfoIconRow {
                        iconName: "layers"
                        label: qsTranslate("FinnOS", "Architecture")
                        value: SettingsCtrl.architecture
                        showDivider: false
                    }
                }
            }
        }

        // ---- 5. Verification & A/B System Section (with icon header + per-row icons) ----
        StaggerCard {
            order: SettingsCtrl.updateSections.length + 2

            FinnSquircle {
                width: parent.width
                height: abInfoCol.implicitHeight
                radius: 8
                color: root.groupBg
                borderColor: root.groupBorder
                borderWidth: 0.5
                specularRim: false

                Column {
                    id: abInfoCol
                    width: parent.width
                    spacing: 0

                    Item {
                        width: parent.width
                        height: 40

                        Row {
                            x: 12
                            anchors.verticalCenter: parent.verticalCenter
                            spacing: 10

                            SectionIconBadge {
                                iconName: "shield"
                                badgeTint: "#22C55E"
                                anchors.verticalCenter: parent.verticalCenter
                            }

                            Text {
                                text: qsTranslate("FinnOS", "Verification & A/B slots")
                                color: FinnTheme.ink
                                font.family: FinnTheme.fontFamily
                                font.pixelSize: root.tvMode ? 16 : 13
                                font.weight: Font.Normal
                                anchors.verticalCenter: parent.verticalCenter
                            }
                        }

                        FinnDivider { anchors.bottom: parent.bottom; anchors.left: parent.left; anchors.right: parent.right }
                    }

                    InfoIconRow {
                        iconName: "lock"
                        label: qsTranslate("FinnOS", "Ed25519 signing key")
                        value: SettingsCtrl.updateKeyProvisioned ? "Provisioned" : "Not provisioned (local build)"
                        valueColor: SettingsCtrl.updateKeyProvisioned ? FinnTheme.success : FinnTheme.mute
                    }

                    InfoIconRow {
                        iconName: "hard-drive"
                        label: qsTranslate("FinnOS", "Partition layout")
                        value: SettingsCtrl.updateLayout.length > 0 ? SettingsCtrl.updateLayout : "Unavailable"
                        showDivider: SettingsCtrl.updateActiveSlot.length > 0
                    }

                    InfoIconRow {
                        visible: SettingsCtrl.updateActiveSlot.length > 0
                        iconName: "layers"
                        label: qsTranslate("FinnOS", "Active slot")
                        value: SettingsCtrl.updateActiveSlot
                        showDivider: false
                    }
                }
            }
        }

        // ---- 6. Channel & Status Section (with icon header + per-row icons) ----
        StaggerCard {
            order: SettingsCtrl.updateSections.length + 3

            FinnSquircle {
                width: parent.width
                height: channelInfoCol.implicitHeight
                radius: 8
                color: root.groupBg
                borderColor: root.groupBorder
                borderWidth: 0.5
                specularRim: false

                Column {
                    id: channelInfoCol
                    width: parent.width
                    spacing: 0

                    Item {
                        width: parent.width
                        height: 40

                        Row {
                            x: 12
                            anchors.verticalCenter: parent.verticalCenter
                            spacing: 10

                            SectionIconBadge {
                                iconName: "globe"
                                badgeTint: "#6366F1"
                                anchors.verticalCenter: parent.verticalCenter
                            }

                            Text {
                                text: qsTranslate("FinnOS", "Delivery & status")
                                color: FinnTheme.ink
                                font.family: FinnTheme.fontFamily
                                font.pixelSize: root.tvMode ? 16 : 13
                                font.weight: Font.Normal
                                anchors.verticalCenter: parent.verticalCenter
                            }
                        }

                        FinnDivider { anchors.bottom: parent.bottom; anchors.left: parent.left; anchors.right: parent.right }
                    }

                    InfoIconRow {
                        iconName: "compass"
                        label: qsTranslate("FinnOS", "Release channel")
                        value: SettingsCtrl.updateChannel
                    }

                    InfoIconRow {
                        iconName: "refresh"
                        label: qsTranslate("FinnOS", "Last checked")
                        value: SettingsCtrl.updateLastCheck.length > 0 ? SettingsCtrl.updateLastCheck : "Not checked yet"
                        showDivider: SettingsCtrl.updateDetail.length > 0
                    }

                    // Honest status detail note when present
                    Item {
                        visible: SettingsCtrl.updateDetail.length > 0
                        width: parent.width
                        height: Math.max(34, detailTxt.implicitHeight + 16)

                        FinnIcon {
                            x: 12
                            y: 10
                            name: "info"
                            size: 14
                            tint: FinnTheme.mute
                        }

                        Text {
                            id: detailTxt
                            anchors.left: parent.left
                            anchors.leftMargin: 34
                            anchors.right: parent.right
                            anchors.rightMargin: 12
                            anchors.verticalCenter: parent.verticalCenter
                            text: SettingsCtrl.updateDetail
                            color: FinnTheme.mute
                            font.family: FinnTheme.fontFamily
                            font.pixelSize: 11
                            font.weight: Font.Normal
                            wrapMode: Text.WordWrap
                        }
                    }
                }
            }
        }
    }
}
