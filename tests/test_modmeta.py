from stationbot.modmeta import parse, parse_words, CfgKind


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
