mod app;
mod chain;
mod connections;
mod http;
mod kubo;
mod library;
mod media;
#[cfg(target_os = "linux")]
mod picker;
mod preview;
#[cfg(feature = "smoke")]
mod smoke;
#[cfg(test)]
mod tests;
mod thumbnail;
mod ui;
mod updates;
mod viewer;
use app::{Panel, State, Tab};
use rune::{
    App, AppSpec, ColorScheme, Key, KeyEvent, Titlebar, Tray, TrayEvent, TrayIcon, TrayItem,
    TraySpec, Tx,
};
use std::path::PathBuf;
fn key(s: &mut State, e: &KeyEvent, tx: &mut Tx) -> bool {
    if s.updates.status == updates::Status::Restarting {
        return true;
    }
    if s.initial_sync_visible() && s.panel == Panel::None {
        match e.key {
            Key::Enter if tx.focus_within("rpc-settings") => return false,
            Key::Escape | Key::Enter => {
                s.skip_initial_sync();
                return true;
            }
            Key::Command(',') => {
                s.show_rpc_settings(tx);
                return true;
            }
            Key::Command('k' | 'f') => s.skip_initial_sync(),
            Key::Command('q' | 'w') => {}
            _ => return false,
        }
    }
    match e.key {
        Key::Command('q') => tx.quit(),
        Key::Command('w') => tx.close_window(),
        Key::Command('k' | 'f' | 'n' | ',') if s.focus_rpc => {}
        Key::Command('k' | 'f') => s.show(Panel::Search, tx),
        Key::Command('n') => s.show(Panel::Account, tx),
        Key::Left | Key::Right
            if s.panel == Panel::None
                && s.view_idx.is_some()
                && !tx.focus_within("navigation-tablist")
                && !tx.focus_within("toggle-media") =>
        {
            s.step(e.key == Key::Right)
        }
        Key::Command(',') => s.show(Panel::Settings, tx),
        Key::Escape => s.back(),
        _ => return false,
    }
    true
}
fn tray_items(available: bool) -> Vec<TrayItem> {
    let mut items = vec![
        TrayItem::action("open", "Open Archivist"),
        TrayItem::action("jobs", "Activity"),
    ];
    if available {
        items.push(TrayItem::action("updates", "Update available…"));
    }
    items.extend([
        TrayItem::Separator,
        TrayItem::action("quit", "Quit Archivist"),
    ]);
    items
}
fn tray_icon() -> Result<TrayIcon, rune::ImageError> {
    #[cfg(target_os = "macos")]
    let art = include_bytes!("../assets/tray.svg");
    #[cfg(not(target_os = "macos"))]
    let art = include_bytes!("../assets/tray-linux.svg");
    let render = |size| rune::svg_rgba_with_options(art, &rune::SvgRasterOptions::new(size));
    let (w, h, retina) = render(44)?;
    let (w1, h1, standard) = render(22)?;
    Ok(TrayIcon::rgba(w, h, retina)
        .with_rgba(w1, h1, standard)
        .template(cfg!(target_os = "macos")))
}

fn tray(h: rune::AppHandle<State>) -> Option<Tray> {
    let spec = TraySpec::new(
        "art.1001.archivist",
        "Archivist",
        tray_icon()
            .map_err(|e| eprintln!("Tray icon: {e:?}"))
            .ok()?,
    )
    .tooltip("Archivist")
    .menu(tray_items(false));
    Tray::new(spec, move |e| match e {
        TrayEvent::Activate { token: Some(t) } => h.activate(t),
        TrayEvent::Activate { token: None } => h.open(),
        TrayEvent::Menu(k) if k == "quit" => h.update(|s, tx| {
            if s.updates.status != updates::Status::Restarting {
                tx.quit()
            }
        }),
        TrayEvent::Menu(k) => {
            h.update(move |s, tx| {
                if s.updates.status != updates::Status::Restarting && s.panel == Panel::None {
                    if k != "open" && s.initial_sync_visible() {
                        s.skip_initial_sync();
                    }
                    if k == "jobs" {
                        s.goto(Tab::Activity);
                    } else if k == "updates" {
                        s.updates.set_later(false);
                        s.show(Panel::Settings, tx);
                    }
                }
            });
            h.open()
        }
        _ => {}
    })
    .map_err(|e| eprintln!("Tray: {e:?}"))
    .ok()
}
fn profile_dir() -> PathBuf {
    std::env::var_os("ARCHIVIST_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            directories::ProjectDirs::from("art", "1001", "Archivist")
                .unwrap()
                .data_local_dir()
                .to_owned()
        })
}
fn sample_pins(s: &mut State) {
    s.sample();
    let address = format!("0x{:040x}", 1);
    let src = library::Source {
        title: "Orbit".into(),
        address: address.clone(),
        account: false,
        multi: false,
    };
    s.scope = Some(src.clone());
    s.pins.supply = Some("500".into());
    s.lib.sources.push(src);
    let pins = s.lib.manual.entry(address).or_default();
    pins.ids.insert("42".into());
    let sync = pins.sync.get_or_insert_with(Default::default);
    sync.discovered.insert("42".into());
    sync.checked_at = jiff::Timestamp::now().as_second();
}
#[cfg(feature = "snapshots")]
fn sample_sync(s: &mut State, stage: app::SyncStage, background: bool) {
    if !matches!(stage, app::SyncStage::Finding) {
        s.sample();
        s.sync_previews = s
            .lib
            .items
            .iter()
            .map(|e| e.work.preview().to_owned())
            .collect();
        let address = "0x000000000000000000000000000000000000000a".to_string();
        s.lib.active_account = address.clone();
        s.lib.sources.push(library::Source {
            title: "studio.eth".into(),
            address: address.clone(),
            account: true,
            multi: false,
        });
        s.lib
            .accounts
            .insert(address, s.lib.items.iter().map(|e| e.work.key()).collect());
    }
    s.tab = Tab::Collections;
    s.importing = !matches!(stage, app::SyncStage::Ready { .. });
    s.scan = s.importing.then(Default::default);
    s.initial_sync = Some(app::InitialSync {
        title: "studio.eth".into(),
        background,
        stage,
    });
}

fn main() -> anyhow::Result<()> {
    let upgrading = std::env::var_os("RUNE_UPDATE_READY_FD").is_some();
    // SAFETY: scrub the inherited handoff descriptors before spawning any threads.
    unsafe { rune::handoff::enter_main(None) };
    if updates::handle_command()? {
        return Ok(());
    }
    #[cfg(target_os = "linux")]
    {
        if std::env::args_os().nth(1).as_deref() == Some(std::ffi::OsStr::new("--pin-picker")) {
            return picker::run();
        }
        if viewer::helper() {
            return Ok(());
        }
        // WebKitGTK can embed a foreign GTK window via XEmbed. Prefer that
        // backend when XWayland is available, without changing the user session.
        if std::env::var_os("DISPLAY").is_some()
            && std::env::var_os("WAYLAND_DISPLAY").is_some()
            && std::env::var_os("ARCHIVIST_WAYLAND").is_none()
        {
            use std::os::unix::process::CommandExt;
            return Err(std::process::Command::new(std::env::current_exe()?)
                .args(std::env::args_os().skip(1))
                .env_remove("WAYLAND_DISPLAY")
                .exec()
                .into());
        }
    }
    let headless = cfg!(feature = "snapshots")
        && std::env::args().any(|a| {
            matches!(
                a.as_str(),
                "--tree"
                    | "--snap"
                    | "--script"
                    | "--list-scenes"
                    | "--list-windows"
                    | "--strip"
                    | "--trace"
            )
        });
    let lease = updates::installation_lease(headless)?;
    let root = profile_dir();
    let new_dir = !root.exists();
    std::fs::create_dir_all(&root)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if new_dir {
            std::fs::set_permissions(&root, std::fs::Permissions::from_mode(0o700))?;
        }
    }
    let lock = std::fs::File::create(root.join("instance.lock"))?;
    if !headless {
        lock.try_lock()
            .map_err(|_| anyhow::anyhow!("Archivist is already running"))?;
    }
    let (db, lib, daemon) = if upgrading {
        let offline = std::env::var_os("ARCHIVIST_OFFLINE").is_some();
        let (db, lib, daemon) = updates::preflight(&root, offline)?;
        (db, lib, Some(daemon))
    } else {
        let db = if headless {
            library::Store::open(std::path::Path::new(":memory:"))?
        } else {
            library::Store::open(&root.join("library.sqlite"))?
        };
        let lib = db.load()?;
        (db, lib, None)
    };
    let appearance = [ColorScheme::System, ColorScheme::Light, ColorScheme::Dark]
        [lib.settings.theme.min(2) as usize];
    rune::text::add_static_font(include_bytes!(
        "../web/fonts/newsreader-latin-standard-normal.woff2"
    ));
    let spec = AppSpec {
        min_size: Some((720., 580.)),
        setup: Some(State::setup),
        on_key: Some(key),
        #[cfg(target_os = "linux")]
        poll: Some(|s: &mut State, _, _| {
            let mut pending = false;
            for player in std::iter::once(&mut s.player).chain(s.file_player.iter_mut()) {
                if let Some(v) = player.viewer.as_mut() {
                    match v.mount() {
                        Ok(mounted) => pending |= !mounted,
                        Err(e) => {
                            player.error = e.to_string();
                            player.viewer = None;
                        }
                    }
                }
            }
            pending
        }),
        scenes: if !headless {
            &[]
        } else {
            &[
                ("gallery", |s: &mut State| s.tab = Tab::Gallery),
                ("welcome", |s| s.tab = Tab::Collections),
                #[cfg(feature = "snapshots")]
                ("sync-finding", |s| {
                    sample_sync(s, app::SyncStage::Finding, false)
                }),
                #[cfg(feature = "snapshots")]
                ("sync-early", |s| {
                    sample_sync(s, app::SyncStage::Finding, true)
                }),
                #[cfg(feature = "snapshots")]
                ("sync", |s| {
                    sample_sync(s, app::SyncStage::Reading { done: 6, total: 8 }, false)
                }),
                #[cfg(feature = "snapshots")]
                ("sync-background", |s| {
                    sample_sync(s, app::SyncStage::Reading { done: 6, total: 8 }, true)
                }),
                #[cfg(feature = "snapshots")]
                ("sync-ready", |s| {
                    sample_sync(
                        s,
                        app::SyncStage::Ready {
                            collections: 6,
                            artworks: 6,
                        },
                        false,
                    )
                }),
                ("activity", |s| s.tab = Tab::Activity),
                ("jobs", |s| {
                    s.sample();
                    s.tab = Tab::Activity;
                    s.lib.items[1].paused = true;
                    let path = s.lib.items[3].work.image.clone();
                    s.snap.pins[0].remove(&s.snap.files[&path].cid);
                    s.snap.errors.insert(
                        path,
                        "Local node is offline. Check the node in Settings and try again."
                            .to_owned(),
                    );
                }),
                ("busy", |s| {
                    s.sample();
                    s.tab = Tab::Collections;
                    s.importing = true;
                    s.scan = Some(Default::default());
                    s.progress = format!(
                        "Reading artwork metadata · 28 of 50 · {}",
                        "Collection ".repeat(20)
                    );
                }),
                ("detail", |s| {
                    s.sample();
                    s.tab = Tab::Files;
                    s.open_file(s.snap.files["Orbit"].clone());
                }),
                ("options", |s| {
                    s.sample();
                    s.view_idx = Some(0);
                    s.panel = Panel::Artwork;
                }),
                ("remove", |s| {
                    s.sample();
                    s.view_idx = Some(0);
                    s.confirm_remove(0);
                }),
                ("search", |s| {
                    s.sample();
                    s.panel = Panel::Search;
                }),
                ("long", |s| {
                    s.sample();
                    s.view_idx = Some(0);
                    let w = &mut s.lib.items[0].work;
                    w.title =
                        "Untitled (from the series Variations on the Circle and the Line)".into();
                    w.collection =
                        "Long collection names should be legible across multiple lines".into();
                    w.token.as_mut().unwrap().id = "1234567890".repeat(7);
                }),
                ("broken", |s| {
                    s.sample();
                    s.stat = Some(app::Stat::Broken);
                    for (entry, issue) in s.lib.items.iter_mut().rev().zip([
                        "Metadata has no image or animation field.",
                        "The contract did not return a readable token URI.",
                        "Web metadata returned HTTP 404.",
                    ]) {
                        entry.work.image.clear();
                        entry.work.issue = issue.into();
                    }
                }),
                ("stats", |s| {
                    s.sample();
                    s.tab = Tab::Stats;
                    for (entry, path) in s.lib.items.iter_mut().zip([
                        "inline:sample",
                        "https://arweave.net/sample",
                        "https://example.org/sample",
                        "",
                        "",
                        "",
                    ]) {
                        entry.work.image = path.into();
                    }
                    s.lib.items[3].work.issue = "Web metadata returned HTTP 404.".into();
                    for entry in &mut s.lib.items[4..] {
                        entry.work.issue = "Metadata has no image or animation field.".into();
                    }
                }),
                ("files", |s| {
                    s.sample();
                    s.tab = Tab::Files
                }),
                ("add-art", |s| {
                    s.sample();
                    s.panel = Panel::Add
                }),
                ("pin-review", |s| {
                    sample_pins(s);
                    let src = s.scope.clone().unwrap();
                    s.review.source = Some(src.clone());
                    s.review.token_input = Some("42, 43, 44".into());
                    for e in s.lib.items.iter().take(3) {
                        let mut w = e.work.clone();
                        w.token.as_mut().unwrap().contract = src.address.clone();
                        w.collection = src.title.clone();
                        s.review.selected.insert(s.review.rows.len());
                        s.review.rows.push(w);
                    }
                    s.panel = Panel::Review;
                }),
                ("pin-contract", |s| {
                    s.sample();
                    s.panel = Panel::Contract;
                    s.input = rune::TextEdit::new("0x0000000000000000000000000000000000000001")
                }),
                ("pin-sources", |s| {
                    sample_pins(s);
                    s.panel = Panel::Sources
                }),
                ("pin-confirm", |s| {
                    sample_pins(s);
                    s.panel = Panel::ConfirmSync
                }),
                ("pin-activity", |s| {
                    sample_pins(s);
                    s.tab = Tab::Activity
                }),
                ("pin-manage", |s| {
                    sample_pins(s);
                    s.manage_pins(&format!("0x{:040x}", 1))
                }),
                ("pin", |s| {
                    s.tab = Tab::Files;
                    s.panel = Panel::Pin;
                }),
                ("pin-folder", |s| {
                    s.sample();
                    s.tab = Tab::Files;
                    s.panel = Panel::Pin;
                    s.local_pin = Some(app::files::LocalPin {
                        items: vec![("Studio archive".into(), true)],
                        dropped: false,
                    });
                }),
                ("drop-files", |s| {
                    s.sample();
                    s.tab = Tab::Files;
                    s.drop_hover = true;
                }),
                ("pin-batch", |s| {
                    s.sample();
                    s.tab = Tab::Files;
                    s.panel = Panel::Pin;
                    s.local_pin = Some(app::files::LocalPin {
                        items: vec![
                            ("Studio archive".into(), true),
                            ("Print 04.png".into(), false),
                            ("Edition notes.pdf".into(), false),
                        ],
                        dropped: true,
                    });
                }),
                ("dark", |s| s.lib.settings.theme = 2),
                ("settings", |s| s.panel = Panel::Settings),
                ("nodes", |s| s.sample_nodes(false)),
                ("edit-node", |s| s.sample_nodes(true)),
                ("sample", |s| s.sample()),
                ("collections", |s| {
                    s.sample();
                    s.tab = Tab::Collections
                }),
                ("manage", |s| {
                    s.sample();
                    s.tab = Tab::Collections;
                    s.panel = Panel::Filter;
                }),
                ("managed", |s| {
                    s.sample();
                    s.tab = Tab::Collections;
                    s.lib
                        .hidden
                        .insert(s.lib.items[0].work.contract().into(), "Orbit".into());
                    s.lib
                        .removed
                        .insert(s.lib.items[1].work.contract().into(), "Field".into());
                    s.panel = Panel::Filter;
                }),
                ("scope", |s| {
                    s.sample();
                    s.scope = Some(library::Source {
                        title: "Orbit".into(),
                        address: s.lib.items[0].work.contract().into(),
                        account: false,
                        multi: false,
                    });
                    s.panel = Panel::Scope;
                }),
                ("media", |s| {
                    s.sample();
                    s.lib.items[0].work.animation = "interactive".into();
                    s.open_art(0);
                    s.toggle_media();
                }),
                ("animation", |s| {
                    s.sample();
                    s.lib.items[0].work.animation = "interactive".into();
                    s.open_art(0);
                }),
                ("animation-online", |s| {
                    s.sample();
                    s.lib.items[0].work.animation = "interactive".into();
                    s.open_art(0);
                    s.player.requested_https = true;
                }),
                ("detached", |s| {
                    s.sample();
                    s.lib.items[0].work.animation = "interactive".into();
                    s.open_art(0);
                    s.pop_idx = s.view_idx.take();
                }),
                ("refresh", |s| {
                    s.sample();
                    s.tab = Tab::Collections;
                    s.lib.active_account = "0x06d49c0000000000000000000000000000674f3f".into();
                    s.lib.sources.push(library::Source {
                        title: "studio.eth".into(),
                        address: s.lib.active_account.clone(),
                        account: true,
                        multi: false,
                    });
                    s.lib.accounts.insert(
                        s.lib.active_account.clone(),
                        s.lib.items.iter().map(|e| e.work.key()).collect(),
                    );
                    s.panel = Panel::Refresh;
                }),
                ("sources", |s| {
                    s.sample();
                    s.tab = Tab::Collections;
                    s.lib.sources.push(library::Source {
                        title: "studio.eth".into(),
                        address: "0x06d49c0000000000000000000000000000674f3f".into(),
                        account: true,
                        multi: false,
                    });
                    s.panel = Panel::Sources;
                }),
                ("collection", |s| {
                    s.sample();
                    s.tab = Tab::Collections;
                    s.action_contract = s.lib.items[0].work.contract().into();
                    s.panel = Panel::Collection
                }),
                ("viewer", |s| {
                    s.sample();
                    s.view_idx = Some(0)
                }),
                ("expanded", |s| {
                    s.sample();
                    s.view_idx = Some(0);
                    s.panel = Panel::ExpandedArtwork;
                }),
                ("review", |s| {
                    s.sample();
                    s.panel = Panel::Review;
                    s.review.rows = s.lib.items.drain(..).map(|e| e.work).collect();
                    s.review.rows[1].spam = "Promotional link".into();
                    s.review.source = Some(library::Source {
                        title: "studio.eth".into(),
                        address: "0x000000000000000000000000000000000000000a".into(),
                        account: true,
                        multi: false,
                    });
                    s.review.selected.extend([0, 2, 3, 4, 5]);
                }),
            ]
        },
        ..AppSpec::new("Archivist", (1120., 820.), || unreachable!(), ui::view)
    };
    let app = App::new(spec)
        .titlebar(Titlebar::new(ui::TITLEBAR_HEIGHT))
        .color_scheme(appearance)
        .on_quit(|s: &mut State, _| s.stop());
    let h = app.handle();
    #[cfg(feature = "smoke")]
    if !headless && std::env::args().any(|a| a == "--smoke") {
        anyhow::ensure!(
            std::env::var_os("ARCHIVIST_HOME").is_some()
                && std::env::var_os("ARCHIVIST_OFFLINE").is_some()
                && !root.join("kubo").exists()
                && lib.items.is_empty(),
            "Use an empty offline test profile"
        );
        smoke::exercise(h.clone());
    }
    // On Linux the icon can render even when registering the tray on D-Bus
    // fails. Only an actual tray should keep the app alive after window close.
    #[cfg(not(target_os = "macos"))]
    let tray = if headless { None } else { tray(h.clone()) };
    #[cfg(not(target_os = "macos"))]
    let keep_running = tray.is_some();
    // A bundled macOS 15 app aborts if it creates the NSStatusItem before
    // applicationDidFinishLaunching. Rune runs the init closure below after it.
    #[cfg(target_os = "macos")]
    let keep_running = !headless && tray_icon().is_ok();
    let app = if keep_running {
        app.keep_running().windowless_at_login()
    } else {
        app
    };
    app.init(move || {
        #[cfg(target_os = "macos")]
        let tray = if headless { None } else { tray(h.clone()) };
        let mut state = State::new(db, lib, root, h, headless);
        if !headless {
            state.start(daemon);
        }
        state.updates.tray = tray;
        state.start_updates(lease);
        state
    })
    .run();
    Ok(())
}
