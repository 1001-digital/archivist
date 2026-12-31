use super::*;

const RECENT_SECONDS: i64 = 5 * 60;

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

fn reusable(lib: &Library) -> HashMap<String, bool> {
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
            self.scan(source, false);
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
        let previous = address
            .as_ref()
            .and_then(|a| self.lib.account_checks.get(a))
            .cloned()
            .unwrap_or_default();
        let refresh = address.is_some();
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
                    if !refresh || s.lib.active_account != addr {
                        s.select_account(addr);
                        s.input.clear();
                    } else {
                        s.persist(total > 0);
                        s.load_thumbs();
                    }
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
                            s.progress = format!("Reused {reused} · Fetching {done} of {total}");
                            s.merge_batch(batch);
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
