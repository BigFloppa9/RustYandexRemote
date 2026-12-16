"""Module header (# meta / # cfg) parser for uploaded scripts."""
from __future__ import annotations

from dataclasses import dataclass
from enum import Enum

HEADER_LINES = 80
MAX_CFG = 12


class CfgKind(str, Enum):
    BOOL = "bool"
    INT = "int"
    TEXT = "text"
    SECRET = "secret"

    @classmethod
    def from_key(cls, value: str) -> "CfgKind":
        key = (value or "").strip().lower()
        if key in {"bool", "boolean"}:
            return cls.BOOL
        if key in {"int", "integer", "number"}:
            return cls.INT
        if key in {"secret", "hidden", "password"}:
            return cls.SECRET
        return cls.TEXT


@dataclass
class CfgField:
    key: str
    kind: CfgKind
    default: str
    doc: str = ""
    value: str | None = None

    def effective(self) -> str:
        return self.default if self.value is None else self.value

    def shown(self) -> str:
        value = self.effective()
        if self.kind == CfgKind.BOOL:
            return "вкл" if value == "1" else "выкл"
        if self.kind == CfgKind.SECRET:
            return "не задан" if not value else "••••••"
        return "пусто" if not value else value

    def parse_input(self, text: str) -> str | None:
        raw = text.strip()
        if raw == "-":
            return None
        if self.kind == CfgKind.BOOL:
            parsed = parse_bool(raw)
            if parsed is None:
                raise ValueError("нужно «да» или «нет»")
            return bool_val(parsed)
        if self.kind == CfgKind.INT:
            if not raw.lstrip("-").isdigit():
                raise ValueError("нужно целое число")
            return str(int(raw))
        if len(raw) > 500:
            raise ValueError("не длиннее 500 символов")
        return raw.replace("", "")


@dataclass
class ModMeta:
    name: str = ""
    version: str = ""
    author: str = ""
    desc: str = ""
    words: list[str] | None = None
    silence: bool | None = None
    confirm: bool | None = None
    requires: str = ""
    cfg: list[CfgField] | None = None
    heroku: bool = False

    def __post_init__(self) -> None:
        if self.words is None:
            self.words = []
        if self.cfg is None:
            self.cfg = []

    def is_empty(self) -> bool:
        return not any([self.name, self.version, self.author, self.desc, self.words, self.cfg])


def parse_bool(value: str) -> bool | None:
    key = (value or "").strip().lower()
    if key in {"1", "yes", "y", "true", "on", "да", "вкл"}:
        return True
    if key in {"0", "no", "n", "false", "off", "нет", "выкл"}:
        return False
    return None


def bool_val(value: bool) -> str:
    return "1" if value else "0"


def _clip(text: str, limit: int) -> str:
    cleaned = "".join(ch if ch == " " or (ord(ch) < 32 or ord(ch) == 127) else ch for ch in text)
    return " ".join(cleaned.split())[:limit].strip()


def _norm_word(word: str) -> str:
    return " ".join(word.lower().split())


def parse_words(raw: str) -> list[str]:
    return [_norm_word(part) for part in raw.split(",") if _norm_word(part)]


def _cfg_line(line: str) -> CfgField | None:
    parts = [part.strip() for part in line.split("|")]
    if len(parts) < 2:
        return None
    key = parts[0].upper()
    if len(key) > 32 or not key or not (key[0].isalpha() or key[0] == "_"):
        return None
    if not all(ch.isalnum() or ch == "_" for ch in key):
        return None
    kind = CfgKind.from_key(parts[1])
    raw_default = parts[2] if len(parts) > 2 else ""
    if kind == CfgKind.BOOL:
        default = bool_val(parse_bool(raw_default) or False)
    elif kind == CfgKind.INT:
        try:
            default = str(int(raw_default))
        except ValueError:
            default = "0"
    else:
        default = raw_default.replace("", "")
    doc = _clip(parts[3], 200) if len(parts) > 3 else ""
    return CfgField(key=key, kind=kind, default=default, doc=doc)


def _meta_line(meta: ModMeta, key_value: str) -> None:
    if ":" not in key_value:
        return
    key, value = key_value.split(":", 1)
    key, value = key.strip().lower(), value.strip()
    if key == "name":
        meta.name = _clip(value, 40)
    elif key == "version":
        meta.version = _clip(value.lstrip("vV"), 20)
    elif key in {"developer", "author"}:
        meta.author = _clip(value, 60)
    elif key in {"description", "desc"}:
        meta.desc = _clip(value, 400)
    elif key in {"words", "voice", "triggers"}:
        meta.words = parse_words(value)
    elif key == "silence":
        meta.silence = parse_bool(value)
    elif key == "confirm":
        meta.confirm = parse_bool(value)


def _python_bits(src: str, meta: ModMeta) -> None:
    lines = src.splitlines()
    class_at = next((i for i, line in enumerate(lines) if line.strip().startswith("class ") and "loader.Module" in line), None)
    meta.heroku = class_at is not None
    if not meta.version:
        for line in lines:
            text = line.strip()
            if text.startswith("__version__"):
                rhs = text.split("=", 1)[-1].strip().strip('"\'()')
                parts = [part.strip() for part in rhs.replace(".", ",").split(",") if part.strip()]
                if parts:
                    meta.version = _clip(".".join(parts), 20)
                break
    if not meta.heroku:
        return
    if not meta.name:
        for line in lines:
            if '"name"' in line and ':' in line:
                start = line.find('"', line.find("name"))
                if start >= 0:
                    end = line.find('"', start + 1)
                    if end > start:
                        meta.name = _clip(line[start + 1:end], 40)
                        break


def parse(src: str) -> ModMeta:
    meta = ModMeta()
    seen_cfg: set[str] = set()
    for line in src.splitlines()[:HEADER_LINES]:
        text = line.strip()
        if not text.startswith("#"):
            continue
        body = text[1:].strip()
        if body.startswith("meta "):
            _meta_line(meta, body[5:].strip())
        elif body.startswith("cfg "):
            field = _cfg_line(body[4:].strip())
            if field and len(meta.cfg or []) < MAX_CFG and field.key not in seen_cfg:
                meta.cfg.append(field)
                seen_cfg.add(field.key)
        elif body.startswith("requires:"):
            meta.requires = _clip(body.split(":", 1)[1], 120)
    _python_bits(src, meta)
    return meta
