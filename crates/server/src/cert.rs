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

/// A real certificate (say from Let's Encrypt: `fullchain.pem` and `privkey.pem`), for the game
/// and the web page. Browsers check it the usual way, so no digest is needed.
pub fn load_identity(cert: &Path, key: &Path) -> Result<Identity, String> {
    let runtime = tokio::runtime::Builder::new_current_thread().build().map_err(|e| e.to_string())?;
    runtime.block_on(Identity::load_pemfiles(cert, key)).map_err(|e| format!("{e}"))
}

/// The certificate chain and key in rustls's terms, for HTTPS (`web.rs`): from the PEM files for
/// a real certificate, or from the self-signed one (whose key is PKCS#8).
pub fn tls_parts(
    files: Option<(&Path, &Path)>,
    identity: &Identity,
) -> Result<(Vec<rustls::pki_types::CertificateDer<'static>>, rustls::pki_types::PrivateKeyDer<'static>), String> {
    use rustls::pki_types::pem::PemObject;
    use rustls::pki_types::{CertificateDer, PrivateKeyDer};
    match files {
        Some((cert, key)) => {
            let chain = CertificateDer::pem_file_iter(cert)
                .and_then(|certs| certs.collect::<Result<Vec<_>, _>>())
                .map_err(|e| format!("{}: {e}", cert.display()))?;
            let key = PrivateKeyDer::from_pem_file(key).map_err(|e| format!("{}: {e}", key.display()))?;
            Ok((chain, key))
        }
        None => Ok((
            identity.certificate_chain().as_slice().iter().map(|c| CertificateDer::from(c.der().to_vec())).collect(),
            PrivateKeyDer::Pkcs8(identity.private_key().secret_der().to_vec().into()),
        )),
    }
}
