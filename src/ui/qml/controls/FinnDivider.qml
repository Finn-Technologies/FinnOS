import QtQuick

Rectangle {
    property bool vertical: false
    implicitWidth: vertical ? 0.5 : 100
    implicitHeight: vertical ? 100 : 0.5
    color: FinnTheme.dark ? FinnTheme.withAlpha("#FFFFFF", 0.08) : "#0D000000"
}
