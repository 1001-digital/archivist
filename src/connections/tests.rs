use super::*;
use std::io::{BufRead, BufReader};
use std::process::{Child, Command, Stdio};

fn sample() -> Connection {
    Connection {
        name: "Studio".into(),
        url: "https://studio.example.com/kubo/api/v0/".into(),
        auth: Auth::Bearer,
        ..Default::default()
    }
}

#[test]
fn rotation_revokes_queued_and_viewer_requests_across_snapshots() -> Result<()> {
    use std::{io::Write, net::TcpListener};

    let socket = TcpListener::bind("127.0.0.1:0")?;
    let url = format!("http://{}", socket.local_addr()?);
    let server = std::thread::spawn(move || {
        for expected in [Some("Bearer first"), Some("Bearer second"), None] {
            let (mut stream, _) = socket.accept().unwrap();
            let headers = BufReader::new(&stream)
                .lines()
                .map_while(Result::ok)
                .take_while(|line| !line.is_empty())
                .collect::<Vec<_>>();
            let auth = headers.iter().find_map(|line| {
                let (name, value) = line.split_once(':')?;
                name.eq_ignore_ascii_case("authorization")
                    .then(|| value.trim())
            });
            assert_eq!(auth, expected);
            write!(
                stream,
                "HTTP/1.1 200 OK\r\nConnection: close\r\n\r\n{{\"ID\":\"fixture\"}}"
            )
            .unwrap();
        }
    });

    let first = Connection {
        url: url.clone(),
        ..sample()
    }
    .prepare(&[], "first", false)?;
    let mut snapshot = crate::library::Snapshot::default();
    let connect = |sessions: &Sessions, node: &Connection, secret: &str| -> Result<Node> {
        let session = sessions.acquire(&node.id, || true).unwrap();
        Ok(node.connect_with(secret)?.with_session(session))
    };
    snapshot.targets = vec![
        Some(Node::local(url)),
        Some(connect(&snapshot.sessions, &first, "first")?),
    ];
    let queued = snapshot.targets[1].clone().unwrap();
    let mut later = snapshot.clone();
    later.targets[1] = Some(connect(&later.sessions, &first, "first")?);
    let viewer = later.targets[1].clone().unwrap();
    assert_eq!(queued.id()?, "fixture");

    let previous = std::slice::from_ref(&first);
    let second = first.clone().prepare(previous, "second", false)?;
    later
        .sessions
        .update(previous, std::slice::from_ref(&second), || {});
    assert!(snapshot.sessions.acquire(&first.id, || false).is_none());
    let replacement = connect(&later.sessions, &second, "second")?;
    assert_eq!(
        queued.cat("file", 100).unwrap_err().to_string(),
        "Kubo connection changed"
    );
    assert_eq!(
        viewer.cat_range("file", 0, 100).err().unwrap().to_string(),
        "Kubo connection changed"
    );
    assert_eq!(replacement.id()?, "fixture");
    assert_eq!(snapshot.targets[0].as_ref().unwrap().id()?, "fixture");
    server.join().unwrap();
    Ok(())
}

#[test]
fn node_edits_revoke_only_the_affected_sessions() -> Result<()> {
    use crate::{
        library::{Library, Store},
        tests::library_ui,
    };

    let first = Connection::legacy("http://127.0.0.1:5001".into());
    let second = Connection {
        id: "another".into(),
        url: "http://127.0.0.1:5002".into(),
        ..first.clone()
    };
    let mut lib = Library::default();
    lib.settings.nodes = vec![first.clone(), second.clone()];
    let mut rt = library_ui(Store::open(std::path::Path::new(":memory:"))?, lib);
    let sessions = rt.state.snap.sessions.clone();
    let original = sessions.acquire(&first.id, || true).unwrap();
    let other = sessions.acquire(&second.id, || true).unwrap();
    rt.update(|s, _| s.toggle_node(&first.id));
    rt.update(|s, _| s.toggle_node(&first.id));
    let fresh = sessions.acquire(&first.id, || true).unwrap();
    assert_eq!(original.strong_count(), 0);
    assert_eq!(fresh.strong_count(), 1);
    rt.update(|s, _| s.remove_node(&first.id));
    assert_eq!(fresh.strong_count(), 0);
    assert_eq!(other.strong_count(), 1);
    rt.update(|s, _| s.stop());
    assert_eq!(other.strong_count(), 0);
    Ok(())
}

#[test]
fn credential_is_bound_to_the_endpoint_and_never_serialized() -> Result<()> {
    let saved = sample().prepare(&[], "private-fixture", false)?;
    assert!(!serde_json::to_string(&saved)?.contains("private-fixture"));
    assert!(!format!("{saved:?}").contains("private-fixture"));
    assert_eq!(saved.url, "https://studio.example.com/kubo");
    let existing = std::slice::from_ref(&saved);
    let account = saved.account()?;
    let mut renamed = saved.clone();
    renamed.name = "Backup".into();
    renamed.enabled = false;
    assert_eq!(renamed.prepare(existing, "", false)?.account()?, account);
    let replacement = saved.clone().prepare(existing, "updated-fixture", false)?;
    assert_ne!(replacement.account()?, account);
    for changed in [
        Connection {
            url: "https://another.example.com".into(),
            ..saved.clone()
        },
        Connection {
            url: "https://studio.example.com/other".into(),
            ..saved.clone()
        },
        Connection {
            auth: Auth::Basic,
            username: "alice".into(),
            ..saved.clone()
        },
        Connection {
            auth: Auth::ApiKey,
            header: "X-Key".into(),
            ..saved.clone()
        },
    ] {
        assert_ne!(changed.account()?, account);
        assert!(changed.prepare(existing, "", true).is_err());
    }
    let public = Connection {
        auth: Auth::None,
        ..saved.clone()
    }
    .prepare(existing, "", false)?;
    assert!(public.credential.is_none());
    assert!(sample().prepare(existing, "key", false).is_err());
    Ok(())
}

#[test]
fn credentials_stay_in_the_chosen_header() -> Result<()> {
    let bearer = sample();
    assert_eq!(
        bearer.auth_header("a")?,
        ("Authorization".into(), "Bearer a".into())
    );
    let basic = Connection {
        auth: Auth::Basic,
        username: "alice".into(),
        ..sample()
    };
    assert_eq!(
        basic.auth_header("p:a ss")?,
        ("Authorization".into(), "Basic YWxpY2U6cDphIHNz".into())
    );
    let custom = Connection {
        auth: Auth::ApiKey,
        header: "X-Admin-Key".into(),
        ..sample()
    };
    assert_eq!(custom.auth_header("b")?, ("X-Admin-Key".into(), "b".into()));
    for mut config in [bearer, basic, custom] {
        assert!(config.clone().prepare(&[], "", false).is_err());
        let err = config
            .clone()
            .prepare(&[], "do-not-print\r\nX-Injected: yes", false)
            .unwrap_err();
        assert!(!format!("{err:?}").contains("do-not-print"));
        config.url = "https://username:secret@studio.example.com".into();
        assert!(config.prepare(&[], "key", true).is_err());
    }
    for header in [
        "Host",
        "Authorization",
        "Transfer-Encoding",
        "X-Bad\nHeader",
        "Cookie",
    ] {
        let config = Connection {
            auth: Auth::ApiKey,
            header: header.into(),
            ..sample()
        };
        assert!(config.prepare(&[], "key", true).is_err());
    }
    Ok(())
}

struct Proxy(Child);

impl Drop for Proxy {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[test]
#[ignore = "uses bundled offline Kubo, Python 3 and OpenSSL for an ephemeral loopback HTTPS proxy"]
fn https_kubo_admin_key() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let repo = dir.path().join("repo");
    let daemon = crate::kubo::Daemon::start(&repo, true)?;
    let cid = crate::tests::local_add(&repo, "proxy.txt", b"secured artwork");
    let proxy = Command::new("python3")
        .args(["-u", "-c", include_str!("test_proxy.py"), &daemon.node.url])
        .current_dir(dir.path())
        .stdout(Stdio::piped())
        .spawn()?;
    let mut proxy = Proxy(proxy);
    let port: u16 = BufReader::new(proxy.0.stdout.take().unwrap())
        .lines()
        .next()
        .context("HTTPS proxy did not start")??
        .parse()?;
    let ca = std::fs::read(dir.path().join("ca.pem"))?;
    let config = Connection {
        auth: Auth::ApiKey,
        header: "X-Admin-Key".into(),
        url: format!("https://127.0.0.1:{port}/private/api/v0"),
        ..sample()
    }
    .prepare(&[], "test-admin", true)?;
    // No OS trust changes. Only this test client knows about our private CA.
    assert!(config.connect_with("test-admin")?.id().is_err());
    let refused = config
        .connect_with("wrong")?
        .with_test_ca(&ca)?
        .id()
        .unwrap_err();
    assert!(refused.to_string().contains("403"));
    let remote = config.connect_with("test-admin")?.with_test_ca(&ca)?;
    assert_eq!(remote.id()?, daemon.node.id()?);
    remote.pin(&cid, "loopback-test")?;
    assert_eq!(remote.pins()?[&cid], "loopback-test");
    assert_eq!(remote.cat(&cid, 100)?, b"secured artwork");
    remote.unpin(&cid)?;
    assert!(!daemon.node.pins()?.contains_key(&cid));
    Ok(())
}
