//! An opt-in live test. Launch only with an empty, offline profile.
use crate::{
    app::{State, Tab},
    chain::{TokenId, Work},
    kubo,
};
use anyhow::{Context, Result, ensure};
use std::{
    process::Command,
    sync::{Mutex, mpsc},
    thread,
    time::Duration,
};
static LAST: Mutex<String> = Mutex::new(String::new());
pub fn probe(data: &str) {
    *LAST.lock().unwrap() = data.to_string()
}
fn wait_for<T>(mut f: impl FnMut() -> Option<T>) -> Result<T> {
    for _ in 0..100 {
        if let Some(v) = f() {
            return Ok(v);
        }
        thread::sleep(Duration::from_millis(200))
    }
    anyhow::bail!("Timed out")
}
fn exercise_window(h: &rune::AppHandle<State>) -> Result<()> {
    let (tx, rx) = mpsc::channel();
    let repo = wait_for(|| {
        let tx = tx.clone();
        h.update(move |s, _| {
            if s.node.is_some() {
                let _ = tx.send(s.root.join("kubo"));
            }
        });
        rx.try_recv().ok()
    })
    .context("node")?;
    let probe = std::net::TcpListener::bind("127.0.0.1:0")?;
    probe.set_nonblocking(true)?;
    let path = repo.join("probe.html");
    std::fs::write(
        &path,
        format!(
            r#"<html><body style="background:#bbcaba"><canvas></canvas><script>
    let id=Math.random(), tick=0;
    const gl=!!document.querySelector("canvas").getContext("webgl");
    fetch("http://{}/blocked").catch(()=>0);
    setInterval(()=>{{ document.title='frame '+(++tick);
      fetch('probe/'+id+'/'+tick+'/'+gl) }},150)
    </script></body></html>"#,
            probe.local_addr()?
        ),
    )?;
    let add = Command::new(kubo::executable())
        .env("IPFS_PATH", repo)
        .args(["add", "-Q", "--pin=false"])
        .arg(path)
        .output()?;
    ensure!(add.status.success(), "add failed");
    let cid = String::from_utf8(add.stdout)?.trim().to_owned();
    h.update(move |s, _| {
        let work = Work {
            title: "Local viewer check".into(),
            collection: "Local test".into(),
            paths: vec![cid.clone()],
            animation: cid.clone(),
            fingerprint: cid,
            token: Some(TokenId {
                contract: "0x036721e5a769cc48b3189efbb9cce4471e8a48b1".into(),
                id: "1".into(),
                multi: false,
            }),
            ..Default::default()
        };
        s.lib.add(vec![work], None, Default::default());
        s.save();
        s.goto(Tab::Gallery);
        s.open_art(0);
    });
    let before = wait_for(|| {
        let data = LAST.lock().unwrap().clone();
        (!data.is_empty()).then_some(data)
    })
    .context("inline viewer JS")?;
    eprintln!("inline {before}");
    h.update(|s, _| s.detach());
    thread::sleep(Duration::from_secs(2));
    let after = LAST.lock().unwrap().clone();
    eprintln!("detached {after}");
    ensure!(
        before != after && before.split('/').next() == after.split('/').next(),
        "JS did not survive detach"
    );
    let (tx, rx) = mpsc::channel();
    h.update(move |s, _| {
        if s.detached.is_some() {
            s.reattach();
            let _ = tx.send(());
        }
    });
    rx.recv_timeout(Duration::from_secs(3))?;
    thread::sleep(Duration::from_secs(2));
    let restored = LAST.lock().unwrap().clone();
    eprintln!("reattached {restored}");
    ensure!(
        restored != after && restored.split('/').next() == after.split('/').next(),
        "JS did not survive reattach"
    );
    ensure!(probe.accept().is_err(), "unexpected cross-origin request");
    let (tx, rx) = mpsc::channel();
    h.update(move |s, _| {
        let _ = tx.send(s.view_idx == Some(0) && s.snap.ready(&s.lib.items[0].work));
    });
    ensure!(
        rx.recv_timeout(Duration::from_secs(3))?,
        "failed to restore inline view or pin"
    );
    // The inspector must not replace the live artwork, even when expanding the
    // same HTML from its source view. Check this with the native WebKit host.
    h.update(|s, _| {
        let path = s.lib.items[0].work.media().to_owned();
        s.open_asset(s.snap.files[&path].clone(), path);
    });
    wait_for_source(h)?;
    h.update(|s, _| s.play_html(false));
    thread::sleep(Duration::from_secs(1));
    let expanded = LAST.lock().unwrap().clone();
    ensure!(
        expanded != restored && expanded.split('/').next() == restored.split('/').next(),
        "JS did not survive opening the file inspector"
    );
    eprintln!("expanded {expanded}");
    let (tx, rx) = mpsc::channel();
    h.update(move |s, _| {
        s.goto(Tab::Files);
        let file = s.snap.visible(&s.lib)[0].0.clone();
        s.open_file(file);
        let _ = tx.send(s.node.clone());
    });
    let node = rx
        .recv_timeout(Duration::from_secs(3))?
        .context("missing local node")?;
    wait_for_source(h)?;
    LAST.lock().unwrap().clear();
    thread::sleep(Duration::from_millis(450));
    ensure!(
        LAST.lock().unwrap().is_empty(),
        "Inspecting HTML executed a script"
    );
    h.update(|s, _| s.play_html(false));
    let standalone = wait_for(|| {
        let data = LAST.lock().unwrap().clone();
        (!data.is_empty()).then_some(data)
    })
    .context("HTML playback from Files")?;
    ensure!(
        standalone.split('/').next() != expanded.split('/').next(),
        "Reused an old session"
    );
    ensure!(probe.accept().is_err(), "unexpected cross-origin request");
    eprintln!("HTML from Files {standalone}");
    h.update(|s, _| s.goto(Tab::Files));
    let before = node.id()?;
    h.close();
    thread::sleep(Duration::from_millis(800));
    ensure!(node.id()? == before, "node changed when the window closed");
    h.open();
    thread::sleep(Duration::from_millis(800));
    let (tx, rx) = mpsc::channel();
    h.update(move |s, _| {
        let _ = tx.send(!s.snap.visible(&s.lib).is_empty());
    });
    ensure!(
        rx.recv_timeout(Duration::from_secs(3))?,
        "library missing on reopen"
    );
    eprintln!("Background node and reopen passed");
    Ok(())
}
fn wait_for_source(h: &rune::AppHandle<State>) -> Result<()> {
    let (tx, rx) = mpsc::channel();
    wait_for(|| {
        let tx = tx.clone();
        h.update(move |s, _| {
            if s.file_text
                .as_ref()
                .is_some_and(|text| text.visible().contains("<canvas>"))
            {
                let _ = tx.send(());
            }
        });
        rx.try_recv().ok()
    })
    .context("HTML source")
}
pub fn exercise(h: rune::AppHandle<State>) {
    thread::spawn(move || {
        match exercise_window(&h) {
            Ok(()) => eprintln!("Viewer smoke passed"),
            Err(e) => {
                eprintln!("Viewer smoke failed: {e:#}");
                h.update(|s, _| eprintln!("Viewer error: {}, notice: {}, panel: {:?}, status: {}, file: {:?}, active: {:?}", s.player.error, s.notice,s.panel,s.file_message,s.file,s.view_idx))
            }
        }
        h.quit();
    });
}
