import json

from stationbot import __main__ as main


async def test_doctor_reports_optional_host_tools_without_failing(config, monkeypatch, capsys):
    class Client:
        def __init__(self, station):
            self.station = station

        async def device(self):
            from stationbot.luna import Device
            return Device(self.station.expected_model, "aarch64", frozenset(), 0, 0)

        async def close(self):
            pass

    monkeypatch.setattr(main, "Luna", Client)
    monkeypatch.setattr(main.shutil, "which", lambda name: "/usr/bin/ffmpeg" if name == "ffmpeg" else None)
    assert await main.doctor(config) == 0
    data = json.loads(capsys.readouterr().out)
    assert data["host_dependencies"]["ffmpeg"]["available"] is True
    assert data["host_dependencies"]["espeak-ng"]["available"] is False
    assert all(station["online"] for station in data["stations"].values())
