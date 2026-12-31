use super::*;
use crate::app::files::{FileRow, PAGE};
use rune_kit_core::{Cell, Table, TableColumn, TableStyle};
use std::borrow::Cow;

#[cfg(test)]
mod tests;

const VIEWPORT: &str = "files-list/viewport";

fn open_row(s: &mut State, id: &str, tx: &mut Tx) {
    if s.panel != Panel::None || s.opening_folder.is_some() {
        return;
    }
    if let Some(row) = s.page_files().iter().find(|r| r.id == id) {
        let file = row.file.clone();
        s.file_table.select(id);
        tx.focus("files-list", true);
        s.open_file(file);
    }
}

fn name(s: &State, p: Style, item: &FileRow) -> El {
    let f = &item.file;
    let entry = item.artwork.map(|i| &s.lib.items[i]);
    let img = if let Some(e) = entry
        && !f.dir
        && !f.json()
        && !f.html()
        && s.images.contains_key(&e.work.image)
    {
        thumb(s, p, &e.work.image, 32., true)
    } else {
        let name = if f.dir {
            "folder"
        } else if f.json() {
            "file-text"
        } else if f.html() {
            "play"
        } else {
            "file"
        };
        el().size(32., 32.)
            .center()
            .child(icon(s, name, 20., p.muted))
    };
    let name = if f.name == f.cid {
        short(&f.name)
    } else {
        f.name.clone()
    };
    let mut r = row().center_y().w_full().gap(12.).child(img).child(
        p.label(name, 14., 500., p.fg)
            .truncate()
            .grow(1.)
            .min_w(0.)
            .help(f.name.clone()),
    );
    if entry.is_some_and(|e| !s.snap.ready(&e.work)) {
        r = r.child(icon(s, "refresh-cw", 14., p.warning).label("Sync pending"))
    }
    r
}

fn table(s: &State, p: Style, width: f32) -> El {
    let k = p.k;
    let scale = k.text_scale();
    let height = (k.ty.ui.line_height + 16.).max(48.);
    let style = TableStyle {
        row_height: height,
        header_height: (k.ty.small.line_height + 12.).max(34.),
        cell_pad: 12.,
        font: k.ty.ui.features("'tnum' 1"),
        mono: TextStyle {
            size: k.text_size(13.),
            line_height: k.text_size(18.),
            ..k.ty.mono
        },
        header_font: k.ty.text_small_medium,
        rule: p.line,
        ..TableStyle::from_kit(k)
    };
    let kit = k.clone();
    let page_kit = kit.clone();
    let cid = if width < 840. { 164. } else { 220. };
    let wide = (156. + cid + 104. + 152.) * scale > width - 2. * pane_pad(width);
    Table::new(
        |s: &State| &s.file_table,
        |s: &mut State| &mut s.file_table,
        |s| s.page_files().len() + usize::from(s.file_rows().len() > PAGE),
        |s, i| Cow::Borrowed(s.page_files().get(i).map_or("pager", |r| r.id.as_str())),
    )
    .key("files-list")
    .name("Pinned files")
    .style(style)
    .scroll_wide(wide)
    .frozen_columns(usize::from(wide))
    .column(
        TableColumn::new("name", "Name")
            .flex(1.)
            .min(156. * scale)
            .sortable(),
    )
    .column(
        TableColumn::new("cid", "Content ID")
            .width(cid * scale)
            .resizable(false),
    )
    .column(
        TableColumn::new("size", "Size")
            .width(104. * scale)
            .align(Align::End)
            .resizable(false),
    )
    .column(
        TableColumn::new("date", "Added")
            .width(152. * scale)
            .align(Align::End)
            .resizable(false),
    )
    .cell(move |s, i, col| {
        let Some(r) = s.page_files().get(i) else {
            return Cell::text("");
        };
        let f = &r.file;
        match col {
            "name" => Cell::el(name(s, Style::new(&kit), r).key(format!("file-{i}"))),
            "cid" => Cell::text(short(&f.cid)).mono().muted(),
            "size" => Cell::text(bytes(f.size)),
            _ => Cell::text(
                r.artwork
                    .map_or_else(|| "Local".into(), |j| date(s.lib.items[j].when)),
            )
            .muted(),
        }
    })
    .row(move |s, i, r| {
        let Some(file) = s.page_files().get(i) else {
            return pager(
                Style::new(&page_kit),
                VIEWPORT,
                s.file_page_index(),
                s.file_rows().len(),
                PAGE,
                |s, page| {
                    s.file_page = page;
                    s.file_table.reset_selection();
                },
            )
            .h(height);
        };
        let id = file.id.clone();
        r.child(
            el().absolute(0., height - 1.)
                .h(1.)
                .w_full()
                .fill(page_kit.c.border_muted),
        )
        .on_press(move |s: &mut State, tx: &mut Tx| open_row(s, &id, tx))
    })
    .on_open(open_row)
    .on_sort(|s, _, _, tx| {
        s.file_page = 0;
        tx.scroll_to_instant(VIEWPORT, 0., 0.);
        s.load_thumbs()
    })
    .build(s, k)
    .grow(1.)
    .min_h(0.)
}

fn contents(s: &State, p: Style, width: f32, total: usize) -> El {
    if total == 0 && s.current_folder().is_none() && s.query.text.is_empty() {
        return empty(
            s,
            p,
            "No pinned files yet",
            "Drop files or folders here, or choose Pin.",
        );
    }
    let bar = row().key("files-header").h(72.).center_y().w_full();
    let bar = if let Some(folder) = s.current_folder() {
        let cid = folder.cid.clone();
        let up = press(p, "up", "Parent folder", |s, _| s.parent_folder())
            .min_h(36.)
            .shrink()
            .min_w(0.)
            .child(icon(s, "chevron-left", 16., p.muted))
            .child(
                p.label(&folder.name, 18., 600., p.fg)
                    .help(folder.name.clone())
                    .truncate()
                    .min_w(0.)
                    .shrink(),
            );
        bar.child(up).child(
            glyph(
                s,
                p,
                "copy",
                "copy-folder-cid",
                "Copy folder CID",
                move |s, tx| s.copy(tx, &cid),
            )
            .ml(8.),
        )
    } else {
        bar.child(p.label("Pinned files", 20., 600., p.fg).key("files-title"))
    };
    let bar = bar.child(gap()).child(
        Button::new("Pin…")
            .variant(B::Submit)
            .leading(icon(s, "plus", 15., p.k.c.submit_icon))
            .on_press(open(Panel::Pin))
            .build(p.k)
            .press_on_return()
            .key("pin")
            .label("Pin a file, folder, CID, IPFS URL or Ethereum contract"),
    );
    col()
        .grow(1.)
        .min_h(0.)
        .w_full()
        .px(pane_pad(width))
        .child(bar)
        .child(if total == 0 {
            p.label(
                if s.query.text.is_empty() {
                    "Empty directory"
                } else {
                    "No matching files"
                },
                14.,
                400.,
                p.muted,
            )
            .key("no-files")
        } else {
            table(s, p, width)
        })
}

pub(super) fn view(s: &State, p: Style, width: f32) -> (El, String) {
    let total = s.file_rows().len();
    let noun = if total == 1 { "item" } else { "items" };
    let summary = format!("{total} {noun}    ·    {} stored", bytes(s.snap.bytes));
    let body = contents(s, p, width, total);
    if !s.can_drop_files() {
        return (body, summary);
    }
    let mut body = body
        .drop_feedback(|_: &State, _| DropFeedback::copy())
        .on_drop_hover(|s: &mut State, over, tx| {
            s.drop_hover = over && tx.drop_operation() == Some(DragOperation::Copy)
        })
        .on_drop_files(|s: &mut State, paths, tx| {
            if tx.drop_operation() == Some(DragOperation::Copy) {
                s.drop_files(paths)
            }
        });
    if s.drop_hover {
        body = body.child(
            el().key("files-drop-hint")
                .absolute(0., 0.)
                .w_full()
                .h_full()
                .padding(12.)
                .child(
                    col()
                        .w_full()
                        .h_full()
                        .center()
                        .gap(12.)
                        .radius(12.)
                        .fill(p.bg.alpha(0.94))
                        .border(2., p.accent)
                        .child(icon(s, "box", 34., p.accent))
                        .child(
                            p.label("Drop to review before pinning", 20., 600., p.fg)
                                .role("status"),
                        ),
                ),
        );
    }
    (body, summary)
}
