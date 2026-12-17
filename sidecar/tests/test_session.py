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


class _Recorder:
    """A scrapli connection that records what an on_open would send."""

    default_desired_privilege_level = "privilege_exec"

    def __init__(self):
        self.sent = []

    def acquire_priv(self, desired_priv):
        self.sent.append(("acquire_priv", desired_priv))

    def send_command(self, command, **kw):
        self.sent.append(("command", command))

    def send_config(self, config, **kw):
        self.sent.append(("config", config))

    def send_configs(self, configs, **kw):
        self.sent.append(("config", configs))


def test_an_asa_is_never_put_in_configuration_mode_when_its_session_opens():
    # scrapli_community's ASA driver opens with `terminal width 511` sent
    # through `send_config`: `configure terminal`, the width in the running
    # configuration, `end`. A reading session sends nothing that changes the
    # device, and nothing outside the session vocabulary.
    s = Session("t", "192.0.2.1", 22, "cisco_asa", AUTH, {}, TIMEOUTS, lambda *a, **k: None)
    conn = _Recorder()
    s.conn.on_open(conn)
    assert not [x for x in conn.sent if x[0] == "config"], conn.sent
    assert ("command", "terminal pager 0") in conn.sent, conn.sent


def test_a_fortiswitch_runs_on_the_generic_driver_with_the_catalog_s_prompt():
    # scrapli's FortiOS driver, which FortiSwitchOS's shell would take, turns
    # paging off with `config system console` / `set output standard`: a
    # saved configuration change. FortiSwitchOS runs as FortiOS does, on the
    # generic driver, its pager answered.
    import pathlib

    import yaml

    catalog = yaml.safe_load((pathlib.Path(__file__).parents[2] / "resources/catalog/fortiswitch.yaml").read_text())
    s = Session("t", "192.0.2.1", 22, "fortiswitch", AUTH, catalog["session"], TIMEOUTS, lambda *a, **k: None)
    assert s.generic
    assert s.conn.comms_prompt_pattern == catalog["session"]["prompt_pattern"]
    assert s._answers_more()


def test_the_aoss_prompt_is_read_whole_by_scrapli():
    # The generic driver's prompt is whatever the catalog's pattern matches;
    # a pattern of the last character alone made an AOS-S switch's prompt
    # `#`, which is none of its privilege levels.
    import pathlib

    import yaml

    catalog = yaml.safe_load((pathlib.Path(__file__).parents[2] / "resources/catalog/aoss.yaml").read_text())
    s = Session("t", "192.0.2.1", 22, "aoss", AUTH, catalog["session"], TIMEOUTS, lambda *a, **k: None)
    assert s.generic
    chunks = [b"\r\nSW-ACC-1# "]
    s.conn.channel.send_return = lambda: None
    s.conn.channel.read = lambda: chunks.pop(0) if chunks else b""
    assert s.conn.channel.get_prompt() == "SW-ACC-1#"


def test_vyatta_shells_open_with_their_catalog_s_paging_steps():
    # scrapli_community's vyos_vyos driver opens with `stty cols 100000`
    # and leaves the shell's pager on, so a reply longer than the terminal
    # stops at less's prompt and is never read whole. The session opens
    # with the catalog's own paging steps instead, through the session
    # vocabulary, as the Rust session engine does.
    for os_name, steps in (("ubiquiti_edgeos", ["terminal length 0"]), ("vyos", ["set terminal length 0", "set terminal width 512"])):
        spec = {"paging": {"off": steps}}
        s = Session("t", "192.0.2.1", 22, os_name, AUTH, spec, TIMEOUTS, lambda *a, **k: None)
        conn = _Recorder()
        s.conn.on_open(conn)
        assert [c for k, c in conn.sent if k == "command"] == steps, (os_name, conn.sent)


def test_a_shell_catalog_with_no_prompt_pattern_waits_for_its_privilege_levels_prompt():
    # ESXi, a Linux host and Windows name only their level's prompt. The loose
    # pattern any CLI matches also matches a JSON reply's last line (`...}]`),
    # so the reply was cut there; the level's pattern is the prompt, as the
    # Rust session engine takes it. The pass that recognises a device, which
    # knows no catalog, keeps the loose one.
    import pathlib
    import re

    import yaml

    for os_name in ("esxi", "hosts", "windows"):
        catalog = yaml.safe_load((pathlib.Path(__file__).parents[2] / f"resources/catalog/{os_name}.yaml").read_text())
        s = Session("t", "192.0.2.1", 22, os_name, AUTH, catalog["session"], TIMEOUTS, lambda *a, **k: None)
        assert s.generic
        assert s.conn.comms_prompt_pattern == "(?:" + catalog["session"]["privilege_levels"]["exec"]["pattern"] + ")", os_name
        assert not re.search(s.conn.comms_prompt_pattern, '[{"Name": "vmnic0", "MTU": 9000}]', re.M | re.I), os_name
    loose = Session("t", "192.0.2.1", 22, "generic", AUTH, {}, TIMEOUTS, lambda *a, **k: None)
    assert loose.conn.comms_prompt_pattern == r"^.*[>#$%\]]\s*$"


def test_a_shell_catalog_s_prompt_is_every_common_shell_s_and_never_a_json_line():
    # The level's pattern is the prompt the sidecar waits for, so it must be
    # every prompt the platform's shells draw by default, not the Debian form
    # alone: a Red Hat family host (`[user@host dir]$`), Alpine and BusyBox
    # (`host:dir#`), Gentoo and older Raspberry Pi OS (`user@host dir $`),
    # openSUSE (`user@host:dir>`), and PowerShell on any drive or provider.
    # A JSON reply's last line is still never taken for one.
    import pathlib
    import re

    import yaml

    shells = {
        "hosts": ["root@pve:~# ", "admin@deb12:/var/log$ ", "[admin@rhel9 ~]$ ", "[root@rocky8 ~]# ", "[root@rocky8 network-scripts]# ", "host:~# ", "alpine:/etc$ ", "pi@raspberrypi ~ $ ", "user@suse:~> "],
        "windows": ["PS C:\\Users\\sim> ", "PS D:\\> ", "PS HKLM:\\SOFTWARE> ", "PS Microsoft.PowerShell.Core\\FileSystem::\\\\fs01\\share> "],
        "esxi": ["[root@esxi01:~] "],
    }
    replies = ['[{"ifindex":1,"ifname":"lo","flags":["LOOPBACK","UP"]}]', "}", "]", '  "Name": "vmnic0#"', "#", "$ ", "> ", "    Directory: C:\\Users\\sim>", "Total: 3 $"]
    for os_name, prompts in shells.items():
        catalog = yaml.safe_load((pathlib.Path(__file__).parents[2] / f"resources/catalog/{os_name}.yaml").read_text())
        s = Session("t", "192.0.2.1", 22, os_name, AUTH, catalog["session"], TIMEOUTS, lambda *a, **k: None)
        for p in prompts:
            assert re.search(s.conn.comms_prompt_pattern, f"output line\n{p}", re.M | re.I), (os_name, p)
        for r in replies:
            assert not re.search(s.conn.comms_prompt_pattern, f"{r}\n", re.M | re.I), (os_name, r)


def test_vyos_and_edgeos_open_with_the_pager_off_and_the_wide_terminal_their_driver_gave():
    # scrapli_community's vyos_vyos on_open widened the terminal
    # (`stty cols 100000`) and left the pager on. The catalog's paging steps
    # now turn the pager off; the width stays, so EdgeOS, whose catalog sets
    # no width of its own, is not read at an 80-column terminal.
    import pathlib

    import yaml

    for os_name, wanted in (("ubiquiti_edgeos", ["stty cols 100000", "terminal length 0"]), ("vyos", ["set terminal length 0", "set terminal width 512"])):
        # BaseLoader keeps the key `off` a word, as the collector sends it.
        catalog = yaml.load((pathlib.Path(__file__).parents[2] / f"resources/catalog/{os_name}.yaml").read_text(), Loader=yaml.BaseLoader)
        s = Session("t", "192.0.2.1", 22, os_name, AUTH, catalog["session"], TIMEOUTS, lambda *a, **k: None)
        sent = []

        class Conn:
            default_desired_privilege_level = "exec"

            def acquire_priv(self, desired_priv):
                pass

            def send_command(self, command, timeout_ops=None):
                sent.append(command)

        s._catalog_paging_on_open(Conn())
        for w in wanted:
            assert w in sent, (os_name, sent)


def _scrolled_echo_session(chunks):
    """An ASA session whose channel replays `chunks`, one per read, and
    fails a read past the last instead of waiting for ever."""
    s = Session("t", "192.0.2.1", 22, "cisco_asa", AUTH, {}, TIMEOUTS, lambda *a, **k: None)
    s._patient_for = lambda wait: None
    s._own_prompts.add("fwa#")
    ch = s.conn.channel
    # scrapli reads the prompt first, to know the privilege level.
    pending = [b"\r\nfwa# "] + list(chunks)

    def read():
        assert pending, "read past the device's last output: the reply was never found"
        # As scrapli's own read gives it: carriage returns taken out.
        return pending.pop(0).replace(b"\r", b"")

    ch.read = read
    ch.write = lambda channel_input, redacted=False: None
    ch.send_return = lambda: None
    return s


def test_a_command_longer_than_the_asa_s_terminal_is_read_although_its_echo_scrolls():
    # Captured from a virtual ASA 9.24 in a lab, anonymised (hostname and
    # address): the ASA keeps `terminal width 80` in its configuration, so
    # a reading session cannot widen it, and it echoes a longer command
    # scrolled sideways, its start replaced by `$` and the rest drawn over
    # with backspaces. The command never appears whole in the echo; waiting
    # for it left the session to time out and close.
    cmd = "show running-config | include ^router |^route |^nat |^crypto map|^tunnel-group|^vrf"
    bs = b"\x08"
    typed = (
        b"show running-config | include ^router |^route |^nat |^crypto map|^tunnel-g"
        + bs * 74
        + b"$de ^router |^route |^nat |^crypto map|^tunnel-gr"
        + b" " * 25
        + bs * 25
        + b"oup|^vrf"
        + bs * 57
    )
    after_return = (
        b"show running-config | include ^router |^route |^nat |^crypto map|^tunnel-$"
        + bs * 4
        + b"\r\nnat (inside,outside) source static INSIDE-NET INSIDE-NET destination static REMOTE-NET REMOTE-NET no-proxy-arp route-lookup"
        + b"\r\nroute outside 0.0.0.0 0.0.0.0 192.0.2.254 1\r\n\rfwa# "
    )
    s = _scrolled_echo_session([typed, after_return])
    reply, failed = s._send(cmd, 5, failed_when=s._failed_when())
    assert not failed
    assert reply.splitlines() == [
        "nat (inside,outside) source static INSIDE-NET INSIDE-NET destination static REMOTE-NET REMOTE-NET no-proxy-arp route-lookup",
        "route outside 0.0.0.0 0.0.0.0 192.0.2.254 1",
    ], reply


def test_a_short_command_is_still_read_after_its_echo():
    s = _scrolled_echo_session([b"show mode", b"\r\nSecurity context mode: single \r\n\rfwa# "])
    reply, failed = s._send("show mode", 5, failed_when=s._failed_when())
    assert not failed
    assert reply.strip() == "Security context mode: single", reply
