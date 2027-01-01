import QtQuick
import FinnUI 1.0

// Keep the panel, its registered glass and its pointer target on one timeline.
QtObject {
    id: motion
    required property bool shown
    property int travel: 12
    property real compression: 0.035
    property real progress: shown ? 1 : 0
    readonly property real fraction: FinnTheme.reducedMotion ? (shown ? 1 : 0) : progress
    readonly property real fade: Math.min(1, fraction * 1.2)
    readonly property real offset: travel * (1 - fraction)
    readonly property real zoom: 1 - compression * (1 - fraction)

    Behavior on progress {
        enabled: !FinnTheme.reducedMotion
        NumberAnimation {
            duration: motion.shown ? 235 : 145
            easing.type: motion.shown ? Easing.OutQuart : Easing.InOutCubic
        }
    }
}
