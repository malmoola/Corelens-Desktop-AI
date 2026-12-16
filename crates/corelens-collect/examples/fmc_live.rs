//! Drives the FMC reads and one FMC change against a real on-premises FMC,
//! to see what it answers. A lab harness: kept.
//!
//!     FMC_USER=… FMC_PASSWORD=… cargo run -p corelens-collect --example fmc_live -- \
//!         fmc.example.net:443 [--raw DIR] [--get PATH]… \
//!         [--change DEVICE --iface NAME]
//!
//! The password comes from the environment, never from an argument. The
//! certificate is learned on a request that carries no credentials and is
//! pinned for everything after it, the way the app pins `tls:<host>`.
//! There is exactly one sign-in per run, and it is never tried again: a
//! refused password stops the run.
//!
//! Without `--change` it only reads: every read `fmc_troubleshoot` and the
//! collection's `fmc::device_policy` offer, for every managed device, with
//! the rows printed. `--raw DIR` also writes each listing's raw answer
//! there. Each `--get PATH` (under the domain, or a whole `/api/...` path)
//! prints one raw answer instead, or writes it to `--raw DIR`.
//!
//! `--change DEVICE --iface NAME` makes one reversible change the way an
//! approved Diagnose fix does: the interface's state is read and kept, its
//! description is set to a marker with a PUT of the whole object,
//! `deploy_check` is asked for the FMC's name for the device and what
//! waits on it (printed with the FMC's own `policyStatusList`), and only
//! where the name is the one asked for is the device deployed to and the
//! task followed, the object is read back,
//! then the state before is put back and deployed again, and the object is
//! compared with the state before. Where the first deployment does not go
//! through (the FMC's warnings, a failure), the state before is put back
//! and nothing more is deployed. It refuses to start when the device
//! already has something waiting to deploy, so nobody else's change goes
//! out with it.

use std::path::PathBuf;
use std::time::Duration;

use corelens_collect::api::fmc_troubleshoot::{Flow, Fmc};
use corelens_collect::api::fmc_write::{self, Approved, Auth, Method};
use corelens_collect::api::{fmc, ApiClient, PinPolicy};
use serde_json::{json, Value};

const MARKER: &str = "corelens live test - safe to remove";

fn usage() -> ! {
    eprintln!("usage: fmc_live HOST[:PORT] [--raw DIR] [--get PATH]... [--change DEVICE --iface NAME]  (FMC_USER, FMC_PASSWORD in the environment)");
    std::process::exit(2)
}

fn show(title: &str, r: Result<Vec<Value>, impl std::fmt::Display>) -> Vec<Value> {
    match r {
        Ok(rows) => {
            println!("== {title}: {} row(s)", rows.len());
            for row in &rows {
                println!("   {row}");
            }
            rows
        }
        Err(e) => {
            println!("== {title}: ERROR {e}");
            Vec::new()
        }
    }
}

fn text(v: &Value, k: &str) -> String {
    v.get(k).and_then(Value::as_str).unwrap_or("").to_string()
}

/// The object as it would be sent back: what the FMC writes into its own
/// answers taken out, as the change pipeline does before a rollback.
fn restorable(v: &Value) -> Value {
    let mut v = v.clone();
    if let Some(m) = v.as_object_mut() {
        m.remove("links");
        m.remove("metadata");
    }
    v
}

#[tokio::main]
async fn main() {
    let mut args = std::env::args().skip(1);
    let host = args.next().unwrap_or_else(|| usage());
    let (mut raw_dir, mut gets, mut change, mut iface) = (None, Vec::new(), None, None);
    while let Some(a) = args.next() {
        match a.as_str() {
            "--raw" => raw_dir = Some(PathBuf::from(args.next().unwrap_or_else(|| usage()))),
            "--get" => gets.push(args.next().unwrap_or_else(|| usage())),
            "--change" => change = Some(args.next().unwrap_or_else(|| usage())),
            "--iface" => iface = Some(args.next().unwrap_or_else(|| usage())),
            _ => usage(),
        }
    }
    let user = std::env::var("FMC_USER").unwrap_or_else(|_| usage());
    let password = std::env::var("FMC_PASSWORD").unwrap_or_else(|_| usage());

    // The certificate, learned without credentials.
    let probe = ApiClient::new(&host, PinPolicy::TrustOnFirstUse, 30).expect("client");
    let unauth = probe
        .client
        .post(probe.url("/api/fmc_platform/v1/auth/generatetoken"))
        .send()
        .await;
    match unauth {
        Ok(r) => println!(
            "unauthenticated token request: HTTP {}",
            r.status().as_u16()
        ),
        Err(e) => {
            eprintln!("the FMC did not answer: {}", e.without_url());
            std::process::exit(1);
        }
    }
    let fingerprint = probe.seen().expect("a certificate was seen");
    println!("certificate SHA-256 {fingerprint}, pinned from here on");

    // The one sign-in.
    let client = ApiClient::new(&host, PinPolicy::Pinned(fingerprint), 60).expect("client");
    let session = match fmc::login(&client, &user, &password).await {
        Ok(s) => s,
        Err(e) => {
            eprintln!("sign-in refused ({e}); not tried again");
            std::process::exit(1);
        }
    };
    drop(password);
    println!(
        "signed in; domain named in the answer: {} chars",
        session.domain.len()
    );
    let auth = Auth::Token(session.clone());
    let fmc_ro = Fmc::from_session(&client, session.clone()).expect("session");

    for path in &gets {
        if path.starts_with("/api/") && !path.starts_with("/api/fmc_config/") {
            // Outside the configuration domain (the platform API, the API
            // explorer's description): one GET with the token, saved whole.
            let got = client
                .client
                .get(client.url(path))
                .header("X-auth-access-token", &session.token)
                .send()
                .await;
            match got {
                Ok(r) => {
                    let status = r.status().as_u16();
                    let body = r.text().await.unwrap_or_default();
                    println!("== GET {path}: HTTP {status}, {} bytes", body.len());
                    if let Some(dir) = &raw_dir {
                        std::fs::create_dir_all(dir).expect("raw dir");
                        let file = dir.join(
                            path.trim_start_matches('/')
                                .replace(['/', '?', '&', '='], "_"),
                        );
                        std::fs::write(&file, body).expect("write raw");
                    } else {
                        println!("{}", body.chars().take(4000).collect::<String>());
                    }
                }
                Err(e) => println!("== GET {path}: ERROR {}", e.without_url()),
            }
            continue;
        }
        match fmc_write::read(&client, &auth, path).await {
            Ok(v) => println!(
                "== GET {path}\n{}",
                serde_json::to_string_pretty(&v).unwrap_or_default()
            ),
            Err(e) => println!("== GET {path}: ERROR {e}"),
        }
    }
    if !gets.is_empty() && change.is_none() {
        return;
    }

    if let Some(device) = change {
        let iface = iface.unwrap_or_else(|| usage());
        change_test(&client, &auth, &fmc_ro, &device, &iface).await;
        return;
    }

    let devices = show("devices", fmc_ro.devices().await);
    let mut raw: Vec<(String, String)> = vec![
        (
            "devices".into(),
            "/devices/devicerecords?expanded=true".into(),
        ),
        (
            "assignments".into(),
            "/assignment/policyassignments?expanded=true".into(),
        ),
        (
            "deployable".into(),
            "/deployment/deployabledevices?expanded=true".into(),
        ),
        (
            "ha".into(),
            "/devicehapairs/ftddevicehapairs?expanded=true".into(),
        ),
        ("vpn".into(), "/policy/ftds2svpns?expanded=true".into()),
        (
            "alerts".into(),
            "/health/alerts?expanded=true&limit=50".into(),
        ),
    ];
    show("alerts (all devices)", fmc_ro.alerts(None).await);
    let objects = match fmc_ro.objects().await {
        Ok(o) => {
            println!(
                "== objects: {} network, {} port, {} port group",
                o.networks.len(),
                o.ports.len(),
                o.port_groups.len()
            );
            o
        }
        Err(e) => {
            println!("== objects: ERROR {e}");
            Default::default()
        }
    };
    let flow = Flow {
        src: "192.0.2.10".parse().unwrap(),
        dst: "198.51.100.10".parse().unwrap(),
        proto: "tcp".into(),
        port: Some(443),
    };
    for d in &devices {
        let (id, name) = (text(d, "id"), text(d, "name"));
        println!("\n######## {name}");
        show(&format!("{name} alerts"), fmc_ro.alerts(Some(&id)).await);
        show(&format!("{name} interfaces"), fmc_ro.interfaces(&id).await);
        match fmc_ro.access_rules(&id, &objects, Some(&flow)).await {
            Ok(Some((pid, policy, rows))) => {
                println!("== {name} access policy {policy}");
                show(&format!("{name} access rules"), Ok::<_, String>(rows));
                raw.push((
                    format!("{name}-rules"),
                    format!("/policy/accesspolicies/{pid}/accessrules?expanded=true"),
                ));
                raw.push((format!("{name}-hitcounts"), format!("/policy/accesspolicies/{pid}/operational/hitcounts?filter=deviceId:{id}&expanded=true")));
                raw.push((
                    format!("{name}-policy"),
                    format!("/policy/accesspolicies/{pid}"),
                ));
            }
            Ok(None) => println!("== {name} access rules: no access policy assigned"),
            Err(e) => println!("== {name} access rules: ERROR {e}"),
        }
        match fmc_ro.nat(&id, &objects, Some(&flow)).await {
            Ok(Some((pid, policy, rows))) => {
                println!("== {name} NAT policy {policy}");
                show(&format!("{name} NAT rules"), Ok::<_, String>(rows));
                raw.push((
                    format!("{name}-manualnat"),
                    format!("/policy/ftdnatpolicies/{pid}/manualnatrules?expanded=true"),
                ));
                raw.push((
                    format!("{name}-autonat"),
                    format!("/policy/ftdnatpolicies/{pid}/autonatrules?expanded=true"),
                ));
            }
            Ok(None) => println!("== {name} NAT: no NAT policy assigned"),
            Err(e) => println!("== {name} NAT: ERROR {e}"),
        }
        show(
            &format!("{name} static routes"),
            fmc_ro.static_routes(&id, &objects, Some(&flow)).await,
        );
        for seg in [
            "physicalinterfaces",
            "subinterfaces",
            "etherchannelinterfaces",
        ] {
            raw.push((
                format!("{name}-{seg}"),
                format!("/devices/devicerecords/{id}/{seg}?expanded=true"),
            ));
        }
        raw.push((
            format!("{name}-routes"),
            format!("/devices/devicerecords/{id}/routing/ipv4staticroutes?expanded=true"),
        ));
        match fmc::device_policy(&client, &session, std::slice::from_ref(&name)).await {
            Ok(Some(p)) => {
                println!("== {name} collection policy {:?}: {} rule row(s) [{}], {} zone row(s), {} object row(s)",
                    p.policy, p.rules.rows.len(), p.rules.status, p.zones.rows.len(), p.objects.rows.len());
                for r in p.rules.rows.iter().chain(&p.zones.rows) {
                    println!("   {r}");
                }
            }
            Ok(None) => println!("== {name} collection policy: device not found by name"),
            Err(e) => println!("== {name} collection policy: ERROR {e}"),
        }
    }
    println!();
    show("deployable", fmc_ro.deployable().await);
    show("HA pairs", fmc_ro.ha_pairs().await);
    let vpn = show("VPN", fmc_ro.vpn().await);
    for v in &vpn {
        let id = text(v, "topology_id");
        raw.push((
            format!("vpn-{id}-endpoints"),
            format!("/policy/ftds2svpns/{id}/endpoints?expanded=true"),
        ));
        raw.push((
            format!("vpn-{id}-status"),
            format!("/health/tunnelstatuses/{id}"),
        ));
    }
    raw.push((
        "tunnelstatuses".into(),
        "/health/tunnelstatuses?expanded=true".into(),
    ));
    raw.push((
        "tunnelsummaries".into(),
        "/health/tunnelsummaries?expanded=true".into(),
    ));
    show("audit (10)", fmc_ro.audit(10).await);

    if let Some(dir) = raw_dir {
        std::fs::create_dir_all(&dir).expect("raw dir");
        for (name, path) in raw {
            let body = match fmc_write::read(&client, &auth, &path).await {
                Ok(v) => serde_json::to_string_pretty(&v).unwrap_or_default(),
                Err(e) => format!("ERROR {e}"),
            };
            let file = dir.join(format!("{}.json", name.replace(['/', ' '], "_")));
            std::fs::write(&file, body).expect("write raw");
        }
        println!("raw answers written to {}", dir.display());
    }
}

/// One reversible change through `fmc_write`, as an approved fix makes it.
async fn change_test(client: &ApiClient, auth: &Auth, fmc_ro: &Fmc, device: &str, iface: &str) {
    let step = |n: u32, what: &str| println!("[{n}] {what}");
    let devices = fmc_ro.devices().await.expect("devices");
    let Some(dev) = devices.iter().find(|d| text(d, "name") == device) else {
        eprintln!("no device named {device}");
        return;
    };
    let dev_id = text(dev, "id");
    let pending: Vec<Value> = fmc_ro
        .deployable()
        .await
        .expect("deployable")
        .into_iter()
        .filter(|d| text(d, "device_id") == dev_id)
        .collect();
    if !pending.is_empty() {
        eprintln!("{device} already has something waiting to deploy; not changing it: {pending:?}");
        return;
    }
    step(1, &format!("{device} has nothing waiting to deploy"));
    let rows = fmc_ro.interfaces(&dev_id).await.expect("interfaces");
    let Some(row) = rows.iter().find(|r| text(r, "name") == iface) else {
        eprintln!("{device} has no interface {iface}");
        return;
    };
    let seg = match text(row, "kind").as_str() {
        "subinterface" => "subinterfaces",
        "etherchannel" => "etherchannelinterfaces",
        _ => "physicalinterfaces",
    };
    let path = format!(
        "/api/fmc_config/v1/domain/{{domainUUID}}/devices/devicerecords/{dev_id}/{seg}/{}",
        text(row, "id")
    );
    let before = fmc_write::read(client, auth, &path)
        .await
        .expect("state before");
    step(
        2,
        &format!(
            "state before read; description {:?}",
            before.get("description")
        ),
    );
    let approved =
        Approved::after_approval("live-test", "Corelens live test", "Corelens live test")
            .expect("approval");

    let mut body = restorable(&before);
    body["description"] = json!(MARKER);
    match fmc_write::send(client, auth, &approved, Method::Put, &path, Some(&body)).await {
        Ok(v) => step(
            3,
            &format!("PUT accepted; description now {:?}", v.get("description")),
        ),
        Err(e) => {
            println!("[3] PUT refused: {e}");
            return;
        }
    }
    let wait = Duration::from_secs(15 * 60);
    let every = Duration::from_secs(10);
    let checked = check(client, auth, &dev_id, device, "3a").await;
    let d = if checked {
        Some(
            fmc_write::deploy_polling(
                client,
                auth,
                &approved,
                std::slice::from_ref(&dev_id),
                wait,
                every,
            )
            .await,
        )
    } else {
        None
    };
    step(4, &format!("deploy: {d:?}"));
    let after = fmc_write::read(client, auth, &path).await.expect("after");
    step(
        5,
        &format!(
            "read back: description {:?} ({})",
            after.get("description"),
            if after.get("description") == Some(&json!(MARKER)) {
                "as changed"
            } else {
                "NOT as changed"
            }
        ),
    );
    let deployed = matches!(&d, Some(Ok(x)) if x.ok && !x.nothing_pending);

    let put_back = restorable(&before);
    match fmc_write::send(client, auth, &approved, Method::Put, &path, Some(&put_back)).await {
        Ok(v) => step(
            6,
            &format!(
                "rollback PUT accepted; description now {:?}",
                v.get("description")
            ),
        ),
        Err(e) => {
            println!("[6] rollback PUT refused: {e}");
            return;
        }
    }
    if !deployed {
        println!("[6a] the first deployment did not go through; stopping after the rollback PUT");
        check(client, auth, &dev_id, device, "6b").await;
        return;
    }
    check(client, auth, &dev_id, device, "6b").await;
    let d = fmc_write::deploy_polling(
        client,
        auth,
        &approved,
        std::slice::from_ref(&dev_id),
        wait,
        every,
    )
    .await;
    step(7, &format!("rollback deploy: {d:?}"));
    let last = fmc_write::read(client, auth, &path).await.expect("last");
    let same = restorable(&last) == restorable(&before);
    step(
        8,
        &format!("after rollback the object equals the state before: {same}"),
    );
    if !same {
        println!("    before: {}", restorable(&before));
        println!("    now:    {}", restorable(&last));
    }
    let left: Vec<Value> = fmc_ro
        .deployable()
        .await
        .unwrap_or_default()
        .into_iter()
        .filter(|d| text(d, "device_id") == dev_id)
        .collect();
    step(9, &format!("left waiting to deploy on {device}: {left:?}"));
    check(client, auth, &dev_id, device, "9a").await;
}

/// What `deploy_check` reports for the device; true where the FMC's name
/// for it is the one asked for.
async fn check(client: &ApiClient, auth: &Auth, dev_id: &str, device: &str, n: &str) -> bool {
    match fmc_write::deploy_check(client, auth, &[dev_id.to_string()]).await {
        Ok(found) => {
            for c in &found {
                println!(
                    "[{n}] deploy_check: named {:?} (asked {device:?}), listed {}, pending {:?}",
                    c.named, c.listed, c.pending
                );
            }
            if found.iter().any(|c| c.listed) {
                if let Ok(v) =
                    fmc_write::read(client, auth, "/deployment/deployabledevices?expanded=true")
                        .await
                {
                    for it in v
                        .get("items")
                        .and_then(Value::as_array)
                        .into_iter()
                        .flatten()
                    {
                        if it.pointer("/device/id").and_then(Value::as_str) == Some(dev_id) {
                            println!(
                                "[{n}] policyStatusList as the FMC wrote it: {}",
                                it.get("policyStatusList").cloned().unwrap_or_default()
                            );
                        }
                    }
                }
            }
            found.iter().all(|c| c.named.as_deref() == Some(device))
        }
        Err(e) => {
            println!("[{n}] deploy_check ERROR {e}");
            false
        }
    }
}
