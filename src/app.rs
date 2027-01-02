mod collections;
mod connection_changes;
pub mod files;
pub mod nodes;
mod pins;
mod refresh;
mod retries;
use crate::{
    chain::{self, Chain, TokenId, Work},
    kubo::{self, Daemon, File, Node},
    library::*,
    preview::{Playback, TextPreview},
    viewer::Viewer,
};
use anyhow::{Result, ensure};
pub use collections::Stat;
pub use refresh::{InitialSync, SyncStage};
pub use retries::RetryScope;
use rune::{AppHandle, Image, ImageCache, SharedWindowSpec, TextEdit, Tx, Waker, WindowHandle};
use std::{
    collections::{BTreeSet, HashMap, HashSet},
    path::PathBuf,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc::{self, Sender},
    },
    thread,
    time::Duration,
};

#[derive(PartialEq, Eq, Clone, Copy)]
pub enum Tab {
    Collections,
    Files,
    Gallery,
    Activity,
    Stats,
}
#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum Panel {
    Add,
    Contract,
    ConfirmSync,
    ManagePins,
    Unpin,
    None,
    Search,
    Pin,
    Settings,
    UpdateConsent,
    Scope,
    Review,
    Sources,
    Refresh,
    Remove,
    Detail,
    Html,
    ExpandedHtml,
    ExpandedArtwork,
    HtmlNetwork,
    Network,
    Filter,
    Account,
    Collection,
    DropCollection,
    Artwork,
}

fn rpc_override(input: &str) -> Option<String> {
    let input = input.trim();
    if input.is_empty() {
        return Some(String::new());
    }
    if let Some(key) = input.strip_prefix("evmnow_") {
        return (key.len() == 32
            && key
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'-')))
        .then(|| format!("https://rpc.evm.now/k/{input}"));
    }
    let url = url::Url::parse(input).ok()?;
    (url.scheme() == "https"
        || url.scheme() == "http"
            && matches!(url.host_str(), Some("localhost" | "127.0.0.1" | "[::1]")))
    .then(|| input.to_owned())
}

enum ReviewRequest {
    Wallet,
    Tokens {
        ids: Vec<String>,
        input: Option<String>,
    },
    Retry,
}

#[derive(Clone, Default)]
pub struct Review {
    pub token_input: Option<String>,
    pub page: usize,
    pub source: Option<Source>,
    pub rows: Vec<Work>,
    pub selected: BTreeSet<usize>,
    pub hidden: bool,
    pub owned: BTreeSet<String>,
    pub notes: String,
    pub failed: Vec<(TokenId, String)>,
    pub old: usize,
    pub removed: usize,
}
impl Review {
    pub fn groups(&self) -> std::collections::BTreeMap<(&str, &str), Vec<usize>> {
        let mut groups = std::collections::BTreeMap::new();
        for (i, w) in self.rows.iter().enumerate() {
            if !self.hidden && !w.spam.is_empty() {
                continue;
            }
            let Some(t) = &w.token else { continue };
            groups
                .entry((w.collection.as_str(), t.contract.as_str()))
                .or_insert_with(Vec::new)
                .push(i);
        }
        groups
    }
}
pub struct State {
    pub pins: pins::PinState,
    pub updates: crate::updates::Updates,
    pub exports: usize,
    pub still: bool,
    // Keep the animation and its poster's permissions separate while switching media.
    other_media_network: bool,
    pub importing: bool,
    pub initial_sync: Option<InitialSync>,
    pub sync_previews: Vec<String>,
    initial_sync_id: u64,
    recovered: HashSet<String>,
    pub recovering: bool,
    pub collection_page: usize,
    pub stats_page: usize,
    pub action_contract: String,
    thumbnails: Option<Sender<crate::thumbnail::Request>>,
    pub jobs_page: usize,
    pub remove_idx: Option<usize>,
    pub unsupported: HashSet<String>,
    pub lib: Library,
    pub db: Store,
    pub snap: Snapshot,
    pub node: Option<Node>,
    pub h: AppHandle<State>,
    pub tab: Tab,
    pub panel: Panel,
    pub input: TextEdit,
    pub ids: TextEdit,
    pub query: TextEdit,
    pub search_draft: TextEdit,
    pub rpc: TextEdit,
    pub focus_rpc: bool,
    // Keep an account lookup result separate from Settings validation errors.
    sync_notice: String,
    pub node_editor: Option<nodes::Editor>,
    pub api: TextEdit,
    pub notice: String,
    pub field_error: Option<(&'static str, String)>,
    pub sort_menu: rune_kit_core::headless::SelectState,
    pub progress: String,
    pub scan: Option<Arc<AtomicBool>>,
    pub review: Review,
    pub scope: Option<Source>,
    pub filter: String,
    pub stat: Option<Stat>,
    pub broken_reason: Option<String>,
    pub page: usize,
    pub reverse: bool,
    pub copied: Option<std::time::Instant>,
    pub theme: rune_kit_core::KitTheme,
    pub view_idx: Option<usize>,
    pub file: Option<File>,
    pub local_pin: Option<files::LocalPin>,
    pub drop_hover: bool,
    pub pin_request: u64,
    #[cfg(target_os = "linux")]
    pub picker: Option<std::process::ChildStdin>,
    pub opening_folder: Option<String>,
    folders: Vec<(File, Vec<File>)>,
    pub icons: HashMap<&'static str, Image>,
    pub images: HashMap<String, crate::thumbnail::Thumbnail>,
    pub cache: Option<ImageCache>,
    pub player: Playback,
    pub file_player: Option<Playback>,
    pub file_path: String,
    pub file_text: Option<TextPreview>,
    pub file_message: String,
    pub detached: Option<WindowHandle>,
    pub pop_idx: Option<usize>,
    pub waiting: HashSet<String>,
    pub data: HashMap<String, crate::thumbnail::Preview>,
    pub root: PathBuf,
    pub headless: bool,
    revision: Arc<AtomicU64>,
    sync: Option<Sender<u64>>,
    worker: Option<thread::JoinHandle<()>>,
    daemon: Arc<Mutex<Option<Daemon>>>,
    pub key_value: String,
    pub previewing: bool,
    pub file_page: usize,
    file_rows: std::cell::OnceCell<Vec<files::FileRow>>,
    pub file_table: rune_kit_core::TableState,
}
impl State {
    pub fn new(
        db: Store,
        lib: Library,
        root: PathBuf,
        h: AppHandle<State>,
        headless: bool,
    ) -> Self {
        let snap = Snapshot {
            files: db.files().unwrap_or_default(),
            ..Default::default()
        };
        let key_value = std::env::var("EVMNOW_API_KEY").unwrap_or_default();
        Self {
            updates: Default::default(),
            pins: Default::default(),
            exports: 0,
            field_error: None,
            sort_menu: Default::default(),
            still: false,
            other_media_network: false,
            importing: false,
            initial_sync: None,
            sync_previews: vec![],
            initial_sync_id: 0,
            recovered: HashSet::new(),
            recovering: false,
            thumbnails: None,
            collection_page: 0,
            stats_page: 0,
            action_contract: String::new(),
            jobs_page: 0,
            remove_idx: None,
            unsupported: HashSet::new(),
            input: TextEdit::new(""),
            ids: TextEdit::new(""),
            query: TextEdit::new(""),
            search_draft: TextEdit::new(""),
            rpc: TextEdit::new(&lib.settings.rpc).secure(),
            focus_rpc: false,
            sync_notice: String::new(),
            node_editor: None,
            api: TextEdit::new(&key_value).secure(),
            lib,
            db,
            root,
            h,
            headless,
            snap,
            node: None,
            tab: Tab::Collections,
            panel: Panel::None,
            notice: String::new(),
            progress: String::new(),
            scan: None,
            review: Review::default(),
            scope: None,
            filter: String::new(),
            stat: None,
            broken_reason: None,
            page: 0,
            reverse: false,
            copied: None,
            theme: crate::ui::theme(),
            view_idx: None,
            file: None,
            local_pin: None,
            drop_hover: false,
            pin_request: 0,
            #[cfg(target_os = "linux")]
            picker: None,
            opening_folder: None,
            folders: vec![],
            icons: HashMap::new(),
            images: HashMap::new(),
            cache: None,
            player: Playback::default(),
            file_player: None,
            file_path: String::new(),
            file_text: None,
            file_message: String::new(),
            detached: None,
            pop_idx: None,
            waiting: HashSet::new(),
            data: HashMap::new(),
            revision: Arc::default(),
            sync: None,
            worker: None,
            daemon: Arc::default(),
            key_value,
            previewing: false,
            file_page: 0,
            file_rows: Default::default(),
            file_table: {
                let mut table = rune_kit_core::TableState::new();
                table.set_sort("name", rune_kit_core::SortDir::Ascending);
                table
            },
        }
    }
    pub fn start(&mut self, initial: Option<Daemon>) {
        if let Some(daemon) = initial {
            self.node = Some(daemon.node.clone());
            *self.daemon.lock().unwrap() = Some(daemon);
        }
        let keeper = self.daemon.clone();
        let dir = self.root.clone();
        let h = self.h.clone();
        let rev = self.revision.clone();
        let sessions = self.snap.sessions.clone();
        let (send, recv) = mpsc::channel::<u64>();
        self.sync = Some(send);
        let offline = std::env::var_os("ARCHIVIST_OFFLINE").is_some();
        self.pins.offline = offline;
        self.worker = Some(thread::spawn(move || {
            let result = (|| -> Result<()> {
                let db = Store::open(&dir.join("library.sqlite"))?;
                let snap = Snapshot {
                    files: db.files()?,
                    sessions,
                    ..Default::default()
                };
                let mut engine = Engine {
                    db,
                    local: Node::local(String::new()),
                    snap,
                    revision: rev.clone(),
                };
                loop {
                    let generation = rev.load(Ordering::Acquire);
                    if generation == u64::MAX {
                        break;
                    }
                    {
                        let mut process = keeper.lock().unwrap();
                        if rev.load(Ordering::Acquire) == u64::MAX {
                            break;
                        }
                        if !process.as_mut().is_some_and(Daemon::running) {
                            let daemon = Daemon::start(&dir.join("kubo"), offline)?;
                            let n = daemon.node.clone();
                            *process = Some(daemon);
                            h.update(move |s, _| s.node = Some(n));
                        }
                        engine.local = process.as_ref().unwrap().node.clone();
                    }
                    h.update_if(|s, _| {
                        if s.pins.running.is_some() {
                            return false;
                        }
                        s.check_collections();
                        s.pins.running.is_some()
                    });
                    let library = engine.db.load()?;
                    if let Err(e) = engine.reconcile(&library, generation, |snap| {
                        let snap = snap.clone();
                        h.update(move |s, _| {
                            if s.revision.load(Ordering::Acquire) == generation {
                                s.snap = snap;
                                // Only the issue changed. Restarting sync here would
                                // repeatedly interrupt attempts on later paths.
                                if s.snap.mark_failed_metadata(&mut s.lib) && s.persist(false) {
                                    s.refresh_pending_player();
                                }
                                s.recover_pinned();
                                s.load_thumbs()
                            }
                        });
                    }) {
                        h.update(move |s, _| s.notice = e.to_string())
                    }
                    match recv.recv_timeout(Duration::from_secs(30)) {
                        Err(mpsc::RecvTimeoutError::Disconnected) => break,
                        _ => while recv.try_recv().is_ok() {},
                    }
                }
                Ok(())
            })();
            if let Err(e) = result {
                h.update(move |s, _| {
                    s.node = None;
                    s.notice = format!("{e:#}")
                })
            }
        }))
    }
    pub fn stop(&mut self) {
        self.pins.cancel();
        self.cancel_scan();
        self.revision.store(u64::MAX, Ordering::Release);
        self.snap.sessions.clear();
        self.sync = None;
        self.file_player = None;
        self.player = Playback::default();
        // A remote copy may still be blocked on IO. Shut down only our own process.
        drop(self.daemon.lock().unwrap().take());
        if let Some(worker) = self.worker.take()
            && worker.is_finished()
        {
            let _ = worker.join();
        }
    }
    pub fn retry(&mut self) {
        if self.worker.as_ref().is_some_and(|x| x.is_finished()) {
            self.notice.clear();
            self.revision.store(0, Ordering::Release);
            self.start(None);
            return;
        }
        let generation = self.revision.fetch_add(1, Ordering::AcqRel) + 1;
        if let Some(ch) = &self.sync {
            let _ = ch.send(generation);
        }
    }
    pub fn save(&mut self) {
        self.file_rows.take();
        self.persist(true);
    }
    fn persist(&mut self, reconcile: bool) -> bool {
        if self.headless {
            return true;
        }
        if let Err(e) = self.db.save(&self.lib) {
            self.notice = e.to_string();
            if let Ok(saved) = self.db.load_existing() {
                self.lib = saved
            }
            if self.initial_sync.is_some() {
                if self.panel == Panel::Settings {
                    self.sync_notice = std::mem::take(&mut self.notice);
                }
                self.cancel_scan();
            }
            return false;
        }
        if reconcile {
            self.retry();
        }
        true
    }
    pub fn setup(&mut self, w: Waker) {
        let cache = ImageCache::new(w);
        macro_rules! icons{($($id:literal),*)=>{$(self.icons.insert($id,cache.svg(&include_bytes!(concat!("../assets/icons/",$id,".svg"))[..],18.,2.));)*}}
        icons!(
            "folder",
            "file",
            "search",
            "plus",
            "ellipsis",
            "refresh-cw",
            "arrow-up-right",
            "maximize-2",
            "minimize-2",
            "chevron-left",
            "chevron-right",
            "chevron-down",
            "play",
            "pause",
            "pin-off",
            "trash",
            "eye-off",
            "check",
            "circle-check",
            "x",
            "copy",
            "settings",
            "images",
            "layout-grid",
            "sliders-horizontal",
            "activity",
            "box",
            "picture-in-picture-2",
            "file-text",
            "download",
            "network",
            "clock",
            "hard-drive"
        );
        // The SVG's inset shadows require filters outside Rune's SVG subset.
        self.icons.insert(
            "mark",
            cache.load(&include_bytes!("../assets/mark.png")[..]),
        );
        self.icons.insert(
            "wordmark",
            cache.svg(&include_bytes!("../assets/wordmark.svg")[..], 243., 2.),
        );
        self.cache = Some(cache);
        self.decode();
    }
    pub fn sample(&mut self) {
        if !self.headless {
            return;
        }
        self.tab = Tab::Gallery;
        self.snap.pins.push(Default::default());
        for (i, color) in ["b64c23", "24394d", "ec9375", "82955b", "3045aa", "71555a"]
            .iter()
            .enumerate()
        {
            let name = ["Orbit", "Field", "Drift", "Atlas", "Forma", "Signal"][i];
            let work = Work {
                title: format!("{name} #{}", 42 + i),
                image: name.into(),
                collection: name.into(),
                paths: vec![name.into()],
                fingerprint: name.into(),
                token: Some(TokenId {
                    contract: format!("0x{:040x}", i + 1),
                    id: (42 + i).to_string(),
                    multi: false,
                }),
                ..Default::default()
            };
            use sha3::Digest;
            let digest = sha3::Sha3_256::digest(name.as_bytes());
            let cid = cid::Cid::new_v1(
                0x55,
                cid::multihash::Multihash::wrap(0x16, &digest).unwrap(),
            )
            .to_string();
            let size = 20244 + (i as u64) * 890;
            self.snap.files.insert(
                name.into(),
                File {
                    cid: cid.clone(),
                    name: format!("{name}.svg"),
                    size,
                    dir: false,
                    mime: Some("image/svg+xml".into()),
                },
            );
            self.snap.pins[0].insert(cid, self.lib.tag.clone());
            self.snap.bytes += size;
            self.lib.add(vec![work], None, Default::default());
            let mut svg = format!(
                "<svg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 400 400'><rect width='400' height='400' fill='#{color}'/>"
            );
            for k in 0..52 {
                svg += &format!(
                    "<ellipse cx='200' cy='200' rx='175' ry='{}' transform='rotate({} 200 200)' fill='none' stroke='#fffad9' stroke-width='1.3'/>",
                    30 + k * 2,
                    k * (i + 3)
                )
            }
            self.data.insert(
                name.into(),
                crate::thumbnail::Preview::Encoded((svg + "</svg>").into_bytes()),
            );
            self.decode();
        }
    }
    pub fn show_rpc_settings(&mut self, tx: &mut Tx) {
        if self.panel != Panel::None {
            return;
        }
        let notice = std::mem::take(&mut self.notice);
        self.show(Panel::Settings, tx);
        if self.panel == Panel::Settings {
            self.focus_rpc = true;
            self.sync_notice = notice;
            tx.scroll_key_to("ethereum-connections", 3.);
            tx.focus_in_and_reveal("rpc", "input", false);
        } else {
            self.notice = notice;
        }
    }

    pub fn show(&mut self, p: Panel, tx: &mut Tx) {
        if self.node_editor.is_some() || p == Panel::Settings && self.panel == p {
            return;
        }
        if self.local_pin.is_some() && self.scan.is_some() {
            return;
        }
        self.field_error = None;
        self.sort_menu.close();
        if p == Panel::Contract && self.scan.is_some()
            || p == Panel::Pin && self.importing
            || p == Panel::Account && self.scan.is_some()
        {
            self.notice = "Finish or stop the current scan first.".into();
            return;
        }
        if p == Panel::Pin && self.scan.is_some() && self.panel != Panel::Pin {
            self.panel = Panel::Review;
            return;
        }
        if p != Panel::HtmlNetwork {
            self.file_player = None;
        }
        if matches!(self.panel, Panel::Contract | Panel::Pin) && self.scan.is_some() {
            self.cancel_scan();
        }
        self.drop_hover = false;
        self.new_pin_request();
        self.local_pin = None;
        self.focus_rpc = false;
        self.sync_notice.clear();
        self.panel = p;
        self.notice.clear();
        match p {
            Panel::Contract | Panel::Pin | Panel::Account => {
                if p == Panel::Pin {
                    self.opening_folder = None;
                }
                self.scope = None;
                self.input.clear();
                self.ids.clear();
                tx.focus_in("address", "input", false)
            }
            Panel::Settings => {
                self.api = TextEdit::new(&self.key_value).secure();
                self.rpc = TextEdit::new(&self.lib.settings.rpc).secure();
            }
            Panel::Search => {
                self.search_draft = TextEdit::new(&self.query.text);
                tx.focus_in("search-input", "input", false)
            }
            _ => {}
        }
    }
    pub fn reset_results(&mut self) {
        self.page = 0;
        self.collection_page = 0;
        self.stats_page = 0;
        self.file_page = 0;
        self.jobs_page = 0;
        self.file_table.reset_selection();
        self.load_thumbs();
    }
    pub fn clear_stat(&mut self) {
        self.stat = None;
        self.broken_reason = None;
    }
    pub fn goto(&mut self, t: Tab) {
        if self.node_editor.is_some() {
            return;
        }
        self.drop_hover = false;
        self.new_pin_request();
        self.field_error = None;
        self.sort_menu.close();
        if matches!(self.panel, Panel::Pin | Panel::Contract) {
            self.local_pin = None;
            self.cancel_scan()
        }
        if t != Tab::Gallery {
            self.clear_stat();
        }
        if matches!(t, Tab::Collections | Tab::Stats) {
            self.filter.clear();
        }
        self.tab = t;
        self.focus_rpc = false;
        self.panel = Panel::None;
        self.view_idx = None;
        self.file = None;
        self.file_player = None;
        self.file_text = None;
        self.opening_folder = None;
        self.folders.clear();
        self.notice.clear();
        if self.pop_idx.is_none() {
            self.player = Playback::default();
        }
        self.load_thumbs()
    }
    pub fn back(&mut self) {
        if self.node_editor.is_some() {
            self.cancel_node();
            return;
        }
        self.field_error = None;
        self.sort_menu.close();
        if self.panel == Panel::Settings {
            return self.close_settings();
        }
        if self.panel != Panel::None {
            if self.panel == Panel::UpdateConsent {
                self.set_auto_updates(false);
            }
            if matches!(self.panel, Panel::Pin | Panel::Contract) {
                self.new_pin_request();
                self.local_pin = None;
                self.cancel_scan()
            }
            self.panel = match self.panel {
                Panel::HtmlNetwork | Panel::ExpandedHtml => Panel::Html,
                Panel::Html => {
                    self.file_player = None;
                    Panel::Detail
                }
                Panel::Detail => {
                    self.file_text = None;
                    Panel::None
                }
                _ => Panel::None,
            }
        } else if self.view_idx.is_some() {
            self.goto(Tab::Gallery)
        } else if self.tab == Tab::Gallery && self.stat.is_some() {
            self.goto(Tab::Stats)
        } else if self.tab == Tab::Gallery && !self.filter.is_empty() {
            self.goto(Tab::Collections)
        } else {
            self.parent_folder();
        }
        self.notice.clear()
    }

    fn close_settings(&mut self) {
        self.panel = Panel::None;
        self.focus_rpc = false;
        self.notice = std::mem::take(&mut self.sync_notice);
    }

    pub fn settings(&mut self) {
        self.notice.clear();
        self.field_error = None;
        if self.node_editor.is_some() {
            return;
        }
        let Some(rpc) = rpc_override(&self.rpc.text) else {
            self.field_error = Some((
                "rpc",
                "Use an HTTPS or local RPC URL, an EVM.NOW RPC key, or leave this blank.".into(),
            ));
            return;
        };
        // A failed preference change must not roll back or cancel a running import.
        let previous = std::mem::replace(&mut self.lib.settings.rpc, rpc);
        if !self.headless
            && let Err(error) = self.db.save(&self.lib)
        {
            self.lib.settings.rpc = previous;
            self.notice = error.to_string();
            return;
        }
        self.key_value = self.api.text.trim().to_owned();
        self.file_rows.take();
        if !self.headless {
            self.retry();
        }
        self.close_settings();
    }
    pub fn cancel_scan(&mut self) {
        self.clear_initial_sync();
        self.importing = false;
        if let Some(token) = self.scan.take() {
            token.store(true, Ordering::Release)
        }
        self.progress.clear();
        self.refresh_pending_player();
    }
    fn chain(&self) -> Chain {
        let mut chain = Chain::new(self.lib.settings.rpc.clone(), self.key_value.clone());
        chain.archive = Some(self.root.clone());
        if let Some(stop) = &self.scan {
            chain.stop = stop.clone();
        }
        chain
    }
    pub fn lookup(&mut self) {
        if self.scan.is_some() {
            return;
        }
        self.new_pin_request();
        self.field_error = None;
        let s = self.input.text.trim().to_owned();
        let artwork = self.panel == Panel::Contract;
        let mut selection = None;
        if artwork {
            if !chain::address(&s) {
                self.field_error = Some((
                    "address",
                    "Enter a 42-character Ethereum contract address.".into(),
                ));
                return;
            }
            if self.lib.removed.contains_key(&s.to_ascii_lowercase()) {
                self.field_error = Some((
                    "address",
                    "Allow this collection under Manage before adding it.".into(),
                ));
                return;
            }
            if !self.ids.text.trim().is_empty() {
                let Some(request) = self.token_request() else {
                    return;
                };
                selection = Some(request);
            }
        }
        if s.is_empty() {
            self.field_error = Some((
                "address",
                "Enter a CID, IPFS URL, address or ENS name.".into(),
            ));
            return;
        }
        let Some(node) = self.node.clone() else {
            self.notice = "Wait for the local node to start.".into();
            return;
        };
        self.cancel_scan();
        self.notice.clear();
        self.review = Review::default();
        let token = Arc::new(AtomicBool::new(false));
        self.scan = Some(token.clone());
        self.progress = "Looking up address…".into();
        let h = self.h.clone();
        let c = self.chain();
        thread::spawn(move || {
            let mut supply = None;
            let res = (|| -> Result<(Option<File>, Option<Source>)> {
                if let Some(path) = kubo::path(&s) {
                    return Ok((Some(node.stat(&path)?), None));
                }
                ensure!(
                    chain::address(&s) || s.to_lowercase().ends_with(".eth"),
                    "Check your CID, IPFS URL or Ethereum address"
                );
                c.mainnet()?;
                let addr = c.resolve(&s)?;
                let source = match c.detect(&addr)? {
                    Some((title, multi)) => Source {
                        address: addr,
                        title,
                        account: false,
                        multi,
                    },
                    None => Source {
                        address: addr,
                        title: s,
                        account: true,
                        multi: false,
                    },
                };
                if artwork {
                    ensure!(
                        !source.account,
                        "This address does not identify an ERC-721 or ERC-1155 collection."
                    );
                    if selection.is_none() {
                        supply = c.supply(&source.address)
                    }
                }
                Ok((None, Some(source)))
            })();
            h.update(move |s, _| {
                if token.load(Ordering::Acquire) {
                    return;
                }
                s.scan = None;
                s.progress.clear();
                match res {
                    Ok((f, src)) => {
                        s.pins.supply = supply;
                        s.scope = src;
                        if artwork && let Some(src) = s.scope.clone() {
                            if let Some(request) = selection {
                                s.scan_inner(src, request)
                            } else {
                                s.panel = Panel::ConfirmSync
                            }
                            return;
                        }
                        s.file_text = None;
                        s.file_message.clear();
                        s.file = f;
                        s.panel = if s.file.is_some() {
                            Panel::Detail
                        } else {
                            Panel::Scope
                        };
                        s.previewing = true;
                        s.load_thumbs();
                    }
                    Err(e) => s.notice = format!("{e:#}"),
                }
            })
        });
    }
    pub fn queue_file(&mut self) {
        if let Some(path) = kubo::path(&self.input.text) {
            let name = path.rsplit('/').next().unwrap().to_owned();
            let w = Work {
                title: name,
                paths: vec![path.clone()],
                image: path.clone(),
                fingerprint: path,
                ..Default::default()
            };
            self.jobs_page = 0;
            self.lib.add(vec![w], None, Default::default());
            self.save();
            self.goto(Tab::Activity)
        }
    }
    pub fn pin_file(&mut self) {
        if let Some(file) = self.file.clone() {
            match self.manage_file(file) {
                Ok(()) => self.goto(Tab::Activity),
                Err(e) => self.notice = format!("Could not save this pin. {e}"),
            }
        }
    }
    pub fn retry_metadata(&mut self) {
        if let Some(src) = self.review.source.clone() {
            self.scan_inner(src, ReviewRequest::Retry)
        }
    }

    fn token_request(&mut self) -> Option<ReviewRequest> {
        match chain::ids(&self.ids.text) {
            Ok(ids) => Some(ReviewRequest::Tokens {
                ids,
                input: Some(self.ids.text.clone()),
            }),
            Err(e) => {
                self.field_error = Some(("token-ids", e.to_string()));
                None
            }
        }
    }

    pub fn scan(&mut self, src: Source) {
        if src.account {
            self.scan_inner(src, ReviewRequest::Wallet)
        } else if let Some(request) = self.token_request() {
            self.scan_inner(src, request)
        }
    }

    fn scan_inner(&mut self, src: Source, request: ReviewRequest) {
        let Some(node) = self.node.clone() else {
            self.notice = "The node is starting.".into();
            return;
        };
        let retry = matches!(request, ReviewRequest::Retry);
        let previous = retry.then(|| self.review.clone());
        let return_panel = self.panel;
        self.cancel_scan();
        self.progress = "Finding tokens…".into();
        self.notice.clear();
        self.panel = Panel::Review;
        if !retry {
            self.review = Review::default();
        }
        let stop = Arc::new(AtomicBool::new(false));
        self.scan = Some(stop.clone());
        let h = self.h.clone();
        let c = self.chain();
        // Reviewing a few tokens should not copy the whole archive into the worker.
        let previous_owned = src
            .account
            .then(|| self.lib.accounts.get(&src.address).cloned())
            .flatten();
        let known = src.account.then(|| {
            self.lib
                .items
                .iter()
                .map(|e| (e.work.key(), e.work.fingerprint.clone()))
                .collect::<HashSet<_>>()
        });
        thread::spawn(move || {
            let report = |msg: String| {
                let cancel = stop.clone();
                h.update(move |s, _| {
                    if !cancel.load(Ordering::Acquire) {
                        s.progress = msg
                    }
                })
            };
            let result = (|| -> Result<Review> {
                c.mainnet()?;
                let mut r = previous.unwrap_or_else(|| Review {
                    source: Some(src.clone()),
                    ..Default::default()
                });
                let (tokens, notes) = match request {
                    ReviewRequest::Retry => (
                        std::mem::take(&mut r.failed)
                            .into_iter()
                            .map(|(t, _)| t)
                            .collect(),
                        r.notes.clone(),
                    ),
                    ReviewRequest::Tokens { ids, input } => {
                        r.token_input = input;
                        (
                            ids.into_iter()
                                .map(|id| TokenId {
                                    contract: src.address.clone(),
                                    id,
                                    multi: src.multi,
                                })
                                .collect(),
                            "Selected IDs".into(),
                        )
                    }
                    ReviewRequest::Wallet => c.discover(&src.address, true, src.multi, report)?,
                };
                r.notes = notes;
                report(format!(
                    "Found {} tokens · Reading collections…",
                    tokens.len()
                ));
                let groups = if src.account {
                    c.collection_names(&tokens)?
                } else {
                    HashMap::from([(src.address.clone(), src.title.clone())])
                };
                let batch_size = if retry { 1 } else { 12 };
                for (i, chunk) in tokens.chunks(batch_size).enumerate() {
                    chain::check(&stop)?;
                    report(format!(
                        "Reading artwork {} of {} · {} new works",
                        i * batch_size + 1,
                        tokens.len(),
                        r.rows.len()
                    ));
                    let works = c.artworks(&node, chunk, &groups, retry || tokens.len() == 1)?;
                    for (t, result) in chunk.iter().zip(works) {
                        if src.account {
                            r.owned.insert(format!("{}:{}", t.contract, t.id));
                        }
                        let name = groups.get(&t.contract).unwrap_or(&t.contract);
                        match result {
                            Ok(w) => {
                                if known.as_ref().is_some_and(|keys| {
                                    keys.contains(&(w.key(), w.fingerprint.clone()))
                                }) {
                                    r.old += 1;
                                    continue;
                                }
                                if w.spam.is_empty() || !src.account {
                                    r.selected.insert(r.rows.len());
                                }
                                r.rows.push(w)
                            }
                            Err(e) => r
                                .failed
                                .push((t.clone(), format!("{} #{} · {e}", name, t.id))),
                        }
                    }
                }
                if let Some(prev) = previous_owned {
                    r.removed = prev.difference(&r.owned).count()
                }
                Ok(r)
            })();
            h.update(move |s, _| {
                if stop.load(Ordering::Acquire) {
                    return;
                }
                s.scan = None;
                s.progress.clear();
                match result {
                    Ok(r) => {
                        s.review = r;
                        s.load_thumbs();
                        if s.panel != Panel::Review {
                            s.notice = "Scan finished. Review it in Activity.".into()
                        }
                    }
                    Err(e) => {
                        if !retry
                            && s.panel == Panel::Review
                            && matches!(
                                return_panel,
                                Panel::Contract | Panel::ManagePins | Panel::Scope
                            )
                        {
                            s.panel = return_panel;
                        }
                        s.notice = format!("{e:#}")
                    }
                }
            })
        });
    }
    pub fn accept(&mut self) {
        let r = std::mem::take(&mut self.review);
        let works: Vec<Work> = r
            .selected
            .iter()
            .filter_map(|i| r.rows.get(*i).cloned())
            .collect();
        self.jobs_page = 0;
        if let Some(src) = r.source.as_ref().filter(|src| !src.account) {
            if self.lib.removed.contains_key(&src.address) || works.is_empty() {
                self.review = r;
                self.notice =
                    "Allow this collection under Manage and select at least one work.".into();
                return;
            }
            let pins = self.lib.manual_for(&src.address);
            pins.ids.extend(
                works
                    .iter()
                    .filter_map(|w| w.token.as_ref().map(|t| t.id.clone())),
            );
        }
        self.lib.add(works, r.source.clone(), r.owned.clone());
        self.lib.active_account.clear();
        if self.persist(true) {
            self.show_selected_source();
        } else {
            self.review = r;
        }
    }
    pub fn open_file(&mut self, f: File) {
        let path = if let Some((folder, _)) = self.folders.last() {
            format!("{}/{}", folder.cid, f.name)
        } else {
            // The Files list can replace a filename with its artwork title.
            self.lib
                .items
                .iter()
                .rev()
                .flat_map(|e| &e.work.paths)
                .find(|p| {
                    self.snap
                        .files
                        .get(*p)
                        .is_some_and(|item| item.cid == f.cid)
                })
                .cloned()
                .unwrap_or_else(|| f.cid.clone())
        };
        self.open_asset(f, path)
    }
    pub fn open_asset(&mut self, f: File, path: String) {
        self.notice.clear();
        self.previewing = false;
        if !f.dir {
            self.panel = Panel::Detail;
            self.file_path = self.snap.playback_path(&path);
            self.file_text = None;
            self.file_message.clear();
            self.file = Some(f.clone());
            self.load_thumbs();
            if self.headless || f.image_type().is_some() {
                return;
            }
            let Some(node) = self.file_node(&f.cid) else {
                self.file_message = "Wait for the local node to start.".into();
                return;
            };
            let h = self.h.clone();
            let mut file = f;
            self.file_message = "Reading file…".into();
            thread::spawn(move || {
                let result = crate::preview::inspect(&node, &mut file);
                h.update(move |s, _| {
                    if !matches!(
                        s.panel,
                        Panel::Detail | Panel::Html | Panel::ExpandedHtml | Panel::HtmlNetwork
                    ) || s.previewing
                        || !s
                            .file
                            .as_ref()
                            .is_some_and(|current| current.cid == file.cid)
                    {
                        return;
                    }
                    s.file_message.clear();
                    match result {
                        Ok(Some(text)) => s.file_text = Some(text),
                        Ok(None) if file.json() || file.html() => {
                            s.file_message =
                                "Source exceeds 8 MiB. Save a copy to read it in full.".into()
                        }
                        Ok(None) => {}
                        Err(e) => s.file_message = format!("Could not preview file. {e}"),
                    }
                    s.file = Some(file);
                });
            });
            return;
        }
        let Some(n) = self.file_node(&f.cid) else {
            self.notice = "The local node is unavailable. Check the node in Settings.".into();
            return;
        };
        if self.opening_folder.is_some() {
            return;
        }
        self.opening_folder = Some(f.cid.clone());
        let h = self.h.clone();
        self.notice = "Opening directory…".into();
        thread::spawn(move || {
            let res = n.list(&f.cid);
            h.update(move |s, tx| {
                if s.opening_folder.as_ref() != Some(&f.cid) {
                    return;
                }
                s.opening_folder = None;
                match res {
                    Ok(files) => s.enter_folder(f, files, tx),
                    Err(e) => s.notice = e.to_string(),
                }
            })
        });
    }
    pub fn file_node(&self, cid: &str) -> Option<Node> {
        let root = self.folders.first().map_or(cid, |(f, _)| &f.cid);
        // A disabled or edited endpoint must never receive reads via an old snapshot.
        if !self.snap.pins.first().is_some_and(|p| p.contains_key(root)) {
            for (i, pins) in self.snap.pins.iter().enumerate().skip(1) {
                if pins.contains_key(root)
                    && let Some(Some(target)) = self.snap.targets.get(i)
                {
                    return Some(target.clone());
                }
            }
        }
        self.node.clone()
    }
    pub fn copy(&mut self, tx: &mut Tx, value: &str) {
        tx.copy(value.to_owned());
        let at = std::time::Instant::now();
        self.copied = Some(at);
        let handle = self.h.clone();
        thread::spawn(move || {
            thread::sleep(std::time::Duration::from_secs(2));
            handle.update(move |s, _| {
                if s.copied == Some(at) {
                    s.copied = None;
                }
            });
        });
    }
    pub fn managed_pin(&self, i: usize) -> bool {
        let Some(token) = self
            .lib
            .items
            .get(i)
            .and_then(|entry| entry.work.token.as_ref())
        else {
            return false;
        };
        self.lib
            .manual
            .get(&token.contract)
            .is_some_and(|pins| pins.includes(&token.id))
            && !self.lib.items.iter().enumerate().any(|(j, e)| {
                j != i
                    && e.work.token.as_ref().is_some_and(|other| {
                        other.contract == token.contract && other.id == token.id
                    })
            })
    }
    pub fn confirm_remove(&mut self, i: usize) {
        if self.managed_pin(i) {
            let address = self.lib.items[i].work.contract().to_owned();
            self.manage_pins(&address);
            return;
        }
        self.remove_idx = Some(i);
        self.panel = Panel::Remove
    }
    pub fn remove(&mut self) {
        let Some(i) = self.remove_idx.take().filter(|&i| i < self.lib.items.len()) else {
            return;
        };
        self.lib.remove_version(i);
        self.save();
        self.panel = Panel::None;
        if self.view_idx == Some(i) || self.pop_idx == Some(i) {
            self.view_idx = None;
            self.player = Playback::default();
            self.pop_idx = None;
            if let Some(d) = self.detached.take() {
                d.close()
            }
        } else {
            for j in self.view_idx.iter_mut().chain(self.pop_idx.iter_mut()) {
                if *j > i {
                    *j -= 1
                }
            }
        }
    }
    pub fn open_art(&mut self, i: usize) {
        if self.view_idx == Some(i) {
            return;
        }
        if let Some(current) = self.pop_idx {
            if let Some(d) = &self.detached {
                d.open()
            }
            if current == i {
                return;
            }
            self.pop_idx = Some(i);
        } else {
            self.view_idx = Some(i);
        }
        self.start_artwork(i)
    }
    fn start_artwork(&mut self, i: usize) {
        self.still = false;
        self.other_media_network = false;
        self.player.network = !self.lib.items[i].work.animation.is_empty();
        self.play(i)
    }
    // Resizing the existing player keeps the live WebKit session and its permissions intact.
    pub fn toggle_expanded(&mut self, tx: &mut Tx) {
        let (panel, focus) = match self.panel {
            Panel::None if self.view_idx.is_some() => (Panel::ExpandedArtwork, "restore-viewer"),
            Panel::Html => (Panel::ExpandedHtml, "restore-viewer"),
            Panel::ExpandedArtwork => (Panel::None, "fullscreen"),
            Panel::ExpandedHtml => (Panel::Html, "fullscreen-html"),
            _ => return,
        };
        self.panel = panel;
        tx.focus(focus, false);
    }
    pub fn reattach(&mut self) {
        if let Some(i) = self.pop_idx.take() {
            self.view_idx = Some(i);
            self.tab = Tab::Gallery;
            self.panel = Panel::None;
            self.h.open();
            if let Some(d) = self.detached.take() {
                // Keep the old X11 parent alive until Rune can move the native child.
                thread::spawn(move || {
                    thread::sleep(Duration::from_millis(500));
                    d.close()
                });
            }
        }
    }
    pub fn detach(&mut self) {
        if let Some(i) = self.view_idx.take() {
            self.pop_idx = Some(i);
            let handle = self.h.open_shared_window(
                SharedWindowSpec::new("player", "Artwork", (820., 864.), crate::ui::detached)
                    .titlebar(rune::Titlebar::new(crate::ui::DETACHED_TITLEBAR_HEIGHT))
                    .on_key(|s, e, tx| match e.key {
                        rune::Key::Command('f') => {
                            tx.toggle_full_screen();
                            true
                        }
                        rune::Key::Escape | rune::Key::Command('w') => {
                            s.reattach();
                            true
                        }
                        _ => false,
                    })
                    .on_close_request(|s, _| {
                        if s.pop_idx.is_some() {
                            s.reattach();
                            rune::CloseResponse::Defer
                        } else {
                            rune::CloseResponse::Close
                        }
                    })
                    .on_open_failed(|s, why, _| {
                        s.view_idx = s.pop_idx.take();
                        s.detached = None;
                        s.notice = format!("Could not open artwork window: {why}")
                    })
                    .on_close(|s: &mut State, _| {
                        if let Some(i) = s.pop_idx.take() {
                            s.view_idx = Some(i);
                            s.tab = Tab::Gallery;
                            s.panel = Panel::None;
                        }
                        s.detached = None;
                    }),
            );
            self.detached = Some(handle);
        }
    }
    pub fn toggle_media(&mut self) {
        if let Some(i) = self.view_idx {
            self.still = !self.still;
            std::mem::swap(&mut self.player.network, &mut self.other_media_network);
            self.play(i)
        }
    }
    pub fn play(&mut self, i: usize) {
        let w = &self.lib.items[i].work;
        if w.media().is_empty() && !w.issue.is_empty() {
            self.player = Playback {
                error: w.issue.clone(),
                ..Default::default()
            };
            return;
        }
        let path = if self.still { &w.image } else { w.media() };
        let cid = self
            .snap
            .files
            .get(path)
            .map_or(path, |f| &f.cid)
            .to_owned();
        self.load_player(
            cid,
            self.snap.playback_path(path),
            false,
            self.player.network,
        )
    }
    pub fn playing_animation(&self) -> bool {
        !self.still
            && self
                .view_idx
                .or(self.pop_idx)
                .and_then(|i| self.lib.items.get(i))
                .is_some_and(|e| !e.work.animation.is_empty())
    }
    pub fn play_html(&mut self, online: bool) {
        let Some(file) = self.file.as_ref().filter(|f| f.html()) else {
            return;
        };
        self.notice.clear();
        let opening = self.panel == Panel::Detail;
        self.panel = Panel::Html;
        // Expanding the current work keeps the same JS session running.
        if let Some(i) = self.view_idx.filter(|&i| {
            let path = self.lib.items[i].work.media();
            !self.still
                && self.snap.files.get(path).is_some_and(|f| f.cid == file.cid)
                && self.snap.playback_path(path) == self.file_path
        }) {
            if !opening || self.player.viewer.is_none() {
                if !opening {
                    self.player.network = online;
                }
                self.play(i);
            }
            return;
        }
        self.load_player(file.cid.clone(), self.file_path.clone(), true, online);
    }
    fn load_player(&mut self, cid: String, path: String, file: bool, network: bool) {
        let observe_requests = network && !file && self.playing_animation();
        let node = self.file_node(&cid);
        let playback = Playback {
            network,
            ..Default::default()
        };
        let player = if file {
            self.file_player.insert(playback)
        } else {
            self.player = playback;
            &mut self.player
        };
        if path.is_empty() {
            player.error = if self.importing {
                "Fetching artwork…"
            } else {
                "No playable media. Refresh the account to retry."
            }
            .into();
            return;
        }
        if self.headless {
            return;
        }
        let Some(node) = node else {
            player.error = "Wait for the local node to start.".into();
            return;
        };
        let request = player.request.clone();
        let notify = observe_requests.then(|| self.on_animation_request(request.clone()));
        let root = self.root.clone();
        let h = self.h.clone();
        thread::spawn(move || {
            let result = crate::viewer::artwork(&node, &root, &cid, &path, network);
            h.update(move |s, _| {
                let player = if file {
                    let Some(p) = s.file_player.as_mut() else {
                        return;
                    };
                    p
                } else {
                    &mut s.player
                };
                if !Arc::ptr_eq(&request, &player.request) {
                    return;
                }
                match result.and_then(|doc| Viewer::new(doc, notify)) {
                    Ok(v) => player.viewer = Some(v),
                    Err(e) => player.error = e.to_string(),
                }
            })
        });
    }
    fn on_animation_request(&self, request: Arc<()>) -> crate::viewer::OnExternalRequest {
        let handle = self.h.clone();
        Box::new(move || {
            handle.update(move |s, _| {
                // A late report must not affect a different work or a new access choice.
                let player = &mut s.player;
                if Arc::ptr_eq(&request, &player.request) && player.network {
                    player.requested_https = true;
                }
            });
        })
    }
    pub fn gallery(&self) -> Vec<(usize, &Entry)> {
        let mut seen = HashSet::new();
        let term = self.query.text.to_lowercase();
        let mut works: Vec<_> = self
            .lib
            .items
            .iter()
            .enumerate()
            .rev()
            .filter(|(_, e)| {
                let w = &e.work;
                self.snap.is_art(w)
                    && seen.insert(w.key())
                    && !self.lib.hidden.contains_key(w.contract())
                    && (self.filter.is_empty() || w.contract() == self.filter)
                    && self.stat.is_none_or(|stat| {
                        w.token.is_some() && (stat == Stat::All || Stat::classify(w) == stat)
                    })
                    && self
                        .broken_reason
                        .as_deref()
                        .is_none_or(|reason| w.issue_text() == reason)
                    && self.lib.in_source(w)
                    && (term.is_empty()
                        || format!("{} {} {}", w.title, w.collection, w.key())
                            .to_lowercase()
                            .contains(&term)
                        || self
                            .snap
                            .files
                            .get(w.media())
                            .is_some_and(|f| f.cid.to_lowercase().contains(&term)))
            })
            .collect();
        // Prefer a token card for the same image, but keep distinct tokens and their history.
        let mut images: HashSet<_> = works
            .iter()
            .filter(|(_, e)| e.work.token.is_some())
            .filter_map(|(_, e)| self.snap.files.get(e.work.media()).map(|f| &f.cid))
            .collect();
        works.retain(|(_, e)| {
            e.work.token.is_some()
                || self
                    .snap
                    .files
                    .get(&e.work.image)
                    .is_some_and(|f| images.insert(&f.cid))
        });
        if self.reverse {
            works.reverse()
        }
        works
    }
    pub fn load_thumbs(&mut self) {
        self.file_rows.take();
        let Some(n) = self.node.clone() else { return };
        let mut keys = vec![];
        if self.panel == Panel::Review {
            keys.extend(
                self.review
                    .groups()
                    .into_values()
                    .flatten()
                    .skip(50 * self.review.page)
                    .take(50)
                    .map(|i| self.review.rows[i].image.clone()),
            );
        }
        if self.panel == Panel::Detail
            && let Some(f) = &self.file
            && !f.dir
            && !f.html()
            && !f.json()
            && f.size <= 16 << 20
        {
            keys.push(f.cid.clone())
        }
        match self.tab {
            Tab::Collections => {
                let groups = self.collections();
                let page = self
                    .collection_page
                    .min(groups.len().saturating_sub(1) / 60);
                keys.extend(
                    groups
                        .into_iter()
                        .skip(page * 60)
                        .take(60)
                        .map(|g| g.cover.to_owned()),
                );
            }
            Tab::Gallery => {
                keys.extend(
                    self.gallery()
                        .into_iter()
                        .skip(self.page * 60)
                        .take(60)
                        .filter(|(_, e)| !e.paused)
                        .map(|(_, e)| e.work.preview().to_owned()),
                );
                if let Some(w) = self.view_idx.and_then(|i| self.lib.items.get(i)) {
                    keys.push(w.work.image.clone());
                }
            }
            Tab::Files => {
                keys.extend(
                    self.page_files()
                        .iter()
                        .filter_map(|row| row.artwork.map(|i| &self.lib.items[i]))
                        .filter(|e| !e.paused)
                        .map(|e| e.work.image.clone()),
                );
            }
            Tab::Activity => {
                let mut covers = HashSet::new();
                for e in self.lib.items.iter().rev() {
                    let w = &e.work;
                    if !w.preview().is_empty()
                        && self.lib.manual.contains_key(w.contract())
                        && covers.insert(w.contract())
                    {
                        keys.push(w.preview().to_owned());
                    }
                }
            }
            Tab::Stats => {}
        }
        if self.panel == Panel::ManagePins
            && let Some(pins) = self.lib.manual.get(&self.action_contract)
        {
            let ids: HashSet<_> = pins.ids.iter().skip(50 * self.pins.page).take(50).collect();
            keys.extend(
                self.lib
                    .items
                    .iter()
                    .rev()
                    .filter(|e| {
                        e.work.token.as_ref().is_some_and(|t| {
                            t.contract == self.action_contract && ids.contains(&t.id)
                        })
                    })
                    .map(|e| e.work.preview().to_owned()),
            );
        }
        if self.images.len() > 180 {
            self.images.retain(|k, _| keys.contains(k))
        }
        let mut requests = vec![];
        for k in keys {
            if k.is_empty()
                || self.images.contains_key(&k)
                || self.waiting.contains(&k)
                || self.data.contains_key(&k)
                || self.unsupported.contains(&k)
            {
                continue;
            }
            if self
                .snap
                .files
                .get(&k)
                .is_some_and(|f| !crate::thumbnail::eligible(f) || f.dir || f.json() || f.html())
            {
                continue;
            }
            if self.waiting.len() >= 160 {
                break;
            }
            let cid = self
                .snap
                .files
                .get(&k)
                .map(|f| f.cid.clone())
                .unwrap_or_else(|| k.clone());
            let node = self.file_node(&cid).unwrap_or_else(|| n.clone());
            self.waiting.insert(k.clone());
            let large = self.snap.files.get(&k).is_some_and(|f| f.size > 16 << 20);
            requests.push(crate::thumbnail::Request {
                key: k,
                cid,
                node,
                large,
            });
        }
        if requests.is_empty() {
            return;
        }
        let queue = self.thumbnails.get_or_insert_with(|| {
            let (send, recv) = mpsc::channel::<crate::thumbnail::Request>();
            let recv = Arc::new(Mutex::new(recv));
            for _ in 0..6 {
                let h = self.h.clone();
                let root = self.root.clone();
                let recv = recv.clone();
                thread::spawn(move || {
                    loop {
                        let job = recv.lock().unwrap().recv();
                        let Ok(request) = job else { break };
                        let result = request.load(&root).map(crate::thumbnail::Preview::prepare);
                        let k = request.key;
                        h.update(move |s, _| {
                            s.waiting.remove(&k);
                            if let Ok(data) = result {
                                if let Some(preview) = data {
                                    s.data.insert(k, preview);
                                    s.decode();
                                } else {
                                    s.unsupported.insert(k);
                                }
                            }
                        });
                    }
                });
            }
            send
        });
        for request in requests {
            let _ = queue.send(request);
        }
    }
    pub fn decode(&mut self) {
        if let Some(c) = &self.cache {
            for (k, v) in self.data.drain() {
                let img = v.decode(c);
                // Snapshot time can advance faster than the fixture SVG decodes.
                #[cfg(feature = "snapshots")]
                if self.headless && self.initial_sync.is_some() {
                    let _ = img.image.wait();
                }
                self.images.insert(k, img);
            }
        }
    }
}
impl State {
    pub fn export(&mut self, f: File) {
        let Some(n) = self.file_node(&f.cid) else {
            return;
        };
        let h = self.h.clone();
        let Some(folder) =
            directories::UserDirs::new().and_then(|u| u.download_dir().map(PathBuf::from))
        else {
            self.notice = "No Downloads folder found".into();
            return;
        };
        self.notice = "Saving to Downloads…".into();
        self.exports += 1;
        thread::spawn(move || {
            let result = (|| -> Result<PathBuf> {
                let cid = f.cid.parse::<cid::Cid>()?;
                let ext = f
                    .name
                    .rsplit_once('.')
                    .map(|(_, e)| e.to_ascii_lowercase())
                    .unwrap_or_default();
                let ext = if f.json() {
                    "json"
                } else {
                    match ext.as_str() {
                        "jpg" | "jpeg" | "png" | "gif" | "webp" | "mp4" | "webm" | "mov"
                        | "mp3" | "wav" | "flac" | "txt" | "json" | "pdf" | "glb" | "zip" => {
                            ext.as_str()
                        }
                        _ => "bin",
                    }
                };
                let dest = folder.join(format!("{cid}.{ext}"));
                let mut stream = n.cat_stream(&f.cid)?;
                let mut out = std::fs::File::create_new(&dest)?;
                if let Err(e) = std::io::copy(&mut stream, &mut out) {
                    let _ = std::fs::remove_file(&dest);
                    return Err(e.into());
                }
                Ok(dest)
            })();
            h.update(move |s, _| {
                s.exports -= 1;
                s.notice = match result {
                    Ok(p) => format!("Saved {}", p.display()),
                    Err(e) => e.to_string(),
                }
            })
        });
    }
}
