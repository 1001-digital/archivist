use crate::{
    app::{Panel, RetryScope, Stat, State, Tab},
    chain::Work,
    kubo::File,
};
use rune::*;
use std::collections::{HashMap, HashSet};
mod collections;
mod dialogs;
mod stats;

pub const TITLEBAR_HEIGHT: f32 = 62.;
const STATUS_HEIGHT: f32 = 43.;

#[derive(Clone, Copy)]
struct Style {
    bg: Color,
    fg: Color,
    muted: Color,
    line: Color,
    soft: Color,
    green: Color,
    red: Color,
}
fn style(s: &State, cx: &Cx<State>) -> Style {
    let dark = match s.lib.settings.theme {
        1 => false,
        2 => true,
        _ => cx.system_dark(),
    };
    let c = |a, b| Color::srgb(if dark { b } else { a });
    Style {
        bg: c(0xfcfcfa, 0x181918),
        fg: c(0x222320, 0xf1f1ed),
        muted: c(0x686963, 0xacada7),
        line: c(0xe8e8e4, 0x343533),
        soft: c(0xf0f0ec, 0x282926),
        green: c(0x348765, 0x68c89f),
        red: c(0xab4334, 0xff9a87),
    }
}
fn label(t: impl Into<String>, size: f32, weight: f32, c: Color) -> El {
    text(t.into())
        .font(
            TextStyle::new(size, weight)
                .lh(size + 5.)
                .tracking(-size * 0.012),
        )
        .color(c)
}
fn gap() -> El {
    el().grow(1.)
}
fn rule(p: Style) -> El {
    el().w_full().h(1.).fill(p.line)
}
pub(crate) fn short(s: &str) -> String {
    if s.chars().count() > 23 {
        format!(
            "{}…{}",
            s.chars().take(8).collect::<String>(),
            s.chars().skip(s.chars().count() - 6).collect::<String>()
        )
    } else {
        s.into()
    }
}
fn bytes(v: u64) -> String {
    if v == 0 {
        return "—".into();
    }
    let mut size = v as f64;
    let mut u = "B";
    for unit in ["KB", "MB", "GB", "TB"] {
        if size < 1000. {
            break;
        }
        size /= 1000.;
        u = unit
    }
    format!("{size:.1} {u}")
}
fn date(t: i64) -> String {
    chrono::DateTime::from_timestamp(t, 0)
        .map(|d| d.format("%b %-d, %Y").to_string())
        .unwrap_or_default()
}
fn icon(s: &State, key: &str, size: f32, c: Color) -> El {
    let e = el().size(size, size);
    if let Some(i) = s.icons.get(key) {
        e.pixels(i.pixels()).pixels_tint(c)
    } else {
        e
    }
}
type Action = fn(&mut State, &mut Tx);
fn press(
    p: Style,
    key: impl Into<String>,
    desc: impl Into<String>,
    f: impl Fn(&mut State, &mut Tx) + 'static,
) -> El {
    row()
        .key(key.into())
        .label(desc.into())
        .role("button")
        .focusable(true)
        .radius(6.)
        .hover(p.soft)
        .press(p.line)
        .center_y()
        .gap(6.)
        .on_press(f)
}
fn btn(p: Style, key: &str, caption: &str, f: impl Fn(&mut State, &mut Tx) + 'static) -> El {
    press(p, key, caption, f)
        .px(11.)
        .h(34.)
        .center()
        .child(label(caption, 14., 500., p.fg))
}
fn primary(p: Style, key: &str, caption: &str, f: impl Fn(&mut State, &mut Tx) + 'static) -> El {
    press(p, key, caption, f)
        .px(17.)
        .h(37.)
        .center()
        .fill(p.fg)
        .hover(p.fg.alpha(0.86))
        .press(p.fg.alpha(0.7))
        .child(label(caption, 14., 540., p.bg))
}
fn glyph(
    s: &State,
    p: Style,
    name: &str,
    key: &str,
    hint: &str,
    f: impl Fn(&mut State, &mut Tx) + 'static,
) -> El {
    press(p, key, hint, f)
        .size(34., 34.)
        .center()
        .help(hint.to_owned())
        .child(icon(s, name, 17., p.fg))
}
fn open(which: Panel) -> impl Fn(&mut State, &mut Tx) {
    move |s, tx| s.show(which, tx)
}
fn field(
    p: Style,
    model: &TextEdit,
    key: &str,
    hint: &str,
    edit: fn(&mut State) -> &mut TextEdit,
    on_enter: Action,
) -> El {
    row()
        .w_full()
        .h(44.)
        .center_y()
        .px(13.)
        .border(1., p.line)
        .radius(7.)
        .child(
            text_input(model, TextStyle::new(14., 400.))
                .key(key.to_owned())
                .label(hint.to_owned())
                .single_line()
                .placeholder(hint.to_owned(), p.muted)
                .color(p.fg)
                .grow(1.)
                .min_w(0.)
                .on_edit(edit)
                .on_submit(on_enter),
        )
}
fn scroll(key: &str) -> El {
    col()
        .key(key.to_owned())
        .w_full()
        .grow(1.)
        .min_h(0.)
        .scroll(ScrollSpec {
            stick_bottom: false,
        })
}
fn header(s: &State, p: Style) -> El {
    let mut bar = row()
        .h(TITLEBAR_HEIGHT - 1.) // The divider occupies the last point.
        .w_full()
        .window_drag()
        .center_y()
        .px(17.)
        .child(el().w(126.))
        .child(gap());
    // Reserve room for the active weight so selecting a tab never shifts its neighbours.
    for (name, t, width) in [
        ("Collections", Tab::Collections, 94.),
        ("Gallery", Tab::Gallery, 68.),
        ("Files", Tab::Files, 52.),
        ("Activity", Tab::Activity, 72.),
        ("Stats", Tab::Stats, 52.),
    ] {
        let selected = t == s.tab;
        bar = bar.child(
            col()
                .px(9.)
                .center()
                .gap(11.)
                .child(el().h(2.))
                .child(
                    press(p, name, name, move |s, _| {
                        if t == Tab::Gallery {
                            s.filter.clear();
                            s.clear_stat();
                            s.page = 0;
                        }
                        s.goto(t)
                    })
                    .size(width, 34.)
                    .center()
                    .child(label(
                        name,
                        14.,
                        if selected { 550. } else { 400. },
                        if selected { p.fg } else { p.muted },
                    )),
                )
                .child(
                    el().h(2.)
                        .w(match t {
                            Tab::Files => 30.,
                            Tab::Stats => 34.,
                            Tab::Collections => 74.,
                            _ => 49.,
                        })
                        .fill(if selected { p.fg } else { p.bg }),
                ),
        )
    }
    bar.child(gap()).child(
        row()
            .w(126.)
            .center_y()
            .gap(6.)
            .child(gap())
            .child(glyph(
                s,
                p,
                "search",
                "search",
                "Search library",
                open(Panel::Search),
            ))
            .child(glyph(
                s,
                p,
                "plus",
                "add-account",
                "Add account",
                open(Panel::Account),
            ))
            .child(glyph(
                s,
                p,
                "ellipsis",
                "settings",
                "Settings and nodes",
                open(Panel::Settings),
            )),
    )
}
fn footer(s: &State, p: Style, summary: String) -> El {
    let active = s.node.is_some() || (s.headless && !s.snap.pins.is_empty());
    row()
        .w_full()
        .h(STATUS_HEIGHT)
        .center_y()
        .px(17.)
        .gap(8.)
        .child(
            press(p, "node", "Node status", open(Panel::Settings))
                .px(6.)
                .h(30.)
                .child(
                    el().size(7., 7.)
                        .radius(4.)
                        .fill(if active { p.green } else { p.muted }),
                )
                .child(label(
                    if !active {
                        if s.notice.is_empty() {
                            "Starting node…"
                        } else {
                            "Offline"
                        }
                    } else if s.snap.nodes.iter().any(|v| v.contains("offline")) {
                        "Sync pending"
                    } else {
                        "Online"
                    },
                    12.,
                    450.,
                    p.muted,
                )),
        )
        .child(if s.query.text.is_empty() {
            el()
        } else {
            btn(
                p,
                "clear-filter",
                &format!("{}  ×", short(&s.query.text)),
                |s, _| {
                    s.query.clear();
                    s.page = 0;
                    s.collection_page = 0;
                    s.stats_page = 0;
                    s.file_page = 0;
                    s.jobs_page = 0;
                    s.load_thumbs()
                },
            )
        })
        .child(gap())
        .child(if s.importing {
            row()
                .center_y()
                .gap(8.)
                .child(label(&s.progress, 12., 450., p.fg).truncate())
                .child(btn(p, "stop", "Stop", |s, _| s.cancel_scan()))
        } else {
            label(summary, 12., 400., p.muted).truncate()
        })
}
fn empty(s: &State, p: Style, title: &str, body: &str) -> El {
    col()
        .grow(1.)
        .w_full()
        .center()
        .gap(13.)
        .child(icon(s, "box", 34., p.muted))
        .child(label(title, 22., 550., p.fg))
        .child(label(body, 14., 400., p.muted))
        .child(el().h(5.))
        .child(primary(p, "start-pin", "Pin", open(Panel::Pin)))
}
fn thumb(s: &State, p: Style, k: &str, size: f32, fill: bool) -> El {
    let b = el()
        .size(size, size)
        .center()
        .radius(3.)
        .fill(p.soft)
        .border(1., p.fg.alpha(0.10));
    if let Some(thumb) = s.images.get(k) {
        let img = &thumb.image;
        if let Some(grid) = thumb.grid {
            let [w, h] = crate::thumbnail::pixel_size(grid, size);
            return b.child(el().size(w, h).pixels_fit(img.pixels(), SurfaceFit::Fit));
        }
        // Preserve the full strip when a square crop would discard most of it.
        let strip = img
            .size()
            .is_some_and(|[w, h]| w.max(h) > w.min(h).saturating_mul(2));
        b.pixels_fit(
            img.pixels(),
            if fill && !strip {
                SurfaceFit::Fill
            } else {
                SurfaceFit::Fit
            },
        )
    } else {
        let icon_name = if s.snap.files.get(k).is_some_and(File::html) {
            "play"
        } else {
            "images"
        };
        b.child(icon(s, icon_name, size.clamp(16., 32.) * 0.75, p.muted))
    }
}
fn paginated(
    list: El,
    p: Style,
    page: usize,
    len: usize,
    limit: usize,
    set_page: fn(&mut State, usize),
) -> El {
    if len <= limit {
        return list;
    }
    let key = list.key_ref().expect("Paginated lists need a scroll key");
    let button = |action: &str, title: &str, target| {
        let scroll_key = key.to_owned();
        btn(p, &format!("{key}-{action}"), title, move |s, tx| {
            set_page(s, target);
            tx.scroll_to_instant(&scroll_key, 0., 0.);
            s.load_thumbs();
        })
    };
    let mut r = row().center().w_full().gap(12.).h(44.);
    if page > 0 {
        r = r.child(button("previous", "Previous", page - 1))
    }
    r = r.child(label(
        format!("{} / {}", page + 1, len.div_ceil(limit)),
        13.,
        400.,
        p.muted,
    ));
    if (page + 1) * limit < len {
        r = r.child(button("next", "Next", page + 1))
    }
    list.child(r)
}
fn files(s: &State, p: Style, width: f32) -> (El, String) {
    let mut files = if let Some((_, list)) = s.folders.last() {
        list.iter().map(|f| (f.clone(), false)).collect()
    } else {
        s.snap.visible(&s.lib)
    };
    files.sort_by_cached_key(|(f, _)| (!f.dir, f.name.to_lowercase()));
    let term = s.query.text.to_lowercase();
    files.retain(|(f, _)| {
        f.name.to_lowercase().contains(&term) || f.cid.to_lowercase().contains(&term)
    });
    if s.reverse {
        files.reverse()
    }
    let total = files.len();
    let noun = if total == 1 { "item" } else { "items" };
    let summary = format!("{total} {noun}    ·    {} stored", bytes(s.snap.bytes));
    if total == 0 && s.folders.is_empty() && term.is_empty() {
        return (
            empty(
                s,
                p,
                "Your pinned files",
                "IPFS files from your collections appear here.",
            ),
            summary,
        );
    }
    let mut body = col()
        .grow(1.)
        .min_h(0.)
        .w_full()
        .px((width * 0.076).clamp(22., 132.))
        .gap(4.)
        .child(el().h(20.));
    if let Some((folder, _)) = s.folders.last() {
        body = body.child(
            press(p, "up", "Parent folder", |s, _| {
                s.folders.pop();
                s.file_page = 0
            })
            .h(32.)
            .child(icon(s, "chevron-left", 14., p.muted))
            .child(label(&folder.name, 13., 500., p.fg)),
        )
    }
    body = body.child(
        row()
            .h(46.)
            .center_y()
            .w_full()
            .child(
                press(p, "sort-files", "Reverse order", |s, _| {
                    s.reverse = !s.reverse;
                    s.load_thumbs()
                })
                .h(32.)
                .child(label("Name", 13., 500., p.muted))
                .child(icon(s, "chevron-down", 14., p.muted)),
            )
            .child(gap())
            .child(label("Content ID", 13., 500., p.muted).w(185.))
            .child(label("Size", 13., 500., p.muted).w(112.))
            .child(label("Added", 13., 500., p.muted).w(82.))
            .child(glyph(
                s,
                p,
                "plus",
                "pin",
                "Pin a file or contract",
                open(Panel::Pin),
            )),
    );
    let mut entries = HashMap::new();
    for e in &s.lib.items {
        for path in &e.work.paths {
            if let Some(f) = s.snap.files.get(path) {
                entries.insert(&f.cid, e);
            }
        }
    }
    let page = s.file_page.min(total.saturating_sub(1) / 100);
    let mut list = scroll("files-list");
    for (i, (f, _)) in files.into_iter().skip(page * 100).take(100).enumerate() {
        let entry = entries.get(&f.cid);
        let img = if f.dir {
            el().size(34., 34.)
                .center()
                .child(icon(s, "folder", 23., p.muted))
        } else if f.json() || f.html() {
            el().size(34., 34.).center().child(icon(
                s,
                if f.json() { "file-text" } else { "play" },
                20.,
                p.muted,
            ))
        } else if let Some(e) = entry
            && s.images.contains_key(&e.work.image)
        {
            thumb(s, p, &e.work.image, 34., true)
        } else {
            el().size(34., 34.)
                .center()
                .child(icon(s, "file", 21., p.muted))
        };
        let when = entry
            .map(|e| date(e.when))
            .unwrap_or_else(|| "Local".into());
        let target = f.clone();
        let name = if f.name == f.cid {
            short(&f.name)
        } else {
            f.name.clone()
        };
        let mut r = press(p, format!("file-{i}"), &name, move |s, _| {
            s.open_file(target.clone())
        })
        .w_full()
        .h(65.)
        .gap(0.)
        .child(img)
        .child(el().w(16.))
        .child(label(name, 14., 500., p.fg).truncate().grow(1.).min_w(0.));
        if entry.is_some_and(|e| !s.snap.ready(&e.work)) {
            r = r.child(icon(s, "refresh-cw", 13., p.muted))
        }
        list = list.child(rule(p)).child(
            r.child(el().w(12.))
                .child(label(short(&f.cid), 13., 400., p.muted).w(185.))
                .child(label(bytes(f.size), 14., 400., p.muted).w(112.))
                .child(label(when, 13., 400., p.muted).w(116.)),
        );
    }
    if total == 0 {
        list = list.child(label("No matching files", 14., 400., p.muted))
    }
    (
        body.child(paginated(list, p, page, total, 100, |s, i| s.file_page = i)),
        summary,
    )
}
fn broken(w: &Work) -> bool {
    w.token.is_some() && w.media().is_empty() && Stat::classify(w) == Stat::Broken
}

fn retry_all(s: &State, p: Style, count: usize) -> El {
    let action = if s.broken_reason.is_some() {
        "Retry group"
    } else {
        "Retry all broken"
    };
    btn(p, "retry-broken", &format!("{action} ({count})"), |s, _| {
        s.retry_broken(RetryScope::Visible)
    })
    .fill(p.soft)
    .hover(p.line)
}

fn gallery(s: &State, p: Style, width: f32) -> (El, String) {
    let works = s.gallery();
    let total = works.len();
    let summary = if total == 1 {
        "1 artwork".into()
    } else {
        format!("{total} artworks")
    };
    let (pad, n, size) = collections::dimensions(width);
    let page = s.page.min(total.saturating_sub(1) / 60);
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
                .child(if let Some(stat) = s.stat {
                    let title = if s.filter.is_empty() {
                        stat.title().to_string()
                    } else {
                        format!("{}  ·  {}", stat.title(), s.lib.name(&s.filter))
                    };
                    row()
                        .center_y()
                        .grow(1.)
                        .min_w(0.)
                        .gap(8.)
                        .child(
                            press(p, "to-stats", "Back to Stats", |s, _| s.goto(Tab::Stats))
                                .h(34.)
                                .child(icon(s, "chevron-left", 15., p.muted))
                                .child(label("Stats", 14., 450., p.muted)),
                        )
                        .child(label(title, 15., 550., p.fg).truncate().min_w(0.).shrink())
                        .child(btn(p, "clear-stat", "Clear", |s, _| {
                            s.clear_stat();
                            s.page = 0;
                            s.load_thumbs();
                        }))
                } else if s.filter.is_empty() {
                    collections::accounts(s, p)
                } else {
                    row()
                        .center_y()
                        .grow(1.)
                        .min_w(0.)
                        .gap(6.)
                        .child(
                            press(p, "to-collections", "Back to collections", |s, _| {
                                s.goto(Tab::Collections)
                            })
                            .h(34.)
                            .child(icon(s, "chevron-left", 15., p.muted))
                            .child(label(
                                "Collections",
                                14.,
                                450.,
                                p.muted,
                            )),
                        )
                        .child(
                            label(s.lib.name(&s.filter), 15., 550., p.fg)
                                .truncate()
                                .min_w(0.)
                                .shrink(),
                        )
                        .child(glyph(
                            s,
                            p,
                            "ellipsis",
                            "options",
                            "Collection options",
                            |s, tx| {
                                s.action_contract = s.filter.clone();
                                s.show(Panel::Collection, tx)
                            },
                        ))
                })
                .child(if s.stat.is_some() { el().w(8.) } else { gap() })
                .child(
                    if s.stat == Some(Stat::Broken) && total > 0 && s.scan.is_none() {
                        retry_all(s, p, total)
                    } else {
                        el().key("no-bulk-retry")
                    },
                )
                .child(el().w(10.))
                .child(
                    press(p, "gallery-sort", "Change sort order", |s, _| {
                        s.reverse = !s.reverse;
                        s.load_thumbs()
                    })
                    .h(32.)
                    .child(label(
                        if s.reverse {
                            "Oldest first"
                        } else {
                            "Recently added"
                        },
                        14.,
                        400.,
                        p.muted,
                    ))
                    .child(icon(s, "chevron-down", 14., p.muted)),
                ),
        )
        .child(el().h(10.));
    if let Some(reason) = &s.broken_reason {
        body = body
            .child(label(reason, 14., 450., p.muted).wrap().w_full())
            .child(el().h(16.));
    }
    let mut grid = scroll("gallery-grid").gap(27.);
    for chunk in works
        .iter()
        .skip(60 * page)
        .take(60)
        .collect::<Vec<_>>()
        .chunks(n)
    {
        let mut line = row()
            .key(format!("gallery-row-{}", chunk[0].0))
            .w_full()
            .gap(30.);
        for &&(i, e) in chunk {
            let w = &e.work;
            let title = gallery_title(w);
            let failed = broken(w);
            let mut card = col().key(format!("card-{i}")).w(size).gap(11.).child(
                col()
                    .key(format!("art-{i}"))
                    .w(size)
                    .gap(11.)
                    .role("button")
                    .label(&title)
                    .focusable(true)
                    .on_press(move |s: &mut State| s.open_art(i))
                    .child(if failed {
                        col()
                            .size(size, size)
                            .center()
                            .gap(9.)
                            .radius(4.)
                            .fill(p.soft)
                            .hover(p.line)
                            .child(label("Broken", 14., 550., p.red))
                            .child(label(w.issue_text(), 13., 400., p.fg).wrap().w(size - 36.))
                    } else {
                        thumb(s, p, w.preview(), size, true)
                    })
                    .child(
                        row()
                            .w_full()
                            .center_y()
                            .gap(6.)
                            .child(label(title, 14., 500., p.fg).grow(1.).min_w(0.).truncate())
                            .child(label(
                                if failed {
                                    ""
                                } else if w.media().is_empty() && s.importing {
                                    "Loading…"
                                } else {
                                    w.location()
                                },
                                12.,
                                400.,
                                p.muted,
                            )),
                    ),
            );
            if failed && s.scan.is_none() {
                card = card.child(
                    btn(
                        p,
                        &format!("retry-work-{i}"),
                        "Retry metadata",
                        move |s, _| s.retry_broken(RetryScope::Work(i)),
                    )
                    .fill(p.soft)
                    .hover(p.line),
                );
            }
            line = line.child(card);
        }
        grid = grid.child(line)
    }
    body = if total == 0 {
        body.child(
            col()
                .w_full()
                .grow(1.)
                .center()
                .gap(15.)
                .child(label(
                    if s.broken_reason.is_some() {
                        "No works left in this group"
                    } else if s.stat.is_some() {
                        "No matching artworks"
                    } else {
                        "No artwork here yet"
                    },
                    20.,
                    540.,
                    p.fg,
                ))
                .child(if s.stat.is_some() {
                    btn(p, "empty-stats", "Back to Stats", |s, _| s.goto(Tab::Stats))
                } else if s.query.text.is_empty() {
                    primary(p, "get-art", "Add account", open(Panel::Account))
                } else {
                    btn(p, "clear", "Clear search", |s, _| {
                        s.query.clear();
                        s.load_thumbs()
                    })
                }),
        )
    } else {
        body.child(paginated(grid, p, page, total, 60, |s, i| s.page = i))
    };
    (body, summary)
}
fn gallery_title(w: &Work) -> String {
    if w.token.is_none() && w.title == w.image {
        short(&w.title)
    } else {
        w.title.clone()
    }
}
fn media(s: &State, p: Style, w: &Work, z: f32) -> El {
    if let Some(v) = &s.player.viewer
        && (s.panel == Panel::None || s.pop_idx.is_some())
    {
        return v.element(z, z);
    }
    if let Some(img) = s.images.get(w.preview()) {
        return el()
            .size(z, z)
            .pixels_fit(img.image.pixels(), SurfaceFit::Fit);
    }
    el().size(z, z).center().fill(p.soft).child(
        label(
            if broken(w) {
                w.issue_text()
            } else if s.player.error.is_empty() {
                "Opening artwork…"
            } else {
                &s.player.error
            },
            14.,
            400.,
            p.muted,
        )
        .wrap()
        .w(z * 0.75),
    )
}
pub fn detached(s: &State, cx: &mut Cx<State>) -> El {
    let (a, b) = cx.window_size();
    let p = style(s, cx);
    let mut view = el().instant_changes().w_full().h_full().fill(p.bg).center();
    if let Some(e) = s.pop_idx.and_then(|i| s.lib.items.get(i)) {
        view = view.child(media(s, p, &e.work, a.min(b)))
    }
    view
}
fn art(s: &State, p: Style, i: usize, width: f32, height: f32) -> (El, String) {
    let e = &s.lib.items[i];
    let w = &e.work;
    let z = (width - 406.).min(height - 230.).clamp(270., 920.);
    let pad = ((width - z - 360.) / 2.).max(20.);
    let mut base = col()
        .grow(1.)
        .min_h(0.)
        .w_full()
        .px(pad)
        .child(el().h(12.))
        .child(
            row()
                .w_full()
                .center_y()
                .child(
                    press(p, "back", "Back to gallery", |s, _| s.goto(Tab::Gallery))
                        .h(36.)
                        .gap(3.)
                        .child(icon(s, "chevron-left", 13., p.muted))
                        .child(label("Back", 12., 400., p.muted)),
                )
                .child(gap())
                .child(glyph(
                    s,
                    p,
                    "chevron-left",
                    "previous-art",
                    "Previous artwork",
                    |s, _| s.step(false),
                ))
                .child(glyph(
                    s,
                    p,
                    "chevron-right",
                    "next-art",
                    "Next artwork",
                    |s, _| s.step(true),
                )),
        )
        .child(el().h(11.));
    let mut info = scroll("art-info").gap(12.);
    info = info.child(
        row()
            .w_full()
            .center_y()
            .child(
                label(gallery_title(w), 24., 530., p.fg)
                    .wrap()
                    .grow(1.)
                    .min_w(0.),
            )
            .child(glyph(
                s,
                p,
                "picture-in-picture-2",
                "pop",
                "Detach",
                |s, _| s.detach(),
            ))
            .child(glyph(
                s,
                p,
                "maximize-2",
                "fullscreen",
                "Fullscreen",
                |_, tx| tx.toggle_full_screen(),
            )),
    );
    if broken(w) && s.scan.is_none() && s.gallery().iter().any(|&(index, _)| index == i) {
        info = info.child(primary(
            p,
            "retry-current",
            "Retry metadata",
            move |s, _| s.retry_broken(RetryScope::Work(i)),
        ));
    }
    let line = |name: &str, value: El| {
        row()
            .w_full()
            .center_y()
            .h(24.)
            .child(label(name, 14., 400., p.muted).w(111.))
            .child(value)
    };
    if let Some(t) = &w.token {
        let url = t.url();
        info = info
            .child(label(format!("#{}", t.id), 15., 400., p.muted).truncate())
            .child(el().h(24.))
            .child(line(
                "Collection",
                label(&w.collection, 14., 450., p.fg)
                    .grow(1.)
                    .min_w(0.)
                    .truncate(),
            ))
            .child(line("Network", label("Ethereum", 14., 400., p.fg)))
            .child(line(
                "Artwork",
                label(
                    if s.still {
                        w.image_location()
                    } else {
                        w.location()
                    },
                    14.,
                    400.,
                    p.fg,
                ),
            ))
            .child(line(
                "Contract",
                press(p, "evm", "Open token on EVM.NOW", move |s, _| {
                    if let Err(e) = open::that(&url) {
                        s.notice = e.to_string()
                    }
                })
                .child(label(short(&t.contract), 14., 400., p.fg))
                .child(icon(s, "arrow-up-right", 14., p.muted)),
            ))
            .child(line(
                "Standard",
                label(
                    if t.multi { "ERC-1155" } else { "ERC-721" },
                    14.,
                    400.,
                    p.fg,
                ),
            ));
    } else if let Some(file) = s.snap.files.get(&w.image) {
        let cid = file.cid.clone();
        let format = if file.html() {
            "HTML".to_owned()
        } else {
            file.image_type().unwrap_or("image").to_uppercase()
        };
        info = info
            .child(label(
                if file.html() {
                    "Interactive HTML"
                } else {
                    "IPFS image"
                },
                15.,
                400.,
                p.muted,
            ))
            .child(el().h(24.))
            .child(line(
                "Content ID",
                press(p, "copy-cid", "Copy CID", move |s, tx| {
                    tx.copy(cid.clone());
                    s.notice = "CID copied".into()
                })
                .child(label(short(&file.cid), 14., 400., p.fg))
                .child(icon(s, "copy", 14., p.muted)),
            ))
            .child(line("Format", label(format, 14., 400., p.fg)))
            .child(line("Added", label(date(e.when), 14., 400., p.fg)));
    }
    if !w.image.is_empty() && !w.animation.is_empty() && w.animation != w.image {
        info = info.child(btn(
            p,
            "toggle-media",
            if s.still {
                "Play animation"
            } else {
                "View image"
            },
            move |s, _| {
                s.still = !s.still;
                s.play(i);
            },
        ));
    }
    if !w.spam.is_empty() {
        info = info.child(
            label(format!("Suspected spam · {}", w.spam), 13., 450., p.red)
                .wrap()
                .w_full(),
        );
    }
    if !w.paths.is_empty() {
        info = info
            .child(line(
                "IPFS size",
                label(
                    bytes(
                        w.paths
                            .iter()
                            .filter_map(|path| s.snap.files.get(path))
                            .map(|f| f.size)
                            .sum(),
                    ),
                    14.,
                    400.,
                    p.fg,
                ),
            ))
            .child(line(
                "IPFS pins",
                label(s.snap.status(e), 14., 400., p.fg)
                    .truncate()
                    .grow(1.)
                    .min_w(0.),
            ))
            .child(el().h(5.));
        info = info
            .child(rule(p))
            .child(label("IPFS files", 14., 550., p.fg));
    }
    for (j, path) in w.paths.iter().enumerate() {
        if let Some(f) = s.snap.files.get(path) {
            let file = f.clone();
            let name = if f.dir {
                short(&file.name)
            } else if f.json() && j == 0 {
                "Metadata".into()
            } else if f.html() {
                "Interactive HTML".into()
            } else if file.name == file.cid {
                if path == &w.animation {
                    "Animation"
                } else if path == &w.image {
                    "Image"
                } else {
                    "Asset"
                }
                .into()
            } else {
                short(&file.name)
            };
            let icon_name = if f.dir {
                "folder"
            } else if f.json() {
                "file-text"
            } else if f.html() {
                "play"
            } else {
                "file"
            };
            let path = path.clone();
            info = info.child(
                press(
                    p,
                    format!("asset-{j}"),
                    format!("View {name}"),
                    move |s, _| {
                        if file.dir {
                            s.goto(Tab::Files);
                        }
                        s.open_asset(file.clone(), path.clone())
                    },
                )
                .w_full()
                .h(32.)
                .child(icon(s, icon_name, 15., p.muted))
                .child(label(name, 13., 400., p.fg).truncate().grow(1.).min_w(0.))
                .child(label(bytes(f.size), 12., 400., p.muted))
                .child(icon(s, "chevron-right", 13., p.muted)),
            )
        }
    }
    if w.token.is_some()
        && s.lib
            .items
            .iter()
            .filter(|e| e.work.key() == w.key())
            .take(2)
            .count()
            > 1
    {
        info = info
            .child(rule(p))
            .child(label("Version history", 14., 550., p.fg));
        let key = w.key();
        for (v, (j, entry)) in s
            .lib
            .items
            .iter()
            .enumerate()
            .filter(|(_, e)| e.work.key() == key)
            .enumerate()
        {
            info = info.child(
                press(p, format!("version-{j}"), "Open version", move |s, _| {
                    s.open_art(j)
                })
                .w_full()
                .h(31.)
                .child(label(format!("Version {}", v + 1), 14., 500., p.fg))
                .child(gap())
                .child(label(date(entry.when), 13., 400., p.muted))
                .child(if i == j {
                    icon(s, "check", 16., p.green)
                } else {
                    el()
                }),
            )
        }
    }
    let html = s.snap.files.get(w.media()).is_some_and(File::html);
    if w.token.is_some() || html {
        info = info
            .child(rule(p))
            .child(line(
                "Playback",
                btn(
                    p,
                    "access",
                    if s.player.network {
                        "HTTPS allowed"
                    } else {
                        "Isolated"
                    },
                    open(Panel::Network),
                ),
            ))
            .child(btn(
                p,
                "remove",
                if w.token.is_some() {
                    "Remove artwork version"
                } else {
                    "Unpin HTML"
                },
                move |s, _| s.confirm_remove(i),
            ));
    } else {
        info = info
            .child(rule(p))
            .child(btn(p, "remove", "Unpin image", move |s, _| {
                s.confirm_remove(i)
            }));
    }
    if !broken(w) && !s.player.error.is_empty() {
        info = info
            .child(label(&s.player.error, 13., 400., p.red).wrap().w_full())
            .child(btn(p, "reload", "Retry playback", move |s, _| s.play(i)))
    }
    base = base.child(
        row()
            .w_full()
            .grow(1.)
            .min_h(0.)
            .gap(44.)
            .child(media(s, p, w, z))
            .child(col().w(316.).h_full().child(info)),
    );
    (base, w.collection.clone())
}
fn activity(s: &State, p: Style, width: f32) -> (El, String) {
    let mut list = scroll("jobs")
        .px(width * 0.085)
        .gap(10.)
        .child(el().h(23.))
        .child(
            row()
                .w_full()
                .center_y()
                .child(label("Activity", 21., 550., p.fg))
                .child(gap())
                .child(btn(
                    p,
                    "refresh-sources",
                    "Accounts & collections",
                    open(Panel::Sources),
                ))
                .child(btn(p, "retry", "Retry now", |s, _| {
                    s.notice.clear();
                    s.retry()
                })),
        );
    if (s.scan.is_some() && !s.importing) || s.review.source.is_some() {
        list = list.child(btn(
            p,
            "review-import",
            "Review import",
            open(Panel::Review),
        ))
    }
    if s.lib.items.iter().all(|e| e.work.paths.is_empty()) {
        list = list.child(label(
            "New pins and downloads will appear here.",
            14.,
            400.,
            p.muted,
        ))
    }
    let term = s.query.text.to_lowercase();
    let jobs: Vec<_> = s
        .lib
        .items
        .iter()
        .enumerate()
        .rev()
        .filter(|(_, e)| !e.work.paths.is_empty())
        .filter(|(_, e)| {
            term.is_empty()
                || format!("{} {} {}", e.work.title, e.work.collection, e.work.key())
                    .to_lowercase()
                    .contains(&term)
        })
        .collect();
    let total = jobs.len();
    let done = jobs.iter().filter(|(_, e)| s.snap.ready(&e.work)).count();
    let page = s.jobs_page.min(total.saturating_sub(1) / 100);
    for (i, e) in jobs.into_iter().skip(page * 100).take(100) {
        let ready = s.snap.ready(&e.work);
        let mut row = row()
            .h(46.)
            .w_full()
            .center_y()
            .gap(14.)
            .child(
                label(&e.work.title, 14., 500., p.fg)
                    .grow(1.)
                    .min_w(0.)
                    .truncate(),
            )
            .child(
                label(s.snap.status(e), 13., 400., p.muted)
                    .w(220.)
                    .truncate(),
            );
        if !ready || e.paused {
            row = row.child(glyph(
                s,
                p,
                if e.paused { "play" } else { "pause" },
                &format!("pause-{i}"),
                if e.paused { "Resume" } else { "Pause" },
                move |s, _| {
                    s.lib.items[i].paused = !s.lib.items[i].paused;
                    s.save()
                },
            ))
        }
        list = list.child(rule(p)).child(row.child(glyph(
            s,
            p,
            "x",
            &format!("cancel-{i}"),
            if ready { "Unpin" } else { "Cancel" },
            move |s, _| s.confirm_remove(i),
        )));
    }
    (
        col()
            .grow(1.)
            .min_h(0.)
            .w_full()
            .child(paginated(list, p, page, total, 100, |s, i| s.jobs_page = i)),
        format!("{done} of {total} pinned"),
    )
}
pub fn view(s: &State, cx: &mut Cx<State>) -> El {
    let p = style(s, cx);
    let (w, h) = cx.window_size();
    let (screen, (body, summary)) = match s.tab {
        Tab::Collections => {
            let screen = if collections::is_welcome(s) {
                "welcome"
            } else {
                "collections"
            };
            (screen, collections::grid(s, p, w))
        }
        Tab::Stats => ("stats", stats::view(s, p, w)),
        Tab::Files => ("files", files(s, p, w)),
        Tab::Gallery => {
            if let Some(i) = s.view_idx
                && s.lib.items.get(i).is_some_and(|e| s.snap.is_art(&e.work))
            {
                ("artwork", art(s, p, i, w, h))
            } else {
                ("gallery", gallery(s, p, w))
            }
        }
        Tab::Activity => ("activity", activity(s, p, w)),
    };
    // Only the incoming pane fades. Its rows mount together and the old pane leaves immediately.
    let mut entrance = Transition::none();
    if !cx.is_reduced_motion() {
        entrance.insertion = Effect::opacity(0.88);
        entrance.springs.enter = Spring::new(0.10, 0.);
    }
    let content = col()
        .key("content")
        .animated_changes()
        .frame_motion(Anim::INSTANT)
        .w_full()
        .grow(1.)
        .min_h(0.)
        .child(body.key(screen).instant_changes().transition(entrance));
    let mut root = col()
        .key("desktop")
        .instant_changes()
        .fill(p.bg)
        .w_full()
        .h_full()
        .child(header(s, p).key("toolbar").motion(Spring::NONE))
        .child(rule(p));
    if !s.notice.is_empty() && s.panel == Panel::None {
        root = root.child(
            row()
                .key("notice")
                .w_full()
                .px(22.)
                .center_y()
                .fill(p.soft)
                .child(
                    label(&s.notice, 13., 400., p.fg)
                        .grow(1.)
                        .min_w(0.)
                        .truncate(),
                )
                .child(btn(p, "dismiss", "Dismiss", |s, _| s.notice.clear())),
        )
    }
    root = root
        .child(content)
        .child(footer(s, p, summary).key("status"));
    if s.panel != Panel::None {
        root = root.child(dialogs::panel(s, p, w, h))
    }
    root
}
