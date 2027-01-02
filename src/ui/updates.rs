use super::*;
use crate::updates::{Status, VERSION};
use rune_kit_core::{Progress, Switch};

pub(super) fn settings_button(s: &State, p: Style) -> El {
    let marked = s.updates.has_update() && !s.updates.later;
    let label = if !marked {
        "Settings and nodes"
    } else {
        match s.updates.status {
            Status::Ready => "Settings · Update ready to install",
            Status::Downloading => "Settings · Downloading update",
            _ => "Settings · Update available",
        }
    };
    let button = glyph(s, p, "settings", "settings", label, open(Panel::Settings));
    if marked {
        button.child(
            el().key("update-badge")
                .absolute(p.icon_size() - 11., 1.)
                .size(10., 10.)
                .radius(5.)
                .fill(p.accent)
                .border(1.5, p.bg)
                .a11y_hidden(),
        )
    } else {
        button
    }
}

pub(super) fn restarting(p: Style) -> El {
    col()
        .key("update-restarting")
        .w_full()
        .h_full()
        .fill(p.bg)
        .center()
        .gap(16.)
        .child(
            p.label("Restarting Archivist…", 20., 600., p.fg)
                .role("status"),
        )
        .child(
            Progress::new(None)
                .color(p.accent)
                .build(p.k)
                .w(200.)
                .label("Applying update"),
        )
}

fn command(p: Style, key: &'static str, label: &str, disabled: bool, action: Action) -> El {
    Button::new(label)
        .variant(B::Neutral)
        .control_size(Size::Small)
        .disabled(disabled)
        .on_press(action)
        .build(p.k)
        .press_on_return()
        .focus_ring(2., 2., p.k.c.border_focus)
        .key(key)
}

pub(super) fn settings(s: &State, p: Style) -> El {
    let update = &s.updates;
    let version = match update.status {
        Status::Local if !crate::updates::official() => {
            format!("Archivist {VERSION} · Development build")
        }
        Status::Local if std::env::var_os("ARCHIVIST_OFFLINE").is_some() => {
            format!("Archivist {VERSION} · Updates disabled while offline")
        }
        Status::Managed if cfg!(target_os = "macos") => {
            format!("Archivist {VERSION} · Updates disabled by your administrator")
        }
        Status::Managed => format!("Archivist {VERSION} · Managed by your package manager"),
        _ => format!("Archivist {VERSION}"),
    };
    let heading = col()
        .grow(1.)
        .min_w(0.)
        .gap(2.)
        .child(p.label("Updates", 16., 600., p.fg))
        .child(
            p.label(version, 13., 400., p.muted)
                .key("update-version")
                .w_full()
                .wrap_anywhere(),
        );
    let header = row().w_full().center_y().gap(12.).child(heading);
    let section = col().key("updates").w_full().gap(10.);
    match update.status {
        Status::Local | Status::Managed => return section.child(header),
        Status::Portable => {
            return section.child(header.child(small(
                p,
                "update-downloads",
                "View downloads",
                |s, _| s.view_downloads(),
            )));
        }
        _ => {}
    }
    let check = command(
        p,
        "update-check",
        "Check for updates",
        matches!(
            update.status,
            Status::Checking | Status::Downloading | Status::Ready
        ),
        |s, _| s.check_updates(),
    );
    let toggle = Switch::new(update.automatic)
        .label("Check for updates daily")
        .control_size(Size::Small)
        .hide_label()
        .on_toggle(|s: &mut State| s.set_auto_updates(!s.updates.automatic))
        .build(p.k)
        .key("update-auto");
    let section = section.child(header.child(check)).child(
        row()
            .w_full()
            .gap(12.)
            .center_y()
            .child(
                p.label("Check for updates daily", 14., 500., p.fg)
                    .grow(1.)
                    .min_w(0.)
                    .wrap(),
            )
            .child(toggle),
    );
    let status = |label: &str| {
        p.label(label, 13., 400., p.muted)
            .key("update-status")
            .role("status")
            .w_full()
            .wrap()
    };
    match &update.status {
        Status::Checking => section.child(status("Checking for updates…")),
        Status::Current => section.child(status("Archivist is up to date.")),
        Status::Error(message) => section.child(
            p.label(message, 13., 400., p.danger)
                .key("update-error")
                .role("alert")
                .w_full()
                .wrap_anywhere()
                .selectable(true),
        ),
        Status::Downloading => {
            let progress = if update.size > 0 && update.downloaded >= update.size {
                Progress::new(None).label("Verifying update…")
            } else {
                let value =
                    (update.size > 0).then(|| update.downloaded as f32 / update.size as f32);
                Progress::new(value)
                    .label("Downloading update")
                    .show_value()
            };
            section.child(
                progress
                    .color(p.accent)
                    .track_color(p.line)
                    .build(p.k)
                    .key("update-progress"),
            )
        }
        Status::Available | Status::Ready => section.child(offer(s, p)),
        _ => section,
    }
}

fn offer(s: &State, p: Style) -> El {
    let update = &s.updates;
    let ready = update.status == Status::Ready;
    let state = if ready {
        "ready to install"
    } else {
        "available"
    };
    let mut title = format!("Archivist {} is {state}", update.version);
    if update.size > 0 {
        title.push_str(&format!(" · {}", bytes(update.size)));
    }
    let mut offer = col().key("update-offer").w_full().gap(8.).child(
        p.label(title, 14., 600., p.fg)
            .key("update-status")
            .role("status")
            .w_full()
            .wrap_anywhere(),
    );
    if update.later {
        return offer.child(
            row().child(small(p, "update-review", "Review update", |s, tx| {
                s.updates.set_later(false);
                tx.focus_and_reveal("update-later", true);
            })),
        );
    }
    if !update.notes.is_empty() {
        offer = offer.child(
            col()
                .key("update-notes")
                .w_full()
                .max_h(p.k.text_size(90.))
                .scroll(ScrollSpec {
                    stick_bottom: false,
                })
                .label("Release notes")
                .focusable(true)
                .focus_ring(2., 2., p.k.c.border_focus)
                .child(
                    p.label(&update.notes, 13., 400., p.muted)
                        .selectable(true)
                        .w_full()
                        .wrap_anywhere(),
                ),
        );
    }
    let action = if ready {
        let blocker = s.update_blocker();
        let message = if let Some(reason) = blocker {
            Some(("update-blocker", reason, p.warning))
        } else if s.importing || s.scan.is_some() {
            Some((
                "update-sync",
                "Restarting stops the current scan or import. You may need to run it again.",
                p.warning,
            ))
        } else if !s.snap.pending.is_empty() || s.recovering {
            Some((
                "update-sync",
                "Archivist will resume syncing saved artwork after the update.",
                p.muted,
            ))
        } else {
            None
        };
        if let Some((key, text, color)) = message {
            offer = offer.child(
                p.label(text, 13., 400., color)
                    .key(key)
                    .role("status")
                    .w_full()
                    .wrap(),
            );
        }
        command(
            p,
            "update-restart",
            "Restart and update",
            blocker.is_some(),
            State::restart_update,
        )
    } else {
        small(p, "update-download", "Download update", |s, _| {
            s.download_update()
        })
    };
    offer.child(
        row()
            .key("update-actions")
            .w_full()
            .center_y()
            .gap(12.)
            .child(action)
            .child(small(p, "update-later", "Later", |s, tx| {
                s.updates.set_later(true);
                tx.focus_and_reveal("update-review", true);
            })),
    )
}
