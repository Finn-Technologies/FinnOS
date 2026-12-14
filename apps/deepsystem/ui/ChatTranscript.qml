pragma ComponentBehavior: Bound
import QtQuick

ListView {
    id: view
    required property var messages
    required property Component messageDelegate
    property Component activity
    property bool following: true

    // Keep the streaming row outside the recycled history. It can grow down
    // without moving the text above it or changing the reader's position.
    verticalLayoutDirection: ListView.BottomToTop
    model: Math.max(0, messages.length - 1)
    width: parent.width
    height: Math.min(parent.height, contentHeight + topMargin + bottomMargin)
    clip: true
    boundsBehavior: Flickable.DragOverBounds

    delegate: Loader {
        required property int index
        readonly property var entry: view.messages[view.messages.length - 2 - index] || ({})
        width: view.width
        sourceComponent: view.messageDelegate
    }

    header: Column {
        width: view.width
        topPadding: view.count ? view.spacing : 0
        spacing: view.spacing
        onHeightChanged: Qt.callLater(view.scrollIfFollowing)

        Loader {
            readonly property var entry: view.messages[view.messages.length - 1] || ({})
            width: view.width
            active: view.messages.length > 0
            sourceComponent: view.messageDelegate
        }
        Loader {
            width: view.width
            sourceComponent: view.activity
        }
    }

    function scrollIfFollowing() {
        // The header has an exact edge even when ListView is estimating the
        // combined height of older messages that have scrolled out of view.
        if (following && !moving && headerItem)
            contentY = headerItem.y + headerItem.height + bottomMargin - height
    }

    function showLatest() {
        cancelFlick()
        following = true
        Qt.callLater(scrollIfFollowing)
    }

    onMessagesChanged: if (!messages.length) following = true
    onCountChanged: Qt.callLater(scrollIfFollowing)
    onHeightChanged: Qt.callLater(scrollIfFollowing)
    onMovementStarted: following = false
    onMovementEnded: following = atYEnd
}
