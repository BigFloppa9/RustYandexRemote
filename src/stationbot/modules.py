"""Per-station custom modules (My functions)."""
from __future__ import annotations

import json
import secrets
from dataclasses import dataclass
from dataclasses import field as dataclass_field
from typing import Any

from .assets import Assets
from .errors import InvalidInput
from .modmeta import CfgField, bool_val, parse, parse_words

REBOOT_ID = "act_reboot"
CUSTOM_SCRIPT_ROOT = "/bkupgrade/data/opt/custom_scripts"


def _sh_quote(value: str) -> str:
    return "'" + value.replace("'", "'\''") + "'"


def reboot_action() -> Action:
    return Action(
        id=REBOOT_ID,
        title="Reboot",
        cmd="sync; reboot -f 2>/dev/null || reboot",
        desc="Перезагрузка колонки",
        voice=["ребут", "reboot"],
        silence=True,
        confirm=True,
        enabled=False,
    )


def _cfg_from_json(raw: dict[str, Any]) -> CfgField | None:
    key = raw.get("key")
    if not isinstance(key, str):
        return None
    from .modmeta import CfgKind

    kind = CfgKind.from_key(str(raw.get("kind", "")))
    value = raw.get("value")
    return CfgField(
        key=key,
        kind=kind,
        default=str(raw.get("default", "")),
        doc=str(raw.get("doc", "")),
        value=value if isinstance(value, str) else None,
    )


@dataclass
class Action:
    id: str
    title: str
    cmd: str
    desc: str = ""
    voice: list[str] = dataclass_field(default_factory=list)
    silence: bool = False
    confirm: bool = False
    enabled: bool = True
    file: str = ""
    version: str = ""
    author: str = ""
    cfg: list[CfgField] = dataclass_field(default_factory=list)
    allow_viewer: bool = True
    allow_operator: bool = True
    run_viewer: bool = False
    run_operator: bool = False

    def command(self) -> str:
        if not self.cfg:
            return self.cmd
        exports = " ".join(f"CFG_{field.key}={_sh_quote(field.effective())}" for field in self.cfg)
        return f"export {exports}; {self.cmd}"

    def to_public(self) -> dict[str, Any]:
        return {
            "id": self.id,
            "title": self.title,
            "desc": self.desc,
            "version": self.version,
            "author": self.author,
            "voice": self.voice,
            "silence": self.silence,
            "confirm": self.confirm,
            "enabled": self.enabled,
            "file": self.file,
            "cmd": self.cmd,
            "run_viewer": self.run_viewer,
            "run_operator": self.run_operator,
            "cfg": [{"key": f.key, "kind": f.kind.value, "default": f.default, "doc": f.doc, "shown": f.shown()} for f in self.cfg],
        }


@dataclass
class Installed:
    id: str
    updated_from: str | None = None


class Modules:
    def __init__(self, assets: Assets):
        self.assets = assets

    def path(self, station_id: str) -> str:
        return f"custom_actions-{station_id}.json"

    def voice_trigger_path(self, station_id: str) -> str:
        return f"voice_triggers-{station_id}.json"

    def load(self, station_id: str) -> list[Action]:
        try:
            raw = json.loads(self.assets.get("settings", self.path(station_id)))
        except InvalidInput:
            items = [reboot_action()]
            self.save(station_id, items)
            return items
        if not isinstance(raw, list):
            return [reboot_action()]
        out: list[Action] = []
        for item in raw:
            if not isinstance(item, dict):
                continue
            cfg_items = item.get("cfg") or []
            cfg = [c for c in (_cfg_from_json(x) for x in cfg_items if isinstance(x, dict)) if c]
            voice = item.get("voice") or []
            if isinstance(voice, str):
                voice = parse_words(voice)
            elif isinstance(voice, list):
                voice = [norm for w in voice if isinstance(w, str) for norm in parse_words(w)]
            else:
                voice = []
            out.append(
                Action(
                    id=str(item.get("id", "")),
                    title=str(item.get("title", "")),
                    cmd=str(item.get("cmd", "")),
                    desc=str(item.get("desc", "")),
                    voice=voice,
                    silence=bool(item.get("silence", False)),
                    confirm=bool(item.get("confirm", False)),
                    enabled=bool(item.get("enabled", True)),
                    file=str(item.get("file", "")),
                    version=str(item.get("version", "")),
                    author=str(item.get("author", "")),
                    cfg=cfg,
                    allow_viewer=bool(item.get("allow_viewer", True)),
                    allow_operator=bool(item.get("allow_operator", True)),
                    run_viewer=bool(item.get("run_viewer", False)),
                    run_operator=bool(item.get("run_operator", False)),
                )
            )
        if not any(a.id == REBOOT_ID for a in out):
            out.insert(0, reboot_action())
        return out

    def save(self, station_id: str, items: list[Action]) -> None:
        payload: list[dict[str, Any]] = []
        for item in items:
            row: dict[str, Any] = {
                "id": item.id,
                "title": item.title,
                "cmd": item.cmd,
                "desc": item.desc,
                "enabled": item.enabled,
                "allow_viewer": item.allow_viewer,
                "allow_operator": item.allow_operator,
                "run_viewer": item.run_viewer,
                "run_operator": item.run_operator,
            }
            if item.voice:
                row["voice"] = item.voice
            if item.silence:
                row["silence"] = True
            if item.confirm:
                row["confirm"] = True
            if item.file:
                row["file"] = item.file
            if item.version:
                row["version"] = item.version
            if item.author:
                row["author"] = item.author
            if item.cfg:
                row["cfg"] = [
                    {"key": f.key, "kind": f.kind.value, "default": f.default, "doc": f.doc, "value": f.value}
                    for f in item.cfg
                ]
            payload.append(row)
        self.assets.put("settings", self.path(station_id), json.dumps(payload, ensure_ascii=False, indent=2).encode(), replace=True)

    def get(self, station_id: str, action_id: str) -> Action | None:
        return next((a for a in self.load(station_id) if a.id == action_id), None)

    def toggle_run(self, station_id: str, action_id: str, role: str) -> Action:
        if role not in {"viewer", "operator"}:
            raise InvalidInput("Роль: viewer или operator")
        items = self.load(station_id)
        action = next((a for a in items if a.id == action_id), None)
        if action is None:
            raise InvalidInput("Модуль не найден")
        attr = f"run_{role}"
        setattr(action, attr, not getattr(action, attr))
        self.save(station_id, items)
        return action

    def voice_enabled(self, station_id: str) -> bool:
        try:
            raw = json.loads(self.assets.get("settings", self.voice_trigger_path(station_id)))
        except InvalidInput:
            return False
        return bool(isinstance(raw, dict) and raw.get("enabled"))

    def set_voice_enabled(self, station_id: str, enabled: bool) -> None:
        self.assets.put(
            "settings",
            self.voice_trigger_path(station_id),
            json.dumps({"enabled": enabled}, ensure_ascii=False).encode(),
            replace=True,
        )

    def list_public(self, station_id: str) -> list[dict[str, Any]]:
        return [a.to_public() for a in self.load(station_id)]

    def install_from_upload(self, station_id: str, name: str, source: str, *, remote_path: str | None = None) -> Installed:
        meta = parse(source)
        if meta.heroku:
            meta.desc = (meta.desc + " Heroku-модуль: на колонке не запускается.").strip()
        path = remote_path or f"{CUSTOM_SCRIPT_ROOT}/{name}"
        cmd = f"sh {_sh_quote(path)}"
        items = self.load(station_id)
        existing = next((a for a in items if a.file == path or (a.file.endswith("/" + name) or a.file.endswith(name))), None)
        updated_from = None
        if existing:
            updated_from = existing.version or None
            preserved = {
                "enabled": existing.enabled,
                "voice": existing.voice,
                "silence": existing.silence,
                "confirm": existing.confirm,
                "allow_viewer": existing.allow_viewer,
                "allow_operator": existing.allow_operator,
                "run_viewer": existing.run_viewer,
                "run_operator": existing.run_operator,
                "cfg_values": {f.key: f.value for f in existing.cfg},
            }
            action = existing
        else:
            preserved = {}
            action = Action(id=f"act_{secrets.token_hex(4)}", title=name, cmd=cmd, enabled=not meta.heroku)
            items.append(action)
        action.title = meta.name or name
        action.version = meta.version
        action.author = meta.author
        action.desc = meta.desc or action.desc
        action.cmd = cmd
        action.file = path
        if meta.words:
            if not preserved.get("voice"):
                action.voice = meta.words
        if meta.silence is not None:
            action.silence = meta.silence if "silence" not in preserved else preserved["silence"]
        if meta.confirm is not None:
            action.confirm = meta.confirm if "confirm" not in preserved else preserved["confirm"]
        if "enabled" in preserved:
            action.enabled = preserved["enabled"]
        if "allow_viewer" in preserved:
            action.allow_viewer = preserved["allow_viewer"]
        if "allow_operator" in preserved:
            action.allow_operator = preserved["allow_operator"]
        if "run_viewer" in preserved:
            action.run_viewer = preserved["run_viewer"]
        if "run_operator" in preserved:
            action.run_operator = preserved["run_operator"]
        merged: list[CfgField] = []
        old_values = preserved.get("cfg_values", {})
        for field in meta.cfg:
            value = old_values.get(field.key)
            if value is not None:
                old = next((f for f in (existing.cfg if existing else []) if f.key == field.key), None)
                if old and old.kind == field.kind:
                    field.value = value
            merged.append(field)
        action.cfg = merged
        self.save(station_id, items)
        return Installed(id=action.id, updated_from=updated_from)

    def run_source(self, station_id: str, script_name: str) -> str:
        action = next((a for a in self.load(station_id) if a.file.endswith("/" + script_name) or a.file.endswith(script_name)), None)
        if action:
            return action.command()
        source = self.assets.get("scripts", script_name).decode("utf-8")
        return source

    def set_enabled(self, station_id: str, action_id: str, enabled: bool) -> Action:
        items = self.load(station_id)
        action = next((a for a in items if a.id == action_id), None)
        if action is None:
            raise InvalidInput("Модуль не найден")
        action.enabled = enabled
        self.save(station_id, items)
        return action

    def delete(self, station_id: str, action_id: str) -> None:
        items = [a for a in self.load(station_id) if a.id != action_id]
        self.save(station_id, items)

    def cfg_set(self, station_id: str, action_id: str, index: int, text: str) -> Action:
        items = self.load(station_id)
        action = next((a for a in items if a.id == action_id), None)
        if action is None:
            raise InvalidInput("Модуль не найден")
        if index < 0 or index >= len(action.cfg):
            raise InvalidInput("Неизвестный параметр конфига")
        action.cfg[index].value = action.cfg[index].parse_input(text)
        self.save(station_id, items)
        return action

    def cfg_toggle(self, station_id: str, action_id: str, index: int) -> Action:
        items = self.load(station_id)
        action = next((a for a in items if a.id == action_id), None)
        if action is None or index < 0 or index >= len(action.cfg):
            raise InvalidInput("Неизвестный параметр конфига")
        field = action.cfg[index]
        from .modmeta import CfgKind

        if field.kind != CfgKind.BOOL:
            raise InvalidInput("Переключается только bool")
        field.value = bool_val(field.effective() != "1")
        self.save(station_id, items)
        return action

    def cfg_reset(self, station_id: str, action_id: str) -> Action:
        items = self.load(station_id)
        action = next((a for a in items if a.id == action_id), None)
        if action is None:
            raise InvalidInput("Модуль не найден")
        for field in action.cfg:
            field.value = None
        self.save(station_id, items)
        return action

    def match_voice(self, station_id: str, phrase: str) -> Action | None:
        if not self.voice_enabled(station_id):
            return None
        text = phrase.lower().strip()
        for action in self.load(station_id):
            if action.enabled and text in action.voice:
                return action
        return None

    def set_voice(self, station_id: str, action_id: str, words: str) -> Action:
        items = self.load(station_id)
        action = next((a for a in items if a.id == action_id), None)
        if action is None:
            raise InvalidInput("Модуль не найден")
        action.voice = parse_words(words)
        self.save(station_id, items)
        return action

    def set_cmd(self, station_id: str, action_id: str, cmd: str) -> Action:
        text = cmd.strip()
        if not text or len(text) > 500:
            raise InvalidInput("Команда должна быть от 1 до 500 символов")
        items = self.load(station_id)
        action = next((a for a in items if a.id == action_id), None)
        if action is None:
            raise InvalidInput("Модуль не найден")
        action.cmd = text
        self.save(station_id, items)
        return action

    def toggle_silence(self, station_id: str, action_id: str) -> Action:
        items = self.load(station_id)
        action = next((a for a in items if a.id == action_id), None)
        if action is None:
            raise InvalidInput("Модуль не найден")
        action.silence = not action.silence
        self.save(station_id, items)
        return action

    def toggle_confirm(self, station_id: str, action_id: str) -> Action:
        items = self.load(station_id)
        action = next((a for a in items if a.id == action_id), None)
        if action is None:
            raise InvalidInput("Модуль не найден")
        action.confirm = not action.confirm
        self.save(station_id, items)
        return action

    def delete_by_file(self, station_id: str, script_name: str) -> None:
        name = script_name.rsplit("/", 1)[-1]
        removed = []
        for action in self.load(station_id):
            if action.file and (action.file.endswith("/" + name) or action.file.endswith(name)):
                removed.append(action.id)
        if not removed:
            return
        self.save(station_id, [a for a in self.load(station_id) if a.id not in removed])

MODULE_EXAMPLE = """#!/bin/sh
# meta name: Пример модуля
# meta version: 1.0.0
# meta developer: Ваше имя
# meta description: Проверяет адрес через wget и сообщает результат
# meta words: пример модуля, проверь адрес
# meta silence: no
# meta confirm: no
# cfg URL | text | http://192.168.0.1/ | Адрес для проверки
# cfg TIMEOUT | int | 5 | Таймаут в секундах
# cfg DRY_RUN | bool | yes | Только показать действие, ничего не запрашивать
# cfg TOKEN | secret | | Ключ доступа, если нужен
if [ "$CFG_DRY_RUN" = "1" ]; then
    echo "Пробный запуск: $CFG_URL"
    exit 0
fi
if ! command -v wget >/dev/null 2>&1; then
    echo "wget не найден на этой модели"
    exit 1
fi
if wget -q -T "$CFG_TIMEOUT" -O /dev/null "$CFG_URL"; then
    echo "Адрес отвечает"
else
    echo "Адрес не отвечает"
    exit 1
fi
"""

MODULE_EXAMPLE_HELP = [
    "Файл module-example.sh — готовый шаблон. Измените его и загрузите кнопкой «📤 Загрузить скрипт»; имя файла — простое, латиницей.",
    "",
    "Шапка: строки «# meta» в начале файла.",
    "name — название, version — версия, developer — автор, description — описание.",
    "words — фразы для голосового запуска через запятую.",
    "silence — yes или no: глушить колонку при голосовом запуске.",
    "confirm — yes или no: просить подтверждение перед запуском.",
    "",
    "Конфиг: строки «# cfg КЛЮЧ | тип | по умолчанию | описание».",
    "Типы: bool (yes или no), int (целое число), text (строка), secret (скрытое значение).",
    "Скрипт получает значение в переменной CFG_КЛЮЧ; у bool это 1 или 0.",
    "Ключ — латиница, цифры и _, до 32 символов; в модуле не больше 12 ключей.",
    "",
    "Повторная загрузка файла с тем же именем обновляет модуль и сохраняет настройки, права и голосовые слова.",
]
