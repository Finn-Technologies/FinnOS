"""Users page state machine, exercised with Qt's own QML engine.

The page publishes creation results through `SettingsCtrl.importResults`, whose
notify signal is `usersChanged` — the same signal the controller emits *before*
the helper starts. This suite feeds that exact order (pre-flight emit, then a
finished batch) so the page cannot mistake one for the other, and checks the
password-form signal, the results table, the one-panel-at-a-time structure and
the guards without a display.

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
    property double scale: 1.0
    property double launchScale: 1.0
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
    property color warning: "#D97706"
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
    property real shadowAlpha: 0
}
"""

ICON = """import QtQuick

Item {
    property string name: ""
    property string fallbackName: ""
    property color tint: "#000000"
    property int size: 20
    property bool monochrome: true
    implicitWidth: size
    implicitHeight: size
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

BADGE = """import QtQuick

Item {
    id: root
    property string text: ""
    property string tone: "neutral"
    implicitWidth: 40
    implicitHeight: 20

    Text { text: root.text }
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

ICON_BUTTON = """import QtQuick

Item {
    property string iconName: ""
    property string tooltipText: ""
    property int buttonSize: 32
    property int iconSize: 18
    signal clicked()
}
"""

EMPTY_STATE = """import QtQuick
import FinnUI 1.0

Item {
    property string iconName: "info"
    property string headline: ""
    property string description: ""
    property string actionText: ""
    signal actionClicked()
    implicitWidth: 320
    implicitHeight: 120

    FinnButton {
        visible: actionText.length > 0
        text: actionText
        variant: "primary"
        anchors.centerIn: parent
        onClicked: actionClicked()
    }
}
"""

SEARCH_FIELD = """import QtQuick

Item {
    property string text: ""
    property string placeholderText: ""
    property int fontSize: 12
    property bool glassStyle: true
    signal textEdited(string text)
    implicitWidth: 226
    implicitHeight: 30
}
"""

CONTEXT_MENU = """import QtQuick

Item {
    property bool opened: false
    property real menuX: 0
    property real menuY: 0
    property real scaleFactor: 1.0
    property var items: []
    signal triggered(string itemId)
    signal closed()

    function openAt(x, y, menuItems) {
        if (menuItems !== undefined) items = menuItems
        menuX = x
        menuY = y
        opened = true
    }

    function close() {
        if (!opened) return
        opened = false
        closed()
    }
}
"""

FILES = {
    "FinnTheme.qml": THEME,
    "FinnSquircle.qml": SQUIRCLE,
    "FinnAvatar.qml": AVATAR,
    "FinnButton.qml": BUTTON,
    "FinnBadge.qml": BADGE,
    "FinnDivider.qml": DIVIDER,
    "FinnToggle.qml": TOGGLE,
    "FinnIconButton.qml": ICON_BUTTON,
    "FinnIcon.qml": ICON,
    "FinnEmptyState.qml": EMPTY_STATE,
    "FinnSearchField.qml": SEARCH_FIELD,
    "FinnContextMenu.qml": CONTEXT_MENU,
}

QMLDIR = """module FinnUI
singleton FinnTheme 1.0 FinnTheme.qml
FinnSquircle 1.0 FinnSquircle.qml
FinnAvatar 1.0 FinnAvatar.qml
FinnButton 1.0 FinnButton.qml
FinnBadge 1.0 FinnBadge.qml
FinnDivider 1.0 FinnDivider.qml
FinnToggle 1.0 FinnToggle.qml
FinnIconButton 1.0 FinnIconButton.qml
FinnIcon 1.0 FinnIcon.qml
FinnEmptyState 1.0 FinnEmptyState.qml
FinnSearchField 1.0 FinnSearchField.qml
FinnContextMenu 1.0 FinnContextMenu.qml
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
        from PyQt6.QtQuick import QQuickWindow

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
            def logOut(self):
                self.calls.append(("logout",))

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

        # A positioner only lays out inside a window, and SettingsApp sizes its
        # Flickable from this page's implicitHeight, so the page is attached to
        # a real 800×500 window like the Settings one.
        self.window = QQuickWindow()
        self.window.resize(800, 500)
        self.window.show()
        self.page.setParentItem(self.window.contentItem())
        self.app.processEvents()

    def tearDown(self):
        if getattr(self, "page", None) is not None:
            self.page.deleteLater()
            self.page = None
        if getattr(self, "window", None) is not None:
            self.window.close()
            self.window.deleteLater()
            self.window = None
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

    @staticmethod
    def ancestors(item):
        from PyQt6.QtQuick import QQuickItem

        while isinstance(item, QQuickItem):
            yield item
            item = item.parentItem()

    def buttons(self, label):
        return [item for item in self.visuals()
                if item.metaObject().className().startswith("FinnButton")
                and item.property("text") == label and self.shown(item)]

    def icon_buttons(self, object_name=None):
        return [item for item in self.visuals()
                if item.metaObject().className().startswith("FinnIconButton")
                and self.shown(item)
                and (object_name is None or item.objectName() == object_name)]

    def texts(self, value):
        return [item for item in self.visuals()
                if item.metaObject().className().startswith("QQuickText")
                and item.property("text") == value and self.shown(item)]

    def widgets(self, type_name):
        return [item for item in self.visuals()
                if item.metaObject().className().startswith(type_name) and self.shown(item)]

    def click(self, label, which=0):
        from PyQt6.QtCore import QMetaObject

        candidates = self.buttons(label)
        self.assertTrue(candidates, "no visible button %r" % label)
        # A QML signal is void, so PyQt6 returns None here; the observable
        # effect is what the caller asserts.
        QMetaObject.invokeMethod(candidates[which], "clicked")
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

    def evaluate(self, expression_text, *arguments):
        from PyQt6.QtQml import QQmlExpression

        context = self.engine.rootContext()
        names = ["arg", "arg2"]
        for name, value in zip(names, arguments):
            context.setContextProperty(name, value)
        expression = QQmlExpression(context, self.page, expression_text)
        result = expression.evaluate()
        self.assertFalse(expression.hasError(), expression.error().toString())
        if isinstance(result, tuple):
            result = result[0]
        return result

    def menu_items(self, target):
        result = self.evaluate("menuItemsFor(arg)", target)
        if hasattr(result, "toVariant"):
            result = result.toVariant()
        return {item["id"]: item for item in result if "id" in item}

    # -- the pre-flight / completion contract ----------------------------

    def test_preflight_does_not_complete_the_form(self):
        self.ctrl.complete([row("anna", "pw-anna", True, "Created")])
        self.set_prop("resultsHidden", True)
        editor = self.open_bulk_form("Ben Doe, ben, standard\n")

        self.click("Create accounts")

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
        self.click("Create accounts")
        self.assertNotEqual(editor.property("text"), "")

        self.ctrl.complete([
            row("anna", "pw-anna", True, "Created"),
            row("ben", "pw-ben", True, "Created"),
        ])

        self.assertEqual(editor.property("text"), "")
        self.assertIs(self.prop("resultsHidden"), False)

    def test_failed_batch_keeps_form_text_and_rows(self):
        editor = self.open_bulk_form("Cara, cara, standard\n")
        self.click("Create accounts")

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

    # -- page structure --------------------------------------------------

    def test_page_is_a_scannable_column(self):
        self.assertGreater(self.prop("implicitHeight"), 0,
                           "SettingsApp sizes the Flickable from implicitHeight")
        self.assertEqual(self.prop("accountCount"), 2)
        self.assertIs(self.prop("hasOtherAccounts"), True)
        self.assertTrue(self.texts("Users"), "the page header title is missing")
        self.assertTrue(self.texts("This account"), "the identity card has no label")
        self.assertTrue(self.texts("Accounts"), "the list section has no label")

        # One identity card and two calm rows, each with a trailing menu
        # button, and no inline row action links.
        self.assertTrue(self.buttons("Add user"))
        self.assertTrue(self.buttons("Change password"))
        self.assertEqual(len(self.widgets("FinnAvatar")), 3)
        self.assertEqual(len(self.icon_buttons("accountMenuTrigger")), 2)
        self.assertFalse(self.buttons("Password"), "a row still carries inline links")
        self.assertFalse(self.buttons("Make standard"))

    def test_one_panel_at_a_time(self):
        self.set_prop("showAddForm", True)
        self.app.processEvents()
        self.assertTrue(self.buttons("Create"))

        # Opening a row action closes the add panel rather than stacking a
        # second form below it.
        kim = self.ctrl.systemUsers[1]
        self.evaluate("openAccountMenu(arg, null)", kim)
        self.evaluate("handleMenuAction('password')")

        self.assertIs(self.prop("showAddForm"), False,
                      "the add panel stayed open beside the manage panel")
        self.assertIs(self.prop("manageOpen"), True)
        self.assertEqual(self.prop("manageAction"), "password")
        self.assertTrue(self.texts("Change password for Kim"))
        self.assertTrue(self.buttons("Save password"))
        self.assertFalse(self.buttons("Create"))

        self.click("Cancel")
        self.assertEqual(self.prop("manageAction"), "")
        self.assertIs(self.prop("manageOpen"), False)

    def test_unlock_reveal_resets_when_the_status_arrives(self):
        self.ctrl._known = False
        self.ctrl.usersChanged.emit()
        self.app.processEvents()
        self.set_prop("unlockOpen", True)
        self.app.processEvents()

        self.ctrl._known = True
        self.ctrl.usersChanged.emit()
        self.app.processEvents()

        self.assertIs(self.prop("unlockOpen"), False,
                      "a half-open unlock form outlived the banner")

    def test_manage_confirm_rechecks_its_guard(self):
        self.evaluate("openAccountMenu(arg, null)", self.ctrl.systemUsers[1])
        self.evaluate("handleMenuAction('enabled')")
        self.assertEqual(self.prop("manageAction"), "disable")
        self.assertIs(self.evaluate("manageConfirmEnabled()"), True)

        # The status went hidden while the panel was open; the helper would
        # now refuse, so the button must refuse too.
        self.ctrl._known = False
        self.ctrl.usersChanged.emit()
        self.app.processEvents()
        self.assertIs(self.evaluate("manageConfirmEnabled()"), False,
                      "the panel still offered a change the helper would refuse")
        self.assertIs(self.buttons("Disable")[0].property("enabled"), False)

    def test_empty_state_replaces_the_one_row_list(self):
        self.ctrl.systemUsers = [account("admin", current=True, primary=True, admin=True)]
        self.app.processEvents()

        self.assertIs(self.prop("hasOtherAccounts"), False)
        states = self.widgets("FinnEmptyState")
        self.assertEqual(len(states), 1)
        self.assertEqual(states[0].property("headline"), "No other accounts yet")

        # The lone current account is not also a 56 px row with its own menu
        # button: the identity card's avatar is the only avatar on the page,
        # and no row trigger exists.
        self.assertEqual(len(self.widgets("FinnAvatar")), 1,
                         "the one-account list row was drawn beside the empty state")
        self.assertFalse(self.icon_buttons("accountMenuTrigger"),
                         "the one-account row kept its trailing menu button")

        # The empty state explains, the header acts: FinnEmptyState hard-codes
        # a primary action button, so an action here would draw the page's
        # second primary Add user.
        self.assertEqual(states[0].property("actionText"), "",
                         "the empty state drew a second Add user button")
        self.assertEqual(len(self.buttons("Add user")), 1,
                         "the one-account screen does not show exactly one Add user action")

    def test_header_add_user_is_the_one_primary_on_a_fresh_machine(self):
        self.ctrl.systemUsers = [account("admin", current=True, primary=True, admin=True)]
        self.app.processEvents()

        buttons = self.buttons("Add user")
        self.assertEqual(len(buttons), 1,
                         "a fresh machine shows %d Add user actions" % len(buttons))
        header = buttons[0]
        self.assertFalse(any(ancestor.metaObject().className().startswith("FinnEmptyState")
                             for ancestor in self.ancestors(header)),
                         "the only Add user is the empty state's, not the header's")
        self.assertIs(header.property("enabled"), True)

        from PyQt6.QtCore import QMetaObject

        QMetaObject.invokeMethod(header, "clicked")
        self.app.processEvents()
        self.assertIs(self.prop("showAddForm"), True)
        self.assertTrue(self.buttons("Create"))

    def test_manage_panel_leaves_one_active_add_user(self):
        self.evaluate("openAccountMenu(arg, null)", self.ctrl.systemUsers[1])
        self.evaluate("handleMenuAction('role')")
        self.app.processEvents()

        self.assertIs(self.prop("manageOpen"), True)
        self.assertTrue(self.buttons("Make admin"))

        adds = self.buttons("Add user")
        self.assertEqual(len(adds), 1)
        self.assertIs(adds[0].property("enabled"), False,
                      "a second primary Add user stayed active beside the manage panel")

    def test_preview_error_stays_inside_the_card(self):
        # 550 px page width leaves the 518 px content width the Settings window
        # gives this page at its real size.
        self.window.resize(550, 500)
        self.app.processEvents()
        self.assertEqual(self.prop("width"), 550)

        self.set_prop("showAddForm", True)
        self.set_prop("addMode", "many")
        self.set_prop("previewRows", [{
            "fullName": "Cara Longname",
            "username": "cara",
            "isAdmin": False,
            "error": "the username is already taken",
        }])
        self.app.processEvents()

        errors = [item for item in self.visuals()
                  if item.metaObject().className().startswith("QQuickText")
                  and item.property("text") == "the username is already taken"]
        self.assertEqual(len(errors), 1, "the preview error line is missing")
        error = errors[0]
        self.assertIsNotNone(error)

        self.assertGreaterEqual(error.x(), 0)
        self.assertGreater(error.width(), 400,
                           "the error line shares its width with the columns")
        self.assertLessEqual(error.x() + error.width(),
                             self.prop("contentWidth"),
                             "the preview error is drawn outside the card")

    def test_search_field_appears_only_for_a_long_list(self):
        self.assertFalse(self.widgets("FinnSearchField"))
        self.ctrl.systemUsers = [account("admin", current=True, primary=True, admin=True)] + [
            account("user%d" % i) for i in range(6)
        ]
        self.app.processEvents()
        self.assertTrue(self.widgets("FinnSearchField"))

    # -- the row menu ----------------------------------------------------

    def test_menu_follows_the_guards(self):
        admin = self.ctrl.systemUsers[0]
        kim = self.ctrl.systemUsers[1]

        own = self.menu_items(admin)
        self.assertTrue(own["password"]["enabled"])
        self.assertFalse(own["role"]["enabled"])
        self.assertFalse(own["enabled"]["enabled"])
        self.assertFalse(own["delete"]["enabled"])

        other = self.menu_items(kim)
        self.assertTrue(other["password"]["enabled"])
        self.assertTrue(other["role"]["enabled"])
        self.assertTrue(other["enabled"]["enabled"])
        self.assertTrue(other["delete"]["enabled"])

        # The last enabled administrator cannot demote or remove itself, and
        # an unknown status locks every role change.
        self.ctrl._known = False
        self.ctrl.usersChanged.emit()
        self.app.processEvents()
        locked = self.menu_items(kim)
        self.assertFalse(locked["role"]["enabled"])
        self.assertFalse(locked["delete"]["enabled"])

    def test_menu_action_opens_the_manage_panel(self):
        kim = self.ctrl.systemUsers[1]
        self.evaluate("openAccountMenu(arg, null)", kim)
        self.assertEqual(self.prop("menuTarget"), "kim")

        self.evaluate("handleMenuAction('role')")
        self.assertEqual(self.prop("manageAction"), "role")
        self.assertEqual(self.prop("manageTarget"), "kim")
        self.assertTrue(self.buttons("Make admin"),
                        "the panel's confirming button does not name the action")

        self.click("Cancel")
        self.assertEqual(self.prop("manageAction"), "")

    def test_menu_does_not_open_a_guarded_panel(self):
        current = self.ctrl.systemUsers[0]
        self.evaluate("openAccountMenu(arg, null)", current)
        self.evaluate("handleMenuAction('delete')")
        self.assertEqual(self.prop("deleteTarget"), "")
        self.assertIs(self.prop("manageOpen"), False)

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

        self.click("Save password")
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
        self.assertFalse(self.icon_buttons("accountMenuTrigger"))
        self.assertEqual(self.prop("currentAccount")["username"], "admin")
        # Signing out is not an administration action.
        self.assertTrue(self.buttons("Log out…"))

    def test_logout_confirms_once_and_calls_the_controller(self):
        self.click("Log out…")
        self.assertIs(self.prop("logoutOpen"), True)
        self.assertTrue(self.texts("Log out of Admin?"))
        self.click("Log out")
        self.assertIs(self.prop("logoutOpen"), False)
        self.assertEqual(self.ctrl.calls.count(("logout",)), 1)

    def test_panels_are_exclusive(self):
        self.set_prop("showAddForm", True)
        self.set_prop("passwdTarget", "kim")
        self.set_prop("deleteTarget", "kim")
        self.app.processEvents()

        self.click("Log out…")
        self.assertIs(self.prop("logoutOpen"), True)
        self.assertIs(self.prop("showAddForm"), False)
        self.assertEqual(self.prop("passwdTarget"), "")
        self.assertEqual(self.prop("deleteTarget"), "")

        self.click("Add user")
        self.assertIs(self.prop("logoutOpen"), False)
        self.assertIs(self.prop("showAddForm"), True)

    def test_custom_sudo_badge_disables_role_and_delete(self):
        self.ctrl.systemUsers = [
            account("admin", current=True, primary=True, admin=True),
            account("legacy", custom=True),
        ]
        self.app.processEvents()

        self.assertTrue(self.texts("Admin (custom rule)"),
                        "the direct-sudo account has no badge")
        self.assertIs(self.guard("canChangeAccount", self.ctrl.systemUsers[1]), False)

        items = self.menu_items(self.ctrl.systemUsers[1])
        self.assertIs(items["role"]["enabled"], False,
                      "the role action is enabled for a custom-sudo account")
        self.assertIs(items["delete"]["enabled"], False,
                      "the remove action is enabled for a custom-sudo account")


MENU = ROOT / "src/ui/qml/controls/FinnContextMenu.qml"

# A representative menu: an action, a separator, a second action and a
# disabled danger action, which Up/Down must skip.
MENU_ITEMS = [
    {"id": "password", "label": "Change password", "enabled": True},
    {"separator": True},
    {"id": "role", "label": "Make admin", "enabled": True},
    {"id": "remove", "label": "Remove", "danger": True, "enabled": False},
]


class ContextMenuKeyboardTest(unittest.TestCase):
    """The real FinnContextMenu, driven by key events.

    The page test uses a stub menu, so this class loads the shipped component
    and presses real keys: the row menu's role/disable/delete actions are only
    reachable through it, and they must not be pointer-only.
    """

    @classmethod
    def setUpClass(cls):
        try:
            os.environ.setdefault("QT_QPA_PLATFORM", "offscreen")
            from PyQt6.QtGui import QGuiApplication
            from PyQt6.QtQml import QQmlEngine
            from PyQt6.QtTest import QTest
        except ImportError as error:
            raise unittest.SkipTest("PyQt6 is not available: %s" % error)
        cls.QTest = QTest
        try:
            cls.app = QGuiApplication.instance() or QGuiApplication([])
        except Exception as error:  # no usable platform plugin
            raise unittest.SkipTest("no QML runtime on this host: %s" % error)
        cls.tempdir = tempfile.TemporaryDirectory()
        write_stub_module(cls.tempdir.name)
        cls.engine = QQmlEngine()
        cls.engine.addImportPath(cls.tempdir.name)

    @classmethod
    def tearDownClass(cls):
        if getattr(cls, "engine", None) is not None:
            cls.engine.deleteLater()
        if getattr(cls, "tempdir", None) is not None:
            cls.tempdir.cleanup()

    def setUp(self):
        from PyQt6.QtCore import QUrl
        from PyQt6.QtQml import QQmlComponent
        from PyQt6.QtQuick import QQuickWindow

        component = QQmlComponent(self.engine, QUrl.fromLocalFile(str(MENU)))
        failures = [error.toString() for error in component.errors()]
        self.assertEqual(failures, [], "FinnContextMenu.qml does not compile: %s" % failures)
        self.menu = component.create()
        self.assertIsNotNone(self.menu, "FinnContextMenu.qml did not instantiate")

        self.window = QQuickWindow()
        self.window.resize(400, 300)
        self.window.show()
        self.window.requestActivate()
        self.menu.setParentItem(self.window.contentItem())
        self.hits = []
        self.menu.triggered.connect(lambda item_id: self.hits.append(item_id))
        self.app.processEvents()

    def tearDown(self):
        if getattr(self, "window", None) is not None:
            self.window.close()
            self.window.deleteLater()
            self.window = None
        if getattr(self, "menu", None) is not None:
            self.menu.deleteLater()
            self.menu = None
        self.app.processEvents()

    def open_menu(self):
        self.menu.openAt(20, 20, MENU_ITEMS)
        self.app.processEvents()
        self.assertIs(self.menu.property("opened"), True)

    def press(self, key):
        from PyQt6.QtCore import Qt  # noqa: F401  (documents the key space)

        self.QTest.keyClick(self.window, key)
        self.app.processEvents()

    def test_a_mouse_opened_menu_shows_no_selection(self):
        self.open_menu()
        self.assertEqual(self.menu.property("selectedIndex"), -1)
        self.assertIs(self.menu.property("keyboardNav"), False)

    def test_arrows_move_the_selection_and_skip_disabled_items(self):
        from PyQt6.QtCore import Qt

        self.open_menu()

        self.press(Qt.Key.Key_Down)
        self.assertEqual(self.menu.property("selectedIndex"), 0)
        self.assertIs(self.menu.property("keyboardNav"), True)

        self.press(Qt.Key.Key_Down)
        self.assertEqual(self.menu.property("selectedIndex"), 2,
                         "the separator or the disabled Remove was selected")

        self.press(Qt.Key.Key_Up)
        self.assertEqual(self.menu.property("selectedIndex"), 0)

    def test_return_activates_the_selected_item(self):
        from PyQt6.QtCore import Qt

        self.open_menu()
        self.press(Qt.Key.Key_Down)
        self.press(Qt.Key.Key_Return)

        self.assertEqual(self.hits, ["password"])
        self.assertIs(self.menu.property("opened"), False)

    def test_return_without_arrows_activates_the_first_enabled_item(self):
        from PyQt6.QtCore import Qt

        self.open_menu()
        self.press(Qt.Key.Key_Return)

        self.assertEqual(self.hits, ["password"])
        self.assertIs(self.menu.property("opened"), False)

    def test_escape_closes_without_acting(self):
        from PyQt6.QtCore import Qt

        self.open_menu()
        self.press(Qt.Key.Key_Escape)

        self.assertEqual(self.hits, [])
        self.assertIs(self.menu.property("opened"), False)

    def test_a_disabled_item_is_never_activated(self):
        from PyQt6.QtCore import Qt

        self.open_menu()
        for _ in range(len(MENU_ITEMS) + 1):
            self.press(Qt.Key.Key_Down)
            self.assertNotEqual(self.menu.property("selectedIndex"), 3,
                                "the disabled Remove item was selected")


if __name__ == "__main__":
    unittest.main()
