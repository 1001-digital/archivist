use super::*;

pub(super) fn account_form(s: &State, p: Style, key: &str) -> El {
    let privacy = if s.lib.settings.rpc.is_empty() {
        "EVM.NOW receives account lookups directly. Archivist relays RPC calls to EVM.NOW, with PublicNode as a fallback."
    } else {
        "EVM.NOW and your RPC provider receive address lookups."
    };
    col()
        .w_full()
        .gap(10.)
        .child(field(
            s,
            p,
            &s.input,
            key,
            "0x… or name.eth",
            |s| &mut s.input,
            |s, _| s.import_account(),
        ))
        .child(
            p.label(
                "No wallet connection needed. Archivist saves IPFS artwork locally.",
                13.,
                400.,
                p.muted,
            )
            .wrap()
            .w_full(),
        )
        .child(p.label(privacy, 13., 400., p.muted).wrap().w_full())
}

fn welcome(s: &State, p: Style) -> El {
    let large = p.k.text_scale() > 1.3;
    let hero = col()
        .w(if large { 620. } else { 488. })
        .center()
        .child(s.icons.get("mark").map_or_else(el, |image| {
            el().size(128., if large { 64. } else { 128. })
                .pixels_fit(image.pixels(), SurfaceFit::Fit)
        }))
        .child(el().h(if large { 8. } else { 18. }))
        .child(s.icons.get("wordmark").map_or_else(
            || p.label("Archivist", 32., 600., p.fg),
            |wordmark| {
                el().size(243., 48.)
                    .role("img")
                    .label("Archivist")
                    .pixels_fit(wordmark.pixels(), SurfaceFit::Fit)
                    .pixels_tint(if p.k.dark {
                        p.fg
                    } else {
                        Color::srgb(0x181a30)
                    })
            },
        ))
        .child(el().h(if large { 12. } else { 20. }))
        .child(p.label("Browse art from any Ethereum account.", 16., 400., p.muted))
        .child(el().h(if large { 16. } else { 38. }));
    let hero = hero.child(account_form(s, p, "owner"));
    col()
        .grow(1.)
        .min_h(0.)
        .w_full()
        .child(
            col().w_full().grow(1.).min_h(0.).center().child(
                col()
                    .shrink()
                    .min_h(0.)
                    .scroll(ScrollSpec {
                        stick_bottom: false,
                    })
                    .py(6.)
                    .px(3.)
                    .child(hero),
            ),
        )
        .child(rpc_settings(s, p).pb(12.))
}

pub(super) fn accounts(s: &State, p: Style) -> El {
    let account = s.active_source();
    if let Some(sync) = &s.initial_sync
        && matches!(sync.stage, crate::app::SyncStage::Finding)
    {
        return p
            .label(short(&sync.title), 16., 600., p.fg)
            .help(sync.title.clone())
            .truncate()
            .min_w(0.)
            .shrink();
    }
    let name = if s.lib.active_account == crate::library::PINNED {
        "All pinned artworks".into()
    } else if let Some(addr) = s.lib.active_account.strip_prefix("pin:") {
        s.lib
            .sources
            .iter()
            .find(|src| !src.account && src.address == addr)
            .map_or_else(|| short(addr), |src| short(&src.title))
    } else {
        account.map_or_else(|| "All sources".into(), |src| short(&src.title))
    };
    let mut r = row().center_y().gap(8.).min_w(0.).shrink().child(
        press(
            p,
            "sources",
            format!("Choose source · {name}"),
            open(Panel::Sources),
        )
        .min_h(34.)
        .shrink()
        .min_w(0.)
        .gap(8.)
        .help("Switch wallets and pinned artwork")
        .child(
            p.label(&name, 16., 600., p.fg)
                .truncate()
                .min_w(0.)
                .shrink(),
        )
        .child(icon(s, "chevron-down", 15., p.muted)),
    );
    if account.is_some() {
        r = r.child(
            glyph(
                s,
                p,
                "refresh-cw",
                "refresh-account",
                "Refresh options",
                open(Panel::Refresh),
            )
            .disabled(s.scan.is_some()),
        );
    }
    r
}

pub(super) fn is_welcome(s: &State) -> bool {
    s.initial_sync.is_none()
        && s.lib.sources.is_empty()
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
    let (pad, n, size) = dimensions(p, width);
    let hidden = s.lib.hidden.len() + s.lib.removed.len();
    let mut body = col().w_full().grow(1.).min_h(0.).px(pad).child(
        row()
            .w_full()
            .h(72.)
            .center_y()
            .child(accounts(s, p))
            .child(gap())
            .child(
                press(p, "filter", "Manage collections", open(Panel::Filter))
                    .min_h(34.)
                    .child(icon(s, "sliders-horizontal", 15., p.muted))
                    .child(p.label(
                        if hidden == 0 {
                            "Manage".to_owned()
                        } else {
                            format!("Manage ({hidden})")
                        },
                        14.,
                        500.,
                        p.fg,
                    )),
            ),
    );
    let summary = format!(
        "{}    ·    {}",
        count(total, "collection"),
        count(works, "artwork")
    );
    if total == 0 {
        if s.initial_sync.is_some() && s.query.text.is_empty() && hidden == 0 {
            return (
                body.child(
                    col()
                        .w_full()
                        .center()
                        .grow(1.)
                        .gap(12.)
                        .child(s.icons.get("mark").map_or_else(el, |mark| {
                            el().size(64., 64.)
                                .pixels_fit(mark.pixels(), SurfaceFit::Fit)
                        }))
                        .child(p.label("Finding collections…", 22., 600., p.fg))
                        .child(
                            p.label(
                                "Your collections will appear here as Archivist finds them.",
                                14.,
                                400.,
                                p.muted,
                            )
                            .wrap()
                            .w_full()
                            .align(Align::Center),
                        )
                        .child(el().h(48.)),
                ),
                String::new(),
            );
        }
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
                    .child(p.label(title, 20., 500., p.fg))
                    .child(if !s.query.text.is_empty() {
                        p.label(
                            "Try a different collection name or address.",
                            14.,
                            400.,
                            p.muted,
                        )
                    } else if hidden != 0 {
                        navigation(s, p, "restore", "Manage collections", open(Panel::Filter))
                    } else {
                        navigation(s, p, "choose", "Choose source", open(Panel::Sources))
                    }),
            ),
            summary,
        );
    }
    let mut grid = scroll("collections-grid").gap(24.);
    for chunk in groups.chunks(60).nth(page).unwrap().chunks(n) {
        let mut line = row().w_full().gap(24.);
        for g in chunk {
            let contract = g.contract.to_owned();
            let action = contract.clone();
            let title = if crate::chain::address(g.name) {
                short(g.name)
            } else {
                g.name.to_owned()
            };
            let count = count(g.count, "artwork");
            let options = glyph(
                s,
                p,
                "ellipsis",
                &format!("more-{contract}"),
                &format!("Options for {title}"),
                move |s, tx| {
                    s.action_contract = action.clone();
                    s.show(Panel::Collection, tx)
                },
            );
            let button = col()
                .key(format!("cover-{contract}"))
                .w(size)
                .gap(8.)
                .role("button")
                .label(format!("{title} · {count}"))
                .focusable(true)
                .focus_ring(2., 2., p.k.c.border_focus)
                .on_press(move |s: &mut State| s.open_collection(&contract))
                .press_on_return()
                .child(
                    if s.initial_sync.is_some()
                        && !s.images.contains_key(g.cover)
                        && let Some(mark) = s.icons.get("mark")
                    {
                        el().size(size, size)
                            .fill(p.soft)
                            .radius(4.)
                            .center()
                            .child(
                                el().size(32., 32.)
                                    .opacity(0.24)
                                    .pixels_fit(mark.pixels(), SurfaceFit::Fit),
                            )
                    } else {
                        thumb(s, p, g.cover, size, true)
                    },
                )
                .child(
                    col()
                        .w_full()
                        .pr(44.)
                        .gap(3.)
                        .child(
                            p.label(&title, 15., 500., p.fg)
                                .w_full()
                                .truncate()
                                .help(title),
                        )
                        .child(p.label(count, 13., 400., p.muted)),
                );
            line = line.child(
                col()
                    .w(size)
                    .child(button)
                    .child(options.absolute(size - p.icon_size(), size + 8.)),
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

pub(super) fn dimensions(p: Style, width: f32) -> (f32, usize, f32) {
    let content = (width - 2. * (0.125 * width).max(40.))
        .clamp(576., 1280.)
        .max(p.k.text_size(332.))
        .min(width - 48.);
    let n = (((content + 24.) / 244.) as usize).max(2);
    let size = ((content - 24. * (n - 1) as f32) / n as f32).floor();
    ((width - (size + 24.) * n as f32 + 24.) / 2., n, size)
}
