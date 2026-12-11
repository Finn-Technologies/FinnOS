"""The greeter's screen is one wallpaper and white type, and every state is a fact.

These checks read `apps/greeter/ui/Greeter.qml` as source, because no Qt 6
CMake files (and therefore no greeter binary) exist on this host. They hold the
composition the brief asks for — full-bleed wallpaper, a solid scrim, brand
top-left, clock top-centre, one account in the middle, power at the bottom —
and, more importantly, the parts that must not drift: the controller's five
states, the field guards, and a clock that reads the wall clock instead of
inventing a date.

A rendering test belongs in the VM; what is checked here is the contract the
render is written against.
"""

import pathlib
import re
import unittest

ROOT = pathlib.Path(__file__).resolve().parent.parent
QML = ROOT / "apps/greeter/ui/Greeter.qml"


def read():
    return QML.read_text(encoding="utf-8")


def _match(source, opening):
    """Index just past the `}` that closes the `{` at `opening`."""
    depth = 0
    for index in range(opening, len(source)):
        if source[index] == "{":
            depth += 1
        elif source[index] == "}":
            depth -= 1
            if depth == 0:
                return index + 1
    raise AssertionError("unbalanced braces")


def block(source, marker):
    """The group whose opening brace is the first one at or after `marker`."""
    opening = source.index("{", source.index(marker))
    return source[source.index(marker):_match(source, opening)]


def enclosing(source, marker):
    """The innermost group that contains `marker`."""
    at = source.index(marker)
    opening = -1
    for index in range(at):
        if source[index] == "{" and _match(source, index) > at:
            opening = index
    assert opening >= 0, f"{marker!r} is not inside a group"
    return source[opening - source[:opening][::-1].index("\n"):_match(source, opening)]


class GreeterScreenTest(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.qml = read()

    # ---- the window contract -------------------------------------------

    def test_the_root_is_a_full_screen_window_without_chrome(self):
        # The QML app loader presents a QQuickWindow, so the root stays a
        # Window; a login screen owns the display and draws its own frame.
        self.assertEqual(len(re.findall(r"^Window \{", self.qml, re.MULTILINE)), 1)
        self.assertNotIn("ApplicationWindow", self.qml)
        self.assertIn("visibility: Window.FullScreen", self.qml)
        self.assertIn("flags: Qt.Window | Qt.FramelessWindowHint", self.qml)

    def test_the_screen_imports_nothing_but_qtquick_window_and_finnui(self):
        imports = re.findall(r"^import (.+)$", self.qml, re.MULTILINE)
        self.assertEqual(imports, ["QtQuick", "QtQuick.Window", "FinnUI 1.0"])
        self.assertNotIn("QtQuick.Controls", self.qml)

    def test_the_background_is_the_machine_wallpaper_over_the_theme_surface(self):
        # The wallpaper can be empty or still loading; the surface canvas behind
        # it is the fallback, and it is declared first so the image covers it.
        fallback = self.qml.index("id: wallpaperSurface")
        wallpaper = self.qml.index("id: wallpaperImage")
        scrim = self.qml.index("id: scrim")
        self.assertLess(fallback, wallpaper)
        self.assertLess(wallpaper, scrim)
        image = enclosing(self.qml, "id: wallpaperImage")
        self.assertIn("source: FinnTheme.wallpaperUrl", image)
        self.assertIn("fillMode: Image.PreserveAspectCrop", image)
        self.assertIn("color: Qt.rgba(0, 0, 0, 0.32)", enclosing(self.qml, "id: scrim"))
        # No second copy of a path: the image is the theme's URL, not an asset.
        self.assertNotIn("assets/", self.qml)
        self.assertNotIn(".webp", self.qml)

    def test_the_surface_is_one_wallpaper_not_a_card(self):
        # The rejected composition stacked glass on a card. This one stands on
        # the photograph: no glass panel, no squircle card, no nested surface,
        # no gradient, no decorative blur.
        for gone in ("FinnGlassPanel", "FinnSquircle", "FinnCard", "Gradient {",
                     "backdropBlur", "id: card", "shadow: true", "specularRim"):
            self.assertNotIn(gone, self.qml)

    def test_the_only_surfaces_are_the_scrim_and_the_controls(self):
        # Every visual fill between the wallpaper and the type is transparent or
        # the field's dark wash; the screen adds no opaque panel.
        self.assertNotIn("color: FinnTheme.tile", self.qml)
        self.assertNotIn("color: FinnTheme.surfaceInput", self.qml)
        self.assertIn("color: Qt.rgba(0, 0, 0, 0.35)", self.qml)

    # ---- brand and clock -------------------------------------------------

    def test_the_brand_sits_top_left_in_white(self):
        brand = enclosing(self.qml, "id: brandRow")
        self.assertIn("anchors.left: parent.left", brand)
        self.assertIn("anchors.top: parent.top", brand)
        self.assertIn("anchors.leftMargin: 32", brand)
        self.assertIn("anchors.topMargin: 32", brand)
        self.assertIn("width: 28", brand)
        self.assertIn("height: 28", brand)
        self.assertIn("color: \"#FFFFFF\"", brand)
        self.assertIn("text: \"FinnOS\"", brand)
        self.assertIn("font.pixelSize: 16", brand)
        self.assertIn("font.weight: Font.DemiBold", brand)

    def test_the_clock_is_the_anchor_and_reads_the_wall_clock(self):
        clock = enclosing(self.qml, "id: clockBlock")
        self.assertIn("anchors.horizontalCenter: parent.horizontalCenter", clock)
        self.assertIn("anchors.top: parent.top", clock)
        self.assertIn("anchors.topMargin: 48", clock)
        self.assertIn("id: clockTime", clock)
        self.assertIn("id: clockDate", clock)
        self.assertIn("font.pixelSize: root.clockSize", clock)
        self.assertIn("font.weight: Font.Light", clock)
        self.assertIn("color: Qt.rgba(1, 1, 1, 0.9)", clock)
        self.assertIn("font.pixelSize: 18", clock)
        # The size stays in the brief's range at every display height.
        size = re.search(r"readonly property int clockSize: (.+)", self.qml).group(1)
        self.assertIn("56", size)
        self.assertIn("80", size)

    def test_the_clock_ticks_and_has_no_fake_date_path(self):
        self.assertIn("property date now: new Date()", self.qml)
        self.assertIn('readonly property string clockTime: Qt.formatTime(root.now, "HH:mm")',
                      self.qml)
        timer = block(self.qml, "Timer {")
        self.assertIn("interval: 30000", timer)
        self.assertIn("triggeredOnStart: true", timer)
        self.assertIn("onTriggered: root.now = new Date()", timer)
        # The date is the locale's own short date, with a language-free numeric
        # date behind it. Nothing spells a weekday or a month out.
        date = block(self.qml, "readonly property string clockDate:")
        self.assertIn("Qt.locale().toString(stamp", date)
        self.assertIn('Qt.formatDate(stamp, "dd.MM.yyyy")', date)
        for invented in ("January", "February", "March", "April", "June", "July",
                         "August", "September", "October", "November", "December",
                         "Monday", "Tuesday", "Wednesday", "Thursday", "Friday",
                         "Saturday", "Sunday", "Jan", "Dec"):
            self.assertNotIn(f'"{invented}"', self.qml, "a spelled-out date reached the QML")
        code = "\n".join(line for line in self.qml.splitlines()
                         if not line.strip().startswith("//"))
        self.assertEqual(re.findall(r"new Date\([^)]*\)", code),
                         ["new Date()", "new Date()"])

    # ---- the account -----------------------------------------------------

    def test_one_account_is_one_face_name_and_handle(self):
        accounts = enclosing(self.qml, "id: accountsBlock")
        self.assertIn("width: 96", accounts)
        self.assertIn("height: 96", accounts)
        self.assertIn("font.pixelSize: 24", accounts)
        self.assertIn("font.pixelSize: 14", accounts)
        self.assertIn("Qt.rgba(1, 1, 1, 0.75)", accounts)
        self.assertIn("text: root.handleFor(GreeterCtrl.selectedUser)", accounts)
        self.assertIn("text: root.displayNameFor(GreeterCtrl.selectedUser)", accounts)
        # The face comes before the name, which comes before the field.
        self.assertLess(accounts.index("width: 96"),
                        accounts.index("text: root.displayNameFor(GreeterCtrl.selectedUser)"))
        self.assertLess(accounts.index("text: root.displayNameFor(GreeterCtrl.selectedUser)"),
                        accounts.index("id: passField"))

    def test_many_accounts_get_a_compact_row_instead_of_a_second_face(self):
        # A single account has nothing to choose, so the row is absent and the
        # large face with the full name is the identity. More than one shows
        # 48 px faces with first names, and the chosen account is not drawn a
        # second time underneath: the ring on its tile says who is selected.
        self.assertIn("readonly property bool multiAccount: GreeterCtrl.accounts.length > 1",
                      self.qml)
        accounts = enclosing(self.qml, "id: accountsBlock")
        self.assertIn("visible: root.multiAccount && GreeterCtrl.accounts.length > 0", accounts)
        self.assertEqual(
            accounts.count(
                "visible: GreeterCtrl.accounts.length > 0 && !root.multiAccount"),
            2)
        tile = enclosing(self.qml, "delegate: Item {")
        self.assertIn("width: 48", tile)
        self.assertIn("height: 48", tile)
        self.assertIn("text: root.shortNameFor(modelData.username)", tile)
        self.assertIn("font.pixelSize: 10", tile)
        self.assertIn("Accessible.role: Accessible.RadioButton", tile)
        self.assertIn("Accessible.name: root.displayNameFor(modelData.username)", tile)
        self.assertIn("Keys.onReturnPressed: root.selectAccount(modelData.username)", tile)

    def test_no_placeholder_account_or_fake_data(self):
        # Rows come from the service; the screen invents none of them.
        self.assertIn("model: GreeterCtrl.accounts", self.qml)
        self.assertIn("function ensureSelection()", self.qml)
        self.assertIn("if (GreeterCtrl.accounts.length === 0) return", self.qml)
        for invented in ("example.com", "John Doe", "Jane Doe", "placeholder account"):
            self.assertNotIn(invented, self.qml)

    # ---- the password field ---------------------------------------------

    def test_the_password_field_is_the_briefed_dark_field_with_an_arrow(self):
        self.assertIn("readonly property int fieldWidth", self.qml)
        width = re.search(r"readonly property int fieldWidth: (.+)", self.qml).group(1)
        self.assertIn("280", width)
        self.assertIn("312", width)
        field = enclosing(self.qml, "id: passField")
        self.assertIn("width: root.fieldWidth", field)
        self.assertIn("height: 44", field)
        self.assertIn("radius: 8", field)
        self.assertIn("color: Qt.rgba(0, 0, 0, 0.35)", field)
        self.assertIn("Qt.rgba(1, 1, 1, 0.35)", field)
        self.assertIn("border.width: passInput.activeFocus ? 2 : 1", field)
        self.assertIn("echoMode: TextInput.Password", field)
        self.assertIn('color: "#FFFFFF"', field)
        self.assertIn("Qt.rgba(1, 1, 1, 0.75)", field)
        self.assertIn("onAccepted: root.submitPassword()", field)
        self.assertIn('name: "arrow-right"', field)
        self.assertIn("size: 18", field)
        self.assertIn('Accessible.name: qsTranslate("FinnOS", "Sign in")', field)

    def test_the_password_field_keeps_its_guards(self):
        # Busy makes the field read-only instead of disabled (a disabled field
        # loses the caret), a lockout disables it, and the credential is wiped
        # before it is handed to the controller.
        self.assertIn("readOnly: GreeterCtrl.busy", self.qml)
        self.assertIn('enabled: GreeterCtrl.selectedUser.length > 0 && root.stage !== "locked"',
                      self.qml)
        submit = block(self.qml, "function submitPassword()")
        self.assertIn("if (!GreeterCtrl.serviceAvailable || GreeterCtrl.busy) return", submit)
        self.assertIn('if (root.stage === "locked") return', submit)
        self.assertIn("if (GreeterCtrl.selectedUser.length === 0) return", submit)
        self.assertIn("if (passInput.text.length === 0) return", submit)
        self.assertIn("const secret = passInput.text", submit)
        self.assertIn('passInput.text = ""', submit)
        self.assertLess(submit.index('passInput.text = ""'),
                        submit.index("GreeterCtrl.submitPassword(secret)"))

    def test_the_error_is_one_line_below_the_field(self):
        accounts = enclosing(self.qml, "id: accountsBlock")
        self.assertIn("text: root.errorLine", accounts)
        self.assertIn('color: "#FFB4B4"', accounts)
        self.assertIn("font.pixelSize: 13", accounts)
        self.assertIn("wrapMode: Text.WordWrap", accounts)
        self.assertNotIn("FinnToast", self.qml)

    # ---- the five states -------------------------------------------------

    def test_the_controller_states_are_all_present_and_ordered(self):
        stage = block(self.qml, "readonly property string stage:")
        order = ['return "connecting"', 'return "starting"', 'return "changing"',
                 'return "locked"', 'return "accounts"']
        positions = [stage.index(marker) for marker in order]
        self.assertEqual(positions, sorted(positions))
        self.assertIn("if (!GreeterCtrl.serviceAvailable)", stage)
        self.assertIn("if (GreeterCtrl.sessionStarting)", stage)
        self.assertIn("if (GreeterCtrl.passwordChangeRequired", stage)
        self.assertIn("if (GreeterCtrl.lockoutSeconds > 0)", stage)
        self.assertIn('readonly property bool showingAccounts: stage === "accounts" '
                      '|| stage === "locked"', self.qml)

    def test_every_state_block_is_drawn(self):
        self.assertIn('visible: root.stage === "connecting"', self.qml)
        self.assertIn("visible: root.showingAccounts", self.qml)
        self.assertIn('visible: root.stage === "changing"', self.qml)
        self.assertIn('visible: root.stage === "starting"', self.qml)
        self.assertIn('qsTranslate("FinnOS", "Too many attempts. Try again in %1 s")', self.qml)
        for sentence in ("Preparing sign-in…", "Starting…", "Retry",
                         "Your password has expired. Choose a new password."):
            self.assertIn(f'qsTranslate("FinnOS", "{sentence}")', self.qml)

    def test_the_connecting_state_reports_a_wait_not_progress(self):
        connecting = enclosing(self.qml, "id: connectingBlock")
        for fake in ("BusyIndicator", "ProgressBar", "percent", "spinner"):
            self.assertNotIn(fake, connecting)
        self.assertIn('qsTranslate("FinnOS", "Preparing sign-in…")', connecting)
        self.assertIn("GreeterCtrl.connectService()", connecting)

    def test_the_locked_state_disables_the_action_it_cannot_take(self):
        submit = enclosing(self.qml, "id: submitSlot")
        self.assertIn('root.stage === "accounts"', submit)
        self.assertIn("!GreeterCtrl.busy", submit)
        self.assertIn("passInput.text.length > 0", submit)

    # ---- changing the password -------------------------------------------

    def test_the_change_form_is_the_same_composition(self):
        change = enclosing(self.qml, "id: changingBlock")
        self.assertIn("id: newField", change)
        self.assertIn("id: confirmField", change)
        self.assertIn("id: newInput", change)
        self.assertIn("id: confirmInput", change)
        self.assertIn("width: root.fieldWidth", change)
        self.assertIn("height: 44", change)
        self.assertIn("Qt.rgba(0, 0, 0, 0.35)", change)
        self.assertIn("text: root.displayNameFor(GreeterCtrl.selectedUser)", change)
        self.assertIn('qsTranslate("FinnOS", "New password")', change)
        self.assertIn('qsTranslate("FinnOS", "Confirm new password")', change)
        self.assertIn('qsTranslate("FinnOS", "Cancel")', change)
        self.assertIn('qsTranslate("FinnOS", "Save")', change)
        self.assertIn("root.cancelPasswordChange()", change)
        self.assertIn("root.submitNewPassword()", change)

    def test_the_change_form_keeps_its_guards(self):
        change = block(self.qml, "function submitNewPassword()")
        self.assertIn("if (!GreeterCtrl.serviceAvailable || GreeterCtrl.busy) return", change)
        self.assertIn('if (root.stage !== "changing") return', change)
        self.assertIn("if (GreeterCtrl.lockoutSeconds > 0) return", change)
        self.assertIn("if (GreeterCtrl.selectedUser.length === 0) return", change)
        self.assertIn("if (newInput.text !== confirmInput.text)", change)
        self.assertIn("root.passwordsDiffer = true", change)
        cancel = block(self.qml, "function cancelPasswordChange()")
        self.assertIn("if (GreeterCtrl.busy) return", cancel)
        # The dismissal is the service's demand for one account, never all.
        self.assertIn("root.changeCancelledFor = GreeterCtrl.selectedUser", cancel)
        self.assertIn('newInput.text = ""', cancel)
        self.assertIn('confirmInput.text = ""', cancel)

    def test_leaving_the_change_step_drops_the_new_password(self):
        handler = block(self.qml, "onStageChanged:")
        self.assertIn('if (stage !== "changing")', handler)
        self.assertIn('newInput.text = ""', handler)
        self.assertIn('confirmInput.text = ""', handler)
        self.assertIn("root.passwordsDiffer = false", handler)

    # ---- power -----------------------------------------------------------

    def test_power_is_three_quiet_actions_at_the_bottom_centre(self):
        row = enclosing(self.qml, "id: powerRow")
        self.assertIn("anchors.horizontalCenter: parent.horizontalCenter", row)
        self.assertIn("anchors.bottom: parent.bottom", row)
        self.assertIn("anchors.bottomMargin: 28", row)
        self.assertEqual(row.count("activeFocusOnTab: true"), 3)
        for ident, icon, label, verb in (
                ("powerOffAction", "power", "Power off", "poweroff"),
                ("restartAction", "restart", "Restart", "reboot"),
                ("suspendAction", "moon", "Suspend", "suspend")):
            action = enclosing(self.qml, f"id: {ident}")
            self.assertIn(f'name: "{icon}"', action)
            self.assertIn(f'size: 18', action)
            self.assertIn(f'text: qsTranslate("FinnOS", "{label}")', action)
            self.assertIn(f'Accessible.name: qsTranslate("FinnOS", "{label}")', action)
            self.assertIn(f'GreeterCtrl.power("{verb}")', action)
            self.assertIn("enabled: root.powerEnabled", action)
            self.assertIn("width: 40", action)
            self.assertIn("height: 40", action)
            self.assertIn("font.pixelSize: 12", action)

    def test_power_is_disabled_while_the_service_is_answering(self):
        self.assertIn("readonly property bool powerEnabled: !GreeterCtrl.busy "
                      '&& stage !== "starting"', self.qml)

    def test_the_greeter_sends_only_the_power_verbs_the_service_accepts(self):
        verbs = set(re.findall(r'GreeterCtrl\.power\("((?:[^"\\]|\\.)*)"\)', self.qml))
        self.assertEqual(verbs, {"reboot", "poweroff", "suspend"})

    # ---- the client contract and accessibility ---------------------------

    def test_the_greeter_is_a_client_of_the_controller(self):
        for call in ("GreeterCtrl.connectService()", "GreeterCtrl.selectUser(",
                     "GreeterCtrl.submitPassword(", "GreeterCtrl.submitNewPassword(",
                     "GreeterCtrl.power(", "GreeterCtrl.clearError()"):
            self.assertIn(call, self.qml)
        self.assertNotIn("qsTr(", self.qml)

    def test_every_control_is_reachable_and_named(self):
        # A control the keyboard cannot reach is a control a keyboard-only user
        # does not have; a control with no name is silent to a screen reader.
        self.assertIn("activeFocusOnTab: true", self.qml)
        self.assertIn('Accessible.name: qsTranslate("FinnOS", "Password")', self.qml)
        self.assertIn('Accessible.name: qsTranslate("FinnOS", "Sign in")', self.qml)
        self.assertIn('Accessible.name: qsTranslate("FinnOS", "Retry")', self.qml)
        self.assertIn('Accessible.name: qsTranslate("FinnOS", "Cancel")', self.qml)
        self.assertIn('Accessible.name: qsTranslate("FinnOS", "Save")', self.qml)
        self.assertIn('Accessible.name: root.displayNameFor(modelData.username)', self.qml)
        self.assertIn("Accessible.role: Accessible.RadioButton", self.qml)
        self.assertIn("Keys.onEscapePressed: root.clearCredential()", self.qml)
        self.assertIn("Keys.onReturnPressed", self.qml)
        self.assertIn("Keys.onSpacePressed", self.qml)

    def test_the_screen_animates_nothing(self):
        # The rejected composition moved the card between states. This one is
        # still, so a reduced-motion preference has no animation to suppress.
        for motion in ("NumberAnimation", "Behavior on", "SequentialAnimation",
                       "ParallelAnimation", "PropertyAnimation", "FinnSpring"):
            self.assertNotIn(motion, self.qml)


if __name__ == "__main__":
    unittest.main()
