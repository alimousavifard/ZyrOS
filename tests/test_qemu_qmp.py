#!/usr/bin/env python3
# SPDX-License-Identifier: MIT OR Apache-2.0
"""Protocol-level tests for the small QEMU QMP shutdown client."""

from __future__ import annotations

import json
import socket
import sys
import tempfile
import threading
import unittest
from pathlib import Path

SCRIPTS = Path(__file__).resolve().parents[1] / "scripts"
sys.path.insert(0, str(SCRIPTS))

from qemu_qmp import QMPError, request_quit  # noqa: E402


class QMPClientTests(unittest.TestCase):
    def setUp(self) -> None:
        self.temporary_directory = tempfile.TemporaryDirectory()
        self.socket_path = Path(self.temporary_directory.name) / "qmp.sock"
        self.server = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
        self.server.bind(str(self.socket_path))
        self.server.listen(1)

    def tearDown(self) -> None:
        self.server.close()
        self.temporary_directory.cleanup()

    def _serve(self, fail_capabilities: bool = False) -> tuple[threading.Thread, list[dict]]:
        commands: list[dict] = []

        def serve() -> None:
            connection, _ = self.server.accept()
            with connection:
                connection.sendall(b'{"QMP":{"version":{},"capabilities":[]}}\r\n')
                reader = connection.makefile("rb")
                try:
                    capabilities = json.loads(reader.readline())
                    commands.append(capabilities)
                    if fail_capabilities:
                        connection.sendall(
                            b'{"error":{"class":"CommandNotFound","desc":"rejected"}}\r\n'
                        )
                        return

                    connection.sendall(b'{"event":"RESET","data":{}}\r\n')
                    connection.sendall(b'{"return":{}}\r\n')
                    quit_command = json.loads(reader.readline())
                    commands.append(quit_command)
                    connection.sendall(b'{"return":{}}\r\n')
                finally:
                    reader.close()

        thread = threading.Thread(target=serve, daemon=True)
        thread.start()
        return thread, commands

    def test_request_quit_negotiates_qmp_and_sends_quit(self) -> None:
        thread, commands = self._serve()

        request_quit(self.socket_path, timeout_seconds=2.0)

        thread.join(timeout=2.0)
        self.assertFalse(thread.is_alive())
        self.assertEqual(
            commands,
            [{"execute": "qmp_capabilities"}, {"execute": "quit"}],
        )

    def test_qmp_command_error_is_reported(self) -> None:
        thread, commands = self._serve(fail_capabilities=True)

        with self.assertRaisesRegex(QMPError, "QMP command failed"):
            request_quit(self.socket_path, timeout_seconds=2.0)

        thread.join(timeout=2.0)
        self.assertFalse(thread.is_alive())
        self.assertEqual(commands, [{"execute": "qmp_capabilities"}])


if __name__ == "__main__":
    unittest.main()
