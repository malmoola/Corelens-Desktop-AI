//! UniFi switches: the collector's rows from [`corelens_discover::unifi`],
//! the one parser both engines read with. The readers, what each reply
//! holds and the capture they were written against are described there.

pub use corelens_discover::unifi::{info, lldp, mac_table, mca_dump, poe, system_cfg};

#[cfg(test)]
mod tests {
    use serde_json::json;

    /// A UniFi switch has a second MAC of its own, which its neighbours
    /// learn on the port facing it. `mca-dump` names it; the device's row
    /// did not carry it, so nothing could tell it from a host's.
    #[test]
    fn the_switch_s_second_mac_is_on_its_device_row() {
        let reply = r#"{
        "hostname": "ACC-SW-3",
        "mac": "02:5e:10:00:00:a8",
        "model_display": "USW-Lite-8-PoE",
        "serial": "025E100000A8",
        "service_mac": "02:5e:10:00:00:a9",
        "version": "7.6.11.17272"
}
"#;
        let rows = crate::readers::read("unifi_mca_dump", reply).unwrap();
        assert_eq!(
            rows,
            vec![json!({
                "_table": "device", "vendor": "Ubiquiti", "hostname": "ACC-SW-3",
                "model": "USW-Lite-8-PoE", "version": "7.6.11.17272",
                "serial": "025E100000A8", "base_mac": "02:5e:10:00:00:a8",
                "service_mac": "02:5e:10:00:00:a9",
            })]
        );
    }
}
