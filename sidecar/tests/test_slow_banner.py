"""a device that takes longer than paramiko's 15 s to send its SSH
banner — the lab's PA-220 took 6.6–15.3 s — is still reached."""

import socket
import threading
import time

import pytest

from corelens_sidecar.session import Session, SessionError

AUTH = {"username": "reader", "password": "not-a-real-password"}

# Only a guard against a hang: the server never waits on the client for
# anything like this long when the client behaves.
HANG_GUARD_S = 120


def _slow_banner_server(delay: float):
    """A server that sends its banner after `delay` seconds and then stops
    as soon as the client shows it got past the banner. The returned event
    is set when it did."""
    srv = socket.socket()
    srv.bind(("127.0.0.1", 0))
    srv.listen(1)
    port = srv.getsockname()[1]
    past_banner = threading.Event()

    def serve():
        with srv:
            conn, _ = srv.accept()
            with conn:
                # The slow device itself: the wait is what is under test.
                time.sleep(delay)
                conn.sendall(b"SSH-2.0-OpenSSH_8.0\r\n")
                # paramiko sends its own banner line on connect and its first
                # key-exchange packet only after it has read ours. Bytes past
                # the client's banner line are that packet: the client is past
                # the banner, which is all this test asks about.
                conn.settimeout(HANG_GUARD_S)
                got = b""
                try:
                    while not past_banner.is_set():
                        chunk = conn.recv(4096)
                        if not chunk:
                            return
                        got += chunk
                        _, sep, rest = got.partition(b"\n")
                        if sep and rest:
                            past_banner.set()
                except OSError:
                    return

    threading.Thread(target=serve, daemon=True).start()
    return port, past_banner


def test_a_banner_after_sixteen_seconds_is_waited_for():
    port, past_banner = _slow_banner_server(16)
    s = Session("t", "127.0.0.1", port, "generic", AUTH, {}, {"connect_ms": 5000, "auth_ms": 20000}, lambda *a, **k: None)
    with pytest.raises(SessionError) as e:
        s.open()
    # It gets past the banner; what stops it is the key exchange that never comes.
    assert past_banner.is_set(), "the client never started the key exchange"
    assert "banner" not in str(e.value).lower(), str(e.value)
