"""Opt in to (or out of) the Rust runtime of an installed bot. Python stays the default."""
from __future__ import annotations

import argparse
import importlib.util
import json
import os
import platform
import shutil
import stat
import sys
from pathlib import Path

BUILDS = {
    ("linux", "x86_64"): "stationbot-linux-x86_64",
    ("windows", "amd64"): "stationbot-windows-x86_64.exe",
    ("windows", "x86_64"): "stationbot-windows-x86_64.exe",
}


def default_root() -> Path:
    if os.name == "nt":
        return Path(os.environ["LOCALAPPDATA"]) / "YandexStationTelegramBot"
    return Path(os.environ.get("XDG_DATA_HOME", Path.home() / ".local/share")) / "stationbot"


def find_supervisor_module() -> Path | None:
    spec = importlib.util.find_spec("stationbot.supervisor")
    if not spec or not spec.origin:
        return None
    return Path(spec.origin)


def supervisor_supports_rust() -> tuple[bool, str]:
    path = find_supervisor_module()
    if not path or not path.is_file():
        return False, "stationbot.supervisor not found in this Python environment"
    text = path.read_text(encoding="utf-8")
    if "def bot_command" in text and "runtime_binary" in text:
        return True, str(path)
    return False, str(path)


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--root", type=Path, default=default_root(), help="installation root with installation.json")
    parser.add_argument("--disable", action="store_true", help="return to the Python runtime")
    parser.add_argument(
        "--force",
        action="store_true",
        help="set runtime_binary even if installed supervisor lacks bot_command (not recommended)",
    )
    args = parser.parse_args()
    root = args.root.resolve()
    plan_path = root / "installation.json"
    if not plan_path.is_file():
        print(f"installation.json not found in {root}; run the installer first", file=sys.stderr)
        return 2
    plan = json.loads(plan_path.read_text(encoding="utf-8"))
    if args.disable:
        plan.pop("runtime_binary", None)
        plan_path.write_text(json.dumps(plan, ensure_ascii=False, indent=2), encoding="utf-8")
        print("Python runtime restored. Restart the bot service to apply.")
        return 0
    ok, detail = supervisor_supports_rust()
    if not ok and not args.force:
        print(
            "Installed supervisor does not support Rust runtime_binary (missing bot_command).",
            file=sys.stderr,
        )
        print(f"Supervisor module: {detail}", file=sys.stderr)
        print(
            "Upgrade the bot package or copy src/stationbot/supervisor.py into site-packages, then retry.",
            file=sys.stderr,
        )
        print("Or use --force to only set installation.json (child will stay Python).", file=sys.stderr)
        return 4
    if not ok:
        print(f"Warning: supervisor lacks bot_command ({detail}); runtime_binary will be set anyway.", file=sys.stderr)
    name = BUILDS.get((platform.system().lower(), platform.machine().lower()))
    source = Path(__file__).resolve().parents[1] / "rust" / (name or "")
    if not name or not source.is_file():
        print("No Rust build for this platform in the bundle; Python runtime stays active.", file=sys.stderr)
        return 3
    target_dir = root / "rust"
    target_dir.mkdir(exist_ok=True)
    target = target_dir / source.name
    shutil.copy2(source, target)
    if os.name != "nt":
        target.chmod(target.stat().st_mode | stat.S_IXUSR)
    backup = root / "installation.json.python-default"
    if not backup.exists():
        shutil.copy2(plan_path, backup)
    plan["runtime_binary"] = str(target)
    plan_path.write_text(json.dumps(plan, ensure_ascii=False, indent=2), encoding="utf-8")
    print(f"Rust runtime enabled: {target}")
    print(f"Supervisor ready: {detail}")
    print("Restart the bot service to apply. Roll back with: python enable-rust-runtime.py --disable")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
