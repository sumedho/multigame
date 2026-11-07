//! A self-signed WebTransport certificate that survives server restarts.
//!
//! Browsers only accept a self-signed WebTransport certificate if they're given its SHA-256
//! digest, and only if it's valid for at most 14 days. Generating a new one on every start would
//! change the browser URL each time, so we keep it in a directory (default `target/dev-cert`) and
//! reuse it until it's 13 days old or the certificate names change.

use std::path::Path;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use wtransport::Identity;
use wtransport::tls::{Certificate, CertificateChain, PrivateKey};

const MAX_AGE: Duration = Duration::from_secs(13 * 24 * 3600);

/// Load the saved certificate, or generate and save a new one. Returns it with its hex digest.
pub fn dev_identity(dir: &Path, sans: &[String]) -> (Identity, String) {
    match load(dir, sans) {
        Some(identity) => {
            let digest = digest(&identity);
            (identity, digest)
        }
        None => {
            let identity = Identity::self_signed(sans).expect("failed to generate self-signed certificate");
            if let Err(e) = save(dir, sans, &identity) {
                eprintln!("warning: couldn't save dev certificate to {}: {e}", dir.display());
            }
            let digest = digest(&identity);
            (identity, digest)
        }
    }
}

/// Hex SHA-256 of the certificate, as browsers' `serverCertificateHashes` want it.
pub fn digest(identity: &Identity) -> String {
    identity.certificate_chain().as_slice()[0]
        .hash()
        .as_ref()
        .iter()
        .map(|b| format!("{b:02X}"))
        .collect()
}

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs()
}

fn load(dir: &Path, sans: &[String]) -> Option<Identity> {
    let meta = std::fs::read_to_string(dir.join("meta.txt")).ok()?;
    let mut lines = meta.lines();
    let created: u64 = lines.next()?.parse().ok()?;
    let saved_sans = lines.next()?;
    if now().saturating_sub(created) > MAX_AGE.as_secs() || saved_sans != sans.join(",") {
        return None;
    }
    let cert = Certificate::from_der(std::fs::read(dir.join("cert.der")).ok()?).ok()?;
    let key = PrivateKey::from_der_pkcs8(std::fs::read(dir.join("key.der")).ok()?);
    Some(Identity::new(CertificateChain::new(vec![cert]), key))
}

fn save(dir: &Path, sans: &[String], identity: &Identity) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    std::fs::write(dir.join("cert.der"), identity.certificate_chain().as_slice()[0].der())?;
    std::fs::write(dir.join("key.der"), identity.private_key().secret_der())?;
    std::fs::write(dir.join("digest.txt"), digest(identity))?;
    std::fs::write(dir.join("meta.txt"), format!("{}\n{}\n", now(), sans.join(",")))
}
