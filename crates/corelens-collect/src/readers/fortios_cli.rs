//! A FortiGate's configuration blocks read over SSH — `show firewall
//! policy`, `address`, `addrgrp`, `vip`, `ippool` — for a run that does not
//! read the FortiGate through its REST API.
//!
//! **Built from documentation**, not from a device: the block's layout
//! (`config firewall policy`, `edit 1`, `set srcaddr "a" "b"`, `next`,
//! `end`) is Fortinet's FortiOS CLI reference, and the shape each block is
//! turned into is the `/api/v2/cmdb/…` reply of its REST API reference.
//! The block becomes the reply the REST API gives for the same table and
//! is shaped by `api::fortios::rows_for`, the function that shapes that
//! reply, so a FortiGate read over SSH gives the rows it gives over REST.
//!
//! `show` prints only what differs from the default, where the REST reply
//! carries every attribute; the defaults the rows are read by (a policy's
//! action, state and NAT, an address's type and subnet, a VIP's type and
//! protocol, a pool's type) are put back from the CLI reference.

use serde_json::{Map, Value};

use crate::api::fortios::{cmdb_table, entry_key, list_entry_key, rows_for};

/// No reply from a device has been read by this yet.
pub fn verified_against_hardware() -> bool {
    false
}

/// One top-level `config` block: the REST path that answers the same
/// table, and its entries as that reply's `results`.
#[derive(Debug, Clone, PartialEq)]
pub struct Block {
    pub path: String,
    pub results: Vec<Value>,
}

/// The rows every block in `raw` gives, each shaped as its REST reply is.
/// A reply holding no `config` block, or one cut short before its `end`,
/// is an error rather than an empty table.
pub fn read(raw: &str) -> Result<Vec<Value>, String> {
    Ok(blocks(raw)?
        .into_iter()
        .flat_map(|b| rows_for(&b.path, &serde_json::json!({ "results": b.results })))
        .collect())
}

/// Every top-level `config` block in `raw`, in order.
pub fn blocks(raw: &str) -> Result<Vec<Block>, String> {
    let statements = statements(raw)?;
    let mut out = Vec::new();
    let mut i = 0;
    while i < statements.len() {
        let words = &statements[i];
        i += 1;
        if words.first().map(String::as_str) != Some("config") || words.len() < 2 {
            continue;
        }
        let path = rest_path(&words[1..]);
        let table = cmdb_table(&path).to_string();
        let results = match config(&statements, &mut i, &table)? {
            Value::Array(entries) => entries,
            // A block of settings with no entries (`config system global`).
            Value::Object(o) if !o.is_empty() => vec![Value::Object(o)],
            _ => Vec::new(),
        };
        out.push(Block { path, results });
    }
    if out.is_empty() {
        return Err("no FortiOS configuration block (`config …` … `end`) in the reply".into());
    }
    Ok(out)
}

/// `firewall policy` → `/api/v2/cmdb/firewall/policy`; a path of three
/// words joins the first two with a dot, as the REST API does
/// (`firewall service custom` → `firewall.service/custom`).
fn rest_path(words: &[String]) -> String {
    let (last, first) = words.split_last().expect("at least one word");
    if first.is_empty() {
        return format!("/api/v2/cmdb/{last}");
    }
    format!("/api/v2/cmdb/{}/{last}", first.join("."))
}

/// The body of a `config` block whose line has been read, up to its `end`:
/// its `edit` entries as a list, or its own settings as one object.
fn config(statements: &[Vec<String>], i: &mut usize, table: &str) -> Result<Value, String> {
    let mut entries = Vec::new();
    let mut own = Map::new();
    while *i < statements.len() {
        let words = &statements[*i];
        *i += 1;
        match words.first().map(String::as_str) {
            Some("end") => {
                if entries.is_empty() && !own.is_empty() {
                    defaults(table, &mut own);
                    return Ok(Value::Object(own));
                }
                return Ok(Value::Array(entries));
            }
            Some("edit") => {
                let name = words.get(1).cloned().unwrap_or_default();
                entries.push(Value::Object(entry(statements, i, table, &name)?));
            }
            Some("set") => set(&mut own, table, words),
            Some("config") if words.len() >= 2 => {
                let attr = words[words.len() - 1].clone();
                let nested = config(statements, i, &format!("{table}/{attr}"))?;
                own.insert(attr, nested);
            }
            _ => {}
        }
    }
    Err(format!(
        "the `config` block for {table} has no `end`: the reply was cut short"
    ))
}

/// One `edit <name>` entry up to its `next`.
fn entry(
    statements: &[Vec<String>],
    i: &mut usize,
    table: &str,
    name: &str,
) -> Result<Map<String, Value>, String> {
    let mut obj = Map::new();
    let key = if table.matches('/').count() > 1 {
        // An entry of a table inside an entry (a VIP's real servers): by
        // number where it is numbered, otherwise by name.
        if name.parse::<u64>().is_ok() {
            "id"
        } else {
            "name"
        }
    } else {
        entry_key(table)
    };
    obj.insert(key.into(), name_value(key, name));
    // The REST reply names every entry twice, the second time as its `q_origin_key`.
    obj.insert("q_origin_key".into(), name_value(key, name));
    while *i < statements.len() {
        let words = &statements[*i];
        *i += 1;
        match words.first().map(String::as_str) {
            Some("next") => {
                defaults(table, &mut obj);
                return Ok(obj);
            }
            // An entry the block ends without its `next`.
            Some("end") => {
                *i -= 1;
                defaults(table, &mut obj);
                return Ok(obj);
            }
            Some("set") => set(&mut obj, table, words),
            Some("config") if words.len() >= 2 => {
                let attr = words[words.len() - 1].clone();
                let nested = config(statements, i, &format!("{table}/{attr}"))?;
                obj.insert(attr, nested);
            }
            _ => {}
        }
    }
    Err(format!(
        "the entry {name:?} of {table} has no `next`: the reply was cut short"
    ))
}

/// An entry's name as the REST reply writes it: a policy's number as a number.
fn name_value(key: &str, name: &str) -> Value {
    if key == "policyid" || key == "id" {
        if let Ok(n) = name.parse::<u64>() {
            return Value::from(n);
        }
    }
    Value::from(name)
}

/// `set <attr> <words…>`: a list attribute as its entries, each with the
/// `q_origin_key` the REST reply gives every entry; any other as its words
/// joined by a space, as the REST reply writes `subnet` or `allowaccess`.
fn set(obj: &mut Map<String, Value>, table: &str, words: &[String]) {
    let Some(attr) = words.get(1) else { return };
    let values = &words[2..];
    let value = match list_entry_key(table, attr) {
        Some(k) => Value::Array(
            values
                .iter()
                .map(|v| {
                    let item = if k == "id" {
                        v.parse::<u64>()
                            .map(Value::from)
                            .unwrap_or_else(|_| Value::from(v.as_str()))
                    } else {
                        Value::from(v.as_str())
                    };
                    let mut e = Map::new();
                    e.insert(k.into(), item.clone());
                    e.insert("q_origin_key".into(), item);
                    Value::Object(e)
                })
                .collect(),
        ),
        None => Value::from(values.join(" ")),
    };
    obj.insert(attr.clone(), value);
}

/// What `show` leaves out because it is the default, where the rows are
/// read by it. Defaults from Fortinet's CLI reference.
fn defaults(table: &str, obj: &mut Map<String, Value>) {
    let mut put = |k: &str, v: &str| {
        obj.entry(k.to_string()).or_insert_with(|| Value::from(v));
    };
    match table {
        "firewall/policy" => {
            put("action", "deny");
            put("status", "enable");
            put("nat", "disable");
        }
        "firewall/address" => {
            put("type", "ipmask");
            if obj.get("type").and_then(Value::as_str) == Some("ipmask") {
                obj.entry("subnet".to_string())
                    .or_insert_with(|| Value::from("0.0.0.0 0.0.0.0"));
            }
        }
        "firewall/vip" => {
            put("type", "static-nat");
            if obj.get("portforward").and_then(Value::as_str) == Some("enable") {
                obj.entry("protocol".to_string())
                    .or_insert_with(|| Value::from("tcp"));
            }
        }
        "firewall/ippool" => put("type", "overload"),
        _ => {}
    }
}

/// The reply as statements, each a list of words: a quoted word may hold
/// spaces and run over several lines (a comment), and `\"` and `\\` in it
/// are a quote and a backslash. Lines before the first `config` (an
/// echoed command, a prompt) are statements too and are passed over.
fn statements(raw: &str) -> Result<Vec<Vec<String>>, String> {
    let mut out = Vec::new();
    let mut words: Vec<String> = Vec::new();
    let mut word = String::new();
    let mut in_word = false;
    let mut quoted = false;
    let mut chars = raw.chars();
    while let Some(c) = chars.next() {
        match c {
            '\\' => {
                if let Some(n) = chars.next() {
                    word.push(n);
                    in_word = true;
                }
            }
            '"' => {
                quoted = !quoted;
                in_word = true;
            }
            '\r' if !quoted => {}
            '\n' if !quoted => {
                if in_word {
                    words.push(std::mem::take(&mut word));
                    in_word = false;
                }
                if !words.is_empty() {
                    out.push(std::mem::take(&mut words));
                }
            }
            c if c.is_whitespace() && !quoted => {
                if in_word {
                    words.push(std::mem::take(&mut word));
                    in_word = false;
                }
            }
            c => {
                word.push(c);
                in_word = true;
            }
        }
    }
    if quoted {
        return Err("a quoted value is not closed: the reply was cut short".into());
    }
    if in_word {
        words.push(word);
    }
    if !words.is_empty() {
        out.push(words);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn same(cli: &str, path: &str, rest: Value) {
        let from_cli = read(cli).unwrap();
        let from_rest = rows_for(path, &rest);
        assert_eq!(from_cli, from_rest, "the CLI's rows are the REST reply's");
    }

    /// A port forward and a static NAT VIP, as the REST reply writes them:
    /// the outside address, the inside ranges, the interface, and the
    /// protocol `show` leaves out because it is the default.
    #[test]
    fn a_vip_reads_as_the_rest_reply_does() {
        let cli = "config firewall vip\n    edit \"WEB-IN\"\n        set extip 203.0.113.10\n        set mappedip \"192.0.2.10\"\n        set extintf \"wan1\"\n        set portforward enable\n        set extport 443\n        set mappedport 443\n    next\n    edit \"MAIL-NAT\"\n        set extip 203.0.113.11\n        set mappedip \"192.0.2.20-192.0.2.21\"\n        set extintf \"any\"\n    next\nend\n";
        let rest = json!({"results": [
            {"name": "WEB-IN", "q_origin_key": "WEB-IN", "extip": "203.0.113.10", "mappedip": [{"range": "192.0.2.10", "q_origin_key": "192.0.2.10"}], "extintf": "wan1", "portforward": "enable", "extport": "443", "mappedport": "443", "type": "static-nat", "protocol": "tcp"},
            {"name": "MAIL-NAT", "q_origin_key": "MAIL-NAT", "extip": "203.0.113.11", "mappedip": [{"range": "192.0.2.20-192.0.2.21", "q_origin_key": "192.0.2.20-192.0.2.21"}], "extintf": "any", "type": "static-nat"}
        ]});
        same(cli, "/api/v2/cmdb/firewall/vip", rest);
        let rows = read(cli).unwrap();
        assert_eq!(
            rows[0],
            json!({"seq": "WEB-IN", "type": "vip static-nat", "orig_dst": "203.0.113.10", "trans_dst": "192.0.2.10", "in_zone_if": "wan1", "service": "tcp/443"})
        );
        assert_eq!(rows[1].get("in_zone_if"), None, "any interface is no limit");
    }

    /// The SD-WAN block has no entries of its own, only tables in it. Its
    /// zones hold the members, which are in `virtual-wan-link` where `show`
    /// names no other, and carry the members' gateways and the rules that
    /// are on with the two settings that change when one is asked.
    #[test]
    fn an_sdwan_configuration_reads_as_its_zones_members_and_rules() {
        let cli = "config system sdwan\n    set status enable\n    config zone\n        edit \"virtual-wan-link\"\n        next\n        edit \"overlay\"\n        next\n    end\n    config members\n        edit 1\n            set interface \"wan1\"\n            set gateway 198.51.100.1\n        next\n        edit 2\n            set interface \"HQ-VPN\"\n            set zone \"overlay\"\n        next\n    end\n    config service\n        edit 1\n            set name \"Internet\"\n            set mode sla\n            set dst \"all\"\n            set default enable\n            set priority-members 1 2\n        next\n        edit 2\n            set name \"Off\"\n            set status disable\n        next\n    end\nend\n";
        let rows = read(cli).unwrap();
        let members = json!({"wan1": "198.51.100.1", "HQ-VPN": ""});
        let rules = json!([{"id": "1", "name": "Internet", "mode": "sla", "default": "enable"}]);
        assert_eq!(
            rows,
            vec![
                json!({"name": "overlay", "interfaces": "HQ-VPN", "sdwan_members": members, "sdwan_rules": rules}),
                json!({"name": "virtual-wan-link", "interfaces": "wan1", "sdwan_members": members, "sdwan_rules": rules}),
            ]
        );
        let off = cli.replace(
            "    set status enable\n    config zone",
            "    set status disable\n    config zone",
        );
        assert!(
            read(&off).unwrap().is_empty(),
            "SD-WAN that is off has no zone in use"
        );
    }

    /// Every kind of address the path model reads: a subnet, a range, an
    /// FQDN, a MAC and `all`, which `show` prints with nothing set.
    #[test]
    fn addresses_of_every_kind_read_as_the_rest_reply_does() {
        let cli = "config firewall address\n    edit \"NET-A\"\n        set subnet 192.0.2.0 255.255.255.0\n    next\n    edit \"RANGE-B\"\n        set type iprange\n        set start-ip 192.0.2.50\n        set end-ip 192.0.2.60\n    next\n    edit \"PORTAL\"\n        set type fqdn\n        set fqdn \"portal.example.net\"\n    next\n    edit \"PRINTER\"\n        set type mac\n        set macaddr \"00:00:5E:00:53:01\"\n    next\n    edit \"all\"\n    next\nend\n";
        let rest = json!({"results": [
            {"name": "NET-A", "q_origin_key": "NET-A", "type": "ipmask", "subnet": "192.0.2.0 255.255.255.0"},
            {"name": "RANGE-B", "q_origin_key": "RANGE-B", "type": "iprange", "start-ip": "192.0.2.50", "end-ip": "192.0.2.60"},
            {"name": "PORTAL", "q_origin_key": "PORTAL", "type": "fqdn", "fqdn": "portal.example.net"},
            {"name": "PRINTER", "q_origin_key": "PRINTER", "type": "mac", "macaddr": [{"macaddr": "00:00:5E:00:53:01", "q_origin_key": "00:00:5E:00:53:01"}]},
            {"name": "all", "q_origin_key": "all", "type": "ipmask", "subnet": "0.0.0.0 0.0.0.0"}
        ]});
        same(cli, "/api/v2/cmdb/firewall/address", rest);
        let rows = read(cli).unwrap();
        assert_eq!(
            rows[3]["member"], "mac:00:00:5e:00:53:01",
            "a MAC object is decided by the source's MAC"
        );
    }

    /// A pool and a group; a policy whose action, state and NAT are the
    /// defaults, so `show` prints none of them; and one turned off, with a
    /// comment over two lines and a name holding a quote.
    #[test]
    fn pools_groups_and_policies_read_as_the_rest_reply_does() {
        same(
            "config firewall ippool\n    edit \"POOL-1\"\n        set startip 203.0.113.20\n        set endip 203.0.113.21\n    next\nend\n",
            "/api/v2/cmdb/firewall/ippool",
            json!({"results": [{"name": "POOL-1", "q_origin_key": "POOL-1", "startip": "203.0.113.20", "endip": "203.0.113.21", "type": "overload"}]}),
        );
        same(
            "config firewall addrgrp\n    edit \"GRP\"\n        set member \"NET-A\" \"RANGE-B\"\n    next\nend\n",
            "/api/v2/cmdb/firewall/addrgrp",
            json!({"results": [{"name": "GRP", "q_origin_key": "GRP", "member": [{"name": "NET-A", "q_origin_key": "NET-A"}, {"name": "RANGE-B", "q_origin_key": "RANGE-B"}]}]}),
        );
        let cli = "config firewall policy\n    edit 7\n        set name \"block \\\"guest\\\"\"\n        set srcintf \"lan\"\n        set dstintf \"wan1\"\n        set srcaddr \"all\"\n        set dstaddr \"all\"\n        set schedule \"always\"\n        set service \"ALL\"\n    next\n    edit 8\n        set status disable\n        set srcintf \"lan\"\n        set dstintf \"wan1\"\n        set action accept\n        set srcaddr \"NET-A\"\n        set dstaddr \"all\"\n        set schedule \"always\"\n        set service \"HTTPS\" \"DNS\"\n        set comments \"first line\nsecond line\"\n        set nat enable\n        set poolname \"POOL-1\"\n    next\nend\n";
        let entry = |n: &str| json!({"name": n, "q_origin_key": n});
        same(
            cli,
            "/api/v2/cmdb/firewall/policy",
            json!({"results": [
                {"policyid": 7, "q_origin_key": 7, "name": "block \"guest\"", "srcintf": [entry("lan")], "dstintf": [entry("wan1")], "srcaddr": [entry("all")], "dstaddr": [entry("all")], "schedule": "always", "service": [entry("ALL")], "action": "deny", "status": "enable", "nat": "disable"},
                {"policyid": 8, "q_origin_key": 8, "status": "disable", "srcintf": [entry("lan")], "dstintf": [entry("wan1")], "action": "accept", "srcaddr": [entry("NET-A")], "dstaddr": [entry("all")], "schedule": "always", "service": [entry("HTTPS"), entry("DNS")], "comments": "first line\nsecond line", "nat": "enable", "poolname": [entry("POOL-1")]}
            ]}),
        );
        let n = crate::tables::normalise("fw_policy", &read(cli).unwrap()[1]);
        let col = |c: &str| n.columns.get(c).map(String::as_str);
        assert_eq!(
            (
                col("seq"),
                col("action"),
                col("enabled"),
                col("services"),
                col("nat"),
                col("pool")
            ),
            (
                Some("8"),
                Some("accept"),
                Some("disable"),
                Some("HTTPS, DNS"),
                Some("enable"),
                Some("POOL-1")
            )
        );
    }

    /// A VDOM's block with the command echoed before it; an empty table;
    /// and replies that are not a block, or are cut short, are errors
    /// rather than a table with nothing in it.
    #[test]
    fn an_empty_table_is_empty_and_a_reply_that_is_no_block_is_an_error() {
        assert_eq!(
            read("FGT-1 (root) # show firewall vip\nconfig firewall vip\nend\n").unwrap(),
            Vec::<Value>::new()
        );
        assert!(read("").is_err());
        assert!(read("Command fail. Return code -61\n").is_err());
        assert!(
            read("config firewall policy\n    edit 1\n        set name \"x\"\n").is_err(),
            "no next and no end"
        );
        assert!(
            read("config firewall policy\n    edit 1\n        set name \"x\n").is_err(),
            "a quote left open"
        );
    }

    /// A VIP's real servers are a table inside the entry, kept as the REST
    /// reply keeps them, and a later entry is still read.
    #[test]
    fn a_table_inside_an_entry_is_kept_and_the_next_entry_read() {
        let cli = "config firewall vip\n    edit \"LB\"\n        set type server-load-balance\n        set extip 203.0.113.30\n        set extintf \"wan1\"\n        set server-type http\n        set extport 80\n        config realservers\n            edit 1\n                set ip 192.0.2.31\n                set port 80\n            next\n        end\n    next\n    edit \"NAT-2\"\n        set extip 203.0.113.32\n        set mappedip \"192.0.2.32\"\n    next\nend\n";
        let b = blocks(cli).unwrap();
        assert_eq!(b.len(), 1);
        assert_eq!(b[0].path, "/api/v2/cmdb/firewall/vip");
        assert_eq!(
            b[0].results[0]["realservers"],
            json!([{"id": 1, "q_origin_key": 1, "ip": "192.0.2.31", "port": "80"}])
        );
        assert_eq!(b[0].results[1]["name"], "NAT-2");
    }

    /// Several blocks in one text are each read under their own table; a
    /// three-word table is named as the REST API names it.
    #[test]
    fn several_blocks_each_keep_their_table() {
        let b = blocks("config firewall address\n    edit \"A\"\n        set subnet 192.0.2.1 255.255.255.255\n    next\nend\nconfig firewall service custom\n    edit \"TCP-8443\"\n        set tcp-portrange 8443\n    next\nend\n").unwrap();
        assert_eq!(
            b.iter().map(|b| b.path.as_str()).collect::<Vec<_>>(),
            [
                "/api/v2/cmdb/firewall/address",
                "/api/v2/cmdb/firewall.service/custom"
            ]
        );
        assert_eq!(
            b[1].results[0],
            json!({"name": "TCP-8443", "q_origin_key": "TCP-8443", "tcp-portrange": "8443"})
        );
        assert!(!verified_against_hardware());
    }
}
