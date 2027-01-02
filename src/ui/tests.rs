use super::*;
use crate::app::files::LocalPin;
use crate::library::{Library, Source, Store};
use rune::rune_json::Value;

mod initial_sync;
mod nodes;
mod rpc_settings;
mod updates;

fn app() -> Runtime<State> {
    let db = Store::open(std::path::Path::new(":memory:")).unwrap();
    let spec = AppSpec {
        on_key: Some(crate::key),
        ..AppSpec::new("Archivist", (1120., 820.), || unreachable!(), view)
    };
    let app = App::new(spec);
    let handle = app.handle();
    let mut rt = app
        .init(move || State::new(db, Library::default(), Default::default(), handle, true))
        .headless_runtime((1120., 820.), Env::default());
    rt.update(|s, _| s.sample());
    rt.frame(0.);
    rt
}

fn key(rt: &mut Runtime<State>, key: Key) {
    rt.key(KeyEvent::from(key));
    rt.frame(0.);
}

fn focused(rt: &Runtime<State>) -> Option<String> {
    fn walk(v: &Value) -> Option<String> {
        if v["states"]
            .as_array()
            .is_some_and(|s| s.iter().any(|v| v == "focused"))
        {
            return v["key"].as_str().map(str::to_owned);
        }
        v["children"].as_array()?.iter().find_map(walk)
    }
    walk(&rt.accessibility_json())
}
fn focus(rt: &mut Runtime<State>, target: &'static str) {
    rt.update(move |_, tx| tx.focus_and_reveal(target, true));
    rt.frame(0.);
    assert_eq!(focused(rt).as_deref(), Some(target));
}
fn find<'a>(tree: &'a Value, id: &str) -> Option<&'a Value> {
    if tree["key"] == id {
        return Some(tree);
    }
    tree["children"]
        .as_array()?
        .iter()
        .find_map(|e| find(e, id))
}

#[test]
fn theme_meets_contrast_and_scale_requirements() {
    let theme = theme();
    for dark in [false, true] {
        for strong in [false, true] {
            let k = theme.kit(
                &KitEnv::new(dark)
                    .increased_contrast(strong)
                    .text_scale(1.5)
                    .touch_controls(true),
            );
            let c = &k.c;
            assert!(
                k.text_short_of_floor().is_empty(),
                "{:?}",
                k.text_short_of_floor()
            );
            assert!(k.touch_controls());
            assert_eq!(k.is_increased_contrast(), strong);
            assert_eq!(k.text_size(14.), 21.);
            let floor = if strong { 7. } else { 4.5 };
            for neutral in [
                c.page,
                c.layer_01,
                c.layer_02,
                c.layer_03,
                c.layer_04,
                c.bg_button_neutral,
                c.text_base,
                c.text_muted,
                c.border_base,
                c.border_strong,
            ] {
                let [r, g, b, _] = neutral.premul_srgb(1.);
                assert!(
                    (r - g).abs() < 0.0001 && (g - b).abs() < 0.0001,
                    "Tinted neutral {}",
                    neutral.hex()
                );
            }
            assert!(c.submit_fg.contrast(c.bg_icon_button_contrast) >= floor);
            for fill in [c.page, c.layer_01, c.bg_button_neutral] {
                for ink in [
                    c.text_base,
                    c.text_muted,
                    c.text_accent,
                    c.success.fg,
                    c.warning.fg,
                    c.danger.fg,
                ] {
                    assert!(
                        ink.contrast(fill) >= floor,
                        "{} / {} = {}",
                        ink.hex(),
                        fill.hex(),
                        ink.contrast(fill)
                    );
                }
                assert!(
                    c.border_focus.contrast(fill) >= 3.,
                    "focus {:?} / {fill:?}",
                    c.border_focus
                );
            }
        }
    }
}

#[test]
fn tabs_search_and_settings_use_the_keyboard() {
    let mut rt = app();
    focus(&mut rt, "Gallery");
    key(&mut rt, Key::Right);
    assert!(rt.state.tab == Tab::Files);
    key(&mut rt, Key::Command('f'));
    assert_eq!(rt.state.panel, Panel::Search);
    assert_eq!(focused(&rt).as_deref(), Some("input"));
    key(&mut rt, Key::Text("orbit".into()));
    key(&mut rt, Key::Enter);
    assert_eq!(rt.state.panel, Panel::None);
    assert_eq!(rt.state.page_files().len(), 1);
    rt.click("clear-filter");
    assert_eq!(rt.state.page_files().len(), 6);
    focus(&mut rt, "settings");
    key(&mut rt, Key::Enter);
    assert_eq!(rt.state.panel, Panel::Settings);
    let tree = rt.accessibility_json();
    assert_eq!(find(&tree, "login").unwrap()["role"], "switch");
    focus(&mut rt, "segment0");
    key(&mut rt, Key::Right);
    assert_eq!(rt.state.lib.settings.theme, 1);
    key(&mut rt, Key::Right);
    assert_eq!(rt.state.lib.settings.theme, 2);
    key(&mut rt, Key::Escape);
    assert_eq!(rt.state.panel, Panel::None);
    assert_eq!(focused(&rt).as_deref(), Some("settings"));
}

#[test]
fn file_sort_cursor_and_activation_are_independent_of_gallery() {
    let mut rt = app();
    rt.click("Files");
    let atlas = rt.state.page_files()[0].id.clone();
    assert!(rt.state.page_files()[0].file.name.starts_with("Atlas"));
    rt.click("file-0");
    assert_eq!(rt.state.panel, Panel::Detail);
    assert_eq!(rt.state.file_table.cursor(), Some(atlas.as_str()));
    key(&mut rt, Key::Escape);
    assert_eq!(focused(&rt).as_deref(), Some("files-list"));
    key(&mut rt, Key::Down);
    assert_eq!(rt.state.panel, Panel::None);
    assert_eq!(
        rt.state.file_table.cursor(),
        Some(rt.state.page_files()[1].id.as_str())
    );
    key(&mut rt, Key::Enter);
    assert_eq!(rt.state.panel, Panel::Detail);
    assert!(rt.state.file.as_ref().unwrap().name.starts_with("Drift"));
    key(&mut rt, Key::Escape);
    rt.click("name");
    assert!(rt.state.page_files()[0].file.name.starts_with("Signal"));
    assert!(!rt.state.reverse);
    rt.click("Gallery");
    rt.click("gallery-sort-trigger");
    assert!(rt.state.sort_menu.is_open());
    key(&mut rt, Key::Down);
    key(&mut rt, Key::Enter);
    assert!(rt.state.reverse);
    assert!(!rt.state.sort_menu.is_open());
    rt.click("Files");
    assert_eq!(rt.state.page_files()[5].id, atlas);
}

#[test]
fn manage_fits_empty_content_and_only_offers_to_clear_an_active_account() {
    let mut rt = app();
    rt.update(|s, _| s.goto(Tab::Collections));
    rt.frame(0.);
    focus(&mut rt, "filter");
    key(&mut rt, Key::Enter);
    assert_eq!(rt.state.panel, Panel::Filter);
    assert!(rt.presented("manage-help").is_some());
    assert!(rt.presented("all").is_none());
    let empty_height = rt.presented("dialog").unwrap().0[3];
    assert!(empty_height < 200.);
    rt.update(|s, _| {
        s.lib.sources.push(Source {
            title: "Alice".into(),
            address: "alice".into(),
            account: true,
            multi: false,
        });
        s.lib.active_account = "alice".into();
        s.lib.hidden.insert("first".into(), "First".into());
        s.lib.removed.insert("second".into(), "Second".into());
    });
    rt.frame(0.);
    assert!(rt.presented("manage-help").is_none());
    assert!(rt.presented("dialog").unwrap().0[3] > empty_height);
    assert!(rt.presented("restore-first").is_some());
    assert!(rt.presented("restore-second").is_some());
    focus(&mut rt, "all");
    key(&mut rt, Key::Enter);
    assert!(rt.state.lib.active_account.is_empty());
    assert_eq!(rt.state.panel, Panel::None);
    assert!(rt.state.lib.hidden.contains_key("first"));
    assert!(rt.state.lib.removed.contains_key("second"));
}

fn pick_local(rt: &mut Runtime<State>, paths: Vec<std::path::PathBuf>) {
    use std::time::{Duration, Instant};

    focus(rt, "choose-local");
    key(rt, Key::Enter);
    rt.resolve_file_dialog_files(Some(paths)).unwrap();
    rt.frame(0.);
    let start = Instant::now();
    while rt.state.local_pin.is_none() && rt.state.field_error.is_none() {
        assert!(
            start.elapsed() < Duration::from_secs(3),
            "{}",
            rt.state.notice
        );
        std::thread::sleep(Duration::from_millis(5));
        rt.frame(0.);
    }
    assert!(rt.state.scan.is_none());
    if let Some(pin) = &rt.state.local_pin {
        assert!(!pin.dropped);
        assert_eq!(focused(rt).as_deref(), Some("change-pin"));
    }
}

#[test]
fn local_pin_uses_one_native_picker_and_waits_for_confirmation() {
    let mut rt = app();
    rt.click("Files");
    rt.click("pin");
    let tree = rt.accessibility_json();
    assert_eq!(
        find(&tree, "choose-local").unwrap()["name"],
        "Choose files and folders…"
    );
    assert!(find(&tree, "choose-file").is_none() && find(&tree, "choose-folder").is_none());
    key(&mut rt, Key::Enter);
    assert!(rt.state.field_error.is_some());
    focus(&mut rt, "choose-local");
    key(&mut rt, Key::Enter);
    let (kind, options) = rt.file_dialog().unwrap();
    assert_eq!(kind, FileDialogKind::Open);
    assert!(options.allow_directories);
    assert!(rt.file_dialog_multiple());
    rt.resolve_file_dialog_files(None).unwrap();
    rt.frame(0.);
    assert!(rt.state.local_pin.is_none());
    assert!(rt.state.field_error.is_some());

    let cid = "QmUNLLsPACCz1vLxQVkXqqLX5R1X345qqfHbsf67hvA3Nn";
    rt.update(|s, _| s.input = TextEdit::new(cid));
    rt.click("choose-local");
    rt.refuse_file_dialog("No picker available");
    rt.frame(0.);
    assert!(
        rt.state
            .field_error
            .as_ref()
            .unwrap()
            .1
            .contains("No picker available")
    );
    assert!(rt.presented("queue-file").is_none());
    let file = tempfile::NamedTempFile::new().unwrap();
    pick_local(&mut rt, vec![file.path().to_owned()]);
    assert_eq!(
        rt.state.local_pin.as_ref().unwrap().items,
        [(file.path().to_owned(), false)]
    );
    assert!(rt.state.field_error.is_none() && rt.state.notice.is_empty());
    assert!(rt.presented("address").is_none());
    assert_eq!(
        find(&rt.accessibility_json(), "pin-local").unwrap()["name"],
        "Pin file"
    );
    key(&mut rt, Key::Enter);
    assert!(rt.state.local_pin.is_none());
    assert_eq!(rt.state.input.text, cid);
    assert_eq!(focused(&rt).as_deref(), Some("choose-local"));
    let folder = tempfile::tempdir().unwrap();
    pick_local(&mut rt, vec![folder.path().to_owned()]);
    assert_eq!(
        rt.state.local_pin.as_ref().unwrap().items,
        [(folder.path().to_owned(), true)]
    );
    assert_eq!(
        find(&rt.accessibility_json(), "pin-local").unwrap()["name"],
        "Pin folder"
    );
    key(&mut rt, Key::Escape);
    assert_eq!(rt.state.panel, Panel::None);
    assert!(rt.state.local_pin.is_none());
}

#[test]
fn local_pin_reviews_files_and_folders_together_in_selection_order() {
    let mut rt = app();
    rt.click("Files");
    rt.click("pin");
    let root = tempfile::tempdir().unwrap();
    for file in ["Print.jpg", "Artwork.png"] {
        std::fs::write(root.path().join(file), b"art").unwrap();
    }
    for folder in ["Studio archive", "Editions"] {
        std::fs::create_dir(root.path().join(folder)).unwrap();
    }
    for names in [
        &["Print.jpg", "Artwork.png"][..],
        &["Studio archive", "Editions"],
        &["Print.jpg", "Studio archive", "Artwork.png", "Editions"],
    ] {
        let mut paths: Vec<_> = names.iter().map(|name| root.path().join(name)).collect();
        let expected: Vec<_> = paths.iter().map(|p| (p.clone(), p.is_dir())).collect();
        paths.push(paths[0].clone());
        pick_local(&mut rt, paths);
        assert_eq!(rt.state.local_pin.as_ref().unwrap().items, expected);
        let tree = rt.accessibility_json();
        let name = |id: &str| find(&tree, id).unwrap()["name"].as_str().unwrap();
        for (i, &item) in names.iter().enumerate() {
            assert_eq!(name(&format!("pin-name-{i}")), item);
        }
        assert!(name("pin-disclosure").contains("IPFS is public"));
        assert_eq!(
            name("pin-disclosure").contains("nested files"),
            expected.iter().any(|(_, dir)| *dir)
        );
        assert_eq!(name("pin-local"), format!("Pin {} items", names.len()));
        assert_eq!(name("change-pin"), "Back");
        key(&mut rt, Key::Tab);
        assert_eq!(focused(&rt).as_deref(), Some("pin-local"));
        focus(&mut rt, "change-pin");
        key(&mut rt, Key::Enter);
        assert!(rt.state.local_pin.is_none() && rt.state.scan.is_none());
        assert_eq!(focused(&rt).as_deref(), Some("choose-local"));
    }
}

#[test]
fn local_pin_reports_missing_paths_without_reviewing_a_partial_selection() {
    let mut rt = app();
    rt.click("Files");
    rt.click("pin");
    let root = tempfile::tempdir().unwrap();
    pick_local(
        &mut rt,
        vec![root.path().to_owned(), root.path().join("missing.jpg")],
    );
    let (field, message) = rt.state.field_error.as_ref().unwrap();
    assert_eq!(*field, "pin-picker");
    assert!(message.contains("missing.jpg"));
    assert!(rt.state.local_pin.is_none());
    assert!(rt.presented("choose-local").is_some());
}

#[test]
fn local_pin_ignores_stale_picker_answers_and_can_stop_an_import() {
    let mut rt = app();
    rt.click("Files");
    rt.click("pin");
    rt.click("choose-local");
    rt.update(|s, tx| {
        s.back();
        s.show(Panel::Pin, tx);
    });
    let folder = tempfile::tempdir().unwrap();
    let request = rt.state.pin_request;
    rt.resolve_file_dialog_files(Some(vec![folder.path().to_owned()]))
        .unwrap();
    rt.frame(0.);
    assert_eq!(rt.state.pin_request, request);
    assert!(rt.state.local_pin.is_none());
    assert!(rt.state.notice.is_empty() && rt.state.field_error.is_none());
    let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    rt.update(|s, _| {
        s.local_pin = Some(LocalPin {
            items: vec![("a".repeat(240).into(), true)],
            dropped: false,
        });
        s.scan = Some(stop.clone());
        s.progress = "Adding folder to IPFS…".into();
    });
    rt.set_viewport((720., 580.), 2.);
    rt.set_system_text_scale(2.);
    rt.frame(0.);
    let [_, y, _, h] = rt.presented("pin-disclosure").unwrap().0;
    let [_, top, _, height] = rt.presented("dialog-scroll").unwrap().0;
    assert!(y + h <= top && height > 0.);
    assert!(rt.presented("pin-local").is_none());
    assert!(rt.presented("choose-local").is_none());
    assert!(rt.presented("change-pin").is_none());
    assert!(
        rt.overflow_warnings().is_empty(),
        "{:?}",
        rt.overflow_warnings()
    );
    focus(&mut rt, "stop-pin");
    key(&mut rt, Key::Enter);
    assert!(stop.load(std::sync::atomic::Ordering::Acquire));
    assert!(rt.state.scan.is_none());
    assert_eq!(focused(&rt).as_deref(), Some("change-pin"));
    assert!(rt.presented("pin-local").is_some());
    assert!(
        rt.overflow_warnings().is_empty(),
        "{:?}",
        rt.overflow_warnings()
    );
}

#[test]
fn local_pin_drop_lists_all_items_and_defaults_to_cancel() {
    let mut rt = app();
    rt.click("Files");
    rt.set_viewport((720., 580.), 2.);
    rt.set_chrome_insets(rune::ChromeInsets::new(84., 0., 56.));
    rt.set_touch_controls(true);
    rt.set_system_text_scale(2.);
    rt.update(|s, _| {
        s.panel = Panel::Pin;
        s.local_pin = Some(LocalPin {
            items: (0..20)
                .map(|i| (format!("/tmp/Selection {i}").into(), i == 0))
                .collect(),
            dropped: true,
        });
    });
    rt.frame(0.);
    assert_eq!(focused(&rt).as_deref(), Some("change-pin"));
    let tree = rt.accessibility_json();
    assert_eq!(find(&tree, "change-pin").unwrap()["name"], "Cancel");
    assert_eq!(find(&tree, "pin-local").unwrap()["name"], "Pin 20 items");
    let disclosure = find(&tree, "pin-disclosure").unwrap()["name"]
        .as_str()
        .unwrap();
    assert!(disclosure.contains("IPFS is public"));
    assert!(disclosure.contains("after you unpin"));
    assert!(disclosure.contains("nested files"));
    assert!(rt.state.scan.is_none());
    assert!(
        rt.overflow_warnings().is_empty(),
        "{:?}",
        rt.overflow_warnings()
    );
    let warning = rt.presented("pin-disclosure").unwrap().0;
    let [_, top, _, height] = rt.presented("dialog-scroll").unwrap().0;
    assert!(warning[1] + warning[3] <= top && height > 0.);
    assert!(top + height <= rt.presented("local-pin-actions").unwrap().0[1]);
    assert_eq!(find(&tree, "pin-name-0").unwrap()["name"], "Selection 0");
    key(&mut rt, Key::Tab);
    assert_eq!(focused(&rt).as_deref(), Some("pin-local"));
    focus(&mut rt, "dialog-scroll");
    key(&mut rt, Key::End);
    assert!(rt.scroll_offset_f64("dialog-scroll").unwrap().1 > 0.);
    assert_eq!(rt.presented("pin-disclosure").unwrap().0, warning);
    let tree = rt.accessibility_json();
    assert_eq!(find(&tree, "pin-name-19").unwrap()["name"], "Selection 19");
    key(&mut rt, Key::Tab);
    assert_eq!(focused(&rt).as_deref(), Some("change-pin"));
    rt.update(|s, _| s.notice = "Could not add these files. ".repeat(6));
    rt.frame(0.);
    let height = rt.presented("dialog-scroll").unwrap().0[3];
    assert!(height >= rt.presented("pin-name-19").unwrap().0[3]);
    assert!(
        rt.overflow_warnings().is_empty(),
        "{:?}",
        rt.overflow_warnings()
    );
    key(&mut rt, Key::Enter);
    assert_eq!(rt.state.panel, Panel::None);
    assert!(rt.state.local_pin.is_none());
    assert!(rt.state.tab == Tab::Files);
}

#[test]
fn changing_import_mode_preserves_ids_and_clears_their_validation_error() {
    let mut rt = app();
    rt.update(|s, _| {
        s.scope = Some(Source {
            title: "Orbit".into(),
            address: "orbit".into(),
            account: false,
            multi: true,
        });
        s.ids = TextEdit::new("42, 43");
        s.field_error = Some(("token-ids", "Try again".into()));
        s.panel = Panel::Scope;
    });
    rt.frame(0.);
    assert!(rt.presented("token-ids").is_some());
    rt.click("scope-account");
    assert!(rt.state.scope.as_ref().unwrap().account);
    assert!(rt.state.field_error.is_none());
    assert!(rt.presented("token-ids").is_none());
    focus(&mut rt, "scope-account");
    key(&mut rt, Key::Right);
    assert!(!rt.state.scope.as_ref().unwrap().account);
    assert!(rt.presented("token-ids").is_some());
    assert_eq!(rt.state.ids.text, "42, 43");
    assert!(rt.state.scan.is_none());
}

#[test]
fn review_exposes_mixed_selection_and_toggles_across_pages() {
    let mut rt = app();
    rt.update(|s, _| {
        s.review.source = Some(Source {
            title: "Test".into(),
            address: "Test".into(),
            account: true,
            multi: false,
        });
        s.review.rows = vec![s.lib.items[0].work.clone(); 52];
        s.review.rows[51].spam = "Promotion".into();
        s.review.selected.insert(1);
        s.panel = Panel::Review;
    });
    rt.frame(0.);
    let tree = rt.accessibility_json();
    assert_eq!(find(&tree, "spam").unwrap()["role"], "switch");
    for key in ["all", "collection-0"] {
        let group = find(&tree, key).unwrap();
        assert_eq!(group["role"], "check-box");
        assert!(
            group["states"]
                .as_array()
                .unwrap()
                .iter()
                .any(|v| v == "mixed"),
            "{key} {:?}",
            group["states"]
        );
    }
    focus(&mut rt, "collection-0");
    key(&mut rt, Key::Text(" ".into()));
    assert_eq!(rt.state.review.selected.len(), 51);
    assert!(!rt.state.review.selected.contains(&51));
    rt.click("select-1");
    assert_eq!(rt.state.review.selected.len(), 50);
    rt.click("clear");
    assert!(rt.state.review.selected.is_empty());
    rt.click("spam");
    rt.click("all");
    assert_eq!(rt.state.review.selected.len(), 52);
    rt.click("spam");
    rt.click("all");
    assert_eq!(rt.state.review.selected, [51].into());
    rt.click("clear");
    assert!(rt.state.review.selected.is_empty());
}

#[test]
fn stats_arrows_skip_empty_cells_and_open_the_same_work_as_a_click() {
    let mut rt = app();
    rt.update(|s, _| {
        for e in &mut s.lib.items {
            e.work.image = "inline:art".into()
        }
        s.goto(Tab::Stats);
    });
    rt.frame(0.);
    let a = rt.state.lib.items[3].work.contract().to_owned();
    let d = rt.state.lib.items[2].work.contract().to_owned();
    let name = format!("stats-{a}");
    rt.update(move |_, tx| tx.focus(name, true));
    rt.frame(0.);
    key(&mut rt, Key::Right);
    assert_eq!(focused(&rt), Some(format!("stats-{a}-Onchain")));
    key(&mut rt, Key::Down);
    assert_eq!(focused(&rt), Some(format!("stats-{d}-Onchain")));
    key(&mut rt, Key::Enter);
    assert_eq!(rt.state.filter, d);
    assert!(rt.state.stat == Some(Stat::Onchain));
    rt.click("to-stats");
    rt.click(&format!("stats-{d}-Onchain"));
    assert_eq!(rt.state.filter, d);
    assert!(rt.state.stat == Some(Stat::Onchain));
}

#[test]
fn narrow_gallery_keeps_the_category_visible_beside_retry_and_sort() {
    let mut rt = app();
    rt.set_viewport((720., 580.), 1.);
    rt.update(|s, _| {
        s.stat = Some(Stat::Broken);
        let w = &mut s.lib.items[0].work;
        w.image.clear();
        w.issue = "Missing media".into();
    });
    rt.frame(0.);
    let [x, _, width, _] = rt.presented("category-title").unwrap().0;
    assert!(width >= 48.);
    assert!(x + width < rt.presented("clear-stat").unwrap().0[0]);
    rt.click("clear-stat");
    assert!(rt.state.stat.is_none());
    assert!(rt.presented("retry-broken").is_none());
}

#[test]
fn artwork_options_keep_the_copy_target_in_place() {
    let mut rt = app();
    rt.update(|s, _| {
        s.lib.items[0].work.animation = "animation".into();
        s.open_art(0);
    });
    rt.frame(0.);
    rt.click("show-image");
    assert!(rt.state.still);
    focus(&mut rt, "show-image");
    key(&mut rt, Key::Left);
    assert_eq!(rt.state.view_idx, Some(0));
    assert!(!rt.state.still);
    rt.click("art-options");
    let target = rt.presented("copy-contract").unwrap().0;
    rt.click("copy-contract");
    assert!(rt.presented("copied").is_some());
    assert_eq!(rt.presented("copy-contract").unwrap().0, target);
}

#[test]
fn artwork_options_protect_removal_and_version_navigation_wraps() {
    let mut rt = app();
    rt.update(|s, _| {
        let old = s.lib.items[0].clone();
        s.lib.items.push(old);
        s.open_art(0)
    });
    rt.frame(0.);
    rt.click("next-art");
    assert_ne!(rt.state.view_idx, Some(0));
    rt.click("previous-art");
    assert_eq!(rt.state.view_idx, Some(6));
    rt.click("art-options");
    rt.click("remove");
    assert_eq!(focused(&rt).as_deref(), Some("cancel"));
    key(&mut rt, Key::Enter);
    assert_eq!(rt.state.panel, Panel::None);
    assert_eq!(rt.state.lib.items.len(), 7);
    rt.click("access");
    rt.click("confirm");
    assert!(rt.state.player.network);
    rt.click("access");
    rt.click("confirm");
    assert!(!rt.state.player.network);
}

#[test]
fn scaled_controls_fit_small_windows_with_and_without_chrome() {
    use rune::Direction;
    for (rtl, chrome) in [(false, 0.), (false, 84.), (true, 0.), (true, 84.)] {
        let db = Store::open(std::path::Path::new(":memory:")).unwrap();
        let mut rt = if rtl {
            crate::tests::library_view(db, Library::default(), |s, cx| {
                view(s, cx).dir(Direction::Rtl)
            })
        } else {
            crate::tests::library_ui(db, Library::default())
        };
        rt.update(|s, _| {
            s.sample();
            s.lib.items[0].work.title = "Title ".repeat(30);
            s.lib.items[0].work.animation = "other".into();
            s.lib.items[0].work.token.as_mut().unwrap().id = "1234567890".repeat(7);
            s.lib.items[1].work.image.clear();
            s.lib.items[1].work.issue = "Unavailable".into();
        });
        rt.set_viewport((720., 580.), 2.);
        rt.set_chrome_insets(rune::ChromeInsets::new(chrome, 0., 56.));
        rt.set_system_increased_contrast(true);
        rt.set_system_text_scale(2.);
        rt.set_touch_controls(true);
        rt.frame(0.);
        for (tab, keys) in [
            (Tab::Gallery, &["sources", "gallery-sort-trigger"][..]),
            (Tab::Activity, &["retry", "cancel-5"]),
            (Tab::Files, &["pin"]),
            (Tab::Collections, &["filter"]),
            (Tab::Stats, &["retry-broken", "sources"]),
        ] {
            rt.update(move |s, _| s.goto(tab));
            rt.frame(0.);

            for k in [
                "Collections",
                "Gallery",
                "Files",
                "Activity",
                "Stats",
                "settings",
                "node",
            ]
            .iter()
            .chain(keys)
            {
                let [x, y, w, h] = rt.presented(k).unwrap_or_else(|| panic!("missing {k}")).0;
                if x < -1.
                    || x + w > 721.
                    || y < 0.
                    || (y + h > 581. && *k != "retry-broken")
                    || w < 20.
                    || h < 24.
                {
                    panic!("clipped {k} {x} {y} {w} {h}");
                }
            }
            assert!(
                rt.overflow_warnings().is_empty(),
                "{:?}",
                rt.overflow_warnings()
            );
        }
        rt.update(|s, _| {
            s.goto(Tab::Gallery);
            s.open_art(0);
        });
        rt.frame(0.);
        assert!(
            rt.overflow_warnings().is_empty(),
            "{:?}",
            rt.overflow_warnings()
        );
        for p in [
            Panel::Settings,
            Panel::Artwork,
            Panel::Remove,
            Panel::Search,
            Panel::Account,
            Panel::Pin,
        ] {
            rt.update(move |s, tx| s.show(p, tx));
            rt.frame(0.);
            assert!(
                rt.overflow_warnings().is_empty(),
                "{p:?} {:?}",
                rt.overflow_warnings()
            );
        }
    }
}

#[test]
fn folders_and_search_keep_duplicate_filenames_distinct() {
    let mut rt = app();
    rt.click("Files");
    rt.update(|s, tx| {
        let mut a = s.snap.files["Orbit"].clone();
        let mut b = s.snap.files["Drift"].clone();
        a.name = "index.svg".into();
        b.name = a.name.clone();
        let mut folder = a.clone();
        folder.dir = true;
        folder.cid = "parent".into();
        s.enter_folder(folder, vec![a, b], tx);
    });
    rt.frame(0.);
    let ids = rt
        .state
        .page_files()
        .iter()
        .map(|r| r.id.clone())
        .collect::<Vec<_>>();
    assert_eq!(ids.len(), 2);
    assert_ne!(ids[0], ids[1]);
    rt.click("name");
    assert_eq!(rt.state.page_files()[0].id, ids[1]);
    key(&mut rt, Key::Command('k'));
    key(&mut rt, Key::Text("missing".into()));
    key(&mut rt, Key::Escape);
    assert!(rt.state.query.text.is_empty());
    assert_eq!(rt.state.page_files().len(), 2);
    rt.click("file-0");
    assert_eq!(rt.state.file_path, "parent/index.svg");
    key(&mut rt, Key::Escape);
    rt.click("up");
    assert_eq!(rt.state.page_files().len(), 6);
    assert!(rt.state.current_folder().is_none());
}

#[test]
fn settings_and_account_validation_target_the_editor() {
    let mut rt = app();
    key(&mut rt, Key::Command('n'));
    assert_eq!(focused(&rt).as_deref(), Some("input"));
    key(&mut rt, Key::Text("bad".into()));
    key(&mut rt, Key::Enter);
    assert_eq!(rt.state.field_error.as_ref().unwrap().0, "address");
    key(&mut rt, Key::Escape);
    rt.update(|s, _| s.key_value = "session-value".into());
    key(&mut rt, Key::Command(','));
    assert!(rt.state.rpc.is_secure() && rt.state.api.is_secure());
    let tree = rune::rune_json::to_string(&rt.accessibility_json()).unwrap();
    assert!(!tree.contains("session-value"));
    rt.update(|s, _| {
        s.rpc = TextEdit::new("not a URL").secure();
        s.api = TextEdit::new("unsaved").secure();
    });
    rt.frame(0.);
    rt.click("confirm");
    assert_eq!(rt.state.field_error.as_ref().unwrap().0, "rpc");
    assert_eq!(focused(&rt).as_deref(), Some("input"));
    rt.click("cancel");
    rt.click("settings");
    assert_eq!(rt.state.api.text, "session-value");
    for bad in [
        "http://rpc.example.org",
        "evmnow_short",
        "evmnow_0123456789abcdef0123456789abcde!",
    ] {
        rt.update(move |s, _| s.rpc = TextEdit::new(bad).secure());
        rt.click("confirm");
        assert_eq!(rt.state.field_error.as_ref().unwrap().0, "rpc");
        assert_eq!(focused(&rt).as_deref(), Some("input"));
    }
}

#[test]
fn rpc_is_saved_locally_and_discovery_is_session_only() {
    const KEY: &str = concat!("evmnow_", "0123456789abcdef0123456789abcd-_");
    let mut rt = app();
    assert!(rt.state.key_value == std::env::var("EVMNOW_API_KEY").unwrap_or_default());
    rt.update(|s, _| {
        s.lib = s.db.load().unwrap();
        s.headless = false;
        s.key_value = "prior-session".into();
    });
    rt.click("settings");
    rt.update(|s, _| {
        s.rpc = TextEdit::new(format!(" {KEY} ")).secure();
        s.api = TextEdit::new(" new-session ").secure();
    });
    rt.click("confirm");
    assert_eq!(rt.state.panel, Panel::None);
    let saved = rt.state.db.load().unwrap();
    assert_eq!(saved.settings.rpc, format!("https://rpc.evm.now/k/{KEY}"));
    let raw: String = rt
        .state
        .db
        .0
        .query_row("SELECT body FROM catalog", [], |row| row.get(0))
        .unwrap();
    assert!(!raw.contains("new-session"));
    rt.click("settings");
    assert_eq!(rt.state.api.text, "new-session");
    assert_eq!(rt.state.rpc.text, saved.settings.rpc);
    let tree = rune::rune_json::to_string(&rt.accessibility_json()).unwrap();
    assert!(!tree.contains(KEY) && !tree.contains("new-session"));

    rt.update(|s, _| s.rpc.clear());
    rt.click("confirm");
    assert!(rt.state.db.load().unwrap().settings.rpc.is_empty());
    assert_eq!(rt.state.key_value, "new-session");
    rt.click("settings");
    rt.update(|s, _| {
        s.rpc = TextEdit::new("http://localhost:8545").secure();
        s.api.clear();
        s.db.0.execute_batch("PRAGMA query_only=ON").unwrap();
    });
    rt.click("confirm");
    assert_eq!(rt.state.panel, Panel::Settings);
    assert!(!rt.state.notice.is_empty());
    assert!(rt.state.lib.settings.rpc.is_empty() && rt.state.api.text.is_empty());
    assert_eq!(rt.state.key_value, "new-session");
    rt.update(|s, _| s.db.0.execute_batch("PRAGMA query_only=OFF").unwrap());
    rt.click("confirm");
    assert_eq!(rt.state.panel, Panel::None);
    assert!(rt.state.key_value.is_empty() && rt.state.notice.is_empty());
    assert_eq!(
        rt.state.db.load().unwrap().settings.rpc,
        "http://localhost:8545"
    );
}

#[test]
fn animation_access_defaults_and_overrides_follow_the_selected_media() {
    let mut rt = app();
    rt.update(|s, _| {
        s.lib.items[0].work.animation = "interactive".into();
        s.open_art(0);
    });
    rt.frame(0.);
    assert!(rt.state.player.network);
    let [x, y, _, h] = rt.presented("access").unwrap().0;
    let [left, top, _, height] = rt.presented("network-hint").unwrap().0;
    assert_eq!((left, top), (x, y + h));
    assert!(top + height <= 820. - STATUS_HEIGHT);
    let label = |rt: &Runtime<State>| {
        find(&rt.accessibility_json(), "network-hint").unwrap()["name"]
            .as_str()
            .unwrap()
            .to_owned()
    };
    assert_eq!(label(&rt), "Isolated · No outside requests yet");
    let request = rt.state.player.request.clone();
    rt.update(|s, _| s.player.requested_https = true);
    rt.frame(0.);
    assert_eq!(label(&rt), "Not isolated · Outside request detected");
    assert!(std::sync::Arc::ptr_eq(&request, &rt.state.player.request));
    rt.click("show-image");
    assert!(!rt.state.player.network && rt.presented("network-hint").is_none());
    rt.click("show-animation");
    assert!(rt.state.player.network);
    rt.click("access");
    rt.click("confirm");
    assert!(!rt.state.player.network);
    assert_eq!(label(&rt), "Isolated");
    rt.click("show-image");
    rt.click("show-animation");
    assert!(!rt.state.player.network);
    rt.update(|s, _| {
        s.open_art(1);
        assert!(!s.player.network);
        s.open_art(0);
    });
    rt.frame(0.);
    assert!(rt.state.player.network);
    assert_eq!(label(&rt), "Isolated · No outside requests yet");
}

#[test]
fn expand_and_restore_preserve_artwork_and_keyboard_navigation() {
    let mut rt = app();
    rt.update(|s, _| {
        s.open_art(0);
        s.player.network = true;
        s.still = true;
    });
    rt.frame(0.);
    let original = rt.presented("artwork-media").unwrap().0;
    rt.click("fullscreen");
    assert_eq!(rt.state.panel, Panel::ExpandedArtwork);
    assert!(rt.take_full_screen_request().is_none());
    assert_eq!(
        rt.presented("expanded-media").unwrap().0,
        [0., 56., 1120., 764.]
    );
    assert_eq!(focused(&rt).as_deref(), Some("restore-viewer"));
    assert!(find(&rt.accessibility_json(), "settings").is_none());
    rt.click("restore-viewer");
    assert_eq!(rt.state.panel, Panel::None);
    assert_eq!(rt.state.view_idx, Some(0));
    assert!(rt.state.player.network && rt.state.still);
    assert_eq!(rt.presented("artwork-media").unwrap().0, original);
    assert_eq!(focused(&rt).as_deref(), Some("fullscreen"));
    key(&mut rt, Key::Enter);
    key(&mut rt, Key::Right);
    assert_ne!(rt.state.view_idx, Some(0));
    assert_eq!(rt.state.panel, Panel::ExpandedArtwork);
    rt.click("expanded-previous-art");
    assert_eq!(rt.state.view_idx, Some(0));
    rt.set_viewport((720., 580.), 2.);
    rt.set_chrome_insets(ChromeInsets::new(88., 0., 56.).with_top(25.));
    rt.frame(0.);
    assert_eq!(
        rt.presented("expanded-media").unwrap().0,
        [0., 81., 720., 499.]
    );
    key(&mut rt, Key::Escape);
    assert_eq!(rt.state.panel, Panel::None);
    assert_eq!(rt.state.view_idx, Some(0));
    assert_eq!(focused(&rt).as_deref(), Some("fullscreen"));
    key(&mut rt, Key::Escape);
    assert!(rt.state.view_idx.is_none());
}

#[test]
fn expanded_html_returns_to_the_running_preview_before_file_details() {
    let mut rt = app();
    rt.update(|s, _| {
        s.goto(Tab::Files);
        let mut f = s.snap.files["Orbit"].clone();
        f.name = "index.html".into();
        f.mime = Some("text/html".into());
        s.open_file(f);
        s.play_html(true);
    });
    rt.frame(0.);
    let request = rt.state.file_player.as_ref().unwrap().request.clone();
    for escape in [true, false] {
        rt.click("fullscreen-html");
        assert_eq!(rt.state.panel, Panel::ExpandedHtml);
        assert!(rt.take_full_screen_request().is_none());
        assert!(rt.presented("expanded-media").is_some());
        if escape {
            key(&mut rt, Key::Escape)
        } else {
            rt.click("restore-viewer")
        }
        assert_eq!(rt.state.panel, Panel::Html);
        assert_eq!(focused(&rt).as_deref(), Some("fullscreen-html"));
        let player = rt.state.file_player.as_ref().unwrap();
        assert!(player.network && std::sync::Arc::ptr_eq(&request, &player.request));
    }
    key(&mut rt, Key::Escape);
    assert_eq!(rt.state.panel, Panel::Detail);
    assert!(rt.state.file_player.is_none());
}

#[test]
fn detached_viewer_follows_the_selected_work_and_system_fullscreen() {
    let db = Store::open(std::path::Path::new(":memory:")).unwrap();
    let mut rt = crate::tests::library_view(db, Library::default(), detached);
    rt.update(|s, _| {
        s.sample();
        s.lib.items[0].work.animation = "interactive".into();
        s.pop_idx = Some(1);
        s.open_art(0);
    });
    rt.set_viewport((820., 864.), 2.);
    rt.set_chrome_insets(ChromeInsets::new(84., 0., DETACHED_TITLEBAR_HEIGHT));
    rt.frame(0.);
    assert!(rt.state.player.network);
    assert!(rt.presented("reattach").is_none());
    let [x, y, w, h] = rt.presented("detached-title").unwrap().0;
    assert_eq!((x + w / 2., y + h / 2.), (410., 22.));
    let [_, top, _, height] = rt.presented("detached-media").unwrap().0;
    assert_eq!(top, DETACHED_TITLEBAR_HEIGHT);
    assert_eq!(top + height, 864.);
    assert!(rt.presented("network-hint").is_none());
    rt.update(|s, _| s.open_art(1));
    rt.frame(0.);
    assert_eq!(rt.state.pop_idx, Some(1));
    assert!(rt.state.view_idx.is_none() && !rt.state.player.network);
    assert!(rt.presented("network-hint").is_none());
    for full in [false, true] {
        rt.set_full_screen(full);
        rt.frame(0.);
        let tree = rt.accessibility_json();
        let button = find(&tree, "detached-fullscreen").unwrap();
        assert_eq!(
            button["name"],
            if full {
                "Exit full screen"
            } else {
                "Enter full screen"
            },
            "{button}"
        );
    }
    key(&mut rt, Key::Escape);
    assert!(rt.take_full_screen_request().is_some());
    assert_eq!(rt.state.pop_idx, Some(1));
    rt.set_full_screen(false);
    rt.frame(0.);
    rt.update(|s, _| s.reattach());
    assert_eq!(rt.state.view_idx, Some(1));
    assert!(rt.state.pop_idx.is_none());
}

#[test]
fn unavailable_artwork_offers_recovery_without_playback_actions() {
    let mut rt = app();
    rt.update(|s, _| {
        let w = &mut s.lib.items[0].work;
        w.image.clear();
        w.issue = "No media".into();
        s.open_art(0);
    });
    rt.frame(0.);
    for key in ["fullscreen", "pop", "access"] {
        assert!(rt.presented(key).is_none());
    }
    assert!(rt.presented("retry-current").is_some());
}

#[test]
fn a_single_gallery_item_keeps_its_session_on_arrow_keys() {
    let mut rt = app();
    rt.update(|s, _| {
        s.filter = s.lib.items[0].work.contract().to_owned();
        s.open_art(0);
        s.player.network = true;
    });
    rt.frame(0.);
    let request = rt.state.player.request.clone();
    for arrow in [Key::Left, Key::Right] {
        key(&mut rt, arrow);
        assert!(rt.state.player.network);
        assert!(std::sync::Arc::ptr_eq(&request, &rt.state.player.request));
    }
}

#[test]
fn activity_removal_names_the_artwork_and_cancel_keeps_it() {
    let mut rt = app();
    rt.click("Activity");
    let tree = rt.accessibility_json();
    let remove = find(&tree, "cancel-0").unwrap();
    assert_eq!(remove["name"], "Remove artwork version Orbit #42…");
    rt.click("cancel-0");
    assert_eq!(rt.state.panel, Panel::Remove);
    assert_eq!(focused(&rt).as_deref(), Some("cancel"));
    key(&mut rt, Key::Enter);
    assert_eq!(rt.state.lib.items.len(), 6);
}

#[test]
fn account_switcher_marks_the_current_row_and_keeps_refresh_separate() {
    let mut rt = app();
    rt.update(|s, _| {
        s.lib.sources.push(Source {
            title: "studio.eth".into(),
            address: "alice".into(),
            account: true,
            multi: false,
        });
        s.lib
            .accounts
            .insert("alice".into(), [s.lib.items[0].work.key()].into());
        s.goto(Tab::Collections);
    });
    rt.frame(0.);
    let checked = |rt: &Runtime<State>, key: &str| {
        let [x, y, w, h] = rt.presented(key).unwrap().0;
        let [left, top, width, height] = rt.presented("current-source").unwrap().0;
        assert!(left >= x && top >= y && left + width <= x + w && top + height <= y + h);
    };
    rt.click("sources");
    checked(&rt, "all-accounts");
    let [x, _, w, _] = rt.presented("source-0").unwrap().0;
    assert!(x + w < rt.presented("refresh-0").unwrap().0[0]);
    rt.click("source-0");
    assert_eq!(rt.state.collections().len(), 1);
    rt.click("sources");
    checked(&rt, "source-0");
    focus(&mut rt, "all-accounts");
    key(&mut rt, Key::Enter);
    assert_eq!(rt.state.panel, Panel::None);
    assert_eq!(rt.state.collections().len(), 6);
    rt.click("sources");
    checked(&rt, "all-accounts");
}

#[test]
fn add_menu_validates_tokens_and_switches_sources() {
    let mut rt = app();
    rt.set_system_reduced_motion(true);
    rt.click("add-account");
    assert_eq!(rt.state.panel, Panel::Add);
    rt.click("add-art");
    assert_eq!(rt.state.panel, Panel::Contract);
    rt.update(|s, _| {
        s.input = TextEdit::new(format!("0x{:040x}", 1));
        s.ids = TextEdit::new("12-2");
    });
    rt.frame(0.);
    rt.click("confirm");
    assert_eq!(rt.state.field_error.as_ref().unwrap().0, "token-ids");
    rt.click("cancel");
    rt.click("add-ipfs");
    assert_eq!(rt.state.panel, Panel::Pin);
    rt.click("close");
    rt.click("add-account");
    rt.click("add-wallet");
    assert_eq!(rt.state.panel, Panel::Account);
    rt.click("close");
    rt.update(|s, _| {
        let first = &s.lib.items[0].work;
        s.review.source = Some(Source {
            address: first.contract().into(),
            title: first.collection.clone(),
            account: false,
            multi: false,
        });
        s.review.rows.push(first.clone());
        s.review.selected.insert(0);
        s.accept();
    });
    rt.frame(0.);
    rt.click("sources");
    rt.click("all-pinned");
    assert_eq!(rt.state.gallery().len(), 1);
    rt.click("sources");
    rt.click("source-0");
    assert_eq!(rt.state.gallery().len(), 1);
    rt.click("sources");
    rt.click("refresh-0");
    assert!(rt.presented("upgrade").is_some());
    rt.click("unpin-42");
    rt.click("confirm");
    assert!(rt.state.lib.manual.is_empty());
    assert_eq!(rt.state.gallery().len(), 5);
}

#[test]
fn pin_dialogs_fit_minimum_window_and_large_text() {
    let mut rt = app();
    rt.set_viewport((720., 580.), 2.);
    rt.set_system_reduced_motion(true);
    rt.update(|s, _| {
        let address = s.lib.items[0].work.contract().to_owned();
        let src = Source {
            address: address.clone(),
            title: "Orbit".into(),
            account: false,
            multi: false,
        };
        s.scope = Some(src.clone());
        s.lib.sources.push(src);
        let pins = s.lib.manual.entry(address.clone()).or_default();
        pins.ids.insert("42".into());
        pins.sync = Some(Default::default());
        s.manage_pins(&address);
        s.tab = Tab::Activity;
    });
    let address = rt.state.action_contract.clone();
    rt.frame(0.);
    rt.click("manage-toggle");
    assert!(rt.state.lib.manual[&address].sync.as_ref().unwrap().paused);
    rt.click("manage-toggle");
    assert!(!rt.state.lib.manual[&address].sync.as_ref().unwrap().paused);
    rt.update(|s, _| {
        let sync = s
            .lib
            .manual
            .get_mut(&address)
            .unwrap()
            .sync
            .as_mut()
            .unwrap();
        sync.error = "Cannot reach Ethereum.".into();
        s.pins.supply = Some("9".repeat(78));
    });
    for scale in [1., 2.] {
        rt.set_system_text_scale(scale);
        for panel in [
            Panel::None,
            Panel::Add,
            Panel::Contract,
            Panel::ConfirmSync,
            Panel::Sources,
            Panel::ManagePins,
            Panel::Unpin,
        ] {
            rt.update(move |s, _| s.panel = panel);
            rt.frame(0.);
            assert!(
                rt.overflow_warnings().is_empty(),
                "{panel:?} {scale} {:?}",
                rt.overflow_warnings()
            );
            if panel != Panel::None {
                let [x, y, w, h] = rt.presented("dialog").unwrap().0;
                assert!(
                    x >= 0. && y >= 0. && x + w <= 720.1 && y + h <= 580.1,
                    "{panel:?} {x} {y} {w} {h}"
                );
            }
        }
    }
}

#[test]
fn pin_review_preserves_draft_after_returning_from_activity() {
    let mut rt = app();
    rt.set_system_reduced_motion(true);
    for n in [1, 3, 4] {
        let ids = (42..42 + n)
            .map(|id| id.to_string())
            .collect::<Vec<_>>()
            .join(", ");
        let address = rt.state.lib.items[0].work.contract().to_owned();
        rt.update(|s, _| {
            s.goto(Tab::Activity);
            let mut rows: Vec<_> = s.lib.items.iter().take(n).map(|e| e.work.clone()).collect();
            for w in &mut rows {
                w.token.as_mut().unwrap().contract = address.clone();
            }
            s.review = crate::app::Review {
                source: Some(Source {
                    address: address.clone(),
                    account: false,
                    multi: false,
                    title: "Orbit".into(),
                }),
                token_input: Some(ids.clone()),
                selected: (0..n).collect(),
                rows,
                ..Default::default()
            };
            // A different dialog can reuse the address and token fields before review resumes.
            s.input = TextEdit::new("other.eth");
            s.ids = TextEdit::new("");
            s.scope = None;
        });
        rt.frame(0.);
        rt.click("review-import");
        rt.click(if n <= 3 { "cancel" } else { "edit-ids" });
        assert_eq!(rt.state.panel, Panel::Contract);
        assert_eq!(rt.state.input.text, address);
        assert_eq!(rt.state.ids.text, ids);
        assert!(rt.state.review.source.is_none());
    }
}

#[test]
fn activity_distinguishes_pending_metadata_from_pinned_artwork_and_protects_manual_pins() {
    let mut rt = app();
    rt.set_system_reduced_motion(true);
    let address = rt.state.lib.items[0].work.contract().to_owned();
    rt.update(|s, _| {
        let first = &mut s.lib.items[0].work;
        first.issue = Work::WAITING_IPFS.into();
        first.image.clear();
        first.fingerprint.clear();
        assert!(s.snap.ready(first));
        s.lib.sources.push(Source {
            address: address.clone(),
            title: "Orbit".into(),
            account: false,
            multi: false,
        });
        let pins = s.lib.manual.entry(address.clone()).or_default();
        pins.ids.insert("42".into());
        let sync = pins.sync.get_or_insert_with(Default::default);
        sync.checked_at = jiff::Timestamp::now().as_second();
        sync.coverage = "Coverage uncertain".into();
        sync.discovered.insert("42".into());
        s.goto(Tab::Activity);
    });
    rt.frame(0.);
    let tree = rt.accessibility_json();
    let summary = rune::rune_json::to_string(&tree).unwrap();
    assert!(summary.contains("1 pending"));
    assert!(summary.contains("Coverage uncertain"));
    assert_eq!(
        find(&tree, "cancel-0").unwrap()["name"],
        "Manage pins for Orbit #42…"
    );
    rt.click("cancel-0");
    assert_eq!(rt.state.panel, Panel::ManagePins);
    rt.click("unpin-42");
    let summary = rune::rune_json::to_string(&rt.accessibility_json()).unwrap();
    assert!(summary.contains("Another source keeps this work"));
    rt.click("cancel");
    rt.update(|s, _| {
        let mut newer = s.lib.items[0].clone();
        newer.work.fingerprint = "updated".into();
        newer.work.image = "Orbit".into();
        newer.work.issue.clear();
        s.lib.items.push(newer);
    });
    rt.frame(0.);
    let tree = rt.accessibility_json();
    assert_eq!(
        find(&tree, "cancel-0").unwrap()["name"],
        "Remove artwork version Orbit #42…"
    );
    rt.click("cancel-0");
    assert_eq!(rt.state.panel, Panel::Remove);
}
