"""The general Settings surfaces, checked at the source level.

This pass unifies the non-users Settings pages on one vocabulary:
SettingsPageHeader, SettingsSection and SettingsRow. The Users page lives in
its own AccountsPage.qml with its own layout, so these checks also protect
that split: the general vocabulary must not leak into the users page, and
the users page must not reach back into the general pages.
"""

import json
import pathlib
import re
import unittest

ROOT = pathlib.Path(__file__).resolve().parents[1]
APP = ROOT / "apps/settings/ui/SettingsApp.qml"
ACCOUNTS = ROOT / "apps/settings/ui/AccountsPage.qml"
HEADER = ROOT / "apps/settings/ui/SettingsPageHeader.qml"
SECTION = ROOT / "apps/settings/ui/SettingsSection.qml"
ROW = ROOT / "apps/settings/ui/SettingsRow.qml"
NETWORK_DETAILS = ROOT / "apps/settings/ui/NetworkDetailsPage.qml"
FIELD = ROOT / "apps/settings/ui/SettingsTextField.qml"
CMAKE = ROOT / "apps/settings/CMakeLists.txt"
TRANSLATIONS = ROOT / "src/ui/i18n/tr.json"

# Page ids in the order they appear in SettingsApp.qml. About is an Item with
# a nested Column, so it is split on its own id and the next page. The Users
# page is not inline here any more: it is the AccountsPage component.
PAGE_IDS = [
    "aboutCol",
    "soundCol",
    "mouseCol",
    "powerCol",
    "appearanceCol",
    "displaysCol",
    "wifiCol",
    "networkCol",
    "btCol",
    "generalCol",
    "languageCol",
    "compatCol",
]

GENERAL_PAGES = PAGE_IDS


def read(path):
    return path.read_text(encoding="utf-8")


def component_blocks(source, name):
    """Yield the text of every `name { ... }` block with balanced braces."""
    blocks = []
    for match in re.finditer(r"\b%s\s*\{" % re.escape(name), source):
        depth = 0
        start = match.end() - 1
        for index in range(start, len(source)):
            if source[index] == "{":
                depth += 1
            elif source[index] == "}":
                depth -= 1
                if depth == 0:
                    blocks.append(source[start:index + 1])
                    break
    return blocks


def page_text(source, page_id):
    start = source.index("id: %s" % page_id)
    later = [source.index("id: %s" % other, start + 1)
             for other in PAGE_IDS if other != page_id
             and source.find("id: %s" % other, start + 1) != -1]
    end = min(later) if later else len(source)
    return source[start:end]


class SharedComponentsTest(unittest.TestCase):
    def test_components_ship_in_the_settings_module(self):
        cmake = read(CMAKE)
        for name in ("SettingsPageHeader", "SettingsSection", "SettingsRow"):
            self.assertIn("ui/%s.qml" % name, cmake)
            self.assertIn("QT_RESOURCE_ALIAS %s.qml" % name, cmake)

    def test_header_is_one_line_of_title_and_description(self):
        source = read(HEADER)
        self.assertIn("implicitHeight: 48", source)
        self.assertIn("height: implicitHeight", source)
        self.assertIn("font.pixelSize: 16", source)
        self.assertIn("font.pixelSize: 11", source)
        self.assertIn('default property alias actions: actionRow.data', source)

    def test_section_is_one_card_of_eight_px_surfaces(self):
        source = read(SECTION)
        self.assertIn("default property alias content: body.data", source)
        self.assertIn("radius: FinnTheme.radiusMd", source)
        self.assertIn("color: FinnTheme.tile", source)
        self.assertIn("borderColor: FinnTheme.hair", source)
        self.assertIn("borderWidth: 1", source)
        self.assertIn("spacing: 8", source)
        # The card's height comes from its body, never a fixed height.
        self.assertIn("height: body.implicitHeight", source)
        self.assertNotRegex(source, r"(?m)^\s*height:\s*\d+\s*$")

    def test_row_has_the_one_row_typography_and_height(self):
        source = read(ROW)
        self.assertIn("font.pixelSize: 14", source)
        self.assertIn("font.pixelSize: 12", source)
        self.assertIn("implicitHeight: subtitle.length > 0 ? 52 : (dense ? 44 : 48)",
                      " ".join(source.split()))
        self.assertIn("height: implicitHeight", source)
        self.assertIn("height: 1", source)
        self.assertIn("color: FinnTheme.hair", source)
        self.assertIn("default property alias trailingData: trailingRow.data", source)


class PagesTest(unittest.TestCase):
    def test_every_general_page_has_a_settings_page_header(self):
        source = read(APP)
        headers = component_blocks(source, "SettingsPageHeader")
        self.assertEqual(len(headers), len(GENERAL_PAGES),
                         "SettingsApp draws %d page headers" % len(headers))
        for page_id in GENERAL_PAGES:
            self.assertIn("SettingsPageHeader {", page_text(source, page_id),
                          "the %s page has no page header" % page_id)

    def test_window_chrome_does_not_repeat_the_page_header(self):
        source = read(APP)
        # The content header names the page; the chrome stays the app name.
        self.assertIn('pageTitle: ""', source)
        self.assertNotIn("function titleForPage", source)

    def test_every_page_header_is_translated(self):
        for block in component_blocks(read(APP), "SettingsPageHeader"):
            self.assertIn('title: qsTranslate("FinnOS",', block,
                          "SettingsApp has an untranslated page title")
            self.assertIn('description: qsTranslate("FinnOS",', block,
                          "SettingsApp has an untranslated page description")

    def test_pages_use_the_shared_sections_and_rows(self):
        source = read(APP)
        self.assertGreaterEqual(source.count("SettingsSection {"), 20)
        self.assertGreaterEqual(source.count("SettingsRow {"), 30)
        for page_id in GENERAL_PAGES:
            if page_id == "aboutCol":
                # About is the bento overview; its cards are the section.
                continue
            block = page_text(source, page_id)
            self.assertIn("SettingsSection {", block,
                          "the %s page has no section" % page_id)
        for page_id in ("soundCol", "mouseCol", "appearanceCol", "wifiCol",
                        "networkCol", "btCol", "generalCol", "languageCol",
                        "compatCol"):
            block = page_text(source, page_id)
            self.assertIn("SettingsRow {", block,
                          "the %s page has no settings row" % page_id)

    def test_old_dense_row_vocabulary_is_gone_from_general_pages(self):
        # The general pages are whatever remains inline in SettingsApp.qml;
        # the Users page left for AccountsPage.qml, so it no longer needs
        # stripping out before the old dense vocabulary is checked.
        general = read(APP)
        self.assertNotIn("borderWidth: 0.5", general)
        self.assertNotIn("radius: 6", general)
        self.assertNotIn("font.pixelSize: 13", general)
        self.assertNotIn("FinnDivider", general)
        self.assertGreaterEqual(general.count("x: win.pageInset"), 10)
        self.assertNotIn("radius: 10", general)

    def test_shared_components_use_only_qtquick_and_finnui(self):
        for path in (HEADER, SECTION, ROW, APP, APP.parent / "AppleWifiPage.qml",
                     NETWORK_DETAILS, FIELD):
            imports = re.findall(r"^import\s+([\w.]+)", read(path), re.MULTILINE)
            self.assertNotIn("QtQuick.Controls", imports, path.name)
            self.assertTrue(set(imports) <= {"QtQuick", "FinnUI"}, path.name)

    def test_pages_do_not_overflow_the_content_column(self):
        # An 800 px window gets the 204 px sidebar, 12 px chrome margins and
        # the page's own 16 px insets.
        content_width = 800 - 204 - 2 * 12 - 2 * 16
        self.assertEqual(content_width, 540)
        source = read(APP)
        # The two-column bento pages switch to one column under 480 px.
        self.assertIn("pageStack.width < 480", source)
        # Fixed-width trailing controls stay inside the 518 px row.
        for match in re.finditer(r"implicitWidth:\s*(\d+)", source):
            self.assertLessEqual(int(match.group(1)), 148)


class UsersSplitTest(unittest.TestCase):
    def test_users_page_is_extracted_as_its_own_component(self):
        # The Users page was pulled out of SettingsApp.qml into AccountsPage;
        # SettingsApp hosts it and gates it on the users nav id.
        source = read(APP)
        self.assertIn("AccountsPage {", source)
        self.assertIn('id: accountsPage', source)
        self.assertIn('win.activeNavId === "users"', source)
        self.assertNotIn("id: usersCol", source)
        users = read(ACCOUNTS)
        self.assertIn("id: accountsPage", users)
        # Every mutation goes through the controller's account verbs, which
        # in turn call the shared policy and the finn-accounts helper.
        self.assertIn("SettingsCtrl.createAccount(", users)
        self.assertIn("SettingsCtrl.changeAccountPassword(", users)
        self.assertIn("SettingsCtrl.deleteAccount(", users)
        # The split page keeps its own layout: it does not adopt the general
        # pages' shared header/section/row vocabulary.
        for shared in ("SettingsPageHeader {", "SettingsSection {",
                       "SettingsRow {"):
            self.assertNotIn(shared, users)

    def test_user_management_sources_ship_in_the_settings_target(self):
        cmake = read(CMAKE)
        self.assertIn("ui/AccountsPage.qml", cmake)
        self.assertIn("system/accounts.cpp", cmake)


class TranslationTest(unittest.TestCase):
    def test_every_settings_string_has_a_catalog_entry(self):
        catalog = json.loads(read(TRANSLATIONS))
        pattern = re.compile(r'qsTranslate\("FinnOS",\s*"((?:[^"\\]|\\.)*)"')
        for path in (APP, ACCOUNTS, ROOT / "apps/settings/ui/AppleWifiPage.qml",
                     ROOT / "apps/settings/ui/UpdatePage.qml",
                     NETWORK_DETAILS, FIELD, HEADER, SECTION, ROW):
            for key in pattern.findall(read(path)):
                self.assertIn(key, catalog, "%s: %r has no Turkish entry" % (path.name, key))

    def test_catalog_is_valid_and_sorted(self):
        raw = read(TRANSLATIONS)
        catalog = json.loads(raw)
        self.assertEqual(list(catalog), sorted(catalog))
        self.assertTrue(raw.endswith("\n"))


if __name__ == "__main__":
    unittest.main()
