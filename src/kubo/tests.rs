use super::*;
use crate::{
    connections::Connection,
    library::{Engine, Store},
};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;

#[test]
fn endpoint_preserves_the_proxy_prefix_and_requires_secure_remote_urls() {
    for (input, expected) in [
        ("http://127.0.0.1:5001/", "http://127.0.0.1:5001"),
        ("http://localhost:5001/api/v0", "http://localhost:5001"),
        ("http://[::1]:5001/api/v0/", "http://[::1]:5001"),
        (
            "https://Private.ts.net:443/ipfs/api/v0/",
            "https://private.ts.net/ipfs",
        ),
        (
            "https://kubo.test:8443/vault",
            "https://kubo.test:8443/vault",
        ),
    ] {
        let url = endpoint(input).unwrap();
        assert_eq!(url, expected);
        assert_eq!(endpoint(&url).unwrap(), url);
    }
    for input in [
        "http://other.test:5001",
        "http://localhost.example.com",
        "http://127.0.0.1@other.net",
        "https://user:password@other.net",
        "https://@other.net",
        "https://kubo.test?token=secret",
        "https://kubo.test#secret",
        "https://kubo.test/path/../admin",
        "https://kubo.test/%2e%2E/admin",
        "https://kubo.test/api%2Fv0",
        "https://kubo.test/api/v0/api/v0/",
        "https://kubo.test:0",
        "https:///kubo.test",
        "ftp://kubo.test",
    ] {
        assert!(endpoint(input).is_err(), "{input}");
    }
}

#[test]
fn bare_cid_stat_cannot_redirect_a_pin() -> Result<()> {
    let input = "QmUNLLsPACCz1vLxQVkXqqLX5R1X345qqfHbsf67hvA3Nn";
    let cid = node_cid(input)?;
    let v1 = cid::Cid::new_v1(cid.codec(), *cid.hash());
    let other = cid::Cid::new_v1(0x55, *cid.hash());
    check_stat(input, &v1.to_string())?;
    check_stat(&format!("{input}/child"), &other.to_string())?;
    assert!(check_stat(input, &other.to_string()).is_err());
    assert!(check_stat(input, &format!("http://example.test/ipfs/{input}")).is_err());
    Ok(())
}

#[test]
fn refuses_redirects_and_never_relays_proxy_diagnostics() -> Result<()> {
    for (response, reason) in [
        ("307 Temporary Redirect", "redirect refused"),
        ("401 Unauthorized", "access denied"),
        ("403 Forbidden", "access denied"),
        ("500 Server Error", "HTTP 500"),
        ("200 OK", "invalid pin list"),
    ] {
        let socket = TcpListener::bind("127.0.0.1:0")?;
        let node = Node::connect(
            format!("http://{}/proxy/api/v0", socket.local_addr()?),
            Some(("X-Admin-Key".into(), "fixture-secret".into())),
        )?;
        let server = std::thread::spawn(move || {
            let (mut stream, _) = socket.accept().unwrap();
            let headers = BufReader::new(&stream)
                .lines()
                .map_while(Result::ok)
                .take_while(|line| !line.is_empty())
                .collect::<Vec<_>>();
            assert!(headers[0].starts_with("POST /proxy/api/v0/pin/ls?"));
            assert!(!headers[0].contains("fixture-secret"));
            assert!(
                headers
                    .iter()
                    .any(|h| h.eq_ignore_ascii_case("x-admin-key: fixture-secret"))
            );
            write!(stream, "HTTP/1.1 {response}\r\nConnection: close\r\nLocation: http://127.0.0.1:1/fixture-secret\r\n\r\n{{\"Message\":\"fixture-secret\"}}").unwrap();
        });
        let error = node.pins().unwrap_err();
        server.join().unwrap();
        assert!(error.to_string().contains(reason), "{error}");
        assert!(!format!("{node:?} {error:?}").contains("fixture-secret"));
    }
    Ok(())
}

#[test]
#[ignore = "uses two bundled offline Kubo daemons"]
fn sync_rechecks_ownership_after_a_user_renames_a_pin() -> Result<()> {
    let home = tempfile::tempdir()?;
    let repo = home.path().join("remote");
    let local = Daemon::start(&home.path().join("local"), true)?;
    let remote = Daemon::start(&repo, true)?;
    let db = Store::open(&home.path().join("library.sqlite"))?;
    let mut lib = db.load()?;
    lib.settings
        .nodes
        .push(Connection::legacy(remote.node.url.clone()));
    let cid = crate::tests::local_add(&repo, "shared.txt", b"shared");
    remote.node.pin(&cid, &lib.tag)?;
    let mut worker = Engine {
        db,
        local: local.node.clone(),
        snap: Default::default(),
        revision: Default::default(),
    };
    let mut renamed = false;
    worker.reconcile(&lib, 0, |snapshot| {
        if !renamed {
            assert_eq!(snapshot.pins[1][&cid], lib.tag);
            remote.node.pin(&cid, "personal").unwrap();
            renamed = true;
        }
    })?;
    assert_eq!(remote.node.pins()?[&cid], "personal");
    assert_eq!(worker.snap.pins[1][&cid], "personal");
    Ok(())
}

#[test]
#[ignore = "uses the bundled offline Kubo and a loopback pin-list server"]
fn sync_keeps_local_imports_and_unknown_ownership_when_remote_only_lists_pins() -> Result<()> {
    let repo = tempfile::tempdir()?;
    let local = Daemon::start(repo.path(), true)?;
    let cid = crate::tests::local_add(repo.path(), "shared.txt", b"already here");
    let db = Store::open(Path::new(":memory:"))?;
    let mut lib = db.load()?;
    let socket = TcpListener::bind("127.0.0.1:0")?;
    lib.settings.nodes.push(Connection::legacy(format!(
        "http://{}",
        socket.local_addr()?
    )));
    let work = crate::chain::Work {
        paths: vec![cid.clone()],
        fingerprint: cid.clone(),
        ..Default::default()
    };
    lib.add(vec![work.clone()], None, Default::default());
    db.save_pin(&lib, &local.node.stat(&cid)?)?;
    let stale = "QmUNLLsPACCz1vLxQVkXqqLX5R1X345qqfHbsf67hvA3Nn";
    let pins = serde_json::json!({"Keys": {
        (cid.clone()): {"Name": "personal", "Type": "recursive"},
        (stale): {"Name": lib.tag, "Type": "recursive"}
    }});
    let server = std::thread::spawn(move || {
        // Only permit the initial pin listings and the scoped ownership check.
        // Omit the stale pin from the latter to simulate an ambiguous response.
        for (query, body) in [
            ("type=recursive", pins.to_string()),
            ("type=direct", "{}".into()),
            (stale, "{}".into()),
        ] {
            let (mut stream, _) = socket.accept().unwrap();
            let mut headers = BufReader::new(&stream).lines().map_while(Result::ok);
            let request = headers.next().unwrap();
            assert!(headers.any(|line| line.is_empty()));
            assert!(
                request.starts_with("POST /api/v0/pin/ls?") && request.contains(query),
                "{request}"
            );
            write!(stream, "HTTP/1.1 200 OK\r\nConnection: close\r\n\r\n{body}").unwrap();
        }
    });
    let mut worker = Engine {
        db,
        local: local.node.clone(),
        snap: Default::default(),
        revision: Default::default(),
    };
    worker.reconcile(&lib, 0, |_| {})?;
    assert!(worker.snap.ready(&work), "{:?}", worker.snap.errors);
    assert_eq!(local.node.pins()?[&cid], lib.tag);
    assert_eq!(worker.snap.pins[1][&cid], "personal");
    assert_eq!(worker.snap.pins[1][stale], lib.tag);
    assert!(worker.snap.nodes[1].starts_with("Sync pending"));
    server.join().unwrap();
    Ok(())
}

#[test]
#[ignore = "uses two bundled offline Kubo daemons"]
fn authenticated_kubo_transfers_pins_and_streams() -> Result<()> {
    let source = tempfile::tempdir()?;
    let destination = tempfile::tempdir()?;
    let local = Daemon::start(source.path(), true)?;
    let cid = crate::tests::local_add(source.path(), "sample.txt", b"sample content");
    let repo = destination.path();
    // Initialize a separate repository with the same ephemeral ports as the
    // app, then restart it with native Kubo RPC authorization enabled.
    drop(Daemon::start(repo, true)?);
    let config = repo.join("config");
    let mut json: Value = serde_json::from_slice(&fs::read(&config)?)?;
    json["API"]["Authorizations"] = serde_json::json!({
        "write": {
            "AuthSecret": "bearer:test-key",
            "AllowedPaths": ["/api/v0/id", "/api/v0/files/stat", "/api/v0/cat",
                "/api/v0/pin", "/api/v0/dag/import", "/api/v0/shutdown"]
        },
        "read": {
            "AuthSecret": "basic:reader:password",
            "AllowedPaths": ["/api/v0/id", "/api/v0/dag/export"]
        }
    });
    fs::write(config, serde_json::to_vec(&json)?)?;
    let child = Command::new(executable())
        .env("IPFS_PATH", repo)
        .args(["daemon", "--offline"])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    let mut remote = Daemon {
        child,
        node: Node::local(String::new()),
    };
    for _ in 0..100 {
        std::thread::sleep(Duration::from_millis(100));
        ensure!(remote.running(), "Test daemon failed to start");
        if let Ok(api) = fs::read_to_string(repo.join("api"))
            && let Some(port) = api.trim().strip_prefix("/ip4/127.0.0.1/tcp/")
        {
            remote.node = Node::connect(
                format!("http://127.0.0.1:{port}"),
                Some(("Authorization".into(), "Bearer test-key".into())),
            )?;
            if remote.node.id().is_ok() {
                break;
            }
        }
    }
    let writer = &remote.node;
    let reader = Node::connect(
        writer.url.clone(),
        Some(("Authorization".into(), "Basic cmVhZGVyOnBhc3N3b3Jk".into())),
    )?;
    assert_eq!(writer.id()?, reader.id()?);
    assert!(Node::local(writer.url.clone()).pins().is_err());
    assert!(reader.pins().is_err());
    assert!(writer.copy_from(&local.node, &cid, || false).is_err());
    assert!(writer.stat_mode(&cid, true).is_err());
    writer.copy_from(&local.node, &cid, || true)?;
    writer.pin(&cid, "archivist")?;
    assert_eq!(writer.pins()?[&cid], "archivist");
    assert_eq!(writer.stat(&cid)?.size, 14);
    let mut bytes = Vec::new();
    writer.cat_stream(&cid)?.read_to_end(&mut bytes)?;
    assert_eq!(bytes, b"sample content");
    let mut part = Vec::new();
    writer.cat_range(&cid, 7, 3)?.read_to_end(&mut part)?;
    assert_eq!(part, b"con");
    assert!(local.node.copy_from(writer, &cid, || true).is_err());
    local.node.copy_from(&reader, &cid, || true)?;
    writer.unpin(&cid)?;
    assert!(!writer.pins()?.contains_key(&cid));
    Ok(())
}
