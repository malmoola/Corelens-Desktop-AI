# A FortiGate with a site behind it

The layouts of a FortiGate 60F on FortiOS 7.6.8 that manages a switch and
access points and holds a device list of two pages: the replies the classic
crawler reads after `get system status`. Every name, address, MAC and serial
is invented; the layouts are the device's own, tabs and column widths
included. The device list is as a session returns it once the question
between its pages has been answered: the question and its answer stay in the
text.

`get_hardware_nic.txt` is the list of NICs and `get_hardware_nic_<name>.txt`
the page of each, shortened to the lines both engines' reader was written
for: the heading and a tab before each name in the list, and on a page the
two address lines, which alone have no colon after the key.

`diagnose_vpn_tunnel_list.txt` is the tunnel list's layout from the same
unit, with an established SA's `SA:`, `life:`, `dec:` and `enc:` lines added
from Fortinet's documentation (the unit's tunnels were down when it was
captured). The keys in it are obviously invented patterns: it is what the
scrubs are proven against, that no SA key is ever kept or passed on.
