import QtQuick
import FinnUI 1.0

// Exact Figma Settings App / Window Options (20:106: 88x28, r=6, 0.5px hair_soft)
Item {
    id: root
    property bool maximized: false

    signal maximizeRequested()
    signal minimizeRequested()
    signal closeRequested()

    implicitWidth: 88
    implicitHeight: 28
    width: 88
    height: 28

    // Exact Figma Settings Window Options (71:109: 88x28 at x=456, y=6, r=6, fill #FFFFFF, stroke #0000000D)
    FinnSquircle {
        anchors.fill: parent
        radius: FinnTheme.radiusSm
        color: FinnTheme.tile
        borderColor: FinnTheme.hairSoft
        borderWidth: 0.5
        specularRim: false
    }

    Row {
        anchors.centerIn: parent
        spacing: 8

        FinnIconButton {
            iconName: root.maximized ? "collapse" : "expand"
            buttonSize: 20
            iconSize: 14
            radius: FinnTheme.radiusXs
            activeFocusOnTab: false
            onClicked: root.maximizeRequested()
        }

        FinnIconButton {
            iconName: "minimise"
            buttonSize: 20
            iconSize: 14
            radius: FinnTheme.radiusXs
            activeFocusOnTab: false
            onClicked: root.minimizeRequested()
        }

        FinnIconButton {
            iconName: "x"
            buttonSize: 20
            iconSize: 13
            radius: FinnTheme.radiusXs
            dangerHover: true
            activeFocusOnTab: false
            onClicked: root.closeRequested()
        }
    }
}
