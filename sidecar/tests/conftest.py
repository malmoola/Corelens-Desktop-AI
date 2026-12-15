"""Process-wide state the sidecar keeps, put back after every test.

The sidecar is one process serving one request at a time, so a few values
live at module level: the SSH banner wait, the login wait and the choice of
algorithms, which each Session sets from its own request, and the templates
directory a hello names. A test that builds a Session or says hello leaves
them changed for whichever test runs next; each test here starts from what
was there before it ran.
"""

import pytest

from corelens_sidecar import parse
from corelens_sidecar import session


@pytest.fixture(autouse=True)
def _module_state_is_put_back():
    banner_wait = session._PatientTransport.banner_wait
    newer_only = session._PatientTransport.newer_only
    auth_wait = session._PatientTransport.auth_wait
    templates_dir = parse.templates_dir()
    yield
    session._PatientTransport.banner_wait = banner_wait
    session._PatientTransport.newer_only = newer_only
    session._PatientTransport.auth_wait = auth_wait
    if parse.templates_dir() != templates_dir:
        parse._templates_dir = templates_dir
        parse._template.cache_clear()
