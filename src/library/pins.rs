use super::*;

pub const PINNED: &str = "pinned";

#[derive(Clone, Default, Debug, Serialize, Deserialize)]
pub struct CollectionSync {
    pub paused: bool,
    pub checked_at: i64,
    #[serde(default)]
    pub coverage: String,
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
    pub(super) fn migrate_pins(&mut self) {
        // A legacy manual import has no recorded selection. Never infer consent to sync.
        let mut legacy: BTreeMap<_, _> = self
            .sources
            .iter()
            .filter(|s| !s.account && !self.manual.contains_key(&s.address))
            .map(|s| (s.address.clone(), ManualPins::default()))
            .collect();
        if legacy.is_empty() {
            return;
        }
        for t in self.items.iter().filter_map(|e| e.work.token.as_ref()) {
            if let Some(pins) = legacy.get_mut(&t.contract) {
                pins.ids.insert(t.id.clone());
            }
        }
        self.manual.extend(legacy);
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

    // Activity removes a single archived version. Keep source membership
    // until the last version goes away, without cancelling collection sync.
    pub fn remove_version(&mut self, index: usize) {
        let work = self.items.remove(index).work;
        let Some(token) = &work.token else { return };
        if self.items.iter().any(|e| {
            e.work
                .token
                .as_ref()
                .is_some_and(|t| t.contract == token.contract && t.id == token.id)
        }) {
            return;
        }
        self.wallet_history.remove(&work.key());
        if let Some(pins) = self.manual.get_mut(&token.contract) {
            pins.ids.remove(&token.id);
            if let Some(sync) = &mut pins.sync {
                sync.discovered.remove(&token.id);
            }
            self.prune_source(&token.contract);
        }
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
            // A confirmed contract pin covers known works even when discovery
            // has not reached this ID yet. Paused sync keeps its existing scope.
            if let Some(sync) = &mut pins.sync
                && !sync.paused
            {
                sync.discovered.insert(id.to_owned());
                return;
            }
            BTreeSet::from([id.to_owned()])
        } else {
            let Some(sync) = pins.sync.take() else { return };
            sync.discovered
        };
        let mut items = std::mem::take(&mut self.items);
        items.retain(|e| {
            let Some(t) = &e.work.token else { return true };
            t.contract != contract
                || !released.contains(&t.id)
                || self.manual[contract].includes(&t.id)
                || self.wallet_saved(&e.work.key())
        });
        self.items = items;
        self.prune_source(contract);
    }

    fn prune_source(&mut self, contract: &str) {
        let pins = &self.manual[contract];
        if pins.sync.is_none() && pins.ids.is_empty() {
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chain::TokenId;

    fn source(address: &str, account: bool) -> Source {
        Source {
            address: address.into(),
            title: address.into(),
            account,
            multi: false,
        }
    }

    fn work(contract: &str, id: &str, fingerprint: &str) -> Work {
        Work {
            token: Some(TokenId {
                contract: contract.into(),
                id: id.into(),
                multi: false,
            }),
            fingerprint: fingerprint.into(),
            paths: vec!["shared".into()],
            ..Default::default()
        }
    }

    fn individual() -> Library {
        let mut lib = Library::default();
        lib.manual_for("art").ids.insert("7".into());
        lib.add(
            vec![work("art", "7", "first")],
            Some(source("art", false)),
            BTreeSet::new(),
        );
        lib.active_account = "pin:art".into();
        lib
    }

    #[test]
    fn metadata_batches_distinguish_contracts_and_preserve_distinct_versions() {
        let mut lib = individual();
        let second = work("art", "7", "second");
        let other = work("other", "7", "first");
        lib.add(
            vec![other.clone(), second.clone(), second.clone()],
            None,
            BTreeSet::new(),
        );
        lib.add(
            vec![work("art", "7", "first"), other, second],
            None,
            BTreeSet::new(),
        );
        assert_eq!(lib.items.len(), 3);
        assert_eq!(lib.items[1].work.key(), "other:7");
        assert_eq!(lib.items[2].work.fingerprint, "second");
        lib.unpin("art", Some("7"));
        assert_eq!(lib.items.len(), 1);
        assert_eq!(lib.items[0].work.key(), "other:7");
    }

    #[test]
    fn only_removing_the_last_version_drops_individual_membership() {
        let mut lib = individual();
        lib.add(vec![work("art", "7", "second")], None, BTreeSet::new());
        lib.remove_version(0);
        assert!(lib.in_source(&lib.items[0].work));
        assert_eq!(lib.items[0].work.fingerprint, "second");
        lib.remove_version(0);
        assert!(lib.manual.is_empty() && lib.sources.is_empty());
        assert!(lib.active_account.is_empty());

        let mut lib = individual();
        lib.manual_for("art").sync = Some(CollectionSync {
            discovered: BTreeSet::from(["7".into()]),
            ..Default::default()
        });
        lib.remove_version(0);
        let pins = &lib.manual["art"];
        assert!(!pins.includes("7"));
        assert!(pins.sync.is_some());
        assert_eq!(lib.active_account, "pin:art");
    }

    #[test]
    fn individual_unpin_keeps_contract_coverage_during_discovery() {
        let mut lib = individual();
        lib.manual_for("art").sync = Some(CollectionSync::default());
        lib.add(
            vec![Work {
                fingerprint: "shared".into(),
                paths: vec!["shared".into()],
                ..Default::default()
            }],
            None,
            BTreeSet::new(),
        );
        lib.unpin("art", Some("7"));
        assert!(lib.manual["art"].ids.is_empty());
        assert!(lib.in_source(&lib.items[0].work));
        assert_eq!(lib.items.len(), 2);
        lib.unpin("art", None);
        assert_eq!(lib.items.len(), 1);
        assert!(lib.items[0].work.token.is_none());
        assert!(lib.active_account.is_empty());
    }

    #[test]
    fn paused_sync_keeps_known_ids_and_does_not_claim_later_manual_additions() {
        let mut lib = individual();
        lib.manual_for("art").sync = Some(CollectionSync {
            paused: true,
            discovered: BTreeSet::from(["7".into()]),
            ..Default::default()
        });
        lib.manual_for("art").ids.insert("8".into());
        lib.add(vec![work("art", "8", "new")], None, BTreeSet::new());
        lib.unpin("art", Some("7"));
        lib.unpin("art", Some("8"));
        assert_eq!(lib.items.len(), 1);
        assert_eq!(lib.items[0].work.key(), "art:7");
    }

    #[test]
    fn sales_do_not_resurrect_removed_or_skipped_wallet_claims() {
        let mut lib = individual();
        let wallet = source("alice", true);
        lib.add(
            vec![],
            Some(wallet.clone()),
            BTreeSet::from(["art:7".into(), "skipped:5".into()]),
        );
        lib.add(vec![], Some(wallet), BTreeSet::new());
        assert!(lib.wallet_saved("art:7"));
        assert!(!lib.wallet_saved("skipped:5"));
        lib.remove_collection("art");
        assert!(!lib.wallet_saved("art:7"));
        lib.removed.clear();
        lib.manual_for("art").ids.insert("7".into());
        lib.add(
            vec![work("art", "7", "new")],
            Some(source("art", false)),
            BTreeSet::new(),
        );
        lib.unpin("art", Some("7"));
        assert!(lib.items.is_empty());
    }

    #[test]
    fn legacy_backfill_only_applies_to_unmigrated_contracts() {
        let mut lib = individual();
        lib.add(
            vec![work("art", "9", "wallet"), work("old", "8", "old")],
            Some(source("old", false)),
            BTreeSet::new(),
        );
        lib.migrate_pins();
        assert_eq!(lib.manual["old"].ids, BTreeSet::from(["8".into()]));
        assert_eq!(lib.manual["art"].ids, BTreeSet::from(["7".into()]));
        lib.active_account = PINNED.into();
        lib.unpin("old", Some("8"));
        assert_eq!(lib.active_account, PINNED);
        lib.unpin("art", Some("7"));
        assert!(lib.active_account.is_empty());
    }
}
