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

fn exercise_expansion(h: &rune::AppHandle<State>) -> Result<()> {
    let dimensions = |data: &str| -> Option<(u32, u32)> {
        let mut parts = data.split('/').skip(3);
        Some((parts.next()?.parse().ok()?, parts.next()?.parse().ok()?))
    };
    let initial = LAST.lock().unwrap().clone();
    let size = dimensions(&initial).context("missing initial artwork dimensions")?;
    for expanded in [true, false] {
        h.update(State::toggle_expanded);
        let frame = wait_for(|| {
            let frame = LAST.lock().unwrap().clone();
            let (w, h) = dimensions(&frame)?;
            let resized = if expanded {
                w > size.0 && h > size.1
            } else {
                (w, h) == size
            };
            resized.then_some(frame)
        })
        .context("native media did not resize with the viewer")?;
        ensure!(
            frame.split('/').next() == initial.split('/').next(),
            "resizing restarted playback"
        );
        eprintln!("expanded={expanded} {frame}");
    }
    Ok(())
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
      fetch('probe/'+id+'/'+tick+'/'+gl+'/'+innerWidth+'/'+innerHeight) }},150)
    </script></body></html>"#,
            probe.local_addr()?
        ),
    )?;
    let add = |path: &std::path::Path| -> Result<String> {
        let added = Command::new(kubo::executable())
            .env("IPFS_PATH", &repo)
            .args(["add", "-Q", "--pin=false"])
            .arg(path)
            .output()?;
        ensure!(added.status.success(), "add failed");
        Ok(String::from_utf8(added.stdout)?.trim().to_owned())
    };
    let cid = add(&path)?;
    let image = repo.join("probe.svg");
    std::fs::write(
        &image,
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="64" height="64"><circle cx="32" cy="32" r="20" fill="teal"/></svg>"#,
    )?;
    let still = add(&image)?;
    h.update(move |s, _| {
        let work = Work {
            title: "Local viewer check".into(),
            collection: "Local test".into(),
            paths: vec![cid.clone(), still.clone()],
            image: still.clone(),
            animation: cid.clone(),
            fingerprint: cid,
            token: Some(TokenId {
                contract: "0x036721e5a769cc48b3189efbb9cce4471e8a48b1".into(),
                id: "1".into(),
                multi: false,
            }),
            ..Default::default()
        };
        let mut other = work.clone();
        other.token.as_mut().unwrap().id = "2".into();
        other.title = "Local image".into();
        other.animation.clear();
        other.paths = vec![still.clone()];
        other.fingerprint = still;
        s.lib.add(vec![work, other], None, Default::default());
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
    exercise_expansion(h).context("artwork expansion")?;
    for _ in 0..2 {
        h.update(|_, tx| tx.toggle_full_screen());
        thread::sleep(Duration::from_millis(1300));
    }
    let resized = LAST.lock().unwrap().clone();
    ensure!(
        before != resized && before.split('/').next() == resized.split('/').next(),
        "JS did not survive full screen"
    );
    eprintln!("full screen and back {resized}");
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
    exercise_expansion(h).context("file preview expansion")?;
    for network in [false, true] {
        let start = LAST.lock().unwrap().clone();
        h.update(move |s, _| s.play_html(network));
        let next = wait_for(|| {
            let last = LAST.lock().unwrap().clone();
            (last.split('/').next() != start.split('/').next()).then_some(last)
        })
        .context("network confirmation did not reload HTML")?;
        eprintln!("network {network} reloaded {next}");
    }
    ensure!(probe.accept().is_err(), "unexpected insecure request");
    h.update(|s, _| {
        s.back();
        s.back();
        s.step(true);
    });
    wait_for_art(h, 1, false).context("next artwork")?;
    h.update(|s, _| s.step(false));
    wait_for_art(h, 0, false).context("previous artwork")?;
    h.update(|s, _| s.toggle_media());
    wait_for_art(h, 0, true).context("still image")?;
    let previous = LAST.lock().unwrap().clone();
    h.update(|s, _| s.toggle_media());
    wait_for_art(h, 0, false).context("animation")?;
    wait_for(|| {
        let last = LAST.lock().unwrap();
        (last.split('/').next() != previous.split('/').next()).then_some(())
    })
    .context("animation did not restart")?;
    eprintln!("Navigation and media switching passed");
    let (tx, rx) = mpsc::channel();
    h.update(move |s, _| {
        s.goto(Tab::Files);
        let file = s
            .snap
            .visible(&s.lib)
            .into_iter()
            .map(|(f, _)| f)
            .find(|f| f.html())
            .expect("HTML fixture");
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
    // Track the JS instance and frame counter across a delayed HTTPS request.
    // A loopback listener observes the connection without going online.
    let https = std::net::TcpListener::bind("127.0.0.1:0")?;
    https.set_nonblocking(true)?;
    let external = repo.join("external.html");
    std::fs::write(
        &external,
        format!(
            r#"<html><script>
            const id = Math.random();
            let tick = 0;
            setInterval(() => {{
                fetch('probe/https/' + id + '/' + (++tick));
                if (tick === 8) fetch('https://{}/asset').catch(() => 0);
            }}, 100);
            </script></html>"#,
            https.local_addr()?
        ),
    )?;
    let external = add(&external)?;
    h.update(move |s, _| {
        s.goto(Tab::Gallery);
        s.lib.items[0].work.animation = external;
        s.open_art(0);
    });
    let frame = || {
        let last = LAST.lock().unwrap();
        let (id, tick) = last.strip_prefix("https/")?.split_once('/')?;
        Some((id.to_owned(), tick.parse::<u32>().ok()?))
    };
    let (id, start) = wait_for(frame).context("initial animation frame")?;
    ensure!(start < 8, "missed the start of the animation");
    wait_for(|| https.accept().ok()).context("external HTTPS playback")?;
    let (tx, rx) = mpsc::channel();
    wait_for(|| {
        let tx = tx.clone();
        h.update(move |s, _| {
            if s.player.requested_https {
                let _ = tx.send(());
            }
        });
        rx.try_recv().ok()
    })
    .context("missing web access hint")?;
    let (after, tick) = wait_for(|| frame().filter(|(_, tick)| *tick >= 12))
        .context("animation stopped after the external request")?;
    ensure!(id == after, "external request restarted the artwork");
    eprintln!("HTTPS request preserved JS session {id}, frames {start} to {tick}");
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
fn wait_for_art(h: &rune::AppHandle<State>, index: usize, still: bool) -> Result<()> {
    let (tx, rx) = mpsc::channel();
    wait_for(|| {
        let tx = tx.clone();
        h.update(move |s, _| {
            if s.view_idx == Some(index)
                && s.still == still
                && s.player.viewer.is_some()
                && !s.player.requested_https
                && s.player.network == (index == 0 && !still)
            {
                let _ = tx.send(());
            }
        });
        rx.try_recv().ok()
    })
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
