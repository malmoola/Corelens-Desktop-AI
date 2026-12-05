# Corelens Desktop AI: security overview

This page says what Corelens does with your data and your network, and what
it cannot promise. It is written from what the application does, and the
[privacy policy](PRIVACY.md) and the [user guide](USER_GUIDE.md) say the
same things at more length.

## What leaves the computer, and when

Corelens makes no request on its own except the ones below, and each starts
with something you did. They are of three kinds, and
`resources/hosts.json`, which a test reads, names every one.

**1. Hosts written into the application.** A fixed list, each used only for
the reason given:

| Host | What it is for | When |
| --- | --- | --- |
| `updates.ritajit.com` | The update check: one request for the file that names the newest release. | When you press **Check for updates**, or at start if you turned that on. Off by default. |
| `api.github.com` and `*.githubusercontent.com` | The download of an installer, which the publisher keeps as a release asset on GitHub. | Only when you choose to install an update the check found. |
| `api.anthropic.com`, `api.openai.com` | The chat, its model list and its connection test. | Only when that provider is chosen, its key is given and you have agreed to send questions there. Never while Local only is on. |
| `api.meraki.com` | Meraki's Dashboard API, read-only: every request is a GET. | Only when you start it from the Meraki tab, with your own key. |
| `reactflow.dev` | The credit on the canvas. | Only when you click it; the link is handed to the system's browser. |
| `localhost`, `127.0.0.1`, `::1` | This computer: Ollama's default address. | When Ollama is the provider at its default address. Nothing sent there leaves the machine. |

The Mac App Store edition has no update check.

**2. Hosts built at run time.** These come from what you type or from what a
crawl finds, so no list could name them, and they are described instead:
Snowflake Cortex at `<account>.snowflakecomputing.com`, an OpenAI-compatible
service at an address you type (an Azure resource, for example), Ollama at an
address other than this computer, Meraki's regional shards (a redirect or next
page outside Meraki's domains is refused and the key is never sent there), the
devices you name and the ones a crawl finds from them, the local network during
a ping sweep, the DNS server or file server a probe or an SNMP backup
names, and the syslog server you name for a project in Settings → Audit, which
receives that project's ledger records only while you have forwarding turned
on (it is off by default, never while Local only is on for that project's
workspace or this computer: Local only coming on turns it off, and nothing
written while Local only is on is ever sent; over TLS its certificate is
always checked). Each is
reached only when you start the thing that needs it.

**3. Names that appear in the source and are never contacted:** XML
namespaces, links you open in your own browser, text from devices' output,
and names reserved for examples.

The window itself cannot reach the network: its content-security policy
allows only the application's own files and the channel to its Rust side.

**The platform has diagnostics of its own.** They are the system's, not
Corelens's, and Corelens does not control them. On Windows the WebView2
runtime that draws the window is part of Microsoft Edge and has its own
settings for what it sends to Microsoft, Windows Error Reporting may keep or
report a crash, and an install on a machine without WebView2 downloads
Microsoft's setup program from `go.microsoft.com`. On a Mac, if *Share with
app developers* is on in the system's Analytics settings, Apple passes crash
reports of apps from the Mac App Store to their developers.

**Crash reports and problem reports are not sent.** A crash report, a problem
report and a diagnostic bundle are written on your computer; you read one and
send it yourself, by email, or delete it. A report you send can contain
device addresses and names unless you mask them. See *When something goes
wrong* in the user guide.

**The publisher's copy carries a read-only download pass.** The installers are
release assets of a private repository, so a copy of Corelens that is updating
itself shows a pass built into the application, which can only download them.
The pass is the same in every copy and says nothing of who you are, and the
application shows it only to an installer of that repository.

## Secrets

**Redaction.** Nothing leaves for an AI provider, an assistant, a log or an
export until it has been through the redaction: private-key blocks, every
vendor's password, community, key and pre-shared-key lines, every secret the
unlocked vault holds, found by value wherever it appears, and the shapes
no keyword announces, such as password hashes and providers' API keys. A
result that still looks as if it holds a secret is withheld, not sent. It
works on the forms Corelens knows: a secret it cannot recognise and that is
not a saved login, such as a password typed into a note, can get through.
Names, addresses and the rest of a configuration are not removed from what an
AI provider is sent. The diagnostic bundle and the reports also mask
addresses and names, and the mask is on by default in a report.

**The vault and the keychain.** Saved logins are kept encrypted in the
application's vault, opened with a passphrase you choose, which is never
stored. The vault's key goes in the system's keychain only if you turn on
*Open by itself on this computer*. AI providers' API keys are kept in the
keychain and are sent only to their own provider. A saved login is used to log
in to your devices and is never given to a model. A login belongs to one
project, or to every project of one workspace, and is reached only from a
project open in that workspace. Deleting a workspace deletes its logins.

**Local only** keeps every question on this computer. While it is on, the chat
is built through one check that refuses any provider but Ollama on this
computer (localhost, 127.x or ::1), the assistants' bridge stops listening,
and a program that tries to use it is refused. An assistant connected through
the bridge is separate from the chat: what it reads goes to its own provider.

## Changes to a device

An assistant can only propose a change. Corelens reads the device's running
configuration to show you the commands and what they would change, and no
configuration command is sent until you approve that exact proposal in the
Corelens window. A change that you approve is checked afterwards against what
was read before and after, and a rollback, and a keep, are proposals of their
own that you approve. An assistant works only inside an investigation you
approved, on the devices it names and within its command budget. While the
licence is read-only none of this can start.

Every change, every decision on it and every call an assistant made is a
record in the ledger.

## The ledger and its limits

The ledger is an append-only record, one hash-chained chain per project and
one for the application, signed at checkpoints with an Ed25519 key that is made
when the vault is first unlocked and kept sealed in the system's keychain.

- Retention is the time you chose for what AI was given and changed. Older
  records are pruned from the start of a chain only while the vault is
  unlocked, and a signed record says how many went.
- Deleting a project erases what each of its records said and keeps their
  numbers and hashes. The application's chain gets a signed tombstone naming
  the project's chain, its record count and its last hash.
- An export carries the chains, their records and their signed checkpoints
  as JSON lines, and `corelens-desktop-ai --verify-audit <file> --key
  <fingerprint>` checks it on another computer. Without a fingerprint it never
  says a chain holds.
- **The limits.** The signing key is held by the same person who holds the
  computer. Verification shows tampering only to someone who noted the key's
  fingerprint beforehand and holds an earlier copy, and it proves nothing
  against the holder of the computer, who can sign a rewritten chain. The
  whole database put back to an earlier state agrees with itself.
- **A key change after a discard is a declared break.** Discarding the vault
  destroys the key. The next key is made with a record saying which key it
  replaces, and a checker pinning the new key sees the old key's checkpoints
  as declared; it is not thereby trusted.

## Reporting a problem

Say what you found on the publisher's page, without real addresses,
hostnames, passwords or keys. If you have a problem report, make it as the
user guide describes, with the mask on, read it through, and ask how to send
it privately.
