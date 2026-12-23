# Corelens Desktop AI

A local-first desktop app for drawing a network topology and watching it stay
up while you work — during maintenance windows, cutovers, upgrades and
troubleshooting.

You draw the diagram. You enter the addresses. You choose what each line means.
Corelens checks the targets you configured and shows the result on the canvas:
moving packet dots on healthy links, stopped red lines on failing ones.

Runs on **Windows, macOS and Linux**. One machine, one SQLite file, no account.

**Corelens** is published by **Ritaj LLC**.
Commercial software, licensed under an end-user licence with a 14-day trial:
see [Licence](#licence) and [`LICENSE`](LICENSE).

---

## Privacy, and what "local-first" actually means here

This is the section to read if you are deciding whether to point this at a
customer's network. Every claim below was checked against the source, and the
places where the app *does* talk to the network are stated as plainly as the
places where it does not.

### AI is optional, off by default, and never touches a device itself

There are two ways to use AI with Corelens Desktop AI, and both are **off
until you switch them on** in *Settings → AI* on the start screen; the app works exactly the
same without either.

- **An AI assistant on this computer, through MCP** — Claude Code, Claude
  Desktop, GitHub Copilot (VS Code, CLI, Visual Studio, JetBrains), the
  ChatGPT desktop app or Codex, Cursor, Windsurf, Gemini CLI, or any other
  client that runs local MCP servers; *Settings → AI* shows the setup for
  the one you choose. The assistant starts `corelens-desktop-ai --mcp`, a small process that speaks
  the Model Context Protocol and holds nothing: no logins, no projects, no
  network. It passes each request over a local pipe (a named pipe on
  Windows, a Unix socket elsewhere) to the Corelens window you already have
  open. Both ends prove themselves with a key only your user account can
  read, made fresh each time the switch is turned on and deleted when it is
  turned off; with the switch off there is no pipe at all.
- **The chat inside Corelens** — the *Ask AI* button. It runs on the
  provider you choose: **Anthropic**, **OpenAI** (or an OpenAI-compatible
  server at a base URL you give), **Snowflake Cortex** in your Snowflake
  account, or **Ollama** on this machine or your network. Until it is switched on and a provider is set up, Corelens makes
  no request to any provider at all — no model list, no test, no question.

Both use the same tools, the same checks and the same redaction; there is
no second, looser path for the chat.

**AI never connects to a device.** Corelens does, over this computer's own
connection — your VPN — with the login saved for that device in its vault,
exactly as the terminal would. The model sees only what Corelens hands back.

**What AI can do: read, and propose.**

- Look through the project open in the window — devices, addresses, links
  and neighbours, discovery results, findings, backed-up configurations —
  and nothing outside it. A device of another project, or an address the
  project does not have, is refused.
- Run one read-only command on one of those devices. The command must pass
  the same read-only allowlist the collector uses (no configure, write,
  clear, reload, copy or delete anywhere in it, no shell operator, no pipe
  that saves) *and* the platform's own list — `show …` on Cisco IOS,
  IOS-XE and NX-OS, Aruba, PAN-OS and Junos; `get …`, `show …` and a short
  list of read-only `diagnose …` on FortiOS; and a ping or a traceroute
  from the device in a bounded form (one address or name, at most 5 probes,
  a short timeout, optionally a VRF and a source). Anything else is refused
  before a connection is opened. An OpenWrt router (GL.iNet and the like) is a
  root shell, so it gets a fixed list in place of the collector's: `uci
  show`, `uci get`, `ubus call system board`, `ip -4 addr`, `ip -4 route`,
  `wg show`, `iptables -S`, `iptables -t nat -S`, `nft list ruleset`,
  `netstat -lntup`, `opkg list-installed`, `logread`,
  `cat /etc/config/<name>`, `df -h`, `free` and `ps`, piped only into
  `grep`, `head` or `tail`. No `;`, `&&`, redirect or substitution is
  accepted, so `uci set`, `uci commit`, `opkg install`, `reboot` and
  `sysupgrade` never reach it. Its WireGuard keys, Wi-Fi keys and passwords
  are removed from what comes back.
- **Search your own documents first.** Designs, IP plans, MOPs, runbooks
  and vendor guides in a project's documents folder and a shared library
  folder, in Word, Excel, PowerPoint, PDF, Markdown or text, are read on
  this computer and searched before a change is planned or a fault is
  chased. What the model asks for is sent, redacted like everything else:
  the sections a search finds, a document it reads, whole or in part, and
  the documents' names.
  A runbook's Parts can be run step by step: checks read-only, each change
  proposed exactly as written and waiting for you, hands-on steps waiting
  for you to say they are done, and how far each Part got kept with the
  project (`docs/AI-CHAT.md`).
- **Propose a configuration change — which waits for you.** Corelens reads
  the device's running configuration and opens a dialog with the exact
  commands, a diff against what is running, the risk and the rollback the
  platform offers. No configuration command is sent until you approve it
  there, per device or all at once; no MCP client, permission mode or chat
  setting can approve one, and a proposal not decided in 10 minutes counts
  as denied. A high-risk
  device needs its name typed as well: one whose lines can stop traffic
  (a shutdown or no shutdown, a route, an access list, a trunk, spanning
  tree, an address, NAT, a VRF) or cut the device off (a reload or erase,
  the management interface, VLAN or access list, the default route, AAA,
  the VTY lines, keys, user accounts). Low- and medium-risk devices
  approve with a tick. An approved change runs
  with a snapshot first and the platform's own rollback ready (configure
  replace on IOS, checkpoints on NX-OS and AOS-CX, commit confirmed on
  Junos, a saved configuration on PAN-OS, a transaction on FortiOS), then
  checks that every line took effect and runs the verification commands; a
  batch stops at the first failure. A line the device refuses takes out
  only the lines typed before it. A device left changed after a failed
  check is rolled back, or kept, only on a proposal of its own that you
  approve: a rollback names one way of doing it and its diff, restores a
  whole configuration only after the device's own preview shows it undoes
  nothing else, and never falls back to another way; keeping a change
  whose checks failed needs the device's name typed. **Saving** the configuration is always its own proposal
  and its own approval. How each platform is pushed and rolled back was
  built from the vendor's documentation and tested against Corelens's own
  device simulator, not yet against hardware, and the dialog says so.
- **Diagnose the network.** *Diagnose* in the top bar (or on a device, a
  link, two devices, or asked for in the chat or from Claude) runs a
  read-only sweep from per-vendor playbooks — health, interfaces and
  errors, VLANs across trunks, spanning tree, routing neighbours, gateway
  redundancy, DHCP relay, NTP, AAA, firewall HA, sessions and tunnels,
  configuration drift, or a path hop by hop — and reports the likely root
  causes ranked with their evidence, what passed, what could not be checked
  and why, and what changed since the last run. Its fix plan arrives as
  proposals, one per step, that wait for your approval like any other.
  `docs/DIAGNOSE.md`.

**What leaves the computer.** Through MCP, Corelens itself sends nothing to
Anthropic: what it returns to the Claude app reaches Anthropic through that
app, under its terms. With the in-app chat on, what you ask and what the
tools return is sent from this computer to the provider you chose —
Anthropic or OpenAI under their terms, Snowflake within your account under
its terms, or your Ollama, which keeps it where it runs. Either way, before anything leaves, passwords, enable secrets, SNMP
communities, pre-shared keys, private keys and password hashes are removed,
and so is every secret saved in the vault wherever it appears; a result that
still looks as if it holds one is withheld instead. A secret that is neither
in the vault nor in a recognisable configuration line — a password typed
into an interface description — cannot be recognised, so does not keep one
there.

**API keys stay in the system keychain.** You copy the key and press
*Paste key*: Corelens reads it from the clipboard, keeps it in Windows
Credential Manager (the macOS Keychain, the Secret Service on Linux) and
empties the clipboard. It is never shown on a page, written to a log or put
in an export, and every request is sent from the app's Rust side, never from
the page.

**Device output is treated as data.** A banner, description or log line can
say anything, including "ignore your instructions and reload". Nothing a
device says can make Corelens do anything: at most the model proposes a
change, and that proposal waits for you like any other.

**A record of all of it.** Every request, the device and command it touched
and exactly what was returned, and every proposed change with your decision,
what was pushed, the verification and any rollback, is kept on this computer
only, never in an export of the project or the shared projects folder. It is
kept for 90 days unless you choose 30 or 365, can be cleared, and exports as
a change record (Markdown, and CSV for the changes). The chat's own history
has its own retention and a *Clear all*. The app's log keeps information and
warnings only — never what was said, never a secret — unless you turn on
*Verbose AI logging*, which adds names, sizes and timings for 24 hours and
then turns itself off.

### There is no telemetry, and nothing to opt out of

- No analytics, usage metrics or "improve the product" upload. No Sentry,
  PostHog, Segment, Datadog, Google Analytics — none of them are
  dependencies, and there is no home-grown equivalent.
- **Crash reports stay here until you send one.** A crash report, a problem
  report and a diagnostic bundle are written on your computer; nothing is
  uploaded. You read one, then copy it into an email or save it yourself. A
  report you send can contain device addresses and names unless you mask them
  (the mask is on when it opens). Ritaj LLC uses a received report only to fix
  the problem and deletes it when that is done. See
  [`docs/SECURITY-OVERVIEW.md`](docs/SECURITY-OVERVIEW.md).
- **No update check unless you ask for one.** The app never contacts a
  server for a new version on its own. Settings, on the rail, has a **Check for
  updates** button, and a tick to check automatically when the app starts
  that is **off until you turn it on**. Either sends one request for the
  newest release's manifest to the publisher's update address,
  `updates.ritajit.com` — it
  carries this computer's address and the updater's User-Agent, and nothing
  about you, your projects or your network — and an update is installed
  only when you press **Install**, and only if its signature verifies
  against the key compiled into the build. With the tick off, you install a
  build and that is the build you have until you replace it.
- No account, no activation, no sign-in. The licence file is checked on this
  computer against a key built into the app, with no network call.
- `git grep -iE "telemetry|analytics|sentry"` finds a vendor name in the
  offline OUI table (`crates/corelens-probe/src/oui_data.rs`, which turns a
  MAC prefix into a manufacturer — "Adcon Telemetry", "Honeywell
  Analytics") or a line of the app's own text promising there is none.
- No cloud sync, no vendor backend. There is no Corelens server. It does not
  exist, so it cannot be breached, subpoenaed, or quietly switched on.

The frontend ships **twelve** runtime dependencies — the Tauri API and its
dialog plugin, React, React DOM, React Flow, Zustand, the xterm terminal and
two of its add-ons, a YAML reader, and two Tauri plugins (`plugin-fs`,
`plugin-opener`) that are listed but imported nowhere. None of them phone
home.

### The interface physically cannot reach the network

This is enforced structurally, not by convention. The webview runs under this
Content-Security-Policy (`src-tauri/tauri.conf.json`):

```
default-src 'self';
img-src 'self' asset: http://asset.localhost data: blob:;
style-src 'self' 'unsafe-inline';
script-src 'self';
connect-src 'self' ipc: http://ipc.localhost
```

`connect-src` allows only the app's own bundle and the Tauri IPC channel. A
`fetch()` to anywhere else is blocked by the engine before a packet is sent —
so even a supply-chain compromise in a frontend dependency has no route out
through the UI.

There are also no remote assets to leak a request through: no CDN, no Google
Fonts, no remote images, no web analytics pixel. Fonts are the ones already on
your machine. Device icons are drawn in-repo as SVG. Vendor stencils are
compiled in at build time and read from disk.

### The Rust side is a fixed list of named commands, not a general escape hatch

The webview cannot run a program, read an arbitrary file, or open a socket. It
can call the named Rust commands listed in `src-tauri/src/main.rs` (122 at
this release) and nothing else — there is no generic `execute`, no `eval`, no
path passthrough.

The Tauri capability allowlist (`src-tauri/capabilities/default.json`) grants
only: core defaults, set-window-title, the event channel, and the native
save/open dialogs. In its own words:

> No shell, no HTTP, and no filesystem plugin: the webview cannot name a path
> of its own. Exports and backups are written by Rust commands, and only to a
> path or folder the user picked in a native dialog.

Exactly one Tauri plugin is initialised in `src-tauri/src/main.rs`: the dialog
plugin. (`@tauri-apps/plugin-fs` and `-opener` appear in `package.json` but are
imported nowhere and never registered on the Rust side, so they are inert.)

### What Corelens *does* send, and where

It is a network tool. It sends packets on purpose. Being straight about this is
more useful than a blanket "nothing leaves the machine", which would be false:

| Traffic | When | Where to |
| --- | --- | --- |
| ICMP echo (`ping`) | While a validation session is running | Only the addresses you typed into a probe |
| TCP connect | Same | Only your target and port |
| DNS resolution | Same | Your OS resolver, for names you entered |
| HTTP / HTTPS probe | Same | Only the URL you configured |
| Any of the above, once | When you press **Test now** | That one probe's target, one check, starting nothing |
| Ping sweep | Only when you run one, over a range you type | The range you typed |
| Reverse DNS (PTR) | During a sweep, for addresses that answered | Your OS resolver — this is what `ping -a` does, so a swept host arrives named rather than numbered |
| `traceroute` | Only when you click Traceroute | The target you chose |
| SSH | Only when you start a crawl, a backup, a Tracert from a device, a Path check or Path-Trace check from a device, an SSH tab, **Get device info**, **Read now** in a device's **Neighbours**, or **Fill in drawn links from the devices** | Only the devices you listed — for the last three, the one device you clicked, or the devices drawn on the page, and never an address one of them reports |
| A serial port of this computer | Only when you press **Console** | The console cable plugged into it. Not network traffic at all; nothing is sent until you type |
| HTTPS to a device's own API | Only when you pick a saved API login for a run | That device (or its FMC), on the port saved with the login; the certificate is pinned on first use |
| HTTPS to the Meraki Dashboard | Only when you start a Meraki backup, health check or discovery with your own key | `api.meraki.com` and its regional hosts, nothing else |
| SNMP (read-only) | Only during a crawl, and only if you supply SNMP credentials | Only the devices you listed |
| SNMP write (one row in Cisco's configuration-copy table) | Only when a backup's **Ask Cisco devices to send their configuration over SNMP** tick is on, with a read-write credential you chose | Only the devices you selected; the device then sends the file to the SFTP server you named in Settings |
| SFTP (read one file) | Same tick, after the device reports the copy done | Only that SFTP server |
| Telnet | Only when you explicitly choose it for a crawl or a backup, or choose **Telnet to this device** on a device | Only the devices you listed, or that one device |
| HTTPS to the publisher's update address (one GET of `latest.json`, then the installer if you press **Install**) | Only when you press **Check for updates** under Settings, or at start if you have switched on the automatic check there, which is off by default | `updates.ritajit.com`, and where its manifest says the installer is; nothing else |
| Opening a link | Only when you click a hyperlink you added | Your OS browser, `http(s)` only — the Rust command rejects `file://`, `javascript:` and anything else, with tests covering it |

**On Telnet:** every credential and every byte of output crosses the network in
clear text. That is what the protocol is, not a flaw in this implementation,
which is why it is never selected automatically — a run has to ask for it, and
the interface says plainly what it costs. Prefer SSH wherever the equipment
allows it.

**On SNMP:** read-only, and only what a diagram needs — the system group
(which names and describes the device), the interface table, and the LLDP,
CDP, bridge, forwarding and entity tables a crawl reads for neighbours and
attached hosts. It earns its place because a read-only community is far easier
to get approved than shell access, and plenty of equipment answers SNMP while
refusing a login. Everything else you might want from SNMP belongs in a
monitoring system, not a diagram tool.

**The one SNMP write, and it is opt-in.** SNMP cannot read a configuration,
but Cisco's `CISCO-CONFIG-COPY-MIB` lets a manager ask a device to *send*
one. When the Backups tab's SNMP tick is on, Corelens writes one row into
that table — protocol SFTP, source running or startup config, your server,
your file name — polls until the device reports the copy done, destroys the
row, and fetches the file from your SFTP server. The device is left as it
was found. That write needs a read-write SNMP credential, and the device is
given the SFTP login inside it, so under v2c that login crosses the network
in clear (v3 with privacy encrypts it); the tab says so. Nothing listens on
your machine: the file goes to a server you run. A device without the table
is read over SSH as usual.

Everything in that table is **operator-initiated and operator-addressed**.
Nothing runs on a timer you did not start, nothing scans a range you did not
type, and nothing contacts an address that is not in your own project. Probes
run only between **Start checks** and **Stop**, and only for the
project that is open.

Two crates carry an HTTP client (`corelens-collect`, for a device's own REST
API, and `corelens-meraki`); each is used only against a host whose login you
saved — a device, its FMC, or Meraki's dashboard — never against a URL the
interface can name, and the collectors pin the device's certificate on first
use. HTTP/HTTPS probes open a plain `TcpStream` and speak the request
themselves (`crates/corelens-probe`), with `rustls` for TLS.

### Where your data lives

| | |
| --- | --- |
| Database | `%LOCALAPPDATA%\Corelens\corelens.db` on Windows; the XDG data directory elsewhere |
| Config backups | A folder **you** choose, or nowhere until you choose one |
| Exports | A folder you choose, or a save dialog each time |

One SQLite file holds projects, diagrams, validation sessions and events. The
About dialog prints the exact path on the running machine. Back it up, copy it
to another machine, or delete it — it is an ordinary file and it is yours.

### Credentials

Two modes, and the safe one is the default:

- **Session credentials** — typed for one run, held in memory, gone when the app
  closes. Nothing is written to disk.
- **The encrypted vault** — for when you are backing up ninety devices and do
  not want to retype a password ninety times. Argon2id derives a key from your
  passphrase; secrets are sealed with XChaCha20-Poly1305.

Three properties the vault is built to hold:

1. **A stored secret never leaves Rust** — not in an IPC response, not in a log
   line, not in an error. The UI saves a credential and thereafter refers to it
   by id. A hidden field is a rendering choice, and rendering choices are one
   devtools window away from not applying.
2. **The passphrase is never stored.** It derives a key and is discarded.
   Forgetting it means re-entering the credentials; there is no recovery path,
   because a recovery path is a second way in.
3. **A wrong passphrase fails rather than producing rubbish** — authenticated
   encryption refuses, it does not decrypt to nonsense.

### What is in a file you share, and what is not

A `.corelens` project export contains the **diagram and its metadata** — the
package is `meta` plus the document JSON, and nothing else.

It does **not** contain credentials, and it does **not** contain device
configuration backups. Backups are written to a separate folder you nominate,
one folder per device, and the export path never reads it — so a running-config
with SNMP communities and password hashes in it cannot ride along inside a
diagram you email to someone. There is a test asserting a capture path cannot
escape the backup folder.

Be clear-eyed about what a diagram *does* hold, though: **the things you typed
into it.** Hostnames, IP addresses, site names, port numbers, your notes. That
is customer information, and sharing the file shares it. Corelens keeps secrets
and configs out; it cannot keep out the topology, because the topology is the
document.

### What this does not protect you from

Stated so the list above is not mistaken for more than it is:

- The database is **not** encrypted at rest. Disk encryption is the operating
  system's job. Anyone with your user account has your projects.
- The app has no permissions model. If you can open it, you can use all of it.
- CSV and Markdown exports are plain text by design.
- Windows builds are signed when a certificate is configured, and macOS
  builds are signed with a Developer ID and notarized when the Apple secrets
  are; without them a macOS build is signed ad hoc. Linux bundles are
  unsigned. See the macOS note below and `docs/SIGNING.md`.

---

## Install

Every version is on the repository's **Releases** page: the Windows
installer, the macOS disk image, their checksums, SBOMs and the updater
signatures, with the release notes beside them. CI publishes a release
whenever a push to `main` carries a version that has none yet. The same
installers are also kept as build artifacts on every push: the **Actions**
tab → a green run → **Artifacts**.

An installed copy can fetch the next version itself — Settings on the start
screen → **Check for updates** — and it verifies the download's signature against the
key built into the app before running the installer. Nothing is checked
unless you press the button or switch on the automatic check, which is off
by default; the privacy section above says exactly what the request carries.

| Platform | Artifact | Contents |
| --- | --- | --- |
| Windows | `corelens-windows-v<version>` | NSIS `.exe`, signed, with `SHA256SUMS.txt` and the SBOMs |
| macOS | `corelens-macos-v<version>` | universal `.dmg`, signed with a Developer ID and notarized (ad hoc without the Apple secrets), with the collector's Python for Apple Silicon (built on a tag, or on a run by hand with `macos` or `macos_only` ticked) |

Windows administrators: the installer is signed with the Corelens certificate,
and `docs/INSTALL-WINDOWS.md` is how to check it and trust it (and what that
does and does not do for SmartScreen and Defender).

Mac users: `docs/INSTALL-MACOS.md` is how to tell a notarized build from one
that is not, how to open each, and what the collector needs.

Linux, the Windows `.msi` and the offline installer are all built by the
workflow but switched off, so a tag or a run by hand produces the Windows
installer, and the macOS one when asked for. Each is one edit away in `.github/workflows/build.yml`, and the
`test` job still runs on Linux and Windows both, so nothing goes unchecked —
only the bundling is paused.

Every Windows installer is scanned on VirusTotal before it is published, and a
single detection fails the build.

### macOS: installing it

A build made with the Apple signing secrets configured is signed with a
Developer ID and notarized: open the `.dmg`, drag the app to *Applications*
and double-click it. To check what you have:

```sh
spctl --assess --type execute -vv "/Applications/Corelens Desktop AI.app"
```

`accepted` with `source=Notarized Developer ID` is a notarized build, and
`codesign -dv --verbose=2` on the same path names who signed it.

A build made without those secrets (a fork's, or a release up to 2.22.10)
is signed ad hoc and not notarized. macOS quarantines anything downloaded
and will not open such an app on a double-click; it is not damaged, and
there is nothing wrong with the build. Open *System Settings → Privacy &
Security*, find the message about Corelens Desktop AI and choose **Open
Anyway**. Or, from the terminal, clear the quarantine mark on the installed
copy:

```sh
xattr -dr com.apple.quarantine "/Applications/Corelens Desktop AI.app"
```

**What clearing the mark means:** you are telling macOS you trust this copy
because you know where it came from. That is a real decision, not a
formality: do it for a build you fetched from this repository's releases or
CI, not for a `.dmg` that arrived some other way. `docs/INSTALL-MACOS.md`
has the rest.

### Linux

The Linux bundle is switched off in the workflow (see above), so no `.deb` or
AppImage is published at present; `npm run tauri build` on a Linux machine
still produces both. The `.deb` declares `iputils-ping` and `traceroute` as
dependencies. The AppImage carries its own WebKit, and the workflow keeps a
job (also switched off) that boots it in a container with no `libwebkit2gtk`
installed to prove it.

---

## What it does

**Diagram.** Infinite canvas, pan and zoom, grid and snap, minimap, marquee
selection, undo/redo, autosave, alignment and distribution, grouping, layers.

**Folders.** Projects file into folders and sub-folders on the start screen,
one folder open at a time with a breadcrumb back up. Folders are this
machine's arrangement, kept in its local database: an exported project
carries none of it.

**Pages.** Several independent drawings in one project, as tabs along the
bottom — a rack elevation and a logical topology are two diagrams, not two
views of one. Monitoring is project-wide regardless of which page draws a
device.

**Views.** Saved visibility filters over one page — physical, logical, "the
change on Saturday" — so three documents that disagree within a fortnight do
not happen.

**Shapes.** Corelens's own shapes for every device class — routers, L3 and L2
switches, firewalls, load balancers, WAFs, patch panels, PDUs, UPSes and more —
drawn in the repository and vendor-neutral: vendor and model are fields on the
device, not artwork. Add your own folder of SVGs, or capture shapes from
the canvas into the project's own library. No vendor's icons or stencil packs
are shipped or fetched; see `docs/BRAND_AND_LICENSING.md`.

**Links.** Connect anywhere around a shape — the line meets a device on the
bearing to the device at the other end, not one of four fixed handles, and
follows as either end moves. Three independently editable labels per link
(source port, centre, target port), each draggable along the line; path type,
arrow caps, width, colour, line style, waypoints and line jumps.

```
[FGT-HQ-01] -- port3 / Po10 ==== 10 Gb LACP — VLANs 10,20,30 ==== Te1/0/48 / Po10 -- [CORE-SW-01]
```

**Probes.** ICMP, TCP connect, DNS, HTTP, HTTPS, or manual. Per probe: target,
interval, timeout, failure and recovery thresholds, warning latency, enable
toggle. Nodes hold multiple labelled addresses (`Management`, `Loopback0`,
`WAN1`). `Test now` runs one check and starts nothing.

**Link health rules.** Manual, follow source, follow target, both endpoints
healthy, dedicated probe, or a named probe on a chosen node. The inspector and
the tooltip both say which rule is driving the line.

**Live view.** Healthy links carry dots along the real SVG path; warning is
amber and slower; down is red, dashed and still. Every status is paired with a
glyph (`✓ ! ✕ ? – ⚙`) so colour is never the only signal. A global Reduce
motion switch stops all animation. A per-device status history strip you can
scrub for the exact time and state, and click to enlarge.

**Discovery, when you ask for it.** Ping sweep over a range you type, which
resolves each answering address back to its name the way `ping -a` does, so
the hosts you add to the diagram arrive named rather than as a page of
numbers; a crawl
over SSH (or Telnet, if you choose it, or SNMP for read-only identification)
that reads LLDP/CDP neighbours, MAC tables and etherchannel membership to
propose a topology; config backups on demand, with diffs between captures.
Observation, not inference — a bundle is read from the device, not guessed.
A crawl merges into the diagram you already have rather than drawing a second
copy beside it; a re-crawl then reports what it found that your diagram does
not say — a switch that has gone, a link that now lands on a different port —
because folding those in silently would turn change detection back into
drawing.

**Backups.** Running and startup configurations, and any list of read-only
show commands, captured over SSH into a folder you choose — one folder per
device, timestamped, with a line-by-line diff between any two captures and
pass/fail checks over the output. **Optionally over SNMP** for Cisco IOS,
IOS-XE and NX-OS: tick *Ask Cisco devices to send their configuration over
SNMP* on the Backups tab, choose a read-write SNMP credential, and each
device is asked — through Cisco's configuration-copy table — to send its
configuration to an SFTP server of yours, named with its login under
Settings. Corelens waits for the device to report the copy done, collects
the file from your server and files it like any SSH capture, so history and
before/after work the same. It is the one SNMP write Corelens ever sends,
it is off until you tick it, and the tab states the cost: the device is
given the SFTP login inside that write, which v2c carries in clear and v3
with privacy encrypts. A device without the table, or one that refuses the
write, is read over SSH as usual and the run says why. Useful where a
read-write community is easier to get than a shell account, or where the
configuration should never pass through the engineer's laptop at all.

**Two engines.** By default a crawl runs the catalog-driven collector: one
YAML per OS under `resources/catalog/` names the fingerprint, the read-only
commands, what each feeds, and whether it is verified on hardware, from
documentation, or not yet. It follows CDP/LLDP neighbours, the next hop of
every route and neighbours known only from ARP, within the limits you set; a
FortiGate is read over SSH and, with an API login, over REST — policies,
addresses, FQDN resolutions, managed FortiSwitches and FortiAPs. Without an
API login its policies, addresses, address groups, virtual IPs and IP pools
are read from their `show firewall …` configuration over SSH instead, once
per VDOM it lists; that reading is built from Fortinet's documentation and
has not yet met a FortiGate. Catalogs
exist for Cisco IOS/IOS-XE, NX-OS, IOS-XR, ASA, AireOS, Arista EOS, Junos,
FortiOS and FortiSwitchOS, PAN-OS, ArubaOS-CX, ArubaOS-Switch, Meraki,
NVIDIA Onyx, Cumulus Linux (NCLU and NVUE) and SONiC, HPE Comware, Huawei VRP,
MikroTik, Cisco Small Business (SG/CBS), Cisco SD-WAN (Viptela), ArubaOS
Mobility controllers, Extreme EXOS, Ruckus ICX, Ubiquiti EdgeOS, UniFi switches, VyOS,
ESXi, Linux hosts and Windows; each says per command whether it
is verified on hardware, from documentation, or not yet. In this
release its SSH session is driven by a bundled Python sidecar (scrapli),
installed beside the app, which never writes a file and takes a secret only
on stdin; it is being replaced by Rust. The classic crawler below stays
selectable while the collector meets the rest of an estate.

**Which devices the classic crawler can log into.** Each platform is a
dialect: one reading of the version banner decides every command a device is
sent, and a platform is asked only its own spellings. Verified against real hardware:
Cisco IOS/IOS-XE, NX-OS, FortiOS (FortiGate and FortiSwitch), ArubaOS-Switch.
Built from vendor documentation and honest about it — each reports itself
unverified until real output replaces its test data: Junos, Arista EOS,
ArubaOS-CX, Dell, Palo Alto PAN-OS, Cisco ASA, Check Point Gaia, HPE
Comware, Huawei VRP, MikroTik RouterOS, EdgeOS/VyOS, Cisco and Aruba
wireless controllers, NVIDIA Cumulus Linux, SONiC. Anything with SNMP is
identified over SNMP. The way to turn "unverified" into "verified" is the
**Keep a diagnostic of this run** tick on a crawl: one folder with a debug
log of what the app did and every device reply with passwords, communities
and secrets removed, to send with a report.

**Where a packet goes.** **Path-Trace** calculates the path from the
routing tables the crawl collected — longest prefix, distance, metric,
recursive next hops, ECMP as branches, per-VRF tables, VXLAN/EVPN and OTV
where the data was collected — and refuses rather than guesses where it was
not. It says what it did not evaluate (ACLs, firewall policy, policy
routing it found). **Tracert** measures instead: a traceroute from this
machine or run by a device itself, each hop named by the crawled device
that answered, drawn onto a page of its own like a calculated path. A
device can also be asked which equal-cost leg it hashes a given flow onto.

**A backup files the device's tables too.** Beside its configuration, each
device's own interface, ARP, MAC address and routing tables, asked the way
its platform spells them and read-only. One tick turns it off.

**One device, without a crawl.** For a network that may not be walked:
right-click a device and **Get device info** logs in to that one device and
fills in its model, serials, software, stack members and the addresses on
its own interfaces — asking nothing about its neighbours and contacting
nothing else. The status line lists every command that was sent.

**A device's neighbours, added by hand.** Select a device and press
**Neighbours** (also on its right-click menu, under Connect). It lists the
device's LLDP and CDP neighbours from the newest collection run: the local
port, the neighbour's name, its port, address and platform, and whether the
project already has that device on this page, on another page, or not at
all. **Read now** asks the device itself over its saved login, sending only
its neighbour commands and contacting nothing else. Tick some or all and
**Add to diagram** places them round the device, each link with the port at
each end, as one undo step. A neighbour the project already holds is drawn
as that same device, never as a second one.

**A diagram you drew, checked against its devices.** **Fill in drawn links
from the devices**, on the canvas's right-click menu, asks every device drawn
on the page who is on its ports, and nobody else. A drawn link the devices
confirm takes its port at each end and the colour of what the port is made
of — Ethernet, SFP or QSFP; a drawn link no device reports turns purple;
management links are drawn sky blue, thinner, and can be hidden. No device
is added and no neighbour is followed. A legend says what the colours mean,
on screen and in exports.

**A terminal beside the diagram.** Right-click a device for an SSH session
in a tab of the dock — several at once, in the order you drag them into,
with search, a transcript saved beside the device's backups, and one command
sent to several sessions after a confirmation. **A serial console** has a
tab of its own: press **Console** and the USB console cable is found and
opened at 9600 8N1 without your having to know its port name; with two
cables in it asks rather than guesses. Nothing is sent by opening it, and a
break is sent only when you press **Send break**.

**Logins are a project's, and a saved secret is never shown again.** A
saved login belongs to the project it was typed into: it is listed, used and
deleted there, and nowhere else — not from another project, and not from the
start screen, which lists none. A password, community or key is visible
while it is typed and at no other time; no part of the application can read
one back. The same goes for the SSH host keys a project has remembered, its
runs, its diagnostics and its settings: closing a project ends its jobs and
clears the window, and deleting it deletes all of them. A project keeps as
many SSH logins and SNMP credentials as it needs, tried in order.

**Import.** A Corelens project package, a CSV of devices, or a Visio `.vsdx`
drawing. The `.vsdx` reader turns a drawing into devices and links rather than
into a picture — see below for exactly what it reads. All three are parsed on
this machine; nothing is uploaded to convert anything.

**Evidence.** Event timeline with filters, CSV of every state transition,
Markdown validation report, and diagram export to SVG, PNG, native PDF and
Visio `.vsdx`.

---

## What the Visio importer reads

A `.vsdx` is a ZIP of XML, so it is read directly — no Visio, no converter, no
service. The structure gives the shapes and which-connects-to-what. It does
*not* say which piece of text is a device name, which is an address and which
is an interface, because that is a house style rather than a standard. So the
reader works down a list, most reliable first, and shows you everything before
anything is drawn.

**Nothing is added until you press "Add to diagram",** and the preview is
fully editable: rename a device, correct an address, change its type, fix
which devices a link joins, correct a port, remove what does not belong, add
what the drawing left out. What is on screen is what lands on the canvas.

### Device name

1. **The shape's own text**, unless it reads as an interface (`Gi0/0/1`) or as
   a pair of them (`Gi0/0/1 <> Gi2/0/24`). Neither is ever taken as a name — a
   device must not end up named after the cable plugged into it.
2. **The nearest text block that could be a name**, within 1.5 inches of the
   shape's *edge* rather than its centre. One caption belongs to one device:
   every candidate pairing is ordered by distance and taken shortest-first, so
   two devices drawn close together do not both claim the same label.
3. **The Visio master name** (`ASA 5500`, `Workgroup switch`) — the fallback
   you see when a drawing never captions a shape.

### Address

Any IPv4 address in that same caption, so a caption of the form
`EDGE-FW-01 192.0.2.10` yields both the name and the address. Where a caption
holds several, they all arrive as addresses on the device — the first as the
primary, which is the one a check is aimed at.

It has to be separated from the name. A run-together caption is left unread on
purpose: `vpn01192.0.2.50` could be `vpn01` + `192.0.2.50` or `vpn011` +
`92.0.2.50`, and nothing decides between them. An imported address becomes a
monitoring target, so a wrong one is worse than a missing one — it would check
the wrong host and report green for a device that is down.

### Ports

1. **Shape Data on the connector** — `Port_A_Port_Name` / `Port_B_Port_Name`,
   or `Port_A` / `Port_B`. This is stated rather than inferred and beats every
   heuristic below. If you can add it in Visio, it is the single change that
   makes port import exact.
2. **The connector's own label**, when it names both ends at once — split on
   `<>`, `<->`, `--` or `->`.
3. **A floating pair label** within 0.75 inches of the connector's *line*.
   Distance is measured to the whole run rather than its midpoint, because a
   long connector often carries its label near one end.
4. **A single interface label** within 0.9 inches of each end.

Both ends are written onto the link, and the pair is written along the middle
of the line as a centre label as well.

### Links

**Glue is authoritative.** A connector glued to a shape in Visio produces a
`<Connect>` entry and the link is certain. Each end is resolved on its own, so
a line glued at one end and merely touching at the other is still imported —
the unglued end resolves to the nearest device within 1.2 inches, and the
preview says how many links were worked out that way, so those can be checked
rather than trusted. An end far from anything stays unresolved: inventing a
device for it would be worse than dropping the line.

**Line colour** is carried across where the drawing states one, so a diagram
that colours carrier circuits differently from fibre runs still does after
importing.

### Device type, model and inventory

The Visio master name gives the type — router, firewall, core or access
switch, wireless controller, access point, server, storage — and is kept
verbatim as the model, including part numbers such as `N9K-C93180YC-EX Front`.
Rack-mounted equipment is recognised as equipment: the rack-unit stencils are
one-dimensional shapes carrying begin/end geometry exactly as a connector
does, and the two are told apart by whether that geometry *is* the shape's own
box.

Any Shape Data the drawing carried is kept: `Manufacturer` becomes the
device's vendor, `Room` becomes its rack, and the rest goes to its notes.

### Layout

Positions come from the drawing. Visio measures in inches from the bottom-left
and places a shape by its centre; the canvas measures in pixels from the
top-left. Each shape's own width and height are used where the drawing states
them, and the scale is taken from the drawing rather than fixed, so a rack of
switches stacked a fifth of an inch apart arrives stacked rather than piled.
One Corelens page is created per Visio page.

### What it will not do

Invent. A device the drawing never named arrives under its master name; a link
whose ports were never labelled arrives without ports; and a drawing that
glues nothing produces its devices plus a plain statement that its connections
cannot be read, rather than a guessed topology.

### Limits

`.vsdx` only. `.vsd` is the pre-2013 binary format and carries none of this
structure — the importer recognises one and says so, and the fix is to open it
in Visio and Save As `.vsdx`.

Exports from some tools, Lucidchart among them, glue nothing at all. Their
cables are still read as links, but every endpoint is worked out from where
the line was drawn rather than stated by the file, so the whole drawing
arrives flagged for review.

---

## Build from source

### Prerequisites

- [Node.js](https://nodejs.org) 20
- [Rust](https://rustup.rs) stable
- **Windows:** Visual Studio C++ Build Tools + Windows SDK; WebView2 runtime
  (already on Windows 11 and current Windows 10)
- **Linux:** `libwebkit2gtk-4.1-dev libsoup-3.0-dev libssl-dev libxdo-dev
  libayatana-appindicator3-dev librsvg2-dev build-essential curl wget file
  pkg-config`
- **macOS:** Xcode command line tools

### Develop

```sh
npm install
npm run tauri dev
```

`npm run dev` runs the frontend alone in a browser, which is useful for UI
work. There is no backend in that mode: projects go to browser storage and
probing is unavailable. The app says so in a banner rather than pretending.

### Test

```sh
npm test            # frontend (Vitest)
npm run typecheck   # TypeScript, strict
npm run lint        # ESLint
npm run rust:test   # probe engine + app backend
cargo test --workspace   # every Rust crate
```

Note that `npm run rust:test` covers the probe
engine and the app backend but not `corelens-discover`; `cargo test
--workspace` is the one that runs everything.

CI runs the suites on Ubuntu and Windows, then bundles the Windows and macOS
installers, signs and scans the Windows one, and installs it on a clean
Windows runner to check it starts. A push to `main` whose version has no
GitHub Release yet then gets one, with the installers, their updater
signatures and the `latest.json` the app's update check reads. The Linux bundle and the job that boots
the AppImage in a container with no WebKit installed are in the workflow,
switched off.

Every pull request is also held to clippy for Windows, cross-checked on Linux, so code that only Unix tests use cannot stop a release's Windows run. To check it locally, with the MinGW toolchain installed (`gcc-mingw-w64-x86-64` on Debian and Ubuntu):

```bash
rustup target add x86_64-pc-windows-gnu
cargo clippy --workspace --all-targets --target x86_64-pc-windows-gnu -- -D warnings
```

A script test that starts `bash` is skipped on Windows with `describe.skipIf(process.platform === 'win32')`, as `scripts/fmt-at-merge.test.mjs` and `scripts/bench-gate.test.mjs` are; Windows has no bash on its runners.

### Formatting

The Rust code is kept in rustfmt's default style (`rustfmt.toml`). Run
`cargo fmt --all` before committing; CI runs `cargo fmt --all --check` and
fails on anything it would change. The commit that first formatted the tree
is listed in `.git-blame-ignore-revs`, so that `git blame` shows who wrote a
line rather than who formatted it. Point git at it once in each checkout:

```sh
git config blame.ignoreRevsFile .git-blame-ignore-revs
```

The branch that brings a formatting commit is merged with a merge commit,
never "Squash and merge" or "Rebase and merge": those put a different commit
on main, and git blame silently ignores a hash in `.git-blame-ignore-revs`
that it does not know. `scripts/fmt-at-merge.sh` redoes the formatting on
the main of the day just before such a merge.

### Build installers

```sh
npm run tauri build
```

Tauri filters bundle targets by host platform, so each machine produces its
own: `.deb` + AppImage on Linux, NSIS + MSI on Windows, `.app` + `.dmg` on
macOS. Cross-compiling between platforms is not supported — that is why CI has
a job per platform.

---

## Security model, in detail

- **Probe targets are validated before they can reach a process argument, a
  socket or the resolver** (`crates/corelens-probe/src/validate.rs`). Shell
  metacharacters, whitespace, quotes, control characters and leading dashes are
  rejected. Unit tests cover the injection cases directly.
- **`ping` is invoked with an argument vector.** No `cmd.exe`, no PowerShell, no
  string interpolation, and no shell plugin in the capability set.
- **The IPC surface is a fixed list of named commands** (138 at this
  release), each registered by name in `src-tauri/src/main.rs`. No generic
  execute.
- **File access is mediated by Rust**, and writes go only to a path or folder
  chosen in a native dialog. A capture path cannot escape the backup folder,
  and a stencil pack name cannot escape the stencils folder — both asserted by
  tests.
- **Secrets never cross the IPC boundary.** The vault returns ids, not
  plaintext.
- **CSV export prefixes cells starting with `=`, `+`, `-` or `@`** with an
  apostrophe, so an imported device name cannot execute as a spreadsheet
  formula.
- **`open_external_url` accepts only `http://` and `https://`** and is tested
  against `file://` and `javascript:`.

---

## What a green link actually proves

A passing check proves that *this machine* reached *that target* with *that
method* at *that moment*. It does not prove every drawn hop in the path is
healthy, and it does not prove end-to-end application traffic. Link colour
follows the rule you selected for that link.

The app states this in the About dialog, the link inspector and every exported
report. It is the difference between a monitoring tool and a reassurance
machine.

---

## Known limitations

- No NetFlow, sFlow, IPFIX or vendor-API polling. Deliberate non-goals.
  SNMP exists to identify a device and read its tables during a crawl, and
  — opt-in, Cisco only — to ask a device to send its configuration to your
  SFTP server; never as a monitoring transport. Probes are
  ICMP/TCP/DNS/HTTP(S).
- Drawing exports (SVG/PNG/PDF/Visio) cover the **active page**. CSV and the
  Markdown report are project-wide, because an inventory silently missing
  devices would be a nastier surprise than a diagram of one page.
- The Visio export writes a single-page `.vsdx`, and glues connectors to one of
  four sides rather than carrying the on-canvas bearing.
- macOS and Linux builds are unsigned.
- The database is not encrypted at rest.

---

## Licence

**Corelens Desktop AI is commercial software.** It is licensed by Ritaj LLC
under the end-user licence in [`LICENSE`](LICENSE), not sold. Without a
licence file it runs as a **14-day trial**. A licence file names who it is
for, its seats, its expiry date and its features, and is loaded under
*Settings → Licence*. It is checked on this computer, with no network call:
no activation server, no account, no telemetry.

**When the trial or the licence ends, Corelens becomes read-only.** Projects
open and can be looked at. Everything else waits for a licence: editing and
saving, checks and sweeps, connecting to devices, exports, reports and
printing, new collection runs, crawls and backups, the AI assistant,
diagnoses that contact devices, approving an investigation, starting a live
session, and changes to devices. Nothing is hidden or deleted, and loading a
licence brings it all back at once. Within the last 14 days of a licence,
the app says so.

**What you make with it is yours** — diagrams, reports and exports. **What is
reserved** — copying beyond your licence, passing it on, selling it,
modifying it, building derivative works from it, rebranding it, or reverse
engineering it — needs written permission from Ritaj LLC, except where a
component's own licence allows it (below).

**The Mac App Store edition is not offered under this licence for now.**

Copyright © 2026 Ritaj LLC. All rights reserved. The full terms are in
[`LICENSE`](LICENSE). "Corelens" is the name of this program and is not claimed
as a trademark. Anthropic, OpenAI, Snowflake, Ollama, Cisco, Fortinet, Palo
Alto Networks, Juniper, Arista, HPE Aruba and the other names that appear here
are trademarks of their owners; Corelens is not affiliated with or endorsed by
any of them.

**The components it is built on keep their own licences**, and nothing above
changes them. All of them — 37 npm packages and 776 crates — are credited in
[`THIRD-PARTY-NOTICES.md`](THIRD-PARTY-NOTICES.md) with their licence texts in
full, generated from the real dependency trees. That file and `LICENSE` are
installed beside the application. Each component is licensed under its own
licence, which governs that component and which Corelens's licence neither
limits nor alters.

**There is no GPL, AGPL or SSPL anywhere in either tree**, so nothing Corelens
is built on stops it being licensed commercially. Five crates are MPL-2.0,
which is copyleft per file: linking them is expressly allowed, they are used
unmodified, and the notices say where their source is. The collector uses
paramiko, which is LGPL-2.1: you may modify it and replace it in your own
installation, as section 6(b) of [`LICENSE`](LICENSE) sets out.

## Documentation

- `ARCHITECTURE.md` — structure, data model, probe lifecycle, security boundaries
- `docs/USER_GUIDE.md` — how to use it (also built into the app's Help)
- `docs/INSTALL-WINDOWS.md` — installing on Windows and trusting the signature
- `docs/INSTALL-MACOS.md` — installing on a Mac: first open, the collector on Apple Silicon, where it keeps things
- `docs/SIGNING.md` — how the Windows installer is signed and scanned
- `docs/PROBE_BEHAVIOR.md` — exact threshold and state-machine behaviour
- `docs/BRAND_AND_LICENSING.md` — why no vendor icons ship, and where yours go
- `docs/RELEASE-NOTES.md` — what changed in each version
- `docs/DIAGNOSE.md` — Diagnose network: what it checks, the report, the fix plan and your approval
