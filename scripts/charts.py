#!/usr/bin/env python3
import json
import math
from pathlib import Path
from xml.sax.saxutils import escape

ROOT = Path(__file__).resolve().parent.parent
DATA = ROOT / "docs" / "data" / "bench.json"
OUT = ROOT / "docs" / "assets"

THEMES = {
    "dark": dict(bg="#0d1117", panel="#151b23", line="#30363d", text="#e6edf3", muted="#9198a1", base="#6e7681", accent="#ff9d4d"),
    "light": dict(bg="#ffffff", panel="#f6f8fa", line="#d1d9e0", text="#1f2328", muted="#59636e", base="#8c959f", accent="#b45309"),
}
SANS = 'system-ui,-apple-system,"Segoe UI",Roboto,sans-serif'
MONO = 'ui-monospace,SFMono-Regular,Menlo,Consolas,monospace'


class Svg:
    def __init__(self, w, h, t, title, desc):
        self.w, self.h, self.t = w, h, t
        self.parts = [
            f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {w} {h}" width="{w}" height="{h}" role="img" aria-labelledby="t d">',
            f"<title id=\"t\">{escape(title)}</title><desc id=\"d\">{escape(desc)}</desc>",
            f'<rect x="0.5" y="0.5" width="{w - 1}" height="{h - 1}" rx="14" fill="{t["bg"]}" stroke="{t["line"]}"/>',
        ]

    def rect(self, x, y, w, h, fill, rx=4, opacity=1.0, stroke=None):
        s = f' stroke="{stroke}"' if stroke else ""
        o = f' opacity="{opacity}"' if opacity != 1.0 else ""
        self.parts.append(f'<rect x="{x:.1f}" y="{y:.1f}" width="{max(w, 0):.1f}" height="{h:.1f}" rx="{rx}" fill="{fill}"{o}{s}/>')

    def text(self, x, y, s, size=16, fill=None, weight=400, anchor="start", mono=False):
        fam = MONO if mono else SANS
        self.parts.append(f'<text x="{x:.1f}" y="{y:.1f}" font-family=\'{fam}\' font-size="{size}" font-weight="{weight}" fill="{fill or self.t["text"]}" text-anchor="{anchor}">{escape(s)}</text>')

    def line(self, x1, y1, x2, y2, color=None, width=1, dash=None):
        d = f' stroke-dasharray="{dash}"' if dash else ""
        self.parts.append(f'<line x1="{x1:.1f}" y1="{y1:.1f}" x2="{x2:.1f}" y2="{y2:.1f}" stroke="{color or self.t["line"]}" stroke-width="{width}"{d}/>')

    def path(self, d, color, width=2, fill="none"):
        self.parts.append(f'<path d="{d}" fill="{fill}" stroke="{color}" stroke-width="{width}" stroke-linejoin="round" stroke-linecap="round"/>')

    def circle(self, x, y, r, fill):
        self.parts.append(f'<circle cx="{x:.1f}" cy="{y:.1f}" r="{r}" fill="{fill}"/>')

    def done(self):
        return "".join(self.parts) + "</svg>\n"


def mb(b):
    return b / 1_000_000


def hero(d, t):
    last = d["sizes"][-1]
    s = Svg(1200, 340, t, "Rust Yandex Remote", "Telegram control for the Yandex Station Mini 2: one static binary that runs on the speaker.")
    s.text(60, 112, "Rust Yandex Remote", 56, weight=700)
    s.text(60, 160, "Telegram control for the Yandex Station Mini 2.", 22, t["muted"])
    s.text(60, 192, "One static binary that runs on the speaker itself.", 22, t["muted"])
    s.line(60, 226, 1140, 226)
    stats = [
        (f"{mb(last['bytes']):.2f} MB", f"aarch64 binary, v{last['version']}"),
        ("0", "Python needed on the speaker"),
        (str(d["tests"]), "automated tests"),
    ]
    for i, (big, small) in enumerate(stats):
        x = 60 + i * 380
        s.text(x, 280, big, 44, t["accent"], 700)
        s.text(x, 308, small, 16, t["muted"])
    return s.done()


def bar_row(s, x0, y, scale, label, value_mb, shown, color, high=None):
    t = s.t
    s.text(x0, y - 10, label, 15, t["muted"])
    s.rect(x0, y, value_mb * scale, 36, color, 3)
    end = value_mb * scale
    if high:
        s.rect(x0 + end, y, (high - value_mb) * scale, 36, color, 3, 0.4)
        end = high * scale
    s.text(x0 + end + 12, y + 25, shown, 19, t["text"], 700)


def bench_device(d, t):
    v = d["device"]
    rust_mb = mb(d["sizes"][-1]["bytes"])
    s = Svg(1200, 540, t, "Footprint on the Yandex Station Mini 2", "Flash and RAM of the Python bot stack against the Rust binary, smaller is better.")
    s.text(60, 62, "Footprint on the speaker", 26, weight=700)
    s.text(60, 88, "Yandex Station Mini 2. Smaller is better.", 16, t["muted"])
    fx, rx, bw = 60, 650, 440
    s.text(fx, 148, "Flash", 20, weight=700)
    f_scale = bw / 50
    bar_row(s, fx, 196, f_scale, "Python bot stack: Entware Python and libraries", v["flash_python_stack_mb"], f"≈{v['flash_python_stack_mb']:.0f} MB", t["base"])
    bar_row(s, fx, 282, f_scale, "Rust: one static binary", rust_mb, f"{rust_mb:.2f} MB", t["accent"])
    mx = fx + v["flash_free_mb"] * f_scale
    s.line(mx, 192, mx, 330, t["muted"], 1, "4 4")
    s.text(mx + 8, 352, f"free flash on the speaker today: {v['flash_free_mb']} MB", 13, t["muted"])
    s.text(rx, 148, "RAM at run time", 20, weight=700)
    r_scale = bw / 120
    lo, hi = v["ram_python_mb"]
    bar_row(s, rx, 196, r_scale, "Python bot with Telethon (resident size)", lo, f"{lo}–{hi} MB", t["base"], hi)
    bar_row(s, rx, 282, r_scale, "Rust (resident size)", v["ram_rust_mb"], f"≈{v['ram_rust_mb']} MB", t["accent"])
    mx = rx + v["ram_available_mb"] * r_scale
    s.line(mx, 192, mx, 330, t["muted"], 1, "4 4")
    s.text(mx - 8, 352, f"available RAM: ≈{v['ram_available_mb']} MB of {v['ram_total_mb']} MB", 13, t["muted"], anchor="end")
    s.line(60, 392, 1140, 392)
    s.text(60, 424, f"Python started without precompiled .pyc peaked near {v['ram_python_cold_peak_mb']} MB and was killed by the kernel (out of memory).", 14, t["muted"])
    s.text(60, 450, "Python figures were recorded on a real speaker during the migration.", 14, t["muted"])
    s.text(60, 474, "The Rust RAM figure was measured on v0.5.0 and not repeated on v" + d["sizes"][-1]["version"] + ".", 14, t["muted"])
    s.text(60, 508, "Sources and method: docs/BENCHMARK.md", 14, t["muted"], mono=True)
    return s.done()


def bench_startup(d, t):
    b = d["sandbox"]
    rows = [
        ("zbot --version", b["rust_version_flag"]["ms"], t["accent"]),
        ("python3 -c pass", b["python_empty"]["ms"], t["base"]),
        ("python3 + import Telegram stack", b["python_telegram_stack"]["ms"], t["base"]),
    ]
    s = Svg(1200, 430, t, "Process start time", "Start time of the Rust binary against the Python Telegram stack on a log scale, lower is better.")
    s.text(60, 62, "Start time", 26, weight=700)
    s.text(60, 88, "Process start to exit, log scale, lower is better.", 16, t["muted"])
    x0, per = 400, 170
    lo = -1
    pos = lambda ms: x0 + per * (math.log10(ms) - lo)
    for e in range(-1, 4):
        x = x0 + per * (e - lo)
        s.line(x, 118, x, 300, t["line"])
        label = f"{10 ** e:g} ms"
        s.text(x, 324, label, 13, t["muted"], anchor="middle")
    for i, (name, ms, color) in enumerate(rows):
        y = 140 + i * 56
        s.text(60, y + 24, name, 17, t["text"], mono=True)
        s.rect(x0, y, pos(ms) - x0, 34, color, 3)
        s.text(pos(ms) + 12, y + 24, f"{ms:g} ms", 19, t["text"], 700)
    s.line(60, 350, 1140, 350)
    s.text(60, 380, f"{b['machine']} sandbox, Python {b['python']}, Telethon {b['telethon']}, median of {b['runs']} runs. Measures process start only, not the Telegram login.", 14, t["muted"])
    s.text(60, 404, "Run it yourself: python3 scripts/bench.py", 14, t["muted"], mono=True)
    return s.done()


def size_history(d, t):
    sizes = d["sizes"]
    s = Svg(1200, 420, t, "Release binary size", "Size of the aarch64 release binary by version against the 8 MB budget.")
    s.text(60, 62, "Release binary size", 26, weight=700)
    s.text(60, 88, "aarch64 build, MB. The budget comes from the migration plan.", 16, t["muted"])
    top, bottom = 120, 330
    per_mb = (bottom - top) / 8
    y = lambda v: bottom - v * per_mb
    for g in (0, 2, 4, 6, 8):
        s.line(110, y(g), 1140, y(g), t["line"])
        s.text(98, y(g) + 5, str(g), 13, t["muted"], anchor="end")
    s.line(110, y(8), 1140, y(8), t["muted"], 1, "6 6")
    s.text(1140, y(8) - 8, "budget 8 MB", 13, t["muted"], anchor="end")
    n = len(sizes)
    xs = [220 + i * ((1040 - 220) / max(n - 1, 1)) for i in range(n)]
    pts = [(x, y(mb(z["bytes"]))) for x, z in zip(xs, sizes)]
    s.path("M" + " L".join(f"{x:.1f} {yy:.1f}" for x, yy in pts), t["accent"], 3)
    for (x, yy), z in zip(pts, sizes):
        s.circle(x, yy, 6, t["accent"])
        s.text(x, yy - 16, f"{mb(z['bytes']):.2f} MB", 17, t["text"], 700, "middle")
        s.text(x, bottom + 28, f"v{z['version']}", 15, t["muted"], anchor="middle", mono=True)
    s.text(60, 392, "Appended on every release by scripts/bench.py.", 14, t["muted"])
    return s.done()


def box(s, x, y, w, h, name, lines, accent=False):
    t = s.t
    s.rect(x, y, w, h, t["panel"], 10, stroke=t["accent"] if accent else t["line"])
    s.text(x + 18, y + 38, name, 19, t["accent"] if accent else t["text"], 700, mono=True)
    for i, ln in enumerate(lines):
        s.text(x + 18, y + 70 + i * 22, ln, 14, t["muted"])


def arrow(s, x1, y1, x2, y2):
    s.line(x1, y1, x2, y2, s.t["muted"], 2)
    if x2 != x1:
        d = 1 if x2 > x1 else -1
        s.path(f"M{x2 - 9 * d:.1f} {y2 - 6:.1f} L{x2:.1f} {y2:.1f} L{x2 - 9 * d:.1f} {y2 + 6:.1f}", s.t["muted"], 2)
    else:
        d = 1 if y2 > y1 else -1
        s.path(f"M{x2 - 6:.1f} {y2 - 9 * d:.1f} L{x2:.1f} {y2:.1f} L{x2 + 6:.1f} {y2 - 9 * d:.1f}", s.t["muted"], 2)


def arch(d, t):
    s = Svg(1200, 520, t, "How it fits together", "Telegram to the ztg bridge, the zbot panel, the zstation helpers and the speaker, with zstate holding the settings.")
    s.text(60, 62, "How it fits together", 26, weight=700)
    s.text(60, 88, "Four crates, one process, no interpreter.", 16, t["muted"])
    w, h, y, gap, x0 = 190, 150, 140, 40, 45
    cols = [
        ("Telegram", ["MTProto", "direct, proxy or", "WebSocket route"], False),
        ("ztg", ["MTProto client", "local SOCKS5 bridge", "route fallback"], False),
        ("zbot", ["one panel per user", "menus, modes, modules", "roles and rights"], True),
        ("zstation", ["shell, audio, LED", "alarm, record", "diagnostics"], False),
        ("speaker", ["ALSA mixer", "scripts in /data/opt", "maind.log phrases"], False),
    ]
    xs = [x0 + i * (w + gap) for i in range(5)]
    for x, (name, lines, acc) in zip(xs, cols):
        box(s, x, y, w, h, name, lines, acc)
    for i in range(4):
        arrow(s, xs[i] + w, y + h / 2, xs[i + 1], y + h / 2)
    zx = xs[2]
    box(s, zx, 350, w, 130, "zstate", ["config.ini, access,", "roles, modules JSON,", "settings"])
    arrow(s, zx + w / 2, 350, zx + w / 2, y + h)
    s.text(60, 420, "Single tokio thread, no unsafe code,", 14, t["muted"])
    s.text(60, 442, "state kept as small JSON files.", 14, t["muted"])
    return s.done()


CHARTS = {"hero": hero, "bench-device": bench_device, "bench-startup": bench_startup, "size-history": size_history, "arch": arch}


def main():
    d = json.loads(DATA.read_text(encoding="utf-8"))
    OUT.mkdir(parents=True, exist_ok=True)
    for name, fn in CHARTS.items():
        for theme, colors in THEMES.items():
            (OUT / f"{name}-{theme}.svg").write_text(fn(d, colors), encoding="utf-8")
    print(f"{len(CHARTS) * len(THEMES)} SVG in {OUT}")


if __name__ == "__main__":
    main()
