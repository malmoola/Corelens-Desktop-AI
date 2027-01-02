# User guide

## What Corelens needs

- **Windows:** Windows 10 or 11, 64-bit. The window is drawn by Microsoft's
  WebView2 runtime, which comes with Windows 11 and current Windows 10. If a
  machine does not have it, the installer downloads Microsoft's small
  WebView2 setup program from `go.microsoft.com` and runs it, so that one
  install needs a way out to the internet. On a machine with no way out
  and no WebView2, install Microsoft's WebView2 Runtime first. The
  installer is for the whole machine and asks for an administrator's
  approval.
- **Mac:** macOS 11 (Big Sur) or later, with Safari 16.4 or later. The
  same app runs on Apple Silicon and Intel Macs.
- **Your network.** Corelens reaches devices from this computer, over its
  own connection (your VPN, if you use one). What this computer cannot
  reach, Corelens cannot either. On a Mac, allow Corelens to use the local
  network when macOS asks; refusing stops discovery and checks of devices
  on your local network.
- **AI is optional.** Everything else works without it. To use the chat you
  need an account with Anthropic, OpenAI (or a compatible server) or
  Snowflake, or an AI program on this computer (Ollama, LM Studio or any
  server that speaks OpenAI's Chat Completions) with a model that can call
  tools.

There is no account to make. Without a licence file Corelens runs as a
14-day trial (see *The licence*).

## Quick start

1. **Open a sample.** On the start screen, pick one of the samples. Its
   checks point at documentation addresses and at this computer, so one
   device comes up healthy and the rest go down. Press **Start checks** in
   the top bar to watch that happen, then stop it.
2. **Map a real network.** Back on the start screen, under
   **Map a network**, type the address of one switch or router this
   computer can reach and press **Start discovery**. A project is made and **Discover**
   opens with that address filled in.
3. **Give it a login.** Type the SSH user and password for this run, or
   save them under the project's **Settings**, in **Saved logins**. The
   first time, Corelens asks for a passphrase to make the encrypted vault
   (**Create vault**). A saved login belongs to the project it was saved in.
4. **Discover.** Choose how many hops to follow and the subnets to stay
   inside, then start the run. Devices fill a table as they answer. Review
   what was found, then draw it.
5. **Watch it.** Give the devices and links you care about a probe, press
   **Start checks**, and the diagram shows what answers and what does not.

Each step is described in full below. **Help** opens this guide inside
Corelens, and **Search the guide** finds a word anywhere in it.

## Create a project

The first time Corelens opens there are three ways in:

- **Map a network.** Type the address or name of one switch or router and
  choose **Start discovery**. A project is made for it — named after that
  address's /24 and the date, which you can change — and it opens on
  **Discover** with the address already in the seeds, ready for a login
  and a run. (It needs the installed app; a browser cannot reach devices.)
- **Create a blank project.** Fill in the name, and — because these end up
  in the exported report — the customer, site, change ticket and engineer.
  You can edit all of it later: click empty canvas and the inspector shows
  project fields.
- **Import a project** someone exported.

Once you have projects of your own the screen lists them instead, with
**Create project**, **Import projects** and **Export projects** above the
list.

A project you open, make, import or take from a sample opens on its
diagram, whichever screen the project before it was left on; only
**Map a network** opens on Discover.

To see the app working immediately, pick one of the four samples — each card
shows the network it draws. They use documentation address ranges plus
loopback, so one node comes up healthy and the rest go down. That is the
point: you get both states without touching a live network. With projects of
your own the samples are a row of names beside the list.

## Workspaces

A workspace holds one customer's projects. Every project is in exactly one
workspace, and what belongs to that customer stays with its workspace: the
logins its projects share, its own local-only switch, whether assistants
connected through the AI bridge may use its projects, and its documents
folder.

**Unassigned.** Until you put a project somewhere it is in Unassigned, which
is no customer's. It always exists, cannot be renamed or deleted, and
cannot keep logins for every project in it. A new project goes there when
no workspace is chosen, and a project whose workspace has gone lands there.

**Making one.** On the project screen, **New workspace** under
**Workspaces** asks for a **Workspace name** and offers the tick
**Local only: the chat in its projects asks only a model on this computer**;
**Create workspace** makes it. The welcome's last step offers to make the
first one in the same way. A name is at most 80 characters, and no two
workspaces may have the same name, ignoring case and the spaces around it.
A new workspace lets no assistant in until you allow it. When you create a
project, or start one with **Map a network**, **Workspace** says which one it
goes in. It starts at Unassigned, or, for a new project, at the workspace
the list is narrowed to; **New workspace…** makes one there.

**Finding your way.** Once there is more than Unassigned, the list is
grouped by workspace, and the rail lists **All workspaces** and each
workspace with how many projects it holds; pick one to narrow the list to
it.

**Renaming one.** **Rename** beside a workspace's name in the list. The
same rules for a name apply.

**Moving a project.** **Move to workspace…** on a project's card. Before it
moves, Corelens says what it leaves behind and what the workspace it joins
allows: the logins kept for every project of the old workspace can no
longer be used in it, those of the new one can, and whether the new one is
local only and lets assistants in. Its diagram, runs and history go with it,
and so do the logins kept for that project alone. **Keep it where it is**
leaves it.

**Deleting one.** **Delete workspace** deletes every project in it for good,
with their diagrams, runs, captures and history on this computer, and the
workspace's own settings, the logins kept for every project of it, the key
they were sealed with and the log of where they were used. You type the
workspace's name to confirm. It is refused while a configuration change in
one of its projects is waiting for a decision, under way or waiting on a
device's confirm timer. Each project's records in the ledger stay, numbered
and hash-chained, with their content erased, and the application's chain
records each deletion; **Save the workspace’s ledger** in the same dialog
saves them first, content included. Deleting a workspace does not reach
copies of its projects in the company's shared folder, the backup and
export folders its projects wrote to, or vault and ledger exports saved
earlier.

**Its switches.** A workspace has two switches of its own, which hold for
every project in it. Open one of its projects and go to **Settings** →
**AI in this project**, where the part headed with the workspace's name
shows **Local only for this workspace: questions go only to Ollama or a local AI server on this computer**
and **Let assistants use Corelens in this workspace**. The same two
switches for every workspace are listed on the start screen under
**Settings** → **AI** → **Each workspace**. Each combines with this
computer's switch so that the stricter holds:

- Local only is on in a workspace where its own switch or this computer's
  is on. While this computer's is on, it holds in every workspace and the
  workspaces' switches are held until it is turned off.
- An assistant can use a project only where its workspace lets assistants
  in, the AI bridge itself is on, and local only is off for that workspace.
  Where the workspace keeps assistants out, or no project is open, only
  the status call is answered; every other call is refused, saying why,
  and written down. While local only holds, the AI bridge stops
  listening, and any call that still reaches it, the status call too, is
  refused and written down; with the bridge off nothing answers at all.
- The documents folder has no setting for the whole computer: each
  workspace has its own, chosen under the project's **Settings** →
  **AI in this project**, and only that workspace's projects search it (see
  *Your documents and runbooks*).

Workspaces that existed before assistants were asked about per workspace
kept letting them in, as every project did. A notice on the start screen
under **Settings** → **AI** names them, with **Keep assistants out** beside
each, until **Got it** puts it away.

**In an export, a package and the shared folder.** A `.corelens` package,
a folder export and the shared folder's copy carry the name of the
project's workspace and two switches: whether local only held there (from
the workspace's switch or that computer's) and whether assistants could use
it. Nothing else of the workspace goes with it. A project brought in joins
a workspace only when you choose one, and joining never makes it less
private: the stricter of the two wins. *Move a project to another machine*
and *Share projects through a company folder* say how.

### Logins a whole workspace shares

A login can be kept for one project or for every project of the project's
workspace. In an open project, under **Settings** → **Saved logins**, a new
login's **Kept for** is **This project** or *Every project of* the
workspace's name. Kept for the workspace, every project of it, now and
later, can use the login and none of another workspace can; it is listed
inside those projects only, never on the start screen. Unassigned is no
customer, so a login saved in one of its projects is kept for that project
alone. Saving a workspace's login
again for this project alone takes it out of the workspace: the other
projects lose it.

**A vault per workspace.** There is one vault and one passphrase. Within
it, each workspace's logins are sealed with a key of the workspace's own,
made the first time one of its logins is saved and kept sealed by the
vault's key. Logins a workspace kept before this are sealed again under its
key at the next unlock. Deleting the workspace deletes its logins and that
key, and the rows are overwritten in the database rather than only marked
free. Earlier exports of the whole vault or of a project still hold those
logins, under the vault's passphrase.

**Moving them as a file.** *Export the logins of* the workspace writes only
the logins that workspace keeps for all its projects, sealed under a
passphrase you type for the file, after asking for the vault's passphrase
again. *Import logins into* a workspace makes each login in such a file one
of every project of that workspace. A login the workspace already keeps is
not added a second time: the page says how many were there already, and names
any that is kept there with another password, key or user, which is left as
it is. Two logins of one name with different passwords both come in. A login
that was typed on this computer and is the same as one in the file gets the
file's beside it, and the page names it: a shared project finds its login by
the one in the file.

**The workspace's use log.** **Where they were used**, under the saved
logins, has **Show the log of**: **This project** or the workspace. The
workspace's log lists every use of a login it shares, from each of its
projects, and uses made while no project of it was open; a project's own
logins are not in it. A line says which login (by its name), what it was
used for, on which device (with the port, where a device was logged in to on
another than 22), when it was last used and how many times; uses
for the same thing on the same device within an hour are one line. It never
holds a password, community or key. It is kept on this computer, up to
20,000 lines for each project, plus 20,000 for each workspace of uses made
while none of its projects was open, so a workspace's log can hold more
than 20,000 lines in all; **Clear the log**,
**Export CSV…** and **Export JSON…** apply to the log shown. A project moved
to another workspace takes its lines with it. Deleting the workspace erases
every line of its logins' uses, from whichever project they were used in.

## Draw

Drag anything from the left palette on to the canvas. Drop it, then click it and
rename it in the inspector.

The shapes are Corelens's own and describe what a device *is* — router, L3 or L2
switch, firewall, load balancer, WAF, patch panel, PDU, UPS and so on — not whose
it is. Type the vendor and model into the inspector; the shape stays the same.

A dropped device brings generic defaults for its class: a number of ports and how
they are named (`{n}` is the port number), its height in rack units, and an empty
**Management** address to fill in. Change any of them in the inspector. When you
label a link's ports, the port names of the device at each end are offered as
you type.

Devices are drawn as outlines. Right-click the canvas and choose **Draw devices
as solid tiles** to draw the page's devices filled with their colour instead, the
glyph in whichever ink reads on it; a device's own **Glyph** setting in the
inspector overrides the page either way. Exports match.

**Logical boundaries** — VLAN, subnet, security zone, VRF, BGP AS and OSPF area —
are sections that know what kind of area they are. Drop one, give it its
identifier in the inspector (a VLAN ID, a prefix, a zone or VRF name, an AS
number, an area), and it shows a chip such as `VLAN 20` or `AS 64500` with a dash
pattern of its own. A device inside it moves with it, as with any section. An
identifier that cannot be right — VLAN 5000, a prefix without its length — is
underlined and the inspector says why.

- **Resize** — select an object and drag a corner handle.
- **Connect** — hover a node, drag from its ring to another node, and let go
  anywhere on it: its middle, its ring or its name. Each end is put on the side
  facing the other device, and goes round to the side that faces it when you
  move or arrange the devices. Let go on a point of the ring on that side and
  the end stays at that point instead, until you let it go again. No port is
  named until you give one. Where a link already ends on the ring, a
  drag from there to another node draws a second link and leaves the first
  alone; a drag along the ring moves that end round it.
- **Multi-select** — drag on empty canvas, or Shift-click (or Ctrl-click; Cmd-click
  on a Mac) to add one device or link, or to take it out. Shift held with a drag
  still moves the view.
- **Lasso** — hold `Alt` and drag a freehand outline on empty canvas; what it goes
  round (by its middle) is selected. `Alt+Shift` adds to the selection.
- **Several links at once** — a box or a lasso also selects every link it is
  drawn across, whether or not a device is in it; the links light up while
  you draw. `Ctrl`-click adds a link to the selection or takes it away.
  `Delete` removes them together (one undo brings them back), a right-click
  on one of them offers **Delete N selected links**, and the details panel
  sets cable, path, line style and width for all of them. A link shows the
  handles it is reshaped by only when it is selected alone.
- **Grid snap** — the magnet button in the strip above the canvas (or
  `Ctrl+Shift+G`) makes a dragged object land on the grid, unless it is lining up
  with a neighbour: the alignment guides always win. Holding `Alt` while dragging
  does the opposite of the setting for that drag. Saved with the project; off to
  begin with.
- **Stacking** — `Ctrl+]` / `Ctrl+[` bring forward or send backward a step,
  `Ctrl+Shift+]` / `Ctrl+Shift+[` to the front or back; also on the right-click
  menu. A selection moves as a block. A filled box at the back is under the
  links as well as the devices; names and port labels that land on it are
  written in ink chosen for its fill.
- **Box around the selection** — on the right-click menu of a device or a
  selection: draws a rounded box sized to fit, with room for the names, and
  puts it behind everything. One undo takes it away.
- **Pan** — middle-drag or right-drag, or hold Space and drag. **Zoom** — the
  wheel zooms to the cursor and Shift+wheel scrolls; pinch on a trackpad.
  Settings ▸ Display can make the wheel scroll like a document instead, with
  Ctrl+wheel zooming. `Ctrl+=` and `Ctrl+−` zoom, `Ctrl+0` is actual size.
  The canvas toolbar shows the zoom as a number; click it for 25, 50, 100,
  200 and 400 %, Fit view and Actual size.
- **Grid** — on the canvas toolbar: lines, dots or none. The gap doubles or
  halves as you zoom so the grid stays readable on screen, with a heavier
  line every fifth, and grid snap lands on the grid you see. **Page grows
  with content** is on by default: put something past the edge and the sheet
  grows to hold it. Turn it off and the sheet stays the size it is; **Fit
  page to content** is then the way to change it.
- **Page** — the sheet as paper: A4, A3, Letter or Tabloid, landscape or
  portrait, which fixes the sheet to that size; **fits the diagram** lets it
  grow again. A page given a size is exported and printed at that size: its
  SVG, PNG and PDF, its sheets and its print, with nothing more to choose.
  The Export menu asks for a **Page** of its own (**Fit the diagram**, or a
  size and a way round for that export) only for a page that has none. With
  **Fit the diagram** the file is the drawing and a margin round it, on the
  ground you are using, however large the page on screen is.
  **Show the print margin** draws the 10 mm line a printer keeps
  clear. **Rulers** along the top and left count from the page's corner in
  millimetres or inches, at whatever the zoom is. A unit on the canvas is
  1/144 inch, and under Export ▸ **Print / save as PDF** the **Print scale**
  can be 1:1, so an A4 page prints as A4.
- **Right-click** anything for its menu.

Shortcuts: `Ctrl+S` save, `Ctrl+Z` undo, `Ctrl+Y` redo, `Ctrl+D` duplicate,
`Delete` remove, `F` fit view, `Shift+F` zoom to the selection, `Ctrl+F` find a
device, `?` every shortcut.

**Zoomed far out on a large diagram** (below 40%, on a page of 500 or more
objects), device names, status lines and badges, connection handles and link
labels are not drawn: they are too small to read, and leaving
them out keeps a large diagram moving. Devices can still be dragged; zoom in to
connect, read or click a link.

**Further out still** (below 20%, or with more than 600 devices in the window),
a page of 500 or more objects is drawn as one overview: each device a small
block in its colour, each link a line, folded fans as their chips. You can pan,
zoom, click, box-select, lasso, drag devices, open a device's menu and use
Find on it. Link labels, port chips and single links are for closer in: zoom
in, or double-click, and the devices themselves come back, nearest the middle
of the window first. A large page opens this way, so it is on screen in well
under a second. Paper and exports are always made from the whole page. To
have large pages drawn as devices at every zoom, clear **Draw a large page as
an overview when far out** in the **Arrange** menu.

**Undo** goes back two hundred steps, and the steps are still there after you
close and reopen the project — unless the project was changed somewhere else in
between. An import, a sweep's hosts or one drag of the eraser is one step,
however much it brings or takes away, and Undo and Redo both show the page
they change. They are kept on this computer only, never in the project file or an
export.

**Text boxes.** Double-click empty canvas to write text there. A text box (or a
callout) keeps its line breaks: `Shift+Enter` starts a new line, `Enter` finishes.

**Change notes.** Drop a **Change note** from the palette for a list of steps
with boxes: click a box to tick or clear it. The text is edited in the
inspector, where a line that starts `- [ ]` is a box.

**Label text.** Open **Name text** under a device's name, or **Label text** and
**Port label text** under a link's labels, to set bold, italic, size, colour and background; a device's
name can also be aligned left, centre or right. Exports match the canvas.

**Automatic layouts.** There are four, in one list behind the arrow beside
the **Arrange by layer** button, which stands beside Fit and runs the first
of them.

**Arrange by layer** draws the page the way a network is drawn on paper: the
way out at the top, then the edge, the core, distribution and access, and
what is plugged into them at the bottom. Every device is given the room its
symbol and its name take, so no name sits on another. Two devices that are a
redundant pair stand side by side, with what they share under the middle of
them; two switches of one kind that feed the very same devices are read as
such a pair, and the spines of a fabric stand over all its leaves. The
switches and hosts under one device stand beneath it by kind, each kind on
one row where the page has the width for it, on two where it has not, and
on more only where there are more than about two dozen. A second row is
set half a place along from the first, so that the link to a device in it
passes between two of the row in front. A switch with an access point or
two under it keeps its place in the row, and they hang straight below it.
Where the branches of a network are too many for one page's width, whole
branches (a distribution pair with everything under it) go into a second
band below, and the band above is opened for the links that pass to it.
Where dozens of switches are cabled straight to one core, they stand on
several rows under it, each a little aside from the one in front, so that
the link to every one of them passes between two symbols, and what has
branches of its own stands under them. Of the ways a page could be drawn,
the one is kept that a window shows largest with the fewest links through a
device that is not one of their ends, counted where the page draws each link
(straight, curved or with corners). Up to about 120 devices a link keeps
clear of the names as well; on a larger page it may pass behind one, and on
one of many hundreds a size that can be made out comes before the last few
links. Two routers that are each cabled to one of a pair stand on the side
of the one they are cabled to. A device that cables run
past on their way down (a load balancer beside the core's own link to the
switch behind it, a router between the firewalls and their switch) stands
beside those cables and not under them. A firewall pair on a stick, or the edge routers of a
fabric with their provider over them, stands beside the core or spines it
shares its switches with rather than at a corner of the page. Each section,
and each site where the devices name two or more sites, is laid out as a
block of its own; the blocks stand side by side with the same layers level
across them, in the order of their names; more than four or five stand in
rows of blocks where that shows them larger. A section is put on the side,
or let down as far, as lets the links between it and the rest pass. A drawing narrower than the
sheet stands in the middle of it, and the page is shown whole after a
press, also when everything stood where it belongs already. A switch a discovery drew without learning its part is placed by
what it is cabled to, not by its symbol. It has no limit on the number of
devices.

**Lay out as hub and spoke (hub in the middle)** puts the device the network
branches at in the middle and its branches around it: of the devices with
the most branches, the one highest up, so the main switch and not the
switch with the most cameras on it, nor the firewall in front of the core.
What hangs off a device stands in one fan round that device, turned away
from the hub, and under or over a redundant pair, never beside it. The fan
is let out until every link in it has a clear way, however the page draws
its links, so a branch of twenty switches is a wide one. On a page of more
than about 120 devices a large fan stands on several arcs, one behind the
other, with every link clear of the symbols where the page draws it. The branch the internet is on stands at the top. The others
follow in the order of their names, but branches cabled to each other stand
side by side, so that such a link does not cross the middle. Select one
device first and that device is the hub. A hub that is a redundant pair
stands side by side in the middle, and nothing is placed on the line
through the two. A network whose switches, routers and firewalls stand mostly
on one ring is drawn as that ring, whatever hangs off it outside it, with a
redundant pair that is part of it side by side at the top; a few switches in
a ring among many others are branches like any other, and two routers or
firewalls between the same way out and the same core are no ring but stand
side by side. Where the devices name several
sites, each site is a star of its own, and the stars stand in rows once
one row of them would be more than three times as wide as it is high. It
suits a hub and its branches; a campus of many hundreds of devices in
three layers is drawn far smaller by Arrange by layer.

**Lay out as a mesh (force-directed)** lets links pull and devices push. It
suits a network with no top and no bottom, and takes up to 1,500 devices.

**Tidy the layout**, under the line at the foot of the list, keeps the
arrangement you have. Devices put down by eye in a row, up to about half a
symbol off it, are set level; a row a layout made is left as it is, and a
device you have since moved is set back level with it. Along a row, devices
and names that sit on one another are opened up by the least that makes
room. What still lies on something else is moved clear and no further: a
row goes down as a row, and the rows under it go down with it, so the gaps
between them stay. A row that holds a locked device stays where it is, and
the row above it moves up instead.
A drawing that is not rows, a mesh or a star, keeps its shape: only what
lies on something else moves, and a mesh too crowded for that is opened
evenly, a little at a time. One press is the whole of it; a second finds
nothing to do. Nothing is rearranged, and a device you placed by hand stays
placed by hand. To clear the names of a mesh, press Tidy after it. On a page
with no rows on it the message says so, and names Arrange by layer.

Every one of them is one undo step, and refits the sheet to the drawing.
Asked for again on a page nothing has touched since, a layout leaves every
device where it is, adds nothing to undo, and the status line says so; move,
add, remove, lock or relink a device and the next press lays the page out
afresh. After a layout of the whole page the view goes to the whole drawing,
as Fit shows it. After Tidy, or a layout of a selection, the view stays where
it is unless part of what was laid out is no longer in the window.

A locked device, or a locked section with all it holds, stays exactly where
it is and the rest is placed around it. A device you move by hand after a
layout is pinned: Arrange by layer, hub and spoke and the mesh leave it
where you put it and gather what hangs off it beside or under it;
**Unpin moved devices** on the Arrange menu releases them. With two or more
devices selected, only the selection is laid out, where it stood and clear
of everything else on the page: in a shape that has room there, where
there is one. A section keeps exactly the devices it
held, and is redrawn round them; no other device comes to stand in it. Notes,
text and drawn boxes stay where they are, and the drawing stands clear of
them, except a box drawn round some of the devices, which only stays. No
layout changes how a link is drawn.

**Saved views.** Right-click the canvas and choose **Save this view** to remember
where you are and how far in, as *View 1*, *View 2* and so on for that page.
`Alt+1` to `Alt+9` go back to them, as does the canvas menu, which can also forget
one.

**Presenting.** `F5` (or **Present** in the canvas menu) hides the toolbar, panels
and page tabs and shows the diagram alone, full screen where the window allows,
with the page fitted to the screen. The arrow keys and `Page Up`/`Page Down` move
between pages, `F` fits the page, and `Esc` comes back, to the view you had.
Nothing can be edited while presenting, by the pointer, a menu or a key: a drag
moves the view, the wheel zooms it, and a right-click offers fitting the page,
the next and the previous page, and stopping. A link kept on a device or a
note, and one written in a note, still opens at a click.

**Templates.** **Create project** → **Start from** begins with a drawing instead
of a blank page: a branch office, a spine-leaf fabric, a three-tier campus, a DMZ,
SD-WAN, MPLS L3VPN, a wireless survey or two racks. Names and addresses are
placeholders from the documentation ranges, and nothing is monitored until you
add checks.

**Racks.** **Racks** on the rail draws the project's
racks U by U on a ground of their own: posts with their mounting holes, the U
numbers down both rails with every fifth marked, a base. Give devices a rack
name in the inspector (**Rack / room**) and click **Build racks from devices**,
or **Add rack** and drag devices in from the list. A device that says no
height takes its imported template's, or 1U, a stack one U for each member,
and the message names which were taken so: **Rack units** in the inspector
changes it. A box always lands on a
whole U; a spot something else holds is refused and the message says what is
there. Click a box to move it a U at a time with `↑`/`↓`, mount it on the rear,
make it half depth (a patch panel, so something else can use the same U on the
other face), set its **airflow**, its watts and kilograms, or take it out.
**Front**, **Rear** and **Side** switch views; a full-depth box shows hatched
from behind. Whatever you add or drop lands on the face you are looking at.
A zero-U item — a vertical PDU — is a bar down a post on that face, its
name along it and a socket for each outlet, which is where its cords land.
It stands down the right post unless you move it: choose it and press
**Move to the left post** (or back to the right).
Click a box to choose it: it gets a grip to take it by and a bar along its
bottom edge — drag that to make it taller or shorter by whole U, the top
staying put; a span another box holds is refused and says why. (Its
**Rack units** field in the inspector sets the same thing by number.)
**Side** is the rack in profile: each box a bar as deep as it is, from the
rail it is mounted on — its depth in millimetres where you have typed one on
the chosen bar, otherwise most of the rack for full depth and well under half
for half depth, marked ½ — against the rack's own depth and width, set under
**Where** and shown under its name. Zoom with **Ctrl+wheel** or **−**, **+**,
**Fit** and the percentage, which puts it back to 100 %. **Export … as SVG**
or **as PNG** saves the elevations with a title block — project, racks,
place, the scale, the date and the revision — and **as DXF** writes them
for any CAD program: R12 in millimetres, on layers named RACK, U, ITEMS,
LABELS, CABLES and TITLE so the receiver can switch each off. Nothing on
the diagram moves.

Under **Where** a rack also says whether its U are numbered from the
bottom (the default) or from the top — the rails and the chosen bar count
the same way — whether it is two-post, four-post or an enclosed cabinet,
which is how it is drawn, and its revision, which the exports carry. The
line under its name gives its height in millimetres from its U count,
its width, its depth and its form; the side view's right rail is a ruler
in millimetres; and a scale bar at the foot of the stage says what five U
measure.

**Shift-click** chooses more than one box; the bar then says how many,
and **Close the gaps** packs them under the highest with no U between,
**Take out** takes them all out. The **arrow keys** move everything
chosen together, one U at a time, and **Delete** takes it out — one undo
puts all of it back. **Find in racks**, in the bar, looks for a name
across every rack, chooses the box, scrolls to it and says where it is;
Enter again goes to the next match. Under **Where**, **Copy layout** and
**Paste layout** carry a rack's patch panels, PDUs, shelves and the rest
into another rack, each at its own U where that is free; Ctrl+C and
Ctrl+V on the stage do the same for the rack that is the target.

A cable leaves its port, runs along the gap by its own box out of the
rack, down a bundle beside the frame with a lane per cable, and back in to
the other port. Select a link, or choose a box, and its cables glow while
the rest fade; click a port on a faceplate to select what is plugged into
it. A selected cable gets a bar naming its ends, with swatches: pick one
to give the link a colour of its own, on the diagram too, or × to go back
to its cable type's colour. Removing a rack with its × asks first.

A link to a device that is in no rack is not drawn on the elevation: the
box carries a count of its links out, which names each on hover, and the
rack lists them underneath. A link to a device in another rack ends in a
short stub naming that rack.

**Floor** is the room from above: each rack a footprint on a metre grid,
its heavy edge the front, standing where its row and position say — rows an
aisle apart, facing each other across it — until you drag it somewhere,
which it then keeps (**Back to its row** forgets the spot). **Turn** rotates
a rack a quarter; **Number as they stand** reads rows and positions back
off the floor. The air in front of and behind each rack is shaded cold,
hot or mixed from what its boxes do. Double-click a footprint for its
elevation; **Export floor as SVG** saves the plan.

Under the totals a rack says what someone who has built a few would notice:
that it is top-heavy, that open U between front-to-back boxes want
blanking, that a PDU is over its outlets or its rating, that a box has
both supplies on one PDU, that a stack's members are not next to each
other, or that a cable's typed length is short for the run between its
two ports. A red line is a warning and an amber one a note; clicking
either chooses the box it is about.

**⧉** on a rack's header duplicates it — size, place, limits and furniture
— beside it, under the next free name. **Print** on the racks bar prints
the racks as shown, one rack per page.

Each box is drawn as what it is: the class glyph and colour the palette uses,
a status light that follows validation, its name, and a fascia of its kind —
port blocks of eight with the uplinks apart on a switch, a few ports and
LEDs on a router or firewall, drive bays on a server, a grid of drives on
storage, outlets on a PDU, jacks in sixes on a patch panel, cassettes on a
fibre enclosure, a battery on a UPS, fingers on a cable manager, ribs on a
blank; fans and power supplies from the rear — an airflow arrow, into the
face it breathes from and out of the other, and, in a stack, its member
number. The swatches on the chosen bar give any box a colour of its own;
× takes it back to the class colour.

**What a rack holds that is not on the diagram.** Under **Add to a rack**,
click a patch panel, fibre enclosure, PDU (horizontal, or vertical zero-U),
UPS, shelf, blanking panel, cable manager, KVM, console server, monitor
drawer, a server or storage that is not drawn, or **Reserved space**, and it
lands in the rack named above the list at the first free U from the top — or
drag it onto a rack at the U you want. These live in the rack, not on the
diagram, and keep the same rules as devices. Click one to rename it, change
its height, mount it rear or half depth, or remove it. A **reservation** is
hatched, says what it is for, takes its U so nothing else is dropped there,
and is counted apart.

**Templates.** Under **Templates**, a generic set — switches by port count,
routers, firewalls, a wireless controller, a load balancer, servers in 1U,
2U and 4U, storage, a blade chassis, patch panels, a fibre enclosure, UPSs,
PDUs, a KVM, a console server — each with its U, depth, ports, supplies,
watts, kilograms and airflow. **Apply to** the selected device sets those
on it; **Add to** the rack puts a box of that template in the rack as
furniture. **Import a NetBox device type…** reads one YAML file from the
NetBox devicetype-library (CC0) for the same fields; nothing of that
library ships with Corelens, and what you import stays in your project.

**Where a rack stands.** **Where** on a rack opens its building, floor, room,
row and position, and its power and weight limits. Racks are grouped under
building › floor › room, in row and position order, and the filter in the bar
narrows to one place or one rack.

**Stacks.** **New stack** under **Stacks** names a stack, picks its technology
— Cisco StackWise-480, -160 or FlexStack-Plus, StackWise Virtual, VSS, Meraki
stacking; Aruba VSF, Backplane Stacking, CX VSF, VSX; Juniper Virtual Chassis;
HPE IRF; Huawei iStack; Extreme SummitStack; Dell VLT; Arista, NVIDIA and
FortiSwitch MLAG — and its members in order. The preset knows the ports each
member has and where they are, how many members it takes, whether it is a
ring, a chain or a pair, and what the roles are called, and the elevation
draws the cables down the side of the rack the way the vendor's guide does:
in a ring, each member's second port goes to the next member's first, and the
last closes back to the first; a pair draws its inter-switch links and its
keepalive dashed. Cables are drawn on the face the ports are on — the rear
for StackWise, the front for VSF — and a member in another rack gets a dashed
stub saying where. Every preset is built from the vendor's published guide
and says so until a stack on real hardware has been checked against it.

**Cables.** The diagram's links are the rack's patch cables: every link
between two boxes in a rack is drawn on the front from the port its label
names on one faceplate to the port on the other — blue for copper, yellow
for single-mode fibre, aqua for multimode — dashed while the link is down.
A link to a box in another rack ends in a stub that says which rack and U.
Point at a cable to read both ends; click it to select the link. The
**Cables** switch hides them. Nothing is typed twice: the link's port
labels are what the rack reads.

**Power.** Select a box and choose which PDU and outlet feed **Supply A**
and **Supply B**; a PDU says how many outlets it has. The rear draws each
cord, red for A and blue for B, and under the rack each PDU's line says
outlets used and watts drawn against its rating, in red when it is over or
when a box has both its supplies on one PDU.

**The rack's line.** Under each rack: U used, free and reserved; watts and
kilograms summed from what the boxes declare, against the rack's limits, in
red when over, with the heat in BTU/h; and the airflow count, flagged
**mixed** when boxes in one rack breathe opposite ways.

**Cable schedule.** Set a link's **Cable** and **Cable length** in the inspector.
**Export → Cable schedule as CSV** lists every cable — both ends' devices and
ports, type, length and label — and the validation report includes it.

**Views.** The **Views** section of the palette lists the ways this page is drawn
— a new project starts with *Physical*, *Logical*, *Overlay* and *Annotations*.
Put an object on one from the inspector's **Appears on**; an object on none is on
all of them. Per view: ◉ shows or hides it, 🔒 locks it so nothing on it can be
moved or edited, and ⎙ chooses whether it goes into exports and printing — turn
it off for working notes that should stay on screen but not leave the machine
with the diagram.

**Copy and paste.** `Ctrl+C` and `Ctrl+V` copy the selection and paste it a
little down and to the right. `Ctrl+Shift+V` (**Paste in place** in the canvas
menu) pastes it exactly where it was copied from — on another page too, to put
the same block in the same place there.

**Pages.** Each tab along the bottom is a separate drawing. `Ctrl+Page Down` and
`Ctrl+Page Up` step through them. Click a tab to open its page and drag it
to move it. Double-click a tab, or press `F2` on it, to rename the page:
type the name, spaces and all, and press `Enter` (or click anywhere else) to
keep it, `Esc` to leave it as it was. Right-click a tab for **Rename**,
**Duplicate**, **Move left**, **Move right** and **Delete**; with the
keyboard on a tab, the arrow keys go from tab to tab and `Alt` with an arrow
moves the page. Renaming, moving and deleting a page are each one undo. The **☰** button at the start of the tabs lists
every page with a small sketch of what is on it: click a page or use the arrow
keys to open it, double-click or press `F2` to rename it, and drag it or press
`Alt+↑`/`Alt+↓` to move it.

With many pages the tabs do not shrink to nothing. The open page's tab shows
its whole name; the others keep the start of theirs, and each says its whole
name when you point at it. When they no longer fit, the strip moves instead:
turn the mouse wheel over it, and the tab of a page you open from anywhere
else is brought into view.

**Minimap by health.** **Colour the minimap by health** in the canvas menu colours
each device in the minimap by its status; a device that is down is also outlined
dashed and a warning one outlined solid, so the colour is not the only cue. A
section or a boundary is drawn there as an outline round what it holds.

**The window.** A rail down the left names the modes in two blocks. First
the ones that keep the diagram: **Diagram**, then **Discover**, **Monitor**,
**Paths**, **Backups** and **Terminal**, which open the matching tab of the
panel beside it. After a rule, the screens that take its place:
**Addresses**, **Racks** and **Inventory**; **Settings** is at the foot.
Every screen has the same frame — *Diagram › the screen's name* along the
top, its tabs beside that — and **Esc**, or **Diagram** in that line, goes
back to the drawing. The top bar is one row about
the project: its name, customer and site, its saved state with Save, Undo
and Redo beside it, the health strip in the centre — four dots with their
counts, dim at zero — and **Start checks**, which becomes a running pill
with **Stop** while checks run; then search (Ctrl+K), **Export**, help, the
**⋯** menu (About, Close project) and the clock on the right, in the format
chosen under **Settings ▸ Display ▸ Times**; a click copies it. Where the
bar has not the room for all of that, it gives way a step at a time, the
least needed first: the customer and site, then Diagnose's word, then the
end of a long name, then the clock, then how often a run checks. The saved
state is read in full in any window the application is made for, and
pointing at it or at the name says all of it. What acts on
the drawing is one strip of icon buttons along the top of the canvas: fit
and zoom; the grid and page menus, snap and the ground (white or dark, kept
with the project); the type filter,
pen and eraser with their inks; Arrange, Filter and the overview. A button
that is on is filled; hovering any of them names it. Where the canvas is
narrow, beside a dock down the right for one, the strip's words go and its
icons stay, and if those still do not fit it runs on to a second row:
every control stays in reach. Where more rows would leave the diagram too
little height, in a small window at a large interface size, the strip is
one row and the button at its end opens the rest over the canvas.

A page opens fitted to the canvas. Until you move the view it is fitted again
when the canvas changes size, as a panel beside it opens or closes; once you
have moved it, it stays where you put it. Each page keeps its own view while
the project is open.

**The dock.** A project opens on its diagram, with the panel under the canvas
folded to one row. **Show status and events** in that row opens it, and it is
then open in every project until you fold it; a tab opened from the rail or a
button is open for that project. It has every tab in four
groups: **Monitor** (Monitored objects, Event timeline, with their counts),
**Discover** (Discover devices, Ping sweep), **Paths** (Path-Trace,
Path check, Tracert, Where is) and **Ops** (Backups, SSH). The group the rail
has chosen comes first and in full; the rest follow a rule, smaller, and are
still one click away. The arrow keys walk every tab. The lists have a head
of their own with the filter, **All · Problems · Down** and a count; when
anything is down a strip at the top of the dock says so and leads to it.
Drag the grip along the dock's top edge to resize it (double-click for a
third or six tenths of the window); the maximise button gives it the
canvas's room until restored. Along its bottom runs the status line: what
is selected, with its address and link count, and every job that is
running — a crawl, a backup, a sweep — with its progress and a **Cancel**.
**Pop out** sends the dock down the right of the window, the full
height, for a wide table; the canvas gives way and the palette and
inspector fold with their own handles. **Dock below** puts it back, and
either choice is remembered on this machine, kept for each tab: discovering
devices and the terminal open down the right on their own — Discover at a
narrow column, the terminal at half the window, or narrow while it has no
session open — while the monitored
objects, the paths and the backups stay along the bottom where their wide
tables want the room. Moving one with **Dock to the right** or **Dock
below** is remembered for that tab alone. Tabs that do not fit the dock's row
are behind a **…** button at its end. **Hide** folds the dock to one
row that keeps the counts and the strip; folded, it is that row along the
bottom whichever side it opens on, and the diagram has the room.

What was last done or refused is said in one line at the top of the dock
(in the folded dock's row, and along the bottom of a screen that covers
the dock, where the jobs that are running have their lines and their
**Cancel** too). The line does not stay: it goes by itself once you have had
the time to read it, sooner when a run starts, and at once with the ×
at its end. What it says of the diagram goes when the diagram moves on: an
undo, another page, or the next change. Anything else, a save that failed or
how a backup ended, keeps its time whatever you do on the diagram. While the
pointer is on it, it stays.

The diagram always keeps its height above a dock along the bottom, which is
drawn less tall in a small window, and room beside a dock down the right. In
a smaller window the dock narrows first, then the shape list folds to its
handle, then the inspector while nothing is selected; if the diagram still
has no room, the dock sits below until the window is wide enough again. At a
large interface size the shape list and then the inspector fold the same way
with the dock below, so the inspector never runs past the window's edge. None
of this changes what you chose: a panel you fold by hand stays folded, and
one you bring back with its handle stays.

**Open in its own window** — the window button beside it — moves the whole
dock into a second window, which you can put on another screen: the
monitored objects, the backups, the terminal and its open sessions go with
it, and the diagram keeps the whole of the main window. It is the same
dock, not a copy — a row chosen there selects the device on the diagram, a
session typed into there is the same session — and asking for a panel from
the main window brings that window forward. The same button there, or
closing that window, puts the dock back. Closing the main window closes
both. It is not remembered between runs: the dock starts in the main
window each time.

**Paths.** Path-Trace, Path check, Tracert and Where is answer one
question, so it is asked once: the destination, the application, its
protocol and port, and the VRF typed on any of them are there on the
others. Where to start from stays with each tool, because each chooses it
from a different list — a crawl's devices, this machine or a device, the
drawn diagram. Beside **Run Path-Trace** sit **Measure**, which takes the
same destination to Tracert, and **Where is**, which asks the crawl where
it last saw that address. Of the ports a device was seen on, one at most is
marked **likeliest port**: never one that leads on to another device, by a
neighbour, a link the run drew, a trunk or a tunnel, while another is not.
Each hop of a trace says which table answered:
the **forwarding table** (what the device really forwards by, where one was
collected), its **routing table**, or a **policy**.

**The project screen.** Folders run down the left — All projects, each
top-level folder with its count, Archived. Projects are cards in the
middle, under a search box that narrows them by name, customer, site or
ticket. A card says how many devices and pages the project has, and under
that how its checks stood when they last ran on this machine: healthy,
warning, down and not checked, with when that was, or **No check result
yet**. A workspace whose projects are in folders says so beside its name. The
samples are on the right. The
crumbs, drag-and-drop between folders, rename and delete are as before; a card
can be dropped on a folder on the left as well as on the folder's own card.

**The inspector.** With nothing selected it is the **Diagram**: the four
counts, the last check (while nothing is being checked, with how the devices
stood then, as the project's card says it), what is drawn and on how many pages, the views in
force, the filter if one is on, and three verbs — start or stop checks,
discover more, back up devices. The check timing is one sentence that opens
into its two numbers, and the project's own details (customer, site,
ticket, engineer — they go on the report) are a fold that opens when they
are empty. A device's inspector is titled with its name, its status as a
dot and a word at the right, and its kind and address beneath; it opens on
**Status**: its address,
the last check and what it said, what it is plugged into and on which
ports, who found it, its platform and serial, and the recent-status strip —
read, not edited. **Identity** is the form: name, type, role, vendor,
model, hostname, serial, what discovery proved, the login to use, colours,
tags and which views it appears on. **Ports** has the port count and
naming, what it connects to, and its neighbours with the port at each end.
**Checks** has its addresses and probes. **Notes** has the notes, the link,
the comments and the attachments. The tab you choose stays chosen as you
move from device to device, and the arrow keys walk the tabs. Above them,
one row of what you do with a device: **SSH** (a shell in the panel),
**Backup** (the Backups tab with this device ticked), **Where is** (the
crawl's last sighting of its address) and **Open as drawer**. Links, notes
and the project keep the inspector they had.

Autosave writes about two and a half seconds after you stop editing. The top bar
says either *Unsaved changes* or *Saved* with a time.

What is not saved yet is also saved when you close the window, quit, install
an update or close the project. That takes a moment at
most; if the save fails, or has not ended after five seconds, Corelens says
so and asks: **Keep open**, or **Close without saving**. Work you closed
without saving is offered to you when you next open the project on this
computer. While Corelens is view only there is nothing to save and it closes
at once.

## Use your own stencils

Corelens ships no vendor icons (see `docs/BRAND_AND_LICENSING.md`). To use artwork
you have the right to use — a vendor pack, your team's own kit — put it in a
folder of your own and point the icon library at it. SVG files load directly;
Visio stencils and EMF files are converted where the converters are installed.

**You are responsible for the licensing of anything you import.** Corelens does
not ship, fetch or update vendor packs.

To have each shape arrive as a proper device rather than a bare picture, put a
`corelens-stencils.json` beside the files:

```json
{
  "corelensStencils": 1,
  "name": "Lab shapes",
  "licence": "Drawn by the lab team; free to use internally",
  "source": "optional: where the artwork came from",
  "shapes": [
    { "file": "edge-router.svg", "name": "Edge router", "category": "Routing",
      "class": "router", "vendor": "Example Networks", "model": "ER-8",
      "ports": 8, "portNaming": "ge-0/0/{n}", "rackUnits": 1 }
  ]
}
```

- `licence` is required: say under what terms the artwork is used.
- `file` is a file name in the same folder — no paths.
- `class` is one of Corelens's device classes — `router`, `l3-switch`,
  `l2-switch`, `firewall`, `load-balancer`, `waf`, `server`, `vm-host`,
  `storage`, `patch-panel`, `pdu`, `ups` and the rest of the palette. The device
  takes that class's defaults, then the manifest's own values.
- `portNaming` must contain `{n}`; `ports` is at most 1024, `rackUnits` at most 60.
- Every field other than `file` is optional, and an unknown field is refused.

A manifest with a mistake is refused as a whole and the icon library says why,
naming the shape and the field; the shapes still load, undescribed.

When a project uses imported stencils, the **Export** menu says how many devices
use them and which licences they came with, and each saved diagram or package
says so again. Tick **Vendor-safe export** to replace them with Corelens's
built-in shape for each device's class in the diagram files and the project
package — use it for anything shared outside your organisation. Vendor, model
and every other field stay; only the artwork goes. Printing shows the canvas as
it is.

## Label a link

Select a link. The inspector gives you three separate fields:

- **Source port label** — the interface at the near end, e.g. `port3 / Po10`
- **Centre label** — what the link is, e.g. `10 Gb LACP — VLANs 10,20,30`.
  Enter starts another line; each line is written under the last, on the
  canvas and in every export
- **Target port label** — the interface at the far end, e.g. `Te1/0/48 / Po10`

A port label sits beside the line near its own end, past the device's
name when the link leaves down through it, and the two ends take opposite
sides. It keeps off the other links' lines, sliding along its own, and
where one end finds no room neither end's label is drawn, so that one alone
is not read as the far port. Point at the link, or select it, to see both;
the **Ports and links** menu in the canvas strip says how many links that is,
and hides the labels or shows them on hover. An exported or printed drawing says
it under its legend, and the cable schedule lists every port. Where you have
put one of a link's two labels by hand, the other is always drawn too. A short link's centre label slides below the name above it. Drag any
label along its link to put it where you want it. Two links' centre labels
that would be written on one another are set one under the other, on the
canvas and in exports; one you have dragged stays where you put it.

A link meets a device on the **ring** round it — the circle you see when the
device is selected, where its four connection dots sit. A link on its own
takes the middle of the side facing the device at its other end; several
links on one side share it out, side by side, in the order of where they are
going, so no two start from the same point and none cross on the way out.
Links between devices on different tiers leave by the top and bottom; devices
in a row are joined by their sides. Where another device stands in the row
between the two, the other one of a pair for instance, the link goes over it,
or under it where something is in the way above, with a clear gap and in every
path type; an end you placed yourself stays where you put it, and so does the
height you drag such a link to. What a filter hides is in no link's way. The device itself is still grabbed by its
drawing.

Give a device a port count and a naming pattern (**Ports** and **Port
naming** in the inspector, or a device template) and its ports become
connection points: a link whose port label names one of them meets the ring
on the bearing of that port, along the edge facing the other device. Drag a
link's end near such a
device and its ports appear as ticks, on the side facing the link's other
end, or, on the device the end is already on, on the side you are on; the end
snaps to the one you point at, the ring names it, and letting go there anchors the
link on that port and writes its name into the port label. The middle of the
device is not a port: let go there and the end is placed for you.

Below that: path type, flow direction, width, notes and the health rule. The
**Around devices** path type draws the link in horizontal and vertical runs that
go round any device in the way, with rounded corners, on the canvas and in
exports; if an end is walled in with no way through, it falls back to a step.
**Auto — round everything, in lanes** does the same and also goes round notes,
and when several links join the same two devices each takes its own lane, so
a bundle of cables reads as one. Every step-style link runs in right angles
only, and where several would run along the same line between two tiers each
takes a track of its own. A step link you have bent by hand keeps its end runs
square when its devices move. Make it the page's default with **Use as
default** on any link, and **Re-route all links** on the page's right-click
menu puts every link back on that default with no hand-drawn route, pinned
end or moved label — one undo step. **Let every link follow its devices**, on
the same menu, lets go only the ends you placed and the links you held to a
side: each goes at once to the side facing its other device, and keeps its
path type, its bends and its labels.

**Cable** says what the link is made of — copper, single-mode or multimode fibre,
coax, wireless, a WAN link or a trunk. It shows as a short tag at the front of the
link's centre label (`SMF · 10G uplink`), on the canvas and in exports, and does
not change the line itself: the line's style is kept for status.

Where two links cross, one hops over the other so you can tell which cable goes
where — whatever path type either uses (smooth step, step, straight or bezier),
on the canvas and in exports alike. On a large diagram the hops are drawn
shortly after a layout, an undo or a re-route rather than with it: the
crossings are found once for all the links and the links redrawn a few
dozen at a time, each keeping the hops it had until its new ones are known.

**How many hops are drawn.** A link is drawn with at most 200 hops; past
that its remaining crossings are plain. A page is drawn with at most 24,000:
over that, whole links give up their hops, the ones with the most crossings
first, so a link has all its hops or none, and the status line says once for
the page: *This page has more crossings than are drawn with hops: the links
with the most cross the others plainly.* Exports hold to the same limit. A
page with more than 1,200 links drawn has no hops at all, and says so.
Lines that run along one another do not hop over each other.

**A cable written several times.** A port holds one cable, so two or more
links of the same kind and path type between the same two devices that name
the same port at each end are one cable written into the page more than
once. They are drawn as one line
with a chip that reads **N links**, in the colour of the worst of them, on
the canvas and in exports, and every layout counts them once. Each link is
still in the project: clicking the line selects the first, and deleting it
leaves the line standing for one fewer. Links that name no port at either
end are never merged this way, and nor is one whose end or route you placed
by hand.

Select a link and a handle appears at each end, on the ring. Drag one and the
end slides round the ring under the pointer — easing onto the top, the sides
and the diagonals when it is within a few degrees of one — and stays where
you let go; double-click the handle to put that end back on automatic. Drag it
onto a different device's ring and it stays at that point of it; let go on the
middle of that device, or on its name, and the end is placed for you on the
side facing the link's other end. Let go on the middle of the device the end
is already on and it is placed for you there too. A drawn shape or
a card has **connection points** instead — a quarter, halfway and three
quarters along each side, and its centre — and an end dragged near one snaps
to it; away from the points, it slides freely along the edge.

To move a link to a different device, select it and drag either end handle onto
that device. The moved end's port label is cleared, because it named a port on
the old device; the other end keeps its own. Undo puts it back.

## Add addresses and probes

Select a node. Under **Addresses**, add one row per address with a friendly
label — `Management`, `Loopback0`, `WAN1`. Mark one primary.
The label and the address keep room to be read; in a narrow panel their
buttons go under them. Any text field in the app that is too short for what
it holds says the whole value when you point at it.

Under **Probes**, click **Add probe** and set:

| Field | What it does |
| --- | --- |
| Type | ICMP ping, TCP port connect, DNS resolution, or manual |
| Target | IPv4, IPv6 or a hostname. Internal single-label names are fine. |
| Port | TCP only |
| Interval | Seconds between checks. Default 5. |
| Timeout | Milliseconds to wait. Default 1000. |
| Warn above | RTT in milliseconds that turns a passing check amber. Default 100. |
| Fail after | Consecutive failures before the object goes red. Default 3. |
| Recover after | Consecutive successes needed to leave red. Default 1. |

A device can have several checks. The primary one says whether it is up or
down. Where the primary one answers and another one fails, or answers
slowly, the device is a **Warning**: it is drawn and counted as one, and its
last result names the check that is failing. A check that is switched off or
in maintenance is left out of this.

Press **Test now** to run that check once. It runs once and stops. It does not
start monitoring.

## Choose what each link means

This is the part worth being deliberate about. Select a link and pick a health
rule:

| Rule | Use it when |
| --- | --- |
| Manual — no monitoring | The line is documentation, not a check |
| Follow source node status | The near device is what you actually care about |
| Follow target node status | The far device is |
| Both endpoints must be healthy | You want the line red if either end drops |
| Dedicated probe target | The link has its own address to test — a transit IP, a far-side loopback |
| Follow a named probe on a node | A specific probe elsewhere is the real signal |

The inspector shows the rule in plain language, and so does the tooltip when you
hover a link.

## Start and stop validation

**Start checks** in the top bar begins checking every enabled probe in the
open project. The button becomes a pill saying what is being checked and how
often, with **Stop** as its other half, and the counts fill in.

**Stop validation** ends it. So does closing the project, and so does closing
the window. Nothing survives in the background.

While a session runs, statuses are live. When it stops, everything returns to
unknown — a status from a stopped session is not evidence.

## Read the canvas

A device's colour is what it is — routing blue, switching cyan, security
orange, compute violet, services rose, storage and power sand, everything
physical slate — and never changes with its health. Health is drawn beside
the glyph:

| State | Node | Link | Motion |
| --- | --- | --- | --- |
| Healthy | Small green dot at the bottom right; the time the answer took under the name | Green line | Green dots moving |
| Warning `!` | Amber ring and an `!` badge; "Warning · 180 ms" under the name | Amber dotted line | Slower amber dots |
| Down `✕` | Red ring and an `✕` badge; "Down" under the name | Red dashed line | Stopped, one static dot |
| Not checked | Nothing: no mark and no word | Neutral grey line | None |
| Disabled | The glyph at half strength | Dotted | None |
| Maintenance | Small purple dot | Purple dashed | None |

A warning or a failure has a pattern as well as a colour, so nothing depends
on colour alone; a device nobody has checked carries no mark at all, because
a question mark on every node is what teaches an eye to ignore the cross
that matters.

**What a link is** is drawn into its line, so it still reads when the labels
are hidden: a **bundle** (a port-channel) is a double line, a **tunnel** is
dashed, a **logical** layer-3 hop is dotted, and a **transit** circuit — a
WAN cable — is heavier. Corelens works the kind out from what a crawl found
or the cable type; **Kind** in the link's inspector sets it by hand, and
a dashed, dotted or dash-dot **Line style** chosen on the link still wins.
Orthogonal links turn with a small rounded corner.

**Port names on a busy device.** A device with more than three links shows
how many under its name (*5 links*) and keeps its port names until you
select the link or the device, point at the link, or zoom in past 120 %.
Port names that would land on each other slide apart along their own links.
A link carries an arrow only where someone said which way it runs — its
**Direction**, or a route the crawl read — and along a path traced with
**Path-Trace**, pointing the way the packet goes.
Turn on **Reduce motion** under **Settings ▸ Display** (the **Settings**
button on the start screen) to stop all animation. It is remembered on this
computer; until you choose, it follows the system's own setting.

Hover a link for the detail:

```
Health: Healthy
Rule: Dedicated ICMP probe
Target: 192.0.2.1
Last result: Reply, 2 ms
Last updated: 19:11:22
```

## What this proves, and what it does not

Every check runs from the Windows machine Corelens is on. A green node means
that machine reached that address with that method just now. It does not mean
every hop drawn between them is healthy, and it does not mean application
traffic works. Link colour follows the rule you chose. Keep that in mind before
pasting a screenshot into a change record.

## Find what is on the network

Two tools, and they build one diagram between them.

**Ping sweep** walks a subnet and reports what answered. For each host it asks
what it can without credentials: a name — reverse DNS first, then LLMNR,
NetBIOS and mDNS, because a lab subnet usually has no PTR records — the MAC
address out of this machine's own ARP table, the manufacturer behind that MAC,
and which of eighteen common TCP ports are open. Both halves are switchable:
**Identify** turns the name and MAC lookups off, **Ports** the port scan,
which is the noisiest thing the app does. With **Identify** unticked the
sweep only pings: no name is looked up, in reverse DNS or of the host, no
MAC address is read and no port is tried, so those columns show a dash.

The subnets and these options are kept with the project, so the form is as
you left it after a look at another tab or a restart. A project with nothing
kept starts from this computer's own subnet, the one its default route uses;
nothing is swept until you press **Sweep**. Hosts are listed as they answer
and put in address order when the sweep ends. Press a column's heading to
sort by it, again for the other way. **Filter hosts** narrows the table:
words match anywhere, and `address:`, `name:`, `mac:`, `maker:`, `model:`,
`switch:` and `port:` (an open port, exactly) narrow to one column, with a
leading minus to exclude.

A switch or firewall usually answers none of those name lookups, but its web
interface presents a certificate, and that often says what the device is.
When the port scan finds HTTPS open (443 or 8443), the sweep reads the
certificate. It never logs in and never trusts the certificate; it only reads
what the certificate says:

- **Name:** used only when nothing else named the host. Hover it and it says
  it came from the certificate.
- **Serial:** Cisco puts the chassis serial in the certificate, and Fortinet
  uses the serial as the certificate's name. A serial is never shown as a
  hostname, and it goes onto the device when you add it to the diagram.
- **Product:** such as *Fortinet FortiSwitch*, shown in the *Model* column
  when the crawl hasn't already filled it in.

This works on both new and old equipment, including switches that only speak
TLS 1.0. It needs **Ports** turned on, because the sweep only reads a
certificate from hosts it knows are serving HTTPS.

For hosts serving plain HTTP (port 80 or 8080), the sweep also reads which
web server answered, such as `cisco-IOS` or `Microsoft-IIS/10.0`, and the
page title unless it's a server's default page. Hover the **80** or **8080**
port in the results to see it. This is the software behind the page, not the
device's name, so it never appears in the *Name* or *Model* columns.

### MAC addresses behind a router

A sweep reads MAC addresses from this computer's own ARP table, which only
holds hosts on your own segment. For a subnet you reach through a router, the
*MAC address* and *Manufacturer* columns stay empty. That's the correct
answer, not a fault.

The router knows those MACs, so after a sweep you can ask it. Under **With a
saved SNMP credential** above the results:

1. Pick an **SNMP credential**. Only credentials saved in the vault are
   offered, and the vault must be unlocked.
2. Check the **Gateway**. It starts as the first address of the subnet you
   swept, which is where most networks put the router; change it if yours is
   elsewhere.
3. Choose **Read gateway's ARP table**.

Hosts that had no MAC get the gateway's, with the manufacturer looked up
from it. Hover the MAC to see which gateway it came from. A MAC the sweep
already had is never replaced, and nothing happens unless you pick a
credential and press the button. The sweep itself never uses credentials.

This uses the same SNMP credentials as discovery, v2c or v3, and reads the
standard ARP table that routers and firewalls publish over SNMP.

### What a host is, over SNMP

The same credential can ask the ticked hosts what they are. Under **With a
saved SNMP credential**, pick the credential and choose **Identify the N
ticked over SNMP**. Each host is asked for its SNMP system group: its own
name, who made it (from the maker's number in its `sysObjectID`), and the
model and serial it reports in the standard ENTITY-MIB. Hosts are asked a
few at a time with a short wait each, and every host asked is written to
the audit ledger and the credential's use log.

What a host says fills the *Name*, *Manufacturer* and *Model* columns where
nothing better was known; hover a value to see it came from SNMP. A name the
network gave, a manufacturer from the MAC, and a model or serial a crawl
recorded are never replaced. **Add to diagram** draws a host as the kind of
device SNMP says it is, and a host that answered SNMP is offered to
**Discover devices** even with no SSH or Telnet open.

On a large sweep the button counts the hosts done, and **Stop** beside it
(or in the job list) stops asking. No further host is sent the credential,
and what the hosts already asked said is kept.

A sweep only sees hosts on this segment for MAC purposes — ARP does not cross
a router — so a routed sweep shows a dash rather than the gateway's address.
That is the correct answer, not a gap.

**Discover devices is four steps**, in the order you decide them. **1 Where
to start**: the seeds (typed, from a CSV, or filled from this project), how
many hops to follow, **Most devices** one run may visit (500 unless you
choose 100 to 5,000; kept with the project), which address to probe a device
on, the subnets to stay inside, and what to log in to. A run the limit
stopped says so above the addresses it did not visit, with a button that
adds them to the seeds and **Copy addresses**, so the next run starts where
it left off. **2 How to log in**: the SSH login or a saved
credential, the port, SSH or telnet, a second login, the rules that pick a
credential by subnet or vendor, SNMP for devices that refuse SSH, and the
API login the collector uses. **3 What to read and keep**: how many devices
at once, how long to give one, retries, what else to read from each device,
reverse DNS and the diagnostic tick. **4 Advanced** is folded: the engine,
a dry run, SNMP walks saved on another machine, the collector's options,
**Import captures**, and the collector's runs. The options are what only the
collector reads: **Platform** and **Role** give the devices an OS and a role
instead of recognising them, **FMC for FTDs** is the FMC that manages the
FTDs, **Light commands only** leaves out the heavy ones, and **Ask everything
again** sends a command a device refused on its last run, which is otherwise
not sent to it again (this tick is for one run and is not remembered; the
others are kept with the project). **Import captures** reads a **Folder of
captures**, one folder a device and one file a command, as the diagnostic
writes them, into a run of its own with no device contacted; **Browse…**
beside it picks the folder. A folder with no command in it, only a device's
log, is passed over. A run that kept every reply names their folder
under the diagnostic tick when it ends, and above the chosen run, each with
**Show in folder**. Under them is
every collection run of the project on the run timeline, and the chosen
run's plan preview, command log and the topology it built, with **Review
and draw**; this used to be a tab called Collect. Every collection starts
from **Discover**.
**Discover** is on the bar along the panel's foot, in sight wherever the panel
is: below, to the right, maximised or in a window of its own. The bar says how
the run goes or went and, while the button is off, what is still missing: a
seed, a login, a vault to unlock. **Unlock the vault** is beside the saved
login. Ping sweep is Discover's other tab.

**Stay inside these subnets** is a boundary: a neighbour with no address
inside the subnets you list is drawn from what its neighbour said and never
logged in to, so its own neighbours are never seen and a survey of one site
stays on that site. A seed you typed is always dialled. Tick **Discover
everything** to map an estate instead: every neighbour of a kind ticked
under Log in to is then followed wherever its private address is, and the
subnets you list only add public ranges the crawl may enter. With no
subnets listed and that box not ticked, only the addresses you start from are
logged in to, and their neighbours are drawn. A Windows computer is sent no
login at all, whatever is ticked under Log in to: an address nothing has
identified yet is first looked at for the ports only Windows listens on, and
an SSH server that says it runs on Windows is left before the login. Any
other server is logged in to only where **Servers** is ticked: with it
unticked, an address nothing has identified yet is first asked what its SSH
server is, with nothing sent to it, and one that names a server's operating
system (Ubuntu, Raspbian) is listed as a server that was not logged in to. A
server whose SSH server names no operating system cannot be told from a
network device that way; untick **Unclassified** as well to be sure nothing
undescribed is tried. A seed you typed is still dialled. A public address is never logged in to unless a subnet you list names
it or it is one of the seeds, so a public range in the list is permission
rather than a boundary; its row says so, and so does the dry run. The
permission is for a neighbour there. Under the collector, an address there
that only answered a scan of the range (its **Scan** box) is listed as not
visited and is not logged in to: name it as a seed, singly or inside a
range, to collect it. The classic crawler logs in to whatever answers its
scan, on a public range as on a private one. (With no
subnets listed at all, the classic crawler alone still follows a CDP or
LLDP neighbour of a ticked kind onto a public address: list the estate's
subnets, or use the collector, where that matters.) Even inside a listed
public range, the next hop of a default route on a public address is not
followed. It is the provider's router: drawn as the way out, and logged in
to only when it is itself a seed. **Fill from this project** therefore puts
only the project's private subnets in the list and names the public ranges
it left out; type one in if the crawl should go there. With either engine
the **Log in to** chips decide what is logged into —
a neighbour of a kind not ticked is listed from what its neighbour said,
drawn when you tick it, and never connected to (every device listed as *Seen
by a neighbour* starts unticked) — and **Reach devices over** can fall back to
telnet only where nothing answered on the SSH port. *Telnet only* goes to the
form's **Port** where that is not 22, and to 23 otherwise. Once a device's SSH
server has answered, no login of that run goes to it over telnet, whether
its password was rejected, its login ran out of time or the two agreed on
no algorithm, and its log says so. Where a device refuses the login, every
other login saved in this project is tried in turn, then the **second
login** typed for the run. A refused password is submitted once, and the
saved login a device accepted is offered to it first on the next run, after
a login saved for the device itself; a login typed for one run is never
remembered (see *Every saved login is tried*).
**At once**, **Give up after** and **Retries** apply to both engines;
**Also read from each device** is the classic crawler's, and with the
collector a line says so. **Probe address** is the classic crawler's too:
the collector takes the address it reached each device on.

**Discover devices has two engines.** The default, **Corelens collector**,
recognises each device, sends it only its own OS's read-only commands from the
catalog, and follows its CDP and LLDP neighbours, the next hop of every route
it holds, and the neighbours it knows only from its ARP table — within the hop,
device and subnet limits. It takes one SSH login (saved or typed), one API
login, and one saved SNMP login for devices that refuse SSH. An API login is
saved for the API it serves and is sent only there: a *Device or FMC API
login* to FortiGates' and AOS-CX switches' REST APIs and to an FMC, a *Palo
Alto API key* to Palo Alto firewalls' XML API. A Palo Alto is asked over its
XML API only read-only show commands, and only those its SSH session gave
nothing for; its key travels in a request header, never in the address. Its
result fills the same table and review
below. **Classic crawler** is the older engine, kept while the collector meets
the rest of your estate; the rest of this section describes it. The controls
it alone reads, Probe address and Also read from each device, are switched
off and carry a *Classic crawler* tag when the collector is chosen; Telnet, the second login, the device classes,
At once, Give up after, Retries and the push-factor tick work with either
engine. Under **Advanced**, three short lists say what both engines use,
what only the collector uses and what only the classic crawler uses, the
engine chosen marked. For devices behind Duo or another push factor, tick
the push-factor box: either engine then logs in to one device at a time.

**Where a login is sent, and where it is not.** A crawl dials nothing it
has no reason to. Both engines hold to the rules below; where one is the
collector's alone, it says so:

- **One session per device.** The collector takes two addresses that one
  MAC answers for (in a collected device's ARP table, or in this computer's
  own for a scan's answers) as one device. It logs in on one of them; the
  other waits while that session is open and is then dropped, with a line
  among the addresses not visited (*another address of* that device) where
  only the MAC said so. An address outside the subnets of the device it read
  is another device, which a router with proxy ARP merely answers for. The
  shared MAC of a VRRP, HSRP or GLBP group ties
  nothing together. If the first address never answered, the other is
  still tried. An address that did not answer and turns out to be a port or
  the shared gateway address of a device the run read on another address is
  no failed device: it is listed among the addresses not visited, saying
  whose it is.
- **A scan's answers are judged before they are dialled.** Under the
  collector, an address that answered a range among the seeds or a
  subnet's **Scan** box, and that a collected device says is its own, or
  describes as a kind not ticked under **Log in to** (an access point its
  controller manages, a computer or a printer in a firewall's device
  list), is listed as not visited and left alone. A seed named singly is
  always logged in to.
- **A scan of a public range names nobody.** Under the collector, a public
  address that only answered the scan of a listed subnet is listed as not
  visited, with that reason, and no login is offered to it. A login goes to
  a public address only where you named it as a seed, singly or inside a
  range, or where a collected device names it as its neighbour inside a
  public range you listed. Private answers are collected as before. The
  classic crawler makes no such difference: it logs in to every address
  that answers its scan.
- **A followed neighbour is tried once.** A neighbour the collector follows
  for the first time gets one connection attempt, however many
  **Retries** the run has: it may be an address that was never there to
  answer. Seeds, a scan's answers and devices an earlier collection
  reached keep the retries. The classic crawler does the same for an
  address only a route named.
- **The way out is not logged in to.** The next hop of a default route on
  a public address is the provider's router. It is drawn as the way out,
  never followed and never offered a login, whatever the subnets say,
  unless you name it as a seed.
- **The SNMP login stays inside.** A community travels in clear text, so
  the SNMP login is never sent to a public address the run only followed
  or scanned, nor to a scan's answer that nothing read says is a network
  device. A seed is always tried. The run's log says whether SNMP was
  tried and, if not, why.
- **Telnet never follows an SSH server that answered**, as above, and **a
  refused password is submitted once**: it is not sent a second time as
  the answer to a keyboard prompt unless the device asks for one after
  the password.

**Reach devices by hopping through the ones that found them.** Tick this on
the Discover form and either engine, instead of opening an SSH session
to every address straight from this machine, logs in to a seed, then runs
that device's own `ssh` to the next device it found, and on down the chain —
the way you reach a switch only the core can see. It works from any platform
Corelens identifies: OpenSSH on a Linux-shell switch or host, `ssh user@host`
on Arista, Junos, ArubaOS-CX, Dell and the rest, `ssh -l user host` on Cisco
IOS, IOS-XE, IOS-XR and NX-OS, `execute ssh` on FortiOS. The run's own login
is used the whole way. Corelens never writes to a device it passes through
and types the password only at the next device's own prompt. If a hop can't
be made, that one device is reached directly instead, so nothing is lost.
A run given another **port** than 22 hops to that port too, where the ssh
client of the device it hops from is documented to take one (the platforms are
listed under **A device that answers on another port**); from any other, NX-OS
among them, the hop goes to 22 as it always did, and the run's log says so.
Where nothing answers a hop on the run's port, it is typed once more without
the port, so a first device reached on a forwarded port still leads to the
ones behind it on 22; the log says which hops went there.
Both engines hop. The collector checks the host key of the first device it
logs in to against the ones Corelens remembers. The key of a device behind
it is the one that device's own `ssh` shows: where it prints the fingerprint
(OpenSSH, NX-OS and others), Corelens remembers it under **SSH host keys** as
`<address> via <device>` and refuses the hop if it changes. Cisco IOS prints
none, so behind an IOS device the next key is not checked.

**NVIDIA Cumulus Linux 5 and Aruba CX.** Both engines read a Cumulus 5
switch (an SN2010 and its kin) through NVUE: each `nv show` is asked as
`-o json` first and, when that does not read, as the table it prints — the
identity, interfaces and their addresses, VRR's shared gateway addresses,
LLDP and CDP neighbours with their management addresses, VLANs and which
ports carry them, spanning tree, bonds and the MLAG peer link, VRFs and
their routes, OSPF neighbours, and VXLAN when it is on. Neither engine ever
types `sudo`: what only `sudo vtysh` or `sudo lldpcli` shows is read from
NVUE's own views instead. An Aruba CX on AOS-CX 10.16 or later, whose
`show version` says `AOS-CX`, is recognised by both, and both read its
routes in every VRF, its addresses and LAGs from `show interface`, its
VLANs and its ARP table across VRFs.

**A UniFi switch.** Both engines read a UniFi switch over SSH in its own
words, all read-only: `mca-cli-op info` and `mca-dump` for its name, model,
firmware, serial, address and gateway, `swctrl lldp show` for its
neighbours by port, and `swctrl mac show` for the devices on ports with no
neighbour. Neither sends it the commands written for another maker's CLI.
The collector also reads its PoE and its port and VLAN settings.

**Discover devices** logs into switches and routers and reads what they know:
CDP and LLDP neighbours, MAC address tables, port channels, whether the box is
a stack or a chassis pair, and where it sends traffic it has no other route
for. It walks into infrastructure only by default — router, switch, firewall,
wireless controller — so an access point or a workstation is drawn from what
its neighbour said rather than logged into.

A device discovery can't log into but can reach over **SNMP** isn't just a
box. It brings its **LLDP neighbours**, so its cables are drawn from its own
side, and the **MAC addresses learned on its ports**, with the maker of each
and an address where the device knows one. Those neighbours are followed like
any other device's. A few limits come from the devices themselves:

- A Cisco switch's MAC table over SNMP covers **VLAN 1 only**. Over SSH it
  reads every VLAN.
- A FortiSwitch's SNMP MAC table isn't in the standard format, so it gives
  neighbours but no attached hosts over SNMP.
- A switch that advertises no LLDP, such as a UniFi, can't have its uplink
  told apart from an access port. Tick **Only ports with one device on
  them** when choosing attached devices to leave out crowded ports like
  that.

**Only ports with one device on them** is about switch ports. What a
firewall or a router lists on an interface, and the clients of a wireless
network, are on no switch port: they are listed whether it is ticked or not,
and no unmanaged switch is ever inferred from them. Each one drawn says what
it was seen as: *Seen on a switch port*, *Seen on a firewall interface*,
*Seen on a routed interface*, *A client of a wireless network* or *A client
of an access point*. A wireless client whose controller names its access
point hangs off that access point when the diagram has it.

A host two switches both learned is drawn once, on the switch nearest where
the crawl started.

It also visits each device's **default gateway**, even when no switch lists
it as a neighbour. A firewall at the edge usually doesn't speak CDP or LLDP,
so without this the device at the top of the diagram would be the one never
tried. A gateway on a private address is tried once: one connection
attempt and, where nothing answers at all, one SNMP login rather than each
in turn. It is skipped if it falls outside the subnets you allowed, is in
an excluded subnet, or is beyond the hop limit. A gateway on a public
address is the provider's router and is not tried at all unless it is a
seed: see *The way out is not logged in to* above.

**Two things it draws are not cables.** The next hop of a device's default
route that nothing could log in to is its **way out**: it is listed unticked
as *The way out*, and when you tick it, it is drawn as a cloud above the
device with an arrow pointing at it and a carrier-circuit line. A switch or
an access point a firewall or a controller administers over the network
always says so on its Status tab, under **Managed by**, under either
engine and whether or not a cable to it is known. Where no cable reaches
it from anything on the page, it is also joined to its controller by a thin
dashed **Managed** line in the look of a management link, so it does not
stand alone; hosts hanging off it are not such a cable. Neither counts as a
cable: not in the findings, not when a crawl is compared with the diagram,
and not under *Plugged into*. Once a cable to the managed device is known,
from its controller or from any other device, the review offers the Managed
line for removal.
**Infrastructure only** never ticks the way out, though it is classed a
router: it is a provider's address, not a device to log in to. Tick it by
hand, or with **Select all**. The collector hands both over the same way,
and its own view under **Advanced** lists them apart from the links, under
**Ways out** and **Managed with no port named**, and counts neither as a
link. Its CSV gives each a row of a kind of its own (`default_route`,
`managed_fortilink`, `managed_controller`), and its Markdown a section.

**They meet.** A device found both ways is one device: the sweep records the
MAC it read, the crawl matches the MAC a switch learned on a port, and the
host moves onto that port with the cable drawn. Running either again updates
the diagram rather than drawing a second copy beside it.

**A sweep reads what the crawl already drew.** Every row in the sweep's
results is looked up on the diagram, on every page, by MAC, then address,
then name:

- **Name**: a host the network would not name shows the name the diagram
  has for it. Hover it to see that it came from the diagram and how the
  device was found, such as *found by SSH login*. When the network did name
  it and the diagram calls it something else, you see both:
  `LabDesktop01 · on diagram as DESK-PC-1`.
- **Model** and **Switch port**: from the crawl. Hover the model for the
  serial and software version.
- A host nothing has drawn shows dashes, not guesses.

Adding a host the crawl already drew doesn't redraw it or rewrite its record.
The sweep adds the ports it found open and fills in a MAC, manufacturer or
name only where the device has none. It never replaces the device's own
name, or *SSH login* with *Ping sweep*.

### What lands on the device

Everything discovery proves is written onto the device itself, so opening one
shows what is known without anyone typing it: its manufacturer and MAC from
the sweep, its model, serial and software from the crawl, the VLAN and the
switch port it hangs off from the switch that sees it, and the ports it
answers on. A stack's members each keep their own serial, which is what an
RMA is keyed on.

Every one of those fields stays editable. A value you correct by hand is
yours — re-running discovery updates what it can prove and leaves the rest
alone.

**Export → Devices and links as CSV** writes all of it, one row per device and
a column per fact, which is the file to read when profiling an estate rather
than redrawing it. A device nothing is known about still gets a row.

### Arranging what was found

**Arrange by layer** lays the page out the way an engineer draws one: the
way out at the top, then the edge, the core, the distribution and access
layers, and the things plugged into them at the bottom. Where nothing says
what a group of devices is — a crawl that could only call everything a
switch — the device fewest hops from the rest goes at the top of the group and
each hop is a layer down. The switches and hosts under one device stand
beneath it on one row, or on two set half a place apart where there are
many, and two devices that are a redundant pair stand side by side.

It decides the order from evidence rather than from what each box looks like.
Where a crawl read a device's default route, that device sits *below* whatever
it forwards through — the device's own statement about where its traffic goes
outranks any guess from its icon. A route to some networks only, drawn as an
**L3** link, does not: a provider's router reaches the site behind yours by one
and still stands over it. On an **L3** link already on the page, a run that
finds a default route going by it says so in the review and on the link. Where a switch reported a MAC on a port, the
thing on that port sits below the switch. Only what neither of those covers
falls back to the icon.

A discovery places what it found by this same arrangement, with the device
the crawl started from at the top where the roles are not known. Only the
new devices are placed: they come as a block of their own under what was
already on the page, and nothing that was there is moved. One that completes
a redundant pair already drawn, its second chassis or its cluster's other
member, is put beside its partner.

Pressed by hand it rearranges the page, and one undo puts the whole page
back. A locked device is never moved, and neither is one you moved by hand
since the last arrangement: it is pinned, what hangs off it gathers under
where you put it, and the message says how many stayed.
**Unpin moved devices** on the Arrange menu releases them.

### Folding a big estate

A device with six or more below it can fold them away. Right-click it and
choose **Collapse**; what hung off it leaves the page and a chip appears
under the device saying what it holds and the worst of it — *12 access ·
2 down*. Click the chip to open the fan again: the view goes to it, and a
breadcrumb at the top-left of the canvas — *Diagram › DIST-2* — names the
way back; clicking **Diagram** folds it again and shows the whole page.
A chip counts devices only, but a cloud or another shape with a check on it
that fails turns the chip's colour as a device does, and a chip over shapes
alone says how many.

Zoomed out past 40 %, where the canvas stops drawing labels, every such fan
folds on its own, so a two-thousand-device estate reads as its backbone with
chips rather than as dust. A page of 60 objects or fewer folds later, under
30 %, so that Fit view shows an ordinary page whole. Zoom back in and the
fans return. **Fold fans when zoomed out**, on the Arrange menu, turns this
off for this machine.

**What you do to a selection does not depend on what is folded.** Select all,
a box and a lasso take what is behind the chips with the devices that carry
them, and what was selected stays selected as you zoom out: the chip is
outlined, and says how many where only some of what it holds is selected.
**Ctrl+click** (or Shift+click) on a chip selects what is behind it without
opening it, or takes it out again. Delete, Copy, Duplicate, the arrow keys, a
drag, lining up and the settings for several devices all act on the whole
selection, and the message counts it: *Deleted 150 devices, 104 of them
folded away*. A click on a device alone selects that device and not its fan.
While a filter hides what does not match, only what matches is taken, behind a
chip or in a folded site as on the page.

A device that carries a chip takes its fan along when it is moved, by hand,
by the arrow keys or by lining up, and one undo puts all of it back. A folded
site's box is selected and moved as the devices in it. What is locked stays
where it is.

Chips keep clear of each other: where two would overlap, one moves to the
nearest free place and a line ties it to its device. The chips that count a
device down keep their place first. Where there is no room near, a chip is a
dot in the colour of its health until you zoom in; point at it for what it
says.

The Arrange menu also folds in bulk: **Collapse by site** folds each site the
devices carry — or each group, where devices are grouped and carry no site —
into one box with a chip; **Collapse below Distribution** (or whichever
roles have a fan to fold) folds the fans under every device of that role;
**Expand everything** opens all of it. Nothing is deleted or moved by any of
this: folding is a way of looking, and a diagram saved while folded reopens
whole.

The **Monitored objects** table is a tree of the same estate: site › role ›
device, with links under each site. A branch says how many it holds and how
many are down or warning, and opens on a click. The branches that will not
fit the panel fold first, except the one holding whatever is selected on the
canvas — selecting a device opens its branch and brings its row into view —
and a branch you opened or closed by hand stays as you left it.

### Stacks and chassis pairs

A stack is one device on a diagram and several boxes an RMA is raised against,
so each member keeps its own serial. A crawled device that reports one shows
which technology holds it together — StackWise, VSF, VSX, Virtual Chassis —
and lists its members with their numbers, roles and serials. It is drawn with
the **stacked glyph** — its symbol doubled, one box behind the other.

A collection that reads a firewall's HA status (a FortiGate cluster, ASA
failover, a PAN-OS pair) or a vPC, MLAG or VSX pair draws each box with the
stacked glyph too, and the inspector names the cluster or pair and the other
boxes in it.

Discovery cannot see every pair, so the device inspector has an **HA pair or
cluster** checkbox. Tick it on a firewall pair, a cluster or a stack not yet
crawled and that device draws stacked too. A re-crawl never unticks it.

A **chassis pair** is different from a stack and is drawn differently. VSX,
StackWise Virtual and VSS are two switches sharing an inter-switch link, and
the whole reason they exist is that either half can fail — so they are drawn
as two devices with that link between them, never collapsed into one box —
each half keeps the single glyph.

These readings are marked **unverified** until the parser behind them has met
that kind of hardware: they were written from vendor documentation, and the
panel says so rather than presenting a guess as a fact. Check one against the
device and tell us, and the flag comes off.

### Credentials

SSH and SNMP credentials can be saved in the encrypted vault and picked by
name, or typed for one run. **Several SNMP credentials can be listed, v2c and
v3 mixed** — each is tried in turn until one answers, which is what a mixed
estate needs.

How a scan was set up is remembered between sessions: the subnets, the seed,
the port, the hop limit, which credentials were chosen. **No password is ever
remembered outside the vault.** The settings store is plain text beside your
projects, so it holds the shape of a scan and never its secrets.

**A saved secret is never shown again.** A password, community or key can be
seen while you type it and at no other time: there is no eye beside a saved
login and no way to read one back. If you are not sure what is saved, replace
it. **Logins belong to the project** they were typed into, or, when you
choose so, to every project of its workspace (see *Logins a whole workspace
shares*). They are listed under the **Settings** of the projects that can
use them, with the SSH host keys each has remembered, and nowhere else —
the start screen lists neither, and a project of another workspace can
neither see nor use them. Deleting a project deletes its own logins, and
deleting a workspace deletes the logins it kept for all its projects.

**Open the vault by itself.** Once it is unlocked, tick **Open by itself on this
computer** to keep the vault's key in the system keychain (Credential Manager,
Keychain, or the Secret Service on Linux). The passphrase is never kept. Anyone
who can sign in to this account can then use the saved credentials, so leave it
off on a shared machine. Untick it to need the passphrase again. A form that
asks for the passphrase carries the same tick as you last left it: opening the
vault once never turns it on.

**Where credentials were used.** **Where they were used**, under the saved
credentials, lists every time one was offered to a device — for a crawl, a
backup, an SNMP check, a ping from a device — with when and how often. It is kept
on this machine only, and can be cleared.

**Every saved login is tried.** Wherever Corelens logs in — a crawl under
either engine, a backup, an SSH tab, Path check, Tracert, and Path-Trace's
checks from a device — a device that refuses the chosen login is offered
every other SSH login saved in this project, in turn, before it is given up
on. An SSH tab to a device Corelens has never connected to offers the chosen
login alone the first time; connect again to have the others tried. Only a refused login moves on to the next: a device that does not answer,
or whose host key has changed, is reported at once rather than tried once per
login. Logins marked **Only where chosen** are left out, as the next
paragraph says. A typed login is enough to start a discovery with: while the vault is
locked, the run goes without the logins this project keeps, and the line
beside **Discover** says how many are left out, before the run and after it.
Only a saved login you chose for the run waits for the vault. A refused
password is submitted once. The saved login a device
accepted is remembered for this project, by its vault reference and never
its username or password, under the device's address, its port where that is
not 22, and the name it gave itself, so two devices behind one address each
keep their own. The next time, under either engine, that device is offered it
first, after a login saved for the device itself (a saved-login rule that
names the device) and ahead of the subnet and vendor rules and the run's
own logins, so a device is not shown a run of wrong passwords on every
crawl. Where one device is asked by itself (**Get device info** and the
like) the login chosen for the job is tried first and the remembered one
next. If the device refuses the remembered login,
the usual order follows, and the login it accepts instead is the one
remembered from then on. A login typed for one run has no vault reference
and is never remembered. Each login offered is listed under **Where they
were used**.

**Keeping a login to chosen devices.** A new SSH login, typed or imported,
goes only to devices it is chosen for: in the device, in a saved-login rule,
or as the login a job starts with. A device that accepted it once keeps
getting it. It is never tried in turn on another device by a discovery or any
other job, and Ask AI asks you before it starts a discovery with it. When you
open an SSH session on a device with no login of its own and the other saved
logins do not open it, Corelens names the marked ones and asks whether to try
them on that device. They are sent only if you say yes. Untick
**Only where chosen** beside the login in the project's credentials to have it
tried in turn, as every login was before 2.36.3. Logins saved before that stay
as they were: a notice after the update says how many there are, with a button
to keep them all to chosen devices.

**Starting too often.** A crawl, sweep, backup or validation started many times
within a minute is refused with how long to wait. A person never meets this; it
stops a fault from scanning a network in a loop.

## Run a crawl the way your estate needs

**Seeds.** **Seed devices** takes several at once: addresses, hostnames or
ranges up to a /20, separated by commas. Both engines first check a range on
the ports the run logs in on, telnet's too where the run allows it, and log in
only to the addresses that answer. The collector
checks every address of a range you named, whatever the subnet limit says,
and collects what answers after the seeds you named singly and what they
lead to, so that what those devices own and describe is known first; a
larger range refuses the run, so split it or tick its subnet's **Scan** box
instead. The collector works on as many devices at once as **At once**
says. **From CSV…** adds the address column of a spreadsheet.

**How it runs.** Both engines take these; under the collector the header
counts the devices as it goes, naming the last command each answered. **At once** sets how many devices are worked on together,
up to 32,
**Give up after** how long one device may take, and **Retries** how often a device
that did not answer is tried again — a refused login is never retried, and a
neighbour the collector follows for the first time, like an address only a
route named under the classic crawler, is tried once. **Stop**
stops at once, also while the run is still starting, and says **Stopping…**
until the devices being read have ended. **Devices this run** shows every device live: queued, probing,
authenticating, waiting for a push approval, collecting, done, or failed and why.
Its heading counts the devices by state, and each count is a button: press
one to list only the devices in that state (the ones that failed, say), press
it again to list them all. A device may answer a command with a reply Corelens
cannot read: its row then says how many replies those were and names the
commands, and the line the run ends with counts them. What the run concludes
is missing whatever they held.

**A device that is slow to sign in.** Corelens waits 30 seconds for a device's
first answer over SSH, and as long again for the key exchange and for its first
prompt. That suits nearly every device. For one that is slower still, raise
**Wait for a slow device**, under Advanced here or in the start screen's Settings
under Terminal:
one choice for this computer, up to 180 seconds, that discovery, backups, the
terminal and Ask AI all follow. An address where nothing takes the connection
is given up on after 8 to 10 seconds whatever is chosen.

**When a run ends.** The devices that could not be read are listed by
why, each cause counted. The buttons beside the list, and beside each cause
where there are several, put those addresses in **Seed devices** in place of
what is there, or copy them with **Copy addresses**: a group that timed out
is tried again after raising **Give up after**, one whose login was refused
after choosing another login. Nothing is sent until you press **Discover**.
A run's result stays in the tab until the project is closed. After that the
tab names the newest run kept with the project above the form, and **Open
its result** builds that run into the list again, with the devices that
failed, without sending anything to the network. The addresses a run saw
in its tables and did not follow are listed too, by kind; tick the ones to
visit, or the box in a kind's heading to tick all of that kind, and add
them to the seeds.

**What is read.** **Also read from each device** chooses ports and VLANs, spanning
tree and the routing table, and whether to look up names in reverse DNS. What was
read appears in the device's inspector under **From the last crawl**.

**Read in part.** A device that was being read when you pressed **Stop**, or
that ran out of the time **Give up after** allows one device, is kept with
what had been read by then. The list of what was found says so under how the
device answered: *Read in part: the run was stopped*, or *the time allowed
for one device ran out*, and what was not read. Where several were, what
none of them was read for is said once above them. The review and the report
of what changed list a drawn device that is no different in what was read
under **Read in part**, apart from the ones that changed, and on the diagram the device's **Status** tab shows it as **Last read**, as
does **From the last crawl**. Nothing is concluded from what such a device
did not say: no one-way link, no orphan, no trunk left unidentified, no
drawn link offered for removal, and no neighbour or route called lost when
two crawls are compared. Where an earlier run read a table this one came
back without, the earlier reading is kept and shown with its own date. A
run that reads the device in full takes the note away.

A device whose session failed part-way is kept the same way. A role judged
from a device that was not read in full says so, in the review and beside
**Role** in the inspector, and the run that reads it in full judges it
again: the review shows the change, and a role or a shape you set yourself
is left alone.

**Login refused.** A device that answered and refused the login is in the
list of what was found as **Login refused**, or **Enable password refused**
where it took the login and not the enable password, or **Enable password
needed** where it asks for one and none was given. It is not ticked, it
counts with the devices that could not be read, and what an earlier run read
of it stays as it was. The classic crawler keeps what a device answers at
its user level when only the enable password is refused or missing, be it no more than
its name, model and serial, and marks it as read in part, saying so.

A run replaces the tables it read and no others. Where a run that was not
cut short brings back only some of a device's tables, its routes for
instance, the ports, VLANs or spanning tree an earlier run read stay, and
**From the last crawl** says beside each of them when it was read. The
review names the tables read again and the ones kept. A table the device was
asked for and answered with nothing is no longer kept: it is emptied, the
review says so (*VLANs: none now, 5 before*), and **From the last crawl**
names it as asked for and none on the device. This is told from a
collection; the Classic crawler does not say which of the two it was, and
the earlier table stays.

**Which login where.** The discovery form offers the project's saved login as a
tick box, named, and **off until you tick it** — a crawl logs into a whole
estate, so it does not start doing that on its own. Ticked, it is tried first;
the project's other saved logins follow, then anything typed below it. The
same goes for each SNMP row.
In a device's inspector, **Log in with** and **SNMP with**
pick saved credentials to try on that device first. **Saved credentials by subnet
or vendor** in the crawl panel does the same for a subnet or for every device a
neighbour reports as, say, a FortiSwitch. The most specific match is tried first.
Write a port after a subnet (`192.0.2.0/24:2222`) to keep its login for what is
logged in to on that port. Where two devices drawn on one address keep different
ports, each one's own login is offered only on its own.
Only the vault's reference is sent; the password never leaves the vault.

**A device that answers on another port.** Under **Log in with**, on the
inspector's Identity tab, **SSH port** and **Telnet port** say where the
device answers when that is not 22 and 23; empty is the usual one. A port is
kept when you leave the field or press Enter, and Escape puts back what was
there. Every login to the device goes there: a terminal, a session through it,
the external client, Diagnose network, a backup, Get device info, its
neighbours read now, a trace or a ping made from it, the assistants' reads and
a change. A port you type for one action (in the Connect form, on Tracert) is
used for that action instead. A discovery that logged in on another port
writes it on the devices it draws; for a device already drawn the review
offers it, ticked where the device kept none and unticked where it keeps
another, so a port you typed is never replaced unless you say so. Where the
run logged in at another address than the one the device is managed on, the
port and that address are one offer: you take both or neither. A device
that keeps none is dialled on the port its last run logged in to it on, which
the empty field shows, and on 22 where no run says otherwise; type 22 to have
22 all the same. A run's port is taken for a device only where the run met it
under its own name, and never from a run that reached it through a neighbour.
A backup is the exception: a device that keeps no port is backed up on the
**Port** set in Backups. Two devices can share one address, each on a port of
its own, as behind a port forward: they are drawn, backed up and diagnosed as
two, and each has its own remembered host key. A session through another
device reaches one on a port of its own where that device's ssh client is
documented to take a port: IOS and IOS XE, IOS XR (from 1025 up), Arista EOS,
Junos, FortiOS and a Linux shell. Through any other, NX-OS among them, it is
refused and nothing is typed.

**Devices that offer only the older SSH algorithms.** With the Corelens
collector chosen, the Discover form offers **Offer the older SSH algorithms
at once to these devices**. The older algorithms are SHA-1 key exchange,
CBC ciphers (3des-cbc among them), SHA-1 MACs and DSA host keys. Every
device is offered the newer ones first,
and one that agrees on none of them is connected to once more with the
older ones offered after them. Its log says so, and names what the device
offers and what was agreed. An address named in the field is offered the
older ones on its first connection, which saves that refused connection.
Tick **Never connect a second time with the older SSH algorithms** under it
and a device that is not named is left at the refusal: it is listed as not
reached and its log says why. The tick is off by default and is remembered
with the rest of the scan. The classic crawler reads neither: it offers every device the older
algorithms after the newer ones on its first connection.

**One device's neighbours, ticked and added.** Select a device and press
**Neighbours** in the inspector's row of actions, or right-click it and
choose **Connect**, then **Neighbours…**. The list is the device's LLDP and
CDP neighbours as the newest finished collection run holds them, one row a
cable: the device's own port, the neighbour's name, its port, its address
and its platform, which of the two protocols reported it, and where the
project has that neighbour already:

- **On this page**, with the name it is drawn under where that differs from
  the name it gave. *Already linked* means this cable is a link on the page
  too, and there is nothing left to add.
- **On the page …**: the project holds the device on another page.
- **Not in the project.**

Where the project has no finished run, or the newest one did not collect
the device, the list says so. **Read now** asks the device itself, over the
login saved for it or for the project: it is logged in to, recognised, and
sent only its catalog's CDP and LLDP neighbour commands, which the line
above the list names afterwards. No neighbour is contacted. A device with
no address or no saved login says so, and **Read now** cannot be pressed.
A reading taken this way is over SSH, directly; a device reached only over
telnet or through another device is read by a collection instead.

Tick the rows you want, or the box at the head of the column for all of
them, and press **Add to diagram**. The devices are placed round the one
you asked, clear of what is drawn, each with a link carrying the port at
each end; two cables of one bundle are one link, as in a crawl. It is one
undo step. A neighbour already on the page gets its link and is not drawn
a second time; one the project holds on another page is drawn here as that
device, with the name, type, address and login the project has for it.
Nothing already drawn is renamed, moved or removed, and no check is added.
While the app is view only the list can be read; **Read now** and **Add to
diagram** are refused.

**A diagram you drew, checked against its own devices.** Right-click an
empty part of the canvas and choose **Fill in drawn links from the
devices**. Every device drawn on the page that has an address and a login
is asked who is on its ports — its CDP and LLDP tables and its own port
table — and nothing else is contacted: a neighbour a device reports is
never dialled, and one that is not on the page is not put on it. Routing,
BGP and ARP are never read: a cable is told by what is plugged into a
port, not by who a device talks to. What the devices say is matched to
what you drew, as one undo step:

- **A drawn link the devices confirm** takes its port at each end and is
  coloured by what the port is made of: Ethernet (copper), SFP or QSFP. That
  comes from the type the device prints for the port; where it prints none,
  from the port's name (`Te…` is an SFP, `Hu…` a QSFP). A Nexus names every
  port `Ethernet`, so a port it gives no type for is left uncoloured.
- **A cable the devices report between two drawn devices that you did not
  draw** is drawn, with its ports filled in — where the far device was
  named, or its serial number given. See "what is believed" below for what
  is not enough to draw one.
- **A drawn link no device reports is never removed.** Where at least one of
  its ends was asked, it is kept as a **logical link**: purple and dotted,
  "Logical: no cable found" in the legend — a link drawn to illustrate
  something, or between two BGP peers with no cable between them, stays
  exactly where you put it. A link whose ends could not be asked is left as
  it was; the status line says how many. A link you set to **Logical** or
  **Tunnel** yourself is not checked at all.
- **Management links** — a cable on a device's `mgmt0`, `Management1`,
  `fxp0`, or a switch's `Gi0/0` — are drawn in **sky blue**, thinner than a
  cable. **Hide management links** on the same menu takes them off the page
  and out of exports without deleting them.
- **Hide logical links** takes every link that is no cable off the page and
  out of exports: layer 3 neighbours, tunnels, and drawn links with no cable
  found. It is on the canvas's right-click menu, on a logical link's own, and
  as a tick under **Ports and links** in the canvas strip. Nothing is
  deleted, and each page keeps its own choice.

**What is believed, and what is not.** A wrong cable is worse than a
missing one, so:

- **Which drawn device a neighbour is** goes by its serial number, then its
  name — what the device calls itself when it answers, then what it is
  called on the page — then the address it is managed on. Whatever two
  devices share identifies neither: a serial that comes under two names
  (cloned virtual switches all report one), an address two neighbours give
  (an anycast or a virtual address), a name or an address two drawn devices
  have. Where the serial names one drawn device and the name another,
  nothing is guessed.
- **Whose an answer is.** The device that answers at an address says what
  it is called. Where that is the name of *another* device on the page, the
  answer is counted as that device's, and the status line names the device
  whose address needs correcting. Two differently named devices drawn with
  one address are two devices; where the answer does not say which of them
  it is, neither is asked. The same device drawn twice, under one name and
  one address, is one device.
- **A match by address alone** can confirm a link you drew. It never draws
  one.
- **One port, one cable.** Two reports that put two cables on the same port
  of a device cannot both be right, and neither is believed — unless both
  ends report one of them. A cable both of its ends report says so.
- **Several neighbours on one port** are a shared segment — a provider's
  layer-2 service between routers, a switch that passes CDP through — not
  one cable. It can confirm a link you drew, and draws none.
- **A neighbour seen over a tunnel, a VLAN interface or a loopback** is an
  adjacency, not a cable, and is left out. A cable on a subinterface is the
  cable on its port.
- **Where LLDP sends a port's description** instead of its name, each end
  names its own port and the description is kept only where nothing else
  names that end. CDP and LLDP are both read; where both name a port's
  neighbour, CDP's word for the far port is used and LLDP fills what CDP
  left out.
- **By MAC address, for a firewall or a router only.** An FTD and most
  firewalls speak neither CDP nor LLDP. A link you drew from a switch to a
  firewall or a router is filled in from the switch port that learned the
  address of one of that device's own interfaces — read from the device
  itself, so it needs a login — and of no other such device, and no more
  than eight addresses. One address is one cable: where two switches both
  learned it, the port that learned fewest is where it is plugged in; a
  bundle to a pair of switches gets both. A VLAN interface never names the
  port, an address learned over the overlay (`nve`), a VLAN interface or the
  peer link is not on a cable, and a port you typed is kept. This never
  draws a link nobody drew, is never used for a switch — in a fabric every
  leaf answers with the anycast gateway's address — and an ARP table is
  never consulted, for the same reason. These readers are built from the
  vendors' documentation and say so until a device's own output has
  confirmed them.

**Every link Fill in touched says what it rests on**, when you point at it
and in its details: which device reported it, on which port, what it said
it saw there, and whether the far device was matched by serial number, by
name, or by address only. A cable that looks wrong can be traced to the
report it came from. The status line says what was left out and why:
cables reported and not drawn, neighbours that are not on the page, and
devices whose address answered as something else.

A legend at the top left of the canvas says what each colour means, for the
colours on the page; exported drawings carry the same key. A colour you gave
a link yourself is kept, except that a logical link with no cable found is
always purple.
**Clear the marks the devices left on links** takes the colours off again
and leaves the ports.

**What a device is, without a crawl.** Right-click a device and choose **Get
device info**. Corelens logs in to that one device — its own address, with
its own login or the project's, and the project's other saved logins in turn
if that is refused — asks it what it is, and writes the answer
into its fields: hostname, model, every chassis serial, software, the base
MAC where the platform prints one, and the members of a stack with their
serials. The addresses on its own interfaces are added to its **Addresses**
under **Checks**, each named after its interface; the address it is managed
on stays the primary, and no check is made for the others until you add one.
Link-local addresses (`fe80::…`, `169.254.x.x`) are left out: nothing off
that link can reach them. The answer lands on the device whichever page is in
front when it arrives, and on every other drawing of it — a device on another
page managed on the same address.
This is not a crawl. The device is asked its version, whatever else
its platform needs to state a model and serial, its stack table and its own
interface table; it is
never asked about its neighbours, its ARP or MAC tables or its routes, no
other address is contacted, and nothing is written to it. The status line
lists the commands that were sent, so you can tell a network's owner exactly
what was asked. A field the device did not answer keeps what you typed, and
the display name is never changed. It works over SSH; a device reached only
by Telnet or SNMP is not read this way.

**A shell on a device.** Right-click a device and choose **SSH to this
device**. It logs in with the device's own saved login — the project's other
saved logins in turn if that is refused — and opens as a tab in
the bottom panel's **SSH** section, beside every other shell you have open —
a real terminal, so line editing, colour and `?` completion all work as they do
on the device. Switching tabs keeps everything the device has said. A device
with no address says so rather than waiting to time out. A device with no
saved login, and none saved for the project, opens the SSH section's Connect
form with its address filled in, for you to type its user name and password.
Sessions are never saved: closing the project closes them all.

**An address, a user name and a password, typed.** In the **SSH** section,
**Connect to an address…** opens a form: the address or host name, SSH or
Telnet, a port if it is not the usual one (left empty, a device of the
project is dialled on the port it keeps), and the login. Type a **User
name** and a **Password**, or choose a **Saved login**; typing takes the
saved choice away, and choosing a saved login empties what you typed, so it
is always clear which one is used. A typed login works with the vault locked,
and for a device that is not on the diagram at all; nothing is added to the
diagram. **A typed login is used for that one session and is not saved**: it
is not put in the vault, the project or any log, the password is taken out of
the form as soon as it is sent, and the device is offered that login once,
with no other tried after it. When such a session ends, Enter in its tab
brings the form back with the address filled in, and you type the login
again. A typed login is not used for a session through a neighbour.
An address typed that is one of the project's devices opens as that
device's session, its tab named after it; connecting again to an address
whose session has ended opens in that ended tab, its screen kept, rather
than in a second one beside it. When a session cannot be opened, the form
says why in plain words (nothing answers, nothing is listening on that
port, the device closed the connection and may offer Telnet only, the name
is not known, the host key changed, the login was refused) with what to try.
Where the session goes through a neighbour and it is the neighbour that did
not answer or refused the login, the words name the neighbour. The kind of
failure and the operating system's error number are kept in the
application's log, without the device's address or name.
The address field offers the project's devices by name and address, then
the addresses this project opened a session to from the form before. Those
are kept with the project, the newest twenty: the address alone, never the
user name, the password or the port.

**Telnet, for equipment that offers nothing better.** Right-click a device
and choose **Telnet to this device**. The session opens in the same **SSH**
section, its tab marked *telnet*, and is typed into, logged, kept alive and
reconnected with Enter like any other. It logs in with the device's own saved
login, or the project's, and only that one: trying the others would send
more passwords in the clear. A device with no saved login is opened anyway,
and its own *Username:* and *Password:* questions are on the screen for you to
answer, which is also how a device with only a line password is reached.
From the Connect form, Telnet takes a typed user name and password as SSH
does, and answers the device's two questions with them; a password typed with
no user name answers a device that asks for a password alone, once; and with
nothing typed or chosen the device asks on the screen.
**Everything you type, the password among it, crosses the network
unencrypted**, and the status line says so each time. Telnet is never used
unless you choose it; prefer SSH wherever the device has it.

**Or the terminal you already use.** The same menu offers **SSH in an external
terminal**, which hands the connection to PuTTY, Terminal or whatever your
desktop uses. **The password is not passed to it** — no client takes one
without putting it on a command line, where the rest of the machine can read it
— so the client asks, with the username already filled in. Corelens knows
nothing about a session it did not open: no log, no colouring, no keepalive.
Set which one the first menu entry uses, and the command to run, on the SSH
tab.

**A serial console, the port found for you.** For a device with no address
yet, one that has lost its configuration, or one sitting in its boot loader:
plug the console cable in and press **Console** on the dock's **Console**
tab, or
right-click a device and choose **Console to this device**. Corelens lists
this computer's serial ports and opens the USB serial adapter among them —
the console cable, or the device's own USB console socket — so you do not
need to know whether it is COM3 or COM7 today. Console sessions have a tab
of their own in the dock, beside **SSH**, and are typed into, logged, found
in, reordered and closed the same way as a shell.

- **Port** is *Automatic* unless you choose one. With two adapters plugged
  in Corelens will not guess, because a guess types into the wrong device;
  it says so and you pick. A console on a built-in or Bluetooth port is
  never picked for you, and is always in the list.
- **Speed** is 9600 unless you change it, and the change is remembered. The
  line is 8 data bits, no parity, 1 stop bit, no flow control.
- **Nothing is sent by opening it** — no wake-up Enter, no probing for the
  speed. Press Enter yourself. On a console a stray byte can interrupt a
  device that is booting.
- **Send break** appears on a console session and holds the line for a
  quarter of a second: what a boot loader waits for during password
  recovery. It is sent only when you press it.
- If the cable comes out, the tab stays with what it said; press Enter in
  it to open the same port again.
- From a device's menu the tab carries the device's name, but the cable is
  whichever one is plugged in: Corelens cannot tell what is at its far end.
- On Linux the account must be allowed to use serial ports (the `dialout`
  group on most systems); the refusal says so. Linux also lists the
  kernel's placeholder `ttyS` ports, which are never picked automatically.

This has been tested against a pseudo-terminal, not yet against a real
console cable.

**The order of the session tabs is yours.** Drag a session's tab onto
another and it takes that place; the rest move along. With the tab focused,
**Ctrl+Shift+Left** and **Ctrl+Shift+Right** move it one place. Only the
order changes: the session in front stays in front, and no shell or log is
touched.

**The controls on the SSH tab** apply to every session you have open:

**A device this computer cannot reach.** Where only a neighbour can reach
a device — a management network with no route from here — right-click it
and choose **SSH through** *the neighbour's name*: there is one entry for
each device a link on the page joins it to that has an address, up to six.
Corelens logs in to the neighbour, runs that device's own `ssh` to the
target with the same login, and hands you the session as an ordinary
terminal tab; the tab's tooltip says which way it went, and reopening it
goes the same way. The password is typed only at the far device's own
prompt. Nothing is changed on either device, and a hop made from a Linux
host writes nothing to its `known_hosts`. A wireless controller has no
client to hop from and says so.

- **Font** and **Size** — how the terminal is drawn. Remembered on this
  computer, not in the project. A size is taken as you type it, and one
  outside 8 to 32 is put in range when you leave the field or press Enter.
  Escape puts back the size the field had when you clicked into it.
- **Find** — searches what the session has said. Every match is marked,
  and beside the box it says which one is selected and how many there are
  (*3 of 12*), or *No match*. Enter goes to the next, Shift+Enter to the one
  before, Escape closes it and leaves the screen at the line it found.
- The screen stays at its newest line when a bar opens or closes above it,
  you come back to its tab, or the panel changes size; a scroll up you made
  yourself, or a line you searched for, is left where it is until you type or
  scroll back down.
- **Colour the output** — adds colour to devices that send plain text: errors
  and `%` lines, up and down, addresses, MACs, interface names and the prompt.
  *Administratively down* is coloured apart from *down*, because one is a
  decision and the other is a fault. A device that colours its own output, and
  anything drawing a full screen, is left exactly as it is.
- **Save the log** — appends a readable transcript of this session beside the
  device's backups: the same configuration folder, the same folder per device,
  the same file-name pattern, with `session` as the kind and the time the
  session began. One file to a session: stopping the log and starting it
  again, or reconnecting in the same tab, goes on in the same file, and
  another session to the device has its own. The line under the screen names
  it, with the whole path when the pointer rests on it. Escape
  sequences are taken out, so the file can be read and diffed. A ✎ on a tab
  says that session is being recorded. On to begin with, wherever a
  configuration folder has been chosen; **Settings ▸ Start every session
  logging** turns that off. With no folder chosen yet, the box stays clear
  and the panel says where to choose one: on the **Backups** tab, or under
  **Settings → Folders** in the project.
- **Copy on select** — highlighting text copies it. On to begin with.
- **Keepalive** — how often, in seconds, to tell the connection the session
  is still there, so a firewall or NAT in between does not drop it. This is an
  SSH-level message. **Last confirmed** says when the connection last took
  one. Set it to 0 to turn it off. A new interval is taken, and sent to the
  open sessions, when you leave the field or press Enter, not while you type
  it.
- **Keep the command line awake** — on by default. A device's own idle
  timeout (`exec-timeout` and its kin) counts only what is typed, so an
  SSH keepalive alone does not stop "Inactive timeout reached, logging out".
  With this on, each keepalive also sends a space and a backspace, which
  cancel out. They go only when the line is a bare prompt (`LEAF-05#`,
  `router>`, `$`) and you typed nothing since the last one. Nothing is sent
  into a half-typed command, at a `--More--` or at a question, and never a
  newline. The keepalive interval has to be shorter than the device's
  timeout.

**The project's own login.** **Settings** holds one SSH and one SNMP
login for the whole project: **Save** puts it in the encrypted vault, **Replace**
types a new one over it, and **Wipe** takes it out of the vault altogether.
**Every device with no login of its own uses it**, so a whole estate needs one
password typed once.

**An API login.** A **Device or FMC API login** in the vault is a token, or a
username and password, for a device's own HTTPS API — a FortiGate, an AOS-CX
switch, or the FMC that manages FTDs. Leave the username blank for a token, and
set the **HTTPS port** only when it is not 443 (a FortiGate's admin port is
often moved). Pick it under How to log in on Discover devices, and the firewall's
policies, addresses and FQDN resolutions are read over it. The first
time Corelens meets the device's certificate it sends no login: the certificate
is listed on the Collect tab and under **SSH host keys** in the project's Settings,
with its fingerprint. Compare the fingerprint with the device, choose
**Approve**, and collect again. From then on the login goes only to that
certificate; **Forget this key** in Settings is how a replaced box is shown and
approved again. An FMC or ISE saved under **FMC and ISE** is approved there,
with **Test connection**. Cisco's cloud-delivered FMC is a public site: its
certificate is checked as a browser checks one, with nothing to approve.

**A login for one device.** **Its own username and password**, further down the
same inspector, is where you type one instead of choosing one. SSH takes a
username, a password and an enable secret; SNMP takes v2c or v3 with its
algorithms. **Save** puts it in the encrypted vault — making the vault and
asking for a passphrase if there is not one yet — and writes only its reference
on the device, so it is still there after the app is closed or updated.
**Replace** types a new one over it and **Clear** deletes it from the vault
outright. The project file never holds the password, which is why it can be
handed to somebody else.

**Before and after.** **Dry run** shows what a run would do — seeds, logins,
limits, commands — without sending anything. It names each public range
among the subnets, says that the way out is still not followed there and
what a scan of such a range leads to under the engine chosen,
says where the SNMP login is not sent, and which addresses are tried once.
The logins it lists for a seed are in the order for a device met for the
first time: it does not know which login a device accepted on an earlier
run, which is offered first (see *Every saved login is tried*), and says
so under the seeds. For the classic crawler it lists the commands most
devices are asked and, apart, the ones a UniFi switch is asked instead.
Under the collector it lists each
seed's logins in the order the collector offers them, says that a range is
collected after the seeds named singly, says how many devices are worked
on at once, and says that the commands
are each device's catalog's, known only once the device is recognised; its
**Preview the plan** logs in to each seed, recognises it and asks what it can do,
sends nothing else, and keeps the plan as a run under Advanced. **Profile** saves the whole form
under a name (never a password) to use again: everything the form remembers
between runs, the Scan boxes, the kinds to log in to, the engine and the
pacing included. A profile saved by an earlier version holds fewer settings,
and loading it leaves the others as they are.

**Collect again.** Under Advanced, choose an earlier collection run on the
run timeline and press **Collect again** beside its other buttons: what that run was pointed at (its devices, limits,
subnets and saved logins) is sent once more, and when the new run ends the
two are compared. With a saved login and private subnets only, one press
does it, and Discover's form is left as it was. Where the run's login was typed at the time, or its subnets
include a public range, nothing is sent yet: Discover's form shows what the run
was pointed at, its own subnets and limits included (none, where that run had
no boundary), for its login to be typed again (a user name is enough where
that login had no password). What you change in the form is what is sent. The note above **Discover** names the range and says that a neighbour there is logged
in to only because it is listed and that an address that only answered a
scan of it is not. **Discover** then collects it as it
was; **Leave it out** drops the public range first, and the run is then
compared only with a run of those same limits. Collecting a run again changes
nothing of the scan the project remembers: once the held run starts, or with
**Use the form only** in the bar beside **Discover**, which says which run
is held, the form shows the project's own devices, logins and
options again.

**What changed in each run.** Each run on the timeline is counted against
the last finished run before it that was pointed at the same devices, with
the same limits; the row names that run where it is not the one just before.
Where there is none, it is counted against the last finished run there is,
and says that the two were pointed at different devices. A run that was
stopped says so: some of what it lists as changed may only not have been
read. The first time a project of many runs is opened this takes a while:
the rows fill in from the newest, and can be used meanwhile.

**What it found.** **Findings** lists loops nothing blocks, duplicate MACs,
one-way links, drawn links nobody reported, spanning-tree-blocked links, up trunks
with nothing identified on them, and devices linked to nothing. A trunk the
default route leaves by is still listed, and the finding says so: the next
hop is an address beyond the port, not what the port is plugged into. An
up trunk with one host alone on it is not listed: the switch's own
forwarding table says what is there. One with several addresses learned on
it is, and the finding says how many. A switch that calls every one of its
ports a trunk (a UniFi switch under its default port profile does) is
listed only for the ports with such a crowd. A loop is reported only where
the spanning tree of every switch on it was read and every port on it
forwards in the same VLAN; the finding names its cables and those VLANs.
A switch that says it runs no spanning tree blocks nothing, so its trunk
and access ports count as forwarding, and the finding says that it runs
none. Routed links, a firewall's ports, management ports and the cables of
one port-channel are never a loop. **Port outside spanning tree** is a ring
that nothing blocks, where one port on it carries VLANs and is not in its
own switch's spanning tree. Where switches are cabled in a ring and one of
them gave no spanning tree (the run was stopped first, or it was not
logged in to), the finding is **Spanning tree not read** and names it:
whether a port on the ring is blocked is not known. A one-way link is
reported only where the far device was read for its neighbours, and only
drawn cables are compared with what the devices report, never a tunnel or a
layer-3 link. A device whose neighbour tables the run could not read is no
orphan. **Blocked by spanning tree** names the VLANs a link is blocked in
where it forwards others, and those. Each device gets a
role — core, distribution, access, edge, firewall — with the reasons in its
**Role** field. A switch's role is where it sits among the others: the
switches the network leaves through (their own default route goes to a
provider, or they are cabled to a firewall or a router) are the core, a
switch below them with switches below it is distribution, and one with
none below it is access. A router or a firewall plugged into an access
switch does not make it the core: the cable alone is believed only where
no switch that routes, is the spanning-tree root or has more switches on
it stands above that one. A cable into a management port counts for
nothing, and a switch's name is believed only where nothing it reports
says. In a leaf-spine fabric the spines are the core and every leaf is
access, whatever is plugged into it and whether or not the network leaves
by it. A fabric is recognised by its VXLAN tunnels, or by its cabling:
every leaf cabled to every spine, and no spine to another. Two sites or
two pods joined by tunnels are a fabric each, and switches that join the
spines of both are the core over them. A campus that runs tunnels between
its cores and its access switches is cabled like a fabric too, and is told
apart by the names of its core and distribution switches. On a page with Physical and Logical views, cables go on Physical
and layer-3 hops (dashed **L3** links) on Logical.

**Review before it lands.** **Add … to diagram** lists every change first: new and
changed devices ticked, moved and missing ones not. Only what you tick is applied,
as one undo step. Each kind says how many of its changes are ticked, and
**All** and **None** beside it tick or untick them at once. A review of more
than thirty changes has a filter box: type part of a name or a detail to see
only the changes that match. **All** and **None** then act on the changes
shown, and a change the filter hides stays as it was ticked and is still
applied. Once the changes are applied, the devices that were added are
selected and the diagram moves to show them (the whole page, where it was
empty before), so that they can be moved at once. A layout then arranges
the whole page with them in it; change the selection, and it arranges what
you selected. A device
that a view or a hidden layer keeps off the diagram is not selected.

**What a second run found different.** The box above the review says what
changed since the diagram was drawn, device by device: the trunk that lost or
gained a VLAN, the spanning tree whose root or root port moved and the ports
it blocks now, VLANs that came or went, ports that changed state, speed, mode
or VLAN, routes that came, went or lead elsewhere, and addresses. The same
change on several ports, trees or routes is one line. Devices in which
nothing differs are counted, and the review lists them as read again. Error
counters and uptimes move all the time and are not told as changes. Open an
earlier run again, and a device the diagram holds a newer reading of is
listed with both dates, unticked: what that run has of it is how it was, not
what has changed.

**What a run did not read changes nothing.** A drawn device is offered for
removal only where the run read the devices it is cabled to and none of them
reports it any more. A run you stopped offers no removal. One that was
pointed at part of the network, was refused a login or failed part-way on a
device says nothing of the devices it did not read. Nor does a device that
has never named a neighbour: a firewall with neither CDP nor LLDP on would
not report what is beside it, gone or not; nor one whose neighbour tables
this run did not read, which the Classic crawler does not on every platform.
What a device said of
itself when it was logged in to is never replaced by what a neighbour says
of it; what the Meraki Dashboard says of the devices it manages does replace
it. A port-channel is recognised by its name at either end or by its
member ports, so a run that read only one end, read the switch over SNMP, or
stopped before it had read the port-channels, offers no second link beside the one drawn. Where the
diagram holds a port-channel's member cables as links of their own, the
review offers to fold them into the one link, and says which they are.

**The main address stays.** Checks and logins use a device's main address. A
run that would use another of its addresses (the Classic crawler prefers the
loopback) leaves the main one as it is and offers the other, unticked, with
the port it answered on there. Only where the old one is no longer among the
device's addresses, or only a neighbour had named it, does the row of
the device change it, and the row says so.

**A role an earlier version judged wrongly.** A device on the diagram keeps
its role and its symbol until you say otherwise. Where a run that read the
device, and every switch the diagram has around it, gives it another role
or symbol, the review offers that on a line of its own, with the reason. It
is ticked where the role on the diagram was written by a run, and left
unticked where you may have typed the role or chosen the symbol. A role in
words of your own is never offered another.

**The list of what a run found** is in the order the run met the devices. A
press on a heading (Device, Kind, Probe address, Platform, How) sorts by that
column, a second press turns the order round, and a third gives the run's
order back.

**A page drawn several times by an earlier version.** In earlier versions
a crawl drawn onto a page again could leave copies behind: the same
**Unmanaged switch** stacked once per draw on one spot, each copy cabled to
the switch above and to every host behind the port, and now and then the
same discovered link written again between the same two devices. A draw no
longer makes them, and the next result you apply to such a page folds the
ones that are there, in the same undo step: one copy of each such switch is
kept (the one you changed, if you changed one, otherwise the oldest), the
links of the others are moved to it, and links that say exactly the same
thing twice are reduced to the oldest. The status line says how many copies
and links went. Only what discovery made and nobody touched is folded: a
copy you renamed, annotated or put a check on stays, and so does a link you
drew, restyled, bent or put a check on. One **Undo** brings everything back.

## Is there a newer release for a firewall?

**Inventory** → **Check for newer releases** asks each FortiGate and Palo
Alto firewall in the table, over its saved login, which releases it is
offered. It asks you first and says how many firewalls it signs in to. It
installs nothing, and no account at the vendor is needed. The firewall may
ask its vendor's update server; Corelens itself sends nothing to either.

The answer stands in the **Newest release** column:

- **FortiGate**: the newest release it is offered in the train it runs, with
  *Mature* or *Feature* as Fortinet marks it. This is not Fortinet's
  recommended release, which Fortinet publishes separately.
- **Palo Alto**: the preferred release in the train it runs.
- **No answer**: the firewall listed nothing for its train. Corelens then
  names no release.

Another train (8.0 beside 7.6) is never called an update. Ask AI answers the
same question about one firewall, and a diagnosis mentions a newer release
found in the last 30 days. Other vendors are not asked.

## What is plugged into the switches

**Inventory** → **Connected devices** lists every device the newest
collection run found on a switch port: its name, address, MAC and maker,
what kind of device it looks like and how sure that is, the switch, port and
VLAN, the power it draws, its 802.1X or MAB state, and whether it is new,
moved or gone since the run before. Run a collection from Discover first;
the list is read from what that run collected, and asks no device.

- **Names** come from, in order, the device's own DHCP host name, what it
  says of itself over CDP or LLDP, reverse DNS, and NetBIOS or mDNS. Reverse
  DNS is on; NetBIOS and mDNS are off until you tick them. Endpoints are
  never port-scanned.
- **Kinds** (IP phone, access point, camera, printer, workstation and the
  rest) are worked out by rules from what was collected: CDP and LLDP,
  DHCP options, the voice VLAN and voice domain, PoE, the name and the
  maker. A computer plugged into a phone is told from the phone by the VLAN
  each is in: the port's power and its voice VLAN are the phone's. A switch
  nobody collected is a network device, listed once. Each says how sure it is (high, medium, low) and why; pick a row
  to see the evidence. A kind is a profile, not a proof.
- On Cisco IOS and IOS-XE switches the run also reads `show power inline`,
  `show access-session` (or `show authentication sessions`) and, where the
  device sensor is on, `show device-sensor cache all`, which adds DHCP and
  LLDP details of each device. On Aruba AOS-CX it reads the port-access
  clients. On other platforms the list is built from LLDP, the MAC and ARP
  tables and the running configuration.
- Narrow the list by switch, VLAN, kind or words, or to **Needs review**:
  devices whose kind is unknown or of low confidence, a private
  (randomized) MAC, or no port found.
- Pick a device to keep your own word about it: what it is, its owner,
  where it is, a note. Your word overrides the profile and is kept with the
  project.

**Export Excel** writes a workbook with a summary, every device, a sheet per
VLAN, the port map with the free ports, 802.1X and MAB readiness (what each
port does now and what each device suggests), the devices that need review,
and what changed. 802.1X usernames are left out unless you tick **Include
802.1X usernames** for that export; the tick is not remembered.

## More checks, and their history

**Kinds of check.** Besides ping, TCP, DNS and HTTP(S), a probe can be a **UDP
service reply** (it sends a DNS query, an NTP request or bytes you give, and is
healthy on any reply), a DNS check that **asks one server** for a record type,
or **SNMP uptime** with a saved credential — a device that restarted since the
last check shows as a warning.

**Templates.** **Save as template** on a probe, then add it to another device with
**From a template…**, or to every selected device at once.

**History.** Each probe shows its response time and status as sparklines, live or
over the last hour, day or three days, with how much of the time it was up.

**Path check.** The **Path check** tab asks whether one device can reach another:
from this machine on ICMP, a TCP port or a UDP port, or from a device using its
own ping over SSH. It shows the path the diagram draws between them, hop by hop,
and names the first one that is down.

**Path-Trace.** **Path-Trace** in the bottom panel answers a different question
from Path check beside it: not *can* A reach B, but *which way would it go*.
Pick a source device, a destination address, and it reads the tables a crawl
collected — nothing is sent. Where a device's **forwarding table** was
collected (CEF on IOS, `show forwarding` on NX-OS, the kernel's routes on
Cumulus or a FortiGate, the Junos forwarding-table), that is what each hop
is looked up in, because it is what the device forwards by; the routing
table is used only where no forwarding table was read, and the hop says
which. Where the two send the packet different ways, the hop and the
trace say so; a longer prefix to the same next hop or out of the same
interface, as a forwarding table keeps for each neighbour on an attached
subnet, is not a disagreement. A forwarding table names no protocol, so the
hop shows the one the routing table holds for the same prefix, and a dash
where it holds none. You get the hop-by-hop decisions with the
prefix, protocol, next hop, outgoing interface and metric; **Why this path?**
explaining which route won and why, including a BGP next hop resolved through
the IGP down to a real cable; every equal-cost path where there is more than
one; and the path lit up on the diagram with everything else dimmed: its own
links carry arrows the way the packet goes, each equal-cost path by itself,
and a path partly out of sight is brought into view. A path
is shown under the question it answers and no other: type another destination
and it goes until you run that one, or type the first again. While a path is
worked out the button says **Working…**. The question and its answer are kept
when you look at another tab.

**Policy routing on Cisco IOS and NX-OS.** A collection reads which interface
applies which route-map, and the one a device applies to its own packets. A
packet that arrives there is followed by the entry that matches it, by its
access list and its next hop, interface or VRF, and the hop names the entry.
Where an entry names several next hops or interfaces, the first that is up is
used, in **Simulate a failure** as well.
Where an entry turns on something a trace does not know, such as the packet's
length or a list that was not collected, the hop says so and the routing
table is used. This is built from Cisco's documentation and has not been
tried on hardware.

**Simulate a failure** takes a device out of the calculation and works the path
out again. **Nothing is sent and no device is changed** — it filters the copy
of the routing tables already held, and any alternate it finds is one that
device's own table already contains, which it says.

It will tell you when it cannot answer rather than guessing: a named VRF, a
device whose routing table was not collected, or anything VXLAN, each say what
is missing. A crawl collects routes from the global table only; a collection
reads every VRF.

Over a collection, a switch that does not route is traced as the host it
is: its own packet goes to the default gateway the switch says it is set
with, where the collection read that (from Cisco IOS, ArubaOS-Switch and
Cisco small business switches). Where it did not, the packet goes to the
gateway of its subnet, if the collection names one (an FHRP address, or the
address of a device that routes, on that subnet or in the switch's own ARP
table). The hop says what the gateway was taken from. Where nothing names
one, or more than one fits, the trace says so and stops. The device a trace stops on is listed with dashes and the
reason; it is never said to hold the destination. A device chosen as the
source sends from the address of the interface the packet leaves by, which the
hop names, and the way back goes to that address.

A Cisco ASA or FTD is followed under both names of its interfaces: the next hop
of its route, the address a translation to the interface gives, and the objects
and groups its NAT rules name. A rule that keeps a flow untranslated is named on
the hop, and no rule after it is asked. A FortiGate with virtual domains has a
routing table in each and none of its own: type the domain's name under **VRF**;
without one the trace names those that were read.

Of a firewall pair known to be active and standby, only the one that forwards
is followed, unless a simulated failure takes it out. On a FortiGate an SD-WAN
rule steers only a packet whose best route leaves by a member of the SD-WAN: a
connected subnet, or a route into a tunnel that is no member, is followed
instead. Each member the rule may choose is shown as a possible path. A rule
for one application is passed over, and the hop says that it may apply; the
firewall's own packets take its routing table. Where a firewall sends a packet
back out of the interface it came in by, the hop names the setting that decides
whether a policy is asked, which is not collected. Across a
VXLAN fabric the packet comes out at the far switch in the VRF its VNI is
mapped to there, and a host starts at the switch it is plugged into; where the
collection does not say which VRF that is, the trace stops and says so. Two
hosts of one subnet reach each other without their gateway, whether it is up
or not, and no policy of its own is held against them; an address of the subnet
that the gateway routes elsewhere, a remote-access client's, is not one of them.

**An application on a page of its own.** Name the flow — an application, a
protocol and a port — and **Create application path page** draws that path as a
new page beside your topology. The page holds only the path: the devices it
crosses, the NAT and VIP steps as what they are, the VXLAN overlay and the
underlay that carries it, and a column for each equal-cost path. Each device
is drawn as what it is, and a path traced from a typed address begins at that
address. **Your
original topology page is never changed** — not moved, not highlighted, not
added to. Generate a second application and you get a second page. Rename,
edit, export or delete either without touching the network diagram.
**Export report** writes the same thing as Markdown: the flow, the ordered
device list with interfaces and next hops, the routing decisions, and a section
saying what could not be resolved.

**Compare.** **Compare runs**, in the Monitor group of the panel, puts two validation sessions, or two crawls,
side by side — availability and response times that got worse; firmware, ports,
neighbours and routes that changed — and saves the comparison as Markdown or CSV.

**Tracert.** The **Tracert** tab runs a real traceroute now, from this machine
or by a device over SSH, and names each hop by the crawled device that answered.
When it ends it says whether the target answered and at which hop, or which hop
was the last to answer; a name is held against the address it was found under.
A device's trace can take minutes — it waits on every silent hop and many look
up a name for each — so the hops are shown as the device prints them, with the
seconds counted. At 180 s it stops; what arrived is kept and marked cut short.
While it runs the button is its **Stop**, and the trace is in the job strip
with its **Cancel**; either ends the command on the device and keeps the hops
it had printed, marked stopped. A later trace is compared with one cut short only
as far as that one went. Path-Trace's measured path is the same trace,
with the same Stop, and is kept when you look at another tab: trace the same
source and destination again and it is shown without asking the device again.
A trace from this machine is a job with a **Stop** and a **Cancel** too; its hops
are listed when it ends, and those found before it was stopped are kept.
**Create a page from it** to draw the path. **Traceroute** on a device's
right-click menu opens the tab with the address the device's main check
watches as the destination and runs the trace from this machine; the
destination typed for Path-Trace stays as it was. Asked for while a trace is
running, it waits for that trace to end. It is not offered while presenting.
A trace by a device logs in on the **SSH port** typed there, else on the one
the device keeps in its inspector, else on the one the last run reached it
on. A run that kept no port (one of an earlier version, imported captures) is
taken to have used the port in this project's
Discover form; 22 where that says nothing else. Path-Trace logs in on the
same port when it measures from a device or asks it which equal-cost path a
flow takes, and so does a Path check made from a device. Where the vault is
locked, **Unlock the vault** beside the login opens it there.

## Find your way around a big diagram

**Search everything.** **Ctrl+K** (⌘K on a Mac) opens one search over every
page: device names, models, addresses, MACs, hostnames, serials, ports, VLANs, subnets,
probes, notes and shapes. Letters in order are enough — `csw1` finds `CORE-SW1`, and an
address or MAC matches with its dots and colons left out. What holds the
text you typed comes before what only has its letters, and in each of the two
what is on the diagram comes before a shape to add. Devices whose names hold
the text come before the checks and ports called by those names. The foot of
the list says how many there are, and how many of them are shown.
The first result is chosen until you press an arrow key or move the pointer
over another. Enter goes to the result: its page, selected, in view. Picking
a shape adds one. Type `>` first for commands instead.

**One way of typing a filter.** The search, the dock's lists and the
address register understand the same words: plain words match anything,
`field:value` narrows to one field, a leading `-` leaves things out, and
quotes keep a value with a space whole. In the search, `kind:address`,
`type:router` and `tag:lab`; in the dock, `status:down`, `type:`, `tag:`,
`site:`, `kind:link`, `name:` and `target:`; in the register, `tag:`,
`vlan:`, `kind:`, `source:`, `site:` and the rest. So `sw -tag:lab` is the
switches not tagged lab, wherever it is typed, and the dock lights the same
devices on the canvas.

**The address register** (**Addresses** on the rail) is a workbench: the
subnets down the left as a tree — containers and what they hold, each with
how full it is — and on the right the addresses of the subnet you choose,
or of every subnet when you choose **All subnets**. **Allocate**, **Split &
merge** and **Hierarchy** sit above the table and start from the subnet
chosen; **Addresses** again comes back to the table. **Utilisation** and
**History** are the other two views, and the sites, tenants and custom
fields are behind the cog at the top right. The ⋯ button at the end of a
subnet's row has what can be done with it: **Edit**, **Add address**, **Add
range** and **Remove**. A discovery adds the subnets its devices are
connected to; a device's own address or loopback (a `/32`) is an address
and no subnet. The virtual address of a gateway pair, an anycast gateway, a
firewall's virtual IP and an address it translates to are listed as what
they are and count as in use, as far as the run read them, so none is
offered as free. A pool of them is one row, from its first address to its
last. One an earlier run read stays until a run reads its table again and it
is not there: the classic crawler, which reads no address translation, takes
none away.

**From a row to its device.** Where a table names a device that is drawn,
the name is a link: a device in the Inventory table, the switch in a
Connected devices row (with the link on that port selected), the device an
address in the register is on, and where the Neighbours list says a
neighbour is drawn. It closes the screen or the list, brings the device's
page in front, selects the device and moves the view to it. A device that
is not drawn stays plain text.

**The register and the runs a project keeps.** A ping sweep is kept with
its project when it ends, beside the crawls and collection runs, and a
project keeps its ten newest sweeps. **Hierarchy** offers three things
from them, and none changes the register until you say so:

- **From a kept run** plans what a crawl, a collection run or a sweep saw
  into the register, the newest by default and any kept one by choice.
  An address the register already holds is counted and left as it is,
  and what is added says it was observed, not allocated. One Undo takes
  it all back.
- **Check against kept runs** reads every kept run and lists held
  addresses answering with a MAC other than the one they are held for,
  addresses that answered with two MACs in one run, and held addresses
  that none of the last few runs that could have heard them did. A run
  could have heard an address when it ran to its end and swept its subnet,
  or heard something else in that subnet. This is a report: an address
  that went quiet is never released. Nothing of it is stored; it is
  worked out from the kept runs each time.
- **Compare sweeps** sets a kept sweep against the one before it of the
  same subnets, and lists what is new, what is gone and what answers with
  another MAC, with **Export CSV**.

In the address table, `seen:<30d` keeps what a kept run heard in the last
thirty days, `seen:>30d` what it has not (hours `h` and weeks `w` work
too), and `seen:never` what no kept run heard. Two DHCP pools that
overlap, and an address held by hand inside a pool, are listed at the top
of **Hierarchy**.

**Filter.** **Filter** on the canvas toolbar dims everything that does not match —
device type, vendor, role, tag, health, how it was discovered, VLAN, subnet or
text — so the rest stands out without anything being hidden or moved.

**Focus.** Right-click a device, or a selection, and **Focus on this** to dim all
but it and the devices one or two links away. **Escape** or the chip at the top leaves focus.

**On the device itself.** The inspector lists a device's **Neighbours** — port
here, device, port there, link state — each one a click away. **Attachments**
keeps paths to files that stay where they are (photos, manuals, configs) and
opens them. Select a link and it shows the **port at each end** as a crawl read
it: status, speed and duplex, VLAN or trunk, and error counters — so a link that
is up but dropping frames shows for what it is.

**Change many at once.** Select several devices, or several links, and the
inspector edits what they share — role, site, rack, vendor, tags — in one undo
step.

**Act on many at once.** With several devices selected, the inspector's
row of actions and the right-click menu of any of them work on all of
them: **Back up these 2**, **Diagnose these 2** (one diagnosis of them
together), **Check advisories for these 2**, **Ask AI about these 2** (the
question names each device) and **SSH to these 2**. SSH opens a session in
the panel on each device that has an address and a saved login, a tab each
and eight at most with one click; the status line says how many were left
out and why. The menu keeps the entries for the one device under the
pointer beside them.

## Mark it up

**Sticky notes.** Drag **Sticky note** from the palette. Notes read Markdown:
headings, bullets, numbered lists, `- [ ]` checkboxes, quotes, rules, **bold**,
*italic*, ~~struck~~, `code` and links, and export the way they look.

**Ink.** **Pen** above the canvas draws freehand in five colours and four widths;
**Eraser** removes a stroke. Ink moves with the diagram, belongs to its page and
can be hidden — hidden ink is left out of exports. Escape puts the pen down.

**Comments.** Devices and links take comment threads: a name, a question or a
note, replies, and **Resolve** when it is dealt with (**Show resolved** brings
them back). A device with open
comments carries a badge.

## Work from the keyboard

**Alt+arrow** moves the selection to the nearest device in that direction.
**F6** moves between the palette, canvas, inspector and bottom panel; the bottom
panel's tabs move with the arrow keys. Every control has a name a screen reader
reads out. **?** lists every shortcut.

**The rail** on the left is one stop for Tab: the arrow keys, Home and End
move along it and Enter opens the item. From anywhere, **Ctrl+1** to
**Ctrl+9** go straight to its first nine items — Diagram, Discover, Monitor,
Paths, Backups, Terminal, Addresses, Racks, Inventory — and holding Ctrl shows
each item's digit.

**Tables.** A row that does something when clicked takes the keyboard too:
Tab reaches it, Enter picks it, and Up, Down, Home and End move between the
rows of that table.

**A device's recent status** can be read without a mouse: Tab to the strip
and Left and Right move a cursor along it (Shift for bigger steps), with the
time and status at the cursor printed underneath. With no cursor it reads
the time and status now.

**Interface size.** The interface follows the window by itself: with
**Settings ▸ Display ▸ Interface size** on **Auto**, the default, it is a
little smaller in a laptop-sized window and a little larger on a big
monitor. **Ctrl+Shift+=** and **Ctrl+Shift+−** (⌘⇧ on a Mac) make the whole
interface bigger or smaller from anywhere, in steps of 10 % from 50 % to
200 %, and **Ctrl+Shift+0** goes back to Auto; the size chosen is
remembered on this machine, and the same setting offers 85 % to 140 % as
buttons. **Ctrl+=** and **Ctrl+−** without Shift still zoom only the
diagram. Where the interface is drawn so large that the top bar has no room
for all of it, **Search**, **Diagnose**, **Import…**, **Export**, and then
**Undo**, **Redo** and **Help**, are in **More** at the bar's end.

**The Ask AI button.** The button sits in the window's bottom right corner,
at the end of the status line, which keeps that room clear for it: it lies
over no other control, whichever side the dock is on. Drag it to put it
somewhere else, where it stays; dropped back on the corner it is the
corner's again. Clear **Show the floating Ask AI button** under
**Settings ▸ Display** to take the button off the project window. The chat
still opens from *Ask AI* on a device, a link or a finding.

**High contrast.** Tick **High contrast** under **Settings ▸ Display**, or
type *high contrast* into the command palette (**Ctrl+K**, then `>`), for
black and white with strong status colours and a bold yellow focus ring. It
is a bigger, heavier interface as well: never smaller than 115 %, controls
with two-pixel edges, links underlined, the open tab marked by a heavy
underline and the row under the pointer outlined. It starts on by itself
when the system asks for more contrast.

## Back up a Cisco over SNMP

SNMP cannot read a configuration — no object returns one — but Cisco IOS,
IOS-XE and NX-OS carry a table a manager can write a *request* into: send
your running or startup configuration to this server, as this file. That is
what the **Ask Cisco devices to send their configuration over SNMP** tick on
the Backups tab does. Off every run until you tick it, because it is a
write to the device, small as it is.

**What you need.** An SFTP server the devices can reach, named under
**Settings** with its port and the folder to drop into, and the
login the devices are given for it — typed there, saved in the vault as its
own kind, and never offered to a device as an SSH login. Then a saved SNMP
credential the device accepts a write from: a read-write community, or a v3
user with write access. The tick shows a picker for it.

**What happens.** For each device, one SNMP write creates a row in the copy
table — protocol SFTP, the configuration asked for, your server, the file
name, the login — then Corelens polls the device once a second until it
reports the copy done, destroys the row, logs in to your server, reads the
file, and files it in the backup folder under the device's own name exactly
as an SSH capture is. History and **Before and after** work unchanged. The
file stays on your server; Corelens reads a copy. Both uses are listed under
**Where they were used**.

**What it costs.** The device logs in to the server itself, so it is given
the SFTP login inside the SNMP write: encrypted under v3 with privacy, in
clear under v2c, like the community beside it. A read-only credential is
refused by the device and the run says so. A device without the table —
most makers other than Cisco — is read over SSH as usual, and the run says
why. Show commands always go over SSH. Nothing listens on this machine.

Built from the MIB's definition; the first Cisco to answer one of these for
real is what verifies it, so a diagnostic of that run is worth keeping.

## A backup is the whole answer, or it is a failure

A configuration is read off the device's command line, which ends an answer
only by drawing its prompt again. Three things keep a short capture from
being filed as a whole one:

- **A line that only looks like a prompt does not end the read.** The
  device's own prompt, left at the end, is believed at once. Any other line
  of that shape — the close of a comment in a page of markup, a word and a
  `#` — is believed only after the device has said nothing for a second, and
  forgotten when more follows. A command that really changes the prompt to
  another name takes that second longer.
- **A session the device closes part-way is a failed backup.** The device is
  listed under what failed, with *closed the session while answering*, and no
  file is written.
- **A configuration without its closing line is marked.** Cisco IOS and
  IOS-XE end a configuration with `end`, an ASA or an FTD with `: end`.
  One filed without it is kept and reads **may be incomplete** in the
  results; run the backup again, and compare with the device if it stays.
  Platforms with no such line (NX-OS, FortiOS, Junos) cannot be judged this
  way, and are not marked either way.

The same holds over telnet.

**Where the results are.** Under the line that says how the run is going,
above the lists of the tab: one line counts what was saved and what failed,
the devices that failed come first with the button that backs them up
again, and a file marked **may be incomplete** stays in sight. The files
saved whole are listed after them while they are few; in a larger run they
are folded under their count, and a press on the count lists them.

**The form between two looks.** The devices you ticked and what you chose
(the saved login, the port, how to connect, what to take) stay as you left
them while you look at another tab, until the project is closed. What to take
(**Running config**, **Startup config**, **Show commands**) is kept with the
project, as the command list is, and is ticked as you left it when the project
is opened again. A login kept for the project (typed, then **Save**) is
offered first when the project is opened again, as the tick box that names
it, **off until you tick it**: a backup logs in to every device ticked, so it
does not start doing that with a login you did not choose for it. A
username and a password you typed are not kept and are typed again, and the
tick that asks Cisco devices to send their configuration over SNMP, a write to
the device, is off again. Where **Back up**
cannot be pressed, the line under it says what is still missing: devices
ticked, a login, something to take, or the login and the SFTP server a
backup over SNMP needs.

**A login the devices refuse.** Where a device refuses the login on the form,
the project's other saved logins are tried in turn, and the result says so:
how many devices refused it, which login was used instead and on which
devices. A run that saved everything does not by itself show that the login
you typed works. **Compare with the device now** says the same of its one
device.

## Backups and show commands over telnet

**Reach devices over**, beside the port on the backup form, is *SSH only*
unless you change it. *SSH, then telnet if nothing answers* tries telnet on
port 23 for a device with nothing listening for SSH, and says so in the run's
notes; *Telnet only* uses telnet for every device. The port beside it changes
to telnet's own, 23, unless you had typed another, and the line under the
form says which port telnet is tried on. The **Port** is for the devices that
keep none of their own: a device with an SSH or Telnet port in its inspector
is backed up on that, and the list shows it beside the address. Never after a rejected password: the account exists and the login
is wrong, and sending it again in clear text would be worse than failing. The
configurations, the show commands and the device's tables are taken and judged
the same way as over SSH. **Over telnet the username, the passwords and the
whole configuration cross the network unencrypted**, and the form says so
while it is chosen.

## The device's tables, with every backup

A backup also files each device's own **interface, ARP, MAC address and
routing tables**, unless you untick **Interface, ARP, MAC and routing
tables** on the **Backups** tab. Each is asked the way the device's platform
spells it — `show ip interface brief` and `show ip arp` on Cisco IOS, the
equivalents elsewhere — and filed in the device's show-commands capture for
that run, so two runs can be compared with **Before and after**. Only
commands that read are sent. A table a device has no command for, or
refuses, is left out rather than filed as an error. The tick is remembered.

**Every VRF, where the platform keeps them apart.** A Nexus answers
`show ip interface brief` and `show ip route` for the default VRF alone, and
a leaf keeps its SVIs, its management port and every tenant's routes in
others. Its tables are asked for with `vrf all` — interfaces, ARP, IPv4 and
IPv6 routes — and with the plain command where a release refuses that. Cisco
IOS lists every interface whatever its VRF; its VRF routes are asked for as
one more table, `show ip route vrf *`.

A device drawn on more than one page is one device to a backup: it is listed
once, logged in to once and filed once.

## Capture show commands

The **Backups** tab takes more than configurations. Tick **Show commands** and
write the commands you want, one per line — they run on every selected device,
and each device gets one file in its backup folder with every command's output
under its own heading and a note of when it was taken.

A device can have **its own** commands as well: set them under *Show commands*
in its inspector, and they run after the global list for that device only.
They only run when Show commands is ticked, so an ordinary backup never runs a
list typed earlier.

**Command sets** save typing the same list into every device of a kind. Under
*Command sets by role or tag*, choose **Add command set**, give it commands, and
say which **Roles** and **Tags** it applies to, separated by commas. Every
device whose *Role* field or tags match gets the set; case and extra spaces
don't matter. A device's commands run in this order: the global list, then
each matching set in the order the sets are listed, then its own, with any
command that repeats run once. The *Commands* column in the Backups table
shows each device's total and the sets it picked up. A set that names no role
and no tag applies to nothing. Sets are kept on your machine, and none come
built in.

**Paging.** Every session sends `terminal length 0` when it logs in and answers
any `--More--` prompt, which covers most Cisco, Dell and Arista kit. For the
rest, pick the platform under *Paging* and its own session-only command goes
first: ASA/FTD, Palo Alto, Aruba/HP, Juniper, Huawei/H3C. FortiOS has no
session-only pager command — its only one is a saved configuration change —
so Corelens answers its `--More--` prompts instead of changing the device.

**An FTD** (Firepower Threat Defense, managed by an FMC or by its own
device manager) is backed up from its own command line, the `>` prompt an
SSH login lands at: `show running-config`, the same thing you would copy by
hand. No `enable` is sent — the FTD's command line has none and needs none —
and it has no startup configuration of its own, so a startup backup of it is
skipped and says why. The rules and objects an FMC pushes are in the FMC;
the collector can read those from the FMC itself, with its address in
**FMC for FTDs** under Discover's Advanced step.

**A FortiGate or FortiSwitch** is backed up with `show full-configuration` —
every setting, defaults included; `show` alone gives only what differs from
them. No `enable` is sent: FortiOS has none, and a read-only profile at the `$`
prompt reads what it may. FortiOS keeps one configuration, so a startup backup
is noted and skipped. Each command may take up to 300 s, because a FortiGate's
whole configuration took half a minute in the lab.

**Only commands that read are ever sent.** A command must be a `show`,
`display` or `get` (or a paging command). Anything else — `reload`,
`configure terminal`, `copy`, `write`, `clear` — and any show piped into
`redirect`, `tee`, `append` or `save`, or sent to a file with `>`, refuses the
whole run before a single connection opens, and the message names the command.

A command a device does not recognise is kept in the file and marked, because
"this platform has no such command" is itself worth knowing. Commands that need
privilege still run on a device that refused enable; the file says it ran in
user mode. FortiOS is never asked to enable.

The list, the paging choice and the tick are remembered with the project.
Corelens ships with no commands filled in — the list is yours.

When a run ends, its result is said once, over the files: how many were saved
and how many failed, and how many show commands a device did not accept, each
named with how many devices did not accept it. Each file saved is a line of
its own, naming the device, the capture's date, kind and file name, and its
size.

## Name capture files

Every capture is saved in its device's folder under the date and time of the
run, what it is, the device's name, its address, its site where it has one,
and the date: `20260828-101530-running-config-LAB-SW-A-192.0.2.10-2026-08-28.txt`
unless you say otherwise. The default pattern is
`{stamp}-{kind}-{device}-{address}-{site}-{date}`; a token with nothing in it
is left out with its dash. To name captures
the way a change record wants them, type a pattern under **File names** in the
Backups tab, for example `{site}_{device}_{date}_{stamp}_{kind}`. The preview
beside it shows the name the first selected device will get.

| Token | Becomes |
|---|---|
| `{stamp}` | date and time of the run, `20260828-101530` — **required** |
| `{kind}` | `running-config`, `startup-config` or `show-commands` — **required** |
| `{device}` | the device's name (its address when it has none) |
| `{address}` | the device's address |
| `{site}` | the device's *Site*, or the project's when the device has none |
| `{date}` | the date alone, `2026-08-28` |

`{stamp}` and `{kind}` are required because without them one capture would
overwrite another. A pattern missing either, or with a mistyped token such as
`{sit}`, is flagged as you type, and **Back up** stays off until it is fixed.

A pattern only names the file. It never changes which folder the file goes
in: anything that is not a letter, digit, dot, dash or underscore becomes a
dash, so neither the pattern nor a device's name can reach outside the device's
folder. A very long device name or site is shortened to fit; the stamp and kind
are never cut. Captures are listed newest first whatever the pattern, and
**Compare with the previous** and the *unchanged* note keep working. Leave the
field blank to go back to the default.

## Collect in groups

A change window is usually collected in an order: the edge first, then what
sits behind it, then the rest, checking between steps. Under **Collect in
groups** in the Backups tab, choose **Add group** for each step. Give it a
name and the **Roles** and **Tags** that belong to it, separated by commas,
and use **↑** and **↓** to put the groups in order.

- A device joins the **first** group whose roles or tags match it, so it is
  never collected twice. The *Group* column in the device table shows where
  each one landed.
- Anything that matches no group is collected last, in **Everything else**.
  Groups with no selected devices are skipped.

Select devices and choose **Back up** as usual. Only the first group starts,
and a list shows each group as *Waiting*, *Running*, *Done* (with saved and
failed counts) or *Not run*. What happens when a group finishes depends on two
options, both on by default:

- **Pause between groups** waits after every group. Look at the results, then
  choose **Continue with …** or **Stop here**.
- **Stop when a group has a failure** waits only when something failed.
  Untick *Pause between groups* and a clean collection runs straight through,
  but still stops where a device could not be backed up, with the failure
  already listed below.

**Stop** cancels the group that is running; the groups after it are not run.
The form stays locked while a collection is paused, because what the next
group does was fixed when you pressed Back up.

Every group in one collection shares the same run time, so **Before and
after** and **Checks** treat the whole collection as one run. With no groups,
Back up works exactly as it always has. Groups are saved on your machine, and
none come built in.

## Before and after a change

Every device in one backup shares the same date and time, so a backup is a
**run**. Take one run before a maintenance window and one after it, with the
same devices and show commands. Then use **Before and after** at the foot of
the Backups tab:

1. Pick the **Before** and **After** runs. They start on the newest and the
   last run before it that took the same of all its devices, or of the most
   of them, and each shows its date and how many devices it holds. When a new run is taken,
   they move to it and the one it can be compared with.
2. Choose **Compare runs**. Choosing another run afterwards puts the result
   away, and a line says which two it was of.

A line over the result counts the devices: how many were compared, and of
those how many changed, how many are unchanged, how many have a capture in one
run only and are otherwise the same, and how many are in the before run only
or the after run only. Each device is counted once, and the saved document
gives the same counts.

The result lists every device and every capture that is in either run:

- **Show commands are compared one command at a time**, so you see that
  `show ip route` gained a line and `show cdp neighbors` did not change,
  rather than one file that always differs because of its header. Every
  changed command shows its removed (`-`) and added (`+`) lines.
- **Configurations** are compared whole.
- A command, or a whole device, that is **in only one run** is listed as such,
  not left out. A switch backed up before a change and not after is exactly
  what a window review needs to notice.
- **Only what changed** is ticked by default. Untick it to see everything that
  stayed the same too.

Some things differ in every run: `show clock`, uptimes, counters. They show up
as changes because they are changes. A very long output, such as a full
routing table against another, is still compared line by line, in order. Where
part of it has too little in common with the other to be lined up, that part
is shown as taken out and put in whole, and says so. At most 400 changed lines are shown per command; the
counts are always complete.

Comparing two runs only reads files in the backup folder. It never connects
to a device. A capture kept from **Compare with the device now** is one more
capture of its device and is not a run: it is not listed under Before and
After and is never the run before another.

**Compare with the run before** does it in one press: the run chosen as
**After** against the last run before it that holds the same devices, or the
most of them, whatever **Before** was set to. A backup of other devices, or of
one of them alone, taken in between is passed over. Where no earlier run holds
them all, or none holds any, the tab says so. Two
runs chosen by hand with no device in common are said to have compared
nothing.

## Compare a backup with the device now

Under *Backups taken* in the Backups tab, choose a device to list its
captures, newest first, across the width of the tab. **Open** on a capture
reads it in the app, numbered, as the search's **Open** reads the newest
configuration. Each capture offers up to three comparisons, each in one
press, and a comparison of two captures is headed by the device and both
captures:

- **Compare with the previous** sets it against the capture before it of the
  same kind.
- **Compare with the newest** sets it against the newest capture of its kind,
  for everything that changed since it was taken.
- **Compare with the device now** logs in to the device, asks it what the
  capture was taken with, and shows what differs.

The first two only read files in the backup folder. **Compare with the device
now** connects the way a backup does: with the login on the form above (a
saved login, or a username and password typed there), the device's own port or
the form's where it keeps none, the same choice of SSH or Telnet, and the device's host key checked as always. It asks
only what the capture records: the command a backup reads that kind of
configuration with, or the capture's own list of show commands, and only when
every one of them is a command that reads. The device it asks is the one in
the list above that has the capture's address, or failing that its name. The
address is never taken from the file.

While it runs it is in the job strip, where **Cancel** stops it and closes
the session. One runs at a time. The difference is drawn as two captures'
is: a line marked `-` is in the capture and not on the device now, a line
marked `+` is on the device now and not in the capture. Show output carries
the moment it was taken, clocks and counters, so two readings of it differ by
those lines whatever else has changed.

Where the form says *SSH, then telnet if nothing answers* and the device did
not answer on SSH, or the form says *Telnet only*, the comparison goes over
Telnet and says so: the result names Telnet and that the login and the
answer crossed the network in clear text, a comparison that failed after
Telnet was tried says it was, and the ledger's record of how it ended says
which of the two the device was reached over.

What the device answered is held in memory only. It is not written to the
backup folder, the project, the log or the ledger, and it is not sent to an
AI provider. **Keep this as a backup** writes it as one more capture of that
device, named and filed as a backup names it. **Close**, another comparison
or closing the project lets it go. The ledger records that the device was
asked, which capture and commands, how it ended and whether the answer was
kept, never the answer.

A capture that cannot be asked again says why in place of the button: a
session log, a file whose name says no kind of capture, a show-commands file
that names no command or more than 200 of them, or a capture whose device is
no longer in the list.
The button is off, and says why, while there is no login on the form, while
another comparison is running, and while the app is view only. A policy that
turns Telnet off refuses it as it refuses a backup.

## Check a run for pass or fail

Rather than reading every file after a window, write down what should be
true and let Corelens answer it for every device at once. Under **Checks** in
the Backups tab, choose **Add check** and fill in:

- **Command**: the show command whose output to look at, exactly as it was
  in your show-command list. Case and extra spaces don't matter.
- **Output**: what to expect.
  - *contains* and *does not contain* look for the text exactly as you typed
    it; `0.0.0.0/0` means those characters.
  - *matches* and *does not match* take a regular expression, where `^` and
    `$` are the start and end of a line.
- **Text or pattern**, and **Ignore case** if capitals shouldn't matter.

Pick a **Run** (only runs with show commands are listed; the newest is
first, and a new run is chosen when it is taken) and choose **Run checks**.
The results are of the run they were run against: choose another run and they
are put away until the checks are run for it. Every device with show commands in that run gets one row per check:

| Result | Meaning |
|---|---|
| **Pass** | the output is as expected |
| **Fail** | it is not |
| **Not accepted** | the device refused the command, so there is no output to judge |
| **Not captured** | that command is not in this device's capture; add it to the list and back up again |

Each row says why and quotes the line that decided it, with its line number.
For a *contains* pass that's the line found; for a *does not contain* fail
it's the line that shouldn't be there. Failures are listed first, and **Only
what did not pass** hides the rest.

A check with no command or no text is kept but not run, and the panel says
how many are waiting. A regular expression that isn't valid is refused before
anything is read, naming the check. Checks are saved on your machine, and none
come built in. Running them only reads files already taken.

## Export evidence

Tick **Print-friendly** in the Export menu for a diagram in greys on white — no
header band, pale fills left unprinted, every mark dark enough to read on paper.
Statuses stay distinguishable without colour: each badge, link label and legend
entry carries its glyph (✓ ! ✕ ? ⚙), and a down link is dashed. It applies to SVG,
PNG, PDF and SVG sheets; an imported stencil's own artwork is left as it is.

Where an export or a saved file ends with its path in the status line or
beside its button, **Show in folder** next to the path opens the folder the
file is in. The Backups tab has **Open the backup folder** for the same.

The **Export** menu gives you:

- **Pages** — on a project with more than one page, choose **This page** or
  **All pages** for every drawing below
- **Diagram as PNG / SVG** — includes a title block with project, customer,
  site, ticket, engineer, timestamp, and a status legend; a file per page.
  With all pages chosen the files go into one folder: the export folder
  where one is set, otherwise a folder you are asked for once; the status
  line then says how many files were written and where. A page too large for a PNG at its usual sharpness is drawn at a lower
  scale, and the status line says at which. A page too large to draw as a
  PNG at all is not written: use PDF or SVG for it
- **Diagram as PDF** — vector; all pages go into one PDF, a page each
- **Diagram for Visio** and **Diagram for draw.io** — shapes and connectors a
  colleague can move, every page, with routed links keeping their bends
- **Interactive HTML page** — one file that opens in any browser, offline: page
  tabs, drag and zoom, search, and a device's details on a click. It loads
  nothing from anywhere
- **Print / save as PDF** — opens the print dialog with the canvas only
- **Events as CSV** — every state transition with timestamp, object, target,
  probe type, RTT and the failure text
- **Availability report (HTML)** — what every check did over the whole
  recorded history, written to hand to a customer. Open it in a browser and
  print it to PDF from there. It holds:
  - tiles: checks reported, up and down at the end, how many had an
    outage, and wide events;
  - **wide events**: three or more checks that went down within 90 seconds
    of one another, with when they were all back. That pattern usually
    means a shared network path, not the services;
  - the checks that were down for the whole period;
  - availability by check, grouped by the first part of a check's name
    (`PROD · Portal · app:443` is in PROD) with devices last;
  - each check's timeline, newest first, with how long each state lasted,
    in your time zone and time format;
  - checks whose target never resolved, set apart and not counted.
- **Devices and links**, **Cable schedule**, **Ports**, **VLANs** and **Probe
  results as CSV** — the pages chosen under **Pages** at the top of the
  menu: this page, or all of them
- **Device details for as-builts (CSV)** — one row per device for an as-built
  document: name, hostname, type, role, vendor, model, serial number, asset
  tag, software, management IP and every other address, MAC, site, rack and
  rack unit, stack members, ports in use, VLANs, what it is cabled to with
  both ports, and its notes. Drawn shapes are left out
- **As-built workbook (Excel)** — the same device table and the links,
  ports, VLANs and addresses beside it, as the tabs of one `.xlsx`. The
  header row is bold and stays in view; text that begins with `=` is kept as
  text
- **Validation report (Markdown)** — project metadata, object counts, status
  summary, the drawings (as images inside the file), the full transition table
  and the cable schedule
- **Project as a folder** — `project.corelens` and a readable `project.yaml` in
  a folder of their own, ready for Git. Unchanged projects write identical
  files; saved credentials are never included
- **Project package (.corelens)** — the project, importable elsewhere. With
  **This page** chosen it is a one-page project of that page and its
  checks. **With saved credentials** adds the logins this project refers
  to — and no other project's — still sealed with your vault passphrase

## A report as a PDF

**Export → Report as PDF…** makes a document from one of four templates:

- **Pre-change baseline** — everything as it stands before a change
- **Post-change verification** — results now, and what changed since the
  previous validation session and crawl
- **Monthly health** — availability, response times, what is down, what changed
- **New-site handover** — drawings, inventory, ports, cables and checks

Each chooses its sections — summary, diagrams, device and port inventory, cable
schedule, check configuration, results, changes and an appendix — and you can
switch any of them on or off. Diagrams follow **Pages** in the Export menu.
Changes need two validation sessions or two crawls to compare.

## Bring in what you already have

These are **Import…** in the top bar, which offers the two side by side.

**A spreadsheet.** **Import… ▸ From a file** reads a CSV or an Excel workbook (`.xlsx`).
Choose the sheet, check the header row, say whether each row is a device or a
link, and match each field to a column — the guesses come from the column names
and every one can be changed. Nothing is added until **Add**. An old `.xls` has
to be saved as `.xlsx` first.

An inventory kept the way inventories usually are reads as it stands:

- **A heading row per site** — a row with one cell in it, over rows with
  several — names the site of the devices under it, unless a row gives a site
  of its own. With more than one site, each site's devices are put down
  together inside a frame titled with its name.
- **Connects to** — a column naming the device each row hangs off
  (`Management device`, `Uplink`, `Connected to`…) becomes a link to that
  device, whether it is in the same sheet or already on the page. A cell may
  list several (`SW-1 / SW-2`, `SW-1 and SW-2`) and name the ports
  (`Gi1/0/49 to SW-1 Gi1/0/1`); what it names that is nowhere is counted and
  named after the import. The application's own as-built device list is read
  back the same way, every cable in it once, with its ports, and its **Page**
  column tells two devices of one name on two pages apart.
- **Rack position** — the lowest rack unit as it is, or the **top rack unit**
  with a **height**: a 2U device whose top is at 20 is placed in 19–20. With
  no height in the sheet, the height the device is drawn with is used. `12`,
  `U12` and `12U` all read as 12.

**NetBox.** The same tab reads a NetBox export saved as JSON or YAML — the API's
output for devices, cables and IP addresses, in one file or several. Devices
arrive with role, site, rack and position; cables become links. No token is
needed: nothing is contacted.

**A drawing.** **Import… ▸ From a drawing** reads Visio (`.vsdx`) and draw.io (`.drawio`)
files, every page, with addresses, ports, line colours, routed bends and label
formatting. Lines that join nothing — a bus drawn as a line — are listed, not
guessed at. A drawing Corelens wrote comes back with each device's kind and
each link's ports as they were. Sections, notes and texts are not brought in,
and the preview says how many were left out.

**Another project.** **Import… ▸ From a project** reads a `.corelens` file
someone exported and lists its pages, with how many devices and links each
holds. Untick any you don't want, then:

- **Add … to this project** puts the pages after this project's own. A page
  whose name is taken gets a number (`Core 2`). Every device, link and check
  gets a new ID of its own, so nothing already here is touched, and the
  file's checks come with its devices. Stacks come when all their members
  do, and racks this project has no rack of that name for are added. One
  **Undo** takes the whole import back. Saved credentials don't come this
  way.
- **Open as a separate project** saves and closes this project, then opens
  the file as a project of its own, the same as **Import projects** on the
  start screen. If the file carries saved credentials, it asks for their
  passphrase there.

**A saved walk.** **Discover devices → Open SNMP walks…** reads `snmpwalk`
output saved on another machine, one file per device, as if a crawl had reached
it over SNMP: identity, serials, addresses, LLDP and CDP neighbours and what is
plugged in. Walk with `-On` for the most complete result.

**An Nmap scan.** **Ping sweep → Open Nmap XML…** reads a scan saved with
`nmap -oX` into the sweep's rows.

## Move a project to another machine

Export the `.corelens` package, copy it over, and use **Import projects** on the
start screen, or **Import… ▸ From a project** inside a project to add its pages
to that one. Diagram, metadata, probes and health rules come across. Event
history does not — it stays with the machine that recorded it.

**Several projects at once.** On the start screen, **Export projects** writes
the projects you tick (every one to begin with) into one folder you choose, in
one of three forms:

- **Project packages (.corelens), without saved credentials**, one file each.
- **Project packages with saved credentials**: each file carries the saved
  credentials that project refers to, still encrypted; whoever opens one needs
  your vault passphrase. The vault must be unlocked.
- **Folders for version control**: a folder each with `project.corelens` and a
  readable `project.yaml`, for Git. Never with saved credentials.

A name already in the folder is never written over: the new one gets `-2`.
**Import projects** takes one file or several. One file is imported as before
and opens. Several are listed first, with any that is not a Corelens project
said so; the passphrase is asked once for those carrying saved credentials,
the workspace once for all of them, and they are brought in without opening.
A passphrase that does not open a file's credentials is said before anything
is brought in: type another, or press **Import without them**, and the list
afterwards says whose were left in the file. Where this computer's own vault is
locked, it is unlocked there first.

**Its workspace goes with it by name.** A package, a folder export and the
shared folder's copy say which workspace the project was in, whether local
only held there and whether assistants could use it — and nothing else of
the workspace: no setting, folder, key or login. Where it is brought in, a
project joins no workspace until you have chosen one. The workspace of the
same name is proposed (a new one of that name, if there is none); you can
pick any other. Joining never makes a project less private than it was: if
it was local only, the workspace it joins becomes local only, and if
assistants were kept out, they are kept out of that workspace too. Both are
said before you confirm, because they hold for every project in that
workspace. A package from before workspaces says nothing, and goes where
you put it. Adding a file's pages to an open project makes the same change
to the open project's workspace, and says so first.

## Share projects through a company folder

A team keeps its projects in one folder every engineer's machine can see —
a SharePoint library synced through OneDrive, a mapped drive, a Git
checkout — and each machine opens the same projects from it.

- **Choose the folder once**, under **Settings → Shared projects** on the
  start screen, or from its **Shared with the team** section. It is this computer's setting; nothing is written there until a
  project is kept in it.
- **Keep a project there**: open it and press **Keep in the shared folder**
  under **Settings → Folders**, or tick it when you create one. The project
  is written as `project.corelens` with a readable `project.yaml` beside it,
  in a folder named after it, after every save, with the name of who saved
  it and their computer's, as their system has them. **Stop keeping** leaves the
  files where they are.
- **Open one from another machine**: the start screen lists every project
  in the folder. **Open from the shared folder** first asks which
  workspace it joins, proposing the one of the name its copy carries, then
  brings it onto this machine under its own id and opens it; from then on
  it is kept there from this machine too.
- **What was saved there last is what everyone opens.** Opening a kept
  project reads the shared copy first; if a colleague has saved since this
  machine last did, theirs opens and replaces this machine's copy, and the
  status line says who saved it and when. If the shared copy is missing, or
  the folder is away, this machine's copy opens and the line says so. A
  shared copy saved from a workspace that was local only, or kept assistants
  out, makes this project's workspace here do the same before it is read,
  whichever copy you keep, and the status line says so.
- **Everyone who has a project open is told of the others.** Opening one a
  colleague has open shows a banner naming them, and within half a minute
  their window names you. It tells you; it does not stop you. A lock left
  behind by a laptop that crashed is ignored after three minutes.
- **A save never replaces a copy you have not seen.** If a colleague has
  saved the project since you opened it, your next save, autosave included,
  is kept on this computer only and you are asked at once which copy to use:
  **Use the shared copy** or **Use this computer's copy**. Whichever you
  choose, the other is kept as a separate project on this computer. **Not
  now** leaves the shared copy as it is; a line under the top bar says that
  your changes are on this computer only until you press **Choose which copy
  to use**. A colleague whose copy was not chosen is asked too, when they
  next save or open the project.
- **The same question comes when you open a project** that was changed both
  here and in the folder. **Do not open** leaves both copies as they are, so
  you can ask the colleague first.
- **A shared folder that is away is not made again.** What you save meanwhile
  stays on this computer, the status line says so, and it is written to the
  folder when you next save or open the project with the folder back, or
  asked about if a colleague saved in the meantime.

Saved logins never go to the shared folder — they stay in each machine's
own vault, and the project refers to them by id. Event history and probe
samples stay on the machine that recorded them.

## Settings: the application's and each project's

Settings are kept in two places, by whose they are.

- **The application's** are on the start screen, behind the **Settings**
  button at the top right: **Display** (interface size, the wheel, reduce
  motion, high contrast, times), **Terminal**, **Updates**, **Shared
  projects**, **Saved credentials** (the vault's passphrase and lock, and
  whether this computer opens it by itself) and **AI** (the chat on or off,
  providers and models, letting an AI assistant use Corelens through MCP,
  each workspace's local-only and assistant switches, how long records are
  kept, and the log). A documents folder is chosen inside a project, for
  that project or its workspace. The providers are shown one at a time: choose one under
  **Provider**, and each name there says whether its key is kept. Under
  **Use with an AI assistant (MCP)**, once the switch is on, choose your
  assistant under **Your assistant** — Claude Code, Claude Desktop, GitHub
  Copilot in VS Code (one entry for a chat on its Local agent and one for
  a chat on the Copilot CLI agent, which read different files), the Copilot
  CLI, Copilot in Visual Studio or JetBrains, the ChatGPT desktop app or Codex, Cursor, Windsurf, Gemini CLI,
  or any other client that runs local MCP servers — and Corelens shows the
  one command or configuration entry it needs, with **Copy**. Every one
  starts this program with `--mcp`; what the assistant is then given
  reaches the company behind it, under its terms.
  They are this computer's, whichever project is open. **Back to projects**
  returns to the list. Where a message inside a project says something is
  set here (the chat is off, no Meraki API key is set), a button under it,
  such as **Open Settings → AI**, saves and closes the project and opens
  Settings at that section. Ask AI shows that button both while the chat
  is off and while it is on with no key kept for the provider chosen, says
  under it what pressing it does, and keeps the question written in its
  box and the device it is about: open the project again and both are back
  where they were. With no key kept, **Send** is off and says so, and the
  button opens Settings at **AI providers**, where a key is taken.
- **A project's** are under **Settings** on the rail once it is open:
  its **Logins**, **Folders**, **SFTP server**, **Meraki**, **Saved logins**,
  **SSH host keys**, and **AI in this project** (its documents folder, what
  assistants asked in it, its configuration changes, and clearing its chat).
  Another project never sees them.

**Times.** **Display** → **Times** chooses how every time in the window is
written: a DTG in Zulu or in this computer's own zone, or a 24-hour or
12-hour clock with the date. The lists of runs, the ledger, the change
dialogs and their countdowns, the save state in the top bar, a project's
card and the dates in a drawing's title block all follow it, and so do the
diagram's exported sheet and the validation report. A file that is a record
sent on, or that other tools read (the PDF and HTML reports, every CSV),
keeps one fixed form, UTC or ISO 8601, whatever is chosen here.

When a newer release is found while a project is open, the top bar's
**Update to …** saves and closes the project and opens the start screen's
Settings at **Updates**, where it is installed.

## Keep Corelens up to date

Corelens looks for a new version only when you ask it to, or at each start
while **Check automatically when Corelens starts** is ticked. When you want to
know, press **Settings** on the start screen, then **Check for updates** under
**Updates**. That
sends one request to the publisher's update address, `updates.ritajit.com`,
for the newest release's manifest — it carries this computer's address and
the updater's name, and nothing about you, your projects or your network —
and the line beside the button then says one of three things: you have the
latest version, a newer one is available, or that the update address could
not be reached.

A newer version shows its date and, under **What changed**, its release
notes. **Install and restart** downloads it, checks its signature against
the key built into Corelens, runs the installer and starts the new version.
The installer is a public file on the publisher's page on GitHub, and
Corelens holds no password or key for it.
Windows asks for an administrator's approval, as it did when you first
installed; a download whose signature does not match is refused and says so.
Save your work before you press it.

**Check automatically when Corelens starts** is off until you tick it. With
it on, that one request goes out each time the app starts; a newer release
is then announced by an **Update to …** button in the top bar, which opens
this page. If the check fails quietly — a machine with no route out, say —
nothing is announced, and this page says why if you look. Untick it and
Corelens goes back to contacting nobody.

To return to an earlier version, install that version's installer over
this one. Versions after 2.31.0 and before 2.34.1 kept a copy of your data
before they first opened it, and any data they set aside, in the folder
`before-update` of Corelens's data folder. This version neither makes nor reads such files,
and leaves that folder as it is: the files hold everything your data held at
that time, saved logins in their encrypted form included, so delete the
folder when you no longer need them.

## AI chat: turning it on, and what a question sends

**Ask AI**, at the bottom right of a project's window (or Ctrl+Shift+A),
opens a chat about the project that is open. It reads the project, your
documents and, with read-only commands, your devices, and answers from what
it found. A change to a device is only ever proposed, for you to approve.
The chat works in the installed app only.

It is off until you turn it on. Until then Corelens makes no request to any
AI provider: no model list, no test, no question.

1. On the start screen press **Settings**, then **AI**. These are the
   application's settings, the same for every project.
2. Under **AI providers**, set up the provider you want (the next section
   says how).
3. Under **AI chat in Corelens**, choose it as the **Provider** and tick
   **Turn on AI chat in Corelens**.

Corelens asks first. The question names where your questions will go and
lists what a question carries; the chat is turned on only when you press
**Agree and turn on**. It asks again when you choose another provider while
the chat is on (**Agree and switch**), and before the first question after
the provider's address changed (**Agree and send**). **Cancel** leaves
everything as it was.

What a question sends to the provider: what you typed, the conversation
kept for the open project, Corelens's own instructions and list of tools,
and what the tools read for it. The tools can read the project's name,
customer, site and ticket, device names, addresses, serial numbers and
notes, findings and diagnosis reports, configurations, command output, and
the text of your documents. The passwords, keys, SNMP communities and hashes
Corelens recognises are removed first, and so is every secret saved in the
vault wherever it appears. A secret Corelens cannot recognise, such as a
password typed into a note, can be sent. Nothing goes to Ritaj LLC.

**Using the chat.** Type a question and press Enter; Shift+Enter starts a
new line. The answer streams in, with each tool it uses shown as it runs.
**Stop** ends the answer, and withdraws anything it was waiting on you to
approve. Right-click a device and choose **Ask AI and diagnose**, then
**Ask AI about this device**; right-click a link and choose **Ask AI about
this link**. A finding's **Ask AI about this** does the same. The question
then starts with what it is about, and **Ask without this** drops that. The panel floats over the
diagram; **Dock to the right** gives it a column of its own beside the
diagram, and the top bar, the inspector and the dock make room for it.
**Float** lets it go again, and **Close to the button** folds it away. A
window too narrow for the column keeps the chat floating until it is
wider.

**The conversation belongs to the project.** It is still there when the
project is opened again, and it goes with your next question to whichever
provider is chosen then. Under **Retention and logging**, **Keep chat
conversations** keeps it 30, 90 (the default) or 365 days, and **Clear all
chats** removes every project's. A project's own **Settings** → **AI in
this project** has **Clear this project’s chat**.

**Changes wait for you.** When the chat wants to change a device it
proposes the change, and the approval dialog opens over the window, with
**Open approval** in the chat if you closed it. The dialog shows the
commands, then **Exactly what is typed on the device, in order**: every
line the push will send, marked read, mode, change or commit, from the
line that opens configuration mode to the commit with its timer. It also
shows the predicted difference against the running configuration, the
risk and the rollback. Beside each device is the address it is dialled on,
with the port wherever that is not 22. The port is fixed when the change is
proposed: the push, the checks, a save and a rollback go there and nowhere
else. A run that meets the device on another port meanwhile alters nothing
of that, but a change whose device was given another port in the project is
refused, saying so, with nothing sent. Propose it again to have
it read on the new port. On Junos and IOS XR the lines are first typed into
the device's candidate configuration when the change is proposed. The
device's own diff is read and shown, and the candidate is then discarded,
so nothing is committed before you approve. A line the device refuses
there stops the proposal before it reaches you. A line that could run a
command or leave the candidate is never typed before approval; the
dialog then says that no trial was run. Arista EOS runs privileged
commands from configuration mode, so nothing is typed on it before
approval. A line that could cut
the device off or restart it needs the device's name typed before
**Approve** works. **Deny** refuses it. Saving the configuration is always
a proposal of its own. A proposal not decided in time counts as denied:
**A proposal waits** sets how long, 10 minutes unless you choose otherwise.
Every proposal and what became of it is kept under the project's
**Settings** → **AI in this project** → **Configuration changes**, which
exports with **Export as Markdown…** or **Export as CSV…**.

## What Ask AI does without asking, and what waits for you

**A device met for the first time.** Ask AI, an assistant and **Diagnose
network** send a login only to a device whose SSH host key this project keeps
already: one you discovered, opened in the terminal or approved. That holds
for a diagnosis you start yourself too. For any other device no login is
sent. The key waits above the conversation in Ask AI, in Diagnose network and
under **SSH host keys** in the project's Settings. Compare it with the
device's own, press **Approve**, and ask or run the diagnosis again.

Ask AI reads your devices without asking you: it runs read-only commands
and diagnoses with the logins you saved, and no dialog opens. Corelens, not
the model, decides what is read-only, and refuses everything else before
anything is sent: a second command after a semicolon or a new line, a pipe
that saves or redirects, a `do` prefix, terminal settings and configuration
mode.

A ping or a traceroute from a device is a read too, in a bounded form
only: one address or name, at most 5 probes, a timeout of at most 5
seconds, a packet of at most 9216 bytes, and optionally a VRF and a
source. A flood, a sweep, a range, a record-route or source-route option
and the extended ping that asks its questions one by one are refused. A
ping is given 40 seconds and a traceroute 60; a traceroute cut off there
returns the hops it had printed.

**When a device does not take a command.** The commands Corelens carries
are where Ask AI starts, not all it may run: any command that only reads
runs. When a device answers that a command is invalid, incomplete or
ambiguous, the chat shows that read as failed, with the device's own words
and its platform and version. Ask AI then works out the form that device
takes and runs it. It may ask the device's own help for that: a read
command cut short and ending in `?` (`show ip ?`), or `?` alone for the
device's list of commands. The `?` is taken only as the last character of
the line, after a space, with no filter beside it. Within one answer it
does not send a device a line that device
already refused, and after a few forms it stops and tells you which forms it
tried and what the device answered to each. A line that changes a device is
refused with the `?` as without it. The same holds for a change: when a
device refuses a line of a change you approved, Ask AI is told the line and
the device's words and may propose a corrected change, which comes back to
you as a new approval. Nothing is sent again without one.

Only what changes a device or a controller waits for you. Ask AI can only
propose it: the approval dialog shows the exact lines for each device, and
nothing is sent until you approve them. Saving the configuration is its own
approval.

A command that acts on a device without being configuration (`reload`,
`clear`, `debug`, `delete`, killing a process) waits for you in the same
way: the dialog shows the exact commands, and one that can restart, erase
or interrupt needs the device's name typed. Corelens cannot take a command
back once it is sent. It answers yes where the device asks to confirm an
approved command, and no where it asks to save the configuration first.

A Windows server is read over SSH, through the server's own OpenSSH
service, with the login saved for Windows servers. Corelens goes to the
device's SSH port, 22 unless you set another on the device, and checks the
server's host key before any login is sent. The first time, no login goes
out: the key is shown, and you approve it under **SSH host keys** in the
project's Settings (or on the SSH tab) after comparing it with the server's
own, which `ssh-keygen -lf C:\ProgramData\ssh\ssh_host_ed25519_key.pub`
prints there. Windows logins go only to machines approved this way, and one
that later shows another key is sent nothing. Where SSH is not switched on,
nothing is sent and the answer says so. The section "Windows servers:
switching SSH on", below, says how the server's administrator switches it on
and off again.

A server that is managed over WinRM can be reached that way instead, where
you choose it for that one server: see "Windows servers: WinRM", below. No
way is ever tried in place of the one chosen.

The device's inspector says the same under **Windows server: how Corelens
connects**, on a device drawn as a server or one whose own login is a
Windows login. When a plan on a Windows server has ended, its card reminds
you to switch SSH off again if it was switched on for that work alone.

You can also type into a Windows server yourself. Right-click a device drawn
as a server and choose **Connect** → **Session on this Windows server**, or
press **Open a session in the terminal** in the device's inspector under
**Windows server: how Corelens connects**. A tab opens in the terminal like
any other session. It signs in the way Ask AI does: with the Windows
login saved for that server and no other, once, with the host key or the
certificate checked first. No login of a network device is offered to the server, and a login
saved for Windows servers is not offered to a network device. The device has
to be in the saved project. What you type is yours: Corelens checks and
approves nothing in a terminal session. `exit` ends the session.

Ask AI may open an investigation to keep the work on one problem together.
There it is a record, not a permission: it opens at once, nobody is asked,
and the list shows it as "open (Ask AI's own record; no approval was
needed)". An incident report can be written from it.

## Windows servers: switching SSH on

Corelens reaches a Windows server over SSH unless you chose WinRM for it
(see "Windows servers: WinRM"): Ask AI's reads, an approved plan's steps and
the terminal's session all go through the server's own OpenSSH service. This section is for the server's
administrator. Every command here is run on the server by a person. Corelens
runs none of them.

### What the server needs

- Windows Server 2019 or later. OpenSSH Server is an optional feature of
  Windows there; on Windows Server 2025 it is already installed and only
  switched off.
- Windows PowerShell 5.1, which those versions have.
- TCP port 22 open from the computer Corelens runs on to the server. If the
  server listens on another port, set that port on the device in Corelens.
- An account that may sign in to the server. See **Which account to use**
  at the end of this section.

### Switch it on

Do this on the server itself, in PowerShell opened as Administrator: press
Start, type `powershell`, right-click **Windows PowerShell** and choose
**Run as administrator**. A remote session, or a window that was not opened
that way, answers "Access is denied" to the first command. To check the
window you are in:

```
([Security.Principal.WindowsPrincipal][Security.Principal.WindowsIdentity]::GetCurrent()).IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)
```

It answers `True` in a window that may go on.

1. Install OpenSSH Server.

```
Add-WindowsCapability -Online -Name OpenSSH.Server~~~~0.0.1.0
```

2. Start the service, and have it start with Windows.

```
Start-Service sshd
```

```
Set-Service -Name sshd -StartupType Automatic
```

3. Check the firewall rule. Installing the feature normally makes it.

```
Get-NetFirewallRule -Name *OpenSSH-Server* | Select-Object Name, Enabled, Direction, Action
```

   Only if that shows no rule, make one:

```
New-NetFirewallRule -Name OpenSSH-Server-In-TCP -DisplayName "OpenSSH Server (sshd)" -Enabled True -Direction Inbound -Protocol TCP -Action Allow -LocalPort 22
```

4. Make PowerShell the shell an SSH session starts in.

```
New-ItemProperty -Path "HKLM:\SOFTWARE\OpenSSH" -Name DefaultShell -Value "C:\Windows\System32\WindowsPowerShell\v1.0\powershell.exe" -PropertyType String -Force
```

5. Check the result.

```
Get-Service sshd | Select-Object Status, StartType
```

```
Get-WindowsCapability -Online -Name OpenSSH.Server* | Select-Object Name, State
```

   The first answers `Running` and `Automatic`, the second `Installed`.

### Test it from another computer

From any computer with an SSH client, with a domain account written with
two backslashes so that the shell passes one on:

```
ssh EXAMPLE\\name@server.example.net
```

An administrator's session over SSH is already elevated: there is nothing to
tick in Corelens for that. Three ways to see it, in that session:

```
([Security.Principal.WindowsPrincipal][Security.Principal.WindowsIdentity]::GetCurrent()).IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)
```

answers `True`;

```
whoami /groups | findstr /i "High Mandatory Administrators"
```

shows `High Mandatory Level`; and a command only an administrator may run,
such as this one, answers instead of saying "Access is denied":

```
Get-WindowsCapability -Online -Name OpenSSH.Server*
```

### Switch it off again

On the server, in PowerShell opened as Administrator as above.

1. Remove the shell setting.

```
Remove-ItemProperty -Path "HKLM:\SOFTWARE\OpenSSH" -Name DefaultShell
```

2. Stop the service.

```
Stop-Service sshd
```

3. Remove OpenSSH Server.

```
Remove-WindowsCapability -Online -Name OpenSSH.Server~~~~0.0.1.0
```

4. Check the firewall rule, and remove it if it is still there.

```
Get-NetFirewallRule -Name *OpenSSH-Server*
```

```
Remove-NetFirewallRule -Name OpenSSH-Server-In-TCP
```

**What is left behind.** The folder `C:\ProgramData\ssh` stays, with the
server's host keys, its configuration and its logs. To remove that too:

```
Remove-Item -Recurse -Force C:\ProgramData\ssh
```

Windows may ask for a restart to finish removing the feature.

**On Windows Server 2025** OpenSSH Server is part of Windows and is not
removed. In place of step 3, switch the service off:

```
Set-Service -Name sshd -StartupType Disabled
```

**To keep it installed but off**, do steps 1 and 2 only, then:

```
Set-Service -Name sshd -StartupType Manual
```

### Confirm it is gone

```
Get-WindowsCapability -Online -Name OpenSSH.Server* | Select-Object Name, State
```

shows `NotPresent`;

```
Get-Service sshd
```

says there is no such service; and from another Windows computer

```
Test-NetConnection server.example.net -Port 22
```

fails.

### What trips people up

- **The install cannot find its files.** The feature is fetched from Windows
  Update. A server that has no way to Windows Update, or is held to an
  internal update server, needs the Features on Demand media for its version
  of Windows as the source.
- **Keys for administrators are kept elsewhere.** Corelens signs in with a
  password. If you also use SSH keys, the keys of an account in the
  Administrators group are read from
  `C:\ProgramData\ssh\administrators_authorized_keys`, not from the
  account's own folder.
- **How the user name is written.** `EXAMPLE\name` or `name@example.net`. In
  Corelens, save it that way as a **Windows server** login. On a command
  line, the backslash is doubled, as in the test above.
- **It is a new listening service.** Port 22 on a server is something a
  security team wants to know about. Ask before you switch it on where
  changes are approved, and limit the firewall rule to the addresses that
  need it.

### Which account to use

Use an account made for this work, with only the rights the work needs,
rather than a domain administrator. A read needs the right to read what is
asked for; a plan's step needs the rights of that step and no more. Corelens
sends the login to the server it is saved for, once, and does not try it
again after the server refused it until you save it anew.

### How a command reaches PowerShell

Corelens opens no terminal on the server for Ask AI or a plan. It starts
`powershell.exe -NoProfile -NonInteractive -Command -` and sends the command
as plain text to PowerShell's standard input, so the command is never part
of a command line. What the command writes and its error text come back
apart, with its own exit code. A command that runs past its time limit, or
writes more than Corelens keeps, is ended on the server, and the answer says
so, or says that it may still be running where it could not be ended.

A secret you typed for a plan's step is not part of that text and is on no
command line: it is handed to the server inside the SSH session before the
command, read into a SecureString, and removed from the PowerShell that
runs the command before the command's first line, so the command and what
it starts do not find it. The PowerShell that started that one keeps it in
its own environment until the command has ended, where an administrator of
the server could read it for that long. If a secret did not arrive, nothing of the command is run and the
answer says so. A secret is one line: one with a line break in it is
refused.

Corelens asks the server once per sign-in which shell answers SSH there. It
knows PowerShell (step 4 above) and `cmd.exe`, the default where step 4 was
not done, and starts PowerShell through either so that the command is read
as UTF-8. Behind any other shell only a command in plain ASCII with no
secret is sent; a step with a secret, or a command with other letters, is
refused and nothing is sent.

Corelens starts PowerShell under the server's own execution policy and does
not override it. If a command fails because that policy stopped a module
from loading, the answer says so; on the server,
`Get-ExecutionPolicy -List` shows which policy applies and where it is set.

## Windows servers: WinRM

WinRM is the remote management Windows Server has switched on by itself.
Corelens uses it only for a server you choose it for. Ask AI, a plan and an
assistant cannot choose it.

1. Select the server on the diagram. In its inspector, open **Windows
   server: how Corelens connects**.
2. Under **Connect over**, choose **WinRM, HTTPS (port 5986)**.
3. Press **Open a session in the terminal**, or ask Ask AI to read the
   server.

The choice belongs to that address, in that project, on this computer. If
it does not work, Corelens says why and tries nothing else.

### The server's certificate

Over HTTPS the server shows a certificate, and it is checked before the
login is sent. One that names the address you use, is in date and comes from
an authority this computer trusts is accepted.

Any other, such as one from your own domain's authority or one the server
made itself, is shown to you with its names and its SHA-256 fingerprint. No
login is sent until you approve it, on the terminal's tab, in Ask AI or under
**SSH host keys** in the project's Settings. Compare the fingerprint first.
On the server, in PowerShell opened as Administrator, this lists its
certificates with theirs:

```
Get-ChildItem Cert:\LocalMachine\My | ForEach-Object { $_.Subject; [BitConverter]::ToString([Security.Cryptography.SHA256]::Create().ComputeHash($_.RawData)).Replace("-", "").ToLower() }
```

An approved certificate is accepted by its fingerprint alone, whatever name
or dates it holds. When the server shows another one, no login is sent. If
its certificate was renewed, forget the old one under **SSH host keys** (the
line that begins with `winrm:`), connect again and approve the new one. A
certificate Windows or macOS reports as revoked is never accepted.

Port 5986 is not open on every server. Its administrator sets up the HTTPS
listener; Corelens changes nothing there.

### Unencrypted HTTP

**WinRM, unencrypted HTTP (port 5985)** asks before it is kept. No
certificate says who answers, and a machine at that address can capture the
login attempt and try it on other servers. Only the login saved on the
device itself is sent. Use it on a network you trust, and prefer HTTPS or
SSH.

## Investigations: how an assistant connected through MCP reaches a device

Reading the project needs no approval. For an assistant connected through
MCP, reaching a device does. Before it may run a show command or a
diagnosis on a device, it proposes an investigation, and Corelens asks you:
**Let an assistant investigate?** The dialog shows who is asking, the
complaint, every device it may contact and its command budget.

- Only show commands and read-only diagnostics are sent, a ping or a
  traceroute of at most 5 probes among them, and only to those devices.
  Nothing is configured.
- Neither the devices nor the budget can grow without a new proposal. When
  the budget is used, nothing more is sent.
- An investigation ends when it is closed, or after 30 minutes unused.
- **Approve** or **Deny**; **Note (optional)** keeps a word with your
  decision. A proposal not decided within the time set under
  **A proposal waits** counts as denied.

**Live session.** When you are working through a problem with such an
assistant and do not want to be asked each time, open the project's
**Settings** → **AI
in this project** → **Live session**, tick the devices, set the minutes (1
to 480) and press **Start live session**. For that time an investigation
whose devices are all among those ticked starts without asking you; any
other still asks. The top bar shows the time left, with **Stop**. When it
ends, the investigations it started end with it.

**Investigations**, under the live session, lists this project's: their
state, how many commands each used, and what the chat's answers in it cost
where the price is known. Your own work in the window, such as a crawl, a
backup or Diagnose, needs none of this.

## Connected devices and discovery from the chat

Two ticks in **Settings** → **AI**, both off until you tick them. The first
is under **AI chat in Corelens**; the second holds only an assistant
connected through the bridge, and is under
**Use with an AI assistant (MCP)**, below
**Let AI assistants use Corelens**:

- **Let the AI use connected devices**: the chat, or an assistant
  connected through MCP, may read the connected-devices list and write its
  workbook into the project's reports folder. 802.1X usernames are never
  given to it.
- **Let assistants connected through the bridge run discovery (you approve every run)**: it may propose a
  collection, a crawl or a ping sweep. It asks you first for what it does
  not know (where to start, how far to follow, which saved login) and never
  asks for a password. Corelens then shows **The AI asks to run
  discovery**: the engine, the addresses, the saved login by its name, how
  far it may follow and inside which subnets, and why. **Approve and start**
  runs it as Discover would, read-only; **Decline** starts nothing. A sweep
  only pings and asks names; it scans no ports. A proposal not answered
  within 15 minutes is dropped. The chat then follows the run and tells you
  what it reached and what failed, with a next step for each failure.

## AI providers, models and what an answer costs

Under **Settings** → **AI** → **AI providers**, choose a provider under
**Provider** to set it up. Each name there says whether its key is kept.
Keys can be kept before the chat is turned on; nothing is sent until it is.

- **Anthropic.** Copy an API key from the Claude Console and press
  **Paste key from the clipboard**. Corelens reads the clipboard, keeps the
  key in the system keychain and empties the clipboard. The key never appears on
  the page, in a log or in an export. A key scoped to the whole organization
  needs **Workspace ID (optional)**, which starts `wrkspc_`.
- **OpenAI.** The same, with a key from OpenAI. For a compatible server set
  its **Base URL** and, under **API**, choose
  **Chat Completions (compatible servers)** where the server has no
  **Responses (OpenAI)**.
- **Ollama.** No key. Its **Base URL** is `http://localhost:11434`, this
  computer, unless you change it. The chat needs a model that can call
  tools, such as `qwen3`, `llama3.1`, `mistral-small3.1` or `gpt-oss`;
  **Refresh models** says which of yours cannot.
- **Snowflake Cortex.** Type the **Snowflake account** identifier
  (`orgname-accountname`), then paste a programmatic access token as you
  would a key. The token's user needs a default role granted
  `SNOWFLAKE.CORTEX_USER`. Tools work on Cortex's Claude and OpenAI models.

**Model**, beside the chat's **Provider** under **AI chat in Corelens**, is
the one place a model is chosen. It lists the models the chosen provider is
known to offer, and after **Refresh models** on the provider's card the
ones it lists; **Another model ID…** takes one typed by hand. The card says
which model the provider has. **Test connection** asks the provider for its models and says
whether the chosen one is among them. **Show last request** shows the last
call made to that provider (a question, the model list or a test): the
address, the headers with the key shown as `<redacted>`, the body as sent,
the status and the answer. **Forget key** removes a kept key from the
keychain. Test connection and Refresh models send the key to the
provider's address and nothing of your project; they are not asked about
first.

**Limits.** One answer may use at most 150 tools; past that the model is
told to answer with what it has and list what it did not check. Until then
it works the job through without waiting for you to say "continue": a
reply cut at the length limit, or one that says what it will do next
without doing it, is sent on by Corelens a few times at most. An answer
to a diagnosis has a Summary, a section per device or issue (Checked,
Found, Do) and one Could not check list at the end. The export button in
the chat's header saves the conversation as Markdown, and the one beside
an answer saves that answer; secrets are removed as in every export. A tool's output longer than 12,000
characters is cut before it is sent, its beginning and end kept and the cut
said. A request a provider turns away as busy or too frequent is tried
twice more by itself before the error is shown.

**What an answer costs.** The line at the top of the chat shows the tokens
of the last answer and of the whole conversation, as the provider counted
them, with the tokens read from the provider's cache shown apart. With
Anthropic, Corelens turns on prompt caching, so the instructions, the tools
and the conversation so far are read back from the cache on the next round
and the next question, which costs less. The cost is worked out at
Anthropic's list prices built into this version of Corelens, cache writes
and reads at their own rates; your bill can differ, for example with a
discount or a price changed since. A model on this computer through Ollama
costs nothing. For OpenAI, Snowflake and a model whose price Corelens does
not know, it says **price not known** rather than guess, and the
conversation's total is shown only when every answer in it was priced.

## Local only

Tick **Local only for every workspace: questions go only to Ollama or a local AI server on this computer**, under
**AI chat in Corelens**, and while it is on Corelens sends no question to
Anthropic, OpenAI or Snowflake, nor to Ollama or an AI server at another
address, whatever else is set. The chat, the model lists and Test connection
are all held to it.

- Ticking it keeps **Local AI server (OpenAI-compatible)** if that is the
  provider chosen, and otherwise runs the chat on Ollama while it is on;
  either address that was set to another machine is set aside, and the one
  on this computer used. As with
  any change of provider, the first question after it asks before it is sent.
- While it is on, only Ollama and the local AI server can be chosen, and
  neither address can be set to another machine.

### Context size of a local model

The slider under Ollama and under the local AI server sets how many tokens
the model holds at once, up to what the model can: 64K is a good start, and
256K fits long documents where the graphics card has the memory. Any other
number can be typed below it. Ollama is asked for that size with every
question. For LM Studio (0.4.0 or later) press the Load in LM Studio button: it
loads the model again with that size, and as it was if the size does not fit.

A local model is told about the everyday tools first. It adds the others
(Meraki, FMC, ISE, the diagram, discovery, reports) when the work needs them.

### A local AI server

**Local AI server (OpenAI-compatible)** under **AI providers** is any AI
program on this computer that speaks OpenAI's Chat Completions: LM Studio
(`http://localhost:1234/v1`), Ollama's own OpenAI address
(`http://localhost:11434/v1`), llama-server, mlx_lm and the like. Type its
address in **Base URL**, press **Refresh models** and choose the model it has
loaded; the model must be able to call tools. No key is needed; if the server
asks for one, copy it and press **Paste key from the clipboard**. Corelens
tells it apart by address, not by make, so local only accepts it whenever the
address is this computer.
- It also turns the AI bridge off. The bridge stops listening,
  **Let AI assistants use Corelens** cannot be turned on, and an assistant that
  calls Corelens is refused with the reason and how to turn local only off.
  Nothing Corelens holds reaches an outside assistant while it is on.
- Turning local only off brings back the provider and the addresses you had
  before it, and the bridge if its own switch was on.
- A workspace has its own pair of switches. Open a project of it and go to
  **Settings** → **AI in this project**: the part headed This workspace has two
  switches, Local only for this workspace and Let assistants use Corelens in
  this workspace. **Settings** → **AI** → **Each workspace** on the start
  screen lists the same two for every workspace. Local only is on in a
  workspace where its switch or this computer's is on, and while this
  computer's is on the workspace's controls are held and say so. An
  assistant can use a project only where its workspace lets assistants in
  (off for a new workspace), the bridge is on, and local only is off. See
  *Workspaces*.
- Each time it is turned on or off is a row in the AI record, listed with
  every project's activity under **What assistants have asked**.

With local only on and Ollama running on this computer, a question, the
documents the chat reads and what it reads from your devices stay on this
computer. Diagnose uses no AI provider at all, so it is the same either way.

## Connect an AI assistant (MCP)

An AI assistant on this computer, such as Claude Code, Claude Desktop,
GitHub Copilot, ChatGPT or Codex, Cursor, Windsurf, Gemini CLI or any other
that runs local MCP servers, can use Corelens's tools on the project open
in the window. The assistant never connects to a device: Corelens does,
over this computer's connection, with the device's saved login, and gives
the assistant only what it read, with the secrets it recognises removed.
A change it proposes waits in the approval dialog like the chat's. Unlike
the chat, it reaches a device only inside an investigation you approved.

1. Under **Settings** → **AI** → **Use with an AI assistant (MCP)**, tick
   **Let AI assistants use Corelens**. Corelens asks first, saying what an
   assistant is given and that the assistant passes it on to its own AI
   provider; press **Allow**.
2. Under **Your assistant**, choose yours. Corelens shows the one command
   or configuration entry it needs and where it goes; press **Copy**.
3. Start the assistant. It runs this program with `--mcp`, which connects
   to the running Corelens through a local pipe or socket that only your
   account on this computer can use. Nothing listens on the network.

Corelens has to be running, with the project open, for the assistant to
use it. What the assistant is given goes to the company behind it under
that app's terms, which Corelens does not control. Local only turns the
bridge off (see Local only).

Each project's **Settings** → **AI in this project** → **What assistants
have asked** lists every call made in it, newest first, with exactly what
Corelens returned. It is kept on this computer only, never in an export or
the shared folder. **Export change record…** saves it, and **Clear**
deletes it. **Keep what AI was given and changed**, under **Retention and
logging**, keeps these records 30, 90 (the default) or 365 days.

## Diagnose network

**Diagnose** in the top bar runs a read-only sweep of the devices you choose
with rules built into Corelens, says what is wrong and why it thinks so,
and attaches a fix plan for you to approve step by step. It uses no AI
provider. Corelens logs in with each device's saved login and only reads.

You can also right-click a device and choose **Ask AI and diagnose**, then
**Diagnose this device**, or with two devices selected **Diagnose the path
between these two**; a link has **Diagnose this link**, and the device
inspector has a **Diagnose** button.

**What to diagnose**: **The whole project**, **One site**, **The selected
devices**, or **The path between two endpoints**. For a path, give **From
(device or address)** and **To (device or address)**, and a TCP port for
the firewalls' policy (443 if empty). Where the project has a collection
run (Discover with the Corelens collector), the devices asked are the path
Corelens models over that run, each routing hop and the switches after it
in order, and every equal-cost branch as well. A path from a computer's or a
server's address begins at the switch port its MAC address was learned on.
Without a run, or where the modeled path leaves the diagram, it follows the
drawn links and says why. It then begins at the computer's switch port all the
same where the last diagnosis of the whole project was in full: that one reads
each switch's MAC address table (Cisco IOS and NX-OS, Junos and AOS-CX).

A path is said to pass only when it was followed to the far end and every
device on it was read. One that is lost on the way (a null route, no route, a
policy, a loop) is a finding that names the device and the route, with the
command of the collection run it was read from. One that goes on to a device
nobody collected, as every path to the internet does, is followed as far as it
can be and the report says so, without calling it a fault. A far end that was
never asked is listed as not checked, and nothing is ruled out past where the
path was followed.
Where the switch an address is plugged into is not known, the report says
so, with the port that leads to it where the switches asked say one, and rules
nothing out for it.
A port with another switch on it, by what CDP or LLDP hears there, is never
called the computer's own; one with a phone or an access point on it is. Where a
port is given, so are the device whose ARP table and the switch whose MAC address
table say it, with the time. A path diagnosed in full reads both again: it says
when the computer has moved, and when more than one MAC address answers for its
address. An address a device has on one of its own interfaces is that device.

**Depth.** Automatic, the default, asks each device its platform's quick
checks first and then, only where those name no cause with confidence, the
commands that bear on the causes still open, and the whole playbook only
when that settles nothing. **Quick** asks the quick checks only. Full
also reads logs, optics, PoE, ARP, MAC address tables and configuration drift.

- **At most this many commands per device** caps what is sent; commands
  past it are not sent and the report lists them as not asked.
- **What will be asked** lists, per platform, every command a run may send,
  in order. Nothing else is sent.
- **Focus on** calls on chosen specialists alone, each asking only the
  commands its checks read: VPN; firewall policy and NAT; VXLAN EVPN;
  routing; gateways and addressing; switching and spanning tree; wireless;
  AAA and services; platform health, software and configuration. None
  ticked means all of them.
- **What do you see? (optional)** takes the complaint in your own words,
  such as "floor 2 gets no IP". It weights the causes; leave it empty
  rather than guess.

**Run diagnosis** starts it. Diagnose logs in to each device, so without a
saved login, or with the vault locked, it says so over the form, with a button
to **Saved logins** in the project's Settings; what you filled in is kept. Each
device shows waiting, reading, read, or not reached and why. **Stop** ends it
early: what was read is judged, and the rest is listed as not checked. A run you stopped, or one that reached no
device, is not what the next one is compared with.

The report has a **Summary**, the **Likely root causes** ranked with a
confidence, their supporting evidence and what was ruled out, the **Fix
plan**, the **Findings** with each device's own lines as evidence (secrets
removed), **What passed**, **What could not be checked** and why, and
**Since the previous run**. **What was considered for this complaint** and
the stages of how it went show which causes were open, found or ruled out.
A finding of the run before counts as resolved only where this run read the
same thing from the same device again and it was gone; otherwise, as where the
device refused the command this time, it is listed as not checked again.
For a path, each hop is shown and the first one where it breaks is marked.
A report names the playbooks it was judged by.

Changes that are not saved are a risk, not the cause of a fault, and the
report says so. Saving them is not proposed while this diagnosis, or what an
earlier diagnosis or a collection run read of a neighbour, shows a fault the
running configuration may be the reason of: saved, the fault would outlive a
restart. The step names those faults and keeps **Propose** for when you want it
all the same. A diagnosis of one device also names what it shows beside a
neighbour read before, such as a VLAN missing on one end of their trunk, with
when the neighbour was read.

A bridging loop is found on switches running Cisco IOS or IOS-XE: a ring
of them where every port forwards in a VLAN, so nothing stops a broadcast going
round. It is said only where every switch of the ring said what each of its
ports does and their neighbour tables name each cable; one blocked port, or one
switch that did not answer, and it is not. The finding names the ring, its
VLANs and, where there is one, the cable neither end hears the other's BPDUs
on. Addresses the switches logged moving between two ports, and ports whose
storm control acted, are findings of their own, and part of the loop where they
are on a port its frames come in on. A loop is ruled out only where every way
round was read: where ports lead to a switch that was not, where a trunk hears
nobody, or where a switch carries a VLAN it runs no spanning tree for, and a
ring could close through them, the report lists the ports as not checked.

One fault is listed once. A setting made on a port-channel that its member
ports only follow, such as the VLANs a trunk carries, is one root cause on
the port-channel, with the member ports named in its evidence, and one fix
step with the port-channel's own lines; where a playbook does not say that
the switch carries those lines to the members, the step is left for you to
do by hand. The members named are every port the switch lists in the
port-channel, a suspended one included, and the evidence says which of them
are set differently. A member port set differently from its port-channel is
listed by itself. Where only one of two switches says which ports its
port-channel is made of, the other switch's cables into it are still one
trunk and one cause; if nothing names that switch's own port-channel, the
cause is listed on its first cabled port and its fix is left for you to do
by hand, on the port-channel, because a line on a member port alone would
set it apart from its bundle. What both units of a firewall pair report about the pair, such
as its configuration being out of sync, is one cause as well.

**The fix plan waits for you.** Each step with commands is proposed and
waits; nothing of it is sent before you approve it. Steps on different
devices are proposed together. Steps on one device are proposed one after
another in the plan's order, each once you have decided the step before it
and that step has finished, so that it is read against what that step left;
until then it says which step it waits for. Proposing a step reads its
device, so nothing is proposed because time passed: where a step is left
undecided until its time runs out, or could not be proposed, the steps after
it on that device are not proposed either, and each has **Propose** for when
you are back. **Review fix plan** opens the first waiting
step in the approval dialog. Once you approve or deny it, the dialog stays
on that step: its heading says what was decided and it shows what followed.
**Close** then goes on to the plan's next waiting step, in the plan's
order. A step not decided in time counts as denied, and **Propose again**
proposes it afresh. A step that was never proposed, because Corelens was
closed before its turn came or the step before it was left undecided, says
so and has **Propose**. A step you propose while another step on its device
is still waiting for your decision waits for that one. A step whose
values did not come from the device in a shape Corelens will put into a
command is left for you to do by hand.

**Keep as a pattern…** remembers a cause and its fix for a complaint, so the
next diagnosis of a complaint like it favours that cause; **Seen before:
patterns you kept** then says whether it was found again. In another
customer's project only the kind of cause is shown, never the complaint's
words. **Export Markdown** and **Export PDF** save the report, each fix step
with what was decided of it, in the project's export folder where one is set
and otherwise where you choose. **Ask AI to
explain** opens the chat with a question about it for you to send,
**Earlier diagnoses** lists the project's past runs, and **New diagnosis**
starts another.

Playbooks exist for Cisco IOS and IOS-XE, Cisco NX-OS, Cisco ASA, Aruba
AOS-CX, Juniper Junos, FortiGate (FortiOS) and Palo Alto (PAN-OS). They are
written from each vendor's command reference and have not all met a real
device yet. Reports are kept in the project's database on this computer,
are deleted with the project, and are pruned with **Keep what AI was given
and changed**.

## Your documents and runbooks

The chat, on any provider, can search your own documents before it
answers: designs, IP plans, MOPs, runbooks, standards and vendor guides, in
Word, Excel, PowerPoint, PDF, Markdown, text, HTML,
CSV, JSON or YAML. Corelens reads them on this
computer and never writes to their folders. Nothing is uploaded or copied
anywhere by Corelens, and nothing is trained. What the model asks for (the
sections a search finds, a document it reads, the documents' names) is sent
to the provider like any other tool result, after the same redaction.
With local only on, it stays on this computer.

There are two folders, each set with **Choose…**:

- **This project's documents folder**, under the project's **Settings** →
  **AI in this project** → **Documents**: the project's own design,
  runbooks and plans. It is searched first.
- **This workspace's documents folder**, under the project's **Settings**
  → **AI in this project** → **Documents**: templates, standards, vendor
  guides and earlier plans every project of the workspace can use. It
  belongs to the workspace, so one customer's documents are never searched
  from another customer's project, and a project moved to another workspace
  uses that workspace's folder.

Sub-folders are read too. A document is read again only when it changes,
and **Read again** reads the folders now. The list under them shows what
was found: which documents are runbooks, a PDF that is a copy of the Word
file beside it (only the Word file is read), and a file that could not be
read and why. A scanned PDF has no text to read.

**Runbooks.** A document is a runbook when it has Part headings, such as
"Part A", "Phase 2" or "Window 1", with numbered steps under them, and
commands set in a fixed-width font or a code block. It is also one
when its steps are headings ("Step 5. Save a snapshot") under the procedure
they belong to, or when its headings name the work ("Task: make the group",
"Procedure", "How to replace a switch"). Sections such as "The values used",
"If it does not work" and "Going back" are shown with the work they belong
to, and commands after "Undo:" are never run as part of the step. **Runbooks**, the page
button in the chat panel, lists each runbook's Parts and how far each has
got. **Start** and **Continue** ask the chat to run that Part, and you can
also type it, as in "start Window 1 Part A". The chat then works one step
at a time, in order:

- a check step runs its read-only commands on the device the step names,
  a ping or a traceroute in its bounded form among them, and compares the
  output with the step's expected lines;
- a configuration step is proposed exactly as written, for you to approve.
  It never changes, adds to or fills in a value; a placeholder stops it and
  it asks;
- a step to run by hand, such as a clear or work on a controller, waits
  for you to say it is done.

Each step's outcome is recorded in the project. A failed check or change
stops the Part, and the chat gives the Part's rollback and waits. **Start
over** clears a Part's record. A Part with more steps than one answer's 15
tools allow stops at the end of a step and says where it is; **Continue**
carries on from the next step not done.

## The welcome and the guided tours

**The welcome.** The first time Corelens starts on a computer it shows a
short welcome, in steps: what Corelens does, where this computer keeps
your work (the folder is named on the screen) and the only things that can
leave it, how logins are kept, and that AI is off until you agree to it.
In the copy that checks for updates itself, a last step asks whether to
check when Corelens starts; **Check for updates when Corelens starts**
begins unticked, and only **Finish** with it ticked turns the check on.
**Skip**, **Finish** and Escape all mark the welcome as seen, so it does not
come back by itself. **Show the welcome again** in Help, and on the project
screen, opens it from the start.

**The first-crawl tour.** A project made with **Map a network** comes with
a tour of its first crawl: say where to start, give it a login, run it,
choose what to draw and draw the diagram. It is a strip over the project,
and each step is ticked off by what you have done, not by pressing a
button; it starts nothing itself, and nothing reaches a device until you
press **Discover**. **Hide the tour** puts it away. The guided samples have
a tour of their own.

**Show the tour again** in Help starts the open project's tour from its
first step. On a project with no tour it starts the first-crawl tour and
opens Discover. It needs a project to be open.

**What's new.** After an update, the new version's release notes are
shown once, when Corelens next starts. **Release notes** in Help, in About
and under Settings, Updates shows them again for the version installed,
as often as you like; nothing is fetched to show them.

## The licence

Corelens Desktop AI is commercial software, licensed by Ritaj LLC, and
checks its licence on this computer, with no network call.

- **A trial.** Without a licence file it runs as a 14-day trial. The
  top bar says how many days are left, the last three as a warning.
- **One computer per licence.** Each licence is issued for one computer
  and works only there. A purchase of five seats is five licences, one for
  each computer, and a licence cannot be moved by copying its file. A new
  computer needs a new licence from your supplier, and so does a Windows or
  Linux computer whose system is installed again, or a Windows computer
  whose main board is replaced. A Mac keeps its request code when macOS is
  reinstalled or the Mac is erased, since the code comes from the Mac's
  hardware UUID, so its licence keeps working; a Mac given away keeps it
  too. On Linux the code comes from `/etc/machine-id`, and a computer
  copied from a disk image or a virtual machine template whose
  `machine-id` was not reset has the same code as the one it was copied
  from; reset it (`systemd-machine-id-setup` on a copy whose
  `/etc/machine-id` is emptied) before asking for its licence.
- **Getting a licence.** **Settings** → **Licence** on the start screen
  shows **This computer’s request code**, six groups of characters with a
  dash between them.
  1. Press **Copy** and paste the code into an email to your supplier, or
     type a label such as *Office laptop* and press **Save request file…**
     to save a small file with the code, the version of Corelens, the date
     and the label, and send that file instead.
  2. Your supplier sends back a licence file (`.lic`) for that computer.
  3. Press **Load licence…** and choose it. Corelens checks it on this
     computer, with no network call.

  The last character of the code checks the others, so a code typed wrongly
  is caught before a licence is made for it. Corelens never sends the code
  anywhere; you do. If Corelens cannot read the identifier this computer is
  known by, the page says so, shows no code and says what to do: on Linux,
  `systemd-machine-id-setup` (or `dbus-uuidgen --ensure` without systemd),
  run as root, makes one, and where `/etc/machine-id` is made afresh at each
  start because it is not kept on disk, `systemd-machine-id-setup --commit`
  keeps it. Otherwise ask your supplier. No licence can be issued for the
  computer until it has one.
- **A licence file.** **Settings** → **Licence** shows the standing. A
  licence file names who it is for, the computer it is for, its seats, its
  expiry and its features. A fortnight before it expires the top bar says
  so, and loading its renewal replaces it.
- **When a licence is refused.** The page says why: it was issued for
  another computer, it is of an older kind that is not tied to a computer,
  its signature does not match (it was changed after it was issued), or it
  has expired. Corelens checks the licence and the computer again every
  hour, so a licence file copied from another computer stops working at
  the next check.
- **Read-only.** When the trial or the licence ends, Corelens becomes
  read-only, and a banner over the project says so. What keeps working:
  opening projects and looking at them (colouring, the legend, the grid and
  the views can still be switched, and are not saved), settings, the
  diagnostic bundle for support, undoing a change already made to a device, and loading a licence.
  Nothing is hidden or deleted. What waits for a licence: adding, editing,
  moving and saving anything in a project, new projects and imports, checks
  and sweeps, connecting to devices, every export, report and print, new
  collection runs, crawls and backups, the assistant's chat and its tools
  that reach a device or propose a change, diagnoses that contact devices,
  approving an investigation, starting a live session, and proposing,
  approving or applying changes to devices. If it ends while you are
  working, what you have drawn is saved first, then running checks, sweeps
  and terminal sessions are ended. Loading a licence brings everything back
  at once.
- **The clock.** If this computer's clock is more than a day behind a time
  Corelens has already seen, the later time is used, and the page says so.

## The ledger

Every change, every decision on one and every call an assistant made is
a record in a ledger on this computer. It is made of chains, one for each
project and one for the application itself, and each record carries a hash
that covers the record before it, so a record that is altered, removed or
moved breaks the chain at that point. At checkpoints each chain is signed
with a key that is made when the vault is first unlocked and kept sealed in
the system's keychain.

- **Where.** Under **Settings** → **Audit**, in a project's Settings and in
  the application's. It shows the ledger at one of three scopes: **This
  project** (the project's chain), **Workspace** (every project of a
  workspace and the application's records that name them) and **The
  application** (the application's own chain). Its records are listed
  newest first and narrowed by **Kind**, **Device**, **From** and **To**.
  **Verify** checks the chains; **Export ledger (JSON lines)…** saves them
  with each record's content, hashes and signatures, to keep elsewhere;
  **Export records (CSV)…** saves the records listed for a spreadsheet;
  and, for a project, **Change record (Markdown)…** saves every proposed
  change, its decision and what happened. The name of each file ends in its
  date and time, so none replaces an earlier one.
- **A chain not signed yet.** A chain is signed when Corelens starts, when
  the vault is unlocked, when a change is decided, before an export and at
  close. One that has never been signed, such as a new project's, is said to
  be whole and not signed yet, which is no sign of tampering; **Sign now**
  signs it, with the vault unlocked.
- **A chain missing signatures.** Corelens keeps a list of the signatures it
  made, and in the system's keychain their number and a hash over them. When
  some are gone from the ledger, because they were removed or the data was
  put back to an earlier copy by hand, the chain is said to be not intact,
  is not signed again by itself and is not shortened by age. It stays so
  until you decide: leave it reported while you find out why, or press
  **Sign from here on…**, which signs the chain with a record in it saying
  that signatures before it were missing. **Verify** then says from which
  record on the chain is intact. The chain of a project that was deleted is
  listed, and decided about, under **The application**. Updating Corelens, or putting data back
  through it under Updates, is never reported this way.
- **A workspace's ledger.** Exported at the **Workspace** scope, or offered
  by **Save the workspace’s ledger** before a workspace is deleted, it is one
  signed file holding every project's chain and the application's records
  that name them. It holds output read from devices. Another workspace's
  name, or its project's, is replaced wherever a record shown names it, and
  the application's records that name nothing of this workspace are in the
  file without their content, their hashes kept, so the chains still
  verify. The file says which records were left out or redacted, and a
  changed one is named when it is checked.
- **Keep.** The ledger is kept for as long as
  **Keep what AI was given and changed** says
  (30, 90 or 365 days). Records older than that are removed
  from the start of a chain, only while the vault is unlocked, and the
  chain then holds a signed record saying how many went. That gap is
  declared, and the chain still verifies.
- **Deleting a project.** Its records keep their numbers and hashes, and
  what each record said is erased. The application's chain gets a signed
  record naming the project's chain, how many records it had and its last
  hash. The delete dialog offers to export the project's records first;
  deleting a workspace offers its ledger as one file.
- **Checking it elsewhere.** Run
  `corelens-desktop-ai --verify-audit <file> --key <fingerprint>`, with
  `--key` once for each key. Without a key the answer is never that a chain
  holds. On Windows use the Command Prompt's `start /wait` form shown beside
  **Verify**, and `echo %errorlevel%`, which is 0 only when every chain
  holds.
- **What it shows, and what it does not.** A changed or removed record, or
  records cut off a chain's end, show to someone who holds the key's
  fingerprint from before. It proves nothing against the person who holds the
  computer, who also holds the signing key: they can sign a rewritten
  chain. The whole database put back to an earlier state agrees with itself;
  only a copy kept elsewhere, such as an earlier export, shows that.
  Discarding the vault destroys the signing key; the next key is made with a
  record saying which key it replaces, and a checker sees that change as
  declared only when it pins a key it trusts. Note the fingerprint
  somewhere other than this computer.

### Forwarding the ledger to your syslog server

A project's ledger can be copied, as it is written, to one syslog server you
name, so a copy is kept off this computer. It is off until you turn it on, in
the project's Settings → Audit under **Forward to your syslog server**, and it
is set for each project on its own. Where your organisation's policy names a
syslog server, every project's ledger goes there from its first record
without being turned on, local only or not; the page then says so, names the
server and cannot turn it off.

- **What is sent.** Every record the project's ledger gains after you turn it
  on, and nothing from before: the first record sent is the one saying
  forwarding was turned on. Each goes as an RFC 5424 message holding the
  record as the ledger keeps it: its number, time, kind, actor, its hash, the
  hash before it and its content, which had secrets removed before it was
  written. Nothing else is read or added, and no device is contacted. A
  record too long for the transport is sent without its content, its hashes
  kept; an erased content goes as erased. The app's own chain, which names
  other projects and workspaces, is never sent.
- **How.** Over TLS (the default), plain TCP or UDP. With TLS the server's
  certificate and name are always checked, against the system's trusted
  certificates and a CA certificate you may paste for a private CA; there is
  no way to turn that check off. Only the certificates in what you paste are
  kept, and a pasted private key is refused. TCP and UDP cross the network
  unencrypted.
- **When the server is away.** The records wait in the ledger and are sent in
  order when it answers again. Syslog has no acknowledgement, so a record
  counts as sent once the connection takes it; after a connection resets,
  what it carried is sent again, so the server may see a record twice and
  can tell by its number and hash. Over UDP a record sent while nothing
  listens is lost. Each record carries its number and the hash before it, so
  the server can see a gap, and an export of the ledger fills it.
- **Off again.** **Turn off** stops the next record at once; what has not been sent by
  then is not sent. Turning it on again sends from then on.
- **Local only keeps the ledger here.** Forwarding cannot be turned on while
  local only is on for this computer or the project's workspace, and local
  only coming on (either switch, or the project moved into a local-only
  workspace) turns it off and says so on the page. Nothing written while
  local only is on is ever sent.
- **Read-only.** Forwarding copies records already kept, as an export does,
  so it carries on while the app is read-only.

## When something goes wrong

**Corelens's log.** Corelens writes what happened, never what was said: an
event such as the bridge starting or a change being pushed, without a
prompt, a reply, a command's output, a configuration or a secret. It is
`logs/corelens.log` in the data folder, at most five files of 10 MB each:

- Windows: `%LOCALAPPDATA%\Corelens Desktop AI\logs\`
- Mac: `~/Library/Application Support/Corelens Desktop AI/logs/`

**Settings** → **AI** → **Retention and logging** → **Log** shows its size
and folder. **Verbose AI logging** adds a line for each tool call and
provider request (names, sizes and timings) and turns itself off after 24
hours.

**A diagnostic of a discovery run.** When discovery does something you did
not expect from a device, tick **Keep a diagnostic of this run** in
Discover before you run it again. It writes one folder: a debug log of
every command, login and decision with its timing, beside every reply
with passwords, communities and secrets removed. The line under the run
names the folder. It is never a backup.

**A crash.** If Corelens stops with an error, a crash report is written in
the data folder's `crash` folder (the newest 20 are kept), and the next start
shows a banner: **Corelens closed unexpectedly**. It says the report was
written on this computer and has not been sent anywhere. **View**, **Copy for
an email…** and **Save as…** show the report as it will be passed on;
**Delete** removes it, and **Not now** puts the banner away. A report holds
the version and system, where the error happened, the call stack
and the last lines of the log, with secrets removed and quoted text left out.

**A page that started again.** The page inside the window can stop and be
started again; macOS does so when the process that draws it ends. Corelens
then comes back in the project that was open, as it was last saved, and the
status line says so. Work kept from after that save is offered back by the
banner at the top. What the page had running is stopped and counted in the
same line: monitoring, a crawl, collection or backup in progress, and
terminal sessions. An arrangement is kept for recovery before it is drawn,
so one the window did not survive drawing is offered back the same way. If
something outside every panel fails to draw, the window says so in place of
an empty window, with **Try again** and **Reload the window**.

What a page that stops can take with it is the last moments of work.
Autosave writes about two and a half seconds after you stop editing, and
within about fifteen seconds while you keep going; a copy of work not yet
saved is also kept about two seconds after a change, and every two seconds
while you keep going, and it is that copy the banner offers. It is what
brings your work back where the system ends Corelens without asking it, as
macOS does for Quit in the Dock and for logging out. A change made in
the last two seconds or so before that is not kept. Closing the window
yourself loses nothing: what is not saved is saved first.

While the project is being opened again the window says so, and that line
never stays: a project that has not opened within 20 seconds is left closed
and the start screen says what happened. Leaving it closed loses nothing
more. The project is as it was last saved, and work kept from after that
save is offered back when you open it from the list. Where the project is
kept in a shared folder and you were asked which of two copies to open,
the 20 seconds start again at your answer. A page that stops again within
a minute of opening a project again is left on the start screen too, so
that a project the window cannot draw does not keep it starting over.

Closing a project, and opening one from the list, do not wait without end
either. Stopping its monitoring, cancelling its jobs, releasing its lock in
a shared folder and closing its terminal sessions are each given four
seconds, and the project closes or opens without the ones that did not
answer.

Each time, one line goes into the log on this computer: which window, how
long its page had been up, how many times this has happened since Corelens
was started, whether a project was open, and whether monitoring, jobs or
terminal sessions were running. The page that starts adds what the one
before it had noted about itself: how many devices, links and pages it was
drawing, the last thing it did (a page switched to, an edit, monitoring
started) and the memory its scripts held where the system reports one.
These are counts. No name, address or text of the project is in them, and
nothing is sent anywhere.

**A problem report.** **Make a problem report…** in Help does the same for
no crash: the version and system, the names of this computer's
settings without their values, the last lines of the log and the newest
crash reports. **Mask addresses and names** is on when it opens: IP and MAC
addresses and the open project's device names become placeholders that stay
the same through the report. Read it through, then **Copy for an email**
or **Save as…**; nothing is uploaded. Turn the mask off only for someone
inside your organisation.

**A diagnostic bundle.** **Export diagnostic bundle…**, in Help and in the
application's Settings, makes one `.zip` of the log, the crash reports, the
version and system, and this computer's settings. It lists each file and what
was taken out, nothing is included from a project, a saved login or a
device's output, and you choose where **Save…** puts it. Nothing is sent.
**Open the log folder** in Help shows the log in the system's file manager.

**What to send, and what never to send.** Describe the problem on the
publisher's page,
https://github.com/Ritaj-LLC/corelens-desktop-ai-public/issues, with the
version (the ⋯ menu → About), Windows or Mac, and what you did, expected
and saw. Issues there are public, so:

- never put a password, an API key, a vault passphrase, a configuration, or
  your real addresses, hostnames or serial numbers in an issue; an
  invented example (`192.0.2.10`, `core-1.example.com`) shows the problem
  as well;
- never attach the log, a crash or problem report, a diagnostic bundle or a
  diagnostic folder to an issue. Each has its secrets removed but is still
  your devices talking: a report you send can contain device addresses and
  names unless you masked them, and a masked one still shows how your
  network behaved. Say that you have one and ask how to send it privately,
  and read it through before you send it. Ritaj LLC uses a report it
  receives only to fix the problem and deletes it when that is done;
- never send the data folder, its database or an exported project: they
  hold your whole work, and the database holds the vault.

**Common problems.**

- *Discovery needs the installed app.* A browser cannot open SSH or send
  ICMP.
- *An assistant says Corelens is not running or the bridge is off.* Start
  Corelens, open the project, and check **Let AI assistants use Corelens**;
  if it says local only is on, turn local only off first.
- *The chat says it is off.* Turn it on under **Settings** → **AI**.
- *Ollama is not answering.* Start Ollama on this computer; with local only
  on, its address must be this computer.
- *A vault passphrase is forgotten.* There is no recovery:
  **Forgot the passphrase — start again** discards the saved logins, the FMC and
  ISE connections and the Meraki API key, which are then typed again.
- *An update's download is refused.* Ask the publisher for the installer
  and install it by hand once.

## Install for a whole organization

The Windows installer installs for every user of the machine, in
`C:\Program Files\Corelens Desktop AI`, and needs an administrator. From an
elevated prompt it installs without questions:

```
Corelens-Desktop-AI_<version>_x64-setup.exe /S
```

`/P` shows progress only, `/NS` makes no Start menu or desktop shortcut,
and `/D=<folder>`, last on the line and unquoted, chooses another folder. The uninstaller,
`uninstall.exe` in the installation folder, takes `/S` as well.

Each person's data is their own and stays when Corelens is uninstalled:

- `%LOCALAPPDATA%\Corelens Desktop AI`: the database (projects, the
  encrypted vault, the AI records), the log and discovery diagnostics;
- `%LOCALAPPDATA%\com.ritajit.corelens-desktop-ai`: the window's own
  storage;
- Windows Credential Manager, under *Corelens Desktop AI*: AI provider
  keys, and the vault's key only if that person ticked
  **Open by itself on this computer**.

The uninstaller's option to delete the application data removes the
window's storage only, not the database; a silent uninstall removes
neither. Delete those folders and entries to remove everything.

What Corelens contacts: the devices people point it at; the publisher's
update address, `updates.ritajit.com`, only when someone checks for
updates (the check at start is off until each person turns it on), and
GitHub, where the installer is downloaded from, only when someone installs
an update; and an AI provider, only once someone has set one up and uses
it.
Installing contacts `go.microsoft.com` only where WebView2 is missing.
