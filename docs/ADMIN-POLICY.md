# Corelens Desktop AI: administrator policy

An organisation's IT department can set a policy that every copy of
Corelens Desktop AI on its computers follows. A setting the policy sets
cannot be changed by the person using the copy: Settings shows it as
**Managed by your organisation** and the control is disabled. The policy
is enforced by the application itself at the moment of each action, not
only by the settings screen.

Settings → Support lists every key the policy sets, its value, and the
place it was read from, together with anything that could not be read.

Every key is optional. A key that is absent is left to the person using
the copy.

## Where the policy is read

The policy is read when the application starts and again each time
Settings is opened. Reading it again stops the AI bridge for assistants if
the policy now turns it off. Restart the application to be sure a change
has taken effect everywhere.

Each platform has a computer-wide place and a per-account place. The
computer-wide place is read first. **A value from the per-account place can
only make a key stricter, never looser**: where both set a key, the
stricter of the two holds.

| Platform | Computer | Account |
|---|---|---|
| Windows | `HKEY_LOCAL_MACHINE\SOFTWARE\Policies\Ritaj\Corelens Desktop AI` | `HKEY_CURRENT_USER\SOFTWARE\Policies\Ritaj\Corelens Desktop AI` |
| macOS | `/Library/Managed Preferences/com.ritajit.corelens-desktop-ai.plist` | `/Library/Managed Preferences/<short user name>/com.ritajit.corelens-desktop-ai.plist` |
| Linux | `/etc/corelens-desktop-ai/policy.json` | `~/.config/corelens-desktop-ai/policy.json` (or under `$XDG_CONFIG_HOME`) |

- **Windows**: values are `REG_SZ` (text), `REG_DWORD` (a number) or, for
  `aiProviders`, `REG_MULTI_SZ` (one provider per line). A value of any
  other type, `REG_EXPAND_SZ` and `REG_BINARY` among them, is read as a
  value that cannot be read, so its key is taken at its strictest (see
  below). Deploy them with Group Policy Preferences, Intune or a `.reg`
  file.
- **macOS**: deploy a configuration profile with a managed preferences
  payload for the domain `com.ritajit.corelens-desktop-ai`; macOS writes the
  files above, as XML or binary property lists, and both are read. The
  paths are those Apple documents for managed preferences at the computer
  level and the user level (Apple, *Preference Manifest Files for Managed
  Clients*, "Values for the pfm_targets Key"). The short user name is the
  one the system gives for the account the application runs as, never one
  taken from the environment.
- **Mac App Store edition** (not offered at present): whether the App Store
  sandbox lets the application read `/Library/Managed Preferences` has not
  been verified. Where it refuses, that place counts as a policy that
  cannot be read (every key at its strictest, and the refusal listed in
  Settings → Support). Use the edition the publisher gives out where a
  policy must hold.
- **Linux**: only `/etc/corelens-desktop-ai/policy.json` is authoritative.
  Because a person can write their own file under `~/.config`, that file can
  only tighten what `/etc` sets.

## Keys

| Key | Values | Effect |
|---|---|---|
| `aiMode` | `off`, `local-only`, `allowed` | `off`: no AI at all. The chat, the terminal assistant, every question to a model, the assistants' tools, investigations, live sessions and the AI bridge are refused. `local-only`: Local only is held on, so questions go only to Ollama or a local AI server whose address is this computer. `allowed`: the person decides. |
| `aiProviders` | a list of `anthropic`, `openai`, `ollama`, `snowflake`, `local` | Only these providers may be chosen, listed, tested or sent a question. A list of only `ollama` and `local` (or an empty one) also keeps the AI bridge off: an assistant using the bridge may send what it reads to a model elsewhere. On Windows, one `REG_SZ` with the ids separated by commas, or a `REG_MULTI_SZ` with one id per line. |
| `updateCheck` | `off` | No check for updates and no update installed from within the application; the at-start check cannot be turned on. |
| `telnet` | `off` | No telnet session in the terminal, and no crawl, backup or collection run that logs in over telnet (telnet only, or SSH then telnet, however the run's setting spells it). |
| `changes` | `off` | No change is proposed, saved or applied: configuration changes and saves on devices, Meraki and FMC API changes, and a Diagnose fix plan's proposals. Putting back a change that was already applied stays possible. |
| `requireApprover` | `true` | Every approval of a change names a second approver, typed in the approval dialog, who must be someone other than the account signed in to the computer. See below. |
| `auditSyslog` | `host:port`, `udp://host:port` or `tcp://host:port` | Every project's ledger is forwarded to this syslog server, as RFC 5424 messages over UDP (the default) or TCP. See below. |
| `sharedProjects` | `off` | No shared projects folder: projects are not kept in, listed from or brought in from one, and the folder cannot be chosen. |
| `mcpBridge` | `off` | The AI bridge that lets assistants such as a desktop AI client reach Corelens stays off and cannot be turned on. It is also off while `aiMode` is `off`, and while `aiProviders` allows no provider outside this computer. |

A key also accepts `on` (or `1`, or `true` for a switch) where it takes
`off`, which leaves the setting to the person. On Windows a `REG_DWORD` of
`0` means `off` and `1` means `on` (or `true` for `requireApprover`).

### A second approver

Corelens Desktop AI has no user accounts: the person approving a change is
the person at the computer. With `requireApprover` set, the approval dialog
asks for the name of a second person, and an approval without one, or with
the name of the account signed in to the computer (with or without its
domain), is refused. The name is kept with the decision in the project's
ledger and appears in the change record (JSON and PDF) as the second
approver. Rolling back a Meraki or FMC change asks for a second approver in
the same way. The name is typed, not verified: it records who the engineer
says approved the change. The account it is compared with is the one the
system names for the signed-in user, not one taken from the environment.

### Forwarding the ledger

With `auditSyslog` set, forwarding is turned on for every project, to that
server, and cannot be turned off or changed in a project's settings. Each
project's ledger is sent from its first record, so what a project wrote
before the policy reached it is sent too. The application's own chain,
which names projects and workspaces, is not forwarded. TLS is not available
through the policy; to forward over TLS, set it per project in
Settings → Audit without this key.

Local only does not hold it back: **the ledger of a project kept local only
leaves the computer for the policy's server**. Settings → AI says so beside
Local only while the policy names a server. The ledger holds what was
asked and done, with secrets taken out.

Forwarding never holds up the work it records: a change, a crawl or a
question goes ahead whether or not the server can be reached. Records the
server has not taken wait in the ledger on this computer and are tried
again after a pause that grows to a minute, until it takes them. Over UDP
the server does not acknowledge what it receives, so a record lost on the
network is not sent again; use TCP where every record must arrive.

## When the policy cannot be read

A key whose value cannot be read is taken at its strictest: `aiMode` as
`off`, `aiProviders` as no provider, `requireApprover` as `true`, and each
other switch as `off`. An `auditSyslog` that cannot be read turns changes
off, since the ledger cannot be forwarded. A policy file or registry key
that cannot be read at all (not valid JSON, not a property list, or a key
that cannot be opened) puts every key at its strictest, since which keys it
meant to set cannot be known: AI, changes, telnet, the update check, shared
projects and the AI bridge are off, no AI provider is allowed and a second
approver is required. A key Corelens does
not know is ignored. Each of these is listed in Settings → Support.

## Samples

The values below are examples only.

### Windows (.reg)

```
Windows Registry Editor Version 5.00

[HKEY_LOCAL_MACHINE\SOFTWARE\Policies\Ritaj\Corelens Desktop AI]
"aiMode"="local-only"
"aiProviders"="ollama,local"
"updateCheck"="off"
"telnet"=dword:00000000
"changes"="off"
"requireApprover"=dword:00000001
"auditSyslog"="udp://192.0.2.50:514"
"sharedProjects"="off"
"mcpBridge"="off"
```

### macOS (.mobileconfig)

```xml
<?xml version="1.0" encoding="UTF-8"?>
<plist version="1.0">
<dict>
  <key>PayloadContent</key>
  <array>
    <dict>
      <key>PayloadContent</key>
      <dict>
        <key>com.ritajit.corelens-desktop-ai</key>
        <dict>
          <key>Forced</key>
          <array>
            <dict>
              <key>mcx_preference_settings</key>
              <dict>
                <key>aiMode</key>
                <string>allowed</string>
                <key>aiProviders</key>
                <array>
                  <string>anthropic</string>
                  <string>ollama</string>
                </array>
                <key>telnet</key>
                <string>off</string>
                <key>requireApprover</key>
                <true/>
                <key>auditSyslog</key>
                <string>tcp://syslog.example.com:601</string>
              </dict>
            </dict>
          </array>
        </dict>
      </dict>
      <key>PayloadIdentifier</key>
      <string>com.ritajit.corelens-desktop-ai.policy.preferences</string>
      <key>PayloadType</key>
      <string>com.apple.ManagedClient.preferences</string>
      <key>PayloadUUID</key>
      <string>6F1C2B7E-4A3D-4E8B-9C21-3D5E7A9B1C04</string>
      <key>PayloadVersion</key>
      <integer>1</integer>
    </dict>
  </array>
  <key>PayloadDisplayName</key>
  <string>Corelens Desktop AI policy</string>
  <key>PayloadIdentifier</key>
  <string>com.ritajit.corelens-desktop-ai.policy</string>
  <key>PayloadType</key>
  <string>Configuration</string>
  <key>PayloadUUID</key>
  <string>2B8E5D41-7C6A-4F03-8E1D-9A4C6B2F7E15</string>
  <key>PayloadVersion</key>
  <integer>1</integer>
</dict>
</plist>
```

### Linux (/etc/corelens-desktop-ai/policy.json)

```json
{
  "aiMode": "off",
  "updateCheck": "off",
  "changes": "off",
  "auditSyslog": "udp://192.0.2.50:514",
  "sharedProjects": "off"
}
```
