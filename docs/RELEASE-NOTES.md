# Release notes

Newest first.

## 2.36.3 — 2027-01-02

**Added**
- **A Windows server can be reached over WinRM**, where you choose it for
  that server in its inspector, under **Connect over**. SSH stays the
  default. Over HTTPS the server's certificate is checked; one this computer
  does not trust is shown with its fingerprint, and no login is sent until
  you approve it. HTTP asks first and is for a network you trust.
- **Is there a newer release for a firewall?** Inventory's **Check for newer
  releases** asks each FortiGate and Palo Alto firewall which releases it is
  offered and shows the newest one in the train it runs. Ask AI answers the
  same for one firewall, and a diagnosis mentions what was found in the last
  30 days. Nothing is installed.

**Changed**
- **A new SSH login goes only to devices it is chosen for.** Untick **Only
  where chosen** beside it to have it tried in turn on other devices. Logins
  you saved before stay as they were; a notice offers to change them all. A
  discovery or a backup says how many logins it tries.
- **SSH to a device with no login of its own tries the saved logins in
  turn**, the one it accepted last time first. Those marked **Only where
  chosen** are sent only after you say yes to them for that device. A device
  met for the first time is offered one; connect again for the rest.
- **Ask AI and Diagnose network send no login to a device met for the first
  time.** Its SSH host key waits for your approval first.
- **An attachment on another computer asks before it is opened**, naming that
  computer.
- More values are masked in what an assistant reads, in the activity record
  and in exports, and more proposed changes are rated by what they reach.
- **With the vault locked, an assistant is not given stored configurations,
  command output or documents**: a saved password in them could not be masked.
- **User names from ISE, and Meraki client names, are always masked for the
  AI**, a local model included. It finds a Meraki client by its whole name,
  MAC or IP address, no longer by a part of the name.
- **A device reached through another one is held to its SSH host key in a
  collection too**, as in a crawl. If the key is not the one remembered, the
  login is not sent to it another way; clear the old key if the device was
  replaced.
- **Ask AI reads less from Windows servers on its own**: reads that name a
  path in a roundabout way, another computer or another domain are proposed
  to you instead.
- **A project's ledger export** leaves out the content of the application's
  records about other workspaces. Their hashes stay, so the file verifies.

**Fixed**
- **Changes through a cloud-delivered FMC** went to an address Cisco does not
  serve. They now use the one in Cisco's published API. Not yet tried on a
  live tenant.
- **The terminal keeps its place** when you leave it and come back: at the
  newest line, or at the line you had scrolled up to.

## 2.36.1 — 2026-12-31

Windows servers are reached over SSH. For Windows and macOS.

**Changed**
- **A Windows server is worked on over SSH, through its own OpenSSH
  Server.** Ask AI's read-only commands, an approved plan's steps and the
  terminal all sign in over SSH with the Windows login saved for that
  server, and run in the server's PowerShell as before. The server's host
  key is remembered and checked before the login is sent, as a switch's is.
  A secret a plan step needs is handed to PowerShell apart from the script
  and the command line, and is gone from the environment before the
  script's first line.
- **The server needs OpenSSH Server switched on.** *How to use Corelens*
  has a new section, **Windows servers: switching SSH on**, with each
  command to switch it on, how to test it, and each command to take it
  back to the default.
- **A Windows server opens in the terminal as an ordinary SSH session**: a
  full terminal, with the arrow keys, Tab completion and programs that draw
  on the screen. The entry in a server's **Connect** menu and the button in
  its inspector stay.
- **A command that runs past its time is ended on the server**, and
  Corelens confirms nothing of it is left running.
- **A discovery sends no login to a server unless Servers is ticked under
  Log in to.** A Windows computer was already left alone; a server whose
  SSH greeting names a server system (Ubuntu, Raspbian) now is too, even
  when it was found as Unclassified. It is still drawn, with the reason. A
  server that does not name its system cannot be told from a network device
  before a login: untick **Unclassified** to leave those alone as well.
- **The SSH and Console tabs are reorganised.** With no session open, one
  block says so above the Connect form, whose fields stand on an even grid.
  With sessions open, the toolbar is two rows, what you do and how it
  looks, and the footer names the session and its address. The Console tab
  follows the same layout.

**Removed**
- **Working on Windows servers over WinRM**, with its HTTPS and HTTP
  settings and the PowerShell tab 2.36.0 added. A project's setting that
  allowed HTTP for a server is no longer read. 2.36.0 was released for
  macOS only; a Windows copy updates from 2.34.2 to this version.

**Known**
- Corelens was run against a real server both ways: with SSH landing in
  Windows PowerShell, which the new section sets up, and in the old
  command prompt, the default where that step was skipped. Behind any
  other shell only a plain read without a secret is sent.
- A plan approved in an earlier version for a Windows server is not run:
  propose and approve it again.
- A plan step that would change the server's SSH service is refused, so a
  plan cannot cut off the way it arrives.

## 2.36.0 — 2026-12-30

A Windows server can be typed into from the terminal.

**Added**
- **A PowerShell session on a Windows server, in the terminal.** Right-click
  a device drawn as a server and choose **Connect** > **PowerShell on this
  Windows server**, or press **Open a PowerShell session** in the device's
  inspector under **Windows server: how Corelens connects**. A tab opens
  beside the SSH sessions. It signs in as Ask AI does: with the Windows
  login saved for that server and no other, once, over HTTPS with the
  certificate checked, or over HTTP only where you allowed that for this
  server, which the session says on its screen.
- **How it is typed into.** A line is sent when you press Enter. Backspace,
  Ctrl+U and the up and down arrows work on the line, Ctrl+C stops what is
  running, a statement over several lines is run by an empty line, and
  `exit` ends the session. An ended session opens again from its own tab.

**Changed**
- **The terminal's sessions are ended before Corelens closes.** A session
  left open when the application was closed is now ended on its device or
  server, not dropped.

**Known**
- The PowerShell session is the server's remote shell, not a full console:
  an answer follows within about a second of Enter, a program that draws on
  the whole screen does not work, the left and right arrows do nothing, and
  what you type in answer to a question is shown as you type it.
- Corelens checks and approves nothing typed in a terminal session, here as
  over SSH.
- It has been checked against one real server over HTTP. Over HTTPS it has
  been checked as far as refusing a certificate this computer does not
  trust.

## 2.35.0 — 2026-12-30

Ask AI works on Windows servers, beside your network devices.

**Added**
- **Working on Windows servers.** Ask AI reads a Windows server (a domain
  controller, a certificate authority, NPS) over remote PowerShell (WinRM)
  without asking, and changes it only as a step of a plan whose card shows
  every line. Nothing is deleted and no administrator account is touched.
  Save the login under Settings > Saved logins as **Windows server**, or on
  the device with **This is a Windows server's login** ticked. A device's
  SSH login is never sent to it as a Windows login.
- **HTTPS first.** A server is reached on port 5986 and its certificate is
  checked before anything is sent: issued for the device's name, by an
  authority this computer trusts, and in date. If that fails, Corelens says
  why and stops. It never switches to HTTP by itself.
- **Unencrypted HTTP, one server at a time.** For a server with no HTTPS
  listener on a network you trust, tick **Allow unencrypted HTTP for this
  server** in the device's inspector. The warning is shown beside the
  switch, on the plan's card and under every answer read that way.
- **Open it for the work, close it after.** The device's inspector shows two
  blocks of commands for the server's administrator, written for that server
  and this computer: one turns HTTPS access on for this computer's address
  alone, the other turns it off again. Corelens runs neither. A plan on a
  Windows server reminds you to turn the access off when it has ended.
- **A newer version that is not out for your platform yet** is said so by
  Check for updates, in place of an error.

**Changed**
- **Ask AI does not stop at a command a device refuses.** When a device
  answers that a command is invalid, incomplete or ambiguous, the read is
  shown as failed with the device's own words and its platform and version.
  Ask AI works out the form that device takes and runs it, and tells you
  which forms it tried when none is taken. Within one answer it never sends
  a device a line that device already refused, and stops after a few forms.
- **Ask AI can ask a device for its own help**: a read command ending in
  `?`, or `?` alone for the list of commands. A line that changes a device
  is refused with the `?` as without it.
- **Diagnose names what a device answered** when it refused a command of a
  check, under What could not be checked, and Ask AI then makes that read
  in the form the device takes.
- **After a device refuses a line of an approved change**, Ask AI is told
  it may propose a corrected change. It comes back to you as a new
  approval; nothing is sent again without one.

**Fixed**
- A command with a filter (`| include`) that the device refused came back
  as empty output instead of the device's refusal.

**Known**
- Working on Windows servers has been checked against one real server
  (Windows PowerShell 5.1, over HTTPS): the login, how PowerShell reads a
  command from its standard input, and how a secret is given. The commands
  that open and close a server have not met a real server yet.
- A read on a Windows server that gives a filter in braces
  (`-Filter { Name -like 'x*' }`) is refused; the same filter in quotes
  (`-Filter 'Name -like "x*"'`) is read.
- A secret typed for a step on a Windows server is not part of the text
  PowerShell runs and is on no command line. It is given to the server as
  an environment variable of the remote shell, inside the encrypted
  session; a line before your command reads it into a SecureString and
  removes the variable from PowerShell before your command's first line,
  and the remote shell that carried it is deleted when the command ends.
  If a secret did not arrive, nothing of the command is run. A secret is
  one line: one with a line break in it is refused.
- If the Windows installer of a version is not available, the release is
  published for macOS alone, and a copy on Windows stays on the version it
  has.

## 2.34.2 — 2026-12-29

Ask AI carries out a whole job on your firewalls from your own document,
approved once. Versions 2.34.0 and 2.34.1 were not released. This version
carries their work, except working on Windows servers, which is not part of
this version.

**Added**
- **One approval for a whole job.** Ask AI turns your document into a plan
  over several network devices. The card shows every line and check and
  where in your document it comes from. Approved, it runs without asking
  again and stops at the first step that fails. A repair with any new line
  comes back for your approval.
- **Take it all back.** One button undoes a plan, last step first, by
  rolling each change back on its device. Commands that cannot be undone
  are marked.
- **Long jobs keep their thread.** Where a job stands is written down after
  every step and shown above the chat. Work runs in parts of at most seven
  steps, with a pause for your review if you want one.
- **The context size of a local model** has a slider, up to what the model
  holds. LM Studio (0.4.0 or later) can load the model with that size from
  Corelens.
- **Wait for a slow device** is one setting, 15 to 180 seconds and 30 unless
  you change it, in the start screen's Settings
  under Terminal and in Discover under Advanced.
  Discovery, backups, the terminal and Ask AI all follow it.
- **Documents in more formats**: HTML, CSV, JSON and YAML, and files built
  from tasks or manuals as well as numbered runbooks.

**Changed**
- **Updates are public, signed files.** An update is downloaded from the
  product's public page on GitHub, and installed only when its signature
  matches the key built into Corelens, as before. No pass is built into the
  application any more. Check for updates works as it did.
- **"Go back to the previous version" is removed** from Settings > Updates.
  To return to an older version, install its installer.
- **Discovery stays inside the subnets you list.** With none listed and
  Discover everything not ticked, only the addresses you start from are
  logged in to.
- **Discovery sends no login to a Windows computer**, whatever is ticked.
- **A saved login written as DOMAIN\name or name@domain is no longer tried on
  every device in turn.** Choose it as the run's login, or save it on the
  device.
- **A local model is told about the everyday tools first** and adds the
  others when it needs them, which leaves it more room.
- Ollama is asked for 64K of context unless you set another size.

**Fixed**
- **Changes and their rollback work on a real Palo Alto firewall.** They had
  only been tried on a simulated one. Paging is turned off, so the whole
  configuration is read; the tree the firewall prints and the lines its
  comparison prints are read in one form; a rollback commits the way the
  firewall allows after a saved file is loaded; and a file another
  administrator loaded is never lost or committed. Met on a PA-220 with
  PAN-OS 10.2.
- **A device that is slow to sign in is waited for.** Corelens gave up when a
  device had not finished opening its SSH session within 8 to 10 seconds. It
  now waits 30 seconds for the first answer. An address where nothing takes
  the connection is still given up on after 8 to 10.
- **A device that takes the login and shows no prompt** is said to, with its
  own last words, instead of blaming the VPN.
- **An answer that says a change was proposed when none was** is caught, and
  the model is asked to propose it. Small local models did this at times.
- **A plan waits for a firewall that is away after its own commit**, for 2
  minutes, and longer where you choose a longer wait. A Palo Alto commit is
  waited for at least half an hour.

**Security**
- A release build is searched for tokens, passwords and private keys, and
  fails if it holds one.

**Known**
- This version does not work on Windows servers. A plan whose document has
  steps for one is refused whole, and Ask AI names those steps for you to do
  by hand.
- A plan can make a certificate request on a Palo Alto firewall and show
  it, but it cannot have the request signed, and a certificate signed by
  hand cannot be given to a plan. Sign it at your authority and import it on
  the firewall yourself.
- Behind a jump server, a Windows computer is recognised only by its SSH
  server.
- A plan that stopped cannot be repaired once Corelens was closed, since what
  was typed on its card is never kept. Ask for a new plan of what is left.
- Signing in to a firewall or its VPN with an Active Directory account was set
  up in the lab and not tried with a person's account.
- Loading a model in LM Studio with a chosen context size was not tried
  against LM Studio itself.
- PAN-OS 10.2 has no command that moves a GlobalProtect client
  authentication entry; do that in its web page.
- Version 2.33.1 and older can still update from inside the application.
  Their own "Go back" button stops working once the old download pass is
  withdrawn.

## 2.33.1 — 2026-12-28

Diagnose network reads a Palo Alto firewall's routes correctly.

**Fixed**
- **A discard route on a Palo Alto firewall is reported.** Diagnose network
  now says when the firewall's route to the destination throws the traffic
  away.
- **A directly connected network on a Palo Alto firewall is read as a
  route.** Diagnose network took it for no route at all.

**Known**
- The route answers were read from a firewall running PAN-OS 10.2. Other
  versions were not tried.

## 2.33.0 — 2026-12-27

Ask AI can clear, debug and reload, once you approve the exact command.

**Added**
- **A command that acts on a device waits for your approval.** Ask AI can
  propose commands that act without configuring anything, such as `clear`,
  `debug`, `reload` or killing a process. The approval dialog shows the
  device and the exact commands, and nothing is sent until you approve. One
  that can restart, erase or interrupt the device also needs its name typed.
  Assistants connected through MCP can propose them too, with the same
  approval.
- **Debugging is turned off again.** When Corelens turned it on and the
  session drops, it signs in again to turn it off, or says that debugging
  may still be on.

**Fixed**
- **VPN keys in a FortiGate's IKE debug output are removed** before the
  output is kept or sent to an AI provider.

**Known**
- A command cannot be taken back once it is sent. Corelens answers yes where
  the device asks to confirm an approved command, and no where it asks to
  save the configuration first.
- Configuration, shells and sessions to another device are refused as
  commands. Configuration keeps its own approval.
- These commands were tested against simulated devices.

## 2.32.2 — 2026-12-27

Ask AI runs the diagnostic commands it was refused, and two faults on the
diagram are put right.

**Fixed**
- **Find a device can always be closed.** The box has a close button, and it
  also closes on Esc wherever the keyboard is and on a click outside it.
  Before, Esc worked only while the cursor was in the box.
- **Fit page to content fits the page and shows it.** The page becomes the
  size of the devices on it plus a margin, also when a paper size was set,
  and the view then goes to it. Devices hidden on the page no longer count.
- **Ask AI is no longer refused diagnostic commands.** It was held to twelve
  FortiGate diagnose commands and, on most other platforms, to show and ping.
  It now runs the diagnose commands that only read (`diagnose sys top`,
  `diagnose sys top-mem`, the crash log), short packet captures of headers,
  route and policy tests on PAN-OS, `packet-tracer` on an ASA, and `dir` on
  Cisco and Arista. A configuration change still waits for your approval.
- **VPN session keys in a FortiGate's IKE gateway list are removed** before
  the output is kept or sent to an AI provider.

**Known**
- Ask AI does not send commands that act on a device without configuring it,
  such as clear, debug and reload. It says what to type.
- The new diagnostic commands were tested against simulated devices.

## 2.32.1 — 2026-12-26

Logical links you can hide, a selected link you can see, and a handful of
faults put right.

**Added**
- **Hide a page's logical links.** Layer-3 hops, tunnels and other logical
  links can be hidden and shown again, page by page, as management links
  can: right-click the diagram or a logical link, or use the tick under
  Ports and links in the strip above the diagram (the Ports menu, renamed).
  Nothing is deleted; the legend, a print and an export follow what the
  page shows.
- **EMF and WMF stencils are remembered between starts**, as Visio stencils
  already were. A start converts only the files that are new or changed.

**Fixed**
- **A selected link shows that it is selected.** It is marked with a band in
  the selection colour, the same for one link and for many. Before, a link
  glowed in its own colour, so a grey link on the dark ground showed nothing.
- **A large page that was imported and not yet arranged pans smoothly.** Links
  that run the length of the page are drawn only where they pass the window,
  and only with the line jumps near it. A print and an export draw them whole.
- **Device names stay as readable as port labels when a page is zoomed out to
  fit.** A long name with no room is shortened in the middle; the full name is
  shown on hover and in the inspector.
- **Arrange by layer stands a rack's spine above its leaves** even when a
  leaf's management port is plugged into a router, and a device that nothing
  is linked to stands below its network instead of in the top row.
- **A /30 or /31 with both ends in use is no longer red or counted as nearly
  full** in the address register. It is shown as a point-to-point link in
  use, in a neutral colour.
- **Ask AI's investigations end by themselves after 30 minutes unused**, as
  the assistant already said they would. If the assistant then names one that
  has ended, it is told so and passes that on.

**Known**
- Diagnose finds a null or blackhole route on a FortiGate and an Aruba AOS-CX
  switch during a live path check (now covered by tests); on a PAN-OS
  firewall it does not yet.

## 2.32.0 — 2026-12-25

One collection engine, a way back to the previous version, a diagram that
stays quick at any zoom, and one place for things that had two.

**Added**
- **Go back to the previous version** (Settings, Updates). Corelens asks the
  update address for the release before this one, downloads its signed
  installer and starts again as that version, only after you confirm. Before
  a new version first opens your data, one copy of it is kept as it was. When
  you go back you keep your data as it is now, or put that copy back; your
  current data is then set aside whole, never deleted for you. Both are
  listed under Updates with date and size.
- **Compare a backup with the device now.** Each capture under Backups taken
  can be compared with what the device says at this moment. Corelens logs in
  as a backup does and sends only commands that read. Any capture can also be
  compared with the previous one or the newest in one press, and Before and
  after offers the run before.
- **A device keeps its own SSH and Telnet port**, set in its inspector under
  Log in with, or written by the discovery that found it. The terminal,
  backups, Diagnose, traces, the assistants and changes all go there. Two
  devices behind one address, each on its own port, are kept apart, with
  their own login, name and record. A change goes only to the port the device
  was read on.
- **Most devices** on the Discover form: a limit from 100 to 5,000 devices a
  run, 500 unless you change it. Devices left waiting can be added to the
  seeds.
- Discover and the ping sweep remember their forms with the project, without
  any password or user name.
- A traceroute from a device is a job with Cancel, and a trace from this
  computer has a Stop that keeps the hops found by then.
- The terminal's Connect form offers the project's addresses. Kept Diagnose
  patterns are listed, each with Delete.

**Changed: the diagram**
- A Visio or draw.io file exported from Corelens comes back with each device's
  type and each link's ports, once, at its two ends. A text on a page is
  exported whole.
- Zoomed out, device names grow with the port labels where there is room. A
  filter gives one count of devices everywhere. The colour key can be read on
  a white background.
- **A port label is read with its own link.** It keeps off every other link's
  line and stays by its own device. Where one end has no room neither is
  shown: point at the link, or select it, to see both. The Ports menu says how
  many links show none.
- **One import is one Undo**, however much it brings. Redo shows the page it
  changes. Undo says what it changed when that is on another screen.
- **A link you draw follows its devices** when they are moved or arranged. An
  end you let go on a point of a ring stays there; Let every link follow its
  devices lets all of them go at once.
- Double-clicking empty canvas writes text and no longer zooms. The boxes on a
  change note tick with a click.
- Coloured by what they are, every kind of device has a colour of its own, and
  the white background is kept with the project.
- The as-built device list can be imported again, with every cable once. A
  Connects to cell may list several devices and name the ports.
- **Four automatic layouts in place of six.** Arrange by layer, hub and spoke
  and Tidy are worked out afresh. Every device gets the room its name takes,
  redundant pairs stand side by side, a fabric's spines stand over its leaves,
  and links pass between devices and not through them. A page of 150 to 1,000
  devices is arranged to fit the window at a size that can be made out, and a
  network that is mostly one ring is drawn as a ring by Hub and spoke. Every
  layout keeps a section's devices together and puts nothing on a note, a text
  or a drawn box; mesh is otherwise unchanged. Tidy keeps your arrangement and
  only makes room. Locked devices, and ones you placed by hand, stay. New
  devices from a discovery are placed the same way, under what is already
  drawn; one that completes a pair on the page stands beside its partner.
  Undoing a layout brings back the view you had.
- **A link along a row goes over what stands between its two devices**, the
  other one of a pair for instance, and no longer behind it, in every path
  type.
- **A selection is the same at any zoom.** Select all, a box and a lasso take
  what is folded behind the chips too, and Delete, Copy, Duplicate and moving
  act on all of it. The message says how much was folded away.
- **A link drawn by hand goes the short way.** Drag from anywhere on a
  device's ring to anywhere on the other device. No port is named until you
  give one.
- **Presenting shows the page and changes nothing**: a drag moves the view, a
  right-click turns pages, Esc leaves it.
- A device whose second check fails shows a warning; the primary check still
  decides whether it is up or down.
- Search (Ctrl+K) puts what is on the diagram first. Shift+click adds to a
  selection. New pages are numbered on.

**Changed: discovery and collection**
- A device that asks for an enable password when none was typed says that one
  is needed, and no longer that one was refused.
- **A port-channel whose two ends are read in separate runs is one link**, and
  a subnet between two VLAN interfaces is no longer drawn as a cable. A link
  that spanning tree blocks in some VLANs says which, and which it carries.
- A device known only from its neighbours starts unticked. The devices a
  stopped run read only in part are listed on their own.
- The run timeline compares a run with the last finished one pointed at the
  same devices. Across runs and Unused ports pass over runs that were stopped.
- Arrange by layer after a discovery arranges the whole page.
- An unmanaged switch that several discovered switches are plugged into is
  drawn between them. The commands a device refused are counted apart.
  Connected devices tells a computer from the phone it is plugged into.
- **The review offers a better role** where an earlier version drew a device
  wrongly, such as an access switch drawn as a core, with the reason. It is
  ticked only where nobody can have set the role or the symbol by hand.
- A device asked for its VLANs or routes that has none is shown with none, and
  the review says how many there were. A table that was only not read stays
  with its date.
- A discovery set to a port other than 22 uses it at each step it takes
  through other devices, and goes to 22 where nothing answers there. The log
  of where logins were used names the port when it is not 22.
- **A typed login is enough to start a discovery while the vault is locked.**
  The project's kept logins are left out, and the line beside Discover says
  how many.
- **One session engine, built into the application.** The Python collector is
  gone, and with it Settings, Session engines. Nothing needs changing. The
  built-in engine keeps lines in a reply that look like the device's prompt,
  so the first comparison with an older run can show such lines as added.
- **One form starts every collection.** The options of the Collect form are in
  Discover's Advanced step. Collect again on a run in the timeline sends that
  run's own scope and leaves your form as it was.
- **Discover's bar is always in sight.** It names what is still missing before
  a run and says how the last one ended. A run starts at once in a project
  with many runs, and Stop works at any moment and keeps what was read.
- **A second discovery says what changed on each device**: VLANs, ports,
  routes, a trunk or a spanning tree root.
- **More devices are read in full.** HPE Comware, Huawei, Extreme, Ruckus ICX,
  Aruba controllers and ArubaOS-Switch, Cisco vEdge, MikroTik, VyOS and Dell
  OS10 give their model, release, addresses, routes, neighbours and VLANs. A
  reply Corelens cannot read is named on the device's row and counted.
- **A device's model is the one it names, or empty**, and a release is never a
  stray line of the reply. The first run after this update may show models or
  software as changed once.
- **Core, distribution and access are told by where a switch sits**, and a
  leaf-spine fabric's spines are the core. Devices already drawn keep their
  role until you take the review's offer.
- A refused login is shown as one, the enable password apart from the login. A
  device that could not be reached says why in plain words.
- SSH prefers newer key exchanges and tries the older ones once, unless the
  run forbids them. A question that names a second factor is never given the
  password.
- Runs are called by when they started everywhere, file names included.

**Changed: Diagnose, Path-Trace and Backups**
- **Unsaved changes on a device are shown as a risk, not as the cause of a
  fault.** Saving them is not proposed by itself while a fault they may be
  behind is known.
- Diagnose says when it cannot start because no login is saved or the vault is
  locked, and keeps what you filled in. Stop shows that it was taken.
- A comparison, or a capture you open, appears under that capture and in view.
- **Path-Trace goes on through a Cisco ASA or FTD**, with the next hop, the
  address it translates to and the rule that keeps VPN traffic untranslated.
  Only the path's own links carry arrows on the diagram, and every other link
  steps back.
- **Where is marks one likeliest port at most**, and never an uplink or a
  tunnel while the host's own port was seen. Where it cannot tell, it says so.
- **Diagnose finds a bridging loop between Cisco IOS switches** and names the
  ring, its VLANs and the cable to look at. Addresses moving between ports, a
  storm on a port, and a blackhole route on a FortiGate or an AOS-CX switch
  are findings too.
- A path diagnosed from a computer's or a server's address begins at its
  switch port without a collection, once the whole project has been diagnosed
  in full.
- **A path follows policy routing on Cisco IOS and NX-OS**: the hop names the
  route-map entry that sent the packet, and says what it could not decide.
- **Diagnose says a path passes only when it was followed to the far end.**
  One fault seen from both ends of a link, or on a port-channel's members, is
  one finding and one fix step. Steps on one device are proposed one after
  another, and each says what became of it.
- **Path-Trace follows more networks correctly**: a FortiGate with SD-WAN in
  the firewall's own order, a VXLAN fabric, a firewall pair, and a switch's
  own packets by the default gateway it is set with. It never says a packet
  arrived on a device that does not hold the address.
- **Backups.** Captures open in the application. A run's result says which
  login was used and which commands a device did not accept.
- The terminal says why a session failed and what to try. Find marks and
  counts every match.

**Changed: the window, projects and settings**
- **The diagram is fitted again when the room round it changes**, as a panel
  opens or closes beside it, until you move the view yourself. Each page keeps
  its own view while the project is open.
- **A project says how its devices stood when its checks last ran**, and when,
  never as if it were the state now.
- What the top bar has no room for is in its More menu, at any window and
  interface size.
- A question typed for Ask AI stays with its project until you send or clear
  it.
- Search finds a device by its model and its role.
- Search lists every device whose name matches before its checks and ports,
  and says how many it shows.
- **Work not yet saved is kept every two seconds**, and offered when you next
  open the project after a crash or, on a Mac, after Quit in the Dock.
- **Every export goes to the project's export folder** where one is set, and
  says where it went.
- The details panel stays inside the window at a large interface size, and
  Backups keeps its button in sight.
- **The address register knows addresses no one device owns**: the shared
  address of a gateway pair (HSRP, VRRP, GLBP), a fabric's anycast gateway, a
  firewall's virtual addresses and the ones it translates to. They count as in
  use, are never offered as free, and Allocate refuses them. Discover a
  network again to have them listed.
- Build racks from devices places devices that have no height too, and names
  the ones whose height it assumed.
- **Audit notices signatures that were taken out.** Such a chain is reported
  and never signed again by itself: leave it reported, or press Sign from here
  on, which is written into the chain. Updating Corelens, or putting data back
  through Updates, is not reported.
- **A project opens on its diagram**, whole and in sight, with the panel below
  folded until you open it. The top bar, the Ask AI button and the panels no
  longer cover one another, at any window or interface size.
- **Settings asks before it deletes anything you made**, and Escape closes
  every dialog. A change, a discovery or an investigation waiting for your
  answer is decided only by its own buttons.
- A project card says how its checks last stood, and searching from All
  projects looks in every folder.
- **Audit's Verify tells a chain not signed yet from one that was changed.**
- Turning Local only off brings back the AI provider you had. Ask AI says when
  it is off or has no key.
- About and the privacy policy list every kind of request Corelens can make.
- Times are shown one way everywhere, following the Times setting.

**Removed**
- **Lay out on a grid** and **Layered (ELK)**; Arrange by layer does what each
  was for.
- **Collecting ESXi and Windows hosts.** Linux and Proxmox hosts are read as
  before, and what earlier runs recorded stays.
- **The Snowflake plan library.** Put such plans in a documents folder
  (Settings, AI, Documents). Snowflake Cortex as a chat provider is unchanged.
- **The Mac App Store edition**, which was never released.
- **Copying in data of the app's earlier names**, Coreview and LiveTopo. Their
  project files still open and import.

**Fixed**
- The VLANs of an Arista EOS switch are read.
- If a save goes through while Corelens is asking about unsaved work, it
  closes as you asked.
- Link labels no longer lie on a device's address.
- **Unlocking the vault once no longer turns on opening it by itself.**
- The Classic crawler no longer counts a shared gateway address as a device
  that failed, nor offers a link for removal where it could not read a
  device's neighbours.
- A session opened through a neighbour shows the far device's prompt at once.
- Settings says when the system keychain could not be read, instead of saying
  that no key is kept.
- **Port-channel links stay drawn at every zoom on Linux and on a Mac.** They
  could disappear after zooming until the page was opened again.
- **The address register no longer lists a device's own address (a /32) as a
  subnet of its own**, so a subnet's used and free counts are right. A /32 you
  added yourself stays.
- On Linux, the first link or selection box drawn after dropping a shape from
  the palette was ignored.
- **Large diagrams no longer run the application out of memory**, and moving
  them about is smooth again on a Mac and on Linux. The web engine kept a
  separate picture for each link and device. In the Linux application a page
  of 640 devices now stays near one gigabyte, where zooming in took up to
  sixteen. Status marks and a scrolling note cost far less too.
- **A window that showed only "Opening the project again…"** no longer stays
  on that line: the project opens, or the start screen says what happened,
  with later changes offered back. A page that has stopped is loaded again on
  Windows and Linux too, as it was on a Mac.
- **Closing never loses the last change.** Closing the window, quitting,
  updating and going back a version save first. If that fails, Corelens asks,
  and what was not saved is offered when you next open the project.
- **A save never replaces a colleague's work in the shared folder.** If
  somebody saved since you opened the project, you are asked which copy to
  use and the other is kept. A computer on an older version still saves over
  the shared copy, so update every computer that uses the folder.
- **Opening a project changes nothing**: no unsaved changes, no moved or
  resized devices.
- **No false loop on a healthy network.** A loop is reported only where every
  port on it forwards in the same VLAN, and the finding names the cables.
- **A run says nothing of what it did not read.** It offers nothing for
  removal, and no longer clears ports, VLANs or spanning tree an earlier run
  read.
- **The overview stays inside the canvas** at every window size.
- Sections, boxes, clouds and text are not counted or offered as devices.
- What you type in a field is written in order and never cut short, and a
  port field can be cleared and typed again.
- An unchanged device shows no difference against its golden configuration,
  and each result says how many secrets were not compared.
- Fit the diagram fits the diagram in an exported picture.
- Closing a terminal session no longer waits for a device that has stopped
  answering.
- An ExtremeXOS switch no longer costs a second and a half for each command.
- The diagnostic bundle and the log hold no account's home folder and no name
  of a device whose terminal session failed.

**Not yet proven**
- **On a Mac**: saving at Cmd+Q, and the memory and speed of large diagrams,
  which were measured on Linux. Quit from the Dock and logging out end the
  application without asking; up to the last two seconds can be lost.
- **On Windows**: loading a stopped page again, and removing the old Python
  folder when updating.
- **Going back to the previous version** was tested in pieces and against
  stand-ins, not with the real installers.
- **On hardware**: comparing a backup with the device now, the device's own
  port, the fix for a half-duplex port on Aruba AOS-CX, policy routing in a
  path, and the built-in engine for most kinds of device. The readers for HPE Comware, Huawei,
  ExtremeXOS, Ruckus ICX, Aruba controllers, ArubaOS-Switch, vEdge, RouterOS
  and Onyx were written from the vendors' documentation. The Classic crawler
  remains beside the engine.
- The layouts were measured on invented networks of 12 to 1,000 devices, not
  on a discovered estate.

## 2.31.0 — 2026-12-23

A much faster diagram, an assistant that works the application itself, and a
discovery you can watch.

**Added**
- **Ask AI can draw.** It reads the diagram and changes it through its own
  tools: add a page, place devices, connect them, remove what you name, keep
  only what you name, arrange the result, and draw what a discovery found,
  whole or around a device. Each request is one undo step. Locked devices,
  and devices that hold notes, comments, attachments or an SNMP login, are
  kept when it removes from a page.
- **Ask AI can discover.** With a saved login it starts a discovery at
  addresses you typed in the conversation or that the project already holds,
  follows the run to its end and draws the result. Anything else, and any
  wide run, opens the approval dialog first. The ledger records who asked.
- **Ask AI reads and diagnoses without an approval step**, and can run a
  bounded ping or traceroute from a device. A configuration change still
  shows every line it would send and waits for your approval; nothing about
  that has changed.
- **Neighbours on a device.** Select a device, choose Neighbours, and its
  LLDP and CDP neighbours are read from the newest run or from the device
  itself. Tick the ones you want and they are added round it, linked, as one
  undo step.
- **A typed login in the terminal.** The Connect form takes an address, a
  user name and a password, over SSH or Telnet. What you type is offered to
  the device once and kept nowhere.
- **Large pages from far out.** A page of 500 objects or more opens as one
  overview and is on screen in well under a second; zoom in and the devices
  come back. The Arrange menu has the switch.

**Changed**
- **The diagram is much faster.** On a discovered site of 150 devices a
  drag, a box select and a zoom now keep up with the hand; the freeze of
  several seconds when a box select crossed many links is gone. Pages of
  1,000 and 5,000 devices open in about half a second and pan, zoom and drag
  smoothly, far out and close in.
- **Routed links no longer slow a drag.** A link that finds its way round
  devices is drawn straight while its device is held and routed again after
  the drop, and the search itself is about twenty times faster.
- **Typing, selecting and dropping do less work.** Panels are drawn again
  only for what they show, health is not worked out again for a change that
  cannot alter it, and autosave waits for a pause instead of landing in a
  drag.
- **Saving a diagram drawn with stencils is quicker**, and its undo history
  and crash copy are far smaller.
- **Ask AI answers are shorter and lead with the answer.** The evidence
  check under an answer is one line that opens to its details.
- **Ask AI keeps going.** It waits out a busy provider, carries a failed
  turn on, reads long results in parts and makes room in a long
  conversation instead of stopping. Stop works at once, and a question is
  sent once.
- **A discovery on the default engine lists its devices live**, each with
  its progress, as the older engine did.

**Fixed**
- The two switches of a redundant pair were drawn and listed as one device
  when they shared a part, a system MAC or an address. They are two again;
  a project that already holds the merged entry is put right at its next
  discovery.
- A device's serial and model are taken from its chassis, wherever the
  inventory lists it.
- An address you typed onto a device, or one a check is aimed at, is kept
  when a rediscovery reads it on another device.
- A collection that was aborted or failed is no longer stored as a complete
  one, and a crawl that fails to start no longer stays marked as running.
- A change is pushed, saved and rolled back at the address it was proposed
  on.
- Undo takes back racks, stacks, templates, rules and the lifecycle table
  after a project is reopened.
- Compare keeps the chosen runs across a save.
- Saves of a project kept in a shared folder take turns and wait for the
  two-copies answer; a failed autosave is tried again.
- An update download that goes silent is called off and says so.
- A terminal session that ended before its tab opened is shown as closed,
  with the reason.
- Space presses the button the keyboard was moved to.
- Opening a project no longer resets the size of devices drawn as cards.

**Not yet proven**
- Speed was measured in Chromium and in Linux WebKit, not on a Mac.
- The assistant's drawing and discovery, the Neighbours dialog and the
  bounded ping and traceroute were tested against stand-ins, not yet against
  real hardware or a live AI provider.

## 2.30.9 — 2026-12-21

View only after the trial or the licence ends, and a switch for the Ask AI
button.

**Added**
- **The floating Ask AI button can be hidden**, under Settings, Display. The
  chat still opens with Ctrl+Shift+A and from Ask AI on a device, a link or a
  finding.

**Changed**
- **When the trial or the licence ends, projects can be opened and looked at,
  and nothing else.** Editing, saving, checks, sweeps, terminals and other
  device logins, exports, reports and printing now wait for a licence, as
  collection, the assistant and device changes already did. A banner over the
  project says so. Work not yet saved is saved first, then running checks,
  sweeps and terminal sessions are ended. Nothing is hidden or deleted, and
  loading a licence brings everything back at once.
- **Undoing a change already made to a device still works** without a licence.
- **Sections 4 and 11 of the licence agreement** say the same.

**Fixed**
- A licence file that cannot be read for a moment while Corelens runs is read
  again before anything is stopped.

## 2.30.8 — 2026-12-19

Project names easier to read.

**Changed**
- **Project names on the project screen are larger.** Each project's and
  folder's name is now set in a larger size than its details, so the list
  is easier to scan.

## 2.30.7 — 2026-12-18

SSH hardening on Cisco IOS read and verified correctly, the assistant's
filtered reads unable to confirm a guessed secret, and a terminal to any
address.

**Added**
- **Connect to an address that is not drawn.** The Terminal's SSH tab has a
  Connect form: an address or host name, SSH or telnet, a port and a saved
  login. Host keys are checked as for a drawn device; nothing is added to
  the diagram.
- **Where-is results lead somewhere.** Each result has *Show on diagram*
  (selects and zooms to the device and its port's link, on whichever page)
  and *SSH*.
- **Save as CSV** for Where-is, Tracert and Path check results.
- **Before and after as a document.** The comparison of two backup runs
  saves as Markdown or HTML, with secrets masked, and the Post-change
  verification PDF can carry the comparison and the pass/fail checks.

**Fixed**
- **Cisco IOS key and SSH changes.** IOS's informational lines while it
  makes a key, and its `[OK]`, are no longer read as a refusal. A key a
  change made is reported as made and kept, and is never deleted as an
  undo; `crypto key zeroize` is refused, as is a key name already on the
  device. The predicted difference no longer shows key lines as
  configuration or removes `ip ssh` settings the change does not touch.
- **A change checks its own result.** A `show running-config | include`
  read is judged line by line, and `show ip ssh` is read, so settings IOS
  does not print (such as the Diffie-Hellman minimum) are confirmed. A
  change held only for your own comparison says so, and offers Keep as
  plainly as Roll back.
- **The assistant cannot confirm a guessed secret with a filter.** A show
  command's filter (`| include`, `| grep`, `| match`, `| section` and the
  rest) is applied by Corelens after secrets are masked, for the
  assistant's reads and for a change's own checks. Configuration reads in
  XML or JSON, `| trim`, and commands that select a secret by its value are
  refused for the assistant.
- `show ip ssh`'s authentication lines are no longer masked.
- The device menu's *Telnet to this device* follows the administrator
  policy and says when it is managed.

**Changed**
- The privacy notice says that Meraki is written to only after a change is
  approved in the window.

## 2.30.6 — 2026-12-18

A policy your IT can enforce, secrets masked in every vendor's format, local
models given the memory they need, and a clearer configuration diff.

**Added**
- **An administrator policy.** IT can set, through the Windows registry, a
  macOS configuration profile or `/etc/corelens-desktop-ai/policy.json`:
  AI off, local only or allowed, which AI providers, the update check off,
  telnet off, changes off, a second approver for every change, the audit
  ledger sent to their syslog server, shared project folders off and the
  assistants' bridge off. Each is enforced where the action happens; a
  managed setting says "Managed by your organisation" and cannot be changed;
  Settings → Support lists the policy and where it came from. See
  ADMIN-POLICY.md.
- **Hold back personal details** (Settings → AI, off by default): user names,
  e-mail addresses and client names are replaced by placeholders before a
  question leaves this computer. Device names are kept.
- **Back up these N** for devices selected on the diagram, and a filter on
  the Backups table with "Select what is shown".
- **On a Mac, a banner when macOS blocks the local network**, naming the
  setting to turn on.
- **The serial console is kept awake** like an SSH session, at a bare prompt
  only.

**Changed**
- **Secrets are masked in every vendor's format** before anything goes to a
  cloud AI, the app log or a kept reply: Cisco, Juniper, FortiGate, Palo
  Alto, Arista, Aruba, Huawei, HPE, MikroTik and ASA passwords, keys and
  communities, in any case or shortened, and tokens and API keys. Values
  from devices carry a short tag so the AI can tell two apart.
- **Local models get the memory they need.** Ollama is asked for a context
  length (32,768 tokens by default, set in Settings → AI). For LM Studio the
  context the model was loaded with is shown, with a warning and the command
  to reload it larger; a question that would not fit is not sent.
- **Local only refuses Ollama's cloud models**, and says how to turn
  Ollama's cloud off.
- **The configuration diff shows where each change sits**: under its
  section (`interface …`, `router bgp …`, `config firewall policy > edit
  12`), with old and new line numbers and three lines of context.
- **Diagnose reads FortiGate HA on FortiOS 6.4 to 7.4** with its own reader:
  a member out of sync, a heartbeat port down and a missing secondary.

## 2.30.5 — 2026-12-17

FMC and ISE per project, and a calmer diagram under the mouse.

**Changed**
- **FMC and ISE connections belong to a project.** They are under each
  project's Settings → FMC and ISE, like its Meraki key and logins, and the
  assistant, Diagnose and Test connection use only the open project's. A
  project never sees another's connections or tokens. Connections saved
  before this release are listed in each project's Settings under
  "Connections saved before they were per project", with "Use in this
  project" and "Delete"; none is given to a project by itself.
- **Hovering over a link shows only its ports**, or its two devices when it
  has none. How the link was found, its health and its rule stay in the
  link's details.

**Fixed**
- Moving the mouse over a busy diagram no longer fades it. Pointing at a link
  used to fade every other link, so a moving pointer crossing links made the
  whole drawing flicker pale; now only the link pointed at is marked.

## 2.30.4 — 2026-12-17

Safer changes from the assistant, a way to keep a local model to diagnosis,
an undo for FortiGate changes, and a stricter read-only check.

**Added**
- **"This AI may propose changes"**, per provider in Settings → AI. It is off
  by default for Ollama and for a model served on this computer: such an AI
  diagnoses and reads but is never offered a configuration, save or
  Meraki/FMC change, and is refused one if it asks. A Diagnose run it starts
  lists the fix plan as suggestions, each with its own Propose button. Every
  switch of the setting is recorded in the audit ledger.
- **FortiGate changes can be undone.** Corelens works out the counter-change
  from the configuration read before the push: settings put back, what was
  added removed, what was deleted re-created, keys restored in their stored
  encrypted form, no reboot. The approval dialog shows how the change would
  be undone; where it cannot be worked out (a change inside a VDOM block, an
  `append`), approving needs a tick saying so.

**Changed**
- **A password, key or community in a proposed change** must be the device's
  own stored encrypted form, unchanged, or typed by you in the approval
  dialog. A value an assistant made up, or a masked placeholder, is refused.
  What you type is filled in only when the change is sent and is never
  passed to the AI or kept in the record, the ledger or the log. The same
  holds for secret fields in Meraki and FMC changes.
- **FortiGate memory is judged by rate.** Session drops are read as a rate
  over the uptime, with the conserve-mode thresholds, memory above the green
  level and the processes holding the most memory.
- **A check the device cannot answer is left out before you approve**, with
  its reason, rather than holding a good change after the push. This was why
  FortiGate changes ended "1 planned check could not be compared".

**Fixed**
- After a failed push Corelens reports the state the device was left in, the
  lines sent (secrets masked) and the device's own reply.
- The read-only check refuses FortiOS `diagnose` commands that act on the
  device (kill, clear, debug, sniffer, tunnel up/down and others), every
  `test` command but route lookups and policy-match simulations, and
  `display diagnostic-information`; a read verb counts only as a whole word.

## 2.30.3 — 2026-12-17

Access points read through their controller, steadier collection on large
networks, more accurate discovery, and fixes from real virtual devices.

**Changed**
- **The Rust session engine is the default** for every OS. The Python
  engine stays available: turn on "Let me use the Python sidecar" in
  Settings > Session engines to put an OS or a run on it; a choice made
  before is kept. A run with every OS on the Rust engine no longer needs
  the bundled Python, so an Intel Mac runs the collector, and a jump
  server no longer needs a switch turned on.

**Added**
- **Access points through their wireless controller.** Diagnose reads a
  Cisco lightweight access point through its Catalyst 9800 or AireOS
  controller with the controller's own login: joined or not, radios down
  or disabled, channel use, noise and interference, clients per radio, and
  a recent restart or rejoin.
- **Retries and pacing** under Discover > Advanced, for large networks:
  retry a login or command that timed out (a refused password is never
  sent again), a gap between logins to one device, a gap between sessions
  through one jump host, and a pause between commands. How many devices at
  once, the per-device time limit and the retries are now kept with the
  project.
- **Discovery:** firewall HA pairs come only from the devices' HA status
  (ASA, FTD, PAN-OS and FortiGate pairs, Cumulus MLAG); a link whose two
  ends learn the same host in the same VLAN is reported as a hidden
  segment, and LLDP disagreeing with the forwarding tables is reported;
  spanning tree on HPE Comware and Huawei; Arista's JSON neighbours,
  port-channels and MAC tables; MikroTik bridge hosts; Ruckus ICX port
  names.
- **Aruba CX:** LLDP, interfaces, spanning tree and LACP read over SSH.
- **IOS-XR:** `show bundle` read; LLDP read past a bundle member's parent
  line.

- **The assistant finishes the job in one answer.** It no longer stops to
  report progress, offer the next step or ask to continue: it does each
  step it describes, runs Diagnose itself, carries on after a long answer
  is cut, reuses an investigation already approved instead of asking
  again, and stops only when the job is done, a value it needs is
  missing, or a change to a device needs your approval (as before).
  Answers have one shape: a summary, one section per device or issue
  (what was checked, what was found with its evidence, what to do), and
  one "Could not check" list at the end with a suggested value or next
  step for each item.
- **Export as Markdown** for a whole conversation or a single answer, with
  secrets masked.

**Fixed**
- Exported diagrams (SVG, PNG, PDF and the report) place port labels as
  the canvas does: on their own link, at their own end.
- A Cisco ASA command longer than the terminal's width is read whole.
- ASA `show version` and `show nat detail` are read; a configuration the
  ASA annotated itself no longer looks unsaved to Diagnose.
- Nexus filters with a space or a bar are quoted, so the routing probe and
  the AAA servers are read; a port-channel in NX-OS JSON keeps its members;
  a vPC peer is found across the peer link when `show vpc` names no
  address.
- An IOS-XR probe is quoted so XR accepts it.
- Aruba CX 10.16: the capability probe reads the whole configuration, and
  the REST collection goes on past a resource the switch does not have.

## 2.30.2 — 2026-12-16

Diagnose and the assistant reach each device the way it is managed, a
project's Meraki organisations are the ones chosen for it, port labels
stay on their links, and the FortiGate reads more.

**Added**
- **Diagnose and the assistant use the way a device is managed.** A
  Meraki device is read through the Dashboard API, never over SSH. An
  FTD is read through the FMC that manages it, a FortiAP or FortiSwitch
  through its FortiGate, and a device with nothing else over SNMP
  (read-only). What could not be checked now names the ways tried and
  what to set up, not only "no login".
- **A project's Meraki organisations are the ones chosen for it.** Picking
  a customer on the project's Meraki page chooses it, and several may be
  chosen. A device found in another organisation is named and not read
  until you choose **Allow <organisation> for this project**; the
  assistant cannot allow one. The assistant reads a Meraki device by its
  name or serial without asking for its network.
- **Test connection** for each FMC and ISE in Settings: the certificate
  is shown and trusted before any password is sent, the sign-in is made
  once, and the version is shown.
- **FortiGate:** FortiAPs and wireless clients from the controller's own
  lists, hardware-switch and aggregate members, and a change's before
  and after read from the parts it touches rather than the whole
  configuration.
- **Discovery:** Arista and Juniper switches are cabled from spanning tree
  when LLDP is off; newer Arista releases keep their LACP partners;
  Catalyst 9000 neighbours are read correctly (a port's description is no
  longer taken for its name; a 9800 is a wireless controller).

**Fixed**
- **Port labels** sit on their own link, at their own device's end, at
  every zoom, and hide where there is no room. A port Meraki reports on
  the wrong end is put on the right one where its name proves it.
- **IPsec keys** that `diagnose vpn tunnel list` prints are masked
  everywhere the output can go: the assistant, records, the log, support
  captures and backups.

## 2.30.1 — 2026-12-16

Troubleshooting Meraki, Firepower Management Center and ISE with the
assistant and Diagnose network, changes proposed to them that are either
downloaded for an administrator or approved and applied, checks for known
advisories, and port names readable at every zoom.

**Added**
- **Meraki troubleshooting.** The assistant and Diagnose network read
  client health, wireless health, DHCP, authentication and uplinks from
  the Dashboard API with the application's Meraki key. Live tools (ping,
  cable test) run only after you approve each run.
- **A project is limited to one Meraki organisation**, and if you choose,
  some of its networks. The assistant, Diagnose, proposals and Add to
  diagram refuse anything outside it, and the assistant cannot use Meraki
  for a project until the limit is set.
- **Firepower Management Center, cloud-delivered FMC and ISE.** Add them
  under Settings > FMC and ISE. The assistant and Diagnose read devices,
  health, interfaces, access rules with hit counts, NAT, routes, HA, VPN
  and deployments; ISE is read only, for why a user or device failed to
  authenticate. Checked against an FMC 7.7.
- **Every proposed change can be downloaded or approved.** Download
  proposal gives the administrator a Markdown or PDF document with the
  settings before and after, the steps, the risk and the steps to undo
  it. Approve, with the name typed, applies it through the API, keeps the
  state read before, checks it afterwards, and offers Roll back. An FMC
  change shows the firewalls it deploys to, named as the FMC names them,
  and anything else waiting to deploy on them. Secrets are never kept in
  the record or the document; a secret a rollback cannot put back is
  named in the proposal.
- **Known advisories**, per device or for every device: the built-in
  list, Cisco PSIRT openVuln, NIST NVD, CISA's exploited list and Palo
  Alto. Nothing is sent before you approve it, and only platform, model
  and version are sent.
- **Application settings** hold the Meraki key, the FMC and ISE logins
  and the advisory sources, with how to create each key in its tooltip.
  A project's existing Meraki key is moved there.

**Changed**
- **Port names show at every zoom**, sized to stay readable, in short
  form (Gi1/0/1), with the full name on pointing. A Ports menu chooses
  Always, On hover or Hidden.
- Layouts and colouring moved from the right-click menu to the canvas
  strip: Arrange by layer is a split button with the other layouts, and
  Colour is a menu of its own.

**Fixed**
- A Meraki organisation that refuses its networks says why, in Meraki's
  own words, with its name and the HTTP status.
- The Meraki health check:
  - Add to diagram names the switch's port as well as the access point's.
  - Signal quality and channel utilisation are read as the API asks.
  - A disconnected port is not an error, and an unused WAN port or a site
    without VPN is not a fault.
  - PoE is shown as energy over the period.
  - Firmware names the newer version, once.
  - Client names can be masked in the report.

## 2.30.0 — 2026-12-15

Both discovery engines do the same work and draw the same network; a crawl
started at a firewall reaches the switches behind it; laying out a large or
much-redrawn diagram no longer stalls the window.

**Changed**
- **The two discovery engines agree.** The classic crawler and the
  catalog collection now follow the same rules, read a UniFi switch and a
  FortiGate through the same parsers, and hand the diagram the same
  devices, cables, managed relations, hosts and way out. The Rust and
  Python session engines connect, log in and read replies alike.
- **The login a device accepted last time is offered to it first**, by
  every job that logs in: a crawl, a collection, a single-device read,
  the terminal, a backup and the live check. A device's own login still
  comes first. Only a reference to the saved login is kept, per project,
  never a secret; a login typed for one run is never remembered.
- **Older SSH algorithms**: a device that agrees on none of the newer ones
  is connected to once more with the older ones offered after them, by
  either engine, and later sessions to it open with them at once. A tick
  under the older-SSH field forbids the second connection.
- **A crawl started at a firewall reaches the switches behind it**: the
  switch an access point names as its uplink is followed and logged in to
  (the access point itself still is not).
- A FortiGate is read for its own port MACs, so a switch's sighting of
  the firewall is the firewall and not a stray host.
- The classic crawler reads a UniFi switch's ports, VLANs, spanning tree,
  neighbours and MAC table.

**Fixed**
- Changing the layout of a diagram drawn several times could hold the
  window for many seconds: each draw of a crawl added every link and
  "Unmanaged switch" again. A draw no longer duplicates anything, and the
  copies an earlier version left are folded on the next draw, in the same
  undo step. Line hops are bounded (200 per link, 24,000 per page), lines
  that lie along one another do not hop, and a cable written into a page
  several times is drawn and laid out once with its count.
- If the window's page restarts (macOS reloads it when its content
  process ends), the app comes back in the project it was in instead of
  the start screen, and offers back an arrangement the window did not
  survive drawing. Should the page end again within a minute, it stays on
  the start screen rather than reopen the project once more. A failure
  outside every panel shows what failed instead of an empty window.
- A FortiGate is no longer sent 200 `y` after its device list, nor other
  platforms' commands; a UniFi switch is no longer sent Cisco commands.
- The provider's routers are not logged in to: a public default next hop
  is drawn as the way out, including when another switch hears it. No SNMP login is sent to a public address or to
  a scan answer nothing identifies, and no login goes to telnet once SSH
  has answered. A refused password is submitted once.
- A device reached on two addresses is collected once; a FortiGate's VLAN
  address is no longer dialled as a new device.
- A neighbour heard twice is one device, not a stray node named by its MAC;
  "Port 3" is no longer cut to "Port"; access points are on the switch
  port they name; a firewall's interfaces and wireless networks are no
  longer drawn as "Unmanaged switch".
- The Python engine no longer loses a command that is silent for long, nor
  ends a paged reply early; FortiOS refusals are recognised as refusals.
- Pressing mesh, radial or grid again on an untouched page moves nothing;
  radial keeps a crowded level within a sensible width.

## 2.29.0 — 2026-12-15

UniFi switches, and more of what a FortiSwitch and a FortiGate know.

**Added**
- Discovery reads **UniFi switches** over SSH in their own shell: model and
  firmware, each port's state, VLANs and PoE draw, spanning tree, the MAC
  table with the addresses the switch snooped, and its LLDP neighbours by
  name and address. Only the port and VLAN lines of the switch's
  configuration file are read; its keys, password hashes and SNMP settings
  stay on the switch.
- A **FortiSwitch** is read for each port's link, speed and duplex, its
  native and allowed VLANs, the VLANs configured with their names, and
  spanning tree with the root each port reaches.
- A **FortiGate** is read for its DHCP leases, the devices it has
  identified (what each one is and where it was seen, the switches and
  access points it hears over LLDP and CDP among them), its VLAN
  interfaces with their parent, and over SSH the switches it manages over
  FortiLink.

**Fixed**
- A neighbour of a UniFi switch is placed on the right port: the switch
  names every port `Port` in LLDP and the port itself only in the
  description.
- A device that answers an unknown command with `-sh: … not found` is no
  longer mistaken for one that answered.
- A FortiSwitch's VLANs are no longer every one a trunk allowing 1-4094
  could carry, only the ones configured.
- A FortiSwitch's CPU, memory and uptime include its memory use.

## 2.28.2 — 2026-12-14

Every kind of device through Corelens's own session engine; changes you can
read line by line before you approve them; projects exported and imported
in bulk; more accurate discovery.

**Changed**
- **Every kind of device** now logs in and sends its commands through the
  Rust session engine by default, the first identification of each device
  included; a collection starts no Python process. Both engines read every
  reply alike on Corelens's simulated networks. Dell OS10 has no collection
  commands yet, so only its login is compared.
- With **Let me use the Rust session engine** on, you can still put any kind
  of device on the Python collector, in Settings or for one run under
  **Discover → Advanced**.
- **Ask AI** investigates a question with one approval and then works on
  its own: it logs in to each device with that device's saved login or the
  project's, and never asks you to log in or paste output. A question may
  use up to 40 tool calls.

**Added**
- **The approval dialog lists every line that will be typed** on the
  device, in order: the reads before and after, the mode changes, your
  configuration lines and the commit. On Junos and IOS XR the change is
  first tried in a candidate configuration that is discarded, and the
  device's own diff is shown; a line the device refuses is found before
  you approve, and nothing is committed.
- **Export projects** and **Import projects** on the start screen: several
  projects at once, with saved logins (under one passphrase), without them,
  or as files for version control.
- **HA pairs and MLAG peers** found by a crawl are shown in the inspector
  with their peer.
- Discovery reads **MikroTik RouterOS** neighbours and interfaces and the
  **VyOS** and **EdgeOS** LLDP neighbours, and links a **Palo Alto**
  firewall or an **Arista** switch to its neighbour over an LACP bundle
  where LLDP is off.
- **NX-OS** switches are read for each port's spanning-tree designated
  bridge and port, and **NX-OS** and **IOS** for each port's SNMP ifIndex,
  so a neighbour that names a port by number is placed on the right port.

**Fixed**
- A line with a `?` in it, and an abbreviated IOS XR command that would
  commit, abort or leave configuration mode, is refused before anything is
  typed.
- An IOS XR router's inventory no longer renames the device.
- A firewall cluster's shared MAC is no longer drawn as an unknown host on
  the switch port that learned it.
- ARP on a shared management segment no longer draws a cable to each
  router on it.

## 2.28.0 — 2026-12-14

Cisco IOS sessions through Corelens's own session engine.

**Changed**
- **Cisco IOS and IOS-XE** collections now log in and send their commands
  through the Rust session engine by default, instead of the Python
  collector. Both engines read every reply alike on Corelens's simulated
  networks; the engine has not yet met a real IOS device, and Settings →
  Session engines says so. Every other kind of device stays on the Python
  collector.
- **Settings → Session engines** marks each kind of device's default engine
  in its list. With **Let me use the Rust session engine** on, you can
  still put IOS on the Python collector, in Settings or for one run under
  **Discover → Advanced**.

## 2.27.1 — 2026-12-14

What is plugged into your switches, profiled and exported for a refresh or an
802.1X rollout; and discovery the AI may ask to run, with your approval.

**New**
- **Inventory → Connected devices**: every device the newest collection run
  found on a switch port, with its name (DHCP, CDP/LLDP, reverse DNS, or
  NetBIOS/mDNS when ticked), address, MAC and maker, the kind of device it
  looks like with how sure that is and why, its switch, port and VLAN, the
  power it draws, its 802.1X or MAB state, and whether it is new, moved or
  gone. Filter by switch, VLAN, kind or words, or to the ones that need
  review; keep your own word about a device (what it is, owner, location).
  Endpoints are never port-scanned.
- **Export Excel** from that view: a summary, every device, a sheet per VLAN,
  the port map with free ports, 802.1X and MAB readiness, devices to review
  and what changed. 802.1X usernames only when you tick it for that export.
- **Cisco IOS and IOS-XE** collections also read `show power inline` on
  switches that give power, and `show access-session`, `show authentication
  sessions` and the device-sensor cache on switches with 802.1X or MAB
  configured. Aruba AOS-CX reads its port-access clients.
- **Two ticks in Settings → AI, both off**: let the AI use connected devices
  (never usernames), and let the AI run discovery. With the second, the AI
  asks you for where to start, how far and which saved login, then proposes
  a collection, crawl or ping sweep; nothing starts until you approve it in
  a dialog, it runs as Discover would with the session engine you chose,
  and the AI then reports what it reached and what failed.

## 2.26.1 — 2026-12-13

Ask AI with an AI program on your own computer, and safer changes from the chat.

**New**
- **Local AI server (OpenAI-compatible)** as a provider: LM Studio, Ollama's
  OpenAI address, llama.cpp, mlx_lm and the like, chosen by address rather than
  by make. Refresh models lists what the server has loaded; no key is needed
  (one can be kept if the server asks for it).
- **Local only accepts a local AI server** whose address is this computer, as
  it accepts Ollama there. Any other address is still refused.
- **Documents tips** in Settings → AI → Documents: which files are read, which
  are fastest and most exact, how a runbook is laid out, and how to ask for them.

**Changed**
- The chat reads a device's model and version and searches your documents for
  the syntax before proposing configuration, keeps to the scope you set, and
  warns before `aaa new-model`.
- After a push fails, the chat may propose a corrected change, but never a line
  the device already refused in that answer; after three failed pushes in one
  answer it stops and explains.

**Fixed**
- A change that creates a block such as `radius server`, `tacacs server`,
  `service-template` or an interface `template` is checked inside its block,
  and is taken back with `no <block>` rather than line by line, which IOS
  refused. A key the device shows encrypted (`key 7 …`) counts as taken.

## 2.26.0 — 2026-12-11

Fixes and requests from daily use: racks, links, the legend and exports,
access points and silent neighbours in discovery, and Ask AI.

**New**
- **Ask AI attaches a document.** The paperclip in the chat adds a Word,
  Excel, PowerPoint, PDF or Markdown file to the project's documents, so it
  can be searched and run as a runbook ("start Part 3") straight away. It
  is listed in the chat with a way to remove it. Nothing is sent until you
  ask a question.
- **A larger chat.** Drag the chat's left or top edge or its corner, or use
  Fill the window; the size is kept. The Ask AI button can be dragged
  anywhere on the screen and stays where it is dropped.
- **Several links' label text.** With several links selected, the label
  font and text size change for all of them in one undo step.
- **Show or hide the legend** from the canvas strip; the choice is kept
  with the page and followed by exports.

**Changed**
- **One legend, from the links drawn.** The fixed list of link roles is
  gone; the legend lists only what the page's links are, with counts.
- **Exports keep everything on the paper.** The title block and the legend
  are placed inside the page border at the chosen paper size, and the
  diagram is fitted to the space left.
- **A device's star is larger** and stays visible when zoomed out.
- **Racks:** Cables are off until ticked. Device bars no longer draw the
  copper-port squares, so names have the room; the uplink squares stay.

**Fixed**
- Access points that share a name are no longer folded into one device
  with several links; each is drawn once, on the port it is connected to
  (both discovery engines).
- A neighbour that advertises no management address over LLDP takes its
  address from the ARP tables already read, matched by its MAC, and can be
  crawled by it (both discovery engines).
- The rack's Where box stays open while its fields are filled, and closes
  on a click outside it or Escape.
- On the Mac, right-click paste in an SSH session reads the clipboard
  through the app instead of failing.

## 2.25.0 — 2026-12-11

Discovery and collection, faster and steadier: the collector takes ranges
and several devices at once on your terms, the Rust session engine copes
with more of what devices do, and the sweep, register, inventory, racks and
backups do more on their own.

**New**
- **Session engines in bulk and per run.** In Settings, tick several OSes
  (or all) and move them to the Rust session engine or back to each
  catalog's default in one change. Discover's Advanced has "Session engine
  for this run" while the Rust engine is allowed in Settings.
- **The collector's run controls.** At once is a setting (4 by default; up
  to 8 while any OS uses the Python sidecar, up to 32 with every OS on the
  Rust engine). The push-factor tick holds logins to one at a time. Give up
  after keeps what a device already answered. Retries dial a silent login
  port again before any login is sent. A device, or a jump server, never
  has two sessions at once.
- **Ranges as collector seeds**, up to a /20: swept on the login port, then
  collected. Dry run and Preview the plan describe the collector's own plan
  and contact nothing beyond recognising the seeds.
- **Jump servers.** Devices behind a bastion are reached through it, with
  the jump server's key checked before its login is sent and on every later
  session.
- **Collect again and compare** a kept run in one press, and **what was
  not reached**: routing neighbours, ARP-only switches and routed networks
  the run saw but did not collect, each addable as a seed.
- **Ping sweep:** rows appear as hosts answer; it can start from this
  computer's own subnets; one press hands the hosts answering on SSH,
  Telnet or SNMP to Discover devices; with a saved SNMP credential, the
  hosts that answered are asked their name, maker, model and serial (it
  can be stopped). On Windows, pings use the system's own ICMP call.
- **The address register from runs and sweeps:** a kept run or sweep is
  planned against the register (last seen, MAC observed, conflicts), and
  nothing is written until applied. Sweeps are kept and compared. The
  register stays quick with thousands of subnets.
- **Inventory** is a table of every device, filtered, sorted and exported,
  with the release that differs from its model's most common one marked.
  The diagram can be coloured by site, vendor, model or software version.
- **Endpoint history:** where each MAC was seen across kept runs (steady,
  moved, new, gone), unused ports, and a known-device list that crawl
  findings check against.
- **Configuration search** across every device's newest backup, including
  the devices without a line, and **golden configurations** per device
  group.
- **Racks fill themselves:** heights from rack templates by model, never
  past a rack's top or over a neighbour; a device's SNMP location offered
  as its rack.
- **Blueprint Classic:** a link's role can be set by hand, and a device can
  carry a star.

**Changed**
- **Backups** run four devices at once (one at a time under the
  second-factor tick), and the devices that failed can be backed up again
  in one press.
- **The Rust session engine** learns the exact prompt at login, answers a
  pager it did not expect, keeps a terminal code split across packets
  whole, notices a dead connection within seconds (keepalive), and waits on
  progress rather than one fixed deadline.
- **A kept diagnostic** says why each device stopped, how long each command
  took and, for a timeout, where it stalled.

**Fixed**
- A command or a close on a half-dead connection could hold a collection
  for many minutes; every write and close now has a deadline, and after a
  timed-out command the device's session is opened again once for the rest.
- The older-SSH field follows the Settings switch.
- Leaving a project with Blueprint Classic on left the start screen light.

## 2.24.8 — 2026-12-10

A second look for the diagram: Blueprint Classic, drawn like a printed
network drawing.

**New**
- **Blueprint Classic theme.** The button beside the background toggle on
  the canvas toolbar switches it on and off; the choice is remembered on this
  computer. The diagram is drawn on a white sheet with flat front-panel art
  for firewalls, routers, core switches, spines, leafs, servers, blade
  chassis and storage, blue clouds for carriers, and names in bold capitals.
- **Links coloured by what they join.** Fabric links black, access links
  blue, the outside of a firewall red and its inside green; a bolt marks a
  carrier circuit, and a link that is down is dashed red. A legend in the
  corner says which is which.
- **A title block** along the foot of the drawing: created on, created by,
  last modified, customer, drawing title and page. It can be hidden on
  screen and is always in the theme's exports.
- **Exports follow the theme.** SVG and PNG come out as the screen shows
  them; PNG is written at three times the drawing's size.

Nothing about a project changes: switching back to the standard theme gives
the diagram exactly as it was.

## 2.24.7 — 2026-12-07

Settings opens one section at a time, the project list marks only what you
chose, and a drag leaves nothing behind on the diagram.

**Changed**
- **Settings shows one section at a time.** Choose a section in the list and
  only that section is shown, instead of one long page. The section you
  chose last is remembered on this computer, and buttons elsewhere that lead
  to Settings (the licence, updates, AI) open the right section.
- **The project screen's list marks only what you chose.** One selected
  style, the same as in Settings, on the item actually chosen in each group.

**Fixed**
- **Alignment guides no longer stay on the diagram after a drag.** A device
  lined up with a row and spaced from it at the same time could leave its
  guide lines behind.
- **Other things a drag left behind are cleared too:** a selected device's
  outline left where the device had been, and a selection box left after a
  press was cancelled or the window lost focus.

## 2.24.6 — 2026-12-06

The Rust session engine can now be turned on from Settings.

**Changed**
- **Settings → Session engines always shows.** In 2.24.5 the page appeared
  only when Corelens was started in a particular way, so there was nothing to
  find. At its top is "Let me use the Rust session engine", off by default
  and kept for this computer; it applies from the next collection, with no
  restart.
- **With it on,** each kind of device can be given the Python collector or
  the Rust session engine, and the Collect panel offers "Compare the two
  session engines on this run".
- **With it off,** every kind of device uses the Python collector, as before.

## 2.24.5 — 2026-12-06

A second way of talking to devices is built in, switched off: nothing
changes in how Corelens collects unless you turn it on. The rest of this
release is work on Corelens itself that you do not see.

**New, off by default: the Rust session engine**
- **Settings → Session engines** chooses, per kind of device, what carries a
  collection's sessions: the Python collector, which every kind of device
  uses as before, or the new Rust session engine. The Python collector
  stays the default and stays in the installer.
- **A run can compare the two engines.** With the comparison ticked, each
  device gets two logins, one after the other and never at once: the
  collection's own, then a second through the other engine sending the same
  read-only commands. A difference is recorded as where it was (device,
  command, line), never as what the device said.
- **Older switches.** The Rust engine offers SHA-1 key exchange, CBC ciphers
  and SHA-1 MACs only to the addresses you name for them.
- **Not yet checked on real equipment.** Both engines agree on every
  simulated network; how the Rust engine meets real devices is what the
  comparison is for.

**Behind the scenes**
- The tests no longer depend on timing, so a slow machine cannot fail them.
- The Rust code follows one standard layout, and the code checker is
  current and runs on every change.

## 2.24.4 — 2026-12-06

Drawing a link between two devices shows the line again while you drag it.

**Fixed**
- **The link being drawn is visible.** In 2.24.0 to 2.24.3 the line that follows
  the pointer from one device to another was not painted until the link was
  made, so it looked as if nothing was happening. It shows again from the
  moment the drag starts.

## 2.24.3 — 2026-12-05

The same as 2.24.1 and 2.24.2 for anyone using Corelens: one more release
check now tests what is promised rather than a timing, so the installers
could be built. The Windows fix of 2.24.1 is included.

## 2.24.2 — 2026-12-05

The same as 2.24.1 for anyone using Corelens: two of the release's own
checks were made to wait for what they test instead of a fixed time, so
the installers could be built. The Windows fix of 2.24.1 is included.

## 2.24.1 — 2026-12-05

A fix for Windows. When an assistant asked the Corelens bridge for something
while the app's window was closed, and the request was refused because local
only was on or the workspace keeps assistants out, Windows lost the record of
that refusal, so it never reached the audit ledger. Every such refusal is now
kept and written to the ledger at the next start, as on macOS and Linux.

**Fixed**
- **Refusals given while the window was closed reach the ledger on Windows.**
- **An Ollama address of 0.0.0.0 is explained.** When 0.0.0.0 or [::] is set
  as the Ollama address and nothing answers, the message says that is the
  address Ollama listens on and suggests http://127.0.0.1 with the same port.

## 2.24.0 — 2026-12-05

Changes to Arista EOS, Cisco IOS XR, Cisco ASA, FortiOS and PAN-OS devices are
now driven by procedures of their own, a change can be exported as the record
a change board accepts, a collection run can be asked named questions and
checked against assertions you write, a firewall's policy can be read into
one model and written for another vendor, a failure can be modelled before it
happens, a diagnosis is drawn on the map, a project's ledger can be forwarded
to your own syslog server, shapes can be resized and styled together, a new
layered arrangement crosses fewer links, large pages hitch much less, Visio
stencils become icons on Windows, a licence is tied to one computer,
workspaces get their own documents, logins and ledger, and the terminal can
explain what is on its screen.

**Tested on simulated devices, not yet on real hardware.** No change
procedure has yet been run end to end against a real device of its kind:
those for Cisco IOS, NX-OS, Aruba AOS-CX and Junos, and the new ones for
Arista EOS, Cisco IOS XR, Cisco ASA, FortiOS and PAN-OS, were written from
the vendors' documentation and tried on simulated devices only. The approval
dialog says so whenever a change reaches a device whose procedure has not
been checked on hardware. Review those changes on the device as you would any
new tool, and keep a console path open. The firewall policy model, the policy
writers, the PAN-OS object and zone reader, the intent checks and the failure
model below are also built from documentation and from collected runs, not
from a device in front of us.

**New: changes to more devices**
- **Arista EOS.** A change keeps a copy of the running configuration on flash,
  opens nothing while another configuration session is pending, and is typed
  into a session of its own. The device's own diff of that session is held to
  what the lines do; where it shows more, the session is aborted and nothing
  is committed. The session is committed under a commit timer and confirmed
  once the checks pass; otherwise the device puts the configuration back
  itself when the timer runs out. A rollback reads each hunk of the device's
  diff on its own, so another administrator's change is not undone with it.
  Saving is an approval of its own.
- **Cisco IOS XR.** Before the push, the newest commit, the configuration
  inconsistency alarms and the open configuration sessions are read; a raised
  alarm or another open session stops the push before anything is written.
  The lines go in under `configure exclusive` and the trial is committed with
  `commit confirmed`. A change that is held is never confirmed: the device
  puts the configuration back, at the latest when the timer runs out. A
  rollback after confirm is previewed, loaded and committed in one exclusive
  session so no commit can come in between the last read and the write, and
  refused when another commit came after the change's.
- **Cisco ASA.** An ASA in single-context mode, alone or the active unit of a
  failover pair, is changed with a copy of its running configuration kept on
  disk0 and rolled back by the reverse lines. Multiple-context units, standby
  units and Threat Defense images are refused before anything is sent. Access
  list order is understood: a line typed with a position goes there, and a
  removal is put back at its position. A secret the ASA shows only as
  `*****` is never typed back, and a proposed line holding that mask is
  refused. Saving is an approval of its own, and no reload is ever scheduled.
- **FortiOS and PAN-OS.** Both run on procedures that neither discard nor
  commit what is not yours. A PAN-OS change takes a commit lock, reads whose
  changes are pending, types nothing while this login already has some of its
  own, commits only this login's changes, and on a refused line reverts only
  this login's; another administrator's candidate is left as it was. On
  releases without a commit limited to one administrator, it works under the
  configuration lock and only while nobody else has pending changes.
- **PAN-OS changes can be rolled back.** Until now a PAN-OS change had no
  rollback. The file saved before the push is loaded under both the commit
  and the configuration lock, previewed with `show config diff`, and committed
  for this login only, and only while no administrator has pending changes.
  Where the loaded file cannot be reverted, both locks are kept so that nobody
  commits it, and the record says it is still in the candidate and how to
  clear it.
- **FortiOS.** A FortiGate that saves only by hand is told so on the change
  card, with a separate approved save. A FortiGate in `cfg-save revert` mode
  is refused before anything is sent. A FortiOS change still has no rollback
  once committed: a revision restore reboots the unit and is never offered.
- **A change exports as a change record.** `propose_config_change` takes an
  optional ticket, class (standard, normal or emergency) and window, shown in
  the dialog as given by the proposer until you edit or confirm them. Nothing
  that approves reads them: an emergency change is still approved per device.
  The record, as JSON and PDF, holds requester and approver, devices, the
  configuration's hash before and after, the predicted and actual difference,
  every command and reply with its time, the blast radius, checks, timer,
  confirm, read-back and any rollback. It is refused, and nothing is signed,
  when the ledger it is built from does not verify, or when the ledger's
  signed checkpoints say it was rewritten, cut short or pruned without a
  signed anchor. A device never read after the change has no "after" hash.
- **The change card shows its blast radius in full.** The class and why it
  was raised, the age of the run it was worked out from, whether that run's
  copy of the device still matches, each object reached with the device,
  command and time it was read at, everything that cannot be assessed in words,
  and the devices to be read with the addresses dialled. Text read from a
  device is shown in a box of its own and never built into a sentence.
- **Each device says what undoes its change.** The approval dialog gives the
  platform's own account: what is kept before the push, whether the device
  reverts by itself and after how many minutes, what a refused line does and
  whether the change survives a restart. A timer counts down to the device's
  deadline, which only ever moves earlier; reaching zero sends nothing, and
  what the device holds is what the read-back finds. A change rolled back on
  approval is not said to have reverted by itself.
- **Junos rollback goes back to the right commit.** Where a device logs the
  confirm of a `commit confirmed` as an entry of its own, rollback now finds
  the change's commit by its comment and goes back to the entry before it.
  It writes nothing where the change's commit is not in the log, is claimed
  by more than one entry, or has another commit after it, and names what
  going back would also undo. A commit carrying the change's confirm comment
  is taken as its confirm only where Corelens sent it; another
  administrator's is named and left alone.

**New: asking the network and checking it**
- **Named questions over a collection run.** *Where is* a MAC, an address or a
  name; which ports carry a VLAN; whether both ends of a trunk allow the same
  VLANs; who routes a prefix, with every equal-cost route; and a device's
  neighbours and interfaces. Every fact cites the device, table, command and
  time it was read from and says what the run saw then, never where a thing
  is now. A table a device holds nothing of says why instead of reading as a
  pass. An assistant asks the same questions with `ask_network`; no SQL and
  no free text.
- **Where is uses the newest collection run.** Answers name the switch and
  port, with the likeliest port marked and the command, device and time
  behind it. Without a collection run the crawl is searched as before.
- **Intent checks.** On the Collect tab, build assertions by kind: every VLAN
  a trunk carries is defined on its switch, both ends of a trunk carry the
  same VLANs and native VLAN, no port that is up runs half duplex, both ends
  of a link agree on speed and duplex, a table holds so many matching rows,
  and a flow is reachable, isolated, or passes only through a device or
  firewall zone. Each is judged over a run: pass, fail with each failure and
  its evidence, or not judged with the reason, never a pass by default. They
  are saved in the project. When a collection or an import finishes, the new
  run is checked against the one before it and what newly fails is said first.
  An assistant can list and judge them (`intents`) and, inside an approved
  investigation, draft one for you to add; an added draft comes in as the
  typed check only, without the name the assistant gave.
- **A run timeline on the Collect tab.** Runs newest first with their change
  counts; mark a run as working, pin its replies, compare two runs, and see
  what changed since the newest run marked working, never a guessed one.
  *Ask AI about this* is offered only when the chat is on, agreed and has a
  provider ready, and never to a remote provider in a local-only workspace.
- **The timeline chooses the run for the intent and what-if panels**, instead
  of always the newest. A run that cannot be modelled for what-if says why,
  and asking about it is turned off.
- **Each run on the timeline shows the intents whose verdict changed** against
  the run before it: pass to fail, fail to pass, or to not judged. Clicking one
  opens the intent panel on that run with the change in view. Verdicts are
  worked out when shown from the runs as kept; no device is asked, a run that
  cannot be checked shows no change and says why, and not judged is never
  shown as a pass.
- **A firewall's policy in one model.** Rules are read from ASA, FortiOS and
  PAN-OS into one form, in the order the device evaluates them, with the row
  each came from; settings with no place on another vendor, such as a
  FortiGate's security profiles, are kept as written, and what has no form
  elsewhere is said rule by rule.
- **Migrate a firewall's policy to ASA, FortiOS, PAN-OS or Juniper SRX.**
  Under your map of zones and interfaces, a policy read from a run is written
  as configuration text for you to review, never sent or proposed to a
  device, and said to be untested on one. Each rule is translated whole or
  listed as not mapped with its reason, every assumption is listed with the
  rules it concerns, and an equivalence check runs every flow class through
  the source and the translation and lists each difference.
- **PAN-OS objects and zones are read.** Address, address-group, service and
  service-group objects and zones come from the running configuration, so
  rules that name them are decided instead of left undetermined; objects are
  told apart by kind, name and scope (shared or a vsys). A service with no
  port or protocol is left unresolved rather than read as every port, and a
  rule entry that is a single name is no longer read as an application. The
  reader is built from Palo Alto Networks' documentation and has not yet met
  a firewall.
- **Firepower Threat Defense is collected as an FTD.** Its bare `>` prompt and
  its pager are recognised whether the run fingerprints it, starts from a hint
  or checks it live, and a command it refuses is kept as refused, not as an
  answer. A hardware FTD (Firepower 1000, 2100 and 3100) is now sent to its
  FMC for its policy, NAT and objects, as a virtual one already was. Every
  command sent to an FTD is on the read-only list.
- **FMC objects and ports are read correctly.** A port object read from an
  FMC is a service, no longer an address with nothing in it, so a rule naming
  a port group with a range in it is decided. A rule's source ports are
  matched by the flow's protocol first, so a TCP flow is no longer left
  undetermined at a rule whose only source port is UDP.
- **Model a failure.** For a device or link taken down, see which prefixes
  lose their way, which subnets are lost, and what happens to your flows of
  interest: no path, rerouted, equal-cost paths narrowed, a firewall verdict
  changed, unchanged, or not judged and why. It is a static model over the
  collected tables: routes are not withdrawn, routing protocols and spanning
  tree are not recomputed, only collected routes are known and only the flows
  named are traced. Every result says so first. Nothing is sent to a device.
- **What a proposed change would do, before it is made.** The what-if panel
  takes a change's lines and models them on a run: static routes, VLANs,
  SVIs, trunks and access ports, shutdowns, ACL entries, ASA access lists,
  objects and NAT, FortiOS and PAN-OS policies. It shows which flows would be
  rerouted, narrowed, blocked or allowed, each citing the rows it rests on. A
  line it cannot model is listed as not modelled, and every flow the change
  might still deliver or newly allow is then shown as not judged, never as
  safe. Nothing is sent to a device. Where a gateway group's active router
  goes down, the next is chosen as HSRP and VRRP do (priority, standby,
  preempt, address owner), GLBP keeps its forwarders, and a group with every
  member down is no way through.
- **Diagnose shows its sources.** Under a finding, one line per answer gives
  the device, the command as sent and when it was answered.
- **A diagnosis on the map.** A diagnosed path is drawn leg by leg on the page
  that holds it, with the failing hop marked and degraded hops shown; click a
  hop's badge to see what it was judged on. Every other diagnosis is drawn
  too, including findings about a link, devices that were not checked and
  hops folded behind a chip. Device text is quoted, never read as markup, and
  nothing of a diagnosis is saved in the project. PDF, Markdown, the picture
  exports and Visio show what the map shows of it.
- **Incident reports.** An investigation can be written up as an incident
  report in the project's reports folder: its commands and times, the cited
  cause, the changes proposed under it and what is still unknown, built only
  from kept facts with every section redacted. It comes in an engineer's
  version and a customer's, which keeps the device names and citations but
  leaves out replies, configuration lines, ids and addresses. *Settings → AI*
  has a Report button for each approved, closed or expired investigation.
- **Verify an exported change record.** `--verify-audit` takes the ledger
  export, the key's fingerprint (`--key` and its 64 hexadecimal digits, not a
  key file) and one or more record files (`--change-record`, JSON or PDF) and
  says whether
  each file's exact bytes match a record in a chain that verifies. It
  contacts no device.

**New: the assistant's chat, the terminal and the bridge**
- **Explain selection, Explain screen and Suggest next in the terminal.** The
  chat is shown what is on the session, cleaned, with the device and lines
  named; the terminal's text is never kept in the conversation or the log
  (only the device, address, line numbers and size). Suggested commands come
  back as chips, classified for the device's platform. A read-only command
  copies as one line with control characters removed, so pasting it does not
  run it; a command Corelens could not classify copies the same way with a
  caution to check it before pressing Enter; a configuration line has no copy
  and says to type it yourself. Nothing is ever sent to a session. Lines that
  still look like a secret refuse the question. Lines are read only for the
  project the session was opened in.
- **The chat keeps working when the vault is unlocked part-way through a
  conversation.** A secret learned mid-conversation no longer ends it.
- **A New conversation button** clears the project's conversation from its
  record, after asking.
- **The marks of what an answer rests on stay with the conversation.** The
  check of what each answer rests on, made when its turn ends, is kept with
  the answer and shown again when the conversation is opened again.
- **Refused calls read as refused.** *Settings → AI → Activity* shows a call
  Corelens refused (local only, a workspace that keeps assistants out, no
  project open) as refused, not as a failure, and shows the investigation
  each call belonged to.

**New: workspaces, the ledger and privacy**
- **Workspaces on the project screen.** Projects are listed under their
  workspaces; create, rename and delete from the rail. Deleting asks first:
  how many projects go with it, an offer to save the workspace's ledger (one
  signed file holding every project's chain), what
  the deletion does not reach (shared-folder copies, backup and export folders,
  earlier exports) and the workspace's name to be typed. Moving a project asks
  first and says whose shared logins it leaves and gains.
- **The workspace switches are in Settings.** Local only and assistant
  access, set per workspace since 2.23.1, now have their own place: inside a
  project, *Settings → AI → This workspace* sets them for the project's
  workspace and says whether local only comes from this computer's switch or
  the workspace's; the start screen's *Settings → AI* lists *Each workspace*
  with both switches. This computer's local only holds every workspace on
  while it is on. The top bar shows what the open project's workspace allows.
- **A workspace's logins are sealed under a key of its own**, destroyed with
  the workspace, so a copy of them opens for nobody once it is deleted. This
  is erasure on delete, not a separation between customers: one vault
  passphrase still opens every workspace's logins, and the keychain can open
  the vault by itself. A vault from before is moved over at its next unlock.
- **Move a workspace's logins to another computer** as a file sealed under a
  passphrase of its own. Export asks for the vault's passphrase again; a wrong
  passphrase or a damaged file imports nothing and says which.
- **A documents folder per workspace.** A project reads its own workspace's
  folder, so one customer's documents are never sent to a provider while
  another customer's project is open. The folder that was set is given to
  every workspace on upgrade.
- **The welcome asks for a first workspace** (optional, with local only).
- **A project's workspace travels with it.** An export, a `.corelens` package,
  a folder export and a shared-folder copy carry the workspace's name, whether
  it was local only and whether assistants were kept out; nothing else of the
  workspace (no settings, folder, key or login). A project brought in joins a
  workspace only when you pick or name one, and the stricter setting always
  wins: a project from a local-only workspace makes the one it joins local
  only. A damaged stamp is read as the stricter one.
- **Each use of a workspace's saved login is logged** in the project of the
  job that used it, even where another project was opened meanwhile, with the
  device and time, never the secret. Deleting a workspace
  erases its logins' uses everywhere; the chain still verifies.
- **A licence works on one computer only.** *Settings → Licence* shows this
  computer's request code, with Copy and Save request file…. Send it to your
  supplier, who signs a licence for that code. A licence for another computer
  is refused, with the reason, and so is a licence issued before this version,
  which is tied to no computer: ask for a new one before updating a computer
  that is licensed. The code is a one-way hash of an identifier the operating
  system keeps (Windows: the machine GUID with the firmware's system UUID;
  macOS: the hardware UUID; Linux: the machine id, which root can set and
  clones keep). The app never sends it. The trial and the store edition are
  unchanged. A licence that lists no features covers the whole app, and the
  issuer now says so. The Windows and macOS readers have not yet run on those
  systems.
- **An Audit page in Settings** for the application, a workspace and a
  project: records listed newest first, filtered by kind, device and time,
  verified for the scope shown (Verify has moved here from *Settings → AI*),
  and exported as JSON lines or CSV. A
  workspace's ledger exports as one signed file that verifies offline, with
  other workspaces' names replaced.
- **Forward a project's ledger to your syslog server.** Off until you turn it
  on, per project, on the project's *Audit* page in Settings. From then on each record the
  ledger gains is sent once to the one server you name, as an RFC 5424
  message over TLS, TCP or UDP, holding the record as kept: its fields, its
  hashes and its body, which was redacted when it was written. The
  application's own chain is never sent. Over TLS the server's certificate
  and name are always checked, against the system's trusted certificates and
  an optional CA you paste; there is no setting to turn that off, and a pasted
  private key is refused. Over TCP or TLS, records wait in the ledger while
  the server cannot be reached and are sent when it is back; a record sent in
  the instant the server closes the connection can still be lost, and one can
  arrive twice. Over UDP there is no acknowledgement: a record sent while the
  server is down is lost. Each record carries its number and the previous
  hash, so a gap or a repeat shows, and an export of the ledger fills a gap. A
  record longer than 64 KB (8 KB over UDP) is sent without its content, its
  hashes kept. Forwarding cannot be turned on
  while local only is on for the project's workspace or this computer, local
  only coming on turns it off, and nothing written while local only was on is
  ever sent.
- **More is in the ledger.** A crawl, collection, backup or live path check
  is recorded before the first device is dialled and again when it ends; so
  are questions to one device, each use of a saved login, an SNMP-triggered
  configuration backup and the refusals the `--mcp` proxy gives. An action
  that cannot be recorded does not start. A periodic SNMP check's login use is
  recorded once per hourly roll-up, not at each use, and interactive terminal
  sessions are still not recorded.

**New: the diagram**
- **Layered (ELK)**, a new choice under Arrange beside Arrange by layer. It
  keeps the same tiers, internet down to access, and orders each tier to
  cross fewer links: on a three-building campus of 70 devices and 104 links
  it crosses 92 where Arrange by layer crosses 116. Where ELK's own order
  would cross more, it runs once more keeping Arrange by layer's order in each
  tier and uses the better result; where Arrange by layer would still cross
  fewer, the status line says so. Uplinks leave
  from the top and downlinks from the bottom where ports are named, and drawn
  sections stay boxes with their devices inside. Locked devices, devices
  moved by hand and locked sections never move, and a selection is placed
  clear of the devices around it. It runs in the background with Stop, which
  moves nothing, and a 60-second limit; each run is one undo step. Pages of
  more than 5,000 devices are refused with a message. Corelens's own link
  routing is unchanged.
- **Resize and restyle several shapes at once.** With several shapes
  selected, the inspector sets Width and Height for all, Smaller and Larger
  by a quarter, and Same size as one of them. Each keeps its centre (with
  grid snap, its top-left corner on the grid), symbols stay square, and
  locked shapes keep their size and are counted in the status line. Font,
  size and colour change a device's name and a note's text alike; bold,
  italic, alignment and name background apply to devices. A value the
  selection disagrees on shows as Mixed. Each change is one undo step.
- **Fonts.** Default, Sans, Serif and Monospace, which are installed on
  Windows and Mac and known to Visio; link labels get the same list. SVG, PNG,
  PDF (serif text now in a serif face), draw.io and Visio carry the fonts and
  sizes, and Visio now styles names and notes.
- **Copy style and Paste style.** From a shape's menu, then Paste style or
  Paste style and size on a selection.
- **Links start anywhere on the ring, and either end can be grabbed** without
  selecting the link first.
- **Three or more parallel links between two devices fold into one "N links"
  line.** Port-channels, ends on named ports, a selected link and the links a
  diagnosis is about are never folded. Off on existing pages, on for new
  ones.
- **Link labels keep off devices, names, other labels and lines.**
- **The Visio export glues links to the boxes Visio draws**, so a link to a
  diamond, circle or cloud no longer ends off the shape or inside it, and PNG,
  SVG and PDF exports take in a diamond's tips.
- **Imported icons are devices in their own right, with classes.** A vendor's
  icon set can be brought in and one icon applied to every device of a type;
  no vendor artwork ships. Pictures are limited to 4096 pixels a side,
  whatever their header claims.
- **Visio stencils become icons on Windows**, as on Mac and Linux, with
  nothing to install, and stencil packs inside zip files are read too (nested
  two levels, with limits on entry size, total size and number of entries;
  entries that try to leave the archive are refused; PNG, JPEG and GIF load
  as icons as well). Many vendor stencils keep their artwork as an embedded
  metafile (EMF or WMF), which used to come out blank: Windows now draws each
  into a transparent PNG of 256 px on its long side. The converter ships in
  the installer (about 10 MB more to download). The panel gives a short list
  (stencils converted, zips opened, files skipped as not shape formats), keeps
  failures in a fold with their reasons, shows progress with Stop, and holds
  up to 12,000 icons. The Windows converter and the metafile drawing have
  been run under Wine on Linux, not yet on Windows itself.
- **Large pages hitch much less.** On a page of 500 devices and 2,000 links,
  the worst frame when a device is grabbed or dragged is about half as long,
  and the worst frame when zooming past 120% or 40% is less than half what it
  was (on the heavier test page, with labels and monitoring, 283 ms down to
  117 ms; some frames there are still slower than we aim for): the close and
  far styles apply just after a zoom gesture ends rather
  than in the middle of it. Only the links with an end on a moved device are
  worked out again during a drag. With monitoring on, the dots already
  painted move with the drawing while you pan or zoom instead of being drawn
  again every frame; health colours and statuses keep updating. An empty
  filter in the dock no longer makes the canvas redraw on every edit and
  monitoring result.

**What looks different**
- **Link ends are spread apart.** Hand-placed ends that sat on top of each
  other no longer overlap, so some existing drawings change.
- **Links meet the drawn outline.** Links to circles, diamonds and clouds
  end on the outline rather than the bounding box, and curves leave along
  the outline's normal. Some existing drawings change slightly.
- **Parallel links fold on new pages.** Three or more links between the same
  two devices show as one "N links" line on a page made in this version;
  existing pages keep every link drawn until *Fold parallel links* is
  chosen.
- **A licence must be issued for this computer.** A licence from before this
  version is refused; send the request code from *Settings → Licence* and
  load the new licence before updating a licensed computer.
- **The monitor table shows at most 100 rows around the selected device** in
  an open branch, with *Show 100 earlier* and *Show 100 more*.
- Device connection dots and the glow along live links are drawn differently
  so large pages pan and zoom faster (about half the time spent compositing a
  frame of a pan on 500 devices and 2,000 links). They look the same.

**Changed: installing and the public page**
- The user guide, the Windows and Mac installation guides and the security
  overview are published beside the privacy text, licence, notices and these
  release notes, after a check that none names a real address, host or
  internal document. The guide now covers workspaces, the logins a workspace
  shares and forwarding the ledger to a syslog server, and the security
  overview matches the commercial licence.
- **An offline Windows installer** with the WebView2 runtime bundled can be
  built for machines with no network. (Not yet tried on a machine with no
  network.)
- **Crash reports can be resolved to source lines.** Release builds keep line
  tables in a separate symbol file and carry no build machine path, home
  folder or account name; a release build no longer falls back to a
  development checkout. The symbol files stay on the publisher's build
  machine, so only the publisher can resolve a report. (Symbolising a real Windows PDB
  or macOS dSYM, and the PDB's size, have not yet been checked on those
  systems.)
- The layered arrangement uses elkjs 0.12.1 under the Eclipse Public License
  2.0; its full text and where to get its source are in the third-party
  notices.
- The Windows stencil converter brings libvisio and librevenge (MPL-2.0),
  libiconv (LGPL-2.1), ICU (Unicode-3.0), libxml2 and winpthreads (MIT), zlib
  (Zlib) and the GCC runtime (GPL-3.0 with the GCC Runtime Library
  Exception); each one's full text and where to get its source are in the
  third-party notices.
- Updated `tokio` to 1.54.1 and `pin-project-lite` to 0.2.19.

**Fixed**
- **A chat question's context is redacted before it is cut to length**, so a
  login or keyword secret straddling the cut can no longer reach the provider
  with its first half. The same order now holds for the answer kept under
  *Show last request*, a provider's error message and the log line of a failed
  turn.
- **A change whose verify command is PAN-OS's whole running configuration** is
  compared on the whole reply, not only its objects.
- **A device reply holding NaN, Infinity, an out-of-range number, a lone
  surrogate or very deep nesting** is a parse error at once, instead of making
  a run wait 60 seconds.
- **Saving no longer redraws the whole window.** An autosave landing during a
  drag made large pages stutter.
- **The chat no longer ends with "the block is bound to a different
  conversation."** Thinking is sent back under the conversation it was
  written in, also after a terminal question or a secret learned mid-way.
- **Commands run from configuration mode are refused** on ASA, EOS, NX-OS and
  AOS-CX (copy, write, reload, erase and the like, however abbreviated), so a
  save or a configuration merge cannot pass the separate save approval.
- **A rollback that cannot check a secret** says so instead of saying the
  configuration is as it was.
- **PAN-OS:** a commit that gets no answer is recorded as perhaps committed,
  with nothing reverted or sent after it, not as nothing committed.
- **FortiGates with virtual domains** have their save mode read from where it
  is, so a unit in revert mode is no longer taken for one that saves every
  change.
- **Exporting a workspace's logins** is logged only once the file is written;
  cancelling the save dialog logs nothing.
- **Agreeing to the chat in a local-only workspace** no longer replaces the
  application's agreement; a call dropped because local only was turned on
  mid-call is explained in the chat's own words.
- **A login to IOS XR** no longer waits at its prompt where the route
  processor is shown in front of the hostname.
- **An interface address written with its prefix length** (NX-OS, EOS) is
  recognised as the management address, so shutting the interface that
  carries it is held back.

## 2.23.1 — 2026-12-04

A change now shows what it reaches before you approve it, checks the
neighbours afterwards and sizes the device's own commit timer from its checks.
A held change opens its dialog with Roll back now and Keep, and rollback is
planned and approved like any other change. Local-only and assistant access
are set per workspace, the vault keeps logins for a whole workspace, the chat
cites evidence it can open, and a collection run becomes an as-built report.

**New: a change's reach**
- **The approval dialog shows what a change reaches.** It names the
  collection run the change was worked out from and whether the run's copy of
  the device differs from what Corelens holds now, lists every device
  Corelens will log in to with the address it will use, and says where a part
  of the reach is unknown.
- **The change's class is raised** for a reach beyond the device it names and
  for a reach Corelens cannot work out, so it is approved at the stricter
  level.
- **Neighbours are checked after a change.** They are read after approval, at
  the addresses in the diagram only, and a regression on one of them holds the
  change. A neighbour that cannot be read before the push stops the push.

**New: the commit timer and the checks**
- **The device's commit timer is sized before approval.** It is worked out
  from the checks and neighbour reads, fixed for the approval, and read from
  the device again right before the change is confirmed.
- **The approval dialog lists the checks.** For each device it shows what is
  read right before the push and again after it, each command rated, and the
  tables compared. A change that is held opens the dialog by itself with
  *Roll back now* and *Keep*.
- **Each platform's safety net is data**, not code: how a device holds an
  unconfirmed change is described per platform.

**Changed: rollback**
- **Plan rollback replaces the direct rollback.** A rollback is planned in the
  window, for a change of the open project, and approved like any other
  proposal; planning reads nothing from the device and sends nothing to it.
  A rollback of a held change is offered on that change's device.

**New: privacy per workspace**
- **Local only is set per workspace.** It holds while this computer's switch
  or the open project's workspace's switch is on; on the start screen only
  this computer's counts. While it is on, the chat runs on Ollama on this
  computer whatever provider is chosen.
- **Assistants are allowed per workspace.** Every call over the assistant
  bridge is refused while the open project's workspace has not allowed it, and
  the bridge is off where nothing has been set. Workspaces that existed before
  this version are told of the new setting and keep assistants out until it is
  chosen.
- **A call is held to one reading of these settings.** If the project, the
  workspace, local-only or the bridge permission changes while a call is
  running, its answer is dropped.
- **The vault keeps workspace logins.** A login can be saved for one project
  or for every project of its workspace, and the vault can export them.
- **A security overview** says what leaves the computer, what is removed
  first and what the ledger cannot show. The guide and privacy text describe
  the welcome, tours, licence, ledger and crash and problem reports.

**New: evidence and as-built reports**
- **The chat cites evidence it can open.** Answers carry evidence handles and
  say how much of the question the evidence covers; the assistant can open
  a handle with `get_evidence`. Redaction is applied per section.
- **A collection run becomes an as-built report**, as PDF and workbook, with
  the run's inventory, addressing, a configuration summary and citations.
  Where citations are left out, each row carries its sources instead.
- **An optional summary written by a model.** It is labelled as such and must
  be ticked as read before the report can go out to a customer. The tick
  belongs to the summary it was given beside.
- **Audit rows name their investigation.** A command or diagnosis run under an
  approved investigation, the proposal that asked for it and its closing are
  written with that investigation. A diagnosis outside an investigation's
  devices or budget belongs to none.

**Fixed**
- **Another administrator's commit timer** started between Corelens's reads is
  no longer taken as its own; a timer is confirmed only where it is the
  change's.
- **Junos commits are named by the change**, so the confirm is matched to the
  right commit.
- **Neighbours are never dialled by name.** Only the addresses in the diagram
  are used.
- **Data the run never read is not treated as empty.** A table that was not
  collected no longer reads as proof that nothing depends on a line.
- **An unknown flow raises the class** instead of passing as safe, and a
  rollback made from reverse lines keeps its change's reach.
- **A keep whose confirm fails** records what the device holds, read straight
  afterwards, instead of saying it will roll back by itself.
- **The as-built summary is held to its own project.** It follows that
  project's local-only setting and is refused while the licence is read-only.
- **The status of a change is answered only in its own project**, so an id an
  assistant kept from another project finds nothing.
- **A tool's failure in the chat is shown as a failure**, not as an answer.

## 2.23.0 — 2026-12-04

A commercial licence with a 14-day trial, workspaces for customers, a
tamper-evident record of every change the app sends, changes that are checked
before and after and rolled back by approval, a Diagnose that follows the
path your traffic takes and asks only what it needs, a local-only mode for the
assistant, and a much faster canvas.

**Changed: the licence**
- **Corelens Desktop AI is commercial software**, licensed by Ritaj LLC
  under the end-user licence in `LICENSE`, not sold, and no longer free to
  pass on. Without a licence file it runs as a 14-day trial; a licence file
  is loaded under *Settings → Licence* and checked on the computer, with no
  network call. A warning appears 14 days before it ends. When the trial or
  the licence ends it becomes read-only: no collection, no AI and no
  changes, and nothing is hidden or deleted; your data stays readable and
  can be exported. Its identifier in the package files is now
  `LicenseRef-Ritaj-Commercial`. The Mac App Store edition is not offered
  under this licence for now.
- **Live path checks follow the licence's read-only state**, like every
  other thing that reaches the network.

**New: workspaces**
- **A workspace holds one customer's projects.** Existing projects are
  gathered into workspaces by their customer on first start.
- **Workspace settings and logins.** A workspace carries its own settings
  and its own saved logins, so a customer's credentials are not offered to
  another customer's devices.
- **Deleting a project no longer leaves its saved Diagnose patterns
  behind.**

**New: a welcome, a first-crawl tour and what's new**
- **A welcome on first start.** The update check stays off unless you tick
  it there.
- **A tour of your first crawl**, and a short *What's new* shown once after an
  update.
- **A list of every host the app can contact**, with the reason for each.
- **User guides** for the assistant, local-only mode, the bridge, Diagnose,
  getting started, troubleshooting and installing for an organization.

**New: diagnostics you can send, and nothing uploaded**
- **A crash is written down on this computer.** A failure, including one at
  start-up, leaves a cleaned report, the latest 20 kept. A banner offers the
  problem report the next time the app starts.
- **Errors in the window reach the log**, cleaned and rate-limited.
- **Export diagnostic bundle** collects the logs, crash reports, system and
  settings into one file you can preview before saving. Addresses and secrets
  are masked. Nothing is ever uploaded; you send the file if you choose to.
- **Export activity.** The assistant's activity and the credential-use log
  export as JSON lines or CSV, with secrets removed and spreadsheet formulas
  neutralised.

**New: the assistant's chat**
- **Local only (Settings → AI).** Nothing is sent to Anthropic, OpenAI or
  Snowflake, nor to an Ollama at another address. Every request to a model is
  built through one check, so the chat, the model lists and the connection
  test are all held to it. The AI bridge is switched off too, and an
  assistant's `--mcp` proxy refuses every call while it is on. Turning it on
  or off is written to the AI audit log.
- **Prompt caching and cost.** Requests to Anthropic use its prompt cache.
  The chat shows the tokens read from the cache, and the cost of each answer
  and of the conversation at Anthropic's list prices. A model on this
  computer costs nothing; a price that is not known is shown as not known,
  never guessed.
- **Cost per investigation.** An assistant contacts devices only inside an
  investigation you approved: the devices, a command budget and a time
  limit are shown in a dialog and nothing is sent until you approve.
  Each investigation shows what it cost, and whether its provider bills
  it outside Corelens.
- **Terminal sessions know their device.** A session keeps its last 400
  lines, cleaned, in memory only, and never written down.
- **The chat says AI answers can be wrong.**

**New: Diagnose**
- **It follows the path the network takes.** Between two ends it asks the
  routing hops and the switches after them, in order, with the ports they
  enter and leave by, and every equal-cost branch. Without a collection run
  it follows the drawn links and says so.
- **It asks only what it needs.** After the quick checks it picks the
  cheapest check that separates the open hypotheses, asks it, updates, and
  repeats, until a cause is named or it says what remains unknown. *How it
  went* shows each choice.
- **It reads your complaint.** Synonyms, word forms and negations are
  understood, and a complaint that names nothing on the network matches no
  playbook.
- **Domain specialists.** Nine specialists, from switching to wireless, can
  be called on alone (*Focus on*), and the report says what each looked at.
- **A command budget** per device, and a preview of what will be asked.
- **Known issues** from 16 vendor advisories for IOS XE, FortiOS and
  PAN-OS, matched on each device's own software version.
- **Seen before.** A verified fix can be kept as a pattern, and a later
  complaint of the same kind favours that cause. Another customer's project
  sees only the kind of cause.
- **Evidence per hop**, with the time each answer came, degraded hops marked
  and every equal-cost path followed. Cross-device findings cite every
  device.
- **What changed since it last worked.** Runs can be marked as working and
  pinned, compared table by table, and read by Diagnose.
- **Scored on 35 simulated faults** across seven simulated networks, every
  one named and no alarm on a healthy network.

**New: the changes you send**
- **Baseline and post-checks.** A change is confirmed only when nothing
  unexpected moved. A change with no planned checks is not judged clean.
- **Roll back and Keep are proposals you approve**, each with one method
  and a preview of the lines. A refused line no longer leads to a forced
  replace.
- **Blast radius and path what-if.** What depends on a touched object, with
  a citation for each, and the flows you care about re-traced with the
  change, including layer-2 cuts.
- **Every high-risk change asks for the device's name to be typed.**
- **A tamper-evident ledger.** Every command a change sends and every
  decision on it is written first to a hash-chained record, one chain per
  project, with signed checkpoints. *Verify* checks it in Settings, or
  offline on an exported copy. Retention and project deletion leave
  declared, signed gaps.

**New: what the crawl reads**
- **FortiGate policy and objects** over SSH.
- **PAN-OS over SSH and its XML API:** forwarding table, routing interfaces,
  HA, VPN tunnels and SAs, policy-based forwarding, VLANs, IKE, OSPF
  neighbours and BGP peers, with the capabilities read from the running
  configuration in whichever format it prints.
- **IOS IPsec** (`show crypto isakmp sa`, `ikev2 sa`) in the same tunnel
  table as FortiGate and ASA.
- **Access lists and bindings:** IPv6 lists, bindings on interfaces, ports,
  vty lines and NTP, and lists on NX-OS, EOS and Junos filters.
- **RADIUS and TACACS+ servers**, with their state on NX-OS.
- **GLBP, StackWise Virtual and a Junos switch's chassis** read properly.
- **Cables where neighbour protocols are off or partial:** port IDs are
  looked up on the far device, spanning tree, LACP partners, FortiGate HA
  heartbeats and forwarding tables draw them, and links can come from
  interface descriptions or be entered by hand. Most of these readers are
  built from vendor documentation and say so until a capture replaces them.

**Changed: the canvas is faster**
- **Dragging redraws only the flow**, pressing and releasing are cheap, and
  zoom and pan cost only the transform. Every link draws its labels into one
  shared layer.
- **A folded site no longer fills the history.** Sizes measured for a
  folded box were written into the project dozens of times a second, and a
  section dragged around it took 11 undo steps.
- **Visio export writes a complete package.** Devices are masters of their
  own type, connectors are glued to connection points and follow when a
  device moves, and what you see on screen is what is sent.
- **React Flow's credit** is shown on the canvas, and its link opens outside
  the app.

**Changed: the assistant's tools are held to the read list**
- **A change's verify commands** are held to the platform's read list, with
  aliases checked and ping and traceroute accepted only in the form
  Corelens writes.
- **Commands are sent only as printable ASCII, one at a time.** A `;` is
  refused.

**Fixed**
- **Debug log on, crawling a device without CDP.** A Junos, Aruba CX,
  Cumulus or similar device made the app panic when the debug log was on.
- **A timer's read-back only reads.** When a confirm timer ran out, Corelens
  could roll back or commit on its own. It now only reads the timer, and
  Keep and Roll back act only on Corelens's own timer.
- **A device waiting on its confirm timer takes no other change or save**,
  and a save writes only what its proposal showed.
- **A change is made only on a platform Corelens has a procedure for.** IOS
  XR and small-business Cisco switches were taken for IOS.
- **A change is pushed only after the copy kept before it exists.** A full
  flash or a refused checkpoint stops the push.
- **A configuration that cannot be read is not taken as unchanged**, and
  secrets in a diff preview are masked.
- **A confirm is never sent when its records failed to write**, and a project
  cannot be deleted while its change is in flight.
- **Junos replies** are readable again past the closing banner; LLDP and
  interface fields have their columns; a CDP neighbour's software version is
  no longer stored as its port.
- **LLDP no longer fills the routing-neighbour table**, and the two firewalls
  of an HA pair are two devices.

## 2.22.16 — 2026-12-02

Telnet to a device in the terminal panel, backups and show commands over
telnet, and an Anthropic key scoped to the whole organization.

**New: telnet to a device**
- **Right-click a device and choose *Telnet to this device*.** The session
  opens in the terminal panel beside your SSH sessions, its tab marked
  *telnet*. It is typed into, logged, kept alive and reopened with Enter
  like any other.
- **It logs in with the device's saved login, or the project's.** Only that
  login is tried: trying others would send more passwords in clear text.
- **A device with no saved login is opened anyway.** Its own *Username:*
  and *Password:* questions are on the screen for you to answer, which is
  how a device with only a line password is reached.
- **The device is told the window's size**, where it asks, so long output
  wraps to the terminal.
- **Everything typed, the password included, crosses the network
  unencrypted**, and the status line says so each time.

**New: backups and show commands over telnet**
- **The backup form has *Reach devices over*.** The choices are *SSH only*
  (the default), *SSH, then telnet if nothing answers* and *Telnet only*.
  The configurations, the show commands and the device's tables are taken
  and checked as they are over SSH.
- **Telnet is never tried after a rejected password**, and the form says
  plainly what telnet costs while it is chosen.

**New: a Workspace ID for Anthropic**
- **An Anthropic key scoped to the whole organization now works.** Fill in
  *Workspace ID* under Anthropic in Settings → AI → AI providers. A key
  scoped to one workspace needs nothing more.
- **The error says what to do.** When Anthropic refuses a request for want
  of a workspace, or the Workspace ID is wrong, the message names the field
  and where to find the ID.

**Fixed**
- ***SSH, then telnet if nothing answers* tries telnet where SSH is
  refused.** It used to try telnet only where SSH timed out. A device that
  refused the connection outright was reported as an SSH error and never
  tried over telnet, in a crawl as in a backup.

## 2.22.15 — 2026-12-01

The AI features ask before a question goes to a provider, a copy can
update itself again without its installer being open to the public, and
the licence says which copy is free and which is sold.

**Install this one by hand.** It is the first that can fetch its own
updates. A 2.22.14 copy is offered it and cannot download it; a copy older
than that is not told of it at all.

**New: you are asked before a question goes to an AI provider**
- **Turning the chat on asks first.** The question names the provider, or
  the address for a compatible server, an Ollama on another machine or a
  Snowflake account, and says what a question carries and what is removed
  first. Nothing is turned on until you agree.
- **Another provider is asked about again.** Choosing another provider
  while the chat is on asks before it is chosen. After a provider's address
  has changed, the next question asks first.
- **A question goes only where you agreed.** What you agreed to is kept as
  the provider and its address. While what is chosen is not what you agreed
  to, a question is refused and nothing is sent.
- **If your chat is already on, you are asked once**, at your next
  question.
- **Letting AI assistants use Corelens asks once**, saying what an
  assistant is given and that it passes that on to its own provider.
  Assistants that are already switched on stay on.
- ***Test connection* and *Refresh models* are not asked about.** Pressed
  while the chat is on, they go to the address set for that provider and
  carry its key, and nothing of your project or your conversation.

**Fixed**
- **A question for an Ollama on this computer goes to this computer.**
  Where the machine has an HTTP proxy set, the request was handed to that
  proxy, in clear. Requests to this computer's own addresses now go past
  every proxy; others take the system's proxy as before.
- **The providers' list says where Ollama is**: on this computer only
  while its address is, on another machine otherwise.
- **A dialog keeps the keyboard.** While a question, About, the change
  approval, Import, the report dialog or a confirmation on the start screen
  is open, Tab and Shift+Tab go round what is in it. They used to reach the
  fields behind it, which could be changed while it was open. In the
  command palette Tab now stays in its search field. The keyboard shortcut
  list and a device's Traceroute card are not among these: the diagram's
  own keys keep working under them.
- **A converter that is installed is found on a Mac and on Windows.**
  Importing EMF, WMF or Visio stencils starts LibreOffice or libvisio's
  tools. They were asked for by name alone, which finds nothing for an
  application opened from Finder, nor on Windows after LibreOffice's own
  installer; they are now also looked for where they are installed. The
  message for a missing one says what to install on that system, and that
  libvisio's tools are not offered for Windows. This is not yet seen on a
  Mac or on Windows.

**Changed: the licence**
- **One licence for two copies.** The copy the publisher gives out is free
  and may be passed on unchanged, as before. The licence now also covers an
  edition sold on the Mac App Store, which is not released: it is sold
  under Apple's standard agreement and is not to be passed on. Neither has
  a licence key, an activation or a registration. *About* says which copy
  you have.

**New: a copy can update itself again**
- **Check for updates finds the next release, and Install and restart
  installs it.** The update address, `updates.ritajit.com`, says which
  release is newest. The installers themselves are not open to the public:
  they are kept where only a copy of Corelens can fetch them, and this
  release carries a read-only pass for that, shown only when an update is
  downloaded. The signature is checked before anything is installed, as
  before.
- **If a download is refused**, the message says so and to ask the
  publisher for the installer. That is what a copy is told once its pass
  has ended. A 2.22.14 copy is offered this release too and cannot
  download it; there the message reads as if the update address could not
  be reached.
- **The publisher's page has the release notes**, beside the licence, the
  third-party notices and the privacy policy, and the line under *Updates*
  says so.

## 2.22.14 — 2026-11-30

Secrets that FortiOS writes under other words are removed before a
configuration is kept or sent to an AI provider, what a model wrote into a
tool call is redacted like everything else, and the update check and the
application's links move to the publisher's own addresses. Each fault was
reproduced by a test before it was fixed.

**Install this one by hand.** A copy installed before this release cannot
find it: its update check asks an address that no longer answers.

**Fixed: what is removed before a configuration is kept or sent**
- **A FortiOS SNMP community.** FortiOS writes a community as the name of
  its entry: `set name` under `config system snmp community`. It stayed in
  a backup and could reach an AI provider. It is removed there, and a
  `set name` anywhere else is left alone.
- **FortiOS keys under seven other words**: an SNMPv3 user's two passwords
  (`auth-pwd`, `priv-pwd`), a manual IPsec key's two halves (`authkey`,
  `enckey`), an OSPF interface's key (`authentication-key`, `md5-key`) and
  a key chain's string (`key-string`). These rules are written from
  Fortinet's command reference, not from a captured device.
- **What a model wrote into a tool call.** A conversation goes back to the
  provider whole at every question, and to another provider after you
  change provider. The arguments of the calls in it, such as the commands
  of a change the model proposed, now pass the same removal as everything
  else. A provider's own blocks cannot be edited, so where the removal
  would change one, that message is sent in its plain form instead.

**Fixed: what the application says the AI features send**
- **Your documents.** Settings and the guides said that only the sections
  a search returns are sent. A model can also read a document, whole or in
  part, and list the documents' names; they say so now.
- **Ollama.** The chat guide said that with Ollama nothing leaves the
  computer. That holds while Ollama's address is this computer, which it
  is unless you change it.
- **A proposed change.** The approval dialog and the guides said nothing
  is sent to a device until you approve. Corelens logs in and reads the
  running configuration first, to show you what would change; it is the
  configuration commands that wait for you.

**Fixed**
- **The bridge for AI assistants where the data folder's path is long.**
  On a Mac or Linux the bridge is a Unix socket, whose name may be 103
  bytes at most. With a data folder deeper than that, no assistant could
  connect. The socket is then kept in a short folder of your account's
  own, and both sides find it from the data folder.

**Changed: where the application asks and links**
- **The update check asks `updates.ritajit.com`**, the publisher's update
  address, where it asked GitHub. As before it asks only when you press
  *Check for updates*, or at start if you turned that on. Nothing is
  published at that address yet: until it is, the check says the address
  could not be reached, and a new version comes from the publisher.
- **The publisher's page is
  `github.com/Ritaj-LLC/corelens-desktop-ai-public`.** *About*, the
  licence and the privacy policy's contact name it. The licence, the
  third-party notices and the privacy policy are there.
- **The licence no longer says the source code is published.** It is not.
  The terms are otherwise the same.
- **The privacy policy names the update check as the one request that
  reaches the publisher**, and says what it carries: this computer's
  address and the updater's name, as any request to a web server does.

## 2.22.13 — 2026-11-30

On a Mac the application now sends its own pings and traceroutes, the
publisher is Ritaj LLC, and there is a privacy policy that says what the
AI features send. One security update to the SSH key exchange.

**Changed: on a Mac**
- **A ping and a traceroute are sent by the application itself.** It used
  to start the system's `ping` and `traceroute` for each one. Those are
  still used where macOS refuses the application's own socket. Results
  read the same.
- **An address on your own subnet that nothing answers for is
  "Destination unreachable".** macOS reports it as "Host is down", which
  is an address out of reach and not a refusal to send.
- **Looking a name up is inside the check's timeout.** A check of a host
  name ends when its timeout does, also where the resolver never answers.
- **A trace of a name nobody knows says so**, as "Host name could not be
  resolved".
- **macOS says why the application asks for the local network** when it
  asks: to reach the devices you point it at. Refusing stops discovery
  and checks of devices on your local network, and nothing else.

**Security**
- **The SSH key exchange's `curve25519-dalek` moves to 5.1.0**, which
  fixes a wrong result from scalar multiplication on processors with
  AVX-512.
- **The installed program carries no source map and no debug
  information**, and the build stops if either is found in what it is
  about to ship.

**Changed: who publishes it**
- **The publisher is Ritaj LLC**: in the licence, in *About*, and as the
  installer's publisher and copyright. The licence's terms are the same:
  free to use and to pass on unchanged, never for a fee. Its identifier
  in the package files is now `LicenseRef-Ritaj-Free-Proprietary`.

**New**
- **A privacy policy, `docs/PRIVACY.md`.** Corelens collects nothing and
  nothing goes to the publisher. It says what stays on your computer,
  what the application sends and only when you ask, and for the AI
  features: which provider a question goes to, what a question carries,
  what the tools can read, what is removed first and what is not.
- **The database gains one table (schema 14), empty in this download.**
  It is where an edition that runs inside the Mac App Store's sandbox
  keeps the folders you pick, so that it can open them again after a
  restart. That edition is not released.

## 2.22.12 — 2026-11-29

An exported diagram now shows what the screen shows, and what is written
on a link can be read wherever it is. Each fault was reproduced by a test
before it was fixed.

**Fixed: exported diagrams**

This is every export of a diagram: SVG, PNG, PDF, the offline HTML page
and the diagram pages of the PDF report.

- **A note's text is whole.** Each line was cut to the note's width with
  "…", so a note of sentences lost most of what it said. It is wrapped to
  the note as the note wraps it on the canvas, bullets and numbers with
  their text hanging beside them. A note too small for its text shows
  what fits and marks that there is more.
- **A device's name is on as many lines as the canvas writes it on.** A
  name with its AS number or its role after it was cut to one line.
- **What is written on a link is text, not a box.** Each label was an
  opaque box with a border: two near each other hid one another, and a
  long one was a bar across the drawing. Labels and port names are now
  written as the canvas writes them, with a halo that cuts the line
  behind the letters, and every label is drawn over every line.
- **A label or a port's name you dragged along its link is exported where
  you put it.** It went back to its resting place.
- **Text written straight on a line is exported.** None of it was.

**Changed: link labels**
- **Line breaks in a label are lines.** In the inspector's *Centre label*
  box, Enter starts another line, and each line is written under the
  last, centred on the link, on the canvas and in every export. A label
  that already held line breaks (one drawn by a tool, a clause to a line)
  used to be run together into a single line as long as the page. A label
  of one line is exactly as it was.
- **Two labels that would be written on one another are set apart.** The
  later one goes on the nearest free line of space, under or over, by the
  same rule on the canvas and in exports. A label you have dragged stays
  where you put it, and the others keep off it.

**macOS**
- Where Apple has not answered within a quarter of an hour of the build,
  the app is packaged from what was already built, signed with the
  Developer ID and not notarized, and the build says whether it is the
  same program Apple was sent. If it is, a Mac that is online finds it
  notarized from the moment Apple accepts it. `docs/INSTALL-MACOS.md` says
  how to tell which you have.

## 2.22.11 — 2026-11-29

Found by reading the rest of the app for faults: what is collected from
devices and the path through it, import and export, terminals and Meraki,
the changes the AI proposes, the address register and racks, the path
tools, the window itself, and what the app says it does and did not. Each
was reproduced by a test before it was fixed. With this release every part
of the app has been read once.

**Fixed: safety**
- **"Are you sure?" is asked.** In the installed application, removing a
  rack, a site or tenant in use, or a custom field went ahead with no
  question: the question was put to the engine, which answers later, and
  the answer was read at once as yes. Each is now asked in the window's
  own dialog, as is deleting a saved login and clearing the AI's record.
- **Roll back works for a change that altered only a password, key or
  community.** It said "Already as it was" and sent nothing.
- **A change that takes away the management interface asks for the
  device's name however it is written**: `no interface vlan 10`, `default
  interface`, a shortened keyword, a range or list that holds it, the
  interface a sub-interface rides on, the management VLAN inside a list.
- **More secrets are removed before a configuration is kept**: a
  password, secret or key that is not the first word of its line (`ppp
  chap password 0`, `ip ftp password 7`, `crypto isakmp key 0 … address`),
  an IS-IS password, a group's key, a MACsec key, an IOS XR interface key,
  a FortiGate's private key whole, and what a show command prints of a key
  chain or an SNMP community.
- **A login that lands after its tab or its project was closed is ended.**
  It stayed logged in with no tab.
- **A right-click paste goes into an open session only**, each line ended
  by one Enter, as a keyboard paste does.
- An identifier that is not one line is refused before anything is sent to
  Meraki, and a name that begins with `=` in the path's CSV is kept from
  being run as a formula.

**Changed: what you will notice**
- **The PDF report's results come from what was recorded.** They were the
  last 120 samples of the session in progress: a report made after Stop
  read "Not checked, Not run" throughout, and Monthly health gave 100% to
  a check that had been down for six hours two weeks before. They are now
  the last run of checks (everything kept, for Monthly health), with the
  period printed on the page and availability to two decimals.
- **The report's changes compare the last two crawls that ran to their
  end**, and say which. A crawl cut off after three devices used to report
  the rest of the network as gone.
- **What a backup says of a device without failing it** (a startup
  configuration that was skipped, SNMP given up for SSH) is listed with
  the run's results. It used to be written over at once.
- **What is reported is shown wherever you are**: a login that is missing,
  a check that could not start or an export that failed appears on the
  folded dock and along the bottom of the full screens, not only inside
  the open dock.
- **In the address register, "Hold as" is chosen from the three kinds
  there are**, a range that sits in no subnet is refused, and an import or
  an ingest is one step of undo.
- **A lifecycle table says which heading it read as which date.**
- A diff longer than is drawn says how many lines are left out and offers
  the rest; a path check that was never made says "Not checked".
- **The macOS build is signed with a Developer ID** (it was signed ad
  hoc), and notarized when Apple answers within a quarter of an hour of
  the build. `docs/INSTALL-MACOS.md` says how to tell which you have.
  macOS 11 is the oldest that can run it.

**Fixed: backups and comparisons**
- **Devices sent from a crawl's review to be backed up are backed up.**
  Those not drawn on the diagram left the Backups list as they arrived;
  the button still read "Back up 3" and a press did nothing.
- **A Nexus is no longer "changed at last backup" after every backup**,
  nor listed as changed between any two runs: the line it writes for the
  time its configuration was read is not compared. The file is kept as
  the device printed it.
- **Two devices that share a name are each compared with themselves**
  between two crawls, by serial, or by name and address.
- **A lifecycle table's end of support is read from the column that says
  so**, not from the date the end was announced.

**Fixed: terminals and Meraki**
- **A session is heard whatever the window is showing.** Output that came
  while another tab was in front was lost, and a tab went on saying "open"
  over a session that had ended.
- **A transcript holds finished lines.** A backspace, a pager erasing its
  prompt and a line drawn again are written as they ended up, and a
  transcript goes on in the same file when its session is reopened.
- Changing the font tells the device the new window size, and a character
  whose bytes arrive in two pieces is drawn whole.
- **A Meraki backup reads every switch of a network.** It stopped at the
  thirtieth and counted itself complete. The health check's report says
  what the run could not read and "N of M switches" where fewer had their
  ports read, and judges this network's uplink loss, not the whole
  organisation's.

**Fixed: what is collected, and the path through it**
- **Two firewall clusters that draw the same virtual MACs are two
  devices.** They were folded into one, and a path was decided on it.
- **A FortiGate is the gateway of its own subnets.** Its kernel table is
  filed in the unit's own routing instance, so a trace from its LAN no
  longer ends before it begins; a virtual IP read over REST is the
  destination NAT rule it is; and its HTTP service is TCP 80.
- **A Nexus's ARP entries and routes, and an Arista's routes, reach their
  tables** when the device lists them under its VRFs.
- **Path-Trace follows a route as the device would**: a route to Null0
  drops the packet there, a static route that names only an interface goes
  to whoever is on it, a route with several next hops keeps them, a path
  to an address a crawled device holds ends on that device, and a device
  whose routes were never read says so.
- On the Tracert tab a hop is named by the device that holds its address,
  and with a VRF named a device's own traceroute is not asked for, since
  it would run in the global table.
- SONiC on an Arista switch is read as SONiC.

**Fixed: the address register and racks**
- **A subnet's next free address skips the subnets inside it.** It could
  offer an address a router was on in a smaller subnet.
- **With one subnet chosen, a bulk action changes the addresses listed**,
  not every matching address in the register.
- **The same address or subnet in two routing tables** no longer stops
  either from being added or edited, and what is added from a subnet's row
  is in that subnet's routing table.
- A PDU's rating is not counted in what a rack draws; a patch panel, a PDU
  or a reservation dragged to another rack arrives whole; racks built from
  the devices leave what a rack already holds where it is.

**Fixed: import and export**
- **The PDF report prints a table cell on as many lines as it takes.** A
  long address or port name was cut short.
- **A link's label and ports survive draw.io and Visio**, out and back.
- **Exporting every page gives each file a name of its own**; pages whose
  names came to the same letters were written over one another.
- Two library shapes with one file name in different folders are two
  shapes; a project package holds what is on the screen; a NetBox file
  that begins with a byte-order mark is read.

**Fixed: the AI's changes and Diagnose**
- **"Every line took effect" judges how each setting ends.** A port that
  was bounced, a VLAN added to a trunk and a default the device does not
  print are no longer reported as failures, and a notice a device prints
  beside a line it took is not a refusal.
- The conversation sent to a provider is whole after a turn was stopped in
  the middle of a tool call, and after two hundred messages.
- **Diagnose runs on the devices selected.** Choosing "The selected
  devices" before selecting any left Run disabled for good.
- A diagnosis nobody is carrying out no longer stops another from
  starting.

**Fixed: on a Mac**
- Print goes to the application's own print, Command+click adds to a
  selection, a pinch zooms the diagram and the racks, a view's name is
  asked for in the window, and a link in About or the guide opens in the
  system's browser. These were written from the engine's own sources and
  have not yet been tried on a Mac.

**Fixed: smaller**
- Escape closes the report dialog wherever the focus is.
- A clipboard that cannot be read says so.
- Forget on a pinned certificate's or an IPv6 host's key removes that row.
- The saved-login list reads the vault again when it changes, and a
  keychain that cannot keep the vault's key no longer stops a login from
  being saved.

## 2.22.10 — 2026-11-28

Found by reading four more areas of the app for faults (backups, device
sessions, the readers of device output, and what the window lets the page
do), each reproduced by a test before it was fixed.

**Fixed: safety**
- **The enable secret is no longer typed at a device's command prompt.**
  After a refusal that mentions a password (`% No password set`, `Invalid
  password`) the secret was sent to the prompt as a command, where the
  device echoes it and keeps it in its history. It now goes only to a line
  that asks for a password, once.
- **A refused password is not given again.** One stale login was offered
  up to eight times in a single connection, enough to lock an account.
- **"SSH through a neighbour" types only a user name and an address on
  the device it passes through.** An address in a project that went on
  after the address (`192.0.2.9; reboot`) ran there as a command, under
  your login. The crawl's hop used the same line.
- **Stop no longer cuts an approved change in half.** Stop in the chat, or
  closing the project, ended a change in the middle of its push: some of
  its lines stayed on the device with nothing verified and nothing rolled
  back. The change now finishes first, and the chat says it is waiting.
- **The read-only check on show commands looks at the whole line.** A
  second command after `;` or `&&`, a backtick, `$(`, `sh -c …`, and a
  writer after a pipe in a shortened form (`| redir`, `| sav`, `| file`)
  all passed. They are refused now.
- **Over telnet, a banner that mentions a password no longer has the
  password sent before the device asks for one.**

**Changed: what you will notice**
- **A list of show commands with `| s`, `| f`, `| r`, `| t`, `| a` or
  `| w` is refused**, with the line and the reason. Each is short for a
  command that writes a file on some device (`| s` is `save` on Junos).
  Write the filter out: `| sec` or `| section`.
- **A device can be listed as both saved and failed.** One whose
  configuration could not be read used to be reported *Saved* whenever its
  tables or show output had been filed. It is now a failure as well, and a
  collection set to stop on a failure pauses on it.
- **After a command times out, the next ones wait for the old answer to
  end** (up to 20 seconds each) and are refused if it has not. They used
  to be given the late answer of the command before, so output was filed
  under the wrong command.
- **Two devices with the same hostname** are listed apart in the run list,
  *Before and after* and the checks, as `Switch (192.0.2.1)`. Their backups
  stay in one folder, and the second no longer writes over the first.
- **Only one diagnosis runs at a time.**

**Fixed: backups**
- **Leaving the Backups tab no longer loses a run.** Stop, the results and
  the progress are there when you come back, and the next group of a
  collection is started even with the tab closed.
- **Stop pressed during a group's last device stops the collection.**
- ***Before and after* sees lines that moved.** A configuration of more
  than about 2,000 lines with two rules swapped read "no change".
- ***Diff to previous* on two large captures no longer takes the
  application down.**
- **"Changed at last backup" is about the configuration.** With the tables
  on it showed on every device after every run.
- **A check limited to roles works for a device drawn under another name**
  than the one it calls itself.
- **A letter outside ASCII in a configuration is read whole.** It could be
  filed as two broken characters, so two backups of an unchanged device
  did not match.

**Fixed: reaching devices**
- **More prompts are recognised.** An ASA that shows its context or
  failover state (`FW/pri/act#`), Comware and Huawei (`<name>`) and
  wireless controllers (`(name) #`) could not be logged in to at all.
- **`enable` works over telnet.**
- **A hop lands only on the far device's prompt.** A banner line ending in
  `#` or `>` could be taken for it, and the far device was then recorded
  under the name of the one before it.
- **With hopping on, a saved-login rule's login is offered to the device
  the rule names**, not to the seed and every device on the way.
- **A FortiGate's notice to accept is accepted once.** A second `a` was
  sent as a command, which left later answers one command behind.
- **An SSH login still under way when you close the project is closed.**
  It used to finish afterwards and appear as a tab in the next project.
- **"SSH in an external terminal" works for a device that uses the
  project's login.** It was started as `ssh @host`.

**Fixed: what is read from devices**
- **A Cisco stack is read as a stack.** A stack of two was drawn as a
  single switch; a Dell stack was read as an Aruba one.
- **An Arista switch's MAC table and port channels are read.** Every
  address was on a port called "ago", and no port channel was found.
- **A switch's name does not decide what it is.** A Cisco switch named
  like `SOUTH3C-SW1` was taken for H3C, and the crawl stopped at it.
- **A device with no default route is no longer given one.**
- A malformed spanning-tree line no longer makes a device vanish from a
  crawl; a very long VLAN list no longer asks for gigabytes of memory; an
  LLDP neighbour read over SNMP keeps its description; a Junos EVPN host
  route has the host's address, not its router's.

**Fixed: smaller**
- A saved login's use is written in the log of the project that holds the
  login.
- On a Mac, *Show in folder* no longer opens an application bundle named
  in a project file.
- Reading a gateway's ARP table and starting a diagnosis are counted by
  the rate limiter.

## 2.22.9 — 2026-11-28

The rest of what the read of the diagram, saving and discovery found, each
reproduced by a test before it was fixed.

**Changed: what Ctrl+Z takes back**
- **Undo takes back one edit.** A field typed in the inspector, a name
  changed on the canvas, a check added or removed, and the menus' *Lock*,
  maintenance, flow direction, path type and *Reset routing* are each a
  step. They used to take none, so one Undo took back every such edit
  together with the action before them. Typing in one field is one step; a
  pause of two seconds, another field or anything done in between starts
  the next.
- **Resizing a section is a step**, and a section pulled by its top or left
  edge no longer drags everything in it along.

**Changed: two copies of one project**
- **Starting the application a second time brings the open window
  forward.** Two copies used to run on the same data, each autosaving the
  whole project over the other's work.
- **A save is refused when the project was saved from somewhere else
  since this window read it.** A banner says so and offers the two ways
  on: *Save this window's over it*, or *Open the other, keep this as a
  copy*. Nothing is written until you choose.
- **A project kept in a company folder asks when both copies have
  changed.** Which copy opens is decided by what this computer last read
  from or wrote to the folder, not by the later clock. When only one side
  changed, that one opens as before. When both did, you are asked which to
  use, and the other is kept as a separate project, so nothing is lost
  either way.
- **Archive and Restore no longer make the local copy look newer.** It
  then opened stale and replaced a colleague's work on the next save.
- **Keeping a project in the folder never writes over a different
  project** that already has that folder name: it takes the next free name
  (`name-2`).
- **Settings no longer removes the saved logins from a shared project.**
  A login that is not on this computer is another engineer's. It is left
  in place, and Settings says how many there are.

**Fixed: discovery**
- **A run that stops at the device limit says so**, with how many
  addresses were still waiting, and lists what was not visited by reason.
  With the default engine it used to read as an ordinary "Collected N
  devices".
- **A ticked subnet's scan no longer skips addresses the hop limit had set
  aside.**
- **The saved-login rules by device, subnet and vendor are used by the
  default engine.** Each device is offered its rule's login first. They
  were never used there, so a rule written to keep a login off devices
  that lock an account did nothing.
- **Two devices that share a hostname are drawn as two devices** when both
  were logged in to at different addresses and their serial numbers
  differ. They used to be folded into one device with both serials, and
  the classic crawler followed nothing behind the second. The same serial
  seen at two addresses is still one device.
- **The second chassis of a StackWise Virtual or VSS pair reaches the
  review**, with the link between the two and the links on its ports, and
  a later crawl draws those links on it and not on the first.
- **Leaving the Discover tab no longer loses a run.** Stop, progress, the
  live table, the result and the review with its ticks are there when you
  come back, for both engines and the ping sweep, until applied, dismissed
  or the project is closed. A typed password is not kept.
- **Building a collection's topology again no longer stores another
  crawl run.** The change report compared a run with its own copy and
  said nothing had changed; a stopped run is stored as cancelled.

**Fixed: the diagram**
- **The layouts leave sections, text, callouts and notes where they are**
  and put a section back round its devices. They used to file each one as
  an unlinked device in a row under the diagram.
- **What is no longer drawn is no longer selected.** A filter, a hidden
  view or a folded group took devices off the page still selected, and the
  next Delete removed them unseen. *Select all* and the lasso select what
  is drawn.
- **A link end let go on a device that stands in a section goes to the
  device**, not to the section.
- **A link cannot be drawn to a folded group's box.** It was stored with
  one end nowhere. A project that holds such a link has it removed when it
  is opened.

## 2.22.8 — 2026-11-28

Found by reading the whole of four areas of the app (the diagram, saving,
checks and discovery) for faults, each reproduced by a test before it was
fixed.

**Fixed: work that could be lost or removed unasked**
- **An edit made while a save was being written is no longer marked
  saved.** The top bar read *Saved* over a change that was not on disk,
  and closing lost it. A save that came back after its project was closed,
  or another opened, could also put the old project's details over the
  open one.
- **Delete on another screen no longer removes what is selected on the
  diagram behind it.** With Addresses, Racks, Inventory or the guide open,
  Delete and Backspace removed the diagram's selection unseen, and the
  arrows moved it. The diagram's keys now act only while the diagram is in
  use: not from another screen, and not under an open menu or dialog.
  Ctrl+S and undo still work everywhere. Ctrl+C on text you have selected
  copies the text.
- **Delete removes what is selected, and only that.** A device clicked and
  then left out of a box drawn round others went with them; the inspector
  could show, and edit, a device other than the one highlighted. A
  right-click on an object that is not selected now selects it alone, so
  its **Delete** takes that object and not everything else selected.
- **Deleting a selection no longer strips the checks from a locked device
  it leaves in place**, and no longer leaves the checks of links that went
  with their device running unseen.
- **Throwing a paste away no longer deletes the original links.**
- **Unsaved work offered back after a crash stays on offer until you
  answer.** The next autosave used to discard it, and *Restore* then did
  nothing.
- **A Diagnose run started from a device no longer starts again by itself**
  the next time a project is opened in the same window.
- **The diagram stops when the window loses focus in the middle of a
  drag.** Held at the edge, it used to go on scrolling by itself, carrying
  the device with it, until the button came up.
- **The Discover form remembers what a run may log in to.** Kinds of device
  unticked under *Log in to*, the engine, the transport, *hop through* and
  the second-factor tick came back as their defaults after a look at
  another tab, so a run could try logins on routers and firewalls that had
  been taken out. They are now kept with the project like the rest of the
  scan.

**Fixed: checks that said the wrong thing**
- **A TCP or UDP check left on the port its form shows now works.** It was
  run with no port and failed for ever until the same number was typed in.
- **On Windows, a target that is down no longer shows Up when a router
  answers the ping** with an error ("TTL expired in transit", or any
  unreachable reply on a Windows that is not in English).
- **A check that could not be made is "Not checked", not Down.** A locked
  vault, or a check with nothing to send to, used to turn the device red
  and log an outage.
- **A device or link in maintenance no longer has outages logged** for a
  planned reload.
- **ICMP checks of an IPv6 address on macOS** go to the program that speaks
  IPv6.
- **The availability report** no longer counts the time between two
  monitoring sessions as whatever each check was last seen as, ends its
  period when checks last ran, and gives a device with several checks a
  history for each.
- **A rack's status lights follow the checks as they run.**
- **A check's 24-hour history** asks for as much as is kept and says from
  when the results shown begin, where it used to show the last three hours
  under that name.

**Fixed: smaller**
- Choosing a link no longer marks the project unsaved.
- A right-click on the frame a selection box leaves opens the selection's
  own menu.

## 2.22.7 — 2026-11-28

**Fixed**
- **A page's name can be typed with spaces.** The name was saved on every
  key with the spaces at its ends removed, so a space was gone the moment it
  was typed and "Core network east" came out as one word. A tab's name is
  now a field only while it is being renamed — double-click the tab, press
  `F2` on it, or choose **Rename** in its menu — and is kept as typed on
  `Enter` or a click elsewhere; `Esc` leaves it as it was.
- **A tab's menu is on top, and it has more in it.** The menu was drawn
  inside the strip of tabs, and on macOS it was cut off at the strip's edge
  with **Delete** out of reach. Every right-click menu in the app is now
  drawn above everything else in the window. A tab's menu has **Rename**,
  **Duplicate**, **Move left**, **Move right** and **Delete**.
- **Tabs can be dragged into another order.** A tab was a text field from
  edge to edge, and on macOS a drag on it selected text. A tab is now moved
  with the pointer, with a mark where it will go; from the keyboard, `Alt`
  with an arrow moves the page.
- **All pages and Add a page stay at the ends of the strip** while the tabs
  between them scroll.
- Renaming, moving and deleting a page are each one undo.

## 2.22.6 — 2026-11-28

**Fixed**
- **A Nexus backup's tables cover every VRF.** NX-OS answers
  `show ip interface brief` and `show ip route` for the default VRF alone,
  so a leaf's SVIs, its management port and every tenant's routes were
  missing from the tables filed with a backup. Interfaces, IPv4 routes and
  IPv6 routes are now asked for with `vrf all`, as ARP already was, with the
  plain command where a release refuses that. Cisco IOS is also asked for
  its VRF routes (`show ip route vrf *`).
- **A backup is the whole answer, or it is a failure.** A line of a
  configuration that only looks like a prompt no longer ends the read: the
  device's own prompt is believed at once, any other line of that shape
  only after a second of silence. A session the device closes part-way
  through its answer is a failed backup that says so, where it used to be
  filed as if whole. Over telnet too.
- **A configuration without its closing line is marked.** Cisco IOS and
  IOS-XE close a configuration with `end`, an ASA or an FTD with `: end`;
  one filed without it reads **may be incomplete** in the results.
- **Page tabs can be read in a project with many pages.** The open page's
  tab shows its whole name, the others keep the start of theirs and say the
  whole name when pointed at, and the strip scrolls under the mouse wheel
  where it used to cut every tab to a few letters.
- **The inspector's address and check-name fields show what is in them.**
  Their buttons wrap under them in a narrow panel where they used to
  squeeze the field to a few characters. Any text field too short for its
  value says the whole value when pointed at.
- **The rail's labels are whole.** "Addresses" and "Inventory" were cut.
- **A neighbour's odd model name can no longer stop a crawl.** A platform
  string starting with `N` and holding a letter wider than a byte crashed
  the device classifier.
- **Setting up GitHub Copilot in VS Code.** Its chat runs on one of two
  agents, which read different files. **Your assistant** now has an entry
  for each, and each says which chat reads it.

**Maintenance**
- `wnaf` 0.14.0, withdrawn by its publisher, is replaced by 0.14.1.

## 2.22.5 — 2026-11-27

**New**
- **Several links selected at once.** A selection box or an `Alt` lasso
  now catches every link it is drawn across, with or without a device in
  it — before, a box drawn over a bundle of links selected nothing. The
  links light up while you draw. `Delete` removes them together, a
  right-click on one of them offers **Delete N selected links**, and the
  details panel edits them all.

**Fixed**
- `Ctrl`-click on a selected link takes it out of the selection; its
  handles used to be in the way of the click. A link shows its handles
  only when it is selected alone.
- A right-click on one of several selected links no longer drops the rest
  of the selection.

## 2.22.4 — 2026-11-27

**Fixed**
- **Fill in drawn links cabled the wrong devices together.** On a VXLAN
  page one leaf was joined to both border gateways and the DCI switch,
  while their links to the spines were marked "no cable found". The
  cables were real; what was wrong was *whose* they were. A neighbour is
  matched to a drawn device by serial number, then name, then address,
  and whatever came first was believed even where it could not tell two
  devices apart. Now:
  - A serial, a name or an address that two devices share identifies
    neither. Cloned virtual switches report one serial; an anycast address
    belongs to every leaf.
  - Where the serial names one drawn device and the name another, nothing
    is guessed.
  - The device that answers at an address is checked against the device
    drawn there. One that says it is another device on the page has its
    answer counted as that device's, and the status line names the address
    to correct. Two differently named devices drawn with one address are
    no longer treated as one (2.22.3 did, by the address alone).
  - One port, one cable: two reports that put two cables on one port are
    neither believed, unless both ends report one of them.
  - A cable is drawn only where the far device was named or its serial
    given. A match by address alone can confirm a link you drew, and never
    draws one.
- **Fill in no longer reads ARP tables**, and matches by MAC address only
  for a firewall or a router, from that device's own interfaces, and only
  to fill in a link you drew. Behind an anycast gateway any switch may
  answer for an address, so neither is evidence about a switch. Addresses
  learned over the overlay (`nve`), on a VLAN interface or across the peer
  link are ignored.
- **Tunnels and shared segments are not cables.** A neighbour seen over a
  tunnel, a VLAN interface or a loopback is left out. Several neighbours on
  one port — a provider's layer-2 service between routers — can confirm a
  link you drew and draw none. A link drawn between two BGP peers with no
  cable between them is kept as a logical link, as before.

**New**
- **Every link Fill in touched says what it rests on**, when you point at
  it and in its details: "Reported by BORDER-01 Eth1/1: it sees SPINE-01
  Eth1/49. Matched to the device drawn here by name. Both ends report it."
- **The status line says what was left out and why**: cables reported and
  not drawn, and devices whose address answered as another device.

Discover, Collect and Path-Trace are unchanged. The ARP reader they use is
back exactly as it was in 2.22.2.

## 2.22.3 — 2026-11-27

A pass over the whole application: every screen looked at in a small and a
large window, and the 2.22 changes read again.

**Fixed**
- **Escape closes a right-click menu.** It did nothing; only clicking away
  closed one. The device or link the menu was opened on stays selected.
- **Diagnose network** opened with **Run diagnosis** below the bottom of
  the window: each field of its form was drawn 300 px tall.
- **The guided tour's title** could not be read on the light canvas (dark
  on dark), nor the **Not checked** chip at the top of a link's or a
  check's details.
- **Dropdowns narrower than what they say**: "Mouse wheel on the diagram"
  in Settings, and the source, engine and profile lists in Discover,
  Path-Trace, Path check, Tracert and Where is, which cut a device's name
  short. A dropdown is now as wide as its longest entry.
- **Discover docked on the right** cut its Duo tick off at the panel's
  edge. It wraps.
- **In a window under 1080 px wide** the two handles that fold the side
  panels sat in the wrong place, one over the diagram and one on top of
  the details panel's text. The save state in the top bar was cut through
  the middle of the time; it ends in an ellipsis.
- **One dock tab that fails no longer takes the dock with it.** The tabs
  stay, and choosing another one works.
- **Fill in drawn links** drew one cable twice where LLDP sends a port's
  description instead of its name, and where a device is drawn twice on
  the page.
- **Fill in, by MAC address**, gave a firewall a second cable to a switch
  that had only learned its address on the uplink; it could name a VLAN
  interface as the cable's port; and it replaced a port you had typed
  with its own guess. One address is now one cable (the port that learned
  fewest addresses; a bundle to a pair of switches still gets a cable to
  each), a VLAN interface or loopback never names a port, and a typed
  port is kept.
- **Fill in found no firewall** drawn with an address that was not the
  first one its MAC answers for in the switch's ARP table.
- **A link you set to Logical** after it was marked "no cable found" kept
  the mark.
- **Imported logins**: a check over SNMP and a saved discovery profile
  kept the id the login had on the machine it was exported from. They
  follow the import now, and are exported with the project.
- **An import that failed after its passphrase was accepted** said
  nothing. The reason is shown on the start screen.
- **An FTD backup could be cut short** by a long line of output ending in
  `>` that wrapped onto a row of its own, which read as its prompt.
- Three hints still pointed at Settings ▸ Display inside a project; it is
  on the start screen.

## 2.22.2 — 2026-11-26

**Fixed**
- **Diagram on the rail goes back to the diagram.** With Discover, the
  terminal or another dock tab open, pressing **Diagram** (or Ctrl+1) did
  nothing. It now puts the dock away; open sessions keep running, and a
  dock in a window of its own stays open.
- **Present (F5) fills the screen** again. With a dock open down the right,
  the diagram was drawn in a narrow strip.
- **Importing a project with its saved logins** on the start screen said
  "Open a project first". The passphrase is now tried first (a wrong one
  is said in the box), then the project is made and the logins go into it.
- **Imported logins stay attached.** They were re-sealed under new ids, but
  the project's own logins, its devices' and its rules still named the old
  ones, so they were "forgotten" the next time Settings was opened.
- **Types and Filter** on the canvas strip no longer look pressed while
  they are off.
- **An FTD can be backed up.** Its command line greets a login with a bare
  `>` and no hostname, which was never recognised as a prompt, so the login
  waited until it gave up; and a backup insisted on `enable`, which an FTD
  does not have. It is now backed up with `show running-config`, as you
  would by hand.

**New**
- **Settings ▸ AI ▸ Use with an AI assistant (MCP)** sets up any assistant
  that runs local MCP servers, one at a time from **Your assistant**:
  Claude Code, Claude Desktop, GitHub Copilot (VS Code, the CLI, Visual
  Studio and JetBrains), the ChatGPT desktop app and Codex, Cursor,
  Windsurf, Gemini CLI, or any other. Each shows the one command or
  configuration entry it needs, with **Copy**.
- **AI providers** are shown one at a time under **Provider**, each name
  saying whether its key is kept.
- **Import… ▸ From a project ▸ Add pages** can bring the file's saved
  logins: type the passphrase they were exported with, and the pages'
  devices use them here. Left empty, the pages come without them.
- **Fill in drawn links from the devices** now draws the cables it finds
  between devices on the page that nobody drew, with their ports. A link
  you drew that no device reports is never removed: it is kept as a
  logical link, purple and dotted.
- **Fill in finds what speaks no CDP or LLDP** — an FTD, most firewalls — by
  MAC address: the switch port that learned one of its interfaces'
  addresses is its cable. Such a link says it came from the MAC table.

## 2.22.0 — 2026-11-26

**Fixed**
- **The diagram keeps its room beside the terminal.** In a laptop-sized
  window, the shape list, the inspector and the terminal down the right
  left the diagram a sliver. Now the diagram has a floor of its own:
  - The terminal narrows first, to its minimum.
  - Then the shape list folds to its handle, then the inspector while
    nothing is selected.
  - If there is still no room, the terminal sits below until the window
    is wide enough again.
  - An empty terminal tab opens narrow, and widens when a session starts.
  - A panel you fold by hand stays folded, and one you bring back with its
    handle stays.

**New**
- **The interface scales.** **Settings ▸ Display ▸ Interface size** has
  **Auto**, the default: a little smaller in a laptop-sized window, a little
  larger on a big monitor. **Ctrl+Shift+=** and **Ctrl+Shift+−** (⌘⇧ on a
  Mac) size the whole interface from 50 % to 200 %, and **Ctrl+Shift+0**
  goes back to Auto. **Ctrl+=** and **Ctrl+−** still zoom only the diagram.

**Faster**
- One element fewer for each link on the diagram.

**Security**
- **The Windows installer is signed**, with the sidecar's programs inside
  it, by a certificate from the product's own certificate authority. Its
  public root is published beside the installer; a machine that trusts it
  names the publisher. How to trust it is in `docs/INSTALL-WINDOWS.md`.
- Two libraries the app uses indirectly are updated for newly published
  advisories: `cookie` 0.18.3 and `url` 2.5.9.

## 2.21.0 — 2026-11-26

**Fixed**
- **The terminal is no longer logged out by the device's idle timeout.**
  The keepalive kept the connection up, but a switch's `exec-timeout`
  counts only what is typed, and logged the session out anyway. A new
  **Keep the command line awake** tick, on by default, makes each
  keepalive also send a space and a backspace. They cancel out, and they go
  only at a bare prompt with nothing typed since the last one: never into
  a half-typed command, a `--More--` or a question, and never a newline.

**New**
- **Availability report.** **Export ▸ Availability report (HTML)**
  turns every check's recorded history into a report for a customer.
  - Summary tiles, then **wide events**: many checks down at the same
    moment, which usually points at a shared network path.
  - The checks that were down throughout.
  - Availability by group.
  - Each check's timeline with how long each state lasted, in your time
    zone.
  - It prints to PDF from the browser.
- **Import a project into another one.** **Import… ▸ From a project**
  reads a `.corelens` file and lists its pages.
  - **Add to this project** brings the ticked pages in beside this
    project's own. Every device, link and check gets a new ID, so nothing
    already here changes, and one Undo takes the import back.
  - **Open as a separate project** saves and closes this project and
    imports the file as its own project, credentials question included.

## 2.20.0 — 2026-11-22

**Changed**
- **Settings in two places, by whose they are.** The application's
  settings are on the start screen, behind a new **Settings** button:
  Display, Terminal, Updates, Shared projects, Saved credentials (the
  vault's lock) and AI (the chat, providers and models, the library
  folder, MCP, retention and the log).
  - A project's **Settings** now holds only that project's: logins,
    folders, SFTP server, Meraki, saved logins, host keys, and **AI in
    this project** (its documents folder, what Claude asked, its
    configuration changes and clearing its chat).
  - Each page says where the other one is.
  - **Update to …** in the top bar saves and closes the project, then
    opens the start screen's Settings at Updates.
  - The start screen no longer has the Folders note and the vault's lock
    at the bottom: the lock is under Settings → Saved credentials.

## 2.19.0 — 2026-11-22

**New**
- **Your own documents, searched first, on any provider.** Under
  *Settings → AI → Documents*, choose this project's documents folder and
  a library folder for every project. Designs, IP plans, MOPs, runbooks
  and vendor guides in Word, Excel, PowerPoint, PDF, Markdown or text are
  read on this computer.
  - The chat searches them before it plans or reviews a change, runs a
    runbook, or troubleshoots. When troubleshooting it compares what the
    design says with what the devices say.
  - Only the sections a search returns are sent, cleaned of passwords and
    keys. With Ollama nothing leaves the computer.
  - Claude Code and Claude Desktop get the same tools through MCP.
- **Runbooks, one step at a time.** A document with Parts and steps is a
  runbook. The chat's new **Runbooks** button lists each Part and how far
  it has got. **Start** or *start Window 1 Part A* runs it in order:
  - Checks run read-only and are compared with what the step expects.
  - Each change is proposed exactly as written, for you to approve.
  - Steps done by hand (a controller, cabling) wait for you to say
    they're done.
  - A failure stops the Part and shows its rollback.
  - Each step's outcome is kept with the project, and **Continue**
    carries on from the next step not done.

## 2.18.0 — 2026-11-21

Everything Corelens Desktop added up to its 2.18.2 is here too. Apart from
the AI features, the two apps now work the same.

**New**
- **Fill in drawn links from the devices.** It's on the canvas's
  right-click menu:
  - Every device drawn on the page with an address and a login is asked
    who is on its ports. Nothing else is contacted, no neighbour is
    followed and no device is added.
  - A link the devices confirm takes its port at each end, and the colour
    of what the port is made of: Ethernet, SFP or QSFP.
  - A drawn link no device reports turns purple.
  - Management links are drawn sky blue and thinner. **Hide management
    links** takes them off the page and out of exports.
  - A legend says what the colours mean.
  - A new link kind, **Management**, can also be chosen by hand.
- **The console has a tab of its own.** Serial console sessions moved out
  of the SSH tab into a **Console** tab beside it in the dock, with
  **Port** and **Speed**. The port is found for you when exactly one USB
  serial adapter is plugged in. With two, or none, it asks rather than
  guesses. Nothing is sent by opening it.
- **SSH tabs in your order.** Drag a tab onto another, or use
  Ctrl+Shift+Left and Right.

**Changed**
- The console is Corelens Desktop's: 9600 8N1 with no flow control, and
  the speed can be changed. The framing and flow-control choices of 2.17.5
  are gone, and a speed chosen in 2.17.5 is not carried over.

**Fixed**
- Several devices could be drawn as one, with every one's links on it,
  because they shared an address: an anycast gateway, or the address a
  pair answers on. Devices whose serial numbers differ are never taken for
  one device now. Links already drawn wrongly are not removed: delete them,
  or the page, and discover again.
- A right-click menu longer than the window ran off the bottom. Every
  menu, dropdown and dialog now stays inside the window and scrolls.
- In a window narrower than about 1000 px, the top bar's buttons wrapped
  under the canvas toolbar, and **More** could not be clicked. The bar now
  stays one row: the project name and the save state shorten first, the
  clock steps aside below 1100 px, and **Diagnose** shows only its icon
  below 1000 px.

**Under the surface**
- Each device on the canvas is drawn with two fewer page elements.

## 2.17.5 — 2026-11-20

**New**
- **Serial console, with the port found for you.** Right-click a device
  and choose **Console to this device…**, or press **Console…** in the
  terminal panel. Corelens lists the machine's serial ports and picks the
  console cable:
  - Known console adapters come first: Cisco's USB console, FTDI,
    Prolific, Silicon Labs, WCH and ATEN. Then any other USB port.
  - Plug the cable in while the form is open, and the port that just
    appeared is chosen.
  - Bluetooth serial links are marked, because opening one with nothing
    paired can hang.

  The line starts at 9600 8N1 with no flow control. You can change the
  speed, the framing and the flow control, and the next console opens the
  same way. A console opens as a terminal tab like an SSH one, with the
  same log, Find and Send to several. **Send break** is there for ROMMON
  and password recovery. If the cable is pulled, the tab stays and says
  why; press Enter to open the same port again.
- **Drag terminal tabs to reorder them.** Drop a tab on another tab's
  near half to put it there. Ctrl+Shift+Left and Right move the focused
  tab. Each session's screen and scrollback stay as they were.
- **Your own cutover plans on Snowflake.** Settings → AI → Snowflake
  Cortex has a new **Plan library** field. Enter a Cortex Search service
  over your plan documents, as `DATABASE.SCHEMA.SERVICE`.
  - When you ask for a plan, MOP or runbook, the chat searches your
    library first. It writes the new plan in the same sections and step
    numbering as yours, uses this project's devices, and says which of
    your plans each part follows.
  - The search is offered only when Snowflake is the provider, so your
    plans stay in your Snowflake account. Corelens only reads from it.
  - Sections go through the same password removal as any other tool
    result.
  - Test connection also checks the library.
  - `docs/AI-CHAT.md` shows how to set up the search service.

## 2.17.4 — 2026-11-17

**Fill in drawn links from the devices**
- On the canvas's right-click menu. Every device drawn on the page with an
  address and a login is asked who is on its ports, and nothing else is
  contacted: no neighbour is followed and no device is added.
- A drawn link the devices confirm takes its port at each end and the
  colour of what the port is made of — Ethernet, SFP or QSFP.
- A drawn link no device reports turns purple.
- Management links (`mgmt0` and the like) are drawn sky blue and thinner,
  including ones not drawn before; **Hide management links** takes them off
  the page and out of exports.
- A legend says what the colours mean, on screen and in exported drawings.
- A new link kind, **Management**, can also be chosen by hand.

**Fixed**
- **Snowflake Cortex refused every call with 415 "Invalid input value.
  null".** No Snowflake request said what it accepts, so the generic
  `*/*` went out, and Snowflake's `/api/v2` rejects that. The model list
  now asks for `application/json`, and a question asks for
  `application/json, text/event-stream`, as Snowflake documents.
- **Tool calls on Cortex broke after the first one.** Tool names came out
  doubled (`run_show_commandrun_show_command`), and the model kept retrying
  a tool that didn't exist. Each streamed tool call is now kept apart by
  its id: the name is taken once, and only the arguments are joined. Two
  calls in one answer, or the same tool twice, no longer run together.
  Streams from Claude and OpenAI models are both read.
- **The chat stops a model that keeps asking for something it can't use.**
  "There is no tool called …" now lists the tools there are. After three
  rounds in a row of calls to a tool that doesn't exist, or of unreadable
  arguments, the chat stops and says why.
- **The AI couldn't find a device by its discovered hostname.**
  `get_device`, `run_show_command` and the other tools now find a device
  by any of:
  - the hostname a crawl or a collection run found at its address
    (`access-switch`, not only the label `access`);
  - the hostname its prompt showed;
  - its hostname with or without the domain.
- **Lines and bright dots stuck on the canvas after moving devices.** Two
  causes:
  - An alignment guide could be drawn again after a drag ended, and then
    nothing cleared it. Guides now show only while a device is held, and go
    when it is let go, when the gesture is cancelled, or when the window
    loses focus. A guide too short to align to is no longer drawn as a dot.
  - Dragging a link's end, a bend, a label or the lasso ended only on a
    button release. When Windows, a touchpad, a pen or a touch screen
    cancelled the gesture instead, the end, its port dots and its snap ring
    kept following the pointer until restart. These drags now end on a
    cancel as well, and put back what they showed.

**Settings → AI → Show last request** now shows the last call of any kind,
including **Refresh models** and **Test connection**. It lists the address,
the headers with the key as `<redacted>`, the body, the status and what came
back.

## 2.17.3 — 2026-11-17

**OpenWrt for the AI's read-only commands**
- `run_show_command` reads OpenWrt routers, GL.iNet's among them. Before,
  they were refused as an unsupported platform. A router is recognised after
  login because its BusyBox shell refuses `show version` and
  `/etc/openwrt_release` names OpenWrt. Nothing else is typed into its shell
  to find out.
- Only a fixed list of reads is allowed: `uci show`, `uci get`,
  `ubus call system board`, `ip -4 addr`, `ip -4 route`, `wg show`,
  `iptables -S`, `iptables -t nat -S`, `nft list ruleset`, `netstat -lntup`,
  `opkg list-installed`, `logread`, `cat /etc/config/<name>`, `df -h`, `free`
  and `ps`. They can be piped only into `grep`, `head` or `tail`. Anything
  that would change the router, such as `uci set`, `uci commit`,
  `opkg install`, `reboot` or `sysupgrade`, is refused before it is sent.
  So is any `;`, `&&`, redirect or substitution.
- WireGuard private and preshared keys, Wi-Fi keys, PSKs, passwords and
  secrets are removed from uci and `/etc/config` output, as they are for the
  other platforms.
- Configuration changes are not offered for OpenWrt.
- The commands and the redaction are built from OpenWrt 21.02's
  documentation and haven't yet been run against a real router.

## 2.17.2 — 2026-11-16

**Snowflake Cortex for the AI chat**
- **Settings → AI → AI providers** has **Snowflake Cortex**: type the
  account identifier (orgname-accountname), copy a programmatic access
  token and press **Paste key from the clipboard**. The token is kept in the
  system keychain like any other key. The chat then runs on Cortex's Claude
  and OpenAI models, which are the ones that call tools there; the token's
  user needs a default role granted `SNOWFLAKE.CORTEX_USER`. The same
  redaction applies before anything is sent.

**Fixed**
- The model in **Settings → AI** offered no list while a model was set: the
  others appeared only after the field was cleared. It is a list now, of the
  models the provider is known to offer and, after **Refresh models**, the
  ones it lists, with **Another model ID…** for one typed by hand. The model
  under the chat and under its provider are the same choice.
- **Get device info** answered after a switch of page said the device was
  no longer there and changed nothing. The answer now lands on the device on
  every page it is drawn on, whichever page is in front.
- A device's link-local addresses (`fe80::`, `169.254.`) were listed under
  its checks. Nothing off that segment can reach them, so they are left out;
  one typed by hand stays.
- A proposed change's outcome per device is said in words to the AI
  assistant and in the Markdown record ("rolled back", not `RolledBack`).

**Faster**
- Every link's click band now shares one drawing layer instead of one each:
  about 200 fewer page elements on a diagram of 200 links, with no change to
  where a link can be clicked.

## 2.17.1 — 2026-11-15

**Fixed**
- A power supply's serial number was listed as a second chassis serial, so
  a single switch read "2 chassis". Only the chassis serial is taken now;
  the motherboard's, the power supply's and a fan tray's are not. Run **Get
  device info** again on a device that shows the extra serial to correct it.
- A device drawn on more than one page was listed, and backed up, once per
  page. It is one device to a backup now.
- Two links between the same two devices, both dropped on the same
  connection points, were drawn exactly on top of each other. They are
  drawn side by side.

**A backup files the device's tables too**
- Every backup also files each device's own interface, ARP, MAC address and
  routing tables, asked the way its platform spells them and read-only.
  Untick **Interface, ARP, MAC and routing tables** on the Backups tab to
  leave them out; the choice is remembered.

**A device's interface addresses, under Checks**
- A discovery lists every address on a device's own interfaces in its
  **Addresses**, named after the interface. The address it is managed on is
  the primary. Addresses and labels typed by hand are kept — a re-discovery
  used to replace the whole list with one address.
- **Get device info** does the same, and so now also asks the device for its
  own interface table. It still asks nothing about neighbours, ARP, MAC
  tables or routes, and contacts no other address.

## 2.17.0 — 2026-11-15

**Get device info: one device asked what it is, with no crawl**
- Right-click a device and choose **Get device info**. Its model, every
  chassis serial, software, hostname, base MAC and stack members are read
  from the device and written into its fields — what an as-built needs.
- It is separate from discovery and nothing like a crawl: one login to that
  device's own address, with its own login or the project's. It is asked its
  version, what its platform needs to state a model and serial, and its
  stack table. It is never asked about neighbours, ARP, MAC tables or
  routes, no other address is contacted, and nothing is written to it.
- The status line lists every command that was sent.
- What the device does not answer keeps what was typed; the display name is
  never changed. SSH only.

## 2.16.0 — 2026-11-15

Brings across everything Corelens Desktop 2.15.0 to 2.16.0 added outside AI,
so the two products are the same program apart from the AI.

**A saved password cannot be read back, anywhere**
- The eye beside a saved login is gone, and so is the command behind it. A
  password, community or key is visible while it is typed and at no other
  time. To check one, replace it.
- Saved secrets were already encrypted on disk and still are. What changes
  is that nothing in the application can ask for one in the clear.
- A firewall's API login could end up inside an error message when its
  request failed — kept in the run's log and shown on the Collect tab. The
  address is now taken off such an error and the log is redacted before it
  is kept.

**A project's logins and host keys are its own**
- The start screen no longer lists saved logins or SSH host keys. With no
  project open there is the vault's lock and passphrase, and nothing else.
- Each project lists its own logins and its own host keys under Settings,
  and can use no other project's. A login a project could use before the
  update is still there after it: where two projects used one login, each
  now has a copy of its own.
- A host key remembered for an address belongs to the projects whose
  diagram or crawl has that address. Two customers who both have a
  10.1.1.1 no longer share one remembered key for it.
- Logins that belong to no project — left by earlier versions, or by
  projects since deleted — are counted on the start screen with one
  button to delete them. They cannot be listed or used.
- A duplicated project starts with no saved logins.

**Nothing of one project reaches another**
- Closing a project ends its crawl, collection, backup and sweep, and
  clears what they found from the window. A run that finishes late reports
  to nobody; it used to be handed to the next project opened.
- What was copied from one project's diagram or racks is not pasteable into
  another.
- Deleting a project now deletes everything it had: its collection runs
  with every table read from the devices, its settings, its saved logins,
  its host keys, its login-use log, its crash-recovery copy, and the
  diagnostics and logs its runs wrote. Those files are kept in a folder per
  project from now on.
- While a project is open, the backend refuses a request for another
  project's events, runs, backups or settings.

**Smaller**
- Diagnostics, debug logs, login transcripts, terminal session logs and
  Meraki backups are readable by their owner alone on Linux and macOS.
- A support capture redacts saved SNMP logins and per-device logins as well
  as the run's own.
- Exporting a project's logins needs the vault unlocked.

**Not changed, and worth knowing**
- Diagnostics and logs written by earlier versions are in one folder for
  the machine (`diagnostics`, `logs`, `logins` under the application's data
  folder). They are not attributed to a project and are left where they
  are; delete them by hand if they are no longer needed.

**The AI follows the same rule**
- The chat, Diagnose network and Claude through MCP log in only to the open
  project's devices, with the open project's logins. A run or a check that
  outlives its project — the read after a commit's confirm timer — is given
  no login from the project open in its place.
- Changing project ends a Diagnose run and a chat turn still going, as it
  ends a crawl.
- A proposed change is approved only from the project it was proposed in.
- *Settings → AI* lists the open project's activity alone; clearing every
  project's is still there.

**The dock in a window of its own**
- A new button on the dock, *Open in its own window*, moves the whole dock —
  monitored objects, events, backups, the terminal with its open sessions,
  and the rest — into a second window, so the diagram keeps the main one.
  Put it on another screen. It is the same dock, drawn from the same
  project in memory: nothing is copied and nothing can fall out of step.
  The same button there, or closing that window, brings it back.

**A Nexus is read in its own words**
- A crawl asks a Nexus for its bundles with `show port-channel summary` and
  reads NX-OS's table, wrapped member lists included. It used to ask
  `show etherchannel summary`, which NX-OS rejects, so no bundle was drawn.
- Trunks and port status are asked as `show interface trunk` and
  `show interface status` — NX-OS rejects the plural — and the trunk table
  is read in NX-OS's layout, with each trunk's native VLAN and the VLANs it
  carries.
- The ARP table is asked for every VRF. `show ip arp` alone is the default
  VRF's, which on a switch managed through `mgmt0` is often empty.
- A learned MAC entry keeps its VLAN: NX-OS puts a marker column in front
  of it.
- Read against real NX-OS output and against the sample output in Cisco's
  Nexus 9000 (NX-OS 9.3) and Nexus 7000 references. Not yet checked against
  a capture from a switch of yours.

**The canvas is easier on the eye**
- Both grounds are softer. The dark one is a slate page on a charcoal desk
  instead of near-black; the light one is a warm off-white page with soft
  black ink instead of pure white and pure black. High contrast and print
  are as they were.
- A device's name and address were haloed in the desk's colour while
  standing on the page — a brown glow round every label on the light
  ground. The halo is the page's colour now.

**Boxes behind devices**
- A filled box sent to the back is under the links as well as the devices,
  on screen and in the SVG, PNG and PDF exports. It used to cover the links.
- A name, an address, a port label or a link label on a filled box is
  written in ink chosen for that fill, with a halo in the fill's colour, on
  screen and in the exports. A box's own text does the same on its own fill.
- *Box around the selection*, on the right-click menu, draws a box sized to
  the selected devices and puts it behind everything, in one undo step.

**As-built workbook**
- *Export → As-built workbook (Excel)* writes one `.xlsx` with a tab each
  for devices, links, ports, VLANs and addresses. The header row is bold and
  stays in view; anything typed like a formula is kept as text.

**Importing an inventory**
- A heading row over each site's devices names their site, and each site
  arrives in a titled frame of its own.
- A column naming the device each row connects to becomes links.
- Rack position can be given as the top rack unit and a height; the lowest
  unit is worked out. `U12` and `12U` read as 12.

**Terminal**
- *Copy on select* and saving the session log are on to begin with. A
  choice already made on this computer is kept. The log is written only
  where a configuration folder has been chosen.

**Fixed**
- A project package in the older single-page shape opened to a broken
  canvas.
- A link's tooltip element is made when the link is pointed at, not kept
  for every link on the page.

**Device details for an as-built**
- *Export → Device details for as-builts (CSV)* writes one row per device,
  by site and then by name: name, hostname, type, role, vendor, model, serial
  number, asset tag, software, management IP and every other address, MAC,
  site, rack and rack unit, stack members, ports in use, VLANs, what it is
  cabled to with both ports, when it was last read, and its notes. Boxes,
  zones and text are left out. It follows the *Pages* choice at the top of
  the menu, like the other tables.

## 2.14.0 — 2026-11-15

**Updates from inside the app**
- *Settings → Check for updates* now finds and installs new releases: each
  release publishes its Windows installer, its macOS bundle and the signed
  `latest.json` the app reads. A download is installed only when its
  signature matches the key built into the app.
- Each release carries one `SHA256SUMS.txt` for everything it offers to
  download — the Windows installer, the macOS disk image and the macOS
  update archive.

**Reaching devices you cannot route to**
- **SSH through a neighbour.** Right-click a device and choose *SSH through
  <neighbour>* — one entry for each device linked to it that has an
  address. Corelens logs in to that neighbour, runs its own `ssh` to the
  device with the same login and opens the device's shell in the panel.
  Nothing is written to the neighbour, and the device's paging is left as
  it is. Reopening an ended tab goes the same way.
- **The collector hops too.** *Reach each device by hopping through the one
  that found it* on the Discover form now works with the Corelens
  collector as well as the classic crawler. A hop that cannot be made
  reaches that device directly instead.
- **Devices locked to `hmac-sha1-96`** — older switches that offer no other
  SSH MAC — are reached. It is offered last, after every stronger one.


**Links meet a device on its ring**
- A link ends on the ring round a device, where the four connection dots
  also sit, instead of inside it under the drawing. Several links on one
  side of a device spread along it in the order of where they go.
- Dragging a link's end slides it round the ring; dropped on another
  device, it lands on that device's ring. A new link can be let go
  anywhere on a device.
- Step, smooth-step and auto links run in right angles only, each on a
  track of its own between tiers. Devices on different tiers are joined
  top to bottom. An auto link goes round a note or device close to its end.
- The export draws links from the same layout as the canvas.

**Faster, most of all while monitoring**
- Probe results are applied in batches and a device or link listens only to
  its own probe; panels read the results at a steady pace instead of on
  every result. The dots travelling along live links are drawn on one
  canvas.
- Panning no longer redraws the overview map and the toolbar at every step,
  and the drawing slides as one layer while it is dragged about.
- On a 154-device, 210-link diagram, production build, CPU slowed four
  times, 50 steps: dragging a device 19.7 s → 9.1 s, panning 3.9 s →
  2.9 s, zooming 6.0 s → 4.5 s. With every probe answering: dragging
  57.2 s → 15.7 s, panning 14.0 s → 5.2 s, an idle frame 196 ms → 41 ms.

**Fixed**
- *Send to back* and *Send backward* showed nothing until the object was
  deselected. A selected object now keeps its place in the stack.
- *Project package* and *Project as a folder* failed on a project last
  saved before pages existed. The stored project is brought up to date
  before it is exported.
- The AI part of Settings says when it could not read its settings, instead
  of the whole Settings screen going blank.
- A link draws one hidden element fewer, a little less for the canvas to
  hit-test and paint on a large diagram.

**Security updates**
- The SSH library moves to `russh` 0.65 for an advisory in its agent
  server, a part Corelens does not use, and the QUIC library under the
  HTTP client to its fixed releases; `crypto-bigint` and `ctutils` to the
  releases that fix their timing advisories.
- The build tools move to Vite 7, Vitest 5 and current typescript-eslint;
  `npm audit` finds nothing.

## 2.13.0 — 2026-10-22

**Projects shared through a company folder**
- Choose the folder your company keeps its projects in — a SharePoint
  library synced through OneDrive, a mapped drive, any folder every
  engineer's machine sees — under *Settings → Application → Shared
  projects* or on the start screen. Keep a project there with one press
  under its *Settings → Folders*, or tick it when you create one: it is
  written as `project.corelens` with a readable `project.yaml` beside it
  after every save, and the start screen lists every project in the
  folder for *Open from the shared folder* on any machine.
- Whoever saved last is what everyone opens: opening a kept project reads
  the shared copy first and takes it when a colleague has saved since. A
  lock file names who has a project open; a second engineer sees a banner
  and is told the later save wins, not stopped. Saved logins, event
  history and probe samples never go to the folder.

**Exports**
- *Project package with saved credentials* carried every credential in the
  vault, other projects' included. It now carries the ones this project
  refers to and no other, and the status line says how many.
- *This page* at the top of the Export menu now narrows every export, not
  only the drawings: the CSV tables list that page, and a package or a
  folder exported with it is a one-page project of that page and its
  checks, which imports as one.

**The chrome**
- Every menu in the top bar closes when you click anywhere else or press
  Escape, and opening one closes the others. On a short window the Export
  menu stays inside it and scrolls.
- A click on empty canvas clears the selection, a multi-selection too.
- A saved-credential rule under Discover devices is one line again:
  match, value, credential and remove side by side.
- The breadcrumb above the canvas names a folded group or a device, never
  by its id.
- A Catalyst 9400 chassis (C9404R, C9407R, C9410R) classifies as a switch.
- The Views panel's help line reads as a sentence.

## 2.12.4 — 2026-10-22

**Stay inside these subnets is a boundary again**
- A crawl with subnets listed under *Stay inside these subnets* no longer
  logs in to anything outside them. Since 2.7 a neighbour on a private
  address was followed regardless, and on a real network every address is
  private, so a survey of one /24 walked three hops into the rest of the
  estate. A neighbour outside the subnets is still drawn from what its
  neighbour said, and never dialled, so its own neighbours are never seen.
  A seed you typed is always dialled. Both engines, the default gateway
  and the address chosen from a device's ARP table follow the same rule.
- **Discover everything**, a tick under the subnets, is the old behaviour
  on purpose: every neighbour of a kind ticked under *Log in to* is
  followed wherever its private address is, and the subnets then only add
  public ranges the crawl may enter. Off by default, remembered with the
  scan and in a profile. The note beside it, the dry run and the first
  line of the debug log all say which run you have set up.

**Catalyst 9400**
- A Catalyst 9400 chassis (C9404R, C9407R, C9410R) now classifies as a
  switch. The model list knew the family name and the one 9600 model it had
  met; a Catalyst 9000 is now recognised by the shape of its model number,
  so the next one needs no entry.

**Dependencies**
- `rustls-webpki` 0.103.16 and `webpki-roots` / `webpki-root-certs` 1.0.10,
  for this week's advisories on certificate verification and the bundled
  roots; they are what the collector's HTTPS clients verify device APIs
  with.

## 2.12.3 — 2026-10-17

**The strip's menus show again**
- Filter, Arrange, the grid, the page and the zoom menus in the canvas
  strip opened without showing anything since 2.10.0: the strip clipped
  whatever hung below it. They show now. The test that watched them was
  measuring where the panel was rather than whether it could be seen; it
  now checks what is under the pointer, for every menu in the strip.

**Dependencies**
- `rustls` 0.23.46 and `zip` 9, for the advisories published this week.
  The one remaining copy of the older `zip` is inside the updater plugin's
  path for zip-wrapped Windows updates, which these releases do not use;
  the reason is written beside the audit's ignore list.

## 2.12.2 — 2026-10-11

**The page fits around the diagram**
- *Fit page to content* draws the sheet around what is on it. A diagram
  that had drifted to the right no longer keeps an empty half-sheet on the
  left; a diagram smaller than one sheet gets a full-size sheet centred on
  it, and one that already sits inside the starting sheet keeps it. *Fit
  view* fits that sheet, so the diagram fills the window.

**Racks**
- A vertical PDU is drawn as a bar down the post, wide enough to read, with
  its name along it and a socket for each outlet; power cords land on the
  socket they are plugged into. The SVG and DXF exports draw the same.
- A zero-U item can stand down either post: choose it and press *Move to
  the left post*, or back to the right. The faceplates make way on that
  side, and the exports follow.
- A chosen box in a rack shows a grip and a bar along its bottom edge. Drag
  the bar to make the box taller or shorter by whole U — the top stays where
  it is, the new span is previewed, and a span another box holds is refused
  with the reason. The inspector's *Rack units* field still works.

## 2.12.1 — 2026-10-10

**A new signing certificate, under the new name**
- The Windows installer is now signed by `corelens.us Code Signing`, issued
  by the app's own root, `corelens.us-Root-CA` (valid to October 2036).
  Builds up to 2.12.0 were signed by the Coreview-era certificate; a machine
  that trusted that root must import the new one as well before this
  installer, and every one after it, validates. The steps are in
  `docs/INSTALL-WINDOWS.md`.
- The root's public certificate ships inside the installer, in the
  application's folder, as well as beside it
  on the release page, so it is to hand on every machine the app is on.
- The build fails if the certificate in the repository's secret is not the
  one published in `brand/`, so the install notes always describe the
  certificate that actually signed the file.

## 2.12.0 — 2026-10-10

**Coreview is now Corelens Desktop**
- The app has a new name. It installs as **Corelens Desktop**, beside the
  Coreview it replaces rather than over it; uninstall Coreview once
  Corelens Desktop has opened your projects.
- Nothing is left behind. The first time Corelens Desktop starts, it copies
  what Coreview kept on this computer into its own folders: every project
  and folder, the saved logins (still encrypted), the settings, the logs
  and diagnostics, the view settings, each project's undo history and any
  unsaved recovery copy. A vault key kept in the system keychain is moved
  across, so the vault still opens by itself. Coreview's own folders are
  copied, not moved, and are never touched again.
- `.coreview` project files, and icon folders described by a
  `coreview-stencils.json`, open as before. New exports are `.corelens`.
- Close Coreview before the first start of Corelens Desktop, so what is
  copied is what was last saved.

**Tools, dissolved**
- The Tools screen is gone, and what it held lives where it is looked
  for: **Compare runs** in the panel's Monitor group; the two imports
  behind **Import…** in the top bar, side by side, then the one chosen;
  **Racks**, **Inventory** and **Settings** on the rail.
- The rail is two blocks: the modes that keep the diagram — Diagram,
  Discover, Monitor, Paths, Backups, Terminal — then, after a rule, the
  screens that take its place — Addresses, Racks, Inventory — with
  Settings at the foot. Ctrl+1 to Ctrl+9 follow that order.
- Every full screen has the same frame: *Diagram › its name* along the
  top with its tabs beside it, a tree down the left where it has one,
  content held to a readable width. **Esc**, or *Diagram* in that line,
  goes back to the drawing; there is no separate Back button.

**The address register as a workbench**
- The subnets down the left as a tree, each with how full it is; the
  chosen subnet's addresses on the right; **Allocate**, **Split & merge**
  and **Hierarchy** above them, starting from that subnet. Three views —
  Addresses, Utilisation, History — and the sites, tenants and fields
  behind a cog.

**One way of typing a filter**
- The search, the dock's lists and the register share one grammar: words,
  `field:value`, `-` to leave out, quotes for spaces. `status:down`,
  `type:router`, `tag:lab` and `kind:address` work where they mean
  something, and the dock lights what it kept on the canvas.
**The start screen**
- Before the first project, three ways in: **Map a network** from one
  address or name — a project is made, named after that address's /24 and
  the date, and opens on Discover with the seed already in — a blank
  project, or an import. The samples show the network each one draws,
  from its own devices. Once there are projects, the list comes first and
  the samples are a row of names beside it.

**Accessibility, built in**
- The rail is one stop for Tab: the arrow keys, Home and End move along
  it and Enter opens the item; **Ctrl+1** to **Ctrl+9** go straight to its
  first nine items from anywhere, and holding Ctrl shows the digits.
- Buttons and fields are at least 32 px tall, small buttons and tabs at
  least 28, checkboxes 18; the focus ring sits just outside a control's
  border instead of over the next one, and a field shows focus with a
  ring as well as its border.
- A table row that does something when clicked takes Tab and Enter, and
  Up, Down, Home and End move between rows; moving through the
  monitored list no longer nudges the device the last row selected.
- A device's recent-status strip takes focus: Left and Right move a cursor
  along it, with the time and status at the cursor printed underneath —
  and, with no cursor, the time and status now.
- High contrast is a bigger, heavier build: never under 115 %, controls
  with two-pixel edges, links underlined, the open tab marked by a heavy
  underline, the row under the pointer outlined. It is in the command
  palette as well as Settings.

**What a link is, in its line**
- A bundle is drawn as a double line, a tunnel dashed, a logical (layer-3)
  hop dotted and a transit circuit heavier, so what a link is still reads
  when its labels are hidden. Corelens works the kind out from what a
  crawl found — a port-channel's members, a tunnel, a routed hop — or from
  a WAN cable type; **Kind** in the link's inspector sets it by hand. A
  line style chosen on the link still wins. The export draws the same.
  Discovered tunnels used to be dotted and layer-3 hops dashed; they now
  follow the kinds.
- Orthogonal links turn with an 8 px corner.
- Port chips that would land on each other — two neighbouring devices'
  chips, say — are slid apart along their own links. A device with more
  than three links shows *5 links* under its name and keeps its chips
  until the link or the device is selected or pointed at, or you zoom in
  past 120 %.
- A traced path puts an arrow on each link along it, pointing the way the
  packet goes, and takes them away again when the trace is cleared.

## 2.11.0 — 2026-10-10

**Arrange by layer**
- The layered arrangement is a button beside Fit, and goes by that name
  everywhere it appears. Tiers are 160 px apart and neighbours 96 px; the
  order within a tier is settled by barycentre sweeps in both directions,
  keeping the order with the fewest crossings; each device is centred over
  what hangs off it; a fan of more than twelve single-link devices wraps
  into two rows under its parent; a group the types say nothing about is
  ranked from the device fewest hops from the rest of it.
- A device moved by hand after an arrangement is pinned: the next
  arrangement leaves it where it was put, gathers what hangs off it
  underneath, and says how many it left. **Unpin moved devices** on the
  Arrange menu releases them. **Lay out radially** is on the Arrange menu
  as well.

**The words for a device's health**
- *Up* for a device that answers, *Not checked* for one no check has run
  against — a different thing from *Down*, a check that got no reply. Not
  checked shows as a dashed outline, not a filled dot, because nothing was
  measured. The top bar's four health counts are buttons now: each opens
  the monitored list it stands for, Down filtered to the down devices. A
  project no check has run on says so, with Start checks, at the top of
  the list.

**Discover and the terminal dock on the right**
- Discovering devices and the terminal open down the right of the window,
  beside the inspector rather than in place of it: Discover at a narrow
  column with its step headers staying in sight and a footer carrying the
  Discover button and a one-line summary of the run; the terminal at half
  the window with its session tabs and its own footer. The wide tables —
  the monitored objects, the paths, the backups — stay along the bottom.
  The side is kept per tab, so moving one does not move the others.

**Clusters: chips, a breadcrumb and the dock as a tree**
- A device holding six or more folds to a 22 px chip that says what is
  inside and the worst of it — *12 access · 2 down* — and opens on a
  click, with the view brought to the fan. Zoomed out past 40 %, where
  the labels go, every such fan folds on its own; **Fold fans when zoomed
  out** on the Arrange menu turns that off. A breadcrumb at the top-left
  of the canvas names the way back in and how much is folded.
- **Collapse by site** folds each site (or group) into one box with a
  chip; **Collapse below** a role folds the fans under every device of
  that role; **Expand everything** opens all of it.
- The Monitored objects table is a site › role › device tree, links under
  each site. A branch counts what it holds and what is wrong; the
  branches that will not fit the panel fold first, the one holding the
  canvas selection stays open and its row comes into view, and a branch
  opened or closed by hand stays as it was left.
- The strip's menus close on Escape and on a click elsewhere, as the top
  bar's export menu already did.

## 2.10.0 — 2026-10-10

**The interface, redesigned**
- One graphite palette with a faint blue bias replaces four unrelated
  greys; status colours brightened so that *down* is the brightest of the
  four; the type scale re-valued so that body text is 14 px and nothing in
  the chrome is under 11 px; one uppercase treatment, for section
  headings only.
- A device's colour is what it is — seven families instead of twenty-six
  tints — and never changes with its health. Health is drawn beside the
  glyph: a ring and a badge for warning and down, a dot for healthy,
  nothing for a device nobody has checked. "Unknown" no longer prints under
  every node, a link nobody watches is a neutral grey, and a warning link is
  dotted as well as amber.
- The top bar: one health strip with dim zeros, **Start checks** as the one
  filled button that becomes a running pill with **Stop**, names that
  ellipsise instead of clipping, and the clock in sight on every screen.
- One strip of icon buttons above the canvas replaces two rows of word
  buttons and the floating drawing bar; Save, Undo and Redo move to the top
  bar; the page tabs are underlined.
- The dock shows the group the rail has chosen first, with underline tabs;
  the lists get a head with the filter and **All · Problems · Down**; a grip
  resizes the dock, a button maximises it, and a strip at its top says when
  anything is down.
- The inspector summarises the diagram when nothing is selected and names
  the selected device in its title.
- The targets table and the address register follow one contract: fixed
  columns, numbers right-aligned, identifiers in mono, a banded meter.
- The palette lists the network's shapes first as rows; one empty state
  speaks for every panel; Settings sits in two panes with a section nav.
- A chrome icon set replaces every borrowed Unicode symbol.
- A zoom-driven level of detail was built, measured on a production build
  against the canvas benchmark, and left out: it made nothing faster and
  zooming a 5,000-device page slower. The far view keeps the rule it had.

## 2.9.0 — 2026-10-09

**Updates**
- Tools → Settings has **Check for updates**: one request to this
  repository's GitHub Releases for the newest release's manifest, sent only
  when the button is pressed. It says you have the latest version, or names
  the newer one with its date and notes and offers **Install and restart**,
  which verifies the download's signature against the key built into the app
  before running the installer; a download that fails that check is refused
  and says so.
- **Check automatically when Corelens starts**, beside it, is off until
  ticked. With it on, the same request goes out at start and a newer
  release is announced by an **Update to …** button in the top bar. With it
  off, which is the default, Corelens contacts nobody.
- Every version is now published as a GitHub Release, with the installers,
  their updater signatures and checksums, and these notes beside them.

## 2.8.0 — 2026-10-09

**Backups**
- A backup can be taken over SNMP from Cisco IOS, IOS-XE and NX-OS: with
  the new tick on the Backups tab, each device is asked — one write into
  Cisco's configuration-copy table, with a read-write SNMP credential — to
  send its running or startup configuration to the SFTP server named under
  Tools → Settings, and Corelens collects the file from there and files it
  like any other capture, so history and before/after work unchanged. The
  SFTP server and its login live in Settings; the login is a vault kind of
  its own and is never offered to a device. A device without the table, or
  one that refuses the write, is read over SSH as before, and the run says
  why. Built from the MIB's definition; unverified on hardware until a
  Cisco has answered one.

## 2.7.1 — 2026-10-08

**Documentation**
- README, the Windows install guide, the signing notes and the architecture
  notes brought up to date: the installers CI publishes and their artifact
  names, the dependency and command counts, and where secrets live.
- The user guide describes every saved login being tried wherever Corelens
  logs in.

Nothing in the application changed since 2.7.0; this release rebuilds both
installers from the same code.

## 2.7.0 — 2026-10-08

**Discovery**
- Every login saved in the project is tried on a device that refuses the
  first, then any second login typed for the run, under both engines — and
  the same everywhere else Corelens logs in: backups, the SSH terminal, Path
  check, Tracert and Path-Trace's checks from a device. Only a refused login
  moves on to the next; an unreachable device is not retried once per login.
- A **Scan** box beside each subnet: the subnet is swept for devices that
  answer on the login port, and each one found is logged into, identified as
  a switch, router or firewall, and followed like any neighbour, so devices
  no CDP or LLDP neighbour names are still found.
- Switches, routers and firewalls on private addresses are followed even
  outside the subnets listed; the filter decides only which endpoints are
  logged into.
- NVIDIA Cumulus 5 (NVUE) and Aruba switches are read by both engines, with
  their neighbours' addresses.
- A Catalyst 9600 core classifies as a switch.

**Topology**
- Point-to-point routed links (/30, /31, /127) are drawn between the two
  devices that share them, on the right interfaces, even where CDP and LLDP
  are off, and say that the shared subnet is where they came from.
- A finished run keeps its devices as finished.

**SSH**
- Reach a device through the one that found it (device-hopping SSH).
- The terminal shows each login stage, and keeps its session when you leave
  the screen and come back.

**Interface**
- The canvas filter fits its window.

## 2.5.0 — 2026-09-30

The first release in which the catalog-driven collector is what **Discover
devices** runs, and the first checked against real hardware end to end.

**Discovery**
- *Discover devices* runs the Corelens collector by default: each device is
  recognised and sent only its own OS's read-only commands; CDP/LLDP
  neighbours, the default route's next hop and neighbours known only from
  ARP are followed within the hop, device and subnet limits. A next hop
  outside the private ranges is followed only when a subnet limit names it,
  so a login is never offered to a provider's router unasked. The classic
  crawler stays selectable.
- The run survives a tab change, lists each device that failed with the
  reason, and says which command a device last answered.
- A FortiGate's policies, address objects, FQDN resolutions, managed
  FortiSwitches and FortiAPs are read over its REST API when an API login
  is chosen; the login carries its HTTPS port.
- ArubaOS-CX switches are asked their own LLDP and MAC-table spellings.

- A stuck device no longer ends the run; Stop stops at once; a sidecar that
  stops answering is replaced.
- FortiOS 7.6 replies that ntc's templates refused are read by Corelens's own
  readers; a FortiSwitch has its own catalog.

**Topology and paths**
- The diagram's rows are the distance from the seed again, and devices seen
  on switch ports sit under their switch.
- Hosts known only from a firewall's ARP table hang off its interface, with
  their maker.
- A tunnel reached through itself no longer overflows the stack; a switch
  that only switches the frame no longer hides the firewall as first router;
  missing zone knowledge is Undetermined, not Deny.
- Identity and placement: all-zero MACs, placeholders sharing a first label,
  one cable claimed from both ends, known neighbours behind a router, crowds
  beside a placed box, two strangers on a port.
- Path-Trace from a LAN host starts at the gateway, not at a switch whose
  management address shares the subnet.

**Backups and tools**
- FortiGate and FortiSwitch backups read `show full-configuration`, send no
  `enable`, and allow 300 s per command.
- Tracert from a device shows each hop as it arrives and keeps them when the
  time limit is reached.

**Secrets**
- SNMP trap-host communities and RADIUS/TACACS server keys are scrubbed from
  support captures; a FortiGate's `ENC …` blobs never reach a database row;
  a parse error's quoted line is scrubbed.

**Sidecar**
- A slow SSH banner is waited for; a session a timeout closed is reported
  closed; a failed open closes its connection; the escalate step passes the
  vocabulary; FortiOS paging is restored outside the VDOM; an unlisted VDOM
  is refused.

**Packaging and build**
- Batch files are ASCII with CRLF, so the Windows build runs them as written.

- The sidecar starts with no console window on Windows.

Not in this release, logged: Tracert and Collect surviving a tab change
, a cable between two uncollected neighbours on the review,
VRF-aware next-hop resolution, and the EVE-NG platforms.
