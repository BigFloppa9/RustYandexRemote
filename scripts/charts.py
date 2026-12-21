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

STR = {
    "en": dict(
        dec=".", mb="MB", ms="ms",
        hero_title="Rust Yandex Remote",
        hero_desc="Telegram control for the Yandex Station Mini 2: one static binary that runs on the speaker.",
        hero_1="Telegram control for the Yandex Station Mini 2.",
        hero_2="One static binary that runs on the speaker itself.",
        hero_bin="aarch64 binary, v{ver}", hero_py="Python needed on the speaker", hero_tests="automated tests",
        dev_title="Footprint on the Yandex Station Mini 2",
        dev_desc="Flash and RAM of the Python bot stack against the Rust binary, smaller is better.",
        dev_h="Footprint on the speaker", dev_sub="Yandex Station Mini 2. Smaller is better.",
        flash="Flash", flash_py="Python bot stack: Entware Python and libraries", flash_rs="Rust: one static binary",
        flash_free="free flash on the speaker today: {v} MB",
        ram="RAM at run time", ram_py="Python bot with Telethon (resident size)", ram_rs="Rust (resident size)",
        ram_avail="available RAM: ≈{a} MB of {t} MB",
        dev_n1="Python started without precompiled .pyc peaked near {p} MB and was killed by the kernel (out of memory).",
        dev_n2="Python figures were recorded on a real speaker during the migration.",
        dev_n3="The Rust RAM figure was measured on v0.5.0 and not repeated on v{ver}.",
        dev_src="Sources and method: docs/BENCHMARK.md",
        st_title="Process start time",
        st_desc="Start time of the Rust binary against the Python Telegram stack on a log scale, lower is better.",
        st_h="Start time", st_sub="Process start to exit, log scale, lower is better.",
        st_row="python3 + import Telegram stack",
        st_foot="{m} sandbox, Python {py}, Telethon {tl}, median of {n} runs. Measures process start only, not the Telegram login.",
        st_run="Run it yourself: python3 scripts/bench.py",
        sz_title="Release binary size",
        sz_desc="Size of the aarch64 release binary by version against the 8 MB budget.",
        sz_h="Release binary size", sz_sub="aarch64 build, MB. The budget comes from the migration plan.",
        sz_budget="budget 8 MB", sz_foot="Appended on every release by scripts/bench.py.",
        ar_title="How it fits together",
        ar_desc="Telegram to the ztg bridge, the zbot panel, the zstation helpers and the speaker, with zstate holding the settings.",
        ar_h="How it fits together", ar_sub="Four crates, one process, no interpreter.",
        ar_cols=[
            ("Telegram", ["MTProto", "direct, proxy or", "WebSocket route"]),
            ("ztg", ["MTProto client", "local SOCKS5 bridge", "route fallback"]),
            ("zbot", ["one panel per user", "menus, modes, modules", "roles and rights"]),
            ("zstation", ["shell, audio, LED", "alarm, record", "diagnostics"]),
            ("speaker", ["ALSA mixer", "scripts in /data/opt", "maind.log phrases"]),
        ],
        ar_state=("zstate", ["config.ini, access,", "roles, modules JSON,", "settings"]),
        ar_f1="Single tokio thread, no unsafe code,", ar_f2="state kept as small JSON files.",
    ),
    "ru": dict(
        dec=",", mb="МБ", ms="мс",
        hero_title="Rust Yandex Remote",
        hero_desc="Управление Яндекс Станцией Мини 2 через Telegram: один статический бинарник, который работает на колонке.",
        hero_1="Управление Яндекс Станцией Мини 2 через Telegram.",
        hero_2="Один статический бинарник работает на самой колонке.",
        hero_bin="бинарник aarch64, v{ver}", hero_py="Python на колонке не нужен", hero_tests="автоматических тестов",
        dev_title="Нагрузка на Яндекс Станцию Мини 2",
        dev_desc="Флеш и ОЗУ Python-стека бота и бинарника Rust, чем меньше, тем лучше.",
        dev_h="Нагрузка на колонку", dev_sub="Яндекс Станция Мини 2. Чем меньше, тем лучше.",
        flash="Флеш", flash_py="Python-стек бота: Entware Python и библиотеки", flash_rs="Rust: один статический бинарник",
        flash_free="свободно на колонке сейчас: {v} МБ",
        ram="ОЗУ при работе", ram_py="Python-бот с Telethon (резидентный размер)", ram_rs="Rust (резидентный размер)",
        ram_avail="доступно ОЗУ: ≈{a} МБ из {t} МБ",
        dev_n1="Python без предкомпилированных .pyc дошёл до {p} МБ и был убит ядром (нехватка памяти).",
        dev_n2="Данные Python сняты на настоящей колонке во время переноса.",
        dev_n3="ОЗУ Rust замерено на v0.5.0 и не повторялось на v{ver}.",
        dev_src="Источники и метод: docs/BENCHMARK.md",
        st_title="Время запуска процесса",
        st_desc="Время запуска бинарника Rust и Python со стеком Telegram, логарифмическая шкала, чем меньше, тем лучше.",
        st_h="Время запуска", st_sub="От старта процесса до выхода, логарифмическая шкала, чем меньше, тем лучше.",
        st_row="python3 + импорт стека Telegram",
        st_foot="{m}, песочница, Python {py}, Telethon {tl}, медиана из {n} запусков. Только старт процесса, без входа в Telegram.",
        st_run="Запустить самому: python3 scripts/bench.py",
        sz_title="Размер релизного бинарника",
        sz_desc="Размер релизного бинарника aarch64 по версиям и бюджет 8 МБ.",
        sz_h="Размер релизного бинарника", sz_sub="Сборка aarch64, МБ. Бюджет взят из плана переноса.",
        sz_budget="бюджет 8 МБ", sz_foot="Дописывается при каждом релизе скриптом scripts/bench.py.",
        ar_title="Как всё устроено",
        ar_desc="Telegram, мост ztg, панель zbot, помощники zstation и колонка; настройки хранит zstate.",
        ar_h="Как всё устроено", ar_sub="Четыре крейта, один процесс, без интерпретатора.",
        ar_cols=[
            ("Telegram", ["MTProto", "напрямую, прокси", "или WebSocket"]),
            ("ztg", ["клиент MTProto", "локальный SOCKS5", "запасные маршруты"]),
            ("zbot", ["панель пользователя", "меню, режимы, модули", "роли и права"]),
            ("zstation", ["shell, звук, LED", "будильник, запись", "диагностика"]),
            ("колонка", ["микшер ALSA", "скрипты в /data/opt", "фразы из maind.log"]),
        ],
        ar_state=("zstate", ["config.ini, доступ,", "роли, JSON модулей,", "настройки"]),
        ar_f1="Один поток tokio, без unsafe-кода,", ar_f2="состояние в небольших JSON-файлах.",
    ),
}


def num(L, v, spec=".2f"):
    return format(v, spec).replace(".", L["dec"])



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


def hero(d, t, L):
    last = d["sizes"][-1]
    s = Svg(1200, 340, t, L["hero_title"], L["hero_desc"])
    s.text(60, 112, "Rust Yandex Remote", 56, weight=700)
    s.text(60, 160, L["hero_1"], 22, t["muted"])
    s.text(60, 192, L["hero_2"], 22, t["muted"])
    s.line(60, 226, 1140, 226)
    stats = [
        (f"{num(L, mb(last['bytes']))} {L['mb']}", L["hero_bin"].format(ver=last["version"])),
        ("0", L["hero_py"]),
        (str(d["tests"]), L["hero_tests"]),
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


def bench_device(d, t, L):
    v = d["device"]
    u = L["mb"]
    ver = d["sizes"][-1]["version"]
    rust_mb = mb(d["sizes"][-1]["bytes"])
    s = Svg(1200, 540, t, L["dev_title"], L["dev_desc"])
    s.text(60, 62, L["dev_h"], 26, weight=700)
    s.text(60, 88, L["dev_sub"], 16, t["muted"])
    fx, rx, bw = 60, 650, 440
    s.text(fx, 148, L["flash"], 20, weight=700)
    f_scale = bw / 50
    bar_row(s, fx, 196, f_scale, L["flash_py"], v["flash_python_stack_mb"], f"≈{v['flash_python_stack_mb']:.0f} {u}", t["base"])
    bar_row(s, fx, 282, f_scale, L["flash_rs"], rust_mb, f"{num(L, rust_mb)} {u}", t["accent"])
    mx = fx + v["flash_free_mb"] * f_scale
    s.line(mx, 192, mx, 330, t["muted"], 1, "4 4")
    s.text(mx + 8, 352, L["flash_free"].format(v=num(L, v["flash_free_mb"], "g")), 13, t["muted"])
    s.text(rx, 148, L["ram"], 20, weight=700)
    r_scale = bw / 120
    lo, hi = v["ram_python_mb"]
    bar_row(s, rx, 196, r_scale, L["ram_py"], lo, f"{lo}–{hi} {u}", t["base"], hi)
    bar_row(s, rx, 282, r_scale, L["ram_rs"], v["ram_rust_mb"], f"≈{v['ram_rust_mb']} {u}", t["accent"])
    mx = rx + v["ram_available_mb"] * r_scale
    s.line(mx, 192, mx, 330, t["muted"], 1, "4 4")
    s.text(mx - 8, 352, L["ram_avail"].format(a=v["ram_available_mb"], t=v["ram_total_mb"]), 13, t["muted"], anchor="end")
    s.line(60, 392, 1140, 392)
    s.text(60, 424, L["dev_n1"].format(p=v["ram_python_cold_peak_mb"]), 14, t["muted"])
    s.text(60, 450, L["dev_n2"], 14, t["muted"])
    s.text(60, 474, L["dev_n3"].format(ver=ver), 14, t["muted"])
    s.text(60, 508, L["dev_src"], 14, t["muted"], mono=True)
    return s.done()


def bench_startup(d, t, L):
    b = d["sandbox"]
    rows = [
        ("zbot --version", b["rust_version_flag"]["ms"], t["accent"]),
        ("python3 -c pass", b["python_empty"]["ms"], t["base"]),
        (L["st_row"], b["python_telegram_stack"]["ms"], t["base"]),
    ]
    s = Svg(1200, 430, t, L["st_title"], L["st_desc"])
    s.text(60, 62, L["st_h"], 26, weight=700)
    s.text(60, 88, L["st_sub"], 16, t["muted"])
    x0, per = 400, 170
    lo = -1
    pos = lambda ms: x0 + per * (math.log10(ms) - lo)
    for e in range(-1, 4):
        x = x0 + per * (e - lo)
        s.line(x, 118, x, 300, t["line"])
        s.text(x, 324, f"{num(L, 10 ** e, 'g')} {L['ms']}", 13, t["muted"], anchor="middle")
    for i, (name, ms, color) in enumerate(rows):
        y = 140 + i * 56
        s.text(60, y + 24, name, 17, t["text"], mono=True)
        s.rect(x0, y, pos(ms) - x0, 34, color, 3)
        s.text(pos(ms) + 12, y + 24, f"{num(L, ms, 'g')} {L['ms']}", 19, t["text"], 700)
    s.line(60, 350, 1140, 350)
    s.text(60, 380, L["st_foot"].format(m=b["machine"], py=b["python"], tl=b["telethon"], n=b["runs"]), 14, t["muted"])
    s.text(60, 404, L["st_run"], 14, t["muted"], mono=True)
    return s.done()


def size_history(d, t, L):
    sizes = d["sizes"]
    s = Svg(1200, 420, t, L["sz_title"], L["sz_desc"])
    s.text(60, 62, L["sz_h"], 26, weight=700)
    s.text(60, 88, L["sz_sub"], 16, t["muted"])
    top, bottom = 120, 330
    per_mb = (bottom - top) / 8
    y = lambda v: bottom - v * per_mb
    for g in (0, 2, 4, 6, 8):
        s.line(110, y(g), 1140, y(g), t["line"])
        s.text(98, y(g) + 5, str(g), 13, t["muted"], anchor="end")
    s.line(110, y(8), 1140, y(8), t["muted"], 1, "6 6")
    s.text(1140, y(8) - 8, L["sz_budget"], 13, t["muted"], anchor="end")
    n = len(sizes)
    xs = [220 + i * ((1040 - 220) / max(n - 1, 1)) for i in range(n)]
    pts = [(x, y(mb(z["bytes"]))) for x, z in zip(xs, sizes)]
    s.path("M" + " L".join(f"{x:.1f} {yy:.1f}" for x, yy in pts), t["accent"], 3)
    for (x, yy), z in zip(pts, sizes):
        s.circle(x, yy, 6, t["accent"])
        s.text(x, yy - 16, f"{num(L, mb(z['bytes']))} {L['mb']}", 17, t["text"], 700, "middle")
        s.text(x, bottom + 28, f"v{z['version']}", 15, t["muted"], anchor="middle", mono=True)
    s.text(60, 392, L["sz_foot"], 14, t["muted"])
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


def arch(d, t, L):
    s = Svg(1200, 520, t, L["ar_title"], L["ar_desc"])
    s.text(60, 62, L["ar_h"], 26, weight=700)
    s.text(60, 88, L["ar_sub"], 16, t["muted"])
    w, h, y, gap, x0 = 190, 150, 140, 40, 45
    xs = [x0 + i * (w + gap) for i in range(5)]
    for x, (name, lines) in zip(xs, L["ar_cols"]):
        box(s, x, y, w, h, name, lines, name == "zbot")
    for i in range(4):
        arrow(s, xs[i] + w, y + h / 2, xs[i + 1], y + h / 2)
    zx = xs[2]
    box(s, zx, 350, w, 130, *L["ar_state"])
    arrow(s, zx + w / 2, 350, zx + w / 2, y + h)
    s.text(60, 420, L["ar_f1"], 14, t["muted"])
    s.text(60, 442, L["ar_f2"], 14, t["muted"])
    return s.done()


CHARTS = {"hero": hero, "bench-device": bench_device, "bench-startup": bench_startup, "size-history": size_history, "arch": arch}


def file_name(name, theme, lang):
    return f"{name}-{theme}.svg" if lang == "ru" else f"{name}-{theme}.{lang}.svg"


def main():
    d = json.loads(DATA.read_text(encoding="utf-8"))
    OUT.mkdir(parents=True, exist_ok=True)
    for old in OUT.glob("*.svg"):
        old.unlink()
    for lang, L in STR.items():
        for name, fn in CHARTS.items():
            for theme, colors in THEMES.items():
                (OUT / file_name(name, theme, lang)).write_text(fn(d, colors, L), encoding="utf-8")
    print(f"{len(CHARTS) * len(THEMES) * len(STR)} SVG in {OUT}")


if __name__ == "__main__":
    main()
