# SPDX-License-Identifier: GPL-3.0-only

from contextlib import contextmanager
import socket
from pathlib import Path
import tempfile
import unittest

from opengp150_ext_host import Bridge, Control, FramedSocket, ModHost, NAM_URI, pack7, scan_models


@contextmanager
def endpoints():
    commands, server = socket.socketpair()
    feedback, plugin = socket.socketpair()
    with commands, server, feedback, plugin:
        yield commands, server, feedback, plugin


class Backend:
    def __init__(self):
        self.active = None
        self.gain = 50
        self.load_pct = 37

    def dsp_load(self):
        return self.load_pct

    def load(self, path):
        self.active = path
        return True

    def model_path(self):
        return self.active

    def get(self, control):
        return self.gain

    def set(self, control, percent):
        self.gain = percent


class ExternalHostTest(unittest.TestCase):
    def test_wire_status_browse_load_and_set(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory).resolve()
            (root / "BÉTA.nam").touch()
            (root / "Alpha.nam").touch()
            (root / "not-a-model.txt").touch()
            models = scan_models(root)
            self.assertEqual([m.title for m in models], ["Alpha", "BÉTA"])
            control = Control("Gain", 0, "input_level", -20, 20)
            self.assertEqual(control.from_percent(25), -10)
            bridge = Bridge(models, [control], Backend())
            request = b"\x7dOGH\x01"

            def ask(command, data=b""):
                return bridge.reply(request + bytes([command, 6, 0]) + data)

            status = ask(1)
            self.assertEqual(len(status), 75)
            self.assertEqual(status[:11], request + b"\x41\x06\x00\x02\x00\x25")
            bridge.backend.load_pct = None
            self.assertEqual(ask(1)[10], 127)
            self.assertEqual(status[35:43], b"Gain   \x32")
            self.assertIsNone(ask(2, b"\x02\x00"))
            entry = ask(2, b"\x01\x00")
            self.assertEqual(entry[14:34], b"BETA                ")
            self.assertEqual(ask(3, entry[10:14])[-1], 0)
            self.assertEqual(ask(1)[15:35], b"BETA                ")
            self.assertEqual(ask(3, pack7(0, 4))[-1], 1)
            self.assertEqual(ask(4, bytes([0, 72]))[-1], 0)
            self.assertEqual(ask(1)[42], 72)
            self.assertEqual(ask(4, bytes([1, 72]))[-1], 1)
            self.assertIsNone(ask(4, bytes([0, 128])))
            self.assertIsNone(bridge.reply(b"\x7dOGH\x02\x01\x06\x00"))

    def test_mod_host_checks_plugin_path_and_reads_current_value(self):
        with endpoints() as (commands, server, feedback, plugin):
            server.settimeout(0.1)
            feedback.settimeout(0.01)
            endpoint = ModHost(commands, feedback, 0, NAM_URI)
            control = Control("Master", 0, "output_level", -20, 20)
            server.sendall(b"resp 0\0resp 0\0resp 0 -10\0resp 0\0resp 0 42.6\0")
            self.assertEqual(endpoint.model_path(), None)
            self.assertEqual(endpoint.get(control), 25)
            endpoint.set(control, 75)
            self.assertEqual(endpoint.dsp_load(), 43)
            stream = FramedSocket(server)
            self.assertEqual(stream.read(), f'patch_get 0 "{NAM_URI}#model"')
            self.assertEqual(stream.read(), "output_data_ready")
            self.assertEqual(stream.read(), "param_get 0 output_level")
            self.assertEqual(stream.read(), "param_set 0 output_level 10")
            self.assertEqual(stream.read(), "cpu_load")

    def test_model_load_waits_for_plugin_notification_not_command_ack(self):
        with endpoints() as (commands, server, feedback, plugin):
            feedback.settimeout(0.01)
            server.settimeout(0.1)
            path = Path("/models/Test Amp.nam")
            endpoint = ModHost(commands, feedback, 0, NAM_URI)
            property_name = NAM_URI + "#model"
            server.sendall(b"resp 0\0" * 6)
            # A pre-existing path must not be mistaken for the requested model.
            plugin.sendall(f"patch_set 0 {property_name} p /models/Previous.nam\0".encode())
            original = endpoint.command

            def command(text):
                result = original(text)
                if text == f'patch_get 0 "{property_name}"':
                    plugin.sendall(f"patch_set 0 {property_name} p {path}\0".encode())
                return result

            endpoint.command = command
            self.assertTrue(endpoint.load(path))
            stream = FramedSocket(server)
            self.assertEqual(stream.read(), "output_data_ready")
            self.assertEqual(stream.read(), f'patch_set 0 "{property_name}" "{path}"')
            self.assertEqual(stream.read(), f'patch_get 0 "{property_name}"')


if __name__ == "__main__":
    unittest.main()
