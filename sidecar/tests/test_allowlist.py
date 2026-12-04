"""The Python allowlist agrees with the fixture Rust and JavaScript also run."""
import json
import os

import pytest

from corelens_sidecar.allowlist import verdict

HERE = os.path.dirname(__file__)
CASES = os.path.join(HERE, "..", "..", "resources", "catalog", "allowlist-cases.json")

with open(CASES, encoding="utf-8") as f:
    cases = json.load(f)


@pytest.mark.parametrize("case", cases, ids=[c["command"][:40] or "(empty)" for c in cases])
def test_shared_case(case):
    assert verdict(case["command"]) == case["verdict"]


def test_at_least_twenty_cases():
    assert len(cases) >= 20


def test_not_a_string():
    assert verdict(42) == "not a string"
    assert verdict(None) == "not a string"


def test_a_semicolon_is_refused_whatever_follows_it():
    for command in ("show version ; reload", "show clock; show version", "show clock;show version", ";"):
        assert verdict(command) == 'carries a ";"', command


def test_run_do_and_vsh_are_never_a_first_word():
    for command in ("run show version", "do show running-config", "vsh -c x"):
        assert verdict(command) != "ok", command
    for word in ("run", "do", "vsh"):
        assert verdict(f"/{word} print") == f'forbidden verb "{word}"'
    assert verdict("show run | include ^hostname") == "ok"
