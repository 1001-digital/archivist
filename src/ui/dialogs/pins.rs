use super::*;
use crate::library::CollectionSync;

pub(super) fn add(s: &State, p: Style) -> El {
    let mut list = col().w_full().gap(6.);
    for (key, title, detail, panel) in [
        (
            "add-wallet",
            "Wallet",
            "Browse works held by an address",
            Panel::Account,
        ),
        (
            "add-art",
            "Ethereum artwork",
            "Pin a collection or selected tokens",
            Panel::Contract,
        ),
        (
            "add-ipfs",
            "IPFS",
            "Pin files, folders or a CID",
            Panel::Pin,
        ),
    ] {
        list =
            list.child(rule(p))
                .child(option_row(p, key, title, detail, open(panel)).child(icon(
                    s,
                    "chevron-right",
                    16.,
                    p.muted,
                )));
    }
    dialog_scroll(list)
}

fn back_actions(p: Style, label: &str, back: Panel, disabled: bool, submit: Action) -> El {
    row()
        .w_full()
        .center_y()
        .gap(8.)
        .child(gap())
        .child(action(
            p,
            "cancel",
            "Back",
            B::Ghost,
            Size::Regular,
            move |s, _| {
                s.field_error = None;
                s.notice.clear();
                s.panel = back
            },
        ))
        .child(primary(p, "confirm", label, submit).disabled(disabled))
}

pub(super) fn form(s: &State, p: Style) -> El {
    if s.scan.is_some() {
        return stack()
            .child(caption(&s.progress, p))
            .child(btn(p, "stop", "Stop", |s, _| s.cancel_scan()));
    }
    let all = s.ids.text.trim().is_empty();
    let mut ids = col().w_full().gap(6.).child(field(
        s,
        p,
        &s.ids,
        "token-ids",
        "42, 118, 200-250",
        |s| &mut s.ids,
        |s, _| s.lookup(),
    ));
    if !matches!(s.field_error, Some(("token-ids", _))) {
        ids = ids.child(
            caption(
                if all {
                    "Leave blank to pin the entire collection and sync future mints."
                } else {
                    "Only these tokens will be added. Future mints are excluded."
                },
                p,
            )
            .key("scope-hint"),
        )
    }
    stack()
        .gap(20.)
        .child(dialog_scroll(
            stack()
                .gap(20.)
                .child(field(
                    s,
                    p,
                    &s.input,
                    "address",
                    "0x…",
                    |s| &mut s.input,
                    |s, _| s.lookup(),
                ))
                .child(ids),
        ))
        .child(back_actions(
            p,
            if all {
                "Review collection"
            } else {
                "Review tokens"
            },
            Panel::Add,
            s.field_error.is_some(),
            |s, _| s.lookup(),
        ))
}

fn identity(s: &State, p: Style, address: &str, title: &str) -> El {
    let mut r = row().w_full().gap(14.).center_y();
    if let Some(e) = s
        .lib
        .items
        .iter()
        .rev()
        .find(|e| e.work.contract() == address && !e.work.preview().is_empty())
    {
        r = r.child(thumb(s, p, e.work.preview(), 52., true));
    }
    r.child(
        col()
            .grow(1.)
            .min_w(0.)
            .gap(5.)
            .child(p.label(title, 17., 600., p.fg).w_full().wrap_anywhere())
            .child(caption(address, p).wrap_anywhere().selectable(true)),
    )
}

fn detail(p: Style, title: &str, value: &str) -> El {
    row()
        .w_full()
        .center_y()
        .min_h(32.)
        .gap(12.)
        .child(p.label(title, 14., 500., p.fg).min_w(0.).shrink().wrap())
        .child(gap())
        .child(
            p.label(value, 14., 400., p.muted)
                .min_w(0.)
                .shrink()
                .wrap_anywhere(),
        )
}

pub(super) fn confirm(s: &State, p: Style) -> El {
    let Some(src) = &s.scope else { return el() };
    let mut info = stack()
        .child(identity(s, p, &src.address, &src.title))
        .child(rule(p));
    if let Some(count) = &s.pins.supply {
        info = info.child(detail(p, "Reported supply", count))
    }
    info = info
        .child(detail(
            p,
            "Check for new mints",
            "On launch and every 24 hours",
        ))
        .child(rule(p))
        .child(
            stack()
                .gap(6.)
                .child(
                    p.label(
                        "Archivist will find works and pin available IPFS files in the background.",
                        14.,
                        400.,
                        p.fg,
                    )
                    .w_full()
                    .wrap(),
                )
                .child(caption(
                    "Future mints can increase storage use. Follow progress in Activity.",
                    p,
                )),
        );
    stack().child(dialog_scroll(info)).child(back_actions(
        p,
        "Pin & sync collection",
        Panel::Contract,
        false,
        |s, _| s.confirm_sync(),
    ))
}

fn checked(sync: &CollectionSync) -> String {
    if sync.checked_at == 0 {
        return "No completed checks".into();
    }
    let minutes = (jiff::Timestamp::now().as_second() - sync.checked_at).max(0) / 60;
    match minutes {
        0 => "Checked just now".into(),
        1..=59 => format!("Checked {minutes} min ago"),
        _ => format!("Checked {} h ago", minutes / 60),
    }
}

fn toggle(s: &State, p: Style, address: &str, paused: bool) -> El {
    let addr = address.to_owned();
    btn(
        p,
        &format!("toggle-{address}"),
        if paused { "Resume sync" } else { "Pause sync" },
        move |s, _| s.pause_sync(&addr, !paused),
    )
    .disabled(s.scan.is_some())
}

pub(super) fn manage(s: &State, p: Style) -> El {
    let addr = &s.action_contract;
    let Some(pins) = s.lib.manual.get(addr) else {
        return el();
    };
    let Some(src) = s
        .lib
        .sources
        .iter()
        .find(|src| !src.account && &src.address == addr)
    else {
        return el();
    };
    let mut body = stack()
        .child(identity(s, p, addr, &src.title))
        .child(rule(p));
    if let Some(sync) = &pins.sync {
        let a = addr.clone();
        body = body
            .child(detail(
                p,
                "Check for new mints",
                if sync.paused {
                    "Paused"
                } else {
                    "On launch and every 24 hours"
                },
            ))
            .child(caption(&checked(sync), p))
            .child(
                row()
                    .w_full()
                    .center_y()
                    .gap(8.)
                    .child(btn(p, "unpin-all", "Unpin collection…", |s, _| {
                        s.pins.remove_id = None;
                        s.panel = Panel::Unpin
                    }))
                    .child(gap())
                    .child(toggle(s, p, addr, sync.paused).key("manage-toggle")),
            )
            .child(
                btn(p, "check-now", "Check now", move |s, _| {
                    s.retry_collection(&a);
                    s.goto(Tab::Activity)
                })
                .disabled(sync.paused || s.pins.running(addr)),
            );
    } else {
        let address = addr.clone();
        let refresh = src.clone();
        if !pins.ids.is_empty() {
            body = body.child(
                btn(p, "refresh-tokens", "Review saved tokens", move |s, _| {
                    s.refresh_pins(refresh.clone())
                })
                .disabled(s.scan.is_some()),
            );
        }
        let upgrade = btn(p, "upgrade", "Sync entire collection…", move |s, tx| {
            s.show(Panel::Contract, tx);
            if s.panel == Panel::Contract {
                s.input = TextEdit::new(&address);
                s.lookup()
            }
        })
        .disabled(s.scan.is_some());
        body = body
            .child(caption(
                "Sync the entire collection to add other works and future mints.",
                p,
            ))
            .child(upgrade);
    }
    if !pins.ids.is_empty() {
        body = body.child(rule(p)).child(caption(
            &format!("Individually pinned · {}", pins.ids.len()),
            p,
        ));
        let works: HashMap<_, _> = s
            .lib
            .items
            .iter()
            .filter_map(|e| {
                e.work
                    .token
                    .as_ref()
                    .filter(|t| t.contract == *addr)
                    .map(|t| (t.id.as_str(), &e.work))
            })
            .collect();
        for id in pins.ids.iter().skip(50 * s.pins.page).take(50) {
            let mut r = row().w_full().center_y().gap(12.);
            if let Some(w) = works.get(id.as_str()) {
                r = r.child(thumb(s, p, w.preview(), 44., true))
            }
            let token = id.clone();
            body = body.child(
                r.child(
                    p.label(format!("#{id}"), 14., 500., p.fg)
                        .grow(1.)
                        .min_w(0.)
                        .truncate(),
                )
                .child(btn(p, &format!("unpin-{id}"), "Unpin…", move |s, _| {
                    s.pins.remove_id = Some(token.clone());
                    s.panel = Panel::Unpin
                })),
            );
        }
    }
    let address = addr.clone();
    stack()
        .child(paginated(
            dialog_scroll(body),
            p,
            s.pins.page,
            pins.ids.len(),
            50,
            |s, i| s.pins.page = i,
        ))
        .child(rule(p))
        .child(
            row()
                .w_full()
                .center_y()
                .gap(8.)
                .child(btn(p, "done", "Done", dismiss))
                .child(gap())
                .child(
                    btn(p, "more-tokens", "Add tokens…", move |s, tx| {
                        s.show(Panel::Contract, tx);
                        if s.panel == Panel::Contract {
                            s.input = TextEdit::new(&address);
                            tx.focus_in("token-ids", "input", false)
                        }
                    })
                    .disabled(s.scan.is_some()),
                ),
        )
}

pub(super) fn unpin(s: &State, p: Style) -> El {
    let a = &s.action_contract;
    let Some(pins) = s.lib.manual.get(a) else {
        return el();
    };
    let mut body = stack()
        .child(identity(s, p, a, &s.lib.name(a)))
        .child(rule(p));
    let label = if let Some(id) = &s.pins.remove_id {
        body = body.child(caption(
            &format!("Remove the individual pin for #{id}? Other sources will keep their copies."),
            p,
        ));
        "Unpin token"
    } else {
        let wallets = s
            .lib
            .items
            .iter()
            .filter_map(|e| e.work.token.as_ref())
            .filter(|t| {
                t.contract == *a
                    && !pins.ids.contains(&t.id)
                    && s.lib.wallet_saved(&format!("{a}:{}", t.id))
            })
            .map(|t| &t.id)
            .collect::<HashSet<_>>()
            .len();
        body = body
            .child(caption(
                "Sync will stop. Archivist will release pins used only by this collection.",
                p,
            ))
            .child(detail(p, "Saved through wallets", &wallets.to_string()))
            .child(detail(
                p,
                "Individually pinned",
                &pins.ids.len().to_string(),
            ))
            .child(caption(
                &format!(
                    "Works remaining in your library · {}",
                    wallets + pins.ids.len()
                ),
                p,
            ));
        "Unpin collection"
    };
    stack()
        .child(dialog_scroll(body))
        .child(confirmation(p, label, B::Danger, |s, _| s.unpin_source()))
}

#[derive(Default)]
struct Counts<'a> {
    cover: &'a str,
    pinned: usize,
    pending: usize,
    external: usize,
    onchain: usize,
    unavailable: usize,
}

pub(in crate::ui) fn activity(
    s: &State,
    p: Style,
    mut list: El,
    term: &str,
    width: f32,
) -> (El, bool) {
    if s.lib.manual.is_empty() {
        return (list, false);
    }
    let mut counts = HashMap::new();
    let mut seen = HashSet::new();
    for e in s.lib.items.iter().rev() {
        let w = &e.work;
        let Some(t) = &w.token else { continue };
        if !s
            .lib
            .manual
            .get(&t.contract)
            .is_some_and(|pins| pins.includes(&t.id))
            || !seen.insert((&t.contract, &t.id))
        {
            continue;
        }
        let c = counts
            .entry(t.contract.as_str())
            .or_insert_with(Counts::default);
        if c.cover.is_empty() {
            c.cover = w.preview()
        }
        if w.paths.iter().any(|path| s.snap.errors.contains_key(path))
            || Stat::classify(w) == Stat::Broken
        {
            c.unavailable += 1
        } else if matches!(w.location(), "Web" | "Arweave") {
            c.external += 1
        } else if s.snap.ready(w) {
            c.pinned += 1
        } else if w.paths.is_empty() && w.location() == "Onchain" {
            c.onchain += 1
        } else {
            c.pending += 1
        }
    }
    let mut any = false;
    for src in s.lib.sources.iter().filter(|src| !src.account) {
        let addr = &src.address;
        let Some(pins) = s.lib.manual.get(addr) else {
            continue;
        };
        if !term.is_empty() && !src.title.to_lowercase().contains(term) && !addr.contains(term) {
            continue;
        }
        any = true;
        let c = counts.remove(addr.as_str()).unwrap_or_default();
        let mut info = col()
            .min_w(0.)
            .grow(1.)
            .gap(4.)
            .child(p.label(&src.title, 16., 600., p.fg).w_full().truncate());
        let mut controls = row().center_y().gap(8.);
        let status = if let Some(sync) = &pins.sync {
            let running = s.pins.running(addr);
            if !running && !sync.paused && (!sync.error.is_empty() || c.unavailable > 0) {
                let a = addr.clone();
                controls =
                    controls.child(btn(p, &format!("retry-{addr}"), "Retry", move |s, _| {
                        s.retry_collection(&a)
                    }));
            }
            controls = controls.child(toggle(s, p, addr, sync.paused));
            if running {
                s.pins.progress.clone()
            } else if sync.paused {
                "Sync paused".into()
            } else if !sync.error.is_empty() {
                format!("Scan interrupted · {}", sync.error)
            } else if sync.checked_at == 0 {
                "Waiting to scan…".into()
            } else {
                format!("{} · {} discovered", checked(sync), sync.discovered.len())
            }
        } else {
            format!("{} selected", collections::count(pins.ids.len(), "token"))
        };
        let summary = [
            (c.pinned, "pinned"),
            (c.pending, "pending"),
            (c.onchain, "onchain"),
            (c.external, "external"),
            (c.unavailable, "unavailable"),
        ]
        .into_iter()
        .filter(|(n, _)| *n > 0)
        .map(|(n, label)| format!("{n} {label}"))
        .collect::<Vec<_>>()
        .join(" · ");
        info = info.child(p.label(status, 14., 400., p.fg).w_full().wrap_anywhere());
        if !summary.is_empty() {
            info = info.child(caption(&summary, p))
        }
        let a = addr.clone();
        controls = controls.child(btn(p, &format!("manage-{addr}"), "Manage", move |s, _| {
            s.manage_pins(&a)
        }));
        let mut r = row().w_full().gap(16.).center_y();
        if !c.cover.is_empty() {
            r = r.child(thumb(s, p, c.cover, 64., true))
        }
        r = r.child(info);
        let body = if width < p.k.text_size(740.) {
            stack().child(r).child(controls)
        } else {
            r.child(controls)
        };
        list = list
            .child(rule(p).key(format!("divider-{addr}")))
            .child(body.py(20.).key(format!("sync-{addr}")));
    }
    (list, any)
}

pub(super) fn token_review(s: &State, p: Style) -> Option<El> {
    let review = &s.review;
    let src = review.source.as_ref()?;
    if review.selected.len() != review.rows.len()
        || src.account
        || !review.failed.is_empty()
        || !(1..=3).contains(&review.rows.len())
        || review
            .rows
            .iter()
            .any(|w| !w.spam.is_empty() || w.token.is_none())
    {
        return None;
    }
    let mut cards = row().w_full().gap(12.);
    for w in &review.rows {
        let token = w.token.as_ref()?;
        cards = cards.child(
            col()
                .w(168.)
                .gap(8.)
                .child(thumb(s, p, w.preview(), 168., true))
                .child(
                    p.label(format!("#{}", token.id), 14., 500., p.fg)
                        .w_full()
                        .truncate()
                        .help(w.title.clone()),
                ),
        )
    }
    let count = collections::count(review.rows.len(), "token");
    Some(
        stack()
            .child(dialog_scroll(
                stack()
                    .child(
                        stack()
                            .gap(4.)
                            .child(
                                p.label(&src.title, 17., 600., p.fg)
                                    .w_full()
                                    .wrap_anywhere(),
                            )
                            .child(caption(&src.address, p).wrap_anywhere()),
                    )
                    .child(cards)
                    .child(caption(
                        "Only these works will be added. Future mints are excluded.",
                        p,
                    )),
            ))
            .child(
                row()
                    .w_full()
                    .gap(8.)
                    .center_y()
                    .child(gap())
                    .child(action(
                        p,
                        "cancel",
                        "Back",
                        B::Ghost,
                        Size::Regular,
                        |s, _| {
                            s.review = Default::default();
                            s.panel = Panel::Contract;
                            if let Some(src) = &s.scope {
                                s.input = TextEdit::new(&src.address)
                            }
                        },
                    ))
                    .child(primary(p, "import", &format!("Pin {count}"), |s, _| {
                        s.accept()
                    })),
            ),
    )
}
