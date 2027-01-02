use super::*;

const RECENT_SECONDS: i64 = 5 * 60;
// Keep a few alternatives in case a cover can't be decoded.
const PREVIEW_LIMIT: usize = 10;

#[derive(Clone, Debug)]
pub struct InitialSync {
    pub title: String,
    pub background: bool,
    pub stage: SyncStage,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SyncStage {
    Finding,
    Reading { done: usize, total: usize },
    Ready { collections: usize, artworks: usize },
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Smart,
    CheckNow,
    Force,
}

fn removed(lib: &Library, key: &str) -> bool {
    key.split_once(':')
        .is_some_and(|(address, _)| lib.removed.contains_key(address))
}

pub(super) fn reusable(lib: &Library) -> HashMap<String, bool> {
    // Match the gallery's latest version. A newer broken entry must not be
    // hidden by an earlier successful one.
    let mut saved = HashMap::new();
    for entry in &lib.items {
        let w = &entry.work;
        let Some(token) = &w.token else { continue };
        if !w.fingerprint.is_empty() && !w.media().is_empty() && w.issue.is_empty() {
            saved.insert(w.key(), token.multi);
        } else {
            saved.remove(&w.key());
        }
    }
    saved
}

fn fresh(lib: &Library, address: &str, saved: &HashMap<String, bool>, now: i64) -> bool {
    lib.account_checks.get(address).is_some_and(|check| {
        check.checked_at > 0 && (0..RECENT_SECONDS).contains(&now.saturating_sub(check.checked_at))
    }) && lib.accounts.get(address).is_some_and(|keys| {
        keys.iter()
            .all(|k| removed(lib, k) || saved.contains_key(k))
    })
}

fn needs_metadata(
    t: &TokenId,
    saved: &HashMap<String, bool>,
    previous: &AccountCheck,
    indexed: &HashMap<String, String>,
) -> bool {
    let key = format!("{}:{}", t.contract, t.id);
    saved.get(&key) != Some(&t.multi)
        || previous
            .uri_hashes
            .get(&key)
            .zip(indexed.get(&key))
            .is_some_and(|(old, new)| old != new)
}

impl State {
    pub fn initial_sync_visible(&self) -> bool {
        self.initial_sync
            .as_ref()
            .is_some_and(|sync| !sync.background)
    }

    pub fn skip_initial_sync(&mut self) {
        if let Some(sync) = &mut self.initial_sync {
            if matches!(sync.stage, SyncStage::Ready { .. }) {
                self.clear_initial_sync();
            } else {
                sync.background = true;
            }
        }
    }

    pub fn show_initial_sync(&mut self) {
        if let Some(sync) = &mut self.initial_sync {
            sync.background = false;
        }
    }

    pub(super) fn clear_initial_sync(&mut self) {
        self.initial_sync_id += 1;
        self.initial_sync = None;
        self.sync_previews.clear();
    }

    fn begin_account(&mut self, title: &str, refresh: bool) -> Arc<AtomicBool> {
        self.panel = Panel::None;
        self.notice.clear();
        self.progress = format!("Looking up {}…", crate::ui::short(title));
        self.importing = true;
        self.unsupported.clear();
        self.clear_initial_sync();
        if !refresh
            && self.lib.accounts.is_empty()
            && self.lib.sources.is_empty()
            && self.lib.items.is_empty()
            && self.lib.removed.is_empty()
            // The file cache includes Kubo’s hidden empty directory even on first launch.
            && self.snap.visible(&self.lib).is_empty()
        {
            // Choose the landing tab now. Once the user skips, leave their
            // navigation alone even if discovery finishes on another tab.
            self.query.clear();
            self.goto(Tab::Collections);
            self.initial_sync = Some(InitialSync {
                title: title.into(),
                background: false,
                stage: SyncStage::Finding,
            });
        }
        let stop = Arc::new(AtomicBool::new(false));
        self.scan = Some(stop.clone());
        stop
    }

    fn account_found(&mut self, addr: String, refresh: bool, total: usize) {
        if let Some(sync) = &mut self.initial_sync {
            if total > 0 {
                sync.stage = SyncStage::Reading { done: 0, total };
            }
            // A background lookup may finish while another tab or dialog is open.
            // Selecting the first account must not reset that navigation or search.
            self.lib.active_account = addr;
            self.input.clear();
            self.save();
            self.load_thumbs();
        } else if !refresh || self.lib.active_account != addr {
            self.select_account(addr);
            self.input.clear();
        } else {
            self.persist(total > 0);
            self.load_thumbs();
        }
    }

    fn account_batch(&mut self, batch: Vec<Work>, done: usize, total: usize, reused: usize) {
        self.progress = format!("Reused {reused} · Fetching {done} of {total}");
        let mut candidates = Vec::new();
        if let Some(sync) = &mut self.initial_sync {
            sync.stage = SyncStage::Reading { done, total };
            if self.sync_previews.len() < PREVIEW_LIMIT {
                candidates.extend(
                    batch
                        .iter()
                        .filter(|w| {
                            w.spam.is_empty() && w.issue.is_empty() && !w.preview().is_empty()
                        })
                        .map(|w| w.preview().to_owned()),
                );
            }
        }
        self.merge_batch(batch);
        // Only use thumbnails the library already requested. The loader must
        // never contact an extra artwork host, even while running in the background.
        for key in candidates {
            if self.initial_sync.is_none() || self.sync_previews.len() >= PREVIEW_LIMIT {
                break;
            }
            if (self.images.contains_key(&key)
                || self.waiting.contains(&key)
                || self.data.contains_key(&key))
                && !self.sync_previews.contains(&key)
            {
                self.sync_previews.push(key);
            }
        }
    }

    fn finish_account(&mut self, result: Result<String>) {
        self.importing = false;
        self.scan = None;
        self.progress.clear();
        self.refresh_pending_player();
        let notice = result.unwrap_or_else(|e| format!("{e:#}"));
        if self.initial_sync.is_some() && self.panel == Panel::Settings && !notice.is_empty() {
            self.sync_notice = notice;
            self.clear_initial_sync();
            return;
        }
        if self.notice.is_empty() || self.initial_sync.is_some() && !notice.is_empty() {
            self.notice = notice;
        }
        // Empty accounts, missing artwork and failures have a notice of their own.
        let Some(sync) = self.initial_sync.as_mut() else {
            return;
        };
        if sync.background || !self.notice.is_empty() || self.lib.items.is_empty() {
            self.clear_initial_sync();
            return;
        }
        let collections = self
            .lib
            .items
            .iter()
            .map(|e| e.work.contract())
            .collect::<HashSet<_>>();
        sync.stage = SyncStage::Ready {
            collections: collections.len(),
            artworks: self.lib.items.len(),
        };
        let id = self.initial_sync_id;
        let h = self.h.clone();
        if rune::task::spawn_after(
            "initial-sync-ready",
            Duration::from_millis(1200),
            move || {
                h.update_if(move |s, _| {
                    if s.initial_sync_id != id {
                        return false;
                    }
                    s.clear_initial_sync();
                    true
                });
            },
        )
        .is_err()
        {
            self.clear_initial_sync();
        }
    }

    pub fn active_source(&self) -> Option<&Source> {
        self.lib
            .sources
            .iter()
            .find(|src| src.account && src.address == self.lib.active_account)
    }

    pub fn refresh_count(&self) -> usize {
        self.lib
            .accounts
            .get(&self.lib.active_account)
            .map_or(0, |keys| {
                keys.iter().filter(|k| !removed(&self.lib, k)).count()
            })
    }

    pub fn import_account(&mut self) {
        self.field_error = None;
        let input = self.input.text.trim().to_owned();
        if !chain::address(&input) && !input.to_ascii_lowercase().ends_with(".eth") {
            self.field_error = Some((
                if self.panel == Panel::Account {
                    "address"
                } else {
                    "owner"
                },
                "Enter an Ethereum address or an ENS name ending in .eth.".into(),
            ));
            return;
        }
        self.fetch_account(input, None, Mode::CheckNow);
    }

    pub fn refresh(&mut self, source: Source) {
        if source.account {
            self.fetch_account(source.title, Some(source.address), Mode::Smart)
        } else if self.scan.is_some() {
            self.notice = "Finish or stop the current scan first.".into();
        } else {
            self.refresh_pins(source);
        }
    }

    pub fn refresh_now(&mut self, force: bool) {
        if let Some(source) = self.active_source().cloned() {
            self.fetch_account(
                source.title,
                Some(source.address),
                if force { Mode::Force } else { Mode::CheckNow },
            )
        }
    }

    fn fetch_account(&mut self, title: String, address: Option<String>, mode: Mode) {
        if self.scan.is_some() {
            self.notice = "Finish or stop the current scan first.".into();
            return;
        }
        let saved = if mode == Mode::Force {
            HashMap::new()
        } else {
            reusable(&self.lib)
        };
        if mode == Mode::Smart
            && let Some(addr) = &address
            && fresh(&self.lib, addr, &saved, jiff::Timestamp::now().as_second())
        {
            if self.lib.active_account != *addr {
                self.select_account(addr.clone());
            }
            self.panel = Panel::None;
            self.notice = "Checked less than 5 minutes ago. Choose Refresh options → Check now for a live update.".into();
            return;
        }
        let Some(node) = self.node.clone() else {
            self.notice = "Wait for the local IPFS node to start, then try again.".into();
            return;
        };
        let refresh = address.is_some();
        let stop = self.begin_account(&title, refresh);
        let h = self.h.clone();
        let c = self.chain();
        let excluded = self.lib.removed.clone();
        let previous = address
            .as_ref()
            .and_then(|a| self.lib.account_checks.get(a))
            .cloned()
            .unwrap_or_default();
        thread::spawn(move || {
            let report = |msg: String| {
                let cancel = stop.clone();
                h.update(move |s, _| {
                    if !cancel.load(Ordering::Acquire) {
                        s.progress = msg
                    }
                });
            };
            let result = (|| -> Result<String> {
                c.mainnet()?;
                let address = match address {
                    Some(v) => v,
                    None => c.resolve(&title)?,
                };
                let (mut tokens, notes) = c.discover(&address, true, false, report)?;
                chain::check(&stop)?;
                // Always reconcile the complete ownership set, even on a cache hit.
                let owned: BTreeSet<_> = tokens
                    .iter()
                    .map(|t| format!("{}:{}", t.contract, t.id))
                    .collect();
                tokens.retain(|t| !excluded.contains_key(&t.contract));
                let count = tokens.len();
                let mut hashes = c.indexed_uri_hashes();
                // A log-based discovery may have no URI hints this time.
                for (key, old) in &previous.uri_hashes {
                    if owned.contains(key) && !hashes.contains_key(key) {
                        hashes.insert(key.clone(), old.clone());
                    }
                }
                tokens.retain(|t| needs_metadata(t, &saved, &previous, &hashes));
                let total = tokens.len();
                let reused = count - total;
                let groups = if total == 0 {
                    HashMap::new()
                } else {
                    report(format!("Reused {reused} · Reading collection names…"));
                    c.collection_names(&tokens)?
                };
                let cards: Vec<_> = tokens
                    .iter()
                    .map(|t| Work::pending(t, groups.get(&t.contract).unwrap_or(&t.contract)))
                    .collect();
                let source = Source {
                    address: address.clone(),
                    title,
                    account: true,
                    multi: false,
                };
                let complete = (total == 0).then(|| AccountCheck {
                    checked_at: jiff::Timestamp::now().as_second(),
                    uri_hashes: std::mem::take(&mut hashes),
                });
                let cancel = stop.clone();
                h.update(move |s, _| {
                    if cancel.load(Ordering::Acquire) {
                        return;
                    }
                    let addr = source.address.clone();
                    // A cancelled or failed metadata pass must not suppress the next check.
                    if let Some(check) = complete {
                        s.lib.account_checks.insert(addr.clone(), check);
                    } else if let Some(check) = s.lib.account_checks.get_mut(&addr) {
                        check.checked_at = 0;
                    }
                    s.lib.add(cards, Some(source), owned);
                    s.account_found(addr, refresh, total);
                });
                let missing = if total == 0 {
                    0
                } else {
                    report(format!("Reused {reused} · Fetching 0 of {total}"));
                    c.portfolio(&node, &tokens, &groups, |batch, done| {
                        for work in &batch {
                            if work.media().is_empty() {
                                // Retain the last good hint so a failed update is retried.
                                let key = work.key();
                                if let Some(old) = previous.uri_hashes.get(&key) {
                                    hashes.insert(key, old.clone());
                                } else {
                                    hashes.remove(&key);
                                }
                            }
                        }
                        let cancel = stop.clone();
                        h.update(move |s, _| {
                            if cancel.load(Ordering::Acquire) {
                                return;
                            }
                            s.account_batch(batch, done, total, reused);
                        });
                    })?
                };
                chain::check(&stop)?;
                if total > 0 {
                    let cancel = stop.clone();
                    h.update(move |s, _| {
                        if cancel.load(Ordering::Acquire) {
                            return;
                        }
                        s.lib.account_checks.insert(
                            address,
                            AccountCheck {
                                checked_at: if missing == 0 {
                                    jiff::Timestamp::now().as_second()
                                } else {
                                    0
                                },
                                uri_hashes: hashes,
                            },
                        );
                        s.persist(false);
                    });
                }
                Ok(if missing > 0 {
                    format!(
                        "Reused {reused} · {missing} of {total} requests returned no media. Refresh to retry."
                    )
                } else if count == 0 {
                    format!("No artwork to display. {notes}")
                } else if refresh {
                    format!("Ownership checked · Reused {reused} · Fetched {total}")
                } else {
                    String::new()
                })
            })();
            h.update(move |s, _| {
                if stop.load(Ordering::Acquire) {
                    return;
                }
                s.finish_account(result);
            });
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn account() -> Library {
        let mut lib = Library::default();
        let token = TokenId {
            contract: "art".into(),
            id: "1".into(),
            multi: false,
        };
        let work = Work {
            token: Some(token),
            fingerprint: "ok".into(),
            image: "https://example.com/image.png".into(),
            ..Default::default()
        };
        let source = Source {
            title: "test.eth".into(),
            address: "owner".into(),
            account: true,
            multi: false,
        };
        lib.active_account = source.address.clone();
        lib.add(vec![work], Some(source), BTreeSet::from(["art:1".into()]));
        lib.account_checks.insert(
            "owner".into(),
            AccountCheck {
                checked_at: 1000,
                uri_hashes: HashMap::from([("art:1".into(), "old".into())]),
            },
        );
        lib
    }

    fn empty_profile() -> rune::Runtime<State> {
        let db = Store::open(std::path::Path::new(":memory:")).unwrap();
        let lib = db.load().unwrap();
        crate::tests::library_ui(db, lib)
    }

    #[test]
    fn initial_sync_only_starts_for_an_accepted_first_import() {
        let mut rt = empty_profile();
        rt.update(|s, _| {
            s.input = TextEdit::new("bad");
            s.import_account();
            assert!(s.field_error.is_some() && s.initial_sync.is_none());
            s.input = TextEdit::new("test.eth");
            s.import_account();
            assert!(s.notice.contains("IPFS node") && s.initial_sync.is_none());
            s.begin_account("test.eth", true);
            assert!(s.initial_sync.is_none());
            s.cancel_scan();
            s.snap
                .pins
                .push([("existing".into(), String::new())].into());
            s.begin_account("test.eth", false);
            assert!(s.initial_sync.is_none());
            s.cancel_scan();
            s.snap.pins.clear();
            s.lib = account();
            s.begin_account("another.eth", false);
            assert!(s.initial_sync.is_none());
        });
    }

    #[test]
    fn initial_sync_starts_after_kubo_caches_its_empty_directory() {
        let mut rt = empty_profile();
        rt.update(|s, _| {
            let cid = "QmUNLLsPACCz1vLxQVkXqqLX5R1X345qqfHbsf67hvA3Nn";
            s.snap.pins.push([(cid.into(), String::new())].into());
            s.snap.files.insert(
                cid.into(),
                File {
                    cid: cid.into(),
                    name: cid.into(),
                    size: 0,
                    dir: true,
                    mime: None,
                },
            );
            s.begin_account("studio.eth", false);
            assert!(s.initial_sync_visible());
            s.cancel_scan();

            s.snap.pins[0].insert(cid.into(), "My folder".into());
            s.begin_account("studio.eth", false);
            assert!(s.initial_sync.is_none());
            s.cancel_scan();
        });
    }

    #[test]
    fn initial_sync_keeps_navigation_and_reuses_previews_without_extra_requests() {
        let mut rt = empty_profile();
        rt.update(|s, _| {
            let stop = s.begin_account("test.eth", false);
            assert_eq!(s.initial_sync.as_ref().unwrap().stage, SyncStage::Finding);
            s.skip_initial_sync();
            s.goto(Tab::Activity);
            s.query = TextEdit::new("keep");
            s.panel = Panel::Search;
            s.account_found("owner".into(), false, 16);
            assert!(s.tab == Tab::Activity && s.panel == Panel::Search);
            assert_eq!(s.query.text, "keep");
            assert_eq!(s.lib.active_account, "owner");
            let (send, receive) = mpsc::channel();
            s.thumbnails = Some(send);
            s.node = Some(Node::local(String::new()));
            let work = |i: usize| Work {
                image: format!("image-{i}"),
                fingerprint: i.to_string(),
                ..Default::default()
            };
            let mut spam = work(0);
            spam.spam = "spam".into();
            for i in 0..15 {
                if i != 2 {
                    s.waiting.insert(format!("image-{i}"));
                }
            }
            s.account_batch(vec![spam, work(1), work(1), work(2)], 4, 16, 0);
            assert_eq!(s.sync_previews, ["image-1"]);
            s.show_initial_sync();
            assert_eq!(
                s.initial_sync.as_ref().unwrap().stage,
                SyncStage::Reading { done: 4, total: 16 }
            );
            s.skip_initial_sync();
            s.account_batch((3..15).map(work).collect(), 16, 16, 0);
            assert_eq!(s.sync_previews.len(), 10);
            assert_eq!(s.sync_previews[0], "image-1");
            assert!(receive.try_recv().is_err());
            assert!(!stop.load(Ordering::Acquire));
            s.finish_account(Ok(String::new()));
            assert!(s.initial_sync.is_none() && s.sync_previews.is_empty());
            assert!(!s.importing && s.scan.is_none() && s.tab == Tab::Activity);
        });
    }

    #[test]
    fn initial_sync_shows_the_collection_cover_when_its_thumbnail_arrives() {
        let mut rt = empty_profile();
        let (send, receive) = mpsc::channel();
        rt.update(|s, _| {
            s.setup(Arc::new(|| {}));
            s.thumbnails = Some(send);
            s.node = Some(Node::local(String::new()));
            s.begin_account("test.eth", false);
            s.lib = account();
            let card = &mut s.lib.items[0].work;
            let pending = Work::pending(card.token.as_ref().unwrap(), "Art");
            let work = std::mem::replace(card, pending);
            s.account_found("owner".into(), false, 1);
            s.account_batch(vec![work], 1, 1, 0);
        });
        rt.frame(0.);
        let key = receive.try_recv().unwrap().key;
        assert!(rt.presented("sync-art-mark").is_some());
        assert!(rt.presented("sync-art-front-image-0").is_none());
        rt.update(|s, _| {
            assert!(s.waiting.remove(&key));
            let svg = include_bytes!("../../assets/icons/images.svg");
            s.data.insert(
                key.clone(),
                crate::thumbnail::Preview::Encoded(svg.to_vec()),
            );
            s.decode();
        });
        rt.state.images[&key].image.wait().unwrap();
        rt.frame(0.);
        rt.frame(1.);
        assert!(rt.presented("sync-art-front-image-0").unwrap().1 > 0.);
        assert!(rt.presented("sync-art-mark").is_none());
    }

    #[test]
    fn initial_sync_only_uses_regular_collection_covers_and_keeps_partial_failure_notices() {
        let mut rt = empty_profile();
        rt.update(|s, _| {
            let (send, receive) = mpsc::channel();
            s.thumbnails = Some(send);
            s.node = Some(Node::local(String::new()));
            let stop = s.begin_account("test.eth", false);
            let first = account().items.remove(0).work;
            let mut cover = first.clone();
            cover.token.as_mut().unwrap().id = "2".into();
            cover.image = "https://example.com/cover.png".into();
            s.account_batch(vec![first, cover.clone()], 2, 3, 0);
            assert_eq!(receive.try_recv().unwrap().key, cover.image);
            assert!(receive.try_recv().is_err());
            assert_eq!(s.sync_previews, [cover.image]);
            s.finish_account(Ok("1 of 3 requests returned no media.".into()));
            assert!(s.initial_sync.is_none() && s.sync_previews.is_empty());
            assert!(s.notice.contains("no media") && !stop.load(Ordering::Acquire));
        });
    }

    #[test]
    fn rpc_settings_preserve_an_active_import_and_its_failure_notice() {
        for save in [false, true] {
            let mut rt = empty_profile();
            rt.update(|s, tx| {
                s.headless = false;
                s.lib.settings.rpc.clear();
                s.key_value = "previous".into();
                s.input = TextEdit::new("test.eth");
                let stop = s.begin_account("test.eth", false);
                s.show_rpc_settings(tx);
                s.rpc = TextEdit::new("http://localhost:8545").secure();
                s.api = TextEdit::new("draft").secure();
                crate::key(s, &rune::KeyEvent::from(rune::Key::Command(',')), tx);
                assert!(s.focus_rpc && s.api.text == "draft");

                s.db.0.execute_batch("PRAGMA query_only=ON").unwrap();
                s.settings();
                assert_eq!(s.panel, Panel::Settings);
                assert!(!s.notice.is_empty() && s.lib.settings.rpc.is_empty());
                assert_eq!(s.key_value, "previous");
                assert!(s.initial_sync_visible() && !stop.load(Ordering::Acquire));

                s.finish_account(Err(anyhow::anyhow!("Lookup failed")));
                assert!(s.initial_sync.is_none() && s.panel == Panel::Settings);
                s.db.0.execute_batch("PRAGMA query_only=OFF").unwrap();
                if save {
                    s.settings();
                } else {
                    s.back();
                }
                assert!(!s.focus_rpc && s.panel == Panel::None);
                assert_eq!(s.input.text, "test.eth");
                assert_eq!(s.notice, "Lookup failed");
                assert_eq!(s.key_value, if save { "draft" } else { "previous" });
            });
        }
    }

    #[test]
    fn initial_sync_preserves_notices_and_rolls_back_unsaved_cards() {
        let mut rt = empty_profile();
        rt.update(|s, _| {
            s.begin_account("test.eth", false);
            s.finish_account(Err(anyhow::anyhow!("Lookup failed")));
            assert!(s.initial_sync.is_none() && s.notice == "Lookup failed");
            s.begin_account("test.eth", false);
            s.finish_account(Ok("No artwork".into()));
            assert!(s.initial_sync.is_none() && s.notice == "No artwork");
            let stop = s.begin_account("test.eth", false);
            s.headless = false;
            s.db.0.execute_batch("PRAGMA query_only=ON").unwrap();
            s.lib = account();
            s.account_found("owner".into(), false, 1);
            assert!(stop.load(Ordering::Acquire));
            assert!(s.initial_sync.is_none() && !s.importing && !s.notice.is_empty());
            assert!(s.lib.items.is_empty() && s.lib.sources.is_empty());
        });
    }

    #[test]
    fn initial_sync_ready_expires_without_dismissing_a_new_lookup() {
        let mut newer = empty_profile();
        let mut current = empty_profile();
        for rt in [&mut newer, &mut current] {
            rt.update(|s, _| {
                s.begin_account("test.eth", false);
                s.lib = account();
                s.finish_account(Ok(String::new()));
                assert_eq!(
                    s.initial_sync.as_ref().unwrap().stage,
                    SyncStage::Ready {
                        collections: 1,
                        artworks: 1
                    }
                );
                assert!(s.initial_sync_visible() && !s.importing && s.scan.is_none());
            });
        }
        newer.update(|s, _| {
            s.skip_initial_sync();
            s.lib = Library::default();
            s.begin_account("new.eth", false);
        });
        let start = std::time::Instant::now();
        while current.state.initial_sync.is_some() && start.elapsed() < Duration::from_secs(5) {
            thread::sleep(Duration::from_millis(10));
            current.frame(0.);
            newer.frame(0.);
        }
        assert!(current.state.initial_sync.is_none());
        assert_eq!(newer.state.initial_sync.as_ref().unwrap().title, "new.eth");
    }

    #[test]
    fn refresh_cache_survives_restart_and_expires_per_account() {
        let db = Store::open(std::path::Path::new(":memory:")).unwrap();
        db.load().unwrap();
        db.save(&account()).unwrap();
        let mut lib = db.load().unwrap();
        let saved = reusable(&lib);
        assert!(fresh(&lib, "owner", &saved, 1299));
        assert!(!fresh(&lib, "owner", &saved, 1300));
        assert!(!fresh(&lib, "owner", &saved, 999));
        assert!(!fresh(&lib, "other", &saved, 1001));
        lib.remove_collection("art");
        assert!(fresh(&lib, "owner", &reusable(&lib), 1001));
        lib.removed.clear();
        assert!(!fresh(&lib, "owner", &reusable(&lib), 1001));
    }

    #[test]
    fn refresh_fetches_changes_and_reconciles_sales_without_erasing_art() {
        let mut lib = account();
        let saved = reusable(&lib);
        let mut t = lib.items[0].work.token.clone().unwrap();
        let prev = &lib.account_checks["owner"];
        let changed = HashMap::from([("art:1".into(), "new".into())]);
        assert!(!needs_metadata(&t, &saved, prev, &prev.uri_hashes));
        assert!(!needs_metadata(&t, &saved, prev, &HashMap::new()));
        assert!(needs_metadata(&t, &saved, prev, &changed));
        assert!(needs_metadata(&t, &HashMap::new(), prev, &prev.uri_hashes));
        t.multi = true;
        assert!(needs_metadata(&t, &saved, prev, &prev.uri_hashes));
        t.id = "2".into();
        assert!(needs_metadata(&t, &saved, prev, &prev.uri_hashes));
        lib.add(vec![], Some(lib.sources[0].clone()), BTreeSet::new());
        assert!(lib.accounts["owner"].is_empty());
        assert_eq!(lib.items.len(), 1);
        lib.items[0].work.issue = "Missing".into();
        assert!(reusable(&lib).is_empty());
    }

    #[test]
    fn account_refresh_opens_options_and_live_actions_bypass_cache() {
        let db = Store::open(std::path::Path::new(":memory:")).unwrap();
        let mut lib = account();
        lib.account_checks.get_mut("owner").unwrap().checked_at =
            jiff::Timestamp::now().as_second();
        let mut rt = crate::tests::library_ui(db, lib);
        rt.set_system_reduced_motion(true);
        for tab in [Tab::Collections, Tab::Gallery, Tab::Stats] {
            rt.update(move |s, _| s.goto(tab));
            rt.frame(0.);
            assert!(rt.presented("refresh-options").is_none());
            rt.click("refresh-account");
            assert_eq!(rt.state.panel, Panel::Refresh);
            assert!(rt.state.scan.is_none());
            rt.click("cancel");
            assert_eq!(rt.state.panel, Panel::None);
        }
        rt.click("sources");
        rt.click("refresh-0");
        assert!(rt.state.notice.starts_with("Checked less"));
        for action in ["check-now", "force-refresh"] {
            rt.click("refresh-account");
            rt.click(action);
            assert!(rt.state.notice.contains("IPFS node"));
            rt.click("cancel");
        }
    }
}
