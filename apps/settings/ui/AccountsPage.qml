import QtQuick
import FinnUI 1.0

// FinnOS Settings: Users & Accounts page. Profile hero, avatar picker,
// account list, role / enabled / delete controls, the single and bulk add
// forms, the generated-password result table, and the inline password /
// remove forms. Every mutation goes through the finn-accounts helper, so the
// page never draws a control that the helper would refuse.
Column {
    id: accountsPage
    visible: true
    width: parent ? parent.width : implicitWidth
    spacing: 10

    property color groupBg: FinnTheme.dark ? FinnTheme.tile : "#FFFFFF"
    property color groupBorder: FinnTheme.dark ? FinnTheme.withAlpha("#FFFFFF", 0.08) : "#0D000000"

    property bool showAddForm: false
    property string addMode: "single"
    property string passwdTarget: ""
    property string deleteTarget: ""
    property string newAvatarColor: "blue"

    // A role or enabled change waits here for its administrator password.
    property string pendingTarget: ""
    property string pendingAction: "" // "role" | "disable" | "enable"
    property bool pendingRoleIsAdmin: false

    // Which form started the batch whose rows the controller is about to
    // publish; the results table is the only completion signal QML gets.
    property string pendingCreate: ""
    property bool resultsHidden: false
    // Contents of the last batch that finished, so a refresh or a role change
    // re-publishing the same rows is not mistaken for a new batch.
    property string resultSignature: ""

    property var previewRows: []

    readonly property int previewErrorCount: {
        var count = 0
        for (var i = 0; i < previewRows.length; ++i) {
            if (previewRows[i].error && previewRows[i].error.length > 0) ++count
        }
        return count
    }

    readonly property int enabledAdminCount: {
        var count = 0
        var list = SettingsCtrl.systemUsers
        for (var i = 0; list && i < list.length; ++i) {
            if (list[i].isAdmin && list[i].enabled !== false) ++count
        }
        return count
    }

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

    function accountFor(username) {
        var list = SettingsCtrl.systemUsers
        if (list) {
            for (var i = 0; i < list.length; ++i) {
                if (list[i].username === username) return list[i]
            }
        }
        return null
    }

    function isLastAdmin(account) {
        if (!account || !account.isAdmin || account.enabled === false) return false
        return enabledAdminCount <= 1
    }

    // One guard for role, enable/disable and delete, so a row button and an
    // open form cannot disagree about whether the helper would accept the
    // change. The helper refuses the current, primary and custom-sudo
    // accounts and the last enabled administrator; the page hides the same.
    function canChangeAccount(account) {
        if (!account) return false
        return SettingsCtrl.currentUserIsAdmin && SettingsCtrl.accountStatusKnown
                && !SettingsCtrl.userActionBusy
                && !account.isCurrent && !account.isPrimary && !account.customSudo
                && !isLastAdmin(account)
    }

    function passwordChangeAllowed(account) {
        if (!account) return false
        if (!SettingsCtrl.currentUserIsAdmin) return false
        // The helper allows the break-glass account's password only from its
        // own login, so another login must not be offered the form.
        return account.isCurrent || !account.isPrimary
    }

    function openRoleForm(account) {
        if (!canChangeAccount(account)) return
        accountsPage.showAddForm = false
        accountsPage.passwdTarget = ""
        accountsPage.deleteTarget = ""
        accountsPage.pendingTarget = account.username
        accountsPage.pendingRoleIsAdmin = !account.isAdmin
        accountsPage.pendingAction = "role"
    }

    function openEnabledForm(account) {
        if (!canChangeAccount(account)) return
        accountsPage.showAddForm = false
        accountsPage.passwdTarget = ""
        accountsPage.deleteTarget = ""
        accountsPage.pendingTarget = account.username
        accountsPage.pendingAction = account.enabled === false ? "enable" : "disable"
    }

    function closePendingForm() {
        accountsPage.pendingTarget = ""
        accountsPage.pendingAction = ""
        pendingAdminPw.text = ""
    }

    // username + password + outcome names a batch; the same rows republished
    // by a refresh must not count as a new one.
    function accountResultsSignature() {
        var rows = SettingsCtrl.importResults
        var signature = ""
        for (var i = 0; rows && i < rows.length; ++i) {
            signature += rows[i].username + "\t" + rows[i].password + "\t"
                       + rows[i].status + "\t" + (rows[i].ok ? "1" : "0") + "\n"
        }
        return signature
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

    function pendingTitle() {
        var name = displayNameFor(pendingTarget)
        if (pendingAction === "role") {
            return pendingRoleIsAdmin
                    ? qsTranslate("FinnOS", "Make %1 (@%2) an administrator?").arg(name).arg(pendingTarget)
                    : qsTranslate("FinnOS", "Make %1 (@%2) a standard account?").arg(name).arg(pendingTarget)
        }
        if (pendingAction === "disable") {
            return qsTranslate("FinnOS", "Disable %1 (@%2)?").arg(name).arg(pendingTarget)
        }
        return qsTranslate("FinnOS", "Enable %1 (@%2)?").arg(name).arg(pendingTarget)
    }

    Connections {
        target: SettingsCtrl

        // Forms close only when the account list shows the change they asked
        // for; a refused change leaves them open for another try.
        function onSystemUsersChanged() {
            if (accountsPage.pendingTarget.length > 0) {
                var account = accountsPage.accountFor(accountsPage.pendingTarget)
                var applied = false
                if (account === null) {
                    applied = true
                } else if (accountsPage.pendingAction === "role") {
                    applied = account.isAdmin === accountsPage.pendingRoleIsAdmin
                } else if (accountsPage.pendingAction === "disable") {
                    applied = account.enabled === false
                } else if (accountsPage.pendingAction === "enable") {
                    applied = account.enabled === true
                }
                if (applied) accountsPage.closePendingForm()
            }
            if (accountsPage.deleteTarget.length > 0
                    && accountsPage.accountFor(accountsPage.deleteTarget) === null) {
                accountsPage.deleteTarget = ""
            }
            if (accountsPage.passwdTarget.length > 0
                    && accountsPage.accountFor(accountsPage.passwdTarget) === null) {
                accountsPage.passwdTarget = ""
            }
        }

        function onImportResultsChanged() {
            // importResults notifies through usersChanged, and the controller
            // emits that before the helper starts, so a notification while it
            // is busy is the pre-flight, not a result. A completed batch is a
            // different signature after the run has finished.
            if (SettingsCtrl.userActionBusy) return
            var signature = accountsPage.accountResultsSignature()
            if (signature.length === 0 || signature === accountsPage.resultSignature) return
            accountsPage.resultSignature = signature
            accountsPage.resultsHidden = false

            if (accountsPage.pendingCreate.length === 0) return
            var rows = SettingsCtrl.importResults
            var allCreated = rows && rows.length > 0
            for (var i = 0; rows && i < rows.length; ++i) {
                if (!rows[i].ok) {
                    allCreated = false
                    break
                }
            }
            // A failed batch keeps its rows in the table, its form open and
            // its pasted text, so a wrong administrator password costs nothing.
            if (allCreated) {
                if (accountsPage.pendingCreate === "single") {
                    addFullName.text = ""
                    addUsername.text = ""
                    addPassword.text = ""
                    addIsAdmin.checked = false
                    addAdminPw.text = ""
                    accountsPage.newAvatarColor = "blue"
                    accountsPage.showAddForm = false
                } else {
                    manyText.text = ""
                    manyAdminPw.text = ""
                }
            }
            accountsPage.pendingCreate = ""
        }

        // Only the helper's exit 0 for this exact account closes the form; a
        // refused password keeps it open for another try.
        function onPasswordChanged(username) {
            if (username !== accountsPage.passwdTarget) return
            accountsPage.passwdTarget = ""
            pwNewInput.text = ""
            pwAdminInput.text = ""
            pwMustChange.checked = false
        }
    }

    // 0) Account status gate. Without the helper's status listing the page
    // cannot tell a disabled account from an enabled one, so role, disable and
    // delete stay unavailable until an administrator unlocks it.
    FinnSquircle {
        visible: SettingsCtrl.currentUserIsAdmin && !SettingsCtrl.accountStatusKnown
        width: parent.width
        height: statusGateRow.implicitHeight + 20
        radius: 6
        color: groupBg
        borderColor: groupBorder
        borderWidth: 0.5
        specularRim: false

        Row {
            id: statusGateRow
            anchors.left: parent.left
            anchors.leftMargin: 12
            anchors.right: parent.right
            anchors.rightMargin: 8
            anchors.verticalCenter: parent.verticalCenter
            spacing: 8

            Text {
                width: Math.max(120, statusGateRow.width - statusPassword.width - unlockStatusBtn.width - 16)
                anchors.verticalCenter: parent.verticalCenter
                text: qsTranslate("FinnOS", "Account status is hidden. Enter the administrator password to manage roles and disabled accounts.")
                color: FinnTheme.dim
                font.family: FinnTheme.fontFamily
                font.pixelSize: 11
                wrapMode: Text.WordWrap
            }

            TextInput {
                id: statusPassword
                width: 140
                anchors.verticalCenter: parent.verticalCenter
                echoMode: TextInput.Password
                color: FinnTheme.ink
                font.family: FinnTheme.fontFamily
                font.pixelSize: 12
                clip: true
                selectByMouse: true
                Text {
                    anchors.verticalCenter: parent.verticalCenter
                    text: qsTranslate("FinnOS", "Admin password")
                    color: FinnTheme.mute
                    font: parent.font
                    visible: parent.text.length === 0
                }
            }

            FinnButton {
                id: unlockStatusBtn
                anchors.verticalCenter: parent.verticalCenter
                text: qsTranslate("FinnOS", "Unlock")
                implicitHeight: 22
                implicitWidth: 62
                enabled: !SettingsCtrl.userActionBusy
                onClicked: {
                    SettingsCtrl.unlockAccountStatus(statusPassword.text)
                    statusPassword.text = ""
                }
            }
        }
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
                                color: accountsPage.currentAccount.isAdmin || accountsPage.currentAccount.customSudo
                                    ? FinnTheme.withAlpha(FinnTheme.accent, 0.14)
                                    : FinnTheme.surfaceInput
                                anchors.verticalCenter: parent.verticalCenter

                                Text {
                                    id: rolePillTxt
                                    anchors.centerIn: parent
                                    text: accountsPage.currentAccount.customSudo
                                        ? qsTranslate("FinnOS", "Admin (custom rule)")
                                        : (accountsPage.currentAccount.isAdmin
                                            ? qsTranslate("FinnOS", "Admin")
                                            : qsTranslate("FinnOS", "Standard"))
                                    color: accountsPage.currentAccount.isAdmin || accountsPage.currentAccount.customSudo
                                        ? FinnTheme.accent
                                        : FinnTheme.dim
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
                    // The helper only accepts password changes from an
                    // administrator, so a standard account is not offered one.
                    visible: SettingsCtrl.currentUserIsAdmin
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
                        accountsPage.closePendingForm()
                        var target = accountsPage.currentAccount.username
                        accountsPage.passwdTarget = (accountsPage.passwdTarget === target) ? "" : target
                        pwNewInput.text = ""
                        pwAdminInput.text = ""
                        pwMustChange.checked = false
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
                        visible: SettingsCtrl.currentUserIsAdmin
                        text: accountsPage.showAddForm ? qsTranslate("FinnOS", "Close") : qsTranslate("FinnOS", "Add user")
                        variant: accountsPage.showAddForm ? "secondary" : "primary"
                        implicitHeight: 22
                        implicitWidth: 68
                        enabled: !SettingsCtrl.userActionBusy
                        onClicked: {
                            accountsPage.showAddForm = !accountsPage.showAddForm
                            accountsPage.passwdTarget = ""
                            accountsPage.deleteTarget = ""
                            accountsPage.closePendingForm()
                            accountsPage.pendingCreate = ""
                            if (accountsPage.showAddForm) {
                                accountsPage.previewRows = SettingsCtrl.parseAccountRows(manyText.text)
                            }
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
                    id: accountRow
                    width: userListCol.width
                    height: 62

                    readonly property bool isAdminAccount: modelData.isAdmin || modelData.customSudo
                    readonly property string roleLabel: modelData.customSudo
                        ? qsTranslate("FinnOS", "Admin (custom rule)")
                        : (modelData.isAdmin ? qsTranslate("FinnOS", "Admin") : qsTranslate("FinnOS", "Standard"))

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
                        anchors.right: SettingsCtrl.currentUserIsAdmin ? rowActions.left : parent.right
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
                                width: parent.width

                                Text {
                                    text: modelData.displayName
                                    color: FinnTheme.ink
                                    font.family: FinnTheme.fontFamily
                                    font.pixelSize: 13
                                    font.weight: Font.Normal
                                    elide: Text.ElideRight
                                    width: Math.min(implicitWidth, parent.width - youPill.width - 5)
                                    anchors.verticalCenter: parent.verticalCenter
                                }

                                Rectangle {
                                    id: youPill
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

                            Row {
                                spacing: 4

                                Rectangle {
                                    width: roleTxt.implicitWidth + 10
                                    height: 16
                                    radius: 8
                                    color: accountRow.isAdminAccount
                                        ? FinnTheme.withAlpha(FinnTheme.accent, 0.14)
                                        : FinnTheme.surfaceInput
                                    anchors.verticalCenter: parent.verticalCenter

                                    Text {
                                        id: roleTxt
                                        anchors.centerIn: parent
                                        text: accountRow.roleLabel
                                        color: accountRow.isAdminAccount ? FinnTheme.accent : FinnTheme.dim
                                        font.family: FinnTheme.fontFamily
                                        font.pixelSize: 10
                                        font.weight: Font.Normal
                                    }
                                }

                                Rectangle {
                                    visible: modelData.enabled === false
                                    width: disabledTxt.implicitWidth + 10
                                    height: 16
                                    radius: 8
                                    color: FinnTheme.withAlpha(FinnTheme.danger, 0.12)
                                    anchors.verticalCenter: parent.verticalCenter

                                    Text {
                                        id: disabledTxt
                                        anchors.centerIn: parent
                                        text: qsTranslate("FinnOS", "Disabled")
                                        color: FinnTheme.danger
                                        font.family: FinnTheme.fontFamily
                                        font.pixelSize: 10
                                        font.weight: Font.Medium
                                    }
                                }

                                Rectangle {
                                    visible: modelData.activeSession === true
                                    width: sessionTxt.implicitWidth + 10
                                    height: 16
                                    radius: 8
                                    color: FinnTheme.withAlpha(FinnTheme.success, 0.12)
                                    anchors.verticalCenter: parent.verticalCenter

                                    Text {
                                        id: sessionTxt
                                        anchors.centerIn: parent
                                        text: qsTranslate("FinnOS", "Active session")
                                        color: FinnTheme.success
                                        font.family: FinnTheme.fontFamily
                                        font.pixelSize: 10
                                        font.weight: Font.Medium
                                    }
                                }
                            }
                        }
                    }

                    Row {
                        id: rowActions
                        visible: SettingsCtrl.currentUserIsAdmin
                        anchors.right: parent.right
                        anchors.rightMargin: 8
                        anchors.verticalCenter: parent.verticalCenter
                        spacing: 4

                        FinnButton {
                            // A break-glass account's password is resettable only
                            // from its own login, so another login gets no form.
                            visible: accountsPage.passwordChangeAllowed(modelData)
                            text: qsTranslate("FinnOS", "Password")
                            implicitHeight: 22
                            implicitWidth: 66
                            enabled: !SettingsCtrl.userActionBusy
                            onClicked: {
                                accountsPage.showAddForm = false
                                accountsPage.deleteTarget = ""
                                accountsPage.closePendingForm()
                                accountsPage.passwdTarget = (accountsPage.passwdTarget === modelData.username) ? "" : modelData.username
                                pwNewInput.text = ""
                                pwAdminInput.text = ""
                                pwMustChange.checked = false
                            }
                        }

                        FinnButton {
                            text: modelData.isAdmin ? qsTranslate("FinnOS", "Make standard") : qsTranslate("FinnOS", "Make admin")
                            implicitHeight: 22
                            implicitWidth: 96
                            enabled: accountsPage.canChangeAccount(modelData)
                            onClicked: accountsPage.openRoleForm(modelData)
                        }

                        FinnButton {
                            text: modelData.enabled === false ? qsTranslate("FinnOS", "Enable") : qsTranslate("FinnOS", "Disable")
                            implicitHeight: 22
                            implicitWidth: 64
                            enabled: accountsPage.canChangeAccount(modelData)
                            onClicked: accountsPage.openEnabledForm(modelData)
                        }

                        FinnButton {
                            visible: !modelData.isCurrent
                            text: qsTranslate("FinnOS", "Remove")
                            variant: "danger"
                            implicitHeight: 22
                            implicitWidth: 60
                            enabled: accountsPage.canChangeAccount(modelData)
                            onClicked: {
                                accountsPage.showAddForm = false
                                accountsPage.passwdTarget = ""
                                accountsPage.closePendingForm()
                                accountsPage.deleteTarget = (accountsPage.deleteTarget === modelData.username) ? "" : modelData.username
                                delAdminInput.text = ""
                                delRemoveHome.checked = false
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

    // 3) Inline role / enabled confirmation
    FinnSquircle {
        visible: accountsPage.pendingTarget.length > 0
        width: parent.width
        height: pendingCol.implicitHeight
        radius: 6
        color: groupBg
        borderColor: accountsPage.pendingAction === "disable" ? FinnTheme.danger : groupBorder
        borderWidth: 0.5
        specularRim: false

        Column {
            id: pendingCol
            width: parent.width
            spacing: 0

            Item {
                width: parent.width; height: 38
                Text {
                    anchors.left: parent.left
                    anchors.leftMargin: 12
                    anchors.verticalCenter: parent.verticalCenter
                    anchors.right: parent.right
                    anchors.rightMargin: 12
                    text: qsTranslate("FinnOS", "Confirm account change")
                    color: FinnTheme.ink
                    font.family: FinnTheme.fontFamily
                    font.pixelSize: 12
                    font.weight: Font.Medium
                    elide: Text.ElideRight
                }
                FinnDivider { anchors.bottom: parent.bottom; anchors.left: parent.left; anchors.right: parent.right }
            }

            Item {
                width: parent.width; height: 32
                Row {
                    x: 12
                    anchors.verticalCenter: parent.verticalCenter
                    spacing: 5
                    FinnAvatar {
                        width: 20
                        height: 20
                        colorId: accountsPage.avatarColorFor(accountsPage.pendingTarget)
                        anchors.verticalCenter: parent.verticalCenter
                    }
                    Text {
                        anchors.verticalCenter: parent.verticalCenter
                        text: accountsPage.pendingTitle()
                        color: FinnTheme.ink
                        font.family: FinnTheme.fontFamily
                        font.pixelSize: 12
                        font.weight: Font.Normal
                    }
                }
                FinnDivider { anchors.bottom: parent.bottom; anchors.left: parent.left; anchors.right: parent.right }
            }

            Item {
                visible: accountsPage.pendingAction === "disable"
                width: parent.width; height: 28
                Text {
                    anchors.left: parent.left
                    anchors.leftMargin: 12
                    anchors.verticalCenter: parent.verticalCenter
                    anchors.right: parent.right
                    anchors.rightMargin: 12
                    text: qsTranslate("FinnOS", "A disabled account cannot sign in. Its home folder and files are kept.")
                    color: FinnTheme.danger
                    font.family: FinnTheme.fontFamily
                    font.pixelSize: 10
                    elide: Text.ElideRight
                }
                FinnDivider { anchors.bottom: parent.bottom; anchors.left: parent.left; anchors.right: parent.right }
            }

            Item {
                visible: SettingsCtrl.sudoPasswordRequired
                width: parent.width; height: 32
                Text { x: 12; anchors.verticalCenter: parent.verticalCenter; text: qsTranslate("FinnOS", "Admin password"); color: FinnTheme.ink; font.family: FinnTheme.fontFamily; font.pixelSize: 12; font.weight: Font.Normal }
                TextInput {
                    selectByMouse: true
                    id: pendingAdminPw
                    anchors.right: parent.right; anchors.rightMargin: 12
                    anchors.verticalCenter: parent.verticalCenter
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
                    FinnButton {
                        text: qsTranslate("FinnOS", "Cancel")
                        implicitHeight: 22; implicitWidth: 56
                        onClicked: {
                            accountsPage.closePendingForm()
                            pendingAdminPw.text = ""
                        }
                    }
                    FinnButton {
                        text: qsTranslate("FinnOS", "Confirm")
                        variant: "primary"
                        implicitHeight: 22; implicitWidth: 68
                        enabled: !SettingsCtrl.userActionBusy
                        onClicked: {
                            if (accountsPage.pendingAction === "role") {
                                SettingsCtrl.setAccountRole(accountsPage.pendingTarget,
                                                             accountsPage.pendingRoleIsAdmin,
                                                             pendingAdminPw.text)
                            } else {
                                SettingsCtrl.setAccountEnabled(accountsPage.pendingTarget,
                                                               accountsPage.pendingAction === "enable",
                                                               pendingAdminPw.text)
                            }
                            pendingAdminPw.text = ""
                        }
                    }
                }
            }
        }
    }

    // 4) Inline Add User grouped form (with live PFP preview + color picker)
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
                height: 36
                Text { x: 12; anchors.verticalCenter: parent.verticalCenter; text: qsTranslate("FinnOS", "New user"); color: FinnTheme.ink; font.family: FinnTheme.fontFamily; font.pixelSize: 12; font.weight: Font.Medium }

                Row {
                    anchors.right: parent.right; anchors.rightMargin: 8
                    anchors.verticalCenter: parent.verticalCenter
                    spacing: 4
                    FinnButton {
                        text: qsTranslate("FinnOS", "Single")
                        checked: accountsPage.addMode === "single"
                        implicitHeight: 22; implicitWidth: 58
                        onClicked: accountsPage.addMode = "single"
                    }
                    FinnButton {
                        text: qsTranslate("FinnOS", "Many")
                        checked: accountsPage.addMode === "many"
                        implicitHeight: 22; implicitWidth: 58
                        onClicked: {
                            accountsPage.addMode = "many"
                            accountsPage.previewRows = SettingsCtrl.parseAccountRows(manyText.text)
                        }
                    }
                }

                FinnDivider { anchors.bottom: parent.bottom; anchors.left: parent.left; anchors.right: parent.right }
            }

            // ---- Single account ----
            Item {
                visible: accountsPage.addMode === "single"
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
                visible: accountsPage.addMode === "single"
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
                visible: accountsPage.addMode === "single"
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
                visible: accountsPage.addMode === "single"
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
                    Text { anchors.right: parent.right; anchors.verticalCenter: parent.verticalCenter; text: addIsAdmin.checked ? qsTranslate("FinnOS", "Required for administrator") : qsTranslate("FinnOS", "Optional (generated if empty)"); color: FinnTheme.mute; font: parent.font; visible: parent.text.length === 0 }
                }
                FinnDivider { anchors.bottom: parent.bottom; anchors.left: parent.left; anchors.right: parent.right }
            }

            Item {
                visible: accountsPage.addMode === "single"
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
                visible: accountsPage.addMode === "single" && SettingsCtrl.sudoPasswordRequired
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

            // ---- Many accounts ----
            Item {
                visible: accountsPage.addMode === "many"
                width: parent.width
                height: 96

                FinnSquircle {
                    anchors.fill: parent
                    anchors.leftMargin: 12
                    anchors.rightMargin: 12
                    anchors.topMargin: 6
                    anchors.bottomMargin: 6
                    radius: 4
                    color: FinnTheme.surfaceInput
                    borderWidth: 0
                    specularRim: false
                }

                TextEdit {
                    id: manyText
                    anchors.fill: parent
                    anchors.leftMargin: 20
                    anchors.rightMargin: 20
                    anchors.topMargin: 12
                    anchors.bottomMargin: 12
                    wrapMode: TextEdit.Wrap
                    selectByMouse: true
                    persistentSelection: true
                    selectionColor: FinnTheme.withAlpha(FinnTheme.accent, 0.28)
                    selectedTextColor: FinnTheme.ink
                    color: FinnTheme.ink
                    font.family: FinnTheme.monoFontFamily
                    font.pixelSize: 11
                    onTextChanged: accountsPage.previewRows = SettingsCtrl.parseAccountRows(text)
                }

                Text {
                    visible: manyText.text.length === 0
                    anchors.fill: manyText
                    text: qsTranslate("FinnOS", "Full Name, username, admin|standard") + "\n"
                          + qsTranslate("FinnOS", "One account per line; passwords are generated.")
                    color: FinnTheme.mute
                    font: manyText.font
                    wrapMode: Text.WordWrap
                }
            }

            Column {
                id: previewCol
                visible: accountsPage.addMode === "many" && accountsPage.previewRows.length > 0
                width: parent.width

                Repeater {
                    model: accountsPage.previewRows
                    delegate: Item {
                        width: previewCol.width
                        height: 22

                        Row {
                            x: 12
                            width: parent.width - 24
                            anchors.verticalCenter: parent.verticalCenter
                            spacing: 8

                            Text {
                                text: modelData.fullName + " · @" + modelData.username + " · "
                                      + (modelData.isAdmin ? qsTranslate("FinnOS", "Admin") : qsTranslate("FinnOS", "Standard"))
                                color: modelData.error ? FinnTheme.mute : FinnTheme.ink
                                font.family: FinnTheme.fontFamily
                                font.pixelSize: 11
                                elide: Text.ElideRight
                                width: Math.max(80, parent.width - previewError.width - 8)
                            }

                            Text {
                                id: previewError
                                visible: modelData.error && modelData.error.length > 0
                                text: modelData.error || ""
                                color: FinnTheme.danger
                                font.family: FinnTheme.fontFamily
                                font.pixelSize: 10
                                elide: Text.ElideRight
                                width: Math.min(implicitWidth, parent.width * 0.5)
                            }
                        }
                    }
                }
            }

            Item {
                visible: accountsPage.addMode === "many" && accountsPage.previewErrorCount > 0
                width: parent.width
                height: 26
                Text {
                    x: 12
                    anchors.verticalCenter: parent.verticalCenter
                    text: qsTranslate("FinnOS", "%1 row(s) have an error").arg(accountsPage.previewErrorCount)
                    color: FinnTheme.danger
                    font.family: FinnTheme.fontFamily
                    font.pixelSize: 11
                }
            }

            Item {
                visible: accountsPage.addMode === "many" && SettingsCtrl.sudoPasswordRequired
                width: parent.width
                height: 32
                Text { x: 12; anchors.verticalCenter: parent.verticalCenter; text: qsTranslate("FinnOS", "Admin password"); color: FinnTheme.ink; font.family: FinnTheme.fontFamily; font.pixelSize: 12; font.weight: Font.Normal }
                TextInput {
                    selectByMouse: true
                    id: manyAdminPw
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
                        onClicked: {
                            accountsPage.showAddForm = false
                            accountsPage.pendingCreate = ""
                            addAdminPw.text = ""
                            manyAdminPw.text = ""
                        }
                    }
                    FinnButton {
                        text: SettingsCtrl.userActionBusy ? qsTranslate("FinnOS", "Creating...") : qsTranslate("FinnOS", "Create")
                        variant: "primary"
                        implicitHeight: 22; implicitWidth: 68
                        enabled: {
                            if (SettingsCtrl.userActionBusy) return false
                            if (accountsPage.addMode === "single") return true
                            return accountsPage.previewRows.length > 0 && accountsPage.previewErrorCount === 0
                        }
                        onClicked: {
                            if (accountsPage.addMode === "single") {
                                accountsPage.pendingCreate = "single"
                                SettingsCtrl.createAccount(addFullName.text, addUsername.text,
                                                           addPassword.text, addIsAdmin.checked,
                                                           accountsPage.newAvatarColor, addAdminPw.text)
                                addAdminPw.text = ""
                            } else {
                                accountsPage.pendingCreate = "many"
                                SettingsCtrl.createAccounts(manyText.text, manyAdminPw.text)
                                manyAdminPw.text = ""
                            }
                        }
                    }
                }
            }
        }
    }

    // 5) Generated passwords, shown once per batch
    FinnSquircle {
        visible: !accountsPage.resultsHidden && SettingsCtrl.importResults.length > 0
        width: parent.width
        height: resultsCol.implicitHeight
        radius: 6
        color: groupBg
        borderColor: groupBorder
        borderWidth: 0.5
        specularRim: false

        Column {
            id: resultsCol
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
                        text: qsTranslate("FinnOS", "New accounts")
                        color: FinnTheme.ink
                        font.family: FinnTheme.fontFamily
                        font.pixelSize: 12
                        font.weight: Font.Medium
                        anchors.verticalCenter: parent.verticalCenter
                    }

                    Rectangle {
                        width: Math.max(18, resultCountTxt.implicitWidth + 10)
                        height: 16
                        radius: 8
                        color: FinnTheme.surfaceInput
                        anchors.verticalCenter: parent.verticalCenter

                        Text {
                            id: resultCountTxt
                            anchors.centerIn: parent
                            text: SettingsCtrl.importResults.length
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
                        text: qsTranslate("FinnOS", "Copy CSV")
                        implicitHeight: 22
                        implicitWidth: 72
                        onClicked: SettingsCtrl.copyImportResults()
                    }
                    FinnButton {
                        text: qsTranslate("FinnOS", "Save CSV")
                        implicitHeight: 22
                        implicitWidth: 72
                        onClicked: SettingsCtrl.saveImportResults()
                    }
                    FinnButton {
                        text: qsTranslate("FinnOS", "Hide")
                        implicitHeight: 22
                        implicitWidth: 54
                        onClicked: accountsPage.resultsHidden = true
                    }
                }

                FinnDivider { anchors.bottom: parent.bottom; anchors.left: parent.left; anchors.right: parent.right }
            }

            Item {
                width: parent.width
                height: 24

                Row {
                    x: 12
                    spacing: 8
                    anchors.verticalCenter: parent.verticalCenter

                    Text {
                        width: Math.max(80, (resultsCol.width - 24) * 0.28)
                        text: qsTranslate("FinnOS", "Username")
                        color: FinnTheme.mute
                        font.family: FinnTheme.fontFamily
                        font.pixelSize: 10
                        font.weight: Font.Medium
                    }
                    Text {
                        width: Math.max(80, (resultsCol.width - 24) * 0.28)
                        text: qsTranslate("FinnOS", "Password")
                        color: FinnTheme.mute
                        font.family: FinnTheme.fontFamily
                        font.pixelSize: 10
                        font.weight: Font.Medium
                    }
                    Text {
                        text: qsTranslate("FinnOS", "Status")
                        color: FinnTheme.mute
                        font.family: FinnTheme.fontFamily
                        font.pixelSize: 10
                        font.weight: Font.Medium
                    }
                }
            }

            Repeater {
                model: SettingsCtrl.importResults
                delegate: Item {
                    width: resultsCol.width
                    height: 26

                    Row {
                        x: 12
                        width: parent.width - 24
                        anchors.verticalCenter: parent.verticalCenter
                        spacing: 8

                        Text {
                            id: resultUser
                            width: Math.max(80, (resultsCol.width - 24) * 0.28)
                            text: modelData.username
                            color: FinnTheme.ink
                            font.family: FinnTheme.fontFamily
                            font.pixelSize: 11
                            elide: Text.ElideRight
                        }
                        TextEdit {
                            id: resultPassword
                            // The generated password reaches the screen here and
                            // nowhere else: no toast, no log line. A read-only
                            // TextEdit is what lets the administrator select it.
                            width: Math.max(80, (resultsCol.width - 24) * 0.28)
                            height: 16
                            anchors.verticalCenter: parent.verticalCenter
                            text: modelData.password
                            readOnly: true
                            selectByMouse: true
                            wrapMode: TextEdit.NoWrap
                            clip: true
                            color: FinnTheme.ink
                            selectionColor: FinnTheme.withAlpha(FinnTheme.accent, 0.28)
                            selectedTextColor: FinnTheme.ink
                            font.family: FinnTheme.monoFontFamily
                            font.pixelSize: 11
                        }
                        Text {
                            id: resultStatus
                            text: modelData.status
                            color: modelData.ok ? FinnTheme.success : FinnTheme.danger
                            font.family: FinnTheme.fontFamily
                            font.pixelSize: 11
                        }
                        Text {
                            visible: modelData.error && modelData.error.length > 0
                            text: modelData.error || ""
                            color: FinnTheme.danger
                            font.family: FinnTheme.fontFamily
                            font.pixelSize: 10
                            elide: Text.ElideRight
                            width: Math.max(40, parent.width - resultUser.width
                                            - resultPassword.width - resultStatus.width - 24)
                        }
                    }

                    FinnDivider {
                        visible: index < SettingsCtrl.importResults.length - 1
                        anchors.bottom: parent.bottom; anchors.left: parent.left; anchors.right: parent.right
                    }
                }
            }

            Item {
                width: parent.width
                height: 30
                Text {
                    anchors.left: parent.left
                    anchors.leftMargin: 12
                    anchors.verticalCenter: parent.verticalCenter
                    anchors.right: parent.right
                    anchors.rightMargin: 12
                    text: qsTranslate("FinnOS", "The passwords below are shown once. Copy or save them before leaving this page.")
                    color: FinnTheme.mute
                    font.family: FinnTheme.fontFamily
                    font.pixelSize: 10
                    elide: Text.ElideRight
                }
            }
        }
    }

    // 6) Inline Change Password grouped form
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
                width: parent.width; height: 32
                Text { x: 12; anchors.verticalCenter: parent.verticalCenter; text: qsTranslate("FinnOS", "Require change at next login"); color: FinnTheme.ink; font.family: FinnTheme.fontFamily; font.pixelSize: 12; font.weight: Font.Normal }
                FinnToggle {
                    id: pwMustChange
                    anchors.right: parent.right; anchors.rightMargin: 8; anchors.verticalCenter: parent.verticalCenter
                    checked: false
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
                    FinnButton {
                        text: qsTranslate("FinnOS", "Cancel")
                        implicitHeight: 22; implicitWidth: 56
                        onClicked: {
                            accountsPage.passwdTarget = ""
                            pwNewInput.text = ""
                            pwAdminInput.text = ""
                            pwMustChange.checked = false
                        }
                    }
                    FinnButton {
                        text: qsTranslate("FinnOS", "Save"); variant: "primary"; implicitHeight: 22; implicitWidth: 56
                        enabled: !SettingsCtrl.userActionBusy
                        onClicked: {
                            // The form stays open: the controller's toast is the
                            // error channel, and a failure must not lose the form.
                            SettingsCtrl.changeAccountPassword(accountsPage.passwdTarget,
                                                                pwNewInput.text, pwAdminInput.text,
                                                                pwMustChange.checked)
                            pwAdminInput.text = ""
                        }
                    }
                }
            }
        }
    }

    // 7) Inline Remove User confirmation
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
                        text: qsTranslate("FinnOS", "Remove %1 (@%2)?").arg(accountsPage.displayNameFor(accountsPage.deleteTarget)).arg(accountsPage.deleteTarget)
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
                width: parent.width; height: 28
                Text {
                    x: 12
                    anchors.verticalCenter: parent.verticalCenter
                    anchors.right: parent.right
                    anchors.rightMargin: 12
                    text: qsTranslate("FinnOS", "The account cannot sign in afterwards. Its home folder is kept unless you also delete it.")
                    color: FinnTheme.dim
                    font.family: FinnTheme.fontFamily
                    font.pixelSize: 10
                    elide: Text.ElideRight
                }
                FinnDivider { anchors.bottom: parent.bottom; anchors.left: parent.left; anchors.right: parent.right }
            }

            Item {
                width: parent.width; height: 32
                Text { x: 12; anchors.verticalCenter: parent.verticalCenter; text: qsTranslate("FinnOS", "Also delete the home folder"); color: FinnTheme.ink; font.family: FinnTheme.fontFamily; font.pixelSize: 12; font.weight: Font.Normal }
                FinnToggle {
                    id: delRemoveHome
                    anchors.right: parent.right; anchors.rightMargin: 8; anchors.verticalCenter: parent.verticalCenter
                    checked: false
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
                    FinnButton {
                        text: qsTranslate("FinnOS", "Cancel")
                        implicitHeight: 22; implicitWidth: 56
                        onClicked: {
                            accountsPage.deleteTarget = ""
                            delAdminInput.text = ""
                            delRemoveHome.checked = false
                        }
                    }
                    FinnButton {
                        text: qsTranslate("FinnOS", "Remove"); variant: "danger"; implicitHeight: 22; implicitWidth: 64
                        enabled: accountsPage.canChangeAccount(accountsPage.accountFor(accountsPage.deleteTarget))
                        onClicked: {
                            SettingsCtrl.deleteAccount(accountsPage.deleteTarget, delAdminInput.text,
                                                       delRemoveHome.checked)
                            delAdminInput.text = ""
                        }
                    }
                }
            }
        }
    }
}
