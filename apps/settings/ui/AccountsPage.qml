import QtQuick
import FinnUI 1.0

// FinnOS Settings: Users & Accounts page. Profile hero, avatar picker,
// account list and the inline add / password / remove forms.
Column {
    id: accountsPage
    visible: true
    width: parent ? parent.width : implicitWidth
    spacing: 10

    property color groupBg: FinnTheme.dark ? FinnTheme.tile : "#FFFFFF"
    property color groupBorder: FinnTheme.dark ? FinnTheme.withAlpha("#FFFFFF", 0.08) : "#0D000000"

    property bool showAddForm: false
    property string passwdTarget: ""
    property string deleteTarget: ""
    property string newAvatarColor: "blue"

    readonly property var currentAccount: {
        var list = SettingsCtrl.systemUsers
        if (list && list.length > 0) {
            for (var i = 0; i < list.length; ++i) {
                if (list[i].isCurrent) return list[i]
            }
            return list[0]
        }
        return {
            username: SettingsCtrl.currentUser,
            displayName: SettingsCtrl.currentUser,
            homeDir: "",
            isCurrent: true,
            isAdmin: false,
            avatarColor: FinnTheme.avatarColor
        }
    }

    function avatarColorFor(username) {
        var list = SettingsCtrl.systemUsers
        if (list) {
            for (var i = 0; i < list.length; ++i) {
                if (list[i].username === username) {
                    return list[i].isCurrent ? FinnTheme.avatarColor : (list[i].avatarColor || "blue")
                }
            }
        }
        return FinnTheme.avatarColor
    }

    function displayNameFor(username) {
        var list = SettingsCtrl.systemUsers
        if (list) {
            for (var i = 0; i < list.length; ++i) {
                if (list[i].username === username) return list[i].displayName
            }
        }
        return username
    }

    // 1) Current User Profile Hero + Live PFP Swatch Picker
    FinnSquircle {
        width: parent.width
        height: profileHeroCol.implicitHeight
        radius: 6
        color: groupBg
        borderColor: groupBorder
        borderWidth: 0.5
        specularRim: false

        Column {
            id: profileHeroCol
            width: parent.width
            spacing: 0

            // Profile header
            Item {
                width: parent.width
                height: 84

                Row {
                    anchors.left: parent.left
                    anchors.leftMargin: 14
                    anchors.right: heroPwBtn.left
                    anchors.rightMargin: 12
                    anchors.verticalCenter: parent.verticalCenter
                    spacing: 14

                    FinnAvatar {
                        width: 56
                        height: 56
                        colorId: FinnTheme.avatarColor
                        anchors.verticalCenter: parent.verticalCenter
                    }

                    Column {
                        anchors.verticalCenter: parent.verticalCenter
                        spacing: 3
                        width: Math.max(40, parent.width - 70)

                        Row {
                            spacing: 6
                            width: parent.width

                            Text {
                                text: accountsPage.currentAccount.displayName
                                color: FinnTheme.ink
                                font.family: FinnTheme.fontFamily
                                font.pixelSize: 16
                                font.weight: Font.Medium
                                elide: Text.ElideRight
                                width: Math.min(implicitWidth, parent.width - rolePill.width - 6)
                                anchors.verticalCenter: parent.verticalCenter
                            }

                            Rectangle {
                                id: rolePill
                                width: rolePillTxt.implicitWidth + 12
                                height: 18
                                radius: 9
                                color: accountsPage.currentAccount.isAdmin
                                    ? FinnTheme.withAlpha(FinnTheme.accent, 0.14)
                                    : FinnTheme.surfaceInput
                                anchors.verticalCenter: parent.verticalCenter

                                Text {
                                    id: rolePillTxt
                                    anchors.centerIn: parent
                                    text: accountsPage.currentAccount.isAdmin ? qsTranslate("FinnOS", "Admin") : qsTranslate("FinnOS", "Standard")
                                    color: accountsPage.currentAccount.isAdmin ? FinnTheme.accent : FinnTheme.dim
                                    font.family: FinnTheme.fontFamily
                                    font.pixelSize: 10
                                    font.weight: Font.Medium
                                }
                            }
                        }

                        Text {
                            text: "@" + accountsPage.currentAccount.username +
                                  (accountsPage.currentAccount.homeDir && accountsPage.currentAccount.homeDir.length > 0
                                      ? " · " + accountsPage.currentAccount.homeDir
                                      : "")
                            color: FinnTheme.mute
                            font.family: FinnTheme.fontFamily
                            font.pixelSize: 11
                            font.weight: Font.Normal
                            elide: Text.ElideRight
                            width: parent.width
                        }
                    }
                }

                FinnButton {
                    id: heroPwBtn
                    anchors.right: parent.right
                    anchors.rightMargin: 12
                    anchors.verticalCenter: parent.verticalCenter
                    text: qsTranslate("FinnOS", "Change password")
                    implicitHeight: 26
                    implicitWidth: 112
                    enabled: !SettingsCtrl.userActionBusy
                    onClicked: {
                        accountsPage.showAddForm = false
                        accountsPage.deleteTarget = ""
                        var target = accountsPage.currentAccount.username
                        accountsPage.passwdTarget = (accountsPage.passwdTarget === target) ? "" : target
                        pwNewInput.text = ""
                        pwAdminInput.text = ""
                    }
                }

                FinnDivider {
                    anchors.bottom: parent.bottom
                    anchors.left: parent.left
                    anchors.right: parent.right
                }
            }

            // Live Profile Picture color variant picker
            Item {
                width: parent.width
                height: 44

                Column {
                    anchors.left: parent.left
                    anchors.leftMargin: 12
                    anchors.verticalCenter: parent.verticalCenter
                    spacing: 1

                    Text {
                        text: qsTranslate("FinnOS", "Profile picture")
                        color: FinnTheme.ink
                        font.family: FinnTheme.fontFamily
                        font.pixelSize: 12
                        font.weight: Font.Normal
                    }

                    Text {
                        text: qsTranslate("FinnOS", "Shown on lock screen, Home menu, and sidebar")
                        color: FinnTheme.mute
                        font.family: FinnTheme.fontFamily
                        font.pixelSize: 10
                        font.weight: Font.Normal
                    }
                }

                Row {
                    anchors.right: parent.right
                    anchors.rightMargin: 10
                    anchors.verticalCenter: parent.verticalCenter
                    spacing: 4

                    Repeater {
                        model: FinnTheme.avatarPresets
                        delegate: Item {
                            width: 26
                            height: 26
                            readonly property bool selected: FinnTheme.avatarColor === modelData.id

                            Rectangle {
                                anchors.fill: parent
                                radius: width / 2
                                color: "transparent"
                                border.width: parent.selected ? 1.5 : (swMa.containsMouse ? 1.0 : 0)
                                border.color: parent.selected ? FinnTheme.ink : FinnTheme.hair
                            }

                            Rectangle {
                                anchors.centerIn: parent
                                width: parent.selected ? 18 : 20
                                height: width
                                radius: width / 2
                                gradient: Gradient {
                                    GradientStop { position: 0.0; color: modelData.topColor }
                                    GradientStop { position: 1.0; color: modelData.bottomColor }
                                }
                            }

                            MouseArea {
                                id: swMa
                                anchors.fill: parent
                                hoverEnabled: true
                                cursorShape: Qt.PointingHandCursor
                                onClicked: {
                                    FinnTheme.setAvatarColor(modelData.id)
                                    SettingsCtrl.refreshUsers()
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    // 2) All Accounts grouped list
    FinnSquircle {
        width: parent.width
        height: userListCol.implicitHeight
        radius: 6
        color: groupBg
        borderColor: groupBorder
        borderWidth: 0.5
        specularRim: false

        Column {
            id: userListCol
            width: parent.width
            spacing: 0

            Item {
                width: parent.width
                height: 36

                Row {
                    x: 12
                    anchors.verticalCenter: parent.verticalCenter
                    spacing: 6

                    Text {
                        text: qsTranslate("FinnOS", "All accounts")
                        color: FinnTheme.ink
                        font.family: FinnTheme.fontFamily
                        font.pixelSize: 12
                        font.weight: Font.Medium
                        anchors.verticalCenter: parent.verticalCenter
                    }

                    Rectangle {
                        width: Math.max(18, countTxt.implicitWidth + 10)
                        height: 16
                        radius: 8
                        color: FinnTheme.surfaceInput
                        anchors.verticalCenter: parent.verticalCenter

                        Text {
                            id: countTxt
                            anchors.centerIn: parent
                            text: SettingsCtrl.systemUsers.length
                            color: FinnTheme.mute
                            font.family: FinnTheme.fontFamily
                            font.pixelSize: 10
                            font.weight: Font.Medium
                        }
                    }
                }

                Row {
                    anchors.right: parent.right
                    anchors.rightMargin: 8
                    anchors.verticalCenter: parent.verticalCenter
                    spacing: 4

                    FinnButton {
                        text: accountsPage.showAddForm ? qsTranslate("FinnOS", "Close") : qsTranslate("FinnOS", "Add user")
                        variant: accountsPage.showAddForm ? "secondary" : "primary"
                        implicitHeight: 22
                        implicitWidth: 68
                        enabled: !SettingsCtrl.userActionBusy
                        onClicked: {
                            accountsPage.showAddForm = !accountsPage.showAddForm
                            accountsPage.passwdTarget = ""
                            accountsPage.deleteTarget = ""
                        }
                    }
                    FinnButton {
                        text: qsTranslate("FinnOS", "Refresh")
                        implicitHeight: 22
                        implicitWidth: 60
                        enabled: !SettingsCtrl.userActionBusy
                        onClicked: SettingsCtrl.refreshUsers()
                    }
                }

                FinnDivider {
                    visible: SettingsCtrl.systemUsers.length > 0
                    anchors.bottom: parent.bottom; anchors.left: parent.left; anchors.right: parent.right
                }
            }

            Repeater {
                model: SettingsCtrl.systemUsers
                delegate: Item {
                    width: userListCol.width
                    height: 52

                    FinnSquircle {
                        readonly property bool isLastUser: index === SettingsCtrl.systemUsers.length - 1
                        visible: rowMa.containsMouse
                        anchors.fill: parent
                        anchors.leftMargin: 0.5
                        anchors.rightMargin: 0.5
                        anchors.bottomMargin: isLastUser ? 0.5 : 0
                        radius: 0
                        bottomLeftRadius: isLastUser ? 5.5 : 0
                        bottomRightRadius: isLastUser ? 5.5 : 0
                        borderWidth: 0
                        specularRim: false
                        color: FinnTheme.surfaceHover
                    }

                    MouseArea {
                        id: rowMa
                        anchors.fill: parent
                        hoverEnabled: true
                        acceptedButtons: Qt.NoButton
                    }

                    Row {
                        anchors.left: parent.left
                        anchors.leftMargin: 12
                        anchors.right: rowActions.left
                        anchors.rightMargin: 10
                        anchors.verticalCenter: parent.verticalCenter
                        spacing: 10

                        FinnAvatar {
                            width: 34
                            height: 34
                            colorId: modelData.isCurrent ? FinnTheme.avatarColor : (modelData.avatarColor || "blue")
                            anchors.verticalCenter: parent.verticalCenter
                        }

                        Column {
                            anchors.verticalCenter: parent.verticalCenter
                            spacing: 2
                            width: Math.max(40, parent.width - 44)

                            Row {
                                spacing: 5

                                Text {
                                    text: modelData.displayName
                                    color: FinnTheme.ink
                                    font.family: FinnTheme.fontFamily
                                    font.pixelSize: 13
                                    font.weight: Font.Normal
                                    anchors.verticalCenter: parent.verticalCenter
                                }

                                Rectangle {
                                    visible: modelData.isCurrent
                                    width: youTxt.implicitWidth + 10
                                    height: 16
                                    radius: 8
                                    color: FinnTheme.withAlpha(FinnTheme.accent, 0.14)
                                    anchors.verticalCenter: parent.verticalCenter

                                    Text {
                                        id: youTxt
                                        anchors.centerIn: parent
                                        text: qsTranslate("FinnOS", "You")
                                        color: FinnTheme.accent
                                        font.family: FinnTheme.fontFamily
                                        font.pixelSize: 10
                                        font.weight: Font.Medium
                                    }
                                }

                                Rectangle {
                                    width: acctRoleTxt.implicitWidth + 10
                                    height: 16
                                    radius: 8
                                    color: FinnTheme.surfaceInput
                                    anchors.verticalCenter: parent.verticalCenter

                                    Text {
                                        id: acctRoleTxt
                                        anchors.centerIn: parent
                                        text: modelData.isAdmin ? qsTranslate("FinnOS", "Admin") : qsTranslate("FinnOS", "Standard")
                                        color: FinnTheme.dim
                                        font.family: FinnTheme.fontFamily
                                        font.pixelSize: 10
                                        font.weight: Font.Normal
                                    }
                                }
                            }

                            Text {
                                text: "@" + modelData.username +
                                      (modelData.homeDir && modelData.homeDir.length > 0 ? " · " + modelData.homeDir : "")
                                color: FinnTheme.mute
                                font.family: FinnTheme.fontFamily
                                font.pixelSize: 11
                                font.weight: Font.Normal
                                elide: Text.ElideRight
                                width: parent.width
                            }
                        }
                    }

                    Row {
                        id: rowActions
                        anchors.right: parent.right
                        anchors.rightMargin: 8
                        anchors.verticalCenter: parent.verticalCenter
                        spacing: 4

                        FinnButton {
                            text: qsTranslate("FinnOS", "Password")
                            implicitHeight: 22
                            implicitWidth: 66
                            enabled: !SettingsCtrl.userActionBusy
                            onClicked: {
                                accountsPage.showAddForm = false
                                accountsPage.deleteTarget = ""
                                accountsPage.passwdTarget = (accountsPage.passwdTarget === modelData.username) ? "" : modelData.username
                                pwNewInput.text = ""
                                pwAdminInput.text = ""
                            }
                        }

                        FinnButton {
                            visible: !modelData.isCurrent
                            text: qsTranslate("FinnOS", "Remove")
                            variant: "danger"
                            implicitHeight: 22
                            implicitWidth: 60
                            enabled: !SettingsCtrl.userActionBusy
                            onClicked: {
                                accountsPage.showAddForm = false
                                accountsPage.passwdTarget = ""
                                accountsPage.deleteTarget = (accountsPage.deleteTarget === modelData.username) ? "" : modelData.username
                                delAdminInput.text = ""
                            }
                        }
                    }

                    FinnDivider {
                        visible: index < SettingsCtrl.systemUsers.length - 1
                        anchors.bottom: parent.bottom; anchors.left: parent.left; anchors.right: parent.right
                    }
                }
            }
        }
    }

    // 3) Inline Add User grouped form (with live PFP preview + color picker)
    FinnSquircle {
        visible: accountsPage.showAddForm
        width: parent.width
        height: addFormCol.implicitHeight
        radius: 6
        color: groupBg
        borderColor: groupBorder
        borderWidth: 0.5
        specularRim: false

        Column {
            id: addFormCol
            width: parent.width
            spacing: 0

            Item {
                width: parent.width
                height: 32
                Text { x: 12; anchors.verticalCenter: parent.verticalCenter; text: qsTranslate("FinnOS", "New user"); color: FinnTheme.ink; font.family: FinnTheme.fontFamily; font.pixelSize: 12; font.weight: Font.Medium }
                FinnDivider { anchors.bottom: parent.bottom; anchors.left: parent.left; anchors.right: parent.right }
            }

            // Avatar preview + color picker for new user
            Item {
                width: parent.width
                height: 54

                Row {
                    x: 12
                    anchors.verticalCenter: parent.verticalCenter
                    spacing: 10

                    FinnAvatar {
                        width: 36
                        height: 36
                        colorId: accountsPage.newAvatarColor
                        anchors.verticalCenter: parent.verticalCenter
                    }

                    Text {
                        text: qsTranslate("FinnOS", "Profile picture")
                        color: FinnTheme.ink
                        font.family: FinnTheme.fontFamily
                        font.pixelSize: 12
                        font.weight: Font.Normal
                        anchors.verticalCenter: parent.verticalCenter
                    }
                }

                Row {
                    anchors.right: parent.right
                    anchors.rightMargin: 10
                    anchors.verticalCenter: parent.verticalCenter
                    spacing: 4

                    Repeater {
                        model: FinnTheme.avatarPresets
                        delegate: Item {
                            width: 22
                            height: 22
                            readonly property bool selected: accountsPage.newAvatarColor === modelData.id

                            Rectangle {
                                anchors.fill: parent
                                radius: width / 2
                                color: "transparent"
                                border.width: parent.selected ? 1.5 : (newSwMa.containsMouse ? 1.0 : 0)
                                border.color: parent.selected ? FinnTheme.ink : FinnTheme.hair
                            }

                            Rectangle {
                                anchors.centerIn: parent
                                width: parent.selected ? 14 : 16
                                height: width
                                radius: width / 2
                                gradient: Gradient {
                                    GradientStop { position: 0.0; color: modelData.topColor }
                                    GradientStop { position: 1.0; color: modelData.bottomColor }
                                }
                            }

                            MouseArea {
                                id: newSwMa
                                anchors.fill: parent
                                hoverEnabled: true
                                cursorShape: Qt.PointingHandCursor
                                onClicked: accountsPage.newAvatarColor = modelData.id
                            }
                        }
                    }
                }

                FinnDivider { anchors.bottom: parent.bottom; anchors.left: parent.left; anchors.right: parent.right }
            }

            Item {
                width: parent.width
                height: 32
                Text { x: 12; anchors.verticalCenter: parent.verticalCenter; text: qsTranslate("FinnOS", "Full name"); color: FinnTheme.ink; font.family: FinnTheme.fontFamily; font.pixelSize: 12; font.weight: Font.Normal }
                TextInput {
                    selectByMouse: true
                    id: addFullName
                    anchors.right: parent.right; anchors.rightMargin: 12
                    anchors.verticalCenter: parent.verticalCenter
                    width: Math.min(260, parent.width * 0.55)
                    horizontalAlignment: TextInput.AlignRight
                    color: FinnTheme.ink; font.family: FinnTheme.fontFamily; font.pixelSize: 12; clip: true
                    Text { anchors.right: parent.right; anchors.verticalCenter: parent.verticalCenter; text: qsTranslate("FinnOS", "e.g. Alex Rivera"); color: FinnTheme.mute; font: parent.font; visible: parent.text.length === 0 }
                }
                FinnDivider { anchors.bottom: parent.bottom; anchors.left: parent.left; anchors.right: parent.right }
            }

            Item {
                width: parent.width
                height: 32
                Text { x: 12; anchors.verticalCenter: parent.verticalCenter; text: qsTranslate("FinnOS", "Username"); color: FinnTheme.ink; font.family: FinnTheme.fontFamily; font.pixelSize: 12; font.weight: Font.Normal }
                TextInput {
                    selectByMouse: true
                    id: addUsername
                    anchors.right: parent.right; anchors.rightMargin: 12
                    anchors.verticalCenter: parent.verticalCenter
                    width: Math.min(260, parent.width * 0.55)
                    horizontalAlignment: TextInput.AlignRight
                    color: FinnTheme.ink; font.family: FinnTheme.fontFamily; font.pixelSize: 12; clip: true
                    Text { anchors.right: parent.right; anchors.verticalCenter: parent.verticalCenter; text: qsTranslate("FinnOS", "lowercase, no spaces"); color: FinnTheme.mute; font: parent.font; visible: parent.text.length === 0 }
                }
                FinnDivider { anchors.bottom: parent.bottom; anchors.left: parent.left; anchors.right: parent.right }
            }

            Item {
                width: parent.width
                height: 32
                Text { x: 12; anchors.verticalCenter: parent.verticalCenter; text: qsTranslate("FinnOS", "Password"); color: FinnTheme.ink; font.family: FinnTheme.fontFamily; font.pixelSize: 12; font.weight: Font.Normal }
                TextInput {
                    selectByMouse: true
                    id: addPassword
                    anchors.right: parent.right; anchors.rightMargin: 12
                    anchors.verticalCenter: parent.verticalCenter
                    width: Math.min(260, parent.width * 0.55)
                    horizontalAlignment: TextInput.AlignRight
                    echoMode: TextInput.Password
                    color: FinnTheme.ink; font.family: FinnTheme.fontFamily; font.pixelSize: 12; clip: true
                    Text { anchors.right: parent.right; anchors.verticalCenter: parent.verticalCenter; text: addIsAdmin.checked ? qsTranslate("FinnOS", "Required for administrator") : qsTranslate("FinnOS", "Optional (no password)"); color: FinnTheme.mute; font: parent.font; visible: parent.text.length === 0 }
                }
                FinnDivider { anchors.bottom: parent.bottom; anchors.left: parent.left; anchors.right: parent.right }
            }

            Item {
                width: parent.width
                height: 32
                Text { x: 12; anchors.verticalCenter: parent.verticalCenter; text: qsTranslate("FinnOS", "Administrator"); color: FinnTheme.ink; font.family: FinnTheme.fontFamily; font.pixelSize: 12; font.weight: Font.Normal }
                FinnToggle {
                    id: addIsAdmin
                    anchors.right: parent.right; anchors.rightMargin: 8; anchors.verticalCenter: parent.verticalCenter
                    checked: false
                }
                FinnDivider { anchors.bottom: parent.bottom; anchors.left: parent.left; anchors.right: parent.right }
            }

            Item {
                visible: SettingsCtrl.sudoPasswordRequired
                width: parent.width
                height: 32
                Text { x: 12; anchors.verticalCenter: parent.verticalCenter; text: qsTranslate("FinnOS", "Admin password"); color: FinnTheme.ink; font.family: FinnTheme.fontFamily; font.pixelSize: 12; font.weight: Font.Normal }
                TextInput {
                    selectByMouse: true
                    id: addAdminPw
                    anchors.right: parent.right; anchors.rightMargin: 12
                    anchors.verticalCenter: parent.verticalCenter
                    width: Math.min(260, parent.width * 0.55)
                    horizontalAlignment: TextInput.AlignRight
                    echoMode: TextInput.Password
                    color: FinnTheme.ink; font.family: FinnTheme.fontFamily; font.pixelSize: 12; clip: true
                    Text { anchors.right: parent.right; anchors.verticalCenter: parent.verticalCenter; text: qsTranslate("FinnOS", "Required to authorize"); color: FinnTheme.mute; font: parent.font; visible: parent.text.length === 0 }
                }
                FinnDivider { anchors.bottom: parent.bottom; anchors.left: parent.left; anchors.right: parent.right }
            }

            Item {
                width: parent.width
                height: 36
                Row {
                    anchors.right: parent.right; anchors.rightMargin: 8; anchors.verticalCenter: parent.verticalCenter
                    spacing: 4
                    FinnButton {
                        text: qsTranslate("FinnOS", "Cancel")
                        implicitHeight: 22; implicitWidth: 56
                        onClicked: accountsPage.showAddForm = false
                    }
                    FinnButton {
                        text: SettingsCtrl.userActionBusy ? qsTranslate("FinnOS", "Creating...") : qsTranslate("FinnOS", "Create")
                        variant: "primary"
                        implicitHeight: 22; implicitWidth: 68
                        enabled: !SettingsCtrl.userActionBusy
                        onClicked: {
                            if (addIsAdmin.checked && addPassword.text.length === 0) {
                                SettingsCtrl.createUser(addFullName.text, addUsername.text, addPassword.text, addIsAdmin.checked, addAdminPw.text, accountsPage.newAvatarColor)
                                return
                            }
                            SettingsCtrl.createUser(addFullName.text, addUsername.text, addPassword.text, addIsAdmin.checked, addAdminPw.text, accountsPage.newAvatarColor)
                            addFullName.text = ""; addUsername.text = ""; addPassword.text = ""; addAdminPw.text = ""
                            accountsPage.newAvatarColor = "blue"
                            accountsPage.showAddForm = false
                        }
                    }
                }
            }
        }
    }

    // 4) Inline Change Password grouped form
    FinnSquircle {
        visible: accountsPage.passwdTarget.length > 0
        width: parent.width
        height: pwFormCol.implicitHeight
        radius: 6
        color: groupBg
        borderColor: groupBorder
        borderWidth: 0.5
        specularRim: false

        Column {
            id: pwFormCol
            width: parent.width
            spacing: 0

            Item {
                width: parent.width; height: 38
                Row {
                    x: 12
                    anchors.verticalCenter: parent.verticalCenter
                    spacing: 8
                    FinnAvatar {
                        width: 22
                        height: 22
                        colorId: accountsPage.avatarColorFor(accountsPage.passwdTarget)
                        anchors.verticalCenter: parent.verticalCenter
                    }
                    Text {
                        text: qsTranslate("FinnOS", "Change password for ") + accountsPage.displayNameFor(accountsPage.passwdTarget) + " (@" + accountsPage.passwdTarget + ")"
                        color: FinnTheme.ink
                        font.family: FinnTheme.fontFamily
                        font.pixelSize: 12
                        font.weight: Font.Medium
                        anchors.verticalCenter: parent.verticalCenter
                    }
                }
                FinnDivider { anchors.bottom: parent.bottom; anchors.left: parent.left; anchors.right: parent.right }
            }

            Item {
                width: parent.width; height: 32
                Text { x: 12; anchors.verticalCenter: parent.verticalCenter; text: qsTranslate("FinnOS", "New password"); color: FinnTheme.ink; font.family: FinnTheme.fontFamily; font.pixelSize: 12; font.weight: Font.Normal }
                TextInput {
                    selectByMouse: true
                    id: pwNewInput
                    anchors.right: parent.right; anchors.rightMargin: 12; anchors.verticalCenter: parent.verticalCenter
                    width: Math.min(260, parent.width * 0.55); horizontalAlignment: TextInput.AlignRight
                    echoMode: TextInput.Password; color: FinnTheme.ink; font.family: FinnTheme.fontFamily; font.pixelSize: 12; clip: true
                    Text { anchors.right: parent.right; anchors.verticalCenter: parent.verticalCenter; text: qsTranslate("FinnOS", "Enter new password"); color: FinnTheme.mute; font: parent.font; visible: parent.text.length === 0 }
                }
                FinnDivider { anchors.bottom: parent.bottom; anchors.left: parent.left; anchors.right: parent.right }
            }

            Item {
                visible: SettingsCtrl.sudoPasswordRequired
                width: parent.width; height: 32
                Text { x: 12; anchors.verticalCenter: parent.verticalCenter; text: qsTranslate("FinnOS", "Admin password"); color: FinnTheme.ink; font.family: FinnTheme.fontFamily; font.pixelSize: 12; font.weight: Font.Normal }
                TextInput {
                    selectByMouse: true
                    id: pwAdminInput
                    anchors.right: parent.right; anchors.rightMargin: 12; anchors.verticalCenter: parent.verticalCenter
                    width: Math.min(260, parent.width * 0.55); horizontalAlignment: TextInput.AlignRight
                    echoMode: TextInput.Password; color: FinnTheme.ink; font.family: FinnTheme.fontFamily; font.pixelSize: 12; clip: true
                    Text { anchors.right: parent.right; anchors.verticalCenter: parent.verticalCenter; text: qsTranslate("FinnOS", "Required to authorize"); color: FinnTheme.mute; font: parent.font; visible: parent.text.length === 0 }
                }
                FinnDivider { anchors.bottom: parent.bottom; anchors.left: parent.left; anchors.right: parent.right }
            }

            Item {
                width: parent.width; height: 36
                Row {
                    anchors.right: parent.right; anchors.rightMargin: 8; anchors.verticalCenter: parent.verticalCenter
                    spacing: 4
                    FinnButton { text: qsTranslate("FinnOS", "Cancel"); implicitHeight: 22; implicitWidth: 56; onClicked: accountsPage.passwdTarget = "" }
                    FinnButton {
                        text: qsTranslate("FinnOS", "Save"); variant: "primary"; implicitHeight: 22; implicitWidth: 56
                        enabled: !SettingsCtrl.userActionBusy
                        onClicked: {
                            SettingsCtrl.changeUserPassword(accountsPage.passwdTarget, pwNewInput.text, pwAdminInput.text)
                            accountsPage.passwdTarget = ""
                        }
                    }
                }
            }
        }
    }

    // 5) Inline Remove User confirmation
    FinnSquircle {
        visible: accountsPage.deleteTarget.length > 0
        width: parent.width
        height: delFormCol.implicitHeight
        radius: 6
        color: groupBg
        borderColor: FinnTheme.danger
        borderWidth: 0.5
        specularRim: false

        Column {
            id: delFormCol
            width: parent.width
            spacing: 0

            Item {
                width: parent.width; height: 38
                Row {
                    x: 12
                    anchors.verticalCenter: parent.verticalCenter
                    spacing: 8
                    FinnAvatar {
                        width: 22
                        height: 22
                        colorId: accountsPage.avatarColorFor(accountsPage.deleteTarget)
                        anchors.verticalCenter: parent.verticalCenter
                    }
                    Text {
                        text: qsTranslate("FinnOS", "Remove ") + accountsPage.displayNameFor(accountsPage.deleteTarget) + " (@" + accountsPage.deleteTarget + ") and home directory?"
                        color: FinnTheme.danger
                        font.family: FinnTheme.fontFamily
                        font.pixelSize: 12
                        font.weight: Font.Medium
                        anchors.verticalCenter: parent.verticalCenter
                    }
                }
                FinnDivider { anchors.bottom: parent.bottom; anchors.left: parent.left; anchors.right: parent.right }
            }

            Item {
                visible: SettingsCtrl.sudoPasswordRequired
                width: parent.width; height: 32
                Text { x: 12; anchors.verticalCenter: parent.verticalCenter; text: qsTranslate("FinnOS", "Admin password"); color: FinnTheme.ink; font.family: FinnTheme.fontFamily; font.pixelSize: 12; font.weight: Font.Normal }
                TextInput {
                    selectByMouse: true
                    id: delAdminInput
                    anchors.right: parent.right; anchors.rightMargin: 12; anchors.verticalCenter: parent.verticalCenter
                    width: Math.min(260, parent.width * 0.55); horizontalAlignment: TextInput.AlignRight
                    echoMode: TextInput.Password; color: FinnTheme.ink; font.family: FinnTheme.fontFamily; font.pixelSize: 12; clip: true
                    Text { anchors.right: parent.right; anchors.verticalCenter: parent.verticalCenter; text: qsTranslate("FinnOS", "Required to authorize"); color: FinnTheme.mute; font: parent.font; visible: parent.text.length === 0 }
                }
                FinnDivider { anchors.bottom: parent.bottom; anchors.left: parent.left; anchors.right: parent.right }
            }

            Item {
                width: parent.width; height: 36
                Row {
                    anchors.right: parent.right; anchors.rightMargin: 8; anchors.verticalCenter: parent.verticalCenter
                    spacing: 4
                    FinnButton { text: qsTranslate("FinnOS", "Cancel"); implicitHeight: 22; implicitWidth: 56; onClicked: accountsPage.deleteTarget = "" }
                    FinnButton {
                        text: qsTranslate("FinnOS", "Remove"); variant: "danger"; implicitHeight: 22; implicitWidth: 64
                        enabled: !SettingsCtrl.userActionBusy
                        onClicked: {
                            SettingsCtrl.deleteUser(accountsPage.deleteTarget, delAdminInput.text)
                            accountsPage.deleteTarget = ""
                        }
                    }
                }
            }
        }
    }
}
