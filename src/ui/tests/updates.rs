use super::*;
use crate::updates::{Status, VERSION};

fn disabled(rt: &Runtime<State>, id: &str) -> bool {
    find(&rt.accessibility_json(), id).unwrap()["states"]
        .as_array()
        .is_some_and(|states| states.iter().any(|state| state == "disabled"))
}

#[test]
fn daily_checks_require_consent_and_do_not_save_connection_edits() {
    let mut rt = app();
    rt.update(|s, _| {
        s.updates.status = Status::Idle;
        s.panel = Panel::UpdateConsent;
    });
    rt.frame(0.);
    assert_eq!(focused(&rt).as_deref(), Some("update-decline"));
    key(&mut rt, Key::Enter);
    assert!(!rt.state.updates.automatic);
    assert_eq!(rt.state.panel, Panel::None);
    rt.update(|s, _| s.panel = Panel::UpdateConsent);
    rt.frame(0.);
    key(&mut rt, Key::Tab);
    assert_eq!(focused(&rt).as_deref(), Some("update-enable"));
    key(&mut rt, Key::Enter);
    assert!(rt.state.updates.automatic);
    assert_eq!(rt.state.panel, Panel::None);
    rt.click("settings");
    let initial = rt.state.lib.settings.rpc.clone();
    rt.update(|s, _| s.rpc = TextEdit::new("unsaved endpoint").secure());
    rt.frame(0.);
    assert_eq!(
        find(&rt.accessibility_json(), "update-auto").unwrap()["role"],
        "switch"
    );
    rt.click("update-auto");
    assert!(!rt.state.updates.automatic);
    assert!(rt.state.lib.settings.rpc == initial);
    assert_eq!(rt.state.rpc.text, "unsaved endpoint");
    assert_eq!(rt.state.panel, Panel::Settings);
}

#[test]
fn update_offer_shows_notes_and_later_preserves_the_current_view() {
    let mut rt = app();
    rt.update(|s, _| {
        s.updates.status = Status::Available;
        s.updates.version = "1.2.0".into();
        s.updates.notes = "Faster artwork previews.\n".repeat(18);
        s.updates.size = 32_000_000;
    });
    rt.frame(0.);
    assert!(rt.presented("update-badge").is_some());
    assert_eq!(
        find(&rt.accessibility_json(), "settings").unwrap()["name"],
        "Settings · Update available"
    );
    rt.click("settings");
    let tree = rt.accessibility_json();
    let status = find(&tree, "update-status").unwrap()["name"]
        .as_str()
        .unwrap();
    assert!(status.contains("1.2.0") && status.contains("32.0 MB"));
    assert!(rt.presented("update-download").is_some());
    focus(&mut rt, "update-notes");
    key(&mut rt, Key::End);
    assert!(rt.scroll_offset_f64("update-notes").unwrap().1 > 0.);
    focus(&mut rt, "update-later");
    key(&mut rt, Key::Enter);
    assert_eq!(focused(&rt).as_deref(), Some("update-review"));
    assert!(rt.presented("update-download").is_none());
    assert!(rt.presented("update-badge").is_none());
    assert!(rt.state.tab == Tab::Gallery);
    assert_eq!(rt.state.updates.status, Status::Available);
    key(&mut rt, Key::Enter);
    assert!(rt.presented("update-download").is_some());
    assert!(rt.presented("update-badge").is_some());
    assert_eq!(focused(&rt).as_deref(), Some("update-later"));
}

#[test]
fn restart_allows_sync_but_waits_for_exports_and_connection_edits() {
    let mut rt = app();
    rt.update(|s, _| {
        s.updates.status = Status::Ready;
        s.updates.version = "1.2.0".into();
        s.lib.settings.rpc.clear();
        s.key_value.clear();
        s.importing = true;
        s.scan = Some(Default::default());
        s.progress = "Checking ownership…".into();
    });
    rt.frame(0.);
    rt.click("settings");
    assert!(!disabled(&rt, "update-restart"));
    assert!(rt.presented("update-sync").is_some());
    assert!(rt.presented("update-blocker").is_none());
    rt.update(|s, _| {
        s.cancel_scan();
        s.snap.pending = "Pinning artwork".into();
        s.recovering = true;
    });
    rt.frame(0.);
    assert!(!disabled(&rt, "update-restart"));
    assert!(rt.presented("update-sync").is_some());
    rt.update(|s, _| s.exports = 1);
    rt.frame(0.);
    assert!(disabled(&rt, "update-restart"));
    assert!(rt.presented("update-blocker").is_some());
    rt.update(|s, tx| {
        s.exports = 0;
        s.edit_node(None, tx);
    });
    rt.frame(0.);
    assert!(rt.state.update_blocker().is_some());
    rt.update(|s, _| {
        s.cancel_node();
        s.rpc = TextEdit::new("https://rpc.example.org").secure();
    });
    rt.frame(0.);
    assert!(disabled(&rt, "update-restart"));
    rt.update(|s, _| {
        s.rpc = TextEdit::new(&s.lib.settings.rpc).secure();
        s.api = TextEdit::new("unsaved discovery key").secure();
    });
    rt.frame(0.);
    assert!(disabled(&rt, "update-restart"));
    rt.update(|s, _| s.api = TextEdit::new(&s.key_value).secure());
    rt.frame(0.);
    assert!(!disabled(&rt, "update-restart"));
    assert!(rt.presented("update-blocker").is_none());
    assert_eq!(rt.state.updates.status, Status::Ready);
    rt.update(|s, _| s.updates.status = Status::Restarting);
    rt.frame(0.);
    key(&mut rt, Key::Command('n'));
    assert_eq!(rt.state.panel, Panel::Settings);
    assert!(rt.presented("update-restarting").is_some());
    assert!(rt.presented("settings").is_none() && rt.presented("confirm").is_none());
    let db = Store::open(std::path::Path::new(":memory:")).unwrap();
    let mut viewer = crate::tests::library_view(db, Library::default(), detached);
    viewer.update(|s, _| {
        s.sample();
        s.pop_idx = Some(0);
        s.updates.status = Status::Restarting;
    });
    viewer.frame(0.);
    assert!(viewer.presented("update-restarting").is_some());
    assert!(viewer.presented("detached-titlebar").is_none());
}

#[test]
fn update_controls_match_installation_and_fit_small_windows() {
    let mut rt = app();
    rt.set_viewport((720., 580.), 2.);
    rt.set_system_text_scale(2.);
    rt.set_touch_controls(true);
    rt.set_system_increased_contrast(true);
    rt.update(|s, tx| s.show(Panel::UpdateConsent, tx));
    rt.frame(0.);
    assert!(rt.overflow_warnings().is_empty());
    key(&mut rt, Key::Escape);
    assert_eq!(rt.state.panel, Panel::None);
    assert!(!rt.state.updates.automatic);
    rt.update(|s, tx| {
        s.show(Panel::Settings, tx);
        s.updates.notes = "word".repeat(220);
        s.updates.version = "1.2.0".into();
        s.updates.size = 100;
        s.updates.downloaded = 50;
    });
    for status in [
        Status::Local,
        Status::Managed,
        Status::Portable,
        Status::Idle,
        Status::Checking,
        Status::Current,
        Status::Available,
        Status::Downloading,
        Status::Ready,
        Status::Error("Check your connection and try again.".into()),
    ] {
        rt.update(|s, _| s.updates.status = status.clone());
        rt.frame(0.);
        let tree = rt.accessibility_json();
        assert!(
            find(&tree, "update-version").unwrap()["name"]
                .as_str()
                .unwrap()
                .contains(VERSION)
        );
        let eligible = !matches!(status, Status::Local | Status::Managed | Status::Portable);
        assert_eq!(rt.presented("update-auto").is_some(), eligible);
        assert_eq!(rt.presented("update-check").is_some(), eligible);
        assert_eq!(
            rt.presented("update-downloads").is_some(),
            status == Status::Portable
        );
        if eligible {
            assert_eq!(
                disabled(&rt, "update-check"),
                matches!(
                    status,
                    Status::Checking | Status::Downloading | Status::Ready
                )
            );
        }
        if status == Status::Downloading {
            assert_eq!(
                find(&tree, "update-progress").unwrap()["role"],
                "progress-indicator"
            );
        }
        if matches!(status, Status::Error(_)) {
            assert_eq!(find(&tree, "update-error").unwrap()["role"], "alert");
        }
        assert!(
            rt.overflow_warnings().is_empty(),
            "{status:?} {:?}",
            rt.overflow_warnings()
        );
    }
}
