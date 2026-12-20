import QtQuick
import QtQuick.Layouts
import FinnUI 1.0

// Agent Profile settings: live identity preview, name, avatar presets/custom
// value, and system personality instructions.
Flickable {
    id: root
    property var hostWindow: null
    property string draftName: ""
    property string draftPersonality: ""
    property string draftAvatar: ""
    property bool isMobile: false
    property bool isTv: false

    signal nameEdited(string value)
    signal personalityEdited(string value)
    signal avatarEdited(string value)
    signal saveRequested()

    readonly property real pageMaxWidth: isTv ? 880 : 680
    readonly property int pageInset: isTv ? 24 : (isMobile ? 8 : 16)

    contentWidth: width
    contentHeight: contentCol.implicitHeight + pageInset * 2
    clip: true
    boundsBehavior: Flickable.DragOverBounds

    Column {
        id: contentCol
        width: Math.min(root.width - root.pageInset * 2, root.pageMaxWidth)
        anchors.horizontalCenter: parent.horizontalCenter
        y: root.pageInset
        spacing: root.isTv ? 22 : 16

        AvatarBadge {
            anchors.horizontalCenter: parent.horizontalCenter
            size: 72
            avatar: root.draftAvatar
        }

        // ---- Identity Section ----
        SectionCard {
            tvMode: root.isTv
            innerPadding: root.isTv ? 18 : 14

            Column {
                width: parent.width
                spacing: root.isTv ? 16 : 12

                // Name field
                Column {
                    width: parent.width
                    spacing: 5

                    Text {
                        text: "Name"
                        color: FinnTheme.ink
                        font.family: FinnTheme.fontFamily
                        font.pixelSize: root.isTv ? 16 : 12
                        font.weight: Font.Medium
                    }

                    FormField {
                        width: parent.width
                        text: root.draftName
                        placeholder: "FinnIntelligence"
                        tvMode: root.isTv
                        hostWindow: root.hostWindow
                        onEdited: (val) => root.nameEdited(val)
                        onSubmitted: root.saveRequested()
                    }
                }

                FinnDivider { width: parent.width }

                // Avatar presets
                Column {
                    width: parent.width
                    spacing: 8

                    Text {
                        text: "Avatar"
                        color: FinnTheme.ink
                        font.family: FinnTheme.fontFamily
                        font.pixelSize: root.isTv ? 16 : 12
                        font.weight: Font.Medium
                    }

                    // Symbol / mark choices
                    Flow {
                        width: parent.width
                        spacing: 8

                        readonly property var glyphChoices: [
                            { value: "DS", label: "Monogram" },
                            { value: "", label: "FinnIntelligence" }
                        ]

                        Repeater {
                            model: parent.glyphChoices
                            delegate: FinnSquircle {
                                width: root.isTv ? 48 : 36
                                height: width
                                radius: width / 2
                                color: "transparent"
                                borderColor: root.draftAvatar === modelData.value ? FinnTheme.accent : "transparent"
                                borderWidth: root.draftAvatar === modelData.value ? 2 : 0
                                specularRim: false

                                AvatarBadge {
                                    anchors.centerIn: parent
                                    avatar: modelData.value
                                    size: parent.width - 8
                                }

                                MouseArea {
                                    anchors.fill: parent
                                    cursorShape: Qt.PointingHandCursor
                                    onClicked: root.avatarEdited(modelData.value)
                                }
                            }
                        }

                        // FinnOS gradient avatar color presets
                        Repeater {
                            model: ["blue", "mint", "amber", "coral", "slate"]
                            delegate: FinnSquircle {
                                width: root.isTv ? 48 : 36
                                height: width
                                radius: width / 2
                                color: "transparent"
                                borderColor: root.draftAvatar.trim().toLowerCase() === modelData ? FinnTheme.accent : "transparent"
                                borderWidth: root.draftAvatar.trim().toLowerCase() === modelData ? 2 : 0
                                specularRim: false

                                FinnAvatar {
                                    anchors.centerIn: parent
                                    width: parent.width - 8
                                    height: width
                                    colorId: modelData
                                }

                                MouseArea {
                                    anchors.fill: parent
                                    cursorShape: Qt.PointingHandCursor
                                    onClicked: root.avatarEdited(modelData)
                                }
                            }
                        }
                    }

                    // Custom avatar value field (emoji, short text, preset ID, or image path)
                    Column {
                        width: parent.width
                        spacing: 4

                        FormField {
                            width: parent.width
                            text: root.draftAvatar
                            placeholder: "Emoji, initials, or image path"
                            tvMode: root.isTv
                            hostWindow: root.hostWindow
                            onEdited: (val) => root.avatarEdited(val)
                            onSubmitted: root.saveRequested()
                        }

                    }
                }
            }
        }

        // ---- Personality Section ----
        SectionCard {
            title: "Instructions"
            tvMode: root.isTv
            innerPadding: root.isTv ? 18 : 14

            Column {
                width: parent.width
                spacing: root.isTv ? 14 : 10

                FormField {
                    width: parent.width
                    multiline: true
                    minHeight: root.isTv ? 136 : 98
                    maxHeight: root.isTv ? 240 : 180
                    text: root.draftPersonality
                    placeholder: "Thoughtful, practical and concise."
                    tvMode: root.isTv
                    hostWindow: root.hostWindow
                    onEdited: (val) => root.personalityEdited(val)
                }

            }
        }
    }
}
