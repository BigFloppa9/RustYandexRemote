from stationbot.assets import Assets
from stationbot.modules import Modules


def test_install_preserves_voice_and_cfg(tmp_path):
    assets = Assets(tmp_path)
    mods = Modules(assets)
    src1 = """#!/bin/sh
# meta name: Demo
# meta words: hello
# cfg IP | text | 1.1.1.1 | ip
echo 1
"""
    mods.install_from_upload("st1", "demo.sh", src1)
    action = mods.get("st1", mods.load("st1")[1].id)
    mods.set_voice("st1", action.id, "custom, phrase")
    mods.cfg_set("st1", action.id, 0, "9.9.9.9")
    mods.set_enabled("st1", action.id, True)
    src2 = src1.replace("hello", "ignored")
    installed = mods.install_from_upload("st1", "demo.sh", src2)
    action2 = mods.get("st1", installed.id)
    assert action2.voice == ["custom", "phrase"]
    assert action2.cfg[0].value == "9.9.9.9"
    assert action2.enabled is True


def test_run_source_exports_cfg(tmp_path):
    assets = Assets(tmp_path)
    mods = Modules(assets)
    src = """#!/bin/sh
# meta name: X
# cfg PORT | int | 80 | port
echo ok
"""
    mods.install_from_upload("st1", "x.sh", src)
    cmd = mods.run_source("st1", "x.sh")
    assert "CFG_PORT=" in cmd
