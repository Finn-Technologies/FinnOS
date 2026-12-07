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
    readonly property real targetLockScale: Math.min(
        FinnTheme.scale,
        Math.max(0.5, (height - 64) / 720.0),
        Math.max(0.5, (width - 32) / 520.0))
    property real lockScale: targetLockScale
    Behavior on lockScale {
        enabled: !FinnTheme.reducedMotion
        NumberAnimation { duration: 240; easing.type: Easing.OutQuint }
    }

    visible: opacity > 0.01
    opacity: locked ? 1.0 : 0.0

    onLockedChanged: {
        if (locked) {
            passInput.text = ""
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
            if (!passInput.activeFocus) passInput.forceActiveFocus()
        }
    }

    Behavior on opacity {
        enabled: !FinnTheme.reducedMotion
        NumberAnimation {
            duration: root.locked ? FinnTheme.motionSurfaceOpen : FinnTheme.motionSurfaceClose
            easing.type: root.locked ? Easing.OutCubic : Easing.InCubic
        }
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

            // Subtle user switcher pills when multiple interactive accounts exist
            Row {
                visible: ShellCorona.userAccounts && ShellCorona.userAccounts.length > 1
                anchors.horizontalCenter: parent.horizontalCenter
                spacing: 6

                Repeater {
                    model: ShellCorona.userAccounts
                    delegate: Rectangle {
                        readonly property bool active: modelData.username === ShellCorona.currentUser
                        width: pillTxt.implicitWidth + 20
                        height: 24
                        radius: 12
                        color: active
                            ? FinnTheme.accent
                            : (userPillMa.containsMouse
                                ? (FinnTheme.dark ? FinnTheme.withAlpha("#363D4D", 0.85) : "#D9FFFFFF")
                                : (FinnTheme.dark ? FinnTheme.withAlpha("#262B36", 0.65) : "#99FFFFFF"))
                        border.width: active ? 0 : 0.5
                        border.color: FinnTheme.dark ? FinnTheme.withAlpha("#FFFFFF", 0.14) : "#18000000"

                        Text {
                            id: pillTxt
                            anchors.centerIn: parent
                            text: modelData.displayName
                            color: active ? "#FFFFFF" : (FinnTheme.dark ? "#F2F4F8" : "#000000")
                            font.family: FinnTheme.fontFamily
                            font.pixelSize: 12
                            font.weight: active ? Font.Medium : Font.Normal
                        }

                        MouseArea {
                            id: userPillMa
                            anchors.fill: parent
                            hoverEnabled: true
                            cursorShape: Qt.PointingHandCursor
                            onClicked: {
                                ShellCorona.selectUser(modelData.username)
                                passInput.text = ""
                                passInput.forceActiveFocus()
                            }
                        }
                    }
                }
            }
        }

        // Exact Figma Frosted Capsule Password Pill (84:593: 174x30, true semicircle r=height/2, #FFFFFFA6)
        Item {
            width: root.isTv ? 300 : (root.isMobile ? 240 : 174)
            height: root.isTv ? 46 : (root.isMobile ? 42 : 30)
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
