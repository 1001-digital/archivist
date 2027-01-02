mod runtime;
mod source;

use crate::{
    Panel, State,
    kubo::Daemon,
    library::{Library, Store},
};
use rune::{AppHandle, QuitReason, Tray, Tx};
use runtime::Runtime;
use serde::{Deserialize, Serialize};
use std::{
    cell::Cell,
    fs,
    path::PathBuf,
    sync::Arc,
    thread,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

const BUNDLE: &str = "art.1001.archivist";
pub const VERSION: &str = match option_env!("RELEASE_VERSION") {
    Some(version) => version,
    None => env!("CARGO_PKG_VERSION"),
};

#[derive(Serialize, Deserialize)]
struct Checkpoint {
    tag: String,
    peer: String,
}

// The replacement must open the original library and node before its first
// frame acknowledges the handoff. A failed launch lets Rune roll back.
pub fn preflight(
    root: &std::path::Path,
    offline: bool,
) -> anyhow::Result<(Store, Library, Daemon)> {
    let (db, lib) = Store::reopen(&root.join("library.sqlite"))?;
    let saved: Checkpoint = serde_json::from_slice(&fs::read(root.join("updates/restart.json"))?)?;
    anyhow::ensure!(
        !lib.tag.is_empty() && saved.tag == lib.tag,
        "Unexpected library identity"
    );
    let daemon = Daemon::reopen(&root.join("kubo"), offline, &saved.peer)?;
    Ok((db, lib, daemon))
}

pub fn official() -> bool {
    option_env!("ARCHIVIST_OFFICIAL") == Some("1")
}

fn stable(version: &str) -> bool {
    version.len() <= 32
        && version.split('.').count() == 3
        && version
            .split('.')
            .all(|n| n.parse::<u32>().is_ok_and(|v| v.to_string() == n))
}

pub fn handle_command() -> anyhow::Result<bool> {
    match std::env::args_os()
        .nth(1)
        .as_deref()
        .and_then(|a| a.to_str())
    {
        Some("--version") => {
            if std::env::var_os("RUNE_STAGE_WARM").is_some() {
                println!("archivist {VERSION} (stable)");
            } else {
                println!("archivist {VERSION}");
            }
            Ok(true)
        }
        Some("--stage-warm") => Ok(true),
        Some("--apply-update") => {
            anyhow::ensure!(official(), "Updates are disabled in this build");
            runtime::supervise()?;
            Ok(true)
        }
        _ => Ok(false),
    }
}

#[derive(Default, Debug, Clone, PartialEq, Eq)]
pub enum Status {
    #[default]
    Local,
    Managed,
    Portable,
    Idle,
    Checking,
    Current,
    Available,
    Downloading,
    Ready,
    Restarting,
    Error(String),
}

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Preferences {
    automatic: Option<bool>,
    next_check: u64,
    failures: u8,
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

impl Preferences {
    fn schedule(&mut self, success: bool) {
        self.failures = if success {
            0
        } else {
            self.failures.saturating_add(1).min(6)
        };
        let delay = if success { 86400 } else { 900 << self.failures };
        let jitter = getrandom::u32().unwrap_or_default() % 600;
        self.next_check = now() + delay + u64::from(jitter);
    }
}

#[derive(Default)]
pub struct Updates {
    pub status: Status,
    pub version: String,
    pub notes: String,
    pub size: u64,
    pub downloaded: u64,
    pub automatic: bool,
    pub later: bool,
    pub tray: Option<Tray>,
    digest: String,
    prefs: Preferences,
    first_view: Cell<bool>,
    runtime: Option<Arc<Runtime>>,
    lease: Option<fs::File>,
}

impl Updates {
    pub fn has_update(&self) -> bool {
        matches!(
            self.status,
            Status::Available | Status::Downloading | Status::Ready
        )
    }

    pub fn set_later(&mut self, later: bool) {
        self.later = later;
        self.refresh_tray();
    }

    fn set(&mut self, status: Status) {
        self.status = status;
        self.refresh_tray();
    }

    fn refresh_tray(&self) {
        if let Some(tray) = &self.tray {
            tray.set_menu(crate::tray_items(self.has_update() && !self.later));
        }
    }

    // Only a visible window counts as an interactive launch. Starting at login
    // and remaining in the tray must not consume the consent prompt.
    pub fn on_view(&self, h: &AppHandle<State>) {
        if self.first_view.replace(false) {
            h.update(|s, tx| {
                if s.updates.prefs.automatic.is_none() {
                    let path = s.updates.preferences_path().unwrap();
                    if !path.exists() {
                        s.updates.save();
                    } else if s.panel == Panel::None {
                        s.show(Panel::UpdateConsent, tx);
                    }
                }
            });
        }
    }

    fn preferences_path(&self) -> Option<PathBuf> {
        self.runtime
            .as_ref()
            .map(|r| r.dir.join("preferences.json"))
    }

    fn save(&self) -> bool {
        let Some(path) = self.preferences_path() else {
            return true;
        };
        let temp = path.with_extension("tmp");
        fs::write(&temp, serde_json::to_vec(&self.prefs).unwrap())
            .and_then(|_| fs::rename(temp, path))
            .is_ok()
    }
}

// Keep a shared lock even for offline profiles. An approved update upgrades it
// to exclusive until the old app exits and Rune unblocks the replacement.
pub fn installation_lease(headless: bool) -> anyhow::Result<Option<fs::File>> {
    if headless || !official() {
        return Ok(None);
    }
    let base = directories::ProjectDirs::from("art", "1001", "Archivist")
        .ok_or_else(|| anyhow::anyhow!("Could not locate the installation lock"))?;
    fs::create_dir_all(base.cache_dir())?;
    let lease = fs::File::options()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(base.cache_dir().join("install.lock"))?;
    lease
        .try_lock_shared()
        .map_err(|_| anyhow::anyhow!("Archivist is updating. Try again shortly."))?;
    Ok(Some(lease))
}

impl State {
    pub fn start_updates(&mut self, lease: Option<fs::File>) {
        self.updates.lease = lease;
        if self.updates.lease.is_none()
            || std::env::var_os("ARCHIVIST_OFFLINE").is_some()
            || std::env::args_os().any(|a| a == "--smoke")
        {
            return;
        }
        let h = self.h.clone();
        let root = self.root.clone();
        thread::spawn(move || {
            let rt = match Runtime::open(&root) {
                Ok(Ok(rt)) => Arc::new(rt),
                Ok(Err(status)) => {
                    h.update(move |s, _| s.updates.set(status));
                    return;
                }
                Err(e) => {
                    eprintln!("Updates: {e}");
                    let status = Status::Portable;
                    h.update(move |s, _| s.updates.set(status));
                    return;
                }
            };
            let prefs: Preferences = fs::read(rt.dir.join("preferences.json"))
                .ok()
                .and_then(|b| serde_json::from_slice(&b).ok())
                .unwrap_or_default();
            let failed = rt.failed();
            h.update(move |s, _| {
                s.updates.runtime = Some(rt);
                s.updates.prefs = prefs;
                s.updates.automatic = s.updates.prefs.automatic == Some(true);
                if failed {
                    let message = "The update failed. You’re still using the previous version.";
                    s.notice = message.into();
                    s.updates.set(Status::Error(message.into()));
                } else {
                    s.updates.first_view.set(true);
                    s.updates.set(Status::Idle);
                    s.scheduled_check();
                }
            });
            loop {
                thread::sleep(Duration::from_secs(900));
                h.update(|s, _| s.scheduled_check());
            }
        });
    }

    pub fn set_auto_updates(&mut self, enabled: bool) {
        self.updates.automatic = enabled;
        self.updates.prefs.automatic = Some(enabled);
        if !self.updates.save() {
            self.notice = "Couldn’t save your update preference.".into();
        }
        self.scheduled_check();
    }

    fn scheduled_check(&mut self) {
        if self.updates.automatic
            && self.updates.prefs.next_check <= now()
            && matches!(
                self.updates.status,
                Status::Idle | Status::Current | Status::Error(_)
            )
        {
            self.check_updates();
        }
    }

    pub fn view_downloads(&mut self) {
        if let Some(origin) = runtime::ORIGIN
            && runtime::trusted_origin(origin)
            && open::that_detached(format!("{origin}/archivist/")).is_err()
        {
            self.notice = "Couldn’t open the downloads page.".into();
        }
    }

    pub fn check_updates(&mut self) {
        let Some(rt) = self.updates.runtime.clone() else {
            return;
        };
        if matches!(
            self.updates.status,
            Status::Checking | Status::Downloading | Status::Ready | Status::Restarting
        ) {
            return;
        }
        self.updates.set(Status::Checking);
        let h = self.h.clone();
        thread::spawn(move || {
            let result = rt.check();
            h.update(move |s, _| {
                let u = &mut s.updates;
                u.prefs.schedule(result.is_ok());
                u.save();
                u.later = false;
                match result {
                    Ok(Some(offer)) => {
                        u.version = offer.version;
                        u.notes = offer.notes;
                        u.size = offer.size;
                        u.digest = offer.digest;
                        u.set(Status::Available);
                    }
                    Ok(None) => u.set(Status::Current),
                    Err(e) => {
                        eprintln!("Checking for updates: {e}");
                        u.set(Status::Error(
                            "Couldn’t verify an update. Check your connection and try again."
                                .into(),
                        ));
                    }
                }
            });
        });
    }

    pub fn download_update(&mut self) {
        let Some(rt) = self.updates.runtime.clone() else {
            return;
        };
        if self.updates.status != Status::Available {
            return;
        }
        let size = self.updates.size;
        let digest = self.updates.digest.clone();
        self.updates.downloaded = 0;
        self.updates.set(Status::Downloading);
        let h = self.h.clone();
        thread::spawn(move || {
            let last = Cell::new(0);
            let result = rt.stage(size, &digest, &|step, bytes, _| {
                if step.downloads() && (bytes >= last.get() + 256 * 1024 || bytes == size) {
                    last.set(bytes);
                    h.update(move |s, _| s.updates.downloaded = bytes.min(size));
                }
            });
            h.update(move |s, _| match result {
                Ok(()) => s.updates.set(Status::Ready),
                Err(e) => {
                    eprintln!("Staging update: {e}");
                    s.updates.set(Status::Error(
                        "Couldn’t download and verify the update. Check free space and try again."
                            .into(),
                    ));
                }
            })
        });
    }

    pub fn update_blocker(&self) -> Option<&'static str> {
        if !self.headless && self.node.is_none() {
            return Some("Wait for the local IPFS node to start before restarting.");
        }
        if self.exports > 0 {
            return Some("Wait for your export to finish before restarting.");
        }
        if self.panel == Panel::Settings
            && (self.api.text != self.key_value
                || self.rpc.text != self.lib.settings.rpc
                || self.node_editor.is_some())
        {
            return Some("Save or discard your connection changes before restarting.");
        }
        None
    }

    pub fn restart_update(&mut self, _: &mut Tx) {
        if self.updates.status != Status::Ready || self.update_blocker().is_some() {
            return;
        }
        let h = self.h.clone();
        self.h
            .request_quit_then(QuitReason::Update, move |approved| {
                if approved {
                    h.update(|s, _| s.begin_restart());
                }
            });
    }

    fn begin_restart(&mut self) {
        let (Some(rt), Some(lease), Some(node)) = (
            self.updates.runtime.clone(),
            &self.updates.lease,
            self.node.clone(),
        ) else {
            self.h.cancel_quit();
            return;
        };
        // Work may have started while Rune was waiting for quit consent.
        if self.updates.status != Status::Ready || self.update_blocker().is_some() {
            self.h.cancel_quit();
            return;
        }
        if lease.try_lock().is_err() {
            let _ = lease.try_lock_shared();
            self.h.cancel_quit();
            self.notice = "Quit other copies of Archivist before restarting.".into();
            return;
        }
        let tag = self.lib.tag.clone();
        let digest = self.updates.digest.clone();
        let h = self.h.clone();
        self.updates.set(Status::Restarting);
        thread::spawn(move || match rt.install(&digest, tag, node) {
            Ok(()) => h.quit(),
            Err(e) => {
                eprintln!("Installing update: {e}");
                h.cancel_quit();
                h.update(|s, _| {
                    if let Some(lease) = &s.updates.lease {
                        let _ = lease.try_lock_shared();
                    }
                    s.updates.set(Status::Error(
                        "Couldn’t restart for the update. Check for updates to try again.".into(),
                    ));
                });
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preflight_does_not_create_a_database_or_repair_missing_data() -> anyhow::Result<()> {
        let home = tempfile::tempdir()?;
        let path = home.path().join("library.sqlite");
        assert!(Store::reopen(&path).is_err());
        assert!(!path.exists());
        let db = Store::open(&path)?;
        assert!(Store::reopen(&path).is_err());
        let tag = db.load()?.tag;
        assert_eq!(Store::reopen(&path)?.1.tag, tag);
        db.0.execute_batch("DROP TABLE resolved")?;
        assert!(Store::reopen(&path).is_err());
        assert!(db.files().is_err());
        Ok(())
    }

    #[test]
    #[ignore = "uses the bundled offline Kubo"]
    fn replacement_resumes_an_interrupted_pin() -> anyhow::Result<()> {
        use crate::{chain::Work, library::Engine};
        use std::sync::atomic::Ordering;

        let home = tempfile::tempdir()?;
        let root = home.path();
        let repo = root.join("kubo");
        let cid = {
            let daemon = Daemon::start(&repo, true)?;
            let cid = crate::tests::local_add(&repo, "art.txt", b"artwork");
            let db = Store::open(&root.join("library.sqlite"))?;
            let mut lib = db.load()?;
            let work = Work {
                fingerprint: cid.clone(),
                paths: vec![cid.clone()],
                ..Default::default()
            };
            lib.add(vec![work], None, Default::default());
            db.save_pin(&lib, &daemon.node.stat(&cid)?)?;
            let mut worker = Engine {
                db,
                local: daemon.node.clone(),
                snap: Default::default(),
                revision: Default::default(),
            };
            let dir = root.join("updates");
            fs::create_dir(&dir)?;
            let revision = worker.revision.clone();
            worker.reconcile(&lib, 0, |snap| {
                if snap.pending == cid {
                    runtime::write_checkpoint(&dir, lib.tag.clone(), &daemon.node).unwrap();
                    // Interrupt at the same cancellation boundary as State::stop.
                    revision.store(u64::MAX, Ordering::Release);
                }
            })?;
            assert_eq!(worker.snap.pending, cid);
            assert!(!daemon.node.pins()?.contains_key(&cid));
            cid
        };

        let (db, lib, daemon) = preflight(root, true)?;
        let mut worker = Engine {
            db,
            local: daemon.node.clone(),
            snap: Default::default(),
            revision: Default::default(),
        };
        worker.reconcile(&lib, 0, |_| {})?;
        assert_eq!(daemon.node.pins()?[&cid], lib.tag);
        Ok(())
    }

    #[test]
    #[ignore = "uses the bundled offline Kubo"]
    fn replacement_requires_the_same_library_and_local_peer() -> anyhow::Result<()> {
        let home = tempfile::tempdir()?;
        let root = home.path();
        let lib = Store::open(&root.join("library.sqlite"))?.load()?;
        let peer = Daemon::start(&root.join("kubo"), true)?.node.id()?;
        fs::create_dir(root.join("updates"))?;
        let checkpoint = |tag: &str, peer: &str| -> anyhow::Result<()> {
            let value = Checkpoint {
                tag: tag.into(),
                peer: peer.into(),
            };
            fs::write(
                root.join("updates/restart.json"),
                serde_json::to_vec(&value)?,
            )?;
            Ok(())
        };
        checkpoint("different", &peer)?;
        assert!(preflight(root, true).is_err());
        checkpoint(&lib.tag, "different")?;
        assert!(preflight(root, true).is_err());
        checkpoint(&lib.tag, &peer)?;
        let (_, reopened, daemon) = preflight(root, true)?;
        assert_eq!(reopened.tag, lib.tag);
        assert_eq!(daemon.node.id()?, peer);
        Ok(())
    }
}
