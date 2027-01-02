mod pins;
use crate::{
    chain::Work,
    connections::{Connection as KuboConnection, Sessions},
    kubo::{File, Node},
};
use anyhow::Result;
pub use pins::*;
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet, HashMap, HashSet},
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
};

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Source {
    pub address: String,
    pub title: String,
    pub account: bool,
    pub multi: bool,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Entry {
    pub work: Work,
    pub when: i64,
    pub paused: bool,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Settings {
    pub theme: u8,
    // Empty selects Archivist's built-in RPC. Older profiles stored the
    // default URL itself, which can now also be an explicit user choice.
    pub rpc: String,
    #[serde(default)]
    rpc_migrated: bool,
    #[serde(default)]
    pub nodes: Vec<KuboConnection>,
    // Older versions require this field when reopening a profile. Clear it
    // on migration so they never try to sync a disabled or authenticated node.
    #[serde(default, rename = "external")]
    legacy_external: String,
    pub login: bool,
}
impl Default for Settings {
    fn default() -> Self {
        Self {
            theme: 0,
            rpc: std::env::var("ETH_RPC_URL").unwrap_or_default(),
            rpc_migrated: true,
            nodes: Vec::new(),
            legacy_external: String::new(),
            login: false,
        }
    }
}
#[derive(Clone, Default, Debug, Serialize, Deserialize)]
pub struct AccountCheck {
    pub checked_at: i64,
    // Digest only. Indexed token URIs may contain entire onchain artworks.
    pub uri_hashes: HashMap<String, String>,
}

#[derive(Clone, Default, Debug, Serialize, Deserialize)]
pub struct Library {
    #[serde(default)]
    pub manual: BTreeMap<String, ManualPins>,
    #[serde(default)]
    pub wallet_history: HashSet<String>,
    #[serde(default)]
    pub account_checks: HashMap<String, AccountCheck>,
    pub tag: String,
    pub items: Vec<Entry>,
    pub sources: Vec<Source>,
    pub settings: Settings,
    pub accounts: HashMap<String, BTreeSet<String>>,
    pub active_account: String,
    pub hidden: BTreeMap<String, String>,
    pub removed: BTreeMap<String, String>,
}
impl Library {
    pub fn name(&self, contract: &str) -> String {
        self.items
            .iter()
            .rev()
            .find(|e| e.work.contract() == contract)
            .map_or_else(|| contract.to_owned(), |e| e.work.collection.clone())
    }
    pub fn remove_collection(&mut self, contract: &str) {
        if contract.is_empty() {
            return;
        }
        self.manual.remove(contract);
        self.reset_pin_filter(contract);
        self.wallet_history.retain(|key| {
            key.split_once(':')
                .is_none_or(|(address, _)| address != contract)
        });
        self.hidden.remove(contract);
        self.removed
            .insert(contract.to_owned(), self.name(contract));
        self.items.retain(|e| e.work.contract() != contract);
        self.sources.retain(|s| s.account || s.address != contract);
    }
    pub fn add(&mut self, works: Vec<Work>, source: Option<Source>, owned: BTreeSet<String>) {
        if let Some(s) = source {
            if s.account
                && let Some(old) = self.accounts.insert(s.address.clone(), owned)
            {
                // A wallet scan also reports excluded contracts and works that
                // were never saved. A sale should protect only archived work.
                let sold: HashSet<_> = old.difference(&self.accounts[&s.address]).collect();
                if !sold.is_empty() {
                    self.wallet_history
                        .extend(self.items.iter().filter_map(|e| {
                            e.work.token.as_ref()?;
                            let key = e.work.key();
                            sold.contains(&key).then_some(key)
                        }));
                }
            }
            if let Some(existing) = self
                .sources
                .iter_mut()
                .find(|e| e.account == s.account && e.address == s.address)
            {
                *existing = s
            } else {
                self.sources.push(s)
            }
        }
        if works.is_empty() {
            return;
        }
        // Discovery can publish many small metadata batches. Only index
        // versions of incoming works instead of cloning every archived key.
        fn identity(work: &Work) -> (Option<&str>, &str) {
            match &work.token {
                Some(t) => (Some(&t.contract), &t.id),
                None => (None, &work.fingerprint),
            }
        }
        let incoming: HashSet<_> = works.iter().map(identity).collect();
        let mut keys = HashSet::new();
        let mut latest = HashMap::new();
        for (i, e) in self.items.iter().enumerate() {
            if incoming.contains(&identity(&e.work)) {
                let key = e.work.key();
                keys.insert((key.clone(), e.work.fingerprint.clone()));
                latest.insert(key, i);
            }
        }
        let when = jiff::Timestamp::now().as_second();
        for work in works {
            if self.removed.contains_key(work.contract()) {
                continue;
            }
            let key = work.key();
            if let Some(i) = latest.get(&key).copied() {
                let previous = &mut self.items[i].work;
                // Discovery creates one card per token before fetching any artwork.
                // Fill those cards in place. A failed refresh never covers a good version.
                if previous.fingerprint.is_empty() {
                    // A fresh timeout on the same path confirms the first failure.
                    // Never reset a diagnosed failure to Pending on refresh.
                    if work.issue == Work::WAITING_IPFS && previous.paths == work.paths {
                        if previous.issue == Work::WAITING_IPFS {
                            previous.issue = Work::UNAVAILABLE_IPFS.into();
                        }
                        if !previous.issue.is_empty() {
                            continue;
                        }
                    }
                    if !work.fingerprint.is_empty()
                        || !work.paths.is_empty()
                        || !work.issue.is_empty() && previous.paths.is_empty()
                    {
                        keys.insert((key, work.fingerprint.clone()));
                        *previous = work;
                    }
                    continue;
                }
                if work.fingerprint.is_empty() {
                    continue;
                }
            }
            if keys.insert((key.clone(), work.fingerprint.clone())) {
                latest.insert(key, self.items.len());
                self.items.push(Entry {
                    work,
                    when,
                    paused: false,
                })
            }
        }
    }
}
pub struct Store(pub Connection);
impl Store {
    pub fn open(path: &Path) -> Result<Self> {
        let db = Connection::open(path)?;
        db.execute_batch(
            "PRAGMA journal_mode=WAL; PRAGMA synchronous=FULL;
        CREATE TABLE IF NOT EXISTS catalog (id INTEGER PRIMARY KEY, body TEXT NOT NULL);
        CREATE TABLE IF NOT EXISTS resolved (path TEXT PRIMARY KEY,body TEXT NOT NULL);",
        )?;
        Ok(Self(db))
    }
    // A replacement may only acknowledge an existing profile. Opening it must
    // not silently recreate missing tables or generate a new ownership tag.
    pub fn reopen(path: &Path) -> Result<(Self, Library)> {
        let db = Self(Connection::open_with_flags(
            path,
            rusqlite::OpenFlags::SQLITE_OPEN_READ_WRITE,
        )?);
        db.0.execute_batch("PRAGMA synchronous=FULL;")?;
        let lib = db.load_existing()?;
        db.files()?;
        Ok((db, lib))
    }
    pub fn load(&self) -> Result<Library> {
        let tag = self.0.query_row(
            "SELECT 'Archivist/' || lower(hex(randomblob(16)))",
            [],
            |r| r.get(0),
        )?;
        let initial = Library {
            tag,
            ..Default::default()
        };
        self.0.execute(
            "INSERT OR IGNORE INTO catalog VALUES(1,?1)",
            [serde_json::to_string(&initial)?],
        )?;
        self.load_existing()
    }
    pub(crate) fn load_existing(&self) -> Result<Library> {
        let raw: String = self
            .0
            .query_row("SELECT body FROM catalog WHERE id=1", [], |r| r.get(0))?;
        let mut lib: Library = serde_json::from_str(&raw)?;
        // Older profiles only allowed a loopback API. Never turn a URL that
        // failed that validation into permission to sync with a remote host.
        let legacy = std::mem::take(&mut lib.settings.legacy_external);
        if lib.settings.nodes.is_empty()
            && let Ok(url) = crate::kubo::local_url(&legacy)
        {
            lib.settings.nodes.push(KuboConnection::legacy(url));
        }
        if !lib.settings.rpc_migrated {
            const OLD_DEFAULT: &str = "https://ethereum-rpc.publicnode.com";
            if lib.settings.rpc == OLD_DEFAULT
                && std::env::var("ETH_RPC_URL").as_deref() != Ok(OLD_DEFAULT)
            {
                lib.settings.rpc.clear();
            }
            // Persist on the next save. Update preflight must remain read-only.
            lib.settings.rpc_migrated = true;
        }
        lib.migrate_pins();
        Ok(lib)
    }
    pub fn save(&self, s: &Library) -> Result<()> {
        self.0.execute(
            "UPDATE catalog SET body=?1 WHERE id=1",
            [serde_json::to_string(s)?],
        )?;
        Ok(())
    }
    pub fn cache(&self, path: &str, f: &File) -> Result<()> {
        self.0.execute(
            "INSERT OR REPLACE INTO resolved VALUES(?1,?2)",
            params![path, serde_json::to_string(f)?],
        )?;
        Ok(())
    }
    pub fn save_pin(&self, lib: &Library, file: &File) -> Result<()> {
        let tx = self.0.unchecked_transaction()?;
        self.cache(&file.cid, file)?;
        self.save(lib)?;
        tx.commit()?;
        Ok(())
    }
    fn cached(&self, path: &str) -> Result<Option<File>> {
        let raw: Option<String> = self
            .0
            .query_row("SELECT body FROM resolved WHERE path=?1", [path], |row| {
                row.get(0)
            })
            .optional()?;
        Ok(raw.map(|s| serde_json::from_str(&s)).transpose()?)
    }
    pub fn files(&self) -> Result<HashMap<String, File>> {
        let mut s = self.0.prepare("SELECT path,body FROM resolved")?;
        let mut files = HashMap::new();
        for pair in s.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))? {
            let (k, v) = pair?;
            files.insert(k, serde_json::from_str(&v)?);
        }
        Ok(files)
    }
}
#[derive(Default, Clone)]
pub struct Snapshot {
    pub files: HashMap<String, File>,
    pub pins: Vec<BTreeMap<String, String>>,
    pub peers: usize,
    pub bytes: u64,
    pub errors: HashMap<String, String>,
    // All four vectors are aligned with pins. The bundled node always
    // occupies slot zero. Offline nodes keep their slot until disabled.
    pub nodes: Vec<String>,
    pub node_ids: Vec<String>,
    pub targets: Vec<Option<Node>>,
    pub sessions: Sessions,
    pub pending: String,
}
fn pin_count(count: usize) -> String {
    format!("{count} {}", if count == 1 { "pin" } else { "pins" })
}
impl Snapshot {
    fn check_node(&mut self, id: &str, target: Result<Node>) {
        self.node_ids.push(id.to_owned());
        match target.and_then(|n| Ok((n.pins()?, n))) {
            Ok((pins, node)) => {
                self.nodes.push(pin_count(pins.len()));
                self.pins.push(pins);
                self.targets.push(Some(node));
            }
            Err(e) => {
                self.nodes.push(format!("offline · {e}"));
                self.pins.push(BTreeMap::new());
                self.targets.push(None);
            }
        }
    }

    // A node can list a pin but lack permission to export it. Try every
    // holder, preferring the bundled node, before giving up on a repair.
    fn try_holders<T>(
        &self,
        cid: &str,
        mut read: impl FnMut(&Node) -> Result<T>,
    ) -> Option<Result<T>> {
        let mut failure = None;
        for (pins, target) in self.pins.iter().zip(&self.targets) {
            if pins.contains_key(cid)
                && let Some(target) = target
            {
                match read(target) {
                    Ok(value) => return Some(Ok(value)),
                    Err(err) => failure = Some(Err(err)),
                }
            }
        }
        failure
    }
    // Waiting records a failed initial read. A failed background lookup or
    // local pin is the second attempt, including for works from older profiles.
    pub fn mark_failed_metadata(&self, lib: &mut Library) -> bool {
        if self.errors.is_empty() || !matches!(self.targets.first(), Some(Some(_))) {
            return false;
        }
        let mut changed = false;
        for entry in &mut lib.items {
            let w = &mut entry.work;
            if !entry.paused
                && w.issue == Work::WAITING_IPFS
                && w.fingerprint.is_empty()
                && let Some(path) = w.paths.first()
                && self.errors.contains_key(path)
                && !self
                    .files
                    .get(path)
                    .is_some_and(|f| self.pins[0].contains_key(&f.cid))
            {
                w.issue = Work::UNAVAILABLE_IPFS.into();
                changed = true;
            }
        }
        changed
    }

    pub fn is_art(&self, work: &Work) -> bool {
        work.token.is_some()
            || self
                .files
                .get(&work.image)
                .is_some_and(|f| f.html() || (!f.dir && f.image_type().is_some()))
    }
    // A pin on a subdirectory survives garbage collection of its ancestors.
    // Serve sibling resources from that pinned directory's own CID.
    pub fn playback_path(&self, path: &str) -> String {
        if let Some((parent, name)) = path.rsplit_once('/')
            && let Some(folder) = self.files.get(parent).filter(|f| f.dir)
        {
            return format!("{}/{name}", folder.cid);
        }
        path.to_owned()
    }
    pub fn ready(&self, w: &Work) -> bool {
        !w.paths.is_empty()
            && !self.pins.is_empty()
            && w.paths.iter().all(|p| {
                self.files
                    .get(p)
                    .is_some_and(|f| self.pins.iter().all(|m| m.contains_key(&f.cid)))
            })
    }
    pub fn status(&self, e: &Entry) -> String {
        if e.work.paths.is_empty() {
            return e.work.location().to_owned();
        }
        if e.paused {
            return "Paused".into();
        }
        if self.ready(&e.work) {
            return "Pinned".into();
        }
        if let Some(error) = e.work.paths.iter().find_map(|p| self.errors.get(p)) {
            return error.clone();
        }
        if e.work.paths.contains(&self.pending) {
            "Pinning".into()
        } else {
            "Queued".into()
        }
    }
    pub fn visible(&self, lib: &Library) -> Vec<(File, bool)> {
        let mut known = HashSet::new();
        let mut result = Vec::new();
        for entry in lib.items.iter().rev() {
            for p in &entry.work.paths {
                if let Some(f) = self.files.get(p)
                    && known.insert(f.cid.clone())
                {
                    let mut f = f.clone();
                    if entry.work.token.is_none() {
                        f.name = entry.work.title.clone()
                    } else if f.json() {
                        f.name = format!("{} · metadata", entry.work.title)
                    } else if f.html() && !f.dir {
                        f.name = format!("{} · interactive HTML", entry.work.title)
                    } else if p == entry.work.media() || p == &entry.work.image {
                        f.name = entry.work.title.clone()
                    } else if f.name == f.cid {
                        f.name = format!("{} · asset", entry.work.title)
                    }
                    result.push((f, true))
                }
            }
        }
        for (i, pins) in self.pins.iter().enumerate() {
            for (cid, label) in pins {
                if i == 0
                    && label.is_empty()
                    && cid == "QmUNLLsPACCz1vLxQVkXqqLX5R1X345qqfHbsf67hvA3Nn"
                {
                    continue;
                }
                if known.insert(cid.clone()) {
                    let mut f = self.files.get(cid).cloned().unwrap_or_else(|| File {
                        cid: cid.clone(),
                        name: cid.clone(),
                        dir: false,
                        size: 0,
                        mime: None,
                    });
                    if !label.is_empty() && label != &lib.tag {
                        f.name = label.clone()
                    }
                    result.push((f, false))
                }
            }
        }
        result
    }
}
pub struct Engine {
    pub db: Store,
    pub local: Node,
    pub snap: Snapshot,
    pub revision: Arc<AtomicU64>,
}
impl Engine {
    pub fn reconcile(
        &mut self,
        lib: &Library,
        generation: u64,
        mut publish: impl FnMut(&Snapshot),
    ) -> Result<()> {
        let current = || self.revision.load(Ordering::Acquire) == generation;
        let s = &mut self.snap;
        // The UI can add a file while this worker is running. Load its name and type
        // before publishing, since a bare CID doesn't carry the original filename.
        for e in lib.items.iter().filter(|e| e.work.token.is_none()) {
            let path = &e.work.fingerprint;
            if !s.files.contains_key(path)
                && let Some(file) = self.db.cached(path)?
            {
                s.files.insert(path.clone(), file);
            }
        }
        s.errors.clear();
        s.pending.clear();
        s.nodes.clear();
        s.pins.clear();
        s.targets.clear();
        s.node_ids.clear();
        if !current() {
            return Ok(());
        }
        s.check_node("", Ok(self.local.clone()));
        for connection in lib.settings.nodes.iter().filter(|n| n.enabled) {
            let Some(session) = s.sessions.acquire(&connection.id, current) else {
                return Ok(());
            };
            let node = connection.connect().map(|n| n.with_session(session));
            s.check_node(&connection.id, node);
        }
        s.bytes = self
            .local
            .rpc("repo/stat", &[("size-only", "true")], 4)
            .ok()
            .and_then(|v| v["RepoSize"].as_u64())
            .unwrap_or_default();
        s.peers = self
            .local
            .rpc("swarm/peers", &[], 4)
            .ok()
            .and_then(|v| v["Peers"].as_array().map(Vec::len))
            .unwrap_or_default();
        publish(s);
        let mut write_errors = HashMap::new();
        let mut wanted = HashSet::new();
        let mut seen = HashSet::new();
        let mut last = None::<std::time::Instant>;
        for e in lib
            .items
            .iter()
            .filter(|e| !e.paused && e.work.token.is_none())
            .chain(
                lib.items
                    .iter()
                    .filter(|e| !e.paused && e.work.token.is_some()),
            )
            .chain(lib.items.iter().filter(|e| e.paused))
        {
            for path in &e.work.paths {
                if !current() {
                    return Ok(());
                }
                if !seen.insert(path) {
                    continue;
                }
                // Keep an existing pin even if files/stat is denied on this
                // pass or we haven't yet resolved a paused item.
                if !path.contains('/') {
                    wanted.insert(path.clone());
                }
                if !e.paused {
                    s.pending = path.clone();
                    if last.is_none_or(|t| t.elapsed().as_millis() > 500) {
                        publish(s);
                        last = Some(std::time::Instant::now());
                    }
                    if !s.files.contains_key(path) {
                        let root = path.split('/').next().unwrap();
                        let resolved = s
                            .try_holders(root, |node| node.stat(path))
                            .unwrap_or_else(|| self.local.stat(path));
                        match resolved {
                            Ok(f) => {
                                self.db.cache(path, &f)?;
                                s.files.insert(path.clone(), f);
                            }
                            Err(err) => {
                                s.errors.insert(path.clone(), err.to_string());
                                continue;
                            }
                        }
                    }
                }
                let Some(f) = s.files.get(path) else {
                    continue;
                };
                wanted.insert(f.cid.clone());
                for (i, target) in s.targets.iter().enumerate() {
                    let Some(node) = target else {
                        continue;
                    };
                    if !current() {
                        return Ok(());
                    }
                    if e.paused || s.pins[i].contains_key(&f.cid) {
                        continue;
                    }
                    // A local import can already have all the blocks, even when
                    // the only listed holder is a remote that forbids exports.
                    if i == 0
                        && s.pins.iter().skip(1).any(|pins| pins.contains_key(&f.cid))
                        && node.pin_mode(&f.cid, &lib.tag, true).is_ok()
                    {
                        s.pins[i].insert(f.cid.clone(), lib.tag.clone());
                        continue;
                    }
                    if let Some(Err(err)) = s.try_holders(&f.cid, |source| {
                        if !current() {
                            return Ok(());
                        }
                        node.copy_from(source, &f.cid, current)
                    }) {
                        s.errors.insert(path.clone(), format!("Copy failed: {err}"));
                        write_errors.insert(i, err);
                        continue;
                    }
                    if !current() {
                        return Ok(());
                    }
                    match node.pin(&f.cid, &lib.tag) {
                        Ok(()) => {
                            s.pins[i].insert(f.cid.clone(), lib.tag.clone());
                        }
                        Err(err) => {
                            s.errors.insert(path.clone(), err.to_string());
                            write_errors.insert(i, err);
                        }
                    }
                }
                // Bare CIDs and numeric token IDs lack extensions. Read only pinned data,
                // as it arrives, so a slow download cannot hold up earlier previews.
                if f.mime.is_none()
                    && let Some(Ok(kind)) = s.try_holders(&f.cid, |node| node.file_type(f))
                    && let Some(f) = s.files.get_mut(path)
                {
                    f.mime = Some(kind.to_owned());
                    self.db.cache(path, f)?;
                }
            }
        }
        s.pending.clear();
        publish(s);
        for (i, target) in s.targets.iter().enumerate() {
            let Some(node) = target else {
                continue;
            };
            for (cid, label) in s.pins[i].clone() {
                if !current() {
                    return Ok(());
                }
                // A long copy can outlive the snapshot's ownership label. Kubo
                // lets other clients rename a pin by pinning the same CID again.
                if !lib.tag.is_empty() && label == lib.tag && !wanted.contains(&cid) {
                    let name = node.recursive_pin_name(&cid);
                    if !current() {
                        return Ok(());
                    }
                    match name {
                        Ok(name) if name != lib.tag => {
                            s.pins[i].insert(cid, name);
                            continue;
                        }
                        Err(err) => {
                            write_errors.insert(i, err);
                            continue;
                        }
                        Ok(_) => {}
                    }
                    match node.unpin(&cid) {
                        Ok(()) => {
                            s.pins[i].remove(&cid);
                        }
                        Err(err) => {
                            write_errors.insert(i, err);
                        }
                    }
                } else if label != lib.tag
                    && !s.files.contains_key(&cid)
                    && let Ok(f) = node.stat(&cid)
                {
                    self.db.cache(&cid, &f)?;
                    s.files.insert(cid, f);
                }
            }
            s.nodes[i] = match write_errors.remove(&i) {
                Some(err) => format!("Sync pending · {err}"),
                None => pin_count(s.pins[i].len()),
            };
        }
        publish(s);
        Ok(())
    }
}
