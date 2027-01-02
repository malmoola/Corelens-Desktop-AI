# The AI chat in Corelens Desktop AI

*Ask AI*, bottom right of the window (or **Ctrl+Shift+A**), opens a chat
about the project open in Corelens. It reads the project and the devices
with the same tools Claude Code and Claude Desktop use through MCP
(`docs/MCP.md`): only this project's devices, read-only commands only,
every result redacted, and a change only ever proposed, for you to approve
in the Corelens window. The chat reads a device and runs a diagnosis
without asking you; only what changes a device waits for your approval
(section 2a). It runs on the provider
you choose: Anthropic, OpenAI (or an OpenAI-compatible server), Ollama, or
Snowflake Cortex.

It is **off until you turn it on**. Until then Corelens makes no request to
any provider at all.

## 1. Choose a provider

*Settings → AI*, from the **Settings** button on the start screen (the
application's settings, the same for every project):

1. **AI chat in Corelens** — choose the provider, then tick *Turn on AI chat
   in Corelens*. Corelens asks first: it names the provider and says what a
   question sends there, and the chat is turned on only when you agree. It
   asks again when you choose another provider while the chat is on, and
   before the first question after a provider's address changed.
2. **AI providers** — set that provider up:
   - **Anthropic.** Copy an API key from the Claude Console, then press
     *Paste key from the clipboard*. Corelens reads the clipboard, keeps the
     key in the system keychain (Windows Credential Manager) and empties the
     clipboard; the key is never shown, logged or exported. *Refresh models*
     lists the models the key can use; the default is `claude-opus-5-5`, and
     any model id can be typed. A key scoped to one workspace needs nothing
     more. A key scoped to the whole organization has to name a workspace on
     every request: copy it from the **ID** column of the Console's
     Workspaces page (it starts `wrkspc_`) into *Workspace ID*, or make a key
     scoped to one workspace instead.
   - **OpenAI.** The same, with a key from the OpenAI dashboard. The default
     API is *Responses*, which OpenAI's current models need for tools. For
     an OpenAI-compatible server (Azure OpenAI, or a local server), set the
     *Base URL* and, where the server has no Responses API, choose *Chat
     Completions*. An Azure host gets its `api-key` header automatically.
   - **Ollama.** No key. The base URL defaults to `http://localhost:11434`.
     *Refresh models* lists the models pulled there and says which cannot
     call tools — the chat needs one that can (for example `qwen3`,
     `llama3.1`, `mistral-small3.1` or `gpt-oss`).
   - **Snowflake Cortex.** Type the account identifier
     (`orgname-accountname`, from Snowsight → your name → Account → View
     account details). Create a programmatic access token in Snowsight
     (your name → Settings → Authentication), copy it and press *Paste key
     from the clipboard*; it is kept in the keychain like a key. The token's
     user needs a default role granted `SNOWFLAKE.CORTEX_USER`. Corelens
     uses Cortex's OpenAI-compatible Chat Completions
     (`https://<account>.snowflakecomputing.com/api/v2/cortex/v1`); tools
     work on Cortex's Claude and OpenAI models, so choose one of those
     (default `claude-sonnet-5-5`). A model your region does not serve may
     still be reached through Snowflake's cross-region inference, which the
     account administrator turns on.

   The model is chosen in one place: *Model*, beside *Provider* under
   **AI chat in Corelens**. It is a list of the models the provider is known
   to offer and, after *Refresh models* on the provider's card under **AI
   providers**, the ones it lists, with *Another model ID…* for one typed by
   hand. The provider's card only says which model is chosen.
3. **Test connection** (under the chat) asks the provider for its models
   and says whether the chosen one is among them.

## 2. Ask

Type a question and press Enter (Shift+Enter for a new line). The answer
streams in; each tool the model calls is shown with its device and command,
and the rows a template parsed from a command's output appear as a table.
*Stop* ends the answer — and withdraws a change it was waiting on.

From the diagram, right-click a device or a link and choose *Ask AI about
this device* / *about this link*; the inspector's *Ask AI* and a finding's
*Ask AI about this* do the same. The question then starts with what it is
about.

The assistant works a job through in one answer: it reads, runs the
diagnosis itself and checks each device without stopping to ask you to
say "continue". If a reply stops short (it is cut at the provider's
length limit, it says what it will do next without doing it, or it leaves
out a check that failed), Corelens asks it once more to carry on, a few
times at most in one answer, and the chat says so. It still stops for a
value only you can give, and every change to a device still waits for
your approval.

An answer to a diagnosis or a check over devices has one shape: a short
**Summary**, then one section per device or issue with what was
**Checked**, what was **Found** with its evidence, and what to **Do**,
and last, once, **Could not check**: each thing it could not read, what
was missing and what to try next.

The export button in the chat's header saves the whole conversation as a
Markdown file, and the one beside an answer saves that answer, through the
save dialog. Both are read from what Corelens keeps, with passwords, keys
and community strings removed as in every export.

The panel floats and can be resized, or docked down the right (the pin).
The conversation belongs to the project and is still there when the project
is opened again; *Settings → AI → Retention and logging* keeps it 90 days
unless you choose 30 or 365, and clears it.

## 2a. What the chat does without asking, and what waits for you

**Without asking.** The chat reads the project and what was collected,
runs a read-only command on a device (`run_show_command`) and a diagnosis
(`run_diagnostic`), with the logins you saved. Nothing is approved first
and no dialog opens. What counts as read-only is decided by Corelens, not
by the model: a `show` command on the device's own list of reads (and, on
FortiOS, the listed `get` and `diagnose` reads), and a ping or a traceroute
from the device in a bounded form: one address or name, at most 5 probes,
a timeout of at most 5 seconds, a packet of at most 9216 bytes, and
optionally a VRF and a source, in the platform's own keywords. A flood, a
sweep, a range, a broadcast or multicast address, a record-route or
source-route option and the extended ping that asks its questions one by
one are refused. A ping is given 40 seconds and a traceroute 60; one cut
off there returns what the device had printed. Everything else is refused
before anything is sent, among it a second command after a semicolon or a
new line, a pipe that saves or redirects (`redirect`, `tee`, `append`, `>`),
a `do` prefix, `terminal` settings, and configuration mode in any vendor's
form. A paging setting such as `terminal length 0` is answered without
being sent: Corelens turns paging off itself in every session.

**When a device does not take a command.** The commands Corelens carries
(its catalogs, the diagnosis's playbooks) are where the model starts, not a
limit on what it reads. A command the device answers with a refusal
(`% Invalid input detected at '^' marker.`, `Unknown command`, `Invalid
syntax`, `syntax error`, `command parse error`, an incomplete or ambiguous
command, a shell's `not found`) comes back to the model as a failed call,
not as output: the device's own lines (at most 8 lines and 600
characters), the word its `^` marker stands under, the platform and
release Corelens read from the device, and what to do next. A login that
may not run the command is said as that, and the model is not sent looking
for other forms. The wordings are recognised in one place for every path
that reads a device; an answer longer than 12 lines is never taken for a
refusal, and a filter on the command (`| include ...`) no longer hides
one.

The model then works out the form the device takes and runs it. It can ask
the device's own help: a read command cut short and ending in `?`
(`show ip ?`) returns what may follow, and `?` alone the device's list of
commands. The help key leaves the words before it typed and the end of the
line runs them, so the device adds that the command is incomplete; the
result says so. A line whose first word does not read is refused with the
`?` as without it. OpenWrt's shell has no such help and keeps its fixed
list. An assistant over the AI bridge keeps its lists; `?` alone is the
chat's only.

It ends: a line a device refused is not sent to that device again in the
same answer; after 4 refusals in a row on one device the model is told to
stop trying forms and report what it tried and what the device answered to
each; after 8 nothing more is sent to that device in that answer. A command
the device takes starts the count again.

The help forms come from each vendor's command reference and have been run
against Corelens's simulated devices only, not yet against hardware.

**Only with your approval.** Anything that changes a device or a
controller. The model can only propose it: the approval dialog shows the
exact lines for each device, and not one of them is sent until you approve
them there. Saving the configuration is a proposal of its own.

**Also only with your approval.** A command that acts on a device without
being configuration, such as `reload`, `clear`, `debug` or `delete`
(`propose_device_command`). The dialog shows the exact commands, one that
can restart, erase or interrupt needs the device's name typed, and nothing
is rolled back afterwards: a command cannot be taken back. What the device
printed goes back to the chat with its secrets removed. A shell, a session
to another device and configuration are refused there.

**Investigations are a record, not a permission.** For work worth keeping
together (an incident, a complaint), the model may open an investigation
with `propose_investigation`: the complaint, the devices and a count of
commands. In the chat it opens at once and nobody is asked. Commands and
diagnoses that name it are counted under it, an incident report can be
written from it, and it ends when it is closed (`close_investigation`, or
*Close* in the list) or after 30 minutes unused. A read that names no
investigation, or one that has ended, runs all the same.

A project's *Settings → AI in this project* lists its investigations under
**Investigations**: their state, the commands counted, and the chat's
tokens and their cost per investigation where the provider's price is
known. One the chat opened reads "open (Ask AI's own record; no approval
was needed)". The **Live session** there is for assistants connected
through the AI bridge (`docs/MCP.md`), which still reach a device only
inside an investigation you approved; the chat needs none of it.

Unchanged by all of this: your organisation's policy, view only without a
licence, your agreement before anything goes to a provider, the removal of
secrets from what is sent, and the record of every call.

## 2b. Your own documents, on this computer

The chat on **any** provider can search your own documents first: designs
(HLD, LLD), IP plans, MOPs, runbooks, standards and vendor guides, in Word,
Excel, PowerPoint, PDF, Markdown, text, HTML,
CSV, JSON or YAML. Corelens reads them on this
computer. Nothing is uploaded or copied, and nothing is trained. What the
model asks for is sent to the provider, through the same redaction as every
other tool result: the sections a search finds, a document it reads, whole
or in part, and the documents' names when it lists them. While Ollama's
address is this computer, which it is unless you change it, none of it
leaves the computer. Corelens never writes to these folders.

There are two folders:

- **This project's documents folder**, under the project's own *Settings →
  AI in this project → Documents*. The project's own design, runbooks and
  plans. It is searched first, and each project has its own.
- **Library folder, for every project**, under *Settings → AI → Documents*
  on the start screen. Templates, standards, vendor
  guides and earlier plans that any project can use.

Sub-folders are read too. A document is read once and again only when it
changes, so adding or editing a file counts at the next question. The list
under the folders shows what was found: which documents are runbooks, a
PDF that is a copy of the Word file beside it (only the Word file is read),
and any file that could not be read and why (a scanned PDF has no text).

The chat is told to search them before it plans, writes or reviews a
change, runs a runbook, or troubleshoots. When troubleshooting, the design
and the IP plan say how the network is meant to be. The chat compares that
with what the devices say, and names each difference with the document
and section it comes from. A value in a document can be out of date, so it
is confirmed on the device first. Claude Code and Claude Desktop get the
same tools through MCP.

### Runbooks: "start Part A"

A document is a runbook when it has Part headings ("Part A – …",
"Phase 2", "Window 1") with steps under them. A step is either a numbered
line ("A3.", "3.", "Step 3.") or a device line followed by its commands
("CORE-1 and CORE-2:" then the block). Commands are recognised by the
fixed-width font they are set in (Consolas, Courier and the like, or a
Code style), or by a code block in Markdown. Parts under a "Window 1" or
"Phase 2" heading are named with it, for example *Window 2 · Part A*.
"Expect:" lines and tables under a step are kept with it, and "Rollback"
lines with the Part.

The chat panel's **Runbooks** button (the page icon) lists each runbook's
Parts and how far each has got. **Start** and **Continue** ask the chat to
run that Part. You can also type it: *start Window 1 Part A*, *continue
Part B*, *do the prechecks*. The chat then works one step at a time, in
order:

- **check** steps (read-only commands): it runs them on the device the
  step names, with no approval (section 2a), and compares the output with
  the step's Expect lines.
- **config** steps: it proposes the block exactly as written, as a change
  for you to approve, with the step quoted. "X, then Y" is proposed as a
  batch in that order. It never changes, adds to or fills in a value. A
  placeholder or a value still to be filled in stops it, and it asks.
- **exec** steps (clear and the like): it asks you to run them in the
  terminal and tell it the result. A ping or a traceroute step it runs
  itself, in the bounded form of section 2a. A save is its own save
  proposal.
- **manual** steps (FMC or another controller, cabling, hands onsite): it
  says what the step says and waits for you to say it is done.

After each step it records the outcome in this project: done, skipped,
failed, with a note. A failed check, verification or change stops the
Part. The chat says what differs and gives the Part's rollback, then
waits. **Start over** clears a Part's record. A device the runbook names
that is not in the project is said to be missing, and the chat asks which
device it is.

A Part with many steps can need more tool calls than one answer may make
(150). The chat then stops at the end
of a step and says where it is, and **Continue** carries on from the next
step not done. A runbook written with Parts and numbered steps, commands
in a fixed-width font, and one device line above each block of commands is
read best.

## 3. Changes

When the model wants to change a device it calls `propose_config_change`,
and the approval dialog opens over the window — exactly as for a change
Claude Code proposes. The chat shows the proposal waiting, with *Open
approval*. Approve, deny, or let it time out (10 minutes, then denied). The
dialog follows the change through its push, verification and any rollback,
and the project's *Settings → AI in this project → Configuration changes*
keeps the record, exported as
Markdown or CSV. Saving the configuration is always a separate proposal.

When a device refuses a line of an approved change, the push stops there
and what was typed before it is taken out again, as the dialog says. The
model is told which line, the device's own words and the state the device
is in, and that it may propose the change again with that line corrected
or left out. That is a new proposal with its own approval dialog showing
every line: nothing is sent again or altered without it. A line a device
refused in an answer is not proposed again unchanged in that answer, and
after three failed changes in one answer no more are proposed.

### A whole job, approved once

Ask for a job your document describes ("set up admin sign-in from
admin-sign-in.md") and the chat proposes it as one plan. The card shows
every step in order: the device, the exact lines, what is checked and what
the check has to show, how it is taken back, and where in your document it
comes from. The plan is written from your document. Corelens holds no
procedure of its own.

- You type the secrets on the card, each once, and the name of any device a
  line could cut off. A secret goes only into the lines that name it. It is
  not kept in the record and the AI never sees it.
- Approved, the steps run in order without asking again. The state is read
  before each change and each step is checked. The first step that fails
  stops the plan.
- To put a failed step right, the AI may send a step of the plan again
  without asking, line for line. A repair with any other line comes back to
  the card and waits for you: one click.
- A plan never deletes: it disables. It does not touch the local admin or
  Administrator account or the way a device is managed, and it runs nothing
  that opens a window on a server.
- **Take it all back** undoes the steps, last one first: a Windows step by
  the undo on the card, a network change by its own rollback.
- **Save the report** writes each step with pass or fail and what it
  answered.

A plan can hand a certificate over: it makes the key and the signing request
on a Palo Alto firewall, has your Windows authority sign it, and puts the
signed certificate back into the firewall. The private key never leaves the
firewall.

### Long jobs

A long job is done in parts of at most seven steps. After a part, a plan
waits for your review if **Pause after each part for my review** is ticked
on its card. Untick it to run to the end.

Where the job stands is written down after every step: what is done, what is
next, what must hold and what was decided. It is shown above the
conversation and goes with every question, and a new part starts from it
rather than from the old messages. **Close the job** drops it.

### Windows servers

Ask AI reads a Windows server over SSH and changes it only through a plan.
It uses the login saved on the device where **This is a Windows server's
login** is ticked for it, or one saved for **Windows server** under
Settings > Saved logins; a device's SSH login is never sent to it as a
Windows login, however its username is written. With several, it asks you
which. A login a server refused is not sent to it again until you save it
anew or Corelens is started again: which logins were refused is remembered
only while the application is open. A discovery and a backup never offer a
Windows login to a network device.

**How it connects.** Corelens signs in through the server's own OpenSSH
service, on the device's SSH port: 22 unless you set another on the device.
The server's host key is checked before the login is sent. The first time,
no login goes out: the key waits under SSH host keys in the project's Settings
until you approve it, which the assistant cannot do for you. A server that
later shows another key is sent nothing. WinRM is used in place of SSH only for
a server you chose it for in its inspector (user guide, **Windows servers:
WinRM**); its certificate is checked, or approved by you, before the login is
sent. The assistant cannot choose the way, and no other is tried. Where SSH is not switched on, nothing is sent and the answer
says so.

**Switching SSH on, and off again.** The user guide's section **Windows
servers: switching SSH on** (Help > How to use Corelens) gives the server's
administrator the commands for both, what is left behind, and what to check.
Corelens runs none of them. When a plan on a Windows server has ended, its
card reminds you to switch SSH off again if it was switched on for that work
alone.

**On a plan's card.** Every step for a Windows server says that it goes to
that server over SSH, or over WinRM where you chose it, beside the exact
lines, before you approve. The record
of the step says the same.

**How a command reaches PowerShell.** Corelens opens no terminal on the
server. It starts `powershell.exe -NoProfile -NonInteractive -Command -`,
and that command line is the same for every command. The command itself is
sent as plain text to PowerShell's standard input, so it is never part of a
command line. What it writes and its error text come back apart, with its
own exit code. A secret you typed for it is not part of that text and is on
no command line: it is handed to the server inside the SSH session before
the command, a line before the command reads it into a SecureString, and it
is removed from the PowerShell that runs the command before the command's
first line, so the command and what it starts do not find it. The
PowerShell that started that one keeps it in its own environment until the
command has ended, where an administrator of the server could read it for
that long. If a secret did not arrive,
nothing of the command is run and the answer says so. A secret is one line:
one with a line break in it is refused. Corelens asks the server once per
sign-in which shell answers SSH there: it knows PowerShell and `cmd.exe`,
and starts PowerShell through either so that the command is read as UTF-8.
Behind any other shell only a command in plain ASCII with no secret is sent;
a step with a secret, or a command with other letters, is refused. Both
forms were checked against a real server.

**A command that does not end.** A command that runs past its time limit, or
writes more than Corelens keeps, is ended on the server by its process
number. The answer says that it was ended, or that it may still be running
where it could not be. The same happens when the connection is lost while a
command runs: Corelens signs in again and ends it, and the answer says so.
A read you stop with Stop, or that is running when you close Corelens, is
ended on the server too.

**Execution policy.** Corelens starts PowerShell on the server under the
server's own execution policy and does not override it. If a command fails
because that policy stopped a module from loading, the answer says so; on the
server, `Get-ExecutionPolicy -List` shows which policy applies and where it is
set.

**In the terminal.** A device drawn as a server has **Connect** > **SSH to
this Windows server**: an ordinary SSH session, signed in to with the same
Windows login, once. No login of a network device is offered to the server.

## 4. What it costs and what is sent

- Each answer can call at most 150 tools, enough for a full diagnosis of
  many devices; past that it is told to answer with what it has and list
  what it did not check, and the chat says it stopped there. The limit is fixed:
  no setting in Corelens changes it.
- A tool's output longer than 12 000 characters (also fixed) is cut, the beginning and
  the end kept and the cut said, before it is sent.
- The header shows the tokens of the last answer and of the whole
  conversation, as the provider counted them.
- Everything sent passes the redaction first: passwords, secrets, SNMP
  communities, keys and hashes removed, every vault secret removed wherever
  it appears. That includes what the model itself wrote into a tool call,
  which goes back with the conversation at every question. *AI providers → Show last request* shows the last call made
  to that provider, whether a question, **Refresh models** or **Test
  connection**. It lists the method and address, the headers with the key
  shown as `<redacted>`, the body as sent, the status and what came back.

## 5. When it does not answer

The error says what is wrong, in words:

| It says | What to do |
| --- | --- |
| The API key was refused | Paste a working key. |
| No credit or quota left | Top up the provider account. |
| That model is not available | Choose one *Refresh models* lists. |
| Ollama is not answering at … | Start Ollama (the app, or `ollama serve`). |
| … cannot call tools | Pull and choose a model that can. |
| Rate limited … try again in N seconds | Wait that long (Corelens retries twice by itself first). |
| AI chat in Corelens is off | Turn it on in *Settings → AI*. |

## 6. Diagnose

Ask "check this network, what's going on", "run a full diag", or about a
site, a device or a path, and the model runs `run_diagnostic`, Corelens's
own read-only sweep, at once, with no approval (section 2a), before it
says anything. It then explains from the
report, citing its evidence, may run a few more show commands to confirm
what the report leaves open, and says when there is not enough data. Where
a device refused a command of the playbook, *What could not be checked*
names the command and the line the device answered with; the check counts
as not made, and the model is told to make the same read itself in the form
that device takes. The
fix plan arrives as proposals in the approval dialog, one per step, as it
does from the Diagnose button (`docs/DIAGNOSE.md`); the chat points to them
rather than proposing them again. *Ask AI to explain* on a report opens the
chat with a question about it, for you to send.
