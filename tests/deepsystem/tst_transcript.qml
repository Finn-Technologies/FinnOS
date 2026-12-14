import QtQuick
import QtTest
import "../../apps/deepsystem/ui" as UI

Item {
    width: 480
    height: 280

    UI.ChatTranscript {
        id: chat
        property bool busy: false
        messages: []
        spacing: 12
        topMargin: 8
        bottomMargin: 12
        maximumFlickVelocity: 120
        messageDelegate: Item {
            height: parent.entry.size || 0
        }
        activity: Item {
            height: chat.busy ? 32 : 0
        }
    }

    TestCase {
        name: "ChatTranscript"
        when: windowShown

        function cleanup() {
            chat.busy = false
            chat.messages = []
            tryCompare(chat, "count", 0)
            tryCompare(chat, "following", true)
        }

        function checkLatest(expectedHeight) {
            tryCompare(chat.headerItem, "height", expectedHeight)
            tryVerify(function() {
                const row = chat.headerItem
                return row.mapToItem(chat, 0, row.height).y === chat.height - chat.bottomMargin
            })
        }

        function test_followUp() {
            chat.messages = [{size: 38}]
            chat.busy = true
            checkLatest(38 + chat.spacing + 32)
            chat.busy = false
            chat.messages = [{size: 38}, {size: 24}]
            checkLatest(chat.spacing + 24)
            tryVerify(() => chat.itemAtIndex(0) !== null)
            compare(chat.itemAtIndex(0).mapToItem(chat, 0, 0).y, chat.topMargin)
            chat.messages = [{size: 38}, {size: 2000}]
            checkLatest(chat.spacing + 2000)
            chat.messages = chat.messages.concat([{size: 38}, {size: 24}, {size: 38}, {size: 44}])
            checkLatest(chat.spacing + 44)
            tryVerify(() => chat.itemAtIndex(1) !== null)
            compare(chat.itemAtIndex(0).height, 38)
            compare(chat.itemAtIndex(1).height, 24)
        }

        function test_readWhileStreaming() {
            chat.messages = [{size: 38}, {size: 900}]
            checkLatest(chat.spacing + 900)
            mouseDrag(chat, 80, 40, 0, 150, Qt.LeftButton, Qt.NoModifier, 30)
            tryCompare(chat, "moving", false)
            verify(!chat.following)
            const top = chat.headerItem.mapToItem(chat, 0, 0).y
            chat.messages = [{size: 38}, {size: 2000}]
            tryCompare(chat.headerItem, "height", chat.spacing + 2000)
            verify(waitForPolish(chat))
            compare(chat.headerItem.mapToItem(chat, 0, 0).y, top)
            chat.showLatest()
            checkLatest(chat.spacing + 2000)
            verify(chat.following)
        }
    }
}
