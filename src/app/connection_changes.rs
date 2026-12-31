use super::State;
use crate::connections::{Auth, Connection};
use std::thread;

impl State {
    pub fn submit_node(&mut self, config: Connection, secret: String, test_only: bool) {
        let Some(editor) = self.node_editor.as_mut().filter(|e| !e.busy) else {
            return;
        };
        let config = match config.prepare(&self.lib.settings.nodes, &secret, test_only) {
            Ok(config) => config,
            Err(error) => {
                editor.fail(error.to_string());
                return;
            }
        };
        if self
            .node
            .as_ref()
            .is_some_and(|local| local.url == config.url)
        {
            editor.fail("The bundled node is already connected.".into());
            return;
        }
        let h = self.h.clone();
        if test_only {
            editor.busy = true;
            thread::spawn(move || {
                let result = config.test(&secret).map_err(|e| e.to_string());
                h.update(move |s, _| {
                    if let Some(editor) = &mut s.node_editor {
                        editor.finish_test(result);
                    }
                });
            });
        } else if config.auth != Auth::None && !secret.is_empty() {
            editor.busy = true;
            // Do not replace the old key in place. A failed SQLite commit must
            // leave the previous endpoint and its credential usable together.
            thread::spawn(move || {
                let result = config.store_secret(&secret);
                h.update(move |s, _| match result {
                    Ok(()) => s.save_node(config, true),
                    Err(error) => {
                        if let Some(editor) = &mut s.node_editor {
                            editor.fail(error.to_string());
                        }
                    }
                });
            });
        } else {
            self.save_node(config, false);
        }
    }

    fn save_node(&mut self, config: Connection, staged: bool) {
        let mut nodes = self.lib.settings.nodes.clone();
        if let Some(slot) = nodes.iter_mut().find(|n| n.id == config.id) {
            *slot = config.clone();
        } else {
            nodes.push(config.clone());
        }
        if !self.commit_nodes(nodes) && staged {
            self.discard_credential(config);
        }
    }

    pub fn toggle_node(&mut self, id: &str) {
        if self.node_editor.is_some() {
            return;
        }
        let mut nodes = self.lib.settings.nodes.clone();
        if let Some(node) = nodes.iter_mut().find(|n| n.id == id) {
            node.enabled = !node.enabled;
            self.commit_nodes(nodes);
        }
    }

    pub fn remove_node(&mut self, id: &str) {
        if self.node_editor.as_ref().is_some_and(|editor| editor.busy) {
            return;
        }
        let mut nodes = self.lib.settings.nodes.clone();
        nodes.retain(|n| n.id != id);
        if nodes.len() != self.lib.settings.nodes.len() {
            self.commit_nodes(nodes);
        }
    }

    fn commit_nodes(&mut self, nodes: Vec<Connection>) -> bool {
        let previous = std::mem::replace(&mut self.lib.settings.nodes, nodes);
        if !self.persist(false) {
            self.lib.settings.nodes = previous;
            if let Some(editor) = &mut self.node_editor {
                editor.fail(std::mem::take(&mut self.notice));
            }
            return false;
        }
        self.node_editor = None;
        self.notice.clear();
        let nodes = self.lib.settings.nodes.clone();
        self.snap
            .sessions
            .clone()
            .update(&previous, &nodes, || self.retry());
        for old in previous {
            if old.credential.is_some()
                && !self
                    .lib
                    .settings
                    .nodes
                    .iter()
                    .any(|n| n.id == old.id && n.credential == old.credential)
            {
                self.discard_credential(old);
            }
        }
        // Discard cached remote pin lists and authenticated handles immediately.
        // A stale generation cannot publish its snapshot after retry().
        self.snap.targets.truncate(1);
        self.snap.nodes.truncate(1);
        self.snap.pins.truncate(1);
        self.snap.node_ids.truncate(1);
        if !self.snap.pins.is_empty() {
            for node in self.lib.settings.nodes.iter().filter(|n| n.enabled) {
                self.snap.pins.push(Default::default());
                self.snap.targets.push(None);
                self.snap.node_ids.push(node.id.clone());
                self.snap.nodes.push("Checking…".into());
            }
        }
        self.snap.errors.clear();
        self.file_rows.take();
        true
    }

    fn discard_credential(&self, config: Connection) {
        let h = self.h.clone();
        thread::spawn(move || {
            if config.forget_secret().is_err() {
                h.update(|s, _| {
                    s.notice =
                        "Could not delete the old Kubo credential from the system keychain.".into()
                });
            }
        });
    }
}
