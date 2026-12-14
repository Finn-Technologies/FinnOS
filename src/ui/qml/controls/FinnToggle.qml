import QtQuick
import FinnUI 1.0

// Exact Figma Settings - Sound Switch/SM (71:350: 30x18 pill, 14x14 thumb)
// Scales smoothly for Tablet, Mobile, and TV form factors.
Item {
    id: root
    property bool checked: false
    // Controlled switches leave `checked` to the owner and only report the
    // requested value, so a failed command can keep the old state.
    property bool controlled: false
    property int trackWidth: 30
    property int trackHeight: 18

    signal toggled(bool checked)

    implicitWidth: trackWidth
    implicitHeight: trackHeight
    width: trackWidth
    height: trackHeight
    activeFocusOnTab: enabled
    opacity: enabled ? 1.0 : 0.45

    FinnSpring {
        id: knobSpring
        preset: "toggle"
    }
    Component.onCompleted: knobSpring.snap(checked ? 1.0 : 0.0)
    onCheckedChanged: knobSpring.target = checked ? 1.0 : 0.0

    // The track colour follows the knob's spring, so both turn on and off
    // as one motion instead of a knob and a separate fade.
    readonly property color offColor: FinnTheme.withAlpha(FinnTheme.ink, FinnTheme.dark ? 0.22 : 0.18)
    function mixColor(a, b, t) {
        return Qt.rgba(a.r + (b.r - a.r) * t, a.g + (b.g - a.g) * t,
                       a.b + (b.b - a.b) * t, a.a + (b.a - a.a) * t)
    }

    Rectangle {
        anchors.fill: parent
        radius: height / 2
        color: {
            var t = Math.max(0, Math.min(1, knobSpring.value))
            var base = root.mixColor(root.offColor, FinnTheme.accent, t)
            if (ma.containsPress) return Qt.darker(base, 1.1)
            if (ma.containsMouse) return Qt.lighter(base, 1.08)
            return base
        }
    }

    Rectangle {
        readonly property real inset: 2.0
        readonly property real thumbSize: root.height - inset * 2.0
        readonly property real stretch: ma.containsPress ? 2.5 : 0.0
        width: thumbSize + stretch
        height: thumbSize
        radius: thumbSize / 2.0
        y: inset
        x: inset + knobSpring.value * (root.width - width - inset * 2.0)
        color: FinnTheme.knob
        border.color: FinnTheme.hairSoft
        border.width: 0.5
        Behavior on width {
            enabled: !FinnTheme.reducedMotion
            NumberAnimation { duration: FinnTheme.motionPressIn; easing.type: Easing.OutCubic }
        }
    }

    FinnFocusRing {
        shown: root.activeFocus
        radiusValue: root.height / 2
    }

    MouseArea {
        id: ma
        anchors.fill: parent
        enabled: root.enabled
        hoverEnabled: true
        cursorShape: Qt.PointingHandCursor
        onClicked: {
            if (root.controlled) {
                root.toggled(!root.checked)
            } else {
                root.checked = !root.checked
                root.toggled(root.checked)
            }
        }
    }

    Keys.onReturnPressed: if (enabled) {
        if (controlled) toggled(!checked)
        else { checked = !checked; toggled(checked) }
    }
    Keys.onSpacePressed: if (enabled) {
        if (controlled) toggled(!checked)
        else { checked = !checked; toggled(checked) }
    }
}
