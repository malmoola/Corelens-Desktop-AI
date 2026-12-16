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

`diagnose_wireless_controller_wlac_c_wtp.txt` is the wireless controller's
list of the same two access points in the layout a FortiGate 60F on 7.6.8
prints it, the first entry a FortiAP 431F's and the second a 231F's, under
the site's names, serials, addresses and LLDP neighbours.
`diagnose_wireless_controller_wlac_d_sta.txt` is its station list in that
unit's layout, reduced to a few lines: the access points' own BSSIDs (the
`*` lines), a client the lease list also has, one only this list has, and
one on an access point the controller does not list.

`show_system_virtual_switch.txt`, `diagnose_netlink_aggregate_list.txt` and
`diagnose_netlink_aggregate_name_fortilink.txt` are that unit's hardware
switch and FortiLink aggregate as it printed them, the member's MAC
invented: which of its ports are one interface, and the aggregate's state.
