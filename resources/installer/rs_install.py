#!/usr/bin/env python3
"""Установка Rust-бота на Яндекс Станцию через adb.

Запуск: install.bat (Windows) или install.sh (Linux/macOS) из корня папки; этот файл лежит в resources/installer.

  py -3 rs_install.py 192.168.0.229               интерактивно
  py -3 rs_install.py 192.168.0.229 --mode migrate    перенос с Python-версии: настройки, доступы, свои звуки сохраняются
  py -3 rs_install.py 192.168.0.229 --mode clean      чистая установка: Python-бот и его данные удаляются
  py -3 rs_install.py 192.168.0.229 --worker https://имя.аккаунт.workers.dev --route-order "cf,worker,ws,tcp"
        (записывает секцию [Telegram] в config.ini на колонке, остальное в файле не трогается)
  py -3 rs_install.py 192.168.0.229 --reboot yes|no    перезагрузка колонки после установки (без ключа спрашивается, по умолчанию да)
  py -3 rs_install.py                                   без адреса: колонки в сети ищутся сами (одна найдена: подключение без вопросов)
  py -3 rs_install.py 192.168.0.229 --sounds yes|no     звуки: добавить или нет (без ключа спрашивается)
  py -3 rs_install.py 192.168.0.229 --web-remove yes    убрать веб-модуль (yapanel-web) без вопросов (без ключа предлагается, только если места мало)
  py -3 rs_install.py ChangeBotToken [192.168.0.229]    заменить токен бота и владельца (ID или @username); настройки, доступы и звуки остаются
  py -3 rs_install.py uninstall 192.168.0.229 [--purge]

Оформление: цвета и рамки, без эмодзи (консоль Windows); без терминала и при NO_COLOR цвета выключены. Подробности пишутся в logs/report-rs-install-*.txt в корне папки.
Python и Entware на колонке не трогаются. Приложение WARP (usque), если оно есть на колонке, удаляется: освобождает место под звуки.
"""
import argparse
import glob
import json
import os
import re
import socket
import shutil
import subprocess
import sys
import tempfile
import time

HERE = os.path.dirname(os.path.abspath(__file__))     # resources/installer
PKG = os.path.dirname(HERE)                            # resources (adb, bot, runtime)
ROOT = os.path.dirname(PKG)                            # корень: install.bat, logs, resources
LOGS = os.path.join(ROOT, "logs")
FAST = bool(os.environ.get("ZB_FAST"))                 # только для тестов: короткие паузы
D = "/data/opt/bot"
INIT = "/etc/init.d/S99zbot"
LOG = "/tmp/zbot.log"
ENV = dict(os.environ, ANDROID_ADB_SERVER_PORT="5039")   # свой adb-сервер, чтобы не мешать adb бота (5037)
EXE = "adb.exe" if os.name == "nt" else "adb"
DATA_FILES = ["config.ini", "allowed_users.json", "custom_actions.json", "dialog_history.json"]
# файлы Python-сборки (данные пользователя сюда не входят)
SND_SRC = os.path.join(PKG, "sounds")                   # звуки, поставляемые с установщиком (resources/sounds)
BOARD = D + "/board.json"                              # список звуков саундборда (читается ботом)
WEB_DIR = "/data/quasar/webpanel"                      # веб-управление (yapanel-web): каталог на колонке
QUASAR_SOUNDS = "/system/vendor/quasar/sounds"         # заводские озвучки Алисы
# звуки, которые нужны не только саундборду (сирена, звонок таймера, фейковый бан, звуковые темы): ставятся первыми
SND_SHARED = {"alarm_loud": "сирена", "police_warning": "сирена", "siren": "сирена", "alarm": "сирена (запасной)",
              "call_ring": "звонок таймера", "fake_ban": "фейковый бан", "call_connected": "звуковые темы", "call_ended": "звуковые темы"}
SND_HIDDEN = {"alarm", "call_connected", "call_ended", "fake_ban", "speech"}   # в саундборд по умолчанию не входят
LOW_FREE_KB = int(os.environ.get("ZB_LOW_KB") or 12288)                                    # меньше стольки свободного места после установки: предложить убрать веб-управление
SND_KEEP_FREE_KB = 2048                                # столько свободного места оставляем на флеше
PLATFORM_NAMES = {"cucumber": "Миди", "plum": "Лайт 2", "prune": "Лайт 2", "pickle": "Мини 3 Про", "bergamot": "Мини 3",
                  "yandexmidi": "Станция 2", "station-midi": "Станция 2", "station-mini2": "Мини 2",
                  "station-micro": "Лайт", "yandexmicro": "Лайт"}
PY_JUNK = ["bot.py", "site", "tgws_vendor", "adb", "bot.env", "__pycache__", "tg_bot_session*", "temp_*", "*.pyc"]
RW_BEGIN = """WAS_RO=0
if ! touch /etc/init.d/.zbot-wtest 2>/dev/null; then
  WAS_RO=1
  mount -o remount,rw / 2>&1
  touch /etc/init.d/.zbot-wtest 2>/dev/null || echo "rootfs_rw=no"
fi
rm -f /etc/init.d/.zbot-wtest 2>/dev/null
"""
RW_END = """sync
[ "$WAS_RO" = 1 ] && mount -o remount,ro / 2>&1
"""


class Stop(Exception):
    """Понятная причина остановки (текст показывается как есть)."""


def find_adb(arg=""):
    if arg:
        return arg if os.path.isfile(arg) else None
    cands = [os.path.join(PKG, "adb", EXE), os.path.join(HERE, EXE)]
    found = shutil.which("adb")
    if found:
        cands.append(found)
    for c in cands:
        if os.path.isfile(c):
            return os.path.abspath(c)
    return None


class Adb:
    def __init__(self, path, target):
        self.path, self.target = path, target

    def _run(self, args, timeout):
        kw = {"creationflags": 0x08000000} if os.name == "nt" else {}
        try:
            return subprocess.run([self.path] + args, capture_output=True, text=True, encoding="utf-8", errors="replace",
                                  timeout=timeout, env=ENV, **kw)
        except subprocess.TimeoutExpired:
            return subprocess.CompletedProcess(args, 124, "", "таймаут")
        except OSError as e:
            return subprocess.CompletedProcess(args, 127, "", "adb не запускается: %s" % e)

    def connect(self):
        r = self._run(["connect", self.target], 20)
        return "connected" in (r.stdout or "").lower()

    def shell(self, cmd, timeout=30):
        """Короткая команда без файла-скрипта (для reboot: ответа от колонки уже не будет)."""
        r = self._run(["-s", self.target, "shell", cmd], timeout)
        return r.returncode, ((r.stdout or "") + (r.stderr or "")).replace("\r", "").strip()

    def disconnect(self):
        self._run(["disconnect", self.target], 10)

    def push(self, local, remote, timeout=180):
        return self._run(["-s", self.target, "push", local, remote], timeout).returncode == 0

    def sh(self, script, timeout=60):
        """Скрипт передаётся файлом (adb.exe на Windows нестабильно передаёт переводы строк в аргументах).
        Возвращает (код возврата команды, вывод)."""
        fd, tmp = tempfile.mkstemp(prefix="zb_step_", suffix=".sh")
        with os.fdopen(fd, "wb") as f:
            f.write((script + '\necho "__rc=$?"\n').replace("\r\n", "\n").encode("utf-8"))
        try:
            if not self.push(tmp, "/tmp/zb-step.sh", 60):
                return 1, "не удалось передать скрипт на колонку"
            r = self._run(["-s", self.target, "shell", "sh /tmp/zb-step.sh; rm -f /tmp/zb-step.sh"], timeout)
        finally:
            try:
                os.remove(tmp)
            except OSError:
                pass
        out = ((r.stdout or "") + (r.stderr or "")).replace("\r", "")
        lines = out.rstrip().splitlines()
        rc = r.returncode
        if lines and lines[-1].startswith("__rc="):
            try:
                rc = int(lines[-1][5:])
            except ValueError:
                pass
            out = "\n".join(lines[:-1])
        return rc, out.strip()


PROBE = """D=%(D)s
P=/data/opt; [ -d $P ] || P=/data; [ -d $P ] || P=/
echo "free_kb=$(df -k $P 2>/dev/null | tail -n 1 | tr -s ' ' | cut -d' ' -f4)"
echo "uname_m=$(uname -m 2>/dev/null)"
echo "hostname=$(cat /etc/hostname 2>/dev/null)"
echo "has_dir=$([ -d $D ] && echo 1 || echo 0)"
echo "has_pybot=$([ -f $D/bot.py ] && echo 1 || echo 0)"
echo "has_rust=$([ -x $D/zbot ] && echo 1 || echo 0)"
for f in %(DATA)s; do echo "has_$f=$([ -f $D/$f ] && echo 1 || echo 0)"; done
J=0
for p in $D/bot.py $D/site $D/tgws_vendor $D/adb $D/bot.env; do
  [ -e "$p" ] && J=$((J + $(du -k -s "$p" 2>/dev/null | cut -f1)))
done
echo "junk_kb=$J"
echo "rust_ver=$($D/zbot --version 2>/dev/null | head -n 1)"
echo "web_kb=$([ -d %(WEB)s ] && du -sk %(WEB)s 2>/dev/null | cut -f1 || echo 0)"
echo "ar_names=$(ls -d %(SND)s/ar-* 2>/dev/null | sed 's#.*/##' | tr '\\n' ' ')"
echo "opt=$([ -d /bkupgrade/data/opt ] && echo /bkupgrade/data/opt || echo /data/opt)"
echo "init=$([ -e %(INIT)s ] && echo 1 || echo 0)"
echo "running=$([ -f /tmp/zbot-supervisor.pid ] && kill -0 $(cat /tmp/zbot-supervisor.pid) 2>/dev/null && echo 1 || echo 0)"
"""


def parse_kv(text):
    kv = {}
    for line in text.splitlines():
        if "=" in line:
            k, v = line.split("=", 1)
            kv[k.strip()] = v.strip()
    return kv


def ask(prompt, default=""):
    try:
        v = input(prompt).strip()
    except EOFError:
        v = ""
    return v or default


class Reporter:
    def __init__(self):
        self.lines = []
        self.path = os.path.join(LOGS, "report-rs-install-%s.txt" % time.strftime("%Y%m%d-%H%M%S"))

    def note(self, text):
        self.lines.append(text)

    def save(self):
        os.makedirs(LOGS, exist_ok=True)
        with open(self.path, "w", encoding="utf-8") as f:
            f.write("\n".join(self.lines) + "\n")
        return self.path


TTY = sys.stdout.isatty() and not os.environ.get("NO_COLOR")


def enable_vt():
    """Windows: включить в консоли разбор цветовых кодов (иначе вместо цвета видны символы вида `←[36m`). Не получилось: цвета выключаются."""
    global TTY
    if os.name != "nt" or not TTY:
        return
    try:
        import ctypes
        k = ctypes.windll.kernel32
        h = k.GetStdHandle(-11)
        mode = ctypes.c_uint32()
        if not k.GetConsoleMode(h, ctypes.byref(mode)) or not k.SetConsoleMode(h, mode.value | 0x0004):
            TTY = False
    except (OSError, AttributeError, ImportError):
        TTY = False
VERSION = "1.0.2"


def paint(text, code):
    return "\x1b[%sm%s\x1b[0m" % (code, text) if TTY else text


def say(msg):
    print(msg, flush=True)


def banner(title, lines=()):
    """Рамка с названием проекта и версией."""
    rows = [title] + list(lines)
    w = max(len(r) for r in rows) + 4
    say(paint("┌" + "─" * w + "┐", "96"))
    for i, r in enumerate(rows):
        say(paint("│", "96") + "  " + paint(r.ljust(w - 4), "1;97" if i == 0 else "37") + "  " + paint("│", "96"))
    say(paint("└" + "─" * w + "┘", "96"))


def step(n, total, text):
    say("")
    say(paint("▌ [%d/%d] %s" % (n, total, text), "1;96"))


def good(text):
    say("  " + paint("[ OK ]", "1;92") + " " + text)


def warn(text):
    say("  " + paint("[ !! ]", "1;93") + " " + text)


def fail(text):
    say("  " + paint("[ XX ]", "1;91") + " " + text)


def info(text):
    say("  " + paint("[ .. ]", "96") + " " + text)


def warp_remove_cmd():
    """Удаляет с колонки приложение WARP (usque): процесс, автозапуск, правило брандмауэра и каталог. Выполняется до проверки места."""
    return ("for WD in /data/opt/warp /bkupgrade/data/opt/warp; do\n"
            "  WI=/etc/init.d/S99zwarp\n"
            "  if [ -d $WD ] || [ -f $WI ]; then\n"
            "    B=$(df -k /data/opt | tail -n 1 | tr -s ' ' | cut -d' ' -f4)\n"
            "    [ -x $WI ] && $WI stop 2>/dev/null\n"
            "    [ -r $WD/fw.sh ] && sh $WD/fw.sh del 2>/dev/null\n"
            "    for P in $(pidof usque 2>/dev/null); do kill $P 2>/dev/null; done\n"
            + RW_BEGIN +
            "    rm -f $WI\n"
            + RW_END +
            "    rm -rf $WD /tmp/warp-usque.log /tmp/warp-usque.pid /tmp/warp-supervisor.pid\n"
            "    A=$(df -k /data/opt | tail -n 1 | tr -s ' ' | cut -d' ' -f4)\n"
            "    echo warp_removed=yes\n"
            "    echo warp_freed_kb=$((A - B))\n"
            "  fi\n"
            "done\n")


def local_tz_min():
    """Часовой пояс этого компьютера в минутах от UTC (колонка живёт по UTC, будильнику нужен местный пояс)."""
    try:
        return int(time.localtime().tm_gmtoff // 60)
    except (AttributeError, OSError):
        return int(-(time.altzone if time.localtime().tm_isdst > 0 else time.timezone) // 60)


def tz_cmd(minutes):
    """Дописывает utc_offset_min в [Station] config.ini, только если там его ещё нет (выбор владельца в боте важнее)."""
    m = int(minutes)
    return ("if [ -f %(D)s/config.ini ] && ! grep -q '^utc_offset_min' %(D)s/config.ini; then\n"
            "  if grep -q '^\\[Station\\]' %(D)s/config.ini; then awk '{print} /^\\[Station\\]/{print \"utc_offset_min = %(M)d\"}' %(D)s/config.ini > /tmp/zb-cfg.tz && cp /tmp/zb-cfg.tz %(D)s/config.ini; rm -f /tmp/zb-cfg.tz\n"
            "  else printf '\\n[Station]\\nutc_offset_min = %(M)d\\n' >> %(D)s/config.ini; fi\n"
            "  chmod 600 %(D)s/config.ini\nfi\n") % {"D": D, "M": m}


def make_config(ip, token, admin, tz=0):
    return ("[Station]\nip = %s\nport = 5555\nutc_offset_min = %d\n\n[TelegramBot]\ntoken = %s\nadmin_id = %s\n"
            "api_id = 37391973\napi_hash = 19b41be2db006b1be52d7f0fefa1f8ae\n\n"
            "[Telegram]\n; порядок путей: proxy, cf, worker, ws, tcp (чего нет в списке, то не используется)\n"
            "route_order = proxy, cf, worker, ws, tcp\n; свой Cloudflare Worker (Legacy WebSocket), необязательно:\n"
            "; worker_url = https://имя.аккаунт.workers.dev\n") % (ip, tz, token, admin)


def telegram_section_cmd(order, worker):
    """Команды замены секции [Telegram] в config.ini; пусто, если ничего не задано."""
    order, worker = order.strip(), worker.strip()
    if not order and not worker:
        return ""
    if any(c in order + worker for c in "'\"`$\\\n"):
        raise Stop("В порядке путей и адресе Worker недопустимые символы.")
    lines = ["[Telegram]"]
    if order:
        lines.append("route_order = " + order)
    if worker:
        lines.append("worker_url = " + worker)
    body = "\n".join(lines)
    return ("[ -f %(D)s/config.ini ] && { awk 'BEGIN{s=0} /^\\[Telegram\\]/{s=1;next} /^\\[/{s=0} s==0{print}' %(D)s/config.ini > /tmp/zb-cfg.new"
            " && printf '\\n%%s\\n' '%(B)s' >> /tmp/zb-cfg.new && cp /tmp/zb-cfg.new %(D)s/config.ini && chmod 600 %(D)s/config.ini; rm -f /tmp/zb-cfg.new; }\n") % {"D": D, "B": body}


# ---------- поиск колонок в сети ----------

def local_nets():
    """Подсети /24 этого компьютера (по его IPv4-адресам в локальных сетях)."""
    ips = set()
    try:
        with socket.socket(socket.AF_INET, socket.SOCK_DGRAM) as sk:
            sk.connect(("8.8.8.8", 80))
            ips.add(sk.getsockname()[0])
    except OSError:
        pass
    try:
        ips.update(socket.gethostbyname_ex(socket.gethostname())[2])
    except OSError:
        pass
    nets = []
    for ip in sorted(ips):
        p = ip.split(".")
        if len(p) == 4 and p[0] in ("10", "192", "172") and not ip.startswith("127."):
            n = ".".join(p[:3])
            if n not in nets:
                nets.append(n)
    return nets


def port_open(ip, port=5555, timeout=0.6):
    try:
        socket.create_connection((ip, port), timeout=timeout).close()
        return True
    except OSError:
        return False


def speaker_name(text):
    """Название модели по плате и имени хоста (как у веб-панели: платформа из device-tree). Не колонка: None."""
    t = (text or "").lower()
    if "yandex" not in t:
        return None
    for platform, name in PLATFORM_NAMES.items():
        if re.search(r"(^|[^a-z0-9])%s([^a-z0-9]|$)" % re.escape(platform), t):
            return name
    return "Яндекс Станция"


def find_speakers(adb_path, nets=None, is_open=port_open):
    """Колонки в локальных сетях: открытый порт adb 5555, затем проверка платы. Возвращает [(ip, название)]."""
    from concurrent.futures import ThreadPoolExecutor
    nets = local_nets() if nets is None else nets
    hosts = ["%s.%d" % (n, i) for n in nets for i in range(1, 255)]
    with ThreadPoolExecutor(64) as pool:
        cands = [ip for ip, ok in zip(hosts, pool.map(is_open, hosts)) if ok]

    def check(ip):
        a = Adb(adb_path, ip + ":5555")
        if not a.connect():
            return None
        rc, out = a.shell("cat /proc/device-tree/compatible 2>/dev/null | tr '\\000' ' '; echo; hostname", 10)
        name = speaker_name(out)
        if name is None:
            a.disconnect()          # не колонка (телевизор, приставка): подключение не оставляем
            return None
        return ip, name

    with ThreadPoolExecutor(8) as pool:
        return [r for r in pool.map(check, cands) if r]


def choose_speaker(found, asker=None):
    """Одна колонка: берётся без вопросов. Несколько: список, выбор цифрой или ввод IP. Нет: просьба ввести IP."""
    asker = asker or ask
    if len(found) == 1:
        ip, name = found[0]
        good("Колонка найдена: %s (%s)" % (name, ip))
        return ip
    if not found:
        warn("Колонки в сети не найдены (на колонке должна быть включена отладка по adb)")
        return asker("Адрес колонки (IP): ", "").strip()
    good("Найдено колонок: %d" % len(found))
    for i, (ip, name) in enumerate(found, 1):
        say("    %s  %s  %s" % (paint(str(i) + ".", "1;96"), name, paint("(%s)" % ip, "90")))
    while True:
        c = asker("Выберите колонку цифрой или введите IP другой колонки [1]: ", "1").strip()
        if c.isdigit() and 1 <= int(c) <= len(found):
            return found[int(c) - 1][0]
        if re.fullmatch(r"\d{1,3}(\.\d{1,3}){3}(:\d+)?", c):
            return c
        warn("Не понял: нужна цифра из списка или адрес вида 192.168.0.229")


# ---------- вопросы с подтверждением ----------

def yes(text):
    return text.strip().lower() in ("y", "yes", "д", "да")


def countdown(seconds, text):
    """Серый отсчёт на одной строке; после него строка стирается. Без терминала: одна строка без анимации."""
    tty = sys.stdout.isatty() and not FAST
    for left in range(seconds, 0, -1):
        if tty:
            sys.stdout.write("\r\x1b[2K\x1b[90m%s %d с\x1b[0m" % (text, left))
            sys.stdout.flush()
            time.sleep(1)
    if tty:
        sys.stdout.write("\r\x1b[2K")
        sys.stdout.flush()
    elif not FAST:
        say("%s (%d с)" % (text, seconds))
        time.sleep(seconds)


def confirm_twice(explain, first, second, forced=""):
    """Безвозвратное действие: пояснение, отсчёт 5 секунд, первое подтверждение, затем «точно?». Ответ по умолчанию: нет."""
    if forced in ("yes", "no"):
        return forced == "yes"
    for line in explain:
        say(line)
    countdown(5, "      Прочитайте предупреждение, подтверждение через")
    if not yes(ask(first + " (y/N): ", "n")):
        return False
    return yes(ask(second + " (y/N): ", "n"))


def parse_selection(text, total):
    """«1,2,3», «1-4,5», «1-99»: набор номеров от 1 до total. Лишнее за пределами списка отбрасывается. Ошибка: None."""
    out = set()
    for part in re.split(r"[,\s;]+", text.strip()):
        if not part:
            continue
        m = re.fullmatch(r"(\d+)(?:-(\d+))?", part)
        if not m:
            return None
        a = int(m.group(1))
        b = int(m.group(2) or a)
        if a > b:
            a, b = b, a
        out.update(range(max(a, 1), min(b, total) + 1))
    return out


# ---------- звуки ----------

def bundled_sounds():
    """[(имя, размер КБ)] из resources/sounds; speech.wav (озвучка бот создаёт сам) не ставится."""
    out = []
    for p in sorted(glob.glob(os.path.join(SND_SRC, "*.wav")), key=lambda x: os.path.basename(x).lower()):
        n = os.path.basename(p)[:-4]
        if n != "speech":
            out.append((n, (os.path.getsize(p) + 1023) // 1024))
    return out


def sound_plan(bundle, on_disk, board):
    """Что предложить поставить. `on_disk`: имена файлов на колонке. `board`: список саундборда или None (бот ещё не запускался).
    Возвращает (add, back): add: нет на колонке; back: файл уже есть, но убран из саундборда («вернуть в сандборд»)."""
    names = [n for n, _ in bundle]
    add = [n for n in names if n not in on_disk]
    back = [n for n in names if n in on_disk and board is not None and n not in board and n not in SND_HIDDEN]
    return add, back


def fit_sounds(items, free_kb, ask_fn=None, say_fn=None):
    """Места на все звуки: возвращает их же. Не хватает: нумерованный список, выбор звуков, которых не будет (1,2,3 / 1-4,5 / 1-99).
    Повторяет вопрос, пока оставшееся не влезет. items: [(имя, КБ)]."""
    ask_fn, say_fn = ask_fn or ask, say_fn or say
    room = free_kb - SND_KEEP_FREE_KB
    total = sum(k for _, k in items)
    if total <= room:
        return items
    say_fn("      Влезли не все звуки: нужно %.1f МБ, места %.1f МБ." % (total / 1024.0, max(room, 0) / 1024.0))
    for i, (n, k) in enumerate(items, 1):
        say_fn("        %2d. %s (%.1f МБ)%s" % (i, n, k / 1024.0, ("   нужен: " + SND_SHARED[n]) if n in SND_SHARED else ""))
    empty = 0
    while True:
        if empty >= 3:      # ответа нет (ввод закрыт): сами убираем самые большие мемы, нужные другим функциям звуки остаются
            left = sorted(items, key=lambda it: (it[0] in SND_SHARED, -it[1]))
            keep = list(items)
            for it in left:
                if sum(k for _, k in keep) <= room:
                    break
                keep.remove(it)
            say_fn("      Ответа нет: не помещающиеся звуки пропущены (%d из %d остаётся)." % (len(keep), len(items)))
            return keep
        sel = parse_selection(ask_fn("      Выберите звуки, которых не будет в саундборде (например 1,2,3 или 1-4,5 или 1-99): ", ""), len(items))
        empty = empty + 1 if sel == set() else 0
        if sel is None:
            say_fn("      Не понял: числа через запятую или диапазоны, например 1,3 или 2-5.")
            continue
        left = [it for i, it in enumerate(items, 1) if i not in sel]
        if sum(k for _, k in left) <= room:
            return left
        say_fn("      Всё ещё не помещается (нужно %.1f МБ, места %.1f МБ): выберите больше звуков." % (sum(k for _, k in left) / 1024.0, max(room, 0) / 1024.0))


def board_after(old, add_names):
    """Новый список саундборда: прежний плюс добавленные (без дублей, без служебных звуков)."""
    out = list(old)
    for n in add_names:
        if n not in out and n not in SND_HIDDEN:
            out.append(n)
    return out


def web_remove_cmd():
    """Убрать веб-модуль: фоновые службы, строка автозапуска, каталог. Подмены системных файлов исчезнут после перезагрузки."""
    return ("B=$(df -k /data | tail -n 1 | tr -s ' ' | cut -d' ' -f4)\n"
            "for P in $(ps | grep '[/]data/quasar/webpanel' | tr -s ' ' | sed 's/^ //' | cut -d' ' -f1); do kill $P 2>/dev/null; done\n"
            "for F in /tmp/webpanel_*.sd /tmp/webpanel_*.pid; do [ -f \"$F\" ] && kill $(cat \"$F\") 2>/dev/null; done\n"
            "RK=/data/quasar/rootkeeper.sh\n"
            "[ -f $RK ] && sed -i '/# webpanel-boot-hook/d' $RK\n"
            "if [ -f $RK.webpanel.created ] && [ -z \"$(grep -v '^#' $RK 2>/dev/null | grep -v '^[[:space:]]*$')\" ]; then rm -f $RK $RK.webpanel.created $RK.webpanel.bak; fi\n"
            + RW_BEGIN +
            "rm -f /etc/init.d/S99zwebpanel\n"
            + RW_END +
            "rm -rf %(W)s\n"
            "A=$(df -k /data | tail -n 1 | tr -s ' ' | cut -d' ' -f4)\n"
            "echo web_removed=$([ -d %(W)s ] && echo no || echo yes)\n"
            "echo web_freed_kb=$((A - B))\n") % {"W": WEB_DIR}


def resolve_ip(args):
    """Адрес не указан: колонки ищутся в сети (для --adb путь нужен заранее)."""
    if args.ip:
        return args.ip
    adb_path = find_adb(args.adb)
    if not adb_path:
        raise Stop("adb не найден. Положить adb.exe, AdbWinApi.dll и AdbWinUsbApi.dll в resources/adb (в Linux и macOS подойдёт adb из PATH) или указать путь через --adb.")
    info("Поиск колонок в локальной сети...")
    ip = choose_speaker(find_speakers(adb_path))
    if not ip:
        raise Stop("Адрес колонки не указан.")
    return ip


def install(args, rep):
    args.ip = resolve_ip(args)
    target = args.ip if ":" in args.ip else args.ip + ":5555"
    ip = target.split(":")[0]
    binary = args.binary or os.path.join(PKG, "bot", "zbot-aarch64")
    if not os.path.isfile(binary):
        raise Stop("Нет файла бота: %s (распаковать архив целиком)." % binary)
    for name in ("run_bot.sh", "S99zbot"):
        if not os.path.isfile(os.path.join(PKG, "runtime", name)):
            raise Stop("Нет файла resources/runtime/%s (распаковать архив целиком)." % name)
    adb_path = find_adb(args.adb)
    if not adb_path:
        raise Stop("adb не найден. Положить adb.exe, AdbWinApi.dll и AdbWinUsbApi.dll в resources/adb (в Linux и macOS подойдёт adb из PATH) или указать путь через --adb.")
    adb = Adb(adb_path, target)
    rep.note("adb: %s\nцель: %s\nбинарник: %s (%d байт)" % (adb_path, target, binary, os.path.getsize(binary)))
    bin_kb = (os.path.getsize(binary) + 1023) // 1024

    banner("Rust Yandex Remote  %s" % VERSION, ["Установка бота на колонку"])
    step(1, 5, "Подключение к %s" % target)
    if not adb.connect():
        raise Stop("Колонка не отвечает по adb. Проверить адрес, отладку по сети и что колонка в той же сети.")

    rc, out = adb.sh(PROBE % {"D": D, "DATA": " ".join(DATA_FILES), "INIT": INIT, "WEB": WEB_DIR, "SND": QUASAR_SOUNDS})
    rep.note("--- разведка ---\n" + out)
    kv = parse_kv(out)
    free = int(kv.get("free_kb") or 0)
    junk = int(kv.get("junk_kb") or 0)
    has_py, has_rust = kv.get("has_pybot") == "1", kv.get("has_rust") == "1"
    have_cfg = kv.get("has_config.ini") == "1"
    if kv.get("uname_m") and "aarch64" not in kv["uname_m"]:
        raise Stop("Колонка с архитектурой %s: эта сборка рассчитана на aarch64." % kv["uname_m"])
    state = "Python-бот найден (%.1f МБ)" % (junk / 1024.0) if has_py else ("Rust-бот уже установлен (%s)" % (kv.get("rust_ver") or "?") if has_rust else "бота нет")
    step(2, 5, "Проверка колонки")
    info("%s; свободно %.1f МБ" % (state[0].upper() + state[1:], free / 1024.0))

    mode = args.mode
    if not mode:
        if has_py:
            say("")
            say("  1. Перенос на Rust: настройки, доступы, свои звуки сохраняются, файлы Python-версии удаляются")
            say("  2. Чистая установка: Python-бот и ВСЕ его данные удаляются, токен вводится заново")
            say("  3. Отмена")
            c = ask("Выбор [1]: ", "1")
            mode = {"1": "migrate", "2": "clean"}.get(c)
            if not mode:
                raise Stop("Установка отменена.")
        elif has_rust:
            mode = "update"
        else:
            mode = "fresh"
    if mode == "migrate" and not has_py:
        mode = "update" if has_rust else "fresh"
    if mode == "clean" and not args.yes:
        if ask("Будет удалено всё в %s (включая config.ini и доступы). Для подтверждения ввести УДАЛИТЬ: " % D) != "УДАЛИТЬ":
            raise Stop("Установка отменена.")
    info("Режим: %s" % {"migrate": "перенос (данные сохраняются)", "clean": "чистая установка", "update": "обновление бота",
                           "fresh": "установка с нуля"}[mode])
    rep.note("режим: " + mode)

    free = offer_removals(adb, kv, args, rep, free, bin_kb + 1024)
    telegram_section_cmd(args.route_order, args.worker)  # проверка значений до любых изменений
    config_text = None
    if mode in ("clean", "fresh") or not have_cfg:
        token = args.token or ask("Токен бота (от @BotFather): ")
        admin = clean_owner(args.admin or ask("Владелец: Telegram ID (цифры) или @username: "))
        if ":" not in (token or "") or not admin:
            raise Stop("Нужны токен бота (формат 123456789:AA...) и владелец: числовой ID или @username.")
        config_text = make_config(ip, token, admin, args.tz_min if args.tz_min is not None else local_tz_min())
    need = bin_kb + 1024
    reclaim = junk if mode in ("migrate", "clean") else 0
    if free + reclaim < need:
        raise Stop("Мало места на флеше: свободно %d КБ, нужно около %d КБ." % (free + reclaim, need))

    step(3, 5, "Заливка бота (%.1f МБ)" % (bin_kb / 1024.0))
    if not adb.push(binary, "/tmp/zbot-new", 300):
        raise Stop("Заливка не удалась.")
    for name in ("run_bot.sh", "S99zbot"):
        if not adb.push(os.path.join(PKG, "runtime", name), "/tmp/zb-" + name, 60):
            raise Stop("Не удалось передать %s." % name)
    if config_text:
        fd, tmp = tempfile.mkstemp(suffix=".ini")
        with os.fdopen(fd, "wb") as f:
            f.write(config_text.encode("utf-8"))
        ok = adb.push(tmp, "/tmp/zb-config.ini", 60)
        os.remove(tmp)
        if not ok:
            raise Stop("Не удалось передать config.ini.")
    rc, out = adb.sh("chmod 755 /tmp/zbot-new; echo \"size=$(wc -c < /tmp/zbot-new)\"; /tmp/zbot-new --version 2>&1 | head -n 1")
    rep.note("--- проверка загруженного ---\n" + out)
    if "size=%d" % os.path.getsize(binary) not in out or "zbot " not in out:
        adb.sh("rm -f /tmp/zbot-new /tmp/zb-*")
        raise Stop("Загруженный бот не запускается на колонке (%s)." % out.replace("\n", " ")[:160])

    step(4, 5, "Установка: автозапуск%s" % (", очистка Python-файлов" if mode in ("migrate", "clean") else ""))
    clean_cmds = ""
    if mode == "clean":
        clean_cmds = "rm -rf %s/* 2>/dev/null\n" % D          # символьная ссылка sounds удаляется, сами звуки лежат в /data/opt/sounds
    elif mode == "migrate":
        clean_cmds = "".join("rm -rf %s/%s\n" % (D, p) for p in PY_JUNK)
    script = (
        "D=%(D)s\n[ -x %(INIT)s ] && %(INIT)s stop\n"
        "[ -f /tmp/zbot-supervisor.pid ] && kill $(cat /tmp/zbot-supervisor.pid) 2>/dev/null\n"
        "[ -f /tmp/zbot.pid ] && kill $(cat /tmp/zbot.pid) 2>/dev/null\nsleep 1\n"
        "%(WARPRM)s"
        "mkdir -p $D || exit 11\n"
        "cleanup() {\n%(clean)s}\n"
        "FREE=$(df -k $D | tail -n 1 | tr -s ' ' | cut -d' ' -f4)\n"
        "DONE=0\n"
        "if [ \"$FREE\" -lt %(need)d ] || [ %(wipe)d = 1 ]; then cleanup; DONE=1; fi\n"
        "cp /tmp/zbot-new $D/zbot.new && chmod 755 $D/zbot.new && mv -f $D/zbot.new $D/zbot || { echo copy_failed; exit 12; }\n"
        "[ \"$DONE\" = 0 ] && cleanup\n"
        "cp /tmp/zb-run_bot.sh $D/run_bot.sh && chmod 755 $D/run_bot.sh || exit 13\n"
        "[ -f /tmp/zb-config.ini ] && { cp /tmp/zb-config.ini $D/config.ini && chmod 600 $D/config.ini || exit 14; }\n"
        "%(TGSEC)s%(TZ)s"
        "OPT=$([ -d /bkupgrade/data/opt ] && echo /bkupgrade/data/opt || echo /data/opt)\n"
        "mkdir -p $OPT/sounds; [ -e $D/sounds ] || ln -s $OPT/sounds $D/sounds\n"
        "%(RWB)s"
        "mkdir -p /etc/init.d; cp /tmp/zb-S99zbot %(INIT)s && chmod 755 %(INIT)s || echo init_failed\n"
        "%(RWE)s"
        "rm -f /tmp/zbot-new /tmp/zb-run_bot.sh /tmp/zb-S99zbot /tmp/zb-config.ini\n"
        "echo \"installed=$([ -x $D/zbot ] && [ -x %(INIT)s ] && echo yes || echo no)\"\n"
        "echo \"free_after_kb=$(df -k $D | tail -n 1 | tr -s ' ' | cut -d' ' -f4)\"\n"
        "echo \"opt=$OPT\"\n"
    ) % {"D": D, "INIT": INIT, "clean": clean_cmds or ":\n", "need": need, "wipe": 1 if mode == "clean" else 0, "RWB": RW_BEGIN, "RWE": RW_END,
         "TGSEC": telegram_section_cmd(args.route_order, args.worker), "WARPRM": warp_remove_cmd(),
         "TZ": tz_cmd(args.tz_min if args.tz_min is not None else local_tz_min())}
    rc, out = adb.sh(script, 120)
    rep.note("--- установка (rc=%s) ---\n%s" % (rc, out))
    if "installed=yes" not in out:
        raise Stop("Установка не завершена: %s" % out.replace("\n", " ")[-200:])
    kv2 = parse_kv(out)
    if kv2.get("warp_removed") == "yes":
        good("Приложение WARP (usque) удалено с колонки, освобождено %.1f МБ" % (int(kv2.get("warp_freed_kb") or 0) / 1024.0))

    install_sounds(adb, args, rep, int(kv2.get("free_after_kb") or 0), kv2.get("opt") or kv.get("opt") or "/data/opt")
    offer_ffmpeg(adb, args, rep)

    step(5, 5, "Перезагрузка колонки и проверка входа в Telegram")
    reboot = args.reboot
    if not reboot:
        say("      Для дальнейшей работы бота колонку нужно перезагрузить (reboot): так он стартует с чистой системой,")
        say("      а не поверх прежней версии. Колонка вернётся через 1-2 минуты.")
        reboot = "yes" if ask("      Перезагрузить колонку сейчас? (Y/n): ", "y").lower() in ("y", "yes", "д", "да") else "no"
    rep.note("перезагрузка: " + reboot)
    ok, tail = False, ""
    if reboot == "yes":
        boot0 = boot_id(adb)
        rep.note("boot_id до перезагрузки: %s" % (boot0 or "не прочитан"))
        say("      перезагружаю колонку и жду её возвращения (до 5 минут)...")
        if not do_reboot(adb, boot0, say, rep):
            path = rep.save()
            say("колонка не перезагрузилась и не вернулась по adb. Бот установлен: перезагрузите колонку вручную (питание), он стартует сам.")
            say("Отчёт: %s" % path)
            return 1
        good("Колонка перезагрузилась и снова на связи")
        ok, tail = wait_online(adb, 150)
        if not ok and "ОШИБКА КОНФИГУРАЦИИ" not in tail:
            say("      бот не поднялся сам после перезагрузки, запускаю автозапуск вручную")
            adb.sh("%s restart" % INIT, 30)
            ok, tail = wait_online(adb, 90)
    else:
        adb.sh(": > %s; %s restart" % (LOG, INIT), 30)
        ok, tail = wait_online(adb, 150)
    rc, st = adb.sh("%s/zbot --selftest 2>&1" % D, 90)
    rep.note("--- самодиагностика zbot ---\n" + st)
    block, on = [], False
    for line in st.splitlines():
        if line.startswith(("DNS:", "возможности:", "светодиоды часов:", "maind", "ffmpeg", "zapret на колонке:", "обход DPI")):
            block.append(line.strip())
        if line.startswith("пути в Telegram"):
            on = True
            continue
        if on and line.startswith("  "):
            block.append(line.strip())
        elif on:
            break
    if block:
        info("Диагностика колонки:")
        for line in block:
            say("        " + paint(line, "90"))
    rc, mem = adb.sh("P=$(cat /tmp/zbot.pid 2>/dev/null); [ -n \"$P\" ] && grep VmRSS /proc/$P/status; free -m | head -n 2; df -k /data/opt | tail -n 1")
    rep.note("--- журнал бота ---\n%s\n--- память и флеш ---\n%s" % (tail, mem))
    path = rep.save()
    if ok:
        line = [l for l in tail.splitlines() if "Bot online as" in l][-1]
        say("")
        good(paint("Готово: %s" % line[line.find("Bot online"):], "1;92"))
        info("Свободно на флеше: %.1f МБ. Отчёт: %s" % (int(kv2.get("free_after_kb") or 0) / 1024.0, path))
        return 0
    why = "токен не задан или неверен" if "ОШИБКА КОНФИГУРАЦИИ" in tail else "бот не вышел в сеть за отведённое время (ни один путь в Telegram не открылся или токен неверен)"
    warn("Бот установлен, но вход не подтверждён: %s" % why)
    for l in tail.splitlines()[-4:]:
        say("  " + l[:150])
    say("Отчёт для разбора: %s" % path)
    return 1


def offer_removals(adb, kv, args, rep, free, need_kb=0):
    """Веб-управление (yapanel-web) предлагается убрать, когда места почти не остаётся: пояснение, отсчёт 5 с, два подтверждения.
    С ключом --yes без явного --web-remove ничего не удаляется. Возвращает свободное место после удаления, КБ."""
    forced = lambda v: v if v else ("no" if args.yes else "")
    web_kb = int(kv.get("web_kb") or 0)
    low = free - need_kb < LOW_FREE_KB
    if web_kb > 0 and (low or args.web_remove == "yes"):
        say("")
        ok = confirm_twice(
            ["      На колонке найдено веб-управление (yapanel-web): %.1f МБ в %s." % (web_kb / 1024.0, WEB_DIR),
             "      Свободного места на колонке остаётся мало (%.1f МБ). К Telegram-боту веб-управление отношения не имеет: если им не пользуются, его можно убрать." % (free / 1024.0),
             "      Удаление безвозвратно: каталог, службы и строка автозапуска будут стёрты, а подмены системных файлов (свои звуки запуска,",
             "      анимации, hosts) после перезагрузки вернутся к заводским. Вернуть веб-управление можно только установкой заново."],
            "      Убрать веб-управление с колонки?", "      Точно удалять веб-управление?", forced(args.web_remove))
        rep.note("веб-управление: %s" % ("удаление подтверждено" if ok else "оставлено"))
        if ok:
            rc, out = adb.sh(web_remove_cmd(), 60)
            rep.note("--- удаление веб-управления (rc=%s) ---\n%s" % (rc, out))
            r = parse_kv(out)
            if r.get("web_removed") == "yes":
                kb = int(r.get("web_freed_kb") or 0)
                free += max(kb, 0)
                say("      веб-управление удалено, освобождено %.1f МБ (подмены системных файлов исчезнут после перезагрузки)" % (max(kb, 0) / 1024.0))
            else:
                say("      веб-управление удалить не удалось, оставлено как есть (подробности в отчёте)")
    return free


FFMPEG_NEED_KB = 18000    # ffmpeg из Entware вместе с библиотеками: порядка 10-15 МБ, нужен запас
FFMPEG_PROBE = (
    "for p in /opt/bin/ffmpeg /data/opt/bin/ffmpeg /bkupgrade/data/opt/bin/ffmpeg; do [ -x $p ] && { echo \"ffmpeg=$p\"; break; }; done; "
    "for p in /opt/bin/opkg /data/opt/bin/opkg /bkupgrade/data/opt/bin/opkg; do [ -x $p ] && { echo \"opkg=$p\"; break; }; done; "
    "echo \"free_kb=$(df -k /opt 2>/dev/null | tail -n 1 | tr -s ' ' | cut -d' ' -f4)\""
)


def offer_ffmpeg(adb, args, rep):
    """ffmpeg на колонке нужен для голосовых сообщений на колонку и для своих звуков. Нет: объяснить, что пропадёт, и предложить поставить
    из Entware (после 10 секунд на чтение; «нет» подтверждается ещё раз). Возвращает True, если ffmpeg есть после шага."""
    rc, out = adb.sh(FFMPEG_PROBE, 30)
    kv = parse_kv(out)
    if kv.get("ffmpeg"):
        good("ffmpeg найден: %s" % kv["ffmpeg"])
        return True
    warn("На колонке не найден ffmpeg. Не будут доступны:")
    say("      • отправка голосовых сообщений на колонку (рация);")
    say("      • «Добавить звук» в саундборд и загрузка звука будильника;")
    say("      эти кнопки в боте скрываются. Остальные звуки (те, что уже на колонке) работают.")
    opkg = kv.get("opkg", "")
    if not opkg:
        info("Поставить его автоматически нельзя: на колонке нет Entware (opkg).")
        rep.note("ffmpeg: нет, opkg нет")
        return False
    free = int(kv.get("free_kb") or 0)
    if free < FFMPEG_NEED_KB:
        warn("Для ffmpeg мало места: свободно %.1f МБ, нужно около %.0f МБ." % (free / 1024.0, FFMPEG_NEED_KB / 1024.0))
        rep.note("ffmpeg: мало места (%d КБ)" % free)
        return False
    size = ""
    if args.ffmpeg != "no":
        rc, o = adb.sh("%s update >/dev/null 2>&1; %s info ffmpeg 2>/dev/null | sed -n 's/^Size: *//p' | head -n 1" % (opkg, opkg), 120)
        if o.strip().isdigit():
            size = ", сам пакет %.1f МБ" % (int(o.strip()) / 1048576.0)
    say("      ffmpeg займёт на колонке около 10-15 МБ вместе с библиотеками%s (свободно %.1f МБ)." % (size, free / 1024.0))
    if args.ffmpeg == "yes":
        want = True
    elif args.ffmpeg == "no":
        want = False
    else:
        countdown(10, "      Прочитайте, ответ через")
        want = yes(ask("      Хотите скачать его на колонку? (y/N): ", "n"))
        if not want:
            # «нет» нужно подтвердить: ответ по умолчанию тут «да, без него»; «n» возвращает к установке
            want = not yes(ask("      Точно хотите продолжить без него? (Y/n): ", "y"))
    rep.note("ffmpeg: %s" % ("ставим" if want else "пропущен"))
    if not want:
        info("ffmpeg не ставится: рация и добавление звуков будут скрыты.")
        return False
    info("Установка ffmpeg (opkg, несколько минут)...")
    rc, o = adb.sh("%s update >/dev/null 2>&1; %s install ffmpeg 2>&1 | tail -n 3" % (opkg, opkg), 900)
    rep.note("--- opkg install ffmpeg (rc=%s) ---\n%s" % (rc, o))
    rc, out = adb.sh(FFMPEG_PROBE, 30)
    path = parse_kv(out).get("ffmpeg")
    if path:
        good("ffmpeg установлен: %s" % path)
        return True
    fail("ffmpeg не установился: %s" % (o.strip().replace("\n", " ")[-160:] or "нет вывода opkg"))
    return False


def install_sounds(adb, args, rep, free_kb, opt):
    """Звуки: предложить добавить недостающие и вернуть в саундборд убранные; места мало: выбрать, каких не будет."""
    bundle = bundled_sounds()
    if not bundle:
        rep.note("звуки: каталог resources/sounds пуст или отсутствует")
        return
    sdir = opt + "/sounds"
    rc, out = adb.sh("ls %s 2>/dev/null | sed -n 's/\\.[wW][aA][vV]$//p'; echo '@@'; cat %s 2>/dev/null; echo" % (sdir, BOARD), 30)
    head, _, tail = out.partition("@@")
    on_disk = [l.strip() for l in head.splitlines() if l.strip()]
    board = None
    try:
        v = json.loads(tail.strip()) if tail.strip() else None
        board = [x for x in v if isinstance(x, str)] if isinstance(v, list) else None
    except ValueError:
        board = None
    add, back = sound_plan(bundle, on_disk, board)
    rep.note("звуки: на колонке %d, в саундборде %s, предлагается добавить %d, вернуть в саундборд %d" % (len(on_disk), "?" if board is None else len(board), len(add), len(back)))
    if not add and not back:
        return
    size = dict(bundle)
    mode = args.sounds or ("yes" if args.yes else "")
    chosen_add, chosen_back = [], []
    if add:
        # порядок: сначала звуки, нужные другим функциям (сирена, таймер), потом мемы
        items = sorted([(n, size[n]) for n in add], key=lambda it: (it[0] not in SND_SHARED, it[0].lower()))
        say("")
        if mode == "yes":
            go = True
        elif mode == "no":
            go = False
        else:
            say("      Добавить звуки на колонку? Будет добавлено:")
            gone_before = board is not None
            for n, k in items:
                say("        %s (%.1f МБ)%s" % (n, k / 1024.0, "  (вернуть на колонку)" if gone_before and n in on_disk else ""))
            go = yes(ask("      Добавить? (Y/n): ", "y"))
        if go:
            chosen_add = fit_sounds(items, free_kb)
    if back:
        if mode == "yes":
            go = True
        elif mode == "no":
            go = False
        else:
            say("")
            say("      Эти звуки уже есть на колонке, но убраны из саундборда:")
            for n in back:
                say("        %s (вернуть в сандборд)" % n)
            go = yes(ask("      Вернуть в саундборд? (Y/n): ", "y"))
        if go:
            chosen_back = list(back)
    pushed = []
    for n, k in chosen_add:
        if adb.push(os.path.join(SND_SRC, n + ".wav"), "%s/%s.wav" % (sdir, n), 120):
            pushed.append(n)
        else:
            say("      звук %s залить не удалось" % n)
    if chosen_add:
        say("      звуков добавлено: %d из %d" % (len(pushed), len(chosen_add)))
    # саундборд правится только если бот уже вёл свой список; иначе при первом запуске он построит его из файлов сам
    if board is not None and (pushed or chosen_back):
        new = board_after(board, pushed + chosen_back)
        fd, tmp = tempfile.mkstemp(suffix=".json")
        with os.fdopen(fd, "wb") as f:
            f.write(json.dumps(new, ensure_ascii=False).encode("utf-8"))
        ok = adb.push(tmp, "/tmp/zb-board.json", 30)
        os.remove(tmp)
        if ok:
            adb.sh("cp /tmp/zb-board.json %s && chmod 600 %s; rm -f /tmp/zb-board.json" % (BOARD, BOARD), 20)
        if chosen_back:
            say("      возвращено в саундборд: %d" % len(chosen_back))
    rep.note("звуки: залито %s; возвращено в саундборд %s" % (pushed, chosen_back))


def wait_online(adb, limit):
    """Ждёт строку `Bot online as` в журнале бота. Возвращает (успех, хвост журнала)."""
    tail = ""
    t0 = time.time()
    while time.time() - t0 < limit:
        time.sleep(0.2 if FAST else 4)
        rc, tail = adb.sh("tail -n 40 %s 2>/dev/null" % LOG, 20)
        if "Bot online as" in tail:
            return True, tail
        if "ОШИБКА КОНФИГУРАЦИИ" in tail:
            break
    return False, tail


def boot_id(adb):
    """Идентификатор текущей загрузки колонки: меняется при каждой перезагрузке (так видно возвращение, даже если обрыв связи пропущен)."""
    rc, out = adb.shell("cat /proc/sys/kernel/random/boot_id", 10)
    out = out.strip()
    return out if rc == 0 and len(out) >= 8 and " " not in out else ""


def wait_new_boot(adb, boot0, limit):
    """Ждёт новую загрузку: сменился boot_id. Если прежний не прочитан: сначала обрыв связи, потом успешный ответ."""
    step = 0.2 if FAST else 4
    t0 = time.time()
    went_down = False
    while time.time() - t0 < limit:
        time.sleep(step)
        cur = boot_id(adb)
        if cur and boot0 and cur != boot0:
            return True
        if cur and not boot0 and went_down:
            return True
        if not cur:
            went_down = True
            adb.disconnect()      # устаревший сеанс после перезагрузки сам не восстанавливается
            adb.connect()
    return False


def do_reboot(adb, boot0, say, rep):
    """Перезагрузка несколькими способами по очереди; затем ожидание новой загрузки. Ручная перезагрузка тоже засчитывается."""
    for cmd in ("sync; reboot -f", "sync; reboot", "sync; busybox reboot -f", "sync; echo b > /proc/sysrq-trigger"):
        rep.note("перезагрузка: %s" % cmd)
        adb.shell(cmd, 12)     # ответа обычно нет: колонка уходит
        if wait_new_boot(adb, boot0, 3 if FAST else 30):
            return True
    say("      команда reboot не сработала. Перезагрузите колонку вручную (питание) или голосом; жду до 5 минут...")
    return wait_new_boot(adb, boot0, 8 if FAST else 300)


def patch_config(text, token, admin):
    """В config.ini меняются только token и admin_id в [TelegramBot]; всё остальное остаётся как было. Нет секции или ключа: добавляются."""
    out, sec, seen = [], "", set()
    for line in text.splitlines():
        m = re.match(r"\s*\[([^\]]+)\]", line)
        if m:
            if sec == "telegrambot":
                out.extend(["%s = %s" % (k, v) for k, v in (("token", token), ("admin_id", admin)) if k not in seen])
                seen.update(("token", "admin_id"))
            sec = m.group(1).strip().lower()
        elif sec == "telegrambot":
            key = line.split("=", 1)[0].strip().lower() if "=" in line else ""
            if key in ("token", "admin_id"):
                out.append("%s = %s" % (key, token if key == "token" else admin))
                seen.add(key)
                continue
        out.append(line)
    if sec == "telegrambot":
        out.extend(["%s = %s" % (k, v) for k, v in (("token", token), ("admin_id", admin)) if k not in seen])
    elif not seen:
        out.extend(["", "[TelegramBot]", "token = %s" % token, "admin_id = %s" % admin])
    return "\n".join(out).rstrip("\n") + "\n"


TOKEN_RE = re.compile(r"\d{6,}:[A-Za-z0-9_-]{30,}")
OWNER_RE = re.compile(r"\d{1,15}|@?[A-Za-z][A-Za-z0-9_]{4,31}")


def clean_owner(text):
    """Владелец: числовой ID либо @username (в config.ini пишется как есть, имя с @). Не подошло: пустая строка."""
    t = text.strip()
    t = re.sub(r"^https?://t\.me/", "", t)
    if not OWNER_RE.fullmatch(t):
        return ""
    return t if t.isdigit() else "@" + t.lstrip("@")


def ask_bot_and_owner(args):
    """Токен бота и владелец (ID или @username) с проверкой формата."""
    token = args.token or ask("  Токен бота (от @BotFather): ")
    while not TOKEN_RE.fullmatch(token):
        if args.token:
            raise Stop("Токен не похож на токен бота (формат 123456789:AA...).")
        warn("Токен не похож на токен бота (формат 123456789:AA...)")
        token = ask("  Токен бота (от @BotFather): ")
    admin = clean_owner(args.admin or ask("  Владелец: Telegram ID (цифры) или @username: "))
    while not admin:
        if args.admin:
            raise Stop("Владелец: нужен числовой ID или @username (5-32 знака: буквы, цифры, _).")
        warn("Не похоже ни на ID, ни на @username (ID узнать можно у @userinfobot)")
        admin = clean_owner(ask("  Владелец: Telegram ID (цифры) или @username: "))
    return token, admin


def change_pc(args, rep, pc_dir):
    """ChangeBotToken для бота, установленного на компьютере (вариант «связь с ПК»)."""
    banner("Rust Yandex Remote  %s" % VERSION, ["ChangeBotToken: новый бот и владелец (бот на этом компьютере)"])
    cfg_path = os.path.join(pc_dir, "config.ini")
    step(1, 2, "Новые данные бота")
    token, admin = ask_bot_and_owner(args)
    with open(cfg_path, encoding="utf-8") as f:
        new_cfg = patch_config(f.read(), token, admin)
    with open(cfg_path, "w", encoding="utf-8", newline="\n") as f:
        f.write(new_cfg)
    for name in ("updates_state.json", "panels.json"):
        try:
            os.remove(os.path.join(pc_dir, name))
        except OSError:
            pass
    good("Токен и владелец записаны в %s" % cfg_path)
    step(2, 2, "Перезапуск бота")
    if os.name == "nt":
        subprocess.run(["taskkill", "/f", "/im", "zbot.exe"], capture_output=True)
    else:
        subprocess.run(["pkill", "-x", "zbot"], capture_output=True)
    info("Процесс бота остановлен: скрипт запуска поднимет его заново через 10 секунд. Если бот не запущен, запустите start.bat / start.sh.")
    info("Затем напишите боту /start.")
    rep.save()
    return 0


def reinstall(args, rep):
    """Заново указать бота (токен) и владельца: остальные настройки, доступы и звуки не трогаются."""
    pc_dir = args.dir or pc_default_dir()
    if os.path.isfile(os.path.join(pc_dir, "config.ini")):
        if args.pc or (sys.stdin.isatty() and not args.ip and not args.token and ask("  Бот установлен и на этом компьютере (%s). Менять его? (Y/n): " % pc_dir, "y").lower() in ("y", "yes", "д", "да", "")):
            return change_pc(args, rep, pc_dir)
    elif args.pc:
        raise Stop("Бот на этом компьютере не найден: нет %s" % os.path.join(pc_dir, "config.ini"))
    args.ip = resolve_ip(args)
    target = args.ip if ":" in args.ip else args.ip + ":5555"
    adb_path = find_adb(args.adb)
    if not adb_path:
        raise Stop("adb не найден.")
    adb = Adb(adb_path, target)
    banner("Rust Yandex Remote  %s" % VERSION, ["ChangeBotToken: новый бот и владелец"])
    step(1, 3, "Подключение к %s" % target)
    if not adb.connect():
        raise Stop("Колонка не отвечает по adb. Проверить адрес, отладку по сети и что колонка в той же сети.")
    rc, cur = adb.sh("[ -x %s/zbot ] && echo has_bot; cat %s/config.ini 2>/dev/null" % (D, D), 30)
    if "has_bot" not in cur:
        raise Stop("Бота на колонке нет: сначала обычная установка (install.bat / install.sh).")
    cfg_text = cur.replace("has_bot\n", "", 1)
    good("Бот найден на колонке")
    step(2, 3, "Новые данные бота")
    token = args.token or ask("  Токен бота (от @BotFather): ")
    while not TOKEN_RE.fullmatch(token):
        if args.token:
            raise Stop("Токен не похож на токен бота (формат 123456789:AA...).")
        warn("Токен не похож на токен бота (формат 123456789:AA...)")
        token = ask("  Токен бота (от @BotFather): ")
    admin = clean_owner(args.admin or ask("  Владелец: Telegram ID (цифры) или @username: "))
    while not admin:
        if args.admin:
            raise Stop("Владелец: нужен числовой ID или @username (5-32 знака: буквы, цифры, _).")
        warn("Не похоже ни на ID, ни на @username (ID узнать можно у @userinfobot)")
        admin = clean_owner(ask("  Владелец: Telegram ID (цифры) или @username: "))
    new_cfg = patch_config(cfg_text, token, admin)
    fd, tmp = tempfile.mkstemp(suffix=".ini")
    with os.fdopen(fd, "wb") as f:
        f.write(new_cfg.encode("utf-8"))
    ok = adb.push(tmp, "/tmp/zb-config.ini", 60)
    os.remove(tmp)
    if not ok:
        raise Stop("Не удалось передать config.ini.")
    step(3, 3, "Запись и перезапуск бота")
    rc, out = adb.sh("cp /tmp/zb-config.ini %(D)s/config.ini && chmod 600 %(D)s/config.ini && echo cfg_ok; rm -f /tmp/zb-config.ini "
                     "%(D)s/updates_state.json %(D)s/panels.json; : > %(L)s; %(I)s restart" % {"D": D, "L": LOG, "I": INIT}, 60)
    rep.note("--- reinstall (rc=%s) ---\n%s" % (rc, out))
    if "cfg_ok" not in out:
        raise Stop("Не удалось записать config.ini: %s" % out.replace("\n", " ")[-200:])
    good("Токен и владелец записаны, старое состояние обновлений и прежняя панель сброшены")
    ok, tail = wait_online(adb, 150)
    path = rep.save()
    if ok:
        line = [l for l in tail.splitlines() if "Bot online as" in l][-1]
        say("")
        good(paint("Готово: %s" % line[line.find("Bot online"):], "1;92"))
        info("Напишите боту /start. Отчёт: %s" % path)
        return 0
    warn("Бот перезапущен, но вход не подтверждён: %s" % ("токен неверен" if "ОШИБКА КОНФИГУРАЦИИ" in tail else "ни один путь в Telegram не открылся"))
    for l in tail.splitlines()[-4:]:
        say("  " + l[:150])
    say("Отчёт для разбора: %s" % path)
    return 1


def remove_speaker_bot(adb, purge):
    """Остановить бота на колонке и убрать автозапуск. Настройки, доступы и звуки остаются, если не `purge`. True: автозапуска больше нет."""
    rm = "rm -rf %s\n" % D if purge else "rm -f %s/zbot %s/run_bot.sh\n" % (D, D)
    script = ("[ -x %(I)s ] && %(I)s stop\n[ -f /tmp/zbot.pid ] && kill $(cat /tmp/zbot.pid) 2>/dev/null\n%(rm)s%(B)srm -f %(I)s\n%(E)s"
              "echo left=$([ -e %(I)s ] && echo yes || echo no)\n") % {"I": INIT, "rm": rm, "B": RW_BEGIN, "E": RW_END}
    rc, out = adb.sh(script, 60)
    return "left=no" in out, out


def uninstall(args, rep):
    target = args.ip if ":" in args.ip else args.ip + ":5555"
    adb_path = find_adb(args.adb)
    if not adb_path:
        raise Stop("adb не найден.")
    adb = Adb(adb_path, target)
    if not adb.connect():
        raise Stop("Колонка не отвечает по adb.")
    purge = args.purge or ask("Удалить также настройки, токен и доступы? (y/N): ", "n").lower() in ("y", "yes", "д", "да")
    gone, out = remove_speaker_bot(adb, purge)
    rep.note(out)
    if not gone:
        raise Stop("Автозапуск не удалён: %s" % out[-200:])
    good("Бот удалён с колонки%s" % (" вместе с данными" if purge else " (config.ini, доступы и звуки сохранены)"))
    return 0


# ---------- вариант 2: связь с ПК (бот работает на компьютере, колонка управляется по adb) ----------

def pc_binary_name():
    return "zbot-windows-x64.exe" if os.name == "nt" else "zbot-linux-x64"


def pc_default_dir():
    if os.name == "nt":
        return os.path.join(os.environ.get("LOCALAPPDATA") or os.path.expanduser("~"), "RustYandexRemote")
    return os.path.join(os.path.expanduser("~"), "RustYandexRemote")


START_BAT = """@echo off\r
chcp 65001 >nul\r
title RustYandexRemote\r
cd /d "%~dp0"\r
set ZBOT_DIR=%~dp0\r
:loop\r
zbot.exe >> zbot.log 2>&1\r
timeout /t 10 /nobreak >nul\r
goto loop\r
"""
STOP_BAT = """@echo off\r
taskkill /f /fi "WINDOWTITLE eq RustYandexRemote*" >nul 2>nul\r
taskkill /f /im zbot.exe >nul 2>nul\r
echo Бот остановлен.\r
pause\r
"""
START_SH = """#!/bin/sh
# Бот на этом компьютере: перезапускается, если вышел (смена токена, обрыв, перезагрузка колонки)
cd "$(dirname "$0")" || exit 1
export ZBOT_DIR="$(pwd)"
while true; do
  ./zbot >> zbot.log 2>&1
  sleep 10
done
"""
STOP_SH = """#!/bin/sh
pkill -f "$(dirname "$0")/start.sh" 2>/dev/null
pkill -x zbot 2>/dev/null
echo "Бот остановлен."
"""
HIDDEN_VBS = 'CreateObject("Wscript.Shell").Run """" & "%s" & """", 0, False\r\n'


def pc_autostart(dest, rep):
    """Автозапуск при входе в систему. Windows: ярлык-скрипт в папке «Автозагрузка»; Linux: запись в ~/.config/autostart."""
    try:
        if os.name == "nt":
            folder = os.path.join(os.environ.get("APPDATA", ""), "Microsoft", "Windows", "Start Menu", "Programs", "Startup")
            os.makedirs(folder, exist_ok=True)
            vbs = os.path.join(folder, "RustYandexRemote.vbs")
            with open(vbs, "w", encoding="utf-8", newline="") as f:
                f.write(HIDDEN_VBS % os.path.join(dest, "start.bat"))
            return vbs
        folder = os.path.join(os.path.expanduser("~"), ".config", "autostart")
        os.makedirs(folder, exist_ok=True)
        entry = os.path.join(folder, "rust-yandex-remote.desktop")
        with open(entry, "w", encoding="utf-8") as f:
            f.write("[Desktop Entry]\nType=Application\nName=Rust Yandex Remote\nExec=sh %s\nTerminal=false\n" % os.path.join(dest, "start.sh"))
        return entry
    except OSError as e:
        rep.note("автозапуск не создан: %s" % e)
        return ""


def pc_install(args, rep):
    """Вариант 2: бот ставится на этот компьютер и управляет колонкой по adb. На колонке остаются скрипты и звуки."""
    banner("Rust Yandex Remote  %s" % VERSION, ["Установка: связь с ПК (бот работает на этом компьютере)"])
    binary = args.pc_binary or os.path.join(PKG, "pc", pc_binary_name())
    if not os.path.isfile(binary):
        raise Stop("Нет файла бота для этого компьютера: %s (распаковать архив целиком; поддерживаются Windows и Linux x64)." % binary)
    step(1, 5, "Подключение к колонке")
    args.ip = resolve_ip(args)
    target = args.ip if ":" in args.ip else args.ip + ":5555"
    adb_path = find_adb(args.adb)
    if not adb_path:
        raise Stop("adb не найден. Положить adb.exe, AdbWinApi.dll и AdbWinUsbApi.dll в resources/adb (в Linux и macOS подойдёт adb из PATH) или указать путь через --adb.")
    adb = Adb(adb_path, target)
    rep.note("режим: связь с ПК\nadb: %s\nцель: %s\nбинарник: %s" % (adb_path, target, binary))
    if not adb.connect():
        raise Stop("Колонка не отвечает по adb. Проверить адрес, отладку по сети и что колонка в той же сети.")
    good("Колонка на связи: %s" % target)

    step(2, 5, "Проверка колонки")
    rc, out = adb.sh(PROBE % {"D": D, "DATA": " ".join(DATA_FILES), "INIT": INIT, "WEB": WEB_DIR, "SND": QUASAR_SOUNDS})
    rep.note("--- разведка ---\n" + out)
    kv = parse_kv(out)
    free = int(kv.get("free_kb") or 0)
    opt = kv.get("opt") or "/data/opt"
    info("Свободно на колонке %.1f МБ; скрипты и звуки: %s" % (free / 1024.0, opt))
    if kv.get("has_rust") == "1" or kv.get("has_pybot") == "1":
        warn("На колонке уже стоит бот. С одним токеном два бота работать не могут (Telegram разорвёт одно из соединений).")
        say("      Бот на колонке будет остановлен и убран из автозапуска. Настройки, доступы и звуки на колонке останутся.")
        if args.yes or yes(ask("      Остановить бота на колонке? (Y/n): ", "y")):
            gone, o = remove_speaker_bot(adb, False)
            rep.note("--- бот на колонке убран ---\n" + o)
            if not gone:
                raise Stop("Автозапуск бота на колонке не удалён: %s" % o[-200:])
            good("Бот на колонке остановлен, автозапуск убран")
        else:
            warn("Бот на колонке оставлен: используйте другой токен для компьютера, иначе будет конфликт.")

    step(3, 5, "Звуки на колонке и ffmpeg на компьютере")
    install_sounds(adb, args, rep, free, opt)
    ff = shutil.which("ffmpeg") or shutil.which("ffmpeg.exe")
    if ff:
        good("ffmpeg на компьютере найден: %s" % ff)
    else:
        warn("На компьютере не найден ffmpeg. Не будут доступны: отправка голосовых на колонку (рация) и «Добавить звук» с перекодированием.")
        say("      Чтобы они заработали: скачать ffmpeg и положить ffmpeg.exe (ffmpeg) в папку с ботом либо добавить в PATH.")

    step(4, 5, "Установка на этот компьютер")
    dest = args.dir or ask("  Папка установки [%s]: " % pc_default_dir(), pc_default_dir()) or pc_default_dir()
    token = args.token or ask("  Токен бота (от @BotFather): ")
    while not TOKEN_RE.fullmatch(token):
        if args.token:
            raise Stop("Токен не похож на токен бота (формат 123456789:AA...).")
        warn("Токен не похож на токен бота (формат 123456789:AA...)")
        token = ask("  Токен бота (от @BotFather): ")
    admin = clean_owner(args.admin or ask("  Владелец: Telegram ID (цифры) или @username: "))
    while not admin:
        if args.admin:
            raise Stop("Владелец: нужен числовой ID или @username (5-32 знака: буквы, цифры, _).")
        warn("Не похоже ни на ID, ни на @username")
        admin = clean_owner(ask("  Владелец: Telegram ID (цифры) или @username: "))
    os.makedirs(dest, exist_ok=True)
    exe = "zbot.exe" if os.name == "nt" else "zbot"
    shutil.copyfile(binary, os.path.join(dest, exe))
    if os.name != "nt":
        os.chmod(os.path.join(dest, exe), 0o755)
    adb_src = os.path.dirname(adb_path) if os.path.isfile(adb_path) and os.path.dirname(adb_path).startswith(PKG) else ""
    if adb_src:
        shutil.copytree(adb_src, os.path.join(dest, "adb"), dirs_exist_ok=True)
    cfg_path = os.path.join(dest, "config.ini")
    if os.path.isfile(cfg_path):
        with open(cfg_path, encoding="utf-8") as f:
            cfg = patch_config(f.read(), token, admin)
    else:
        cfg = make_config(args.ip.split(":")[0], token, admin, args.tz_min if args.tz_min is not None else local_tz_min()).replace("port = 5555\n", "port = %s\nmode = adb\n" % (target.split(":")[1]), 1)
    if "mode = adb" not in cfg:
        cfg = cfg.replace("[Station]\n", "[Station]\nmode = adb\n", 1)
    with open(cfg_path, "w", encoding="utf-8", newline="\n") as f:
        f.write(cfg)
    for name, body, nl in (("start.bat", START_BAT, "") , ("stop.bat", STOP_BAT, ""), ("start.sh", START_SH, "\n"), ("stop.sh", STOP_SH, "\n")):
        with open(os.path.join(dest, name), "w", encoding="utf-8", newline="") as f:
            f.write(body)
        if name.endswith(".sh") and os.name != "nt":
            os.chmod(os.path.join(dest, name), 0o755)
    good("Бот установлен в %s" % dest)
    start_cmd = os.path.join(dest, "start.bat" if os.name == "nt" else "start.sh")
    if args.autostart == "yes" or (not args.autostart and yes(ask("  Запускать бота при входе в систему? (y/N): ", "n"))):
        a = pc_autostart(dest, rep)
        if a:
            good("Автозапуск создан: %s" % a)
        else:
            warn("Автозапуск создать не удалось; запускайте %s вручную" % start_cmd)

    step(5, 5, "Проверка и запуск")
    env = dict(os.environ, ZBOT_DIR=dest)
    exe_path = os.path.join(dest, exe)
    try:
        r = subprocess.run([exe_path, "--selftest"], capture_output=True, text=True, timeout=90, env=env, cwd=dest)
        report = (r.stdout or "") + (r.stderr or "")
    except (OSError, subprocess.SubprocessError) as e:
        report = "самодиагностика не запустилась: %s" % e
    rep.note("--- самодиагностика (ПК) ---\n" + report)
    for line in report.splitlines():
        if line.startswith(("режим:", "модель:", "возможности:", "maind", "ffmpeg", "пути в Telegram", "  Cloudflare", "  WebSocket", "  прямое", "DNS:", "владелец:")):
            say("      " + paint(line, "90"))
    if "ОШИБКА" in report:
        warn("Самодиагностика нашла проблему (см. строки выше). Бот установлен, но связь с колонкой не работает.")
    if args.start == "yes" or (not args.start and yes(ask("  Запустить бота сейчас? (Y/n): ", "y"))):
        log_file = os.path.join(dest, "zbot.log")
        try:
            os.remove(log_file)
        except OSError:
            pass
        if os.name == "nt":
            subprocess.Popen(["cmd", "/c", "start", "", "/min", os.path.join(dest, "start.bat")], cwd=dest)
        else:
            subprocess.Popen(["sh", os.path.join(dest, "start.sh")], cwd=dest, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, start_new_session=True)
        online = ""
        for _ in range(1 if FAST else 40):
            time.sleep(0.2 if FAST else 4)
            try:
                with open(log_file, encoding="utf-8", errors="replace") as f:
                    tail = f.read()[-4000:]
            except OSError:
                continue
            if "Bot online as" in tail:
                online = [l for l in tail.splitlines() if "Bot online as" in l][-1]
                break
            if "ОШИБКА" in tail:
                break
        if online:
            good(paint("Готово: %s" % online[online.find("Bot online"):], "1;92"))
        else:
            warn("Бот запущен, но вход в Telegram пока не подтверждён. Журнал: %s" % log_file)
    info("Запуск вручную: %s; остановка: %s" % (start_cmd, os.path.join(dest, "stop.bat" if os.name == "nt" else "stop.sh")))
    path = rep.save()
    info("Отчёт: %s" % path)
    return 0


def choose_variant():
    """Первый вопрос установщика: где будет работать бот. Возвращает 1 (на колонке) или 2 (связь с ПК)."""
    say("")
    say("  " + paint("[1]", "1;96") + " Установить бота на колонку  (бот работает на самой колонке, компьютер после установки не нужен)")
    say("  " + paint("[2]", "1;96") + " Связь с ПК                  (бот работает на этом компьютере и управляет колонкой по adb)")
    while True:
        a = ask("  Выбор [1]: ", "1").strip()
        if a in ("1", "2"):
            return int(a)
        warn("Нужна цифра 1 или 2")


def main(argv=None):
    enable_vt()       # до первого вывода с цветом: окно выбора варианта печатается раньше остального кода
    ap = argparse.ArgumentParser(add_help=True)
    ap.add_argument("cmd_or_ip", nargs="?", default="")
    ap.add_argument("ip2", nargs="?")
    ap.add_argument("--mode", choices=["migrate", "clean"])
    ap.add_argument("--yes", action="store_true")
    ap.add_argument("--token", default="")
    ap.add_argument("--admin", default="")
    ap.add_argument("--adb", default="")
    ap.add_argument("--binary", default="")
    ap.add_argument("--purge", action="store_true")
    ap.add_argument("--sounds", choices=["yes", "no"], default="", help="добавить звуки на колонку (без ключа спрашивается)")
    ap.add_argument("--ffmpeg", choices=["yes", "no"], default="", help="поставить ffmpeg на колонку, если его нет (без ключа спрашивается)")
    ap.add_argument("--web-remove", choices=["yes", "no"], default="", help="убрать веб-управление yapanel-web с колонки (без ключа спрашивается дважды)")
    ap.add_argument("--reboot", choices=["yes", "no"], default="", help="перезагрузить колонку после установки (без ключа спрашивается)")
    ap.add_argument("--tz-min", type=int, default=None, help="часовой пояс владельца в минутах от UTC (по умолчанию как на этом компьютере)")
    ap.add_argument("--worker", default="", help="адрес своего Cloudflare Worker (Legacy WebSocket)")
    ap.add_argument("--route-order", default="", help="порядок путей: proxy, cf, worker, ws, tcp")
    ap.add_argument("--pc", action="store_true", help="ChangeBotToken: менять бота, установленного на этом компьютере")
    ap.add_argument("--pc-binary", default="", help="бот для компьютера (по умолчанию resources/pc/...)")
    ap.add_argument("--dir", default="", help="папка установки бота на компьютер (вариант «связь с ПК»)")
    ap.add_argument("--autostart", choices=["yes", "no"], default="", help="автозапуск бота на компьютере (без ключа спрашивается)")
    ap.add_argument("--start", choices=["yes", "no"], default="", help="запустить бота на компьютере после установки (без ключа спрашивается)")
    a = ap.parse_args(argv)
    if a.cmd_or_ip == "uninstall":
        a.ip = a.ip2 or "192.168.0.229"
        fn = uninstall
    elif a.cmd_or_ip.lower() in ("changebottoken", "change-bot-token", "reinstall"):
        a.ip = a.ip2 or ""
        fn = reinstall
    elif a.cmd_or_ip.lower() in ("pc", "связь-с-пк"):
        a.ip = a.ip2 or ""
        fn = pc_install
    else:
        a.ip = a.cmd_or_ip
        fn = install
        if not a.cmd_or_ip and sys.stdin.isatty() and not a.yes and not a.token:
            banner("Rust Yandex Remote  %s" % VERSION, ["Установка"])
            if choose_variant() == 2:
                fn = pc_install
    rep = Reporter()
    try:
        return fn(a, rep)
    except Stop as e:
        say(str(e))
        rep.note("ОСТАНОВКА: %s" % e)
        say("Отчёт: %s" % rep.save())
        return 1
    except KeyboardInterrupt:
        say("Прервано.")
        return 130


if __name__ == "__main__":
    sys.exit(main())
