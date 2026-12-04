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

fn sample() -> Licence {
    Licence {
        version: VERSION,
        id: "LIC-TEST-0001".into(),
        customer: "Example Networks Ltd".into(),
        seats: 5,
        issued: day("2026-12-01"),
        expiry: day("2027-11-30"),
        features: vec!["collect".into(), "ai".into()],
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
    let got = verify(&file, &key.verifying_key(), day("2027-01-15")).unwrap();
    assert_eq!(got, sample());
    assert!(got.has_feature("ai") && !got.has_feature("racks"));
    assert_eq!(got.days_left(day("2027-11-16")), 14);
    // A byte-order mark and surrounding whitespace, as an editor may leave them.
    let padded = format!("\u{feff}\n  {file}\n\n");
    assert_eq!(verify(&padded, &key.verifying_key(), day("2027-01-15")).unwrap(), sample());
}

#[test]
fn it_holds_on_its_expiry_date_and_not_the_day_after() {
    let key = throwaway_key();
    let file = sign(&sample(), &key).unwrap();
    let last = verify(&file, &key.verifying_key(), day("2027-11-30")).unwrap();
    assert_eq!(last.days_left(day("2027-11-30")), 0);
    match verify(&file, &key.verifying_key(), day("2027-12-01")) {
        Err(Refusal::Expired { licence, days_ago }) => {
            assert_eq!(licence, sample());
            assert_eq!(days_ago, 1);
        }
        other => panic!("{other:?}"),
    }
    let r = verify(&file, &key.verifying_key(), day("2028-01-30")).unwrap_err();
    assert_eq!(r.to_string(), "This licence (LIC-TEST-0001) expired on 2027-11-30, 61 days ago.");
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
    for (from, to) in [("\"seats\":5", "\"seats\":500"), ("2027-11-30", "2037-11-30"), ("\"ai\"", "\"ax\"")] {
        assert!(text.contains(from), "{text}");
        let tampered = text.replace(from, to);
        let mut forged = envelope.clone();
        forged["payload"] = B64.encode(tampered.as_bytes()).into();
        let r = verify(&forged.to_string(), &key.verifying_key(), day("2027-01-15")).unwrap_err();
        assert_eq!(r, Refusal::BadSignature, "{from} -> {to}");
    }
    // One bit of the signature flipped.
    let mut sig = B64.decode(envelope["signature"].as_str().unwrap()).unwrap();
    sig[10] ^= 1;
    let mut forged = envelope.clone();
    forged["signature"] = B64.encode(&sig).into();
    assert_eq!(verify(&forged.to_string(), &key.verifying_key(), day("2027-01-15")), Err(Refusal::BadSignature));
}

#[test]
fn a_licence_signed_with_another_key_is_refused() {
    let issuer = throwaway_key();
    let other = throwaway_key();
    let file = sign(&sample(), &other).unwrap();
    let r = verify(&file, &issuer.verifying_key(), day("2027-01-15")).unwrap_err();
    assert_eq!(r, Refusal::BadSignature);
    assert!(r.to_string().contains("not issued for this program"), "{r}");
    // Nor is one signed with a throwaway key accepted by the build's own key.
    assert_eq!(verify(&file, &publisher_key(), day("2027-01-15")), Err(Refusal::BadSignature));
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
        (&with("signature", B64.encode([1u8; 12]).into()), "12 bytes, not 64"),
        (&"x".repeat(70 * 1024), "larger than"),
    ];
    for (file, why) in cases {
        match verify(file, &key.verifying_key(), day("2027-01-15")) {
            Err(Refusal::Malformed(m)) => assert!(m.contains(why), "{m} / {why}"),
            other => panic!("{why}: {other:?}"),
        }
    }
    // A signed payload that is not a licence is still refused as unreadable.
    let signed_cases: [(&[u8], &str); 4] = [
        (b"not json", "payload is not JSON"),
        (b"{\"id\":\"x\"}", "names no format version"),
        (b"{\"version\":0}", "does not exist"),
        (b"{\"version\":1,\"id\":\"x\"}", "not a version 1 licence"),
    ];
    for (payload, why) in signed_cases {
        match verify(&file_of(payload, &key), &key.verifying_key(), day("2027-01-15")) {
            Err(Refusal::Malformed(m)) => assert!(m.contains(why), "{m} / {why}"),
            other => panic!("{why}: {other:?}"),
        }
    }
    // A date that is not a day of the calendar.
    let bad_date = serde_json::to_vec(&sample()).unwrap();
    let bad_date = String::from_utf8(bad_date).unwrap().replace("2027-11-30", "2027-02-30");
    match verify(&file_of(bad_date.as_bytes(), &key), &key.verifying_key(), day("2027-01-15")) {
        Err(Refusal::Malformed(m)) => assert!(m.contains("not a day of the calendar"), "{m}"),
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_newer_format_is_refused_rather_than_half_read() {
    let key = throwaway_key();
    let mut payload = serde_json::to_value(sample()).unwrap();
    payload["version"] = 2.into();
    payload["floating"] = true.into();
    let file = file_of(&serde_json::to_vec(&payload).unwrap(), &key);
    let r = verify(&file, &key.verifying_key(), day("2027-01-15")).unwrap_err();
    assert_eq!(r, Refusal::NewerFormat { version: 2 });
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
        (|l| l.customer = " Padded".into(), "begins or ends with a space"),
        (|l| l.id = "a\u{7}b".into(), "control character"),
        (|l| l.expiry = day("2026-11-30"), "before it was issued"),
        (|l| l.features = vec!["AI".into()], "lower-case"),
        (|l| l.features = vec!["ai".into(), "ai".into()], "named twice"),
        (|l| l.features = vec!["-x".into()], "lower-case"),
    ];
    for (change, why) in cases {
        let mut l = sample();
        change(&mut l);
        // The issuing side refuses it first...
        assert!(sign(&l, &key).unwrap_err().contains(why), "{why}");
        // ...and a file signed around that check is refused when read.
        let file = file_of(&serde_json::to_vec(&l).unwrap(), &key);
        match verify(&file, &key.verifying_key(), day("2026-12-15")) {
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
    assert!(parse_public_key("not base64!").unwrap_err().contains("not base64"));
    assert!(parse_public_key(&B64.encode([7u8; 31])).unwrap_err().contains("31 bytes"));
    // The identity point: small order, would accept forged signatures.
    let mut identity = [0u8; 32];
    identity[0] = 1;
    assert!(parse_public_key(&B64.encode(identity)).unwrap_err().contains("small order"));
}
