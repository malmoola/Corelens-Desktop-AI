//! Reads this computer's identifier the way the application does, twice,
//! and checks a licence against it: one issued for this computer is
//! accepted, one issued for another computer is refused, and one signed by
//! a key other than the publisher's is refused.
//!
//! The licences are signed with a key made at run time and thrown away when
//! the program ends; the publisher's private key is never involved.
//!
//! ```text
//! cargo run -p corelens-machine --example machine_check
//! ```
//!
//! On Linux, the Windows reader runs under Wine (see the crate's notes):
//!
//! ```text
//! cargo build -p corelens-machine --example machine_check --target x86_64-pc-windows-gnu
//! wine64 target/x86_64-pc-windows-gnu/debug/examples/machine_check.exe
//! ```
//!
//! It prints what it read and exits with status 0 when every check holds,
//! 1 when one does not, and 2 when no identifier could be read.

use corelens_licence::ed25519_dalek::SigningKey;
use corelens_licence::{
    publisher_key, sign, verify, verify_for, Date, Licence, MachineCode, Refusal, VERSION,
};

fn throwaway_key() -> SigningKey {
    let mut seed = [0u8; 32];
    getrandom::fill(&mut seed).expect("the system has randomness");
    SigningKey::from_bytes(&seed)
}

fn licence_for(machine: &MachineCode) -> Licence {
    let issued = Date::today();
    Licence {
        version: VERSION,
        id: "LIC-EXAMPLE-0001".into(),
        customer: "Example Networks Ltd".into(),
        seats: 1,
        issued,
        expiry: Date::from_days_since_epoch(issued.days_since_epoch() + 365)
            .expect("a year from today is a date"),
        features: vec!["collect".into()],
        machine: machine.to_string(),
    }
}

fn main() {
    let first = corelens_machine::os_machine_id();
    let second = corelens_machine::os_machine_id();
    let id = match &first {
        Ok(id) => id.clone(),
        Err(why) => {
            println!("no identifier: {why}");
            std::process::exit(2);
        }
    };
    let mut lines = id.lines();
    println!("system identifier: {}", lines.next().unwrap_or(""));
    match lines.next() {
        Some(firmware) => println!(
            "firmware UUID:     {}",
            firmware.trim_start_matches("firmware ")
        ),
        None => println!("firmware UUID:     none given; the system identifier stands alone"),
    }

    let here = MachineCode::from_os_id(&id);
    let elsewhere = MachineCode::from_os_id(&format!("{id}\nanother computer"));
    println!("request code:      {here}");

    let key = throwaway_key();
    let public = key.verifying_key();
    let ours = sign(&licence_for(&here), &key).expect("the example licence signs");
    let theirs = sign(&licence_for(&elsewhere), &key).expect("the example licence signs");
    let today = Date::today();

    let checks: [(&str, bool); 5] = [
        (
            "the identifier reads the same twice",
            second.as_ref().ok() == Some(&id),
        ),
        (
            "a licence issued for this computer is accepted",
            verify(&ours, &public, &here, today).is_ok(),
        ),
        (
            "a licence issued for another computer is refused as such",
            matches!(
                verify_for(&theirs, &public, &here),
                Err(Refusal::OtherComputer { .. })
            ),
        ),
        (
            "the licence for this computer is refused on the other computer",
            matches!(
                verify_for(&ours, &public, &elsewhere),
                Err(Refusal::OtherComputer { .. })
            ),
        ),
        (
            "a licence not signed by the publisher is refused",
            matches!(
                verify_for(&ours, &publisher_key(), &here),
                Err(Refusal::BadSignature)
            ),
        ),
    ];
    let mut failed = false;
    for (what, held) in checks {
        println!("{}  {what}", if held { "ok  " } else { "FAIL" });
        failed |= !held;
    }
    std::process::exit(i32::from(failed));
}
