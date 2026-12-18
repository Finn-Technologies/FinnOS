import QtQuick
import FinnUI 1.0

Item {
    id: root
    property real radius: FinnTheme.radiusLg
    property color fillColor: FinnTheme.dark ? "#8C111622" : "#8CFFFFFF"
    property color borderColor: FinnTheme.dark ? FinnTheme.withAlpha("#FFFFFF", 0.16) : "#1C000000"
    property real borderWidth: 0.75
    property bool specularRim: true
    property bool shadow: false
    property int shadowAlpha: 0
    property bool outerShadow: false
    property int outerShadowAlpha: FinnTheme.dark ? 62 : 34
    property bool backdropBlur: false
    default property alias contentData: contentLayer.data

    FinnSquircle {
        visible: root.outerShadow
        anchors.fill: parent
        anchors.margins: -14
        z: -1
        color: "transparent"
        borderWidth: 0
        radius: root.radius
        specularRim: false
        shadow: true
        shadowPadding: 14
        shadowAlpha: root.outerShadowAlpha
    }

    FinnSquircle {
        anchors.fill: parent
        color: root.fillColor
        borderColor: root.borderColor
        Behavior on color {
            enabled: !FinnTheme.reducedMotion
            ColorAnimation { duration: FinnTheme.motionTheme; easing.type: Easing.InOutCubic }
        }
        Behavior on borderColor {
            enabled: !FinnTheme.reducedMotion
            ColorAnimation { duration: FinnTheme.motionTheme; easing.type: Easing.InOutCubic }
        }
        borderWidth: root.borderWidth
        radius: root.radius
        specularRim: root.specularRim
        shadow: root.shadow
        shadowAlpha: root.shadowAlpha
        backdropBlur: root.backdropBlur
    }

    Item {
        id: contentLayer
        anchors.fill: parent
        anchors.margins: root.shadow ? 6 : 0
    }
}
