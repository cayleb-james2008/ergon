//! The Sigstore bundle check against a real bundle: cosign's own v3.1.6 release checksums.

use ergon_rs::sigstore::verify_blob;
use ergon_rs::tripwire::{base64_decode, base64_encode};

const FILE: &[u8] = include_bytes!("fixtures/sigstore/cosign_checksums.txt");
const BUNDLE: &str = include_str!("fixtures/sigstore/cosign_checksums.txt.sigstore.json");
const WHO: &str = "keyless@projectsigstore.iam.gserviceaccount.com";
const ISSUER: &str = "https://accounts.google.com";

#[test]
fn a_real_bundle_verifies() {
    verify_blob(FILE, BUNDLE, WHO, ISSUER).unwrap();
}

#[test]
fn a_changed_file_fails() {
    let mut f = FILE.to_vec();
    f[10] ^= 1;
    assert!(verify_blob(&f, BUNDLE, WHO, ISSUER).is_err());
}

#[test]
fn the_wrong_signer_or_issuer_fails() {
    let e = verify_blob(FILE, BUNDLE, "someone@example.com", ISSUER).unwrap_err();
    assert!(e.contains("signed by"), "{e}");
    let e = verify_blob(FILE, BUNDLE, WHO, "https://token.actions.githubusercontent.com").unwrap_err();
    assert!(e.contains("signed through"), "{e}");
}

#[test]
fn a_tampered_log_entry_fails() {
    let time = BUNDLE.replace("\"integratedTime\":\"1795643513\"", "\"integratedTime\":\"1795643514\"");
    assert_ne!(time, BUNDLE);
    let e = verify_blob(FILE, &time, WHO, ISSUER).unwrap_err();
    assert!(e.contains("signed entry timestamp"), "{e}");

    let set = "MEUCIQCmvDUmdw+Lp74Sa1ieQc1y3HPWIf7BTTzNqA03NO7fOwIgKWQVKa0kuI+vtO9P6xVdTAcVidsIrwh7MF+DWjk9gKA=";
    let mut raw = base64_decode(set).unwrap();
    *raw.last_mut().unwrap() ^= 1;
    let tampered = BUNDLE.replace(set, &base64_encode(&raw));
    assert_ne!(tampered, BUNDLE);
    assert!(verify_blob(FILE, &tampered, WHO, ISSUER).is_err());
}

#[test]
fn a_log_entry_for_another_file_fails() {
    let v: serde_json::Value = serde_json::from_str(BUNDLE).unwrap();
    let body_b64 = v["verificationMaterial"]["tlogEntries"][0]["canonicalizedBody"].as_str().unwrap();
    let body = String::from_utf8(base64_decode(body_b64).unwrap()).unwrap();
    let other = body.replace("b49a1a585b46c225a951e4138da2a233cdd2396867b5aeaa13f6405e7968281d", &"0".repeat(64));
    assert_ne!(other, body);
    let bad = BUNDLE.replace(body_b64, &base64_encode(other.as_bytes()));
    assert!(verify_blob(FILE, &bad, WHO, ISSUER).is_err());
}

#[test]
fn the_ergon_release_identity_is_not_cosigns() {
    let e = verify_blob(
        FILE,
        BUNDLE,
        "https://github.com/cayleb-james2008/ergon/.github/workflows/release.yml@refs/",
        "https://token.actions.githubusercontent.com",
    )
    .unwrap_err();
    assert!(e.contains("signed through"), "{e}");
}
