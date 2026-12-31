use super::*;
use crate::{
    app::nodes::Editor,
    connections::{Auth, Connection},
};

#[test]
fn entering_a_node_address_does_not_start_sharing() {
    let mut rt = app();
    rt.set_viewport((720., 580.), 1.);
    rt.frame(0.);
    rt.click("settings");
    rt.click("node-add");
    key(&mut rt, Key::Text("Studio".into()));
    key(&mut rt, Key::Enter);
    key(&mut rt, Key::Text("https://ipfs.example.org".into()));
    key(&mut rt, Key::Enter);
    assert!(rt.state.lib.settings.nodes.is_empty());
    let editor = rt.state.node_editor.as_ref().unwrap();
    assert_eq!(editor.url.text, "https://ipfs.example.org");
    assert!(!editor.busy);
    assert_eq!(focused(&rt).as_deref(), Some("node-test"));
    let tree = rt.accessibility_json();
    assert!(
        find(&tree, "node-sharing").unwrap()["name"]
            .as_str()
            .unwrap()
            .contains("including your files and folders")
    );
    rt.click("node-auth-bearer");
    rt.frame(1.);
    let [_, y, _, h] = rt.presented("node-token-field").unwrap().0;
    let [_, top, _, height] = rt.presented("node-editor").unwrap().0;
    assert!(y >= top - 1. && y + h <= top + height + 1.);
    rt.update(|_, tx| tx.focus_in_and_reveal("node-token", "input", false));
    rt.frame(0.);
    key(&mut rt, Key::Enter);
    assert_eq!(focused(&rt).as_deref(), Some("node-test"));
    assert!(rt.state.node_editor.as_ref().unwrap().result.is_none());
    assert!(rt.state.lib.settings.nodes.is_empty());
}

#[test]
fn manage_nodes_independently_of_unsaved_ethereum_settings() {
    let mut rt = app();
    rt.click("settings");
    assert_eq!(
        find(&rt.accessibility_json(), "confirm").unwrap()["name"],
        "Done"
    );
    rt.update(|s, _| {
        s.rpc = TextEdit::new("https://rpc.example.org").secure();
        s.api = TextEdit::new("unsaved key").secure();
    });
    let saved_rpc = rt.state.lib.settings.rpc.clone();
    rt.click("node-add");
    assert_eq!(focused(&rt).as_deref(), Some("input"));
    key(&mut rt, Key::Text("Studio".into()));
    key(&mut rt, Key::Tab);
    key(&mut rt, Key::Text("http://insecure.example.org".into()));
    rt.click("confirm");
    assert!(
        rt.state
            .node_editor
            .as_ref()
            .unwrap()
            .result
            .as_ref()
            .unwrap()
            .is_err()
    );
    assert!(rt.state.lib.settings.nodes.is_empty());
    rt.update(|s, _| {
        s.node_editor.as_mut().unwrap().url = TextEdit::new("https://ipfs.example.org/api/v0");
    });
    rt.click("confirm");
    assert!(rt.state.node_editor.is_none());
    assert_eq!(rt.state.panel, Panel::Settings);
    assert_eq!(
        find(&rt.accessibility_json(), "confirm").unwrap()["name"],
        "Save Ethereum settings"
    );
    assert_eq!(rt.state.api.text, "unsaved key");
    assert_eq!(rt.state.rpc.text, "https://rpc.example.org");
    assert!(rt.state.lib.settings.rpc == saved_rpc);
    let node = rt.state.lib.settings.nodes[0].clone();
    assert_eq!(node.name, "Studio");
    assert_eq!(node.url, "https://ipfs.example.org");
    assert!(node.enabled);
    rt.click(&format!("node-sync-{}", node.id));
    assert!(!rt.state.lib.settings.nodes[0].enabled);
    rt.click(&format!("node-edit-{}", node.id));
    rt.update(|s, _| s.node_editor.as_mut().unwrap().name = TextEdit::new("Studio archive"));
    rt.click("confirm");
    assert_eq!(rt.state.lib.settings.nodes[0].name, "Studio archive");
    assert!(!rt.state.lib.settings.nodes[0].enabled);
    rt.click(&format!("node-edit-{}", node.id));
    rt.click("node-remove");
    assert_eq!(focused(&rt).as_deref(), Some("cancel"));
    key(&mut rt, Key::Enter);
    assert!(!rt.state.node_editor.as_ref().unwrap().confirming);
    assert_eq!(rt.state.lib.settings.nodes.len(), 1);
    rt.click("node-remove");
    rt.click("confirm");
    assert!(rt.state.lib.settings.nodes.is_empty());
    assert_eq!(rt.state.panel, Panel::Settings);
}

#[test]
fn editor_masks_secrets_and_discards_outdated_tests() {
    let mut rt = app();
    rt.click("settings");
    rt.click("node-add");
    rt.click("node-auth-bearer");
    rt.update(|s, tx| {
        let editor = s.node_editor.as_mut().unwrap();
        assert_eq!(editor.auth, Auth::Bearer);
        assert!(editor.secret.is_secure());
        editor.finish_test(Ok("Connected · 8 pins".into()));
        tx.focus_in_and_reveal("node-token", "input", false);
    });
    rt.frame(0.);
    assert!(rt.presented("node-result").is_some());
    key(&mut rt, Key::Text("private-bearer-token".into()));
    assert_eq!(
        rt.state.node_editor.as_ref().unwrap().secret.text,
        "private-bearer-token"
    );
    assert!(rt.state.node_editor.as_ref().unwrap().result.is_none());
    let json = rune::rune_json::to_string(&rt.accessibility_json()).unwrap();
    assert!(!json.contains("private-bearer-token"));

    rt.update(|_, tx| tx.focus_in_and_reveal("node-url", "input", false));
    rt.frame(0.);
    key(&mut rt, Key::Text("https://different.example.org".into()));
    let secret = &rt.state.node_editor.as_ref().unwrap().secret;
    assert!(secret.text.is_empty() && secret.is_secure());
    rt.update(|s, _| {
        s.node_editor.as_mut().unwrap().secret = TextEdit::new("other token").secure()
    });
    rt.click("node-auth-basic");
    assert!(
        rt.state
            .node_editor
            .as_ref()
            .unwrap()
            .secret
            .text
            .is_empty()
    );
    assert!(rt.presented("node-username").is_some());
    assert!(rt.presented("node-password").is_some());
    rt.click("node-auth-key");
    assert!(rt.presented("node-header").is_some());
    assert!(rt.presented("node-key").is_some());
    rt.update(|s, _| {
        let editor = s.node_editor.as_mut().unwrap();
        editor.busy = true;
        editor.testing = true;
    });
    rt.frame(0.);
    rt.click("node-auth-none");
    rt.click("cancel");
    key(&mut rt, Key::Escape);
    key(&mut rt, Key::Command('n'));
    assert_eq!(rt.state.panel, Panel::Settings);
    assert_eq!(rt.state.node_editor.as_ref().unwrap().auth, Auth::ApiKey);
    rt.update(|s, _| s.node_editor.as_mut().unwrap().fail("Access denied".into()));
    rt.frame(0.);
    assert_eq!(
        find(&rt.accessibility_json(), "node-result").unwrap()["role"],
        "alert"
    );
    key(&mut rt, Key::Escape);
    assert!(rt.state.node_editor.is_none());
    assert_eq!(rt.state.panel, Panel::Settings);
}

#[test]
fn node_statuses_follow_ids_and_fit_small_windows_with_scaled_text() {
    let mut rt = app();
    rt.set_viewport((720., 580.), 2.);
    rt.set_system_text_scale(2.);
    rt.set_touch_controls(true);
    rt.set_system_increased_contrast(true);
    rt.update(|s, tx| {
        s.show(Panel::Settings, tx);
        s.lib.settings.nodes = vec![
            Connection {
                id: "paused".into(),
                name: "Disabled node".into(),
                url: "http://127.0.0.1:5001".into(),
                enabled: false,
                ..Default::default()
            },
            Connection {
                id: "remote".into(),
                name: "S".repeat(80),
                url: format!("https://example.org/{}", "api".repeat(48)),
                auth: Auth::Basic,
                header: String::new(),
                ..Default::default()
            },
        ];
        s.snap.node_ids = vec![String::new(), "remote".into()];
        s.snap.nodes = vec!["8 pins".into(), "offline · Check your connection.".into()];
    });
    rt.update(|s, _| s.api = TextEdit::new("edited").secure());
    rt.frame(0.);
    let tree = rt.accessibility_json();
    assert_eq!(
        find(&tree, "node-status-paused").unwrap()["name"],
        "Disabled"
    );
    assert_eq!(
        find(&tree, "node-status-remote").unwrap()["name"],
        "Offline · Check your connection."
    );
    assert!(
        rt.overflow_warnings().is_empty(),
        "{:?}",
        rt.overflow_warnings()
    );
    rt.update(|s, _| {
        let mut editor = Editor::new(Some(&s.lib.settings.nodes[1]));
        assert_eq!(editor.header.text, "X-API-Key");
        editor.fail("Access denied. Check the credentials and permissions.".into());
        s.node_editor = Some(editor);
    });
    rt.frame(0.);
    assert!(
        rt.overflow_warnings().is_empty(),
        "{:?}",
        rt.overflow_warnings()
    );
    for id in ["node-sharing", "node-test", "confirm", "cancel"] {
        let [x, y, w, h] = rt.presented(id).unwrap().0;
        assert!(x >= 0. && y >= 0. && x + w <= 721. && y + h <= 581., "{id}");
    }
}

#[test]
#[ignore = "uses the bundled offline Kubo"]
fn testing_a_node_reads_pins_without_saving_or_enabling_it() -> anyhow::Result<()> {
    use std::time::{Duration, Instant};
    let temp = tempfile::tempdir()?;
    let daemon = crate::kubo::Daemon::start(&temp.path().join("kubo"), true)?;
    let before = daemon.node.pins()?;
    let mut rt = app();
    rt.click("settings");
    rt.click("node-add");
    rt.update(|s, _| s.node_editor.as_mut().unwrap().url = TextEdit::new(&daemon.node.url));
    rt.click("node-test");
    let start = Instant::now();
    while rt.state.node_editor.as_ref().unwrap().busy {
        assert!(start.elapsed() < Duration::from_secs(10));
        std::thread::sleep(Duration::from_millis(10));
        rt.frame(0.);
    }
    let report = rt
        .state
        .node_editor
        .as_ref()
        .unwrap()
        .result
        .as_ref()
        .unwrap();
    assert!(report.as_ref().unwrap().starts_with("Connected"));
    assert!(rt.state.lib.settings.nodes.is_empty());
    assert_eq!(daemon.node.pins()?, before);
    Ok(())
}
