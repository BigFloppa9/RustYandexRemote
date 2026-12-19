# Benchmark

**English** · [Русский](ru/BENCHMARK.md)

Two kinds of numbers live here and they are kept apart on purpose: figures recorded on a real speaker, and figures a script produces on a development machine.

## On the speaker (recorded, not scripted)

Station Mini 2: 238 MB of RAM with about 115 MB available, and 15.9 MB of free flash after the Python bot was removed.

| Figure | Python bot stack | Rust (`zbot`) |
| --- | --- | --- |
| Flash | about 44 MB: Entware Python about 38 MB plus libraries about 6.4 MB | 3.97 MB, one file (v1.0.2) |
| RAM, resident size | 60–75 MB with Telethon and the embedded tg-ws-proxy (Telethon alone 35–60 MB) | about 4 MB, measured on v0.5.0 |
| Cold start without precompiled `.pyc` | peaks near 170 MB and the kernel kills it | not applicable |

These figures come from the migration notes written while the work was done. No script reproduces them. The Rust RAM figure has not been repeated on v1.0.2; to repeat it, run `grep VmRSS /proc/$(pidof zbot)/status` on the speaker.

## On a development machine (scripted)

`scripts/bench.py` measures the start of a process and its peak resident size, median of 30 runs, on x86_64 with Python 3.12.3 and Telethon 1.46.0.

| Command | Start to exit | Peak RSS |
| --- | --- | --- |
| `zbot --version` | 0.15 ms | 0.9 MB |
| `python3 -c pass` | 9.52 ms | 8.8 MB |
| `python3 -c "import telethon, socks, python_socks, requests, psutil, asyncio"` | 363.59 ms | 56.9 MB |

What this does and does not show:

- The Python line installs a subset of the original `requirements.txt` (Telethon, PySocks, python-socks, requests, psutil). `opencv-python`, `numpy`, `soundfile`, `keyboard` and `edge-tts` are left out, so the real bot costs more.
- `zbot --version` exits before the async runtime and the network start. It is the floor for the Rust side, not the time to be ready for commands.
- This is x86_64, not the speaker's `aarch64` core. Read the ratio, not the absolute times.

## Release binary size

The `aarch64` build, stripped, `opt-level = "z"`, fat LTO.

| Version | Bytes | MB |
| --- | --- | --- |
| 1.0.0 | 3,916,952 | 3.92 |
| 1.0.1 | 3,948,064 | 3.95 |
| 1.0.2 | 3,965,320 | 3.97 |

Each release appends its size with `python3 scripts/bench.py --version X.Y.Z --aarch64 path/to/zbot-aarch64`, and `python3 scripts/charts.py` redraws the charts from `docs/data/bench.json`.

## Reproduce

```sh
python3 -m venv .bench && .bench/bin/pip install telethon PySocks python-socks requests psutil
python3 scripts/bench.py --zbot path/to/zbot-x86_64 --python .bench/bin/python
python3 scripts/charts.py
python3 -m unittest discover -s scripts
```

## Not measured yet

- Resident memory of the current release while it runs on the speaker.
- Time from a Telegram tap to the speaker reacting.
- Anything on speaker models other than the Mini 2.
