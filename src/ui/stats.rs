use super::*;
use collections::count;

fn columns() -> impl Iterator<Item = Stat> {
    Stat::SOURCES
        .into_iter()
        .chain([Stat::Pending, Stat::Broken, Stat::All])
}

#[derive(Default)]
struct Counts([usize; 7]);

impl Counts {
    fn get(&self, stat: Stat) -> usize {
        self.0[stat as usize]
    }

    fn add(&mut self, stat: Stat) {
        self.0[stat as usize] += 1;
        self.0[Stat::All as usize] += 1;
    }
}

fn drilldown(p: Style, stat: Stat, value: usize, group: Option<&Group<'_>>) -> El {
    let title = stat.title();
    let contract = group.map_or("", |g| g.contract).to_owned();
    let (key, desc) = match group {
        Some(g) => (
            format!("stats-{contract}-{title}"),
            format!("Show {value} {title} in {} · {}", g.name, short(&contract)),
        ),
        None => (format!("stats-{title}"), format!("Show {value} {title}")),
    };
    press(p, key, desc, move |s, _| {
        s.page = 0;
        s.stat = Some(stat);
        s.filter.clone_from(&contract);
        s.goto(Tab::Gallery);
    })
}

struct Group<'a> {
    contract: &'a str,
    name: &'a str,
    counts: Counts,
}

struct Summary<'a> {
    total: Counts,
    groups: Vec<Group<'a>>,
    reasons: Vec<(&'a str, usize)>,
}

fn summarize(s: &State) -> Summary<'_> {
    let mut reasons = HashMap::new();
    let mut groups = HashMap::new();
    let mut total = Counts::default();
    for (_, entry) in s.gallery() {
        let w = &entry.work;
        if w.token.is_none() {
            continue;
        }
        let group = groups.entry(w.contract()).or_insert_with(|| Group {
            contract: w.contract(),
            name: &w.collection,
            counts: Counts::default(),
        });
        let stat = Stat::classify(w);
        if stat == Stat::Broken {
            *reasons.entry(w.issue_text()).or_insert(0usize) += 1;
        }
        group.counts.add(stat);
        total.add(stat);
    }
    let mut groups: Vec<_> = groups.into_values().collect();
    groups.sort_by_cached_key(|g| {
        (
            std::cmp::Reverse(g.counts.get(Stat::All)),
            g.name.to_lowercase(),
            g.contract,
        )
    });
    let mut reasons: Vec<_> = reasons.into_iter().collect();
    reasons.sort_by_key(|&(reason, count)| (std::cmp::Reverse(count), reason));
    Summary {
        total,
        groups,
        reasons,
    }
}

fn reason_list(s: &State, p: Style, reasons: Vec<(&str, usize)>) -> El {
    let broken = reasons.iter().map(|(_, n)| n).sum();
    let mut list = col()
        .key("broken-reasons")
        .w_full()
        .child(
            row()
                .w_full()
                .gap(12.)
                .center_y()
                .child(
                    col()
                        .grow(1.)
                        .min_w(0.)
                        .gap(4.)
                        .child(p.label("Broken by reason", 16., 600., p.fg).wrap().w_full())
                        .child(
                            p.label(
                                "Based on saved metadata. Live links haven’t been checked.",
                                13.,
                                400.,
                                p.muted,
                            )
                            .wrap()
                            .w_full(),
                        ),
                )
                .child(retry_all(s, p, broken)),
        )
        .child(el().h(8.));
    for (reason, n) in reasons {
        let filter = reason.to_owned();
        let target = filter.clone();
        let open = press(
            p,
            format!("reason-{reason}"),
            format!("Show {} · {reason}", count(n, "artwork")),
            move |s, _| {
                s.page = 0;
                s.stat = Some(Stat::Broken);
                s.broken_reason = Some(filter.clone());
                s.goto(Tab::Gallery);
            },
        )
        .grow(1.)
        .min_w(0.)
        .py(10.)
        .gap(8.)
        .child(
            p.label(reason, 14., 400., p.fg)
                .grow(1.)
                .min_w(0.)
                .wrap_anywhere(),
        )
        .child(p.label(n.to_string(), 14., 600., p.danger))
        .child(icon(s, "chevron-right", 14., p.muted));
        let retry = small(
            p,
            &format!("retry-reason-{reason}"),
            "Retry",
            move |s, _| s.retry_broken(RetryScope::Reason(&target)),
        )
        .label(format!("Retry {} · {reason}", count(n, "artwork")))
        .disabled(s.scan.is_some());
        list = list.child(
            row()
                .key(format!("reason-row-{reason}"))
                .w_full()
                .center_y()
                .gap(12.)
                .child(open)
                .child(retry),
        );
    }
    list
}

fn summary(s: &State, p: Style, wide: f32, dense: bool, data: &Summary) -> El {
    let sep = if dense { 16. } else { 20. };
    let n = data.total.get(Stat::All);
    let per_row = if wide >= p.k.text_size(600.) { 4 } else { 2 };
    let bw = (wide - 24. * (per_row - 1) as f32) / per_row as f32;
    let mut metrics = col().w_full().radius(8.).fill(p.k.c.layer_01);
    let mut bars = col().w_full().gap(12.);
    let arrow = || icon(s, "chevron-right", 13., p.muted);
    for chunk in [
        Some(Stat::All),
        None,
        Some(Stat::Pending),
        Some(Stat::Broken),
    ]
    .chunks(per_row)
    {
        let mut line = row().w_full().center_y();
        for (i, &stat) in chunk.iter().enumerate() {
            let (button, title, value) = if let Some(stat) = stat {
                let value = data.total.get(stat);
                (drilldown(p, stat, value, None), stat.title(), value)
            } else {
                (
                    press(p, "stats-collections", "Show collections", |s, _| {
                        s.collection_page = 0;
                        s.goto(Tab::Collections)
                    }),
                    "Collections",
                    data.groups.len(),
                )
            };
            let ink = if stat == Some(Stat::Broken) && value != 0 {
                p.danger
            } else {
                p.fg
            };
            if i > 0 {
                line = line.child(el().w(1.).h(36.).fill(p.line));
            }
            line = line.child(
                button
                    .grow(1.)
                    .w(0.)
                    .min_w(0.)
                    .px(if dense { 12. } else { 16. })
                    .py(10.)
                    .child(
                        col()
                            .w_full()
                            .gap(2.)
                            .child(
                                row()
                                    .center_y()
                                    .gap(4.)
                                    .child(p.label(title, 13., 500., p.muted))
                                    .child(arrow()),
                            )
                            .child(p.label(
                                value.to_string(),
                                if dense { 22. } else { 26. },
                                600.,
                                ink,
                            )),
                    ),
            );
        }
        metrics = metrics.child(line);
    }
    for chunk in Stat::SOURCES.chunks(per_row) {
        let mut line = row().w_full().gap(24.);
        for &stat in chunk {
            let value = data.total.get(stat);
            line = line.child(
                drilldown(p, stat, value, None).w(bw).py(4.).child(
                    col()
                        .w_full()
                        .gap(8.)
                        .child(
                            row()
                                .w_full()
                                .center_y()
                                .child(p.label(stat.title(), 14., 400., p.fg))
                                .child(el().w(4.))
                                .child(arrow())
                                .child(gap())
                                .child(p.label(value.to_string(), 14., 500., p.fg)),
                        )
                        .child(
                            el().w_full().h(4.).radius(2.).fill(p.line).child(
                                el().w(bw * value as f32 / n as f32)
                                    .h(4.)
                                    .radius(2.)
                                    .fill(p.accent),
                            ),
                        ),
                ),
            );
        }
        bars = bars.child(line)
    }
    col()
        .w_full()
        .child(metrics)
        .child(el().h(sep))
        .child(p.label("Primary media", 16., 600., p.fg))
        .child(el().h(8.))
        .child(bars)
        .child(el().h(sep - 4.))
}

// Left/right traverse just the actionable cells. Up/down stay in a column and skip zeroes.
fn vertical(cell: El, groups: &[Group], idx: usize, stat: Option<Stat>) -> El {
    let key = |i: usize| {
        let group = &groups[i];
        if let Some(stat) = stat {
            (group.counts.get(stat) != 0)
                .then(|| format!("stats-{}-{}", group.contract, stat.title()))
        } else {
            Some(format!("stats-{}", group.contract))
        }
    };
    let up = (0..idx).rev().find_map(key);
    let down = (idx + 1..groups.len()).find_map(key);
    cell.role("gridcell")
        .on_key_preview(move |_: &mut State, e, tx| {
            let to = match e.key {
                Key::Up => &up,
                Key::Down => &down,
                _ => return false,
            };
            if let Some(k) = to {
                tx.focus_and_reveal(k, true);
            }
            true
        })
}

fn breakdown(p: Style, groups: &[Group], wide: f32) -> El {
    let scale = p.k.text_scale();
    let width = wide.max(640. * scale);
    let cell = ((width - 164. * scale) / 7.).min(104. * scale).floor();
    let heading = |name: &str| p.label(name, 13., 500., p.muted).role("columnheader");
    let mut header = row()
        .role("row")
        .w_full()
        .center_y()
        .py(8.)
        .px(8.)
        .radius(5.)
        .fill(p.k.c.layer_01)
        .child(heading("Collection").grow(1.));
    for stat in columns() {
        header = header.child(
            heading(if stat == Stat::All {
                "Total"
            } else {
                stat.title()
            })
            .align(Align::End)
            .w(cell),
        );
    }
    let mut grid = col()
        .key("stats-grid")
        .role("grid")
        .label("Artworks by collection")
        .focus_group()
        .focus_group_axis(FocusGroupAxis::Horizontal)
        .focus_group_wrap(false)
        .w(width)
        .child(header);
    for (i, g) in groups.iter().enumerate() {
        let address = g.contract.to_owned();
        let open = press(
            p,
            format!("stats-{address}"),
            format!("Open {} · {}", g.name, short(g.contract)),
            move |s, _| s.open_collection(&address),
        )
        .grow(1.)
        .min_w(0.)
        .py(5.)
        .child(
            col()
                .grow(1.)
                .min_w(0.)
                .gap(1.)
                .child(
                    p.label(g.name, 14., 500., p.fg)
                        .truncate()
                        .help(g.name.to_owned()),
                )
                .child(
                    text(short(g.contract))
                        .font(TextStyle {
                            size: p.k.text_size(12.),
                            line_height: p.k.text_size(16.),
                            ..p.k.ty.mono
                        })
                        .color(p.muted)
                        .truncate()
                        .help(g.contract.to_owned()),
                ),
        );
        let mut line = row()
            .key(format!("stats-row-{}", g.contract))
            .role("row")
            .w_full()
            .px(8.)
            .center_y()
            .child(vertical(open, groups, i, None));
        for stat in columns() {
            let value = g.counts.get(stat);
            if value == 0 {
                line = line.child(
                    p.label("–", 14., 400., p.muted)
                        .role("gridcell")
                        .label("0")
                        .w(cell)
                        .align(Align::End),
                );
                continue;
            }
            let ink = if stat == Stat::Broken {
                p.danger
            } else {
                p.accent
            };
            let button = drilldown(p, stat, value, Some(g))
                .w(cell)
                .h(40. * scale)
                .child(gap())
                .child(
                    col()
                        .gap(1.)
                        .child(p.label(value.to_string(), 14., 500., ink))
                        .child(el().h(1.).w_full().fill(ink.alpha(0.65))),
                );
            line = line.child(vertical(button, groups, i, Some(stat)));
        }
        grid = grid.child(line).child(
            el().w_full()
                .h(1.)
                .fill(p.k.c.border_muted)
                .key(format!("stats-divider-{}", g.contract)),
        );
    }
    if width > wide {
        row().w_full().scroll_x().child(grid)
    } else {
        grid
    }
}

pub(super) fn view(s: &State, p: Style, width: f32, height: f32) -> (El, String) {
    let data = summarize(s);
    let n = data.total.get(Stat::All);
    let len = data.groups.len();
    let pad = pane_pad(width);
    let wide = width - 2. * pad;
    let dense = height < 680.;
    let mut list = scroll("stats-list").pb(24.);
    if n == 0 {
        let title = if s.importing {
            "Finding collections…"
        } else if !s.query.text.is_empty() {
            "No matching collections"
        } else {
            "No visible collections"
        };
        list = list.child(
            col()
                .w_full()
                .h(260.)
                .center()
                .gap(12.)
                .child(p.label(title, 20., 600., p.fg))
                .child(navigation(
                    s,
                    p,
                    "browse-collections",
                    "Browse collections",
                    |s, _| s.goto(Tab::Collections),
                )),
        );
    } else {
        list = list.child(summary(s, p, wide, dense, &data));
        if !data.reasons.is_empty() {
            list = list
                .child(reason_list(s, p, data.reasons))
                .child(el().h(if dense { 16. } else { 20. }));
        }
        let page = s.stats_page.min((len - 1) / 100);
        list = list.child(breakdown(
            p,
            &data.groups[page * 100..((page + 1) * 100).min(len)],
            wide,
        ));
        list = paginated(list, p, page, len, 100, |s, i| s.stats_page = i);
    }
    (
        col()
            .grow(1.)
            .min_h(0.)
            .w_full()
            .px(pad)
            .child(
                row()
                    .w_full()
                    .h(if dense { 56. } else { 64. })
                    .center_y()
                    .child(collections::accounts(s, p)),
            )
            .child(list),
        format!(
            "{}    ·    {}",
            count(len, "collection"),
            count(n, "artwork")
        ),
    )
}
#[test]
fn stats_follow_visible_tokens_and_open_their_collection() {
    use crate::{
        library::{Library, Store},
        tests::library_ui,
    };
    let db = Store::open(std::path::Path::new(":memory:")).unwrap();
    let mut rt = library_ui(db, Library::default());
    rt.set_system_reduced_motion(true);
    rt.update(|s, _| {
        s.sample();
        let items = &mut s.lib.items;
        let mut old = items[0].clone();
        old.work.image = "inline:old".into();
        items[0].work.animation = "https://example.org/video".into();
        items[1].work.image = "inline:data".into();
        items[2].work.image = "https://arweave.net/test".into();
        items[3].work.image.clear();
        items[4].work.image.clear();
        items[4].work.fingerprint.clear();
        items[4].work.issue = Work::WAITING_IPFS.into();
        items[5].work.collection = "Orbit".into();
        items.insert(0, old);
        s.filter = "previous".into();
    });
    rt.frame(0.);
    rt.click("Stats");
    let Summary { total, groups, .. } = summarize(&rt.state);
    assert_eq!(total.0, [1, 1, 1, 1, 1, 1, 6]);
    assert_eq!(groups.len(), 6);
    for (name, index) in [
        ("Broken", 4),
        ("Onchain", 2),
        ("Web", 1),
        ("Arweave", 3),
        ("Pending", 5),
        ("IPFS", 6),
    ] {
        rt.click(&format!("stats-{name}"));
        assert!(rt.state.tab == Tab::Gallery);
        let matches = rt.state.gallery();
        assert_eq!(matches.len(), 1);
        assert_eq!(matches[0].0, index);
        rt.click("to-stats");
    }
    rt.click("stats-Artworks");
    assert_eq!(rt.state.gallery().len(), 6);
    rt.click("clear-stat");
    assert!(rt.state.stat.is_none());
    rt.click("Stats");
    rt.click("stats-collections");
    assert!(rt.state.tab == Tab::Collections);
    rt.click("Stats");
    rt.update(|s, _| {
        let w = &s.lib.items[1].work;
        s.lib.active_account = "owner".into();
        s.lib
            .accounts
            .insert("owner".into(), [w.key(), s.lib.items[6].work.key()].into());
        s.lib
            .hidden
            .insert(s.lib.items[6].work.contract().into(), "Orbit".into());
    });
    rt.frame(0.);
    let Summary { total, groups, .. } = summarize(&rt.state);
    assert_eq!(total.0, [0, 0, 0, 1, 0, 0, 1]);
    let contract = groups[0].contract.to_owned();
    rt.click(&format!("stats-{contract}"));
    assert!(rt.state.tab == Tab::Gallery);
    assert_eq!(rt.state.filter, contract);
}

#[test]
fn collection_counts_filter_within_the_contract_and_survive_viewing() {
    use crate::{
        library::{Library, Store},
        tests::library_ui,
    };
    let db = Store::open(std::path::Path::new(":memory:")).unwrap();
    let mut rt = library_ui(db, Library::default());
    rt.set_system_reduced_motion(true);
    rt.update(|s, _| {
        s.sample();
        let items = &mut s.lib.items;
        let contract = items[0].work.contract().to_owned();
        items[1].work.token.as_mut().unwrap().contract = contract;
        items[1].work.image.clear();
        s.goto(Tab::Stats);
    });
    rt.frame(0.);
    let contract = rt.state.lib.items[0].work.contract().to_owned();
    rt.click(&format!("stats-{contract}-IPFS"));
    assert_eq!(rt.state.gallery().len(), 1);
    rt.click("art-0");
    assert_eq!(rt.state.view_idx, Some(0));
    rt.click("back");
    assert_eq!(rt.state.gallery().len(), 1);
    rt.click("clear-stat");
    assert_eq!(rt.state.gallery().len(), 2);
    rt.click("Stats");
    rt.click(&format!("stats-{contract}-Broken"));
    assert_eq!(rt.state.gallery()[0].0, 1);
    rt.update(|s, _| s.back());
    rt.frame(0.);
    assert!(rt.state.tab == Tab::Stats);
    rt.click("stats-Pending");
    assert!(rt.state.gallery().is_empty());
    rt.click("empty-stats");
    assert!(rt.state.tab == Tab::Stats);
    rt.click("stats-Broken");
    rt.click("Gallery");
    assert_eq!(rt.state.gallery().len(), 6);
}

#[test]
fn reason_groups_follow_card_text_and_current_filters() {
    use crate::{
        library::{Library, Store},
        tests::library_ui,
    };
    let db = Store::open(std::path::Path::new(":memory:")).unwrap();
    let mut rt = library_ui(db, Library::default());
    rt.set_system_reduced_motion(true);
    rt.update(|s, _| {
        s.sample();
        for (entry, issue) in s.lib.items.iter_mut().zip([
            "Metadata unavailable. Refresh the account to retry.",
            "Metadata was unavailable on the last fetch.",
            "Invalid metadata",
            "Hidden",
            Work::WAITING_IPFS,
        ]) {
            entry.work.image.clear();
            entry.work.fingerprint.clear();
            entry.work.issue = issue.into();
        }
        s.lib
            .hidden
            .insert(s.lib.items[3].work.contract().into(), "Atlas".into());
        s.goto(Tab::Stats);
    });
    rt.frame(0.);
    let reason = "Metadata was unavailable on the last fetch.";
    assert_eq!(
        summarize(&rt.state).reasons,
        [(reason, 2), ("Invalid metadata", 1)]
    );
    rt.click(&format!("reason-{reason}"));
    assert_eq!(rt.state.gallery().len(), 2);
    rt.click("art-1");
    rt.click("back");
    assert_eq!(rt.state.gallery().len(), 2);
    rt.click("clear-stat");
    assert_eq!(rt.state.gallery().len(), 5);
    rt.update(|s, _| s.query = rune::TextEdit::new("Orbit"));
    rt.click("Stats");
    assert_eq!(summarize(&rt.state).reasons, [(reason, 1)]);
}
