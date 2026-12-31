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
            format!("Show {value} {title} in {}", g.name),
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
    let mut list = col()
        .key("broken-reasons")
        .w_full()
        .child(rule(p))
        .child(el().h(18.))
        .child(label("Broken by reason", 16., 550., p.fg))
        .child(el().h(8.));
    for (reason, count) in reasons {
        let filter = reason.to_owned();
        let open = press(
            p,
            format!("reason-{reason}"),
            format!("Show {} · {reason}", collections::count(count, "artwork")),
            move |s, _| {
                s.page = 0;
                s.stat = Some(Stat::Broken);
                s.broken_reason = Some(filter.clone());
                s.goto(Tab::Gallery);
            },
        )
        .grow(1.)
        .min_w(0.)
        .px(6.)
        .py(11.)
        .gap(12.)
        .child(label(reason, 14., 400., p.fg).grow(1.).min_w(0.).wrap())
        .child(label(count.to_string(), 14., 550., p.red))
        .child(icon(s, "chevron-right", 14., p.muted));
        let retry = if s.scan.is_none() {
            let target = reason.to_owned();
            press(
                p,
                format!("retry-reason-{reason}"),
                format!("Retry {} · {reason}", collections::count(count, "artwork")),
                move |s, _| {
                    s.retry_broken(RetryScope::Reason(&target));
                },
            )
            .fill(p.soft)
            .hover(p.line)
            .child(label("Retry", 14., 500., p.fg))
        } else {
            el().child(label("Retry", 14., 500., p.muted))
        };
        list = list.child(
            row()
                .key(format!("reason-row-{reason}"))
                .w_full()
                .center_y()
                .gap(12.)
                .child(open)
                .child(retry.w(68.).h(34.).center()),
        );
    }
    list.child(el().h(14.)).child(rule(p)).child(el().h(12.))
}

pub(super) fn view(s: &State, p: Style, width: f32) -> (El, String) {
    let Summary {
        total,
        groups,
        reasons,
    } = summarize(s);
    let len = groups.len();
    let n = total.get(Stat::All);
    let summary = format!(
        "{}    ·    {}",
        count(len, "collection"),
        count(n, "artwork")
    );
    let content = (width - 56.).min((width * 0.79).clamp(760., 1200.));
    let mut list = scroll("stats-list").pt(18.).pb(24.).child(
        row()
            .w_full()
            .h(42.)
            .center_y()
            .child(collections::accounts(s, p))
            .child(gap())
            .child(if total.get(Stat::Broken) > 0 && s.scan.is_none() {
                retry_all(s, p, total.get(Stat::Broken))
            } else {
                label("Stats", 18., 550., p.fg)
            }),
    );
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
                .child(label(title, 20., 500., p.fg))
                .child(btn(
                    p,
                    "browse-collections",
                    "Browse collections",
                    |s, _| s.goto(Tab::Collections),
                )),
        );
    } else {
        let size = (content - 54.) / 4.;
        let mut metrics = row().w_full().gap(18.);
        for stat in [
            Some(Stat::All),
            None,
            Some(Stat::Pending),
            Some(Stat::Broken),
        ] {
            let (button, title, value) = if let Some(stat) = stat {
                let value = total.get(stat);
                (drilldown(p, stat, value, None), stat.title(), value)
            } else {
                (
                    press(p, "stats-collections", "Show collections", |s, _| {
                        s.collection_page = 0;
                        s.goto(Tab::Collections)
                    }),
                    "Collections",
                    len,
                )
            };
            let color = if stat == Some(Stat::Broken) && value > 0 {
                p.red
            } else {
                p.fg
            };
            metrics = metrics.child(
                button.w(size).h(68.).px(6.).child(
                    col()
                        .gap(4.)
                        .child(label(title, 14., 450., p.muted))
                        .child(label(value.to_string(), 30., 550., color)),
                ),
            );
        }
        let mut bars = row().w_full().gap(18.);
        for stat in Stat::SOURCES {
            let name = stat.title();
            let value = total.get(stat);
            let ratio = value as f32 / n as f32;
            bars =
                bars.child(
                    drilldown(p, stat, value, None).w(size).h(46.).px(6.).child(
                        col()
                            .w_full()
                            .gap(9.)
                            .child(
                                row()
                                    .w_full()
                                    .center_y()
                                    .child(label(name, 14., 450., p.fg))
                                    .child(gap())
                                    .child(label(value.to_string(), 14., 550., p.fg)),
                            )
                            .child(el().w(size - 12.).h(5.).radius(3.).fill(p.soft).child(
                                el().w((size - 12.) * ratio).h(5.).radius(3.).fill(p.green),
                            )),
                    ),
                );
        }
        list = list.child(el().h(12.)).child(metrics).child(el().h(16.)).child(rule(p))
            .child(el().h(20.)).child(label("Primary media",16.,550.,p.fg))
            .child(el().h(8.)).child(bars).child(el().h(10.))
            .child(label("Broken includes unreadable metadata and missing media. Live links aren’t checked.",13.,400.,p.muted).wrap().w_full())
            .child(el().h(24.));
        if !reasons.is_empty() {
            list = list.child(reason_list(s, p, reasons));
        }
        let cell = ((content - 180.) / 7.).clamp(66., 108.);
        let number = |item: El| row().w(cell).child(gap()).child(item);
        let mut header = row()
            .h(38.)
            .center_y()
            .w_full()
            .px(6.)
            .gap(6.)
            .child(label("Collection", 14., 550., p.fg).grow(1.));
        for stat in columns() {
            let title = if stat == Stat::All {
                "Total"
            } else {
                stat.title()
            };
            header = header.child(number(label(title, 13., 500., p.muted)));
        }
        list = list.child(header).child(rule(p));
        let page = s.stats_page.min((len - 1) / 100);
        for group in groups.iter().skip(page * 100).take(100) {
            let address = group.contract.to_owned();
            let mut line = row().w_full().px(6.).gap(6.).center_y().child(
                press(
                    p,
                    format!("stats-{address}"),
                    format!("Open {}", group.name),
                    move |s, _| s.open_collection(&address),
                )
                .grow(1.)
                .min_w(0.)
                .h(56.)
                .child(
                    col()
                        .grow(1.)
                        .min_w(0.)
                        .child(label(group.name, 14., 500., p.fg).truncate())
                        .child(label(short(group.contract), 12., 400., p.muted).truncate()),
                ),
            );
            for stat in columns() {
                let value = group.counts.get(stat);
                if value == 0 {
                    line = line.child(number(label("—", 14., 400., p.muted)));
                    continue;
                }
                let color = if stat == Stat::Broken { p.red } else { p.fg };
                line = line.child(
                    drilldown(p, stat, value, Some(group))
                        .w(cell)
                        .h(44.)
                        .child(gap())
                        .child(label(
                            value.to_string(),
                            14.,
                            if stat == Stat::All { 550. } else { 400. },
                            color,
                        )),
                );
            }
            list = list
                .child(line.key(format!("stats-row-{}", group.contract)))
                .child(rule(p).key(format!("stats-divider-{}", group.contract)));
        }
        list = paginated(list, p, page, len, 100, |s, i| s.stats_page = i);
    }
    (
        col()
            .grow(1.)
            .min_h(0.)
            .w_full()
            .px((width - content) / 2.)
            .child(list),
        summary,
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
