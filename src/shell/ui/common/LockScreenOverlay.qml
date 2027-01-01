import QtQuick
import FinnUI 1.0

// Exact Figma Lock Screen (84:389):
// - Cover-fitted Lock Screen wallpaper (falls back to desktop wallpaper)
// - Top-center: Date "Friday, 20 November" (24px) + Clock "16:32" (64px)
// - Bottom-center: 60x60 gradient Avatar (pfp), Username (20px),
//   174x34 frosted pill password input with arrow-right submit,
//   and 75x36 frosted pill holding Restart + Power icons.
// Adapts cleanly for Mobile (larger touch controls) & TV (10-foot scale).
Item {
    id: root
    property bool locked: false
    property string formFactor: "desktop"

    readonly property bool isMobile: formFactor === "mobile"
    readonly property bool isTv: formFactor === "tv"

    // Follow the live display scale like the dock and popovers do, clamped
    // so the clock and credential columns never overflow smaller outputs.
    readonly property real targetLockScale: Math.max(0.1, Math.min(
        FinnTheme.scale / Math.max(0.5, ShellCorona.outputScaleRatio),
        height / (clockGroup.implicitHeight + loginGroup.implicitHeight + (isTv ? 220 : 205)),
        width / Math.max(clockGroup.implicitWidth + 32, loginGroup.implicitWidth + 32)))
    property real lockScale: targetLockScale
    Behavior on lockScale {
        enabled: !FinnTheme.reducedMotion
        NumberAnimation { duration: 240; easing.type: Easing.OutQuint }
    }

    // Cover the session immediately, even if a previous unlock is fading.
    visible: locked || reveal > 0
    enabled: locked
    property real reveal: locked ? 1 : 0
    opacity: locked ? 1 : reveal
    PanelMotion { id: entrance; shown: root.locked; travel: 14 }

    onLockedChanged: {
        passInput.text = ""
        if (locked) {
            passInput.forceActiveFocus()
        }
    }

    // The one-shot forceActiveFocus above can be lost when the lock
    // engages before the shell surface's keyboard activation settles,
    // leaving typing nowhere to go until the field is clicked. Re-assert
    // focus periodically while locked so typing always lands here.
    Timer {
        interval: 600
        running: root.locked
        repeat: true
        onTriggered: {
            if (!passInput.activeFocus && !touchId.activeFocus) passInput.forceActiveFocus()
        }
    }

    Behavior on reveal {
        enabled: !root.locked && !FinnTheme.reducedMotion
        NumberAnimation { duration: 165; easing.type: Easing.InOutCubic }
    }

    FinnSpring {
        id: shakeSpring
        preset: "bouncy"
    }
    Component.onCompleted: shakeSpring.snap(0.0)

    Connections {
        target: ShellCorona
        function onUnlockFailedShake() {
            if (!FinnTheme.reducedMotion) {
                shakeSpring.impulse(900.0, 0.0)
            }
            passInput.text = ""
            passInput.forceActiveFocus()
        }
    }

    // Opaque cover-fitted lock wallpaper (nothing behind can be seen)
    WallpaperLayer {
        anchors.fill: parent
        customSource: FinnTheme.lockWallpaperUrl
    }

    // Soft readability scrim
    Rectangle {
        anchors.fill: parent
        color: FinnTheme.dark ? FinnTheme.withAlpha("#0B0E14", 0.30) : FinnTheme.withAlpha("#FFFFFF", 0.06)
    }

    // Top-center Day & Time (Figma 84:585: y=132, Date 24px Regular, Time 64px Regular)
    Column {
        id: clockGroup
        transform: Translate { y: -entrance.offset }
        anchors.horizontalCenter: parent.horizontalCenter
        anchors.top: parent.top
        anchors.topMargin: Math.round((root.isMobile ? 96 : (root.isTv ? 110 : 132)) * root.lockScale)
        scale: root.lockScale
        transformOrigin: Item.Top
        spacing: 6

        Text {
            anchors.horizontalCenter: parent.horizontalCenter
            text: ShellCorona.lockDateText
            color: FinnTheme.dark ? "#F2F4F8" : "#000000"
            font.family: FinnTheme.fontFamily
            font.pixelSize: root.isTv ? 32 : (root.isMobile ? 20 : 24)
            font.weight: Font.Normal
        }

        Text {
            anchors.horizontalCenter: parent.horizontalCenter
            text: ShellCorona.lockTimeText
            color: FinnTheme.dark ? "#FFFFFF" : "#000000"
            font.family: FinnTheme.fontFamily
            font.pixelSize: root.isTv ? 88 : (root.isMobile ? 68 : 64)
            font.weight: Font.Normal
        }
    }

    // Bottom-center User + Password Pill + Power Pill (Exact Figma 84:587, 84:593, 84:618)
    Column {
        id: loginGroup
        transform: Translate { y: entrance.offset }
        anchors.horizontalCenter: parent.horizontalCenter
        anchors.bottom: parent.bottom
        anchors.bottomMargin: Math.round((root.isMobile ? 48 : (root.isTv ? 72 : 39)) * root.lockScale)
        scale: root.lockScale
        transformOrigin: Item.Bottom
        spacing: 20

        // User Avatar (60x60) + Name (20px Regular)
        Column {
            anchors.horizontalCenter: parent.horizontalCenter
            spacing: 12

            FinnAvatar {
                width: root.isTv ? 84 : 60
                height: root.isTv ? 84 : 60
                anchors.horizontalCenter: parent.horizontalCenter
            }

            Text {
                anchors.horizontalCenter: parent.horizontalCenter
                text: ShellCorona.currentDisplayName
                color: FinnTheme.dark ? "#F2F4F8" : "#000000"
                font.family: FinnTheme.fontFamily
                font.pixelSize: root.isTv ? 28 : 20
                font.weight: Font.Normal
            }
        }

        // Exact Figma Frosted Capsule Password Pill (84:593: 174x30, true semicircle r=height/2, #FFFFFFA6)
        Item {
            width: root.isTv ? 300 : 240
            height: root.isTv ? 46 : (root.isMobile ? 42 : 38)
            anchors.horizontalCenter: parent.horizontalCenter
            transform: Translate { x: shakeSpring.value }

            FinnSquircle {
                anchors.fill: parent
                radius: height / 2
                backdropBlur: !ShellCorona.waylandSession
                color: FinnTheme.lockPill
                borderColor: passInput.activeFocus ? FinnTheme.accent : FinnTheme.hairSoft
                borderWidth: passInput.activeFocus ? 1.5 : 0.5
            }

            Text {
                visible: passInput.text.length === 0
                anchors.left: parent.left
                anchors.leftMargin: 12
                anchors.verticalCenter: parent.verticalCenter
                text: ShellCorona.verifyingUnlock ? qsTranslate("FinnOS", "Checking…") : qsTranslate("FinnOS", "Enter password")
                color: FinnTheme.dark ? FinnTheme.withAlpha("#FFFFFF", 0.85) : "#000000"
                font.family: FinnTheme.fontFamily
                font.pixelSize: root.isTv ? 18 : 14
                font.weight: Font.Normal
            }

            TextInput {
                id: passInput
                KeyNavigation.tab: touchId.visible && touchId.enabled ? touchId : null
                anchors.left: parent.left
                anchors.leftMargin: 12
                anchors.right: submitBtn.left
                anchors.rightMargin: 4
                anchors.verticalCenter: parent.verticalCenter
                echoMode: TextInput.Password
                color: FinnTheme.dark ? "#FFFFFF" : "#000000"
                selectByMouse: true
                font.family: FinnTheme.fontFamily
                font.pixelSize: root.isTv ? 18 : 14
                font.weight: Font.Normal
                enabled: !ShellCorona.verifyingUnlock
                clip: true
                onAccepted: ShellCorona.attemptUnlock(text)
            }

            FinnIconButton {
                id: submitBtn
                iconName: "arrow-right"
                buttonSize: parent.height - 4
                iconSize: root.isTv ? 20 : 16
                radius: buttonSize / 2
                iconColor: FinnTheme.dark ? "#FFFFFF" : "#000000"
                anchors.right: parent.right
                anchors.rightMargin: 4
                anchors.verticalCenter: parent.verticalCenter
                enabled: !ShellCorona.verifyingUnlock
                onClicked: ShellCorona.attemptUnlock(passInput.text)
            }
        }

        FinnButton {
            id: touchId
            width: Math.max(152, implicitWidth)
            radius: height / 2
            variant: "monochrome"
            opacity: enabled || ShellCorona.scanningTouchId ? 1.0 : 0.42
            visible: ShellCorona.touchIdAvailable
            KeyNavigation.tab: passInput
            KeyNavigation.backtab: passInput
            anchors.horizontalCenter: parent.horizontalCenter
            enabled: !ShellCorona.verifyingUnlock && !ShellCorona.scanningTouchId
            text: ShellCorona.scanningTouchId ? qsTranslate("FinnOS", "Touch the sensor")
                                             : qsTranslate("FinnOS", "Use Touch ID")
            onClicked: {
                passInput.forceActiveFocus()
                ShellCorona.attemptTouchId()
            }
        }

        // Error feedback label (only visible on wrong password). Backed by
        // a translucent pill so the danger text stays readable over bright
        // wallpaper areas instead of washing out.
        Item {
            visible: ShellCorona.unlockError.length > 0
            anchors.horizontalCenter: parent.horizontalCenter
            width: errTxt.implicitWidth + 20
            height: errTxt.implicitHeight + 8

            FinnSquircle {
                anchors.fill: parent
                radius: height / 2
                color: FinnTheme.dark ? FinnTheme.withAlpha("#0B0E14", 0.55)
                                       : FinnTheme.withAlpha("#FFFFFF", 0.78)
                borderWidth: 0
                specularRim: false
                shadow: false
            }

            Text {
                id: errTxt
                anchors.centerIn: parent
                text: ShellCorona.unlockError
                color: FinnTheme.danger
                font.family: FinnTheme.fontFamily
                font.pixelSize: root.isTv ? 16 : 12
                font.weight: Font.Medium
            }
        }

        Item { width: 1; height: ShellCorona.unlockError.length > 0 ? 0 : 4 }

        // Exact Figma Power Options Capsule Pill (84:618: 75x36, true semicircle r=height/2, #FFFFFFA6)
        Item {
            width: root.isTv ? 108 : 75
            height: root.isTv ? 48 : 36
            anchors.horizontalCenter: parent.horizontalCenter

            FinnSquircle {
                anchors.fill: parent
                radius: height / 2
                backdropBlur: !ShellCorona.waylandSession
                color: FinnTheme.lockPill
                borderColor: FinnTheme.hairSoft
                borderWidth: 0.5
            }

            Row {
                anchors.centerIn: parent
                spacing: root.isTv ? 16 : 12

                FinnIconButton {
                    iconName: "restart"
                    buttonSize: root.isTv ? 34 : 24
                    iconSize: root.isTv ? 22 : 20
                    radius: buttonSize / 2
                    iconColor: FinnTheme.dark ? "#FFFFFF" : "#000000"
                    onClicked: ShellCorona.reboot()
                }

                FinnIconButton {
                    iconName: "power"
                    buttonSize: root.isTv ? 34 : 24
                    iconSize: root.isTv ? 22 : 20
                    radius: buttonSize / 2
                    dangerHover: true
                    iconColor: FinnTheme.dark ? "#FFFFFF" : "#000000"
                    onClicked: ShellCorona.powerOff()
                }
            }
        }
    }
}
