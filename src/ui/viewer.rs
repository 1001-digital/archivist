use super::*;
use rune_kit_core::{DescriptionList, DescriptionListLayout};

fn has_id(title: &str, id: &str) -> bool {
    title
        .split(|c: char| !c.is_ascii_digit())
        .any(|n| !n.is_empty() && n == id)
}

fn details(p: Style, label: &str, width: f32, tight: bool) -> DescriptionList {
    let list = DescriptionList::new()
        .label(label)
        .label_width(88. * p.k.text_scale())
        .column_gap(12.)
        .row_gap(if tight { 8. } else { 10. })
        .selectable(true);
    if p.k.text_size(274.) > width {
        list.layout(DescriptionListLayout::Stacked)
    } else {
        list
    }
}

pub(super) fn options(s: &State, p: Style) -> El {
    let Some(i) = s.view_idx else { return el() };
    let w = &s.lib.items[i].work;
    let mut list = col()
        .w_full()
        .gap(12.)
        .child(p.label(&w.title, 16., 600., p.fg).wrap_anywhere().w_full());
    if let Some(t) = &w.token {
        let mut identity = details(p, "Token identifiers", 528., false);
        for (label, key, value) in [
            ("Contract", "copy-contract", &t.contract),
            ("Token ID", "copy-token", &t.id),
        ] {
            let value = value.clone();
            identity = identity.item_el(
                label,
                row()
                    .w_full()
                    .center_y()
                    .gap(10.)
                    .child(
                        text(&value)
                            .font(p.k.ty.mono)
                            .color(p.fg)
                            .wrap_anywhere()
                            .selectable(true)
                            .grow(1.)
                            .min_w(0.),
                    )
                    .child(glyph(
                        s,
                        p,
                        "copy",
                        key,
                        &format!("Copy {}", label.to_lowercase()),
                        move |s, tx| s.copy(tx, &value),
                    )),
            );
        }
        list = list.child(identity.build(p.k));
    }
    if s.managed_pin(i) {
        return list.child(rule(p)).child(
            option_row(
                p,
                "remove",
                "Manage pins",
                "This artwork is pinned directly or through its collection.",
                move |s, _| s.confirm_remove(i),
            )
            .child(icon(s, "chevron-right", 16., p.muted)),
        );
    }
    let remove = if w.token.is_some() {
        "Remove artwork version…"
    } else if s.snap.files.get(w.media()).is_some_and(File::html) {
        "Unpin HTML…"
    } else {
        "Unpin image…"
    };
    list.child(rule(p)).child(
        press(p, "remove", remove, move |s, _| s.confirm_remove(i))
            .w_full()
            .min_h(44.)
            .px(8.)
            .py(8.)
            .gap(10.)
            .focus_ring(2., -2., p.k.c.border_focus)
            .child(icon(
                s,
                if w.token.is_some() {
                    "trash"
                } else {
                    "pin-off"
                },
                17.,
                p.danger,
            ))
            .child(
                p.label(remove, 14., 500., p.danger)
                    .grow(1.)
                    .min_w(0.)
                    .wrap(),
            )
            .child(icon(s, "chevron-right", 16., p.muted)),
    )
}

fn steps(s: &State, p: Style, enabled: bool, prefix: &str) -> [El; 2] {
    [
        glyph(
            s,
            p,
            "chevron-left",
            &format!("{prefix}previous-art"),
            "Previous artwork",
            |s, _| s.step(false),
        )
        .disabled(!enabled),
        glyph(
            s,
            p,
            "chevron-right",
            &format!("{prefix}next-art"),
            "Next artwork",
            |s, _| s.step(true),
        )
        .disabled(!enabled),
    ]
}

pub(super) fn expanded(s: &State, p: Style, width: f32, height: f32, insets: ChromeInsets) -> El {
    let html = s.panel == Panel::ExpandedHtml;
    let art = s.view_idx.and_then(|i| s.lib.items.get(i));
    let title = if html {
        s.file.as_ref().map(|f| f.name.as_str())
    } else {
        art.map(|e| e.work.title.as_str())
    }
    .unwrap_or_default();
    // Native WebKit surfaces sit above Rune. Keep the restore control outside the media.
    let mut bar = row()
        .w_full()
        .h(TITLEBAR_HEIGHT)
        .window_drag()
        .center_y()
        .gap(6.)
        .pl(insets.leading + 20.)
        .pr(insets.trailing + 12.)
        .child(
            p.label(title, 14., 500., p.fg)
                .grow(1.)
                .min_w(0.)
                .truncate(),
        );
    let available = (height - TITLEBAR_HEIGHT).max(1.);
    let body = if html {
        dialogs::html_media(s, p, width, available)
    } else if let Some(entry) = art {
        let works = s.gallery();
        if works.len() > 1 && works.iter().any(|(_, e)| e.work.key() == entry.work.key()) {
            bar = bar.child(row().gap(4.).children(steps(s, p, true, "expanded-")));
        }
        media(s, p, &entry.work, width, available)
    } else {
        el()
    };
    let restore = glyph(
        s,
        p,
        "minimize-2",
        "restore-viewer",
        if html {
            "Restore HTML preview"
        } else {
            "Restore artwork details"
        },
        State::toggle_expanded,
    )
    .shortcut_hint("Escape");
    col()
        .key("expanded-viewer")
        .absolute(0., 0.)
        .w_full()
        .h_full()
        .pt(insets.top)
        .fill(p.bg)
        .instant_changes()
        .role("dialog")
        .label(if html {
            "Expanded HTML"
        } else {
            "Expanded artwork"
        })
        .modal_tx(false, State::toggle_expanded)
        .on_key_preview(move |s: &mut State, e, _| {
            if !html && matches!(e.key, Key::Left | Key::Right) {
                s.step(e.key == Key::Right);
                return true;
            }
            false
        })
        .child(bar.child(restore))
        .child(body.key("expanded-media"))
}

pub(super) fn art(s: &State, p: Style, i: usize, width: f32, height: f32) -> (El, String) {
    let e = &s.lib.items[i];
    let w = &e.work;
    let tight = height < 680.;
    let side = if width < 840. { 288. } else { 320. };
    let gutter = if width < 840. { 24. } else { 32. };
    let notice = if s.notice.is_empty() || s.panel != Panel::None {
        0.
    } else {
        notice_height(p)
    };
    let z = (width - 48. - side - gutter)
        .min(height - TITLEBAR_HEIGHT - p.status_height() - 88. - notice)
        .clamp(100., 920.)
        .floor();
    let pad = ((width - z - side - gutter) / 2.).max(24.);
    let works = s.gallery();
    let key = w.key();
    let pos = works.iter().position(|(_, e)| e.work.key() == key);
    let nav = pos.is_some() && works.len() > 1;
    let mut bar = row()
        .w_full()
        .h(64.)
        .center_y()
        .child(
            press(p, "back", "Back to gallery", |s, _| s.goto(Tab::Gallery))
                .h(32.)
                .child(icon(s, "chevron-left", 16., p.fg))
                .child(p.label("Gallery", 14., 500., p.fg)),
        )
        .child(gap());
    if !w.image.is_empty() && !w.animation.is_empty() && w.animation != w.image {
        let mut mode = rune_kit_core::SegmentedControl::new(
            &["Animation", "Image"],
            Some(usize::from(s.still)),
        )
        .key("toggle-media")
        .label("Artwork media")
        .segment_key(0, "show-animation")
        .segment_key(1, "show-image")
        .on_pick(|s: &mut State, index, _| {
            if s.still != (index == 1) {
                s.toggle_media()
            }
        });
        if z < p.k.text_size(280.) + 2. * p.icon_size() {
            mode = mode
                .icon_only(true)
                .icon_el(0, icon(s, "play", 18., p.fg))
                .icon_el(1, icon(s, "images", 18., p.fg))
                .segment_size(p.icon_size(), p.icon_size());
        } else {
            mode = mode.segment_size(p.k.text_size(90.), p.icon_size());
        }
        bar = bar.child(mode.build(p.k)).child(el().w(8.));
    }
    if !w.media().is_empty() {
        bar = bar
            .child(glyph(
                s,
                p,
                "picture-in-picture-2",
                "pop",
                "Detach artwork",
                |s, _| s.detach(),
            ))
            .child(glyph(
                s,
                p,
                "maximize-2",
                "fullscreen",
                "Expand artwork",
                State::toggle_expanded,
            ));
    }
    bar = bar.child(el().w(gutter)).child(
        row()
            .w(side)
            .min_w(2. * p.icon_size() + 20.)
            .shrink()
            .center_y()
            .gap(4.)
            .child(gap())
            .child(
                p.label(
                    pos.map_or_else(String::new, |n| format!("{} of {}", n + 1, works.len())),
                    13.,
                    400.,
                    p.muted,
                )
                .truncate()
                .min_w(0.)
                .shrink(),
            )
            .child(el().w(8.))
            .children(steps(s, p, nav, "")),
    );
    let space = || el().h(if tight { 14. } else { 24. });
    let inset = || el().h(if tight { 12. } else { 20. });
    let mut info = col().key(format!("inspector-{i}")).w_full().child(
        row()
            .w_full()
            .gap(8.)
            .child(
                p.label(&w.title, 26., 600., p.fg)
                    .wrap_anywhere()
                    .grow(1.)
                    .min_w(0.)
                    .selectable(true),
            )
            .child(glyph(
                s,
                p,
                "ellipsis",
                "art-options",
                "Artwork options",
                open(Panel::Artwork),
            )),
    );
    if broken(w) {
        info = info.child(inset()).child(
            p.label(w.issue_text(), 13., 400., p.danger)
                .wrap_anywhere()
                .w_full(),
        );
        if pos.is_some() {
            info = info.child(el().h(8.)).child(
                row().child(
                    small(p, "retry-current", "Retry metadata", move |s, _| {
                        s.retry_broken(RetryScope::Work(i))
                    })
                    .disabled(s.scan.is_some()),
                ),
            );
        }
    }
    if let Some(t) = &w.token {
        let url = t.url();
        let link = press(p, "evm", "Open token on EVM.NOW", move |s, _| {
            if let Err(e) = open::that(&url) {
                s.notice = e.to_string()
            }
        })
        .role("link")
        .help("Open token on EVM.NOW")
        .child(
            text(short(&t.contract))
                .font(p.k.ty.mono)
                .color(p.accent)
                .truncate()
                .shrink()
                .min_w(0.),
        )
        .child(icon(s, "arrow-up-right", 14., p.accent));
        let mut identity = details(p, "Token details", side, tight);
        if !has_id(&w.title, &t.id) {
            identity = if t.id.len() > 16 {
                identity.item_el(
                    "Token ID",
                    text(&t.id)
                        .font(p.k.ty.mono)
                        .color(p.fg)
                        .wrap_anywhere()
                        .selectable(true)
                        .w_full(),
                )
            } else {
                identity.item_mono("Token ID", &t.id)
            };
        }
        info = info.child(space()).child(
            identity
                .item("Collection", &w.collection)
                .item("Network", "Ethereum")
                .item("Standard", if t.multi { "ERC-1155" } else { "ERC-721" })
                .item_el("Contract", link)
                .build(p.k),
        );
    } else if let Some(file) = s.snap.files.get(&w.image) {
        let cid = file.cid.clone();
        let format = if file.html() {
            "HTML".into()
        } else {
            file.image_type().unwrap_or("image").to_uppercase()
        };
        info = info.child(space()).child(
            details(p, "File details", side, tight)
                .item("Format", format)
                .item("Added", date(e.when))
                .item_el(
                    "Content ID",
                    press(p, "copy-cid", "Copy full CID", move |s, tx| {
                        s.copy(tx, &cid)
                    })
                    .child(
                        text(short(&file.cid))
                            .font(p.k.ty.mono)
                            .color(p.accent)
                            .truncate()
                            .shrink()
                            .min_w(0.),
                    )
                    .child(icon(s, "copy", 14., p.accent)),
                )
                .build(p.k),
        );
    }
    if !w.spam.is_empty() {
        info = info.child(inset()).child(
            p.label(format!("Suspected spam · {}", w.spam), 13., 500., p.warning)
                .wrap_anywhere()
                .w_full(),
        )
    }
    let mut storage = details(p, "Storage", side, tight).item(
        "Source",
        if s.still {
            w.image_location()
        } else {
            w.location()
        },
    );
    if !w.paths.is_empty() {
        let size = w
            .paths
            .iter()
            .filter_map(|path| s.snap.files.get(path))
            .map(|f| f.size)
            .sum();
        let status = s.snap.status(e);
        storage = if status == "Pinned" {
            storage.item_el(
                "Status",
                row()
                    .center_y()
                    .gap(6.)
                    .child(icon(s, "circle-check", 16., p.success))
                    .child(p.label(status, 14., 500., p.success)),
            )
        } else if e.paused || w.paths.iter().any(|key| s.snap.errors.contains_key(key)) {
            let color = if e.paused { p.warning } else { p.danger };
            storage.item_el(
                "Status",
                p.label(status, 14., 500., color).wrap_anywhere().w_full(),
            )
        } else {
            storage.item("Status", status)
        }
        .item("IPFS size", bytes(size));
    }
    info = info
        .child(space())
        .child(rule(p))
        .child(inset())
        .child(p.label("Storage", 16., 600., p.fg))
        .child(el().h(if tight { 8. } else { 12. }))
        .child(storage.build(p.k));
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
            info = info.child(el().key(format!("asset-gap-{j}")).h(8.)).child(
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
                .h(44.)
                .gap(10.)
                .px(10.)
                .fill(p.k.c.layer_01)
                .hover(p.k.c.hover)
                .child(icon(s, icon_name, 15., p.muted))
                .child(p.label(name, 14., 500., p.fg).truncate().grow(1.).min_w(0.))
                .child(p.label(bytes(f.size), 13., 400., p.muted))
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
            .child(space())
            .child(rule(p))
            .child(inset())
            .child(p.label("Version history", 16., 600., p.fg));
        let key = w.key();
        for (v, (j, entry)) in s
            .lib
            .items
            .iter()
            .enumerate()
            .filter(|(_, e)| e.work.key() == key)
            .enumerate()
        {
            let label = format!("Version {}", v + 1);
            let version = if i == j {
                row()
                    .center_y()
                    .gap(6.)
                    .key(format!("version-{j}"))
                    .label(format!("{label}, current"))
            } else {
                press(p, format!("version-{j}"), &label, move |s, _| s.open_art(j))
            };
            info = info.child(el().h(8.)).child(
                version
                    .w_full()
                    .h(36.)
                    .child(p.label(label, 14., 500., p.fg))
                    .child(gap())
                    .child(p.label(date(entry.when), 13., 400., p.muted))
                    .child(if i == j {
                        icon(s, "check", 16., p.accent)
                    } else {
                        el()
                    }),
            )
        }
    }
    if !w.media().is_empty()
        && (w.token.is_some() || s.snap.files.get(w.media()).is_some_and(File::html))
    {
        let animation = s.playing_animation();
        let status = match (animation, s.player.network) {
            (_, true) => "HTTPS allowed",
            (true, false) => "HTTPS blocked",
            (false, false) => "Isolated",
        };
        let mut access = press(
            p,
            "access",
            format!("Playback · {status} · Change network access"),
            open(Panel::Network),
        )
        .w_full()
        .min_h(36.)
        .py(4.)
        .gap(8.)
        .focus_ring(2., -2., p.k.c.border_focus);
        let label = p.label("Playback", 16., 600., p.fg);
        let value = p.label(status, 14., 400., p.muted);
        access = if p.k.text_scale() > 1.3 {
            access.child(
                col()
                    .grow(1.)
                    .min_w(0.)
                    .gap(4.)
                    .child(label)
                    .child(value.wrap().w_full()),
            )
        } else {
            access.child(label).child(gap()).child(value)
        };
        info = info
            .child(space())
            .child(rule(p))
            .child(inset())
            .child(access.child(icon(s, "chevron-right", 16., p.muted)));
        if animation && (s.player.viewer.is_some() || s.headless) && s.player.error.is_empty() {
            let hint = match (s.player.network, s.player.requested_https) {
                (true, false) => "Isolated · No outside requests yet",
                (true, true) => "Not isolated · Outside request detected",
                (false, _) => "Isolated",
            };
            info = info.child(
                p.label(hint, 12., 400., p.muted)
                    .key("network-hint")
                    .wrap()
                    .w_full(),
            );
        }
    }
    if !broken(w) && !s.player.error.is_empty() {
        info = info
            .child(inset())
            .child(
                p.label(&s.player.error, 13., 400., p.danger)
                    .wrap_anywhere()
                    .w_full(),
            )
            .child(el().h(8.))
            .child(row().child(small(p, "reload", "Retry playback", move |s, _| s.play(i))));
    }
    // A native slot can only be mounted once. Use the poster behind overlays.
    let visual = if s.panel == Panel::None {
        media(s, p, w, z, z)
    } else {
        media_preview(s, p, w, z, z)
    };
    let base = col().w_full().grow(1.).min_h(0.).px(pad).child(bar).child(
        row()
            .w_full()
            .grow(1.)
            .min_h(0.)
            .gap(gutter)
            .child(visual.key("artwork-media"))
            .child(
                col()
                    .w(side)
                    .h_full()
                    .child(scroll("art-info").child(info).child(el().h(20.))),
            ),
    );
    (base, w.collection.clone())
}
