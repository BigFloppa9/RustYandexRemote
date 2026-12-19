#!/usr/bin/env python3
"""Записывает замеры в docs/data/bench.json: размер релизных бинарников и время запуска.

  python3 scripts/bench.py --version 1.0.2 --aarch64 path/to/zbot-aarch64
  python3 scripts/bench.py --version 1.0.1 --size-bytes 3948064
  python3 scripts/bench.py --zbot path/to/zbot-x86_64 --python path/to/venv/bin/python
"""
import argparse, json, os, platform, statistics, subprocess, sys
from pathlib import Path

DATA = Path(__file__).resolve().parent.parent / "docs" / "data" / "bench.json"
IMPORTS = "import telethon, socks, python_socks, requests, psutil, asyncio"


def measure(cmd, runs):
    ms, kb = [], []
    for _ in range(runs):
        r = subprocess.run(["/usr/bin/time", "-f", "%M %e"] + cmd, capture_output=True, text=True, check=True)
        peak, sec = r.stderr.strip().splitlines()[-1].split()
        kb.append(int(peak))
        ms.append(float(sec) * 1000)
    return kb


def timed(cmd, runs):
    import time
    out = []
    for _ in range(runs):
        t = time.perf_counter()
        subprocess.run(cmd, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, check=True)
        out.append((time.perf_counter() - t) * 1000)
    return statistics.median(out)


def case(cmd, runs):
    return {"ms": round(timed(cmd, runs), 2), "rss_mb": round(statistics.median(measure(cmd, runs)) / 1024, 1)}


def main():
    a = argparse.ArgumentParser()
    a.add_argument("--version")
    a.add_argument("--aarch64")
    a.add_argument("--size-bytes", type=int)
    a.add_argument("--zbot")
    a.add_argument("--python")
    a.add_argument("--runs", type=int, default=30)
    args = a.parse_args()
    d = json.loads(DATA.read_text(encoding="utf-8"))
    if args.version and (args.aarch64 or args.size_bytes):
        size = args.size_bytes or os.path.getsize(args.aarch64)
        sizes = [s for s in d["sizes"] if s["version"] != args.version] + [{"version": args.version, "bytes": size}]
        d["sizes"] = sorted(sizes, key=lambda s: [int(x) for x in s["version"].split(".")])
    if args.zbot and args.python:
        ver = subprocess.run([args.python, "-c", "import sys,telethon;print(sys.version.split()[0], telethon.__version__)"], capture_output=True, text=True, check=True).stdout.split()
        d["sandbox"] = {
            "machine": platform.machine(),
            "runs": args.runs,
            "python": ver[0],
            "telethon": ver[1],
            "rust_version_flag": case([args.zbot, "--version"], args.runs),
            "python_empty": case([args.python, "-c", "pass"], args.runs),
            "python_telegram_stack": case([args.python, "-c", IMPORTS], args.runs),
            "rust_binary_bytes": os.path.getsize(args.zbot),
        }
    DATA.write_text(json.dumps(d, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
    print(json.dumps(d.get("sandbox", {}), ensure_ascii=False, indent=2), file=sys.stderr)


if __name__ == "__main__":
    main()
