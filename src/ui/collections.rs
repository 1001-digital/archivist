use super::*;

pub(super) fn account_form(s: &State, p: Style, key: &str) -> El {
    col()
        .w_full()
        .center()
        .gap(13.)
        .child(
            row()
                .w_full()
                .center_y()
                .gap(10.)
                .child(el().grow(1.).min_w(0.).child(field(
                    p,
                    &s.input,
                    key,
                    "Ethereum address or ENS name",
                    |s| &mut s.input,
                    |s, _| s.import_account(),
                )))
                .child(primary(p, "browse", "Browse", |s, _| s.import_account()).h(44.)),
        )
        .child(label(
            "Read-only   ·   Archivist pins IPFS files on this computer",
            13.,
            400.,
            p.muted,
        ))
}

fn welcome(s: &State, p: Style) -> El {
    let mut hero = col()
        .w(482.)
        .center()
        .child(s.icons.get("mark").map_or_else(el, |image| {
            el().size(128., 96.)
                .pixels_fit(image.pixels(), SurfaceFit::Fit)
        }))
        .child(el().h(20.))
        .child(label("Archivist", 32., 560., p.fg))
        .child(el().h(9.))
        .child(label(
            "Browse the art in any Ethereum account.",
            16.,
            400.,
            p.muted,
        ))
        .child(el().h(30.));
    if s.importing {
        hero = hero.child(label("Finding collections…", 15., 500., p.fg));
    } else {
        hero = hero.child(account_form(s, p, "owner"));
    }
    col()
        .grow(1.)
        .min_h(0.)
        .w_full()
        .center()
        .child(hero)
        .child(el().h(44.))
}

pub(super) fn accounts(s: &State, p: Style) -> El {
    let account = s.active_source();
    let name = account.map_or_else(|| "All accounts".into(), |src| short(&src.title));
    let mut r = row().center_y().gap(8.).child(
        press(p, "sources", "Choose account", open(Panel::Sources))
            .h(34.)
            .child(label(name, 15., 540., p.fg))
            .child(icon(s, "chevron-down", 14., p.muted)),
    );
    if let Some(src) = account.cloned()
        && s.scan.is_none()
    {
        r = r.child(
            row()
                .center_y()
                .child(
                    glyph(
                        s,
                        p,
                        "refresh-cw",
                        "refresh-account",
                        "Refresh account",
                        move |s, _| s.refresh(src.clone()),
                    )
                    .help("Refresh account · Reuse saved artwork".to_owned()),
                )
                .child(
                    press(
                        p,
                        "refresh-options",
                        "Refresh options",
                        open(Panel::Refresh),
                    )
                    .help("Refresh options".to_owned())
                    .size(22., 34.)
                    .center()
                    .child(icon(s, "chevron-down", 14., p.muted)),
                ),
        );
    }
    r
}

pub(super) fn is_welcome(s: &State) -> bool {
    s.lib.sources.is_empty()
        && s.lib.items.iter().all(|e| e.work.token.is_none())
        && s.lib.removed.is_empty()
}

pub(super) fn grid(s: &State, p: Style, width: f32) -> (El, String) {
    if is_welcome(s) {
        return (welcome(s, p), String::new());
    }
    let groups = s.collections();
    let total = groups.len();
    let works = groups.iter().map(|g| g.count).sum::<usize>();
    let page = s.collection_page.min(total.saturating_sub(1) / 60);
    let (pad, n, size) = dimensions(width);
    let hidden = s.lib.hidden.len() + s.lib.removed.len();
    let mut body = col()
        .w_full()
        .grow(1.)
        .min_h(0.)
        .px(pad)
        .child(el().h(14.))
        .child(
            row()
                .h(48.)
                .w_full()
                .center_y()
                .child(accounts(s, p))
                .child(gap())
                .child(
                    press(p, "filter", "Manage collections", open(Panel::Filter))
                        .h(34.)
                        .px(8.)
                        .child(icon(s, "sliders-horizontal", 15., p.muted))
                        .child(label(
                            if hidden == 0 {
                                "Manage".to_owned()
                            } else {
                                format!("Manage ({hidden})")
                            },
                            14.,
                            450.,
                            p.muted,
                        )),
                ),
        )
        .child(el().h(10.));
    let summary = format!(
        "{}    ·    {}",
        count(total, "collection"),
        count(works, "artwork")
    );
    if total == 0 {
        let title = if s.importing {
            "Finding collections…"
        } else if !s.query.text.is_empty() {
            "No matching collections"
        } else {
            "No visible collections"
        };
        return (
            body.child(
                col()
                    .grow(1.)
                    .w_full()
                    .center()
                    .gap(12.)
                    .child(label(title, 20., 500., p.fg))
                    .child(if !s.query.text.is_empty() {
                        btn(p, "clear", "Clear search", |s, _| {
                            s.query.clear();
                            s.load_thumbs()
                        })
                    } else if hidden != 0 {
                        btn(p, "restore", "Manage collections", open(Panel::Filter))
                    } else {
                        btn(p, "choose", "Choose account", open(Panel::Sources))
                    }),
            ),
            summary,
        );
    }
    let mut grid = scroll("collections-grid").gap(27.);
    for chunk in groups.chunks(60).nth(page).unwrap().chunks(n) {
        let mut line = row().w_full().gap(30.);
        for g in chunk {
            let contract = g.contract.to_owned();
            let action = contract.clone();
            let title = if crate::chain::address(g.name) {
                short(g.name)
            } else {
                g.name.to_owned()
            };
            let button = |key: String, part: El| {
                let contract = contract.clone();
                el().key(key)
                    .role("button")
                    .label(&title)
                    .focusable(true)
                    .on_press(move |s: &mut State| s.open_collection(&contract))
                    .child(part)
            };
            let name = col()
                .w_full()
                .gap(3.)
                .child(label(&title, 15., 540., p.fg).w_full().truncate())
                .child(label(count(g.count, "artwork"), 13., 400., p.muted));
            line = line.child(
                col()
                    .w(size)
                    .gap(10.)
                    .child(button(
                        format!("cover-{contract}"),
                        thumb(s, p, g.cover, size, true),
                    ))
                    .child(
                        row()
                            .center_y()
                            .w_full()
                            .child(button(format!("name-{contract}"), name).grow(1.).min_w(0.))
                            .child(glyph(
                                s,
                                p,
                                "ellipsis",
                                &format!("more-{contract}"),
                                "Collection options",
                                move |s, tx| {
                                    s.action_contract = action.clone();
                                    s.show(Panel::Collection, tx)
                                },
                            )),
                    ),
            );
        }
        grid = grid.child(line);
    }
    body = body.child(paginated(grid, p, page, total, 60, |s, i| {
        s.collection_page = i
    }));
    (body, summary)
}

pub(super) fn count(n: usize, noun: &str) -> String {
    format!("{n} {noun}{}", if n == 1 { "" } else { "s" })
}

pub(super) fn dimensions(width: f32) -> (f32, usize, f32) {
    let content = (width - 70.).min((width * 0.73).clamp(560., 1350.));
    let n = ((content + 30.) / 250.).floor().max(2.) as usize;
    let size = ((content - 30. * (n - 1) as f32) / n as f32).floor();
    ((width - content) * 0.5, n, size)
}
