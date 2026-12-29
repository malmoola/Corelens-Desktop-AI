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
| `updates.ritajit.com` | The update check: one request for the file that names the newest release. Going back: one request, which names the version running, for the file that names the release before it. | When you press **Check for updates**, or at start if you turned that on. Off by default. When you press **Ask for the previous version**, and again when you choose to go back to it. |
| `github.com` and `*.githubusercontent.com` | The download of an installer, a public file the publisher keeps as a release asset on GitHub. The request carries no credential, and the installer is installed only if its signature matches the application's key. | Only when you choose to install an update the check found, or to go back to the version before. |
| `api.anthropic.com`, `api.openai.com` | The chat, its model list and its connection test. | Only when that provider is chosen, its key is given and you have agreed to send questions there. Never while Local only is on. |
| `api.meraki.com` | Meraki's Dashboard API. Reading is GET only. A change is sent only after you approve its proposal in the window, typing its name; a live tool (ping, cable test) runs only after you approve that one run. | Only when you start it, with your own key, inside the organisation and networks the project is limited to. |
| `api.us.security.cisco.com`, `api.eu.security.cisco.com`, `api.apj.security.cisco.com`, `api.au.security.cisco.com`, `api.in.security.cisco.com`, `api.uae.security.cisco.com` | A cloud-delivered Firewall Management Center's API, in the region you choose. A change is sent only after you approve it. | Only when you have added one in Settings, with your own API token, and read it, diagnose with it or approve a change. |
| `id.cisco.com`, `apix.cisco.com` | Cisco's PSIRT openVuln API for known advisories, with your own API client. | Only when you check devices for known advisories with that source on, after approving the request; it carries only platform, model and version. |
| `services.nvd.nist.gov` | NIST's National Vulnerability Database, for known advisories. | Only when you check for known advisories with that source on, after approving the request; it carries only product and version. |
| `www.cisa.gov` | CISA's Known Exploited Vulnerabilities list, downloaded and matched on this computer. | Only when you check for known advisories with that source on. Nothing about your devices is sent. |
| `security.paloaltonetworks.com` | Palo Alto Networks' security advisories, for known advisories. | Only when you check for known advisories with that source on, after approving the request; it carries only the PAN-OS version. |
| `reactflow.dev` | The credit on the canvas. | Only when you click it; the link is handed to the system's browser. |
| `localhost`, `127.0.0.1`, `::1` | This computer: Ollama's default address. | When Ollama is the provider at its default address. Nothing sent there leaves the machine. |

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
always checked). An administrator's policy can name a syslog server as well
(`auditSyslog`, see the administrator's guide): every project's ledger then
goes to it from its first record without being turned on, whether or not
Local only is on, over TCP or UDP. Apart from that one, each is reached only
when you start the thing that needs it.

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
Microsoft's setup program from `go.microsoft.com`. A Mac keeps crash logs of
its own and has its own Analytics settings for what it shares with Apple;
Corelens does not read or send them.

**Crash reports and problem reports are not sent.** A crash report, a problem
report and a diagnostic bundle are written on your computer; you read one and
send it yourself, by email, or delete it. A report you send can contain
device addresses and names unless you mask them. See *When something goes
wrong* in the user guide.

**A copy that updates itself carries a read-only download pass.** The
installers are release assets of a repository the public cannot open, so a
release is built with a pass that can only download them. The pass is the
same in every copy of a release and says nothing of who you are. The
application shows it only when it downloads an installer from that
repository, never with the update check and never to any other address. A
build made without a pass has none, and its copies are updated by hand.

**Going back to the previous version.** Asked for in Settings, and never
done by the application itself. The version before is named by one file at
the update address, kept for the version running and never changed by a
later release, and is accepted only when it is older than the version
running. The file is read with no pass, an answer that sends the request to
another host is not followed, and any answer but the file or "no such file"
is reported as a failure, never as "there is no earlier version". Its
installer is fetched as an update's is, with the same pass, and
is installed only if its signature matches the application's key and was
made for that very version, so a changed file cannot pair that version's
name with another installer. An administrator who turns the update check off
turns this off. Before a new version first opens the database, one copy of
it is kept in the data folder, readable by the same account alone. Going
back can put that copy back, after setting the current database aside whole
in a file beside it. A restore is recorded in the ledger of the database it
produced, with where each chain of the ledger stood in the data set aside,
and never moves the trial's start or the latest time seen back. Deleting the
copy or a file set aside is recorded in the ledger too. A going-back whose
installer never finished is undone at the next start, before the database
is opened, only when the database's files are byte for byte what they were
when the installer was started; that, and data set aside being made the
data again when asked, are recorded as well.
The copy and any file set aside hold what the database held at that time,
saved logins in their encrypted form included, also those of a project or a
workspace deleted since, until you delete them in Settings under
**Updates**. A version from before this part (2.31.0 and earlier) does not
list them: after going back to one they stay in the folder `before-update`
of the data folder until they are deleted there. Neither is part of an
export or of the diagnostic bundle.

## The licence

Corelens Desktop AI is commercial software, licensed by Ritaj LLC. A licence
is a file signed with the publisher's Ed25519 key; the application holds only
the public key and checks the file on this computer, with no network call, at
start, every hour while it runs, and when the computer wakes or its clock
jumps.

- Without a licence it runs as a 14-day trial, and a licence's expiry is
  announced 14 days ahead.
- A licence is issued for one computer's request code, a one-way hash of the
  identifier the system keeps for that computer. Corelens shows the code and
  never sends it anywhere; you do.
- When the trial or the licence ends, Corelens is read-only: no editing or
  saving of projects, no check or sweep, no terminal or other login to a
  device, no export, no new collection, crawl or backup, no AI action, and no
  change, save or rollback proposed or approved, except your own rollback of a
  change already applied, which only puts a device back as it was. Checks,
  sweeps and terminal sessions under way are ended. Opening and viewing
  projects, the settings, the diagnostic bundle and loading a licence stay
  open, and nothing is hidden or deleted. The program behind the window
  refuses each of these itself, not only the window's buttons.
- Whether the copy is licensed is worked out from the file, the request code
  and the trial's markers, and held in memory; no setting or database row
  says so, so editing either unlocks nothing. An offline check cannot stop a
  modified program from skipping it.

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
project open in that workspace. Each workspace's logins are sealed with a key
of the workspace's own, itself sealed by the vault's key, so one passphrase
opens them all. Deleting a workspace deletes its logins and that key, and the
deleted rows are overwritten in the database; exports of the vault or of a
project saved earlier still hold those logins, under the vault's passphrase,
and so do the copy of the database kept before an update and any data set
aside by going back, until you delete them.
Every use of a saved login is logged on this computer: which login, what for,
on which device, when and how often, and never the secret. A workspace's
logins have a log of their own, erased with the workspace. A user name and
password typed into the terminal's Connect form are not a saved login: they
are used to open that one session and are kept nowhere, not in the vault, the
project, this log or any other, and the password is taken out of the form as
it is sent. Because it is not in the vault, such a password is not among the
values the redaction finds by value.

**Windows servers.** A Windows server is signed in to over WinRM on HTTPS
(port 5986). The server's certificate is checked against the authorities the
computer trusts and against the name or address connected to, and there is no
setting that turns the check off. Nothing is sent to a server that fails it.
The login (NTLMv2) is made inside TLS and is bound to the server's certificate
and to the service's name, so a login captured by one server cannot be passed
on to another. A failure over HTTPS is reported and is never followed by a try
over HTTP. Unencrypted HTTP (port 5985) is used only for a server a person
allowed it for, by address, in the device's inspector; the setting is kept
per project on this computer, outside the project file, and no assistant,
plan, tool or document can change it. Over HTTP the messages are sealed with
the login's own keys, but no certificate proves who answers: a machine at that
address can capture the login attempt. The window says so beside the switch,
on the approval card of every plan step that will go that way, and under every
answer read that way, and the log of the login's use and the plan's record say
which way was used. PowerShell on the server runs under the server's own
execution policy, which Corelens does not override. This part is built from
Microsoft's protocol documents.

**Local only** keeps every question on this computer. It holds for a project
when this computer's switch or the switch of the project's workspace is on.
While it holds, the chat is built through one check that refuses any provider
but Ollama on this computer (localhost, 127.x or ::1), the assistants' bridge
is off, and a program that tries to use it is refused. An assistant connected
through the bridge is separate from the chat: what it reads goes to its own
provider. It can use a project only where the project's workspace lets
assistants in, which a new workspace does not.

## Workspaces

A workspace holds one customer's projects, its logins, its local-only switch
and whether assistants may use its projects. An export, a `.corelens` package
and the shared folder's copy of a project carry only the workspace's name and
whether local only held and assistants were let in; no setting, folder, key
or login. A project brought in joins a workspace only when the person
chooses one, and the workspace it joins is made at least as strict as the
one it came from. Deleting a workspace deletes its projects, its settings,
its logins, their key and their use log, and erases the content of its
projects' ledger records. It does not reach copies of its projects in a
shared folder, the backup and export folders its projects wrote to, or vault
and ledger exports saved earlier.

## Changes to a device

An assistant can only propose a change. Corelens reads the device's running
configuration to show you the commands and what they would change, and no
configuration command is sent until you approve that exact proposal in the
Corelens window. A change that you approve is checked afterwards against what
was read before and after, and a rollback, and a keep, are proposals of their
own that you approve. An assistant connected through the AI bridge works
only inside an investigation you approved, on the devices it names and
within its command budget. The chat inside Corelens runs read-only commands
and diagnoses without asking; Corelens decides what is read-only and
refuses everything else before anything is sent, and the chat never sends a
command that changes a device outside an approved proposal. While the
licence is read-only none of this can start.

Every change, every decision on it and every call an assistant made is a
record in the ledger.

## The ledger and its limits

The ledger is an append-only record, one hash-chained chain per project and
one for the application, signed at checkpoints with an Ed25519 key that is made
when the vault is first unlocked, sealed with the vault's key and kept in the
system's keychain.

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
- **Signatures taken out are missed.** The application lists the checkpoints
  it signed, and keeps their number and a hash over them in the system's
  keychain. A chain missing any is reported, on this computer and in an
  export of it, and is not signed again unless a person asks, which leaves a
  record in the chain saying so. Whoever can write the account's keychain
  can defeat this.
- **A key change after a discard is a declared break.** Discarding the vault
  destroys the key. The next key is made with a record saying which key it
  replaces, and a checker pinning the new key sees the old key's checkpoints
  as declared; it is not thereby trusted.

## Reporting a problem

Say what you found on the publisher's page, without real addresses,
hostnames, passwords or keys. If you have a problem report, make it as the
user guide describes, with the mask on, read it through, and ask how to send
it privately.
