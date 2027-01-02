use crate::{
    app::{State, Tab},
    chain::*,
    connections::Connection,
    kubo::*,
    library::*,
    ui,
};
use std::sync::Arc;

#[test]
fn rpc_defaults_migrate_without_replacing_saved_overrides() -> anyhow::Result<()> {
    const OLD: &str = "https://ethereum-rpc.publicnode.com";
    let home = tempfile::tempdir()?;
    let path = home.path().join("library.sqlite");
    let db = Store::open(&path)?;
    let lib = db.load()?;
    let configured = std::env::var("ETH_RPC_URL").unwrap_or_default();
    assert!(lib.settings.rpc == configured);

    let mut legacy = serde_json::to_value(&lib)?;
    let settings = legacy["settings"].as_object_mut().unwrap();
    settings.remove("rpc_migrated");
    for rpc in [
        OLD,
        "https://rpc.example.org/key",
        "http://127.0.0.1:8545",
        "https://ethereum-rpc.publicnode.com/",
    ] {
        legacy["settings"]["rpc"] = rpc.into();
        db.0.execute("UPDATE catalog SET body=?1", [legacy.to_string()])?;
        let expected = if rpc == OLD && configured != OLD {
            ""
        } else {
            rpc
        };
        assert_eq!(Store::reopen(&path)?.1.settings.rpc, expected);
        assert_eq!(db.load()?.settings.rpc, expected);
    }

    let mut current = db.load()?;
    current.settings.rpc = OLD.into();
    db.save(&current)?;
    assert_eq!(Store::reopen(&path)?.1.settings.rpc, OLD);
    Ok(())
}

#[test]
fn legacy_kubo_migration_is_local_only_and_read_only_until_saved() -> anyhow::Result<()> {
    let home = tempfile::tempdir()?;
    let path = home.path().join("library.sqlite");
    let db = Store::open(&path)?;
    let mut legacy = serde_json::to_value(db.load()?)?;
    legacy["settings"].as_object_mut().unwrap().remove("nodes");
    for url in [
        "",
        "http://other.example:5001",
        "https://example.org",
        "http://user:pass@127.0.0.1:5001",
        "http://127.0.0.1:5001/",
    ] {
        legacy["settings"]["external"] = url.into();
        let body = legacy.to_string();
        db.0.execute("UPDATE catalog SET body=?1", [&body])?;
        let (_, migrated) = Store::reopen(&path)?;
        assert_eq!(
            db.0.query_row("SELECT body FROM catalog", [], |row| row
                .get::<_, String>(0))?,
            body
        );
        let again = db.load()?;
        assert_eq!(migrated.settings.nodes, again.settings.nodes);
        if url == "http://127.0.0.1:5001/" {
            assert_eq!(again.settings.nodes.len(), 1);
            let added = &again.settings.nodes[0];
            assert_eq!(added.url, "http://127.0.0.1:5001");
            assert!(added.enabled && !added.id.is_empty() && added.credential.is_none());
        } else {
            assert!(again.settings.nodes.is_empty());
        }
        db.save(&again)?;
        let saved = db.load()?;
        assert_eq!(saved.settings.nodes, again.settings.nodes);
        assert_eq!(serde_json::to_value(saved)?["settings"]["external"], "");
    }
    Ok(())
}

#[test]
fn tray_art_renders_at_both_display_scales() {
    let icon = crate::tray_icon().unwrap();
    assert_eq!(icon.template, cfg!(target_os = "macos"));
    for source in [
        &include_bytes!("../assets/tray.svg")[..],
        &include_bytes!("../assets/tray-linux.svg")[..],
    ] {
        for size in [22, 44] {
            let (w, h, rgba) =
                rune::svg_rgba_with_options(source, &rune::SvgRasterOptions::new(size)).unwrap();
            assert_eq!((w, h), (size, size));
            let alpha = |x, y| rgba[((y * size + x) * 4 + 3) as usize];
            assert!(alpha(size / 2, size / 8) > 128);
            assert_eq!(alpha(size / 2, size * 3 / 4), 0);
        }
    }
}

pub(crate) fn library_ui(db: Store, lib: Library) -> rune::Runtime<State> {
    library_view(db, lib, ui::view)
}

pub(crate) fn library_view(
    db: Store,
    lib: Library,
    view: fn(&State, &mut rune::Cx<State>) -> rune::El,
) -> rune::Runtime<State> {
    use rune::{App, AppSpec, Env};

    let size = (1120., 820.);
    let app = App::new(AppSpec::new("Navigation", size, || unreachable!(), view));
    let handle = app.handle();
    app.init(move || State::new(db, lib, Default::default(), handle, true))
        .headless_runtime(size, Env::default())
}

#[test]
fn navigation_fades_only_the_incoming_pane() {
    let db = Store::open(std::path::Path::new(":memory:")).unwrap();
    let mut rt = library_ui(db, Library::default());
    rt.update(|s, _| {
        s.sample();
        s.tab = Tab::Files;
    });
    rt.frame(0.);
    let fixed = [
        "desktop", "toolbar", "Files", "Gallery", "Activity", "Stats", "status",
    ];
    let baseline = fixed.map(|key| rt.presented(key).unwrap());
    assert_eq!(rt.presented("files-list").unwrap().1, 1.);
    for (button, destination) in [
        ("Gallery", "gallery-grid"),
        ("art-2", "art-info"),
        ("back", "gallery-grid"),
        ("Activity", "jobs"),
        ("Stats", "stats-list"),
        ("Files", "files-list"),
    ] {
        rt.click(button);
        // Rune includes any still-visible exiting nodes in presented().
        for key in [
            "files-list",
            "gallery-grid",
            "art-info",
            "jobs",
            "stats-list",
        ] {
            if key != destination {
                assert!(rt.presented(key).is_none(), "{key} visible after {button}");
            }
        }
        assert_eq!(fixed.map(|key| rt.presented(key).unwrap()), baseline);
        let (rect, start) = rt.presented(destination).unwrap();
        assert!((0.85..1.).contains(&start));
        rt.frame(1. / 60.);
        assert!(rt.presented(destination).unwrap().1 > start);
        for _ in 0..5 {
            rt.frame(1. / 60.);
        }
        let (end_rect, end) = rt.presented(destination).unwrap();
        assert_eq!(rect, end_rect);
        assert!(end > 0.995);
    }

    rt.set_system_reduced_motion(true);
    rt.click("Gallery");
    assert!(rt.presented("files-list").is_none());
    assert_eq!(rt.presented("gallery-grid").unwrap().1, 1.);
}

#[test]
fn pagination_follows_the_last_row_and_opens_at_the_top() {
    let db = Store::open(std::path::Path::new(":memory:")).unwrap();
    let mut rt = library_ui(db, Library::default());
    rt.set_system_reduced_motion(true);
    rt.update(|s, _| {
        let works: Vec<_> = (0..201)
            .map(|i| Work {
                title: format!("Work {i}"),
                collection: "Test".into(),
                paths: vec![format!("path-{i}")],
                token: Some(TokenId {
                    id: i.to_string(),
                    ..Default::default()
                }),
                ..Default::default()
            })
            .collect();
        s.snap
            .pins
            .push(works.iter().map(|w| (w.key(), w.title.clone())).collect());
        s.lib.add(works.clone(), None, Default::default());
        s.review.rows = works;
        s.review.source = Some(Source {
            title: "Test".into(),
            address: "0x000000000000000000000000000000000000000a".into(),
            account: true,
            multi: false,
        });
    });
    rt.frame(0.);
    for (open, list, last, first_on_next) in [
        ("Gallery", "gallery-grid", "art-141", "art-140"),
        ("Files", "files-list/viewport", "file-99", "file-0"),
        ("Activity", "jobs", "cancel-101", "cancel-100"),
        ("review-import", "review", "select-49", "select-50"),
    ] {
        rt.click(open);
        let next_key = format!("{list}-next");
        let previous_key = format!("{list}-previous");
        let bounds = rt.presented(list).unwrap().0;
        let bottom = bounds[1] + bounds[3];
        assert!(
            rt.presented(&next_key).is_none_or(|(r, _)| r[1] >= bottom),
            "Next visible before scrolling {list}"
        );
        rt.update(|_, tx| tx.scroll_to_bottom_instant(list));
        rt.frame(0.);
        let end = rt.presented(last).unwrap().0;
        let next = rt.presented(&next_key).unwrap().0;
        assert!(
            next[1] >= end[1] + end[3] && next[1] + next[3] <= bottom,
            "Next outside {list}: {next:?}, last row {end:?}, viewport {bounds:?}"
        );
        rt.click(&next_key);
        rt.frame(0.);
        assert_eq!(rt.scroll_offset_f64(list), Some((0., 0.)), "{list}");
        for key in [&previous_key, &next_key] {
            assert!(rt.presented(key).is_none_or(|(r, _)| r[1] >= bottom));
        }
        let first = rt.presented(first_on_next).unwrap().0;
        assert!(first[1] >= bounds[1] && first[1] < bottom);
        rt.update(|_, tx| tx.scroll_to_bottom_instant(list));
        rt.frame(0.);
        rt.click(&previous_key);
        rt.frame(0.);
        assert_eq!(rt.scroll_offset_f64(list), Some((0., 0.)), "{list}");
        assert!(rt.presented(&previous_key).is_none());
    }

    // A one-item final page needs no scrolling to reach Previous.
    rt.update(|s, _| {
        s.goto(Tab::Files);
        s.file_page = 2;
    });
    rt.frame(0.);
    let file = rt.presented("file-0").unwrap().0;
    let previous = rt.presented("files-list/viewport-previous").unwrap().0;
    assert!(previous[1] >= file[1] + file[3]);
    assert!(previous[1] + previous[3] <= rt.presented("status").unwrap().0[1]);
    assert!(rt.presented("files-list/viewport-next").is_none());
}

#[test]
#[ignore]
fn local_daemon() {
    let home = tempfile::tempdir().unwrap();
    let d = Daemon::start(home.path(), true).unwrap_or_else(|e| {
        panic!(
            "{e}: {:?}",
            std::fs::read_to_string(home.path().join("desktop.log"))
        )
    });
    let path = home.path().join("demo.txt");
    std::fs::write(&path, "hello ipfs").unwrap();
    let o = std::process::Command::new(executable())
        .env("IPFS_PATH", home.path())
        .args(["add", "-Q", "--pin=false"])
        .arg(path)
        .output()
        .unwrap();
    assert!(o.status.success(), "{:?}", o);
    let cid = String::from_utf8(o.stdout).unwrap();
    let cid = cid.trim();
    let n = &d.node;
    assert!(!n.pins().unwrap().contains_key(cid));
    assert_eq!(n.stat(cid).unwrap().size, 10);
    n.pin(cid, "archivist").unwrap();
    assert_eq!(n.pins().unwrap()[cid], "archivist");
    assert_eq!(n.cat(cid, 20).unwrap(), b"hello ipfs");
    n.unpin(cid).unwrap();
    assert!(!n.pins().unwrap().contains_key(cid));
}
pub(crate) fn local_add(repo: &std::path::Path, name: &str, bytes: &[u8]) -> String {
    let path = repo.join(name);
    std::fs::write(&path, bytes).unwrap();
    let o = std::process::Command::new(executable())
        .env("IPFS_PATH", repo)
        .args(["add", "-Q", "--pin=false"])
        .arg(path)
        .output()
        .unwrap();
    assert!(o.status.success(), "{:?}", o);
    String::from_utf8(o.stdout).unwrap().trim().into()
}
#[test]
#[ignore = "uses the bundled offline Kubo"]
fn pin_local_from_files() -> anyhow::Result<()> {
    use std::{
        fs,
        time::{Duration, Instant},
    };

    fn wait_for_io(rt: &mut rune::Runtime<State>) {
        let start = Instant::now();
        while rt.state.scan.is_some() || rt.state.opening_folder.is_some() {
            assert!(
                start.elapsed() < Duration::from_secs(10),
                "{}",
                rt.state.progress
            );
            std::thread::sleep(Duration::from_millis(10));
            rt.frame(0.);
        }
    }

    fn choose(rt: &mut rune::Runtime<State>, paths: Vec<std::path::PathBuf>) -> anyhow::Result<()> {
        rt.click("choose-local");
        assert!(rt.file_dialog_multiple());
        rt.resolve_file_dialog_files(Some(paths))?;
        let start = Instant::now();
        while rt.state.local_pin.is_none() {
            assert!(
                start.elapsed() < Duration::from_secs(5),
                "{:?}",
                rt.state.field_error
            );
            std::thread::sleep(Duration::from_millis(5));
            rt.frame(0.);
        }
        Ok(())
    }

    let home = tempfile::tempdir()?;
    let data = home.path().join("archive");
    let daemon = Daemon::start(&data.join("kubo"), true)?;
    let path = data.join("library.sqlite");
    let db = Store::open(&path)?;
    let lib = db.load()?;
    let mut worker = Engine {
        db: Store::open(&path)?,
        local: daemon.node.clone(),
        snap: Snapshot::default(),
        revision: Arc::default(),
    };
    let mut rt = library_ui(db, lib);
    rt.update(|s, _| {
        s.node = Some(daemon.node.clone());
        s.root = data.clone();
    });
    rt.frame(0.);
    rt.click("Files");
    rt.click("start-pin");
    choose(&mut rt, vec![home.path().to_owned()])?;
    rt.click("pin-local");
    wait_for_io(&mut rt);
    assert!(
        rt.state.notice.contains("data folder"),
        "{}",
        rt.state.notice
    );
    assert!(rt.state.lib.items.is_empty());
    rt.click("change-pin");

    let folder = home.path().join("My folder");
    fs::create_dir(&folder)?;
    let file = folder.join("My file.json");
    let notes = home.path().join("Notes.txt");
    fs::write(&file, br#"{"test":1}"#)?;
    fs::write(&notes, "Edition notes")?;
    let confirm = |rt: &mut rune::Runtime<State>, name: &str, count: usize| {
        rt.frame(0.);
        assert!(rt.state.scan.is_none());
        rt.click("pin-local");
        wait_for_io(rt);
        assert_eq!(rt.state.panel, crate::Panel::None, "{}", rt.state.notice);
        assert!(rt.state.tab == Tab::Files);
        assert!(rt.state.local_pin.is_none());
        assert_eq!(rt.state.file_rows().len(), count);
        let selected = rt
            .state
            .file_rows()
            .iter()
            .find(|r| rt.state.file_table.is_selected(&r.id))
            .unwrap();
        assert_eq!(selected.file.name, name);
    };
    let prints = home.path().join("Prints");
    fs::create_dir_all(prints.join("Small"))?;
    fs::write(prints.join("Small/edition.txt"), "First edition")?;
    choose(
        &mut rt,
        vec![file.clone(), notes.clone(), folder.clone(), prints.clone()],
    )?;
    assert!(rt.state.db.load()?.items.is_empty());
    confirm(&mut rt, "Prints", 4);
    rt.click("pin");
    choose(&mut rt, vec![file])?;
    confirm(&mut rt, "My file.json", 4);
    fs::remove_dir_all(&folder)?;
    fs::remove_dir_all(prints)?;
    fs::remove_file(notes)?;
    let lib = worker.db.load()?;
    assert_eq!(lib.items.len(), 4);
    assert!(!serde_json::to_string(&lib)?.contains(&*home.path().to_string_lossy()));
    worker.reconcile(&lib, 0, |_| {})?;
    assert!(lib.items.iter().all(|e| worker.snap.ready(&e.work)));
    let cid = &lib.items[0].work.image;
    let notes_cid = &lib.items[1].work.image;
    let dir = &lib.items[2].work.image;
    let prints_cid = &lib.items[3].work.image;
    assert_eq!(worker.snap.files[cid].name, "My file.json");
    assert_eq!(daemon.node.cat(cid, 32)?, br#"{"test":1}"#);
    assert_eq!(daemon.node.cat(notes_cid, 32)?, b"Edition notes");
    assert_eq!(daemon.node.list(dir)?[0].cid, *cid);
    assert_eq!(
        daemon
            .node
            .cat(&format!("{prints_cid}/Small/edition.txt"), 32)?,
        b"First edition"
    );
    drop(rt);

    let db = Store::open(&path)?;
    let mut rt = library_ui(db, lib.clone());
    rt.update(|s, _| {
        s.headless = false;
        s.node = Some(daemon.node.clone());
        s.goto(Tab::Files);
    });
    rt.frame(0.);
    assert_eq!(rt.state.file_rows()[0].file.name, "My folder");
    rt.click("file-0");
    wait_for_io(&mut rt);
    assert_eq!(rt.state.current_folder().unwrap().cid, *dir);
    assert_eq!(rt.state.file_rows()[0].file.name, "My file.json");
    rt.click("copy-folder-cid");
    assert_eq!(rt.take_copy_request().as_deref(), Some(dir.as_str()));
    rt.click("Activity");
    rt.click("cancel-2");
    rt.click("confirm");
    worker.reconcile(&worker.db.load()?, 0, |_| {})?;
    let pins = daemon.node.pins()?;
    assert!(!pins.contains_key(dir));
    assert_eq!(pins[prints_cid], lib.tag);
    assert_eq!(pins[cid], lib.tag);
    assert_eq!(pins[notes_cid], lib.tag);
    Ok(())
}

#[test]
#[ignore = "uses the bundled offline Kubo"]
fn dropped_items_wait_for_consent_and_retry_only_unfinished_pins() -> anyhow::Result<()> {
    use std::{
        fs,
        time::{Duration, Instant},
    };

    fn wait_for(rt: &mut rune::Runtime<State>, ready: impl Fn(&State) -> bool) {
        let start = Instant::now();
        while !ready(&rt.state) {
            assert!(
                start.elapsed() < Duration::from_secs(10),
                "{}",
                rt.state.notice
            );
            std::thread::sleep(Duration::from_millis(10));
            rt.frame(0.);
        }
    }

    let home = tempfile::tempdir()?;
    let data = home.path().join("archive");
    let daemon = Daemon::start(&data.join("kubo"), true)?;
    let path = data.join("library.sqlite");
    let db = Store::open(&path)?;
    let lib = db.load()?;
    let mut rt = library_ui(db, lib);
    rt.update(|s, _| {
        s.root = data;
        s.node = Some(daemon.node.clone());
        s.goto(Tab::Files);
    });
    rt.frame(0.);
    let file = home.path().join("Notes.txt");
    let folder = home.path().join("Prints");
    let last = home.path().join("Labels.txt");
    fs::create_dir(&folder)?;
    fs::write(&file, "Notes")?;
    fs::write(&last, "Labels")?;
    fs::write(folder.join("edition.json"), "{}")?;
    let objects = || {
        daemon.node.rpc("repo/stat", &[], 4).unwrap()["NumObjects"]
            .as_u64()
            .unwrap()
    };
    let before = objects();
    for cancel in [true, false] {
        rt.drop_files(
            vec![file.clone(), folder.clone(), file.clone(), last.clone()],
            Some((400., 300.)),
        );
        wait_for(&mut rt, |s| s.local_pin.is_some());
        let selection = rt.state.local_pin.as_ref().unwrap();
        assert!(selection.dropped);
        assert_eq!(
            selection.items,
            [
                (file.clone(), false),
                (folder.clone(), true),
                (last.clone(), false)
            ]
        );
        assert!(rt.state.scan.is_none());
        assert!(rt.state.db.load()?.items.is_empty());
        assert_eq!(objects(), before);
        if cancel {
            rt.click("change-pin");
            assert_eq!(rt.state.panel, crate::Panel::None);
            assert!(rt.state.local_pin.is_none());
        }
    }
    // A folder may disappear between review and confirmation.
    let moved = home.path().join("moved");
    fs::rename(&folder, &moved)?;
    rt.click("pin-local");
    wait_for(&mut rt, |s| s.scan.is_none());
    assert!(rt.state.notice.contains("Prints"), "{}", rt.state.notice);
    assert_eq!(rt.state.db.load()?.items.len(), 1);
    assert_eq!(
        rt.state.local_pin.as_ref().unwrap().items,
        [(folder.clone(), true), (last, false)]
    );
    fs::rename(&moved, &folder)?;
    fs::remove_file(file)?;
    rt.click("pin-local");
    wait_for(&mut rt, |s| s.scan.is_none());
    assert_eq!(rt.state.panel, crate::Panel::None, "{}", rt.state.notice);
    let db = Store::open(&path)?;
    let lib = db.load()?;
    assert_eq!(lib.items.len(), 3);
    let mut worker = Engine {
        db,
        local: daemon.node.clone(),
        snap: Snapshot::default(),
        revision: Arc::default(),
    };
    worker.reconcile(&lib, 0, |_| {})?;
    assert!(lib.items.iter().all(|e| worker.snap.ready(&e.work)));
    assert_eq!(daemon.node.cat(&lib.items[0].work.image, 16)?, b"Notes");
    assert_eq!(daemon.node.cat(&lib.items[2].work.image, 16)?, b"Labels");
    assert_eq!(
        daemon.node.list(&lib.items[1].work.image)?[0].name,
        "edition.json"
    );
    Ok(())
}

#[test]
#[ignore = "uses the bundled offline Kubo"]
fn existing_image_pin_opens_in_gallery_after_restart() {
    use base64::Engine as _;
    let home = tempfile::tempdir().unwrap();
    let daemon = Daemon::start(home.path(), true).unwrap();
    let png = base64::engine::general_purpose::STANDARD
        .decode("iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII=")
        .unwrap();
    let cid = local_add(home.path(), "image", &png);
    let text = local_add(home.path(), "other.png", br#"{"icon":"<svg/>"}"#);
    let path = home.path().join("library.sqlite");
    let db = Store::open(&path).unwrap();
    let mut lib = db.load().unwrap();
    let direct = |id: &str| Work {
        title: id.into(),
        paths: vec![id.into()],
        image: id.into(),
        fingerprint: id.into(),
        ..Default::default()
    };
    lib.add(
        vec![
            direct(&cid),
            Work {
                title: "other.png".into(),
                ..direct(&text)
            },
        ],
        None,
        Default::default(),
    );
    db.save(&lib).unwrap();
    // Simulate a pin from before the format was saved in the resolved-file cache.
    daemon.node.pin(&cid, &lib.tag).unwrap();
    let old = serde_json::json!({"cid":cid, "name":cid, "size":png.len(), "dir":false});
    db.0.execute(
        "INSERT INTO resolved VALUES(?1, ?2)",
        [&cid, &old.to_string()],
    )
    .unwrap();
    let mut worker = Engine {
        snap: Snapshot {
            files: db.files().unwrap(),
            ..Default::default()
        },
        db,
        local: daemon.node.clone(),
        revision: Arc::default(),
    };
    worker.reconcile(&lib, 0, |_| {}).unwrap();
    assert_eq!(worker.snap.files[&cid].image_type(), Some("png"));
    assert!(!worker.snap.is_art(&lib.items[1].work));
    drop(worker);

    let db = Store::open(&path).unwrap();
    let lib = db.load().unwrap();
    let mut rt = library_ui(db, lib);
    rt.frame(0.);
    rt.click("Gallery");
    assert_eq!(rt.state.gallery().len(), 1);
    rt.click("art-0");
    assert!(rt.presented("copy-cid").is_some());
    assert!(rt.presented("evm").is_none());
    rt.click("asset-0");
    rt.click("go-art");
    assert_eq!(rt.state.view_idx, Some(0));
    rt.click("back");
    // A token using the very same primary image wins over the plain file card.
    rt.update(|s, _| {
        let token = Work {
            token: Some(TokenId {
                id: "2".into(),
                ..Default::default()
            }),
            ..direct(&cid)
        };
        s.lib.add(vec![token], None, Default::default());
    });
    assert_eq!(rt.state.gallery().len(), 1);
    rt.click("art-2");
    assert!(rt.presented("evm").is_some());
}

#[test]
#[ignore = "uses two local Kubo processes"]
fn sync_restore_shared_pins_and_preserve_unmanaged() {
    let home = tempfile::tempdir().unwrap();
    let a = home.path().join("a");
    let b = home.path().join("b");
    let first = Daemon::start(&a, true).unwrap();
    let second = Daemon::start(&b, true).unwrap();
    let cid = local_add(&a, "one.txt", b"instance one");
    let independent = local_add(&b, "two.txt", b"outside");
    second.node.pin(&independent, "another app").unwrap();
    let db = Store::open(&home.path().join("catalog.sqlite")).unwrap();
    let mut lib = db.load().unwrap();
    lib.settings.nodes = vec![Connection::legacy(second.node.url.clone())];
    let mut worker = Engine {
        db,
        local: first.node.clone(),
        snap: Snapshot::default(),
        revision: Arc::default(),
    };
    let w = Work {
        title: "one".into(),
        paths: vec![cid.clone()],
        fingerprint: cid.clone(),
        ..Default::default()
    };
    lib.add(vec![w.clone(), w.clone()], None, Default::default());
    assert_eq!(lib.items.len(), 1);
    lib.items[0].paused = true;
    worker.db.save(&lib).unwrap();
    lib = worker.db.load().unwrap();
    worker.reconcile(&lib, 0, |_| {}).unwrap();
    assert!(!worker.snap.ready(&w));
    lib.items[0].paused = false;
    worker.reconcile(&lib, 0, |_| {}).unwrap();
    assert!(worker.snap.ready(&w), "{:?}", worker.snap.errors);
    assert_eq!(second.node.cat(&cid, 32).unwrap(), b"instance one");
    assert!(!first.node.pins().unwrap().contains_key(&independent));
    second.node.unpin(&cid).unwrap();
    lib.settings.nodes[0].url = "http://127.0.0.1:1".into();
    worker.reconcile(&lib, 0, |_| {}).unwrap();
    assert!(!worker.snap.ready(&w));
    assert!(first.node.pins().unwrap().contains_key(&cid));
    lib.settings.nodes = vec![Connection::legacy(second.node.url.clone())];
    worker.reconcile(&lib, 0, |_| {}).unwrap();
    assert!(worker.snap.ready(&w));
    lib.add(
        vec![Work {
            fingerprint: "different version".into(),
            ..w.clone()
        }],
        None,
        Default::default(),
    );
    lib.items.remove(0);
    worker.reconcile(&lib, 0, |_| {}).unwrap();
    assert!(worker.snap.ready(&w));
    lib.items.clear();
    worker.reconcile(&lib, 0, |_| {}).unwrap();
    assert!(!first.node.pins().unwrap().contains_key(&cid));
    assert!(!second.node.pins().unwrap().contains_key(&cid));
    assert_eq!(second.node.pins().unwrap()[&independent], "another app");
    // Adopting an existing independent pin replicates it without taking ownership.
    let adopted = Work {
        title: "adopted".into(),
        fingerprint: independent.clone(),
        paths: vec![independent.clone()],
        ..Default::default()
    };
    lib.add(vec![adopted.clone()], None, Default::default());
    worker.reconcile(&lib, 0, |_| {}).unwrap();
    assert!(worker.snap.ready(&adopted));
    assert_eq!(first.node.cat(&independent, 20).unwrap(), b"outside");
    lib.items.clear();
    worker.reconcile(&lib, 0, |_| {}).unwrap();
    assert_eq!(second.node.pins().unwrap()[&independent], "another app");
    assert!(!first.node.pins().unwrap().contains_key(&independent));
}

#[test]
#[ignore = "uses three offline Kubo processes"]
fn sync_enabled_nodes_survives_offline_targets_and_configuration_changes() -> anyhow::Result<()> {
    let home = tempfile::tempdir()?;
    let repo = home.path().join("local");
    let local = Daemon::start(&repo, true)?;
    let a = Daemon::start(&home.path().join("a"), true)?;
    let b = Daemon::start(&home.path().join("b"), true)?;
    let cid = local_add(&repo, "one.txt", b"replicate");
    let independent = local_add(&home.path().join("b"), "two.txt", b"independent");
    b.node.pin(&independent, "another app")?;
    let db = Store::open(&home.path().join("catalog.sqlite"))?;
    let mut lib = db.load()?;
    let config = |id: &str, url: &str| Connection {
        id: id.into(),
        name: id.into(),
        ..Connection::legacy(url.into())
    };
    lib.settings.nodes = vec![
        config("a", &a.node.url),
        config("offline", "http://127.0.0.1:1"),
        Connection {
            auth: crate::connections::Auth::Bearer,
            ..config("no-key", "https://missing-key.invalid")
        },
        config("b", &b.node.url),
    ];
    let mut worker = Engine {
        db,
        local: local.node.clone(),
        snap: Snapshot::default(),
        revision: Arc::default(),
    };
    let work = Work {
        title: "one".into(),
        paths: vec![cid.clone()],
        fingerprint: cid.clone(),
        ..Default::default()
    };
    lib.add(vec![work.clone()], None, Default::default());
    worker.db.save(&lib)?;
    lib = worker.db.load()?;
    worker.reconcile(&lib, 0, |_| {})?;
    let snap = &worker.snap;
    assert_eq!(snap.node_ids, ["", "a", "offline", "no-key", "b"]);
    assert_eq!(snap.nodes.len(), 5);
    assert_eq!(snap.pins.len(), 5);
    assert_eq!(snap.targets.len(), 5);
    for i in [2, 3] {
        assert!(snap.nodes[i].starts_with("offline"));
        assert!(snap.targets[i].is_none() && snap.pins[i].is_empty());
    }
    assert!(snap.nodes[3].contains("credential"));
    assert_eq!(snap.targets[4].as_ref().unwrap().url, b.node.url);
    // A pin held only by a later remote can be read even when earlier
    // nodes are offline. Disabling it invalidates that cached route at once.
    let mut rt = library_ui(Store::open(std::path::Path::new(":memory:"))?, lib.clone());
    rt.update(|s, _| {
        s.node = Some(local.node.clone());
        s.snap = snap.clone();
    });
    let holder = rt.state.file_node(&independent).unwrap();
    assert_eq!(holder.url, b.node.url);
    assert_eq!(holder.cat(&independent, 20)?, b"independent");
    rt.update(|s, _| s.toggle_node("b"));
    assert_eq!(
        rt.state.file_node(&independent).unwrap().url,
        local.node.url
    );
    assert!(!snap.ready(&work));
    for n in [&local.node, &a.node, &b.node] {
        assert_eq!(n.pins()?[&cid], lib.tag);
        assert_eq!(n.cat(&cid, 16)?, b"replicate");
    }

    // Disabled nodes do not count towards readiness and are left untouched.
    for connection in &mut lib.settings.nodes[..3] {
        connection.enabled = false;
    }
    worker.reconcile(&lib, 0, |_| {})?;
    assert_eq!(worker.snap.node_ids, ["", "b"]);
    assert!(worker.snap.ready(&work));
    lib.items.clear();
    let revision = worker.revision.clone();
    worker.reconcile(&lib, 0, |_| {
        revision.store(1, std::sync::atomic::Ordering::Release)
    })?;
    // A newer configuration arrived while this generation was running.
    assert!(local.node.pins()?.contains_key(&cid));
    assert!(b.node.pins()?.contains_key(&cid));
    worker.reconcile(&lib, 1, |_| {})?;
    assert!(!local.node.pins()?.contains_key(&cid));
    assert!(!b.node.pins()?.contains_key(&cid));
    assert_eq!(a.node.pins()?[&cid], lib.tag);
    assert_eq!(b.node.pins()?[&independent], "another app");

    // Re-enable a node and remove the other. The removed node keeps its
    // independent pin and the re-enabled node releases only our stale pin.
    lib.settings.nodes.truncate(1);
    lib.settings.nodes[0].enabled = true;
    worker.reconcile(&lib, 1, |_| {})?;
    assert_eq!(worker.snap.node_ids, ["", "a"]);
    assert!(!a.node.pins()?.contains_key(&cid));
    assert_eq!(b.node.pins()?[&independent], "another app");
    Ok(())
}

#[test]
fn address_forms() {
    let cid = "QmUNLLsPACCz1vLxQVkXqqLX5R1X345qqfHbsf67hvA3Nn";
    for input in [
        format!("ipfs://{cid}/test%20a.png"),
        format!("/ipfs/{cid}/test a.png"),
        format!("https://example.com/ipfs/{cid}/test%20a.png?x=3"),
    ] {
        assert_eq!(path(&input), Some(format!("{cid}/test a.png")));
    }
    assert!(path(&format!("{cid}/%2e%2e/private")).is_none());
    assert!(path("https://example.com/bad").is_none());
    assert!(local_url("http://127.0.0.1:5001").is_ok());
    assert!(local_url("http://evil.test:5001").is_err());
    assert!(local_url("http://127.0.0.1@other.net:5001").is_err());
}
#[test]
fn token_ranges() {
    assert_eq!(
        ids("42, 42, 7-10, 0007").unwrap(),
        ["7", "8", "9", "10", "42"]
    );
    assert!(ids("42-1").is_err());
    assert!(ids("1-90000000").is_err());
    assert!(ids("1, xyz").is_err());
    assert!(ids("0").is_ok());
    let max = ethabi::ethereum_types::U256::MAX.to_string();
    assert_eq!(ids(&format!("{max},{max}")).unwrap(), [max]);
    assert!(ids("1--1").is_err());
    assert_eq!(ids("0-60000,30000-99999,0-99999").unwrap().len(), 100000);
    assert!(ids("0-99999,100000").is_err());
}
#[test]
#[ignore = "uses a mainnet RPC"]
fn example_metadata() {
    let c = Chain::new(Settings::default().rpc, String::new());
    c.mainnet().unwrap();
    let addr = "0x036721e5a769cc48b3189efbb9cce4471e8a48b1".to_string();
    let (name, multi) = c.detect(&addr).unwrap().unwrap();
    assert!(!multi);
    let t = TokenId {
        contract: addr,
        id: "1".into(),
        multi,
    };
    let names = std::collections::HashMap::from([(t.contract.clone(), name)]);
    let res = c
        .artworks(
            &Node::local("http://127.0.0.1:1".into()),
            &[t],
            &names,
            false,
        )
        .unwrap()
        .remove(0);
    let w = res.unwrap();
    assert!(!w.media().is_empty(), "{w:?}");
    eprintln!("{} · {} · {} pins", w.title, w.location(), w.paths.len());
}

#[test]
#[ignore = "uses the bundled offline Kubo"]
fn metadata_and_interactive_file_previews() {
    let home = tempfile::tempdir().unwrap();
    let d = Daemon::start(home.path(), true).unwrap();
    let raw = r#"{"name":"Room","description":"<script>not executable</script>"}"#;
    let metadata = local_add(home.path(), "32", raw.as_bytes());
    let html = local_add(
        home.path(),
        "entry",
        b"<!doctype html><canvas></canvas><script>1</script>",
    );
    let db = Store::open(&home.path().join("library.sqlite")).unwrap();
    let mut lib = db.load().unwrap();
    let direct = |id: &str| Work {
        title: id.into(),
        paths: vec![id.into()],
        image: id.into(),
        fingerprint: id.into(),
        ..Default::default()
    };
    lib.add(
        vec![direct(&metadata), direct(&html)],
        None,
        Default::default(),
    );
    let mut worker = Engine {
        db,
        local: d.node.clone(),
        snap: Snapshot::default(),
        revision: Arc::default(),
    };
    worker.reconcile(&lib, 0, |_| {}).unwrap();
    let mut json = worker.snap.files[&metadata].clone();
    assert!(json.json());
    assert!(!worker.snap.is_art(&lib.items[0].work));
    assert!(worker.snap.is_art(&lib.items[1].work));
    let preview = crate::preview::inspect(&d.node, &mut json)
        .unwrap()
        .unwrap();
    assert_eq!(preview.original, raw);
    assert!(crate::viewer::prepare(&d.node, &metadata, &metadata, false).is_err());
    let mut rt = library_ui(worker.db, lib);
    rt.update(|s, _| {
        s.open_file(json);
        s.file_text = Some(preview);
    });
    rt.frame(0.);
    let view = rt.presented(&format!("source-{metadata}-0")).unwrap().0;
    assert!(view[3] > 300., "Source area collapsed: {view:?}");
    assert!(rt.presented("source-text").is_some());
    assert!(rt.presented("copy-source").is_some());
    assert!(rt.presented("play-html").is_none());
    rt.click("close");
    rt.click("Gallery");
    assert_eq!(rt.state.gallery().len(), 1);
    rt.click("art-1");
    rt.click("asset-0");
    assert!(rt.presented("play-html").is_some());
    rt.click("play-html");
    assert!(rt.presented("html-view").is_some());
    rt.click("html-access");
    rt.click("cancel");
    assert!(rt.presented("html-view").is_some());
    rt.click("back-html");
    rt.click("go-art");
    assert_eq!(rt.state.view_idx, Some(1));
    rt.click("back");
    rt.click("Files");
    rt.update(|s, tx| {
        let parent = File {
            cid: "pinned-parent".into(),
            name: "folder".into(),
            dir: true,
            size: 0,
            mime: None,
        };
        let mut entry = s.snap.files[&html].clone();
        entry.name = "index.html".into();
        s.enter_folder(parent, vec![entry], tx);
    });
    rt.frame(0.);
    rt.click("file-0");
    assert_eq!(rt.state.file_path, "pinned-parent/index.html");
    rt.click("play-html");
    assert!(rt.state.file_player.is_some());
    assert!(!rt.state.file_player.as_ref().unwrap().network);
    rt.click("close-html");
    assert!(rt.state.file_player.is_none());
    assert!(rt.presented("files-list").is_some());
    assert_eq!(rt.state.current_folder().unwrap().cid, "pinned-parent");
}

#[test]
fn dialogs_stay_between_toolbar_and_status_when_resizing() {
    for rtl in [false, true] {
        let db = Store::open(std::path::Path::new(":memory:")).unwrap();
        let mut rt = if rtl {
            library_view(db, Library::default(), |s, cx| {
                ui::view(s, cx).dir(rune::Direction::Rtl)
            })
        } else {
            library_ui(db, Library::default())
        };
        check_dialog_bounds(&mut rt);
    }
}

fn check_dialog_bounds(rt: &mut rune::Runtime<State>) {
    use crate::app::Panel;
    rt.set_system_reduced_motion(true);
    rt.update(|s, _| {
        s.scope = Some(Source {
            title: "استكشاف المجموعة · A long collection name".into(),
            address: "0x000000000000000000000000000000000000000a".into(),
            account: false,
            multi: false,
        });
        s.review.source = s.scope.clone();
        s.review.rows = vec![
            Work {
                title: "Test work".into(),
                token: Some(TokenId::default()),
                ..Default::default()
            };
            55
        ];
        s.review.rows[0].spam = "Spam".into();
        s.review.notes =
            "305 owned · 15 ownership checks unavailable. Some mints may lack transfer logs."
                .into();
        s.review
            .failed
            .push((TokenId::default(), "Unavailable".into()));
        s.review.removed = 1;
        s.file = Some(File {
            cid: "sample".into(),
            name: "index.html".into(),
            size: 800,
            dir: false,
            mime: Some("text/html".into()),
        });
        s.file_text = Some(crate::preview::TextPreview::new(
            "<html>\n".repeat(100),
            false,
        ));
    });
    for ((width, height), scale) in [
        ((1120., 820.), 2.),
        ((720., 580.), 1.),
        ((1440., 900.), 2.),
        ((860., 620.), 1.),
    ] {
        rt.set_viewport((width, height), scale);
        rt.set_system_text_scale(scale);
        for (panel, action) in [
            (Panel::Html, "close-html"),
            (Panel::Detail, "export"),
            (Panel::Review, "import"),
            (Panel::Settings, "confirm"),
            (Panel::Sources, "confirm"),
            (Panel::Filter, "manage-help"),
            (Panel::Search, "confirm"),
            (Panel::Pin, "confirm"),
            (Panel::Account, "browse"),
            (Panel::Collection, "hide-collection"),
            (Panel::DropCollection, "confirm"),
            (Panel::Scope, "switch-mode"),
            (Panel::Remove, "confirm"),
            (Panel::Network, "confirm"),
            (Panel::HtmlNetwork, "confirm"),
        ] {
            rt.update(|s, _| {
                s.panel = panel;
                s.notice = if panel == Panel::Html || height > 700. {
                    String::new()
                } else {
                    "A longer status message that wraps onto the next line. ".repeat(3)
                };
            });
            rt.frame(0.);
            let rect = |k: &str| {
                rt.presented(k)
                    .unwrap_or_else(|| panic!("Missing {k} at {width}x{height}"))
                    .0
            };
            let toolbar = rect("toolbar");
            let status = rect("status");
            let card = rect(if panel == Panel::Html {
                "html-view"
            } else {
                "dialog"
            });
            let control = rect(action);
            let name = format!("{action} at {width}x{height}: {card:?}");
            assert!(
                card[1] >= toolbar[1] + toolbar[3] + 16.,
                "Header overlap, {name}"
            );
            assert!(
                card[1] + card[3] <= status[1] - 16.,
                "Footer overlap, {name}"
            );
            assert!(
                card[0] >= 16. && card[0] + card[2] <= width - 16.,
                "Width, {name}"
            );
            assert!(
                control[0] >= card[0]
                    && control[0] + control[2] <= card[0] + card[2]
                    && control[1] >= card[1]
                    && control[1] + control[3] <= card[1] + card[3],
                "Clipped control {control:?}, {name}"
            );
            if !rt.state.notice.is_empty() {
                let note = rect("dialog-notice");
                assert!(
                    note[1] >= control[1] + control[3] && note[1] + note[3] <= card[1] + card[3],
                    "Clipped notice {note:?}, {name}"
                );
            }
            if panel == Panel::Detail {
                let source = rect("source-sample-0");
                assert!(
                    source[3] >= 88. && source[1] + source[3] < control[1],
                    "Source pane {source:?}, {name}"
                );
            }
            if panel == Panel::Review {
                assert!(rect("review")[3] >= 100., "Missing review, {name}");
            }
        }
    }
}

#[test]
#[ignore = "uses Ethereum mainnet and the public index"]
fn example_metadata_account() {
    let dir = tempfile::tempdir().unwrap();
    let mut c = Chain::new(Settings::default().rpc, String::new());
    c.archive = Some(dir.path().into());
    c.mainnet().unwrap();
    assert_eq!(
        c.resolve("vitalik.eth").unwrap(),
        "0xd8da6bf26964af9d7eed9e03e53415d37aa96045"
    );
    let (tokens, notes) = c
        .discover(
            "0x000000000000000000000000000000000000000a",
            true,
            false,
            |s| eprintln!("{s}"),
        )
        .unwrap();
    assert!(!tokens.is_empty());
    let names = c.collection_names(&tokens).unwrap();
    eprintln!("{} tokens, {} names, {notes}", tokens.len(), names.len());
}

#[test]
fn contracts_group_independently_and_collection_choices_persist() {
    let home = tempfile::tempdir().unwrap();
    let db = Store::open(&home.path().join("library.sqlite")).unwrap();
    let mut lib = db.load().unwrap();
    let owner = Source {
        address: "alice".into(),
        account: true,
        title: "Alice".into(),
        multi: false,
    };
    let works: Vec<_> = [("aaa", "1"), ("aaa", "2"), ("bbb", "1"), ("ccc", "3")]
        .into_iter()
        .map(|(contract, id)| Work {
            collection: "Same name".into(),
            title: format!("Piece {id}"),
            fingerprint: id.into(),
            image: "https://example.com/image.jpg".into(),
            token: Some(TokenId {
                contract: contract.into(),
                id: id.into(),
                multi: false,
            }),
            ..Default::default()
        })
        .collect();
    lib.add(
        works.clone(),
        Some(owner),
        works[..3].iter().map(Work::key).collect(),
    );
    lib.active_account = "alice".into();
    let mut rt = library_ui(db, lib);
    rt.set_system_reduced_motion(true);
    rt.frame(0.);
    assert_eq!(rt.state.collections().len(), 2);
    assert_eq!(rt.state.collections()[0].count, 2);
    rt.click("cover-aaa");
    assert_eq!(rt.state.gallery().len(), 2);
    rt.click("art-1");
    assert_eq!(rt.state.view_idx, Some(1));
    rt.click("next-art");
    assert_eq!(rt.state.view_idx, Some(0));
    rt.click("back");
    rt.click("to-collections");
    rt.click("more-aaa");
    rt.click("hide-collection");
    assert_eq!(rt.state.collections().len(), 1);
    assert_eq!(rt.state.lib.items.len(), 4);
    rt.state.db.save(&rt.state.lib).unwrap();
    let saved = rt.state.db.load().unwrap();
    assert!(saved.hidden.contains_key("aaa"));
    rt.click("filter");
    rt.click("restore-aaa");
    rt.click("close");
    rt.click("more-aaa");
    rt.click("remove-collection");
    rt.click("confirm");
    assert_eq!(rt.state.lib.items.len(), 2);
    rt.update(|s, _| s.lib.add(works.clone(), None, Default::default()));
    assert_eq!(
        rt.state.lib.items.len(),
        2,
        "removed collections must stay excluded"
    );
    rt.click("filter");
    rt.click("restore-aaa");
    rt.click("close");
    rt.update(|s, _| s.lib.add(works, None, Default::default()));
    assert_eq!(rt.state.collections().len(), 2);
    rt.click("sources");
    rt.click("all-accounts");
    assert_eq!(rt.state.collections().len(), 3);
}

#[test]
fn discovery_cards_fill_in_place_without_claiming_unpinned_art_is_pinned() {
    let mut lib = Library::default();
    let t = TokenId {
        contract: "abc".into(),
        id: "1".into(),
        multi: false,
    };
    let pending = Work::pending(&t, "Collection");
    let complete = Work {
        fingerprint: "first".into(),
        image: "data:image/svg+xml,%3Csvg/%3E".into(),
        ..pending.clone()
    };
    let mut snap = Snapshot::default();
    snap.pins.push(Default::default());
    for w in [
        pending.clone(),
        complete.clone(),
        pending.clone(),
        complete.clone(),
    ] {
        lib.add(vec![w], None, Default::default());
    }
    assert_eq!(lib.items.len(), 1);
    assert_eq!(lib.items[0].work.fingerprint, "first");
    assert_eq!(snap.status(&lib.items[0]), "Onchain");
    assert!(!snap.ready(&complete));
    let second = Work {
        fingerprint: "second".into(),
        ..complete
    };
    lib.add(vec![pending, second], None, Default::default());
    assert_eq!(lib.items.len(), 2);
}

#[test]
#[ignore = "uses Ethereum mainnet, EVM.NOW and a temporary Kubo"]
fn example_metadata_browse_from_start_screen() {
    let dir = tempfile::tempdir().unwrap();
    let daemon = Daemon::start(&dir.path().join("kubo"), false).unwrap();
    let db = Store::open(&dir.path().join("library.sqlite")).unwrap();
    let lib = db.load().unwrap();
    let mut rt = library_ui(db, lib);
    let account = "0x000000000000000000000000000000000000000a";
    rt.update(|s, _| {
        s.root = dir.path().to_owned();
        s.node = Some(daemon.node.clone());
        s.input = rune::TextEdit::new(account);
        s.key_value.clear();
    });
    rt.frame(0.);
    rt.click("browse");
    assert!(rt.state.importing);
    assert!(rt.state.initial_sync_visible());
    let scan = rt.state.scan.clone().unwrap();
    rt.click("skip-sync");
    assert!(!rt.state.initial_sync_visible());
    assert!(
        rt.state
            .scan
            .as_ref()
            .is_some_and(|active| Arc::ptr_eq(&scan, active))
    );
    let start = std::time::Instant::now();
    while rt.state.importing && start.elapsed().as_secs() < 90 {
        std::thread::sleep(std::time::Duration::from_millis(50));
        rt.frame(0.);
    }
    assert!(!rt.state.importing, "{}", rt.state.progress);
    assert!(rt.state.initial_sync.is_none());
    assert_eq!(rt.state.lib.active_account, account, "{}", rt.state.notice);
    let groups = rt.state.collections();
    assert!(!groups.is_empty());
    assert_eq!(
        groups.iter().map(|g| g.count).sum::<usize>(),
        rt.state.lib.accounts[account].len()
    );
    assert!(
        rt.state
            .lib
            .items
            .iter()
            .all(|e| !e.work.fingerprint.is_empty() || !e.work.issue.is_empty())
    );
    let first = groups[0].contract.to_owned();
    eprintln!(
        "{} collections · {} tokens · {}",
        groups.len(),
        rt.state.gallery().len(),
        rt.state.notice
    );
    rt.click(&format!("cover-{first}"));
    assert_eq!(rt.state.filter, first);
    assert!(rt.presented("gallery-grid").is_some());
}

#[test]
fn failed_ipfs_retry_survives_reload_and_allows_later_recovery() -> anyhow::Result<()> {
    use crate::app::Stat;
    let db = Store::open(std::path::Path::new(":memory:"))?;
    let mut lib = db.load()?;
    let mut waiting = Work::pending(
        &TokenId {
            contract: "art".into(),
            id: "1".into(),
            multi: false,
        },
        "Art",
    );
    waiting.paths.push("metadata".into());
    waiting.issue = Work::WAITING_IPFS.into();
    lib.add(vec![waiting.clone()], None, Default::default());
    db.save(&lib)?;
    let mut lib = db.load_existing()?;
    let mut snap = Snapshot::default();
    snap.errors.insert("metadata".into(), "timeout".into());
    assert!(!snap.mark_failed_metadata(&mut lib));
    snap.targets.push(Some(Node::local(String::new())));
    snap.pins.push(Default::default());
    lib.items[0].paused = true;
    assert!(!snap.mark_failed_metadata(&mut lib));
    lib.items[0].paused = false;
    // A remote replication failure must not mask a successful local pin.
    snap.files.insert(
        "metadata".into(),
        File {
            cid: "local".into(),
            name: "metadata".into(),
            size: 12,
            dir: false,
            mime: None,
        },
    );
    snap.pins[0].insert("local".into(), lib.tag.clone());
    assert!(!snap.mark_failed_metadata(&mut lib));
    snap.pins[0].clear();
    assert!(Stat::classify(&lib.items[0].work) == Stat::Pending);
    assert!(snap.mark_failed_metadata(&mut lib));
    assert!(!snap.mark_failed_metadata(&mut lib));
    db.save(&lib)?;
    let mut lib = db.load_existing()?;
    assert!(Stat::classify(&lib.items[0].work) == Stat::Broken);
    lib.add(vec![waiting.clone()], None, Default::default());
    assert_eq!(lib.items[0].work.issue, Work::UNAVAILABLE_IPFS);
    waiting.paths[0] = "new".into();
    lib.add(vec![waiting.clone()], None, Default::default());
    assert!(!snap.mark_failed_metadata(&mut lib));
    assert!(Stat::classify(&lib.items[0].work) == Stat::Pending);
    lib.add(vec![waiting.clone()], None, Default::default());
    assert!(Stat::classify(&lib.items[0].work) == Stat::Broken);
    waiting.issue.clear();
    waiting.image = "https://example.org/art.png".into();
    waiting.fingerprint = "loaded".into();
    lib.add(vec![waiting], None, Default::default());
    assert_eq!(lib.items.len(), 1);
    assert!(Stat::classify(&lib.items[0].work) == Stat::Web);
    Ok(())
}
