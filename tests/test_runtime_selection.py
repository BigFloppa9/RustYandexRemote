import os
import stat
import sys
from pathlib import Path

from stationbot import supervisor


def test_python_runtime_is_the_default(tmp_path):
    command = supervisor.bot_command({}, tmp_path)
    assert command[:3] == [sys.executable, "-m", "stationbot"]


def test_rust_runtime_requires_an_existing_executable(tmp_path):
    plan = {"runtime_binary": "bin/stationbot"}
    assert supervisor.bot_command(plan, tmp_path)[0] == sys.executable
    binary = tmp_path / "bin" / "stationbot"
    binary.parent.mkdir()
    binary.write_bytes(b"#!/bin/sh\n")
    binary.chmod(binary.stat().st_mode | stat.S_IXUSR)
    if os.name != "nt":
        assert supervisor.bot_command(plan, tmp_path) == [
            str(binary), "--config", str(tmp_path / "config.toml"), "run"]
