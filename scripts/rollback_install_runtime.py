#!/usr/bin/env python3
"""Remove runtime_binary from installation.json."""
from __future__ import annotations

import json
import sys
from pathlib import Path


def main() -> int:
    root = Path("/opt/yandex-station-bot/luna-config")
    if len(sys.argv) > 1:
        root = Path(sys.argv[1])
    plan_path = root / "installation.json"
    if not plan_path.is_file():
        print(f"missing {plan_path}")
        return 2
    plan = json.loads(plan_path.read_text(encoding="utf-8"))
    removed = plan.pop("runtime_binary", None)
    plan_path.write_text(json.dumps(plan, ensure_ascii=False, indent=2) + chr(10), encoding="utf-8")
    print(json.dumps({"removed": removed is not None, "runtime_binary": removed}))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
