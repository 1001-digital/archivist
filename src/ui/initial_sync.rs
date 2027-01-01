use super::*;
use crate::app::{InitialSync, SyncStage};
use rune_kit_core::Progress;

struct ProgressInfo {
    stage: String,
    count: String,
    fraction: Option<f32>,
}

impl ProgressInfo {
    fn new(stage: SyncStage) -> Self {
        match stage {
            SyncStage::Reading { done, total } if total > 0 => Self {
                stage: "Reading artwork details".into(),
                count: format!("{done} of {total}"),
                fraction: Some(done as f32 / total as f32),
            },
            SyncStage::Ready {
                collections,
                artworks,
            } => Self {
                stage: format!("{} found", collections::count(collections, "collection")),
                count: collections::count(artworks, "artwork"),
                fraction: Some(1.),
            },
            _ => Self {
                stage: "Finding collections…".into(),
                count: String::new(),
                fraction: None,
            },
        }
    }

    fn bar(&self, p: Style, height: f32) -> El {
        let value = if self.count.is_empty() {
            &self.stage
        } else {
            &self.count
        };
        Progress::new(self.fraction)
            .value_text(value)
            .color(p.accent)
            .track_color(p.line)
            .height(height)
            .build(p.k)
            .label("Initial sync")
    }
}

pub(super) fn screen(s: &State, p: Style, cx: &mut Cx<State>, sync: &InitialSync) -> El {
    let (width, height) = cx.window_size();
    let inset = cx.chrome_insets().top;
    let available = height - inset;
    let compact = available < 660. || p.k.text_scale() > 1.25;
    let scale = if compact {
        ((available - 390.) / 220.).clamp(0.5, 1.)
    } else {
        1.
    };
    let block = (width - 72.).min(p.k.text_size(400.));
    let display =
        p.k.text_size(44.)
            .min((width - 80.) / 8.8)
            .min(available * 0.1);
    let gap = if compact { 16. } else { 32. };
    let done = matches!(sync.stage, SyncStage::Ready { .. });
    let info = ProgressInfo::new(sync.stage);
    let title = if done {
        "Your library is ready"
    } else {
        "Syncing your library"
    };
    let heading = text(title)
        .key("sync-heading")
        .role("heading")
        .live_region(LiveRegion::Polite)
        .font(
            TextStyle::new(display, 500.)
                .family(Family::Named("Newsreader 16pt"))
                .lh(display * 1.14)
                .tracking(-display * 0.036),
        )
        .color(p.fg);
    let account = col().center().gap(6.).child(heading).child(
        p.label(short(&sync.title), 16., 400., p.muted)
            .help(sync.title.clone())
            .truncate()
            .max_w(width - 72.),
    );
    let progress = col()
        .w(block)
        .gap(12.)
        .child(
            row()
                .w_full()
                .center_y()
                .gap(10.)
                .child(
                    p.label(&info.stage, 14., 500., p.fg)
                        .grow(1.)
                        .min_w(0.)
                        .truncate(),
                )
                .child(p.label(&info.count, 14., 500., p.accent)),
        )
        .child(info.bar(p, 5.).key("sync-progress"));
    let action = col()
        .center()
        .gap(12.)
        .child(
            Button::new(if done {
                "Open library"
            } else {
                "Skip to library"
            })
            .control_size(Size::Large)
            .variant(B::Submit)
            .on_press(|s: &mut State, _: &mut Tx| s.skip_initial_sync())
            .build(p.k)
            .min_w(156.)
            .key("skip-sync")
            .press_on_return(),
        )
        .child(
            p.label(
                if done {
                    "You can follow IPFS pinning in Activity."
                } else {
                    "Sync will continue in the background."
                },
                13.,
                400.,
                p.muted,
            )
            .wrap()
            .w(block)
            .align(Align::Center),
        );
    let hero = col()
        .center()
        .gap(gap)
        .child(
            col()
                .center()
                .gap(if compact { 12. } else { 28. })
                .child(sync_art::fan(s, p, cx, info.fraction, scale).a11y_hidden())
                .child(account),
        )
        .child(progress)
        .child(action);
    let chrome = if compact { 32. } else { TITLEBAR_HEIGHT };
    col()
        .key("initial-sync")
        .w_full()
        .h_full()
        .fill(p.bg)
        .pt(inset)
        .child(el().window_drag().w_full().h(chrome))
        .child(
            col().center().grow(1.).min_h(0.).w_full().child(
                col()
                    .shrink()
                    .min_h(0.)
                    .py(6.)
                    .scroll(ScrollSpec {
                        stick_bottom: false,
                    })
                    .child(hero),
            ),
        )
        .child(
            rpc_settings(s, p)
                .pt(if compact { 0. } else { chrome - 40. })
                .pb(if compact { 12. } else { 24. }),
        )
}

pub(super) fn status(p: Style, sync: &InitialSync, width: f32) -> El {
    let info = ProgressInfo::new(sync.stage);
    let narrow = width < p.k.text_size(610.);
    let detail = if info.count.is_empty() {
        info.stage.clone()
    } else if narrow {
        info.count.clone()
    } else {
        format!("{} · {}", info.stage, info.count)
    };
    let mut status = row().center_y().gap(8.).grow(1.).min_w(0.).child(
        p.label(&detail, 12., 500., p.fg)
            .align(Align::End)
            .grow(1.)
            .min_w(0.)
            .truncate()
            .help(detail),
    );
    if !narrow {
        status = status.child(info.bar(p, 4.).w(88.).key("sync-compact-progress"));
    }
    status
        .child(small(p, "show-sync", "Show progress", |s, _| {
            s.show_initial_sync()
        }))
        .child(small(p, "stop", "Stop", |s, _| s.cancel_scan()))
}
