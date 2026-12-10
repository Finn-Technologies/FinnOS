import QtQuick
import FinnUI 1.0

// FinnOS Settings: Users page.
//
// Scan-first at the Settings window's width: one header whose primary action
// adds an account, a slim banner while the account status is hidden, the
// current account's identity card, and a list whose trailing button opens a
// context menu. At most one inline panel is open at a time, so the page never
// stacks five forms in one narrow column.
//
// Every mutation goes through the finn-accounts helper, so the page never
// draws a control that the helper would refuse. The row menu, the manage
// panel and the helper share the same guards (current, primary, custom-sudo,
// last enabled administrator, unknown status), and the page only hides what
// the helper would reject.
Column {
    id: accountsPage
    visible: true
    width: parent ? parent.width : implicitWidth
    spacing: 12

    // The page fills a full-width Flickable, so it owns its horizontal inset.
    readonly property int inset: 16
    readonly property int contentWidth: Math.max(0, width - 2 * inset)

    // Cards are one surface and one hairline, straight from the design tokens:
    // a settings page must not invent its own fill or border colour.
    readonly property color groupBg: FinnTheme.tile
    readonly property color groupBorder: FinnTheme.hair

    // ---- page state ---------------------------------------------------
    property bool showAddForm: false
    property string addMode: "single"
    property string passwdTarget: ""
    property string deleteTarget: ""
    property string newAvatarColor: "blue"

    // The status banner reveals its password field only while it is needed.
    property bool unlockOpen: false
    property string accountFilter: ""

    // Logging out asks once, inline, because it ends every running app.
    property bool logoutOpen: false

    // The context menu acts on the row it was opened from.
    property string menuTarget: ""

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

    readonly property int accountCount: {
        var list = SettingsCtrl.systemUsers
        return list ? list.length : 0
    }

    // Only a second account makes a list; a lone current account gets the
    // empty state instead of a one-row table.
    readonly property bool hasOtherAccounts: accountCount > 1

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

    // A search field is only worth its row once the list is long enough to
    // scan rather than read.
    readonly property bool showAccountSearch: accountCount > 5

    readonly property var visibleAccounts: {
        var list = SettingsCtrl.systemUsers || []
        var query = accountsPage.accountFilter.trim().toLowerCase()
        if (query.length === 0) return list
        var out = []
        for (var i = 0; i < list.length; ++i) {
            var account = list[i]
            var name = account.displayName ? account.displayName.toLowerCase() : ""
            var user = account.username ? account.username.toLowerCase() : ""
            if (name.indexOf(query) >= 0 || user.indexOf(query) >= 0) out.push(account)
        }
        return out
    }

    // Exactly one manage panel is open; the three targets cannot coexist
    // because every opener clears the others first.
    readonly property bool manageOpen: manageTarget.length > 0
    readonly property string manageAction: passwdTarget.length > 0
        ? "password"
        : (deleteTarget.length > 0 ? "delete" : pendingAction)
    readonly property string manageTarget: passwdTarget.length > 0
        ? passwdTarget
        : (deleteTarget.length > 0 ? deleteTarget : pendingTarget)
    readonly property bool manageDestructive: manageAction === "delete" || manageAction === "disable"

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

    // One guard for role, enable/disable and delete, so a row action and an
    // open panel cannot disagree about whether the helper would accept the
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

    function roleLabelFor(account) {
        if (!account) return ""
        if (account.customSudo) return qsTranslate("FinnOS", "Admin (custom rule)")
        return account.isAdmin ? qsTranslate("FinnOS", "Admin") : qsTranslate("FinnOS", "Standard")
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

    function manageTitle() {
        if (manageAction === "password") {
            return qsTranslate("FinnOS", "Change password for %1").arg(displayNameFor(passwdTarget))
        }
        if (manageAction === "delete") {
            return qsTranslate("FinnOS", "Remove %1 (@%2)?")
                    .arg(displayNameFor(deleteTarget)).arg(deleteTarget)
        }
        return pendingTitle()
    }

    // The confirming button repeats the action's own label, so the panel
    // never asks the reader to translate "OK" back into a verb.
    function manageConfirmLabel() {
        if (manageAction === "password") return qsTranslate("FinnOS", "Save password")
        if (manageAction === "delete") return qsTranslate("FinnOS", "Remove")
        if (manageAction === "disable") return qsTranslate("FinnOS", "Disable")
        if (manageAction === "enable") return qsTranslate("FinnOS", "Enable")
        return pendingRoleIsAdmin ? qsTranslate("FinnOS", "Make admin")
                                  : qsTranslate("FinnOS", "Make standard")
    }

    // Every panel confirms through the same guard its menu entry used, so a
    // role change that became unsafe while the panel was open (the target
    // became the last administrator, the status went hidden) cannot be sent.
    function manageConfirmEnabled() {
        if (SettingsCtrl.userActionBusy) return false
        if (manageAction === "password") return passwordChangeAllowed(accountFor(passwdTarget))
        if (manageAction === "delete") return canChangeAccount(accountFor(deleteTarget))
        if (manageAction === "role" || manageAction === "enable" || manageAction === "disable") {
            return canChangeAccount(accountFor(pendingTarget))
        }
        return false
    }

    // ---- opening and closing ------------------------------------------

    function openAddPanel() {
        if (!SettingsCtrl.currentUserIsAdmin) return
        accountsPage.passwdTarget = ""
        accountsPage.deleteTarget = ""
        accountsPage.closePendingForm()
        accountsPage.pendingCreate = ""
        accountsPage.logoutOpen = false
        accountsPage.showAddForm = true
        accountsPage.previewRows = SettingsCtrl.parseAccountRows(manyText.text)
    }

    function closeAddPanel() {
        accountsPage.showAddForm = false
        accountsPage.pendingCreate = ""
        addAdminPw.text = ""
        manyAdminPw.text = ""
    }

    function openPasswordPanel(username) {
        var account = accountsPage.accountFor(username)
        if (!account || !accountsPage.passwordChangeAllowed(account)) return
        accountsPage.showAddForm = false
        accountsPage.deleteTarget = ""
        accountsPage.closePendingForm()
        accountsPage.logoutOpen = false
        accountsPage.passwdTarget = username
        pwNewInput.text = ""
        pwMustChange.checked = false
    }

    function openRoleForm(account) {
        if (!canChangeAccount(account)) return
        accountsPage.showAddForm = false
        accountsPage.passwdTarget = ""
        accountsPage.deleteTarget = ""
        accountsPage.closePendingForm()
        accountsPage.logoutOpen = false
        accountsPage.pendingTarget = account.username
        accountsPage.pendingRoleIsAdmin = !account.isAdmin
        accountsPage.pendingAction = "role"
    }

    function openEnabledForm(account) {
        if (!canChangeAccount(account)) return
        accountsPage.showAddForm = false
        accountsPage.passwdTarget = ""
        accountsPage.deleteTarget = ""
        accountsPage.closePendingForm()
        accountsPage.logoutOpen = false
        accountsPage.pendingTarget = account.username
        accountsPage.pendingAction = account.enabled === false ? "enable" : "disable"
    }

    function openDeletePanel(account) {
        if (!canChangeAccount(account)) return
        accountsPage.showAddForm = false
        accountsPage.passwdTarget = ""
        accountsPage.closePendingForm()
        accountsPage.logoutOpen = false
        accountsPage.deleteTarget = account.username
        delRemoveHome.checked = false
        manageAdminPw.text = ""
    }

    function openLogoutPanel() {
        accountsPage.showAddForm = false
        accountsPage.passwdTarget = ""
        accountsPage.deleteTarget = ""
        accountsPage.closePendingForm()
        accountsPage.logoutOpen = true
    }

    function closePendingForm() {
        accountsPage.pendingTarget = ""
        accountsPage.pendingAction = ""
        manageAdminPw.text = ""
    }

    function closeManagePanel() {
        accountsPage.passwdTarget = ""
        accountsPage.deleteTarget = ""
        accountsPage.closePendingForm()
        pwNewInput.text = ""
        pwMustChange.checked = false
        delRemoveHome.checked = false
        manageAdminPw.text = ""
    }

    // ---- the row menu --------------------------------------------------

    // The helper's rules, drawn once: a menu item is only enabled when the
    // matching call would be accepted. The wrappers below re-check the guard,
    // so a stale menu cannot outlive a status or role change.
    function menuItemsFor(account) {
        if (!account) return []
        return [
            { id: "password", label: qsTranslate("FinnOS", "Change password"), icon: "lock",
              enabled: accountsPage.passwordChangeAllowed(account) },
            { separator: true },
            { id: "role",
              label: account.isAdmin ? qsTranslate("FinnOS", "Make standard")
                                     : qsTranslate("FinnOS", "Make admin"),
              enabled: accountsPage.canChangeAccount(account) },
            { id: "enabled",
              label: account.enabled === false ? qsTranslate("FinnOS", "Enable")
                                               : qsTranslate("FinnOS", "Disable"),
              enabled: accountsPage.canChangeAccount(account) },
            { separator: true },
            { id: "delete", label: qsTranslate("FinnOS", "Remove"), icon: "trash", danger: true,
              enabled: accountsPage.canChangeAccount(account) }
        ]
    }

    function openAccountMenu(account, sourceItem) {
        if (!account) return
        accountsPage.menuTarget = account.username
        var items = accountsPage.menuItemsFor(account)
        if (!sourceItem || !accountMenu.parent) {
            accountMenu.openAt(0, 0, items)
            return
        }
        // The menu lives in window coordinates (see its parent below), so the
        // button's position is mapped there rather than read as page-local.
        var corner = sourceItem.mapToItem(accountMenu, sourceItem.width, sourceItem.height)
        accountMenu.openAt(corner.x - 180, corner.y + 4, items)
    }

    function handleMenuAction(action) {
        var account = accountsPage.accountFor(accountsPage.menuTarget)
        if (!account) return
        if (action === "password") accountsPage.openPasswordPanel(account.username)
        else if (action === "role") accountsPage.openRoleForm(account)
        else if (action === "enabled") accountsPage.openEnabledForm(account)
        else if (action === "delete") accountsPage.openDeletePanel(account)
    }

    // ---- submission ----------------------------------------------------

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

    function submitCreate() {
        if (SettingsCtrl.userActionBusy) return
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

    function confirmManage() {
        if (!accountsPage.manageConfirmEnabled()) return
        if (manageAction === "password") {
            // The panel stays open: the controller's toast is the error
            // channel, and only the passwordChanged signal for this account
            // closes it, so a refusal costs nothing.
            SettingsCtrl.changeAccountPassword(accountsPage.passwdTarget,
                                               pwNewInput.text, manageAdminPw.text,
                                               pwMustChange.checked)
        } else if (manageAction === "role") {
            SettingsCtrl.setAccountRole(accountsPage.pendingTarget,
                                        accountsPage.pendingRoleIsAdmin,
                                        manageAdminPw.text)
        } else if (manageAction === "enable" || manageAction === "disable") {
            SettingsCtrl.setAccountEnabled(accountsPage.pendingTarget,
                                           manageAction === "enable",
                                           manageAdminPw.text)
        } else if (manageAction === "delete") {
            SettingsCtrl.deleteAccount(accountsPage.deleteTarget, manageAdminPw.text,
                                       delRemoveHome.checked)
        }
        manageAdminPw.text = ""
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
            // The banner disappears once the status is known; a reveal it had
            // already opened must not stay half-open behind it.
            if (SettingsCtrl.accountStatusKnown) accountsPage.unlockOpen = false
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
            manageAdminPw.text = ""
            pwMustChange.checked = false
        }
    }

    // A menu left open while the page is hidden would float over the next
    // Settings page, so leaving the page closes it.
    onVisibleChanged: if (!visible) accountMenu.close()

    // ====================================================================
    // 1. Page header: the primary Add user action and a quiet refresh.
    // ====================================================================
    Item {
        x: accountsPage.inset
        width: accountsPage.contentWidth
        height: 48

        Column {
            anchors.left: parent.left
            anchors.right: headerActions.left
            anchors.rightMargin: 12
            anchors.verticalCenter: parent.verticalCenter
            spacing: 2

            Text {
                text: qsTranslate("FinnOS", "Users")
                color: FinnTheme.ink
                font.family: FinnTheme.fontFamily
                font.pixelSize: 16
                font.weight: Font.Normal
                elide: Text.ElideRight
                width: parent.width
            }

            Text {
                text: qsTranslate("FinnOS", "The people who can sign in to this device.")
                color: FinnTheme.dim
                font.family: FinnTheme.fontFamily
                font.pixelSize: 11
                font.weight: Font.Normal
                elide: Text.ElideRight
                width: parent.width
            }
        }

        Row {
            id: headerActions
            anchors.right: parent.right
            anchors.verticalCenter: parent.verticalCenter
            spacing: 8

            FinnButton {
                // The page's primary action is always offered to an
                // administrator: a fresh machine with a single account must
                // still have it in the header, and the empty state beside it
                // is explanatory only. It is disabled, not hidden, while a
                // panel is open, so no second primary is drawn as active.
                visible: SettingsCtrl.currentUserIsAdmin
                text: qsTranslate("FinnOS", "Add user")
                variant: "primary"
                implicitHeight: 28
                enabled: !SettingsCtrl.userActionBusy
                         && !accountsPage.showAddForm && !accountsPage.manageOpen
                onClicked: accountsPage.openAddPanel()
            }

            FinnIconButton {
                iconName: "refresh"
                tooltipText: qsTranslate("FinnOS", "Refresh")
                buttonSize: 28
                iconSize: 16
                enabled: !SettingsCtrl.userActionBusy
                Accessible.name: qsTranslate("FinnOS", "Refresh")
                Accessible.role: Accessible.Button
                onClicked: SettingsCtrl.refreshUsers()
            }
        }
    }

    // ====================================================================
    // 2. Account status banner: only while the helper's status is hidden.
    // ====================================================================
    FinnSquircle {
        x: accountsPage.inset
        width: accountsPage.contentWidth
        visible: SettingsCtrl.currentUserIsAdmin && !SettingsCtrl.accountStatusKnown
        height: statusCol.implicitHeight
        radius: 6
        color: FinnTheme.withAlpha(FinnTheme.warning, 0.10)
        borderColor: FinnTheme.withAlpha(FinnTheme.warning, 0.30)
        borderWidth: 1
        specularRim: false

        Column {
            id: statusCol
            width: parent.width
            spacing: 0

            Item {
                width: parent.width
                height: Math.max(40, statusText.implicitHeight + 16)

                Text {
                    id: statusText
                    anchors.left: parent.left
                    anchors.leftMargin: 12
                    anchors.right: statusToggle.left
                    anchors.rightMargin: 12
                    anchors.verticalCenter: parent.verticalCenter
                    text: qsTranslate("FinnOS", "Account status is hidden. Enter the administrator password to manage roles and disabled accounts.")
                    color: FinnTheme.ink
                    font.family: FinnTheme.fontFamily
                    font.pixelSize: 11
                    font.weight: Font.Normal
                    wrapMode: Text.WordWrap
                }

                FinnButton {
                    id: statusToggle
                    anchors.right: parent.right
                    anchors.rightMargin: 8
                    anchors.verticalCenter: parent.verticalCenter
                    visible: !accountsPage.unlockOpen
                    text: qsTranslate("FinnOS", "Unlock")
                    implicitHeight: 24
                    enabled: !SettingsCtrl.userActionBusy
                    onClicked: {
                        accountsPage.unlockOpen = true
                        unlockPassword.forceActiveFocus()
                    }
                }
            }

            Item {
                visible: accountsPage.unlockOpen
                width: parent.width
                height: 40

                TextInput {
                    id: unlockPassword
                    anchors.left: parent.left
                    anchors.leftMargin: 12
                    anchors.right: unlockActions.left
                    anchors.rightMargin: 8
                    anchors.verticalCenter: parent.verticalCenter
                    height: 24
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

                Row {
                    id: unlockActions
                    anchors.right: parent.right
                    anchors.rightMargin: 8
                    anchors.verticalCenter: parent.verticalCenter
                    spacing: 4

                    FinnButton {
                        text: qsTranslate("FinnOS", "Cancel")
                        implicitHeight: 24
                        implicitWidth: 56
                        onClicked: {
                            accountsPage.unlockOpen = false
                            unlockPassword.text = ""
                        }
                    }

                    FinnButton {
                        text: qsTranslate("FinnOS", "Unlock")
                        implicitHeight: 24
                        implicitWidth: 62
                        enabled: !SettingsCtrl.userActionBusy
                        onClicked: {
                            SettingsCtrl.unlockAccountStatus(unlockPassword.text)
                            unlockPassword.text = ""
                        }
                    }
                }
            }
        }
    }

    // ====================================================================
    // 3. This account: a compact identity card, not a hero.
    // ====================================================================
    Item {
        x: accountsPage.inset
        width: accountsPage.contentWidth
        height: 24

        Text {
            anchors.left: parent.left
            anchors.verticalCenter: parent.verticalCenter
            text: qsTranslate("FinnOS", "This account")
            color: FinnTheme.ink
            font.family: FinnTheme.fontFamily
            font.pixelSize: 12
            font.weight: Font.Medium
        }
    }

    FinnSquircle {
        x: accountsPage.inset
        width: accountsPage.contentWidth
        height: identityCol.implicitHeight
        radius: 6
        color: groupBg
        borderColor: groupBorder
        borderWidth: 1
        specularRim: false

        Column {
            id: identityCol
            width: parent.width
            spacing: 0

            Item {
                width: parent.width
                height: 64

                Row {
                    anchors.left: parent.left
                    anchors.leftMargin: 12
                    anchors.right: identityActions.left
                    anchors.rightMargin: 12
                    anchors.verticalCenter: parent.verticalCenter
                    spacing: 12

                    FinnAvatar {
                        width: 40
                        height: 40
                        colorId: FinnTheme.avatarColor
                        anchors.verticalCenter: parent.verticalCenter
                    }

                    Column {
                        anchors.verticalCenter: parent.verticalCenter
                        width: Math.max(40, parent.width - 52)
                        spacing: 3

                        Row {
                            spacing: 6
                            width: parent.width

                            Text {
                                id: identityName
                                text: accountsPage.currentAccount.displayName
                                color: FinnTheme.ink
                                font.family: FinnTheme.fontFamily
                                font.pixelSize: 14
                                font.weight: Font.Normal
                                elide: Text.ElideRight
                                width: Math.max(0, Math.min(implicitWidth,
                                                             parent.width - identityRole.width - 6))
                                anchors.verticalCenter: parent.verticalCenter
                            }

                            FinnBadge {
                                id: identityRole
                                text: accountsPage.roleLabelFor(accountsPage.currentAccount)
                                tone: (accountsPage.currentAccount.isAdmin
                                       || accountsPage.currentAccount.customSudo)
                                      ? "accent" : "neutral"
                                anchors.verticalCenter: parent.verticalCenter
                            }
                        }

                        Text {
                            text: "@" + accountsPage.currentAccount.username +
                                  (accountsPage.currentAccount.homeDir
                                   && accountsPage.currentAccount.homeDir.length > 0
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

                Row {
                    id: identityActions
                    anchors.right: parent.right
                    anchors.rightMargin: 8
                    anchors.verticalCenter: parent.verticalCenter

                    FinnButton {
                        // The helper only accepts password changes from an
                        // administrator, so a standard account is not offered
                        // one.
                        visible: SettingsCtrl.currentUserIsAdmin
                        text: qsTranslate("FinnOS", "Change password")
                        variant: "ghost"
                        implicitHeight: 24
                        enabled: !SettingsCtrl.userActionBusy
                        onClicked: accountsPage.openPasswordPanel(
                                       accountsPage.currentAccount.username)
                    }

                    FinnButton {
                        // Signing out is not an administration action: every
                        // account gets it, and the page never closes itself.
                        text: qsTranslate("FinnOS", "Log out…")
                        variant: "ghost"
                        implicitHeight: 24
                        enabled: !SettingsCtrl.userActionBusy
                        onClicked: accountsPage.openLogoutPanel()
                    }
                }

                FinnDivider {
                    anchors.bottom: parent.bottom
                    anchors.left: parent.left
                    anchors.right: parent.right
                }
            }

            Item {
                width: parent.width
                height: 40

                Text {
                    anchors.left: parent.left
                    anchors.leftMargin: 12
                    anchors.verticalCenter: parent.verticalCenter
                    text: qsTranslate("FinnOS", "Avatar color")
                    color: FinnTheme.dim
                    font.family: FinnTheme.fontFamily
                    font.pixelSize: 11
                    font.weight: Font.Normal
                }

                Row {
                    anchors.right: parent.right
                    anchors.rightMargin: 10
                    anchors.verticalCenter: parent.verticalCenter
                    spacing: 4

                    Repeater {
                        model: FinnTheme.avatarPresets
                        delegate: Item {
                            width: 20
                            height: 20
                            readonly property bool selected: FinnTheme.avatarColor === modelData.id

                            Rectangle {
                                anchors.fill: parent
                                radius: width / 2
                                color: "transparent"
                                border.width: parent.selected ? 1.5 : (swatchMa.containsMouse ? 1.0 : 0)
                                border.color: parent.selected ? FinnTheme.ink : FinnTheme.hair
                            }

                            Rectangle {
                                anchors.centerIn: parent
                                width: parent.selected ? 12 : 14
                                height: width
                                radius: width / 2
                                gradient: Gradient {
                                    GradientStop { position: 0.0; color: modelData.topColor }
                                    GradientStop { position: 1.0; color: modelData.bottomColor }
                                }
                            }

                            MouseArea {
                                id: swatchMa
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

            // Logging out ends the session, not just this window: the login
            // service stops finn-session and every app in its cgroup. The
            // confirmation says so before the request is written.
            Item {
                visible: accountsPage.logoutOpen
                width: parent.width
                height: 56

                FinnDivider {
                    anchors.top: parent.top
                    anchors.left: parent.left
                    anchors.right: parent.right
                }

                Text {
                    anchors.left: parent.left
                    anchors.leftMargin: 12
                    anchors.right: logoutActions.left
                    anchors.rightMargin: 8
                    anchors.top: parent.top
                    anchors.topMargin: 9
                    text: qsTranslate("FinnOS", "Log out of %1?")
                              .arg(accountsPage.currentAccount.displayName)
                    color: FinnTheme.ink
                    font.family: FinnTheme.fontFamily
                    font.pixelSize: 12
                    font.weight: Font.Medium
                    elide: Text.ElideRight
                }

                Text {
                    anchors.left: parent.left
                    anchors.leftMargin: 12
                    anchors.right: logoutActions.left
                    anchors.rightMargin: 8
                    anchors.bottom: parent.bottom
                    anchors.bottomMargin: 9
                    text: qsTranslate("FinnOS", "Every running app will close.")
                    color: FinnTheme.mute
                    font.family: FinnTheme.fontFamily
                    font.pixelSize: 10
                    font.weight: Font.Normal
                    elide: Text.ElideRight
                }

                Row {
                    id: logoutActions
                    anchors.right: parent.right
                    anchors.rightMargin: 8
                    anchors.verticalCenter: parent.verticalCenter
                    spacing: 4

                    FinnButton {
                        text: qsTranslate("FinnOS", "Cancel")
                        implicitHeight: 24
                        implicitWidth: 56
                        onClicked: accountsPage.logoutOpen = false
                    }

                    FinnButton {
                        text: qsTranslate("FinnOS", "Log out")
                        variant: "danger"
                        implicitHeight: 24
                        implicitWidth: 64
                        enabled: !SettingsCtrl.userActionBusy
                        onClicked: {
                            accountsPage.logoutOpen = false
                            SettingsCtrl.logOut()
                        }
                    }
                }
            }
        }
    }

    // ====================================================================
    // 4. Accounts: section header, optional filter, list or empty state.
    // ====================================================================
    Item {
        x: accountsPage.inset
        width: accountsPage.contentWidth
        height: 24

        Row {
            anchors.left: parent.left
            anchors.verticalCenter: parent.verticalCenter
            spacing: 6

            Text {
                text: qsTranslate("FinnOS", "Accounts")
                color: FinnTheme.ink
                font.family: FinnTheme.fontFamily
                font.pixelSize: 12
                font.weight: Font.Medium
                anchors.verticalCenter: parent.verticalCenter
            }

            Rectangle {
                width: Math.max(18, accountsCountText.implicitWidth + 10)
                height: 16
                radius: 8
                color: FinnTheme.surfaceInput
                anchors.verticalCenter: parent.verticalCenter

                Text {
                    id: accountsCountText
                    anchors.centerIn: parent
                    text: accountsPage.accountCount
                    color: FinnTheme.mute
                    font.family: FinnTheme.fontFamily
                    font.pixelSize: 10
                    font.weight: Font.Medium
                }
            }
        }

        FinnSearchField {
            visible: accountsPage.showAccountSearch
            anchors.right: parent.right
            anchors.verticalCenter: parent.verticalCenter
            width: Math.min(180, Math.max(120, Math.floor(parent.width * 0.45)))
            height: 24
            fontSize: 11
            glassStyle: false
            placeholderText: qsTranslate("FinnOS", "Filter accounts")
            onTextEdited: (t) => accountsPage.accountFilter = t
        }
    }

    FinnSquircle {
        x: accountsPage.inset
        width: accountsPage.contentWidth
        height: listCol.implicitHeight
        radius: 6
        color: groupBg
        borderColor: groupBorder
        borderWidth: 1
        specularRim: false

        Column {
            id: listCol
            width: parent.width
            spacing: 0

            Repeater {
                // A lone current account gets the empty state below, not a
                // one-row table with its own menu button.
                model: accountsPage.hasOtherAccounts ? accountsPage.visibleAccounts : []

                delegate: Item {
                    id: accountRow
                    width: listCol.width
                    height: 56

                    readonly property var account: modelData
                    readonly property bool isCurrent: modelData.isCurrent === true

                    FinnSquircle {
                        readonly property bool isLastRow: index
                            === accountsPage.visibleAccounts.length - 1
                                     && accountsPage.hasOtherAccounts
                                     && accountsPage.visibleAccounts.length > 0
                        visible: rowMa.containsMouse
                        anchors.fill: parent
                        anchors.leftMargin: 0.5
                        anchors.rightMargin: 0.5
                        anchors.bottomMargin: isLastRow ? 0.5 : 0
                        radius: 0
                        bottomLeftRadius: isLastRow ? 5.5 : 0
                        bottomRightRadius: isLastRow ? 5.5 : 0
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
                        anchors.right: rowMenuTrigger.left
                        anchors.rightMargin: 8
                        anchors.verticalCenter: parent.verticalCenter
                        spacing: 10

                        FinnAvatar {
                            width: 32
                            height: 32
                            colorId: accountRow.isCurrent
                                ? FinnTheme.avatarColor
                                : (modelData.avatarColor || "blue")
                            anchors.verticalCenter: parent.verticalCenter
                        }

                        Column {
                            anchors.verticalCenter: parent.verticalCenter
                            width: Math.max(40, parent.width - 42)
                            spacing: 2

                            Row {
                                spacing: 5
                                width: parent.width

                                Text {
                                    id: rowName
                                    text: modelData.displayName
                                    color: FinnTheme.ink
                                    font.family: FinnTheme.fontFamily
                                    font.pixelSize: 13
                                    font.weight: Font.Normal
                                    elide: Text.ElideRight
                                    width: Math.max(0, Math.min(implicitWidth,
                                                                 parent.width - rowBadges.width - 5))
                                    anchors.verticalCenter: parent.verticalCenter
                                }

                                Row {
                                    id: rowBadges
                                    spacing: 4
                                    anchors.verticalCenter: parent.verticalCenter

                                    FinnBadge {
                                        text: accountsPage.roleLabelFor(accountRow.account)
                                        tone: (modelData.isAdmin || modelData.customSudo)
                                              ? "accent" : "neutral"
                                    }

                                    FinnBadge {
                                        visible: accountRow.isCurrent
                                        text: qsTranslate("FinnOS", "You")
                                        tone: "accent"
                                    }

                                    FinnBadge {
                                        visible: modelData.enabled === false
                                        text: qsTranslate("FinnOS", "Disabled")
                                        tone: "danger"
                                    }

                                    FinnBadge {
                                        visible: modelData.activeSession === true
                                        text: qsTranslate("FinnOS", "Active session")
                                        tone: "success"
                                    }
                                }
                            }

                            Text {
                                text: "@" + modelData.username +
                                      (modelData.homeDir && modelData.homeDir.length > 0
                                          ? " · " + modelData.homeDir : "")
                                color: FinnTheme.mute
                                font.family: FinnTheme.fontFamily
                                font.pixelSize: 11
                                font.weight: Font.Normal
                                elide: Text.ElideRight
                                width: parent.width
                            }
                        }
                    }

                    // A calm list row carries no inline actions; the trailing
                    // button opens the menu that holds them.
                    FinnIconButton {
                        id: rowMenuTrigger
                        objectName: "accountMenuTrigger"
                        anchors.right: parent.right
                        anchors.rightMargin: 6
                        anchors.verticalCenter: parent.verticalCenter
                        visible: SettingsCtrl.currentUserIsAdmin
                        buttonSize: 28
                        iconSize: 16
                        iconName: ""
                        enabled: !SettingsCtrl.userActionBusy
                        Accessible.name: qsTranslate("FinnOS", "Account actions for %1")
                                              .arg(modelData.displayName)
                        Accessible.role: Accessible.Button
                        onClicked: accountsPage.openAccountMenu(accountRow.account, rowMenuTrigger)

                        // The tree ships no overflow glyph, so the ellipsis is
                        // drawn here rather than importing an icon that does
                        // not exist.
                        Text {
                            anchors.centerIn: parent
                            anchors.verticalCenterOffset: -2
                            text: "…"
                            color: rowMenuTrigger.enabled ? FinnTheme.ink : FinnTheme.mute
                            font.family: FinnTheme.fontFamily
                            font.pixelSize: 15
                            font.weight: Font.Medium
                        }
                    }

                    FinnDivider {
                        visible: index < accountsPage.visibleAccounts.length - 1
                        anchors.bottom: parent.bottom
                        anchors.left: parent.left
                        anchors.right: parent.right
                    }
                }
            }

            Item {
                visible: !accountsPage.hasOtherAccounts
                width: parent.width
                height: emptyState.implicitHeight

                FinnEmptyState {
                    id: emptyState
                    anchors.fill: parent
                    iconName: "user"
                    headline: qsTranslate("FinnOS", "No other accounts yet")
                    description: qsTranslate("FinnOS", "Add a second account for someone else who uses this device.")
                    // Explanatory only: the header already carries the page's
                    // one Add user action, and FinnEmptyState hard-codes a
                    // primary button, so an action here would draw a second.
                    actionText: ""
                }
            }

            Item {
                visible: accountsPage.hasOtherAccounts
                         && accountsPage.visibleAccounts.length === 0
                width: parent.width
                height: 48

                Text {
                    anchors.centerIn: parent
                    text: qsTranslate("FinnOS", "No accounts match.")
                    color: FinnTheme.mute
                    font.family: FinnTheme.fontFamily
                    font.pixelSize: 12
                    font.weight: Font.Normal
                }
            }
        }
    }

    // ====================================================================
    // 5. Add account panel: one panel, Single or Many.
    // ====================================================================
    FinnSquircle {
        x: accountsPage.inset
        width: accountsPage.contentWidth
        visible: accountsPage.showAddForm
        height: addCol.implicitHeight
        radius: 6
        color: groupBg
        borderColor: groupBorder
        borderWidth: 1
        specularRim: false

        Column {
            id: addCol
            width: parent.width
            spacing: 0

            Item {
                width: parent.width
                height: 40

                Text {
                    x: 12
                    anchors.verticalCenter: parent.verticalCenter
                    text: qsTranslate("FinnOS", "Add account")
                    color: FinnTheme.ink
                    font.family: FinnTheme.fontFamily
                    font.pixelSize: 12
                    font.weight: Font.Medium
                }

                Row {
                    anchors.right: parent.right
                    anchors.rightMargin: 8
                    anchors.verticalCenter: parent.verticalCenter
                    spacing: 2

                    FinnButton {
                        text: qsTranslate("FinnOS", "Single")
                        checked: accountsPage.addMode === "single"
                        implicitHeight: 24
                        implicitWidth: 58
                        onClicked: {
                            accountsPage.addMode = "single"
                            accountsPage.previewRows = []
                        }
                    }

                    FinnButton {
                        text: qsTranslate("FinnOS", "Many")
                        checked: accountsPage.addMode === "many"
                        implicitHeight: 24
                        implicitWidth: 58
                        onClicked: {
                            accountsPage.addMode = "many"
                            accountsPage.previewRows = SettingsCtrl.parseAccountRows(manyText.text)
                        }
                    }
                }

                FinnDivider {
                    anchors.bottom: parent.bottom
                    anchors.left: parent.left
                    anchors.right: parent.right
                }
            }

            // ---- Single account ----
            Item {
                visible: accountsPage.addMode === "single"
                width: parent.width
                height: 48

                Row {
                    x: 12
                    anchors.verticalCenter: parent.verticalCenter
                    spacing: 10

                    FinnAvatar {
                        width: 32
                        height: 32
                        colorId: accountsPage.newAvatarColor
                        anchors.verticalCenter: parent.verticalCenter
                    }

                    Text {
                        text: qsTranslate("FinnOS", "Avatar color")
                        color: FinnTheme.dim
                        font.family: FinnTheme.fontFamily
                        font.pixelSize: 11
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
                            width: 20
                            height: 20
                            readonly property bool selected: accountsPage.newAvatarColor === modelData.id

                            Rectangle {
                                anchors.fill: parent
                                radius: width / 2
                                color: "transparent"
                                border.width: parent.selected ? 1.5 : (newSwatchMa.containsMouse ? 1.0 : 0)
                                border.color: parent.selected ? FinnTheme.ink : FinnTheme.hair
                            }

                            Rectangle {
                                anchors.centerIn: parent
                                width: parent.selected ? 12 : 14
                                height: width
                                radius: width / 2
                                gradient: Gradient {
                                    GradientStop { position: 0.0; color: modelData.topColor }
                                    GradientStop { position: 1.0; color: modelData.bottomColor }
                                }
                            }

                            MouseArea {
                                id: newSwatchMa
                                anchors.fill: parent
                                hoverEnabled: true
                                cursorShape: Qt.PointingHandCursor
                                onClicked: accountsPage.newAvatarColor = modelData.id
                            }
                        }
                    }
                }

                FinnDivider {
                    anchors.bottom: parent.bottom
                    anchors.left: parent.left
                    anchors.right: parent.right
                }
            }

            Item {
                visible: accountsPage.addMode === "single"
                width: parent.width
                height: 32

                Text {
                    x: 12
                    anchors.verticalCenter: parent.verticalCenter
                    text: qsTranslate("FinnOS", "Full name")
                    color: FinnTheme.ink
                    font.family: FinnTheme.fontFamily
                    font.pixelSize: 12
                    font.weight: Font.Normal
                }

                TextInput {
                    id: addFullName
                    selectByMouse: true
                    anchors.right: parent.right
                    anchors.rightMargin: 12
                    anchors.verticalCenter: parent.verticalCenter
                    width: Math.min(260, parent.width * 0.55)
                    horizontalAlignment: TextInput.AlignRight
                    color: FinnTheme.ink
                    font.family: FinnTheme.fontFamily
                    font.pixelSize: 12
                    clip: true

                    Text {
                        anchors.right: parent.right
                        anchors.verticalCenter: parent.verticalCenter
                        text: qsTranslate("FinnOS", "e.g. Alex Rivera")
                        color: FinnTheme.mute
                        font: parent.font
                        visible: parent.text.length === 0
                    }
                }

                FinnDivider {
                    anchors.bottom: parent.bottom
                    anchors.left: parent.left
                    anchors.right: parent.right
                }
            }

            Item {
                visible: accountsPage.addMode === "single"
                width: parent.width
                height: 32

                Text {
                    x: 12
                    anchors.verticalCenter: parent.verticalCenter
                    text: qsTranslate("FinnOS", "Username")
                    color: FinnTheme.ink
                    font.family: FinnTheme.fontFamily
                    font.pixelSize: 12
                    font.weight: Font.Normal
                }

                TextInput {
                    id: addUsername
                    selectByMouse: true
                    anchors.right: parent.right
                    anchors.rightMargin: 12
                    anchors.verticalCenter: parent.verticalCenter
                    width: Math.min(260, parent.width * 0.55)
                    horizontalAlignment: TextInput.AlignRight
                    color: FinnTheme.ink
                    font.family: FinnTheme.fontFamily
                    font.pixelSize: 12
                    clip: true

                    Text {
                        anchors.right: parent.right
                        anchors.verticalCenter: parent.verticalCenter
                        text: qsTranslate("FinnOS", "lowercase, no spaces")
                        color: FinnTheme.mute
                        font: parent.font
                        visible: parent.text.length === 0
                    }
                }

                FinnDivider {
                    anchors.bottom: parent.bottom
                    anchors.left: parent.left
                    anchors.right: parent.right
                }
            }

            Item {
                visible: accountsPage.addMode === "single"
                width: parent.width
                height: 32

                Text {
                    x: 12
                    anchors.verticalCenter: parent.verticalCenter
                    text: qsTranslate("FinnOS", "Password")
                    color: FinnTheme.ink
                    font.family: FinnTheme.fontFamily
                    font.pixelSize: 12
                    font.weight: Font.Normal
                }

                TextInput {
                    id: addPassword
                    selectByMouse: true
                    anchors.right: parent.right
                    anchors.rightMargin: 12
                    anchors.verticalCenter: parent.verticalCenter
                    width: Math.min(260, parent.width * 0.55)
                    horizontalAlignment: TextInput.AlignRight
                    echoMode: TextInput.Password
                    color: FinnTheme.ink
                    font.family: FinnTheme.fontFamily
                    font.pixelSize: 12
                    clip: true

                    Text {
                        anchors.right: parent.right
                        anchors.verticalCenter: parent.verticalCenter
                        text: qsTranslate("FinnOS", "Optional (generated if empty)")
                        color: FinnTheme.mute
                        font: parent.font
                        visible: parent.text.length === 0
                    }
                }

                FinnDivider {
                    anchors.bottom: parent.bottom
                    anchors.left: parent.left
                    anchors.right: parent.right
                }
            }

            Item {
                visible: accountsPage.addMode === "single"
                width: parent.width
                height: 32

                Text {
                    x: 12
                    anchors.verticalCenter: parent.verticalCenter
                    text: qsTranslate("FinnOS", "Administrator")
                    color: FinnTheme.ink
                    font.family: FinnTheme.fontFamily
                    font.pixelSize: 12
                    font.weight: Font.Normal
                }

                FinnToggle {
                    id: addIsAdmin
                    anchors.right: parent.right
                    anchors.rightMargin: 8
                    anchors.verticalCenter: parent.verticalCenter
                    checked: false
                }

                FinnDivider {
                    anchors.bottom: parent.bottom
                    anchors.left: parent.left
                    anchors.right: parent.right
                }
            }

            Item {
                visible: accountsPage.addMode === "single" && SettingsCtrl.sudoPasswordRequired
                width: parent.width
                height: 32

                Text {
                    x: 12
                    anchors.verticalCenter: parent.verticalCenter
                    text: qsTranslate("FinnOS", "Admin password")
                    color: FinnTheme.ink
                    font.family: FinnTheme.fontFamily
                    font.pixelSize: 12
                    font.weight: Font.Normal
                }

                TextInput {
                    id: addAdminPw
                    selectByMouse: true
                    anchors.right: parent.right
                    anchors.rightMargin: 12
                    anchors.verticalCenter: parent.verticalCenter
                    width: Math.min(260, parent.width * 0.55)
                    horizontalAlignment: TextInput.AlignRight
                    echoMode: TextInput.Password
                    color: FinnTheme.ink
                    font.family: FinnTheme.fontFamily
                    font.pixelSize: 12
                    clip: true

                    Text {
                        anchors.right: parent.right
                        anchors.verticalCenter: parent.verticalCenter
                        text: qsTranslate("FinnOS", "Required to authorize")
                        color: FinnTheme.mute
                        font: parent.font
                        visible: parent.text.length === 0
                    }
                }

                FinnDivider {
                    anchors.bottom: parent.bottom
                    anchors.left: parent.left
                    anchors.right: parent.right
                }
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
                spacing: 0

                Item {
                    width: previewCol.width
                    height: 24

                    Row {
                        x: 12
                        width: parent.width - 24
                        anchors.verticalCenter: parent.verticalCenter
                        spacing: 8

                        Text {
                            width: Math.max(60, (previewCol.width - 24) * 0.40)
                            text: qsTranslate("FinnOS", "Name")
                            color: FinnTheme.mute
                            font.family: FinnTheme.fontFamily
                            font.pixelSize: 10
                            font.weight: Font.Medium
                            elide: Text.ElideRight
                        }

                        Text {
                            width: Math.max(60, (previewCol.width - 24) * 0.30)
                            text: qsTranslate("FinnOS", "Username")
                            color: FinnTheme.mute
                            font.family: FinnTheme.fontFamily
                            font.pixelSize: 10
                            font.weight: Font.Medium
                            elide: Text.ElideRight
                        }

                        Text {
                            width: 96
                            text: qsTranslate("FinnOS", "Role")
                            color: FinnTheme.mute
                            font.family: FinnTheme.fontFamily
                            font.pixelSize: 10
                            font.weight: Font.Medium
                        }
                    }
                }

                Repeater {
                    model: accountsPage.previewRows

                    delegate: Item {
                        id: previewRow
                        width: previewCol.width
                        // An error row grows by its own line; the three columns
                        // above never share their width with the message.
                        height: previewRow.hasError ? 40 : 24

                        readonly property bool hasError: modelData.error !== undefined
                                                          && modelData.error.length > 0
                        readonly property real cellWidth: Math.max(0, previewCol.width - 24)

                        Column {
                            x: 12
                            width: previewRow.cellWidth
                            anchors.verticalCenter: parent.verticalCenter
                            spacing: 2

                            Row {
                                width: parent.width
                                spacing: 8

                                Text {
                                    width: Math.max(60, previewRow.cellWidth * 0.40)
                                    text: modelData.fullName
                                    color: previewRow.hasError ? FinnTheme.mute : FinnTheme.ink
                                    font.family: FinnTheme.fontFamily
                                    font.pixelSize: 11
                                    elide: Text.ElideRight
                                }

                                Text {
                                    width: Math.max(60, previewRow.cellWidth * 0.30)
                                    text: "@" + modelData.username
                                    color: FinnTheme.mute
                                    font.family: FinnTheme.fontFamily
                                    font.pixelSize: 11
                                    elide: Text.ElideRight
                                }

                                Text {
                                    width: 96
                                    text: modelData.isAdmin ? qsTranslate("FinnOS", "Admin")
                                                            : qsTranslate("FinnOS", "Standard")
                                    color: FinnTheme.dim
                                    font.family: FinnTheme.fontFamily
                                    font.pixelSize: 11
                                }
                            }

                            Text {
                                visible: previewRow.hasError
                                width: parent.width
                                text: previewRow.hasError ? modelData.error : ""
                                color: FinnTheme.danger
                                font.family: FinnTheme.fontFamily
                                font.pixelSize: 10
                                elide: Text.ElideRight
                            }
                        }
                    }
                }
            }

            Item {
                visible: accountsPage.addMode === "many" && accountsPage.previewErrorCount > 0
                width: parent.width
                height: 24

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

                Text {
                    x: 12
                    anchors.verticalCenter: parent.verticalCenter
                    text: qsTranslate("FinnOS", "Admin password")
                    color: FinnTheme.ink
                    font.family: FinnTheme.fontFamily
                    font.pixelSize: 12
                    font.weight: Font.Normal
                }

                TextInput {
                    id: manyAdminPw
                    selectByMouse: true
                    anchors.right: parent.right
                    anchors.rightMargin: 12
                    anchors.verticalCenter: parent.verticalCenter
                    width: Math.min(260, parent.width * 0.55)
                    horizontalAlignment: TextInput.AlignRight
                    echoMode: TextInput.Password
                    color: FinnTheme.ink
                    font.family: FinnTheme.fontFamily
                    font.pixelSize: 12
                    clip: true

                    Text {
                        anchors.right: parent.right
                        anchors.verticalCenter: parent.verticalCenter
                        text: qsTranslate("FinnOS", "Required to authorize")
                        color: FinnTheme.mute
                        font: parent.font
                        visible: parent.text.length === 0
                    }
                }

                FinnDivider {
                    anchors.bottom: parent.bottom
                    anchors.left: parent.left
                    anchors.right: parent.right
                }
            }

            Item {
                width: parent.width
                height: 44

                Row {
                    anchors.right: parent.right
                    anchors.rightMargin: 8
                    anchors.verticalCenter: parent.verticalCenter
                    spacing: 4

                    FinnButton {
                        text: qsTranslate("FinnOS", "Cancel")
                        implicitHeight: 24
                        implicitWidth: 56
                        onClicked: accountsPage.closeAddPanel()
                    }

                    FinnButton {
                        text: SettingsCtrl.userActionBusy
                              ? qsTranslate("FinnOS", "Creating...")
                              : (accountsPage.addMode === "single"
                                 ? qsTranslate("FinnOS", "Create")
                                 : qsTranslate("FinnOS", "Create accounts"))
                        variant: "primary"
                        implicitHeight: 24
                        implicitWidth: accountsPage.addMode === "single" ? 68 : 112
                        enabled: {
                            if (SettingsCtrl.userActionBusy) return false
                            if (accountsPage.addMode === "single") return true
                            return accountsPage.previewRows.length > 0
                                   && accountsPage.previewErrorCount === 0
                        }
                        onClicked: accountsPage.submitCreate()
                    }
                }
            }
        }
    }

    // ====================================================================
    // 6. The generated passwords, kept until Hide or a new batch.
    // ====================================================================
    FinnSquircle {
        x: accountsPage.inset
        width: accountsPage.contentWidth
        visible: !accountsPage.resultsHidden && SettingsCtrl.importResults.length > 0
        height: resultsCol.implicitHeight
        radius: 6
        color: groupBg
        borderColor: groupBorder
        borderWidth: 1
        specularRim: false

        Column {
            id: resultsCol
            width: parent.width
            spacing: 0

            Item {
                width: parent.width
                height: 40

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
                        width: Math.max(18, resultCountText.implicitWidth + 10)
                        height: 16
                        radius: 8
                        color: FinnTheme.surfaceInput
                        anchors.verticalCenter: parent.verticalCenter

                        Text {
                            id: resultCountText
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
                        implicitHeight: 24
                        implicitWidth: 72
                        onClicked: SettingsCtrl.copyImportResults()
                    }

                    FinnButton {
                        text: qsTranslate("FinnOS", "Save CSV")
                        implicitHeight: 24
                        implicitWidth: 72
                        onClicked: SettingsCtrl.saveImportResults()
                    }

                    FinnButton {
                        text: qsTranslate("FinnOS", "Hide")
                        implicitHeight: 24
                        implicitWidth: 54
                        onClicked: accountsPage.resultsHidden = true
                    }
                }

                FinnDivider {
                    anchors.bottom: parent.bottom
                    anchors.left: parent.left
                    anchors.right: parent.right
                }
            }

            Item {
                width: parent.width
                height: 24

                Row {
                    x: 12
                    anchors.verticalCenter: parent.verticalCenter
                    spacing: 8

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
                    height: 28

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
                        anchors.bottom: parent.bottom
                        anchors.left: parent.left
                        anchors.right: parent.right
                    }
                }
            }

            Item {
                width: parent.width
                height: 32

                Text {
                    anchors.left: parent.left
                    anchors.leftMargin: 12
                    anchors.right: parent.right
                    anchors.rightMargin: 12
                    anchors.verticalCenter: parent.verticalCenter
                    text: qsTranslate("FinnOS", "These passwords stay until you choose Hide or start a new batch. Copy or save them now.")
                    color: FinnTheme.mute
                    font.family: FinnTheme.fontFamily
                    font.pixelSize: 10
                    elide: Text.ElideRight
                }
            }
        }
    }

    // ====================================================================
    // 7. Manage account panel: password, role, enable/disable or remove.
    // ====================================================================
    FinnSquircle {
        x: accountsPage.inset
        width: accountsPage.contentWidth
        visible: accountsPage.manageOpen
        height: manageCol.implicitHeight
        radius: 6
        color: groupBg
        borderColor: accountsPage.manageDestructive ? FinnTheme.danger : groupBorder
        borderWidth: 1
        specularRim: false

        Column {
            id: manageCol
            width: parent.width
            spacing: 0

            Item {
                width: parent.width
                height: 44

                Text {
                    x: 12
                    anchors.verticalCenter: parent.verticalCenter
                    anchors.right: parent.right
                    anchors.rightMargin: 12
                    text: accountsPage.manageTitle()
                    color: accountsPage.manageDestructive ? FinnTheme.danger : FinnTheme.ink
                    font.family: FinnTheme.fontFamily
                    font.pixelSize: 12
                    font.weight: Font.Medium
                    elide: Text.ElideRight
                }

                FinnDivider {
                    anchors.bottom: parent.bottom
                    anchors.left: parent.left
                    anchors.right: parent.right
                }
            }

            Item {
                visible: accountsPage.manageAction === "disable"
                width: parent.width
                height: 28

                Text {
                    x: 12
                    anchors.verticalCenter: parent.verticalCenter
                    anchors.right: parent.right
                    anchors.rightMargin: 12
                    text: qsTranslate("FinnOS", "A disabled account cannot sign in. Its home folder and files are kept.")
                    color: FinnTheme.danger
                    font.family: FinnTheme.fontFamily
                    font.pixelSize: 10
                    elide: Text.ElideRight
                }

                FinnDivider {
                    anchors.bottom: parent.bottom
                    anchors.left: parent.left
                    anchors.right: parent.right
                }
            }

            Item {
                visible: accountsPage.manageAction === "delete"
                width: parent.width
                height: 28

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

                FinnDivider {
                    anchors.bottom: parent.bottom
                    anchors.left: parent.left
                    anchors.right: parent.right
                }
            }

            Item {
                visible: accountsPage.manageAction === "password"
                width: parent.width
                height: 32

                Text {
                    x: 12
                    anchors.verticalCenter: parent.verticalCenter
                    text: qsTranslate("FinnOS", "New password")
                    color: FinnTheme.ink
                    font.family: FinnTheme.fontFamily
                    font.pixelSize: 12
                    font.weight: Font.Normal
                }

                TextInput {
                    id: pwNewInput
                    selectByMouse: true
                    anchors.right: parent.right
                    anchors.rightMargin: 12
                    anchors.verticalCenter: parent.verticalCenter
                    width: Math.min(260, parent.width * 0.55)
                    horizontalAlignment: TextInput.AlignRight
                    echoMode: TextInput.Password
                    color: FinnTheme.ink
                    font.family: FinnTheme.fontFamily
                    font.pixelSize: 12
                    clip: true

                    Text {
                        anchors.right: parent.right
                        anchors.verticalCenter: parent.verticalCenter
                        text: qsTranslate("FinnOS", "Enter new password")
                        color: FinnTheme.mute
                        font: parent.font
                        visible: parent.text.length === 0
                    }
                }

                FinnDivider {
                    anchors.bottom: parent.bottom
                    anchors.left: parent.left
                    anchors.right: parent.right
                }
            }

            Item {
                visible: accountsPage.manageAction === "password"
                width: parent.width
                height: 32

                Text {
                    x: 12
                    anchors.verticalCenter: parent.verticalCenter
                    text: qsTranslate("FinnOS", "Require change at next login")
                    color: FinnTheme.ink
                    font.family: FinnTheme.fontFamily
                    font.pixelSize: 12
                    font.weight: Font.Normal
                }

                FinnToggle {
                    id: pwMustChange
                    anchors.right: parent.right
                    anchors.rightMargin: 8
                    anchors.verticalCenter: parent.verticalCenter
                    checked: false
                }

                FinnDivider {
                    anchors.bottom: parent.bottom
                    anchors.left: parent.left
                    anchors.right: parent.right
                }
            }

            Item {
                visible: accountsPage.manageAction === "delete"
                width: parent.width
                height: 32

                Text {
                    x: 12
                    anchors.verticalCenter: parent.verticalCenter
                    text: qsTranslate("FinnOS", "Also delete the home folder")
                    color: FinnTheme.ink
                    font.family: FinnTheme.fontFamily
                    font.pixelSize: 12
                    font.weight: Font.Normal
                }

                FinnToggle {
                    id: delRemoveHome
                    anchors.right: parent.right
                    anchors.rightMargin: 8
                    anchors.verticalCenter: parent.verticalCenter
                    checked: false
                }

                FinnDivider {
                    anchors.bottom: parent.bottom
                    anchors.left: parent.left
                    anchors.right: parent.right
                }
            }

            Item {
                visible: SettingsCtrl.sudoPasswordRequired
                width: parent.width
                height: 32

                Text {
                    x: 12
                    anchors.verticalCenter: parent.verticalCenter
                    text: qsTranslate("FinnOS", "Admin password")
                    color: FinnTheme.ink
                    font.family: FinnTheme.fontFamily
                    font.pixelSize: 12
                    font.weight: Font.Normal
                }

                TextInput {
                    id: manageAdminPw
                    selectByMouse: true
                    anchors.right: parent.right
                    anchors.rightMargin: 12
                    anchors.verticalCenter: parent.verticalCenter
                    width: Math.min(260, parent.width * 0.55)
                    horizontalAlignment: TextInput.AlignRight
                    echoMode: TextInput.Password
                    color: FinnTheme.ink
                    font.family: FinnTheme.fontFamily
                    font.pixelSize: 12
                    clip: true

                    Text {
                        anchors.right: parent.right
                        anchors.verticalCenter: parent.verticalCenter
                        text: qsTranslate("FinnOS", "Required to authorize")
                        color: FinnTheme.mute
                        font: parent.font
                        visible: parent.text.length === 0
                    }
                }

                FinnDivider {
                    anchors.bottom: parent.bottom
                    anchors.left: parent.left
                    anchors.right: parent.right
                }
            }

            Item {
                width: parent.width
                height: 44

                Row {
                    anchors.right: parent.right
                    anchors.rightMargin: 8
                    anchors.verticalCenter: parent.verticalCenter
                    spacing: 4

                    FinnButton {
                        text: qsTranslate("FinnOS", "Cancel")
                        implicitHeight: 24
                        implicitWidth: 56
                        onClicked: accountsPage.closeManagePanel()
                    }

                    FinnButton {
                        text: accountsPage.manageConfirmLabel()
                        variant: accountsPage.manageDestructive ? "danger" : "primary"
                        implicitHeight: 24
                        enabled: accountsPage.manageConfirmEnabled()
                        onClicked: accountsPage.confirmManage()
                    }
                }
            }
        }
    }

    // ====================================================================
    // The one overlay primitive: the per-row context menu.
    // ====================================================================
    FinnContextMenu {
        id: accountMenu
        objectName: "accountMenu"
        // Window coordinates rather than the scrolling page, so the menu lands
        // under the row's button and stays inside the visible window.
        parent: accountsPage.Window.window ? accountsPage.Window.window.contentItem : null
        // The window's own frame applies the live UI scale; a menu parented
        // outside that frame has to carry it, as DesktopShell's does.
        scaleFactor: Math.max(0.5, Math.min(3.0,
                                     FinnTheme.scale / Math.max(0.5, FinnTheme.launchScale)))
        onTriggered: function(itemId) { accountsPage.handleMenuAction(itemId) }
    }
}
