#!/usr/bin/env python3
# SPDX-License-Identifier: MIT OR Apache-2.0
"""Minimal QMP client for deterministic shutdown of completed ZyrOS QEMU tests."""

from __future__ import annotations

import argparse
import json
import socket
import sys
import time
from pathlib import Path
from typing import Any, BinaryIO


class QMPError(RuntimeError):
    """Raised when QEMU's QMP endpoint cannot complete a command."""


def _read_json_line(
    reader: BinaryIO, connection: socket.socket, deadline: float
) -> dict[str, Any]:
    remaining = deadline - time.monotonic()
    if remaining <= 0:
        raise QMPError("timed out waiting for a QMP response")
    connection.settimeout(remaining)

    line = reader.readline()
    if not line:
        raise QMPError("QMP closed the connection before replying")

    try:
        message = json.loads(line)
    except json.JSONDecodeError as error:
        raise QMPError(f"QMP returned malformed JSON: {error}") from error

    if not isinstance(message, dict):
        raise QMPError("QMP response must be a JSON object")
    return message


def _read_reply(
    reader: BinaryIO, connection: socket.socket, deadline: float
) -> dict[str, Any]:
    """Read a command reply, ignoring asynchronous QMP events."""
    while True:
        message = _read_json_line(reader, connection, deadline)
        if "error" in message:
            raise QMPError(f"QMP command failed: {message['error']}")
        if "return" in message:
            return message


def request_quit(socket_path: str | Path, timeout_seconds: float = 5.0) -> None:
    """Negotiate QMP and request a clean QEMU shutdown.

    The caller must independently verify every kernel acceptance marker.
    This helper only ends the emulator after the selected terminal marker has
    been observed; it is not itself a test-success signal.
    """
    if timeout_seconds <= 0:
        raise ValueError("timeout_seconds must be positive")

    path = str(socket_path)
    deadline = time.monotonic() + timeout_seconds
    connection: socket.socket | None = None
    last_error: OSError | None = None

    while connection is None:
        remaining = deadline - time.monotonic()
        if remaining <= 0:
            detail = f": {last_error}" if last_error else ""
            raise QMPError(f"could not connect to QMP socket {path}{detail}")

        candidate = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
        candidate.settimeout(remaining)
        try:
            candidate.connect(path)
            connection = candidate
        except OSError as error:
            last_error = error
            candidate.close()
            time.sleep(min(0.05, max(0.0, deadline - time.monotonic())))

    with connection:
        with connection.makefile("rb") as reader, connection.makefile("wb") as writer:
            greeting = _read_json_line(reader, connection, deadline)
            if "QMP" not in greeting:
                raise QMPError("QMP greeting was missing the QMP capability object")

            writer.write(b'{"execute":"qmp_capabilities"}\r\n')
            writer.flush()
            _read_reply(reader, connection, deadline)

            writer.write(b'{"execute":"quit"}\r\n')
            writer.flush()
            _read_reply(reader, connection, deadline)


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--socket", required=True, type=Path, help="QEMU QMP Unix socket")
    parser.add_argument(
        "--timeout",
        type=float,
        default=5.0,
        help="maximum seconds to connect and complete the QMP handshake (default: 5)",
    )
    arguments = parser.parse_args()

    try:
        request_quit(arguments.socket, arguments.timeout)
    except (OSError, QMPError, ValueError) as error:
        print(f"QMP shutdown request failed: {error}", file=sys.stderr)
        return 1

    print("[QMP] graceful QEMU shutdown requested.")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
