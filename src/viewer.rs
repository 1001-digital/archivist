//! One short-lived origin per artwork. The WebView never receives the node API address.
use crate::{kubo::Node, media};
use anyhow::{Context, Result, ensure};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use rune::{El, NativeView};
use std::{
    ffi::CString,
    io::{Read, Write},
    net::{TcpListener, TcpStream},
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    thread,
    time::Duration,
};
pub fn image(b: &[u8]) -> bool {
    // Rune decodes these thumbnails. AVIF playback uses system WebKit.
    matches!(
        mime("", b),
        "image/png" | "image/bmp" | "image/jpeg" | "image/gif" | "image/webp" | "image/svg+xml"
    )
}
pub fn svg(b: &[u8]) -> bool {
    // Requiring an SVG root excludes inline icons in HTML pages and JSON strings.
    let head = String::from_utf8_lossy(&b[..b.len().min(4096)]);
    let mut rest = head.trim_start_matches('\u{feff}').trim_start();
    loop {
        let end = if rest.starts_with("<?") {
            "?>"
        } else if rest.starts_with("<!--") {
            "-->"
        } else if rest.starts_with("<!DOCTYPE svg") {
            ">"
        } else {
            return rest
                .strip_prefix("<svg")
                .is_some_and(|s| s.starts_with([' ', '\n', '\r', '\t', '/', '>']));
        };
        let Some((_, tail)) = rest.split_once(end) else {
            return false;
        };
        rest = tail.trim_start();
    }
}
pub fn mime(name: &str, b: &[u8]) -> &'static str {
    if b.starts_with(b"\x89PNG\r\n\x1a\n") {
        return "image/png";
    }
    if b.starts_with(b"BM") && b.len() >= 26 && b[6..10] == [0; 4] {
        return "image/bmp";
    }
    if b.starts_with(&[255, 216, 255]) {
        return "image/jpeg";
    }
    if b.starts_with(b"GIF87a") || b.starts_with(b"GIF89a") {
        return "image/gif";
    }
    if b.starts_with(b"glTF") {
        return "model/gltf-binary";
    }
    if b.starts_with(b"RIFF") && b.get(8..12) == Some(b"WEBP") {
        return "image/webp";
    }
    if matches!(b.get(4..12), Some(b"ftypavif" | b"ftypavis")) {
        return "image/avif";
    }
    if b.get(4..8) == Some(b"ftyp") {
        return if b.get(8..11) == Some(b"M4A") {
            "audio/mp4"
        } else {
            "video/mp4"
        };
    }
    if b.starts_with(b"fLaC") {
        return "audio/flac";
    }
    if b.starts_with(b"ID3") || b.starts_with(&[0xff, 0xfb]) {
        return "audio/mpeg";
    }
    if b.starts_with(b"OggS") {
        return "audio/ogg";
    }
    if b.starts_with(b"RIFF") {
        return "audio/wav";
    }
    if b.starts_with(&[0x1a, 0x45, 0xdf, 0xa3]) {
        return "video/webm";
    }
    if name.ends_with(".js") || name.ends_with(".mjs") {
        return "text/javascript";
    }
    if name.ends_with(".css") {
        return "text/css";
    }
    if svg(b) {
        return "image/svg+xml";
    }
    let head = String::from_utf8_lossy(&b[..b.len().min(4096)]).to_ascii_lowercase();
    let head = head.trim_start_matches('\u{feff}').trim_start();
    // A JSON description or data URI may contain an entire HTML document.
    // Never let nested markup turn the metadata itself into an executable page.
    if head.starts_with(['{', '[']) {
        if head.starts_with('{')
            && head.contains("\"asset\"")
            && head.contains("\"version\"")
            && (name.ends_with(".gltf")
                || head.contains("\"scenes\"")
                || head.contains("\"nodes\""))
        {
            return "model/gltf+json";
        }
        return "application/json";
    }
    if head.starts_with('<')
        && [
            "<!doctype html",
            "<html",
            "<head",
            "<body",
            "<script",
            "<canvas",
            "<div",
            "<meta",
            "<style",
        ]
        .iter()
        .any(|tag| head.contains(tag))
    {
        return "text/html";
    }
    match name
        .rsplit('.')
        .next()
        .unwrap_or("")
        .to_ascii_lowercase()
        .as_str()
    {
        "js" | "mjs" => "text/javascript",
        "css" => "text/css",
        "json" => "application/json",
        "wasm" => "application/wasm",
        "gltf" => "model/gltf+json",
        "webm" => "video/webm",
        "mp3" => "audio/mpeg",
        "flac" => "audio/flac",
        "html" | "htm" => "text/html",
        "avif" => "image/avif",
        "woff2" => "font/woff2",
        _ => "application/octet-stream",
    }
}
pub struct Document {
    media: Option<(String, u64)>,
    body: Vec<u8>,
    kind: &'static str,
    node: Node,
    dir: Option<String>,
    online: bool,
}
pub fn artwork(
    node: &Node,
    root: &std::path::Path,
    cid: &str,
    path: &str,
    online: bool,
) -> Result<Document> {
    if media::location(path) == "IPFS" {
        return prepare(node, cid, path, online);
    }
    // Remote bytes are served by the same isolated origin as local files.
    // The WebView never navigates to a URL supplied by token metadata.
    let (body, url) = if media::external(path) {
        media::download(path, 128 << 20, 90)?
    } else {
        (media::read(root, path, 64 << 20)?, String::new())
    };
    let mut kind = mime(url.split(['?', '#']).next().unwrap_or_default(), &body);
    ensure!(
        kind.starts_with("image/")
            || kind.starts_with("video/")
            || kind.starts_with("audio/")
            || kind.starts_with("model/")
            || kind == "text/html",
        "This media format cannot be displayed."
    );
    if kind == "image/svg+xml"
        && String::from_utf8_lossy(&body)
            .to_lowercase()
            .contains("<script")
    {
        kind = "text/html";
    }
    let dir =
        if online && url.starts_with("https://") && matches!(kind, "text/html" | "model/gltf+json")
        {
            Some(url)
        } else {
            None
        };
    Ok(Document {
        media: None,
        body,
        kind,
        node: node.clone(),
        dir,
        online,
    })
}

pub fn prepare(node: &Node, cid: &str, path: &str, online: bool) -> Result<Document> {
    // Explicit playback can fetch the selected file while the background
    // worker pins it. Sibling requests from scripts still use offline reads.
    let f = node.stat(cid)?;
    let file = if f.dir {
        format!("{}/index.html", f.cid)
    } else {
        f.cid.clone()
    };
    // Sniff only a prefix for large media. WebKit requests byte ranges as it plays.
    let stream = !f.dir && f.size > 4 << 20;
    let mut body = if stream {
        node.read("cat", &[("arg", &file), ("length", "4096")], 4096, 30)?
    } else {
        node.cat(&file, 64 << 20)?
    };
    let mut kind = mime(if f.dir { "index.html" } else { path }, &body);
    ensure!(
        kind != "application/json",
        "Open the metadata file to read its JSON."
    );
    let dir = if f.dir {
        Some(f.cid)
    } else if matches!(kind, "text/html" | "model/gltf+json") {
        path.rsplit_once('/').map(|(dir, _)| dir.to_owned())
    } else {
        None
    };
    if kind == "image/svg+xml"
        && String::from_utf8_lossy(&body[..body.len().min(2048)])
            .to_lowercase()
            .contains("<script")
    {
        // A scripted SVG needs a document context for playback.
        kind = "text/html";
    }
    ensure!(
        kind != "application/octet-stream",
        "This format cannot be previewed. Save a copy from Files."
    );
    let media = if stream && kind != "text/html" {
        Some((file, f.size))
    } else {
        if stream {
            body = node.cat(&file, 64 << 20)?
        }
        None
    };
    Ok(Document {
        body,
        kind,
        node: node.clone(),
        dir,
        online,
        media,
    })
}
fn csp(online: bool) -> String {
    let ext = if online { " https:" } else { "" };
    format!(
        "default-src 'none'; script-src 'self' 'unsafe-inline' 'unsafe-eval' blob:{ext}; style-src 'self' 'unsafe-inline'{ext}; img-src 'self' data: blob:{ext}; media-src 'self' data: blob:{ext}; connect-src 'self' blob: data:{ext}; font-src 'self' data:{ext}; base-uri 'none'; form-action 'none'; frame-ancestors 'none'; object-src 'none'; worker-src blob: 'self'; frame-src 'none'"
    )
}
fn byte_range(request: &str, size: u64) -> Option<(u64, u64)> {
    let (a, b) = request.strip_prefix("bytes=")?.split_once('-')?;
    let end = size.checked_sub(1)?;
    let (lo, hi) = if a.is_empty() {
        (size.saturating_sub(b.parse().ok()?), end)
    } else {
        (
            a.parse().ok()?,
            if b.is_empty() {
                end
            } else {
                end.min(b.parse().ok()?)
            },
        )
    };
    (lo <= hi).then_some((lo, hi))
}
impl Document {
    fn root(&self) -> Vec<u8> {
        if self.kind == "text/html" {
            return self.body.clone();
        }
        let element = match self.kind.split('/').next().unwrap_or_default() {
            "audio" => "<audio controls src='media'></audio>",
            "video" => "<video controls playsinline src='media'></video>",
            "model" => {
                "<script type='module' src='model.js'></script><model-viewer camera-controls src='media'></model-viewer>"
            }
            _ => "<img src='media'>",
        };
        format!("<!doctype html><meta name='viewport' content='width=device-width'><style>html,body{{margin:0;background:#171817;height:100%;display:grid;place-items:center}}img,video,model-viewer{{width:100vw;height:100vh;object-fit:contain}}audio{{width:90vw}}</style>{element}").into_bytes()
    }
    fn serve(&self, mut stream: TcpStream, base: &str, host: &str) -> Result<()> {
        // macOS inherits the listener's nonblocking flag. Each connection has
        // its own worker, so wait for WebKit to drain large assets instead of
        // dropping the response when the socket buffer fills.
        stream.set_nonblocking(false)?;
        stream.set_read_timeout(Some(Duration::from_secs(3)))?;
        stream.set_write_timeout(Some(Duration::from_secs(20)))?;
        let mut buf = [0; 16384];
        let mut len = 0;
        while len < buf.len() {
            let n = stream.read(&mut buf[len..])?;
            if n == 0 {
                break;
            }
            len += n;
            if buf[..len].windows(4).any(|s| s == b"\r\n\r\n") {
                break;
            }
        }
        let request = std::str::from_utf8(&buf[..len])?;
        let mut lines = request.lines();
        let mut first = lines.next().context("No request")?.split_whitespace();
        let method = first.next().unwrap_or("");
        let path = first.next().unwrap_or("").split('?').next().unwrap_or("");
        let headers: Vec<_> = lines
            .filter_map(|l| l.split_once(':'))
            .map(|(k, v)| (k.to_lowercase(), v.trim()))
            .collect();
        let header = |k: &str| headers.iter().find(|h| h.0 == k).map(|h| h.1);
        if !matches!(method, "HEAD" | "GET")
            || header("host") != Some(host)
            || !path.starts_with(base)
        {
            stream.write_all(b"HTTP/1.1 403 Forbidden\r\nConnection: close\r\n\r\n")?;
            return Ok(());
        }
        let name = &path[base.len()..];
        let bytes;
        #[cfg(feature = "smoke")]
        if let Some(data) = name.strip_prefix("probe/") {
            crate::smoke::probe(data);
            stream.write_all(b"HTTP/1.1 204 No Content\r\nConnection: close\r\n\r\n")?;
            return Ok(());
        }
        let (kind, data): (&str, &[u8]) = match name {
            "index.html" => {
                bytes = self.root();
                ("text/html", &bytes)
            }
            "media" if self.kind != "text/html" => (self.kind, &self.body),
            "model.js" if self.kind.starts_with("model/") => (
                "text/javascript",
                include_bytes!("../assets/model-viewer/model-viewer.min.js"),
            ),
            _ => {
                let Some(dir) = &self.dir else {
                    stream.write_all(b"HTTP/1.1 404 Not Found\r\nConnection: close\r\n\r\n")?;
                    return Ok(());
                };
                if self.online && media::external(dir) {
                    let base = url::Url::parse(dir)?;
                    let url = base.join(name)?;
                    ensure!(url.origin() == base.origin(), "Invalid relative asset");
                    bytes = media::download(url.as_str(), 64 << 20, 12)?.0;
                } else {
                    let path =
                        crate::kubo::path(&format!("{dir}/{name}")).context("Invalid path")?;
                    bytes = self.node.read(
                        "cat",
                        &[("arg", &path), ("offline", "true")],
                        64 << 20,
                        12,
                    )?;
                }
                (mime(name, &bytes), &bytes)
            }
        };
        let source = self.media.as_ref().filter(|_| name == "media");
        let total = source.map_or(data.len() as u64, |(_, n)| *n);
        let mut extra = String::new();
        let (lo, length, status) = if let Some(spec) = header("range") {
            let Some((lo, hi)) = byte_range(spec, total) else {
                write!(
                    stream,
                    "HTTP/1.1 416 Range Not Satisfiable\r\nContent-Range: bytes */{total}\r\nConnection: close\r\n\r\n"
                )?;
                return Ok(());
            };
            extra = format!("Content-Range: bytes {lo}-{hi}/{total}\r\n");
            (lo, hi - lo + 1, "206 Partial Content")
        } else {
            (0, total, "200 OK")
        };
        write!(
            stream,
            "HTTP/1.1 {status}\r\nContent-Type: {kind}\r\nContent-Length: {}\r\nAccept-Ranges: bytes\r\n{extra}Cache-Control: no-store\r\nConnection: close\r\nReferrer-Policy: no-referrer\r\nX-Content-Type-Options: nosniff\r\nX-DNS-Prefetch-Control: off\r\nPermissions-Policy: camera=(), microphone=(), geolocation=()\r\nContent-Security-Policy: {}\r\n\r\n",
            length,
            csp(self.online)
        )?;
        if method == "GET" {
            if let Some((cid, _)) = source {
                let mut reader = crate::kubo::client(600)
                    .post(format!("{}/api/v0/cat", self.node.0))
                    .query("arg", cid)
                    .query("offset", lo.to_string())
                    .query("length", length.to_string())
                    .send_empty()?
                    .into_body()
                    .into_reader()
                    .take(length);
                ensure!(
                    std::io::copy(&mut reader, &mut stream)? == length,
                    "Missing media blocks"
                );
            } else {
                stream.write_all(&data[lo as usize..(lo + length) as usize])?
            }
        }
        Ok(())
    }
}
struct Server {
    url: String,
    stop: Arc<AtomicBool>,
}
impl Server {
    fn new(doc: Document) -> Result<Self> {
        let listener = TcpListener::bind("127.0.0.1:0")?;
        let host = listener.local_addr()?.to_string();
        let mut seed = [0u8; 16];
        getrandom::fill(&mut seed).map_err(|_| anyhow::anyhow!("No system randomness"))?;
        let secret = u128::from_be_bytes(seed);
        let base = format!("/{secret:032x}/");
        let url = format!("http://{host}{base}index.html");
        let stop = Arc::new(AtomicBool::new(false));
        let shutdown = stop.clone();
        let doc = Arc::new(doc);
        listener.set_nonblocking(true)?;
        thread::spawn(move || {
            let active = Arc::new(AtomicUsize::new(0));
            while !shutdown.load(Ordering::Acquire) {
                if let Ok((sock, _)) = listener.accept() {
                    if active.load(Ordering::Acquire) >= 16 {
                        continue;
                    }
                    let (doc, base, host, active) =
                        (doc.clone(), base.clone(), host.clone(), active.clone());
                    active.fetch_add(1, Ordering::AcqRel);
                    thread::spawn(move || {
                        let _ = doc.serve(sock, &base, &host);
                        active.fetch_sub(1, Ordering::AcqRel);
                    });
                } else {
                    thread::sleep(Duration::from_millis(15))
                }
            }
        });
        Ok(Self { url, stop })
    }
}
impl Drop for Server {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release)
    }
}

pub struct Viewer {
    slot: NativeView,
    #[allow(dead_code)]
    server: Server,
    #[cfg(target_os = "linux")]
    child: Option<std::process::Child>,
}
impl Viewer {
    pub fn new(doc: Document) -> Result<Self> {
        let server = Server::new(doc)?;
        let slot = NativeView::new();
        slot.set_occupied(true);
        #[cfg(target_os = "macos")]
        {
            unsafe extern "C" {
                fn ipfs_view(view: *mut std::ffi::c_void, url: *const std::ffi::c_char);
            }
            let RawWindowHandle::AppKit(view) = slot
                .window_handle()
                .map_err(|_| anyhow::anyhow!("Missing AppKit host"))?
                .as_raw()
            else {
                anyhow::bail!("No AppKit window")
            };
            let url = CString::new(server.url.as_str())?;
            // The slot owns this NSView on the main thread. WebKit copies the URL.
            unsafe { ipfs_view(view.ns_view.as_ptr(), url.as_ptr()) }
        }
        Ok(Self {
            slot,
            server,
            #[cfg(target_os = "linux")]
            child: None,
        })
    }
    pub fn element(&self, width: f32, height: f32) -> El {
        rune::el().size(width, height).native_view(&self.slot)
    }
    #[cfg(target_os = "linux")]
    pub fn mount(&mut self) -> Result<bool> {
        if let Some(child) = self.child.as_mut() {
            ensure!(
                child.try_wait()?.is_none(),
                "Artwork window closed. Reopen this work to try again."
            );
            return Ok(true);
        }
        let Ok(handle) = self.slot.window_handle() else {
            return Ok(false);
        };
        let xid = match handle.as_raw() {
            RawWindowHandle::Xlib(x) => x.window as u64,
            RawWindowHandle::Xcb(x) => x.window.get() as u64,
            _ => 0,
        };
        self.child = Some(
            std::process::Command::new(std::env::current_exe()?)
                .arg("--artwork-helper")
                .arg(xid.to_string())
                .arg(&self.server.url)
                .spawn()?,
        );
        Ok(true)
    }
}
#[cfg(target_os = "linux")]
impl Drop for Viewer {
    fn drop(&mut self) {
        if let Some(mut c) = self.child.take() {
            let _ = c.kill();
            let _ = c.wait();
        }
    }
}
#[cfg(target_os = "linux")]
pub fn helper() -> bool {
    let mut args = std::env::args().skip(1);
    if args.next().as_deref() != Some("--artwork-helper") {
        return false;
    }
    let Some(parent) = args
        .next()
        .and_then(|x| x.parse::<std::ffi::c_ulong>().ok())
    else {
        return true;
    };
    let Some(s) = args.next().filter(|s| {
        url::Url::parse(s).is_ok_and(|u| {
            u.scheme() == "http"
                && u.host_str() == Some("127.0.0.1")
                && u.port().is_some()
                && u.username().is_empty()
                && u.password().is_none()
        })
    }) else {
        return true;
    };
    unsafe extern "C" {
        fn ipfs_linux_view(parent: std::ffi::c_ulong, url: *const std::ffi::c_char);
    }
    // The helper runs GTK on its own main thread for the lifetime of the child.
    let url = CString::new(s).unwrap();
    unsafe { ipfs_linux_view(parent, url.as_ptr()) }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn image_detection_uses_file_contents() {
        for (prefix, expected) in [
            (&b"\x89PNG\r\n\x1a\n"[..], "image/png"),
            (b"\xff\xd8\xff\xe0", "image/jpeg"),
            (b"GIF89a", "image/gif"),
            (b"RIFF0000WEBP", "image/webp"),
            (b"0000ftypavif", "image/avif"),
            (
                b"<?xml version='1.0'?>\n<!-- title --><svg viewBox='0 0 1 1'>",
                "image/svg+xml",
            ),
        ] {
            assert_eq!(mime("", prefix), expected);
        }
        assert!(!image(b"<html><svg></svg></html>"));
        assert!(!image(br#"{"image":"<svg/>"}"#));
        assert!(!image(b"not an image"));
    }
    #[test]
    fn types_and_private_artwork_origin() {
        assert_eq!(byte_range("bytes=-12", 64), Some((52, 63)));
        assert_eq!(byte_range("bytes=0-", 64), Some((0, 63)));
        assert_eq!(byte_range("bytes=64-70", 64), None);
        assert_eq!(mime("track", b"fLaC"), "audio/flac");
        assert_eq!(mime("file", b"glTF"), "model/gltf-binary");
        assert_eq!(mime("file", b"<html><canvas>"), "text/html");
        assert_eq!(mime("file", b"GIF89a"), "image/gif");
        assert_eq!(mime("movie", b"0000ftypisom"), "video/mp4");
        for online in [false, true] {
            let doc = Document {
                media: None,
                node: Node(String::new()),
                body: b"GIF89a".to_vec(),
                kind: "image/gif",
                dir: None,
                online,
            };
            let server = Server::new(doc).unwrap();
            let agent = crate::kubo::client(4);
            let mut response = agent
                .get(server.url.replace("index.html", "media"))
                .header("range", "bytes=1-3")
                .call()
                .unwrap();
            assert_eq!(response.status().as_u16(), 206);
            let policy = response.headers()["content-security-policy"]
                .to_str()
                .unwrap();
            assert_eq!(policy.contains(" https:"), online);
            assert!(!policy.contains(" http:"));
            assert_eq!(response.body_mut().read_to_vec().unwrap(), b"IF8");
            let bad = url::Url::parse(&server.url)
                .unwrap()
                .join("/api/v0/id")
                .unwrap();
            assert!(matches!(
                agent.get(bad.as_str()).call(),
                Err(ureq::Error::StatusCode(403))
            ));
        }
    }
}
#[cfg(test)]
#[test]
#[ignore = "uses the bundled offline Kubo"]
fn local_stream_and_directory() {
    let home = tempfile::tempdir().unwrap();
    let d = crate::kubo::Daemon::start(home.path(), true).unwrap();
    let dir = home.path().join("piece");
    std::fs::create_dir(&dir).unwrap();
    std::fs::write(
        dir.join("index.html"),
        "<html><script src='run.js'></script></html>",
    )
    .unwrap();
    std::fs::write(dir.join("run.js"), "document.title='ready'").unwrap();
    let mut gif = vec![42u8; 5 << 20];
    gif[..6].copy_from_slice(b"GIF89a");
    std::fs::write(dir.join("large.gif"), gif).unwrap();
    let output = std::process::Command::new(crate::kubo::executable())
        .env("IPFS_PATH", home.path())
        .args(["add", "-Qr", "--pin=false"])
        .arg(&dir)
        .output()
        .unwrap();
    assert!(output.status.success());
    let root = String::from_utf8(output.stdout).unwrap().trim().to_owned();
    d.node.pin(&root, "fixture").unwrap();
    assert_eq!(d.node.list(&root).unwrap().len(), 3);
    let mut snap = crate::library::Snapshot::default();
    let dir = d.node.stat_mode(&root, true).unwrap();
    assert_eq!(d.node.file_type(&dir).unwrap(), "text/html");
    snap.files.insert("unavailable/19".into(), dir);
    let path = snap.playback_path("unavailable/19/index.html");
    assert_eq!(path, format!("{root}/index.html"));
    let entry = d.node.stat_mode(&path, true).unwrap();
    let doc = prepare(&d.node, &entry.cid, &path, false).unwrap();
    assert_eq!(doc.dir.as_deref(), Some(root.as_str()));
    let agent = crate::kubo::client(4);
    let live = Server::new(prepare(&d.node, &root, &root, false).unwrap()).unwrap();
    assert_eq!(
        agent
            .get(live.url.replace("index.html", "run.js"))
            .call()
            .unwrap()
            .body_mut()
            .read_to_string()
            .unwrap(),
        "document.title='ready'"
    );
    // Give the server time to fill its socket before reading this large relative asset.
    let mut sibling = agent
        .get(live.url.replace("index.html", "large.gif"))
        .call()
        .unwrap();
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(sibling.body_mut().read_to_vec().unwrap().len(), 5 << 20);
    let path = format!("{root}/large.gif");
    let doc = prepare(&d.node, &path, &path, false).unwrap();
    assert_eq!(doc.body.len(), 4096);
    let large = Server::new(doc).unwrap();
    let mut r = agent
        .get(large.url.replace("index.html", "media"))
        .header("range", "bytes=5242876-")
        .call()
        .unwrap();
    assert_eq!(r.status().as_u16(), 206);
    assert_eq!(r.body_mut().read_to_vec().unwrap(), [42; 4]);
}
