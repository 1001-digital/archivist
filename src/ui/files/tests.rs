use super::*;
use crate::library::{Library, Store};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

fn files() -> Runtime<State> {
    let db = Store::open(Path::new(":memory:")).unwrap();
    let mut rt = crate::tests::library_ui(db, Library::default());
    rt.set_system_reduced_motion(true);
    rt.set_viewport((720., 580.), 2.);
    rt.update(|s, _| s.goto(Tab::Files));
    rt.frame(0.);
    rt
}

fn review_drop(rt: &mut Runtime<State>, target: &str, items: &[(PathBuf, bool)]) {
    let rect @ [x, y, w, h] = rt.presented(target).unwrap().0;
    let at = Some((x + w / 2., y + h / 2.));
    let count = rt.state.lib.items.len();
    let paths: Vec<_> = items.iter().map(|(p, _)| p.clone()).collect();
    rt.drag_files_with(
        paths.clone(),
        at,
        Mods {
            shift: true,
            ..Mods::NONE
        },
        DragOperations::COPY | DragOperations::MOVE,
    );
    rt.frame(0.);
    assert_eq!(
        rt.drop_feedback().unwrap().accepted_operations(),
        DragOperations::COPY
    );
    assert_eq!(
        rt.presented("files-drop-hint").unwrap().0,
        rt.presented("files").unwrap().0
    );
    assert_eq!(rt.presented(target).unwrap().0, rect);
    assert!(
        rt.overflow_warnings().is_empty(),
        "{:?}",
        rt.overflow_warnings()
    );
    rt.drop_files(paths, at);
    rt.frame(0.);
    assert!(!rt.state.drop_hover);
    assert!(rt.presented("files-drop-hint").is_none());
    let start = Instant::now();
    while rt.state.local_pin.is_none() {
        assert!(
            start.elapsed() < Duration::from_secs(3),
            "{}",
            rt.state.notice
        );
        std::thread::sleep(Duration::from_millis(5));
        rt.frame(0.);
    }
    let review = rt.state.local_pin.as_ref().unwrap();
    assert!(review.dropped);
    assert_eq!(review.items, items);
    assert_eq!(rt.state.panel, Panel::Pin);
    assert!(rt.state.scan.is_none());
    assert_eq!(rt.state.lib.items.len(), count);
    rt.click("close");
}

#[test]
fn drops_open_review_on_empty_files_rows_search_and_open_folders() {
    let mut rt = files();
    let file = tempfile::NamedTempFile::new().unwrap();
    let folder = tempfile::tempdir().unwrap();
    let items = [
        (file.path().to_owned(), false),
        (folder.path().to_owned(), true),
    ];
    rt.set_system_text_scale(2.);
    rt.frame(0.);
    review_drop(&mut rt, "start-pin", &items);
    rt.set_system_text_scale(1.);
    rt.update(|s, _| {
        s.sample();
        s.goto(Tab::Files);
    });
    rt.frame(0.);
    review_drop(&mut rt, "file-0", &items[..1]);
    rt.update(|s, _| {
        s.query = TextEdit::new("missing");
        s.reset_results();
    });
    rt.frame(0.);
    review_drop(&mut rt, "no-files", &items[1..]);
    assert_eq!(rt.state.query.text, "missing");
    rt.update(|s, tx| {
        s.query.clear();
        let mut folder = s.snap.files["Orbit"].clone();
        folder.dir = true;
        s.enter_folder(folder, vec![s.snap.files["Drift"].clone()], tx);
    });
    rt.frame(0.);
    review_drop(&mut rt, "file-0", &items);
    assert!(rt.state.current_folder().is_some());
}

#[test]
fn hover_clears_on_exit_and_drops_require_an_idle_files_pane_and_copy() {
    let mut rt = files();
    let file = tempfile::NamedTempFile::new().unwrap();
    let paths = vec![file.path().to_owned()];
    let at = Some((120., 140.));
    rt.drag_files(paths.clone(), at);
    rt.frame(0.);
    assert!(rt.state.drop_hover);
    rt.drag_files_to(Some((120., 20.)));
    rt.frame(0.);
    assert!(!rt.state.drop_hover);
    rt.drag_files_to(at);
    rt.frame(0.);
    assert!(rt.state.drop_hover);
    rt.drag_files_leave();
    rt.frame(0.);
    assert!(rt.presented("files-drop-hint").is_none());

    rt.drag_files_with(paths.clone(), at, Mods::NONE, DragOperations::MOVE);
    rt.frame(0.);
    assert!(rt.drop_feedback().unwrap().operation().is_none());
    assert!(!rt.state.drop_hover);
    rt.drop_files_with(
        paths.clone(),
        at,
        Mods::NONE,
        DragOperations::MOVE,
        Some(DragOperation::Move),
    );
    rt.frame(0.);
    assert_eq!(rt.state.panel, Panel::None);
    assert!(rt.state.notice.is_empty());

    let ignored = |rt: &mut Runtime<State>| {
        rt.frame(0.);
        let request = rt.state.pin_request;
        rt.drag_files(paths.clone(), at);
        rt.frame(0.);
        assert!(rt.drop_hovered().is_none());
        assert!(!rt.state.drop_hover);
        rt.drop_files(paths.clone(), at);
        rt.frame(0.);
        assert_eq!(rt.state.pin_request, request);
        assert!(rt.state.local_pin.is_none());
    };
    rt.update(|s, tx| s.show(Panel::Settings, tx));
    ignored(&mut rt);
    rt.update(|s, _| {
        s.back();
        s.scan = Some(Default::default());
    });
    ignored(&mut rt);
    rt.update(|s, _| {
        s.cancel_scan();
        s.opening_folder = Some("busy".into());
    });
    ignored(&mut rt);
    rt.update(|s, _| s.goto(Tab::Gallery));
    ignored(&mut rt);
}
