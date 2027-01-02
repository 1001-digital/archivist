use super::*;

const DAY: i64 = 86400;

#[derive(Default)]
pub struct PinState {
    pub page: usize,
    pub supply: Option<String>,
    pub remove_id: Option<String>,
    pub running: Option<(String, Arc<AtomicBool>)>,
    pub progress: String,
    // Empty on process launch so every active contract catches up once.
    next: HashMap<String, i64>,
    requested: HashSet<String>,
    timer_pending: bool,
    pub(super) offline: bool,
}

impl PinState {
    pub fn cancel(&mut self) {
        if let Some((_, stop)) = self.running.take() {
            stop.store(true, Ordering::Release)
        }
        self.progress.clear();
    }
    pub fn running(&self, address: &str) -> bool {
        self.running.as_ref().is_some_and(|(a, _)| a == address)
    }
    pub fn reset(&mut self, address: &str) {
        if self.running(address) {
            self.cancel()
        }
        self.next.remove(address);
        self.requested.remove(address);
    }
    fn due(&self, lib: &Library, now: i64) -> Option<Source> {
        lib.sources
            .iter()
            .filter(|src| {
                !src.account
                    && lib
                        .manual
                        .get(&src.address)
                        .and_then(|p| p.sync.as_ref())
                        .is_some_and(|s| !s.paused)
                    && (self.requested.contains(&src.address)
                        || !self.offline && self.next.get(&src.address).is_none_or(|t| *t <= now))
            })
            .min_by_key(|src| {
                (
                    !self.requested.contains(&src.address),
                    self.next.get(&src.address).copied(),
                )
            })
            .cloned()
    }
}

impl State {
    pub fn refresh_pins(&mut self, source: Source) {
        let Some(pins) = self.lib.manual.get(&source.address) else {
            return;
        };
        if pins.sync.is_some() {
            self.retry_collection(&source.address);
            self.goto(Tab::Activity);
        } else if !pins.ids.is_empty() {
            let ids = pins.ids.iter().cloned().collect();
            self.scan_inner(source, ReviewRequest::Tokens { ids, input: None });
        }
    }

    pub fn manage_pins(&mut self, address: &str) {
        self.action_contract = address.to_owned();
        self.pins.page = 0;
        self.pins.remove_id = None;
        self.panel = Panel::ManagePins;
        self.load_thumbs();
    }

    pub fn confirm_sync(&mut self) {
        let Some(src) = self.scope.clone() else {
            return;
        };
        if src.account || self.lib.removed.contains_key(&src.address) {
            self.notice = "Allow this collection in Manage before syncing.".into();
            return;
        }
        let address = src.address.clone();
        let pins = self.lib.manual_for(&address);
        pins.sync.get_or_insert_with(Default::default).paused = false;
        self.lib.add(vec![], Some(src), BTreeSet::new());
        if self.persist(false) {
            if !self.pins.running(&address) {
                self.pins.requested.insert(address);
            }
            self.query.clear();
            self.goto(Tab::Activity);
            self.check_collections();
        }
    }

    pub fn pause_sync(&mut self, address: &str, paused: bool) {
        if let Some(sync) = self
            .lib
            .manual
            .get_mut(address)
            .and_then(|p| p.sync.as_mut())
        {
            sync.paused = paused;
            if self.persist(false) {
                self.pins.reset(address);
                if !paused {
                    self.pins.requested.insert(address.to_owned());
                }
                self.check_collections();
            }
        }
    }

    pub fn retry_collection(&mut self, address: &str) {
        if !self.pins.running(address) {
            self.pins.requested.insert(address.to_owned());
            self.retry();
            self.check_collections();
        }
    }

    pub fn unpin_source(&mut self) {
        let address = self.action_contract.clone();
        self.lib.unpin(&address, self.pins.remove_id.as_deref());
        if !self.persist(true) {
            return;
        }
        if self.pins.remove_id.take().is_none() {
            self.pins.reset(&address)
        }
        if let Some(d) = self.detached.take() {
            d.close()
        }
        self.pop_idx = None;
        self.remove_idx = None;
        self.goto(Tab::Collections);
        self.check_collections();
    }

    // The local Kubo worker can spend hours reconciling a large archive. Keep
    // daily checks independent of its progress and recheck wall time after sleep.
    fn schedule_collection_check(&mut self) {
        if self.headless
            || self.pins.timer_pending
            || self.pins.offline
            || !self
                .lib
                .manual
                .values()
                .any(|p| p.sync.as_ref().is_some_and(|s| !s.paused))
        {
            return;
        }
        let h = self.h.clone();
        self.pins.timer_pending =
            rune::task::spawn_after("collection-check", Duration::from_secs(60), move || {
                h.update_if(|s, _| {
                    s.pins.timer_pending = false;
                    s.check_collections();
                    s.pins.running.is_some()
                });
            })
            .is_ok();
    }

    pub fn check_collections(&mut self) {
        if self.pins.running.is_some() || self.revision.load(Ordering::Acquire) == u64::MAX {
            return;
        }
        let Some(node) = self.node.clone() else {
            return;
        };
        let now = jiff::Timestamp::now().as_second();
        let Some(src) = self.pins.due(&self.lib, now) else {
            self.schedule_collection_check();
            return;
        };
        self.run_collection(src, node, self.chain(), now);
    }

    fn collection_write_failed(&mut self, address: &str) {
        // persist() restored the last saved catalog. Ignore any queued callbacks
        // from the failed pass, including its completion timestamp.
        self.pins.cancel();
        if let Some(sync) = self
            .lib
            .manual
            .get_mut(address)
            .and_then(|p| p.sync.as_mut())
        {
            sync.error = format!("Could not save this scan. {}", self.notice);
        }
        self.check_collections();
    }

    fn prepare_collection(
        &mut self,
        src: &Source,
        tokens: Vec<TokenId>,
        notes: &str,
    ) -> Option<Vec<TokenId>> {
        if !chain::unnamed(&src.address, &src.title)
            && let Some(saved) = self
                .lib
                .sources
                .iter_mut()
                .find(|s| !s.account && s.address == src.address)
            && chain::unnamed(&saved.address, &saved.title)
        {
            saved.title.clone_from(&src.title);
            for entry in &mut self.lib.items {
                if entry.work.contract() == src.address
                    && chain::unnamed(&src.address, &entry.work.collection)
                {
                    entry.work.collection.clone_from(&src.title);
                }
            }
        }
        let sync = self.lib.manual.get_mut(&src.address)?.sync.as_mut()?;
        self.pins.progress = format!("{} discovered · {notes}", tokens.len());
        let before = sync.discovered.len();
        sync.discovered.extend(tokens.into_iter().map(|t| t.id));
        // Reconcile against the current catalog, not a snapshot taken before
        // discovery. Retry unfinished work even if a later index omits an ID.
        let mut saved = HashSet::new();
        for entry in &self.lib.items {
            let w = &entry.work;
            let Some(t) = &w.token else { continue };
            if t.contract != src.address {
                continue;
            }
            if t.multi == src.multi
                && !w.fingerprint.is_empty()
                && !w.media().is_empty()
                && w.issue.is_empty()
            {
                saved.insert(t.id.as_str());
            } else {
                saved.remove(t.id.as_str());
            }
        }
        let missing: Vec<_> = sync
            .discovered
            .iter()
            .filter(|id| !saved.contains(id.as_str()))
            .map(|id| TokenId {
                contract: src.address.clone(),
                id: id.clone(),
                multi: src.multi,
            })
            .collect();
        if sync.discovered.len() != before || !missing.is_empty() {
            let cards = missing
                .iter()
                .map(|t| Work::pending(t, &src.title))
                .collect();
            self.lib.add(cards, None, Default::default());
            if !self.persist(false) {
                self.collection_write_failed(&src.address);
                return None;
            }
        }
        Some(missing)
    }

    fn collection_batch(&mut self, address: &str, mut batch: Vec<Work>, done: usize, total: usize) {
        let Some(sync) = self.lib.manual.get(address).and_then(|p| p.sync.as_ref()) else {
            return;
        };
        // A user may remove an artwork version while its metadata is in flight.
        batch.retain(|w| {
            w.token
                .as_ref()
                .is_some_and(|t| sync.discovered.contains(&t.id))
        });
        self.pins.progress = format!("Reading artwork {done} of {total}");
        if !batch.is_empty() && !self.merge_batch(batch) {
            self.collection_write_failed(address);
        }
    }

    pub(crate) fn run_collection(&mut self, mut src: Source, node: Node, mut c: Chain, now: i64) {
        let address = src.address.clone();
        let stop = Arc::new(AtomicBool::new(false));
        c.stop = stop.clone();
        self.pins.running = Some((address.clone(), stop.clone()));
        self.pins.progress = "Finding works…".into();
        self.pins.requested.remove(&address);
        self.pins.next.insert(address.clone(), now + DAY);
        let h = self.h.clone();
        thread::spawn(move || {
            let report = |msg: String| {
                let cancelled = stop.clone();
                h.update(move |s, _| {
                    if !cancelled.load(Ordering::Acquire) {
                        s.pins.progress = msg
                    }
                });
            };
            let result = (|| -> Result<String> {
                c.mainnet()?;
                let (tokens, notes) = c.discover(&address, false, src.multi, report)?;
                chain::check(&stop)?;
                ensure!(
                    tokens.iter().all(|t| t.contract == address),
                    "Unexpected contract in collection scan"
                );
                if chain::unnamed(&address, &src.title)
                    && let Some(name) = c.collection_name(&address)?
                {
                    src.title = name;
                }
                let (send, recv) = mpsc::channel();
                let cancelled = stop.clone();
                let coverage = notes.clone();
                let title = src.title.clone();
                h.update(move |s, _| {
                    if !cancelled.load(Ordering::Acquire)
                        && let Some(missing) = s.prepare_collection(&src, tokens, &coverage)
                    {
                        let _ = send.send(missing);
                    }
                });
                let missing = recv
                    .recv()
                    .map_err(|_| anyhow::anyhow!("Collection scan cancelled"))?;
                let total = missing.len();
                if total > 0 {
                    let names = HashMap::from([(address.clone(), title)]);
                    let publish = |batch, done| {
                        let cancelled = stop.clone();
                        let addr = address.clone();
                        h.update(move |s, _| {
                            if !cancelled.load(Ordering::Acquire) {
                                s.collection_batch(&addr, batch, done, total);
                            }
                        });
                    };
                    // Each save rewrites the catalog and restarts Kubo reconciliation.
                    // Publish the first work immediately, then coalesce fast batches.
                    let mut pending = Vec::new();
                    let mut completed = 0;
                    let mut last = std::time::Instant::now();
                    let result = c.portfolio(&node, &missing, &names, |batch, done| {
                        completed = done;
                        pending.extend(batch);
                        if done == 1
                            || pending.len() >= 256
                            || last.elapsed() >= Duration::from_secs(1)
                        {
                            publish(std::mem::take(&mut pending), done);
                            last = std::time::Instant::now();
                        }
                    });
                    if !pending.is_empty() {
                        publish(pending, completed)
                    }
                    result?;
                }
                Ok(notes)
            })();
            h.update(move |s, _| {
                if stop.load(Ordering::Acquire) {
                    return;
                }
                s.pins.running = None;
                s.pins.progress.clear();
                if let Some(sync) = s.lib.manual.get_mut(&address).and_then(|p| p.sync.as_mut()) {
                    match result {
                        Ok(notes) => {
                            sync.coverage = notes;
                            sync.checked_at = jiff::Timestamp::now().as_second();
                            sync.error.clear()
                        }
                        Err(e) => sync.error = format!("{e:#}"),
                    }
                    if !s.persist(false) {
                        s.collection_write_failed(&address);
                        return;
                    }
                }
                s.check_collections();
            });
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn source(address: &str) -> Source {
        Source {
            address: address.into(),
            title: address.into(),
            account: false,
            multi: false,
        }
    }

    #[test]
    fn only_active_collections_run_on_launch_and_after_a_day() {
        let mut lib = Library::default();
        for address in ["tokens", "paused", "live"] {
            lib.sources.push(source(address));
            let pins = lib.manual.entry(address.into()).or_default();
            if address != "tokens" {
                pins.sync = Some(CollectionSync {
                    paused: address == "paused",
                    checked_at: 123,
                    ..Default::default()
                });
            }
        }
        let mut queue = PinState::default();
        assert_eq!(queue.due(&lib, 124).unwrap().address, "live");
        queue.next.insert("live".into(), 124 + DAY);
        assert!(queue.due(&lib, 123 + DAY).is_none());
        assert_eq!(queue.due(&lib, 124 + DAY).unwrap().address, "live");
        assert!(PinState::default().due(&lib, 130).is_some());
        let stop = Arc::new(AtomicBool::new(false));
        queue.running = Some(("live".into(), stop.clone()));
        queue.reset("live");
        assert!(stop.load(Ordering::Acquire));
        assert!(queue.due(&lib, 125).is_some());
    }

    #[test]
    fn offline_requests_wait_for_the_node_without_starting_other_contracts() {
        profile().update(|s, _| {
            s.pins.offline = true;
            s.scope = Some(source("new"));
            s.confirm_sync();
            assert!(s.pins.running.is_none());
            assert_eq!(s.pins.due(&s.lib, 1).unwrap().address, "new");
            s.pause_sync("new", true);
            assert!(s.pins.due(&s.lib, 1).is_none());
            s.pause_sync("new", false);
            assert_eq!(s.pins.due(&s.lib, 1).unwrap().address, "new");
        });
    }

    #[test]
    fn newly_confirmed_and_overdue_collections_cannot_be_starved_by_slow_scans() {
        let mut lib = Library::default();
        for address in ["long", "overdue", "new"] {
            lib.sources.push(source(address));
            lib.manual_for(address).sync = Some(CollectionSync::default());
        }
        let mut queue = PinState::default();
        queue.next.insert("long".into(), 2 * DAY);
        queue.next.insert("overdue".into(), DAY);
        assert_eq!(queue.due(&lib, 3 * DAY).unwrap().address, "new");
        queue.next.insert("new".into(), 4 * DAY);
        assert_eq!(queue.due(&lib, 3 * DAY).unwrap().address, "overdue");
    }

    fn profile() -> rune::Runtime<State> {
        let db = Store::open(std::path::Path::new(":memory:")).unwrap();
        let mut lib = db.load().unwrap();
        lib.sources.push(source("art"));
        lib.manual_for("art").sync = Some(CollectionSync {
            checked_at: 10,
            ..Default::default()
        });
        db.save(&lib).unwrap();
        crate::tests::library_ui(db, lib)
    }

    fn token(id: &str) -> TokenId {
        TokenId {
            contract: "art".into(),
            id: id.into(),
            multi: false,
        }
    }

    #[test]
    fn incomplete_discovery_retries_unresolved_ids_without_resurrecting_removed_versions() {
        profile().update(|s, _| {
            let src = source("art");
            let first = token("1");
            let second = token("2");
            let jobs = s
                .prepare_collection(&src, vec![first.clone(), second.clone()], "initial")
                .unwrap();
            assert_eq!(jobs.len(), 2);
            let work = Work {
                token: Some(first),
                fingerprint: "saved".into(),
                image: "https://example.org/a".into(),
                ..Default::default()
            };
            s.collection_batch("art", vec![work], 1, 2);
            let jobs = s
                .prepare_collection(&src, vec![token("3")], "partial")
                .unwrap();
            assert_eq!(jobs, vec![second.clone(), token("3")]);
            s.lib.remove_version(1);
            s.collection_batch("art", vec![Work::pending(&second, "art")], 2, 2);
            assert_eq!(s.lib.items.len(), 2);
            assert_eq!(s.lib.items[1].work.key(), "art:3");
        });
    }

    #[test]
    fn sync_upgrades_only_placeholder_collection_names() {
        profile().update(|s, _| {
            let mut src = source("art");
            src.title = "Opepen".into();
            let tokens = vec![token("1"), token("2")];
            s.lib.add(
                vec![
                    Work::pending(&tokens[0], "art"),
                    Work::pending(&tokens[1], "Known"),
                ],
                None,
                Default::default(),
            );
            s.prepare_collection(&src, tokens, "test").unwrap();
            assert_eq!(s.lib.sources[0].title, "Opepen");
            assert_eq!(s.lib.items[0].work.collection, "Opepen");
            assert_eq!(s.lib.items[1].work.collection, "Known");
        });
    }

    #[test]
    fn failed_unpin_keeps_confirmation_and_active_sync() {
        profile().update(|s, _| {
            s.headless = false;
            s.action_contract = "art".into();
            s.panel = Panel::Unpin;
            let stop = Arc::new(AtomicBool::new(false));
            s.pins.running = Some(("art".into(), stop.clone()));
            s.db.0.execute_batch("PRAGMA query_only=ON").unwrap();
            s.unpin_source();
            assert_eq!(s.panel, Panel::Unpin);
            assert!(!s.notice.is_empty() && s.pins.running("art"));
            assert!(!stop.load(Ordering::Acquire));
            assert!(s.lib.manual["art"].sync.is_some());
        });
    }

    #[test]
    fn failed_collection_writes_stop_the_scan_and_preserve_last_success() {
        for during_metadata in [false, true] {
            profile().update(|s, _| {
                s.headless = false;
                let stop = Arc::new(AtomicBool::new(false));
                s.pins.running = Some(("art".into(), stop.clone()));
                let src = source("art");
                if during_metadata {
                    s.prepare_collection(&src, vec![token("1")], "available")
                        .unwrap();
                }
                s.db.0.execute_batch("PRAGMA query_only=ON").unwrap();
                if during_metadata {
                    let work = Work {
                        token: Some(token("1")),
                        fingerprint: "unsaved".into(),
                        ..Default::default()
                    };
                    s.collection_batch("art", vec![work], 1, 1);
                } else {
                    assert!(
                        s.prepare_collection(&src, vec![token("1")], "available")
                            .is_none()
                    );
                }
                let sync = s.lib.manual["art"].sync.as_ref().unwrap();
                assert!(stop.load(Ordering::Acquire) && s.pins.running.is_none());
                assert_eq!(sync.checked_at, 10);
                assert!(sync.error.contains("Could not save"));
                assert_eq!(s.lib.items.len(), usize::from(during_metadata));
                assert!(s.lib.items.iter().all(|e| e.work.fingerprint.is_empty()));
            });
        }
    }

    #[test]
    fn legacy_imports_keep_their_ids_and_dont_subscribe() {
        let db = Store::open(std::path::Path::new(":memory:")).unwrap();
        let mut lib = db.load().unwrap();
        lib.add(
            vec![Work::pending(
                &TokenId {
                    contract: "c".into(),
                    id: "7".into(),
                    multi: true,
                },
                "Art",
            )],
            Some(source("c")),
            BTreeSet::new(),
        );
        db.save(&lib).unwrap();
        let mut lib = db.load().unwrap();
        assert_eq!(lib.manual["c"].ids, BTreeSet::from(["7".into()]));
        assert!(PinState::default().due(&lib, 0).is_none());
        lib.manual.get_mut("c").unwrap().sync = Some(CollectionSync {
            paused: true,
            discovered: BTreeSet::from(["8".into()]),
            ..Default::default()
        });
        db.save(&lib).unwrap();
        let lib = db.load().unwrap();
        assert!(!lib.manual["c"].ids.contains("8"));
        assert!(lib.manual["c"].sync.as_ref().unwrap().paused);
    }

    #[test]
    fn upgrading_a_wallet_archive_keeps_work_sold_before_migration() {
        let mut lib = Library::default();
        lib.accounts.insert("alice".into(), BTreeSet::new());
        lib.add(
            vec![Work::pending(
                &TokenId {
                    contract: "c".into(),
                    id: "7".into(),
                    multi: false,
                },
                "Art",
            )],
            None,
            BTreeSet::new(),
        );
        lib.manual_for("c").sync = Some(CollectionSync {
            discovered: BTreeSet::from(["7".into()]),
            ..Default::default()
        });
        lib.unpin("c", None);
        assert_eq!(lib.items[0].work.key(), "c:7");
        assert!(lib.accounts["alice"].is_empty());
    }

    #[test]
    fn overlapping_sources_are_independent_across_refresh_and_removal() {
        let mut lib = Library::default();
        let works = (0..6)
            .map(|id| {
                Work::pending(
                    &TokenId {
                        contract: "c".into(),
                        id: id.to_string(),
                        multi: false,
                    },
                    "Art",
                )
            })
            .collect();
        let wallet = Source {
            account: true,
            ..source("alice")
        };
        lib.add(
            works,
            Some(wallet.clone()),
            BTreeSet::from(["c:0".into(), "c:1".into()]),
        );
        lib.add(vec![], Some(source("c")), Default::default());
        let pins = lib.manual.entry("c".into()).or_default();
        pins.ids = (2..5).map(|n| n.to_string()).collect();
        pins.sync = Some(CollectionSync {
            discovered: (0..6).map(|n| n.to_string()).collect(),
            ..Default::default()
        });
        lib.active_account = "alice".into();
        assert_eq!(
            lib.items.iter().filter(|e| lib.in_source(&e.work)).count(),
            2
        );
        lib.add(vec![], Some(wallet), BTreeSet::from(["c:0".into()]));
        lib.active_account = PINNED.into();
        assert!(lib.items.iter().all(|e| lib.in_source(&e.work)));
        lib.unpin("c", None);
        assert_eq!(lib.items.len(), 5);
        lib.active_account = "pin:c".into();
        assert_eq!(
            lib.items.iter().filter(|e| lib.in_source(&e.work)).count(),
            3
        );
        for id in ["2", "3", "4"] {
            lib.unpin("c", Some(id))
        }
        assert_eq!(lib.items.len(), 2);
        assert!(lib.active_account.is_empty() && lib.manual.is_empty());
        assert_eq!(lib.sources.len(), 1);
    }
}
