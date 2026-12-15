"""Exercise the real Gio client against a private fprintd double on Linux."""

import os
import pathlib
import runpy
import shutil
import subprocess
import sys
import tempfile
import unittest

try:
    from gi.repository import Gio, GLib
except ImportError:
    Gio = None

HELPER = pathlib.Path(__file__).resolve().parents[1] / "tools/finn-touch-id"
XML = """<node>
<interface name="net.reactivated.Fprint.Manager">
 <method name="GetDevices"><arg type="ao" direction="out"/></method>
</interface>
<interface name="net.reactivated.Fprint.Device">
 <property name="name" type="s" access="read"/>
 <method name="ListEnrolledFingers"><arg type="s"/><arg type="as" direction="out"/></method>
 <method name="Claim"><arg type="s"/></method>
 <method name="VerifyStart"><arg type="s"/></method>
 <method name="VerifyStop"/>
 <method name="Release"/>
 <signal name="VerifyStatus"><arg type="s"/><arg type="b"/></signal>
</interface>
</node>"""


def serve(case, *, helper=HELPER, on_call=None, delay_ms=20):
    cfg = runpy.run_path(str(helper))
    bus = Gio.bus_get_sync(Gio.BusType.SESSION)
    path = "/net/reactivated/Fprint/Device/0"
    loop = GLib.MainLoop()

    def call(conn, sender, obj, iface, method, args, invocation):
        print(method, flush=True)
        response = on_call(sender, method) if on_call else None
        if method in ("ListEnrolledFingers", "Claim") and args.unpack() != ("",):
            invocation.return_dbus_error("org.test.BadUser", "unexpected account")
            return
        if method == "GetDevices":
            invocation.return_value(GLib.Variant("(ao)", ([path],)))
        elif method == "ListEnrolledFingers":
            invocation.return_value(GLib.Variant("(as)", ([] if case == "empty" else ["left-thumb"],)))
        elif method == "Claim" and case == "busy":
            invocation.return_dbus_error("net.reactivated.Fprint.Error.AlreadyInUse", "busy")
        elif method == "VerifyStop" and case == "stop-failed":
            invocation.return_dbus_error("org.test.StopFailed", "stop failed")
        else:
            invocation.return_value(None)
            if method == "VerifyStart":
                def report():
                    if case == "timeout":
                        return
                    match = GLib.Variant("(sb)", ("verify-match", True))
                    if case == "wrong-path":
                        conn.emit_signal(sender, obj + "1", iface, "VerifyStatus", match)
                    if case == "wrong-owner":
                        flags = (Gio.DBusConnectionFlags.AUTHENTICATION_CLIENT |
                                 Gio.DBusConnectionFlags.MESSAGE_BUS_CONNECTION)
                        other = Gio.DBusConnection.new_for_address_sync(
                            os.environ["DBUS_SESSION_BUS_ADDRESS"], flags, None, None)
                        other.emit_signal(sender, obj, iface, "VerifyStatus", match)
                        other.flush_sync(None)
                        other.close_sync(None)
                    final = response or ("verify-match" if case == "stop-failed" else case)
                    for result, done in [("verify-match", False), (final, True)]:
                        conn.emit_signal(sender, obj, iface, "VerifyStatus",
                                         GLib.Variant("(sb)", (result, done)))
                GLib.timeout_add(delay_ms, report)

    def prop(*args):
        return GLib.Variant("s", "USB" if case == "other" else "Apple secure enclave fingerprint sensor")

    manager, device = Gio.DBusNodeInfo.new_for_xml(XML).interfaces
    bus.register_object(cfg["ROOT"], manager, call, None, None)
    bus.register_object(path, device, call, prop, None)
    Gio.bus_own_name_on_connection(bus, cfg["SERVICE"], Gio.BusNameOwnerFlags.NONE,
                                    lambda *_: print("ready", flush=True), None)
    loop.run()


def exercise():
    cfg = runpy.run_path(str(HELPER))
    bus = Gio.bus_get_sync(Gio.BusType.SESSION)
    for case in ("other", "empty", "probe", "busy", "verify-match", "verify-no-match",
                 "verify-lockout", "verify-disconnected", "unknown", "wrong-path", "wrong-owner",
                 "stop-failed", "timeout"):
        with subprocess.Popen([sys.executable, __file__, "serve", case],
                              stdout=subprocess.PIPE, text=True) as process:
            try:
                assert process.stdout.readline().strip() == "ready"
                try:
                    ok = cfg["check"](bus, probe=case == "probe")
                except GLib.Error:
                    if case not in ("busy", "stop-failed"):
                        raise
                    ok = False
                assert ok == (case in ("probe", "verify-match")), case
            finally:
                process.terminate()
                calls = process.communicate()[0].splitlines()
            if case in ("other", "empty", "probe", "busy"):
                assert "VerifyStart" not in calls, calls
            else:
                assert calls[-4:] == ["Claim", "VerifyStart", "VerifyStop", "Release"], calls


class ReaderReadinessTests(unittest.TestCase):
    def test_driver_status_without_any_sensor_access(self):
        readiness = runpy.run_path(str(HELPER.with_name("finn-touch-id-ready")))["readiness"]
        with tempfile.TemporaryDirectory() as tmp:
            root = pathlib.Path(tmp)
            diag = root / "1.sep/diag"
            diag.mkdir(parents=True)
            self.assertEqual(readiness(root), "waiting")
            for attach, touch, restore, matching, expected in (
                    ("retrying", "ready", "restored", "usable", "waiting"),
                    ("attached", "starting", "restored", "usable", "waiting"),
                    ("attached", "ready", "restored", "blocked", "unavailable"),
                    ("attached", "ready", "refused", "usable", "unavailable"),
                    ("attached", "ready", "unproven", "usable", "unavailable"),
                    ("attached", "failed", "empty", "usable", "unavailable"),
                    ("attached", "ready", "unexpected", "usable", "waiting"),
                    ("attached", "ready", "empty", "unverified", "attached"),
                    ("attached", "ready", "restored", "usable", "attached")):
                for key, value in (("touchid", touch), ("sensor_attach", attach),
                                   ("restore", restore), ("matching", matching)):
                    (diag / key).write_text(value + "\n")
                with self.subTest(attach=attach, touch=touch, restore=restore, matching=matching):
                    self.assertEqual(readiness(root), expected)
            other = root / "2.sep/diag"
            other.mkdir(parents=True)
            (other / "touchid").write_text("ready\n")
            self.assertEqual(readiness(root), "waiting")


@unittest.skipUnless(Gio and shutil.which("dbus-run-session"), "requires Gio and a private D-Bus")
class TouchIdTests(unittest.TestCase):
    def test_private_bus(self):
        subprocess.run(["dbus-run-session", "--", sys.executable, __file__, "exercise"],
                       check=True, timeout=30)


if __name__ == "__main__":
    if sys.argv[1:2] == ["serve"]:
        serve(sys.argv[2])
    elif sys.argv[1:] == ["exercise"]:
        exercise()
    else:
        unittest.main()
