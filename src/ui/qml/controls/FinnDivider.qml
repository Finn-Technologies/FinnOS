import QtQuick

Rectangle {
    property bool vertical: false
    implicitWidth: vertical ? 0.5 : 100
    implicitHeight: vertical ? 100 : 0.5
    color: FinnTheme.hairSoft
}
