import time
from datetime import datetime, timezone

import pytest_asyncio
from aiogram import Bot
from aiogram.client.session.base import BaseSession
from aiogram.methods import SendDocument, SendMessage
from aiogram.types import Chat, Message, Update, User

from stationbot.telegram import make_dispatcher


class RecordingSession(BaseSession):
    def __init__(self):
        super().__init__()
        self.sent = []

    async def close(self):
        pass

    async def make_request(self, bot, method, timeout=None):
        self.sent.append(method)
        if isinstance(method, (SendMessage, SendDocument)):
            return Message(message_id=100, date=datetime.now(timezone.utc),
                           chat=Chat(id=int(method.chat_id), type="private"),
                           text=method.text if isinstance(method, SendMessage) else None)
        return True

    async def stream_content(self, url, headers=None, timeout=30, chunk_size=65536, raise_for_status=True):
        yield b""


@pytest_asyncio.fixture
async def bot():
    session = RecordingSession()
    bot = Bot("123456789:" + "a" * 35, session=session)
    yield bot
    await session.close()


def update(text, *, user=1, private=True, mid=1):
    return Update.model_validate({"update_id": mid, "message": {
        "message_id": mid, "date": int(time.time()), "text": text,
        "from": {"id": user, "is_bot": False, "first_name": "Owner", "username": "friend"},
        "chat": {"id": user if private else -1000001, "type": "private" if private else "supergroup"}}})


async def test_menu_uses_live_capabilities_and_never_mutates(service, bot):
    dp = make_dispatcher(service)
    await dp.feed_update(bot, update("/menu"))
    menu = bot.session.sent[-1]
    labels = [b.text for row in menu.reply_markup.inline_keyboard for b in row]
    assert "🕒 Часы" in labels
    assert "🌈 Подсветка" in labels
    assert all(r.method == "GET" for r in service.fakes[0].requests)
    await service.store.select(1, "station")
    await dp.feed_update(bot, update("/menu", mid=2))
    menu = bot.session.sent[-1]
    assert all(b.text != "🕒 Часы" for row in menu.reply_markup.inline_keyboard for b in row)


async def test_max_menu_and_help_hide_unavailable_sections(service, bot):
    from dataclasses import replace

    import httpx

    from stationbot.luna import Luna
    from stationbot.max_gateway import FEATURES

    config = replace(service.clients["mini"].config, expected_model="yandexstation_max")
    async def reply(request):
        if request.url.path.endswith("/device"):
            return httpx.Response(200, json={"model": "yandexstation_max", "architecture": "aarch64",
                                             "features": FEATURES, "led": {"ring_count": 0}})
        return httpx.Response(404)
    old = service.clients["mini"]
    client = Luna(config, transport=httpx.MockTransport(reply))
    service.clients["mini"] = client
    try:
        dp = make_dispatcher(service)
        for index, command in enumerate(("/menu", "/features"), 1):
            await dp.feed_update(bot, update(command, mid=index))
            labels = [b.text for row in bot.session.sent[-1].reply_markup.inline_keyboard for b in row]
            assert any("Громкость" in label for label in labels)
            assert any("Камера" in label for label in labels)
            assert any("Бэкап" in label for label in labels)
            assert not any(word in label for label in labels for word in ("Интерком", "Диагностика", "Плеер", "Подсветка", "Запись"))
        await dp.feed_update(bot, update("/health", mid=3))
        assert "не поддерживается" in bot.session.sent[-1].text
    finally:
        await client.close()
        service.clients["mini"] = old


async def test_soundboard_keyboard_accepts_action_result(service):
    from stationbot.ui import Interface

    keyboard = await Interface(service).keyboard(1, "mini", "sounds", {"state": "queued", "id": "example"})
    labels = [button.text for row in keyboard.inline_keyboard for button in row]
    assert "➕ Добавить звук" in labels


async def test_record_caption_reports_actual_wav_duration(service, bot):
    dp = make_dispatcher(service)
    await dp.feed_update(bot, update("/record 10"))
    document = next(item for item in bot.session.sent if isinstance(item, SendDocument))
    assert "Длительность записи: 1.00 сек." in document.caption
    assert "Запись короче запрошенных 10 сек." in document.caption


async def test_record_caption_does_not_warn_for_complete_recording(service, bot):
    dp = make_dispatcher(service)
    await dp.feed_update(bot, update("/record 1"))
    document = next(item for item in bot.session.sent if isinstance(item, SendDocument))
    assert "Длительность записи: 1.00 сек." in document.caption
    assert "Запись короче" not in document.caption


async def test_relative_alarm_is_durable_and_cannot_be_created_by_viewer(service, bot):
    dp = make_dispatcher(service)
    before = time.time()
    await dp.feed_update(bot, update("/alarm 10m"))
    timers = await service.store.rows("SELECT user_id,due,status FROM timers")
    assert len(timers) == 1 and timers[0]["user_id"] == 1 and timers[0]["status"] == "pending"
    assert before + 599 <= timers[0]["due"] <= time.time() + 600
    await service.store.write("INSERT INTO members VALUES (2,'viewer')")
    await dp.feed_update(bot, update("/alarm 30s", user=2, mid=2))
    await dp.feed_update(bot, update("/alarm 99999h", mid=3))
    assert len(await service.store.rows("SELECT id FROM timers")) == 1
    assert not service.fakes[0].requests


async def test_suggestions_are_visible_only_to_owner(service, bot):
    await service.store.write("INSERT INTO suggestions VALUES (?,?,?)", (1, "private owner suggestion", time.time()))
    dp = make_dispatcher(service)
    await service.store.write("INSERT INTO members VALUES (2,'operator')")
    await dp.feed_update(bot, update("/suggestions", user=2))
    assert "private owner suggestion" not in bot.session.sent[-1].text
    await dp.feed_update(bot, update("/suggestions", mid=2))
    assert "private owner suggestion" in bot.session.sent[-1].text


async def test_unauthorized_and_groups_never_reach_luna(service, bot):
    dp = make_dispatcher(service)
    await dp.feed_update(bot, update("/volume 100", user=99))
    await dp.feed_update(bot, update("/record 10", private=False, mid=2))
    assert not service.fakes[0].requests
    assert not service.fakes[1].requests
    assert not bot.session.sent


async def test_firmware_inventory_does_not_flash_or_use_shell(service, bot):
    await make_dispatcher(service).feed_update(bot, update("/firmware"))
    assert "Сохранённых образов пока нет" in bot.session.sent[-1].text
    assert bot.session.sent[-1].parse_mode == "HTML" and bot.session.sent[-1].reply_markup
    assert not service.fakes[0].requests


async def test_recording_uploaded_from_memory(service, bot, tmp_path):
    before = set(tmp_path.rglob("*.wav"))
    await make_dispatcher(service).feed_update(bot, update("/record 1"))
    sent = bot.session.sent[-1]
    assert isinstance(sent, SendDocument)
    assert sent.document.data.startswith(b"RIFF")
    assert set(tmp_path.rglob("*.wav")) == before


async def test_invited_user_still_cannot_control_before_approval(service, bot):
    await service.store.invite(1, "friend", "operator")
    dp = make_dispatcher(service)
    await dp.feed_update(bot, update("/start", user=2))
    assert "подтверждения" in bot.session.sent[-1].text
    await dp.feed_update(bot, update("/volume 90", user=2, mid=2))
    assert not service.fakes[0].requests


async def test_viewer_cannot_forge_mutation_callback(service, bot):
    await service.store.write("INSERT INTO members VALUES (2,'viewer')")
    event = Update(update_id=1, callback_query={
        "id": "forged", "from_user": User(id=2, is_bot=False, first_name="Viewer"),
        "chat_instance": "x", "data": "act:mini:audio_test",
        "message": Message(message_id=1, date=datetime.now(timezone.utc), chat=Chat(id=2, type="private"))})
    await make_dispatcher(service).feed_update(bot, event)
    assert not service.fakes[0].requests
    assert "Недопустимая" in bot.session.sent[-1].text


async def test_module_example_sends_template_file_and_a_separate_help_message(service, bot):
    dp = make_dispatcher(service)
    await dp.feed_update(bot, update("/module_example"))
    document = next(item for item in bot.session.sent if isinstance(item, SendDocument))
    assert document.document.filename == "module-example.sh"
    assert "Запись готова" not in (document.caption or "")
    texts = [item.text for item in bot.session.sent if isinstance(item, SendMessage)]
    help_message = next(text for text in texts if "Как устроен модуль" in text)
    assert "# cfg" in help_message and "CFG_" in help_message
    assert "<" not in help_message.replace("<b>", "").replace("</b>", "")
    assert not service.fakes[0].requests
