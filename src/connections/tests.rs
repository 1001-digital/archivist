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
