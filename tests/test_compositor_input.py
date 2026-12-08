"""Check how the compositor takes ownership of path-based input devices."""
import pathlib
import unittest


class TouchpadOwnershipTest(unittest.TestCase):
    def test_scanning_an_active_context_never_resumes_it(self):
        server = (pathlib.Path(__file__).resolve().parents[1] / "src/comp/server.cpp").read_text()
        scan = server.split("void CompositorServer::scanTouchpadDevices()", 1)[1]
        scan = scan.split("void CompositorServer::stopLibinputGestures()", 1)[0]
        self.assertIn("libinput_path_add_device(", scan)
        self.assertNotIn("libinput_resume(", scan)


if __name__ == "__main__":
    unittest.main()
