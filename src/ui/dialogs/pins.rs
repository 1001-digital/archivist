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
    if value.chars().count() > 32 || p.k.text_scale() > 1.5 {
        return col()
            .w_full()
            .gap(4.)
            .child(p.label(title, 14., 500., p.fg).w_full().wrap())
            .child(p.label(value, 14., 400., p.muted).w_full().wrap_anywhere());
    }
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
    let minutes = jiff::Timestamp::now()
        .as_second()
        .saturating_sub(sync.checked_at)
        .max(0)
        / 60;
    match minutes {
        0 => "Checked just now".into(),
        1..=59 => format!("Checked {minutes} min ago"),
        _ => format!("Checked {} h ago", minutes / 60),
    }
}

fn toggle(p: Style, address: &str, paused: bool) -> El {
    let addr = address.to_owned();
    btn(
        p,
        &format!("toggle-{address}"),
        if paused { "Resume sync" } else { "Pause sync" },
        move |s, _| s.pause_sync(&addr, !paused),
    )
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
                    .child(toggle(p, addr, sync.paused).key("manage-toggle")),
            )
            .child(
                btn(p, "check-now", "Check now", move |s, _| {
                    s.retry_collection(&a);
                    s.query.clear();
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
        let page = pins.ids.iter().skip(50 * s.pins.page).take(50);
        let visible: HashSet<_> = page.clone().collect();
        let works: HashMap<_, _> = s
            .lib
            .items
            .iter()
            .filter_map(|e| {
                e.work
                    .token
                    .as_ref()
                    .filter(|t| t.contract == *addr && visible.contains(&t.id))
                    .map(|t| (t.id.as_str(), &e.work))
            })
            .collect();
        for id in page {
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
                .child(
                    btn(p, &format!("unpin-{id}"), "Unpin…", move |s, _| {
                        s.pins.remove_id = Some(token.clone());
                        s.panel = Panel::Unpin
                    })
                    .label(format!("Unpin token #{id}…")),
                ),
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
        let keep = pins
            .sync
            .as_ref()
            .is_some_and(|sync| !sync.paused || sync.discovered.contains(id))
            || s.lib.wallet_saved(&format!("{a}:{id}"));
        let consequence = if keep {
            "Another source keeps this work in your library."
        } else {
            "This removes the work from your library. Files shared with other pins stay saved."
        };
        body = body.child(
            caption(
                &format!("Remove the individual pin for #{id}? {consequence}"),
                p,
            )
            .wrap_anywhere(),
        );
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
                    "Works from this collection that will stay saved · {}",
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

#[derive(Default)]
pub(in crate::ui) struct PinActivity<'a> {
    pub has_rows: bool,
    versions: HashMap<(&'a str, &'a str), usize>,
}

impl PinActivity<'_> {
    pub fn managed_pin(&self, w: &Work) -> bool {
        w.token
            .as_ref()
            .is_some_and(|t| self.versions.get(&(t.contract.as_str(), t.id.as_str())) == Some(&1))
    }
}

pub(in crate::ui) fn activity<'a>(
    s: &'a State,
    p: Style,
    mut list: El,
    term: &str,
    width: f32,
) -> (El, PinActivity<'a>) {
    let mut activity = PinActivity::default();
    if s.lib.manual.is_empty() {
        return (list, activity);
    }
    let mut counts = HashMap::new();
    for e in s.lib.items.iter().rev() {
        let w = &e.work;
        let Some(t) = &w.token else { continue };
        if !s
            .lib
            .manual
            .get(&t.contract)
            .is_some_and(|pins| pins.includes(&t.id))
        {
            continue;
        }
        // Count each token once in the summary, but keep the older versions removable.
        let versions = activity.versions.entry((&t.contract, &t.id)).or_default();
        *versions += 1;
        if *versions > 1 {
            continue;
        }
        let c = counts
            .entry(t.contract.as_str())
            .or_insert_with(Counts::default);
        if c.cover.is_empty() {
            c.cover = w.preview()
        }
        if w.paths.iter().any(|path| s.snap.errors.contains_key(path)) {
            c.unavailable += 1;
            continue;
        }
        // A pinned metadata file can still be waiting for its media to resolve.
        match Stat::classify(w) {
            Stat::Broken => c.unavailable += 1,
            Stat::Pending => c.pending += 1,
            Stat::Web | Stat::Arweave => c.external += 1,
            Stat::Onchain if w.paths.is_empty() => c.onchain += 1,
            _ if s.snap.ready(w) => c.pinned += 1,
            _ => c.pending += 1,
        }
    }

    for src in s.lib.sources.iter().filter(|src| !src.account) {
        let addr = &src.address;
        let Some(pins) = s.lib.manual.get(addr) else {
            continue;
        };
        if !term.is_empty() && !src.title.to_lowercase().contains(term) && !addr.contains(term) {
            continue;
        }
        activity.has_rows = true;
        let c = counts.remove(addr.as_str()).unwrap_or_default();
        let mut info = col().key("details").min_w(0.).grow(1.).gap(4.).child(
            p.label(&src.title, 16., 600., p.fg)
                .w_full()
                .truncate()
                .help(format!("{} · {addr}", src.title)),
        );
        let mut controls = row().key("actions").center_y().gap(8.);
        let status = if let Some(sync) = &pins.sync {
            let running = s.pins.running(addr);
            if !running && !sync.paused && (!sync.error.is_empty() || c.unavailable > 0) {
                let a = addr.clone();
                controls = controls.child(
                    btn(p, &format!("retry-{addr}"), "Retry", move |s, _| {
                        s.retry_collection(&a)
                    })
                    .label(format!("Retry {} · {}", src.title, short(addr))),
                );
            }
            controls = controls.child(toggle(p, addr, sync.paused).label(format!(
                "{} sync for {} · {}",
                if sync.paused { "Resume" } else { "Pause" },
                src.title,
                short(addr)
            )));
            if running {
                s.pins.progress.clone()
            } else if sync.paused {
                "Sync paused".into()
            } else if !sync.error.is_empty() {
                format!("Scan interrupted · {}", sync.error)
            } else if sync.checked_at == 0 {
                "Waiting to scan…".into()
            } else {
                let mut status =
                    format!("{} · {} discovered", checked(sync), sync.discovered.len());
                if !sync.coverage.is_empty() {
                    status.push_str(" · ");
                    status.push_str(&sync.coverage);
                }
                status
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
            info = info.child(caption(&summary, p).key("summary"))
        }
        let a = addr.clone();
        controls = controls.child(
            btn(p, &format!("manage-{addr}"), "Manage", move |s, _| {
                s.manage_pins(&a)
            })
            .label(format!("Manage pins for {} · {}", src.title, short(addr))),
        );
        let mut r = row().w_full().gap(16.).center_y();
        if !c.cover.is_empty() {
            r = r.child(thumb(s, p, c.cover, 64., true).key("cover"))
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
    (list, activity)
}

pub(super) fn token_review(s: &State, p: Style) -> Option<El> {
    let review = &s.review;
    let src = review.source.as_ref()?;
    review.token_input.as_ref()?;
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
                            edit_tokens(s);
                        },
                    ))
                    .child(primary(p, "import", &format!("Pin {count}"), |s, _| {
                        s.accept()
                    })),
            ),
    )
}

pub(super) fn edit_tokens(s: &mut State) {
    if let (Some(src), Some(ids)) = (&s.review.source, &s.review.token_input) {
        s.input = TextEdit::new(&src.address);
        s.ids = TextEdit::new(ids);
        s.review = Default::default();
        s.notice.clear();
        s.field_error = None;
        s.panel = Panel::Contract;
    }
}
