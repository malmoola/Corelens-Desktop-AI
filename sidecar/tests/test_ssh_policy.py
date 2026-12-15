"""What a session offers and how it answers when a device's SSH server
does not go along: the older algorithms only when asked for, a login that
is never answered, a login refused, the terminal asked for. Against a
paramiko server on this machine; every name and secret is made up."""

import socket
import threading
import time

import paramiko
import pytest

from corelens_sidecar import session as s_mod
from corelens_sidecar.session import OLDER_ALGORITHMS, Session, SessionError

AUTH = {"username": "reader", "password": "not-a-real-password"}


class _Device(paramiko.ServerInterface):
    """A device's SSH server: it takes one password, refuses the rest and
    counts them, or never answers a login at all."""

    def __init__(self, answers_logins=True):
        self.answers_logins = answers_logins
        self.passwords_offered = 0
        self.keyboard_interactive_started = 0
        self.released = threading.Event()

    def get_allowed_auths(self, username):
        return "password,keyboard-interactive"

    def check_auth_password(self, username, password):
        self.passwords_offered += 1
        if not self.answers_logins:
            self.released.wait(60)
        return paramiko.AUTH_FAILED

    def check_auth_interactive(self, username, submethods):
        self.keyboard_interactive_started += 1
        return paramiko.AUTH_FAILED


def _serve(device, kex=None):
    """A server on a free port that hands each connection to `device`,
    offering only the key exchanges in `kex` when it is given. Returns the
    port and the list of connections taken."""
    key = paramiko.ECDSAKey.generate()
    srv = socket.socket()
    srv.bind(("127.0.0.1", 0))
    srv.listen(4)
    port = srv.getsockname()[1]
    taken = []

    def serve():
        with srv:
            while True:
                try:
                    conn, _ = srv.accept()
                except OSError:
                    return
                t = paramiko.Transport(conn)
                t.add_server_key(key)
                if kex:
                    t.get_security_options().kex = kex
                taken.append(t)
                try:
                    t.start_server(server=device)
                except Exception:  # noqa: BLE001 (a client that left mid-handshake)
                    pass

    threading.Thread(target=serve, daemon=True).start()
    return port, taken


def _session(port, transport="ssh", auth_ms=5000):
    return Session("t", "127.0.0.1", port, "cisco_ios", AUTH, {}, {"connect_ms": 3000, "auth_ms": auth_ms}, lambda *a, **k: None, transport=transport)


def test_only_the_newer_algorithms_are_offered_unless_the_older_ones_are_asked_for(monkeypatch):
    a, b = socket.socketpair()
    with a, b:
        monkeypatch.setattr(s_mod._PatientTransport, "newer_only", True)
        newer = s_mod._PatientTransport(a)
        offered = set(newer.preferred_kex) | set(newer.preferred_ciphers) | set(newer.preferred_macs) | set(newer.preferred_keys)
        older = {name for names in OLDER_ALGORITHMS.values() for name in names}
        assert not offered & older, sorted(offered & older)
        assert "ecdh-sha2-nistp256" in newer.preferred_kex and "aes256-ctr" in newer.preferred_ciphers and "ssh-rsa" in newer.preferred_keys
        monkeypatch.setattr(s_mod._PatientTransport, "newer_only", False)
        both = s_mod._PatientTransport(b)
        # After the newer ones, never before them.
        kex = list(both.preferred_kex)
        assert kex.index("diffie-hellman-group14-sha256") < kex.index("diffie-hellman-group14-sha1")
        assert "aes128-cbc" in both.preferred_ciphers and "hmac-sha1" in both.preferred_macs


def test_a_device_that_agrees_on_nothing_newer_is_answered_as_that_and_reached_with_the_older_ones():
    device = _Device()
    port, taken = _serve(device, kex=("diffie-hellman-group14-sha1",))
    with pytest.raises(SessionError) as e:
        _session(port, "ssh").open()
    assert e.value.status == "error"
    assert e.value.extra.get("ssh_no_common_algorithm") is True
    assert e.value.extra.get("ssh_answered") is True
    assert e.value.extra.get("ssh_device_offers") == "for the key exchange it offers diffie-hellman-group14-sha1"
    assert str(e.value).startswith('127.0.0.1 answered SSH but agreed on none of the newer algorithms, the only ones this connection offered; with its address under "Offer the older SSH algorithms at once to these devices" the older ones are offered as well: ')
    assert device.passwords_offered == 0, "a password was offered before any algorithm was agreed"
    # With the older ones offered after the newer, the key exchange is
    # done and the login reaches the device.
    with pytest.raises(SessionError) as e:
        _session(port, "ssh_legacy").open()
    assert e.value.status == "auth", str(e.value)
    assert device.passwords_offered == 1
    assert len(taken) == 2


def test_a_refused_password_is_offered_once_and_said_as_the_rust_engine_says_it():
    device = _Device()
    port, _ = _serve(device)
    with pytest.raises(SessionError) as e:
        _session(port).open()
    assert e.value.status == "auth"
    assert str(e.value) == "127.0.0.1 rejected the credentials"
    assert e.value.extra.get("ssh_answered") is True
    assert device.passwords_offered == 1
    assert device.keyboard_interactive_started == 0, "the refused password was offered again as keyboard-interactive"


class _DropsThePasswordMethod(_Device):
    """A device that, once it has refused a password, no longer lists the
    password method among those that can go on."""

    def get_allowed_auths(self, username):
        return "keyboard-interactive" if self.passwords_offered else "password,keyboard-interactive"


def test_a_refusal_that_no_longer_lists_the_password_method_is_reported_when_the_device_refuses(monkeypatch):
    """Such a refusal used to be followed by a second request for the
    authentication service, which a device that has granted it need not
    answer: the session then waited out the whole login wait before it
    said the login was refused. The device here answers the service once
    for each connection, as such a device does."""
    from paramiko.auth_handler import AuthHandler

    answered = set()
    answer = AuthHandler._parse_service_request

    def once_for_each_connection(self, m):
        if id(self.transport) not in answered:
            answered.add(id(self.transport))
            answer(self, m)

    monkeypatch.setattr(AuthHandler, "_parse_service_request", once_for_each_connection)
    device = _DropsThePasswordMethod()
    port, _ = _serve(device)
    started = time.monotonic()
    with pytest.raises(SessionError) as e:
        _session(port, auth_ms=8000).open()
    waited = time.monotonic() - started
    assert e.value.status == "auth", str(e.value)
    assert str(e.value) == "127.0.0.1 rejected the credentials"
    assert waited < 4, f"the refusal was reported after {waited:.1f}s of a login wait of 8s"
    assert device.passwords_offered == 1
    # The password method is no longer one the device takes, so
    # keyboard-interactive follows, as on the Rust session engine.
    assert device.keyboard_interactive_started == 1


class _TakesThePasswordOnlyWhenAsked(_DropsThePasswordMethod):
    """A device whose password method takes nothing, and which asks for
    the password itself under keyboard-interactive."""

    def __init__(self):
        super().__init__()
        self.answers = []

    def check_auth_interactive(self, username, submethods):
        self.keyboard_interactive_started += 1
        return paramiko.InteractiveQuery("", "", ("Password: ", False))

    def check_auth_interactive_response(self, responses):
        self.answers.append(list(responses))
        return paramiko.AUTH_SUCCESSFUL if responses == [AUTH["password"]] else paramiko.AUTH_FAILED


def test_a_device_that_asks_for_the_password_itself_is_logged_in_to_in_the_service_already_open(monkeypatch):
    """The same device, answering the service once: the password is given
    when it asks, and the login is not what fails. This device grants no
    channel, which is where the open stops."""
    from paramiko.auth_handler import AuthHandler

    answered = set()
    answer = AuthHandler._parse_service_request

    def once_for_each_connection(self, m):
        if id(self.transport) not in answered:
            answered.add(id(self.transport))
            answer(self, m)

    monkeypatch.setattr(AuthHandler, "_parse_service_request", once_for_each_connection)
    device = _TakesThePasswordOnlyWhenAsked()
    port, taken = _serve(device)
    with pytest.raises(SessionError) as e:
        _session(port).open()
    assert e.value.status != "auth", str(e.value)
    assert device.answers == [[AUTH["password"]]]
    assert taken[0].is_authenticated()


def test_a_login_never_answered_is_a_timeout_within_the_login_wait_not_a_refusal():
    device = _Device(answers_logins=False)
    port, _ = _serve(device)
    started = time.monotonic()
    try:
        with pytest.raises(SessionError) as e:
            _session(port, auth_ms=2000).open()
    finally:
        device.released.set()
    waited = time.monotonic() - started
    assert e.value.status == "timeout", str(e.value)
    assert str(e.value).startswith("authentication to 127.0.0.1 was not completed within 2s")
    assert e.value.extra.get("ssh_answered") is True
    assert waited < 12, f"waited {waited:.1f} s for a login allowed 2"
    assert AUTH["password"] not in str(e.value)


class _RecordedChannel:
    def __init__(self):
        self.asked = None
        self.shell = False
        self.timeout = None

    def get_pty(self, term="vt100", width=80, height=24, **kw):
        self.asked = (term, width, height)

    def invoke_shell(self):
        self.shell = True

    def settimeout(self, value):
        self.timeout = value


def test_the_terminal_asked_for_is_the_one_the_rust_engine_asks_for():
    s = _session(1)
    channel = _RecordedChannel()

    class _Connection:
        def open_session(self):
            return channel

    s.conn.transport.session = _Connection()
    s.conn.transport._open_channel()
    assert channel.asked == ("vt100", 200, 200)
    assert channel.shell
