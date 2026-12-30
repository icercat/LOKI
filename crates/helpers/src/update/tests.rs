use ring::{
    rand::SystemRandom,
    signature::{Ed25519KeyPair, KeyPair},
};
use serde_json::{Value, json};

use super::*;

fn key_pair() -> Ed25519KeyPair {
    let doc = Ed25519KeyPair::generate_pkcs8(&SystemRandom::new()).unwrap();
    Ed25519KeyPair::from_pkcs8(doc.as_ref()).unwrap()
}

fn envelope(key: &Ed25519KeyPair, bytes: &[u8]) -> Value {
    json!({
        "payload": STANDARD.encode(bytes),
        "signature": STANDARD.encode(key.sign(bytes)),
    })
}

fn payload(version: &str, channel: Channel) -> Value {
    json!({
        "schema": 2, "project": "icercat/LOKI", "line": "0.3",
        "version": version, "channel": channel,
        "desktop": {
            "name": format!("Loki-Omni_{version}_x64-setup.exe"),
            "sha256": "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad",
            "size": 3
        }
    })
}

fn signed(
    payload: &Value,
    version: &str,
    channel: Channel,
    package: Package,
) -> Result<Release, String> {
    let key = key_pair();
    let bytes = serde_json::to_vec_pretty(payload).unwrap();
    verify_with_key(
        &serde_json::to_vec(&envelope(&key, &bytes)).unwrap(),
        version,
        channel,
        package,
        &STANDARD.encode(key.public_key()),
    )
}

fn next_version() -> String {
    format!("0.3.{}-omni.1", line_version(CURRENT).unwrap().patch + 1)
}

pub(super) fn preview_release() -> Release {
    let version = next_version();
    signed(
        &payload(&version, Channel::Preview),
        &version,
        Channel::Preview,
        Package::Desktop,
    )
    .unwrap()
}

#[test]
fn a_desktop_only_release_requires_its_own_schema_and_cannot_supply_a_server() {
    let version = next_version();
    let mut value = payload(&version, Channel::Preview);
    let verify = |value: &Value, package| signed(value, &version, Channel::Preview, package);
    verify(&value, Package::Desktop).unwrap();
    assert!(verify(&value, Package::Server).is_err());
    value["server"] = json!({
        "name": format!("Loki-Server_{version}_x64.zip"),
        "sha256": sha256(b"server"), "size": 6
    });
    assert!(verify(&value, Package::Desktop).is_err());
    value["schema"] = json!(1);
    assert!(verify(&value, Package::Desktop).is_err());
}

#[test]
fn channel_defaults_and_wire_names() {
    assert_eq!(Channel::default(), Channel::Preview);
    assert_eq!(json!(Channel::Stable), "stable");
    assert_eq!(json!(Channel::Preview), "preview");
    assert_eq!(json!(Package::Desktop), "desktop");
    assert_eq!(json!(Package::Server), "server");
    assert!(serde_json::from_str::<Channel>(r#""Stable""#).is_err());
}

#[test]
fn signed_packages_and_public_fields_are_bound_to_the_verified_bytes() {
    let mut desktop = preview_release();
    verify_bytes(&desktop, b"abc").unwrap();
    for bad in [b"ab".as_slice(), b"abd", b"abcd"] {
        assert!(verify_bytes(&desktop, bad).is_err());
    }
    desktop.sha256 = sha256(b"abd");
    assert!(verify_bytes(&desktop, b"abd").is_err());
    let mut renamed = preview_release();
    renamed.name = "../other.exe".into();
    assert!(verify_bytes(&renamed, b"abc").is_err());
}

#[test]
fn signature_covers_exact_bytes_and_requires_the_pinned_key_and_padding() {
    let version = next_version();
    let key = key_pair();
    let public = STANDARD.encode(key.public_key());
    let mut bytes = serde_json::to_vec(&payload(&version, Channel::Preview)).unwrap();
    let mut data = envelope(&key, &bytes);
    let verify = |data: &Value, public: &str| {
        verify_with_key(
            &serde_json::to_vec(data).unwrap(),
            &version,
            Channel::Preview,
            Package::Desktop,
            public,
        )
    };
    verify(&data, &public).unwrap();
    let mut oversized = serde_json::to_vec(&data).unwrap();
    oversized.resize(MAX_ENVELOPE + 1, b' ');
    assert!(
        verify_with_key(
            &oversized,
            &version,
            Channel::Preview,
            Package::Desktop,
            &public
        )
        .is_err()
    );
    assert!(verify(&data, &STANDARD.encode(key_pair().public_key())).is_err());
    bytes.push(b' ');
    data["payload"] = json!(STANDARD.encode(&bytes));
    assert!(verify(&data, &public).is_err());
    let mut data = envelope(&key, &bytes);
    let signature = data["signature"].as_str().unwrap().to_owned();
    data["signature"] = json!(signature.trim_end_matches('='));
    assert!(verify(&data, &public).is_err());
    let mut corrupted = STANDARD.decode(signature).unwrap();
    corrupted[0] ^= 1;
    data["signature"] = json!(STANDARD.encode(corrupted));
    assert!(verify(&data, &public).is_err());
    bytes.resize(MAX_PAYLOAD + 1, b' ');
    assert!(verify(&envelope(&key, &bytes), &public).is_err());
}

#[test]
fn only_the_exact_current_or_newer_version_on_this_line_verifies() {
    let verify =
        |value: &Value, version: &str| signed(value, version, Channel::Preview, Package::Desktop);
    let current = payload(CURRENT, Channel::Preview);
    verify(&current, CURRENT).unwrap();
    assert!(verify(&current, &next_version()).is_err());
    for version in [
        "0.3.0-omni.1",
        "0.4.0-omni.1",
        "4.0.0-omni.1",
        "0.30.1-omni.1",
        "0.3.999",
        "0.3.999-rc.1",
        "0.3.999-qwen.1",
        "0.3.099-omni.1",
        "0.3.999-omni",
        "0.3.999-omni.01",
        "0.3.999-omni.1a",
        "0.3.999-omni.1.2",
        "0.3.999-omni.1+build",
        "0.3.999-omni.1/other",
    ] {
        assert!(
            verify(&payload(version, Channel::Preview), version).is_err(),
            "{version}"
        );
    }
}

#[test]
fn only_preview_requests_and_signed_preview_manifests_are_accepted() {
    let version = next_version();
    for declared in [Channel::Stable, Channel::Preview] {
        for requested in [Channel::Stable, Channel::Preview] {
            let result = signed(
                &payload(&version, declared),
                &version,
                requested,
                Package::Desktop,
            );
            assert_eq!(
                result.is_ok(),
                declared == Channel::Preview && requested == Channel::Preview
            );
        }
    }
}

#[test]
fn a_valid_signature_cannot_override_the_manifest_contract() {
    let version = next_version();
    for (path, replacement) in [
        ("/schema", json!(1)),
        ("/project", json!("other/LOKI")),
        ("/line", json!("4.0")),
        ("/channel", json!("beta")),
        ("/desktop/name", json!("../../installer.exe")),
        ("/desktop/size", json!(0)),
        ("/desktop/sha256", json!("A".repeat(64))),
        ("/desktop/sha256", json!("g".repeat(64))),
        (
            "/desktop/name",
            json!(format!("Loki_{version}_x64-setup.exe")),
        ),
        (
            "/desktop/name",
            json!(format!("Loki-Qwen_{version}_x64-setup.exe")),
        ),
        ("/desktop/size", json!(MAX_PACKAGE + 1)),
        ("/desktop/sha256", json!("a".repeat(63))),
    ] {
        let mut value = payload(&version, Channel::Preview);
        *value.pointer_mut(path).unwrap() = replacement;
        assert!(
            signed(&value, &version, Channel::Preview, Package::Desktop).is_err(),
            "{path}"
        );
    }
}
