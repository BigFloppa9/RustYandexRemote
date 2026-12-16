#!/bin/sh
# meta name: Перезагрузка роутера
# meta version: 1.0.0
# meta description: Перезагружает роутер TP-Link Archer AX23 через веб-панель. Нужен python3 из Entware.
# meta words: перезагрузи роутер, перезапусти роутер
# meta silence: yes
# meta confirm: no
# cfg IP | text | 192.168.0.1 | Адрес роутера
# cfg USER | text | | Логин веб-панели; пусто = вход только по паролю
# cfg PASS | secret | | Пароль веб-панели
# cfg TEST | bool | no | Только проверить вход, не перезагружать

ROUTER_IP=${CFG_IP:-192.168.0.1}
ROUTER_USER=${CFG_USER:-}
ROUTER_PASS=${CFG_PASS:-}
MODE=reboot
[ "${CFG_TEST:-0}" = 1 ] && MODE=test

case "$ROUTER_IP" in
    ""|*[!0-9A-Za-z.:-]*) echo "Странный адрес роутера: $ROUTER_IP"; exit 1 ;;
esac
if [ -z "$ROUTER_PASS" ]; then
    echo "Пароль роутера не задан. Впиши его в «Конфиг модуля»."
    exit 1
fi

PYBIN=""
for p in /opt/bin/python3 /data/opt/bin/python3 /bkupgrade/data/opt/bin/python3; do
    [ -x "$p" ] && { PYBIN=$p; break; }
done
[ -n "$PYBIN" ] || PYBIN=$(command -v python3 2>/dev/null)
if [ -z "$PYBIN" ]; then
    echo "Не могу: на колонке нет python3, он нужен для шифрованного входа в панель TP-Link."
    echo "Поставь Entware-пакет: opkg install python3"
    exit 1
fi
if ! "$PYBIN" -c 'import hashlib, hmac, json, base64, urllib.request' 2>/dev/null; then
    echo "В $PYBIN не хватает модулей (hashlib/urllib). Поставь полный пакет: opkg install python3"
    exit 1
fi

LOCK=/tmp/router_reboot.pid
PY=/tmp/router_reboot_helper.py
OUT=/tmp/router_reboot.out
if [ -f "$LOCK" ] && kill -0 "$(cat "$LOCK")" 2>/dev/null; then
    echo "Уже выполняется (PID $(cat "$LOCK"))."
    exit 0
fi
echo $$ > "$LOCK"
trap 'rm -f "$LOCK" "$PY" "$OUT"' EXIT

cat > "$PY" <<'PYEOF'
import os, sys, json, hmac, base64, hashlib, urllib.request, urllib.error
from urllib.parse import quote, urlencode

HOST = os.environ.get("RR_HOST", "192.168.0.1").replace("http://", "").strip("/")
USER = os.environ.get("RR_USER") or "admin"
PASS = os.environ.get("RR_PASS", "")
MODE = os.environ.get("RR_MODE", "reboot")
BASE = "http://%s/cgi-bin/luci/;stok=" % HOST
REF = "http://%s/webpages/index.html" % HOST


def say(msg):
    print(msg, flush=True)


def die(code, msg):
    say(msg)
    sys.exit(code)


def xt(a):
    return ((a << 1) ^ 0x11B) & 0xFF if a & 0x80 else a << 1


def mul(a, b):
    r = 0
    while b:
        if b & 1:
            r ^= a
        a = xt(a)
        b >>= 1
    return r


def make_sbox():
    s = [0] * 256
    p = q = 1
    while True:
        p = (p ^ (p << 1) ^ (0x1B if p & 0x80 else 0)) & 0xFF
        q ^= (q << 1) & 0xFF
        q ^= (q << 2) & 0xFF
        q ^= (q << 4) & 0xFF
        if q & 0x80:
            q ^= 0x09
        rot = lambda v, n: ((v << n) | (v >> (8 - n))) & 0xFF
        s[p] = q ^ rot(q, 1) ^ rot(q, 2) ^ rot(q, 3) ^ rot(q, 4) ^ 0x63
        if p == 1:
            break
    s[0] = 0x63
    return s


SB = make_sbox()
ISB = [0] * 256
for _i, _v in enumerate(SB):
    ISB[_v] = _i


def expand(key):
    w = [list(key[i:i + 4]) for i in range(0, 16, 4)]
    rc = 1
    for i in range(4, 44):
        t = list(w[i - 1])
        if i % 4 == 0:
            t = [SB[t[1]] ^ rc, SB[t[2]], SB[t[3]], SB[t[0]]]
            rc = xt(rc)
        w.append([w[i - 4][j] ^ t[j] for j in range(4)])
    return [sum(w[4 * r:4 * r + 4], []) for r in range(11)]


def enc_block(rk, blk):
    st = [a ^ b for a, b in zip(blk, rk[0])]
    for r in range(1, 11):
        st = [SB[v] for v in st]
        st = [st[(i % 4) + 4 * (((i // 4) + (i % 4)) % 4)] for i in range(16)]
        if r < 10:
            o = []
            for c in range(0, 16, 4):
                a0, a1, a2, a3 = st[c:c + 4]
                o += [mul(a0, 2) ^ mul(a1, 3) ^ a2 ^ a3, a0 ^ mul(a1, 2) ^ mul(a2, 3) ^ a3,
                      a0 ^ a1 ^ mul(a2, 2) ^ mul(a3, 3), mul(a0, 3) ^ a1 ^ a2 ^ mul(a3, 2)]
            st = o
        st = [a ^ b for a, b in zip(st, rk[r])]
    return bytes(st)


def dec_block(rk, blk):
    st = [a ^ b for a, b in zip(blk, rk[10])]
    for r in range(9, -1, -1):
        o = [0] * 16
        for i in range(16):
            o[(i % 4) + 4 * (((i // 4) + (i % 4)) % 4)] = st[i]
        st = [ISB[v] for v in o]
        st = [a ^ b for a, b in zip(st, rk[r])]
        if r > 0:
            o = []
            for c in range(0, 16, 4):
                a0, a1, a2, a3 = st[c:c + 4]
                o += [mul(a0, 14) ^ mul(a1, 11) ^ mul(a2, 13) ^ mul(a3, 9),
                      mul(a0, 9) ^ mul(a1, 14) ^ mul(a2, 11) ^ mul(a3, 13),
                      mul(a0, 13) ^ mul(a1, 9) ^ mul(a2, 14) ^ mul(a3, 11),
                      mul(a0, 11) ^ mul(a1, 13) ^ mul(a2, 9) ^ mul(a3, 14)]
            st = o
    return bytes(st)


def aes_enc(key, iv, text):
    rk, data = expand(key), text.encode()
    n = 16 - len(data) % 16
    data += bytes([n]) * n
    out, prev = b"", iv
    for i in range(0, len(data), 16):
        prev = enc_block(rk, bytes(a ^ b for a, b in zip(data[i:i + 16], prev)))
        out += prev
    return base64.b64encode(out).decode()


def aes_dec(key, iv, b64):
    rk, data = expand(key), base64.b64decode(b64)
    out, prev = b"", iv
    for i in range(0, len(data), 16):
        blk = data[i:i + 16]
        out += bytes(a ^ b for a, b in zip(dec_block(rk, blk), prev))
        prev = blk
    return out[:-out[-1]].decode("utf-8", "ignore")


def rsa_parts(n_hex, e_hex):
    n = int(n_hex, 16)
    return n, int(e_hex, 16), (n.bit_length() + 7) // 8


def rsa_v15(data, n_hex, e_hex):
    n, e, k = rsa_parts(n_hex, e_hex)
    if len(data) > k - 11:
        raise ValueError("слишком длинный пароль для ключа RSA")
    ps = bytes((b % 255) + 1 for b in os.urandom(k - 3 - len(data)))
    em = b"\x00\x02" + ps + b"\x00" + data
    return "%0*x" % (2 * k, pow(int.from_bytes(em, "big"), e, n))


def mgf1(seed, ln):
    out, c = b"", 0
    while len(out) < ln:
        out += hashlib.sha1(seed + c.to_bytes(4, "big")).digest()
        c += 1
    return out[:ln]


def rsa_oaep(data, n_hex, e_hex):
    n, e, k = rsa_parts(n_hex, e_hex)
    h = hashlib.sha1(b"").digest()
    db = h + b"\x00" * (k - len(data) - 42) + b"\x01" + data
    seed = os.urandom(20)
    mdb = bytes(a ^ b for a, b in zip(db, mgf1(seed, k - 21)))
    mseed = bytes(a ^ b for a, b in zip(seed, mgf1(mdb, 20)))
    em = b"\x00" + mseed + mdb
    return "%0*x" % (2 * k, pow(int.from_bytes(em, "big"), e, n))


OPENER = urllib.request.build_opener(urllib.request.ProxyHandler({}))


def http(path, body=b"", cookie=None, tmo=6):
    hdr = {"Referer": REF, "Origin": "http://" + HOST,
           "Content-Type": "application/x-www-form-urlencoded"}
    if cookie:
        hdr["Cookie"] = "sysauth=" + cookie
    req = urllib.request.Request(BASE + path, data=body, headers=hdr, method="POST")
    try:
        r = OPENER.open(req, timeout=tmo)
    except urllib.error.HTTPError as ex:
        r = ex
    text = r.read().decode("utf-8", "ignore")
    ck = ""
    for h in (r.headers.get_all("Set-Cookie") or []):
        if "sysauth=" in h:
            ck = h.split("sysauth=", 1)[1].split(";", 1)[0]
    return getattr(r, "status", getattr(r, "code", 0)), text, ck


def jget(text):
    try:
        return json.loads(text)
    except Exception:
        return None


def digits():
    return "".join(str(b % 10) for b in os.urandom(16))


class Session:
    def __init__(self, scheme, seq, sign_key, pwd_key):
        self.scheme, self.seq = scheme, seq
        self.nn, self.ee = sign_key
        self.pn, self.pe = pwd_key
        self.key, self.iv = digits(), digits()
        self.sha = scheme == "sg"
        hf = hashlib.sha256 if self.sha else hashlib.md5
        self.hash = hf((USER + PASS).encode()).hexdigest()
        self.stok, self.cookie = "", ""

    def aes_string(self):
        return "k=%s&i=%s" % (self.key, self.iv)

    def sign_login(self, ln):
        s = "%s&h=%s&s=%d" % (self.aes_string(), self.hash, self.seq + ln)
        if self.sha:
            step = min(53, len(self.nn) // 2 - 42)
            return "".join(rsa_oaep(s[i:i + step].encode(), self.nn, self.ee) for i in range(0, len(s), step))
        return "".join(rsa_v15(s[i:i + 53].encode(), self.nn, self.ee) for i in range(0, len(s), 53))

    def sign_req(self, ln, enc):
        if self.sha:
            self.hash = hashlib.sha256(enc.encode()).hexdigest()
        s = "h=%s&s=%d" % (self.hash, self.seq + ln)
        if self.sha:
            k = self.aes_string().encode()
            return "".join(hmac.new(k, s[i:i + 53].encode(), hashlib.sha256).hexdigest() for i in range(0, len(s), 53))
        return "".join(rsa_v15(s[i:i + 53].encode(), self.nn, self.ee) for i in range(0, len(s), 53))

    def reply(self, text):
        d = jget(text)
        if not isinstance(d, dict) or not d.get("data") or not isinstance(d["data"], str):
            return None
        try:
            return jget(aes_dec(self.key.encode(), self.iv.encode(), d["data"]))
        except Exception:
            return None

    def login(self):
        enc_pwd = rsa_v15(PASS.encode(), self.pn, self.pe)
        enc = aes_enc(self.key.encode(), self.iv.encode(),
                      "operation=login&password=%s&confirm=true" % enc_pwd)
        body = "sign=%s&data=%s" % (self.sign_login(len(enc)), quote(enc))
        st, text, ck = http("/login?form=login", body.encode())
        d = self.reply(text)
        if d is None:
            return None, "HTTP %s: %s" % (st, text[:120].replace("\n", " "))
        if not d.get("success"):
            ed = d.get("data") if isinstance(d.get("data"), dict) else {}
            return False, str(d.get("errorcode") or ed.get("errorcode") or "unknown")
        self.stok = d["data"]["stok"]
        self.cookie = ck
        return True, ""

    def call(self, path, plain):
        enc = aes_enc(self.key.encode(), self.iv.encode(), plain)
        sign = self.sign_req(len(enc), enc)
        body = urlencode([("sign", sign), ("data", enc)])
        st, text, _ = http(self.stok + "/" + path, body.encode(), self.cookie)
        return st, text, self.reply(text)


def get_keys():
    out = []
    for form in ("keys", "auth"):
        try:
            st, text, _ = http("/login?form=%s&operation=read" % form)
        except Exception as ex:
            die(3, "Роутер %s не отвечает по HTTP: %s. Проверь IP и что колонка и роутер в одной сети." % (HOST, ex))
        d = jget(text)
        try:
            out.append(d["data"])
        except Exception:
            die(4, "Это не похоже на веб-панель TP-Link Archer (ответ на form=%s: HTTP %s, %s)." % (form, st, text[:100].replace("\n", " ")))
    return out


def main():
    if not PASS:
        die(2, "Не задан пароль роутера. Впиши его в «Конфиг модуля».")
    keys, auth = get_keys()
    try:
        pwd_key, sign_key, seq = keys["password"], auth["key"], int(auth["seq"])
    except Exception:
        die(4, "Роутер вернул ключи в незнакомом виде. Нужна другая прошивка/схема входа.")
    say("[1/3] Веб-панель найдена (ключи RSA %d/%d бит)." % (len(pwd_key[0]) * 4, len(sign_key[0]) * 4))
    schemes = ["sg", "classic"]
    sess, last = None, ""
    for sc in schemes:
        s = Session(sc, seq, sign_key, pwd_key)
        try:
            ok, info = s.login()
        except Exception as ex:
            ok, info = None, "ошибка: %s" % ex
        if ok:
            sess = s
            say("[2/3] Вход выполнен (схема %s)." % sc)
            break
        if ok is False:
            hint = {"login failed": "неверный пароль или логин",
                    "exceeded max attempts": "слишком много неверных попыток, роутер временно блокирует вход (подожди несколько минут)",
                    "user conflict": "кто-то уже вошёл в веб-панель, закрой её на другом устройстве"}.get(info, "")
            die(2, "Вход отклонён (схема %s): %s%s." % (sc, info, " - " + hint if hint else ""))
        last = "схема %s: %s" % (sc, info)
    if not sess:
        die(4, "Не удалось войти ни по одной схеме. Чаще всего это неверный пароль или логин, реже незнакомая прошивка. Последний ответ: %s" % last)
    if MODE == "test":
        die(0, "Проверка пройдена: вход работает. Перезагрузка не отправлялась.")
    variants = [("admin/system?form=reboot", "operation=write"),
                ("admin/system?form=reboot&operation=write", json.dumps({"operation": "write"}))]
    for i, (path, plain) in enumerate(variants):
        try:
            st, text, d = sess.call(path, plain)
        except Exception as ex:
            say("[3/3] Команда отправлена, роутер оборвал соединение (%s). Обычно это значит, что он уходит в перезагрузку." % ex)
            return
        if d is not None and d.get("success"):
            say("[3/3] Роутер принял команду перезагрузки.")
            return
        if i + 1 < len(variants) and sess.scheme == "classic":
            continue
        break
    die(4, "Роутер не принял команду перезагрузки. Ответ: %s" % (json.dumps(d)[:160] if d else text[:160]))


try:
    main()
except SystemExit:
    raise
except Exception as ex:
    die(4, "Непредвиденная ошибка: %s" % ex)
PYEOF

RR_HOST="$ROUTER_IP" RR_USER="$ROUTER_USER" RR_PASS="$ROUTER_PASS" RR_MODE="$MODE" "$PYBIN" "$PY" > "$OUT" 2>&1 &
PP=$!
i=0
while kill -0 "$PP" 2>/dev/null && [ $i -lt 32 ]; do
    sleep 0.5
    i=$((i+1))
done
if kill -0 "$PP" 2>/dev/null; then
    kill "$PP" 2>/dev/null
    echo "Роутер $ROUTER_IP не ответил за 16 секунд. Проверь адрес и что он включён."
    exit 1
fi
wait "$PP"
RC=$?
cat "$OUT"
[ $RC -eq 0 ] || exit $RC
[ "$MODE" = test ] && exit 0

H=${ROUTER_IP%%:*}
DOWN=0
i=0
while [ $i -lt 10 ]; do
    if ping -c 1 -W 1 "$H" >/dev/null 2>&1; then
        DOWN=0
        sleep 1
    else
        DOWN=$((DOWN+1))
        [ $DOWN -ge 2 ] && break
    fi
    i=$((i+1))
done
if [ $DOWN -ge 2 ]; then
    echo "Готово: роутер перезагружается. Вернётся через 1-2 минуты, Wi-Fi и интернет на колонке на это время пропадут."
else
    echo "Команда принята, но роутер ещё отвечает на ping. Перезагрузка бывает с задержкой; если не началась, проверь вручную."
fi
