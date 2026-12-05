"""
Every template a catalog names is run over ntc-templates' own
fixtures (resources/templates/tests/<platform>/<template>/*.raw) and must
give exactly the rows in the matching .yml. These are the same files the
Phase-2 Rust engine must pass.
"""
import glob
import os

import pytest
import yaml

from corelens_sidecar.parse import ParseError, parse, set_templates_dir

ROOT = os.path.join(os.path.dirname(__file__), "..", "..")
NTC = os.path.join(ROOT, "resources", "templates", "ntc")
TESTS = os.path.join(ROOT, "resources", "templates", "tests")

set_templates_dir(NTC)


def also_from_index():
    """first template -> the templates the same index row joins after it."""
    out = {}
    with open(os.path.join(NTC, "index"), encoding="utf-8") as f:
        for line in f:
            line = line.strip()
            if not line or line.startswith("#") or line.startswith("Template,"):
                continue
            names = [t.strip().removesuffix(".textfsm") for t in line.split(",")[0].split(":")]
            out.setdefault(names[0], names[1:])
    return out


def fixture_pairs():
    """Every vendored pair — the same set crates/corelens-catalog/tests/ntc_conformance.rs runs."""
    also = also_from_index()
    pairs = []
    for platform in sorted(os.listdir(TESTS)):
        pdir = os.path.join(TESTS, platform)
        if not os.path.isdir(pdir):
            continue
        for command in sorted(os.listdir(pdir)):
            name = f"{platform}_{command}"
            for raw in sorted(glob.glob(os.path.join(pdir, command, "*.raw"))):
                yml = raw[:-4] + ".yml"
                if os.path.exists(yml):
                    pairs.append((name, also.get(name, []), raw, yml))
    return pairs


PAIRS = fixture_pairs()


def test_the_catalogs_name_templates_with_fixtures():
    assert len(PAIRS) >= 519, len(PAIRS)


@pytest.mark.parametrize("name,also,raw,yml", PAIRS, ids=[os.path.relpath(r, TESTS) for _, _, r, _ in PAIRS])
def test_fixture(name, also, raw, yml):
    with open(raw, encoding="utf-8") as f:
        text = f.read()
    with open(yml, encoding="utf-8") as f:
        expected = yaml.safe_load(f)["parsed_sample"]
    rows = parse(f"textfsm:{name}", text, [f"textfsm:{a}" for a in also])
    assert rows == expected


def test_an_empty_json_reply_is_no_rows_not_a_parse_error():
    # NX-OS prints nothing at all for `… | json` when the table is empty
    # (no port-channels, no trunks); that is a table with no rows.
    assert parse("json", "") == []
    assert parse("json", "  \r\n") == []


# Replies Python's json module would read but the collector cannot carry:
# the non-standard constants, numbers beyond a double, an unpaired
# surrogate escape, and nesting past the limit the collector reads to.
# Each is a parse error, as the Rust reader makes it, never rows that
# cannot be sent back as JSON.
UNREADABLE_JSON = [
    "NaN",
    "Infinity",
    "-Infinity",
    '[{"a": 1}, {"b": Infinity}]',
    '{"x": NaN}',
    '{"x": 1e400}',
    "-1e400",
    "[1.8e308]",
    "1" * 400,
    "-" + "1" * 5000,
    '{"s": "\\ud800"}',
    '{"\\udc00": 1}',
    '["a\\ud83d"]',
    "[" * 101 + "]" * 101,
    '{"a": ' + "[" * 100 + "]" * 100 + "}",
    "[" * 200 + "]" * 200,
    "[" * 5000 + "]" * 5000,
]


@pytest.mark.parametrize("raw", UNREADABLE_JSON, ids=range(len(UNREADABLE_JSON)))
def test_json_the_collector_cannot_carry_is_a_parse_error(raw):
    with pytest.raises(ParseError, match="^json: "):
        parse("json", raw)


def test_json_at_the_edges_of_what_the_collector_carries_is_read():
    assert parse("json", "[" * 100 + "]" * 100) == [{"json": eval("[" * 100 + "]" * 100)}]
    assert parse("json", '[{"a": ' + "[" * 98 + "]" * 98 + "}]")[0]["a"] == eval("[" * 98 + "]" * 98)
    assert parse("json", "[1.7976931348623157e308, 5e-324, 1e-400]") == [{"json": [1.7976931348623157e308, 5e-324, 0.0]}]
    assert parse("json", "1" * 300) == [{"json": int("1" * 300)}]
    assert parse("json", '{"k": "\\ud83d\\ude00"}') == [{"json": {"k": "\U0001F600"}}]
