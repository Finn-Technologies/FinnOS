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
// The composition is one wallpaper and white type over a solid scrim: brand
// top-left, clock top-centre, one account in the middle, power at the bottom.
// There is no card and no glass panel — everything stands on the wallpaper.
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

        // The centre column is narrower than the window and never wider than
        // the field it holds. The field itself stays between 280 and 312 px so
        // it reads as a login field, not a dialog.
        readonly property int contentWidth: Math.min(360, width - 64)
        readonly property int fieldWidth: Math.min(312, Math.max(280, Math.round(width * 0.24)))

        // The clock scales with the display but never leaves the two sizes the
        // brief names, so it stays the anchor without swallowing the screen.
        readonly property int clockSize: Math.round(Math.max(56, Math.min(80, height * 0.085)))

        readonly property bool multiAccount: GreeterCtrl.accounts.length > 1
        property date now: new Date()
        readonly property string clockTime: Qt.formatTime(root.now, "HH:mm")
        readonly property string clockDate: {
            const stamp = root.now
            if (!stamp || isNaN(stamp.getTime())) return ""
            // The locale's own words, never a table of English month or
            // weekday names compiled into the login screen. Qt on this tree
            // can answer an empty short pattern for some locales, so the
            // numeric date is the fallback rather than a blank line.
            const text = Qt.locale().toString(stamp, "ddd d MMM")
            return text.length > 0 ? text : Qt.formatDate(stamp, "dd.MM.yyyy")
        }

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
        // A 48 px tile cannot hold a full display name. The first token is the
        // tile label; the full name stays under the chosen avatar and in the
        // screen reader's name for the tile.
        function shortNameFor(username) {
            const full = displayNameFor(username)
            const parts = full.split(" ")
            for (let i = 0; i < parts.length; ++i) {
                if (parts[i].length > 0) return parts[i]
            }
            return username
        }
        function handleFor(username) {
            return username.length > 0 ? "@" + username : ""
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

        // ---- One wallpaper, one scrim ----------------------------------
        // The canvas stands behind the image for the moment before it loads or
        // when the theme has no wallpaper at all. The solid black wash is the
        // only thing between the photograph and the type; there is no gradient
        // and no glass.
        Rectangle {
            id: wallpaperSurface
            anchors.fill: parent
            color: FinnTheme.surfaceCanvas
        }

        Image {
            id: wallpaperImage
            anchors.fill: parent
            source: FinnTheme.wallpaperUrl
            fillMode: Image.PreserveAspectCrop
            asynchronous: false
            cache: true
        }

        Rectangle {
            id: scrim
            anchors.fill: parent
            color: Qt.rgba(0, 0, 0, 0.32)
        }

        // ---- Brand, top-left -------------------------------------------
        Row {
            id: brandRow
            anchors.left: parent.left
            anchors.top: parent.top
            anchors.leftMargin: 32
            anchors.topMargin: 32
            spacing: 10
            opacity: 0.94

            FinnBootMark {
                width: 28
                height: 28
                color: "#FFFFFF"
                anchors.verticalCenter: parent.verticalCenter
            }

            Text {
                text: "FinnOS"
                color: "#FFFFFF"
                font.family: FinnTheme.fontFamily
                font.pixelSize: 16
                font.weight: Font.DemiBold
                font.letterSpacing: -0.25
                anchors.verticalCenter: parent.verticalCenter
            }
        }

        // ---- Clock, top-centre -----------------------------------------
        Column {
            id: clockBlock
            anchors.horizontalCenter: parent.horizontalCenter
            anchors.top: parent.top
            anchors.topMargin: 48
            spacing: 4

            Text {
                id: clockTime
                anchors.horizontalCenter: parent.horizontalCenter
                text: root.clockTime
                color: "#FFFFFF"
                font.family: FinnTheme.fontFamily
                font.pixelSize: root.clockSize
                font.weight: Font.Light
                font.letterSpacing: -2.0
            }

            Text {
                id: clockDate
                anchors.horizontalCenter: parent.horizontalCenter
                text: root.clockDate
                visible: text.length > 0
                color: Qt.rgba(1, 1, 1, 0.9)
                font.family: FinnTheme.fontFamily
                font.pixelSize: 18
                font.weight: Font.Medium
                font.letterSpacing: -0.15
            }
        }

        Timer {
            interval: 30000
            running: true
            repeat: true
            triggeredOnStart: true
            onTriggered: root.now = new Date()
        }

        // ---- The login task, centred -----------------------------------
        Column {
            id: centerColumn
            anchors.centerIn: parent
            anchors.verticalCenterOffset: 34
            width: root.contentWidth

            // ---- Connecting: no usable answer from the service yet ----
            Column {
                id: connectingBlock
                visible: root.stage === "connecting"
                width: parent.width
                spacing: 18

                Text {
                    width: parent.width
                    text: qsTranslate("FinnOS", "Preparing sign-in…")
                    color: Qt.rgba(1, 1, 1, 0.92)
                    font.family: FinnTheme.fontFamily
                    font.pixelSize: 16
                    font.weight: Font.Medium
                    font.letterSpacing: -0.15
                    lineHeight: 1.35
                    wrapMode: Text.WordWrap
                    horizontalAlignment: Text.AlignHCenter
                }

                Text {
                    visible: root.errorLine.length > 0
                    width: parent.width
                    text: root.errorLine
                    color: "#FFB4B4"
                    font.family: FinnTheme.fontFamily
                    font.pixelSize: 13
                    font.weight: Font.Medium
                    lineHeight: 1.35
                    wrapMode: Text.WordWrap
                    horizontalAlignment: Text.AlignHCenter
                }

                Item {
                    id: retryButton
                    width: 108
                    height: 36
                    anchors.horizontalCenter: parent.horizontalCenter
                    activeFocusOnTab: true
                    enabled: !GreeterCtrl.busy
                    opacity: enabled ? 1.0 : 0.45
                    Accessible.role: Accessible.Button
                    Accessible.name: qsTranslate("FinnOS", "Retry")

                    Rectangle {
                        anchors.fill: parent
                        radius: 18
                        color: retryMouse.containsMouse || retryButton.activeFocus
                            ? Qt.rgba(1, 1, 1, 0.22) : Qt.rgba(1, 1, 1, 0.12)
                        border.color: retryButton.activeFocus
                            ? FinnTheme.accent : Qt.rgba(1, 1, 1, 0.34)
                        border.width: retryButton.activeFocus ? 2 : 1
                    }

                    Text {
                        anchors.centerIn: parent
                        text: qsTranslate("FinnOS", "Retry")
                        color: "#FFFFFF"
                        font.family: FinnTheme.fontFamily
                        font.pixelSize: 13
                        font.weight: Font.DemiBold
                    }

                    MouseArea {
                        id: retryMouse
                        anchors.fill: parent
                        hoverEnabled: true
                        cursorShape: Qt.PointingHandCursor
                        onClicked: GreeterCtrl.connectService()
                    }

                    Keys.onReturnPressed: if (retryButton.enabled) GreeterCtrl.connectService()
                    Keys.onSpacePressed: if (retryButton.enabled) GreeterCtrl.connectService()
                }
            }

            // ---- Accounts / Locked: who may sign in ----
            Column {
                id: accountsBlock
                visible: root.showingAccounts
                width: parent.width
                spacing: 18

                // More than one account: a compact row of faces above the
                // chosen one. A single account has nothing to choose, so it
                // shows no row and no repeated label.
                Item {
                    visible: root.multiAccount && GreeterCtrl.accounts.length > 0
                    width: parent.width
                    height: 76

                    Row {
                        anchors.centerIn: parent
                        spacing: 18

                        Repeater {
                            model: GreeterCtrl.accounts

                            delegate: Item {
                                id: tile
                                width: 72
                                height: 76
                                activeFocusOnTab: true
                                Accessible.role: Accessible.RadioButton
                                Accessible.name: root.displayNameFor(modelData.username)
                                readonly property bool current: GreeterCtrl.selectedUser === modelData.username
                                readonly property string colour: modelData.avatar && modelData.avatar.length > 0
                                    ? modelData.avatar : "blue"

                                FinnAvatar {
                                    id: face
                                    width: 48
                                    height: 48
                                    anchors.top: parent.top
                                    anchors.topMargin: 3
                                    anchors.horizontalCenter: parent.horizontalCenter
                                    colorId: tile.colour
                                    opacity: tile.current ? 1.0 : (tileMouse.containsMouse ? 0.92 : 0.68)
                                }

                                Rectangle {
                                    anchors.fill: face
                                    anchors.margins: -3
                                    radius: width / 2
                                    color: "transparent"
                                    border.color: tile.activeFocus ? FinnTheme.accent : Qt.rgba(1, 1, 1, 0.92)
                                    border.width: 2
                                    visible: tile.current || tile.activeFocus
                                }

                                Text {
                                    anchors.top: face.bottom
                                    anchors.topMargin: 8
                                    width: parent.width
                                    text: root.shortNameFor(modelData.username)
                                    color: tile.current ? "#FFFFFF" : Qt.rgba(1, 1, 1, 0.78)
                                    font.family: FinnTheme.fontFamily
                                    font.pixelSize: 10
                                    font.weight: tile.current ? Font.DemiBold : Font.Medium
                                    horizontalAlignment: Text.AlignHCenter
                                    elide: Text.ElideRight
                                }

                                MouseArea {
                                    id: tileMouse
                                    anchors.fill: parent
                                    hoverEnabled: true
                                    cursorShape: Qt.PointingHandCursor
                                    onClicked: root.selectAccount(modelData.username)
                                }

                                Keys.onReturnPressed: root.selectAccount(modelData.username)
                                Keys.onSpacePressed: root.selectAccount(modelData.username)
                            }
                        }
                    }
                }

                Text {
                    visible: GreeterCtrl.accounts.length === 0
                    width: parent.width
                    text: qsTranslate("FinnOS", "No accounts can sign in on this machine.")
                    color: "#FFFFFF"
                    font.family: FinnTheme.fontFamily
                    font.pixelSize: 15
                    font.weight: Font.Normal
                    wrapMode: Text.WordWrap
                    horizontalAlignment: Text.AlignHCenter
                }

                // The chosen account's face. With several accounts the row
                // above already shows every face, so drawing the chosen one
                // again would be the same account twice; the ring on its tile
                // says who is selected. A single account has no row, so it
                // gets the large face and the full name here.
                Item {
                    visible: GreeterCtrl.accounts.length > 0 && !root.multiAccount
                    width: parent.width
                    height: 100

                    FinnAvatar {
                        id: singleFace
                        width: 96
                        height: 96
                        anchors.centerIn: parent
                        colorId: root.avatarFor(GreeterCtrl.selectedUser)
                    }

                    Rectangle {
                        anchors.fill: singleFace
                        anchors.margins: -2
                        radius: width / 2
                        color: "transparent"
                        border.color: Qt.rgba(1, 1, 1, 0.24)
                        border.width: 1
                    }
                }

                Column {
                    visible: GreeterCtrl.accounts.length > 0 && !root.multiAccount
                    width: parent.width
                    spacing: 4

                    Text {
                        width: parent.width
                        text: root.displayNameFor(GreeterCtrl.selectedUser)
                        color: "#FFFFFF"
                        font.family: FinnTheme.fontFamily
                        font.pixelSize: 24
                        font.weight: Font.DemiBold
                        font.letterSpacing: -0.4
                        horizontalAlignment: Text.AlignHCenter
                        elide: Text.ElideRight
                    }

                    Text {
                        width: parent.width
                        text: root.handleFor(GreeterCtrl.selectedUser)
                        color: Qt.rgba(1, 1, 1, 0.75)
                        font.family: FinnTheme.fontFamily
                        font.pixelSize: 14
                        font.weight: Font.Normal
                        font.letterSpacing: 0.1
                        horizontalAlignment: Text.AlignHCenter
                        elide: Text.ElideRight
                    }
                }

                Item {
                    id: passField
                    visible: GreeterCtrl.accounts.length > 0
                    width: root.fieldWidth
                    height: 44
                    anchors.horizontalCenter: parent.horizontalCenter

                    Rectangle {
                        anchors.fill: parent
                        radius: 8
                        color: Qt.rgba(0, 0, 0, 0.35)
                        border.color: passInput.activeFocus
                            ? FinnTheme.accent : Qt.rgba(1, 1, 1, 0.35)
                        border.width: passInput.activeFocus ? 2 : 1
                    }

                    TextInput {
                        id: passInput
                        anchors.left: parent.left
                        anchors.right: submitSlot.left
                        anchors.verticalCenter: parent.verticalCenter
                        anchors.leftMargin: 16
                        anchors.rightMargin: 8
                        echoMode: TextInput.Password
                        // A disabled field loses focus, and the caret never
                        // comes back after the answer; read-only keeps the
                        // keyboard here and the guards refuse the request.
                        enabled: GreeterCtrl.selectedUser.length > 0 && root.stage !== "locked"
                        readOnly: GreeterCtrl.busy
                        color: "#FFFFFF"
                        font.family: FinnTheme.fontFamily
                        font.pixelSize: 15
                        font.weight: Font.Normal
                        selectByMouse: true
                        clip: true
                        Accessible.name: qsTranslate("FinnOS", "Password")
                        onAccepted: root.submitPassword()
                        Keys.onEscapePressed: root.clearCredential()
                    }

                    Text {
                        anchors.left: parent.left
                        anchors.right: submitSlot.left
                        anchors.verticalCenter: parent.verticalCenter
                        anchors.leftMargin: 16
                        anchors.rightMargin: 8
                        text: qsTranslate("FinnOS", "Password")
                        color: Qt.rgba(1, 1, 1, 0.75)
                        font: passInput.font
                        visible: passInput.text.length === 0
                        elide: Text.ElideRight
                    }

                    Item {
                        id: submitSlot
                        width: 34
                        height: 34
                        anchors.right: parent.right
                        anchors.rightMargin: 5
                        anchors.verticalCenter: parent.verticalCenter
                        activeFocusOnTab: true
                        enabled: !GreeterCtrl.busy && root.stage === "accounts"
                            && GreeterCtrl.selectedUser.length > 0
                            && passInput.text.length > 0
                        opacity: enabled ? 1.0 : 0.38
                        Accessible.role: Accessible.Button
                        Accessible.name: qsTranslate("FinnOS", "Sign in")

                        Rectangle {
                            anchors.fill: parent
                            radius: 17
                            color: submitSlot.enabled
                                ? (submitMouse.containsMouse || submitSlot.activeFocus
                                    ? Qt.rgba(1, 1, 1, 0.28) : Qt.rgba(1, 1, 1, 0.16))
                                : "transparent"
                            border.color: submitSlot.activeFocus ? FinnTheme.accent : "transparent"
                            border.width: submitSlot.activeFocus ? 2 : 0
                        }

                        FinnIcon {
                            anchors.centerIn: parent
                            name: "arrow-right"
                            size: 18
                            tint: "#FFFFFF"
                        }

                        MouseArea {
                            id: submitMouse
                            anchors.fill: parent
                            enabled: submitSlot.enabled
                            hoverEnabled: true
                            cursorShape: Qt.PointingHandCursor
                            onClicked: root.submitPassword()
                        }

                        Keys.onReturnPressed: if (submitSlot.enabled) root.submitPassword()
                        Keys.onSpacePressed: if (submitSlot.enabled) root.submitPassword()
                    }
                }

                Text {
                    visible: root.errorLine.length > 0
                    width: parent.width
                    text: root.errorLine
                    color: "#FFB4B4"
                    font.family: FinnTheme.fontFamily
                    font.pixelSize: 13
                    font.weight: Font.Medium
                    lineHeight: 1.35
                    wrapMode: Text.WordWrap
                    horizontalAlignment: Text.AlignHCenter
                }
            }

            // ---- Changing: the service demands a new password ----
            Column {
                id: changingBlock
                visible: root.stage === "changing"
                width: parent.width
                spacing: 16

                Item {
                    width: parent.width
                    height: 100

                    FinnAvatar {
                        id: changingFace
                        width: 96
                        height: 96
                        anchors.centerIn: parent
                        colorId: root.avatarFor(GreeterCtrl.selectedUser)
                    }

                    Rectangle {
                        anchors.fill: changingFace
                        anchors.margins: -2
                        radius: width / 2
                        color: "transparent"
                        border.color: Qt.rgba(1, 1, 1, 0.24)
                        border.width: 1
                    }
                }

                Column {
                    width: parent.width
                    spacing: 4

                    Text {
                        width: parent.width
                        text: root.displayNameFor(GreeterCtrl.selectedUser)
                        color: "#FFFFFF"
                        font.family: FinnTheme.fontFamily
                        font.pixelSize: 24
                        font.weight: Font.DemiBold
                        font.letterSpacing: -0.4
                        horizontalAlignment: Text.AlignHCenter
                        elide: Text.ElideRight
                    }

                    Text {
                        width: parent.width
                        text: root.handleFor(GreeterCtrl.selectedUser)
                        color: Qt.rgba(1, 1, 1, 0.75)
                        font.family: FinnTheme.fontFamily
                        font.pixelSize: 14
                        font.weight: Font.Normal
                        font.letterSpacing: 0.1
                        horizontalAlignment: Text.AlignHCenter
                        elide: Text.ElideRight
                    }
                }

                Text {
                    width: parent.width
                    text: qsTranslate("FinnOS", "Your password has expired. Choose a new password.")
                    color: Qt.rgba(1, 1, 1, 0.88)
                    font.family: FinnTheme.fontFamily
                    font.pixelSize: 14
                    font.weight: Font.Normal
                    lineHeight: 1.4
                    wrapMode: Text.WordWrap
                    horizontalAlignment: Text.AlignHCenter
                }

                Item {
                    id: newField
                    width: root.fieldWidth
                    height: 44
                    anchors.horizontalCenter: parent.horizontalCenter

                    Rectangle {
                        anchors.fill: parent
                        radius: 8
                        color: Qt.rgba(0, 0, 0, 0.35)
                        border.color: newInput.activeFocus
                            ? FinnTheme.accent : Qt.rgba(1, 1, 1, 0.35)
                        border.width: newInput.activeFocus ? 2 : 1
                    }

                    TextInput {
                        id: newInput
                        anchors.left: parent.left
                        anchors.right: parent.right
                        anchors.verticalCenter: parent.verticalCenter
                        anchors.leftMargin: 16
                        anchors.rightMargin: 16
                        echoMode: TextInput.Password
                        enabled: GreeterCtrl.selectedUser.length > 0 && root.stage !== "locked"
                        readOnly: GreeterCtrl.busy
                        color: "#FFFFFF"
                        font.family: FinnTheme.fontFamily
                        font.pixelSize: 15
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
                    }

                    Text {
                        anchors.left: parent.left
                        anchors.right: parent.right
                        anchors.verticalCenter: parent.verticalCenter
                        anchors.leftMargin: 16
                        anchors.rightMargin: 16
                        text: qsTranslate("FinnOS", "New password")
                        color: Qt.rgba(1, 1, 1, 0.75)
                        font: newInput.font
                        visible: newInput.text.length === 0
                        elide: Text.ElideRight
                    }
                }

                Item {
                    id: confirmField
                    width: root.fieldWidth
                    height: 44
                    anchors.horizontalCenter: parent.horizontalCenter

                    Rectangle {
                        anchors.fill: parent
                        radius: 8
                        color: Qt.rgba(0, 0, 0, 0.35)
                        border.color: confirmInput.activeFocus
                            ? FinnTheme.accent : Qt.rgba(1, 1, 1, 0.35)
                        border.width: confirmInput.activeFocus ? 2 : 1
                    }

                    TextInput {
                        id: confirmInput
                        anchors.left: parent.left
                        anchors.right: parent.right
                        anchors.verticalCenter: parent.verticalCenter
                        anchors.leftMargin: 16
                        anchors.rightMargin: 16
                        echoMode: TextInput.Password
                        enabled: GreeterCtrl.selectedUser.length > 0 && root.stage !== "locked"
                        readOnly: GreeterCtrl.busy
                        color: "#FFFFFF"
                        font.family: FinnTheme.fontFamily
                        font.pixelSize: 15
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
                    }

                    Text {
                        anchors.left: parent.left
                        anchors.right: parent.right
                        anchors.verticalCenter: parent.verticalCenter
                        anchors.leftMargin: 16
                        anchors.rightMargin: 16
                        text: qsTranslate("FinnOS", "Confirm new password")
                        color: Qt.rgba(1, 1, 1, 0.75)
                        font: confirmInput.font
                        visible: confirmInput.text.length === 0
                        elide: Text.ElideRight
                    }
                }

                // The change can be refused with a lockout: show the service's
                // countdown here, not only on the sign-in form.
                Text {
                    visible: GreeterCtrl.lockoutSeconds > 0
                    width: parent.width
                    text: qsTranslate("FinnOS", "Too many attempts. Try again in %1 s")
                        .arg(GreeterCtrl.lockoutSeconds)
                    color: "#FFB4B4"
                    font.family: FinnTheme.fontFamily
                    font.pixelSize: 13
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
                    color: "#FFB4B4"
                    font.family: FinnTheme.fontFamily
                    font.pixelSize: 13
                    font.weight: Font.Medium
                    wrapMode: Text.WordWrap
                    horizontalAlignment: Text.AlignHCenter
                }

                Row {
                    anchors.horizontalCenter: parent.horizontalCenter
                    spacing: 12

                    Item {
                        id: cancelButton
                        width: 104
                        height: 36
                        activeFocusOnTab: true
                        enabled: !GreeterCtrl.busy
                        opacity: enabled ? 1.0 : 0.45
                        Accessible.role: Accessible.Button
                        Accessible.name: qsTranslate("FinnOS", "Cancel")

                        Rectangle {
                            anchors.fill: parent
                            radius: 18
                            color: cancelMouse.containsMouse || cancelButton.activeFocus
                                ? Qt.rgba(1, 1, 1, 0.20) : Qt.rgba(1, 1, 1, 0.10)
                            border.color: cancelButton.activeFocus
                                ? FinnTheme.accent : Qt.rgba(1, 1, 1, 0.28)
                            border.width: cancelButton.activeFocus ? 2 : 1
                        }

                        Text {
                            anchors.centerIn: parent
                            text: qsTranslate("FinnOS", "Cancel")
                            color: "#FFFFFF"
                            font.family: FinnTheme.fontFamily
                            font.pixelSize: 13
                            font.weight: Font.Medium
                        }

                        MouseArea {
                            id: cancelMouse
                            anchors.fill: parent
                            enabled: cancelButton.enabled
                            hoverEnabled: true
                            cursorShape: Qt.PointingHandCursor
                            onClicked: root.cancelPasswordChange()
                        }

                        Keys.onReturnPressed: if (cancelButton.enabled) root.cancelPasswordChange()
                        Keys.onSpacePressed: if (cancelButton.enabled) root.cancelPasswordChange()
                    }

                    Item {
                        id: saveButton
                        width: 104
                        height: 36
                        activeFocusOnTab: true
                        enabled: !GreeterCtrl.busy
                            && GreeterCtrl.lockoutSeconds === 0
                            && GreeterCtrl.selectedUser.length > 0
                            && newInput.text.length > 0 && confirmInput.text.length > 0
                        opacity: enabled ? 1.0 : 0.45
                        Accessible.role: Accessible.Button
                        Accessible.name: qsTranslate("FinnOS", "Save")

                        Rectangle {
                            anchors.fill: parent
                            radius: 18
                            color: saveButton.enabled
                                ? (saveMouse.containsMouse ? "#FFFFFF" : Qt.rgba(1, 1, 1, 0.92))
                                : Qt.rgba(1, 1, 1, 0.2)
                            border.color: saveButton.activeFocus ? FinnTheme.accent : "transparent"
                            border.width: saveButton.activeFocus ? 2 : 0
                        }

                        Text {
                            anchors.centerIn: parent
                            text: qsTranslate("FinnOS", "Save")
                            color: saveButton.enabled ? "#14161A" : "#FFFFFF"
                            font.family: FinnTheme.fontFamily
                            font.pixelSize: 13
                            font.weight: Font.DemiBold
                        }

                        MouseArea {
                            id: saveMouse
                            anchors.fill: parent
                            enabled: saveButton.enabled
                            hoverEnabled: true
                            cursorShape: Qt.PointingHandCursor
                            onClicked: root.submitNewPassword()
                        }

                        Keys.onReturnPressed: if (saveButton.enabled) root.submitNewPassword()
                        Keys.onSpacePressed: if (saveButton.enabled) root.submitNewPassword()
                    }
                }
            }

            // ---- Starting: the session is being started for this account ----
            Column {
                id: startingBlock
                visible: root.stage === "starting"
                width: parent.width
                spacing: 18

                Item {
                    width: parent.width
                    height: 100

                    FinnAvatar {
                        id: startingFace
                        width: 96
                        height: 96
                        anchors.centerIn: parent
                        colorId: root.avatarFor(GreeterCtrl.selectedUser)
                    }

                    Rectangle {
                        anchors.fill: startingFace
                        anchors.margins: -2
                        radius: width / 2
                        color: "transparent"
                        border.color: Qt.rgba(1, 1, 1, 0.24)
                        border.width: 1
                    }
                }

                Column {
                    width: parent.width
                    spacing: 4

                    Text {
                        width: parent.width
                        text: qsTranslate("FinnOS", "Starting…")
                        color: "#FFFFFF"
                        font.family: FinnTheme.fontFamily
                        font.pixelSize: 16
                        font.weight: Font.Medium
                        font.letterSpacing: -0.2
                        wrapMode: Text.WordWrap
                        horizontalAlignment: Text.AlignHCenter
                    }

                    Text {
                        width: parent.width
                        text: root.displayNameFor(GreeterCtrl.selectedUser)
                        color: Qt.rgba(1, 1, 1, 0.75)
                        font.family: FinnTheme.fontFamily
                        font.pixelSize: 14
                        font.weight: Font.Normal
                        horizontalAlignment: Text.AlignHCenter
                        elide: Text.ElideRight
                    }
                }
            }
        }

        // Power stays reachable in every state, including when nobody may sign
        // in: a machine with no accounts still has to be restartable. It is not
        // reachable in the middle of a request or a session start — a power
        // action there would race the request the service is answering.
        Row {
            id: powerRow
            anchors.horizontalCenter: parent.horizontalCenter
            anchors.bottom: parent.bottom
            anchors.bottomMargin: 28
            spacing: 28

            Item {
                id: powerOffAction
                width: 84
                height: 64
                activeFocusOnTab: true
                enabled: root.powerEnabled
                opacity: enabled ? 1.0 : 0.4
                Accessible.role: Accessible.Button
                Accessible.name: qsTranslate("FinnOS", "Power off")

                Rectangle {
                    id: powerOffBg
                    width: 40
                    height: 40
                    anchors.horizontalCenter: parent.horizontalCenter
                    radius: 20
                    color: powerOffMouse.containsMouse || powerOffAction.activeFocus
                        ? Qt.rgba(1, 1, 1, 0.22) : Qt.rgba(1, 1, 1, 0.10)
                    border.color: powerOffAction.activeFocus
                        ? FinnTheme.accent
                        : (powerOffMouse.containsMouse ? Qt.rgba(1, 1, 1, 0.36) : Qt.rgba(1, 1, 1, 0.18))
                    border.width: powerOffAction.activeFocus ? 2 : 1
                }

                FinnIcon {
                    anchors.centerIn: powerOffBg
                    name: "power"
                    size: 18
                    tint: "#FFFFFF"
                }

                Text {
                    anchors.top: powerOffBg.bottom
                    anchors.topMargin: 6
                    anchors.horizontalCenter: parent.horizontalCenter
                    text: qsTranslate("FinnOS", "Power off")
                    color: Qt.rgba(1, 1, 1, 0.88)
                    font.family: FinnTheme.fontFamily
                    font.pixelSize: 12
                    font.weight: Font.Medium
                }

                MouseArea {
                    id: powerOffMouse
                    anchors.fill: parent
                    enabled: powerOffAction.enabled
                    hoverEnabled: true
                    cursorShape: Qt.PointingHandCursor
                    onClicked: GreeterCtrl.power("poweroff")
                }

                Keys.onReturnPressed: if (powerOffAction.enabled) GreeterCtrl.power("poweroff")
                Keys.onSpacePressed: if (powerOffAction.enabled) GreeterCtrl.power("poweroff")
            }

            Item {
                id: restartAction
                width: 84
                height: 64
                activeFocusOnTab: true
                enabled: root.powerEnabled
                opacity: enabled ? 1.0 : 0.4
                Accessible.role: Accessible.Button
                Accessible.name: qsTranslate("FinnOS", "Restart")

                Rectangle {
                    id: restartBg
                    width: 40
                    height: 40
                    anchors.horizontalCenter: parent.horizontalCenter
                    radius: 20
                    color: restartMouse.containsMouse || restartAction.activeFocus
                        ? Qt.rgba(1, 1, 1, 0.22) : Qt.rgba(1, 1, 1, 0.10)
                    border.color: restartAction.activeFocus
                        ? FinnTheme.accent
                        : (restartMouse.containsMouse ? Qt.rgba(1, 1, 1, 0.36) : Qt.rgba(1, 1, 1, 0.18))
                    border.width: restartAction.activeFocus ? 2 : 1
                }

                FinnIcon {
                    anchors.centerIn: restartBg
                    name: "restart"
                    size: 18
                    tint: "#FFFFFF"
                }

                Text {
                    anchors.top: restartBg.bottom
                    anchors.topMargin: 6
                    anchors.horizontalCenter: parent.horizontalCenter
                    text: qsTranslate("FinnOS", "Restart")
                    color: Qt.rgba(1, 1, 1, 0.88)
                    font.family: FinnTheme.fontFamily
                    font.pixelSize: 12
                    font.weight: Font.Medium
                }

                MouseArea {
                    id: restartMouse
                    anchors.fill: parent
                    enabled: restartAction.enabled
                    hoverEnabled: true
                    cursorShape: Qt.PointingHandCursor
                    onClicked: GreeterCtrl.power("reboot")
                }

                Keys.onReturnPressed: if (restartAction.enabled) GreeterCtrl.power("reboot")
                Keys.onSpacePressed: if (restartAction.enabled) GreeterCtrl.power("reboot")
            }

            Item {
                id: suspendAction
                width: 84
                height: 64
                activeFocusOnTab: true
                enabled: root.powerEnabled
                opacity: enabled ? 1.0 : 0.4
                Accessible.role: Accessible.Button
                Accessible.name: qsTranslate("FinnOS", "Suspend")

                Rectangle {
                    id: suspendBg
                    width: 40
                    height: 40
                    anchors.horizontalCenter: parent.horizontalCenter
                    radius: 20
                    color: suspendMouse.containsMouse || suspendAction.activeFocus
                        ? Qt.rgba(1, 1, 1, 0.22) : Qt.rgba(1, 1, 1, 0.10)
                    border.color: suspendAction.activeFocus
                        ? FinnTheme.accent
                        : (suspendMouse.containsMouse ? Qt.rgba(1, 1, 1, 0.36) : Qt.rgba(1, 1, 1, 0.18))
                    border.width: suspendAction.activeFocus ? 2 : 1
                }

                FinnIcon {
                    anchors.centerIn: suspendBg
                    name: "moon"
                    size: 18
                    tint: "#FFFFFF"
                }

                Text {
                    anchors.top: suspendBg.bottom
                    anchors.topMargin: 6
                    anchors.horizontalCenter: parent.horizontalCenter
                    text: qsTranslate("FinnOS", "Suspend")
                    color: Qt.rgba(1, 1, 1, 0.88)
                    font.family: FinnTheme.fontFamily
                    font.pixelSize: 12
                    font.weight: Font.Medium
                }

                MouseArea {
                    id: suspendMouse
                    anchors.fill: parent
                    enabled: suspendAction.enabled
                    hoverEnabled: true
                    cursorShape: Qt.PointingHandCursor
                    onClicked: GreeterCtrl.power("suspend")
                }

                Keys.onReturnPressed: if (suspendAction.enabled) GreeterCtrl.power("suspend")
                Keys.onSpacePressed: if (suspendAction.enabled) GreeterCtrl.power("suspend")
            }
        }
    }
}
