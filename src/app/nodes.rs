use super::{State, TextEdit, Tx};
use crate::connections::{Auth, Connection};

pub struct Editor {
    pub original: Connection,
    pub name: TextEdit,
    pub url: TextEdit,
    pub auth: Auth,
    pub username: TextEdit,
    pub header: TextEdit,
    pub secret: TextEdit,
    pub busy: bool,
    pub testing: bool,
    pub confirming: bool,
    pub result: Option<Result<String, String>>,
}

impl Editor {
    pub fn new(node: Option<&Connection>) -> Self {
        let original = node.cloned().unwrap_or_default();
        Self {
            name: TextEdit::new(&original.name),
            url: TextEdit::new(&original.url),
            auth: original.auth,
            username: TextEdit::new(&original.username),
            header: TextEdit::new(if original.header.is_empty() {
                "X-API-Key"
            } else {
                &original.header
            }),
            // Never copy a saved password or key into the editor.
            secret: TextEdit::new("").secure(),
            original,
            busy: false,
            testing: false,
            confirming: false,
            result: None,
        }
    }

    pub fn select_auth(&mut self, auth: Auth) {
        if self.busy || auth == self.auth {
            return;
        }
        self.auth = auth;
        self.secret = TextEdit::new("").secure();
        self.result = None;
    }

    pub fn finish_test(&mut self, result: Result<String, String>) {
        self.busy = false;
        self.testing = false;
        self.result = Some(result);
    }

    pub fn fail(&mut self, error: String) {
        self.finish_test(Err(error));
    }

    fn config(&self) -> Connection {
        Connection {
            name: self.name.text.clone(),
            url: self.url.text.clone(),
            auth: self.auth,
            username: self.username.text.clone(),
            header: self.header.text.clone(),
            ..self.original.clone()
        }
    }
}

impl State {
    pub fn edit_node(&mut self, node: Option<&Connection>, tx: &mut Tx) {
        if self.node_editor.is_some() {
            return;
        }
        self.notice.clear();
        self.field_error = None;
        self.node_editor = Some(Editor::new(node));
        tx.focus_in_and_reveal("node-name", "input", false);
    }

    pub fn cancel_node(&mut self) {
        if let Some(editor) = &mut self.node_editor {
            if editor.busy {
                return;
            }
            if editor.confirming {
                editor.confirming = false;
                editor.result = None;
            } else {
                self.node_editor = None;
            }
            self.notice.clear();
            self.field_error = None;
        }
    }

    pub fn apply_node(&mut self, test_only: bool) {
        let Some(editor) = self
            .node_editor
            .as_mut()
            .filter(|e| !e.busy && !e.confirming)
        else {
            return;
        };
        editor.testing = test_only;
        editor.result = None;
        let config = editor.config();
        let secret = editor.secret.text.clone();
        self.submit_node(config, secret, test_only);
    }

    pub fn sample_nodes(&mut self, edit: bool) {
        use super::Panel;
        use crate::kubo::Node;

        let remote = Connection {
            id: "studio".into(),
            name: "Studio archive".into(),
            url: "https://ipfs.example.org".into(),
            auth: Auth::Bearer,
            credential: Some("example".into()),
            ..Default::default()
        };
        self.panel = Panel::Settings;
        self.node = Some(Node::local("http://127.0.0.1:5002".into()));
        self.snap.bytes = 8_350_000_000;
        self.snap.peers = 18;
        self.snap.node_ids = vec![String::new(), remote.id.clone()];
        self.snap.nodes = vec!["123 pins".into(), "123 pins".into()];
        self.lib.settings.nodes = vec![
            remote.clone(),
            Connection {
                id: "local".into(),
                name: "IPFS Desktop".into(),
                url: "http://127.0.0.1:5001".into(),
                enabled: false,
                ..Default::default()
            },
        ];
        if edit {
            let mut editor = Editor::new(Some(&remote));
            editor.finish_test(Ok("Connected · 123 pins".into()));
            self.node_editor = Some(editor);
        }
    }
}
