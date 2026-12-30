use super::*;

pub struct Collection<'a> {
    pub contract: &'a str,
    pub name: &'a str,
    pub count: usize,
    pub cover: &'a str,
}

impl State {
    pub fn collections(&self) -> Vec<Collection<'_>> {
        let mut groups = HashMap::new();
        for (_, e) in self.gallery() {
            let w = &e.work;
            if w.token.is_none() {
                continue;
            }
            let group = groups.entry(w.contract()).or_insert_with(|| Collection {
                contract: w.contract(),
                name: &w.collection,
                count: 0,
                cover: "",
            });
            group.count += 1;
            if group.cover.is_empty() || self.unsupported.contains(group.cover) {
                group.cover = w.preview();
            }
        }
        let mut groups: Vec<_> = groups.into_values().collect();
        groups.sort_by_cached_key(|g| (g.name.to_lowercase(), g.contract));
        groups
    }

    pub(super) fn refresh_pending_player(&mut self) {
        if let Some(i) = self.view_idx.or(self.pop_idx)
            && self
                .lib
                .items
                .get(i)
                .is_some_and(|e| e.work.media().is_empty())
        {
            self.play(i);
        }
    }

    fn merge_batch(&mut self, batch: Vec<Work>) {
        let waiting = self.view_idx.or(self.pop_idx).filter(|&i| {
            self.lib
                .items
                .get(i)
                .is_some_and(|e| e.work.media().is_empty())
        });
        self.lib.add(batch, None, Default::default());
        self.save();
        self.load_thumbs();
        if let Some(i) = waiting
            && i < self.lib.items.len()
        {
            self.play(i)
        }
    }

    // Initial IPFS reads have a short timeout to keep discovery responsive.
    // Once the pin lands, parse the local copy and queue all nested assets too.
    pub(super) fn recover_pinned(&mut self) {
        if self.recovering {
            return;
        }
        let Some(node) = self.node.clone() else {
            return;
        };
        let mut jobs = Vec::new();
        for entry in &self.lib.items {
            let w = &entry.work;
            if entry.paused || w.token.is_none() || !w.fingerprint.is_empty() {
                continue;
            }
            let Some(path) = w.paths.first() else {
                continue;
            };
            let Some(file) = self.snap.files.get(path) else {
                continue;
            };
            if self
                .snap
                .pins
                .first()
                .is_some_and(|pins| pins.contains_key(&file.cid))
                && self.recovered.insert(w.key())
            {
                jobs.push((w.clone(), file.cid.clone()));
            }
            if jobs.len() == 12 {
                break;
            }
        }
        if jobs.is_empty() {
            return;
        }
        self.recovering = true;
        let root = self.root.clone();
        let h = self.h.clone();
        thread::spawn(move || {
            let results = jobs
                .into_iter()
                .map(|(old, cid)| {
                    let w = chain::recover_metadata(&node, &root, &old, &cid);
                    (old, w)
                })
                .collect::<Vec<_>>();
            h.update(move |s, _| {
                s.recovering = false;
                let mut batch = Vec::new();
                for (old, result) in results {
                    let Some(entry) = s.lib.items.iter_mut().find(|e| {
                        e.work.token == old.token
                            && e.work.fingerprint.is_empty()
                            && e.work.paths == old.paths
                    }) else {
                        continue;
                    };
                    match result {
                        Ok(w) => batch.push(w),
                        Err(_) => {
                            entry.work.issue =
                                "This file does not contain readable token metadata.".into()
                        }
                    }
                }
                if !batch.is_empty() {
                    s.merge_batch(batch);
                }
                s.recover_pinned();
            });
        });
    }

    pub fn select_account(&mut self, address: String) {
        self.lib.active_account = address;
        self.page = 0;
        self.collection_page = 0;
        self.query.clear();
        self.goto(Tab::Collections);
        self.save();
    }

    pub fn open_collection(&mut self, address: &str) {
        self.page = 0;
        self.filter = address.into();
        self.goto(Tab::Gallery);
    }

    pub fn hide_collection(&mut self, remove: bool) {
        let contract = std::mem::take(&mut self.action_contract);
        if contract.is_empty() {
            return;
        }
        if remove {
            // Removing multiple entries invalidates the indices held by the player.
            if let Some(window) = self.detached.take() {
                window.close()
            }
            self.pop_idx = None;
            self.lib.remove_collection(&contract);
        } else {
            self.lib
                .hidden
                .insert(contract.clone(), self.lib.name(&contract));
        }
        self.collection_page = 0;
        self.goto(Tab::Collections);
        self.save();
    }

    pub fn step(&mut self, next: bool) {
        let Some(current) = self.view_idx else { return };
        let works = self.gallery();
        let Some(pos) = works
            .iter()
            .position(|(_, e)| e.work.key() == self.lib.items[current].work.key())
        else {
            return;
        };
        let target = if next {
            (pos + 1) % works.len()
        } else {
            (pos + works.len() - 1) % works.len()
        };
        let idx = works[target].0;
        self.page = target / 60;
        self.open_art(idx);
        self.load_thumbs();
    }

    pub fn import_account(&mut self) {
        let input = self.input.text.trim().to_owned();
        if !chain::address(&input) && !input.to_ascii_lowercase().ends_with(".eth") {
            self.notice = "Enter an Ethereum address or an ENS name ending in .eth.".into();
            return;
        }
        self.fetch_account(input, None);
    }

    pub fn refresh(&mut self, source: Source) {
        if self.scan.is_some() {
            self.notice = "Finish or stop the current scan first.".into();
            return;
        }
        if source.account {
            self.fetch_account(source.title.clone(), Some(source.address))
        } else {
            self.scan(source, false);
        }
    }

    fn fetch_account(&mut self, title: String, address: Option<String>) {
        if self.scan.is_some() {
            self.notice = "Finish or stop the current scan first.".into();
            return;
        }
        let Some(node) = self.node.clone() else {
            self.notice = "Wait for the local IPFS node to start, then try again.".into();
            return;
        };
        self.panel = Panel::None;
        self.notice.clear();
        self.progress = format!("Looking up {}…", crate::ui::short(&title));
        self.importing = true;
        self.unsupported.clear();
        let stop = Arc::new(AtomicBool::new(false));
        self.scan = Some(stop.clone());
        let h = self.h.clone();
        let c = self.chain();
        let excluded = self.lib.removed.clone();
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
                let owned = tokens
                    .iter()
                    .map(|t| format!("{}:{}", t.contract, t.id))
                    .collect();
                tokens.retain(|t| !excluded.contains_key(&t.contract));
                report(format!(
                    "Found {} tokens · Reading collection names…",
                    tokens.len()
                ));
                let groups = c.collection_names(&tokens)?;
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
                let cancel = stop.clone();
                h.update(move |s, _| {
                    if cancel.load(Ordering::Acquire) {
                        return;
                    }
                    s.lib.add(cards, Some(source), owned);
                    s.select_account(address);
                    s.input.clear();
                });

                let total = tokens.len();
                report(format!("Fetching artwork · 0 of {total}"));
                let missing = c.portfolio(&node, &tokens, &groups, |batch, done| {
                    let cancel = stop.clone();
                    h.update(move |s, _| {
                        if cancel.load(Ordering::Acquire) {
                            return;
                        }
                        s.progress = format!("Fetching artwork · {done} of {total}");
                        s.merge_batch(batch);
                    });
                })?;
                Ok(if missing > 0 {
                    format!("{missing} of {total} works have no available media. Refresh to retry.")
                } else if total == 0 {
                    format!("No new artwork to display. {notes}")
                } else {
                    String::new()
                })
            })();
            h.update(move |s, _| {
                if stop.load(Ordering::Acquire) {
                    return;
                }
                s.importing = false;
                s.scan = None;
                s.progress.clear();
                s.refresh_pending_player();
                if s.notice.is_empty() {
                    s.notice = result.unwrap_or_else(|e| format!("{e:#}"));
                }
            });
        });
    }
}
