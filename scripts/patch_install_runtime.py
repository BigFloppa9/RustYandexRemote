#!/usr/bin/env python3
"""Enable Rust runtime_binary in installation.json (backup first)."""
from __future__ import annotations

import json
import shutil
import sys
from pathlib import Path


def main() -> int:
    root = Path("/opt/yandex-station-bot/luna-config")
    if len(sys.argv) > 1:
        root = Path(sys.argv[1])
    plan_path = root / "installation.json"
    binary = root / "rust" / "stationbot-linux-x86_64"
    if not plan_path.is_file():
        print(f"missing {plan_path}")
        return 2
    if not binary.is_file():
        print(f"missing {binary}")
        return 3
    plan = json.loads(plan_path.read_text(encoding="utf-8"))
    backup = plan_path.with_name("installation.json.python-default")
    if not backup.exists():
        shutil.copy2(plan_path, backup)
    plan["runtime_binary"] = str(binary)
    plan_path.write_text(json.dumps(plan, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
    print(json.dumps({"runtime_binary": plan["runtime_binary"], "backup": str(backup)}))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
