mod nodes;
pub(super) mod pins;

use super::*;
use crate::app::files::LocalPin;
use rune_kit_core::{Checkbox, SegmentedControl, Switch, headless::Dialog};

const DIALOG_INSET: f32 = 16.;
const VIEWER_BAR_HEIGHT: f32 = 56.;

fn dismiss(s: &mut State, _: &mut Tx) {
    s.back()
}
fn caption(t: &str, p: Style) -> El {
    p.label(t, 13., 400., p.muted).wrap().w_full()
}
fn actions(p: Style, ok: &str, f: impl Fn(&mut State, &mut Tx) + 'static) -> El {
    confirmation(p, ok, B::Submit, f)
}
fn confirmation(p: Style, ok: &str, variant: B, f: impl Fn(&mut State, &mut Tx) + 'static) -> El {
    row()
        .w_full()
        .gap(12.)
        .center_y()
        .child(gap())
        .child({
            let cancel = action(p, "cancel", "Cancel", B::Ghost, Size::Regular, dismiss);
            if matches!(variant, B::Danger) {
                cancel.autofocus()
            } else {
                cancel
            }
        })
        .child(action(p, "confirm", ok, variant, Size::Regular, f))
}
fn dialog_scroll(body: El) -> El {
    col()
        .key("dialog-scroll")
        .w_full()
        .shrink()
        .min_h(0.)
        .scroll(ScrollSpec {
            stick_bottom: false,
        })
        .child(body)
}
fn stack() -> El {
    col().w_full().gap(14.)
}
fn update_consent(p: Style) -> El {
    let body = stack()
        .child(
            p.label(
                "Archivist can check daily. You choose when to download and restart.",
                14.,
                400.,
                p.fg,
            )
            .w_full()
            .wrap(),
        )
        .child(caption(
            "The update server sees your IP address. Checks omit accounts, files and node details.",
            p,
        ))
        .child(caption("You can change this in Settings → Updates.", p));
    let choose = |enabled| {
        move |s: &mut State, _: &mut Tx| {
            s.set_auto_updates(enabled);
            s.panel = Panel::None
        }
    };
    let details = dialog_scroll(body)
        .label("About automatic checks")
        .focusable(true)
        .focus_ring(2., 2., p.k.c.border_focus);
    stack().child(details).child(
        row()
            .w_full()
            .center_y()
            .gap(12.)
            .child(gap())
            .child(btn(p, "update-decline", "No thanks", choose(false)).autofocus())
            .child(primary(p, "update-enable", "Check daily", choose(true))),
    )
}
fn settings(s: &State, p: Style) -> El {
    let themes = SegmentedControl::new(
        &["System", "Light", "Dark"],
        Some(usize::from(s.lib.settings.theme)),
    )
    .label("Appearance")
    .segment_size(p.k.text_size(90.).min(156.), p.k.text_size(20.) + 12.)
    .on_pick(|s: &mut State, i, tx| {
        s.lib.settings.theme = i as u8;
        tx.set_color_scheme([ColorScheme::System, ColorScheme::Light, ColorScheme::Dark][i]);
        s.save()
    })
    .build(p.k)
    .key("appearance");
    let login = Switch::new(s.lib.settings.login)
        .control_size(Size::Small)
        .label("Launch at login")
        .hide_label()
        .on_toggle(|s: &mut State| {
            let enabled = !s.lib.settings.login;
            match set_login_item(enabled) {
                Ok(_) => {
                    s.lib.settings.login = enabled;
                    s.save()
                }
                Err(e) => s.notice = format!("Login item: {e:?}"),
            }
        })
        .build(p.k)
        .key("login");
    let large = p.k.text_scale() > 1.3;
    let setting = |label: &str, control: El| {
        let text = p.label(label, 14., 500., p.fg);
        if large && label == "Appearance" {
            col().w_full().gap(8.).child(text).child(control)
        } else {
            row()
                .w_full()
                .center_y()
                .child(text)
                .child(gap())
                .child(control)
        }
    };
    let mut body = scroll("preferences")
        .pt(3.)
        .px(3.)
        .gap(12.)
        .child(setting("Appearance", themes))
        .child(setting("Launch at login", login))
        .child(caption(
            "Appearance and login changes apply immediately.",
            p,
        ))
        .child(rule(p))
        .child(updates::settings(s, p))
        .child(rule(p))
        .child(nodes::list(s, p));
    let folder = press(p, "folder", "Open data folder", |s, _| {
        if let Err(e) = open::that(&s.root) {
            s.notice = e.to_string()
        }
    })
    .min_h(32.)
    .help(s.root.display().to_string())
    .child(icon(s, "folder", 16., p.accent))
    .child(p.label("Open data folder", 14., 500., p.accent))
    .child(icon(s, "arrow-up-right", 14., p.accent));
    let quit = action(
        p,
        "quit",
        "Quit Archivist",
        B::Outline,
        Size::Regular,
        |_, tx| tx.quit(),
    );
    let utilities = if large {
        col().child(row().child(folder)).child(row().child(quit))
    } else {
        row()
            .w_full()
            .center_y()
            .child(folder)
            .child(gap())
            .child(quit)
    };
    let active_lookup = s.initial_sync.is_some() && s.importing;
    let heading = p.label("Ethereum connections", 16., 600., p.fg);
    let rpc = field(
        s,
        p,
        &s.rpc,
        "rpc",
        "EVM.NOW by default",
        |s| &mut s.rpc,
        save_connections,
    );
    // At large text sizes the introduction alone can fill the viewport.
    let (heading, rpc) = if large {
        (heading, rpc.key("ethereum-connections"))
    } else {
        (heading.key("ethereum-connections"), rpc)
    };
    body = body
        .child(rule(p))
        .child(heading)
        .child(caption(
            if active_lookup {
                "Changes apply to your next lookup. This sync will keep using its current connection."
            } else {
                "By default, Archivist relays RPC calls and collection lookups to EVM.NOW. PublicNode is the backup for RPC."
            },
            p,
        ))
        .child(rpc)
        .child(caption(
            "Paste a custom URL or an EVM.NOW RPC key. Archivist saves the full URL locally, including credentials.",
            p,
        ))
        .child(field(
            s,
            p,
            &s.api,
            "api",
            "EVM.NOW by default",
            |s| &mut s.api,
            save_connections,
        ))
        .child(caption(
            "Your key goes directly to EVM.NOW for collection lookups during this session only.",
            p,
        ))
        .child(utilities.gap(12.))
        .child(el().h(4.));
    let controls = if ethereum_edited(s) {
        actions(p, "Save Ethereum settings", save_connections)
    } else {
        row()
            .w_full()
            .child(gap())
            .child(primary(p, "confirm", "Done", save_connections))
    };
    // The shortcut opens the same scrollable preferences at the Ethereum fields.
    // Keep room for the rest of Settings at larger text sizes.
    let height = if s.focus_rpc && !large { 395. } else { 590. };
    stack().h(height).child(body).child(rule(p)).child(controls)
}

fn ethereum_edited(s: &State) -> bool {
    s.api.text != s.key_value || s.rpc.text != s.lib.settings.rpc
}

fn save_connections(s: &mut State, tx: &mut Tx) {
    if !ethereum_edited(s) {
        return s.back();
    }
    s.settings();
    if let Some((key, _)) = &s.field_error {
        tx.focus_in_and_reveal(*key, "input", true)
    }
}

fn source(s: &State, p: Style, f: &File, preview: &crate::preview::TextPreview) -> El {
    let count = preview.count();
    let page = preview.page;
    let mut bar = row().w_full().center_y().gap(6.).child(
        p.label(
            if f.json() { "Metadata" } else { "HTML source" },
            14.,
            600.,
            p.fg,
        )
        .grow(1.)
        .min_w(0.)
        .truncate(),
    );
    if count > 1 {
        if page > 0 {
            bar = bar.child(glyph(
                s,
                p,
                "chevron-left",
                "prev-source",
                "Previous page",
                |s, _| {
                    if let Some(t) = &mut s.file_text {
                        t.page = t.page.saturating_sub(1);
                    }
                },
            ));
        }
        bar = bar.child(p.label(format!("{} / {count}", page + 1), 12., 400., p.muted));
        if page + 1 < count {
            bar = bar.child(glyph(
                s,
                p,
                "chevron-right",
                "next-source",
                "Next page",
                |s, _| {
                    if let Some(t) = &mut s.file_text {
                        t.page = (t.page + 1).min(t.count() - 1);
                    }
                },
            ));
        }
    }
    bar = bar.child(glyph(
        s,
        p,
        "copy",
        "copy-source",
        if f.json() { "Copy JSON" } else { "Copy HTML" },
        |s, tx| {
            if let Some(t) = &s.file_text {
                s.copy(tx, &t.original.clone());
            }
        },
    ));
    if f.html() {
        bar = bar.child(primary(p, "play-html", "Play HTML", |s, _| {
            s.play_html(false)
        }));
    }
    col().w_full().grow(1.).min_h(0.).gap(7.).child(bar).child(
        scroll(&format!("source-{}-{page}", f.cid))
            .padding(14.)
            .fill(p.soft)
            .radius(6.)
            .child(
                text(preview.visible().to_owned())
                    .key("source-text")
                    .font(
                        TextStyle::new(p.k.text_size(13.), 400.)
                            .mono()
                            .lh(p.k.text_size(20.)),
                    )
                    .color(p.fg)
                    .w_full()
                    .wrap_anywhere()
                    .selectable(true),
            ),
    )
}
fn html(s: &State, p: Style, width: f32, available: f32) -> El {
    let player = s.file_player.as_ref().unwrap_or(&s.player);
    let title = s.file.as_ref().map_or_else(String::new, |f| short(&f.name));
    let bar_height = VIEWER_BAR_HEIGHT.max(p.k.text_size(32.) + 12.);
    let height = available - bar_height;
    let online = player.network;
    let bar = row()
        .w_full()
        .h(bar_height)
        .px(12.)
        .center_y()
        .gap(5.)
        .child(
            press(p, "back-html", "Back to file", dismiss)
                .h(32.)
                .px(6.)
                .gap(3.)
                .child(icon(s, "chevron-left", 13., p.muted))
                .child(p.label("Back", 12., 400., p.muted)),
        )
        .child(
            p.label(title, 14., 600., p.fg)
                .truncate()
                .grow(1.)
                .min_w(0.),
        )
        .child(
            press(
                p,
                "html-access",
                if online {
                    "HTTPS allowed · Change network access"
                } else {
                    "Isolated · Change network access"
                },
                open(Panel::HtmlNetwork),
            )
            .min_h(32.)
            .px(6.)
            .help("Change network access")
            .child(p.label(
                if online { "HTTPS allowed" } else { "Isolated" },
                14.,
                500.,
                p.fg,
            ))
            .child(icon(s, "chevron-right", 15., p.muted)),
        )
        .child(glyph(
            s,
            p,
            "refresh-cw",
            "restart-html",
            "Restart HTML",
            move |s, _| s.play_html(online),
        ))
        .child(glyph(
            s,
            p,
            "maximize-2",
            "fullscreen-html",
            "Expand HTML",
            State::toggle_expanded,
        ))
        .child(glyph(
            s,
            p,
            "x",
            "close-html",
            "Close HTML and file",
            |s, _| {
                s.back();
                s.back();
            },
        ));
    let body = html_media(s, p, width, height);
    col()
        .key("html-view")
        .modal(true, |s: &mut State| s.back())
        .role("dialog")
        .label("Interactive HTML")
        .w(width)
        .fill(p.bg)
        .radius(10.)
        .child(bar)
        .child(body)
}
pub(super) fn html_media(s: &State, p: Style, width: f32, height: f32) -> El {
    let player = s.file_player.as_ref().unwrap_or(&s.player);
    if let Some(v) = &player.viewer {
        v.element(width, height)
    } else {
        el().size(width, height).center().child(
            p.label(
                if player.error.is_empty() {
                    "Opening interactive HTML…"
                } else {
                    &player.error
                },
                14.,
                400.,
                if player.error.is_empty() {
                    p.muted
                } else {
                    p.danger
                },
            )
            .wrap()
            .w(width * 0.8),
        )
    }
}

fn detail(s: &State, p: Style, f: &File) -> El {
    let cid = f.cid.clone();
    let format = if f.dir {
        "Directory"
    } else if f.json() {
        "JSON"
    } else if f.html() {
        "HTML"
    } else {
        f.image_type().unwrap_or("File")
    };
    let mut details = stack()
        .child(
            p.label(&f.name, 16., 600., p.fg)
                .wrap_anywhere()
                .w_full()
                .selectable(true),
        )
        .child(
            rune_kit_core::DescriptionList::new()
                .label("File details")
                .selectable(true)
                .item(
                    "Format",
                    if f.image_type().is_some() {
                        format.to_uppercase()
                    } else {
                        format.to_owned()
                    },
                )
                .item("Size", bytes(f.size))
                .item_el(
                    "Content ID",
                    row()
                        .w_full()
                        .center_y()
                        .gap(8.)
                        .child(
                            text(&cid)
                                .font(p.k.ty.mono)
                                .color(p.fg)
                                .selectable(true)
                                .wrap_anywhere()
                                .grow(1.)
                                .min_w(0.),
                        )
                        .child(glyph(
                            s,
                            p,
                            "copy",
                            "copy",
                            "Copy full CID",
                            move |s, tx| s.copy(tx, &cid),
                        )),
                )
                .build(p.k),
        );
    if s.file_text.is_none() && f.html() && !s.previewing {
        details = details.child(row().child(primary(p, "play-html", "Play HTML", |s, _| {
            s.play_html(false)
        })));
    }
    if !s.file_message.is_empty() {
        details = details.child(caption(&s.file_message, p).key("file-message"));
    }
    if let Some(i) = s.images.get(&f.cid) {
        details = details.child(
            el().key("file-preview")
                .w_full()
                .h(168.)
                .shrink()
                .min_h(0.)
                .pixels_fit(i.image.pixels(), SurfaceFit::Fit),
        )
    }
    let a = if let Some(t) = &s.file_text {
        stack()
            .h(650.)
            .child(dialog_scroll(details).max_h(220.))
            .child(source(s, p, f, t).key("file-source"))
    } else {
        stack().child(dialog_scroll(details))
    };
    if s.previewing {
        return a.child(actions(
            p,
            if f.dir { "Pin directory" } else { "Pin file" },
            |s, _| s.pin_file(),
        ));
    }
    let mut r = row().key("file-actions").w_full().center_y().gap(10.);
    let direct = s.lib.items.iter().position(|e| {
        e.work.token.is_none()
            && (e.work.fingerprint == f.cid
                || s.snap
                    .files
                    .get(&e.work.fingerprint)
                    .is_some_and(|item| item.cid == f.cid))
    });
    let artwork = s
        .lib
        .items
        .iter()
        .rposition(|e| {
            e.work.token.is_some()
                && e.work
                    .paths
                    .iter()
                    .any(|k| s.snap.files.get(k).is_some_and(|x| x.cid == f.cid))
        })
        .or_else(|| direct.filter(|&i| s.snap.is_art(&s.lib.items[i].work)));
    if let Some(i) = artwork {
        r = r.child(if s.view_idx.is_some() {
            back_link(s, p, "go-art", "Back to artwork", dismiss)
        } else {
            navigation(s, p, "go-art", "Show artwork", move |s, _| {
                s.goto(Tab::Gallery);
                s.open_art(i)
            })
        })
    }
    if let Some(i) = direct {
        r = r.child(
            press(p, "unpin", "Unpin…", move |s, _| s.confirm_remove(i))
                .min_h(32.)
                .px(6.)
                .child(icon(s, "pin-off", 16., p.danger))
                .child(p.label("Unpin…", 14., 500., p.danger)),
        )
    } else if artwork.is_none() {
        r = r.child(btn(p, "manage", "Pin across nodes", |s, _| s.pin_file()))
    }
    let file = f.clone();
    a.child(
        r.child(gap())
            .child(primary(p, "export", "Save a copy", move |s, _| {
                s.export(file.clone())
            })),
    )
}
fn scope(s: &State, p: Style) -> El {
    let Some(src) = &s.scope else { return el() };
    let mode = SegmentedControl::new(&["Account", "Collection"], Some(usize::from(!src.account)))
        .label("Import as")
        .segment_key(0, "scope-account")
        .segment_key(1, "scope-collection")
        .segment_size(p.k.text_size(108.), p.k.text_size(20.) + 12.)
        .on_pick(|s: &mut State, index, _| {
            if let Some(source) = &mut s.scope {
                source.account = index == 0;
                s.field_error = None;
                s.notice.clear();
            }
        })
        .build(p.k)
        .key("switch-mode");
    let submit = |s: &mut State, _: &mut Tx| {
        if let Some(source) = s.scope.clone() {
            if !source.account && s.ids.text.trim().is_empty() {
                s.panel = Panel::ConfirmSync
            } else {
                s.scan(source)
            }
        }
    };
    let mut body = stack()
        .child(
            p.label(&src.title, 17., 600., p.fg)
                .w_full()
                .wrap_anywhere(),
        )
        .child(
            text(&src.address)
                .font(p.k.ty.mono)
                .color(p.muted)
                .w_full()
                .wrap_anywhere()
                .selectable(true),
        )
        .child(
            row()
                .w_full()
                .center_y()
                .gap(10.)
                .child(p.label("Import as", 14., 500., p.fg))
                .child(gap())
                .child(mode),
        );
    let ok = if src.account {
        body = body.child(caption("Review the artworks held by this address before pinning. No wallet connection or signature is required.",p));
        "Find artworks"
    } else {
        let standard = if src.multi { "ERC-1155" } else { "ERC-721" };
        body = body
            .child(field(
                s,
                p,
                &s.ids,
                "token-ids",
                "42, 118, 200-250",
                |s| &mut s.ids,
                submit,
            ))
            .child(caption(
                &format!("Leave blank to review the entire {standard} collection."),
                p,
            ));
        if s.ids.text.trim().is_empty() {
            "Review collection"
        } else {
            "Review selected IDs"
        }
    };
    stack()
        .child(dialog_scroll(body.key(if src.account {
            "account-scope"
        } else {
            "collection-scope"
        })))
        .child(actions(p, ok, submit))
}
fn review(s: &State, p: Style) -> El {
    if s.scan.is_some() {
        return stack().child(caption(&s.progress, p)).child(
            row()
                .w_full()
                .child(btn(p, "cancel-scan", "Cancel scan", |s, _| {
                    s.cancel_scan();
                    s.back()
                }))
                .child(gap())
                .child(primary(p, "background", "Run in background", |s, _| {
                    s.goto(Tab::Activity)
                })),
        );
    }
    let r = &s.review;
    let Some(src) = &r.source else {
        return row().child(back_link(
            s,
            p,
            "try-again",
            "Back to Pin",
            open(Panel::Pin),
        ));
    };
    if let Some(cards) = pins::token_review(s, p) {
        return cards;
    }
    let hidden = r.rows.iter().filter(|w| !w.spam.is_empty()).count();
    let mut list = col().w_full().gap(6.).child(caption(
        &format!(
            "{}   ·   {} to review   ·   {} saved   ·   {} unavailable",
            short(&src.title),
            r.rows.len(),
            r.old,
            r.failed.len()
        ),
        p,
    ));
    if let Some(ids) = &r.token_input {
        list = list
            .child(caption(&src.address, p).wrap_anywhere().selectable(true))
            .child(
                row()
                    .w_full()
                    .center_y()
                    .gap(8.)
                    .child(
                        p.label(format!("Token IDs · {ids}"), 13., 400., p.muted)
                            .min_w(0.)
                            .grow(1.)
                            .truncate(),
                    )
                    .child(small(p, "edit-ids", "Edit token IDs", |s, _| {
                        pins::edit_tokens(s)
                    })),
            );
    } else if !r.notes.is_empty() {
        list = list.child(caption(&r.notes, p));
    }
    if !r.failed.is_empty() {
        list = list.child(row().child(small(
            p,
            "retry-metadata",
            "Retry unavailable tokens",
            |s, _| s.retry_metadata(),
        )))
    }
    if r.removed > 0 {
        list = list.child(caption(
            &format!(
                "{} previously seen tokens absent from this scan. Existing pins stay in your library.",
                r.removed
            ),
            p,
        ))
    }
    if hidden > 0 {
        let selected_spam = r
            .rows
            .iter()
            .enumerate()
            .filter(|(i, w)| !w.spam.is_empty() && r.selected.contains(i))
            .count();
        let title = if !r.hidden && selected_spam != 0 {
            format!("Show suspected spam ({hidden} · {selected_spam} selected)")
        } else {
            format!("Show suspected spam ({hidden})")
        };
        list = list.child(
            row()
                .center_y()
                .w_full()
                .gap(12.)
                .py(2.)
                .child(p.label(&title, 14., 500., p.fg).grow(1.).min_w(0.).wrap())
                .child(
                    Switch::new(r.hidden)
                        .label(title)
                        .hide_label()
                        .control_size(Size::Small)
                        .on_toggle_tx(|s: &mut State, tx| {
                            s.review.hidden = !s.review.hidden;
                            s.review.page = 0;
                            tx.scroll_to_instant("review", 0., 0.);
                            s.load_thumbs()
                        })
                        .build(p.k)
                        .min_h(if p.k.touch_controls() { 44. } else { 28. })
                        .key("spam"),
                ),
        );
    }
    let groups = r.groups();
    let mut offset = 0;
    let visible: Vec<_> = groups.values().flatten().copied().collect();
    let total = visible.len() + r.failed.len();
    let page = r.page.min(total.saturating_sub(1) / 50);
    let mut known = HashSet::new();
    let mut versions = HashSet::new();
    for e in &s.lib.items {
        let Some(t) = &e.work.token else { continue };
        if src.account || t.contract == src.address {
            known.insert((&t.contract, &t.id));
            if !src.account {
                versions.insert((&t.id, &e.work.fingerprint));
            }
        }
    }
    for ((group, contract), keys) in groups {
        let group = if !group.is_empty() {
            group
        } else if !contract.is_empty() {
            contract
        } else {
            "Untitled collection"
        };
        let start = offset;
        offset += keys.len();
        if offset <= page * 50 || start >= (page + 1) * 50 {
            continue;
        }
        let checked = keys.iter().filter(|i| r.selected.contains(i)).count();
        let selected = checked == keys.len();
        let set = keys.clone();
        let label = row()
            .w_full()
            .center_y()
            .gap(8.)
            .child(
                p.label(group, 14., 600., p.fg)
                    .truncate()
                    .grow(1.)
                    .min_w(0.),
            )
            .child(p.label(format!("{checked} of {}", keys.len()), 13., 400., p.muted));
        list = list.child(rule(p)).child(
            Checkbox::new(selected)
                .indeterminate(checked > 0 && !selected)
                .label(group)
                .content(label)
                .on_toggle(move |s: &mut State| {
                    for &i in &set {
                        if selected {
                            s.review.selected.remove(&i);
                        } else {
                            s.review.selected.insert(i);
                        }
                    }
                })
                .build(p.k)
                .key(format!("collection-{}", keys[0]))
                .w_full()
                .px(8.)
                .py(10.)
                .fill(p.k.c.layer_01)
                .radius(6.)
                .hover(p.k.c.hover),
        );
        for i in keys
            .into_iter()
            .skip((page * 50).saturating_sub(start))
            .take(((page + 1) * 50) - start.max(page * 50))
        {
            let w = &r.rows[i];
            let Some(token) = &w.token else { continue };
            let sub = if !w.spam.is_empty() {
                format!("Suspected spam · {}", w.spam)
            } else if !src.account && versions.contains(&(&token.id, &w.fingerprint)) {
                "Already saved · keep an individual pin".into()
            } else if known.contains(&(&token.contract, &token.id)) {
                "New version · keeps the original".into()
            } else {
                format!(
                    "#{}   ·   {}",
                    token.id,
                    collections::count(w.paths.len(), "IPFS link")
                )
            };
            let item = row()
                .w_full()
                .center_y()
                .gap(12.)
                .child(thumb(s, p, &w.image, 40., true))
                .child(
                    col()
                        .grow(1.)
                        .min_w(0.)
                        .gap(2.)
                        .child(p.label(&w.title, 14., 500., p.fg).truncate())
                        .child(
                            p.label(
                                &sub,
                                13.,
                                400.,
                                if w.spam.is_empty() {
                                    p.muted
                                } else {
                                    p.warning
                                },
                            )
                            .wrap_anywhere()
                            .w_full(),
                        ),
                );
            list = list.child(
                Checkbox::new(r.selected.contains(&i))
                    .label(&w.title)
                    .description(sub)
                    .content(item)
                    .on_toggle(move |s: &mut State| {
                        if !s.review.selected.remove(&i) {
                            s.review.selected.insert(i);
                        }
                    })
                    .build(p.k)
                    .key(format!("select-{i}"))
                    .w_full()
                    .px(8.)
                    .py(6.)
                    .radius(6.)
                    .hover(p.k.c.hover),
            )
        }
    }
    for (_, f) in r
        .failed
        .iter()
        .skip((page * 50).saturating_sub(offset))
        .take(((page + 1) * 50).saturating_sub(offset.max(page * 50)))
    {
        list = list.child(p.label(f, 13., 400., p.danger).wrap_anywhere().w_full())
    }
    let selected = visible.iter().filter(|i| r.selected.contains(i)).count();
    let all = !visible.is_empty() && selected == visible.len();
    let select = Checkbox::new(all)
        .label("Select all visible")
        .indeterminate(selected > 0 && !all)
        .disabled(visible.is_empty())
        .on_toggle(move |s: &mut State| {
            for &i in &visible {
                if all {
                    s.review.selected.remove(&i);
                } else {
                    s.review.selected.insert(i);
                }
            }
        })
        .build(p.k)
        .key("all");
    let mut controls = row().w_full().center_y().gap(10.).child(select);
    if !r.selected.is_empty() && (!all || selected != r.selected.len()) {
        controls = controls.child(
            action(p, "clear", "Clear", B::Ghost, Size::Small, |s, _| {
                s.review.selected.clear()
            })
            .label("Clear all selections"),
        );
    }
    stack()
        .max_h(630.)
        .child(paginated(
            dialog_scroll(list).key("review"),
            p,
            page,
            total,
            50,
            |s, i| s.review.page = i,
        ))
        .child(rule(p))
        .child(
            controls.child(gap()).child(
                primary(
                    p,
                    "import",
                    &match r.selected.len() {
                        n if !src.account => {
                            format!("Pin {}", collections::count(n, "token"))
                        }
                        0 => "Save source".into(),
                        n if p.k.text_scale() > 1.5 => format!("Save {n}"),
                        n => format!("Save {}", collections::count(n, "artwork")),
                    },
                    |s, _| s.accept(),
                )
                .disabled(r.selected.is_empty() && !src.account),
            ),
        )
}
fn sources(s: &State, p: Style) -> El {
    let choice = |target: El, title: &str, subtitle: Option<String>, selected: bool| {
        let mut name = row().w_full().center_y().gap(8.).child(
            p.label(title, 15., 500., p.fg)
                .shrink()
                .min_w(0.)
                .truncate(),
        );
        let mut target = target
            .min_h(44.)
            .px(8.)
            .py(8.)
            .focus_ring(2., -2., p.k.c.border_focus);
        if selected {
            target = target.current(Current::True);
            name = name.child(
                icon(s, "check", p.k.text_size(17.).min(24.), p.accent).key("current-source"),
            );
        }
        let mut text = col().grow(1.).min_w(0.).gap(2.).child(name);
        if let Some(subtitle) = subtitle {
            text = text.child(p.label(subtitle, 13., 400., p.muted).w_full().truncate());
        }
        target.child(text)
    };
    let mut list = col().w_full().gap(4.).child(choice(
        press(p, "all-accounts", "All sources", |s, _| {
            s.select_account(String::new())
        })
        .w_full(),
        "All sources",
        None,
        s.lib.active_account.is_empty(),
    ));
    if s.lib.sources.is_empty() {
        list = list.child(caption(
            "Add a wallet or Ethereum artwork to get started.",
            p,
        ));
    }
    for wallets in [true, false] {
        if wallets && s.lib.sources.iter().any(|src| src.account) {
            list = list.child(caption("Wallets", p))
        }
        if !wallets && !s.lib.manual.is_empty() {
            list = list
                .child(rule(p))
                .child(caption("Pinned", p))
                .child(choice(
                    press(p, "all-pinned", "All pinned artworks", |s, _| {
                        s.select_account(crate::library::PINNED.into())
                    })
                    .w_full(),
                    "All pinned artworks",
                    None,
                    s.lib.active_account == crate::library::PINNED,
                ));
        }
        for (i, src) in s
            .lib
            .sources
            .iter()
            .enumerate()
            .filter(|(_, src)| src.account == wallets)
        {
            let address = src.address.clone();
            let account = src.account;
            let kind = if account {
                "Wallet".to_string()
            } else if let Some(pins) = s.lib.manual.get(&address)
                && pins.sync.is_none()
            {
                collections::count(pins.ids.len(), "token")
            } else {
                "Entire collection".into()
            };
            let target = press(
                p,
                format!("source-{i}"),
                format!("{} · {kind} · {}", src.title, short(&src.address)),
                move |s, _| {
                    if account {
                        s.select_account(address.clone())
                    } else {
                        s.select_account(format!("pin:{address}"))
                    }
                },
            )
            .grow(1.)
            .min_w(0.);
            let entry = choice(
                target,
                &short(&src.title),
                Some(format!("{kind}   ·   {}", short(&src.address))),
                if account {
                    s.lib.active_account == src.address
                } else {
                    s.lib.active_account.strip_prefix("pin:") == Some(&src.address)
                },
            );
            let refresh = src.clone();
            list = list.child(rule(p)).child(
                row().w_full().center_y().gap(8.).child(entry).child(
                    btn(
                        p,
                        &format!("refresh-{i}"),
                        if account { "Refresh" } else { "Manage" },
                        move |s, _| {
                            if account {
                                s.refresh(refresh.clone())
                            } else {
                                s.manage_pins(&refresh.address)
                            }
                        },
                    )
                    .label(format!(
                        "{} {} · {}",
                        if account { "Refresh" } else { "Manage" },
                        src.title,
                        short(&src.address)
                    ))
                    .disabled(account && s.scan.is_some()),
                ),
            );
        }
    }
    stack()
        .child(dialog_scroll(list).key("source-list").max_h(340.))
        .child(rule(p))
        .child(actions(p, "Add", open(Panel::Add)))
}
fn refresh_options(s: &State, p: Style) -> El {
    let Some(source) = s.active_source() else {
        return el();
    };
    let count = collections::count(s.refresh_count(), "artwork");
    let last = s
        .lib
        .account_checks
        .get(&source.address)
        .filter(|check| check.checked_at > 0)
        .and_then(|check| jiff::Timestamp::from_second(check.checked_at).ok())
        .map(|date| {
            format!(
                "Last checked {}",
                date.to_zoned_datetime(jiff::tz::TimeZone::system())
                    .strftime("%b %-d at %H:%M")
            )
        })
        .unwrap_or_else(|| "No recent check".to_owned());
    let check =
        "Check ownership now and fetch metadata for new or changed tokens and missing media.";
    let force = "Reread metadata for every token. This can take several minutes and use significant RPC quota. Saved versions stay in your library.";
    let content = col()
        .w_full()
        .gap(6.)
        .child(
            p.label(
                format!("{}   ·   {count}", short(&source.title)),
                16.,
                600.,
                p.fg,
            )
            .w_full()
            .truncate(),
        )
        .child(caption(&last, p))
        .child(el().h(4.))
        .child(rule(p))
        .child(
            option_row(p, "check-now", "Check now", check, |s, _| {
                s.refresh_now(false)
            })
            .child(icon(s, "refresh-cw", 17., p.muted)),
        )
        .child(rule(p))
        .child(
            option_row(p, "force-refresh", "Force refresh", force, |s, _| {
                s.refresh_now(true)
            })
            .child(icon(s, "refresh-cw", 17., p.warning)),
        );
    stack()
        .child(dialog_scroll(content))
        .child(row().w_full().child(gap()).child(action(
            p,
            "cancel",
            "Cancel",
            B::Ghost,
            Size::Regular,
            dismiss,
        )))
}

fn collection_options(s: &State, p: Style) -> El {
    col()
        .w_full()
        .gap(6.)
        .child(
            p.label(s.lib.name(&s.action_contract), 17., 600., p.fg)
                .w_full()
                .wrap_anywhere(),
        )
        .child(
            text(&s.action_contract)
                .font(p.k.ty.mono)
                .color(p.muted)
                .wrap_anywhere()
                .w_full()
                .selectable(true),
        )
        .child(el().h(4.))
        .child(rule(p))
        .child(if s.lib.manual.contains_key(&s.action_contract) {
            let address = s.action_contract.clone();
            option_row(
                p,
                "manage-pins",
                "Manage pins",
                "View the works pinned directly from this contract.",
                move |s, _| s.manage_pins(&address),
            )
            .child(icon(s, "chevron-right", 16., p.muted))
        } else {
            el()
        })
        .child(
            option_row(
                p,
                "hide-collection",
                "Hide collection",
                "Hide across all sources and keep the files pinned.",
                |s, _| s.hide_collection(false),
            )
            .child(icon(s, "eye-off", 17., p.muted)),
        )
        .child(rule(p))
        .child(
            option_row(
                p,
                "remove-collection",
                "Remove collection…",
                "Remove all versions and unpin files used only by this collection.",
                open(Panel::DropCollection),
            )
            .child(icon(s, "chevron-right", 16., p.muted)),
        )
}

fn manage_collections(s: &State, p: Style) -> El {
    let mut list = col().w_full().gap(10.);
    if s.lib.hidden.is_empty() && s.lib.removed.is_empty() {
        list = list.child(
            col()
                .w_full()
                .gap(6.)
                .key("manage-help")
                .child(
                    p.label("No hidden or removed collections", 15., 500., p.fg)
                        .w_full()
                        .wrap(),
                )
                .child(caption(
                    "Use the … menu to hide or remove a collection. Hiding keeps its pins.",
                    p,
                )),
        );
    }
    for (removed, entries) in [(false, &s.lib.hidden), (true, &s.lib.removed)] {
        if entries.is_empty() {
            continue;
        }
        let (heading, label) = if removed {
            ("Removed", "Allow import")
        } else {
            ("Hidden", "Show")
        };
        let mut group = col()
            .w_full()
            .gap(4.)
            .key(heading)
            .child(p.label(heading, 14., 600., p.muted));
        for (id, title) in entries {
            let contract = id.clone();
            let restore = move |s: &mut State, _: &mut Tx| {
                if removed {
                    s.lib.removed.remove(&contract);
                    s.notice = "Refresh the account to import this collection again.".into();
                } else {
                    s.lib.hidden.remove(&contract);
                }
                s.collection_page = 0;
                s.stats_page = 0;
                s.save();
                s.load_thumbs();
            };
            let name = col()
                .grow(1.)
                .min_w(0.)
                .gap(2.)
                .child(
                    p.label(title, 15., 500., p.fg)
                        .w_full()
                        .truncate()
                        .help(title.clone()),
                )
                .child(
                    text(short(id))
                        .font(p.k.ty.mono)
                        .color(p.muted)
                        .w_full()
                        .truncate()
                        .help(id.clone()),
                );
            group = group.child(rule(p).key(format!("line-{id}"))).child(
                row()
                    .key(format!("entry-{id}"))
                    .w_full()
                    .center_y()
                    .gap(12.)
                    .py(4.)
                    .child(name)
                    .child(
                        press(
                            p,
                            format!("restore-{id}"),
                            format!("{label} {title}"),
                            restore,
                        )
                        .min_h(32.)
                        .px(8.)
                        .focus_ring(2., -2., p.k.c.border_focus)
                        .child(p.label(label, 14., 500., p.accent)),
                    ),
            );
        }
        list = list.child(group);
    }
    if !s.lib.active_account.is_empty() {
        list = list.child(rule(p)).child(
            option_row(p, "all", "Show all accounts", "", |s, _| {
                s.select_account(String::new())
            })
            .child(icon(s, "chevron-right", 16., p.muted)),
        );
    }
    stack().child(dialog_scroll(list).key("filters").max_h(370.))
}

fn choose_local(s: &mut State, tx: &mut Tx) {
    let request = s.new_pin_request();
    let selected = move |s: &mut State, result: FileDialogFilesResult, _: &mut Tx| {
        if s.panel != Panel::Pin || s.pin_request != request || s.scan.is_some() {
            return;
        }
        match result {
            Ok(Some(paths)) => s.review_local(paths, false),
            Ok(None) => {}
            Err(error) => {
                s.notice.clear();
                s.field_error = Some((
                    "pin-picker",
                    format!("Couldn’t open the picker. Try again. {error}"),
                ));
            }
        }
    };
    #[cfg(target_os = "linux")]
    if !s.headless {
        return crate::picker::open(s, tx, selected);
    }
    let options = FileDialogOptions {
        title: "Choose files and folders to pin".into(),
        confirm_label: Some("Choose".into()),
        allow_directories: true,
        ..Default::default()
    };
    tx.open_files(options, selected)
}

fn local_pin(s: &State, p: Style, pin: &LocalPin) -> El {
    let has_folder = pin.items.iter().any(|(_, folder)| *folder);
    let mut warning = String::from(
        "IPFS is public. Anyone with a CID can download files and keep copies after you unpin them.",
    );
    if has_folder {
        warning.push_str(" This includes nested files and names.");
    }
    let mut items = col().w_full().gap(8.);
    for (i, (path, folder)) in pin.items.iter().enumerate() {
        let name = path
            .file_name()
            .unwrap_or(path.as_os_str())
            .to_string_lossy();
        let (symbol, kind) = if *folder {
            ("folder", "Folder")
        } else {
            ("file", "File")
        };
        items = items.child(
            row()
                .key(format!("pin-item-{i}"))
                .w_full()
                .center_y()
                .gap(8.)
                .child(
                    icon(s, symbol, p.k.text_size(16.).min(24.), p.muted)
                        .role("img")
                        .label(kind),
                )
                .child(
                    p.label(name, 15., 500., p.fg)
                        .key(format!("pin-name-{i}"))
                        .help(path.display().to_string())
                        .selectable(true)
                        .grow(1.)
                        .min_w(0.)
                        .wrap_anywhere(),
                ),
        );
    }
    let mut body = stack().child(items).child(caption(
        "Archivist syncs to connected nodes. Later edits aren’t included.",
        p,
    ));
    if has_folder {
        body = body.child(caption(
            "Archivist skips names starting with a dot. Symlinks and special files block pinning.",
            p,
        ));
    }
    let footer = row().key("local-pin-actions").w_full().center_y().gap(12.);
    let footer = if s.scan.is_some() {
        footer
            .child(
                p.label(&s.progress, 13., 400., p.muted)
                    .role("status")
                    .grow(1.)
                    .min_w(0.)
                    .truncate()
                    .help(s.progress.clone()),
            )
            .child(btn(p, "stop-pin", "Stop", |s, tx| {
                s.cancel_scan();
                tx.focus("change-pin", true)
            }))
    } else {
        let label = match pin.items.as_slice() {
            [(_, true)] => "Pin folder".to_owned(),
            [(_, false)] => "Pin file".to_owned(),
            items => format!("Pin {} items", items.len()),
        };
        let cancel = if pin.dropped {
            btn(p, "change-pin", "Cancel", dismiss).autofocus()
        } else {
            back_link(s, p, "change-pin", "Back", |s, tx| {
                s.local_pin = None;
                s.notice.clear();
                tx.focus("choose-local", true)
            })
        };
        footer
            .child(cancel)
            .child(gap())
            .child(primary(p, "pin-local", &label, |s, tx| {
                s.pin_local();
                if s.scan.is_some() {
                    tx.focus("stop-pin", true)
                }
            }))
    };
    stack()
        .child(
            p.label(warning, 14., 400., p.fg)
                .key("pin-disclosure")
                .w_full()
                .wrap(),
        )
        .child(
            dialog_scroll(body)
                .label("Selected items")
                .focusable(true)
                .focus_ring(2., 2., p.k.c.border_focus),
        )
        .child(footer)
}

fn pin(s: &State, p: Style) -> El {
    let picker = Button::new("Choose files and folders…")
        .variant(B::Neutral)
        .leading(icon(s, "folder", 16., p.fg))
        .disabled(s.scan.is_some())
        .on_press(choose_local)
        .build(p.k)
        .key("choose-local")
        .w_full()
        .press_on_return()
        .focus_ring(2., 2., p.k.c.border_focus);
    let footer = if s.scan.is_some() {
        row()
            .w_full()
            .center_y()
            .gap(12.)
            .child(
                p.label(&s.progress, 13., 400., p.muted)
                    .truncate()
                    .grow(1.)
                    .min_w(0.),
            )
            .child(btn(p, "cancel", "Stop", |s, _| s.cancel_scan()))
            .child(
                Button::new("Continue")
                    .variant(B::Submit)
                    .disabled(true)
                    .build(p.k)
                    .key("confirm"),
            )
    } else if !s.notice.is_empty() && crate::kubo::path(&s.input.text).is_some() {
        row()
            .w_full()
            .child(btn(p, "retry-file", "Retry preview", |s, _| s.lookup()))
            .child(gap())
            .child(primary(p, "queue-file", "Queue pin", |s, _| s.queue_file()))
    } else {
        actions(p, "Continue", |s, _| s.lookup())
    };
    let error = s.field_error.as_ref().filter(|(k, _)| *k == "pin-picker");
    stack()
        .child(
            rune_kit_core::Field::new()
                .error_opt(error.map(|(_, message)| message))
                .control(picker)
                .build(p.k),
        )
        .child(rule(p))
        .child(field(
            s,
            p,
            &s.input,
            "address",
            "Paste a CID, IPFS URL, Ethereum address or ENS name",
            |s| &mut s.input,
            |s, _| s.lookup(),
        ))
        .child(footer)
}

fn drop_collection(s: &State, p: Style) -> El {
    let body = stack()
        .child(p.label(s.lib.name(&s.action_contract),16.,600.,p.fg).w_full().wrap_anywhere())
        .child(text(&s.action_contract).font(p.k.ty.mono).color(p.muted).w_full().wrap_anywhere())
        .child(caption(
            "This stops collection sync, removes all versions across wallets and manual artwork pins, and unpins IPFS files used only by this collection. Shared and independent pins stay. Future scans will skip this collection until you restore it.",
            p,
        ));
    stack()
        .child(dialog_scroll(body))
        .child(confirmation(p, "Remove", B::Danger, |s, _| {
            s.hide_collection(true)
        }))
}

fn remove_item(s: &State, p: Style) -> El {
    let subject = s
        .remove_idx
        .and_then(|i| {
            let w = &s.lib.items.get(i)?.work;
            let version = s.lib.items[..=i]
                .iter()
                .filter(|e| e.work.key() == w.key())
                .count();
            Some(if w.token.is_some() {
                format!("{} · Version {version}", w.title)
            } else {
                w.title.clone()
            })
        })
        .unwrap_or_default();
    let body = stack()
        .child(p.label(subject,16.,600.,p.fg).wrap_anywhere().w_full())
        .child(caption("This removes the item and unpins files used only by it. Shared files and other independent pins stay pinned.", p));
    stack()
        .child(dialog_scroll(body))
        .child(confirmation(p, "Remove", B::Danger, |s, _| s.remove()))
}

pub(super) fn panel(
    s: &State,
    p: Style,
    w: f32,
    h: f32,
    insets: ChromeInsets,
    layer: &mut Vec<El>,
) {
    let inset = insets.top;
    // Dim the whole window, but center every dialog inside the content pane.
    // Native window controls and the status bar stay clear even at minimum size.
    let top = TITLEBAR_HEIGHT + DIALOG_INSET;
    let bottom = p.status_height() + DIALOG_INSET;
    let available = h - top - bottom;
    let overlay = el()
        .key("modal-overlay")
        .absolute(0., 0.)
        .w_full()
        .h_full()
        .pt(top + inset)
        .pb(bottom)
        .center()
        .fill(Color::BLACK.alpha(0.24));
    let apply_search = |s: &mut State, tx: &mut Tx| {
        s.query = TextEdit::new(s.search_draft.text.trim());
        s.panel = Panel::None;
        tx.scroll_to_instant(
            match s.tab {
                Tab::Files => "files-list/viewport",
                Tab::Gallery => "gallery-grid",
                Tab::Collections => "collections-grid",
                Tab::Activity => "jobs",
                Tab::Stats => "stats-list",
            },
            0.,
            0.,
        );
        if s.view_idx.is_some() {
            s.goto(Tab::Gallery)
        }
        s.reset_results()
    };
    let (title, content) = match s.panel {
        Panel::Add => ("Add", pins::add(s, p)),
        Panel::Contract => ("Add Ethereum artwork", pins::form(s, p)),
        Panel::ConfirmSync => ("Pin collection?", pins::confirm(s, p)),
        Panel::ManagePins => ("Manage pins", pins::manage(s, p)),
        Panel::Unpin => (
            if s.pins.remove_id.is_some() {
                "Unpin token?"
            } else {
                "Unpin collection?"
            },
            pins::unpin(s, p),
        ),
        Panel::Search => (
            "Search library",
            stack()
                .child(field(
                    s,
                    p,
                    &s.search_draft,
                    "search-input",
                    "Name, collection, CID or token ID",
                    |s| &mut s.search_draft,
                    apply_search,
                ))
                .child(actions(p, "Show results", apply_search)),
        ),
        Panel::Account => (
            "Add account",
            stack()
                .child(collections::account_form(s, p, "address"))
                .child(caption("Artwork hosts may see your IP address.", p)),
        ),
        Panel::Artwork => ("Artwork options", viewer::options(s, p)),
        Panel::Collection => ("Collection options", collection_options(s, p)),
        Panel::DropCollection => ("Remove collection?", drop_collection(s, p)),
        Panel::Pin => match &s.local_pin {
            Some(selection) => {
                let title = if s.scan.is_some() {
                    "Pinning to IPFS"
                } else {
                    "Pin to IPFS?"
                };
                (title, local_pin(s, p, selection))
            }
            None => ("Pin", pin(s, p)),
        },
        Panel::Settings => match &s.node_editor {
            Some(editor) => nodes::dialog(s, p, editor),
            None => ("Settings", settings(s, p)),
        },
        Panel::UpdateConsent => ("Check for updates automatically?", update_consent(p)),
        Panel::Scope => ("Pin", scope(s, p)),
        Panel::Review => (
            if s.review.source.as_ref().is_some_and(|src| !src.account) {
                "Review tokens"
            } else {
                "Review import"
            },
            review(s, p),
        ),
        Panel::Sources => ("Sources", sources(s, p)),
        Panel::Refresh => ("Refresh options", refresh_options(s, p)),
        Panel::Detail => ("File details", detail(s, p, s.file.as_ref().unwrap())),
        Panel::ExpandedArtwork | Panel::ExpandedHtml => {
            layer.push(viewer::expanded(s, p, w, h, insets));
            return;
        }
        Panel::Html => {
            layer.push(overlay.child(html(s, p, w - 64., available)));
            return;
        }
        Panel::Network | Panel::HtmlNetwork => {
            let file = s.panel == Panel::HtmlNetwork;
            let online = if file {
                s.file_player.as_ref().unwrap_or(&s.player).network
            } else {
                s.player.network
            };
            let (body, action) = if online {
                (
                    "Block external requests for this artwork? Playback will restart.",
                    "Block HTTPS",
                )
            } else {
                (
                    "Allow HTTPS requests for this artwork until you close it? Other websites may see your IP address. Playback will restart.",
                    "Allow and reload",
                )
            };
            (
                "Artwork network access",
                stack()
                    .child(dialog_scroll(caption(body, p)))
                    .child(actions(p, action, move |s, _| {
                        if file {
                            s.play_html(!online);
                            return;
                        }
                        s.panel = Panel::None;
                        s.player.network = !s.player.network;
                        if let Some(i) = s.view_idx {
                            s.play(i)
                        }
                    })),
            )
        }
        Panel::Remove => ("Remove from Archivist?", remove_item(s, p)),
        Panel::Filter => ("Manage collections", manage_collections(s, p)),
        Panel::None => return,
    };
    let content = if matches!(s.panel, Panel::Artwork | Panel::Account | Panel::Collection) {
        dialog_scroll(content)
    } else {
        content
    };
    let mut card = stack()
        .max_h(available)
        .w(if s.panel == Panel::Detail && s.file_text.is_some() {
            (w - 64.).min(760.)
        } else {
            (w - 48.).min(576. + (p.k.text_scale() - 1.).max(0.) * 248.)
        })
        .padding(if h < 680. { 20. } else { 24. })
        .gap(if h < 680. { 12. } else { 16. })
        .radius(13.)
        .shadow(6., 24., Color::BLACK.alpha(0.13))
        .fill(p.bg)
        .child(
            row()
                .w_full()
                .center_y()
                .child(p.label(title, 20., 600., p.fg).min_w(0.).shrink().wrap())
                .child(gap())
                .child(if s.copied.is_some() {
                    copied(p).shrink().min_w(0.).truncate().mr(12.)
                } else {
                    el().key("copy-idle")
                })
                .child(
                    glyph(s, p, "x", "close", "Close", dismiss)
                        .disabled(s.node_editor.as_ref().is_some_and(|e| e.busy)),
                ),
        )
        .child(
            content
                .key(match &s.node_editor {
                    Some(e) if e.confirming => "dialog-remove-node".to_owned(),
                    Some(_) => "dialog-edit-node".to_owned(),
                    None if s.panel == Panel::Review && s.scan.is_some() => {
                        "dialog-scan-progress".to_owned()
                    }
                    None => format!("dialog-body-{:?}", s.panel),
                })
                .shrink()
                .min_h(0.),
        );
    if !s.notice.is_empty() {
        card = card.child(
            col()
                .key("dialog-notice")
                .max_h(72.)
                .w_full()
                .scroll(ScrollSpec {
                    stick_bottom: false,
                })
                .child(
                    p.label(
                        &s.notice,
                        13.,
                        400.,
                        if s.panel == Panel::Filter {
                            p.muted
                        } else {
                            p.danger
                        },
                    )
                    .role("alert")
                    .selectable(true)
                    .wrap_anywhere()
                    .w_full(),
                ),
        )
    }
    let menu_width = match s.panel {
        Panel::Add => Some(p.k.text_size(316.).min(w - 48.)),
        Panel::Sources => Some(p.k.text_size(390.).min(w - 48.)),
        _ => None,
    };
    let placement = if let Some(width) = menu_width {
        let (left, y) = if s.panel == Panel::Add {
            (w - width - 56., 50.)
        } else {
            let left = match s.tab {
                Tab::Activity => w - pane_pad(w) - width,
                Tab::Stats => pane_pad(w) - 8.,
                _ => collections::dimensions(p, w).0 - 8.,
            };
            (left.max(20.).min(w - width - 20.), 110.)
        };
        card = card.w(width).padding(16.).gap(8.).max_h(h - y - bottom);
        col().pt(y + inset).pl(left.max(12.)).pb(bottom)
    } else {
        col().pt(top + inset).pb(bottom).center()
    };
    // Rune's standard dialog has symmetric margins. Reserve a taller top band for window chrome.
    Dialog::new("modal")
        .open(true)
        .modal(true)
        .label(title)
        .content_key("dialog")
        .click_outside(true)
        .on_close_tx(dismiss)
        .scrim(el().fill(Color::BLACK.alpha(if menu_width.is_some() {
            0.
        } else if p.k.dark {
            0.52
        } else {
            0.24
        })))
        .layer_box(placement)
        .content(card)
        .build(layer);
}
