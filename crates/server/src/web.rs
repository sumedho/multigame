//! Serving the browser client from the game server, so one program is all there is to deploy.
//!
//! The files are the client's release build (`scripts/package.sh` builds it and embeds it in the
//! server with the `bundle-client` feature), or a directory given with `--web-dir`. Browsers only
//! run the game (WebTransport, WebGPU) on `localhost` or over HTTPS, so one port takes both:
//!
//! - HTTPS (a TLS handshake): served with the game's certificate. That's a real one
//!   (`--tls-cert`/`--tls-key`, say from Let's Encrypt) for play over the internet, or the
//!   self-signed one on a LAN (players accept the browser's warning once).
//! - Plain HTTP: served to `localhost` (playing on the server's own machine); anyone else is sent
//!   to the HTTPS address.
//!
//! The page is told how to reach the game: `index.html` gets a small script that puts the game
//! port, the certificate digest (for a self-signed certificate) and the map into the URL's `#`,
//! where the client reads them. So players only need `https://host:port/`.
//!
//! A thread per connection; it's a handful of files (the big one, the `.wasm`, is sent gzipped
//! if there's a `.gz` of it and the browser takes gzip).

use rustls::ServerConfig;
use rustls::pki_types::{CertificateDer, PrivateKeyDer};
use std::borrow::Cow;
use std::io::{self, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

/// The client's files, embedded at build time (`bundle-client`): (path, contents).
#[cfg(feature = "bundle-client")]
static EMBEDDED: &[(&str, &[u8])] = include!(concat!(env!("OUT_DIR"), "/client_files.rs"));
#[cfg(not(feature = "bundle-client"))]
static EMBEDDED: &[(&str, &[u8])] = &[];

/// Whether this build has the browser client in it.
pub fn has_embedded_client() -> bool {
    !EMBEDDED.is_empty()
}

/// Where the files come from.
#[derive(Clone, Debug)]
pub enum Files {
    Embedded,
    Dir(PathBuf),
}

impl Files {
    fn get(&self, path: &str) -> Option<Cow<'static, [u8]>> {
        match self {
            Files::Embedded => EMBEDDED.iter().find(|(p, _)| *p == path).map(|(_, b)| Cow::Borrowed(*b)),
            Files::Dir(dir) => std::fs::read(dir.join(path)).ok().map(Cow::Owned),
        }
    }
}

/// What the page needs to know to join, put into its URL.
#[derive(Clone, Debug)]
pub struct Join {
    pub game_port: u16,
    /// Hex SHA-256 of a self-signed certificate (`None` with a real one, which browsers check
    /// the usual way).
    pub digest: Option<String>,
    pub map: String,
}

#[derive(Clone)]
pub struct WebConfig {
    pub bind: SocketAddr,
    pub files: Files,
    pub tls: Arc<ServerConfig>,
    pub join: Join,
}

/// The TLS setup for the web page, from the game's certificate chain and key.
pub fn tls_config(chain: Vec<CertificateDer<'static>>, key: PrivateKeyDer<'static>) -> Result<Arc<ServerConfig>, String> {
    let mut config = ServerConfig::builder_with_provider(Arc::new(rustls::crypto::ring::default_provider()))
        .with_safe_default_protocol_versions()
        .map_err(|e| e.to_string())?
        .with_no_client_auth()
        .with_single_cert(chain, key)
        .map_err(|e| format!("the certificate and key don't work together: {e}"))?;
    config.alpn_protocols = vec![b"http/1.1".to_vec()];
    Ok(Arc::new(config))
}

/// Most connections at once (a browser opens a few; anything past this is dropped).
const MAX_CONNECTIONS: usize = 128;
/// Longest request head we read.
const MAX_HEAD: usize = 16 * 1024;

/// Start serving in the background. Returns the address it's listening on.
pub fn serve(config: WebConfig) -> io::Result<SocketAddr> {
    let listener = TcpListener::bind(config.bind)?;
    let addr = listener.local_addr()?;
    let config = Arc::new(config);
    let open = Arc::new(AtomicUsize::new(0));
    std::thread::Builder::new().name("web".into()).spawn(move || {
        for stream in listener.incoming() {
            let Ok(stream) = stream else { continue };
            if open.load(Ordering::Relaxed) >= MAX_CONNECTIONS {
                continue;
            }
            open.fetch_add(1, Ordering::Relaxed);
            let (config, open) = (config.clone(), open.clone());
            let spawned = std::thread::Builder::new().name("web-conn".into()).spawn(move || {
                let _ = connection(stream, &config);
                open.fetch_sub(1, Ordering::Relaxed);
            });
            if spawned.is_err() {
                // (The closure, and with it the count, went with the failed spawn.)
                break;
            }
        }
    })?;
    Ok(addr)
}

fn connection(stream: TcpStream, config: &WebConfig) -> io::Result<()> {
    stream.set_read_timeout(Some(Duration::from_secs(30)))?;
    stream.set_write_timeout(Some(Duration::from_secs(120)))?;
    stream.set_nodelay(true)?;
    // A TLS handshake starts with a 0x16 byte; an HTTP request with a letter.
    let mut first = [0u8; 1];
    if stream.peek(&mut first)? == 0 {
        return Ok(());
    }
    if first[0] == 0x16 {
        let tls = rustls::ServerConnection::new(config.tls.clone()).map_err(io::Error::other)?;
        let mut stream = rustls::StreamOwned::new(tls, stream);
        exchange(&mut stream, config, true)
    } else {
        let mut stream = stream;
        exchange(&mut stream, config, false)
    }
}

/// One parsed request.
struct Request {
    method: String,
    path: String,
    host: Option<String>,
    gzip: bool,
    close: bool,
}

/// Requests and responses on one connection until either side is done.
fn exchange<S: Read + Write>(stream: &mut S, config: &WebConfig, secure: bool) -> io::Result<()> {
    let mut buf: Vec<u8> = Vec::new();
    loop {
        let Some(head_len) = read_head(stream, &mut buf)? else { return Ok(()) };
        let request = parse(&buf[..head_len]);
        buf.drain(..head_len);
        let Some(request) = request else {
            return respond(stream, "400 Bad Request", "text/plain", &[], b"bad request\n", false, true);
        };
        let head_only = request.method == "HEAD";
        if request.method != "GET" && !head_only {
            return respond(stream, "405 Method Not Allowed", "text/plain", &[("Allow", "GET, HEAD")], b"", head_only, true);
        }
        // Plain HTTP is only good for playing on this machine: browsers won't run the game from
        // an http:// page anywhere else.
        if !secure && !request.host.as_deref().is_some_and(is_local_host) {
            let host = request.host.clone().unwrap_or_default();
            let location = format!("https://{host}{}", request.path);
            respond(stream, "301 Moved Permanently", "text/plain", &[("Location", &location)], b"", head_only, request.close)?;
        } else {
            serve_file(stream, config, &request, head_only)?;
        }
        if request.close {
            return Ok(());
        }
    }
}

/// Read until the end of a request head (`\r\n\r\n`); its length, or `None` at the end of the
/// connection.
fn read_head<S: Read>(stream: &mut S, buf: &mut Vec<u8>) -> io::Result<Option<usize>> {
    loop {
        if let Some(i) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            return Ok(Some(i + 4));
        }
        if buf.len() > MAX_HEAD {
            return Err(io::Error::other("request head too long"));
        }
        let mut chunk = [0u8; 4096];
        match stream.read(&mut chunk) {
            Ok(0) => return Ok(None),
            Ok(n) => buf.extend_from_slice(&chunk[..n]),
            Err(e) if matches!(e.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut | io::ErrorKind::UnexpectedEof) => {
                return Ok(None);
            }
            Err(e) => return Err(e),
        }
    }
}

fn parse(head: &[u8]) -> Option<Request> {
    let text = std::str::from_utf8(head).ok()?;
    let mut lines = text.split("\r\n");
    let mut first = lines.next()?.split(' ');
    let (method, target, version) = (first.next()?, first.next()?, first.next()?);
    let mut request = Request {
        method: method.to_string(),
        path: target.split(['?', '#']).next().unwrap_or("/").to_string(),
        host: None,
        gzip: false,
        // HTTP/1.0 closes unless asked not to.
        close: version == "HTTP/1.0",
    };
    for line in lines {
        let Some((name, value)) = line.split_once(':') else { continue };
        let value = value.trim();
        match name.trim().to_ascii_lowercase().as_str() {
            "host" => request.host = Some(value.to_string()),
            "accept-encoding" => request.gzip = value.split(',').any(|e| e.trim().split(';').next() == Some("gzip")),
            "connection" => request.close = value.eq_ignore_ascii_case("close") || (request.close && !value.eq_ignore_ascii_case("keep-alive")),
            _ => {}
        }
    }
    Some(request)
}

/// A `Host` header naming this machine (`localhost`, `127.0.0.1`, `[::1]`, with any port).
fn is_local_host(host: &str) -> bool {
    let name = if let Some(rest) = host.strip_prefix('[') {
        rest.split(']').next().unwrap_or("")
    } else {
        host.rsplit_once(':').map_or(host, |(h, _)| h)
    };
    name.eq_ignore_ascii_case("localhost") || name.parse::<std::net::IpAddr>().is_ok_and(|ip| ip.is_loopback())
}

fn serve_file<S: Write>(stream: &mut S, config: &WebConfig, request: &Request, head_only: bool) -> io::Result<()> {
    let path = request.path.trim_start_matches('/');
    let path = if path.is_empty() { "index.html" } else { path };
    // Only plain names in the client's directory.
    if path.split('/').any(|part| part.is_empty() || part == "." || part == "..") || path.contains('\\') {
        return respond(stream, "404 Not Found", "text/plain", &[], b"not found\n", head_only, request.close);
    }
    if path == "index.html" {
        let Some(page) = config.files.get("index.html") else {
            return respond(stream, "404 Not Found", "text/plain", &[], b"not found\n", head_only, request.close);
        };
        let page = with_join_script(&String::from_utf8_lossy(&page), &config.join);
        return respond(stream, "200 OK", "text/html; charset=utf-8", &[("Cache-Control", "no-cache")], page.as_bytes(), head_only, request.close);
    }
    let kind = content_type(path);
    // The build's file names have a hash in them, so a copy can be kept a long time.
    let cache = ("Cache-Control", "public, max-age=86400");
    if request.gzip
        && let Some(body) = config.files.get(&format!("{path}.gz"))
    {
        return respond(stream, "200 OK", kind, &[cache, ("Content-Encoding", "gzip"), ("Vary", "Accept-Encoding")], &body, head_only, request.close);
    }
    match config.files.get(path) {
        Some(body) => respond(stream, "200 OK", kind, &[cache, ("Vary", "Accept-Encoding")], &body, head_only, request.close),
        // (Browsers ask for one; there isn't one, and a 404 shows as an error in the console.)
        None if path == "favicon.ico" => respond(stream, "204 No Content", "text/plain", &[cache], b"", head_only, request.close),
        None => respond(stream, "404 Not Found", "text/plain", &[], b"not found\n", head_only, request.close),
    }
}

fn content_type(path: &str) -> &'static str {
    match path.rsplit_once('.').map(|(_, ext)| ext.to_ascii_lowercase()).as_deref() {
        Some("html") => "text/html; charset=utf-8",
        Some("js") => "text/javascript; charset=utf-8",
        Some("wasm") => "application/wasm",
        Some("css") => "text/css; charset=utf-8",
        Some("json") => "application/json",
        Some("png") => "image/png",
        Some("svg") => "image/svg+xml",
        Some("ico") => "image/x-icon",
        Some("txt") => "text/plain; charset=utf-8",
        _ => "application/octet-stream",
    }
}

fn respond<S: Write>(
    stream: &mut S,
    status: &str,
    kind: &str,
    headers: &[(&str, &str)],
    body: &[u8],
    head_only: bool,
    close: bool,
) -> io::Result<()> {
    let mut head = format!(
        "HTTP/1.1 {status}\r\nContent-Type: {kind}\r\nContent-Length: {}\r\nX-Content-Type-Options: nosniff\r\nConnection: {}\r\n",
        body.len(),
        if close { "close" } else { "keep-alive" }
    );
    for (name, value) in headers {
        head += &format!("{name}: {value}\r\n");
    }
    head += "\r\n";
    stream.write_all(head.as_bytes())?;
    if !head_only {
        stream.write_all(body)?;
    }
    stream.flush()
}

/// The page with a script, first thing in its `<head>` (before the game loads), that puts how to
/// join into the URL's `#`: the game port, the certificate digest (or none) and the map. Anything
/// else already there (`name=`, say) is kept.
pub fn with_join_script(page: &str, join: &Join) -> String {
    let digest = match &join.digest {
        Some(d) => format!("p.set('digest','{}');", js_safe(d)),
        None => "p.delete('digest');".to_string(),
    };
    let script = format!(
        "<script>(function(){{var p=new URLSearchParams(location.hash.slice(1));p.set('port','{}');{digest}p.set('map','{}');history.replaceState(null,'','#'+p.toString());}})();</script>",
        join.game_port,
        js_safe(&join.map),
    );
    match page.find("<head>") {
        Some(i) => format!("{}{script}{}", &page[..i + 6], &page[i + 6..]),
        None => format!("{script}{page}"),
    }
}

/// Only characters that can't break out of a JS string (hex digests and map ids are all this).
fn js_safe(s: &str) -> String {
    s.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_').collect()
}

/// This machine's address on its network (the one it would use to reach the internet), for
/// telling LAN players where to go. Nothing is sent.
pub fn lan_ip() -> Option<std::net::IpAddr> {
    let socket = std::net::UdpSocket::bind("0.0.0.0:0").ok()?;
    socket.connect("192.0.2.1:9").ok()?;
    let ip = socket.local_addr().ok()?.ip();
    (!ip.is_unspecified() && !ip.is_loopback()).then_some(ip)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_page_learns_how_to_join_before_the_game_loads() {
        let page = "<!DOCTYPE html><html><head><title>x</title><script type=\"module\">init()</script></head></html>";
        let join = Join { game_port: 5888, digest: Some("AB12".into()), map: "atoll".into() };
        let out = with_join_script(page, &join);
        let script = out.find("p.set('port','5888')").unwrap();
        assert!(script < out.find("init()").unwrap(), "before the game's own script");
        assert!(out.contains("p.set('digest','AB12')") && out.contains("p.set('map','atoll')"));
        let real = with_join_script(page, &Join { digest: None, ..join });
        assert!(real.contains("p.delete('digest')"));
    }

    #[test]
    fn only_this_machine_gets_plain_http() {
        for host in ["localhost", "localhost:8090", "127.0.0.1:8090", "[::1]:8090", "LOCALHOST"] {
            assert!(is_local_host(host), "{host}");
        }
        for host in ["192.168.1.20:8090", "game.example.com", "example.com:8090", "[2001:db8::1]:8090"] {
            assert!(!is_local_host(host), "{host}");
        }
    }

    #[test]
    fn requests_are_parsed() {
        let r = parse(b"GET /client_bg.wasm?x=1 HTTP/1.1\r\nHost: a:1\r\nAccept-Encoding: br, gzip;q=0.9\r\n\r\n").unwrap();
        assert_eq!((r.method.as_str(), r.path.as_str(), r.host.as_deref(), r.gzip, r.close), ("GET", "/client_bg.wasm", Some("a:1"), true, false));
        let r = parse(b"GET / HTTP/1.1\r\nConnection: close\r\n\r\n").unwrap();
        assert!(r.close && !r.gzip);
    }

    /// Over real sockets: the page from a directory, a file gzipped, `..` refused, and plain
    /// HTTP from elsewhere sent to HTTPS.
    #[test]
    fn it_serves_the_client() {
        let dir = std::env::temp_dir().join(format!("multigame-web-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("index.html"), "<html><head></head><body>game</body></html>").unwrap();
        std::fs::write(dir.join("client.wasm"), b"\0asm").unwrap();
        std::fs::write(dir.join("client.wasm.gz"), b"gzipped").unwrap();
        let identity = wtransport::Identity::self_signed(["localhost"]).unwrap();
        let chain = vec![CertificateDer::from(identity.certificate_chain().as_slice()[0].der().to_vec())];
        let key = PrivateKeyDer::Pkcs8(identity.private_key().secret_der().to_vec().into());
        let addr = serve(WebConfig {
            bind: "127.0.0.1:0".parse().unwrap(),
            files: Files::Dir(dir.clone()),
            tls: tls_config(chain, key).unwrap(),
            join: Join { game_port: 5888, digest: Some("AB".into()), map: "narrows".into() },
        })
        .unwrap();
        let get = |path: &str, host: &str, extra: &str| {
            let mut s = TcpStream::connect(addr).unwrap();
            write!(s, "GET {path} HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\n{extra}\r\n").unwrap();
            let mut out = String::new();
            s.read_to_string(&mut out).unwrap();
            out
        };
        let page = get("/", "localhost:8090", "");
        assert!(page.starts_with("HTTP/1.1 200") && page.contains("p.set('map','narrows')") && page.contains("game"), "{page}");
        let wasm = get("/client.wasm", "localhost", "Accept-Encoding: gzip\r\n");
        assert!(wasm.contains("Content-Type: application/wasm") && wasm.contains("Content-Encoding: gzip") && wasm.ends_with("gzipped"), "{wasm}");
        assert!(get("/../secret", "localhost", "").starts_with("HTTP/1.1 404"));
        let lan = get("/", "192.168.1.20:8090", "");
        assert!(lan.starts_with("HTTP/1.1 301") && lan.contains("Location: https://192.168.1.20:8090/"), "{lan}");
        std::fs::remove_dir_all(dir).ok();
    }
}
