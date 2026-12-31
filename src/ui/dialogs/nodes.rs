use super::*;
use crate::{
    app::nodes::Editor,
    connections::{Auth, Connection},
};

fn status(s: &State, p: Style, id: &str, enabled: bool) -> El {
    let report = s
        .snap
        .node_ids
        .iter()
        .position(|node| node == id)
        .and_then(|i| s.snap.nodes.get(i));
    let (label, color) = match (enabled, report) {
        (false, _) => ("Disabled".to_owned(), p.muted),
        (_, None) if id.is_empty() && s.node.is_none() => ("Starting…".into(), p.muted),
        (_, None) => ("Checking…".into(), p.muted),
        (_, Some(text)) if text == "Checking…" => (text.clone(), p.muted),
        (_, Some(text)) if text.starts_with("offline") || text.starts_with("Sync pending") => {
            (text.replacen("offline", "Offline", 1), p.warning)
        }
        (_, Some(text)) => (format!("Connected · {text}"), p.success),
    };
    p.label(label, 13., 400., color)
        .wrap_anywhere()
        .w_full()
        .key(format!("node-status-{id}"))
}

fn target(s: &State, p: Style, node: &Connection) -> El {
    let id = node.id.clone();
    let toggle = Switch::new(node.enabled)
        .control_size(Size::Small)
        .label(format!("Sync to {}", node.name))
        .hide_label()
        .on_toggle(move |s: &mut State| s.toggle_node(&id))
        .build(p.k)
        .key(format!("node-sync-{}", node.id));
    let id = node.id.clone();
    let edit = small(p, &format!("node-edit-{id}"), "Edit", move |s, tx| {
        if let Some(node) = s.lib.settings.nodes.iter().find(|n| n.id == id).cloned() {
            s.edit_node(Some(&node), tx);
        }
    })
    .label(format!("Edit {}", node.name));
    let details = col()
        .grow(1.)
        .min_w(0.)
        .gap(2.)
        .child(
            p.label(&node.name, 14., 500., p.fg)
                .w_full()
                .wrap_anywhere(),
        )
        .child(
            p.label(&node.url, 13., 400., p.muted)
                .w_full()
                .truncate()
                .help(node.url.clone()),
        )
        .child(status(s, p, &node.id, node.enabled));
    row()
        .key(format!("node-row-{}", node.id))
        .w_full()
        .center_y()
        .gap(14.)
        .child(details)
        .child(edit)
        .child(toggle)
}

pub(super) fn list(s: &State, p: Style) -> El {
    let mut bundled = col()
        .w_full()
        .gap(2.)
        .child(p.label("Bundled node", 14., 500., p.fg));
    if let Some(node) = &s.node {
        bundled = bundled.child(caption(
            &format!(
                "{}   ·   {} peers   ·   {} stored",
                node.url,
                s.snap.peers,
                bytes(s.snap.bytes)
            ),
            p,
        ));
    }
    let mut list = col()
        .w_full()
        .gap(12.)
        .child(
            row()
                .w_full()
                .center_y()
                .gap(8.)
                .child(p.label("IPFS nodes", 16., 600., p.fg))
                .child(gap())
                .child(
                    small(p, "sync", "Check now", |s, _| s.retry())
                        .label("Check nodes now")
                        .disabled(!s.snap.pending.is_empty()),
                )
                .child(small(p, "node-add", "Add node", |s, tx| {
                    s.edit_node(None, tx)
                })),
        )
        .child(bundled.child(status(s, p, "", true)));
    for node in &s.lib.settings.nodes {
        list = list.child(target(s, p, node));
    }
    list.child(caption(
        "Enabled nodes receive all current and future Archivist pins, including your files and folders.",
        p,
    ))
}

// Enter in a text field must never authorize copying the library to a server.
fn focus_test(_: &mut State, tx: &mut Tx) {
    tx.focus_and_reveal("node-test", true);
}

fn auth(s: &State, p: Style, editor: &Editor) -> El {
    const MODES: [Auth; 4] = [Auth::None, Auth::Bearer, Auth::Basic, Auth::ApiKey];
    let mut modes = SegmentedControl::new(
        &["None", "Bearer", "Basic", "API key"],
        MODES.iter().position(|auth| *auth == editor.auth),
    )
    .label("Authentication")
    .segment_key(0, "node-auth-none")
    .segment_key(1, "node-auth-bearer")
    .segment_key(2, "node-auth-basic")
    .segment_key(3, "node-auth-key")
    .segment_size(100., p.k.text_size(20.) + 12.)
    .width(None)
    .on_pick(|s: &mut State, i, tx| {
        if let Some(editor) = &mut s.node_editor
            && !editor.busy
        {
            editor.select_auth(MODES[i]);
            match editor.auth {
                Auth::Bearer => tx.scroll_into_view("node-token-field"),
                Auth::Basic => tx.scroll_into_view("node-password-field"),
                Auth::ApiKey => tx.scroll_into_view("node-key-field"),
                Auth::None => {}
            }
        }
    });
    if editor.busy {
        for i in 0..MODES.len() {
            modes = modes.segment_state(i, rune_kit_core::State::Disabled);
        }
    }
    let mut body = col()
        .w_full()
        .gap(8.)
        .child(p.label("Authentication", 14., 500., p.fg))
        .child(modes.build(p.k).key("node-auth"));
    let (key, hint) = match editor.auth {
        Auth::None => return body,
        Auth::Basic => {
            body = body.child(
                field(
                    s,
                    p,
                    &editor.username,
                    "node-username",
                    "Kubo username",
                    |s| &mut s.node_editor.as_mut().unwrap().username,
                    |_, tx| tx.focus_in_and_reveal("node-password", "input", false),
                )
                .key("node-username-field"),
            );
            ("node-password", "Enter password")
        }
        Auth::ApiKey => {
            body = body.child(
                field(
                    s,
                    p,
                    &editor.header,
                    "node-header",
                    "X-API-Key",
                    |s| &mut s.node_editor.as_mut().unwrap().header,
                    |_, tx| tx.focus_in_and_reveal("node-key", "input", false),
                )
                .key("node-header-field"),
            );
            ("node-key", "Enter API key")
        }
        Auth::Bearer => ("node-token", "Enter bearer token"),
    };
    let saved = &editor.original;
    let keep = saved.credential.is_some()
        && saved.auth == editor.auth
        && crate::kubo::endpoint(&editor.url.text).is_ok_and(|url| url == saved.url)
        && (editor.auth != Auth::Basic || saved.username == editor.username.text.trim())
        && (editor.auth != Auth::ApiKey || saved.header == editor.header.text.trim());
    body.child(
        field(
            s,
            p,
            &editor.secret,
            key,
            if keep {
                "Leave blank to keep saved credential"
            } else {
                hint
            },
            |s| &mut s.node_editor.as_mut().unwrap().secret,
            focus_test,
        )
        .key(format!("{key}-field")),
    )
    .child(caption(
        "Use a scoped credential. Archivist saves it in your system keychain.",
        p,
    ))
}

fn notice(editor: &Editor, p: Style) -> El {
    let (message, color, role) = match &editor.result {
        Some(Ok(message)) => (message.as_str(), p.success, "status"),
        Some(Err(message)) => (message.as_str(), p.danger, "alert"),
        None if editor.busy && editor.testing => ("Testing connection…", p.muted, "status"),
        None if editor.busy => ("Saving node…", p.muted, "status"),
        None => return el().h(0.),
    };
    let message = if matches!(editor.result, Some(Ok(_))) {
        format!("{message} · Write access untested")
    } else {
        message.to_owned()
    };
    p.label(message, 13., 500., color)
        .key("node-result")
        .role(role)
        .w_full()
        .wrap_anywhere()
}

fn remove(p: Style, editor: &Editor) -> El {
    let id = editor.original.id.clone();
    let body = stack()
        .child(
            p.label(&editor.original.name, 16., 600., p.fg)
                .w_full()
                .wrap_anywhere(),
        )
        .child(caption(
            "Archivist will forget this connection. The node keeps its existing pins.",
            p,
        ))
        .child(notice(editor, p));
    stack().child(dialog_scroll(body)).child(confirmation(
        p,
        "Remove node",
        B::Danger,
        move |s, _| s.remove_node(&id),
    ))
}

pub(super) fn dialog(s: &State, p: Style, editor: &Editor) -> (&'static str, El) {
    if editor.confirming {
        return ("Remove node?", remove(p, editor));
    }
    let new = editor.original.id.is_empty();
    let mut body = scroll("node-editor")
        .pt(3.)
        .px(3.)
        .gap(14.)
        .child(field(
            s,
            p,
            &editor.name,
            "node-name",
            "Studio archive",
            |s| &mut s.node_editor.as_mut().unwrap().name,
            |_, tx| tx.focus_in_and_reveal("node-url", "input", false),
        ))
        .child(
            col()
                .w_full()
                .gap(6.)
                .child(field(
                    s,
                    p,
                    &editor.url,
                    "node-url",
                    "https://ipfs.example.org",
                    |s| &mut s.node_editor.as_mut().unwrap().url,
                    focus_test,
                ))
                .child(caption(
                    "Remote nodes use HTTPS. For local Kubo, try http://127.0.0.1:5001.",
                    p,
                )),
        )
        .child(auth(s, p, editor));
    if !new {
        body = body.child(
            row().child(
                action(
                    p,
                    "node-remove",
                    "Remove node…",
                    B::Ghost,
                    Size::Regular,
                    |s, tx| {
                        if let Some(editor) = &mut s.node_editor
                            && !editor.busy
                        {
                            editor.result = None;
                            editor.confirming = true;
                            tx.focus("cancel", true);
                        }
                    },
                )
                .disabled(editor.busy),
            ),
        );
    }
    let disclosure = if editor.original.enabled {
        "Saving shares all current and future Archivist pins with this node, including your files and folders."
    } else {
        "Sync is off. Enabling this node shares all Archivist pins, including your files and folders."
    };
    let controls = row()
        .w_full()
        .gap(12.)
        .center_y()
        .child(
            btn(p, "node-test", "Test connection", |s, _| s.apply_node(true))
                .help("Read the node ID and pin list without making changes")
                .description("Read the node ID and pin list without making changes")
                .disabled(editor.busy),
        )
        .child(gap())
        .child(
            action(p, "cancel", "Cancel", B::Ghost, Size::Regular, dismiss).disabled(editor.busy),
        )
        .child(
            primary(p, "confirm", "Save node", |s, _| s.apply_node(false))
                .description(disclosure)
                .disabled(editor.busy),
        );
    let mut content = stack().h(590.).child(body);
    if editor.busy || editor.result.is_some() {
        content = content.child(notice(editor, p));
    }
    (
        if new {
            "Add IPFS node"
        } else {
            "Edit IPFS node"
        },
        content
            .child(rule(p))
            .child(caption(disclosure, p).key("node-sharing"))
            .child(controls),
    )
}
