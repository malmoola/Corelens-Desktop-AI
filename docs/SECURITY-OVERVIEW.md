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
| `github.com` and `*.githubusercontent.com` | The download of an installer, a public file the publisher keeps as a release asset on GitHub. The request carries no credential, and the installer is installed only if its signature matches the application's key. | Only when you choose to install an update the check found. |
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

**An update is a public, signed file.** The installers are release assets
of the publisher's public repository on GitHub, downloaded as anybody could
download them: the application holds no password, token or key for them,
and none is built into a release. A download is installed only if its
signature matches the application's key. An administrator can turn the
update check off.

**An earlier version is installed from its installer.** The application
does not fetch one. Versions after 2.31.0 and before 2.34.1 kept a copy of
the database before they first opened it, and any data they set aside, in
the folder `before-update` of the data folder, readable by the same
account alone. This version neither makes nor reads such files and leaves that
folder as it is. The files hold what the database held at that time, saved
logins in their encrypted form included, also those of a project or a
workspace deleted since, until you delete them there. They are part of no
export and of no diagnostic bundle.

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
and so do the files an earlier version kept in the folder `before-update`
of the data folder, until you delete them.
Every use of a saved login is logged on this computer: which login, what for,
on which device, when and how often, and never the secret. A workspace's
logins have a log of their own, erased with the workspace. A user name and
password typed into the terminal's Connect form are not a saved login: they
are used to open that one session and are kept nowhere, not in the vault, the
project, this log or any other, and the password is taken out of the form as
it is sent. Because it is not in the vault, such a password is not among the
values the redaction finds by value.

**Device and manager APIs.** The HTTPS API of a firewall, switch, FMC or ISE
usually has a certificate no public authority signed. The first time one is
met, its fingerprint is shown and no login or token is sent until it is
approved in the window; no assistant can approve it. Afterwards the login is
sent only to that certificate, and a different one is refused. Cisco's cloud
hosts are public sites: their certificate is checked against the public
authorities and the host's name on every path, reads and changes alike, and a
fingerprint kept by an earlier version is not used.

**Windows servers.** A Windows server is signed in to over SSH, through the
server's own OpenSSH service, on the device's SSH port (22 unless another is
set on the device). The session is the same SSH client Corelens uses for
network devices, with one difference: a Windows login often opens a whole
domain, so it is sent only to a machine whose host key you have approved in
the window as a Windows server of yours (a key kept earlier for a device with
its own Windows login still counts). A machine met for the first time is sent
nothing, and neither is one that later shows another key. A read that would
have the server sign in to a share or to another server is refused unless
that server is a device of the project. WinRM is a second way in, used only
for a server the person chose it for in the window. The choice is kept on
this computer, apart from the project's document, so no assistant, plan,
tool, document or imported project can change how a server is reached, and
no way is tried in place of another. The login is the one saved for Windows servers, a kind of its
own: it is never offered to a network device, a network device's login is
never offered to a server, it is sent once, and one a server refused is not
sent again while the application is open. The log of the login's use and a
plan's record say which way it went, and the approval card of every plan
step for a server says so before it is approved. For a read or a plan's step
no terminal is opened: PowerShell is started by one fixed command line
(`powershell.exe -NoProfile -NonInteractive -Command -`), and a command is
sent as plain text on its standard input, never on a command line. A secret
is not part of that text and is on no command line either: it is handed to
the server inside the encrypted session before the command, a line before
the command reads it into a SecureString, without handing it to a cmdlet,
and it is removed from the environment of the PowerShell that runs the
command before the command's first line, so the command and what it starts
do not find it there. The PowerShell that started that one, which read the
secret from the session, keeps it in its own environment until the command
has ended: for that long an administrator of the server, or the same
account, could read it from that process. If it did not arrive, PowerShell is ended before the command and
nothing of it is run. A secret is one line, and one holding a line break or
a control character is refused before anything is sent. Handing a secret
over, and having a command read as UTF-8, depends on the shell that answers
SSH on the server: PowerShell and `cmd.exe` are known, and behind any other
a step with a secret or a command outside plain ASCII is refused.
A command that outlasts its time limit or writes more than is kept is ended
on the server by its process number, and the answer says whether that
worked. The same is done where the connection is lost while a command runs
(Corelens signs in again to end it), where Stop in Ask AI gives a read up,
and where the application is closed while one runs. A plan's step is sent
only to the SSH port its approval card showed. This was checked against a real server with PowerShell as its
SSH shell and with `cmd.exe` as its SSH shell. PowerShell
on the server runs under the server's own execution policy, which Corelens
does not override. Switching the server's SSH service on and off is the
server administrator's work, described in the user guide; Corelens runs none
of it, and a plan is refused a line that touches that service.

**Windows servers over WinRM.** Over HTTPS (port 5986) the certificate is
checked before the login is sent: accepted where this computer trusts its
authority and it is in date for the address used, and otherwise only where
the person approved that very certificate in the window by its SHA-256
fingerprint. An approved certificate is accepted whatever its name and dates
say; one the system reports as revoked is not. A server that shows another
certificate than the approved one, and not one this computer trusts, is sent
nothing. No assistant can approve a certificate. The login is NTLM, bound to
the certificate the server showed, and is sent once. Over unencrypted HTTP
(port 5985), which asks before it is kept, messages are sealed by the login
but nothing says who answers: only the login saved on the device itself is
sent there, and every read says how it was made.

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
