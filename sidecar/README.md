# The collector sidecar (Phase 1)

A temporary bridge. scrapli drives the SSH session and TextFSM reads the
answers with the templates vendored under `resources/templates/ntc`;
Rust owns the catalog, the plan, the tables, the graph and the screen.
Phase 2 builds the TextFSM engine in Rust, Phase 3 runs both in shadow,
Phase 4 deletes this directory.

## What it will never do

- write a file, anywhere — raw replies go back to Rust inline, and Rust
  writes them redacted under the run's diagnostic folder
- take a secret from argv, the environment or a file — only from stdin,
  and it never echoes one back
- send a command the read-only allowlist refuses (`allowlist.py`, the
  same rule as Rust and the reconciliation script, pinned by
  `resources/catalog/allowlist-cases.json`), even when asked
- send a session step outside the vocabulary in `session.py`
  (`SESSION_STEP`): paging, console mode, context switches, `enable`,
  `exit` — the only place a `config` word may appear, and only as one of
  those literals from the catalog's `session:` block
- open anything but SSH to the host Rust named

## Protocol

JSON lines over stdin/stdout; `protocol.py` is the contract and has an
example of every message. `hello` names the templates directory and
answers with versions; `open` starts a session (the catalog's `session:`
block travels as `session_spec`, and the response lists the VDOMs,
contexts or vsys found); `run` sends one command and answers rows, the
raw text, a status and a duration; `switch` changes context; `parse`
reads raw text with no device at all (offline import no longer needs it:
the collector reads captured replies itself, and its tests compare the two
readers on every catalog's JSON and XML steps); `close` and `quit` do what they say.

## Running the tests

```
python3 -m venv .venv
.venv/bin/pip install --require-hashes -r requirements.txt -r requirements-dev.txt
.venv/bin/python -m pytest
```

`test_parse_fixtures.py` runs every template the catalogs name over
ntc-templates' own `.raw`/`.yml` pairs under `resources/templates/tests`
— several hundred captures — and is the set the Phase-2 Rust engine must
pass in full.

## Comparing it with the Rust session engine

`crates/corelens-collect/examples/compare_engines.rs` collects one lab
device twice, through the Rust session engine and then through this
sidecar, one session after the other, and reports where the two differ:

```
CORELENS_CAPTURE_PASSWORD=… cargo run -p corelens-collect --example compare_engines -- \
    --host 192.0.2.10 --user reader [--port 22] [--os cisco_ios] [--enable] [--out <dir>]
```

It prints each session opened and the SSH algorithms agreed on, a line
per command with each engine's status, reply size in lines, rows and
time, the totals per table, and `engines agree` or
`engines differ: N commands`. A difference is named by its line number,
never by the reply's text. It sends what a collection sends, read-only,
and a login the device refuses is not sent a second time. Nothing is
written unless `--out` is given, and what is written is scrubbed. The
example's own comment has the rest; `examples/fake_switch.rs` is a
device to try it on.

## Packaging (Windows)

`build/windows.ps1` lays an embeddable CPython and the pinned
site-packages under `src-tauri/sidecar/`, which `tauri.conf.json` ships
as a resource — a folder, spawned by absolute path from the install
directory, never from `%TEMP%`, no self-extracting archive, no UPX.
Every PE inside is signed by the release workflow's `signCommand`.
`build/linux.sh` does the same with a venv for the Linux bundles.
`build/macos.sh` does it for the macOS bundle with a relocatable CPython
from python-build-standalone (checksum pinned), every Mach-O signed ad
hoc; Apple Silicon only, because the pinned cryptography publishes no
Intel macOS wheel, and an Intel Mac says so and offers the Classic
crawler. `build/smoke.py` proves a laid sidecar the way Corelens runs it:
the native modules load, `hello`, a `parse` of an ntc fixture, `quit`.
