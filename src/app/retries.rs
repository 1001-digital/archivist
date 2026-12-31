use super::*;
use anyhow::Context;

pub enum RetryScope<'a> {
    Visible,
    Work(usize),
    Reason(&'a str),
}

struct Job {
    index: usize,
    token: TokenId,
    fingerprint: String,
}

impl State {
    fn broken_jobs(&self, scope: RetryScope<'_>) -> Vec<Job> {
        self.gallery()
            .into_iter()
            .filter_map(|(index, entry)| {
                let w = &entry.work;
                if !w.media().is_empty() || Stat::classify(w) != Stat::Broken {
                    return None;
                }
                match scope {
                    RetryScope::Work(i) if i != index => return None,
                    RetryScope::Reason(reason) if w.issue_text() != reason => return None,
                    _ => {}
                }
                Some(Job {
                    index,
                    token: w.token.clone()?,
                    fingerprint: w.fingerprint.clone(),
                })
            })
            .collect()
    }

    pub fn retry_broken(&mut self, scope: RetryScope<'_>) {
        if self.scan.is_some() {
            self.notice = "Finish or stop the current scan first.".into();
            return;
        }
        let jobs = self.broken_jobs(scope);
        if jobs.is_empty() {
            self.notice = "No matching broken works to retry.".into();
            return;
        }
        let Some(node) = self.node.clone() else {
            self.notice = "Wait for the local IPFS node to start, then try again.".into();
            return;
        };
        let names: HashMap<_, _> = jobs
            .iter()
            .map(|j| {
                (
                    j.token.contract.clone(),
                    self.lib.items[j.index].work.collection.clone(),
                )
            })
            .collect();
        let total = jobs.len();
        self.notice.clear();
        self.progress = format!("Retrying metadata · 0 of {total}");
        self.importing = true;
        let stop = Arc::new(AtomicBool::new(false));
        self.scan = Some(stop.clone());
        let chain = self.chain();
        let h = self.h.clone();
        thread::spawn(move || {
            let mut fetched = 0;
            let result = (|| -> Result<()> {
                chain
                    .mainnet()
                    .context("Could not verify the Ethereum mainnet connection.")?;
                let mut jobs = jobs.into_iter();
                let mut done = 0;
                loop {
                    chain::check(&stop)?;
                    let batch: Vec<_> = jobs.by_ref().take(6).collect();
                    if batch.is_empty() {
                        break;
                    }
                    let tokens: Vec<_> = batch.iter().map(|j| j.token.clone()).collect();
                    let results = chain.artworks(&node, &tokens, &names, true).context(
                        "Could not read token URIs from Ethereum. Check the RPC connection.",
                    )?;
                    fetched += results
                        .iter()
                        .filter(|result| result.as_ref().is_ok_and(|w| !w.media().is_empty()))
                        .count();
                    done += batch.len();
                    let cancel = stop.clone();
                    h.update(move |s, _| {
                        if cancel.load(Ordering::Acquire) {
                            return;
                        }
                        s.apply_retries(batch.into_iter().zip(results));
                        s.progress = format!("Retrying metadata · {done} of {total}");
                    });
                }
                Ok(())
            })();
            h.update(move |s, _| {
                if stop.load(Ordering::Acquire) {
                    return;
                }
                s.importing = false;
                s.scan = None;
                s.progress.clear();
                if let Err(error) = result {
                    s.notice = error.to_string();
                } else if s.notice.is_empty() {
                    s.notice = format!(
                        "Found media for {fetched} of {total} retried {}.",
                        if total == 1 { "work" } else { "works" }
                    );
                }
            });
        });
    }

    fn apply_retries(&mut self, results: impl Iterator<Item = (Job, Result<Work>)>) {
        let mut play = None;
        for (job, result) in results {
            let i = job.index;
            let Some(entry) = self.lib.items.get_mut(i) else {
                continue;
            };
            let old = &mut entry.work;
            // A removal, refresh or automatic IPFS recovery can race the network read.
            if old.token.as_ref() != Some(&job.token)
                || old.fingerprint != job.fingerprint
                || !old.media().is_empty()
            {
                continue;
            }
            let mut target = i;
            match result {
                Err(error) => old.issue = error.to_string(),
                Ok(w) if w.issue == Work::WAITING_IPFS => {
                    old.issue =
                        "IPFS metadata could not be fetched within the time or size limit.".into();
                    if old.fingerprint.is_empty() && old.paths != w.paths {
                        self.recovered.remove(&old.key());
                        old.paths = w.paths;
                    }
                }
                Ok(w) if old.fingerprint.is_empty() || old.fingerprint == w.fingerprint => {
                    *old = w;
                }
                Ok(w) => {
                    // Preserve the saved version if the contract now returns different metadata.
                    let paused = entry.paused;
                    target = self.lib.items.len();
                    self.lib.items.push(Entry {
                        work: w,
                        when: chrono::Utc::now().timestamp(),
                        paused,
                    });
                }
            }
            if self.view_idx == Some(i) {
                self.view_idx = Some(target);
                play = Some(target);
            } else if self.pop_idx == Some(i) {
                self.pop_idx = Some(target);
                play = Some(target);
            }
        }
        self.save();
        self.load_thumbs();
        if let Some(i) = play.filter(|&i| i < self.lib.items.len()) {
            self.still = false;
            self.play(i);
        }
    }
}

#[test]
fn retry_group_includes_every_matching_page() {
    let db = Store::open(std::path::Path::new(":memory:")).unwrap();
    let mut rt = crate::tests::library_ui(db, Library::default());
    rt.set_system_reduced_motion(true);
    rt.update(|s, _| {
        let works = (0..65)
            .map(|i| Work {
                token: Some(TokenId {
                    contract: "test".into(),
                    id: i.to_string(),
                    multi: false,
                }),
                collection: "Test".into(),
                issue: if i < 64 { "Missing image" } else { "No URI" }.into(),
                ..Default::default()
            })
            .collect();
        s.lib.add(works, None, Default::default());
        s.goto(Tab::Stats);
    });
    rt.frame(0.);
    assert_eq!(
        rt.state
            .broken_jobs(RetryScope::Reason("Missing image"))
            .len(),
        64
    );
    rt.click("reason-Missing image");
    let jobs = rt.state.broken_jobs(RetryScope::Visible);
    assert_eq!(jobs.len(), 64);
    assert!(jobs.iter().all(|job| job.token.id != "64"));
    assert_eq!(rt.state.broken_jobs(RetryScope::Work(0)).len(), 1);
}
