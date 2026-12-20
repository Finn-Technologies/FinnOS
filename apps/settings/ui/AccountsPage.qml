import QtQuick
import FinnUI 1.0

// FinnOS Settings: Users page.
//
// A scan-first account surface. The header carries the page's one primary
// action; the signed-in card says who you are; the account list selects one
// row into a detail panel that holds every action, so nothing hides behind a
// context menu. At most one form is open at a time: the add panel, or one
// manage confirmation, or the logout confirmation.
//
// Every mutation goes through the finn-accounts helper, so the page never
// draws an action that the helper would refuse. The detail panel, the manage
// panel and the helper share the same guards (current, primary, custom-sudo,
// last enabled administrator, unknown status); the page hides a structurally
// refused action and disables the rest while the helper is busy.
Column {
    id: accountsPage
    visible: true
    width: parent ? parent.width : implicitWidth
    spacing: 12

    // The page sits in SettingsApp's Flickable. Opening a row's detail panel
    // makes the page taller than the window, so ask the host to reveal it
    // instead of leaving its actions below the fold.
    signal revealDetail()

    // The page fills a full-width Flickable, so it owns its horizontal inset.
    readonly property int inset: 16
    readonly property int contentWidth: Math.max(0, width - 2 * inset)

    // Cards are one surface and one hairline, straight from the design tokens:
    // a settings page must not invent its own fill or border colour.
    readonly property color groupBg: FinnTheme.tile
    readonly property color groupBorder: FinnTheme.hair

    // ---- page state ---------------------------------------------------
    property bool showAddForm: false
    property string addMode: "single" // "single" | "many"
    property string newAvatarColor: "blue"

    // One selected row owns the detail panel below the list.
    property string selectedUsername: ""

    // The status banner reveals its password field only while it is needed.
    property bool unlockOpen: false
    property string accountFilter: ""

    // Manage forms: password reset, role, enable/disable, delete, logout.
    property string passwdTarget: ""
    property string deleteTarget: ""
    property bool logoutOpen: false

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

    // The page manages the other accounts; the signed-in one has its own card
    // above and is never a row in this list.
    readonly property var otherAccounts: {
        var list = SettingsCtrl.systemUsers || []
        var out = []
        for (var i = 0; i < list.length; ++i) {
            if (list[i].isCurrent !== true) out.push(list[i])
        }
        return out
    }

    readonly property int otherAccountCount: otherAccounts.length
    readonly property bool hasOtherAccounts: otherAccountCount > 0

    readonly property int enabledAdminCount: {
        var count = 0
        var list = SettingsCtrl.systemUsers
        for (var i = 0; list && i < list.length; ++i) {
            if (list[i].isAdmin && list[i].enabled !== false) ++count
        }
        return count
    }

    // No synthetic fallback: when the account list could not be read, this
    // is null and the page says so instead of presenting a fabricated
    // "Signed in as" card (see SettingsCtrl.accountListError).
    readonly property bool accountListKnown: !SettingsCtrl.accountListError
                                               && (SettingsCtrl.systemUsers ? SettingsCtrl.systemUsers.length : 0) > 0

    readonly property var currentAccount: {
        if (!accountListKnown) return null
        var list = SettingsCtrl.systemUsers
        for (var i = 0; i < list.length; ++i) {
            if (list[i].isCurrent) return list[i]
        }
        return list[0]
    }

    // A search field is only worth its row once the page is long enough to
    // scan rather than read. This keeps the old threshold: more than five
    // accounts in total, including the signed-in one.
    readonly property bool showAccountSearch: accountCount > 5

    readonly property var visibleAccounts: {
        var list = accountsPage.otherAccounts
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

    readonly property var selectedAccount: accountFor(selectedUsername)
    readonly property bool detailOpen: selectedUsername.length > 0 && selectedAccount !== null

    // Exactly one manage panel is open. The openers below clear the others,
    // so a password form and a delete confirmation cannot coexist.
    readonly property bool manageOpen: logoutOpen || manageTarget.length > 0
    readonly property string manageAction: logoutOpen
        ? "logout"
        : (passwdTarget.length > 0
           ? "password"
           : (deleteTarget.length > 0 ? "delete" : pendingAction))
    readonly property string manageTarget: passwdTarget.length > 0
        ? passwdTarget
        : (deleteTarget.length > 0 ? deleteTarget : pendingTarget)
    readonly property bool manageDestructive: manageAction === "delete"
        || manageAction === "disable"

    // Clearing the filter when the search field goes away keeps a stale query
    // from silently hiding rows behind a hidden control. The field is cleared
    // explicitly because typing breaks a binding on its text alias.
    onShowAccountSearchChanged: {
        if (!showAccountSearch) {
            accountFilter = ""
            accountSearchField.text = ""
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

    // True when the helper would accept a role, enabled or delete change if it
    // were not already busy. Keeping busy out of this guard lets the page draw
    // an available action disabled during a run instead of making it vanish.
    function accountEditable(account) {
        if (!account) return false
        return SettingsCtrl.currentUserIsAdmin && SettingsCtrl.accountStatusKnown
                && !account.isCurrent && !account.isPrimary && !account.customSudo
                && !isLastAdmin(account)
    }

    // One guard for role, enable/disable and delete, so a row action and an
    // open panel cannot disagree about whether the helper would accept the
    // change.
    function canChangeAccount(account) {
        return accountEditable(account) && !SettingsCtrl.userActionBusy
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
        return account.isAdmin ? qsTranslate("FinnOS", "Admin")
                               : qsTranslate("FinnOS", "Standard")
    }

    function avatarColorFor(account) {
        if (!account) return FinnTheme.avatarColor
        return account.avatarColor && account.avatarColor.length > 0
                ? account.avatarColor : FinnTheme.avatarColor
    }

    function identityLineFor(account) {
        if (!account) return ""
        return "@" + account.username
                + (account.homeDir && account.homeDir.length > 0
                   ? " · " + account.homeDir : "")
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

    // The one sentence that explains why the detail panel offers fewer actions
    // than the account's name suggests. An empty string means every action is
    // available.
    function detailNote() {
        var account = accountsPage.selectedAccount
        if (!account) return ""
        if (!SettingsCtrl.currentUserIsAdmin) {
            return qsTranslate("FinnOS", "Only an administrator can change this account.")
        }
        if (!SettingsCtrl.accountStatusKnown) {
            return qsTranslate("FinnOS", "Role and status changes are locked until the account status is unlocked.")
        }
        if (account.isPrimary) {
            return qsTranslate("FinnOS", "The primary account cannot be changed here.")
        }
        if (account.customSudo) {
            return qsTranslate("FinnOS", "This account has a custom sudo rule; its role cannot be changed here.")
        }
        if (isLastAdmin(account)) {
            return qsTranslate("FinnOS", "The last enabled administrator cannot be demoted, disabled or removed.")
        }
        return ""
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
        if (manageAction === "logout") {
            var me = accountsPage.currentAccount
            return qsTranslate("FinnOS", "Log out of %1?")
                    .arg(me ? me.displayName : SettingsCtrl.currentUser)
        }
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
        if (manageAction === "logout") return qsTranslate("FinnOS", "Log out")
        if (manageAction === "password") return qsTranslate("FinnOS", "Save password")
        if (manageAction === "delete") return qsTranslate("FinnOS", "Remove")
        if (manageAction === "disable") return qsTranslate("FinnOS", "Disable")
        if (manageAction === "enable") return qsTranslate("FinnOS", "Enable")
        return pendingRoleIsAdmin ? qsTranslate("FinnOS", "Make admin")
                                  : qsTranslate("FinnOS", "Make standard")
    }

    function manageConfirmVariant() {
        if (manageAction === "logout" || manageDestructive) return "danger"
        return "primary"
    }

    // Every panel confirms through the same guard its opener used, so a role
    // change that became unsafe while the panel was open (the target became
    // the last administrator, the status went hidden) cannot be sent.
    function manageConfirmEnabled() {
        if (SettingsCtrl.userActionBusy) return false
        if (manageAction === "logout") return true
        if (manageAction === "password") return passwordChangeAllowed(accountFor(passwdTarget))
        if (manageAction === "delete") return canChangeAccount(accountFor(deleteTarget))
        if (manageAction === "role" || manageAction === "enable" || manageAction === "disable") {
            return canChangeAccount(accountFor(pendingTarget))
        }
        return false
    }

    // ---- selection -----------------------------------------------------

    function selectAccount(username) {
        if (username === selectedUsername) return
        accountsPage.selectedUsername = username
        // A form opened for the previous row must not act on the new one.
        accountsPage.closeManagePanel()
        accountsPage.revealDetail()
    }

    function clearSelection() {
        accountsPage.selectedUsername = ""
        accountsPage.closeManagePanel()
    }

    // Closing the reveal also drops the typed administrator password, so a
    // hidden field never keeps it.
    function closeUnlockForm() {
        accountsPage.unlockOpen = false
        unlockPassword.text = ""
    }

    // Escape closes the topmost form first, then the detail panel. The
    // window-wide Shortcut below is only enabled while this page is visible.
    function closeTopPanel() {
        if (manageOpen) {
            closeManagePanel()
        } else if (unlockOpen) {
            closeUnlockForm()
        } else if (showAddForm) {
            closeAddPanel()
        } else if (detailOpen) {
            clearSelection()
        }
    }

    // ---- opening and closing ------------------------------------------

    function openAddPanel() {
        if (!SettingsCtrl.currentUserIsAdmin) return
        accountsPage.selectedUsername = ""
        accountsPage.closeUnlockForm()
        accountsPage.passwdTarget = ""
        accountsPage.deleteTarget = ""
        accountsPage.closePendingForm()
        accountsPage.logoutOpen = false
        accountsPage.pendingCreate = ""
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
        accountsPage.closeUnlockForm()
        accountsPage.deleteTarget = ""
        accountsPage.closePendingForm()
        accountsPage.logoutOpen = false
        // The signed-in card's action is not about the selected row, so the
        // detail must not sit above a form for a different account.
        if (username !== accountsPage.selectedUsername) accountsPage.selectedUsername = ""
        accountsPage.passwdTarget = username
        pwNewInput.text = ""
        pwMustChange.checked = false
    }

    function openRoleForm(account) {
        if (!canChangeAccount(account)) return
        accountsPage.showAddForm = false
        accountsPage.closeUnlockForm()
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
        accountsPage.closeUnlockForm()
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
        accountsPage.closeUnlockForm()
        accountsPage.passwdTarget = ""
        accountsPage.closePendingForm()
        accountsPage.logoutOpen = false
        accountsPage.deleteTarget = account.username
        delRemoveHome.checked = false
        manageAdminPw.text = ""
    }

    function openLogoutPanel() {
        accountsPage.selectedUsername = ""
        accountsPage.showAddForm = false
        accountsPage.closeUnlockForm()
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
        accountsPage.logoutOpen = false
        pwNewInput.text = ""
        pwMustChange.checked = false
        delRemoveHome.checked = false
        manageAdminPw.text = ""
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
        if (manageAction === "logout") {
            accountsPage.closeManagePanel()
            SettingsCtrl.logOut()
            return
        }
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
            // A selected row whose account left the list must not keep a
            // detail panel pointing at nothing.
            if (accountsPage.selectedUsername.length > 0
                    && accountsPage.accountFor(accountsPage.selectedUsername) === null) {
                accountsPage.selectedUsername = ""
            }
            // The banner disappears once the status is known; a reveal it had
            // already opened must not stay half-open behind it.
            if (SettingsCtrl.accountStatusKnown) accountsPage.closeUnlockForm()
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

    // Escape closes an open panel without reaching the Settings shell. The
    // Shortcut is enabled only while this page is visible and something is
    // actually open, so it never swallows Escape on another page.
    Shortcut {
        sequence: "Escape"
        enabled: accountsPage.visible && (accountsPage.manageOpen
                                          || accountsPage.unlockOpen
                                          || accountsPage.showAddForm
                                          || accountsPage.detailOpen)
        onActivated: accountsPage.closeTopPanel()
    }

    // ====================================================================
    // 1. Page header: the primary Add user action and a quiet refresh.
    // ====================================================================
    Item {
        x: accountsPage.inset
        width: accountsPage.contentWidth
        height: 32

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
                implicitHeight: 32
                enabled: !SettingsCtrl.userActionBusy
                         && !accountsPage.showAddForm && !accountsPage.manageOpen
                onClicked: accountsPage.openAddPanel()
            }

            FinnIconButton {
                iconName: "refresh"
                tooltipText: qsTranslate("FinnOS", "Refresh")
                buttonSize: 32
                iconSize: 16
                enabled: !SettingsCtrl.userActionBusy
                Accessible.name: qsTranslate("FinnOS", "Refresh")
                Accessible.role: Accessible.Button
                onClicked: SettingsCtrl.refreshUsers()
            }
        }
    }

    // ====================================================================
    // 2. Add panel: one panel, One account or Many accounts.
    // ====================================================================
    FinnSquircle {
        x: accountsPage.inset
        width: accountsPage.contentWidth
        visible: accountsPage.showAddForm
        height: addCol.implicitHeight
        radius: FinnTheme.radiusMd
        color: accountsPage.groupBg
        borderColor: accountsPage.groupBorder
        borderWidth: 1
        specularRim: false

        Column {
            id: addCol
            width: parent.width
            spacing: 0

            Item {
                width: parent.width
                height: 44

                Text {
                    x: 12
                    anchors.verticalCenter: parent.verticalCenter
                    text: qsTranslate("FinnOS", "Add account")
                    color: FinnTheme.ink
                    font.family: FinnTheme.fontFamily
                    font.pixelSize: 14
                    font.weight: Font.Medium
                }

                Row {
                    anchors.right: parent.right
                    anchors.rightMargin: 8
                    anchors.verticalCenter: parent.verticalCenter
                    spacing: 2

                    FinnButton {
                        text: qsTranslate("FinnOS", "One account")
                        checked: accountsPage.addMode === "single"
                        implicitHeight: 32
                        onClicked: {
                            accountsPage.addMode = "single"
                            accountsPage.previewRows = []
                        }
                    }

                    FinnButton {
                        text: qsTranslate("FinnOS", "Many accounts")
                        checked: accountsPage.addMode === "many"
                        implicitHeight: 32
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
                height: Math.max(48, swatchFlow.implicitHeight + 12)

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
                        font.pixelSize: 12
                        font.weight: Font.Normal
                        anchors.verticalCenter: parent.verticalCenter
                    }
                }

                Flow {
                    id: swatchFlow
                    anchors.right: parent.right
                    anchors.rightMargin: 10
                    anchors.verticalCenter: parent.verticalCenter
                    // Eight 32 px targets and seven 4 px gaps: keep the whole
                    // palette on one row instead of wrapping the last colour.
                    width: Math.min(284, Math.max(140, parent.width - 160))
                    spacing: 4

                    Repeater {
                        model: FinnTheme.avatarPresets
                        delegate: Item {
                            // The 32 px item is the touch target; the painted
                            // swatch stays at the size of an avatar facet.
                            width: 32
                            height: 32
                            readonly property bool selected: accountsPage.newAvatarColor === modelData.id

                            Rectangle {
                                anchors.centerIn: parent
                                width: 24
                                height: 24
                                radius: width / 2
                                color: "transparent"
                                border.width: parent.selected ? 1.5 : (newSwatchMa.containsMouse ? 1.0 : 0)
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
                height: 44

                Text {
                    x: 12
                    anchors.verticalCenter: parent.verticalCenter
                    text: qsTranslate("FinnOS", "Full name")
                    color: FinnTheme.ink
                    font.family: FinnTheme.fontFamily
                    font.pixelSize: 12
                    font.weight: Font.Normal
                }

                FinnSquircle {
                    readonly property bool focused: addFullName.activeFocus
                    anchors.right: parent.right
                    anchors.rightMargin: 12
                    anchors.verticalCenter: parent.verticalCenter
                    width: Math.min(300, Math.max(120, parent.width * 0.6))
                    height: 32
                    radius: 6
                    color: FinnTheme.surfaceInput
                    borderColor: focused ? FinnTheme.accent : FinnTheme.hair
                    borderWidth: 1
                    specularRim: false

                    TextInput {
                        id: addFullName
                        objectName: "addFullName"
                        anchors.fill: parent
                        anchors.leftMargin: 8
                        anchors.rightMargin: 8
                        verticalAlignment: TextInput.AlignVCenter
                        selectByMouse: true
                        color: FinnTheme.ink
                        selectionColor: FinnTheme.accent
                        selectedTextColor: FinnTheme.fill
                        font.family: FinnTheme.fontFamily
                        font.pixelSize: 12
                        clip: true

                        Text {
                            anchors.left: parent.left
                            anchors.right: parent.right
                            anchors.verticalCenter: parent.verticalCenter
                            text: qsTranslate("FinnOS", "e.g. Alex Rivera")
                            color: FinnTheme.mute
                            font: parent.font
                            elide: Text.ElideRight
                            visible: parent.text.length === 0
                        }

                        MouseArea {
                            anchors.fill: parent
                            acceptedButtons: Qt.RightButton
                            onPressed: function(mouse) {
                                mouse.accepted = true
                                addFullName.forceActiveFocus()
                                var w = accountsPage.Window.window
                                if (!w || typeof w.textContextMenuItems !== "function") return
                                w.showContextMenuFor(this, mouse.x, mouse.y,
                                    w.textContextMenuItems(addFullName), function(act) {
                                        w.handleTextContextAction(act, addFullName)
                                    })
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
                height: 44

                Text {
                    x: 12
                    anchors.verticalCenter: parent.verticalCenter
                    text: qsTranslate("FinnOS", "Username")
                    color: FinnTheme.ink
                    font.family: FinnTheme.fontFamily
                    font.pixelSize: 12
                    font.weight: Font.Normal
                }

                FinnSquircle {
                    readonly property bool focused: addUsername.activeFocus
                    anchors.right: parent.right
                    anchors.rightMargin: 12
                    anchors.verticalCenter: parent.verticalCenter
                    width: Math.min(300, Math.max(120, parent.width * 0.6))
                    height: 32
                    radius: 6
                    color: FinnTheme.surfaceInput
                    borderColor: focused ? FinnTheme.accent : FinnTheme.hair
                    borderWidth: 1
                    specularRim: false

                    TextInput {
                        id: addUsername
                        objectName: "addUsername"
                        anchors.fill: parent
                        anchors.leftMargin: 8
                        anchors.rightMargin: 8
                        verticalAlignment: TextInput.AlignVCenter
                        selectByMouse: true
                        color: FinnTheme.ink
                        selectionColor: FinnTheme.accent
                        selectedTextColor: FinnTheme.fill
                        font.family: FinnTheme.fontFamily
                        font.pixelSize: 12
                        clip: true

                        Text {
                            anchors.left: parent.left
                            anchors.right: parent.right
                            anchors.verticalCenter: parent.verticalCenter
                            text: qsTranslate("FinnOS", "lowercase, no spaces")
                            color: FinnTheme.mute
                            font: parent.font
                            elide: Text.ElideRight
                            visible: parent.text.length === 0
                        }

                        MouseArea {
                            anchors.fill: parent
                            acceptedButtons: Qt.RightButton
                            onPressed: function(mouse) {
                                mouse.accepted = true
                                addUsername.forceActiveFocus()
                                var w = accountsPage.Window.window
                                if (!w || typeof w.textContextMenuItems !== "function") return
                                w.showContextMenuFor(this, mouse.x, mouse.y,
                                    w.textContextMenuItems(addUsername), function(act) {
                                        w.handleTextContextAction(act, addUsername)
                                    })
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
                height: 44

                Text {
                    x: 12
                    anchors.verticalCenter: parent.verticalCenter
                    text: qsTranslate("FinnOS", "Password")
                    color: FinnTheme.ink
                    font.family: FinnTheme.fontFamily
                    font.pixelSize: 12
                    font.weight: Font.Normal
                }

                FinnSquircle {
                    readonly property bool focused: addPassword.activeFocus
                    anchors.right: parent.right
                    anchors.rightMargin: 12
                    anchors.verticalCenter: parent.verticalCenter
                    width: Math.min(300, Math.max(120, parent.width * 0.6))
                    height: 32
                    radius: 6
                    color: FinnTheme.surfaceInput
                    borderColor: focused ? FinnTheme.accent : FinnTheme.hair
                    borderWidth: 1
                    specularRim: false

                    TextInput {
                        id: addPassword
                        objectName: "addPassword"
                        anchors.fill: parent
                        anchors.leftMargin: 8
                        anchors.rightMargin: 8
                        verticalAlignment: TextInput.AlignVCenter
                        selectByMouse: true
                        echoMode: TextInput.Password
                        color: FinnTheme.ink
                        selectionColor: FinnTheme.accent
                        selectedTextColor: FinnTheme.fill
                        font.family: FinnTheme.fontFamily
                        font.pixelSize: 12
                        clip: true

                        Text {
                            anchors.left: parent.left
                            anchors.right: parent.right
                            anchors.verticalCenter: parent.verticalCenter
                            text: qsTranslate("FinnOS", "Optional (generated if empty)")
                            color: FinnTheme.mute
                            font: parent.font
                            elide: Text.ElideRight
                            visible: parent.text.length === 0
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
                height: 44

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
                    objectName: "addIsAdmin"
                    anchors.right: parent.right
                    anchors.rightMargin: 10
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
                height: 44

                Text {
                    x: 12
                    anchors.verticalCenter: parent.verticalCenter
                    text: qsTranslate("FinnOS", "Admin password")
                    color: FinnTheme.ink
                    font.family: FinnTheme.fontFamily
                    font.pixelSize: 12
                    font.weight: Font.Normal
                }

                FinnSquircle {
                    readonly property bool focused: addAdminPw.activeFocus
                    anchors.right: parent.right
                    anchors.rightMargin: 12
                    anchors.verticalCenter: parent.verticalCenter
                    width: Math.min(300, Math.max(120, parent.width * 0.6))
                    height: 32
                    radius: 6
                    color: FinnTheme.surfaceInput
                    borderColor: focused ? FinnTheme.accent : FinnTheme.hair
                    borderWidth: 1
                    specularRim: false

                    TextInput {
                        id: addAdminPw
                        objectName: "addAdminPw"
                        anchors.fill: parent
                        anchors.leftMargin: 8
                        anchors.rightMargin: 8
                        verticalAlignment: TextInput.AlignVCenter
                        selectByMouse: true
                        echoMode: TextInput.Password
                        color: FinnTheme.ink
                        selectionColor: FinnTheme.accent
                        selectedTextColor: FinnTheme.fill
                        font.family: FinnTheme.fontFamily
                        font.pixelSize: 12
                        clip: true

                        Text {
                            anchors.left: parent.left
                            anchors.right: parent.right
                            anchors.verticalCenter: parent.verticalCenter
                            text: qsTranslate("FinnOS", "Required to authorize")
                            color: FinnTheme.mute
                            font: parent.font
                            elide: Text.ElideRight
                            visible: parent.text.length === 0
                        }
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
                height: 132

                FinnSquircle {
                    anchors.fill: parent
                    anchors.leftMargin: 12
                    anchors.rightMargin: 12
                    anchors.topMargin: 8
                    anchors.bottomMargin: 8
                    radius: 6
                    color: FinnTheme.surfaceInput
                    borderColor: manyText.activeFocus ? FinnTheme.accent : FinnTheme.hair
                    borderWidth: 1
                    specularRim: false
                }

                TextEdit {
                    id: manyText
                    objectName: "manyText"
                    anchors.fill: parent
                    anchors.leftMargin: 20
                    anchors.rightMargin: 20
                    anchors.topMargin: 14
                    anchors.bottomMargin: 14
                    wrapMode: TextEdit.Wrap
                    selectByMouse: true
                    persistentSelection: true
                    selectionColor: FinnTheme.withAlpha(FinnTheme.accent, 0.28)
                    selectedTextColor: FinnTheme.ink
                    color: FinnTheme.ink
                    font.family: FinnTheme.monoFontFamily
                    font.pixelSize: 11
                    onTextChanged: accountsPage.previewRows = SettingsCtrl.parseAccountRows(text)

                    MouseArea {
                        anchors.fill: parent
                        acceptedButtons: Qt.RightButton
                        onPressed: function(mouse) {
                            mouse.accepted = true
                            manyText.forceActiveFocus()
                            var w = accountsPage.Window.window
                            if (!w || typeof w.textContextMenuItems !== "function") return
                            w.showContextMenuFor(this, mouse.x, mouse.y,
                                w.textContextMenuItems(manyText), function(act) {
                                    w.handleTextContextAction(act, manyText)
                                })
                        }
                    }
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
                            width: Math.max(60, (previewCol.width - 24) * 0.32)
                            text: qsTranslate("FinnOS", "Username")
                            color: FinnTheme.mute
                            font.family: FinnTheme.fontFamily
                            font.pixelSize: 10
                            font.weight: Font.Medium
                            elide: Text.ElideRight
                        }

                        Text {
                            width: Math.max(50, (previewCol.width - 24) * 0.20)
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
                        height: previewRow.hasError ? 44 : 24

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
                                    font.pixelSize: 12
                                    elide: Text.ElideRight
                                }

                                Text {
                                    width: Math.max(60, previewRow.cellWidth * 0.32)
                                    text: "@" + modelData.username
                                    color: FinnTheme.mute
                                    font.family: FinnTheme.fontFamily
                                    font.pixelSize: 12
                                    elide: Text.ElideRight
                                }

                                Text {
                                    width: Math.max(50, previewRow.cellWidth * 0.20)
                                    text: modelData.isAdmin ? qsTranslate("FinnOS", "Admin")
                                                           : qsTranslate("FinnOS", "Standard")
                                    color: FinnTheme.dim
                                    font.family: FinnTheme.fontFamily
                                    font.pixelSize: 12
                                }
                            }

                            Text {
                                visible: previewRow.hasError
                                width: parent.width
                                text: previewRow.hasError ? modelData.error : ""
                                color: FinnTheme.danger
                                font.family: FinnTheme.fontFamily
                                font.pixelSize: 11
                                elide: Text.ElideRight
                            }
                        }
                    }
                }
            }

            Item {
                visible: accountsPage.addMode === "many" && accountsPage.previewErrorCount > 0
                width: parent.width
                height: 28

                Text {
                    x: 12
                    anchors.verticalCenter: parent.verticalCenter
                    text: qsTranslate("FinnOS", "%1 row(s) have an error").arg(accountsPage.previewErrorCount)
                    color: FinnTheme.danger
                    font.family: FinnTheme.fontFamily
                    font.pixelSize: 12
                }
            }

            Item {
                visible: accountsPage.addMode === "many" && SettingsCtrl.sudoPasswordRequired
                width: parent.width
                height: 44

                Text {
                    x: 12
                    anchors.verticalCenter: parent.verticalCenter
                    text: qsTranslate("FinnOS", "Admin password")
                    color: FinnTheme.ink
                    font.family: FinnTheme.fontFamily
                    font.pixelSize: 12
                    font.weight: Font.Normal
                }

                FinnSquircle {
                    readonly property bool focused: manyAdminPw.activeFocus
                    anchors.right: parent.right
                    anchors.rightMargin: 12
                    anchors.verticalCenter: parent.verticalCenter
                    width: Math.min(300, Math.max(120, parent.width * 0.6))
                    height: 32
                    radius: 6
                    color: FinnTheme.surfaceInput
                    borderColor: focused ? FinnTheme.accent : FinnTheme.hair
                    borderWidth: 1
                    specularRim: false

                    TextInput {
                        id: manyAdminPw
                        objectName: "manyAdminPw"
                        anchors.fill: parent
                        anchors.leftMargin: 8
                        anchors.rightMargin: 8
                        verticalAlignment: TextInput.AlignVCenter
                        selectByMouse: true
                        echoMode: TextInput.Password
                        color: FinnTheme.ink
                        selectionColor: FinnTheme.accent
                        selectedTextColor: FinnTheme.fill
                        font.family: FinnTheme.fontFamily
                        font.pixelSize: 12
                        clip: true

                        Text {
                            anchors.left: parent.left
                            anchors.right: parent.right
                            anchors.verticalCenter: parent.verticalCenter
                            text: qsTranslate("FinnOS", "Required to authorize")
                            color: FinnTheme.mute
                            font: parent.font
                            elide: Text.ElideRight
                            visible: parent.text.length === 0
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
                width: parent.width
                height: 52

                Row {
                    anchors.right: parent.right
                    anchors.rightMargin: 8
                    anchors.verticalCenter: parent.verticalCenter
                    spacing: 8

                    FinnButton {
                        text: qsTranslate("FinnOS", "Cancel")
                        implicitHeight: 32
                        onClicked: accountsPage.closeAddPanel()
                    }

                    FinnButton {
                        text: SettingsCtrl.userActionBusy
                              ? qsTranslate("FinnOS", "Creating...")
                              : (accountsPage.addMode === "single"
                                 ? qsTranslate("FinnOS", "Create")
                                 : qsTranslate("FinnOS", "Create accounts"))
                        variant: "primary"
                        implicitHeight: 32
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
    // 3. The generated passwords, kept until Hide or a new batch.
    // ====================================================================
    FinnSquircle {
        x: accountsPage.inset
        width: accountsPage.contentWidth
        visible: !accountsPage.resultsHidden && SettingsCtrl.importResults.length > 0
        height: resultsCol.implicitHeight
        radius: FinnTheme.radiusMd
        color: accountsPage.groupBg
        borderColor: accountsPage.groupBorder
        borderWidth: 1
        specularRim: false

        Column {
            id: resultsCol
            width: parent.width
            spacing: 0

            Item {
                width: parent.width
                // The actions wrap under the title when the window is narrow.
                height: Math.max(44, Math.max(resultsTitleRow.implicitHeight,
                                             resultsActions.implicitHeight) + 12)

                Row {
                    id: resultsTitleRow
                    x: 12
                    anchors.verticalCenter: parent.verticalCenter
                    spacing: 6

                    Text {
                        text: qsTranslate("FinnOS", "New accounts")
                        color: FinnTheme.ink
                        font.family: FinnTheme.fontFamily
                        font.pixelSize: 14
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

                Flow {
                    id: resultsActions
                    anchors.right: parent.right
                    anchors.rightMargin: 8
                    anchors.verticalCenter: parent.verticalCenter
                    width: Math.max(0, parent.width - resultsTitleRow.width - 32)
                    spacing: 6

                    FinnButton {
                        text: qsTranslate("FinnOS", "Copy CSV")
                        implicitHeight: 32
                        onClicked: SettingsCtrl.copyImportResults()
                    }

                    FinnButton {
                        text: qsTranslate("FinnOS", "Save CSV")
                        implicitHeight: 32
                        onClicked: SettingsCtrl.saveImportResults()
                    }

                    FinnButton {
                        text: qsTranslate("FinnOS", "Hide")
                        implicitHeight: 32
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
                height: 26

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
                        width: Math.max(50, (resultsCol.width - 24) * 0.18)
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
                    height: 30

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
                            font.pixelSize: 12
                            elide: Text.ElideRight
                        }

                        TextEdit {
                            id: resultPassword
                            // The generated password reaches the screen here and
                            // nowhere else: no toast, no log line. A read-only
                            // TextEdit is what lets the administrator select it.
                            width: Math.max(80, (resultsCol.width - 24) * 0.28)
                            height: 18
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
                            width: Math.max(50, (resultsCol.width - 24) * 0.18)
                            text: modelData.status
                            color: modelData.ok ? FinnTheme.success : FinnTheme.danger
                            font.family: FinnTheme.fontFamily
                            font.pixelSize: 12
                            elide: Text.ElideRight
                        }

                        Text {
                            visible: modelData.error && modelData.error.length > 0
                            text: modelData.error || ""
                            color: FinnTheme.danger
                            font.family: FinnTheme.fontFamily
                            font.pixelSize: 11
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
                height: 44

                Text {
                    anchors.left: parent.left
                    anchors.leftMargin: 12
                    anchors.right: parent.right
                    anchors.rightMargin: 12
                    anchors.verticalCenter: parent.verticalCenter
                    text: qsTranslate("FinnOS", "The passwords below stay until you choose Hide or start a new batch. Copy or save them now.")
                    color: FinnTheme.mute
                    font.family: FinnTheme.fontFamily
                    font.pixelSize: 10
                    wrapMode: Text.WordWrap
                }
            }
        }
    }

    // ====================================================================
    // 4. Account status banner: only while the helper's status is hidden.
    // ====================================================================
    FinnSquircle {
        x: accountsPage.inset
        width: accountsPage.contentWidth
        visible: SettingsCtrl.currentUserIsAdmin && !SettingsCtrl.accountStatusKnown
        height: statusCol.implicitHeight
        radius: FinnTheme.radiusMd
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
                height: Math.max(48, statusText.implicitHeight + 16)

                FinnIcon {
                    anchors.left: parent.left
                    anchors.leftMargin: 12
                    anchors.verticalCenter: parent.verticalCenter
                    name: "lock"
                    size: 16
                    tint: FinnTheme.warning
                }

                Text {
                    id: statusText
                    anchors.left: parent.left
                    anchors.leftMargin: 36
                    anchors.right: statusToggle.left
                    anchors.rightMargin: 12
                    anchors.verticalCenter: parent.verticalCenter
                    text: qsTranslate("FinnOS", "Account status is hidden. Enter the administrator password to manage roles and disabled accounts.")
                    color: FinnTheme.ink
                    font.family: FinnTheme.fontFamily
                    font.pixelSize: 12
                    font.weight: Font.Normal
                    wrapMode: Text.WordWrap
                }

                FinnButton {
                    id: statusToggle
                    anchors.right: parent.right
                    anchors.rightMargin: 10
                    anchors.verticalCenter: parent.verticalCenter
                    visible: !accountsPage.unlockOpen
                    text: qsTranslate("FinnOS", "Unlock")
                    implicitHeight: 32
                    enabled: !SettingsCtrl.userActionBusy
                    onClicked: {
                        // Two password forms at once would be one too many.
                        accountsPage.closeManagePanel()
                        accountsPage.unlockOpen = true
                        unlockPassword.forceActiveFocus()
                    }
                }
            }

            Item {
                visible: accountsPage.unlockOpen
                width: parent.width
                height: 48

                FinnSquircle {
                    readonly property bool focused: unlockPassword.activeFocus
                    anchors.left: parent.left
                    anchors.leftMargin: 36
                    anchors.right: unlockActions.left
                    anchors.rightMargin: 8
                    anchors.verticalCenter: parent.verticalCenter
                    height: 32
                    radius: 6
                    color: FinnTheme.surfaceInput
                    borderColor: focused ? FinnTheme.accent : FinnTheme.hair
                    borderWidth: 1
                    specularRim: false

                    TextInput {
                        id: unlockPassword
                        objectName: "unlockPassword"
                        anchors.fill: parent
                        anchors.leftMargin: 8
                        anchors.rightMargin: 8
                        verticalAlignment: TextInput.AlignVCenter
                        echoMode: TextInput.Password
                        color: FinnTheme.ink
                        selectionColor: FinnTheme.accent
                        selectedTextColor: FinnTheme.fill
                        font.family: FinnTheme.fontFamily
                        font.pixelSize: 12
                        clip: true
                        selectByMouse: true

                        Text {
                            anchors.left: parent.left
                            anchors.right: parent.right
                            anchors.verticalCenter: parent.verticalCenter
                            text: qsTranslate("FinnOS", "Admin password")
                            color: FinnTheme.mute
                            font: parent.font
                            elide: Text.ElideRight
                            visible: parent.text.length === 0
                        }
                    }
                }

                Row {
                    id: unlockActions
                    anchors.right: parent.right
                    anchors.rightMargin: 10
                    anchors.verticalCenter: parent.verticalCenter
                    spacing: 6

                    FinnButton {
                        text: qsTranslate("FinnOS", "Cancel")
                        implicitHeight: 32
                        onClicked: accountsPage.closeUnlockForm()
                    }

                    FinnButton {
                        text: qsTranslate("FinnOS", "Unlock")
                        implicitHeight: 32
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
    // 5. This account: a compact identity card, not a hero.
    // ====================================================================
    FinnSquircle {
        x: accountsPage.inset
        width: accountsPage.contentWidth
        height: identityCol.implicitHeight
        radius: FinnTheme.radiusMd
        color: accountsPage.groupBg
        borderColor: accountsPage.groupBorder
        borderWidth: 1
        specularRim: false

        Column {
            id: identityCol
            width: parent.width
            spacing: 0

            // An unreadable account list is shown as such; no identity is
            // invented to fill the card.
            Text {
                visible: !accountsPage.accountListKnown
                width: parent.width
                leftPadding: 14
                rightPadding: 14
                topPadding: 14
                bottomPadding: 14
                text: SettingsCtrl.accountListError
                      ? qsTranslate("FinnOS", "Could not read the account list")
                      : qsTranslate("FinnOS", "No accounts found on this machine")
                color: FinnTheme.dim
                font.family: FinnTheme.fontFamily
                font.pixelSize: 12
                font.weight: Font.Normal
                wrapMode: Text.WordWrap
            }

            Item {
                visible: accountsPage.accountListKnown
                width: parent.width
                height: 72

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
                        colorId: accountsPage.avatarColorFor(accountsPage.currentAccount)
                        anchors.verticalCenter: parent.verticalCenter
                    }

                    Column {
                        anchors.verticalCenter: parent.verticalCenter
                        width: Math.max(40, parent.width - 52)
                        spacing: 2

                        Text {
                            text: qsTranslate("FinnOS", "Signed in as")
                            color: FinnTheme.mute
                            font.family: FinnTheme.fontFamily
                            font.pixelSize: 11
                            font.weight: Font.Normal
                            elide: Text.ElideRight
                            width: parent.width
                        }

                        Row {
                            spacing: 6
                            width: parent.width

                            Text {
                                id: identityName
                                text: accountsPage.currentAccount?.displayName || ""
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
                                tone: (accountsPage.currentAccount?.isAdmin
                                       || accountsPage.currentAccount?.customSudo)
                                      ? "accent" : "neutral"
                                anchors.verticalCenter: parent.verticalCenter
                            }
                        }

                        Text {
                            text: accountsPage.identityLineFor(accountsPage.currentAccount)
                            color: FinnTheme.mute
                            font.family: FinnTheme.fontFamily
                            font.pixelSize: 12
                            font.weight: Font.Normal
                            elide: Text.ElideRight
                            width: parent.width
                        }
                    }
                }

                Column {
                    id: identityActions
                    anchors.right: parent.right
                    anchors.rightMargin: 8
                    anchors.verticalCenter: parent.verticalCenter
                    spacing: 4

                    FinnButton {
                        objectName: "signedInPassword"
                        // The helper only accepts password changes from an
                        // administrator, so a standard account is not offered one.
                        visible: SettingsCtrl.currentUserIsAdmin
                        text: qsTranslate("FinnOS", "Change password")
                        variant: "ghost"
                        implicitHeight: 32
                        enabled: !SettingsCtrl.userActionBusy
                        onClicked: accountsPage.openPasswordPanel(
                                       accountsPage.currentAccount.username)
                    }

                    FinnButton {
                        objectName: "signedInLogout"
                        // Signing out is not an administration action: every
                        // account gets it, and the page never closes itself.
                        text: qsTranslate("FinnOS", "Log out…")
                        variant: "ghost"
                        implicitHeight: 32
                        enabled: !SettingsCtrl.userActionBusy
                        onClicked: accountsPage.openLogoutPanel()
                    }
                }
            }

            FinnDivider {
                width: parent.width
            }

            Item {
                width: parent.width
                height: 44

                Text {
                    x: 12
                    anchors.verticalCenter: parent.verticalCenter
                    text: qsTranslate("FinnOS", "Avatar color")
                    color: FinnTheme.dim
                    font.family: FinnTheme.fontFamily
                    font.pixelSize: 12
                    font.weight: Font.Normal
                }

                Flow {
                    id: signedInSwatches
                    objectName: "signedInSwatches"
                    anchors.right: parent.right
                    anchors.rightMargin: 12
                    anchors.verticalCenter: parent.verticalCenter
                    // Eight 28 px targets and seven 4 px gaps fit in 252 px.
                    width: Math.min(260, Math.max(140, parent.width - 160))
                    spacing: 4

                    Repeater {
                        model: FinnTheme.avatarPresets
                        delegate: Item {
                            width: 28
                            height: 28
                            readonly property bool selected: accountsPage.currentAccount?.avatarColor === modelData.id

                            Rectangle {
                                anchors.centerIn: parent
                                width: 22
                                height: 22
                                radius: width / 2
                                color: "transparent"
                                border.width: parent.selected ? 1.5 : (signedInSwatchMa.containsMouse ? 1.0 : 0)
                                border.color: parent.selected ? FinnTheme.ink : FinnTheme.hair
                            }

                            Rectangle {
                                anchors.centerIn: parent
                                width: parent.selected ? 16 : 18
                                height: width
                                radius: width / 2
                                gradient: Gradient {
                                    GradientStop { position: 0.0; color: modelData.topColor }
                                    GradientStop { position: 1.0; color: modelData.bottomColor }
                                }
                            }

                            MouseArea {
                                id: signedInSwatchMa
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

    // ====================================================================
    // 6. Accounts: section header, optional filter, list or empty state.
    // ====================================================================
    Item {
        x: accountsPage.inset
        width: accountsPage.contentWidth
        height: 32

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
                    text: accountsPage.otherAccountCount
                    color: FinnTheme.mute
                    font.family: FinnTheme.fontFamily
                    font.pixelSize: 10
                    font.weight: Font.Medium
                }
            }
        }

        FinnSearchField {
            id: accountSearchField
            visible: accountsPage.showAccountSearch
            anchors.right: parent.right
            anchors.verticalCenter: parent.verticalCenter
            width: Math.min(180, Math.max(120, Math.floor(parent.width * 0.45)))
            height: 32
            fontSize: 11
            glassStyle: false
            placeholderText: qsTranslate("FinnOS", "Filter accounts")
            onTextEdited: (t) => accountsPage.accountFilter = t
        }
    }

    FinnSquircle {
        x: accountsPage.inset
        width: accountsPage.contentWidth
        visible: accountsPage.hasOtherAccounts
        height: listCol.implicitHeight
        radius: FinnTheme.radiusMd
        color: accountsPage.groupBg
        borderColor: accountsPage.groupBorder
        borderWidth: 1
        specularRim: false

        Column {
            id: listCol
            width: parent.width
            spacing: 0

            Repeater {
                model: accountsPage.hasOtherAccounts ? accountsPage.visibleAccounts : []

                delegate: Item {
                    id: accountRow
                    objectName: "accountRow"
                    width: listCol.width
                    height: 64
                    activeFocusOnTab: true

                    readonly property var account: modelData
                    readonly property bool selected: accountsPage.selectedUsername === modelData.username
                    readonly property bool isFirst: index === 0
                    readonly property bool isLast: index
                        === accountsPage.visibleAccounts.length - 1

                    Accessible.role: Accessible.Button
                    Accessible.name: qsTranslate("FinnOS", "Show details for %1")
                                     .arg(modelData.displayName)

                    Keys.onReturnPressed: accountsPage.selectAccount(modelData.username)
                    Keys.onSpacePressed: accountsPage.selectAccount(modelData.username)

                    // The fill follows the card's first and last corners so a
                    // selected row never paints a square patch over them.
                    FinnSquircle {
                        visible: accountRow.selected || rowMa.containsMouse
                        anchors.fill: parent
                        anchors.leftMargin: 1
                        anchors.rightMargin: 1
                        anchors.topMargin: accountRow.isFirst ? 1 : 0
                        anchors.bottomMargin: accountRow.isLast ? 1 : 0
                        radius: 0
                        topLeftRadius: accountRow.isFirst ? 7 : 0
                        topRightRadius: accountRow.isFirst ? 7 : 0
                        bottomLeftRadius: accountRow.isLast ? 7 : 0
                        bottomRightRadius: accountRow.isLast ? 7 : 0
                        borderWidth: 0
                        specularRim: false
                        color: accountRow.selected ? FinnTheme.tileOn
                                                   : FinnTheme.surfaceHover
                    }

                    FinnFocusRing {
                        objectName: "rowFocusRing"
                        shown: accountRow.activeFocus
                        radiusValue: accountRow.isFirst || accountRow.isLast ? 7 : 0
                        ringWidth: 2
                    }

                    MouseArea {
                        id: rowMa
                        anchors.fill: parent
                        hoverEnabled: true
                        acceptedButtons: Qt.LeftButton
                        cursorShape: Qt.PointingHandCursor
                        onClicked: {
                            accountRow.forceActiveFocus()
                            accountsPage.selectAccount(modelData.username)
                        }
                    }

                    Row {
                        anchors.left: parent.left
                        anchors.leftMargin: 12
                        anchors.right: rowChevron.left
                        anchors.rightMargin: 8
                        anchors.verticalCenter: parent.verticalCenter
                        spacing: 12

                        FinnAvatar {
                            width: 36
                            height: 36
                            colorId: accountsPage.avatarColorFor(modelData)
                            anchors.verticalCenter: parent.verticalCenter
                        }

                        Column {
                            anchors.verticalCenter: parent.verticalCenter
                            width: Math.max(40, parent.width - 48)
                            spacing: 2

                            Row {
                                spacing: 5
                                width: parent.width

                                Text {
                                    id: rowName
                                    text: modelData.displayName
                                    color: FinnTheme.ink
                                    font.family: FinnTheme.fontFamily
                                    font.pixelSize: 14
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
                                text: accountsPage.identityLineFor(modelData)
                                color: FinnTheme.mute
                                font.family: FinnTheme.fontFamily
                                font.pixelSize: 12
                                font.weight: Font.Normal
                                elide: Text.ElideRight
                                width: parent.width
                            }
                        }
                    }

                    // A calm list row carries no inline actions; the trailing
                    // chevron says the row opens its detail panel.
                    FinnIcon {
                        id: rowChevron
                        anchors.right: parent.right
                        anchors.rightMargin: 12
                        anchors.verticalCenter: parent.verticalCenter
                        name: "chevron-right"
                        size: 16
                        tint: accountRow.selected ? FinnTheme.on : FinnTheme.mute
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
                visible: accountsPage.hasOtherAccounts
                         && accountsPage.visibleAccounts.length === 0
                width: parent.width
                height: 64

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

    // Empty state: one quiet card, no second Add action. The header keeps the
    // page's single primary action.
    FinnSquircle {
        x: accountsPage.inset
        width: accountsPage.contentWidth
        visible: !accountsPage.hasOtherAccounts
        height: emptyState.implicitHeight
        radius: FinnTheme.radiusMd
        color: accountsPage.groupBg
        borderColor: accountsPage.groupBorder
        borderWidth: 1
        specularRim: false

        FinnEmptyState {
            id: emptyState
            anchors.fill: parent
            iconName: "user"
            headline: qsTranslate("FinnOS", "No other accounts yet")
            description: qsTranslate("FinnOS", "Add a second account for someone else who uses this device.")
            // Explanatory only: FinnEmptyState hard-codes a primary button, so
            // an action here would draw the page's second Add user.
            actionText: ""
        }
    }

    // ====================================================================
    // 7. Detail: the selected account's identity and every allowed action.
    // ====================================================================
    FinnSquircle {
        x: accountsPage.inset
        width: accountsPage.contentWidth
        visible: accountsPage.detailOpen
        height: detailCol.implicitHeight
        radius: FinnTheme.radiusMd
        color: accountsPage.groupBg
        borderColor: accountsPage.groupBorder
        borderWidth: 1
        specularRim: false

        Column {
            id: detailCol
            width: parent.width
            spacing: 0

            Item {
                width: parent.width
                height: 64

                Row {
                    anchors.left: parent.left
                    anchors.leftMargin: 12
                    anchors.right: detailClose.left
                    anchors.rightMargin: 12
                    anchors.verticalCenter: parent.verticalCenter
                    spacing: 12

                    FinnAvatar {
                        width: 36
                        height: 36
                        colorId: accountsPage.avatarColorFor(accountsPage.selectedAccount)
                        anchors.verticalCenter: parent.verticalCenter
                    }

                    Column {
                        anchors.verticalCenter: parent.verticalCenter
                        width: Math.max(40, parent.width - 48)
                        spacing: 2

                        Row {
                            spacing: 5
                            width: parent.width

                            Text {
                                id: detailName
                                text: accountsPage.selectedAccount
                                      ? accountsPage.selectedAccount.displayName : ""
                                color: FinnTheme.ink
                                font.family: FinnTheme.fontFamily
                                font.pixelSize: 14
                                font.weight: Font.Normal
                                elide: Text.ElideRight
                                width: Math.max(0, Math.min(implicitWidth,
                                                             parent.width - detailBadges.width - 5))
                                anchors.verticalCenter: parent.verticalCenter
                            }

                            Row {
                                id: detailBadges
                                spacing: 4
                                anchors.verticalCenter: parent.verticalCenter

                                FinnBadge {
                                    visible: accountsPage.selectedAccount !== null
                                    text: accountsPage.roleLabelFor(accountsPage.selectedAccount)
                                    tone: (accountsPage.selectedAccount
                                           && (accountsPage.selectedAccount.isAdmin
                                               || accountsPage.selectedAccount.customSudo))
                                          ? "accent" : "neutral"
                                }

                                FinnBadge {
                                    visible: accountsPage.selectedAccount !== null
                                             && accountsPage.selectedAccount.enabled === false
                                    text: qsTranslate("FinnOS", "Disabled")
                                    tone: "danger"
                                }
                            }
                        }

                        Text {
                            text: accountsPage.selectedAccount
                                  ? accountsPage.identityLineFor(accountsPage.selectedAccount) : ""
                            color: FinnTheme.mute
                            font.family: FinnTheme.fontFamily
                            font.pixelSize: 12
                            font.weight: Font.Normal
                            elide: Text.ElideRight
                            width: parent.width
                        }
                    }
                }

                FinnIconButton {
                    id: detailClose
                    objectName: "detailClose"
                    anchors.right: parent.right
                    anchors.rightMargin: 8
                    anchors.verticalCenter: parent.verticalCenter
                    iconName: "x"
                    buttonSize: 32
                    iconSize: 14
                    tooltipText: qsTranslate("FinnOS", "Close")
                    Accessible.name: qsTranslate("FinnOS", "Close")
                    Accessible.role: Accessible.Button
                    onClicked: accountsPage.clearSelection()
                }

                FinnDivider {
                    anchors.bottom: parent.bottom
                    anchors.left: parent.left
                    anchors.right: parent.right
                }
            }

            Item {
                // While a manage form is open its buttons are the only
                // actions on screen; the detail keeps the identity as context.
                visible: !accountsPage.manageOpen
                width: parent.width
                height: detailActions.implicitHeight + 24

                Column {
                    id: detailActions
                    x: 12
                    width: parent.width - 24
                    anchors.verticalCenter: parent.verticalCenter
                    spacing: 8

                    Flow {
                        width: parent.width
                        spacing: 8

                        FinnButton {
                            objectName: "detailRole"
                            visible: accountsPage.accountEditable(accountsPage.selectedAccount)
                            text: accountsPage.selectedAccount
                                  && accountsPage.selectedAccount.isAdmin
                                  ? qsTranslate("FinnOS", "Make standard")
                                  : qsTranslate("FinnOS", "Make admin")
                            implicitHeight: 32
                            enabled: !SettingsCtrl.userActionBusy
                            onClicked: accountsPage.openRoleForm(
                                           accountsPage.selectedAccount)
                        }

                        FinnButton {
                            objectName: "detailEnabled"
                            visible: accountsPage.accountEditable(accountsPage.selectedAccount)
                            text: accountsPage.selectedAccount
                                  && accountsPage.selectedAccount.enabled === false
                                  ? qsTranslate("FinnOS", "Enable")
                                  : qsTranslate("FinnOS", "Disable")
                            implicitHeight: 32
                            enabled: !SettingsCtrl.userActionBusy
                            onClicked: accountsPage.openEnabledForm(
                                           accountsPage.selectedAccount)
                        }

                        FinnButton {
                            objectName: "detailPassword"
                            visible: accountsPage.passwordChangeAllowed(
                                         accountsPage.selectedAccount)
                            text: qsTranslate("FinnOS", "Change password")
                            implicitHeight: 32
                            enabled: !SettingsCtrl.userActionBusy
                            onClicked: accountsPage.openPasswordPanel(
                                           accountsPage.selectedAccount
                                           ? accountsPage.selectedAccount.username : "")
                        }

                        FinnButton {
                            objectName: "detailRemove"
                            visible: accountsPage.accountEditable(accountsPage.selectedAccount)
                            text: qsTranslate("FinnOS", "Remove")
                            variant: "ghost"
                            implicitHeight: 32
                            enabled: !SettingsCtrl.userActionBusy
                            onClicked: accountsPage.openDeletePanel(
                                           accountsPage.selectedAccount)
                        }
                    }

                    Text {
                        visible: accountsPage.detailNote().length > 0
                        width: parent.width
                        text: accountsPage.detailNote()
                        color: FinnTheme.mute
                        font.family: FinnTheme.fontFamily
                        font.pixelSize: 11
                        font.weight: Font.Normal
                        wrapMode: Text.WordWrap
                    }
                }
            }
        }
    }

    // ====================================================================
    // 8. Manage panel: password, role, enable/disable, remove or log out.
    // ====================================================================
    FinnSquircle {
        x: accountsPage.inset
        width: accountsPage.contentWidth
        visible: accountsPage.manageOpen
        height: manageCol.implicitHeight
        radius: FinnTheme.radiusMd
        color: accountsPage.groupBg
        borderColor: accountsPage.manageDestructive ? FinnTheme.danger
                                                    : accountsPage.groupBorder
        borderWidth: 1
        specularRim: false

        Column {
            id: manageCol
            width: parent.width
            spacing: 0

            Item {
                width: parent.width
                height: Math.max(48, manageHeading.implicitHeight + 16)

                Text {
                    id: manageHeading
                    anchors.left: parent.left
                    anchors.leftMargin: 12
                    anchors.verticalCenter: parent.verticalCenter
                    anchors.right: parent.right
                    anchors.rightMargin: 12
                    text: accountsPage.manageTitle()
                    color: accountsPage.manageDestructive ? FinnTheme.danger : FinnTheme.ink
                    font.family: FinnTheme.fontFamily
                    font.pixelSize: 14
                    font.weight: Font.Medium
                    wrapMode: Text.WordWrap
                }

                FinnDivider {
                    anchors.bottom: parent.bottom
                    anchors.left: parent.left
                    anchors.right: parent.right
                }
            }

            // One sentence per action, so the confirmation says what changes.
            Item {
                visible: accountsPage.manageAction === "role"
                         || accountsPage.manageAction === "disable"
                         || accountsPage.manageAction === "delete"
                         || accountsPage.manageAction === "logout"
                width: parent.width
                height: Math.max(32, manageExplanation.implicitHeight + 16)

                Text {
                    id: manageExplanation
                    anchors.left: parent.left
                    anchors.leftMargin: 12
                    anchors.verticalCenter: parent.verticalCenter
                    anchors.right: parent.right
                    anchors.rightMargin: 12
                    text: {
                        if (accountsPage.manageAction === "role") {
                            return qsTranslate("FinnOS", "Administrators can change settings and install software.")
                        }
                        if (accountsPage.manageAction === "disable") {
                            return qsTranslate("FinnOS", "A disabled account cannot sign in. Its home folder and files are kept.")
                        }
                        if (accountsPage.manageAction === "delete") {
                            return qsTranslate("FinnOS", "The account cannot sign in afterwards. Its home folder is kept unless you also delete it.")
                        }
                        if (accountsPage.manageAction === "logout") {
                            return qsTranslate("FinnOS", "Every running app will close.")
                        }
                        return ""
                    }
                    color: accountsPage.manageAction === "disable"
                           ? FinnTheme.danger : FinnTheme.dim
                    font.family: FinnTheme.fontFamily
                    font.pixelSize: 11
                    font.weight: Font.Normal
                    wrapMode: Text.WordWrap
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
                height: 44

                Text {
                    x: 12
                    anchors.verticalCenter: parent.verticalCenter
                    text: qsTranslate("FinnOS", "New password")
                    color: FinnTheme.ink
                    font.family: FinnTheme.fontFamily
                    font.pixelSize: 12
                    font.weight: Font.Normal
                }

                FinnSquircle {
                    readonly property bool focused: pwNewInput.activeFocus
                    anchors.right: parent.right
                    anchors.rightMargin: 12
                    anchors.verticalCenter: parent.verticalCenter
                    width: Math.min(260, Math.max(120, parent.width * 0.55))
                    height: 32
                    radius: 6
                    color: FinnTheme.surfaceInput
                    borderColor: focused ? FinnTheme.accent : FinnTheme.hair
                    borderWidth: 1
                    specularRim: false

                    TextInput {
                        id: pwNewInput
                        objectName: "pwNewInput"
                        anchors.fill: parent
                        anchors.leftMargin: 8
                        anchors.rightMargin: 8
                        verticalAlignment: TextInput.AlignVCenter
                        selectByMouse: true
                        echoMode: TextInput.Password
                        color: FinnTheme.ink
                        selectionColor: FinnTheme.accent
                        selectedTextColor: FinnTheme.fill
                        font.family: FinnTheme.fontFamily
                        font.pixelSize: 12
                        clip: true

                        Text {
                            anchors.left: parent.left
                            anchors.right: parent.right
                            anchors.verticalCenter: parent.verticalCenter
                            text: qsTranslate("FinnOS", "Enter new password")
                            color: FinnTheme.mute
                            font: parent.font
                            elide: Text.ElideRight
                            visible: parent.text.length === 0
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
                visible: accountsPage.manageAction === "password"
                width: parent.width
                height: 44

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
                    objectName: "pwMustChange"
                    anchors.right: parent.right
                    anchors.rightMargin: 10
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
                height: 44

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
                    objectName: "delRemoveHome"
                    anchors.right: parent.right
                    anchors.rightMargin: 10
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
                         && accountsPage.manageAction !== "logout"
                width: parent.width
                height: 44

                Text {
                    x: 12
                    anchors.verticalCenter: parent.verticalCenter
                    text: qsTranslate("FinnOS", "Admin password")
                    color: FinnTheme.ink
                    font.family: FinnTheme.fontFamily
                    font.pixelSize: 12
                    font.weight: Font.Normal
                }

                FinnSquircle {
                    readonly property bool focused: manageAdminPw.activeFocus
                    anchors.right: parent.right
                    anchors.rightMargin: 12
                    anchors.verticalCenter: parent.verticalCenter
                    width: Math.min(260, Math.max(120, parent.width * 0.55))
                    height: 32
                    radius: 6
                    color: FinnTheme.surfaceInput
                    borderColor: focused ? FinnTheme.accent : FinnTheme.hair
                    borderWidth: 1
                    specularRim: false

                    TextInput {
                        id: manageAdminPw
                        objectName: "manageAdminPw"
                        anchors.fill: parent
                        anchors.leftMargin: 8
                        anchors.rightMargin: 8
                        verticalAlignment: TextInput.AlignVCenter
                        selectByMouse: true
                        echoMode: TextInput.Password
                        color: FinnTheme.ink
                        selectionColor: FinnTheme.accent
                        selectedTextColor: FinnTheme.fill
                        font.family: FinnTheme.fontFamily
                        font.pixelSize: 12
                        clip: true

                        Text {
                            anchors.left: parent.left
                            anchors.right: parent.right
                            anchors.verticalCenter: parent.verticalCenter
                            text: qsTranslate("FinnOS", "Required to authorize")
                            color: FinnTheme.mute
                            font: parent.font
                            elide: Text.ElideRight
                            visible: parent.text.length === 0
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
                width: parent.width
                height: 56

                Row {
                    anchors.right: parent.right
                    anchors.rightMargin: 8
                    anchors.verticalCenter: parent.verticalCenter
                    spacing: 8

                    FinnButton {
                        text: qsTranslate("FinnOS", "Cancel")
                        implicitHeight: 32
                        onClicked: accountsPage.closeManagePanel()
                    }

                    FinnButton {
                        text: accountsPage.manageConfirmLabel()
                        variant: accountsPage.manageConfirmVariant()
                        implicitHeight: 32
                        enabled: accountsPage.manageConfirmEnabled()
                        onClicked: accountsPage.confirmManage()
                    }
                }
            }
        }
    }
}
