use super::*;
use crate::app::{InitialSync, SyncStage};
use std::sync::{Arc, atomic::Ordering};

fn syncing() -> Runtime<State> {
    let mut rt = app();
    rt.update(|s, _| {
        s.goto(Tab::Collections);
        s.scan = Some(Default::default());
        s.importing = true;
        s.progress = "Finding collections…".into();
        s.initial_sync = Some(InitialSync {
            title: "sample.eth".into(),
            background: false,
            stage: SyncStage::Finding,
        });
    });
    rt.frame(0.);
    rt
}

#[test]
fn skip_keeps_the_same_import_running_and_reopens_at_the_latest_progress() {
    let mut rt = syncing();
    let stop = rt.state.scan.clone().unwrap();
    assert!(rt.state.initial_sync_visible());
    assert!(rt.presented("initial-sync").is_some());
    assert!(rt.presented("toolbar").is_none());
    let tree = rt.accessibility_json();
    assert_eq!(
        find(&tree, "sync-heading").unwrap()["name"],
        "Syncing your library"
    );
    let progress = find(&tree, "sync-progress").unwrap();
    assert_eq!(progress["role"], "progress-indicator");
    assert_eq!(progress["name"], "Initial sync");
    assert_eq!(progress["value"], "Finding collections…");
    assert_eq!(find(&tree, "skip-sync").unwrap()["name"], "Skip to library");

    key(&mut rt, Key::Escape);
    assert!(!rt.state.initial_sync_visible());
    assert!(rt.presented("toolbar").is_some());
    let tree = rt.accessibility_json();
    assert!(find(&tree, "skip-sync").is_none());
    assert_eq!(find(&tree, "show-sync").unwrap()["name"], "Show progress");
    assert_eq!(find(&tree, "stop").unwrap()["name"], "Stop");
    rt.click("Files");
    assert!(rt.state.tab == Tab::Files);
    rt.update(|s, _| {
        s.initial_sync.as_mut().unwrap().stage = SyncStage::Reading { done: 6, total: 8 };
    });
    rt.frame(0.);
    let tree = rt.accessibility_json();
    assert_eq!(
        find(&tree, "sync-compact-progress").unwrap()["value"],
        "6 of 8"
    );
    rt.click("show-sync");
    assert!(rt.state.initial_sync_visible());
    let tree = rt.accessibility_json();
    let progress = find(&tree, "sync-progress").unwrap();
    assert_eq!(progress["value"], "6 of 8");
    assert_eq!(progress["range"][0].as_f64(), Some(0.75));
    key(&mut rt, Key::Enter);
    assert!(rt.presented("show-sync").is_some());
    assert!(rt.state.importing);
    assert!(Arc::ptr_eq(&stop, rt.state.scan.as_ref().unwrap()));
    assert!(!stop.load(Ordering::Acquire));
}

#[test]
fn stop_in_the_footer_cancels_the_background_import() {
    let mut rt = syncing();
    let stop = rt.state.scan.clone().unwrap();
    rt.click("skip-sync");
    assert!(!stop.load(Ordering::Acquire));
    focus(&mut rt, "stop");
    key(&mut rt, Key::Enter);
    assert!(stop.load(Ordering::Acquire));
    assert!(!rt.state.importing);
    assert!(rt.state.scan.is_none());
    assert!(rt.state.initial_sync.is_none());
    assert!(rt.presented("show-sync").is_none());
    assert!(rt.presented("stop").is_none());
}

#[test]
fn opening_a_ready_library_dismisses_initial_sync() {
    let mut rt = syncing();
    rt.update(|s, _| {
        s.scan = None;
        s.importing = false;
        s.progress.clear();
        s.initial_sync.as_mut().unwrap().stage = SyncStage::Ready {
            collections: 6,
            artworks: 6,
        };
    });
    rt.frame(0.);
    let tree = rt.accessibility_json();
    assert_eq!(
        find(&tree, "sync-heading").unwrap()["name"],
        "Your library is ready"
    );
    assert_eq!(find(&tree, "sync-progress").unwrap()["value"], "6 artworks");
    assert_eq!(find(&tree, "skip-sync").unwrap()["name"], "Open library");
    key(&mut rt, Key::Tab);
    assert_eq!(focused(&rt).as_deref(), Some("skip-sync"));
    key(&mut rt, Key::Enter);
    assert!(rt.state.initial_sync.is_none());
    assert!(rt.presented("toolbar").is_some());
    assert!(rt.presented("show-sync").is_none());
    assert!(rt.presented("stop").is_none());
}

#[test]
fn sync_controls_fit_the_minimum_window_with_large_text() {
    let mut rt = syncing();
    rt.set_viewport((720., 580.), 2.);
    rt.set_chrome_insets(rune::ChromeInsets::new(84., 0., 56.));
    rt.set_system_text_scale(2.);
    rt.set_touch_controls(true);
    rt.update(|s, _| {
        let sync = s.initial_sync.as_mut().unwrap();
        sync.title = format!("0x{}", "ab".repeat(20));
        sync.stage = SyncStage::Reading {
            done: 99_999,
            total: 100_000,
        };
    });
    rt.frame(0.);
    let assert_fits = |rt: &Runtime<State>, keys: &[&str]| {
        for id in keys {
            let [x, y, w, h] = rt.presented(id).unwrap_or_else(|| panic!("missing {id}")).0;
            assert!(
                x >= 0. && y >= 0. && w > 0. && h > 0. && x + w <= 721. && y + h <= 581.,
                "clipped {id} {x} {y} {w} {h}"
            );
        }
        assert!(
            rt.overflow_warnings().is_empty(),
            "{:?}",
            rt.overflow_warnings()
        );
    };
    assert_fits(&rt, &["sync-heading", "sync-progress", "skip-sync"]);
    rt.click("skip-sync");
    assert_fits(&rt, &["show-sync", "stop"]);
}
