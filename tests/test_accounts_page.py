"""Users page state machine, exercised with Qt's own QML engine.

The page publishes creation results through `SettingsCtrl.importResults`, whose
notify signal is `usersChanged` — the same signal the controller emits *before*
the helper starts. This suite feeds that exact order (pre-flight emit, then a
finished batch) so the page cannot mistake one for the other, and checks the
password-form signal, the results table and the guards without a display.

PyQt6 is not a build requirement of the tree, so the module skips when it or a
QML engine is unavailable instead of failing the suite.
"""

import os
import pathlib
import tempfile
import unittest

ROOT = pathlib.Path(__file__).resolve().parent.parent
PAGE = ROOT / "apps/settings/ui/AccountsPage.qml"

# The page loads FinnUI 1.0. The real module mixes QML controls with C++ types
# that need the built plugin, so the test writes a property-compatible stub
# module into a temporary directory and adds it to the import path.
THEME = """pragma Singleton
import QtQuick

QtObject {
    property bool dark: false
    property bool reducedMotion: false
    property string fontFamily: "sans"
    property string monoFontFamily: "mono"
    property string avatarColor: "blue"
    property var avatarPresets: [
        { id: "blue", topColor: "#7FB2FF", bottomColor: "#2B5FD9" }
    ]
    property color tile: "#FFFFFF"
    property color surfaceCanvas: "#F2F4F8"
    property color surfaceInput: "#F4F6FA"
    property color surfaceHover: "#0E000000"
    property color surfacePressed: "#18000000"
    property color tileOn: "#DCEBFF"
    property color hair: "#14000000"
    property color hairSoft: "#0D000000"
    property color ink: "#0F141A"
    property color dim: "#4B5260"
    property color mute: "#646D7A"
    property color accent: "#0066DB"
    property color on: "#0066DB"
    property color knob: "#FFFFFF"
    property color fill: "#FFFFFF"
    property color danger: "#DC2626"
    property color dangerHover: "#B91C1C"
    property color success: "#15803D"
    property real radiusSm: 5
    property real radiusMd: 8
    property int motionHoverIn: 120
    property int motionPressIn: 90

    function withAlpha(c, a) { return Qt.rgba(c.r, c.g, c.b, a) }
    function setAvatarColor(id) { avatarColor = id }
    function iconUrl(name, tint, size) { return "" }
}
"""

SQUIRCLE = """import QtQuick

Item {
    property color color: "white"
    property color borderColor: "transparent"
    property real borderWidth: 0
    property real radius: 0
    property real topLeftRadius: radius
    property real topRightRadius: radius
    property real bottomRightRadius: radius
    property real bottomLeftRadius: radius
    property bool specularRim: true
    property bool shadow: false
}
"""

AVATAR = """import QtQuick

Item {
    property string colorId: "blue"
    implicitWidth: 32
    implicitHeight: 32
}
"""

BUTTON = """import QtQuick

Item {
    property string text: ""
    property string variant: "secondary"
    property bool checked: false
    signal clicked()
}
"""

DIVIDER = """import QtQuick

Item {
    property bool vertical: false
}
"""

TOGGLE = """import QtQuick

Item {
    property bool checked: false
    signal toggled(bool checked)
}
"""

FILES = {
    "FinnTheme.qml": THEME,
    "FinnSquircle.qml": SQUIRCLE,
    "FinnAvatar.qml": AVATAR,
    "FinnButton.qml": BUTTON,
    "FinnDivider.qml": DIVIDER,
    "FinnToggle.qml": TOGGLE,
}

QMLDIR = """module FinnUI
singleton FinnTheme 1.0 FinnTheme.qml
FinnSquircle 1.0 FinnSquircle.qml
FinnAvatar 1.0 FinnAvatar.qml
FinnButton 1.0 FinnButton.qml
FinnDivider 1.0 FinnDivider.qml
FinnToggle 1.0 FinnToggle.qml
"""


def write_stub_module(directory):
    module = pathlib.Path(directory) / "FinnUI"
    module.mkdir(parents=True)
    (module / "qmldir").write_text(QMLDIR)
    for name, body in FILES.items():
        (module / name).write_text(body)


def account(username, *, current=False, primary=False, admin=False, custom=False,
            enabled=True):
    return {
        "username": username,
        "displayName": username.title(),
        "uid": 1000,
        "homeDir": "/home/" + username,
        "isCurrent": current,
        "isPrimary": primary,
        "isAdmin": admin,
        "customSudo": custom,
        "enabled": enabled,
        "enabledKnown": True,
        "activeSession": current,
        "isManaged": False,
        "avatarColor": "blue",
    }


def row(username, password, ok, status, error=""):
    return {
        "username": username,
        "password": password,
        "ok": ok,
        "status": status,
        "error": error,
    }


class AccountsPageTest(unittest.TestCase):
    """Drives the page through the controller's real notification order."""

    @classmethod
    def setUpClass(cls):
        try:
            os.environ.setdefault("QT_QPA_PLATFORM", "offscreen")
            from PyQt6.QtGui import QGuiApplication
            from PyQt6.QtQml import QQmlEngine
        except ImportError as error:
            raise unittest.SkipTest("PyQt6 is not available: %s" % error)
        try:
            cls.app = QGuiApplication.instance() or QGuiApplication([])
        except Exception as error:  # no usable platform plugin
            raise unittest.SkipTest("no QML runtime on this host: %s" % error)
        cls.tempdir = tempfile.TemporaryDirectory()
        write_stub_module(cls.tempdir.name)
        try:
            cls.engine = QQmlEngine()
        except Exception as error:
            raise unittest.SkipTest("no QML engine on this host: %s" % error)
        cls.engine.addImportPath(cls.tempdir.name)

    @classmethod
    def tearDownClass(cls):
        if getattr(cls, "engine", None) is not None:
            cls.engine.deleteLater()
        if getattr(cls, "tempdir", None) is not None:
            cls.tempdir.cleanup()

    # -- harness ---------------------------------------------------------

    def setUp(self):
        from PyQt6.QtCore import QObject, QUrl, pyqtProperty, pyqtSignal, pyqtSlot
        from PyQt6.QtQml import QQmlComponent

        class Ctrl(QObject):
            usersChanged = pyqtSignal()
            toastRequested = pyqtSignal(str, str)
            passwordChanged = pyqtSignal(str)

            def __init__(self):
                super().__init__()
                self._users = [
                    account("admin", current=True, primary=True, admin=True),
                    account("kim"),
                ]
                self._busy = False
                self._known = True
                self._results = []
                self.calls = []

            def _get_users(self):
                return self._users

            def _set_users(self, value):
                self._users = value
                self.usersChanged.emit()

            systemUsers = pyqtProperty("QVariantList", _get_users, _set_users,
                                       notify=usersChanged)

            def _get_busy(self):
                return self._busy

            def _set_busy(self, value):
                self._busy = value
                self.usersChanged.emit()

            userActionBusy = pyqtProperty(bool, _get_busy, _set_busy, notify=usersChanged)
            sudoPasswordRequired = pyqtProperty(bool, lambda s: True, notify=usersChanged)
            accountStatusKnown = pyqtProperty(bool, lambda s: s._known, notify=usersChanged)
            currentUserIsAdmin = pyqtProperty(
                bool, lambda s: any(u["isCurrent"] and u["isAdmin"] for u in s._users),
                notify=usersChanged)
            importResultsCsv = pyqtProperty(str, lambda s: "", notify=usersChanged)
            currentUser = pyqtProperty(str, lambda s: "admin", constant=True)

            def _get_results(self):
                return self._results

            def _set_results(self, value):
                self._results = value
                self.usersChanged.emit()

            importResults = pyqtProperty("QVariantList", _get_results, _set_results,
                                         notify=usersChanged)

            # The controller emits usersChanged with the old rows before the
            # helper runs, then publishes the rows once the run has finished.
            def preflight(self, verb, *args):
                self.calls.append((verb,) + args)
                self._busy = True
                self.usersChanged.emit()

            def complete(self, rows):
                self._results = rows
                self._busy = False
                self.usersChanged.emit()

            @pyqtSlot()
            def refreshUsers(self):
                self.usersChanged.emit()

            @pyqtSlot(str, str)
            def createAccounts(self, text, admin_password):
                self.preflight("createMany", text, admin_password)

            @pyqtSlot(str, str, str, bool, str, str)
            def createAccount(self, full_name, username, password, is_admin, color,
                              admin_password):
                self.preflight("create", full_name, username, password, is_admin, color,
                               admin_password)

            @pyqtSlot(str, result="QVariantList")
            def parseAccountRows(self, text):
                rows = []
                for line in text.splitlines():
                    fields = [f.strip() for f in line.split(",")]
                    if len(fields) < 2:
                        continue
                    rows.append({"fullName": fields[0], "username": fields[1],
                                 "isAdmin": len(fields) > 2 and fields[2] == "admin",
                                 "error": ""})
                return rows

            @pyqtSlot(str)
            def unlockAccountStatus(self, password):
                self.calls.append(("unlock", password))

            @pyqtSlot(str, bool, str)
            def setAccountRole(self, username, is_admin, password):
                self.calls.append(("role", username, is_admin, password))

            @pyqtSlot(str, bool, str)
            def setAccountEnabled(self, username, enabled, password):
                self.calls.append(("enabled", username, enabled, password))

            @pyqtSlot(str, str, str, bool)
            def changeAccountPassword(self, username, new_password, admin_password,
                                      must_change):
                self.preflight("passwd", username, new_password, admin_password, must_change)

            @pyqtSlot(str, str, bool)
            def deleteAccount(self, username, admin_password, remove_home):
                self.calls.append(("delete", username, remove_home))

            @pyqtSlot()
            def copyImportResults(self):
                self.calls.append(("copy",))

            @pyqtSlot()
            def saveImportResults(self):
                self.calls.append(("save",))

        self.ctrl = Ctrl()
        context = self.engine.rootContext()
        context.setContextProperty("SettingsCtrl", self.ctrl)
        self.engine.globalObject().setProperty(
            "qsTranslate", self.engine.evaluate("(function(ctx, src) { return src })"))

        component = QQmlComponent(self.engine, QUrl.fromLocalFile(str(PAGE)))
        failures = [error.toString() for error in component.errors()]
        self.assertEqual(failures, [], "AccountsPage.qml does not compile: %s" % failures)
        self.page = component.create()
        self.assertIsNotNone(self.page, "AccountsPage.qml did not instantiate")
        self.app.processEvents()

    def tearDown(self):
        if getattr(self, "page", None) is not None:
            self.page.deleteLater()
            self.page = None
        self.app.processEvents()

    # -- page access -----------------------------------------------------

    def prop(self, name):
        return self.page.property(name)

    def set_prop(self, name, value):
        self.page.setProperty(name, value)

    def visual_root(self):
        from PyQt6.QtQuick import QQuickItem

        for item in self.page.findChildren(QQuickItem):
            while item.parentItem() is not None:
                item = item.parentItem()
            return item
        return None

    def visuals(self):
        from PyQt6.QtQuick import QQuickItem

        def walk(item):
            yield item
            for child in item.childItems():
                yield from walk(child)

        root = self.visual_root()
        return list(walk(root)) if root is not None else []

    @staticmethod
    def shown(item):
        from PyQt6.QtQuick import QQuickItem

        while isinstance(item, QQuickItem):
            if item.property("visible") is False:
                return False
            item = item.parentItem()
        return True

    def buttons(self, label):
        return [item for item in self.visuals()
                if item.metaObject().className().startswith("FinnButton")
                and item.property("text") == label and self.shown(item)]

    def click(self, label):
        from PyQt6.QtCore import QMetaObject

        candidates = self.buttons(label)
        self.assertTrue(candidates, "no visible button %r" % label)
        # A QML signal is void, so PyQt6 returns None here; the observable
        # effect is what the caller asserts.
        QMetaObject.invokeMethod(candidates[0], "clicked")
        self.app.processEvents()

    def texts(self, label):
        return [item for item in self.visuals()
                if item.metaObject().className().startswith("QQuickText")
                and item.property("text") == label and self.shown(item)]

    def textedit(self):
        for item in self.visuals():
            if item.metaObject().className().startswith("QQuickTextEdit"):
                return item
        return None

    def open_bulk_form(self, text):
        self.set_prop("showAddForm", True)
        self.set_prop("addMode", "many")
        self.app.processEvents()
        editor = self.textedit()
        self.assertIsNotNone(editor, "the bulk editor is missing")
        editor.setProperty("text", text)
        self.app.processEvents()
        return editor

    # -- the pre-flight / completion contract ----------------------------

    def test_preflight_does_not_complete_the_form(self):
        self.ctrl.complete([row("anna", "pw-anna", True, "Created")])
        self.set_prop("resultsHidden", True)
        editor = self.open_bulk_form("Ben Doe, ben, standard\n")

        self.click("Create")

        self.assertEqual(self.ctrl.calls[-1][0], "createMany")
        self.assertIs(self.prop("showAddForm"), True)
        self.assertEqual(self.prop("pendingCreate"), "many")
        self.assertEqual(editor.property("text"), "Ben Doe, ben, standard\n")
        self.assertIs(self.prop("resultsHidden"), True,
                      "the previous batch's passwords came back on the pre-flight")

    def test_single_creation_closes_on_completed_ok_rows(self):
        self.set_prop("showAddForm", True)
        self.set_prop("addMode", "single")
        self.app.processEvents()
        self.click("Create")
        self.assertIs(self.prop("showAddForm"), True)

        self.ctrl.complete([row("kim", "pw-kim", True, "Created")])

        self.assertIs(self.prop("showAddForm"), False)
        self.assertIs(self.prop("resultsHidden"), False)
        self.assertEqual(self.prop("pendingCreate"), "")
        self.assertIn("pw-kim", self.prop("resultSignature"))

    def test_bulk_creation_clears_on_completed_ok_rows(self):
        editor = self.open_bulk_form("Anna Root, anna, admin\n")
        self.click("Create")
        self.assertNotEqual(editor.property("text"), "")

        self.ctrl.complete([
            row("anna", "pw-anna", True, "Created"),
            row("ben", "pw-ben", True, "Created"),
        ])

        self.assertEqual(editor.property("text"), "")
        self.assertIs(self.prop("resultsHidden"), False)

    def test_failed_batch_keeps_form_text_and_rows(self):
        editor = self.open_bulk_form("Cara, cara, standard\n")
        self.click("Create")

        self.ctrl.complete([row("cara", "", False, "Failed", "name taken")])

        self.assertIs(self.prop("showAddForm"), True)
        self.assertEqual(editor.property("text"), "Cara, cara, standard\n")
        self.assertEqual(self.prop("pendingCreate"), "")
        self.assertIs(self.prop("resultsHidden"), False)

    def test_refresh_of_the_same_rows_is_not_a_new_batch(self):
        self.ctrl.complete([row("anna", "pw-anna", True, "Created")])
        self.set_prop("resultsHidden", True)

        self.ctrl.refreshUsers()
        self.app.processEvents()

        self.assertIs(self.prop("resultsHidden"), True,
                      "a refresh re-showed the generated passwords")

    def test_new_batch_shows_the_table_again(self):
        self.ctrl.complete([row("anna", "pw-anna", True, "Created")])
        self.set_prop("resultsHidden", True)

        self.ctrl.complete([row("ben", "pw-ben", True, "Created")])

        self.assertIs(self.prop("resultsHidden"), False)

    # -- password form ---------------------------------------------------

    def test_password_signal_closes_only_its_own_form(self):
        self.set_prop("passwdTarget", "kim")
        self.app.processEvents()

        self.ctrl.passwordChanged.emit("sam")
        self.assertEqual(self.prop("passwdTarget"), "kim")

        self.ctrl.passwordChanged.emit("kim")
        self.assertEqual(self.prop("passwdTarget"), "")

    def test_password_failure_keeps_the_form_open(self):
        self.set_prop("passwdTarget", "kim")
        self.app.processEvents()

        self.click("Save")
        self.assertEqual(self.ctrl.calls[-1][0], "passwd")
        self.assertEqual(self.prop("passwdTarget"), "kim")

    # -- guards ----------------------------------------------------------

    def guard(self, name, value):
        from PyQt6.QtQml import QQmlExpression

        self.engine.rootContext().setContextProperty("arg", value)
        expression = QQmlExpression(self.engine.rootContext(), self.page,
                                    "%s(arg)" % name)
        result = expression.evaluate()
        self.assertFalse(expression.hasError(), expression.error().toString())
        if isinstance(result, tuple):
            result = result[0]
        return result

    def test_last_admin_and_primary_guards(self):
        admins = self.ctrl.systemUsers
        self.assertEqual(self.prop("enabledAdminCount"), 1)
        self.assertIs(self.guard("isLastAdmin", admins[0]), True)
        self.assertIs(self.guard("canChangeAccount", admins[0]), False)
        self.assertIs(self.guard("canChangeAccount", admins[1]), True)
        self.assertIs(self.guard("passwordChangeAllowed", admins[0]), True)

        self.ctrl.systemUsers = [account("admin", current=True, primary=True, admin=True),
                                 account("sam", admin=True)]
        self.app.processEvents()
        self.assertEqual(self.prop("enabledAdminCount"), 2)
        self.assertIs(self.guard("canChangeAccount", self.ctrl.systemUsers[1]), True)

    def test_non_admin_loses_the_mutations(self):
        self.ctrl.systemUsers = [account("admin", current=True, primary=True),
                                 account("kim")]
        self.app.processEvents()

        self.assertIs(self.ctrl.currentUserIsAdmin, False)
        self.assertFalse(self.buttons("Add user"))
        self.assertFalse(self.buttons("Change password"))
        self.assertFalse(self.buttons("Make admin"))
        self.assertFalse(self.buttons("Remove"))
        self.assertEqual(self.prop("currentAccount")["username"], "admin")

    def test_custom_sudo_badge_disables_role_and_delete(self):
        self.ctrl.systemUsers = [
            account("admin", current=True, primary=True, admin=True),
            account("legacy", custom=True),
        ]
        self.app.processEvents()

        self.assertTrue(self.texts("Admin (custom rule)"),
                        "the direct-sudo account has no badge")
        self.assertIs(self.guard("canChangeAccount", self.ctrl.systemUsers[1]), False)

        role_buttons = self.buttons("Make admin")
        self.assertTrue(role_buttons, "the role control is missing")
        self.assertIs(role_buttons[0].property("enabled"), False)

        remove_buttons = self.buttons("Remove")
        self.assertTrue(remove_buttons, "the remove control is missing")
        self.assertIs(remove_buttons[0].property("enabled"), False)


if __name__ == "__main__":
    unittest.main()
