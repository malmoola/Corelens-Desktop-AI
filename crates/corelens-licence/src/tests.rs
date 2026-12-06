//! Every key here is made at run time and thrown away with the test.

use super::*;
use ed25519_dalek::{Signer as _, SigningKey};

fn throwaway_key() -> SigningKey {
    let mut seed = [0u8; 32];
    getrandom::fill(&mut seed).expect("the system has randomness");
    SigningKey::from_bytes(&seed)
}

fn day(text: &str) -> Date {
    Date::parse(text).unwrap()
}

/// The computer the sample licence is issued for, and another one.
fn here() -> MachineCode {
    MachineCode::from_os_id("0f1e2d3c4b5a69788796a5b4c3d2e1f0")
}
fn elsewhere() -> MachineCode {
    MachineCode::from_os_id("00112233445566778899aabbccddeeff")
}

fn sample() -> Licence {
    Licence {
        version: VERSION,
        id: "LIC-TEST-0001".into(),
        customer: "Example Networks Ltd".into(),
        seats: 5,
        issued: day("2026-12-01"),
        expiry: day("2027-11-30"),
        features: vec!["collect".into(), "ai".into()],
        machine: here().to_string(),
    }
}

/// A file whose payload is `payload` exactly, signed by `key`.
fn file_of(payload: &[u8], key: &SigningKey) -> String {
    serde_json::json!({
        "format": FORMAT,
        "payload": B64.encode(payload),
        "signature": B64.encode(key.sign(payload).to_bytes()),
    })
    .to_string()
}

#[test]
fn a_licence_it_issued_verifies() {
    let key = throwaway_key();
    let file = sign(&sample(), &key).unwrap();
    let got = verify(&file, &key.verifying_key(), &here(), day("2027-01-15")).unwrap();
    assert_eq!(got, sample());
    assert!(got.has_feature("ai") && !got.has_feature("racks"));
    assert_eq!(got.days_left(day("2027-11-16")), 14);
    // A byte-order mark and surrounding whitespace, as an editor may leave them.
    let padded = format!("\u{feff}\n  {file}\n\n");
    assert_eq!(
        verify(&padded, &key.verifying_key(), &here(), day("2027-01-15")).unwrap(),
        sample()
    );
}

#[test]
fn it_holds_on_its_expiry_date_and_not_the_day_after() {
    let key = throwaway_key();
    let file = sign(&sample(), &key).unwrap();
    let last = verify(&file, &key.verifying_key(), &here(), day("2027-11-30")).unwrap();
    assert_eq!(last.days_left(day("2027-11-30")), 0);
    match verify(&file, &key.verifying_key(), &here(), day("2027-12-01")) {
        Err(Refusal::Expired { licence, days_ago }) => {
            assert_eq!(licence, sample());
            assert_eq!(days_ago, 1);
        }
        other => panic!("{other:?}"),
    }
    let r = verify(&file, &key.verifying_key(), &here(), day("2028-01-30")).unwrap_err();
    assert_eq!(
        r.to_string(),
        "This licence (LIC-TEST-0001) expired on 2027-11-30, 61 days ago."
    );
    // Expired is said only of a genuine licence.
    assert!(verify_signed(&file, &key.verifying_key()).is_ok());
}

#[test]
fn a_changed_payload_is_refused() {
    let key = throwaway_key();
    let file = sign(&sample(), &key).unwrap();
    let envelope: serde_json::Value = serde_json::from_str(&file).unwrap();
    let payload = B64.decode(envelope["payload"].as_str().unwrap()).unwrap();
    let text = String::from_utf8(payload).unwrap();
    for (from, to) in [
        ("\"seats\":5", "\"seats\":500"),
        ("2027-11-30", "2037-11-30"),
        ("\"ai\"", "\"ax\""),
    ] {
        assert!(text.contains(from), "{text}");
        let tampered = text.replace(from, to);
        let mut forged = envelope.clone();
        forged["payload"] = B64.encode(tampered.as_bytes()).into();
        let r = verify(
            &forged.to_string(),
            &key.verifying_key(),
            &here(),
            day("2027-01-15"),
        )
        .unwrap_err();
        assert_eq!(r, Refusal::BadSignature, "{from} -> {to}");
    }
    // One bit of the signature flipped.
    let mut sig = B64.decode(envelope["signature"].as_str().unwrap()).unwrap();
    sig[10] ^= 1;
    let mut forged = envelope.clone();
    forged["signature"] = B64.encode(&sig).into();
    assert_eq!(
        verify(
            &forged.to_string(),
            &key.verifying_key(),
            &here(),
            day("2027-01-15")
        ),
        Err(Refusal::BadSignature)
    );
}

#[test]
fn a_licence_signed_with_another_key_is_refused() {
    let issuer = throwaway_key();
    let other = throwaway_key();
    let file = sign(&sample(), &other).unwrap();
    let r = verify(&file, &issuer.verifying_key(), &here(), day("2027-01-15")).unwrap_err();
    assert_eq!(r, Refusal::BadSignature);
    assert!(r.to_string().contains("not issued for this program"), "{r}");
    // Nor is one signed with a throwaway key accepted by the build's own key.
    assert_eq!(
        verify(&file, &publisher_key(), &here(), day("2027-01-15")),
        Err(Refusal::BadSignature)
    );
}

#[test]
fn a_damaged_file_is_refused_as_unreadable() {
    let key = throwaway_key();
    let good: serde_json::Value = serde_json::from_str(&sign(&sample(), &key).unwrap()).unwrap();
    let with = |field: &str, value: serde_json::Value| {
        let mut v = good.clone();
        v[field] = value;
        v.to_string()
    };
    let mut extra = good.clone();
    extra["note"] = "added".into();
    let cases = [
        ("", "not the expected JSON"),
        ("not a licence", "not the expected JSON"),
        ("{\"format\":\"corelens-licence\"}", "not the expected JSON"),
        (&extra.to_string(), "not the expected JSON"),
        (&with("format", "something-else".into()), "its format is"),
        (&with("payload", "%%%".into()), "payload is not base64"),
        (&with("signature", "%%%".into()), "signature is not base64"),
        (
            &with("signature", B64.encode([1u8; 12]).into()),
            "12 bytes, not 64",
        ),
        (&"x".repeat(70 * 1024), "larger than"),
    ];
    for (file, why) in cases {
        match verify(file, &key.verifying_key(), &here(), day("2027-01-15")) {
            Err(Refusal::Malformed(m)) => assert!(m.contains(why), "{m} / {why}"),
            other => panic!("{why}: {other:?}"),
        }
    }
    // A signed payload that is not a licence is still refused as unreadable.
    let signed_cases: [(&[u8], &str); 4] = [
        (b"not json", "payload is not JSON"),
        (b"{\"id\":\"x\"}", "names no format version"),
        (b"{\"version\":0}", "does not exist"),
        (b"{\"version\":2,\"id\":\"x\"}", "not a version 2 licence"),
    ];
    for (payload, why) in signed_cases {
        match verify(
            &file_of(payload, &key),
            &key.verifying_key(),
            &here(),
            day("2027-01-15"),
        ) {
            Err(Refusal::Malformed(m)) => assert!(m.contains(why), "{m} / {why}"),
            other => panic!("{why}: {other:?}"),
        }
    }
    // A date that is not a day of the calendar.
    let bad_date = serde_json::to_vec(&sample()).unwrap();
    let bad_date = String::from_utf8(bad_date)
        .unwrap()
        .replace("2027-11-30", "2027-02-30");
    match verify(
        &file_of(bad_date.as_bytes(), &key),
        &key.verifying_key(),
        &here(),
        day("2027-01-15"),
    ) {
        Err(Refusal::Malformed(m)) => assert!(m.contains("not a day of the calendar"), "{m}"),
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_newer_format_is_refused_rather_than_half_read() {
    let key = throwaway_key();
    let mut payload = serde_json::to_value(sample()).unwrap();
    payload["version"] = 3.into();
    payload["floating"] = true.into();
    let file = file_of(&serde_json::to_vec(&payload).unwrap(), &key);
    let r = verify(&file, &key.verifying_key(), &here(), day("2027-01-15")).unwrap_err();
    assert_eq!(r, Refusal::NewerFormat { version: 3 });
    assert!(r.to_string().contains("Update Corelens"), "{r}");
}

#[test]
fn signed_fields_that_make_no_licence_are_refused() {
    let key = throwaway_key();
    type Change = fn(&mut Licence);
    let cases: [(Change, &str); 9] = [
        (|l| l.seats = 0, "at least one seat"),
        (|l| l.seats = MAX_SEATS + 1, "more than one licence grants"),
        (|l| l.customer = "  ".into(), "customer is empty"),
        (
            |l| l.customer = " Padded".into(),
            "begins or ends with a space",
        ),
        (|l| l.id = "a\u{7}b".into(), "control character"),
        (|l| l.expiry = day("2026-11-30"), "before it was issued"),
        (|l| l.features = vec!["AI".into()], "lower-case"),
        (
            |l| l.features = vec!["ai".into(), "ai".into()],
            "named twice",
        ),
        (|l| l.features = vec!["-x".into()], "lower-case"),
    ];
    for (change, why) in cases {
        let mut l = sample();
        change(&mut l);
        // The issuing side refuses it first...
        assert!(sign(&l, &key).unwrap_err().contains(why), "{why}");
        // ...and a file signed around that check is refused when read.
        let file = file_of(&serde_json::to_vec(&l).unwrap(), &key);
        match verify(&file, &key.verifying_key(), &here(), day("2026-12-15")) {
            Err(Refusal::Invalid(m)) => assert!(m.contains(why), "{m} / {why}"),
            other => panic!("{why}: {other:?}"),
        }
    }
}

#[test]
fn the_embedded_key_is_a_valid_ed25519_public_key() {
    let key = parse_public_key(PUBLISHER_KEY).expect("valid");
    assert!(!key.is_weak());
    assert_eq!(public_key_text(&key), PUBLISHER_KEY);
    assert_eq!(publisher_key(), key);
}

#[test]
fn a_public_key_that_is_not_one_is_refused() {
    assert!(parse_public_key("not base64!")
        .unwrap_err()
        .contains("not base64"));
    assert!(parse_public_key(&B64.encode([7u8; 31]))
        .unwrap_err()
        .contains("31 bytes"));
    // The identity point: small order, would accept forged signatures.
    let mut identity = [0u8; 32];
    identity[0] = 1;
    assert!(parse_public_key(&B64.encode(identity))
        .unwrap_err()
        .contains("small order"));
}

// ---------------------------------------------------------------- one computer

#[test]
fn a_licence_is_accepted_on_the_computer_it_was_issued_for_and_no_other() {
    let key = throwaway_key();
    let file = sign(&sample(), &key).unwrap();
    assert_eq!(
        verify(&file, &key.verifying_key(), &here(), day("2027-01-15")).unwrap(),
        sample()
    );
    assert_eq!(
        verify_for(&file, &key.verifying_key(), &here()).unwrap(),
        sample()
    );
    let r = verify(&file, &key.verifying_key(), &elsewhere(), day("2027-01-15")).unwrap_err();
    assert_eq!(r, Refusal::OtherComputer { licence: sample() });
    assert_eq!(r.kind(), "otherComputer");
    let said = r.to_string();
    assert!(
        said.contains("issued for another computer") && said.contains(&here().to_string()),
        "{said}"
    );
    assert!(said.contains("Settings → Licence"), "{said}");
    // Another computer is said before an expiry: no date makes it work here.
    let r = verify(&file, &key.verifying_key(), &elsewhere(), day("2029-01-15")).unwrap_err();
    assert_eq!(r.kind(), "otherComputer");
    // Whatever computer it names, it is genuine.
    assert!(verify_signed(&file, &key.verifying_key()).is_ok());
}

#[test]
fn a_licence_of_the_first_format_names_no_computer_and_is_refused() {
    let key = throwaway_key();
    // Exactly what the first format's issuing tool wrote: no machine field.
    let v1 = serde_json::json!({
        "version": 1, "id": "LIC-TEST-0001", "customer": "Example Networks Ltd", "seats": 5,
        "issued": "2026-12-01", "expiry": "2027-11-30", "features": ["ai"],
    });
    let file = file_of(&serde_json::to_vec(&v1).unwrap(), &key);
    let r = verify(&file, &key.verifying_key(), &here(), day("2027-01-15")).unwrap_err();
    assert_eq!(r, Refusal::Unbound);
    assert_eq!(r.kind(), "unbound");
    assert!(r.to_string().contains("not tied to a computer"), "{r}");
    assert_eq!(
        verify_signed(&file, &key.verifying_key()),
        Err(Refusal::Unbound)
    );
    // A second-format payload without its machine is not read either.
    let mut v2 = v1.clone();
    v2["version"] = 2.into();
    match verify(
        &file_of(&serde_json::to_vec(&v2).unwrap(), &key),
        &key.verifying_key(),
        &here(),
        day("2027-01-15"),
    ) {
        Err(Refusal::Malformed(m)) => assert!(m.contains("machine"), "{m}"),
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_machine_field_changed_after_signing_fails_the_signature() {
    let key = throwaway_key();
    let file = sign(&sample(), &key).unwrap();
    let envelope: serde_json::Value = serde_json::from_str(&file).unwrap();
    let payload =
        String::from_utf8(B64.decode(envelope["payload"].as_str().unwrap()).unwrap()).unwrap();
    let tampered = payload.replace(&here().to_string(), &elsewhere().to_string());
    assert_ne!(tampered, payload);
    let mut forged = envelope.clone();
    forged["payload"] = B64.encode(tampered.as_bytes()).into();
    let r = verify(
        &forged.to_string(),
        &key.verifying_key(),
        &elsewhere(),
        day("2027-01-15"),
    )
    .unwrap_err();
    assert_eq!(r, Refusal::BadSignature);
}

#[test]
fn a_machine_field_that_is_no_request_code_makes_no_licence() {
    let key = throwaway_key();
    let mut l = sample();
    let mut code = here().to_string();
    let last = code.pop().unwrap();
    code.push(if last == '0' { '1' } else { '0' });
    l.machine = code;
    assert!(sign(&l, &key).unwrap_err().contains("mistyped"));
    match verify(
        &file_of(&serde_json::to_vec(&l).unwrap(), &key),
        &key.verifying_key(),
        &here(),
        day("2027-01-15"),
    ) {
        Err(Refusal::Invalid(m)) => assert!(m.contains("request code"), "{m}"),
        other => panic!("{other:?}"),
    }
    // Written in lower case, it is the right code but not as issued.
    l.machine = here().to_string().to_lowercase();
    assert!(sign(&l, &key).unwrap_err().contains("not written as"));
}

#[test]
fn the_request_code_is_a_one_way_hash_of_the_machine_id_and_reads_back() {
    let code = here();
    let text = code.to_string();
    assert_eq!(text.len(), 32, "{text}");
    assert_eq!(
        text.split('-').map(str::len).collect::<Vec<_>>(),
        [5, 5, 5, 5, 5, 2]
    );
    assert!(
        text.chars()
            .all(|c| c == '-' || "0123456789ABCDEFGHJKMNPQRSTVWXYZ".contains(c)),
        "{text}"
    );
    assert_eq!(MachineCode::parse(&text).unwrap(), code);
    // As a person may type it: lower case, spaces, no dashes, O for 0, I or L for 1.
    assert_eq!(MachineCode::parse(&text.to_lowercase()).unwrap(), code);
    assert_eq!(MachineCode::parse(&text.replace('-', " ")).unwrap(), code);
    assert_eq!(MachineCode::parse(&text.replace('-', "")).unwrap(), code);
    assert_eq!(
        MachineCode::parse(&text.replace('0', "O").replace('1', "l")).unwrap(),
        code
    );
    // The same id however its case or spacing, and nothing of it in the code.
    let id = "0f1e2d3c4b5a69788796a5b4c3d2e1f0";
    assert_eq!(
        MachineCode::from_os_id(&format!(" {} \n", id.to_uppercase())),
        code
    );
    assert!(!text.to_lowercase().replace('-', "").contains(&id[..6]));
    assert_ne!(here(), elsewhere());
    // Every value round-trips, the extremes too.
    for bits in [[0u8; 16], [0xff; 16], *code.as_bytes()] {
        let c = MachineCode::from_bytes(bits);
        assert_eq!(MachineCode::parse(&c.to_string()).unwrap(), c);
    }
}

#[test]
fn a_request_code_reads_through_the_dashes_mail_and_word_processors_put_in() {
    let code = here();
    let text = code.to_string();
    // Hyphen, non-breaking hyphen, figure dash, en and em dash, minus, a
    // soft hyphen, and the zero-width and no-break spaces copying leaves.
    for dash in [
        "\u{2010}", "\u{2011}", "\u{2012}", "\u{2013}", "\u{2014}", "\u{2212}", "\u{00ad}",
        "\u{200b}", "\u{00a0}", "\u{feff}", "\u{2060}",
    ] {
        let typed = text.replace('-', dash);
        assert_eq!(MachineCode::parse(&typed), Ok(code), "{:?}", dash);
    }
    // A soft hyphen or zero-width space inside a group, as a line break
    // in a rendered page leaves it.
    let broken = format!(
        "{}\u{00ad}{}\u{200b}{}",
        &text[..2],
        &text[2..9],
        &text[9..]
    );
    assert_eq!(MachineCode::parse(&broken), Ok(code));
    // Other punctuation is still not part of a code.
    assert!(MachineCode::parse(&text.replace('-', "_"))
        .unwrap_err()
        .contains("“_”"));
}

#[test]
fn the_check_character_catches_every_single_character_typed_wrongly() {
    const ALPHABET: &str = "0123456789ABCDEFGHJKMNPQRSTVWXYZ";
    for code in [
        here(),
        elsewhere(),
        MachineCode::from_bytes([0; 16]),
        MachineCode::from_bytes([0xff; 16]),
    ] {
        let chars: Vec<char> = code.to_string().replace('-', "").chars().collect();
        for at in 0..chars.len() {
            for c in ALPHABET.chars().filter(|&c| c != chars[at]) {
                let mut typo = chars.clone();
                typo[at] = c;
                let typo: String = typo.into_iter().collect();
                let r = MachineCode::parse(&typo);
                assert!(
                    r.as_ref().is_err_and(|e| e.contains("mistyped")),
                    "{typo}: {r:?}"
                );
            }
        }
        // A character left out or one too many.
        let whole: String = chars.iter().collect();
        assert!(MachineCode::parse(&whole[1..])
            .unwrap_err()
            .contains("has 26"));
        assert!(MachineCode::parse(&format!("{whole}0"))
            .unwrap_err()
            .contains("has 28"));
    }
    assert!(MachineCode::parse("ABCDE-FGHIJ-UUUUU")
        .unwrap_err()
        .contains("“U”"));
    assert!(MachineCode::parse("").unwrap_err().contains("has 0"));
}

#[test]
fn a_request_file_carries_the_code_version_date_and_label() {
    let r = Request::new(here(), "2.24.0", day("2026-12-05"), Some("  Ali's laptop ")).unwrap();
    assert_eq!(r.label.as_deref(), Some("Ali's laptop"));
    let text = r.to_text();
    let back = Request::parse(&text).unwrap();
    assert_eq!(back, r);
    assert_eq!(back.machine().unwrap(), here());
    let v: serde_json::Value = serde_json::from_str(&text).unwrap();
    assert_eq!(v["format"], "corelens-licence-request");
    assert_eq!(v["code"], here().to_string());
    assert_eq!(v["date"], "2026-12-05");
    // Without a label, none is written.
    let bare = Request::new(here(), "2.24.0", day("2026-12-05"), Some("   ")).unwrap();
    assert!(!bare.to_text().contains("label"));
    assert!(
        Request::new(here(), "2.24.0", day("2026-12-05"), Some(&"x".repeat(81)))
            .unwrap_err()
            .contains("longer than 80")
    );
    assert!(
        Request::new(here(), "2.24.0", day("2026-12-05"), Some("a\u{7}b"))
            .unwrap_err()
            .contains("control")
    );
    // A request whose code was changed by hand is refused.
    let mut typo = r.clone();
    typo.code = typo.code.replacen(
        &typo.code[..1],
        if &typo.code[..1] == "0" { "1" } else { "0" },
        1,
    );
    assert!(Request::parse(&typo.to_text())
        .unwrap_err()
        .contains("mistyped"));
    assert!(Request::parse("{\"format\":\"x\"}").is_err());
}
