"""The session's rules, without a network."""

import re

import pytest
from scrapli.exceptions import ScrapliConnectionError, ScrapliTimeout

from corelens_sidecar.session import Session, SessionError

AUTH = {"username": "reader", "password": "not-a-real-password"}
TIMEOUTS = {"connect_ms": 1000, "auth_ms": 1000}


class Reply:
    def __init__(self, result="", failed=False):
        self.result = result
        self.failed = failed


class FakeChannel:
    """Scrapli's channel as the paged reader uses it: what is typed is
    recorded, Enter answers from the script, and an answer holding a pager
    marker (`--More-- `, the ASA's and FTD's `<--- More --->`, less's
    `lines 1-24 `, Junos's `---(more 40%)---`) stops there until a space is
    typed."""

    def __init__(self, conn):
        self.conn = conn
        self.typed = ""
        self.out = []
        self.pages = []

    def _channel_lock(self):
        import contextlib
        return contextlib.nullcontext()

    def write(self, text):
        if text == " " and self.pages:
            self.out.append(self.pages.pop(0))
            return
        self.typed += text

    def _read_until_input(self, _b):
        return b""

    def send_return(self):
        cmd, self.typed = self.typed, ""
        self.conn.sent.append(cmd)
        answer = self.conn.script.get(cmd, "")
        if isinstance(answer, Exception):
            raise answer
        # Split after each pager marker, the marker kept with its page.
        pieces = re.split(r"(\x1b\[7m--More--\x1b\[m|--More--, next page: Space, next line: Return key, quit: Control-c|--More-- \(q\) quit \(u\) pageup \(/\) search \(n\) repeat|Press <SPACE> to continue or <Q> to quit:|--More-- |<--- More --->|lines \d+-\d+ |---\(more \d+%\)---|  ---- More ----|-- MORE --, next page: Space, next line: Enter, quit: Control-C|More: <space>,  Quit: q or CTRL\+Z, One line: <return> )", answer)
        whole = [pieces[i] + pieces[i + 1] for i in range(0, len(pieces) - 1, 2)] + [pieces[-1] + "\n" + self.conn.prompt]
        self.out.append("\n" + whole[0])
        self.pages = whole[1:]

    def read(self):
        return self.out.pop(0).encode() if self.out else b""


class FakeConn:
    """Enough of a scrapli connection for the rules: records what is sent,
    answers from a script, raises what the script says."""

    def __init__(self, script=None, prompt="SW1#"):
        self.sent = []
        self.script = script or {}
        self.prompt = prompt
        self.closed = False
        self.interactive = []
        self.failed_when_contains = []
        self.comms_prompt_pattern = r"^.*[>#$%\]]\s*$"
        self.channel = FakeChannel(self)

    def open(self):
        pass

    def close(self):
        self.closed = True

    def get_prompt(self):
        return self.prompt

    def send_command(self, cmd, **kw):
        self.sent.append(cmd)
        answer = self.script.get(cmd, "")
        if isinstance(answer, Exception):
            raise answer
        return Reply(answer)

    def send_interactive(self, steps, **kw):
        self.interactive.append(steps)
        return Reply("")


def session(spec=None, os_name="generic", conn=None):
    s = Session("t", "192.0.2.1", 22, os_name, AUTH, spec or {}, TIMEOUTS, lambda *a, **k: None)
    s.conn = conn or FakeConn()
    return s


def test_a_timed_out_command_closes_the_session_and_says_so():
    # Scrapli closes the transport on a timeout; the sidecar must not
    # go on as if the session were alive.
    s = session(conn=FakeConn({"show tech": ScrapliTimeout("x")}))
    status, _, _ = s.run("show tech", 100)
    assert status == "timeout"
    assert s.conn.closed
    with pytest.raises(SessionError) as e:
        s.run("show version", 100)
    assert e.value.status == "error" and "timed out" in str(e.value)
    with pytest.raises(SessionError):
        s.switch({"name": "x"})


class _NoPromptConn(FakeConn):
    """A device that logs in and then never shows a prompt the catalog
    knows: scrapli's read runs out of time on the channel and reports it as
    the end of the connection."""

    def __init__(self, cause):
        super().__init__()
        self.cause = cause

    def open(self):
        try:
            raise self.cause
        except Exception as exc:
            raise ScrapliConnectionError("encountered EOF reading from transport; typically means the device closed the connection") from exc


def test_a_prompt_that_never_comes_at_open_is_a_timeout():
    s = session(os_name="cisco_asa", conn=_NoPromptConn(TimeoutError("timed out")))
    with pytest.raises(SessionError) as e:
        s.open()
    assert e.value.status == "timeout"


def test_a_device_that_ends_the_connection_at_open_is_an_error():
    s = session(os_name="cisco_asa", conn=_NoPromptConn(EOFError()))
    with pytest.raises(SessionError) as e:
        s.open()
    assert e.value.status == "error"


def test_an_open_that_fails_after_the_handshake_closes_the_connection():
    # A failure in the context check leaves no VTY line behind.
    spec = {"contexts": {"kind": "vdom", "detect": {"cmd": "get system status", "match": "^Virtual domain configuration: multiple"}, "enter": ["config vdom", "edit {vdom}"], "leave": ["end"]}}
    s = session(spec, os_name="fortios", conn=FakeConn({"get system status": ScrapliTimeout("slow")}))
    with pytest.raises(SessionError):
        s.open()
    assert s.conn.closed


def test_an_escalate_step_outside_the_vocabulary_is_refused():
    # The one catalog literal that reached the device unchecked.
    spec = {"privilege_levels": {"privilege_exec": {"pattern": "#\\s*$", "escalate": "configure terminal"}}, "default_privilege": "privilege_exec"}
    conn = FakeConn(prompt="SW1>")
    s = session(spec, conn=conn)
    with pytest.raises(SessionError) as e:
        s.open()
    assert e.value.status == "refused"
    assert conn.interactive == [], "nothing interactive was sent"
    assert "configure terminal" not in " ".join(conn.sent)


def test_a_catalog_s_escalate_prompt_is_read_as_a_pattern_as_the_rust_engine_reads_it():
    # Scrapli takes a response that is not `^…$` as literal text, so
    # `(?i)password` waited for those very characters and the 300 series'
    # `Password:` was never answered. Each catalog's escalate prompt is a
    # pattern, searched as the Rust engine searches it. It is the password's
    # question alone: the secret is never typed where `enable` asks a user
    # name first (an AOS-S manager user, an ICX `aaa authentication enable`).
    import pathlib

    import yaml
    from scrapli.channel.base_channel import BaseChannel

    catalogs = pathlib.Path(__file__).parents[2] / "resources/catalog"
    for os_name, asked in [("cisco_s300", "Password:"), ("aruba_os", "Password:"), ("ruckus_icx", "Password:"), ("aoss", "Password: "), ("cisco_ios", "Password: ")]:
        spec = yaml.safe_load((catalogs / f"{os_name}.yaml").read_text())["session"]
        level = spec["privilege_levels"][spec["default_privilege"]]
        conn = FakeConn(prompt="SW1>")
        s = session(spec, conn=conn)
        s._generic_on_open()
        ((step, (_, _, hidden)),) = conn.interactive
        assert step[0] == level["escalate"] and hidden, (os_name, step)
        pattern = BaseChannel._get_prompt_pattern(class_pattern="x", pattern=step[1])
        assert pattern.search(f"{level['escalate']}\n{asked}".encode()), (os_name, step[1])
        assert not pattern.search(f"{level['escalate']}\nSW1#".encode()), (os_name, step[1])
        for user_name in ("User Name:", "Username: ", "login: "):
            assert not pattern.search(f"{level['escalate']}\n{user_name}".encode()), (os_name, step[1], user_name)


def test_an_escalate_prompt_is_waited_for_as_the_pattern_it_is():
    # scrapli takes an expected response that is not wrapped in ^...$ as a
    # literal string, so a catalog's `(?i)password` would never be seen and
    # the session would time out at the device's "Password:" (ArubaOS,
    # ProCurve, the Small Business switches on the generic driver).
    from scrapli.channel.base_channel import BaseChannel

    for escalate_prompt, asked in (("(?i)password", "Password: "), ("(username|login|user name|password)", "Username: "), ("^[pP]assword:\\s?$", "Password:")):
        spec = {"privilege_levels": {"exec": {"pattern": ">\\s*$"}, "privilege_exec": {"pattern": "#\\s*$", "escalate": "enable", "escalate_auth": True, "escalate_prompt": escalate_prompt}}, "default_privilege": "privilege_exec"}
        conn = FakeConn(prompt="(MC-1) >")
        s = session(spec, conn=conn)
        s.open()
        (steps,) = conn.interactive
        expected = BaseChannel._get_prompt_pattern("unused", steps[0][1])
        assert expected.search(("\n" + asked).encode()), (escalate_prompt, expected.pattern)
        assert not expected.search(b"\n(MC-1) >"), escalate_prompt


def test_a_paging_fortigate_is_read_page_by_page_and_its_console_is_never_changed():
    # FortiOS stops paging only by a configuration change; the session answers --More-- instead.
    spec = {
        "contexts": {"kind": "vdom", "detect": {"cmd": "get system status", "match": "^Virtual domain configuration: multiple"}, "list": {"cmd": "diagnose sys vd list", "match": "^name=(\\S+)/"}, "enter_global": ["config global"], "enter": ["config vdom", "edit {vdom}"], "leave": ["end"]},
        "paging": {"answer_more": True},
    }
    conn = FakeConn({"get system status": "Version: FortiGate-100F\n--More-- Virtual domain configuration: multiple", "diagnose sys vd list": "name=root/root\nname=dmz/dmz\n", "get system interface physical": "port1\n--More-- \r         \rport2\n--More-- \r         \rport3"}, prompt="FGT (global) #")
    s = session(spec, os_name="fortios", conn=conn)
    s.open()
    assert s.contexts == ["dmz", "root"], "the VDOMs were read past a --More--"
    status, raw, _ = s.run("get system interface physical", 5000)
    assert status == "ok"
    assert raw.split() == ["port1", "port2", "port3"], repr(raw)
    s.close()
    assert not any(c.startswith(("config system", "set output")) for c in conn.sent), conn.sent


class _ChunkedChannel(FakeChannel):
    """A console whose answer to one command arrives in the pieces the
    script gives, one read each, the prompt after the last."""

    def send_return(self):
        cmd, self.typed = self.typed, ""
        self.conn.sent.append(cmd)
        pieces = self.conn.script.get(cmd, [""])
        self.out.extend(["\n" + pieces[0], *pieces[1:-1], pieces[-1] + "\n" + self.conn.prompt] if len(pieces) > 1 else ["\n" + pieces[0] + "\n" + self.conn.prompt])


def test_a_line_shaped_like_the_prompt_does_not_end_a_paged_reply():
    # A FortiOS reply is read as it arrives, and what has arrived can end
    # on a line the prompt's pattern matches: a description holding ` #`.
    # The reply ends at the prompt the device draws, not there.
    spec = {"prompt_pattern": r"[\w_-]+ (\([\w-]+\) )?[$#]", "paging": {"answer_more": True}}
    conn = FakeConn({"show system interface": [
        'config system interface\n    edit "port4"\n        set description "Rack #4 uplink"',
        '\n        set vdom "root"\n    next\nend',
    ]}, prompt="LAB-FW # ")
    conn.comms_prompt_pattern = spec["prompt_pattern"]
    conn.channel = _ChunkedChannel(conn)
    s = session(spec, os_name="fortios", conn=conn)
    s.open()
    status, raw, _ = s.run("show system interface", 5000)
    assert status == "ok"
    assert raw.splitlines()[-1] == "end", repr(raw)
    assert 'set vdom "root"' in raw
    assert "LAB-FW" not in raw


def test_a_line_shaped_like_the_prompt_with_nothing_after_it_ends_the_reply():
    # A prompt the session has not seen before (a context just entered) is
    # believed once nothing has followed it for a moment.
    spec = {"prompt_pattern": r"[\w_-]+ (\([\w-]+\) )?[$#]", "paging": {"answer_more": True}}
    conn = FakeConn({"get system status": ["Version: FortiGate-60F v7.4.4", "\nHostname: LAB-FW"]}, prompt="LAB-FW # ")
    conn.comms_prompt_pattern = spec["prompt_pattern"]
    conn.channel = _ChunkedChannel(conn)
    s = session(spec, os_name="fortios", conn=conn)
    conn.prompt = "LAB-FW (root) # "
    status, raw, _ = s.run("get system status", 5000)
    assert status == "ok"
    assert raw.splitlines() == ["Version: FortiGate-60F v7.4.4", "Hostname: LAB-FW"], repr(raw)


class _SilentRead(FakeConn):
    """A command the device says nothing to for longer than the channel
    waits: scrapli reports the read that ran out of time as the end of the
    connection, with the timeout as its cause."""

    def send_command(self, cmd, **kw):
        self.sent.append(cmd)
        try:
            raise TimeoutError("timed out")
        except TimeoutError as exc:
            raise ScrapliConnectionError("encountered EOF reading from transport; typically means the device closed the connection") from exc


def test_a_command_s_read_that_ran_out_of_time_is_a_timeout_not_a_lost_connection():
    s = session(conn=_SilentRead())
    s.os = "cisco_ios"
    status, _, _ = s.run("show inventory", 100)
    assert status == "timeout"
    assert s.conn.closed
    with pytest.raises(SessionError) as e:
        s.run("show version", 100)
    assert "timed out" in str(e.value)


def test_the_channel_may_stay_silent_for_as_long_as_a_command_may_take():
    # The channel's read timeout is the login's wait; a command allowed a
    # minute that printed nothing for longer than the login wait was lost.
    conn = FakeConn({"show running-config": "hostname SW1"})
    waits = []

    class _Transport:
        def _set_timeout(self, value):
            waits.append(value)

    conn.transport = _Transport()
    s = session(conn=conn)
    s.os = "cisco_ios"
    status, raw, _ = s.run("show running-config", 60000)
    assert (status, raw) == ("ok", "hostname SW1")
    assert waits and waits[-1] >= 60, waits


def test_a_context_the_device_did_not_list_is_refused():
    # `config vdom` / `edit <new>` / `end` would make one.
    spec = {"contexts": {"kind": "vdom", "detect": {"cmd": "get system status", "match": "^Virtual domain configuration: multiple"}, "list": {"cmd": "diagnose sys vd list", "match": "^name=(\\S+)/"}, "enter": ["config vdom", "edit {vdom}"], "leave": ["end"]}}
    conn = FakeConn({"get system status": "Virtual domain configuration: multiple", "diagnose sys vd list": "Unknown action 0"}, prompt="FGT #")
    s = session(spec, os_name="fortios", conn=conn)
    s.open()
    with pytest.raises(SessionError) as e:
        s.switch({"name": "made-up"})
    assert e.value.status == "unsupported"
    assert "edit made-up" not in conn.sent


def test_a_private_key_given_as_text_is_refused_without_being_quoted():
    # Scrapli takes the key as a file path and would name the "path" in its error.
    auth = {"username": "reader", "private_key": "-----BEGIN OPENSSH PRIVATE KEY-----\nfixture-not-a-real-key\n-----END OPENSSH PRIVATE KEY-----"}
    with pytest.raises(SessionError) as e:
        Session("t", "192.0.2.1", 22, "generic", auth, {}, TIMEOUTS, lambda *a, **k: None)
    assert "fixture-not-a-real-key" not in str(e.value)
    assert e.value.status == "auth"


def test_the_pass_that_recognises_a_device_reads_past_less_and_junos_pagers():
    # Before the OS is known nothing has turned paging off: a Palo Alto pages
    # through less, which names the lines on screen and erases the line with
    # an escape code; Junos says how far through the reply it is.
    conn = FakeConn({
        "show system info": "hostname: PA-1\nlines 1-1 \r\x1b[Kmodel: PA-3220\nlines 2-2 \r\x1b[Kmulti-vsys: off",
        "show version": "Hostname: ex-1\n---(more 33%)---\r                \rModel: ex2300-24p\n---(more 66%)---\r                \rJunos: 23.4R1",
    }, prompt="admin@PA-1>")
    s = session(conn=conn)
    status, raw, _ = s.run("show system info", 5000)
    assert status == "ok"
    assert raw.split("\n") == ["hostname: PA-1", "model: PA-3220", "multi-vsys: off"], repr(raw)
    status, raw, _ = s.run("show version", 5000)
    assert status == "ok"
    assert raw.split("\n") == ["Hostname: ex-1", "Model: ex2300-24p", "Junos: 23.4R1"], repr(raw)


def test_the_pass_that_recognises_a_device_takes_out_each_pager_and_its_wipe():
    # IOS and EOS stop at ` --More-- ` and wipe it with backspaces, NX-OS
    # draws its marker in reverse video and erases the line, the ASA and
    # the FTD wipe with spaces between carriage returns: none of it is left
    # in the reply.
    bs = "\x08" * 10 + " " * 10 + "\x08" * 10
    aruba = "-- MORE --, next page: Space, next line: Enter, quit: Control-C"
    s300 = "More: <space>,  Quit: q or CTRL+Z, One line: <return> "
    cw = "\x1b[16D" + " " * 16 + "\x1b[16D"
    cases = {
        "SW1#": "Cisco IOS Software\nline 2\n --More-- " + bs + "SW1 uptime is 1 week\nline 4\n --More-- " + bs + "last",
        "N9K#": "Cisco Nexus Operating System\nline 2\n\x1b[7m--More--\x1b[m\r\x1b[KN9K uptime is 1 week\nline 4\n\x1b[7m--More--\x1b[m\r\x1b[Klast",
        "ASA#": "Cisco Adaptive Security Appliance\nline 2\n<--- More --->\r              \rASA up 1 week\nline 4\n<--- More --->\r              \rlast",
        # Where the carriage returns are dropped the wipe is the marker's
        # width in spaces, and an indent after it is the line's own.
        "FW#": "Cisco Adaptive Security Appliance\nline 2\n<--- More --->" + " " * 14 + "   FW up 1 week\nline 4\n<--- More --->" + " " * 14 + "last",
        # AOS-CX and AOS-S: a whole line of help after `-- MORE --`, erased
        # with the line once the space is pressed.
        "CX1#": "AOS-CX\nline 2\n" + aruba + "\r\x1b[KCX1 uptime is 1 week\nline 4\n" + aruba + "\r\x1b[Klast",
        # The Cisco 300 series: its line of keys, spaces over it between
        # carriage returns.
        "SG1#": "SW version\nline 2\n" + s300 + "\r" + " " * len(s300) + "\rSG1 up 1 day\nline 4\n" + s300 + "\r" + " " * len(s300) + "\rlast",
        # Comware and VRP put two spaces before `---- More ----` and wipe it
        # by moving the cursor back over it, blanking it and moving back.
        "<SW1>": "HPE Comware Software\nline 2\n  ---- More ----" + cw + "SW1 uptime is 1 week\nline 4\n  ---- More ----" + cw + "last",
    }
    # FastIron, ExtremeXOS and ArubaOS draw longer markers, wiped with their
    # width in spaces between carriage returns: each is taken out whole.
    for prompt, marker in (("ICX#", "--More--, next page: Space, next line: Return key, quit: Control-c"), ("X440.1 #", "Press <SPACE> to continue or <Q> to quit:"), ("(MC-1) #", "--More-- (q) quit (u) pageup (/) search (n) repeat")):
        wipe = "\r" + " " * len(marker) + "\r"
        cases[prompt] = "Version\nline 2\n" + marker + wipe + "SW1 uptime is 1 week\nline 4\n" + marker + wipe + "last"
    answered = {"SW1#": "SW1 uptime is 1 week", "N9K#": "N9K uptime is 1 week", "ASA#": "ASA up 1 week", "FW#": "   FW up 1 week", "<SW1>": "SW1 uptime is 1 week", "ICX#": "SW1 uptime is 1 week", "X440.1 #": "SW1 uptime is 1 week", "(MC-1) #": "SW1 uptime is 1 week", "CX1#": "CX1 uptime is 1 week", "SG1#": "SG1 up 1 day"}
    for prompt, answer in cases.items():
        s = session(conn=FakeConn({"show version": answer}, prompt=prompt))
        status, raw, _ = s.run("show version", 5000)
        assert status == "ok"
        assert raw.split("\n")[1:] == ["line 2", answered[prompt], "line 4", "last"], (prompt, repr(raw))


def _ftd_session():
    import pathlib

    import yaml

    catalog = yaml.safe_load((pathlib.Path(__file__).parents[2] / "resources/catalog/cisco_asa.yaml").read_text())
    (ftd,) = [v for v in catalog["session"]["variants"] if v["os"] == "cisco_ftd"]
    conn = FakeConn({
        "show version": "-------------------[ FTD-1 ]--------------------\nModel : Cisco Firepower 1120 Threat Defense\n<--- More --->\r              \rUUID : 0\n------------------------------------------------\n<--- More --->\r              \rCisco Adaptive Security Appliance Software Version 9.20(2)",
        "show conn": "Invalid command: show conn",
        "show xlate": "Syntax error: Illegal parameter",
        "show nat detail": "                ^\nERROR: % Invalid input detected at '^' marker.",
    }, prompt="> ")
    conn.comms_prompt_pattern = ftd["session"]["prompt_pattern"]
    return session(spec=ftd["session"], os_name="cisco_ftd", conn=conn)


def test_an_ftd_reads_past_its_pager_at_its_bare_prompt():
    # No paging command is sent to an FTD: each `<--- More --->` is
    # answered and taken out with its wipe, and the reply ends at `> `.
    s = _ftd_session()
    s.open()
    assert s.conn.sent == [], "nothing is typed on an FTD before its commands"
    status, raw, _ = s.run("show version", 5000)
    assert status == "ok"
    assert raw.split("\n")[1:] == ["Model : Cisco Firepower 1120 Threat Defense", "UUID : 0", "------------------------------------------------", "Cisco Adaptive Security Appliance Software Version 9.20(2)"], repr(raw)
    assert "<" not in raw and "More" not in raw


def test_a_command_an_ftd_refuses_is_refused_not_answered():
    # CLISH's own refusals and the ones its LINA commands give.
    s = _ftd_session()
    for cmd in ("show conn", "show xlate", "show nat detail"):
        status, _, _ = s.run(cmd, 5000)
        assert status == "unsupported", cmd


def test_a_lowercase_more_marker_is_a_pager_and_text_around_it_is_not():
    # OS10's `--more--`, as the simulator draws it: the same marker as IOS's
    # in lower case.
    from corelens_sidecar.session import _MORE

    assert _MORE.search("line 1\nline 2\n--more--")
    assert _MORE.search("line 1\n --More-- ")
    assert not _MORE.search("the word more in a line")
