"""Rebuild synthetic Python Store v1 fixture; contains no real users or tokens."""
import asyncio
from pathlib import Path

from stationbot.store import Store


async def main():
    path = Path(__file__).with_name("python_v1.sqlite")
    if path.exists():
        path.unlink()
    store = Store(path, 123456)
    await store.open()
    try:
        await store.invite(123456, "fixture_user", "operator")
        # Use fixed synthetic data with no reliance on actual Telegram accounts.
        await store.write("UPDATE invites SET expires=?", (2000000000.0,))
        assert await store.claim(200001, "fixture_user")
        await store.approve(123456, 200001)
        await store.select(200001, "living_room")
        await store.begin_action("synthetic:1", 200001, "living_room", "volume")
        await store.write("UPDATE actions SET created=?", (1700000000.0,))
        await store.write("INSERT INTO timers VALUES (?,?,?,?,?,?)",
                          ("fixture1", 200001, 200001, "living_room", 2000000000.0, "pending"))
    finally:
        await store.close()


if __name__ == "__main__":
    asyncio.run(main())
