//! Offline check of a Sigstore bundle (what `cosign sign-blob --bundle` writes) for one file.
//!
//! A bundle holds a short-lived Fulcio certificate naming who signed, the signature over the
//! file, and a Rekor transparency-log entry with the log's signed promise (SET) of when it was
//! logged. `verify_blob` accepts the file only when all of these hold, against the Sigstore
//! public-good trusted root embedded below:
//! the certificate chains to a Fulcio CA that was valid at the logged time and is for code
//! signing; the SET is signed by a Rekor key valid at that time; the logged entry is for this
//! file, this signature and this certificate; the signature is the certificate's over the file;
//! and the certificate names the expected identity and OIDC issuer.

use crate::tripwire::{base64_decode, sha256};
use rustls_pki_types::{CertificateDer, SubjectPublicKeyInfoDer, UnixTime};
use serde_json::Value;
use std::time::Duration;
use webpki::ring::{ECDSA_P256_SHA256, ECDSA_P256_SHA384, ECDSA_P384_SHA256, ECDSA_P384_SHA384};

const TRUSTED_ROOT: &str = include_str!("sigstore_trusted_root.json");

const BUNDLE_TYPES: [&str; 4] = [
    "application/vnd.dev.sigstore.bundle.v0.3+json",
    "application/vnd.dev.sigstore.bundle+json;version=0.3",
    "application/vnd.dev.sigstore.bundle+json;version=0.2",
    "application/vnd.dev.sigstore.bundle.v0.2+json",
];

/// id-kp-codeSigning, 1.3.6.1.5.5.7.3.3
const EKU_CODE_SIGNING: &[u8] = &[0x2b, 0x06, 0x01, 0x05, 0x05, 0x07, 0x03, 0x03];
/// subjectAltName, 2.5.29.17
const OID_SAN: &[u8] = &[0x55, 0x1d, 0x11];
/// Fulcio OIDC issuer (v2, DER UTF8String), 1.3.6.1.4.1.57264.1.8
const OID_ISSUER_V2: &[u8] = &[0x2b, 0x06, 0x01, 0x04, 0x01, 0x83, 0xbf, 0x30, 0x01, 0x08];
/// Fulcio OIDC issuer (legacy, raw string), 1.3.6.1.4.1.57264.1.1
const OID_ISSUER_V1: &[u8] = &[0x2b, 0x06, 0x01, 0x04, 0x01, 0x83, 0xbf, 0x30, 0x01, 0x01];

/// Checks that `bundle_json` is a valid Sigstore signature over `artifact` by a certificate whose
/// SAN (URI or email) starts with `identity_prefix` and whose OIDC issuer is exactly `issuer`.
pub fn verify_blob(artifact: &[u8], bundle_json: &str, identity_prefix: &str, issuer: &str) -> Result<(), String> {
    let b: Value = serde_json::from_str(bundle_json).map_err(|e| format!("bundle is not JSON: {e}"))?;
    let root: Value = serde_json::from_str(TRUSTED_ROOT).map_err(|e| format!("trusted root: {e}"))?;
    if !BUNDLE_TYPES.contains(&b["mediaType"].as_str().unwrap_or("")) {
        return Err("bundle has an unknown mediaType".into());
    }
    let vm = &b["verificationMaterial"];
    let leaf_b64 = vm["certificate"]["rawBytes"]
        .as_str()
        .or(vm["x509CertificateChain"]["certificates"][0]["rawBytes"].as_str())
        .ok_or("bundle has no signing certificate")?;
    let leaf = b64(leaf_b64)?;
    let sig = b64(b["messageSignature"]["signature"].as_str().ok_or("bundle has no message signature")?)?;
    let digest = sha256(artifact);
    if let Some(d) = b["messageSignature"]["messageDigest"]["digest"].as_str() {
        if b64(d)? != digest {
            return Err("bundle digest does not match the file".into());
        }
    }

    // c. the log's signed promise, which also fixes the time everything else is checked at
    let entry = &vm["tlogEntries"][0];
    let num = |v: &Value| v.as_str().and_then(|s| s.parse::<u64>().ok()).or(v.as_u64());
    let time = num(&entry["integratedTime"]).ok_or("log entry has no integratedTime")?;
    let index = num(&entry["logIndex"]).ok_or("log entry has no logIndex")?;
    let log_id = b64(entry["logId"]["keyId"].as_str().ok_or("log entry has no logId")?)?;
    let body_b64 = entry["canonicalizedBody"].as_str().ok_or("log entry has no body")?;
    let set = b64(entry["inclusionPromise"]["signedEntryTimestamp"].as_str().ok_or("log entry has no inclusion promise")?)?;
    let log_key = root["tlogs"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|t| {
            let spki = b64(t["publicKey"]["rawBytes"].as_str()?).ok()?;
            (sha256(&spki)[..] == log_id[..] && valid_at(&t["publicKey"]["validFor"], time)).then_some((spki, t["publicKey"]["keyDetails"].clone()))
        })
        .next()
        .ok_or("the log entry is not from a trusted Rekor log")?;
    if log_key.1 != "PKIX_ECDSA_P256_SHA_256" {
        return Err("unsupported Rekor key type".into());
    }
    let payload = format!("{{\"body\":\"{body_b64}\",\"integratedTime\":{time},\"logID\":\"{}\",\"logIndex\":{index}}}", hex(&log_id));
    let spki = SubjectPublicKeyInfoDer::from(&log_key.0[..]);
    webpki::RawPublicKeyEntity::try_from(&spki)
        .and_then(|k| k.verify_signature(ECDSA_P256_SHA256, payload.as_bytes(), &set))
        .map_err(|_| "the log's signed entry timestamp does not verify")?;

    // d. the logged entry is for this file, this signature and this certificate
    let body: Value = serde_json::from_slice(&b64(body_b64)?).map_err(|_| "log entry body is not JSON")?;
    if body["kind"] != "hashedrekord" || body["apiVersion"] != "0.0.1" {
        return Err("log entry is not a hashedrekord 0.0.1".into());
    }
    let spec = &body["spec"];
    if spec["data"]["hash"]["algorithm"] != "sha256" || spec["data"]["hash"]["value"].as_str() != Some(hex(&digest).as_str()) {
        return Err("the log entry is for a different file".into());
    }
    if b64(spec["signature"]["content"].as_str().unwrap_or(""))? != sig {
        return Err("the log entry has a different signature".into());
    }
    let pem = b64(spec["signature"]["publicKey"]["content"].as_str().unwrap_or(""))?;
    let pem = String::from_utf8_lossy(&pem);
    let pem_body: String = pem.lines().filter(|l| !l.starts_with("-----")).collect();
    if b64(&pem_body)? != leaf {
        return Err("the log entry has a different certificate".into());
    }

    // b. the certificate chains to a Fulcio CA valid at the logged time, for code signing
    let mut anchors_der = Vec::new();
    let mut inter_der = Vec::new();
    for ca in root["certificateAuthorities"].as_array().into_iter().flatten().filter(|ca| valid_at(&ca["validFor"], time)) {
        let mut certs: Vec<Vec<u8>> = ca["certChain"]["certificates"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|c| b64(c["rawBytes"].as_str().unwrap_or("")))
            .collect::<Result<_, _>>()?;
        if let Some(top) = certs.pop() {
            anchors_der.push(top);
            inter_der.extend(certs);
        }
    }
    let anchor_certs: Vec<CertificateDer> = anchors_der.iter().map(|d| CertificateDer::from(&d[..])).collect();
    let anchors = anchor_certs
        .iter()
        .map(webpki::anchor_from_trusted_cert)
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| format!("trusted root CA: {e}"))?;
    let inters: Vec<CertificateDer> = inter_der.iter().map(|d| CertificateDer::from(&d[..])).collect();
    let leaf_der = CertificateDer::from(&leaf[..]);
    let ee = webpki::EndEntityCert::try_from(&leaf_der).map_err(|e| format!("signing certificate: {e}"))?;
    ee.verify_for_usage(
        &[ECDSA_P256_SHA256, ECDSA_P256_SHA384, ECDSA_P384_SHA256, ECDSA_P384_SHA384],
        &anchors,
        &inters,
        UnixTime::since_unix_epoch(Duration::from_secs(time)),
        webpki::KeyUsage::required(EKU_CODE_SIGNING),
        None,
        None,
    )
    .map_err(|e| format!("the signing certificate is not from Fulcio: {e}"))?;

    // e. the signature is the certificate's, over the file
    ee.verify_signature(ECDSA_P256_SHA256, artifact, &sig)
        .map_err(|_| "the signature does not match the file")?;

    // f. who signed
    let exts = extensions(&leaf)?;
    let ext = |oid: &[u8]| exts.iter().find(|(o, _)| *o == oid).map(|(_, v)| *v);
    let got_issuer = match (ext(OID_ISSUER_V2), ext(OID_ISSUER_V1)) {
        (Some(v), _) => match der(v)? {
            (0x0c, s, []) => s,
            _ => return Err("bad issuer extension".into()),
        },
        (None, Some(v)) => v,
        _ => return Err("the certificate names no OIDC issuer".into()),
    };
    if got_issuer != issuer.as_bytes() {
        return Err(format!("signed through {}, not {issuer}", String::from_utf8_lossy(got_issuer)));
    }
    let mut names = Vec::new();
    if let Some(v) = ext(OID_SAN) {
        let (_, mut rest, _) = der(v)?;
        while !rest.is_empty() {
            let (tag, name, next) = der(rest)?;
            if tag == 0x81 || tag == 0x86 {
                names.push(String::from_utf8_lossy(name).to_string());
            }
            rest = next;
        }
    }
    if !names.iter().any(|n| n.starts_with(identity_prefix)) {
        return Err(format!("signed by {}, not {identity_prefix}", names.join(", ")));
    }
    Ok(())
}

fn b64(s: &str) -> Result<Vec<u8>, String> {
    base64_decode(s).ok_or_else(|| "bad base64 in bundle".to_string())
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

/// Whether a trusted-root `validFor` {start, end?} covers `t` (unix seconds).
fn valid_at(v: &Value, t: u64) -> bool {
    let at = |k: &str| v[k].as_str().and_then(rfc3339_secs);
    at("start").is_some_and(|s| s <= t) && v["end"].as_str().is_none_or(|_| at("end").is_some_and(|e| t <= e))
}

/// `YYYY-MM-DDTHH:MM:SS...Z` to unix seconds (fractions dropped).
pub(crate) fn rfc3339_secs(s: &str) -> Option<u64> {
    let n = |r: std::ops::Range<usize>| s.get(r)?.parse::<i64>().ok();
    let (y, m, d) = (n(0..4)?, n(5..7)?, n(8..10)?);
    let yy = if m <= 2 { y - 1 } else { y };
    let era = yy.div_euclid(400);
    let yoe = yy - era * 400;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    let days = era * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719_468;
    u64::try_from(days * 86_400 + n(11..13)? * 3600 + n(14..16)? * 60 + n(17..19)?).ok()
}

/// One DER element: (tag, contents, what follows).
fn der(i: &[u8]) -> Result<(u8, &[u8], &[u8]), String> {
    let bad = || "bad DER in certificate".to_string();
    let (&tag, i) = i.split_first().ok_or_else(bad)?;
    let (&l, mut i) = i.split_first().ok_or_else(bad)?;
    let len = if l < 0x80 {
        l as usize
    } else {
        let k = (l & 0x7f) as usize;
        if k == 0 || k > 4 || i.len() < k {
            return Err(bad());
        }
        let len = i[..k].iter().fold(0usize, |a, &b| (a << 8) | b as usize);
        i = &i[k..];
        len
    };
    if i.len() < len {
        return Err(bad());
    }
    Ok((tag, &i[..len], &i[len..]))
}

/// An extension's OID and value.
type Ext<'a> = (&'a [u8], &'a [u8]);

/// The extensions of a certificate.
fn extensions(cert: &[u8]) -> Result<Vec<Ext<'_>>, String> {
    let (_, cert, _) = der(cert)?;
    let (_, mut tbs, _) = der(cert)?;
    let mut out = Vec::new();
    while !tbs.is_empty() {
        let (tag, val, rest) = der(tbs)?;
        tbs = rest;
        if tag != 0xa3 {
            continue;
        }
        let (_, mut list, _) = der(val)?;
        while !list.is_empty() {
            let (_, ext, rest) = der(list)?;
            list = rest;
            let (_, oid, mut ext) = der(ext)?;
            let (mut tag, mut v, after) = der(ext)?;
            if tag == 0x01 {
                ext = after;
                (tag, v, _) = der(ext)?;
            }
            if tag == 0x04 {
                out.push((oid, v));
            }
        }
    }
    Ok(out)
}
