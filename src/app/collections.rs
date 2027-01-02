use super::*;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Stat {
    Ipfs,
    Onchain,
    Arweave,
    Web,
    Pending,
    Broken,
    All,
}

impl Stat {
    pub const SOURCES: [Self; 4] = [Self::Ipfs, Self::Onchain, Self::Arweave, Self::Web];

    pub fn title(self) -> &'static str {
        match self {
            Self::Ipfs => "IPFS",
            Self::Onchain => "Onchain",
            Self::Arweave => "Arweave",
            Self::Web => "Web",
            Self::Pending => "Pending",
            Self::Broken => "Broken",
            Self::All => "Artworks",
        }
    }

    pub fn classify(w: &Work) -> Self {
        let location = w.location();
        if let Some(source) = Self::SOURCES
            .into_iter()
            .find(|source| source.title() == location)
        {
            source
        } else if w.fingerprint.is_empty() && (w.issue.is_empty() || w.issue == Work::WAITING_IPFS)
        {
            Self::Pending
        } else {
            Self::Broken
        }
    }
}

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

    pub(super) fn merge_batch(&mut self, batch: Vec<Work>) -> bool {
        let waiting = self.view_idx.or(self.pop_idx).filter(|&i| {
            self.lib
                .items
                .get(i)
                .is_some_and(|e| e.work.media().is_empty())
        });
        self.lib.add(batch, None, Default::default());
        self.file_rows.take();
        let saved = self.persist(true);
        self.load_thumbs();
        if let Some(i) = waiting
            && i < self.lib.items.len()
        {
            self.start_artwork(i)
        }
        saved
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
                let mut changed = false;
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
                        Err(error) => {
                            let issue = error.to_string();
                            changed |= entry.work.issue != issue;
                            entry.work.issue = issue;
                        }
                    }
                }
                if !batch.is_empty() {
                    s.merge_batch(batch);
                } else if changed {
                    s.save();
                    s.refresh_pending_player();
                }
                s.recover_pinned();
            });
        });
    }

    pub fn select_account(&mut self, address: String) {
        self.lib.active_account = address;
        self.show_selected_source();
        self.save();
    }

    pub(super) fn show_selected_source(&mut self) {
        self.page = 0;
        self.collection_page = 0;
        self.query.clear();
        self.stats_page = 0;
        self.goto(if self.tab == Tab::Stats {
            Tab::Stats
        } else {
            Tab::Collections
        });
    }

    pub fn open_collection(&mut self, address: &str) {
        self.page = 0;
        self.clear_stat();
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
            self.pins.reset(&contract);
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
        if works.len() < 2 {
            return;
        }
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
}
