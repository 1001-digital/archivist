use super::*;

const DIALOG_INSET: f32 = 16.;
const VIEWER_BAR_HEIGHT: f32 = 56.;

fn dismiss(s: &mut State, _: &mut Tx) {
    s.back()
}
fn caption(t: &str, p: Style) -> El {
    label(t, 13., 400., p.muted).wrap().w_full()
}
fn actions(p: Style, ok: &str, f: impl Fn(&mut State, &mut Tx) + 'static) -> El {
    row()
        .w_full()
        .gap(12.)
        .center_y()
        .child(gap())
        .child(btn(p, "cancel", "Cancel", dismiss))
        .child(primary(p, "confirm", ok, f))
}
fn stack() -> El {
    col().w_full().gap(14.)
}
fn settings(s: &State, p: Style) -> El {
    let mut themes = row()
        .w_full()
        .gap(8.)
        .center_y()
        .child(label("Appearance", 14., 500., p.fg))
        .child(gap());
    for (i, t) in ["System", "Light", "Dark"].into_iter().enumerate() {
        let mut b = btn(p, t, t, move |s, tx| {
            s.lib.settings.theme = i as u8;
            tx.set_color_scheme([ColorScheme::System, ColorScheme::Light, ColorScheme::Dark][i]);
            s.save()
        });
        if i == s.lib.settings.theme as usize {
            b = b.fill(p.soft)
        }
        themes = themes.child(b);
    }
    let mut a = scroll("preferences")
        .gap(12.)
        .child(themes)
        .child(
            press(p, "login", "Launch at login", |s, _| {
                let enabled = !s.lib.settings.login;
                match set_login_item(enabled) {
                    Ok(_) => {
                        s.lib.settings.login = enabled;
                        s.save()
                    }
                    Err(e) => s.notice = format!("Login item: {e:?}"),
                }
            })
            .w_full()
            .h(30.)
            .child(check(s, p, s.lib.settings.login))
            .child(label("Launch at login", 14., 400., p.fg)),
        )
        .child(rule(p))
        .child(label("IPFS nodes", 15., 550., p.fg));
    for n in &s.snap.nodes {
        a = a.child(caption(n, p))
    }
    if let Some(n) = &s.node {
        a = a.child(caption(
            &format!(
                "{}   ·   {} peers   ·   {} stored",
                n.0,
                s.snap.peers,
                bytes(s.snap.bytes)
            ),
            p,
        ))
    }
    let rpc_label = url::Url::parse(s.rpc.text.trim())
        .ok()
        .and_then(|u| {
            u.host_str()
                .map(|host| format!("Ethereum mainnet RPC   ·   {host}"))
        })
        .unwrap_or_else(|| "Ethereum mainnet RPC".into());
    a = a
        .child(field(
            p,
            &s.external,
            "external",
            "Optional local Kubo API, e.g. http://127.0.0.1:5001",
            |s| &mut s.external,
            |s, _| s.settings(),
        ))
        .child(caption(
            "Only pins managed here sync across nodes. Other pins stay local.",
            p,
        ))
        .child(rule(p))
        .child(label(rpc_label, 14., 500., p.fg).w_full().truncate())
        .child(field(
            p,
            &s.rpc,
            "rpc",
            "Ethereum mainnet RPC URL",
            |s| &mut s.rpc,
            |s, _| s.settings(),
        ))
        .child(label("EVM.NOW discovery API key", 14., 500., p.fg))
        .child(field(
            p,
            &s.api,
            "api",
            "Optional · session only",
            |s| &mut s.api,
            |s, _| s.settings(),
        ))
        .child(caption(
            "EVM.NOW and your RPC provider receive address lookups. The index key is optional.",
            p,
        ))
        .child(rule(p))
        .child(btn(p, "sync", "Check nodes now", |s, _| s.retry()))
        .child(btn(p, "folder", "Open data folder", |s, _| {
            let _ = open::that(&s.root);
        }))
        .child(btn(p, "quit", "Quit Archivist", |_, tx| tx.quit()));
    stack()
        .h(655.)
        .child(a)
        .child(actions(p, "Save", |s, _| s.settings()))
}
fn check(s: &State, p: Style, on: bool) -> El {
    let b = el().size(17., 17.).radius(4.).center();
    if on {
        b.fill(p.fg).child(icon(s, "check", 13., p.bg))
    } else {
        b.border(1., p.muted)
    }
}
fn source(s: &State, p: Style, f: &File, preview: &crate::preview::TextPreview) -> El {
    let count = preview.count();
    let page = preview.page;
    let mut bar = row()
        .w_full()
        .center_y()
        .gap(6.)
        .child(label(
            if f.json() { "Metadata" } else { "HTML source" },
            14.,
            520.,
            p.fg,
        ))
        .child(gap());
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
        bar = bar.child(label(format!("{} / {count}", page + 1), 12., 400., p.muted));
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
    bar = bar.child(btn(
        p,
        "copy-source",
        if f.json() { "Copy JSON" } else { "Copy HTML" },
        |s, tx| {
            if let Some(t) = &s.file_text {
                tx.copy(t.original.clone());
                s.notice = "Copied to clipboard".into();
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
                    .font(TextStyle::new(13., 400.).mono().lh(20.))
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
    let height = available - VIEWER_BAR_HEIGHT;
    let online = player.network;
    let bar = row()
        .w_full()
        .h(VIEWER_BAR_HEIGHT)
        .px(12.)
        .center_y()
        .gap(5.)
        .child(
            press(p, "back-html", "Back to file", dismiss)
                .h(32.)
                .px(6.)
                .gap(3.)
                .child(icon(s, "chevron-left", 13., p.muted))
                .child(label("Back", 12., 400., p.muted)),
        )
        .child(label(title, 14., 520., p.fg).truncate().grow(1.).min_w(0.))
        .child(btn(
            p,
            "html-access",
            if online {
                "HTTPS allowed"
            } else {
                "Offline only"
            },
            open(Panel::HtmlNetwork),
        ))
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
            "Fullscreen",
            |_, tx| tx.toggle_full_screen(),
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
    let body = if let Some(v) = &player.viewer {
        v.element(width, height)
    } else {
        el().size(width, height).center().child(
            label(
                if player.error.is_empty() {
                    "Opening interactive HTML…"
                } else {
                    &player.error
                },
                14.,
                400.,
                p.muted,
            )
            .wrap()
            .w(width * 0.8),
        )
    };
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
fn detail(s: &State, p: Style, f: &File) -> El {
    let cid = f.cid.clone();
    let mut a = stack()
        .child(
            row()
                .w_full()
                .center_y()
                .gap(12.)
                .child(
                    label(
                        if f.name == cid {
                            short(&cid)
                        } else {
                            f.name.clone()
                        },
                        18.,
                        550.,
                        p.fg,
                    )
                    .truncate()
                    .grow(1.)
                    .min_w(0.),
                )
                .child(label(
                    format!(
                        "{}   ·   {}",
                        if f.dir {
                            "Directory"
                        } else if f.json() {
                            "JSON"
                        } else if f.html() {
                            "HTML"
                        } else {
                            "File"
                        },
                        bytes(f.size)
                    ),
                    13.,
                    400.,
                    p.muted,
                )),
        )
        .child(
            row()
                .w_full()
                .center_y()
                .child(
                    label(&cid, 12., 400., p.muted)
                        .grow(1.)
                        .min_w(0.)
                        .truncate()
                        .selectable(true),
                )
                .child(glyph(s, p, "copy", "copy", "Copy CID", move |s, tx| {
                    tx.copy(cid.clone());
                    s.notice = "CID copied".into()
                })),
        );
    if let Some(t) = &s.file_text {
        a = a.h(650.).child(source(s, p, f, t));
    } else if f.html() && !s.previewing {
        a = a.child(primary(p, "play-html", "Play HTML", |s, _| {
            s.play_html(false)
        }));
    }
    if !s.file_message.is_empty() {
        a = a.child(caption(&s.file_message, p));
    }
    if let Some(i) = s.images.get(&f.cid) {
        a = a.child(
            el().w_full()
                .h(168.)
                .shrink()
                .min_h(0.)
                .pixels_fit(i.image.pixels(), SurfaceFit::Fit),
        )
    }
    if s.previewing {
        return a.child(actions(
            p,
            if f.dir { "Pin directory" } else { "Pin file" },
            |s, _| s.pin_file(),
        ));
    }
    let mut r = row().w_full().center_y().gap(10.);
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
        r = r.child(btn(
            p,
            "go-art",
            if s.view_idx.is_some() {
                "Back to artwork"
            } else {
                "Show artwork"
            },
            move |s, _| {
                if s.view_idx.is_some() {
                    s.back();
                } else {
                    s.goto(Tab::Gallery);
                    s.open_art(i)
                }
            },
        ))
    }
    if let Some(i) = direct {
        r = r.child(btn(p, "unpin", "Unpin", move |s, _| s.confirm_remove(i)))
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
    let account = src.account;
    let mut a = stack()
        .child(label(short(&src.title), 19., 550., p.fg))
        .child(caption(
            &format!(
                "Ethereum   ·   {}   ·   {}",
                short(&src.address),
                if account {
                    "Account"
                } else if src.multi {
                    "ERC-1155"
                } else {
                    "ERC-721"
                }
            ),
            p,
        ));
    if account {
        a=a.child(caption("Review public holdings before pinning. No wallet connection or signature required.",p))
            .child(actions(p,"Find artworks",|s,_|s.scan(s.scope.clone().unwrap(),false)));
    } else {
        a = a
            .child(field(
                p,
                &s.ids,
                "token-ids",
                "Token IDs or ranges, e.g. 42, 118, 200-250",
                |s| &mut s.ids,
                |s, _| s.scan(s.scope.clone().unwrap(), !s.ids.text.trim().is_empty()),
            ))
            .child(caption(
                "Enter IDs to review a selection, or browse all tokens to pin the collection.",
                p,
            ))
            .child(
                row()
                    .w_full()
                    .center_y()
                    .child(btn(p, "cancel", "Cancel", dismiss))
                    .child(gap())
                    .child(primary(
                        p,
                        "scan-selected",
                        if s.ids.text.trim().is_empty() {
                            "Review entire collection"
                        } else {
                            "Review selected IDs"
                        },
                        |s, _| s.scan(s.scope.clone().unwrap(), !s.ids.text.trim().is_empty()),
                    )),
            )
    }
    let src = src.clone();
    a.child(btn(
        p,
        "switch-mode",
        if account {
            "Treat as a collection"
        } else {
            "Import this contract’s holdings"
        },
        move |s, _| {
            let mut target = src.clone();
            target.account = !target.account;
            s.scope = Some(target)
        },
    ))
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
        return stack().child(btn(p, "try-again", "Back to Pin", open(Panel::Pin)));
    };
    let hidden = r.rows.iter().filter(|w| !w.spam.is_empty()).count();
    let mut list = scroll("review")
        .gap(6.)
        .child(caption(
            &format!(
                "{}   ·   {} to review   ·   {} saved   ·   {} unavailable",
                short(&src.title),
                r.rows.len(),
                r.old,
                r.failed.len()
            ),
            p,
        ))
        .child(caption(&r.notes, p));
    if !r.failed.is_empty() {
        list = list.child(btn(
            p,
            "retry-metadata",
            "Retry unavailable tokens",
            |s, _| s.retry_metadata(),
        ))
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
        list = list.child(btn(
            p,
            "spam",
            &format!(
                "{} suspected spam ({hidden})",
                if r.hidden { "Hide" } else { "Review" }
            ),
            |s, tx| {
                s.review.hidden = !s.review.hidden;
                s.review.page = 0;
                tx.scroll_to_instant("review", 0., 0.);
                s.load_thumbs()
            },
        ))
    }
    let groups = r.groups();
    let mut offset = 0;
    let total = groups.values().map(Vec::len).sum::<usize>() + r.failed.len();
    let page = r.page.min(total.saturating_sub(1) / 50);
    let known: HashSet<_> = s.lib.items.iter().map(|e| e.work.key()).collect();
    for ((group, _), keys) in groups {
        let start = offset;
        offset += keys.len();
        if offset <= page * 50 || start >= (page + 1) * 50 {
            continue;
        }
        let selected = keys.iter().all(|i| r.selected.contains(i));
        let set = keys.clone();
        list = list.child(rule(p)).child(
            press(p, format!("collection-{}", keys[0]), group, move |s, _| {
                for &i in &set {
                    if selected {
                        s.review.selected.remove(&i);
                    } else {
                        s.review.selected.insert(i);
                    }
                }
            })
            .h(38.)
            .w_full()
            .gap(10.)
            .child(check(s, p, selected))
            .child(label(group, 14., 600., p.fg).truncate().grow(1.).min_w(0.))
            .child(label(keys.len().to_string(), 13., 400., p.muted)),
        );
        for i in keys
            .into_iter()
            .skip((page * 50).saturating_sub(start))
            .take(((page + 1) * 50) - start.max(page * 50))
        {
            let w = &r.rows[i];
            let sub = if !w.spam.is_empty() {
                format!("Suspected spam · {}", w.spam)
            } else if known.contains(&w.key()) {
                "New version · keeps the original".into()
            } else {
                format!(
                    "#{}   ·   {} IPFS links",
                    w.token.as_ref().unwrap().id,
                    w.paths.len()
                )
            };
            list = list.child(
                press(p, format!("select-{i}"), &w.title, move |s, _| {
                    if !s.review.selected.remove(&i) {
                        s.review.selected.insert(i);
                    }
                })
                .h(52.)
                .px(10.)
                .gap(12.)
                .w_full()
                .child(check(s, p, r.selected.contains(&i)))
                .child(thumb(s, p, &w.image, 39., true))
                .child(
                    col()
                        .grow(1.)
                        .min_w(0.)
                        .child(label(&w.title, 14., 500., p.fg).truncate())
                        .child(label(sub, 12., 400., p.muted).truncate()),
                ),
            )
        }
    }
    for (_, f) in r
        .failed
        .iter()
        .skip((page * 50).saturating_sub(offset))
        .take(((page + 1) * 50).saturating_sub(offset.max(page * 50)))
    {
        list = list.child(caption(f, p))
    }
    stack()
        .h(630.)
        .child(paginated(list, p, page, total, 50, |s, i| {
            s.review.page = i
        }))
        .child(
            row()
                .w_full()
                .gap(4.)
                .center_y()
                .child(btn(p, "clear", "Clear", |s, _| s.review.selected.clear()))
                .child(btn(p, "all", "Select all visible", |s, _| {
                    for (i, w) in s.review.rows.iter().enumerate() {
                        if s.review.hidden || w.spam.is_empty() {
                            s.review.selected.insert(i);
                        }
                    }
                }))
                .child(gap())
                .child(primary(
                    p,
                    "import",
                    &if r.selected.is_empty() {
                        "Save source".into()
                    } else {
                        if r.selected.len() == 1 {
                            "Save 1 artwork".to_owned()
                        } else {
                            format!("Save {} artworks", r.selected.len())
                        }
                    },
                    |s, _| s.accept(),
                )),
        )
}
fn sources(s: &State, p: Style) -> El {
    let mut a = scroll("sources")
        .gap(10.)
        .child(btn(p, "all-accounts", "All accounts", |s, _| {
            s.select_account(String::new())
        }))
        .child(rule(p));
    if s.lib.sources.is_empty() {
        a = a.child(caption(
            "Add an Ethereum address or ENS name to get started.",
            p,
        ))
    }
    for (i, src) in s.lib.sources.iter().cloned().enumerate() {
        let title = short(&src.title);
        let address = src.address.clone();
        let account = src.account;
        a = a
            .child(
                row()
                    .w_full()
                    .h(56.)
                    .gap(8.)
                    .center_y()
                    .child(
                        col()
                            .role("button")
                            .key(format!("source-{i}"))
                            .label(&title)
                            .focusable(true)
                            .on_press(move |s: &mut State| {
                                if account {
                                    s.select_account(address.clone())
                                } else {
                                    s.lib.active_account.clear();
                                    s.open_collection(&address)
                                }
                            })
                            .grow(1.)
                            .min_w(0.)
                            .child(label(title, 15., 500., p.fg).truncate())
                            .child(label(
                                format!(
                                    "{}   ·   {}",
                                    if src.account { "Account" } else { "Collection" },
                                    short(&src.address)
                                ),
                                13.,
                                400.,
                                p.muted,
                            )),
                    )
                    .child(btn(p, &format!("refresh-{i}"), "Refresh", move |s, _| {
                        s.refresh(src.clone())
                    })),
            )
            .child(rule(p))
    }
    stack()
        .h(395.)
        .child(a)
        .child(actions(p, "Add account", open(Panel::Account)))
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
        .and_then(|check| chrono::DateTime::from_timestamp(check.checked_at, 0))
        .map(|date| {
            format!(
                "Last checked {}",
                date.with_timezone(&chrono::Local).format("%b %-d at %H:%M")
            )
        })
        .unwrap_or_else(|| "No recent check".to_owned());
    stack()
        .child(label(format!("{}   ·   {count}",short(&source.title)),16.,540.,p.fg).w_full().truncate())
        .child(caption(&format!("{last}. Refresh reuses results for five minutes."),p))
        .child(rule(p))
        .child(label("Check now",15.,540.,p.fg))
        .child(caption("Check ownership now. Fetch metadata only for new works, changed token URLs and missing media.",p))
        .child(label("Force refresh",15.,540.,p.fg))
        .child(caption("Check ownership and reread metadata for every token, even if its URL is unchanged. Large accounts can take several minutes and use significant RPC quota. Saved versions stay in your library.",p))
        .child(row().w_full().gap(10.).center_y()
            .child(btn(p,"cancel","Cancel",dismiss))
            .child(gap())
            .child(btn(p,"force-refresh","Force refresh",|s,_|s.refresh_now(true)))
            .child(primary(p,"check-now","Check now",|s,_|s.refresh_now(false))))
}

fn collection_options(s: &State, p: Style) -> El {
    stack()
        .child(
            label(s.lib.name(&s.action_contract), 17., 540., p.fg)
                .w_full()
                .truncate(),
        )
        .child(label(&s.action_contract, 13., 400., p.muted).selectable(true))
        .child(rule(p))
        .child(caption(
            "Hide this collection across accounts. Its IPFS files stay pinned.",
            p,
        ))
        .child(
            row()
                .w_full()
                .center_y()
                .child(btn(
                    p,
                    "remove-collection",
                    "Remove…",
                    open(Panel::DropCollection),
                ))
                .child(gap())
                .child(primary(p, "hide-collection", "Hide collection", |s, _| {
                    s.hide_collection(false)
                })),
        )
}

fn manage_collections(s: &State, p: Style) -> El {
    let mut list = scroll("filters")
        .gap(10.)
        .child(btn(p, "all", "Show all accounts", |s, _| {
            s.select_account(String::new())
        }))
        .child(rule(p));
    if s.lib.hidden.is_empty() && s.lib.removed.is_empty() {
        let help = "Use the menu beside a collection to hide or remove it. Hidden collections keep their pins.";
        list = list.child(caption(help, p).key("manage-help"));
    }
    for (removed, entries) in [(false, &s.lib.hidden), (true, &s.lib.removed)] {
        for (id, title) in entries {
            let contract = id.clone();
            let status = if removed { "Removed" } else { "Hidden" };
            let action = if removed { "Allow import" } else { "Show" };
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
                .child(label(title, 15., 500., p.fg).truncate())
                .child(label(
                    format!("{}   ·   {status}", short(id)),
                    13.,
                    400.,
                    p.muted,
                ));
            list = list
                .child(
                    row()
                        .key(format!("entry-{id}"))
                        .w_full()
                        .center_y()
                        .child(name)
                        .child(btn(p, &format!("restore-{id}"), action, restore)),
                )
                .child(rule(p).key(format!("line-{id}")));
        }
    }
    stack().h(370.).child(list)
}

pub(super) fn panel(s: &State, p: Style, w: f32, h: f32) -> El {
    // Dim the whole window, but center every dialog inside the content pane.
    // Native window controls and the status bar stay clear even at minimum size.
    let top = TITLEBAR_HEIGHT + DIALOG_INSET;
    let bottom = STATUS_HEIGHT + DIALOG_INSET;
    let available = h - top - bottom;
    let overlay = el()
        .key("modal-overlay")
        .absolute(0., 0.)
        .w_full()
        .h_full()
        .pt(top)
        .pb(bottom)
        .center()
        .fill(Color::BLACK.alpha(0.24));
    let apply_search = |s: &mut State, _: &mut Tx| {
        s.page = 0;
        s.collection_page = 0;
        s.stats_page = 0;
        s.file_page = 0;
        s.jobs_page = 0;
        s.panel = Panel::None;
        if s.view_idx.is_some() {
            s.goto(Tab::Gallery)
        }
        s.load_thumbs()
    };
    let (title, content) = match s.panel {
        Panel::Search => (
            "Search library",
            stack()
                .child(field(
                    p,
                    &s.query,
                    "search-input",
                    "Name, collection, CID or token ID",
                    |s| &mut s.query,
                    apply_search,
                ))
                .child(actions(p, "Show results", apply_search)),
        ),
        Panel::Account => (
            "Add account",
            stack()
                .child(collections::account_form(s,p,"address"))
                .child(caption(
                    "Archivist looks up public holdings via EVM.NOW and your Ethereum RPC. Artwork hosts may see your IP address.",
                    p,
                )),
        ),
        Panel::Collection => ("Collection options",collection_options(s,p)),
        Panel::DropCollection => (
            "Remove collection?",
            stack()
                .child(label(s.lib.name(&s.action_contract),16.,540.,p.fg).w_full().truncate())
                .child(caption(
                    "This removes all versions across accounts and unpins IPFS files used only by this collection. Shared and independent pins stay. Future scans will skip this collection until you restore it.",
                    p,
                ))
                .child(actions(p,"Remove",|s,_|s.hide_collection(true))),
        ),
        Panel::Pin => {
            let footer = if s.scan.is_some() {
                caption(&s.progress, p)
            } else if !s.notice.is_empty() && crate::kubo::path(&s.input.text).is_some() {
                row()
                    .w_full()
                    .child(btn(p, "retry-file", "Retry preview", |s, _| s.lookup()))
                    .child(gap())
                    .child(primary(p, "queue-file", "Queue pin", |s, _| s.queue_file()))
            } else {
                actions(p, "Continue", |s, _| s.lookup())
            };
            (
                "Pin",
                stack()
                    .child(field(
                        p,
                        &s.input,
                        "address",
                        "Paste a CID, IPFS URL, Ethereum address or ENS name",
                        |s| &mut s.input,
                        |s, _| s.lookup(),
                    ))
                    .child(footer),
            )
        }
        Panel::Settings => ("Settings", settings(s, p)),
        Panel::Scope => ("Pin", scope(s, p)),
        Panel::Review => ("Review import", review(s, p)),
        Panel::Sources => ("Accounts & collections", sources(s, p)),
        Panel::Refresh => ("Refresh options",refresh_options(s,p)),
        Panel::Detail => ("IPFS", detail(s, p, s.file.as_ref().unwrap())),
        Panel::Html => return overlay.child(html(s, p, w - 64., available)),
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
                    "Go offline",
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
                    .child(caption(body, p))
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
        Panel::Remove => {
            let body = "This version will leave your library. Shared files and files you pinned independently will stay pinned.";
            (
                "Remove from Archivist?",
                stack()
                    .child(caption(body, p))
                    .child(actions(p, "Remove", |s, _| s.remove())),
            )
        }
        Panel::Filter => ("Manage collections",manage_collections(s,p)),
        Panel::None => return el(),
    };
    let mut card = stack()
        .key("dialog")
        .max_h(available)
        .modal(true, |s: &mut State| s.back())
        .role("dialog")
        .label(title)
        .w(if s.panel == Panel::Detail && s.file_text.is_some() {
            (w - 64.).min(760.)
        } else {
            590.
        })
        .padding(26.)
        .gap(19.)
        .radius(13.)
        .shadow(6., 24., Color::BLACK.alpha(0.13))
        .fill(p.bg)
        .child(
            row()
                .w_full()
                .center_y()
                .child(label(title, 20., 550., p.fg))
                .child(gap())
                .child(glyph(s, p, "x", "close", "Close", dismiss)),
        )
        .child(
            content
                .key(format!("dialog-body-{:?}", s.panel))
                .shrink()
                .min_h(0.),
        );
    if !s.notice.is_empty() {
        card = card.child(
            label(
                s.notice.chars().take(155).collect::<String>(),
                13.,
                400.,
                if s.panel == Panel::Filter
                    || s.notice == "CID copied"
                    || s.notice == "Copied to clipboard"
                {
                    p.muted
                } else {
                    p.red
                },
            )
            .key("dialog-notice")
            .wrap_anywhere()
            .w_full(),
        )
    }
    overlay.child(card)
}
