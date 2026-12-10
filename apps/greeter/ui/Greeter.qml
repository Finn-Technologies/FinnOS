import QtQuick
import QtQuick.Window
import FinnUI 1.0

// finn-greeter: the machine's login surface.
//
// It is a client, not an authority. This window collects a credential and
// hands it to finn-login-auth through GreeterCtrl, which owns every decision:
// whether the password matches, whether a session may start, whether the
// account is locked. The five states below are GreeterCtrl's facts, never a
// guess about what the service would say:
//
//   Connecting  the service has not answered, or its list cannot be used;
//               there is nothing to sign in to
//   Accounts    the accounts that may sign in, one password field
//   Changing    the service demands a new password before it starts a session
//   Locked      too many attempts; the countdown is the service's own number
//   Starting    the session is starting and this process is about to be stopped
//
// Rows in GreeterCtrl.accounts are { username, displayName, avatar }, where
// avatar is a FinnTheme avatar preset id.
Window {
    id: win
    title: "FinnOS"
    width: 1280
    height: 800
    // A login screen owns the whole display: no title bar, no dock, no
    // launcher, and nothing behind it to see. FullScreen also shows the window,
    // so `visible` stays out of the way of Qt's one-visibility-property rule.
    visibility: Window.FullScreen
    flags: Qt.Window | Qt.FramelessWindowHint
    color: FinnTheme.surfaceCanvas

    Item {
        id: root
        anchors.fill: parent
        focus: true

        readonly property real cardWidth: Math.min(420, width - 48)
        // 72 px avatars with a 12 px gutter. Six per row is the ceiling; a
        // narrower display drops to fewer columns instead of clipping, and a
        // seventh account wraps to a second row.
        readonly property int avatarColumns: Math.max(1, Math.min(6,
            Math.floor((cardWidth - 48 + 12) / (72 + 12))))

        // Order matters: a missing service is never drawn as an empty account
        // list, because "nobody may sign in" and "nobody answered" are
        // different things. A running session start outranks the change prompt,
        // which outranks the lockout the countdown just cleared.
        readonly property string stage: {
            if (!GreeterCtrl.serviceAvailable) return "connecting"
            if (GreeterCtrl.sessionStarting) return "starting"
            if (GreeterCtrl.passwordChangeRequired
                    && root.changeCancelledFor !== GreeterCtrl.selectedUser) return "changing"
            if (GreeterCtrl.lockoutSeconds > 0) return "locked"
            return "accounts"
        }
        readonly property bool showingAccounts: stage === "accounts" || stage === "locked"
        // Power is not offered while a request is open or a session is starting;
        // each button dims itself through its own `enabled`.
        readonly property bool powerEnabled: !GreeterCtrl.busy && stage !== "starting"
        readonly property string errorLine: {
            if (stage === "locked")
                return qsTranslate("FinnOS", "Too many attempts. Try again in %1 s")
                    .arg(GreeterCtrl.lockoutSeconds)
            return GreeterCtrl.error
        }

        // Cancel on the password-change screen goes back to the account list.
        // The dismissal belongs to one account: the change step is the service's
        // demand for the account whose password just matched, so it is hidden
        // only for that name and never for the next account the user picks.
        property string changeCancelledFor: ""
        // The confirm field is this window's own question; the service never
        // sees it, so the mismatch is answered here.
        property bool passwordsDiffer: false

        onStageChanged: {
            // Entering the account list without a selection (the list arrived
            // before the screen did) fills it in before focus or a credential
            // can be sent under the empty name.
            if (stage === "accounts") root.ensureSelection()
            // Leaving the change step drops the plaintext new password: it is
            // only needed while the service is being asked to accept it.
            if (stage !== "changing") {
                newInput.text = ""
                confirmInput.text = ""
                root.passwordsDiffer = false
            }
            Qt.callLater(root.focusStage)
        }

        // The controller retries LIST once and preselects the first account; a
        // selection that arrived without it (or was dropped) is filled in here,
        // so no credential is ever sent under an empty user name and the name
        // line is never blank.
        Connections {
            target: GreeterCtrl
            function onAccountsChanged() { root.ensureSelection() }
            function onServiceAvailableChanged() { root.ensureSelection() }
            function onBusyChanged() {
                // Disabling a field would drop focus; busy makes it read-only
                // instead, and this puts the caret back when the answer lands.
                if (!GreeterCtrl.busy) Qt.callLater(root.focusStage)
            }
        }

        function accountRow(username) {
            const rows = GreeterCtrl.accounts || []
            for (let i = 0; i < rows.length; ++i) {
                if (rows[i].username === username) return rows[i]
            }
            return null
        }
        function displayNameFor(username) {
            const row = accountRow(username)
            const name = row && row.displayName ? row.displayName : ""
            return name.length > 0 ? name : username
        }
        function avatarFor(username) {
            const row = accountRow(username)
            return row && row.avatar ? row.avatar : "blue"
        }
        function ensureSelection() {
            if (GreeterCtrl.selectedUser.length > 0) return
            if (GreeterCtrl.accounts.length === 0) return
            selectAccount(GreeterCtrl.accounts[0].username)
        }
        function focusStage() {
            if (stage === "changing") newInput.forceActiveFocus()
            else if (showingAccounts) passInput.forceActiveFocus()
        }
        function selectAccount(username) {
            root.passwordsDiffer = false
            GreeterCtrl.selectUser(username)
            Qt.callLater(root.focusStage)
        }
        // Escape drops the credential and whatever the service last said. It
        // never submits an empty password.
        function clearCredential() {
            passInput.text = ""
            newInput.text = ""
            confirmInput.text = ""
            root.passwordsDiffer = false
            GreeterCtrl.clearError()
        }
        function submitPassword() {
            if (!GreeterCtrl.serviceAvailable || GreeterCtrl.busy) return
            if (root.stage === "locked") return
            if (GreeterCtrl.selectedUser.length === 0) return
            if (passInput.text.length === 0) return
            root.changeCancelledFor = ""
            const secret = passInput.text
            // The field does not keep the credential once it is handed over;
            // a wrong password is retyped, not left on screen.
            passInput.text = ""
            GreeterCtrl.submitPassword(secret)
        }
        function submitNewPassword() {
            // The same guards as the sign-in form: a change is one request, and
            // Enter must not send it twice while the first is still open.
            if (!GreeterCtrl.serviceAvailable || GreeterCtrl.busy) return
            if (root.stage !== "changing") return
            if (GreeterCtrl.lockoutSeconds > 0) return
            if (GreeterCtrl.selectedUser.length === 0) return
            if (newInput.text.length === 0 || confirmInput.text.length === 0) return
            if (newInput.text !== confirmInput.text) {
                root.passwordsDiffer = true
                confirmInput.forceActiveFocus()
                return
            }
            root.passwordsDiffer = false
            GreeterCtrl.submitNewPassword(newInput.text)
        }
        function cancelPasswordChange() {
            if (GreeterCtrl.busy) return
            root.changeCancelledFor = GreeterCtrl.selectedUser
            root.passwordsDiffer = false
            newInput.text = ""
            confirmInput.text = ""
            GreeterCtrl.selectUser(GreeterCtrl.selectedUser)
            Qt.callLater(root.focusStage)
        }

        Component.onCompleted: GreeterCtrl.connectService()
        Keys.onEscapePressed: root.clearCredential()

        Column {
            id: holder
            anchors.centerIn: parent
            width: root.cardWidth
            spacing: 24

            FinnBootMark {
                width: 44
                height: 44
                color: FinnTheme.ink
                anchors.horizontalCenter: parent.horizontalCenter
            }

            Item {
                id: card
                width: parent.width
                height: cardBody.implicitHeight + 48

                FinnSquircle {
                    anchors.fill: parent
                    radius: FinnTheme.radiusLg
                    color: FinnTheme.tile
                    borderColor: FinnTheme.hairSoft
                    borderWidth: 0.5
                    specularRim: false
                }

                Column {
                    id: cardBody
                    anchors.left: parent.left
                    anchors.right: parent.right
                    anchors.top: parent.top
                    anchors.margins: 24
                    spacing: 16

                    // ---- Connecting: no usable answer from the service yet ----
                    Column {
                        visible: root.stage === "connecting"
                        width: parent.width
                        spacing: 16

                        Text {
                            width: parent.width
                            text: qsTranslate("FinnOS", "Preparing sign-in…")
                            color: FinnTheme.ink
                            font.family: FinnTheme.fontFamily
                            font.pixelSize: 16
                            font.weight: Font.Normal
                            wrapMode: Text.WordWrap
                            horizontalAlignment: Text.AlignHCenter
                        }

                        Text {
                            visible: GreeterCtrl.error.length > 0
                            width: parent.width
                            text: GreeterCtrl.error
                            color: FinnTheme.danger
                            font.family: FinnTheme.fontFamily
                            font.pixelSize: 12
                            font.weight: Font.Normal
                            wrapMode: Text.WordWrap
                            horizontalAlignment: Text.AlignHCenter
                        }

                        FinnButton {
                            anchors.horizontalCenter: parent.horizontalCenter
                            text: qsTranslate("FinnOS", "Retry")
                            variant: "secondary"
                            enabled: !GreeterCtrl.busy
                            Accessible.name: text
                            onClicked: GreeterCtrl.connectService()
                        }
                    }

                    // ---- Accounts / Locked: who may sign in ----
                    Text {
                        visible: root.showingAccounts && GreeterCtrl.accounts.length === 0
                        width: parent.width
                        text: qsTranslate("FinnOS", "No accounts can sign in on this machine.")
                        color: FinnTheme.ink
                        font.family: FinnTheme.fontFamily
                        font.pixelSize: 14
                        font.weight: Font.Normal
                        wrapMode: Text.WordWrap
                        horizontalAlignment: Text.AlignHCenter
                    }

                    Grid {
                        visible: root.showingAccounts && GreeterCtrl.accounts.length > 0
                        anchors.horizontalCenter: parent.horizontalCenter
                        columns: root.avatarColumns
                        columnSpacing: 12
                        rowSpacing: 12

                        Repeater {
                            model: GreeterCtrl.accounts

                            delegate: Item {
                                id: tile
                                width: 72
                                height: 96

                                readonly property bool current: GreeterCtrl.selectedUser === modelData.username
                                readonly property string colour: modelData.avatar && modelData.avatar.length > 0
                                    ? modelData.avatar : "blue"

                                activeFocusOnTab: true

                                FinnAvatar {
                                    id: face
                                    width: 72
                                    height: 72
                                    anchors.horizontalCenter: parent.horizontalCenter
                                    colorId: tile.colour
                                    opacity: tile.current || tileMouse.containsMouse ? 1.0 : 0.82
                                }

                                FinnSquircle {
                                    anchors.fill: face
                                    radius: width / 2
                                    color: "transparent"
                                    borderColor: FinnTheme.accent
                                    borderWidth: tile.current ? 2 : 1.5
                                    specularRim: false
                                    shadow: false
                                    visible: tile.current || tile.activeFocus
                                }

                                Text {
                                    anchors.top: face.bottom
                                    anchors.topMargin: 8
                                    width: parent.width
                                    // With one account the full name already sits
                                    // under the card; the small tile label would
                                    // only repeat it and elide.
                                    visible: GreeterCtrl.accounts.length > 1
                                    text: root.displayNameFor(modelData.username)
                                    color: tile.current ? FinnTheme.ink : FinnTheme.dim
                                    font.family: FinnTheme.fontFamily
                                    font.pixelSize: 10
                                    font.weight: Font.Normal
                                    horizontalAlignment: Text.AlignHCenter
                                    elide: Text.ElideRight
                                }

                                MouseArea {
                                    id: tileMouse
                                    anchors.fill: parent
                                    hoverEnabled: true
                                    cursorShape: Qt.PointingHandCursor
                                    Accessible.name: root.displayNameFor(modelData.username)
                                    onClicked: root.selectAccount(modelData.username)
                                }

                                Keys.onReturnPressed: root.selectAccount(modelData.username)
                                Keys.onSpacePressed: root.selectAccount(modelData.username)
                            }
                        }
                    }

                    Text {
                        visible: root.showingAccounts && GreeterCtrl.accounts.length > 0
                        width: parent.width
                        text: root.displayNameFor(GreeterCtrl.selectedUser)
                        color: FinnTheme.ink
                        font.family: FinnTheme.fontFamily
                        font.pixelSize: 18
                        font.weight: Font.Medium
                        horizontalAlignment: Text.AlignHCenter
                        elide: Text.ElideRight
                    }

                    Item {
                        visible: root.showingAccounts && GreeterCtrl.accounts.length > 0
                        width: parent.width
                        height: 38

                        FinnSquircle {
                            anchors.fill: parent
                            radius: FinnTheme.radiusSm
                            color: FinnTheme.surfaceInput
                            borderColor: passInput.activeFocus ? FinnTheme.accent : FinnTheme.hairSoft
                            borderWidth: passInput.activeFocus ? 1.5 : 0.5
                            specularRim: false
                        }

                        MouseArea {
                            anchors.fill: parent
                            onClicked: passInput.forceActiveFocus()
                        }

                        TextInput {
                            id: passInput
                            anchors.left: parent.left
                            anchors.right: parent.right
                            anchors.verticalCenter: parent.verticalCenter
                            anchors.leftMargin: 12
                            anchors.rightMargin: 12
                            echoMode: TextInput.Password
                            // A disabled field loses focus, and the caret never
                            // comes back after the answer; read-only keeps the
                            // keyboard here and the guards refuse the request.
                            enabled: GreeterCtrl.selectedUser.length > 0
                            readOnly: GreeterCtrl.busy
                            color: FinnTheme.ink
                            font.family: FinnTheme.fontFamily
                            font.pixelSize: 14
                            font.weight: Font.Normal
                            selectByMouse: true
                            clip: true
                            Accessible.name: qsTranslate("FinnOS", "Password")
                            onAccepted: root.submitPassword()
                            Keys.onEscapePressed: root.clearCredential()

                            Text {
                                anchors.verticalCenter: parent.verticalCenter
                                text: qsTranslate("FinnOS", "Password")
                                color: FinnTheme.mute
                                font: parent.font
                                visible: parent.text.length === 0
                            }
                        }
                    }

                    Text {
                        visible: root.showingAccounts && root.errorLine.length > 0
                        width: parent.width
                        text: root.errorLine
                        color: FinnTheme.danger
                        font.family: FinnTheme.fontFamily
                        font.pixelSize: 12
                        font.weight: Font.Medium
                        wrapMode: Text.WordWrap
                        horizontalAlignment: Text.AlignHCenter
                    }

                    FinnButton {
                        visible: root.showingAccounts && GreeterCtrl.accounts.length > 0
                        anchors.horizontalCenter: parent.horizontalCenter
                        text: qsTranslate("FinnOS", "Sign in")
                        variant: "primary"
                        implicitHeight: 32
                        enabled: !GreeterCtrl.busy && root.stage === "accounts"
                            && GreeterCtrl.selectedUser.length > 0
                            && passInput.text.length > 0
                        Accessible.name: text
                        onClicked: root.submitPassword()
                    }

                    // ---- Changing: the service demands a new password ----
                    Column {
                        visible: root.stage === "changing"
                        width: parent.width
                        spacing: 12

                        // The change belongs to one account, and the screen says
                        // which: the same name line the sign-in card shows.
                        Text {
                            width: parent.width
                            text: root.displayNameFor(GreeterCtrl.selectedUser)
                            color: FinnTheme.ink
                            font.family: FinnTheme.fontFamily
                            font.pixelSize: 18
                            font.weight: Font.Medium
                            horizontalAlignment: Text.AlignHCenter
                            elide: Text.ElideRight
                        }

                        Text {
                            width: parent.width
                            text: qsTranslate("FinnOS", "Your password has expired. Choose a new password.")
                            color: FinnTheme.ink
                            font.family: FinnTheme.fontFamily
                            font.pixelSize: 16
                            font.weight: Font.Normal
                            wrapMode: Text.WordWrap
                            horizontalAlignment: Text.AlignHCenter
                        }

                        Item {
                            width: parent.width
                            height: 38

                            FinnSquircle {
                                anchors.fill: parent
                                radius: FinnTheme.radiusSm
                                color: FinnTheme.surfaceInput
                                borderColor: newInput.activeFocus ? FinnTheme.accent : FinnTheme.hairSoft
                                borderWidth: newInput.activeFocus ? 1.5 : 0.5
                                specularRim: false
                            }

                            MouseArea {
                                anchors.fill: parent
                                onClicked: newInput.forceActiveFocus()
                            }

                            TextInput {
                                id: newInput
                                anchors.left: parent.left
                                anchors.right: parent.right
                                anchors.verticalCenter: parent.verticalCenter
                                anchors.leftMargin: 12
                                anchors.rightMargin: 12
                                echoMode: TextInput.Password
                                enabled: GreeterCtrl.selectedUser.length > 0
                                readOnly: GreeterCtrl.busy
                                color: FinnTheme.ink
                                font.family: FinnTheme.fontFamily
                                font.pixelSize: 14
                                font.weight: Font.Normal
                                selectByMouse: true
                                clip: true
                                Accessible.name: qsTranslate("FinnOS", "New password")
                                onAccepted: confirmInput.forceActiveFocus()
                                onTextChanged: {
                                    if (root.passwordsDiffer
                                            && newInput.text === confirmInput.text)
                                        root.passwordsDiffer = false
                                }
                                Keys.onEscapePressed: root.clearCredential()

                                Text {
                                    anchors.verticalCenter: parent.verticalCenter
                                    text: qsTranslate("FinnOS", "New password")
                                    color: FinnTheme.mute
                                    font: parent.font
                                    visible: parent.text.length === 0
                                }
                            }
                        }

                        Item {
                            width: parent.width
                            height: 38

                            FinnSquircle {
                                anchors.fill: parent
                                radius: FinnTheme.radiusSm
                                color: FinnTheme.surfaceInput
                                borderColor: confirmInput.activeFocus ? FinnTheme.accent : FinnTheme.hairSoft
                                borderWidth: confirmInput.activeFocus ? 1.5 : 0.5
                                specularRim: false
                            }

                            MouseArea {
                                anchors.fill: parent
                                onClicked: confirmInput.forceActiveFocus()
                            }

                            TextInput {
                                id: confirmInput
                                anchors.left: parent.left
                                anchors.right: parent.right
                                anchors.verticalCenter: parent.verticalCenter
                                anchors.leftMargin: 12
                                anchors.rightMargin: 12
                                echoMode: TextInput.Password
                                enabled: GreeterCtrl.selectedUser.length > 0
                                readOnly: GreeterCtrl.busy
                                color: FinnTheme.ink
                                font.family: FinnTheme.fontFamily
                                font.pixelSize: 14
                                font.weight: Font.Normal
                                selectByMouse: true
                                clip: true
                                Accessible.name: qsTranslate("FinnOS", "Confirm new password")
                                onAccepted: root.submitNewPassword()
                                onTextChanged: {
                                    if (root.passwordsDiffer
                                            && newInput.text === confirmInput.text)
                                        root.passwordsDiffer = false
                                }
                                Keys.onEscapePressed: root.clearCredential()

                                Text {
                                    anchors.verticalCenter: parent.verticalCenter
                                    text: qsTranslate("FinnOS", "Confirm new password")
                                    color: FinnTheme.mute
                                    font: parent.font
                                    visible: parent.text.length === 0
                                }
                            }
                        }

                        // The change can be refused with a lockout: show the
                        // service's countdown here, not only on the sign-in card.
                        Text {
                            visible: GreeterCtrl.lockoutSeconds > 0
                            width: parent.width
                            text: qsTranslate("FinnOS", "Too many attempts. Try again in %1 s")
                                .arg(GreeterCtrl.lockoutSeconds)
                            color: FinnTheme.danger
                            font.family: FinnTheme.fontFamily
                            font.pixelSize: 12
                            font.weight: Font.Medium
                            wrapMode: Text.WordWrap
                            horizontalAlignment: Text.AlignHCenter
                        }

                        Text {
                            visible: root.passwordsDiffer || GreeterCtrl.error.length > 0
                            width: parent.width
                            text: root.passwordsDiffer
                                ? qsTranslate("FinnOS", "Passwords do not match")
                                : GreeterCtrl.error
                            color: FinnTheme.danger
                            font.family: FinnTheme.fontFamily
                            font.pixelSize: 12
                            font.weight: Font.Medium
                            wrapMode: Text.WordWrap
                            horizontalAlignment: Text.AlignHCenter
                        }

                        Row {
                            anchors.horizontalCenter: parent.horizontalCenter
                            spacing: 8

                            FinnButton {
                                text: qsTranslate("FinnOS", "Cancel")
                                variant: "ghost"
                                implicitHeight: 32
                                enabled: !GreeterCtrl.busy
                                Accessible.name: text
                                onClicked: root.cancelPasswordChange()
                            }

                            FinnButton {
                                text: qsTranslate("FinnOS", "Change password and sign in")
                                variant: "primary"
                                implicitHeight: 32
                                enabled: !GreeterCtrl.busy
                                    && GreeterCtrl.lockoutSeconds === 0
                                    && GreeterCtrl.selectedUser.length > 0
                                    && newInput.text.length > 0 && confirmInput.text.length > 0
                                Accessible.name: text
                                onClicked: root.submitNewPassword()
                            }
                        }
                    }

                    // ---- Starting: the session is being started for this account ----
                    Column {
                        visible: root.stage === "starting"
                        width: parent.width
                        spacing: 12

                        FinnAvatar {
                            width: 72
                            height: 72
                            anchors.horizontalCenter: parent.horizontalCenter
                            colorId: root.avatarFor(GreeterCtrl.selectedUser)
                        }

                        Text {
                            width: parent.width
                            text: qsTranslate("FinnOS", "Starting your session…")
                            color: FinnTheme.ink
                            font.family: FinnTheme.fontFamily
                            font.pixelSize: 16
                            font.weight: Font.Normal
                            wrapMode: Text.WordWrap
                            horizontalAlignment: Text.AlignHCenter
                        }

                        Text {
                            width: parent.width
                            text: qsTranslate("FinnOS", "Signing in as %1")
                                .arg(root.displayNameFor(GreeterCtrl.selectedUser))
                            color: FinnTheme.mute
                            font.family: FinnTheme.fontFamily
                            font.pixelSize: 12
                            font.weight: Font.Normal
                            horizontalAlignment: Text.AlignHCenter
                            elide: Text.ElideRight
                        }
                    }
                }
            }
        }

        // Power stays reachable in every state, including when nobody may sign
        // in: a machine with no accounts still has to be restartable. It is not
        // reachable in the middle of a request or a session start — a power
        // action there would race the request the service is answering.
        Row {
            anchors.right: parent.right
            anchors.bottom: parent.bottom
            anchors.margins: 24
            spacing: 4

            FinnIconButton {
                iconName: "restart"
                buttonSize: 40
                iconSize: 18
                enabled: root.powerEnabled
                Accessible.name: qsTranslate("FinnOS", "Restart")
                onClicked: GreeterCtrl.power("reboot")
            }

            FinnIconButton {
                iconName: "moon"
                buttonSize: 40
                iconSize: 18
                enabled: root.powerEnabled
                Accessible.name: qsTranslate("FinnOS", "Suspend")
                onClicked: GreeterCtrl.power("suspend")
            }

            FinnIconButton {
                iconName: "power"
                buttonSize: 40
                iconSize: 18
                dangerHover: true
                enabled: root.powerEnabled
                Accessible.name: qsTranslate("FinnOS", "Shut Down")
                onClicked: GreeterCtrl.power("poweroff")
            }
        }
    }
}
