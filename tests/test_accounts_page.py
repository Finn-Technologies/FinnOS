"""Users page state machine and layout, exercised with Qt's own QML engine.

The page publishes creation results through `SettingsCtrl.importResults`, whose
notify signal is `usersChanged` — the same signal the controller emits *before*
the helper starts. This suite feeds that exact order (pre-flight emit, then a
finished batch) so the page cannot mistake one for the other, and checks the
signed-in card, the account list's detail panel, the add and manage panels,
the generated-password table, the guards, and keyboard access without a display.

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
        { id: "blue", topColor: "#7FB2FF", bottomColor: "#2B5FD9" },
        { id: "mint", topColor: "#34D399", bottomColor: "#059669" },
        { id: "coral", topColor: "#FB7185", bottomColor: "#E11D48" }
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

FOCUS_RING = """import QtQuick

Item {
    property bool shown: false
    property real radiusValue: 8
    property int ringWidth: 2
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
    "FinnFocusRing.qml": FOCUS_RING,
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
FinnFocusRing 1.0 FinnFocusRing.qml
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
            enabled=True, color="blue"):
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
        "avatarColor": color,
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
                    account("kim", color="red"),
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
        self.window.requestActivate()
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

    def item(self, object_name):
        for candidate in self.visuals():
            if candidate.objectName() == object_name and self.shown(candidate):
                return candidate
        return None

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

    def click_icon(self, object_name):
        from PyQt6.QtCore import QMetaObject

        candidates = self.icon_buttons(object_name)
        self.assertTrue(candidates, "no visible icon button %r" % object_name)
        QMetaObject.invokeMethod(candidates[0], "clicked")
        self.app.processEvents()

    def click_item(self, object_name):
        """Press a named button whose label is shared with another panel."""
        from PyQt6.QtCore import QMetaObject

        target = self.item(object_name)
        self.assertIsNotNone(target, "no visible item %r" % object_name)
        QMetaObject.invokeMethod(target, "clicked")
        self.app.processEvents()

    def rows(self):
        return [item for item in self.visuals()
                if item.objectName() == "accountRow" and self.shown(item)]

    def row(self, username):
        for candidate in self.rows():
            value = candidate.property("account")
            if value and value.get("username") == username:
                return candidate
        return None

    def click_row(self, username):
        from PyQt6.QtCore import QPointF, Qt

        target = self.row(username)
        self.assertIsNotNone(target, "no visible row for %s" % username)
        point = target.mapToScene(QPointF(target.width() / 2,
                                          target.height() / 2)).toPoint()
        self.QTest.mouseClick(self.window, Qt.MouseButton.LeftButton,
                              Qt.KeyboardModifier.NoModifier, point)
        self.app.processEvents()

    def open_bulk_form(self, text):
        self.set_prop("showAddForm", True)
        self.set_prop("addMode", "many")
        self.app.processEvents()
        editor = self.item("manyText")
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

    def users(self, *accounts):
        self.ctrl.systemUsers = list(accounts)
        self.app.processEvents()

    def press(self, key):
        self.QTest.keyClick(self.window, key)
        self.app.processEvents()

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
        self.assertTrue(self.texts("New accounts"))
        self.assertTrue(any(item.property("text") == "pw-kim"
                            for item in self.widgets("QQuickTextEdit")))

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
        self.assertEqual(self.prop("otherAccountCount"), 1)
        self.assertIs(self.prop("hasOtherAccounts"), True)
        self.assertTrue(self.texts("Signed in as"), "the signed-in card has no label")
        self.assertTrue(self.texts("Accounts"), "the list section has no label")

        # Exactly one other account is a row; the signed-in account is the
        # card above and is never listed again.
        rows = self.rows()
        self.assertEqual(len(rows), 1)
        self.assertEqual(rows[0].property("height"), 64)
        self.assertIs(rows[0].property("activeFocusOnTab"), True)

        self.assertTrue(self.buttons("Add user"))
        self.assertTrue(self.buttons("Change password"))
        self.assertEqual(len(self.widgets("FinnAvatar")), 2)
        self.assertFalse(self.icon_buttons("accountMenuTrigger"),
                         "a row still carries a context-menu trigger")
        self.assertFalse(self.widgets("FinnContextMenu"),
                         "the page still instantiates the context menu")
        self.assertEqual(len([icon for icon in self.widgets("FinnIcon")
                              if icon.property("name") == "chevron-right"]), 1)

    def test_account_rows_have_touch_targets(self):
        row_item = self.rows()[0]
        self.assertGreaterEqual(row_item.property("height"), 60)
        for label in ("Add user", "Change password", "Log out…"):
            for button in self.buttons(label):
                self.assertGreaterEqual(button.property("implicitHeight"), 32,
                                        "%r is below the 32 px touch target" % label)

    def test_signed_in_card_uses_the_account_avatar(self):
        self.users(account("admin", current=True, primary=True, admin=True,
                           color="green"),
                   account("kim", color="red"))
        colors = [avatar.property("colorId") for avatar in self.widgets("FinnAvatar")]
        self.assertIn("green", colors)
        self.assertIn("red", colors)
        self.assertNotIn("blue", colors)

    def test_signed_in_card_offers_every_avatar_colour(self):
        flow = self.item("signedInSwatches")
        self.assertIsNotNone(flow, "the signed-in card has no avatar colour row")
        swatches = [child for child in flow.childItems()
                    if child.property("width") == 28]
        self.assertEqual(len(swatches), 3,
                         "the avatar colour row does not show every preset")
        self.assertTrue(all(child.property("height") == 28 for child in swatches),
                        "an avatar swatch has no 28 px touch target")

    def test_the_users_title_lives_only_in_the_window_chrome(self):
        source = (ROOT / "apps/settings/ui/SettingsApp.qml").read_text()
        self.assertIn("pageTitle: {", source)
        self.assertIn("if (entry.id === key) return entry.label", source,
                      "the window chrome no longer names the page from navItems")
        page = (ROOT / "apps/settings/ui/AccountsPage.qml").read_text()
        self.assertNotIn('qsTranslate("FinnOS", "Users")', page,
                         "the Users page repeats the window chrome title")

    def test_opening_a_detail_panel_asks_the_page_to_reveal_it(self):
        page = (ROOT / "apps/settings/ui/AccountsPage.qml").read_text()
        self.assertIn("signal revealDetail()", page)
        self.assertIn("accountsPage.revealDetail()", page,
                      "selecting a row never asks the page to scroll to its detail")
        host = (ROOT / "apps/settings/ui/SettingsApp.qml").read_text()
        self.assertIn("onRevealDetail:", host,
                      "SettingsApp does not listen for the detail reveal")
        self.assertIn("mainFlick.contentY", host,
                      "the detail reveal does not move the page")

    # -- selection and the detail panel ----------------------------------

    def test_a_row_selects_the_detail_panel(self):
        self.click_row("kim")

        self.assertEqual(self.prop("selectedUsername"), "kim")
        self.assertIs(self.prop("detailOpen"), True)
        self.assertEqual(len(self.widgets("FinnAvatar")), 3,
                         "the detail panel does not repeat the identity")
        self.assertTrue(self.texts("@kim · /home/kim"))
        for name in ("detailRole", "detailEnabled", "detailPassword", "detailRemove"):
            self.assertIsNotNone(self.item(name),
                                 "the detail panel does not offer %r" % name)
        self.assertEqual(self.item("detailRole").property("text"), "Make admin")
        self.assertEqual(self.item("detailEnabled").property("text"), "Disable")

        self.click_icon("detailClose")
        self.assertEqual(self.prop("selectedUsername"), "")
        self.assertIs(self.prop("detailOpen"), False)

    def test_detail_actions_follow_the_guards(self):
        # The break-glass account's password is only editable from its own
        # login, and role/delete are refused for it entirely.
        self.users(account("admin", current=True, primary=True, admin=True),
                   account("backup", primary=True, admin=True))
        self.click_row("backup")
        self.assertTrue(self.texts("The primary account cannot be changed here."))
        for name in ("detailRole", "detailEnabled", "detailPassword", "detailRemove"):
            self.assertIsNone(self.item(name),
                              "the primary account still offers %r" % name)

        # A direct sudoers rule is not the role the page manages.
        self.users(account("admin", current=True, primary=True, admin=True),
                   account("legacy", custom=True))
        self.click_row("legacy")
        self.assertTrue(self.texts(
            "This account has a custom sudo rule; its role cannot be changed here."))
        self.assertTrue(self.texts("Admin (custom rule)"))
        for name in ("detailRole", "detailEnabled", "detailRemove"):
            self.assertIsNone(self.item(name),
                              "the custom-sudo account still offers %r" % name)
        self.assertIsNotNone(self.item("detailPassword"),
                             "password reset is still allowed for a custom-sudo account")

    def test_unknown_status_locks_the_detail_actions(self):
        self.ctrl._known = False
        self.ctrl.usersChanged.emit()
        self.app.processEvents()

        self.click_row("kim")
        self.assertTrue(self.texts(
            "Role and status changes are locked until the account status is unlocked."))
        for name in ("detailRole", "detailEnabled", "detailRemove"):
            self.assertIsNone(self.item(name),
                              "an unknown status still offers %r" % name)
        self.assertIsNotNone(self.item("detailPassword"))

    def test_non_admin_loses_the_mutations(self):
        self.users(account("admin", current=True, primary=True),
                   account("kim"))

        self.assertIs(self.ctrl.currentUserIsAdmin, False)
        self.assertFalse(self.buttons("Add user"))
        self.assertFalse(self.buttons("Change password"))
        self.assertTrue(self.buttons("Log out…"))
        self.assertEqual(self.prop("currentAccount")["username"], "admin")

        self.click_row("kim")
        self.assertTrue(self.texts("Only an administrator can change this account."))
        for name in ("detailRole", "detailEnabled", "detailPassword", "detailRemove"):
            self.assertIsNone(self.item(name),
                              "a non-administrator was offered %r" % name)

    def test_empty_state_replaces_the_list(self):
        self.users(account("admin", current=True, primary=True, admin=True))

        self.assertIs(self.prop("hasOtherAccounts"), False)
        self.assertEqual(self.prop("otherAccountCount"), 0)
        self.assertEqual(self.rows(), [])
        states = self.widgets("FinnEmptyState")
        self.assertEqual(len(states), 1)
        self.assertEqual(states[0].property("headline"), "No other accounts yet")

        # The lone current account is not also a row: only the signed-in
        # card's avatar is drawn.
        self.assertEqual(len(self.widgets("FinnAvatar")), 1)
        self.assertEqual(states[0].property("actionText"), "",
                         "the empty state drew a second Add user button")
        self.assertEqual(len(self.buttons("Add user")), 1,
                         "the one-account screen does not show exactly one Add user action")

    def test_header_add_user_is_the_one_primary_on_a_fresh_machine(self):
        self.users(account("admin", current=True, primary=True, admin=True))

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

    @staticmethod
    def ancestors(item):
        from PyQt6.QtQuick import QQuickItem

        while isinstance(item, QQuickItem):
            yield item
            item = item.parentItem()

    def test_manage_panel_leaves_one_active_add_user(self):
        self.click_row("kim")
        self.click("Make admin")

        self.assertIs(self.prop("manageOpen"), True)
        self.assertTrue(self.buttons("Make admin"))

        adds = self.buttons("Add user")
        self.assertEqual(len(adds), 1)
        self.assertIs(adds[0].property("enabled"), False,
                      "a second primary Add user stayed active beside the manage panel")

    def test_one_panel_at_a_time(self):
        self.set_prop("showAddForm", True)
        self.app.processEvents()
        self.assertTrue(self.buttons("Create"))

        # Opening a row action closes the add panel rather than stacking a
        # second form below it.
        self.evaluate("openPasswordPanel('kim')")
        self.app.processEvents()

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

    def test_only_one_manage_form_at_a_time(self):
        self.click_row("kim")
        kim = self.row("kim").property("account")

        self.evaluate("openPasswordPanel('kim')")
        self.assertEqual(self.prop("passwdTarget"), "kim")
        self.evaluate("openDeletePanel(arg)", kim)
        self.assertEqual(self.prop("passwdTarget"), "",
                         "the password form survived the delete panel")
        self.assertEqual(self.prop("deleteTarget"), "kim")
        self.assertEqual(self.prop("manageAction"), "delete")

        self.evaluate("openEnabledForm(arg)", kim)
        self.assertEqual(self.prop("deleteTarget"), "",
                         "the delete panel survived the disable panel")
        self.assertEqual(self.prop("manageAction"), "disable")

        self.evaluate("openRoleForm(arg)", kim)
        self.assertEqual(self.prop("pendingTarget"), "kim")
        self.assertEqual(self.prop("manageAction"), "role")

    def test_manage_confirm_rechecks_its_guard(self):
        self.click_row("kim")
        self.click("Disable")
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

    def test_manage_role_and_enable_close_on_the_changed_list(self):
        self.click_row("kim")
        self.click("Make admin")
        self.click("Make admin")  # the panel's confirm

        self.assertEqual(self.ctrl.calls[-1], ("role", "kim", True, ""))
        self.assertIs(self.prop("manageOpen"), True)

        kim = dict(self.row("kim").property("account"))
        kim["isAdmin"] = True
        self.users(self.ctrl.systemUsers[0], kim)
        self.assertIs(self.prop("manageOpen"), False,
                      "the role form stayed open after the list showed the change")

        self.click("Disable")
        self.click("Disable")
        self.assertEqual(self.ctrl.calls[-1], ("enabled", "kim", False, ""))
        kim["enabled"] = False
        self.users(self.ctrl.systemUsers[0], kim)
        self.assertIs(self.prop("manageOpen"), False)

    def test_delete_and_remove_home(self):
        self.click_row("kim")
        self.click("Remove")
        self.assertEqual(self.prop("manageAction"), "delete")

        toggle = self.item("delRemoveHome")
        self.assertIsNotNone(toggle)
        toggle.setProperty("checked", True)
        self.app.processEvents()
        self.click("Remove")

        self.assertEqual(self.ctrl.calls[-1], ("delete", "kim", True))
        self.users(account("admin", current=True, primary=True, admin=True))
        self.assertIs(self.prop("manageOpen"), False)
        self.assertEqual(self.prop("selectedUsername"), "",
                         "the detail panel outlived its account")

    def test_password_form_opens_fields_and_closes_only_on_signal(self):
        self.click_row("kim")
        self.click_item("detailPassword")
        self.assertEqual(self.prop("manageAction"), "password")
        self.assertIsNotNone(self.item("pwNewInput"))
        self.assertIsNotNone(self.item("pwMustChange"))

        self.item("pwNewInput").setProperty("text", "new-secret")
        self.item("pwMustChange").setProperty("checked", True)
        self.click("Save password")

        self.assertEqual(self.ctrl.calls[-1],
                         ("passwd", "kim", "new-secret", "", True))
        self.assertIs(self.prop("manageOpen"), True,
                      "a refusal has to leave the form open for another try")

        self.ctrl.passwordChanged.emit("sam")
        self.assertIs(self.prop("manageOpen"), True)

        self.ctrl.passwordChanged.emit("kim")
        self.assertIs(self.prop("manageOpen"), False)
        self.assertEqual(self.prop("passwdTarget"), "")

    # -- the add panel ---------------------------------------------------

    def test_add_panel_segments_one_and_many(self):
        self.click("Add user")
        self.assertIs(self.prop("showAddForm"), True)
        self.assertEqual(self.prop("addMode"), "single")
        self.assertIsNotNone(self.item("addFullName"))
        self.assertIsNotNone(self.item("addUsername"))
        self.assertIsNotNone(self.item("addPassword"))
        self.assertIsNotNone(self.item("addIsAdmin"))
        self.assertIsNone(self.item("manyText"))

        self.click("Many accounts")
        self.assertEqual(self.prop("addMode"), "many")
        self.assertIsNotNone(self.item("manyText"))
        self.assertIsNone(self.item("addUsername"))

        self.click("One account")
        self.assertEqual(self.prop("addMode"), "single")
        self.assertIsNotNone(self.item("addUsername"))

    def test_single_create_passes_every_value(self):
        self.click("Add user")
        self.item("addFullName").setProperty("text", "Alex Rivera")
        self.item("addUsername").setProperty("text", "alex")
        self.item("addPassword").setProperty("text", "secret")
        self.item("addIsAdmin").setProperty("checked", True)
        self.item("addAdminPw").setProperty("text", "root-secret")
        self.set_prop("newAvatarColor", "green")
        self.app.processEvents()

        self.click("Create")

        self.assertEqual(self.ctrl.calls[-1],
                         ("create", "Alex Rivera", "alex", "secret", True,
                          "green", "root-secret"))
        self.assertEqual(self.item("addAdminPw").property("text"), "")

    def test_many_preview_blocks_create_while_a_row_is_invalid(self):
        self.click("Add user")
        self.click("Many accounts")
        editor = self.item("manyText")
        editor.setProperty("text", "Ben Doe, ben, admin\nCara Reed, cara, standard\n")
        self.app.processEvents()

        self.assertEqual(self.prop("previewRows")[0]["username"], "ben")
        self.assertTrue(self.texts("Ben Doe"))
        self.assertIs(self.buttons("Create accounts")[0].property("enabled"), True)

        self.set_prop("previewRows", [{
            "fullName": "Cara Reed",
            "username": "cara",
            "isAdmin": False,
            "error": "the username is already taken",
        }])
        self.app.processEvents()
        self.assertEqual(self.prop("previewErrorCount"), 1)
        self.assertIs(self.buttons("Create accounts")[0].property("enabled"), False,
                      "Create stayed active while a preview row had an error")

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

    def test_generated_passwords_are_shown_and_can_be_hidden(self):
        self.ctrl.complete([row("anna", "pw-anna", True, "Created")])
        self.assertTrue(self.texts("New accounts"))

        passwords = [item for item in self.widgets("QQuickTextEdit")
                     if item.property("text") == "pw-anna"]
        self.assertEqual(len(passwords), 1,
                         "the generated password is not selectable on screen")

        self.click("Copy CSV")
        self.assertIn(("copy",), self.ctrl.calls)
        self.click("Save CSV")
        self.assertIn(("save",), self.ctrl.calls)

        self.click("Hide")
        self.assertIs(self.prop("resultsHidden"), True)
        self.assertFalse(self.texts("New accounts"))

    # -- search ----------------------------------------------------------

    def test_search_field_appears_only_for_a_long_list(self):
        self.assertFalse(self.widgets("FinnSearchField"))

        self.users(*([account("admin", current=True, primary=True, admin=True)]
                     + [account("user%d" % i) for i in range(4)]))
        self.assertFalse(self.widgets("FinnSearchField"),
                         "five accounts in total do not need a search row")

        self.users(*([account("admin", current=True, primary=True, admin=True)]
                     + [account("user%d" % i) for i in range(5)]))
        self.assertEqual(self.prop("otherAccountCount"), 5)
        self.assertTrue(self.widgets("FinnSearchField"))

        self.set_prop("accountFilter", "user1")
        self.app.processEvents()
        self.assertEqual(len(self.rows()), 1)
        self.assertIsNotNone(self.row("user1"))

        self.set_prop("accountFilter", "nobody")
        self.app.processEvents()
        self.assertEqual(self.rows(), [])
        self.assertTrue(self.texts("No accounts match."))

        # A filter must not outlive the search field that shows it.
        self.users(account("admin", current=True, primary=True, admin=True),
                   account("kim"))
        self.assertFalse(self.widgets("FinnSearchField"))
        self.assertEqual(self.prop("accountFilter"), "")

    # -- the status banner -----------------------------------------------

    def test_unlock_reveal_resets_when_the_status_arrives(self):
        from PyQt6.QtCore import Qt

        self.ctrl._known = False
        self.ctrl.usersChanged.emit()
        self.app.processEvents()

        locks = [icon for icon in self.widgets("FinnIcon")
                 if icon.property("name") == "lock"]
        self.assertEqual(len(locks), 1, "the status banner has no lock icon")

        self.click("Unlock")
        self.assertIs(self.prop("unlockOpen"), True)
        self.assertTrue(self.buttons("Cancel"))
        self.assertIsNotNone(self.item("unlockPassword"))

        # Escape closes this reveal and drops the typed password too.
        password_input = [item for item in self.visuals()
                          if item.objectName() == "unlockPassword"][0]
        password_input.setProperty("text", "typed-then-dropped")
        self.press(Qt.Key.Key_Escape)
        self.assertIs(self.prop("unlockOpen"), False)
        self.assertEqual(password_input.property("text"), "")

        self.click("Unlock")
        self.item("unlockPassword").setProperty("text", "root-secret")
        self.click("Unlock")
        self.assertEqual(self.ctrl.calls[-1], ("unlock", "root-secret"))
        self.assertEqual(self.item("unlockPassword").property("text"), "")

        self.ctrl._known = True
        self.ctrl.usersChanged.emit()
        self.app.processEvents()
        self.assertIs(self.prop("unlockOpen"), False,
                      "a half-open unlock form outlived the banner")

    def test_status_banner_is_admin_only(self):
        self.ctrl._known = False
        self.ctrl.usersChanged.emit()
        self.app.processEvents()
        self.assertTrue(self.buttons("Unlock"))

        self.users(account("admin", current=True, primary=True),
                   account("kim"))
        self.assertFalse(self.buttons("Unlock"),
                         "a non-administrator was offered the unlock form")

    # -- manage: logout --------------------------------------------------

    def test_signed_in_actions_clear_an_unrelated_selection(self):
        self.click_row("kim")
        self.assertIs(self.prop("detailOpen"), True)

        self.click_item("signedInPassword")
        self.assertIs(self.prop("detailOpen"), False,
                      "the detail panel outlived the signed-in card's action")
        self.assertEqual(self.prop("manageAction"), "password")
        self.assertTrue(self.texts("Change password for Admin"))

        self.click("Cancel")
        self.click_row("kim")
        self.click_item("signedInLogout")
        self.assertIs(self.prop("detailOpen"), False)
        self.assertIs(self.prop("logoutOpen"), True)

    def test_logout_confirms_once_and_calls_the_controller(self):
        self.click("Log out…")
        self.assertIs(self.prop("logoutOpen"), True)
        self.assertIs(self.prop("manageOpen"), True)
        self.assertEqual(self.prop("manageAction"), "logout")
        self.assertTrue(self.texts("Log out of Admin?"))
        self.assertTrue(self.texts("Every running app will close."))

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

    # -- keyboard --------------------------------------------------------

    def test_rows_open_with_keyboard_and_escape_closes_panels(self):
        from PyQt6.QtCore import Qt

        # Tab leaves the signed-in card's quiet actions and lands on the row.
        self.buttons("Log out…")[0].forceActiveFocus()
        self.app.processEvents()
        self.press(Qt.Key.Key_Tab)
        target = self.window.activeFocusItem()
        self.assertIsNotNone(target, "Tab left the page without reaching a row")
        self.assertEqual(target.objectName(), "accountRow")
        self.assertTrue(target.hasActiveFocus())

        rings = [ring for ring in self.visuals()
                 if ring.objectName() == "rowFocusRing" and ring.property("shown")]
        self.assertEqual(len(rings), 1, "a keyboard-focused row has no focus ring")

        self.press(Qt.Key.Key_Return)
        self.assertIs(self.prop("detailOpen"), True)
        self.assertEqual(self.prop("selectedUsername"), "kim")

        self.press(Qt.Key.Key_Escape)
        self.assertIs(self.prop("detailOpen"), False,
                      "Escape did not close the detail panel")

        self.click("Add user")
        self.assertIs(self.prop("showAddForm"), True)
        self.press(Qt.Key.Key_Escape)
        self.assertIs(self.prop("showAddForm"), False,
                      "Escape did not close the add panel")

        self.click_row("kim")
        self.click("Disable")
        self.assertIs(self.prop("manageOpen"), True)
        self.press(Qt.Key.Key_Escape)
        self.assertIs(self.prop("manageOpen"), False,
                      "Escape did not close the manage panel")
        self.assertIs(self.prop("detailOpen"), True,
                      "Escape closed the detail together with the form")

    # -- layout ----------------------------------------------------------

    def test_narrow_page_does_not_overflow(self):
        from PyQt6.QtCore import QPointF

        for page_width in (550, 360):
            self.set_prop("showAddForm", False)
            self.set_prop("addMode", "single")
            self.set_prop("selectedUsername", "")
            self.evaluate("closeManagePanel()")
            self.users(account("admin", current=True, primary=True, admin=True),
                       account("kim", color="red"))
            self.window.resize(page_width, 500)
            self.app.processEvents()
            self.assertEqual(self.prop("width"), page_width)

            for state in ("base", "add", "many", "detail", "manage", "search", "results"):
                if state == "add":
                    self.set_prop("showAddForm", True)
                elif state == "many":
                    self.set_prop("addMode", "many")
                elif state == "detail":
                    self.set_prop("showAddForm", False)
                    self.set_prop("selectedUsername", "kim")
                elif state == "manage":
                    self.evaluate("openEnabledForm(arg)", self.row("kim").property("account"))
                elif state == "search":
                    self.evaluate("closeManagePanel()")
                    self.users(*([account("admin", current=True, primary=True, admin=True)]
                                 + [account("user%d" % i) for i in range(6)]))
                elif state == "results":
                    self.ctrl.complete([row("averylongusername",
                                            "averylonggeneratedpassword123",
                                            True, "Created")])
                self.app.processEvents()

                offenders = []
                for item in self.visuals():
                    if item.property("visible") is False:
                        continue
                    if item.objectName() == "rowFocusRing":
                        continue
                    corner = item.mapToItem(self.page, QPointF(0, 0))
                    if corner.x() < -0.5 or corner.x() + item.width() > page_width + 0.5:
                        offenders.append((item.metaObject().className(),
                                          item.property("text"), corner.x(), item.width()))
                self.assertEqual(offenders, [],
                                 "%d px %s state overflows: %s"
                                 % (page_width, state, offenders))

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

        self.users(account("admin", current=True, primary=True, admin=True),
                   account("sam", admin=True))
        self.assertEqual(self.prop("enabledAdminCount"), 2)
        self.assertIs(self.guard("canChangeAccount", self.ctrl.systemUsers[1]), True)

    def test_custom_sudo_and_unknown_status_disable_changes(self):
        self.users(account("admin", current=True, primary=True, admin=True),
                   account("legacy", custom=True))
        self.assertTrue(self.texts("Admin (custom rule)"))
        self.assertIs(self.guard("canChangeAccount", self.ctrl.systemUsers[1]), False)

        self.users(account("admin", current=True, primary=True, admin=True),
                   account("kim"))
        self.ctrl._known = False
        self.ctrl.usersChanged.emit()
        self.app.processEvents()
        self.assertIs(self.guard("canChangeAccount", self.ctrl.systemUsers[1]), False)

    def test_busy_disables_actions_without_hiding_the_panel(self):
        self.click_row("kim")
        self.click_item("detailPassword")
        self.ctrl._busy = True
        self.ctrl.usersChanged.emit()
        self.app.processEvents()

        self.assertIs(self.prop("manageOpen"), True,
                      "a busy helper closed the form")
        self.assertIs(self.buttons("Save password")[0].property("enabled"), False)
        self.assertIs(self.buttons("Add user")[0].property("enabled"), False)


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
    """The shipped FinnContextMenu, driven by key events.

    The Users page no longer opens a context menu, but other surfaces still
    use this control, so its keyboard contract stays covered here while the
    Users page's own keyboard access is tested above.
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
