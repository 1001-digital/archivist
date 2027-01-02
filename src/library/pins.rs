use super::*;

pub const PINNED: &str = "pinned";

#[derive(Clone, Default, Debug, Serialize, Deserialize)]
pub struct CollectionSync {
    pub paused: bool,
    pub checked_at: i64,
    pub error: String,
    // Preserve previously archived works even if a later scan is incomplete.
    pub discovered: BTreeSet<String>,
}

#[derive(Clone, Default, Debug, Serialize, Deserialize)]
pub struct ManualPins {
    pub ids: BTreeSet<String>,
    pub sync: Option<CollectionSync>,
}

impl ManualPins {
    pub fn includes(&self, id: &str) -> bool {
        self.ids.contains(id)
            || self
                .sync
                .as_ref()
                .is_some_and(|s| s.discovered.contains(id))
    }
}

impl Library {
    pub fn migrate_pins(&mut self) {
        // A legacy manual import has no recorded selection. Never infer consent to sync.
        for src in self.sources.iter().filter(|s| !s.account) {
            self.manual
                .entry(src.address.clone())
                .or_insert_with(|| ManualPins {
                    ids: self
                        .items
                        .iter()
                        .filter_map(|e| e.work.token.as_ref())
                        .filter(|t| t.contract == src.address)
                        .map(|t| t.id.clone())
                        .collect(),
                    sync: None,
                });
        }
    }

    // Older wallet refreshes kept sold works but only recorded current ownership.
    // Preserve those entries when a manual pin first overlaps their contract.
    pub fn manual_for(&mut self, contract: &str) -> &mut ManualPins {
        if !self.manual.contains_key(contract) && !self.accounts.is_empty() {
            for e in self.items.iter().filter(|e| e.work.contract() == contract) {
                let key = e.work.key();
                if !self.accounts.values().any(|keys| keys.contains(&key)) {
                    self.wallet_history.insert(key);
                }
            }
        }
        self.manual.entry(contract.to_owned()).or_default()
    }

    pub fn in_source(&self, w: &Work) -> bool {
        let selected = &self.active_account;
        if selected.is_empty() {
            return true;
        }
        if selected == PINNED || selected.starts_with("pin:") {
            return w.token.as_ref().is_some_and(|t| {
                (selected == PINNED || selected.strip_prefix("pin:") == Some(&t.contract))
                    && self
                        .manual
                        .get(&t.contract)
                        .is_some_and(|p| p.includes(&t.id))
            });
        }
        self.accounts
            .get(selected)
            .is_some_and(|keys| keys.contains(&w.key()))
    }

    pub fn wallet_saved(&self, key: &str) -> bool {
        self.wallet_history.contains(key) || self.accounts.values().any(|keys| keys.contains(key))
    }

    // Only release works covered by the removed pin. File reconciliation deduplicates
    // the remaining paths, including shared CIDs and independent IPFS pins.
    pub fn unpin(&mut self, contract: &str, id: Option<&str>) {
        let Some(pins) = self.manual.get_mut(contract) else {
            return;
        };
        let released = if let Some(id) = id {
            if !pins.ids.remove(id) {
                return;
            }
            BTreeSet::from([id.to_owned()])
        } else {
            let Some(sync) = pins.sync.take() else { return };
            sync.discovered
        };
        let empty = pins.sync.is_none() && pins.ids.is_empty();
        let mut items = std::mem::take(&mut self.items);
        items.retain(|e| {
            let Some(t) = &e.work.token else { return true };
            t.contract != contract
                || !released.contains(&t.id)
                || self.manual[contract].includes(&t.id)
                || self.wallet_saved(&e.work.key())
        });
        self.items = items;
        if empty {
            self.manual.remove(contract);
            self.sources.retain(|s| s.account || s.address != contract);
            self.reset_pin_filter(contract);
        }
    }

    pub(super) fn reset_pin_filter(&mut self, contract: &str) {
        if self.active_account.strip_prefix("pin:") == Some(contract)
            || self.active_account == PINNED && self.manual.is_empty()
        {
            self.active_account.clear()
        }
    }
}
