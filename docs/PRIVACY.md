# Corelens Desktop AI — Privacy Policy

Ritaj LLC publishes Corelens Desktop AI. This policy covers the application
on every platform.

**In short: Corelens collects nothing.** There is no account and no
analytics or telemetry, and apart from the update check described below it
sends nothing to Ritaj LLC by itself. A crash report is written on your
computer and reaches Ritaj LLC only if you send it. A report you send can
contain device addresses and names unless you mask them. Ritaj LLC uses a
received report only to fix the problem and deletes it when that is done.
Ritaj LLC never receives your projects, your credentials or anything else
you do in the application unless you send it. The AI features are off
until you turn them on; while they are on, what they read goes to the AI
provider or assistant you chose, and not to Ritaj LLC. [What that
is](#ai-features) is set out below.

## What stays on your computer

Everything you make or collect is kept on the computer the application runs
on:

- projects, diagrams, notes and the address register;
- what discovery, checks, backups and terminals read from your devices;
- credentials you save, encrypted in the application's vault with a key
  made from a passphrase you choose, which is never stored. The vault's key
  is kept in the system's keychain (Keychain on a Mac, Credential Manager
  on Windows) only if you turn on *Open by itself on this computer*;
- AI providers' API keys, and the Cisco API client and NVD key used for
  known advisories, if you add any, kept in the system's keychain;
- the Meraki Dashboard API key, if you add one, encrypted in the vault with
  the saved logins, as an FMC's or ISE's password or token is;
- the AI chat's conversations and the records of what AI was given and what
  it proposed, if you use those features;
- crash reports, in the data folder's `crash` folder, the newest 20, and the
  log in its `logs` folder. They are written here and are not sent anywhere;
  see [Crash reports and problem reports](#crash-reports-and-problem-reports).
- the licence file you load and the record of when the trial began on this
  computer, kept in the data folder, its database and the system's keychain.
  The licence is checked here, against a key built into the application,
  with no network call; neither it nor the trial's record is sent anywhere.
- this computer's request code, which a licence is issued for. It is a
  one-way hash of the identifiers the computer is known by, salted with the
  product's name, so it cannot be turned back into them and says nothing
  about the computer or who uses it. On Windows they are `MachineGuid`,
  which Windows sets when it is installed, and the system UUID from the
  computer's firmware; on a Mac, `IOPlatformUUID`, the Mac's hardware UUID,
  which stays the same when macOS is reinstalled; on Linux, `machine-id`,
  which the system sets when it is installed. It is worked out each time it is needed and shown only to
  you, in Settings → Licence; the application never sends it anywhere. You
  send it to your supplier yourself, by hand, when you ask for a licence,
  with a label for the computer if you type one. The identifiers
  themselves never leave the computer, and neither the host name, a network address
  nor a disk's serial number is read for it.

Deleting a project deletes what belongs to it, and not what you exported or
saved elsewhere. Its records in the ledger, the
append-only record of every change, every decision on one and every call an
assistant made, keep their numbers and hashes in the data folder, but what
each record said is erased, and the ledger records that the project was
deleted and how many records it had; the deletion offers to export the
project's records first, content included. The ledger is otherwise kept for
as long as Settings → AI keeps the record of calls, and records older than
that are removed with a signed record saying which. Clearing the list of
calls in Settings → AI empties that list only. Removing the application and
its data folder removes the rest, except what stays in the system's keychain
under the name "Corelens Desktop AI": the key that encrypts saved
credentials, the key that signs the ledger, sealed with the credentials' key,
the number of signatures made with it and a hash over them, by which a
signature taken out of the ledger is noticed, the API keys you saved for AI
providers and for known advisories, and the trial's record, which is
kept there so that reinstalling does not start a new trial. Those entries
hold no project data and can be deleted by hand, in Keychain Access on a Mac
or Credential Manager on Windows.

## What the application sends, and only when you ask

Corelens talks to the network only to do something you set up, or, for the
syslog server below, that an administrator's policy on your computer sets up:

- **Your own devices and services.** Pings, traces, name lookups, SSH,
  telnet, SNMP and the vendors' management APIs (for example a firewall's
  REST API) go to the addresses you enter or that discovery finds inside the
  limits you set. Logins you give are sent only to the device they are for.
- **Known advisories.** A check of your devices against the list built into
  the application asks nobody. If you leave an online source on and approve
  the check, which shows every request first, Corelens asks Cisco
  (`apix.cisco.com`, after signing in at `id.cisco.com` with the API client
  you saved), NIST's National Vulnerability Database
  (`services.nvd.nist.gov`, with your NVD key if you saved one) and Palo
  Alto Networks (`security.paloaltonetworks.com`) about a platform, a model
  and a version, and downloads CISA's list of exploited vulnerabilities
  (`www.cisa.gov`). Nothing else about a device is in a request: no name, no
  address and no serial number. Nothing is asked while *Local only* is on.
- **A cloud-delivered FMC.** If you add one, Corelens signs in to Cisco's
  address for the region you choose with the token you saved, to read it,
  and changes it only after you approve that change.
- **Your syslog server.** If you turn forwarding on for a project, that
  project's ledger records, which hold what was sent to your devices and
  what they answered with secrets removed, go to the one server you name.
  It is off until you turn it on, unless an administrator's policy says
  otherwise.
- **Your organisation's syslog server.** On a computer that an administrator
  manages, a policy can name a syslog server of the organisation's. Every
  project's ledger records, from the first on, then go to that server without
  your turning anything on, *Local only* or not, and it cannot be turned off
  in the application. Settings → Audit shows forwarding as managed by your
  organisation and names the server, and Settings → Support lists what the
  policy sets.
- **Meraki.** If you enter a Meraki Dashboard API key, the application reads
  your organisation from Meraki's Dashboard API with it. It writes there
  only when you approve a proposed change in the window, typing its name,
  and runs a live tool (a ping, a cable test) only after you approve that
  one run. What comes back stays on your computer.
- **Update check.** The copy you download can ask Ritaj LLC's update
  address, `updates.ritajit.com`, whether there is a newer release, when you
  press *Check for updates*, or at start if you turn that on (it is off
  until you do). That one request carries your computer's address and the
  updater's name, as any request to a web server does, and nothing about
  you or your work. If you then install the release, the installer is
  downloaded from Ritaj LLC's installers on GitHub. That request carries
  the same and nothing more: the installers are public files, and the
  application holds no password, token or key for them. An installer is
  installed only if its signature matches the application's own key. Going back to the previous version, when you ask for it in
  Settings, asks the same address which release came before yours: that
  request also names the version you have, and nothing else about you or
  your work, and that release's installer is downloaded the same way.
- **A shared folder.** If you choose a company folder to keep projects in,
  the application writes your projects there, with the names your system has
  for you and for this computer, so that colleagues see who has a project
  open and who saved it. While a project is open, its lock file there also
  holds a random number made up on this computer, which tells it from
  another of the same name. Who can read that folder is up to you and your
  organisation.
- **An AI provider,** if you turn an AI feature on. See the next section.

The update check, and the download if you install an update, are the only
ones of these that go to Ritaj LLC's own addresses, and they carry nothing
you do in the application.

## AI features

Corelens Desktop AI has two AI features: a chat inside the application, and
a way for an AI assistant on your computer to use Corelens. **Both are off
until you turn them on** in *Settings → AI*, and the application works the
same without them. Neither sends anything to Ritaj LLC.

- **You are asked first.** Turning the chat on asks you, naming the
  provider and saying what a question sends, and nothing is turned on until
  you agree. You are asked again when you choose another provider or change
  its address, before the next question goes there. Turning on assistants
  asks once, saying what an assistant is given and that it passes that on
  to its own provider.
- **The chat (*Ask AI*).** While it is off, the application makes no request
  to any AI provider. When you turn it on, it talks to the one provider you
  choose: Anthropic, OpenAI or a compatible server at an address you enter,
  Snowflake Cortex in your own Snowflake account, or Ollama at the address
  you set. Ollama's address is this computer unless you change it, and while
  it is, the conversation stays on this computer.
- **What a question sends to that provider.** Your question, the earlier
  conversation of the same project, the application's fixed instructions and
  list of tools, and what the tools returned. The request also carries the
  application's name and version.
- **What the tools can return.** Things from the project open in the window:
  its name, customer, site and ticket; its devices with their names,
  addresses, models, serial numbers and notes; links and neighbours;
  discovery results; backed-up configurations; diagnosis reports; and the
  output of read-only commands that Corelens runs on your devices with the
  logins you saved. If you chose a documents folder, also the names and the
  text of the documents in it. The model chooses what to read, and Corelens
  does not ask you before each read.
- **What is removed first.** Corelens removes the passwords, secrets, SNMP
  community strings, pre-shared keys, private keys and password hashes it
  recognises, and, while the vault is unlocked, the secrets of your saved
  logins where they appear (a very short one only where it stands alone).
  This works on the forms Corelens knows. A secret it cannot recognise and
  that is not a saved login, such as a password typed into a description, a
  note or a document, can be sent.
  Names, addresses, user names and the rest of a configuration are sent as
  they are.
- **Logins and keys.** Saved logins are used to log in to your devices and
  are never given to a model. A provider's API key is kept in the system's
  keychain and is sent only to that provider's address, which for OpenAI is
  the address you set. *Test connection* and *Refresh models* send it there
  when you press them, with nothing of your project or your conversation;
  they are not asked about first.
- **Changing provider.** The conversation belongs to the project, not to the
  provider. After you change provider, your next question sends that
  project's kept conversation to the new one. Clear the chat first if you do
  not want that.
- **Changes to a device.** A model can only propose a configuration change
  or a save. Corelens logs in and reads the device's running configuration
  to show you the commands and what they would change. No configuration
  command is sent until you approve the proposal in the Corelens window. A
  proposal you do not decide within its time limit is refused.
- **AI assistants on this computer (MCP).** Off until you turn on *Let AI
  assistants use Corelens*. While it is on, a program running on this
  computer under your account can use the same tools on the project open in
  the window, with the same removal of secrets and the same approval of
  changes. It connects through a local pipe or socket on this computer,
  using a key kept in your account's data folder. Nothing listens on the
  network. What Corelens returns goes to that program, which sends it to its
  own AI provider under that program's terms. Corelens does not control
  that.
- **Diagnose network.** Diagnose works from rules built into the application
  and uses no AI provider. Its report is sent to a provider only when the
  chat or a connected assistant runs a diagnosis or reads one.
- **What is kept.** The chat's conversation, a record of what the tools were
  asked and what they returned, the record of proposed changes, and
  diagnosis reports are kept in the application's database on this computer.
  They are not part of a project file or of a shared folder. Entries older
  than the period chosen in *Settings → AI* are removed when the application
  starts or the feature is next used; a proposal still open is kept until it
  is closed. You can clear the chat and the record of requests in Settings,
  and deleting a project deletes all of these for that project. A question you
  have typed and not sent stays on this computer with its project, so that it
  is there when you open the project again, until you send it, clear it or
  delete the project.

What a provider does with what it receives is covered by that provider's own
terms.

## Crash reports and problem reports

When Corelens stops with an error it writes a crash report in the data
folder, and the next start offers it to you in a banner. **Make a problem
report** in Help makes a similar one without a crash, and **Export
diagnostic bundle** makes a `.zip` of the log, the crash reports, the
version and system and this computer's settings. All three are made on your
computer and **nothing is uploaded**: you read the text, then copy it into an
email, or save it, yourself, or delete it.

- **What a report holds.** The version and system, where the error
  happened, the call stack, the last lines of the log and, in a problem
  report, the names of this computer's settings without their values. The
  log can name your devices' addresses. Passwords, keys, community strings
  and the vault's secrets are removed first, and text a device said that a
  message quotes is left out of a crash report.
- **Masking.** IP and MAC addresses and the open project's device names are
  replaced with placeholders that stay the same through the report. The mask
  is on when a report is first shown, and the bundle always masks addresses.
  A report you send can contain device addresses and names unless you mask
  them, and you can turn the mask off.
- **What a report never holds.** A project, a saved login, the vault, the
  database or the output of a device.
- **If you send one.** Ritaj LLC uses a received report only to fix the
  problem and deletes it when that is done.
- **The system's own.** The system keeps diagnostics of its own, which
  Corelens does not control and which this policy does not cover. Windows
  may keep or report a crash through Windows Error Reporting, and the
  WebView2 runtime that draws the window, a part of Microsoft Edge, has its
  own settings for what it sends to Microsoft. A Mac keeps crash logs of its
  own and has its own Analytics settings for what it shares with Apple;
  Corelens does not read or send them.

## Local network permission on a Mac

macOS asks whether Corelens may use your local network. It needs that to
reach the devices you point it at. Refusing it stops discovery and checks of
devices on your local network. Nothing else changes.

## Children

Corelens is a tool for network engineers. It is not directed at children
and collects no information from anyone.

## Changes

If this policy changes, the new version is published here with its date.

## Contact

Questions about this policy: open an issue on the publisher's page for
Corelens Desktop AI,
https://github.com/Ritaj-LLC/corelens-desktop-ai-public/issues.

*Last updated 25 December 2026.*
