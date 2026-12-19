from __future__ import annotations

import asyncio
import json
import uuid
from typing import Any

from . import audio
from .assets import Assets, filename
from .errors import Forbidden, InvalidInput, Unavailable
from .luna import Luna
from .modules import MODULE_EXAMPLE, Modules

GUIDES = {
    "soundboard": "/sounds — список\n/play имя.wav — воспроизвести\nОтправьте MP3/WAV с подписью /sound_add name.wav\n/sound_delete name.wav — удалить\n/stop — остановить",
    "tts": "/tts текст — произнести на выбранной станции\nГолосовое сообщение в чат также воспроизводится на станции.",
    "theme": "/theme yandex|windows|cyberpunk|portal|mario\n/theme off\n/theme_flags ask|reply on|off — звук начала/ответа Алисы\nПредпрослушивание: /theme_test",
    "siren": "/siren 1–30 — сирена указанное число секунд\n/stop — остановить\n/ban — звуковой эффект",
    "backup": "/backup — ZIP настроек/звуков/скриптов\nОтправьте этот ZIP с подписью /restore\n/firmware — список образов; загрузка .img/.bin с подписью /firmware имя.bin\nОбраз сохраняется с SHA-256, как в 2.7; запись разделов не выполняется.",
    "terminal": "/shell команда — терминал станции (владелец)\n/upload_script name.sh — подпись к файлу\n/modules — мои функции\n/run_script name.sh — выполнить\n/script_delete name.sh — удалить",
    "camera": "/photo — фото камеры хоста\n/video 1–15 — короткое видео\n/guard on|off — детекция изменений изображения\nКамера выбирается владельцем в camera_input; камера на мини-ПК и камера колонки — разные устройства.",
    "call": "/call — начать интерком\n/answer — принять\n/hangup — завершить\nПри активном интеркоме звук комнаты отправляется фрагментами в чат, голосовые и /tts звучат на станции. Лимит 30 минут, как в 2.7. Это не Telegram VoIP.",
    "ask": "/ask текст — вопрос помощнику\n/dialogs — сохранённые диалоги этого бота\n/legacy_history — диалоги прежнего бота",
    "timer": "/timer секунды — таймер со звуком и уведомлением\n/alarm ЧЧ:ММ|10m|30s|1h — ближайший будильник (часовой пояс из настроек)\n/timers\n/cancel_timer ID",
    "system": "/system — CPU/RAM/uptime/RSSI\n/network — связь и задержка\n/cleanup — временные файлы бота\n/suggest текст — записать предложение\n/suggestions — прочитать предложения (владелец)",
}


class Features:
    def __init__(self, state, store):
        self.assets = Assets(state)
        self.store = store

        self._modules = Modules(self.assets)

    def modules(self) -> Modules:
        return self._modules

    async def _module_role_allowed(self, user: int, action) -> bool:
        role = await self.store.role(user)
        if role == "owner":
            return True
        if role == "operator":
            return action.allow_operator
        if role == "viewer":
            return action.allow_viewer
        return False

    async def _module_run_allowed(self, user: int, action) -> bool:
        role = await self.store.role(user)
        if role == "owner":
            return True
        if role == "operator":
            return action.allow_operator and action.run_operator
        if role == "viewer":
            return action.allow_viewer and action.run_viewer
        return False

    async def module_list(self, client: Luna, user: int) -> dict[str, Any]:
        items = []
        for entry in self._modules.list_public(client.config.id):
            action = self._modules.get(client.config.id, entry["id"])
            if action and await self._module_role_allowed(user, action):
                entry["can_run"] = await self._module_run_allowed(user, action)
                items.append(entry)
        return {"voice_enabled": self._modules.voice_enabled(client.config.id), "items": items}

    async def _run_module(self, client: Luna, action_id: str) -> Any:
        action = self._modules.get(client.config.id, action_id)
        if action is None:
            raise InvalidInput("Модуль не найден")
        if not action.enabled:
            raise InvalidInput("Модуль выключен")
        source = action.command()
        script_name = action.file.rsplit("/", 1)[-1] if action.file else f"{action.id}.sh"
        return await client.owner(
            "POST",
            "scripts/run",
            json={"name": script_name, "source": source},
            request_timeout=35,
        )

    async def theme_settings(self, client: Luna) -> dict:
        defaults = {"theme": "off", "ask": True, "reply": False}
        try:
            value = json.loads(await asyncio.to_thread(self.assets.get, "settings", f"theme-{client.config.id}.json"))
            if not isinstance(value, dict) or value.get("theme") not in {*audio.THEMES, "off"}:
                raise InvalidInput("Некорректная тема")
            if any(type(value.get(k, defaults[k])) is not bool for k in ["ask", "reply"]):
                raise InvalidInput("Некорректные переключатели темы")
            return {**defaults, **value}
        except (InvalidInput, ValueError, TypeError):
            return defaults

    async def theme_sound(self, client: Luna, kind: str) -> dict | str:
        settings = await self.theme_settings(client)
        name = settings["theme"]
        if name == "off":
            return "Звуковая тема выключена"
        # Preserve the owner's imported 2.7 sounds privately when present.
        samples = {"windows": ("winxp.wav", "win_error.wav"), "cyberpunk": ("discord.wav", "vine_boom.wav"),
                   "portal": ("what.wav", "metal_pipe.wav"), "mario": ("airhorn.wav", "bruh.wav"),
                   "yandex": ("call_connected.wav", "call_ended.wav")}
        try:
            source = await asyncio.to_thread(self.assets.get, "sounds", samples[name][kind == "reply"])
            sound = await audio.convert(source)
        except InvalidInput:
            sound = await asyncio.to_thread(audio.effect, name, 1)
        return await client.play(sound, "theme-" + uuid.uuid4().hex)

    async def execute(self, client: Luna, action: str, args: list[str], payload: bytes | None = None) -> Any:
        key = uuid.uuid4().hex
        if action == "screen":
            from .display import PRESETS
            name = f"screen-{client.config.id}.json"
            try:
                settings = json.loads(await asyncio.to_thread(self.assets.get, "settings", name))
                text, brightness = str(settings["text"]), int(settings["brightness"])
            except (InvalidInput, ValueError, TypeError, KeyError):
                text, brightness = "1337", 100
            if not args:
                return "/screen 1337|2026|cool|help|cat|uwu|текст\n/screen brightness 0–255\n/screen night — яркость 25\n/screen off — вернуть экран Алисе"
            if args == ["off"]:
                return await client.clock("off")
            if args == ["night"]:
                brightness = 25
            elif args[0] == "brightness":
                if len(args) != 2 or not args[1].isascii() or not args[1].isdigit():
                    raise InvalidInput("/screen brightness 0–255")
                brightness = int(args[1])
            else:
                text = PRESETS.get(" ".join(args).lower(), " ".join(args))
            result = await client.screen(text, brightness)
            await asyncio.to_thread(self.assets.put, "settings", name, json.dumps({"text": text, "brightness": brightness}).encode(), replace=True)
            return result
        if action == "play_upload":
            if payload is None:
                raise InvalidInput("Нужно аудиовложение")
            return await client.play(await audio.convert(payload), key)
        if action == "sound_add":
            if payload is None or len(args) != 1:
                raise InvalidInput("Подпись к MP3/WAV: /sound_add name.wav")
            data = await audio.convert(payload)
            return await asyncio.to_thread(self.assets.put, "sounds", filename(args[0]), data)
        if action == "sounds" and payload is None:
            return await asyncio.to_thread(self.assets.inventory, "sounds")
        if action == "firmware" and payload is None:
            return await asyncio.to_thread(self.assets.inventory, "firmware")
        if action in {"modules", "scripts", "custom"} and payload is None:
            user = int(getattr(self, "_current_user", 0))
            return await self.module_list(client, user)
        if action == "play":
            if len(args) != 1:
                raise InvalidInput("/play имя.wav")
            data = await asyncio.to_thread(self.assets.get, "sounds", args[0])
            if data[:4] != b"RIFF":
                data = await audio.convert(data)
            return await client.play(data, key)
        if action in {"sound_delete", "script_delete"}:
            if len(args) != 1:
                raise InvalidInput("Укажите имя файла")
            if action == "script_delete":
                await asyncio.to_thread(self._modules.delete_by_file, client.config.id, filename(args[0]))
            if action == "script_delete" and client.config.allow_owner_tools:
                entries = await client.owner("GET", "files")
                if any(i.get("kind") == "scripts" and i.get("name") == args[0] for i in entries):
                    await client.owner("DELETE", f"files/scripts/{filename(args[0])}")
            await asyncio.to_thread(self.assets.delete, "sounds" if action == "sound_delete" else "scripts", args[0])
            return "Файл удалён"
        if action == "module_get":
            if len(args) != 1:
                raise InvalidInput("/module ID")
            user = int(getattr(self, "_current_user", 0))
            action_obj = self._modules.get(client.config.id, args[0])
            if action_obj is None:
                raise InvalidInput("Модуль не найден")
            if not await self._module_role_allowed(user, action_obj):
                raise Forbidden("Недостаточно прав для этого модуля")
            return action_obj.to_public()
        if action == "voice_triggers":
            if payload is None and not args:
                return {"enabled": self._modules.voice_enabled(client.config.id)}
            if len(args) != 1 or args[0] not in {"on", "off"}:
                raise InvalidInput("/voice_triggers on|off")
            self._modules.set_voice_enabled(client.config.id, args[0] == "on")
            return "Голосовые триггеры " + ("включены" if args[0] == "on" else "выключены")
        if action == "module_enable":
            if len(args) != 2 or args[1] not in {"on", "off"}:
                raise InvalidInput("/module_enable ID on|off")
            user = int(getattr(self, "_current_user", 0))
            action_obj = await asyncio.to_thread(self._modules.set_enabled, client.config.id, args[0], args[1] == "on")
            if not await self._module_role_allowed(user, action_obj):
                raise Forbidden("Недостаточно прав для этого модуля")
            return action_obj.to_public()
        if action == "module_run":
            if len(args) != 1:
                raise InvalidInput("/module_run ID")
            user = int(getattr(self, "_current_user", 0))
            action_obj = self._modules.get(client.config.id, args[0])
            if action_obj is None:
                raise InvalidInput("Модуль не найден")
            if not await self._module_run_allowed(user, action_obj):
                raise Forbidden("Запуск этого модуля вам не разрешён")
            return await self._run_module(client, args[0])
        if action == "module_perm_toggle":
            if len(args) != 2:
                raise InvalidInput("/module_perm_toggle ID viewer|operator")
            action_obj = await asyncio.to_thread(self._modules.toggle_run, client.config.id, args[0], args[1])
            return action_obj.to_public()
        if action == "module_delete":
            if len(args) != 1:
                raise InvalidInput("/module_delete ID")
            await asyncio.to_thread(self._modules.delete, client.config.id, args[0])
            return "Модуль удалён"
        if action == "module_cfg_set":
            if len(args) != 2 or not args[1].isdigit():
                raise InvalidInput("/module_cfg_set ID index")
            if payload is None:
                raise InvalidInput("Отправьте значение параметра")
            text = payload.decode("utf-8").strip()
            try:
                action_obj = await asyncio.to_thread(self._modules.cfg_set, client.config.id, args[0], int(args[1]), text)
            except ValueError as e:
                raise InvalidInput(str(e)) from e
            return action_obj.to_public()
        if action == "module_cfg_toggle":
            if len(args) != 2 or not args[1].isdigit():
                raise InvalidInput("/module_cfg_toggle ID index")
            action_obj = await asyncio.to_thread(self._modules.cfg_toggle, client.config.id, args[0], int(args[1]))
            return action_obj.to_public()
        if action == "module_cfg_reset":
            if len(args) != 1:
                raise InvalidInput("/module_cfg_reset ID")
            action_obj = await asyncio.to_thread(self._modules.cfg_reset, client.config.id, args[0])
            return action_obj.to_public()
        if action == "module_voice_set":
            if len(args) != 1:
                raise InvalidInput("/module_voice_set ID")
            if payload is None:
                raise InvalidInput("Отправьте слова-триггеры через запятую")
            action_obj = await asyncio.to_thread(
                self._modules.set_voice, client.config.id, args[0], payload.decode("utf-8").strip()
            )
            return action_obj.to_public()
        if action == "module_cmd_set":
            if len(args) != 1:
                raise InvalidInput("/module_cmd_set ID")
            if payload is None:
                raise InvalidInput("Отправьте команду модуля")
            action_obj = await asyncio.to_thread(
                self._modules.set_cmd, client.config.id, args[0], payload.decode("utf-8").strip()
            )
            return action_obj.to_public()
        if action == "module_silence_toggle":
            if len(args) != 1:
                raise InvalidInput("/module_silence_toggle ID")
            action_obj = await asyncio.to_thread(self._modules.toggle_silence, client.config.id, args[0])
            return action_obj.to_public()
        if action == "module_confirm_toggle":
            if len(args) != 1:
                raise InvalidInput("/module_confirm_toggle ID")
            action_obj = await asyncio.to_thread(self._modules.toggle_confirm, client.config.id, args[0])
            return action_obj.to_public()
        if action == "module_example":
            return MODULE_EXAMPLE.encode("utf-8")
        if action == "tts":
            return await client.play(await audio.tts(" ".join(args)), key)
        if action in {"siren", "ban", "theme_test"}:
            if action == "theme_test":
                return await self.theme_sound(client, "ask")
            elif action == "ban":
                try:
                    sound = await asyncio.to_thread(self.assets.get, "sounds", "fake_ban.wav")
                    sound = await audio.convert(sound)
                except InvalidInput:
                    sound = await audio.tts("Доступ к станции заблокирован. Это розыгрыш.")
                return await client.play(sound, key)
            else:
                name = action
            if action == "siren" and args and (len(args) != 1 or not args[0].isdigit()):
                raise InvalidInput("/siren 1–30")
            seconds = int(args[0]) if action == "siren" and args else 3
            return await client.play(await asyncio.to_thread(audio.effect, name, seconds), key)
        if action == "theme":
            if args == ["retro"]:
                args = ["mario"]
            if len(args) != 1 or args[0] not in {*audio.THEMES, "off"}:
                raise InvalidInput("/theme yandex|windows|cyberpunk|portal|mario|off")
            settings = await self.theme_settings(client)
            settings["theme"] = args[0]
            await asyncio.to_thread(self.assets.put, "settings", f"theme-{client.config.id}.json", json.dumps(settings).encode(), replace=True)
            return "Тема сохранена; /theme_test — прослушать; /theme_flags ask|reply on|off"
        if action == "theme_flags":
            if len(args) != 2 or args[0] not in {"ask", "reply"} or args[1] not in {"on", "off"}:
                raise InvalidInput("/theme_flags ask|reply on|off")
            settings = await self.theme_settings(client)
            settings[args[0]] = args[1] == "on"
            await asyncio.to_thread(self.assets.put, "settings", f"theme-{client.config.id}.json", json.dumps(settings).encode(), replace=True)
            return "Переключатели звуков темы обновлены"
        if action == "stop":
            return {"cancellation_requested": await client.stop_audio()}
        if action == "audio_jobs":
            return await client.audio_jobs()
        if action == "backup":
            for table, columns in [("dialogs", "station,question,answer,created"), ("suggestions", "user_id,text,created")]:
                rows = await self.store.rows(f"SELECT {columns} FROM {table} ORDER BY created DESC LIMIT 5000")
                await asyncio.to_thread(self.assets.put, "dialogs" if table == "dialogs" else "settings", table + ".json", json.dumps(rows, ensure_ascii=False).encode(), replace=True)
            return await asyncio.to_thread(self.assets.backup)
        if action == "restore":
            if payload is None:
                raise InvalidInput("Отправьте ZIP с подписью /restore")
            count = await asyncio.to_thread(self.assets.restore, payload)
            for table, kind, columns in [("dialogs", "dialogs", ("station", "question", "answer", "created")), ("suggestions", "settings", ("user_id", "text", "created"))]:
                try:
                    rows = json.loads(await asyncio.to_thread(self.assets.get, kind, table + ".json"))
                except InvalidInput:
                    continue
                if not isinstance(rows, list) or len(rows) > 5000:
                    raise InvalidInput("Некорректная история в архиве; прежние файлы сохранены для отката")
                for row in rows:
                    if not isinstance(row, dict) or set(row) != set(columns):
                        raise InvalidInput("Некорректная запись истории в архиве")
                    values = tuple(row[c] for c in columns)
                    names = ",".join(columns)
                    marks = ",".join("?" for _ in columns)
                    conditions = " AND ".join(f"{c}=?" for c in columns)
                    await self.store.write(f"INSERT INTO {table} ({names}) SELECT {marks} WHERE NOT EXISTS (SELECT 1 FROM {table} WHERE {conditions})", values + values)
            return f"Восстановлено файлов: {count}; прежние данные сохранены для отката"
        if action == "restore_legacy":
            if payload is None:
                raise InvalidInput("Отправьте ZIP 2.7 с подписью /restore_legacy")
            converted = await asyncio.to_thread(self.assets.import_legacy, payload)
            return await self.execute(client, "restore", [], converted)
        if action in {"firmware", "upload_script"}:
            if payload is None or len(args) != 1:
                raise InvalidInput("Отправьте файл с подписью /firmware имя.bin или /upload_script имя.sh")
            name = filename(args[0])
            kind = "firmware" if action == "firmware" else "scripts"
            if not name.endswith((".bin", ".img") if kind == "firmware" else (".sh",)):
                raise InvalidInput("Образ: .img/.bin; скрипт: .sh")
            if kind == "scripts":
                if len(payload) > 1024 * 1024 or b"\0" in payload:
                    raise InvalidInput("Скрипт: текстовый .sh до 1 МиБ")
                try:
                    payload.decode("utf-8")
                except UnicodeError as e:
                    raise InvalidInput("Скрипт должен быть в UTF-8") from e
            # Stage to the explicit LUNA owner directory first. Failure must not report upload success.
            result = await client.owner("POST", f"files/{kind}/{name}", content=payload, request_timeout=60)
            await asyncio.to_thread(self.assets.put, kind, name, payload)
            if kind == "scripts":
                source = payload.decode("utf-8")
                installed = await asyncio.to_thread(
                    self._modules.install_from_upload, client.config.id, name, source
                )
                return {"luna": result, "installed": True, "module_id": installed.id, "updated_from": installed.updated_from}
            return result
        if action == "shell":
            return await client.shell(" ".join(args))
        if action == "run_script":
            if len(args) != 1:
                raise InvalidInput("/run_script name.sh")
            # Execution path is supplied by the typed owner contract, never a vendor path guess.
            source = await asyncio.to_thread(
                self._modules.run_source, client.config.id, filename(args[0])
            )
            return await client.owner("POST", "scripts/run", json={"name": filename(args[0]), "source": source}, request_timeout=35)
        if action in {"system", "fastfetch"}:
            if not client.config.allow_owner_tools:
                return {"sensors": await client.sensors()}
            return await client.owner("GET", "system")
        if action == "network":
            import time
            start = time.monotonic()
            device = await client.device()
            return {"model": device.model, "luna_rtt_ms": round((time.monotonic() - start) * 1000), "reachable": True}
        if action == "discover":
            from .discovery import discover
            if len(args) != 1:
                raise InvalidInput("/discover IPv4-подсеть/24")
            return {"adb_candidates": await discover(args[0]), "verified_models": False,
                    "next": "Подключите LUNA через защищённый туннель; модель проверяется через /device"}
        if action == "cleanup":
            return await asyncio.to_thread(self.assets.cleanup)
        if action in {"photo", "video"}:
            source = client.config.camera_input
            if not source:
                raise Unavailable("Не настроена камера: задайте camera_input для этой станции")
            argv = ["ffmpeg", "-nostdin", "-hide_banner", "-loglevel", "error", "-i", source]
            if action == "photo":
                return await audio.process([*argv, "-frames:v", "1", "-vf", "scale=640:-2", "-f", "image2pipe", "-c:v", "mjpeg", "pipe:1"], b"", limit=4*1024*1024, timeout=20)
            if len(args) > 1 or (args and (not args[0].isdigit() or not 1 <= int(args[0]) <= 15)):
                raise InvalidInput("/video 1–15")
            return await audio.process([*argv, "-t", args[0] if args else "5", "-an", "-vf", "scale=640:-2", "-c:v", "libx264", "-preset", "ultrafast", "-movflags", "frag_keyframe+empty_moov", "-f", "mp4", "pipe:1"], b"", limit=20*1024*1024, timeout=35)
        if action == "custom":
            if not args:
                user = int(getattr(self, "_current_user", 0))
                return await self.module_list(client, user)
            if len(args) != 1:
                raise InvalidInput("/custom name.sh — пользовательская функция-скрипт")
            return await self.execute(client, "run_script", args)
        if action == "custom_add":
            if len(args) < 2 or not filename(args[0]).endswith(".sh"):
                raise InvalidInput("/custom_add имя.sh команда")
            return await asyncio.to_thread(self.assets.put, "scripts", args[0], ("#!/bin/sh\n" + " ".join(args[1:]) + "\n").encode())
        return NotImplemented
