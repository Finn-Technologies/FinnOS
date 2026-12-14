import QtQuick
import FinnUI 1.0

Item {
    id: root
    property string text: ""
    property string iconName: ""
    property string variant: "secondary" // primary | secondary | ghost | danger | monochrome
    property bool checked: false
    property bool tvMode: false
    property real radius: FinnTheme.radiusSm

    signal clicked()

    readonly property real horizontalPadding: tvMode ? 28 : 22
    implicitHeight: tvMode ? 44 : 28
    implicitWidth: Math.max(tvMode ? 96 : 52, Math.ceil(row.naturalWidth) + horizontalPadding)
    activeFocusOnTab: enabled
    opacity: enabled ? 1.0 : 0.42

    FinnSpring {
        id: pressSpring
        preset: "snappy"
    }
    Component.onCompleted: pressSpring.snap(1.0)
    scale: pressSpring.value

    readonly property color bgColor: {
        if (variant === "monochrome")
            return FinnTheme.withAlpha(FinnTheme.dark ? "white" : "black", ma.containsPress ? 0.68 : ma.containsMouse ? 0.85 : 1)
        if (!enabled) return FinnTheme.surfaceCanvas
        if (variant === "primary") {
            if (ma.containsPress) return Qt.darker(FinnTheme.accent, 1.12)
            if (ma.containsMouse || activeFocus) return Qt.lighter(FinnTheme.accent, 1.06)
            return FinnTheme.accent
        }
        if (variant === "danger") {
            if (ma.containsPress) return Qt.darker(FinnTheme.danger, 1.12)
            if (ma.containsMouse || activeFocus) return FinnTheme.dangerHover
            return FinnTheme.danger
        }
        if (checked) {
            const base = FinnTheme.withAlpha(FinnTheme.accent, FinnTheme.dark ? 0.24 : 0.13)
            if (ma.containsPress) return FinnTheme.withAlpha(FinnTheme.accent, FinnTheme.dark ? 0.32 : 0.19)
            return base
        }
        if (variant === "ghost") {
            if (ma.containsPress) return FinnTheme.surfacePressed
            if (ma.containsMouse || activeFocus) return FinnTheme.surfaceHover
            return "transparent"
        }
        if (FinnTheme.dark) {
            if (ma.containsPress) return FinnTheme.withAlpha("#FFFFFF", 0.16)
            if (ma.containsMouse || activeFocus) return FinnTheme.withAlpha("#FFFFFF", 0.12)
            return FinnTheme.withAlpha("#FFFFFF", 0.08)
        }
        if (ma.containsPress) return FinnTheme.surfacePressed
        if (ma.containsMouse || activeFocus) return FinnTheme.surfaceInput
        return FinnTheme.tile
    }

    readonly property color fgColor: {
        if (variant === "monochrome") return FinnTheme.dark ? "black" : "white"
        if (!enabled) return FinnTheme.mute
        if (variant === "primary" || variant === "danger") return FinnTheme.fill
        if (checked) return FinnTheme.on
        return FinnTheme.ink
    }

    FinnSquircle {
        anchors.fill: parent
        color: root.bgColor
        Behavior on color {
            enabled: root.enabled && !FinnTheme.reducedMotion && !ma.containsPress
            ColorAnimation { duration: FinnTheme.motionHoverIn; easing.type: Easing.OutCubic }
        }
        borderColor: {
            if (root.checked) return FinnTheme.withAlpha(FinnTheme.accent, FinnTheme.dark ? 0.45 : 0.30)
            if (root.variant === "ghost") return "transparent"
            return FinnTheme.dark ? FinnTheme.withAlpha("#FFFFFF", 0.10) : FinnTheme.hair
        }
        borderWidth: root.variant === "monochrome" || root.variant === "primary" || root.variant === "danger" || root.variant === "ghost" ? 0 : 0.5
        specularRim: root.enabled && (root.variant === "primary" || root.variant === "secondary")
        radius: root.radius
    }

    FinnFocusRing {
        shown: root.activeFocus
        radiusValue: root.radius
        ringWidth: root.tvMode ? 3 : 2
    }

    Row {
        id: row
        readonly property real naturalWidth: (btnIcon.visible ? btnIcon.width : 0)
            + (btnIcon.visible && btnLabel.visible ? spacing : 0)
            + (btnLabel.visible ? btnLabel.implicitWidth : 0)
        anchors.centerIn: parent
        spacing: root.tvMode ? 8 : 6
        width: Math.min(naturalWidth, Math.max(0, root.width - 12))

        FinnIcon {
            id: btnIcon
            visible: root.iconName.length > 0
            name: root.iconName
            tint: root.fgColor
            size: root.tvMode ? 20 : 14
            anchors.verticalCenter: parent.verticalCenter
        }

        Text {
            id: btnLabel
            visible: root.text.length > 0
            width: Math.max(0, Math.min(implicitWidth, row.width - (btnIcon.visible ? btnIcon.width + row.spacing : 0)))
            text: root.text
            textFormat: Text.PlainText
            color: root.fgColor
            font.family: FinnTheme.fontFamily
            font.pixelSize: root.tvMode ? 18 : 13
            font.weight: Font.Medium
            maximumLineCount: 1
            elide: Text.ElideRight
            anchors.verticalCenter: parent.verticalCenter
        }
    }

    MouseArea {
        id: ma
        anchors.fill: parent
        enabled: root.enabled
        hoverEnabled: true
        cursorShape: Qt.PointingHandCursor
        onPressed: { pressSpring.preset = "snappy"; pressSpring.target = 0.98 }
        onReleased: { pressSpring.preset = "snappy"; pressSpring.target = 1.0 }
        onCanceled: { pressSpring.preset = "snappy"; pressSpring.target = 1.0 }
        onClicked: root.clicked()
    }

    Keys.onReturnPressed: if (enabled) clicked()
    Keys.onSpacePressed: if (enabled) clicked()
}
