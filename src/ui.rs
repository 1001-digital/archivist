use crate::{
    app::{Panel, RetryScope, Stat, State, Tab},
    chain::Work,
    kubo::File,
};
use rune::*;
use std::collections::{HashMap, HashSet};
mod collections;
mod dialogs;
mod files;
mod initial_sync;
mod palette;
mod stats;
mod sync_art;
#[cfg(test)]
mod tests;
mod updates;
mod viewer;

use rune_kit_core::{
    Button, ButtonMetrics, ButtonVariant as B, ControlSize as Size, FieldMetrics, IconButton,
    IconButtonMetrics, IconButtonVariant, Kit, KitEnv, KitTheme, TextInput,
    headless::{TabItem, Tabs},
};

pub const TITLEBAR_HEIGHT: f32 = 56.;
pub const DETACHED_TITLEBAR_HEIGHT: f32 = 44.;
const STATUS_HEIGHT: f32 = 36.;

pub(crate) fn theme() -> KitTheme {
    KitTheme::new(|env| {
        let mut k = palette::kit(env);
        k.ty.ui = TextStyle::new(14., 400.).lh(20.);
        k.ty.ui_medium = TextStyle::new(14., 500.).lh(20.);
        k.ty.text_small = TextStyle::new(13., 400.).lh(18.);
        k.ty.text_small_medium = TextStyle::new(13., 500.).lh(18.);
        k.ty.small = k.ty.text_small;
        k.ty.small_medium = k.ty.text_small_medium;
        k.radius.md = 6.;
        k.radius.lg = 8.;
        let mut btn = ButtonMetrics::kit(&k);
        btn.small.height = 28.;
        btn.small.radius = 6.;
        btn.regular.height = 32.;
        btn.large.height = 44.;
        k.metrics.button = Some(btn);
        k.metrics.field = Some(FieldMetrics {
            height: 32.,
            large_height: 44.,
            padding_x: 10.,
            focus_width: 2.,
            ..FieldMetrics::kit(&k)
        });
        let mut icons = IconButtonMetrics::kit(&k);
        icons.small.size = 28.;
        icons.regular.size = 32.;
        icons.large.size = 36.;
        k.metrics.icon_button = Some(icons);
        let mut k = k.with_text_scale(env.text_scale);
        if env.increased_contrast {
            k = k.increased_contrast();
        }
        k.metrics.checkbox = Some(rune_kit_core::CheckboxColors {
            fill: k.c.text_accent,
            border: k.c.text_accent,
            mark: k.c.page,
            unchecked_border: Some(k.c.text_muted),
            ..rune_kit_core::CheckboxColors::kit(&k)
        });
        k.legible_text()
    })
}

fn kit(s: &State, cx: &Cx<State>) -> std::rc::Rc<Kit> {
    let mut env = KitEnv::of(cx);
    env.dark = match s.lib.settings.theme {
        1 => false,
        2 => true,
        _ => env.dark,
    };
    s.theme.kit(&env)
}

#[derive(Clone, Copy)]
struct Style<'a> {
    k: &'a std::rc::Rc<Kit>,
    bg: Color,
    fg: Color,
    muted: Color,
    line: Color,
    soft: Color,
    accent: Color,
    success: Color,
    warning: Color,
    danger: Color,
}
impl<'a> Style<'a> {
    fn icon_size(self) -> f32 {
        let side = self
            .k
            .metrics
            .icon_button
            .as_ref()
            .map_or(32., |m| m.regular.size);
        if self.k.touch_controls() {
            side.max(44.)
        } else {
            side
        }
    }
    fn status_height(self) -> f32 {
        STATUS_HEIGHT
            .max(self.k.text_size(28.) + 8.)
            .max(if self.k.touch_controls() { 48. } else { 0. })
    }
    fn new(k: &'a std::rc::Rc<Kit>) -> Self {
        let c = &k.c;
        Self {
            k,
            bg: c.page,
            fg: c.text_base,
            muted: c.text_muted,
            line: c.border_base,
            soft: c.layer_01,
            accent: c.text_accent,
            success: c.success.fg,
            warning: c.warning.fg,
            danger: c.danger.fg,
        }
    }
    fn label(self, t: impl Into<String>, size: f32, weight: f32, c: Color) -> El {
        let size = self.k.text_size(size);
        text(t.into())
            .font(
                TextStyle::new(size, weight)
                    .lh(size + if size >= 18. { 6. } else { 5. })
                    .tracking(if size >= 20. { -0.55 } else { 0. })
                    .features("'tnum' 1"),
            )
            .color(c)
    }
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
    jiff::Timestamp::from_second(t)
        .map(|d| d.strftime("%b %-d, %Y").to_string())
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
        .focus_ring(2., 2., p.k.c.border_focus)
        .radius(6.)
        .hover(p.k.c.hover)
        .press(p.k.c.pressed)
        .center_y()
        .gap(6.)
        .on_press(f)
        .press_on_return()
}

fn rpc_settings(s: &State, p: Style) -> El {
    let hint = "Configure your Ethereum RPC endpoint and discovery key";
    row().w_full().center().child(
        press(p, "rpc-settings", "RPC settings", State::show_rpc_settings)
            .help(hint)
            .description(hint)
            .min_w(132.)
            .min_h(40.)
            .px(10.)
            .center()
            .child(icon(s, "settings", 16., p.muted))
            .child(p.label("RPC settings", 14., 500., p.muted)),
    )
}

fn navigation(
    s: &State,
    p: Style,
    key: &str,
    title: &str,
    f: impl Fn(&mut State, &mut Tx) + 'static,
) -> El {
    press(p, key, title, f)
        .min_h(32.)
        .px(6.)
        .child(p.label(title, 14., 500., p.accent))
        .child(icon(s, "chevron-right", 15., p.accent))
}

fn back_link(
    s: &State,
    p: Style,
    key: &str,
    title: &str,
    f: impl Fn(&mut State, &mut Tx) + 'static,
) -> El {
    press(p, key, title, f)
        .min_h(32.)
        .px(6.)
        .child(icon(s, "chevron-left", 15., p.accent))
        .child(p.label(title, 14., 500., p.accent))
}

fn option_row(
    p: Style,
    key: &str,
    title: &str,
    detail: &str,
    f: impl Fn(&mut State, &mut Tx) + 'static,
) -> El {
    let mut label = col()
        .grow(1.)
        .min_w(0.)
        .gap(4.)
        .child(p.label(title, 15., 500., p.fg).w_full().wrap());
    if !detail.is_empty() {
        label = label.child(p.label(detail, 13., 400., p.muted).w_full().wrap());
    }
    press(p, key, title, f)
        .description(detail)
        .w_full()
        .min_h(44.)
        .px(8.)
        .py(10.)
        .gap(16.)
        .focus_ring(2., -2., p.k.c.border_focus)
        .child(label)
}

fn action(
    p: Style,
    key: &str,
    caption: &str,
    variant: B,
    size: Size,
    f: impl Fn(&mut State, &mut Tx) + 'static,
) -> El {
    Button::new(caption)
        .variant(variant)
        .control_size(size)
        .on_press(f)
        .build(p.k)
        .press_on_return()
        .focus_ring(2., 2., p.k.c.border_focus)
        .key(key.to_owned())
}
fn btn(p: Style, key: &str, caption: &str, f: impl Fn(&mut State, &mut Tx) + 'static) -> El {
    action(p, key, caption, B::Neutral, Size::Regular, f)
}
fn small(p: Style, key: &str, caption: &str, f: impl Fn(&mut State, &mut Tx) + 'static) -> El {
    action(p, key, caption, B::Neutral, Size::Small, f)
}
fn primary(p: Style, key: &str, caption: &str, f: impl Fn(&mut State, &mut Tx) + 'static) -> El {
    action(p, key, caption, B::Submit, Size::Regular, f)
}
fn glyph(
    s: &State,
    p: Style,
    name: &str,
    key: &str,
    hint: &str,
    f: impl Fn(&mut State, &mut Tx) + 'static,
) -> El {
    let mask = s.icons.get(name).cloned();
    let size = p.k.text_size(17.).clamp(16., 22.);
    IconButton::from_el_with(move |ink| {
        let image = el().size(size, size);
        if let Some(i) = &mask {
            image.pixels(i.pixels()).pixels_tint(ink)
        } else {
            image
        }
    })
    .variant(IconButtonVariant::Ghost)
    .label(hint)
    .help(hint)
    .on_press(f)
    .build(p.k)
    .press_on_return()
    .focus_ring(2., 0., p.k.c.border_focus)
    .key(key.to_owned())
}
fn open(which: Panel) -> impl Fn(&mut State, &mut Tx) {
    move |s, tx| s.show(which, tx)
}
fn field(
    s: &State,
    p: Style,
    model: &TextEdit,
    key: &str,
    hint: &str,
    edit: fn(&mut State) -> &mut TextEdit,
    on_enter: Action,
) -> El {
    let account = key == "owner" || key == "address" && s.panel == Panel::Account;
    let title = match key {
        "address" if s.panel == Panel::Contract => "Contract address",
        "token-ids" if s.panel == Panel::Contract => "Token IDs (optional)",
        "address" if !account => "IPFS or Ethereum",
        "owner" | "address" => "Ethereum address or ENS name",
        "search-input" => "Search term",
        "token-ids" => "Token IDs or ranges",
        "node-name" => "Node name",
        "node-url" => "Kubo API URL",
        "node-username" => "Username",
        "node-header" => "API key header",
        "node-token" => "Bearer token",
        "node-password" => "Password",
        "node-key" => "API key",
        "rpc" => "Ethereum mainnet RPC · Optional",
        "api" => "EVM.NOW discovery key · Optional",
        _ => hint,
    };
    let error = s
        .field_error
        .as_ref()
        .filter(|(k, _)| *k == key)
        .map(|(_, e)| e.as_str());
    let node_destination = matches!(key, "node-url" | "node-username" | "node-header");
    let mut input = TextInput::new(model)
        .text_style(p.k.ty.ui)
        .width(None)
        .label(title)
        .placeholder(hint)
        .on_edit(edit)
        .disabled(s.node_editor.as_ref().is_some_and(|editor| editor.busy))
        .on_change(move |s: &mut State, _: &mut Tx| {
            s.field_error = None;
            if let Some(editor) = &mut s.node_editor {
                editor.result = None;
                if node_destination && !editor.secret.text.is_empty() {
                    editor.secret = TextEdit::new("").secure();
                }
            }
        })
        .invalid(error.is_some())
        .on_submit(on_enter);
    if model.is_secure() {
        input = input.secure();
    }
    if account {
        input = input.large().disabled(s.importing);
    }
    if let Some(message) = error {
        input = input.description(message);
    }
    let mut control = input.build(p.k).key(key.to_owned());
    if error.is_none() {
        control = control.border(1., p.k.c.border_strong);
    }
    if account {
        control = row()
            .center_y()
            .w_full()
            .gap(10.)
            .child(el().grow(1.).min_w(0.).child(control))
            .child(
                Button::new("Browse")
                    .variant(B::Submit)
                    .control_size(Size::Large)
                    .disabled(s.importing)
                    .on_press(|s: &mut State, _: &mut Tx| s.import_account())
                    .build(p.k)
                    .min_w(102.)
                    .press_on_return()
                    .key("browse"),
            );
    }
    let mut title = title.to_owned();
    if key == "rpc"
        && let Ok(url) = url::Url::parse(model.text.trim())
        && let Some(host) = url.host_str()
    {
        title.push_str(&format!(" · {host}"));
    }
    rune_kit_core::Field::new()
        .label(title)
        .error_opt(error)
        .control(control)
        .build(p.k)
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
const TABS: [(&str, Tab, f32); 5] = [
    ("Collections", Tab::Collections, 78.),
    ("Gallery", Tab::Gallery, 50.),
    ("Files", Tab::Files, 32.),
    ("Activity", Tab::Activity, 53.),
    ("Stats", Tab::Stats, 36.),
];
fn header(s: &State, p: Style, w: f32, insets: ChromeInsets) -> El {
    let active = TABS.iter().position(|t| t.1 == s.tab).unwrap();
    let mut tabs = Tabs::new("navigation")
        .label("Library")
        .selected(active)
        .on_select(|s: &mut State, i, _| {
            let t = TABS[i].1;
            if t == Tab::Gallery {
                s.filter.clear();
                s.clear_stat();
                s.page = 0;
            }
            s.goto(t)
        });
    let tools = 3. * p.icon_size() + 16.;
    let right = tools + insets.trailing;
    let left = right.min((w - right - 352.).max(insets.leading));
    let available = w - left - right - 32.;
    let pad = ((available - 252.) / 10.).clamp(6., if w < 840. { 11. } else { 17. });
    let scale = p.k.text_scale().min((available - 10. * pad) / 252.);
    for (name, t, width) in TABS {
        let on = t == s.tab;
        let width = (width * scale).ceil();
        let trigger = col()
            .key(name)
            .w(width + 2. * pad)
            .h(TITLEBAR_HEIGHT - 1.)
            .center()
            .focus_ring(2., -3., p.k.c.border_focus)
            .hover(p.soft)
            .child(el().h(2.))
            .child(el().grow(1.).center().child(p.label(
                name,
                14. * scale / p.k.text_scale(),
                if on { 600. } else { 400. },
                if on { p.accent } else { p.muted },
            )))
            .child(
                el().h(2.)
                    .w(width)
                    .fill(if on { p.accent } else { Color::TRANSPARENT }),
            );
        tabs = tabs.tab(
            TabItem::new(name, name)
                .trigger(trigger)
                .controls("content"),
        );
    }
    row()
        .h(TITLEBAR_HEIGHT - 1.)
        .w_full()
        .window_drag()
        .center_y()
        .px(16.)
        .child(el().w(left))
        .child(gap())
        .child(tabs.build_tablist())
        .child(gap())
        .child(
            row()
                .w(right)
                .center_y()
                .gap(8.)
                .child(glyph(
                    s,
                    p,
                    "search",
                    "search",
                    "Search library",
                    open(Panel::Search),
                ))
                .child(glyph(s, p, "plus", "add-account", "Add", open(Panel::Add)))
                .child(updates::settings_button(s, p)),
        )
}
fn notice_height(p: Style) -> f32 {
    p.k.text_size(13.).max(13.) * 2. + 22.
}
fn footer(s: &State, p: Style, summary: String, width: f32) -> El {
    let active = s.node.is_some() || (s.headless && !s.snap.pins.is_empty());
    let (status, indicator) = if !active {
        if s.notice.is_empty() {
            ("Starting node…", p.muted)
        } else {
            ("Offline", p.danger)
        }
    } else if s
        .snap
        .nodes
        .iter()
        .any(|v| v.starts_with("offline") || v.starts_with("Sync pending"))
    {
        ("Sync pending", p.warning)
    } else {
        ("Online", p.success)
    };
    row()
        .w_full()
        .h(p.status_height() - 1.)
        .center_y()
        .px(17.)
        .gap(8.)
        .child(
            press(p, "node", "Node status", open(Panel::Settings))
                .px(6.)
                .h(30.)
                .child(el().size(7., 7.).radius(4.).fill(indicator))
                .child(p.label(status, 12., 400., p.muted)),
        )
        .child(if s.importing { el() } else { gap() })
        .child(
            if let Some(sync) = s.initial_sync.as_ref().filter(|_| s.importing) {
                initial_sync::status(p, sync, width)
            } else if s.importing {
                row()
                    .center_y()
                    .gap(8.)
                    .grow(1.)
                    .min_w(0.)
                    .child(
                        p.label(&s.progress, 12., 500., p.fg)
                            .align(Align::End)
                            .grow(1.)
                            .min_w(0.)
                            .truncate()
                            .help(s.progress.clone()),
                    )
                    .child(small(p, "stop", "Stop", |s, _| s.cancel_scan()))
            } else if s.copied.is_some() && s.panel == Panel::None {
                copied(p)
            } else {
                p.label(summary, 12., 400., p.muted)
                    .truncate()
                    .min_w(0.)
                    .shrink()
            },
        )
}
fn copied(p: Style) -> El {
    p.label("Copied to clipboard", 13., 500., p.success)
        .key("copied")
        .role("status")
        .live_region(LiveRegion::Polite)
}
fn clear_search(s: &mut State, _: &mut Tx) {
    s.query.clear();
    s.reset_results();
}
fn empty(s: &State, p: Style, title: &str, body: &str) -> El {
    col()
        .grow(1.)
        .w_full()
        .center()
        .gap(13.)
        .child(icon(s, "box", 34., p.muted))
        .child(p.label(title, 22., 600., p.fg))
        .child(p.label(body, 14., 400., p.muted))
        .child(el().h(5.))
        .child(primary(p, "start-pin", "Pin", open(Panel::Pin)))
}
fn thumb(s: &State, p: Style, k: &str, size: f32, fill: bool) -> El {
    let b = el()
        .size(size, size)
        .center()
        .radius(3.)
        .fill(p.soft)
        .border(
            1.,
            if p.k.dark { Color::WHITE } else { Color::BLACK }.alpha(0.10),
        );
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
    let key = list
        .key_ref()
        .expect("Paginated lists need a scroll key")
        .to_owned();
    list.child(pager(p, &key, page, len, limit, set_page))
}
fn pager(
    p: Style,
    key: &str,
    page: usize,
    len: usize,
    limit: usize,
    set_page: fn(&mut State, usize),
) -> El {
    let button = |direction: &str, title: &str, target| {
        let scroll_key = key.to_owned();
        action(
            p,
            &format!("{key}-{direction}"),
            title,
            B::Ghost,
            Size::Regular,
            move |s, tx| {
                set_page(s, target);
                tx.scroll_to_instant(&scroll_key, 0., 0.);
                s.load_thumbs();
            },
        )
    };
    let mut r = row().center().w_full().gap(12.).min_h(44.);
    if page > 0 {
        r = r.child(button("previous", "Previous", page - 1))
    }
    r = r.child(p.label(
        format!("{} / {}", page + 1, len.div_ceil(limit)),
        13.,
        400.,
        p.muted,
    ));
    if (page + 1) * limit < len {
        r = r.child(button("next", "Next", page + 1))
    }
    r
}
fn pane_pad(width: f32) -> f32 {
    (24. + (width - 720.) * 0.14)
        .clamp(24., 96.)
        .max((width - 1280.) / 2.)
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
    Button::new(format!("{action} ({count})"))
        .leading(icon(s, "refresh-cw", 15., p.fg))
        .disabled(s.scan.is_some())
        .on_press(|s: &mut State, _: &mut Tx| s.retry_broken(RetryScope::Visible))
        .build(p.k)
        .press_on_return()
        .key("retry-broken")
}

fn gallery(s: &State, p: Style, width: f32, layer: &mut Vec<El>) -> (El, String) {
    let works = s.gallery();
    let total = works.len();
    let summary = if total == 1 {
        "1 artwork".into()
    } else {
        format!("{total} artworks")
    };
    let (pad, n, size) = collections::dimensions(p, width);
    let page = s.page.min(total.saturating_sub(1) / 60);
    let leading = if let Some(stat) = s.stat {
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
                    .child(p.label("Stats", 14., 400., p.muted)),
            )
            .child(
                p.label(&title, 15., 600., p.fg)
                    .key("category-title")
                    .help(title)
                    .truncate()
                    .min_w(0.)
                    .shrink(),
            )
            .child(glyph(
                s,
                p,
                "x",
                "clear-stat",
                "Clear category filter",
                |s, _| {
                    s.clear_stat();
                    s.page = 0;
                    s.load_thumbs();
                },
            ))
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
                .child(p.label("Collections", 14., 400., p.muted)),
            )
            .child(
                p.label(s.lib.name(&s.filter), 15., 600., p.fg)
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
    };
    let sort = rune_kit_core::Select::new("gallery-sort", &["Recently added", "Oldest first"])
        .label("Artwork order")
        .appearance(rune_kit_core::SelectAppearance::Field)
        .control_size(Size::Regular)
        .width(p.k.text_size(142.) + 22.)
        .open_state(&s.sort_menu, |s: &mut State| &mut s.sort_menu)
        .current(Some(if s.reverse {
            "Oldest first"
        } else {
            "Recently added"
        }))
        .on_choose(|s: &mut State, order, tx| {
            s.reverse = order == "Oldest first";
            s.page = 0;
            tx.scroll_to_instant("gallery-grid", 0., 0.);
            s.load_thumbs()
        })
        .build(p.k, layer);
    let has_retry = s.stat == Some(Stat::Broken) && total > 0;
    let mut bar = row().w_full().gap(10.).center_y();
    let mut body = col().w_full().grow(1.).min_h(0.).px(pad);
    let room = width - 2. * pad;
    let split = room
        < p.k.text_size(if has_retry {
            536.
        } else if !s.filter.is_empty() || s.stat.is_some() {
            426.
        } else {
            330.
        });
    if split {
        body = body.child(row().w_full().pt(12.).center_y().child(leading));
        if has_retry {
            bar = bar.child(retry_all(s, p, total));
        }
        bar = bar.child(gap());
    } else {
        bar = bar.child(leading.key("gallery-scope"));
        if s.stat.is_none() && s.filter.is_empty() {
            bar = bar.child(gap().key("sort-gap"));
        }
        if has_retry {
            bar = bar.child(retry_all(s, p, total));
        }
    }
    body = body.child(bar.min_h(72.).py(if split { 8. } else { 12. }).child(sort));
    let mut grid = scroll("gallery-grid").gap(24.);
    if let Some(reason) = &s.broken_reason {
        grid = grid.child(p.label(reason, 14., 500., p.muted).wrap_anywhere().w_full());
    }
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
            .gap(24.);
        for &&(i, e) in chunk {
            let w = &e.work;
            let title = gallery_title(w);
            let failed = broken(w);
            let mut card = col().key(format!("card-{i}")).w(size).gap(8.).child(
                col()
                    .key(format!("art-{i}"))
                    .w(size)
                    .gap(8.)
                    .role("button")
                    .label(&title)
                    .focusable(true)
                    .focus_ring(2., 2., p.k.c.border_focus)
                    .on_press(move |s: &mut State| s.open_art(i))
                    .press_on_return()
                    .child(if failed {
                        col()
                            .w(size)
                            .min_h(size)
                            .py(16.)
                            .center()
                            .gap(8.)
                            .radius(4.)
                            .fill(p.soft)
                            .hover(p.k.c.hover)
                            .child(p.label("Broken", 14., 600., p.danger))
                            .child(
                                p.label(w.issue_text(), 13., 400., p.fg)
                                    .align(Align::Center)
                                    .wrap_anywhere()
                                    .w(size - 36.),
                            )
                    } else {
                        thumb(s, p, w.preview(), size, true)
                    })
                    .child(
                        row()
                            .w_full()
                            .center_y()
                            .gap(6.)
                            .child(
                                p.label(title, 14., 500., p.fg)
                                    .grow(1.)
                                    .min_w(0.)
                                    .truncate(),
                            )
                            .child(p.label(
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
            if failed {
                card = card.child(
                    row().child(
                        small(
                            p,
                            &format!("retry-work-{i}"),
                            "Retry metadata",
                            move |s, _| s.retry_broken(RetryScope::Work(i)),
                        )
                        .disabled(s.scan.is_some()),
                    ),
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
                .child(p.label(
                    if !s.query.text.is_empty() {
                        "No matching artworks"
                    } else if s.broken_reason.is_some() {
                        "No works left in this group"
                    } else if s.stat.is_some() {
                        "No matching artworks"
                    } else {
                        "No artwork here yet"
                    },
                    20.,
                    600.,
                    p.fg,
                ))
                .child(if s.stat.is_some() {
                    back_link(s, p, "empty-stats", "Back to Stats", |s, _| {
                        s.goto(Tab::Stats)
                    })
                } else if s.query.text.is_empty() {
                    primary(p, "get-art", "Add account", open(Panel::Account))
                } else {
                    p.label(
                        "Try a different title, collection or token ID.",
                        14.,
                        400.,
                        p.muted,
                    )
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
fn media(s: &State, p: Style, w: &Work, width: f32, height: f32) -> El {
    if let Some(v) = &s.player.viewer {
        return v.element(width, height);
    }
    media_preview(s, p, w, width, height)
}

fn media_preview(s: &State, p: Style, w: &Work, width: f32, height: f32) -> El {
    if let Some(img) = s.images.get(if s.still {
        w.image.as_str()
    } else {
        w.preview()
    }) {
        if let Some(grid) = img.grid {
            let [a, b] = crate::thumbnail::pixel_fit(grid, width, height);
            return el().size(width, height).center().child(
                el().size(a, b)
                    .pixels_fit(img.image.pixels(), SurfaceFit::Fit),
            );
        }
        return el()
            .size(width, height)
            .pixels_fit(img.image.pixels(), SurfaceFit::Fit);
    }
    el().size(width, height).center().fill(p.soft).child(
        p.label(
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
        .w(width * 0.75),
    )
}
pub fn detached(s: &State, cx: &mut Cx<State>) -> El {
    let (width, height) = cx.window_size();
    let k = kit(s, cx);
    let p = Style::new(&k);
    if s.updates.status == crate::updates::Status::Restarting {
        return updates::restarting(p);
    }
    let bar_height = (p.icon_size() + 12.).max(DETACHED_TITLEBAR_HEIGHT);
    cx.titlebar_height(bar_height);
    let insets = cx.chrome_insets();
    let full = cx.is_full_screen();
    let mut view = col()
        .instant_changes()
        .w_full()
        .h_full()
        .pt(insets.top)
        .fill(p.bg);
    let Some(e) = s.pop_idx.and_then(|i| s.lib.items.get(i)) else {
        return view;
    };
    // Escape exits native full screen first. A second Escape returns to the main window.
    if full {
        view = view.on_escape(|_: &mut State, tx| tx.set_full_screen(false));
    }
    // Reserve equal space around the title, even when only one side has window controls.
    let right = insets.trailing + p.icon_size();
    let side = insets.leading.max(right);
    let bar = row()
        .key("detached-titlebar")
        .w_full()
        .h(bar_height)
        .pl(side + 12.)
        .pr(insets.trailing + 12.)
        .window_drag()
        .center_y()
        .child(
            p.label(&e.work.title, 14., 500., p.fg)
                .key("detached-title")
                .align(Align::Center)
                .truncate()
                .grow(1.)
                .min_w(0.),
        )
        .child(el().w(side - right))
        .child(glyph(
            s,
            p,
            if full { "minimize-2" } else { "maximize-2" },
            "detached-fullscreen",
            if full {
                "Exit full screen"
            } else {
                "Enter full screen"
            },
            move |_, tx| tx.set_full_screen(!full),
        ));
    let available = (height - insets.top - bar_height).max(1.);
    view.child(bar)
        .child(media(s, p, &e.work, width, available).key("detached-media"))
}
fn activity(s: &State, p: Style, width: f32) -> (El, String) {
    let pad = pane_pad(width);
    let mut list = scroll("jobs").pb(20.);
    let mut heading = row()
        .key("activity-heading")
        .w_full()
        .center_y()
        .gap(8.)
        .child(p.label("Activity", 20., 600., p.fg))
        .child(gap());
    let controls = row()
        .key("activity-controls")
        .center_y()
        .gap(8.)
        .child(navigation(
            s,
            p,
            "refresh-sources",
            "Manage sources",
            open(Panel::Sources),
        ))
        .child(
            btn(p, "retry", "Retry now", |s, _| {
                s.notice.clear();
                s.retry()
            })
            .disabled(!s.snap.pending.is_empty()),
        );
    if p.k.text_size(580.) > width - 2. * pad {
        list = list
            .child(heading.py(12.))
            .child(controls)
            .child(el().key("activity-spacing").h(12.));
    } else {
        heading = heading.h(72.).child(controls);
        list = list.child(heading);
    }
    let has_review = (s.scan.is_some() && !s.importing) || s.review.source.is_some();
    if has_review {
        let (title, detail) = if s.scan.is_some() {
            ("View scan progress", s.progress.as_str())
        } else {
            (
                "Review import",
                s.review
                    .source
                    .as_ref()
                    .map_or("", |src| src.title.as_str()),
            )
        };
        list = list.child(rule(p).key("review-divider")).child(
            option_row(p, "review-import", title, detail, open(Panel::Review)).child(icon(
                s,
                "chevron-right",
                16.,
                p.muted,
            )),
        );
    }
    let term = s.query.text.to_lowercase();
    let (list_with_sync, pins) = dialogs::pins::activity(s, p, list, &term, width - 2. * pad);
    list = list_with_sync;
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
    if total == 0 && !pins.has_rows && !has_review {
        let (title, details) = if term.is_empty() {
            (
                "No activity yet",
                "Add an account or pin a file to see downloads and pin status here.",
            )
        } else {
            (
                "No matching activity",
                "Try a different title, collection or token ID.",
            )
        };
        list = list.child(
            col()
                .h(240.)
                .w_full()
                .center()
                .gap(12.)
                .child(icon(s, "activity", 32., p.muted))
                .child(p.label(title, 18., 600., p.fg))
                .child(
                    p.label(details, 14., 400., p.muted)
                        .wrap()
                        .w_full()
                        .align(Align::Center),
                ),
        );
    }
    for (i, e) in jobs.into_iter().skip(page * 100).take(100) {
        let ready = s.snap.ready(&e.work);
        let status = s.snap.status(e);
        let failure = !ready
            && !e.paused
            && e.work
                .paths
                .iter()
                .any(|key| s.snap.errors.contains_key(key));
        let title = &e.work.title;
        let mut job = row()
            .key(format!("job-{i}"))
            .py(10.)
            .w_full()
            .center_y()
            .gap(12.)
            .child(
                p.label(title, 14., 500., p.fg)
                    .grow(1.)
                    .min_w(0.)
                    .truncate()
                    .help(title.clone()),
            )
            .child(
                p.label(
                    if failure { "Failed" } else { &status },
                    13.,
                    500.,
                    if failure {
                        p.danger
                    } else if e.paused {
                        p.warning
                    } else if ready {
                        p.success
                    } else {
                        p.muted
                    },
                )
                .w(p.k.text_size(104.)),
            );
        let pause = if e.paused { "Resume" } else { "Pause" };
        let (remove_icon, remove) = if pins.managed_pin(&e.work) {
            ("sliders-horizontal", "Manage pins for")
        } else if e.work.token.is_some() {
            ("trash", "Remove artwork version")
        } else if ready {
            ("pin-off", "Unpin")
        } else {
            ("x", "Cancel pin request for")
        };
        job = job
            .child(if !ready || e.paused {
                glyph(
                    s,
                    p,
                    if e.paused { "play" } else { "pause" },
                    &format!("pause-{i}"),
                    &format!("{pause} {title}"),
                    move |s, _| {
                        s.lib.items[i].paused = !s.lib.items[i].paused;
                        s.save()
                    },
                )
            } else {
                el().w(p.icon_size())
            })
            .child(glyph(
                s,
                p,
                remove_icon,
                &format!("cancel-{i}"),
                &format!("{remove} {title}…"),
                move |s, _| s.confirm_remove(i),
            ));
        list = list
            .child(rule(p).key(format!("job-divider-{i}")))
            .child(job);
        if failure {
            list = list.child(
                p.label(status, 13., 400., p.danger)
                    .key(format!("job-error-{i}"))
                    .wrap_anywhere()
                    .w_full()
                    .pb(12.)
                    .selectable(true),
            );
        }
    }
    (
        col().grow(1.).min_h(0.).w_full().px(pad).child(paginated(
            list,
            p,
            page,
            total,
            100,
            |s, i| s.jobs_page = i,
        )),
        if total == 0 {
            String::new()
        } else {
            format!("IPFS jobs · {done} of {total} pinned")
        },
    )
}
pub fn view(s: &State, cx: &mut Cx<State>) -> El {
    #[cfg(feature = "snapshots")]
    if s.headless && s.pop_idx.is_some() {
        return detached(s, cx);
    }
    s.updates.on_view(&s.h);
    let k = kit(s, cx);
    let p = Style::new(&k);
    if s.updates.status == crate::updates::Status::Restarting {
        return updates::restarting(p);
    }
    let (w, h) = cx.window_size();
    let insets = cx.chrome_insets();
    let h = h - insets.top;
    let mut layer = Vec::new();
    if let Some(sync) = s.initial_sync.as_ref().filter(|_| s.initial_sync_visible()) {
        if s.panel != Panel::None {
            dialogs::panel(s, p, w, h, insets, &mut layer);
        }
        return initial_sync::screen(s, p, cx, sync).children(layer);
    }
    let (screen, (body, summary)) = match s.tab {
        Tab::Collections => {
            let screen = if collections::is_welcome(s) {
                "welcome"
            } else {
                "collections"
            };
            (screen, collections::grid(s, p, w))
        }
        Tab::Stats => ("stats", stats::view(s, p, w, h)),
        Tab::Files => ("files", files::view(s, p, w)),
        Tab::Gallery => {
            if let Some(i) = s.view_idx
                && s.lib.items.get(i).is_some_and(|e| s.snap.is_art(&e.work))
            {
                ("artwork", viewer::art(s, p, i, w, h))
            } else {
                ("gallery", gallery(s, p, w, &mut layer))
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
        .role("tabpanel")
        .label(TABS.iter().find(|t| t.1 == s.tab).unwrap().0)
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
        .pt(insets.top)
        .child(header(s, p, w, insets).key("toolbar").motion(Spring::NONE))
        .child(rule(p));
    if !s.notice.is_empty() && s.panel == Panel::None {
        root = root.child(
            row()
                .key("notice")
                .h(notice_height(p))
                .role("alert")
                .w_full()
                .px(22.)
                .center_y()
                .fill(p.soft)
                .child(
                    scroll("notice-text").w(0.).grow(1.).child(
                        p.label(&s.notice, 13., 400., p.fg)
                            .wrap_anywhere()
                            .w_full()
                            .selectable(true),
                    ),
                )
                .child(glyph(s, p, "x", "dismiss", "Dismiss notice", |s, _| {
                    s.notice.clear()
                })),
        )
    }
    if !s.query.text.is_empty() && s.view_idx.is_none() {
        root = root.child(
            row()
                .key("filter-bar")
                .w_full()
                .px(pane_pad(w))
                .pt(12.)
                .gap(8.)
                .center_y()
                .child(icon(s, "search", 15., p.muted))
                .child(
                    p.label(&s.query.text, 14., 500., p.fg)
                        .shrink()
                        .min_w(0.)
                        .truncate(),
                )
                .child(glyph(
                    s,
                    p,
                    "x",
                    "clear-filter",
                    "Clear search",
                    clear_search,
                )),
        );
    }
    root = root
        .child(content)
        .child(rule(p))
        .child(footer(s, p, summary, w).key("status"));
    if s.panel != Panel::None {
        dialogs::panel(s, p, w, h, insets, &mut layer);
    }
    root.children(layer)
}
