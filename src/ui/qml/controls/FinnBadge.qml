import QtQuick

Rectangle {
    id: root
    property string text: ""
    property string tone: "neutral" // neutral | accent | success | warning | danger

    implicitWidth: Math.ceil(lbl.implicitWidth) + 18
    implicitHeight: 22
    radius: height / 2

    color: {
        if (tone === "accent") return FinnTheme.withAlpha(FinnTheme.accent, FinnTheme.dark ? 0.22 : 0.11)
        if (tone === "success") return FinnTheme.withAlpha(FinnTheme.success, FinnTheme.dark ? 0.20 : 0.11)
        if (tone === "warning") return FinnTheme.withAlpha(FinnTheme.warning, FinnTheme.dark ? 0.20 : 0.12)
        if (tone === "danger") return FinnTheme.withAlpha(FinnTheme.danger, FinnTheme.dark ? 0.20 : 0.11)
        return FinnTheme.surfaceInput
    }
    border.color: tone === "neutral" ? FinnTheme.hairSoft : "transparent"
    border.width: tone === "neutral" ? 0.5 : 0

    Text {
        id: lbl
        anchors.centerIn: parent
        width: Math.min(implicitWidth, Math.max(0, root.width - 12))
        horizontalAlignment: Text.AlignHCenter
        text: root.text
        textFormat: Text.PlainText
        maximumLineCount: 1
        elide: Text.ElideRight
        font.family: FinnTheme.fontFamily
        font.pixelSize: 11
        font.weight: Font.Medium
        color: {
            if (root.tone === "accent") return FinnTheme.on
            if (root.tone === "success") return FinnTheme.success
            if (root.tone === "warning") return FinnTheme.warning
            if (root.tone === "danger") return FinnTheme.danger
            return FinnTheme.dim
        }
    }
}
