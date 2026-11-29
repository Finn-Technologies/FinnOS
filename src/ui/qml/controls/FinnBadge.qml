import QtQuick

Rectangle {
    id: root
    property string text: ""
    property string tone: "neutral" // neutral | accent | success | warning | danger

    implicitWidth: lbl.implicitWidth + 14
    implicitHeight: 20
    radius: FinnTheme.radiusSm

    color: {
        if (tone === "accent") return FinnTheme.withAlpha(FinnTheme.accent, 0.14)
        if (tone === "success") return FinnTheme.withAlpha(FinnTheme.success, 0.14)
        if (tone === "warning") return FinnTheme.withAlpha(FinnTheme.warning, 0.14)
        if (tone === "danger") return FinnTheme.withAlpha(FinnTheme.danger, 0.14)
        return FinnTheme.surfaceInput
    }
    border.color: {
        if (tone === "accent") return FinnTheme.withAlpha(FinnTheme.accent, 0.28)
        if (tone === "success") return FinnTheme.withAlpha(FinnTheme.success, 0.28)
        if (tone === "warning") return FinnTheme.withAlpha(FinnTheme.warning, 0.28)
        if (tone === "danger") return FinnTheme.withAlpha(FinnTheme.danger, 0.28)
        return FinnTheme.dark ? FinnTheme.withAlpha("#FFFFFF", 0.08) : "#0D000000"
    }
    border.width: 0.5

    Text {
        id: lbl
        anchors.centerIn: parent
        text: root.text
        font.family: FinnTheme.fontFamily
        font.pixelSize: 11
        font.weight: Font.Normal
        color: {
            if (root.tone === "accent") return FinnTheme.on
            if (root.tone === "success") return FinnTheme.success
            if (root.tone === "warning") return FinnTheme.warning
            if (root.tone === "danger") return FinnTheme.danger
            return FinnTheme.dim
        }
    }
}
