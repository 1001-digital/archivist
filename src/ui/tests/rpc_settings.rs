use super::*;
use crate::app::{InitialSync, SyncStage};
use std::{
    io::{BufRead, BufReader, ErrorKind, Read, Write},
    net::TcpListener,
    sync::{Arc, atomic::Ordering},
    time::{Duration, Instant},
};

fn welcome() -> Runtime<State> {
    let mut rt = app();
    rt.update(|s, _| {
        s.lib = s.db.load().unwrap();
        s.snap = Default::default();
        s.key_value.clear();
        s.api.clear();
        // Exercise the real SQLite save path without starting a daemon or a sync worker.
        s.headless = false;
        s.goto(Tab::Collections);
    });
    rt.frame(0.);
    assert!(rt.presented("welcome").is_some());
    rt
}

fn assert_rpc_editor(rt: &mut Runtime<State>) {
    rt.frame(1.);
    assert_eq!(rt.state.panel, Panel::Settings);
    assert_eq!(focused(rt).as_deref(), Some("input"));
    assert!(rt.state.rpc.is_secure());
    let [_, y, _, h] = rt.presented("rpc").unwrap().0;
    let [_, top, _, height] = rt.presented("preferences").unwrap().0;
    assert!(
        h > 0. && y >= top - 1. && y + h <= top + height + 1.,
        "RPC field {y}+{h} outside Settings scroll area {top}+{height}"
    );
}

fn receive_chain_id(listener: &TcpListener) -> anyhow::Result<std::net::TcpStream> {
    let start = Instant::now();
    let socket = loop {
        match listener.accept() {
            Ok((socket, _)) => break socket,
            Err(e)
                if e.kind() == ErrorKind::WouldBlock
                    && start.elapsed() < Duration::from_secs(5) =>
            {
                std::thread::sleep(Duration::from_millis(5))
            }
            Err(e) => return Err(e.into()),
        }
    };
    socket.set_nonblocking(false)?;
    socket.set_read_timeout(Some(Duration::from_secs(5)))?;
    let mut reader = BufReader::new(&socket);
    let mut headers = reader
        .by_ref()
        .lines()
        .map_while(Result::ok)
        .take_while(|line| !line.is_empty());
    assert!(headers.next().unwrap().starts_with("POST /fixture-secret "));
    let mut len = 0;
    for header in headers {
        if let Some(value) = header.to_ascii_lowercase().strip_prefix("content-length:") {
            len = value.trim().parse()?;
        }
    }
    let mut body = vec![0; len];
    reader.read_exact(&mut body)?;
    let request: serde_json::Value = serde_json::from_slice(&body)?;
    assert_eq!(request["method"], "eth_chainId");
    Ok(socket)
}

#[test]
fn first_browse_uses_the_rpc_saved_from_welcome() -> anyhow::Result<()> {
    const ADDRESS: &str = "0x000000000000000000000000000000000000000a";
    let listener = TcpListener::bind("127.0.0.1:0")?;
    let endpoint = format!("http://{}/fixture-secret", listener.local_addr()?);
    let mut rt = welcome();
    rt.update(|_, tx| tx.focus_in_and_reveal("owner", "input", false));
    rt.frame(0.);
    key(&mut rt, Key::Text(ADDRESS.into()));
    rt.click("rpc-settings");
    assert_rpc_editor(&mut rt);
    let top = rt.presented("preferences").unwrap().0[1];
    let heading = rt.presented("ethereum-connections").unwrap().0[1];
    assert!((top..=top + 8.).contains(&heading));
    key(&mut rt, Key::Text(endpoint.clone()));
    assert_eq!(rt.state.rpc.text, endpoint);
    assert!(!rune::rune_json::to_string(&rt.accessibility_json())?.contains("fixture-secret"));
    rt.click("confirm");
    assert_eq!(rt.state.panel, Panel::None);
    assert_eq!(rt.state.input.text, ADDRESS);
    assert!(rt.presented("welcome").is_some());

    // Permit Browse only after verifying both the in-memory and persisted route.
    assert_eq!(rt.state.db.load_existing()?.settings.rpc, endpoint);
    assert_eq!(rt.state.lib.settings.rpc, endpoint);
    assert!(rt.state.scan.is_none());
    rt.update(|s, _| s.node = Some(crate::kubo::Node::local(String::new())));
    listener.set_nonblocking(true)?;
    assert_eq!(listener.accept().unwrap_err().kind(), ErrorKind::WouldBlock);
    rt.click("browse");
    assert!(rt.state.initial_sync_visible());
    let mut socket = receive_chain_id(&listener)?;
    rt.frame(1.);
    assert!(rt.presented("initial-sync").is_some());
    rt.click("skip-sync");
    assert!(rt.presented("show-sync").is_some());
    rt.click("show-sync");
    assert!(rt.presented("initial-sync").is_some());
    assert_eq!(listener.accept().unwrap_err().kind(), ErrorKind::WouldBlock);

    // Stop at the mainnet check, before any account discovery or IPFS reads.
    let reply = r#"{"jsonrpc":"2.0","id":1,"result":"0x2"}"#;
    write!(
        socket,
        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{reply}",
        reply.len()
    )?;
    let start = Instant::now();
    while rt.state.importing {
        assert!(
            start.elapsed() < Duration::from_secs(5),
            "{}",
            rt.state.notice
        );
        std::thread::sleep(Duration::from_millis(5));
        rt.frame(0.);
    }
    assert_eq!(rt.state.notice, "Choose an Ethereum mainnet RPC endpoint");
    assert!(rt.presented("welcome").is_some());
    assert!(rt.presented("notice").is_some());
    assert_eq!(rt.state.input.text, ADDRESS);
    Ok(())
}

fn open_and_cancel(rt: &mut Runtime<State>, screen: &str, before_link: &'static str) {
    let [x, y, w, h] = rt.presented("rpc-settings").unwrap().0;
    assert!(
        x >= 0. && y >= 0. && w > 0. && h > 0. && x + w <= 721. && y + h <= 581.,
        "clipped link on {screen}: {x} {y} {w} {h}"
    );
    assert!(
        rt.overflow_warnings().is_empty(),
        "{:?}",
        rt.overflow_warnings()
    );
    let tree = rt.accessibility_json();
    assert_eq!(find(&tree, "rpc-settings").unwrap()["name"], "RPC settings");
    focus(rt, before_link);
    key(rt, Key::Tab);
    assert_eq!(focused(rt).as_deref(), Some("rpc-settings"));
    key(rt, Key::Enter);
    assert_rpc_editor(rt);
    key(rt, Key::Text("http://localhost:8545".into()));
    assert_eq!(rt.state.rpc.text, "http://localhost:8545");
    key(rt, Key::Escape);
    assert_eq!(rt.state.panel, Panel::None);
    assert!(rt.presented(screen).is_some());
    assert!(rt.state.db.load_existing().unwrap().settings.rpc.is_empty());
}

#[test]
fn rpc_shortcuts_are_reachable_at_minimum_size_and_keep_sync_running() {
    let mut rt = welcome();
    rt.set_viewport((720., 580.), 2.);
    rt.set_chrome_insets(rune::ChromeInsets::new(84., 0., 56.));
    rt.set_system_text_scale(2.);
    rt.set_touch_controls(true);
    rt.frame(0.);
    open_and_cancel(&mut rt, "welcome", "browse");
    rt.update(|s, _| {
        s.initial_sync = Some(InitialSync {
            title: "sample.eth".into(),
            stage: SyncStage::Reading { done: 3, total: 8 },
            background: false,
        });
        s.importing = true;
        s.scan = Some(Default::default());
    });
    rt.frame(0.);
    let stop = rt.state.scan.clone().unwrap();
    open_and_cancel(&mut rt, "initial-sync", "skip-sync");
    rt.click("rpc-settings");
    assert_rpc_editor(&mut rt);
    assert!(rt.state.rpc.text.is_empty());
    key(&mut rt, Key::Text("http://localhost:8545".into()));
    key(&mut rt, Key::Enter);
    assert_eq!(rt.state.panel, Panel::None);
    assert_eq!(
        rt.state.db.load_existing().unwrap().settings.rpc,
        "http://localhost:8545"
    );
    assert!(rt.state.initial_sync_visible() && rt.state.importing);
    assert!(Arc::ptr_eq(&stop, rt.state.scan.as_ref().unwrap()));
    assert!(!stop.load(Ordering::Acquire));
}

#[test]
fn initial_sync_recovers_from_a_stalled_first_rpc() -> anyhow::Result<()> {
    let listener = TcpListener::bind("127.0.0.1:0")?;
    listener.set_nonblocking(true)?;
    let endpoint = format!("http://{}/fixture-secret", listener.local_addr()?);
    let mut rt = welcome();
    rt.update(|s, _| {
        s.node = Some(crate::kubo::Node::local(String::new()));
        s.lib.settings.rpc = endpoint;
        s.input = rune::TextEdit::new("studio.eth");
    });
    rt.frame(0.);
    rt.click("browse");
    let _stalled = receive_chain_id(&listener)?;
    let start = Instant::now();
    while rt.state.importing {
        assert!(rt.presented("initial-sync").is_some());
        assert!(start.elapsed() < Duration::from_secs(12));
        std::thread::sleep(Duration::from_millis(100));
        rt.frame(0.);
    }
    assert!(start.elapsed() >= Duration::from_secs(7));
    assert!(rt.presented("welcome").is_some());
    assert!(rt.presented("notice").is_some());
    assert_eq!(
        rt.state.notice,
        "Ethereum RPC timed out. Check your connection or RPC settings."
    );
    assert_eq!(rt.state.input.text, "studio.eth");
    rt.click("browse");
    let _retry = receive_chain_id(&listener)?;
    assert!(rt.presented("initial-sync").is_some());
    rt.click("skip-sync");
    rt.click("stop");
    assert!(!rt.state.importing);
    Ok(())
}
