"""The greeter's sentences live in the catalogue, not in the source.

finn-greeter shows two things: what the login service answered, and what the
user has to do next. Both are sentences. A sentence compiled straight into the
QML or into the controller is a sentence no Turkish user ever sees, and the
catalogue is the only place this tree keeps runtime text, so every source
string the greeter passes to `qsTranslate`/`translate` must have a key.

The controller translates the sentences it puts on `error`, so it is scanned
too: a key only the controller uses still belongs in the catalogue.
"""

import json
import pathlib
import re
import unittest

ROOT = pathlib.Path(__file__).resolve().parent.parent

CATALOG = ROOT / "src/ui/i18n/tr.json"
QML = "apps/greeter/ui/Greeter.qml"
CONTROLLER = "apps/greeter/greeter_controller.cpp"

# Every sentence the login stage hands to the greeter: the ones the QML shows
# and the ones the controller puts on `error`. Presence is the requirement;
# some of these keys already existed and were reused rather than duplicated.
GREETER_KEYS = [
    # QML
    "Password",
    "Sign in",
    "Cancel",
    "Restart",
    "Shut Down",
    "Suspend",
    "Retry",
    "New password",
    "Confirm new password",
    "Change password and sign in",
    "Passwords do not match",
    "Waiting for the login service…",
    "Your password has expired. Choose a new password.",
    "Starting your session…",
    "Signing in as %1",
    "Too many attempts. Try again in %1 s",
    "No accounts can sign in on this machine.",
    # Controller
    "Incorrect password",
    "The new password must be at least 8 characters.",
    "A session is already running on this machine.",
    "The login service is not running.",
    "The login service could not complete that request.",
    "The login service answered unexpectedly.",
    "The login service refused this request.",
    "Account status is unavailable. An administrator must check /etc/shadow.",
    "This machine is already setting a new password for that account.",
    "Your session could not start. Try again.",
]

KEY_LINE = re.compile(r'^  "((?:[^"\\]|\\.)*)":', re.MULTILINE)


def read(path):
    return path.read_text(encoding="utf-8")


class GreeterStringsTest(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.raw = read(CATALOG)
        cls.catalog = json.loads(cls.raw)

    def test_every_greeter_string_has_a_catalog_entry(self):
        # The whitespace after `translate(` is deliberate: the controller wraps
        # long sentences onto a second line, and a pattern that only matched
        # `translate("FinnOS"` on one line would silently skip those keys.
        sources = {
            QML: r'qsTranslate\(\s*"FinnOS",\s*"((?:[^"\\]|\\.)*)"\)',
            CONTROLLER: r'translate\(\s*"FinnOS",\s*"((?:[^"\\]|\\.)*)"\)',
        }
        for rel, pattern in sources.items():
            path = ROOT / rel
            if not path.exists():
                # The controller belongs to the backend change; scanning it
                # here means its sentences are held to the catalogue as soon as
                # it lands, without the two changes editing one test file.
                self.assertEqual(rel, CONTROLLER, f"{rel} is missing")
                continue
            found = {s.replace('\\"', '"') for s in re.findall(pattern, read(path))}
            self.assertTrue(found, f"no translatable strings found in {rel}")
            missing = sorted(s for s in found if s not in self.catalog)
            self.assertEqual(missing, [], f"untranslated strings in {rel}")

    def test_the_greeter_keys_are_in_the_catalog(self):
        missing = [k for k in GREETER_KEYS if k not in self.catalog]
        self.assertEqual(missing, [], "greeter keys missing from the catalogue")

    def test_the_greeter_keys_carry_a_turkish_value(self):
        # One key, one value, and not the English source copied over: an English
        # value under a Turkish key claims a translation the catalogue does not
        # have.
        untranslated = [k for k in GREETER_KEYS
                        if not isinstance(self.catalog.get(k), str)
                        or not self.catalog[k].strip()
                        or self.catalog[k] == k]
        self.assertEqual(untranslated, [], "English or empty value under a Turkish key")

    def test_the_catalog_has_no_duplicate_key(self):
        # json.loads keeps the last of two identical keys, so the raw text is
        # the only place a duplicate is still visible.
        keys = KEY_LINE.findall(self.raw)
        self.assertEqual(len(keys), len(self.catalog))
        duplicates = sorted({k for k in keys if keys.count(k) > 1})
        self.assertEqual(duplicates, [], "duplicate catalogue keys")

    def test_the_greeter_is_a_client_of_the_controller(self):
        qml = read(ROOT / QML)
        for call in ("GreeterCtrl.connectService()", "GreeterCtrl.selectUser(",
                     "GreeterCtrl.submitPassword(", "GreeterCtrl.submitNewPassword(",
                     "GreeterCtrl.power(", "GreeterCtrl.clearError()"):
            self.assertIn(call, qml)
        # The context is FinnOS, not the file name: a qsTr here would be looked
        # up under the QML file's own context and never find its key.
        self.assertNotIn("qsTr(", qml)

    def test_the_greeter_sends_only_the_power_verbs_the_service_accepts(self):
        # Task 5's power() accepts exactly these three; a fourth verb would be
        # dropped silently by the controller, so the screen must not invent one.
        qml = read(ROOT / QML)
        verbs = set(re.findall(r'GreeterCtrl\.power\("((?:[^"\\]|\\.)*)"\)', qml))
        self.assertEqual(verbs, {"reboot", "poweroff", "suspend"})

    def test_the_key_list_names_only_strings_the_sources_use(self):
        # GREETER_KEYS is the contract: a key nothing says is a sentence this
        # change is pretending to translate, and a key the source says without
        # being listed escapes review.
        source = read(ROOT / QML)
        if (ROOT / CONTROLLER).exists():
            source += read(ROOT / CONTROLLER)
        unused = [k for k in GREETER_KEYS if f'"{k}"' not in source]
        self.assertEqual(unused, [], "listed greeter keys no source uses")


if __name__ == "__main__":
    unittest.main()
