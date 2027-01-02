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
    }
    fn due(&self, lib: &Library, now: i64) -> Option<Source> {
        lib.sources
            .iter()
            .find(|src| {
                !src.account
                    && lib
                        .manual
                        .get(&src.address)
                        .and_then(|p| p.sync.as_ref())
                        .is_some_and(|s| !s.paused)
                    && self.next.get(&src.address).is_none_or(|t| *t <= now)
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
            self.ids = TextEdit::new(pins.ids.iter().cloned().collect::<Vec<_>>().join(", "));
            self.input = TextEdit::new(&source.address);
            self.scope = Some(source.clone());
            self.scan(source, true);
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
                self.check_collections();
            }
        }
    }

    pub fn retry_collection(&mut self, address: &str) {
        if !self.pins.running(address) {
            self.pins.next.remove(address);
            self.retry();
            self.check_collections();
        }
    }

    pub fn unpin_source(&mut self) {
        let address = self.action_contract.clone();
        let id = self.pins.remove_id.take();
        if id.is_none() {
            self.pins.reset(&address)
        }
        self.lib.unpin(&address, id.as_deref());
        if let Some(d) = self.detached.take() {
            d.close()
        }
        self.pop_idx = None;
        self.remove_idx = None;
        self.goto(Tab::Collections);
        self.save();
        self.check_collections();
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
            return;
        };
        self.run_collection(src, node, self.chain(), now);
    }

    pub(crate) fn run_collection(&mut self, src: Source, node: Node, mut c: Chain, now: i64) {
        let address = src.address;
        let stop = Arc::new(AtomicBool::new(false));
        c.stop = stop.clone();
        self.pins.running = Some((address.clone(), stop.clone()));
        self.pins.progress = "Finding works…".into();
        self.pins.next.insert(address.clone(), now + DAY);
        let h = self.h.clone();
        let saved = refresh::reusable(&self.lib);
        thread::spawn(move || {
            let report = |msg: String| {
                let cancelled = stop.clone();
                h.update(move |s, _| {
                    if !cancelled.load(Ordering::Acquire) {
                        s.pins.progress = msg
                    }
                });
            };
            let result = (|| -> Result<()> {
                c.mainnet()?;
                let (mut tokens, notes) = c.discover(&address, false, src.multi, report)?;
                chain::check(&stop)?;
                ensure!(
                    tokens.iter().all(|t| t.contract == address),
                    "Unexpected contract in collection scan"
                );
                let ids: BTreeSet<_> = tokens.iter().map(|t| t.id.clone()).collect();
                tokens.retain(|t| saved.get(&format!("{}:{}", t.contract, t.id)) != Some(&t.multi));
                let total = tokens.len();
                let cards = tokens
                    .iter()
                    .map(|t| Work::pending(t, &src.title))
                    .collect();
                let addr = address.clone();
                let cancelled = stop.clone();
                h.update(move |s, _| {
                    if cancelled.load(Ordering::Acquire) {
                        return;
                    }
                    if let Some(sync) = s.lib.manual.get_mut(&addr).and_then(|p| p.sync.as_mut()) {
                        s.pins.progress = format!("{} discovered · {notes}", ids.len());
                        sync.discovered.extend(ids);
                        s.lib.add(cards, None, Default::default());
                        if !s.persist(false) {
                            s.pins.cancel()
                        }
                    }
                });
                if total > 0 {
                    let names = HashMap::from([(address.clone(), src.title)]);
                    c.portfolio(&node, &tokens, &names, |batch, done| {
                        let cancelled = stop.clone();
                        h.update(move |s, _| {
                            if !cancelled.load(Ordering::Acquire) {
                                s.pins.progress = format!("Reading artwork {done} of {total}");
                                s.merge_batch(batch);
                            }
                        });
                    })?;
                }
                Ok(())
            })();
            h.update(move |s, _| {
                if stop.load(Ordering::Acquire) {
                    return;
                }
                s.pins.running = None;
                s.pins.progress.clear();
                if let Some(sync) = s.lib.manual.get_mut(&address).and_then(|p| p.sync.as_mut()) {
                    match result {
                        Ok(()) => {
                            sync.checked_at = jiff::Timestamp::now().as_second();
                            sync.error.clear()
                        }
                        Err(e) => sync.error = format!("{e:#}"),
                    }
                    s.persist(false);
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
