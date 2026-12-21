import shutil
import subprocess

import pytest

from stationbot.modmeta import MAX_CFG, CfgKind, parse, parse_words
from stationbot.modules import MODULE_EXAMPLE, MODULE_EXAMPLE_HELP


def test_parse_meta_and_cfg():
    src = """#!/bin/sh
# meta name: Router
# meta version: 1.0.0
# meta words: reboot router
# cfg IP | text | 192.168.0.1 | Router IP
# cfg TEST | bool | no | Dry run
echo ok
"""
    meta = parse(src)
    assert meta.name == "Router"
    assert meta.version == "1.0.0"
    assert "reboot router" in meta.words
    assert len(meta.cfg) == 2
    assert meta.cfg[0].key == "IP" and meta.cfg[0].kind == CfgKind.TEXT
    assert meta.cfg[1].kind == CfgKind.BOOL


def test_parse_words():
    assert parse_words("A, B") == ["a", "b"]


def test_module_example_template_declares_every_header_field_and_cfg_type():
    meta = parse(MODULE_EXAMPLE)
    assert meta.name == "Пример модуля"
    assert meta.version == "1.0.0"
    assert meta.author and meta.desc
    assert meta.words == ["пример модуля", "проверь адрес"]
    assert meta.silence is False and meta.confirm is False
    assert {field.kind for field in meta.cfg} == set(CfgKind)
    assert len(meta.cfg) <= MAX_CFG
    by_key = {field.key: field for field in meta.cfg}
    assert by_key["TIMEOUT"].default == "5"
    assert by_key["DRY_RUN"].default == "1"
    assert by_key["TOKEN"].default == ""
    assert all(field.doc for field in meta.cfg)


def test_module_example_header_fits_the_parsed_window_and_has_no_secret_value():
    assert MODULE_EXAMPLE.startswith("#!/bin/sh\n")
    assert len(MODULE_EXAMPLE.splitlines()) < 80
    assert "CFG_TOKEN" not in MODULE_EXAMPLE


def test_module_example_help_names_every_cfg_type_and_header_key():
    text = "\n".join(MODULE_EXAMPLE_HELP)
    for word in ("bool", "int", "text", "secret", "name", "version", "developer", "description", "words", "silence", "confirm", "CFG_"):
        assert word in text


@pytest.mark.skipif(shutil.which("sh") is None, reason="sh is not installed")
def test_module_example_is_valid_shell(tmp_path):
    script = tmp_path / "module-example.sh"
    script.write_text(MODULE_EXAMPLE, encoding="utf-8")
    assert subprocess.run(["sh", "-n", str(script)], capture_output=True, check=False).returncode == 0
