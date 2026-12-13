"""Regenerate presentation golden cases from the Python implementation."""
import json
import pathlib
import sys

root = pathlib.Path(__file__).resolve().parents[3]
sys.path.insert(0, str(root / "src"))
from stationbot.presentation import result_card  # noqa: E402

TZ = "Europe/Moscow"
cases = [
    ("status", {"station": "A", "model": "m", "online": True, "runtime_version": "3.1.0"}),
    ("status", {"online": False}),
    ("volume_get", {"percent": 40}), ("volume", {"percent": 100}), ("volume_get", {"percent": 0}), ("volume", {}),
    ("health", {"model": "m", "sensors": [{"kind": "temperature", "value": 41.5, "unit": "celsius"}, {"kind": "ambient_light", "value": None, "unit": "lux"}, {"kind": "x", "value": 3, "unit": "u<"}]}),
    ("system", {"sensors": [], "uptime": "93784.12 1000", "memory": "MemTotal: 262144 kB\nMemAvailable: 131072 kB\n", "load": "0.10 0.20 0.30 1/100 5", "wireless": {"rssi": -50, "ssid": "a&b"}, "network": "wlan0: 0000 70. -55. 0"}),
    ("network", {"model": "m", "luna_rtt_ms": 12, "reachable": True}),
    ("media_get", {"providers": [], "selected": None}), ("media_get", {"providers": ["x"], "selected": "x"}), ("media", {"status": "accepted", "operation": {}}),
    ("shell", {"exit_code": 0, "stdout": "ok <b>", "stderr": "", "timed_out": False}),
    ("shell", {"exit_code": 2, "stdout": "", "stderr": "bad", "timed_out": True}),
    ("sounds", []), ("sounds", [{"kind": "sounds", "name": "a.wav", "bytes": 2048}, {"name": "big.wav", "bytes": 5242880}]),
    ("scripts", [{"name": "x.sh", "bytes": 10}]), ("firmware", []),
    ("plugins", [{"id": "p1", "enabled": True, "compatible": True, "running": True}, {"id": None, "enabled": False}]),
    ("history", [{"station": "a", "action": "volume", "status": "ok", "created": 1790000000}, {"action": "zzz", "status": "weird", "created": "bad"}]),
    ("dialogs", [{"question": "q<", "answer": "a" * 600, "created": 1790000000.5}]),
    ("suggestions", [{"user_id": 1, "text": "idea", "created": 1790000000}]),
    ("timers", [{"id": "abc", "station": "a", "due": 1790000000, "status": "pending"}]),
    ("audio_jobs", [{"id": "1", "state": "playing", "cleanup": "pending"}, {"state": "succeeded", "cleanup": "complete"}]),
    ("tts", {"id": "f4699352-dc59-4760-8c82-bf53e2bfcf0f", "state": "queued", "cleanup": "pending", "station_volume_percent": 30, "playback_volume_percent": 30}),
    ("tts", {"state": "zzz", "cleanup": "pending"}),
    ("clock_get", {"available": True}), ("clock_get", {"available": False}),
    ("capabilities", {"model": "m", "architecture": "a", "features": [], "ring_count": 3, "logo_count": 0}),
    ("discover", {"adb_candidates": ["10.0.0.5", "10.0.0.6"]}), ("stop", {"cancellation_requested": []}),
    ("cleanup", {"temporary_files_removed": 2}), ("sound_add", {"kind": "sounds", "name": "n.wav", "bytes": 1234, "sha256": "ab" * 32}),
    ("theme", "Тема сохранена"), ("theme_flags", "x"), ("ask", "Привет <b>"), ("led", "Подсветка: команда LUNA выполнена"),
    ("timer", "x" * 2100), ("custom", {"foo": 1}), ("plugins", {"foo": 1}), ("history", [1, "x"]),
]
output = [{"action": a, "value": v, "station": "Станция & 1", "timezone": TZ, "expected": result_card(a, v, "Станция & 1", TZ)} for a, v in cases]
(pathlib.Path(__file__).parent / "presentation_cases.json").write_text(json.dumps(output, ensure_ascii=False, indent=1), encoding="utf-8")
print(len(output), "cases")
