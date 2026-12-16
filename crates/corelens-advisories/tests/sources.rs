//! The advisory sources without the network: the platform table, version
//! reading and comparison, each source's parser on an answer shaped like
//! its documented example (invented ids and values), and what a request
//! may carry about a device.

use corelens_advisories::{
    check, cisco, identify, kev, nvd, paloalto, plan, platforms, version, Cache, Credentials,
    DeviceIn, Enabled, SourceId,
};
use serde_json::json;
use std::cmp::Ordering;

fn device(key: &str, label: &str, vendor: &str, model: &str, software: &str) -> DeviceIn {
    DeviceIn {
        key: key.into(),
        label: label.into(),
        vendor: vendor.into(),
        model: model.into(),
        software: software.into(),
        platform: None,
        version: None,
    }
}

fn all_on() -> Enabled {
    Enabled {
        cisco: true,
        cisco_credentials: true,
        nvd: true,
        kev: true,
        paloalto: true,
    }
}

#[test]
fn each_platform_is_found_by_its_aliases_and_by_what_the_device_says() {
    // Every alias names its own row, and no alias is claimed by two rows.
    let mut seen = std::collections::BTreeMap::new();
    for p in platforms::PLATFORMS {
        for a in p.aliases.iter().chain(std::iter::once(&p.id)) {
            if let Some(was) = seen.insert(*a, p.id) {
                assert_eq!(was, p.id, "{a} is claimed by {was} and {}", p.id);
            }
            let found = platforms::identify(Some(a), "", "", "", None).expect(a);
            assert_eq!(found.id, p.id, "{a}");
        }
        // A platform an online source checks names that source's naming.
        if let Some(prefix) = p.nvd {
            assert!(prefix.starts_with("cpe:2.3:"), "{prefix}");
            assert_eq!(prefix.split(':').count(), 5, "{prefix}");
        }
    }
    // Only PAN-OS goes to Palo Alto's own advisories.
    let pa: Vec<&str> = platforms::PLATFORMS
        .iter()
        .filter(|p| p.paloalto)
        .map(|p| p.id)
        .collect();
    assert_eq!(pa, ["panos"]);

    // Cisco's IOS name covers IOS XE; the version's numbering tells them apart.
    let xe = platforms::identify(Some("cisco_ios"), "", "", "", Some("17.9.4a")).unwrap();
    assert_eq!(xe.id, "cisco_xe");
    let ios = platforms::identify(Some("cisco_ios"), "", "", "", Some("15.2(4)M7")).unwrap();
    assert_eq!(ios.id, "cisco_ios");

    // From the vendor, model and software words when no name is given.
    let by_words = |vendor: &str, model: &str, software: &str| {
        platforms::identify(None, vendor, model, software, None).map(|p| p.id)
    };
    assert_eq!(
        by_words(
            "Cisco",
            "ASA5516-X",
            "Cisco Adaptive Security Appliance Software"
        ),
        Some("cisco_asa")
    );
    assert_eq!(by_words("Fortinet", "FG-100F", ""), Some("fortios"));
    assert_eq!(by_words("Juniper Networks", "EX4300", ""), Some("junos"));
    assert_eq!(by_words("", "", "Cisco NX-OS Software"), Some("cisco_nxos"));
    assert_eq!(by_words("Example Vendor", "Box 1", "Example OS"), None);
}

#[test]
fn the_openvuln_platform_alias_comes_from_the_model_where_it_says() {
    assert_eq!(
        cisco::platform_alias("nxos", "N9K-C93180YC-EX"),
        Some("NEXUS9000")
    );
    assert_eq!(
        cisco::platform_alias("nxos", "N7K-C7010"),
        Some("NEXUS7000")
    );
    assert_eq!(cisco::platform_alias("asa", "ASA5516-X"), Some("ASA5500X"));
    assert_eq!(cisco::platform_alias("asa", "ASAv"), Some("ASAV"));
    assert_eq!(cisco::platform_alias("ftd", "FPR-2130"), Some("FPR2100"));
    assert_eq!(cisco::platform_alias("ftd", "FPR-3110"), Some("FWL3100"));
    // A model that names no known family, or an OS type that takes none.
    assert_eq!(cisco::platform_alias("nxos", "unknown"), None);
    assert_eq!(cisco::platform_alias("iosxe", "C9300-48P"), None);
}

#[test]
fn versions_are_read_whole_and_compared_part_by_part() {
    assert_eq!(version::clean("v7.4.2,").as_deref(), Some("7.4.2"));
    assert_eq!(version::clean("9.3(10)").as_deref(), Some("9.3(10)"));
    assert_eq!(version::clean("(17.9.4a)").as_deref(), Some("17.9.4a"));
    assert_eq!(version::clean("15.2(4)M7").as_deref(), Some("15.2(4)M7"));
    assert_eq!(version::clean("latest"), None);
    // Nothing that could change a request gets through.
    assert_eq!(version::clean("7.4.2&x=1"), None);
    assert_eq!(version::clean("7.4.2/../a"), None);

    assert_eq!(
        version::from_text("Cisco IOS XE Software, Version 17.09.04a").as_deref(),
        Some("17.09.04a")
    );
    assert_eq!(
        version::from_text("FL.10.06.0001").as_deref(),
        Some("10.06.0001")
    );
    assert_eq!(version::from_text("no version here"), None);

    assert!(version::is_ios_xe("17.9.4"));
    assert!(!version::is_ios_xe("15.2(4)M7"));

    assert_eq!(version::compare("7.4.2", "7.4.10"), Ordering::Less);
    assert_eq!(version::compare("10.2", "10.2.1"), Ordering::Less);
    assert_eq!(version::compare("17.9.4a", "17.9.4"), Ordering::Greater);
    assert_eq!(version::compare("10.2.9-h1", "10.2.9"), Ordering::Greater);
    assert_eq!(
        version::compare("21.4R3-S5", "21.4R3-S4"),
        Ordering::Greater
    );
    assert_eq!(version::compare("7.4.2", "7.4.2"), Ordering::Equal);
}

#[test]
fn a_cisco_openvuln_answer_becomes_advisories_whichever_way_it_spells_its_fields() {
    // Shaped on the openVuln API's documented answer; ids and values invented.
    let answer = json!({"advisories": [
        {
            "advisoryId": "cisco-sa-example-one",
            "advisoryTitle": "Example IOS XE web interface flaw",
            "cves": ["CVE-2099-10001", "NA"],
            "cvssBaseScore": "8.6",
            "sir": "High",
            "firstFixed": ["17.9.5", "17.12.2"],
            "publicationUrl": "https://sec.cloudapps.cisco.com/security/center/content/CiscoSecurityAdvisory/cisco-sa-example-one"
        },
        {
            "advisoryId": "cisco-sa-example-two",
            "cves": "CVE-2099-10002",
            "cvssBaseScore": 9.1,
            "sir": "NA",
            "firstFixed": "17.9.6, 17.12.3",
            "publicationUrl": "http://not-https.example/advisory"
        },
        {"advisoryTitle": "no id, not an advisory"}
    ]});
    let got = cisco::parse(&answer);
    assert_eq!(got.len(), 2);
    assert_eq!(got[0].id, "cisco-sa-example-one");
    assert_eq!(got[0].cves, ["CVE-2099-10001"]);
    assert_eq!(got[0].severity, "High");
    assert_eq!(got[0].cvss, Some(8.6));
    assert_eq!(got[0].fixed, ["17.9.5", "17.12.2"]);
    assert_eq!(got[0].source, SourceId::CiscoPsirt);
    // A list sent as one string, a score as a number, a severity left out:
    // the severity comes from the score, and a link that is not HTTPS is
    // replaced by Cisco's own page for the id.
    assert_eq!(got[1].cves, ["CVE-2099-10002"]);
    assert_eq!(got[1].severity, "Critical");
    assert_eq!(got[1].fixed, ["17.9.6", "17.12.3"]);
    assert!(got[1].url.starts_with("https://sec.cloudapps.cisco.com/"));
    assert!(got[1].url.ends_with("cisco-sa-example-two"));
    assert!(cisco::parse(&json!({"errorCode": "NO_DATA_FOUND"})).is_empty());
}

#[test]
fn an_nvd_answer_names_the_fix_of_the_range_the_version_is_in() {
    // Shaped on NVD's CVE API 2.0 documented answer; the CVE is invented.
    let answer = json!({
        "totalResults": 1,
        "vulnerabilities": [{"cve": {
            "id": "CVE-2099-20001",
            "cisaExploitAdd": "2099-01-15",
            "descriptions": [
                {"lang": "es", "value": "Descripcion"},
                {"lang": "en", "value": "An example heap overflow in the SSL VPN."}
            ],
            "metrics": {"cvssMetricV31": [
                {"type": "Secondary", "cvssData": {"baseScore": 7.0, "baseSeverity": "HIGH"}},
                {"type": "Primary", "cvssData": {"baseScore": 9.8, "baseSeverity": "CRITICAL"}}
            ]},
            "references": [
                {"url": "https://example.invalid/blog", "tags": ["Third Party Advisory"]},
                {"url": "https://vendor.example.invalid/psirt/EX-99-001", "tags": ["Vendor Advisory"]}
            ],
            "configurations": [{"nodes": [{"cpeMatch": [
                {"vulnerable": true, "criteria": "cpe:2.3:o:fortinet:fortios:*:*:*:*:*:*:*:*",
                 "versionStartIncluding": "7.4.0", "versionEndExcluding": "7.4.3"},
                {"vulnerable": true, "criteria": "cpe:2.3:o:fortinet:fortios:*:*:*:*:*:*:*:*",
                 "versionStartIncluding": "7.2.0", "versionEndExcluding": "7.2.7"},
                {"vulnerable": true, "criteria": "cpe:2.3:o:other:product:*:*:*:*:*:*:*:*",
                 "versionEndExcluding": "99.0"},
                {"vulnerable": false, "criteria": "cpe:2.3:o:fortinet:fortios:*:*:*:*:*:*:*:*",
                 "versionEndExcluding": "8.0"}
            ]}]}]
        }}]
    });
    let got = nvd::parse(&answer, "cpe:2.3:o:fortinet:fortios", "7.4.2");
    assert_eq!(got.len(), 1);
    let a = &got[0];
    assert_eq!(a.id, "CVE-2099-20001");
    assert_eq!(a.cves, ["CVE-2099-20001"]);
    assert_eq!(a.title, "An example heap overflow in the SSL VPN.");
    // The primary source's score.
    assert_eq!((a.cvss, a.severity.as_str()), (Some(9.8), "Critical"));
    assert_eq!(a.url, "https://vendor.example.invalid/psirt/EX-99-001");
    assert!(a.exploited, "listed by CISA in NVD's own record");
    // Only the range of this product that takes in 7.4.2.
    assert_eq!(a.fixed, ["7.4.3"]);
    let other_train = nvd::parse(&answer, "cpe:2.3:o:fortinet:fortios", "7.2.5");
    assert_eq!(other_train[0].fixed, ["7.2.7"]);

    // A CPE writes parentheses escaped and Junos's release letter apart.
    assert_eq!(nvd::cpe_version("cisco_ios", "15.2(4)M7"), "15.2\\(4\\)m7");
    assert_eq!(nvd::cpe_version("junos", "21.4R3-S5"), "21.4:r3-s5");
    assert_eq!(nvd::cpe_version("fortios", "7.4.2"), "7.4.2");
}

#[test]
fn a_palo_alto_answer_becomes_advisories_as_a_list_or_under_data() {
    // Shaped on the security advisories site's JSON; ids invented.
    let one = json!({
        "ID": "CVE-2099-30001",
        "title": "Example GlobalProtect flaw",
        "baseScore": "8.2",
        "baseSeverity": "HIGH",
        "affected": ["< 11.1.2-h3"],
        "fixed": [">= 11.1.2-h3"]
    });
    let two =
        json!({"ID": "PAN-SA-2099-0001", "title": "Informational", "severity": "informational"});
    for answer in [json!([one, two]), json!({"data": [one, two]})] {
        let got = paloalto::parse(&answer);
        assert_eq!(got.len(), 2);
        assert_eq!(got[0].cves, ["CVE-2099-30001"]);
        assert_eq!((got[0].severity.as_str(), got[0].cvss), ("High", Some(8.2)));
        assert_eq!(got[0].affected.as_deref(), Some("< 11.1.2-h3"));
        assert_eq!(got[0].fixed, [">= 11.1.2-h3"]);
        assert_eq!(
            got[0].url,
            "https://security.paloaltonetworks.com/CVE-2099-30001"
        );
        // A vendor id is not a CVE.
        assert!(got[1].cves.is_empty());
        assert_eq!(got[1].severity, "Low");
    }
}

#[test]
fn the_exploited_list_is_its_cve_ids() {
    // Shaped on CISA's KEV JSON feed; the CVEs are invented.
    let feed = json!({
        "title": "Known Exploited Vulnerabilities Catalog",
        "count": 2,
        "vulnerabilities": [
            {"cveID": "CVE-2099-0001", "vendorProject": "Example"},
            {"cveID": " CVE-2099-0002 "},
            {"vendorProject": "no id"}
        ]
    });
    let set = kev::parse(&feed);
    assert_eq!(
        set.into_iter().collect::<Vec<_>>(),
        ["CVE-2099-0001", "CVE-2099-0002"]
    );
    // The download carries nothing about any device.
    let d = kev::download();
    assert_eq!(d.host, kev::HOST);
    assert!(!d.sent.contains('?'), "{}", d.sent);
}

#[test]
fn a_request_carries_the_platform_model_and_version_and_nothing_else() {
    let devices = [
        device(
            "key-unique-7731",
            "CORE-SW-NAMED-ONE",
            "Cisco",
            "N9K-C93180YC-EX",
            "Cisco Nexus Operating System (NX-OS) Software version 9.3(10) mgmt 192.0.2.10 host core-sw-named-one.example.net serial FDO00000000",
        ),
        device(
            "key-unique-7732",
            "EDGE-FW-NAMED-TWO",
            "Palo Alto Networks",
            "PA-3220",
            "PAN-OS sw-version: 11.1.2 at 198.51.100.20",
        ),
    ];
    let p = plan(&devices, all_on());
    assert!(p.is_online());
    let forbidden = [
        "key-unique",
        "NAMED",
        "named",
        "192.0.2",
        "198.51.100",
        "example.net",
        "FDO0",
        "PA-3220",
    ];
    for r in &p.requests {
        for f in forbidden {
            assert!(!r.sent.contains(f), "{f} in {}", r.sent);
            assert!(!r.host.contains(f), "{f} in {}", r.host);
        }
        // The query's values are the platform, the version and a model alias.
        let query = r.sent.split_once('?').map(|(_, q)| q).unwrap_or("");
        for kv in query.split('&') {
            let (k, _) = kv.split_once('=').expect(kv);
            assert!(
                ["version", "platformAlias", "virtualMatchString", "product"].contains(&k),
                "{k} in {}",
                r.sent
            );
        }
    }
    let by = |s: SourceId| {
        p.requests
            .iter()
            .filter(|r| r.source == s)
            .collect::<Vec<_>>()
    };
    let c = by(SourceId::CiscoPsirt);
    assert_eq!(c.len(), 1);
    assert_eq!(c[0].host, cisco::API_HOST);
    assert_eq!(
        c[0].sent,
        "/security/advisories/v2/OSType/nxos?version=9.3%2810%29&platformAlias=NEXUS9000"
    );
    assert_eq!(c[0].model.as_deref(), Some("NEXUS9000"));
    let n = by(SourceId::Nvd);
    assert_eq!(n.len(), 2);
    assert!(n.iter().all(|r| r.host == nvd::HOST));
    let pa = by(SourceId::PaloAlto);
    assert_eq!(pa.len(), 1);
    assert_eq!(pa[0].host, paloalto::HOST);
    assert_eq!(pa[0].sent, "/json?product=PAN-OS&version=PAN-OS%2011.1.2");
    assert_eq!(p.downloads, [kev::download()]);
    // The identified version is the device's own, read from its words.
    assert_eq!(identify(&devices[0]).unwrap().version, "9.3(10)");
}

#[test]
fn a_source_that_is_off_or_has_no_credentials_asks_nothing() {
    let d = [device(
        "k",
        "L",
        "Cisco",
        "C9300-48P",
        "Cisco IOS XE Software, Version 17.9.4a",
    )];
    let off = plan(&d, Enabled::default());
    assert!(!off.is_online());
    let no_creds = plan(
        &d,
        Enabled {
            cisco: true,
            ..Enabled::default()
        },
    );
    assert!(no_creds.requests.is_empty());
    assert!(no_creds.devices[0]
        .unchecked
        .iter()
        .any(|u| u.source == Some(SourceId::CiscoPsirt) && u.reason == "noCredentials"));
    // No version known: nothing to ask, nothing downloaded.
    let unknown = plan(
        &[device("k", "L", "Cisco", "C9300-48P", "Cisco IOS XE")],
        all_on(),
    );
    assert!(!unknown.is_online());
    assert_eq!(unknown.devices[0].unchecked[0].reason, "noVersion");
}

#[tokio::test]
async fn a_check_without_approval_sends_nothing() {
    let d = [device(
        "k",
        "L",
        "Fortinet",
        "FG-100F",
        "FortiOS v7.4.2,build2571",
    )];
    let (results, sent) = check(
        &d,
        all_on(),
        &[],
        &[],
        &Credentials::default(),
        &Cache::default(),
        &|r| panic!("nothing is asked without approval: {r:?}"),
    )
    .await;
    assert!(sent.requests.is_empty() && sent.downloads.is_empty());
    assert!(results[0]
        .unchecked
        .iter()
        .any(|u| u.source == Some(SourceId::Nvd) && u.reason == "notApproved"));
    // The built-in list is always looked at, offline.
    assert!(results[0].checked.contains(&SourceId::Builtin));
}
