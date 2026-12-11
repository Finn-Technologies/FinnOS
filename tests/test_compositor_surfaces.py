"""Client surfaces in the compositor, checked without a display."""

import pathlib
import re
import unittest

SERVER = pathlib.Path(__file__).resolve().parent.parent / "src" / "comp" / "server.cpp"


class SurfaceResourceTest(unittest.TestCase):
    def test_focus_code_never_asks_a_surface_for_its_resource(self):
        # A focus change can name a surface whose client has gone and whose
        # object is already freed. Asking it anything ends the compositor, so
        # liveness is recorded from libwayland and looked up by pointer.
        source = SERVER.read_text()
        self.assertIn("surfaceCreated", source)
        self.assertIn("wl_resource_add_destroy_listener", source)
        self.assertIn("wl_client_add_destroy_listener", source)
        # Only the registration reads it, when the surface is brand new.
        reads = re.findall(r"[\w()>.-]+->resource\(\)", source)
        self.assertEqual(reads, ["surface->resource()"])

    def test_disconnect_defers_focus_until_after_the_client_is_gone(self):
        source = SERVER.read_text()
        detach = source.split("void CompositorServer::detachToplevel(", 1)[1].split("\n}", 1)[0]
        self.assertIn("toplevel_map_.remove(wid)", detach)
        self.assertIn("QTimer::singleShot(0, this, &CompositorServer::removeDetachedWindows)", detach)
        self.assertNotIn("syncKeyboardFocus()", detach)
        self.assertNotIn("sendToplevelConfigure(", detach)
        scene = (SERVER.parent / "qml" / "WaylandCompositorScene.qml").read_text()
        self.assertNotIn("surfaceObject.surface", scene)
        self.assertNotIn("onSurfaceDestroyed: FinnComp.closeWindow", scene)


if __name__ == "__main__":
    unittest.main()
