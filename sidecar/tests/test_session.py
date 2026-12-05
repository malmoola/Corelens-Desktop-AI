"""The session wrapper, without a network."""

from corelens_sidecar.session import Session

AUTH = {"username": "reader", "password": "not-a-real-password"}
TIMEOUTS = {"connect_ms": 1000, "auth_ms": 1000}


def test_a_fortios_session_can_be_built():
    # Scrapli's fortinet_fortios platform takes no auth_secondary.
    s = Session("t", "192.0.2.1", 22, "fortios", AUTH, {}, TIMEOUTS, lambda *a, **k: None)
    assert s.conn is not None


def test_every_named_platform_can_be_built():
    from corelens_sidecar.session import PLATFORMS

    for os_name in PLATFORMS:
        Session("t", "192.0.2.1", 22, os_name, AUTH, {}, TIMEOUTS, lambda *a, **k: None)


def test_the_fingerprint_session_turns_the_pager_off_first():
    # A Catalyst's `show version` stopped at --More-- and the switch closed the connection.
    s = Session("t", "192.0.2.1", 22, "generic", AUTH, {}, TIMEOUTS, lambda *a, **k: None)
    sent = []

    class R:
        result = ""

    s.conn.open = lambda: None
    s.conn.get_prompt = lambda: "SW1#"
    s.conn.send_command = lambda cmd, **kw: (sent.append(cmd), R())[1]
    s.open()
    assert sent and sent[0] == "terminal length 0", sent


def test_a_refusal_the_catalog_names_is_not_stored_as_answered():
    # FortiOS 7.6 answers `diagnose ip address list` with "Unknown action 0",
    # which scrapli's FortiOS driver does not list; the catalog's list was never passed on.
    spec = {"failed_when_contains": ["Unknown action", "command parse error"]}
    s = Session("t", "192.0.2.1", 22, "fortios", AUTH, spec, TIMEOUTS, lambda *a, **k: None)

    class R:
        def __init__(self, result, markers):
            self.result = result
            self.failed = any(m in result for m in markers)

    def send(cmd, **kw):
        # What scrapli does: the markers passed, or the driver's own when none are.
        markers = kw.get("failed_when_contains")
        return R("Unknown action 0\n", s.conn.failed_when_contains if markers is None else markers)

    s.conn.send_command = send
    status, _, _ = s.run("diagnose ip address list", 5000)
    assert status == "unsupported"


def test_an_ftd_runs_on_the_catalog_s_bare_prompt():
    # The ASA catalog's cisco_ftd variant: the generic driver with its `>`,
    # not the ASA's `name>`, which an FTD never draws, and its pager answered.
    import pathlib

    import yaml

    catalog = yaml.safe_load((pathlib.Path(__file__).parents[2] / "resources/catalog/cisco_asa.yaml").read_text())
    (ftd,) = [v for v in catalog["session"]["variants"] if v["os"] == "cisco_ftd"]
    s = Session("t", "192.0.2.1", 22, "cisco_ftd", AUTH, ftd["session"], TIMEOUTS, lambda *a, **k: None)
    assert s.generic
    assert s.conn.comms_prompt_pattern == r"^>\s?$"
    assert s._answers_more()


def test_a_banner_question_is_answered_before_anything_else_is_typed():
    # FortiOS with a post-login banner to accept: any key but `a` at its
    # question ends the session, and scrapli's generic driver would send a
    # line end to find the prompt the moment the session opened.
    spec = {"prompt_pattern": r"[\w_-]+ (\([\w-]+\) )?[$#]", "banner": {"prompt": "(Press 'a' to accept):", "answer": "a"}}
    s = Session("t", "192.0.2.1", 22, "fortios", AUTH, spec, TIMEOUTS, lambda *a, **k: None)
    typed = []
    s.conn.transport.open = lambda: None
    s.conn.channel.open = lambda: None
    s.conn.channel.write = lambda text, redacted=False: typed.append(text)
    s.conn.channel.send_return = lambda: typed.append("\n")
    s.conn.get_prompt = lambda: (typed.append("<get_prompt>"), "FGT-1 #")[1]
    s._waiting = lambda wait: "This is a FortiGate.\n(Press 'a' to accept):"
    s.open()
    assert typed[0] == "a", typed
    assert "<get_prompt>" in typed and typed.index("<get_prompt>") > 0, typed
