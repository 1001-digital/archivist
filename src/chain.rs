mod rpc;
use crate::{
    kubo::{self, Node},
    media,
};
use anyhow::{Context, Result, anyhow, ensure};
use base64::Engine;
use ethabi::{ParamType, ethereum_types::U256};
use rpc::RpcError;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha3::{Digest, Keccak256};
use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

const CHECKS: &str = "0x036721e5a769cc48b3189efbb9cce4471e8a48b1";
const ENS_REGISTRAR: &str = "0x57f1887a8bf19b14fc0df6fd9b2acc9af147ea85";
const ENS_COLLECTION: &str = "ENS";

pub fn address(s: &str) -> bool {
    s.len() == 42 && s.starts_with("0x") && s[2..].bytes().all(|c| c.is_ascii_hexdigit())
}
pub fn unnamed(addr: &str, title: &str) -> bool {
    title.trim().is_empty() || title == addr || (address(addr) && title == abbreviated(addr))
}

fn abbreviated(addr: &str) -> String {
    format!("{}…{}", &addr[..8], &addr[36..])
}

fn metadata_name(uri: &str) -> Option<String> {
    // Only read metadata embedded in the contract. Never follow external URLs here.
    let bytes = media::inline(uri, 1024 * 1024).ok()?;
    let data: Value = serde_json::from_slice(&bytes).ok()?;
    let name = data["name"].as_str()?.trim();
    (!name.is_empty() && name.len() <= 512 && !name.contains(char::is_control))
        .then(|| name.to_owned())
}

pub fn ids(input: &str) -> Result<Vec<String>> {
    const LIMIT: usize = 100_000;
    let decimal = |value: &str| {
        let value = value.trim();
        ensure!(!value.is_empty(), "Enter decimal token IDs");
        U256::from_dec_str(value).map_err(|_| anyhow!("Enter decimal token IDs"))
    };
    let mut ranges = Vec::new();
    for piece in input.split(',') {
        let (start, end) = if let Some((a, b)) = piece.split_once('-') {
            (decimal(a)?, decimal(b)?)
        } else {
            let id = decimal(piece)?;
            (id, id)
        };
        ensure!(start <= end, "Start the range with the smaller token ID.");
        ranges.push((start, end));
    }
    // Count only distinct IDs and expand overlapping ranges just once.
    ranges.sort_unstable();
    let mut result = Vec::new();
    let mut through = None;
    for (mut start, end) in ranges {
        if let Some(last) = through {
            if end <= last {
                continue;
            }
            start = start.max(last + U256::one());
        }
        ensure!(
            end - start < U256::from(LIMIT - result.len()),
            "Select up to 100,000 tokens at once."
        );
        result.extend((0..=(end - start).as_usize()).map(|offset| (start + offset).to_string()));
        through = Some(end);
    }
    Ok(result)
}
fn hash(data: impl AsRef<[u8]>) -> String {
    hex::encode(Keccak256::digest(data.as_ref()))
}
fn namehash(s: &str) -> String {
    let mut h = [0u8; 32];
    for label in s.split('.').rev() {
        h = Keccak256::new()
            .chain_update(h)
            .chain_update(Keccak256::digest(label))
            .finalize()
            .into();
    }
    hex::encode(h)
}
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
pub struct TokenId {
    pub contract: String,
    pub id: String,
    pub multi: bool,
}
impl TokenId {
    fn is_ens(&self) -> bool {
        self.contract.eq_ignore_ascii_case(ENS_REGISTRAR)
    }
    pub fn url(&self) -> String {
        format!(
            "https://evm.now/address/{}/read#{}:{}",
            self.contract,
            if self.is_ens() {
                "ownerOf"
            } else if self.multi {
                "uri"
            } else {
                "tokenURI"
            },
            self.id
        )
    }
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Work {
    pub title: String,
    pub collection: String,
    pub token: Option<TokenId>,
    pub paths: Vec<String>,
    pub image: String,
    pub animation: String,
    pub spam: String,
    #[serde(default)]
    pub origin: String,
    #[serde(default)]
    pub issue: String,
    pub fingerprint: String,
}
impl Work {
    pub const UNAVAILABLE_IPFS: &'static str = "IPFS metadata unavailable.";
    pub const WAITING_IPFS: &'static str = "Waiting for IPFS metadata";
    pub fn issue_text(&self) -> &str {
        match self.issue.as_str() {
            "" => "No supported image or animation was found in the metadata.",
            "Metadata unavailable. Refresh the account to retry." => {
                "Metadata was unavailable on the last fetch."
            }
            reason => reason,
        }
    }

    pub fn location(&self) -> &str {
        self.asset_location(self.media())
    }
    pub fn image_location(&self) -> &str {
        self.asset_location(&self.image)
    }
    fn asset_location(&self, path: &str) -> &str {
        match media::location(path) {
            "Onchain" if !self.origin.is_empty() => &self.origin,
            other => other,
        }
    }
    pub fn contract(&self) -> &str {
        self.token.as_ref().map_or("", |t| &t.contract)
    }
    pub fn preview(&self) -> &str {
        if self.image.is_empty() {
            &self.animation
        } else {
            &self.image
        }
    }
    pub fn pending(t: &TokenId, name: &str) -> Self {
        Self {
            title: format!("{name} #{}", t.id),
            collection: name.to_owned(),
            token: Some(t.clone()),
            ..Default::default()
        }
    }
    pub fn media(&self) -> &str {
        if self.animation.is_empty() {
            &self.image
        } else {
            &self.animation
        }
    }
    pub fn key(&self) -> String {
        if let Some(t) = &self.token {
            format!("{}:{}", t.contract, t.id)
        } else {
            self.fingerprint.clone()
        }
    }
}
pub struct Chain {
    url: String,
    api: String,
    using_public_rpc: AtomicBool,
    agent: ureq::Agent,
    pub archive: Option<std::path::PathBuf>,
    use_index: bool,
    indexed_names: std::sync::Mutex<HashMap<String, String>>,
    indexed_uris: std::sync::Mutex<HashMap<(String, String), String>>,
    pub stop: std::sync::Arc<AtomicBool>,
    next_request: std::sync::Mutex<Option<Instant>>,
    flagged: std::sync::Mutex<HashSet<(String, String)>>,
}
pub fn check(stop: &AtomicBool) -> Result<()> {
    ensure!(!stop.load(Ordering::Relaxed), "Scan cancelled");
    Ok(())
}

fn wait_until(deadline: Instant, stop: &AtomicBool) -> Result<()> {
    loop {
        check(stop)?;
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return Ok(());
        }
        std::thread::sleep(remaining.min(Duration::from_millis(100)));
    }
}

impl Chain {
    pub fn new(url: String, api: String) -> Self {
        Self {
            url: url.trim().to_owned(),
            api: api.trim().to_owned(),
            using_public_rpc: AtomicBool::new(false),
            agent: crate::http::direct_client(Duration::from_secs(35)),
            archive: None,
            use_index: true,
            indexed_names: Default::default(),
            indexed_uris: Default::default(),
            stop: Default::default(),
            next_request: Default::default(),
            flagged: Default::default(),
        }
    }
    pub fn mainnet(&self) -> Result<()> {
        ensure!(
            self.rpc("eth_chainId", json!([]))? == "0x1",
            "Choose an Ethereum mainnet RPC endpoint"
        );
        Ok(())
    }
    fn call(&self, addr: &str, sig: &str, arg: &str) -> Result<Vec<u8>> {
        let data = format!("0x{}{arg}", &hash(sig)[..8]);
        let v = self.rpc("eth_call", json!([{"to":addr,"data":data},"latest"]))?;
        let bytes = hex::decode(v.as_str().unwrap_or("").trim_start_matches("0x"))?;
        ensure!(bytes.len() >= 32, "No response from {sig}");
        Ok(bytes)
    }
    fn word(&self, addr: &str, sig: &str, arg: &str) -> Result<U256> {
        Ok(U256::from_big_endian(&self.call(addr, sig, arg)?[..32]))
    }
    fn string(&self, addr: &str, sig: &str, arg: &str) -> Result<String> {
        decode_string(self.call(addr, sig, arg)?)
    }
    pub fn resolve(&self, name: &str) -> Result<String> {
        let s = name.trim().to_ascii_lowercase();
        if address(&s) {
            return Ok(s);
        }
        ensure!(
            s.ends_with(".eth")
                && s.is_ascii()
                && s.split('.')
                    .all(|l| !l.is_empty()
                        && l.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')),
            "Enter an IPFS CID, Ethereum address, or .eth name"
        );
        let h = namehash(&s);
        let resolver = self.word(
            "0x00000000000c2e074ec69a0dfb2997ba6c7d2e1e",
            "resolver(bytes32)",
            &h,
        )?;
        let account = self.word(&format!("0x{resolver:040x}"), "addr(bytes32)", &h)?;
        ensure!(!account.is_zero(), "No Ethereum address");
        Ok(format!("0x{account:040x}"))
    }
    pub fn supply(&self, addr: &str) -> Option<String> {
        self.word(addr, "totalSupply()", "")
            .ok()
            .map(|v| v.to_string())
    }
    pub fn detect(&self, addr: &str) -> Result<Option<(String, bool)>> {
        if addr.eq_ignore_ascii_case(ENS_REGISTRAR) {
            return Ok(Some((ENS_COLLECTION.into(), false)));
        }
        let code = self.rpc("eth_getCode", json!([addr, "latest"]))?;
        if code == "0x" {
            return Ok(None);
        }
        let supports = |id: &str| {
            self.word(addr, "supportsInterface(bytes4)", &format!("{id:0<64}"))
                .is_ok_and(|v| v == 1.into())
        };
        let multi = supports("d9b67a26");
        if multi || supports("80ac58cd") || code.as_str().is_some_and(|s| s.contains("63c87b56dd"))
        {
            let name = self
                .collection_name(addr)?
                .unwrap_or_else(|| abbreviated(addr));
            Ok(Some((name, multi)))
        } else {
            Ok(None)
        }
    }
    pub fn indexed_uri_hashes(&self) -> HashMap<String, String> {
        self.indexed_uris
            .lock()
            .unwrap()
            .iter()
            .map(|((contract, id), uri)| (format!("{contract}:{id}"), hash(uri)))
            .collect()
    }

    pub fn collection_names(&self, tokens: &[TokenId]) -> Result<HashMap<String, String>> {
        let contracts = tokens
            .iter()
            .map(|t| t.contract.as_str())
            .collect::<BTreeSet<_>>();
        let mut names = self.indexed_names.lock().unwrap().clone();
        self.read_names(&contracts, &mut names)?;
        Ok(names)
    }

    pub fn collection_name(&self, addr: &str) -> Result<Option<String>> {
        let mut names = HashMap::new();
        self.read_names(&BTreeSet::from([addr]), &mut names)?;
        Ok(names.remove(addr))
    }

    fn read_names(
        &self,
        contracts: &BTreeSet<&str>,
        names: &mut HashMap<String, String>,
    ) -> Result<()> {
        for &addr in contracts {
            if addr.eq_ignore_ascii_case(ENS_REGISTRAR) {
                names.insert(addr.into(), ENS_COLLECTION.into());
            }
        }
        for sig in ["name()", "contractURI()"] {
            let calls = contracts
                .iter()
                .copied()
                .filter(|addr| !names.contains_key(*addr))
                .map(|addr| (addr, sig, String::new()))
                .collect::<Vec<_>>();
            for group in calls.chunks(40) {
                check(&self.stop)?;
                // Optional naming methods must never block browsing a collection.
                let Ok(results) = self.read_many(group) else {
                    continue;
                };
                for ((addr, _, _), res) in group.iter().zip(results) {
                    let Ok(value) = res.and_then(decode_string) else {
                        continue;
                    };
                    let name = if sig == "contractURI()" {
                        let Some(name) = metadata_name(&value) else {
                            continue;
                        };
                        name
                    } else {
                        value.trim().to_owned()
                    };
                    if !unnamed(addr, &name) {
                        names.insert((*addr).to_owned(), name);
                    }
                }
            }
        }
        check(&self.stop)
    }
    fn token_uris(&self, tokens: &[TokenId]) -> Result<Vec<Result<String>>> {
        // The .eth registrar has no tokenURI. Only send ordinary tokens to RPC.
        let calls = tokens
            .iter()
            .filter(|t| !t.is_ens())
            .map(|t| {
                let id = U256::from_dec_str(&t.id).map_err(|_| anyhow!("Bad token ID"))?;
                let sig = if t.multi {
                    "uri(uint256)"
                } else {
                    "tokenURI(uint256)"
                };
                Ok((t.contract.as_str(), sig, format!("{id:064x}")))
            })
            .collect::<Result<Vec<_>>>()?;
        let mut results = self.read_many(&calls)?.into_iter();
        Ok(tokens
            .iter()
            .map(|t| {
                if t.is_ens() {
                    Ok(format!(
                        "https://metadata.ens.domains/mainnet/{ENS_REGISTRAR}/{}",
                        t.id
                    ))
                } else {
                    results
                        .next()
                        .context("Missing token URI result")?
                        .and_then(decode_string)
                }
            })
            .collect())
    }
    pub fn artworks(
        &self,
        node: &Node,
        tokens: &[TokenId],
        names: &HashMap<String, String>,
        retry: bool,
    ) -> Result<Vec<Result<Work>>> {
        let uris = self.token_uris(tokens)?;
        // Keep IPFS concurrency bounded and preserve review order regardless of response order.
        let mut results = Vec::with_capacity(tokens.len());
        let mut pending = tokens.iter().zip(uris);
        while results.len() < tokens.len() {
            check(&self.stop)?;
            std::thread::scope(|scope| {
                let jobs = pending
                    .by_ref()
                    .take(6)
                    .map(|(t, uri)| {
                        let name = names.get(&t.contract).unwrap_or(&t.contract);
                        scope.spawn(move || self.fetch_work(node, t, name, uri, retry))
                    })
                    .collect::<Vec<_>>();
                for job in jobs {
                    results.push(
                        job.join()
                            .unwrap_or_else(|_| Err(anyhow!("Could not read token metadata"))),
                    );
                }
            });
        }
        Ok(results)
    }
    // Checks can still render an archived design when tokenURI reverts.
    // svg() alone also accepts uninitialized IDs, so require a stored check.
    fn checks_art(&self, t: &TokenId) -> Result<String> {
        let id = U256::from_dec_str(&t.id).map_err(|_| anyhow!("Bad token ID"))?;
        let arg = format!("{id:064x}");
        let check = self.call(CHECKS, "getCheck(uint256)", &arg)?;
        // The first 20 ABI words are StoredCheck, including the original seed and day.
        ensure!(
            check
                .get(..20 * 32)
                .is_some_and(|s| s.iter().any(|b| *b != 0)),
            "Unknown Check"
        );
        let svg = self.string(CHECKS, "svg(uint256)", &arg)?;
        ensure!(crate::viewer::svg(svg.as_bytes()), "Invalid Check artwork");
        Ok(format!(
            "data:image/svg+xml;base64,{}",
            base64::engine::general_purpose::STANDARD.encode(svg)
        ))
    }

    fn fetch_work(
        &self,
        node: &Node,
        t: &TokenId,
        name: &str,
        uri: Result<String>,
        retry: bool,
    ) -> Result<Work> {
        let mint = match uri {
            Ok(uri) if !uri.is_empty() => uri,
            _ if t.contract.eq_ignore_ascii_case(CHECKS) => self
                .checks_art(t)
                .context("The contract could not return the archived Check.")?,
            _ => self
                .indexed_uris
                .lock()
                .unwrap()
                .get(&(t.contract.clone(), t.id.clone()))
                .cloned()
                .context("The contract did not return a readable token URI.")?,
        };
        let mut w = match self.metadata(node, t, name, &mint, retry) {
            Ok(w) => w,
            Err(e) => {
                // Keep the IPFS request alive even if the initial read timed out.
                let Some(path) = kubo::path(&expand(
                    &mint,
                    U256::from_dec_str(&t.id).unwrap_or_default(),
                )) else {
                    return Err(e);
                };
                let mut w = Work::pending(t, name);
                w.issue = Work::WAITING_IPFS.into();
                w.paths.push(path);
                w
            }
        };
        if let Some(root) = &self.archive {
            store_art(root, &mut w);
        }
        Ok(w)
    }

    // One RPC producer and eight fetches in flight. A slow IPFS object must
    // not block unrelated onchain or web artwork from reaching the gallery.
    pub fn portfolio(
        &self,
        node: &Node,
        tokens: &[TokenId],
        names: &HashMap<String, String>,
        mut publish: impl FnMut(Vec<Work>, usize),
    ) -> Result<usize> {
        use std::{
            sync::{Mutex, mpsc},
            time::{Duration, Instant},
        };
        let mut missing = 0;
        let (send, recv) = mpsc::sync_channel(16);
        let jobs = Mutex::new(recv);
        std::thread::scope(|scope| -> Result<()> {
            let (output, results) = mpsc::channel();
            let producer = scope.spawn(move || -> Result<()> {
                for chunk in tokens.chunks(12) {
                    check(&self.stop)?;
                    for pair in chunk.iter().zip(self.token_uris(chunk)?) {
                        send.send(pair).map_err(|_| anyhow!("Scan cancelled"))?;
                    }
                }
                Ok(())
            });
            for _ in 0..8 {
                let jobs = &jobs;
                let output = output.clone();
                scope.spawn(move || {
                    loop {
                        let job = jobs.lock().unwrap().recv();
                        let Ok((t, uri)) = job else { break };
                        if check(&self.stop).is_err() {
                            continue;
                        }
                        let name = names.get(&t.contract).unwrap_or(&t.contract);
                        let w =
                            self.fetch_work(node, t, name, uri, false)
                                .unwrap_or_else(|error| {
                                    let mut w = Work::pending(t, name);
                                    w.issue = error.to_string();
                                    w
                                });
                        if output.send(w).is_err() {
                            break;
                        }
                    }
                });
            }
            drop(output);
            let mut last = Instant::now();
            let mut batch = Vec::new();
            let mut done = 0;
            loop {
                let result = results.recv_timeout(Duration::from_millis(300));
                let closed = matches!(result, Err(mpsc::RecvTimeoutError::Disconnected));
                if let Ok(work) = result {
                    missing += usize::from(work.media().is_empty());
                    done += 1;
                    batch.push(work);
                }
                if !batch.is_empty()
                    && (closed
                        || done == 1
                        || batch.len() >= 24
                        || last.elapsed().as_millis() > 500)
                {
                    publish(std::mem::take(&mut batch), done);
                    last = Instant::now();
                }
                if closed {
                    break;
                }
            }
            producer
                .join()
                .map_err(|_| anyhow!("Could not read token URIs"))?
        })?;
        check(&self.stop)?;
        Ok(missing)
    }

    fn metadata(
        &self,
        node: &Node,
        t: &TokenId,
        collection: &str,
        mint: &str,
        retry: bool,
    ) -> Result<Work> {
        let id = U256::from_dec_str(&t.id).map_err(|_| anyhow!("Bad token ID"))?;
        let uri = expand(mint, id);
        let mut root = media::resolve(&uri, None).context("Unsupported token URI")?;
        let location = media::location(&root);
        let bytes = if location == "IPFS" {
            if retry {
                node.cat(&root, 8 << 20)?
            } else {
                node.read("cat", &[("arg", &root)], 8 << 20, 12)?
            }
        } else if root.starts_with("data:") {
            media::inline(&root, 8 << 20)
                .context("Embedded metadata is invalid or exceeds 8 MiB.")?
        } else {
            let (body, effective) = media::download(&root, 8 << 20, if retry { 35 } else { 12 })
                .map_err(|error| {
                    let reason = match error.downcast_ref::<ureq::Error>() {
                        Some(ureq::Error::StatusCode(code)) => {
                            format!("{location} metadata returned HTTP {code}.")
                        }
                        Some(ureq::Error::Timeout(_)) => {
                            format!("{location} metadata request timed out.")
                        }
                        Some(ureq::Error::BodyExceedsLimit(_)) => {
                            format!("{location} metadata exceeds 8 MiB.")
                        }
                        _ => format!("Could not download {location} metadata."),
                    };
                    error.context(reason)
                })?;
            root = effective;
            body
        };
        let ipfs = (location == "IPFS").then(|| root.clone());
        let mut w = match parse_metadata(t, collection, root, location, bytes) {
            Ok(w) => w,
            Err(error) => {
                let reason =
                    format!("{location} data is neither readable JSON nor supported media.");
                let Some(path) = ipfs else {
                    return Err(error.context(reason));
                };
                let mut w = Work::pending(t, collection);
                w.paths.push(path);
                w.issue = reason;
                w
            }
        };
        if self
            .flagged
            .lock()
            .unwrap()
            .contains(&(t.contract.clone(), t.id.clone()))
        {
            w.spam = "Flagged by EVM.NOW".into()
        }
        Ok(w)
    }
    pub fn discover(
        &self,
        addr: &str,
        owner: bool,
        multi: bool,
        report: impl Fn(String),
    ) -> Result<(Vec<TokenId>, String)> {
        let stop = &*self.stop;
        let indexed = if self.use_index {
            report("Checking EVM.NOW…".into());
            match self.index(addr, owner, multi, stop) {
                Ok(items) => Some(items),
                Err(_) => {
                    report("Index unavailable. Checking Ethereum…".into());
                    None
                }
            }
        } else {
            None
        };
        check(stop)?;
        // ERC-1155 supply may count copies rather than distinct token IDs.
        let supply = if owner || multi {
            None
        } else {
            self.word(addr, "totalSupply()", "").ok()
        };
        check(stop)?;
        let indexed = match indexed {
            Some(items) if supply.is_none_or(|n| n <= U256::from(items.len())) => {
                return Ok((items, "EVM.NOW index · coverage depends on indexing".into()));
            }
            Some(items) => {
                report("Index is behind reported supply. Checking Ethereum…".into());
                Some(items)
            }
            None => None,
        };
        if let Some(count) = supply.filter(|n| !n.is_zero() && *n <= U256::from(1_000_000))
            && let Ok(tokens) = self.enumerate(addr, count.as_usize(), &report)
        {
            return Ok((tokens, "Contract enumeration".into()));
        }
        check(stop)?;
        let history = self.logs(addr, owner, multi, stop, report);
        check(stop)?;
        let Some(items) = indexed else { return history };
        // A lagging index can still contain deployment mints absent from transfer logs.
        let mut tokens: BTreeSet<_> = items.into_iter().collect();
        match history {
            Ok((more, _)) => tokens.extend(more),
            Err(error) if tokens.is_empty() => return Err(error),
            Err(_) => {
                return Ok((
                    tokens.into_iter().collect(),
                    "Incomplete index · could not verify transfer history".into(),
                ));
            }
        }
        let note = if supply.is_some_and(|n| n > U256::from(tokens.len())) {
            "Incomplete coverage · fewer works found than reported supply"
        } else {
            "Index and transfer history · deployment mints may be missing"
        };
        Ok((tokens.into_iter().collect(), note.into()))
    }

    fn enumerate(
        &self,
        addr: &str,
        count: usize,
        report: &impl Fn(String),
    ) -> Result<Vec<TokenId>> {
        // Probe once before batching. Many contracts expose supply without enumeration.
        let mut seen = HashSet::new();
        let mut tokens = Vec::new();
        while tokens.len() < count {
            check(&self.stop)?;
            let start = tokens.len();
            report(format!("Reading token {} of {count}", start + 1));
            let end = if start == 0 {
                1
            } else {
                (start + 40).min(count)
            };
            let calls: Vec<_> = (start..end)
                .map(|i| (addr, "tokenByIndex(uint256)", format!("{i:064x}")))
                .collect();
            for response in self.read_many(&calls)? {
                let id = U256::from_big_endian(&response?[..32]);
                ensure!(seen.insert(id), "Duplicate token in contract enumeration");
                tokens.push(TokenId {
                    contract: addr.into(),
                    multi: false,
                    id: id.to_string(),
                });
            }
        }
        Ok(tokens)
    }
    fn index_page(
        &self,
        addr: &str,
        owner: bool,
        cursor: &str,
        stop: &AtomicBool,
    ) -> Result<Value> {
        ensure!(address(addr), "Invalid address");
        for attempt in 0..=4 {
            check(stop)?;
            let mut req = if owner {
                self.agent
                    .get(format!("https://api.evm.now/address/{addr}/owned-tokens"))
                    .query("pageSize", "100")
            } else if self.api.is_empty() {
                self.agent
                    .get(format!("https://archivist.1001.digital/evm/tokens/{addr}"))
            } else {
                self.agent
                    .get(format!("https://api.evm.now/tokens/{addr}"))
                    .header("x-api-key", &self.api)
            };
            if !cursor.is_empty() {
                req = req.query("cursor", cursor)
            }
            let mut res = req.config().http_status_as_error(false).build().call()?;
            let status = res.status().as_u16();
            if status == 200 {
                return Ok(res.body_mut().with_config().limit(32 << 20).read_json()?);
            }
            if owner || attempt == 4 || !matches!(status, 429 | 503) {
                break;
            }
            let after = res
                .headers()
                .get("retry-after")
                .and_then(|v| v.to_str().ok())
                .and_then(|s| s.parse::<u64>().ok());
            // An unconfigured collection relay returns 503 without Retry-After.
            if (status == 503 && after.is_none()) || after.is_some_and(|s| s > 30) {
                break;
            }
            drop(res);
            let delay =
                Duration::from_millis(600 << attempt).max(Duration::from_secs(after.unwrap_or(0)));
            wait_until(Instant::now() + delay, stop)?;
        }
        anyhow::bail!("EVM.NOW index unavailable")
    }
    fn index(
        &self,
        addr: &str,
        owner: bool,
        multi: bool,
        stop: &AtomicBool,
    ) -> Result<Vec<TokenId>> {
        let mut out = BTreeSet::new();
        let mut cursor = String::new();
        let mut visited = HashSet::new();
        loop {
            let mut page = self.index_page(addr, owner, &cursor, stop)?;
            if page["data"].is_object() {
                page = page["data"].take()
            }
            if !owner {
                ensure!(
                    page["status"] == "completed" || page["status"] == "done",
                    "Collection index incomplete"
                )
            }
            let items = page[if owner { "items" } else { "tokens" }]
                .as_array()
                .context("No tokens")?;
            for item in items {
                let contract = if owner {
                    item["contract"]["address"]
                        .as_str()
                        .context("Missing contract")?
                } else {
                    addr
                };
                ensure!(address(contract), "Invalid contract");
                let multi = if owner {
                    item["contract"]["tokenStandard"]
                        .to_string()
                        .contains("1155")
                } else {
                    multi
                };
                let id = item["tokenId"].as_str().context("Missing id")?;
                ensure!(!id.is_empty(), "Missing token ID");
                let id = U256::from_dec_str(id)
                    .map_err(|_| anyhow!("Invalid token"))?
                    .to_string();
                if let Some(name) = item["contract"]["name"]
                    .as_str()
                    .filter(|n| !n.trim().is_empty())
                {
                    self.indexed_names
                        .lock()
                        .unwrap()
                        .insert(contract.to_lowercase(), name.to_owned());
                }
                if let Some(uri) = item["token"]["tokenUri"].as_str().filter(|u| !u.is_empty()) {
                    self.indexed_uris
                        .lock()
                        .unwrap()
                        .insert((contract.to_lowercase(), id.clone()), uri.to_owned());
                }
                if item["isSpam"] == true || item["contract"]["isSpam"] == true {
                    self.flagged
                        .lock()
                        .unwrap()
                        .insert((contract.to_lowercase(), id.clone()));
                }
                out.insert(TokenId {
                    contract: contract.to_lowercase(),
                    id,
                    multi,
                });
            }
            let Some(next) = page["cursor"].as_str() else {
                ensure!(page["hasMore"] != true, "Index cursor missing");
                break;
            };
            ensure!(
                !next.is_empty() && visited.insert(next.to_owned()),
                "Index cursor stalled"
            );
            cursor = next.into();
        }
        Ok(out.into_iter().collect())
    }
    fn logs(
        &self,
        addr: &str,
        owner: bool,
        multi: bool,
        stop: &AtomicBool,
        report: impl Fn(String),
    ) -> Result<(Vec<TokenId>, String)> {
        let height = self.rpc("eth_blockNumber", json!([]))?;
        let end = u64::from_str_radix(
            height
                .as_str()
                .context("No block")?
                .trim_start_matches("0x"),
            16,
        )?;
        let mut from = if owner {
            0
        } else {
            let (mut a, mut b) = (0, end);
            while a < b {
                check(stop)?;
                let mid = (a + b) / 2;
                match self.rpc("eth_getCode", json!([addr, format!("0x{mid:x}")])) {
                    Ok(v) if v == "0x" => a = mid + 1,
                    Ok(_) => b = mid,
                    Err(_) => {
                        a = 0;
                        break;
                    }
                }
            }
            a
        };
        // An account filter is selective even across millions of blocks. Avoid hundreds
        // of tiny historical requests on archive nodes that support wide ranges.
        let mut step = if owner { 5_000_000 } else { 100_000 };
        let mut found = BTreeSet::new();
        let topic = |sig: &str| format!("0x{}", hash(sig));
        let to = format!("0x{:0>64}", &addr[2..]);
        let single = topic("TransferSingle(address,address,address,uint256,uint256)");
        let batch = topic("TransferBatch(address,address,address,uint256[],uint256[])");
        let transfer = topic("Transfer(address,address,uint256)");
        while from <= end {
            check(stop)?;
            let until = end.min(from.saturating_add(step - 1));
            report(format!("Scanning blocks {from}–{until} of {end}"));
            let mut retry = false;
            for is_multi in [false, true] {
                if !owner && multi != is_multi {
                    continue;
                }
                let topics = match (is_multi, owner) {
                    (true, true) => json!([[single, batch], null, null, to]),
                    (true, false) => json!([[single, batch]]),
                    (false, true) => json!([transfer, null, to]),
                    _ => json!([transfer]),
                };
                let mut filter = json!({"fromBlock":format!("0x{from:x}"),"toBlock":format!("0x{until:x}"),"topics":topics});
                if !owner {
                    filter["address"] = addr.into()
                }
                let v = match self.rpc("eth_getLogs", json!([filter])) {
                    Ok(v) => v,
                    Err(e)
                        if matches!(e.downcast_ref::<RpcError>(), Some(RpcError::Range))
                            && until > from =>
                    {
                        step = (until - from).div_ceil(2);
                        retry = true;
                        break;
                    }
                    Err(e) => return Err(e.context("Could not read transfer history")),
                };
                for ev in v.as_array().context("Missing logs")? {
                    let Some(c) = ev["address"].as_str().filter(|s| address(s)) else {
                        continue;
                    };
                    let t = &ev["topics"];
                    let mut add = |id: U256| {
                        found.insert(TokenId {
                            contract: c.to_lowercase(),
                            multi: is_multi,
                            id: id.to_string(),
                        });
                    };
                    if !is_multi {
                        if let Some(id) = t[3].as_str()
                            && let Ok(id) = U256::from_str_radix(id.trim_start_matches("0x"), 16)
                        {
                            add(id)
                        }
                    } else if let Some(s) = ev["data"].as_str()
                        && let Ok(data) = hex::decode(s.trim_start_matches("0x"))
                    {
                        if t[0] == single && data.len() == 64 {
                            add(U256::from_big_endian(&data[..32]))
                        } else if t[0] == batch {
                            for id in batch_ids(&data) {
                                add(id)
                            }
                        }
                    }
                }
            }
            if !retry {
                if until == end {
                    break;
                }
                from = until + 1
            }
        }
        let candidates: Vec<_> = found.into_iter().collect();
        if !owner {
            return Ok((
                candidates,
                "Transfer history may omit deployment mints.".into(),
            ));
        }
        let account = U256::from_str_radix(&addr[2..], 16)?;
        let mut items = vec![];
        let mut failed = 0;
        let mut checked = 0;
        for chunk in candidates.chunks(40) {
            check(stop)?;
            report(format!(
                "Checking ownership · {checked} of {}",
                candidates.len()
            ));
            let calls = chunk
                .iter()
                .map(|t| {
                    let id = U256::from_dec_str(&t.id).expect("id from transfer log");
                    if t.multi {
                        (
                            t.contract.as_str(),
                            "balanceOf(address,uint256)",
                            format!("{}{id:064x}", &to[2..]),
                        )
                    } else {
                        (
                            t.contract.as_str(),
                            "ownerOf(uint256)",
                            format!("{id:064x}"),
                        )
                    }
                })
                .collect::<Vec<_>>();
            for (t, result) in chunk.iter().zip(self.read_many(&calls)?) {
                checked += 1;
                let Ok(bytes) = result else {
                    failed += 1;
                    continue;
                };
                let value = U256::from_big_endian(&bytes[..32]);
                let owned = if t.multi {
                    !value.is_zero()
                } else {
                    value == account
                };
                if owned {
                    items.push(t.clone());
                }
            }
        }
        ensure!(
            failed == 0 || failed < checked,
            "No ownership checks succeeded. Retry the scan or check your RPC."
        );
        let notes = format!(
            "{} owned · {failed} ownership checks unavailable. Some mints may lack transfer logs.",
            items.len()
        );
        Ok((items, notes))
    }
}
pub fn recover_metadata(node: &Node, dir: &std::path::Path, old: &Work, cid: &str) -> Result<Work> {
    let path = old.paths.first().context("Missing IPFS path")?;
    let token = old.token.as_ref().context("Missing token")?;
    let bytes = node
        .read("cat", &[("arg", cid), ("offline", "true")], 8 << 20, 12)
        .context("Could not read the pinned IPFS metadata within the 8 MiB limit.")?;
    let mut w = parse_metadata(token, &old.collection, path.clone(), "IPFS", bytes)
        .context("IPFS data is neither readable JSON nor supported media.")?;
    store_art(dir, &mut w);
    Ok(w)
}

fn store_art(dir: &std::path::Path, w: &mut Work) {
    for uri in [&mut w.image, &mut w.animation] {
        if media::store_inline(dir, uri).is_err() {
            uri.clear();
            w.issue = "Embedded media could not be decoded or saved locally.".into();
        }
    }
}

fn parse_metadata(
    t: &TokenId,
    collection: &str,
    root: String,
    location: &str,
    bytes: Vec<u8>,
) -> Result<Work> {
    let mut w = if let Ok(mut meta) =
        serde_json::from_slice::<Value>(bytes.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(&bytes))
    {
        // The ENS service updates this timestamp on every request.
        if t.is_ens()
            && let Some(fields) = meta.as_object_mut()
        {
            fields.remove("last_request_date");
        }
        work(
            t,
            collection,
            (location != "Onchain").then_some(root),
            &meta,
        )?
    } else {
        // Some contracts return the artwork itself from tokenURI.
        let kind = crate::viewer::mime("", &bytes);
        ensure!(
            kind.starts_with("image/") || matches!(kind, "text/html" | "video/mp4" | "video/webm"),
            "Invalid metadata"
        );
        let mut w = Work::pending(t, collection);
        w.fingerprint = hash(bytes);
        if location == "IPFS" {
            w.paths.push(root.clone());
        }
        if kind.starts_with("image/") {
            w.image = root
        } else {
            w.animation = root
        }
        w
    };
    w.origin = location.into();
    Ok(w)
}

fn decode_string(data: Vec<u8>) -> Result<String> {
    ethabi::decode(&[ParamType::String], &data)?
        .remove(0)
        .into_string()
        .context("Missing string")
}
fn batch_ids(data: &[u8]) -> Vec<U256> {
    if data.len() < 96 {
        return vec![];
    }
    let start = U256::from_big_endian(&data[..32]);
    if start > U256::from(data.len() - 32) {
        return vec![];
    }
    let p = start.as_usize();
    let count = U256::from_big_endian(&data[p..p + 32]);
    if count > U256::from((data.len() - p - 32) / 32) {
        return vec![];
    }
    data[p + 32..]
        .as_chunks::<32>()
        .0
        .iter()
        .take(count.as_usize())
        .map(|w| U256::from_big_endian(w))
        .collect()
}
fn expand(uri: &str, id: U256) -> String {
    uri.replace("{id}", &format!("{id:064x}"))
        .replace("%7Bid%7D", &format!("{id:064x}"))
}
fn work(t: &TokenId, collection: &str, root: Option<String>, meta: &Value) -> Result<Work> {
    let id = U256::from_dec_str(&t.id).map_err(|_| anyhow!("Bad token ID"))?;
    let fingerprint = hash(serde_json::to_vec(&(&root, meta))?);
    let mut paths: Vec<String> = root
        .iter()
        .filter(|s| !media::external(s))
        .cloned()
        .collect();
    let asset = |s: &str| {
        if crate::viewer::svg(s.as_bytes()) {
            return Some(format!(
                "data:image/svg+xml;base64,{}",
                base64::engine::general_purpose::STANDARD.encode(s)
            ));
        }
        media::resolve(&expand(s, id), root.as_deref())
    };
    let mut seen: HashSet<_> = paths.iter().cloned().collect();
    let mut pending = vec![meta];
    while let Some(value) = pending.pop() {
        match value {
            Value::Array(a) => pending.extend(a),
            Value::Object(o) => pending.extend(o.values()),
            Value::String(s) => {
                if let Some(v) = kubo::path(&expand(s, id))
                    && seen.insert(v.clone())
                {
                    paths.push(v)
                }
            }
            _ => {}
        }
    }
    let field = |names: &[&str]| {
        names
            .iter()
            .find_map(|k| meta[k].as_str().and_then(asset))
            .unwrap_or_default()
    };
    let images = ["image", "image_data", "image_url", "thumbnail_url"];
    let animations = ["animation_url", "animation", "video", "model"];
    let image = field(&images);
    let animation = field(&animations);
    let issue = if !image.is_empty() || !animation.is_empty() {
        ""
    } else if !meta.is_object() {
        "Expected a JSON object for token metadata."
    } else if images
        .into_iter()
        .chain(animations)
        .any(|key| !meta[key].is_null())
    {
        "The image or animation reference is empty, invalid or unsupported."
    } else {
        "Metadata has no image or animation field."
    };
    for media in [&image, &animation] {
        if media::location(media) == "IPFS" && seen.insert(media.clone()) {
            paths.push(media.clone())
        }
    }
    // A standalone HTML entrypoint or glTF document can depend on sibling files.
    if media::location(&animation) == "IPFS"
        && let Some((dir, name)) = animation.rsplit_once('/')
        && matches!(name.rsplit('.').next(), Some("html" | "htm" | "gltf"))
        && seen.insert(dir.into())
    {
        paths.push(dir.to_owned())
    }
    let title = meta["name"]
        .as_str()
        .filter(|n| !n.trim().is_empty())
        .map(String::from)
        .unwrap_or_else(|| format!("{collection} #{}", t.id));
    let msg = format!(
        "{collection} {title} {} {}",
        meta["description"].as_str().unwrap_or(""),
        meta["external_url"].as_str().unwrap_or("")
    )
    .to_lowercase();
    let spam = if [
        "claim",
        "voucher",
        "airdrop",
        "reward",
        "redeem",
        "free mint",
    ]
    .iter()
    .any(|k| msg.contains(k))
        && (msg.contains("http")
            || msg.contains(".com")
            || msg.contains(".xyz")
            || msg.contains("visit "))
    {
        "Promotional link"
    } else {
        ""
    };
    Ok(Work {
        title,
        collection: collection.into(),
        token: Some(t.clone()),
        paths,
        image,
        animation,
        spam: spam.into(),
        origin: String::new(),
        issue: issue.into(),
        fingerprint,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader, Read, Write};

    const ROOT: &str = "QmUNLLsPACCz1vLxQVkXqqLX5R1X345qqfHbsf67hvA3Nn";
    const CONTRACT: &str = "0x036721e5a769cc48b3189efbb9cce4471e8a48b1";

    fn unnamed_contract(embedded_metadata: bool) -> Chain {
        mock_http(move |req| {
            let result = match req["method"].as_str().unwrap() {
                "eth_getCode" => json!("0x1234"),
                "eth_call" => match req["params"][0]["data"].as_str().unwrap() {
                    "0xe8a3d485" if embedded_metadata => {
                        let data = base64::engine::general_purpose::STANDARD
                            .encode(r#"{"name":" Opepen "}"#);
                        let uri = format!("data:application/json;base64,{data}");
                        json!(format!(
                            "0x{}",
                            hex::encode(ethabi::encode(&[ethabi::Token::String(uri)]))
                        ))
                    }
                    "0x06fdde03" | "0xe8a3d485" => {
                        return (
                            200,
                            json!({"jsonrpc":"2.0","id":1,"error":{"code":3,"message":"execution reverted"}}),
                        );
                    }
                    x if x.starts_with("0x01ffc9a7") => json!(format!("0x{:064x}", 1)),
                    other => panic!("Unexpected call {other}"),
                },
                _ => panic!("Unexpected request {req}"),
            };
            (200, json!({"id":1,"jsonrpc":"2.0","result":result}))
        })
    }

    #[test]
    fn missing_both_naming_methods_falls_back_to_short_address() {
        let c = unnamed_contract(false);
        assert_eq!(
            c.detect(CONTRACT).unwrap(),
            Some(("0x036721…8a48b1".into(), true))
        );
        assert_eq!(c.collection_name(CONTRACT).unwrap(), None);
        let token = TokenId {
            contract: CONTRACT.into(),
            id: "1".into(),
            multi: true,
        };
        assert!(c.collection_names(&[token]).unwrap().is_empty());
    }

    #[test]
    fn unnamed_contract_uses_embedded_contract_metadata() {
        let c = unnamed_contract(true);
        assert_eq!(c.detect(CONTRACT).unwrap(), Some(("Opepen".into(), true)));
        let token = TokenId {
            contract: CONTRACT.into(),
            id: "1".into(),
            multi: true,
        };
        assert_eq!(c.collection_names(&[token]).unwrap()[CONTRACT], "Opepen");
    }

    #[test]
    fn collection_metadata_ignores_external_or_invalid_names() {
        assert_eq!(
            metadata_name("data:application/json,%7B%22name%22%3A%22Art%22%7D").as_deref(),
            Some("Art")
        );
        for uri in [
            "https://example.org/metadata",
            "ipfs://example",
            "data:,invalid",
            r#"data:,{"name":" "}"#,
            r#"data:,{"name":123}"#,
        ] {
            assert_eq!(metadata_name(uri), None);
        }
    }

    #[test]
    fn ens_metadata_ignores_request_time_but_tracks_changes() {
        let c = Chain::new(String::new(), String::new());
        let t = TokenId {
            contract: ENS_REGISTRAR.into(),
            id: "42".into(),
            multi: false,
        };
        let tokens = std::slice::from_ref(&t);
        let names = c.collection_names(tokens).unwrap();
        assert_eq!(names[ENS_REGISTRAR], "ENS");
        let uri = c.token_uris(tokens).unwrap().pop().unwrap().unwrap();
        let parse = |time: u64, name: &str| {
            let data = json!({"name": name, "image":"https://metadata.ens.domains/mainnet/registry/example.eth/image", "last_request_date":time});
            parse_metadata(
                &t,
                &names[ENS_REGISTRAR],
                uri.clone(),
                "Web",
                serde_json::to_vec(&data).unwrap(),
            )
            .unwrap()
        };
        let first = parse(1, "example.eth");
        assert_eq!(first.title, "example.eth");
        assert!(!first.image.is_empty());
        assert_eq!(first.fingerprint, parse(2, "example.eth").fingerprint);
        assert_ne!(first.fingerprint, parse(2, "changed.eth").fingerprint);
    }

    #[test]
    fn checks_fallback_requires_stored_art() {
        let t = TokenId {
            contract: CHECKS.into(),
            id: "7".into(),
            multi: false,
        };
        let empty = mock_rpc(|_| json!(format!("0x{}", "00".repeat(640))));
        assert!(empty.checks_art(&t).is_err());
        let c = mock_rpc(|req| {
            let data = req["params"][0]["data"].as_str().unwrap();
            if data.starts_with("0x9db797f0") {
                json!(format!("0x{}01", "00".repeat(639)))
            } else {
                assert!(data.starts_with("0x44b285db"));
                json!(format!(
                    "0x{}",
                    hex::encode(ethabi::encode(&[ethabi::Token::String("<svg/>".into())]))
                ))
            }
        });
        let art = c
            .fetch_work(
                &Node::local(String::new()),
                &t,
                "Checks",
                Err(anyhow!("reverted")),
                false,
            )
            .unwrap();
        assert_eq!(media::inline(&art.image, 1024).unwrap(), b"<svg/>");
    }

    #[test]
    fn archived_metadata_keeps_related_assets() {
        let t = TokenId {
            contract: CONTRACT.into(),
            id: "1".into(),
            multi: true,
        };
        let m = json!({"name":"Room","image":"./cover.png","animation_url":format!("ipfs://{ROOT}/show/index.html"),"properties":{"files":[{"uri":format!("ipfs://{ROOT}/{{id}}.glb")},format!("ipfs://{ROOT}/show/index.html")]}});
        let a = work(&t, "Rooms", Some(format!("{ROOT}/1.json")), &m).unwrap();
        assert_eq!(a.image, format!("{ROOT}/cover.png"));
        assert!(a.paths.contains(&format!("{ROOT}/{:064x}.glb", 1)));
        assert!(a.paths.contains(&format!("{ROOT}/show")));
        assert_eq!(a.paths.len(), 5);
        assert!(a.spam.is_empty());
        let mut next = m.clone();
        next["name"] = "Claim a voucher".into();
        next["external_url"] = "https://example.com".into();
        let b = work(&t, "Rooms", Some(format!("{ROOT}/1.json")), &next).unwrap();
        assert!(!b.spam.is_empty());
        assert_eq!(a.key(), b.key());
        assert_ne!(a.fingerprint, b.fingerprint);
        assert_eq!(
            t.url(),
            format!("https://evm.now/address/{CONTRACT}/read#uri:1")
        );
        assert_eq!(
            TokenId { multi: false, ..t }.url(),
            format!("https://evm.now/address/{CONTRACT}/read#tokenURI:1")
        );
    }

    #[test]
    fn metadata_reports_missing_and_unusable_media_separately() {
        let t = TokenId {
            contract: CONTRACT.into(),
            id: "1".into(),
            multi: false,
        };
        let missing = work(&t, "Test", None, &json!({"name":"No media"})).unwrap();
        assert!(missing.issue.contains("no image"));
        let invalid = work(&t, "Test", None, &json!({"image":123})).unwrap();
        assert!(invalid.issue.contains("invalid"));
        let chain = Chain::new(String::new(), String::new());
        let err = chain
            .fetch_work(
                &Node::local(String::new()),
                &t,
                "Test",
                Ok("data:application/json,not-json".into()),
                false,
            )
            .unwrap_err();
        assert!(err.to_string().contains("readable JSON"));
    }

    #[test]
    fn retry_actions_fetch_only_broken_tokens_and_keep_saved_versions() {
        use crate::{
            app::{Stat, Tab},
            library::{Library, Store},
            tests::library_ui,
        };
        let calls = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let recorded = calls.clone();
        let rpc = mock_rpc(move |req| {
            if req["method"] == "eth_chainId" {
                return json!("0x1");
            }
            let id = req["params"][0]["data"].as_str().unwrap();
            recorded.lock().unwrap().push(id[id.len() - 2..].to_owned());
            let uri = if id.ends_with("2a") {
                r#"data:application/json,{"image":"https://example.org/fixed.png"}"#
            } else if id.ends_with("2b") {
                "data:application/json,{}"
            } else {
                panic!("Unexpected retry {id}")
            };
            json!(format!(
                "0x{}",
                hex::encode(ethabi::encode(&[ethabi::Token::String(uri.into())]))
            ))
        });
        let db = Store::open(std::path::Path::new(":memory:")).unwrap();
        let mut rt = library_ui(db, Library::default());
        rt.set_system_reduced_motion(true);
        rt.update(|s, _| {
            s.sample();
            s.lib.settings.rpc = rpc.url;
            s.node = Some(Node::local(String::new()));
            for e in s.lib.items.iter_mut().take(3) {
                e.work.image.clear();
                e.work.issue = "Old failure".into();
            }
            s.lib.items[1].work.fingerprint.clear();
            s.lib.items[2].work.fingerprint.clear();
            s.lib.items[2].work.issue = Work::WAITING_IPFS.into();
            s.goto(Tab::Stats);
        });
        let wait = |rt: &mut rune::Runtime<crate::app::State>| {
            let start = std::time::Instant::now();
            while rt.state.importing && start.elapsed().as_secs() < 5 {
                std::thread::sleep(std::time::Duration::from_millis(10));
                rt.frame(0.);
            }
            assert!(!rt.state.importing, "{}", rt.state.progress);
        };
        rt.frame(0.);
        assert!(rt.presented("retry-broken").is_some());
        rt.click("stats-Broken");
        rt.click("retry-work-1");
        wait(&mut rt);
        assert!(
            rt.state.lib.items[1].work.issue.contains("no image"),
            "{}",
            rt.state.notice
        );
        assert_eq!(rt.state.lib.items[0].work.issue, "Old failure");
        rt.click("art-1");
        rt.click("retry-current");
        wait(&mut rt);
        assert_eq!(rt.state.lib.items.len(), 6);
        rt.click("back");
        rt.click("to-stats");
        calls.lock().unwrap().clear();
        let reason = rt.state.lib.items[1].work.issue_text().to_owned();
        rt.click(&format!("retry-reason-{reason}"));
        wait(&mut rt);
        assert!(rt.state.tab == Tab::Stats);
        assert!(rt.state.broken_reason.is_none());
        assert_eq!(*calls.lock().unwrap(), ["2b"]);
        assert_eq!(rt.state.lib.items[0].work.issue, "Old failure");
        rt.click("reason-Old failure");
        assert_eq!(rt.state.gallery().len(), 1);
        calls.lock().unwrap().clear();
        rt.click("retry-broken");
        wait(&mut rt);
        assert_eq!(*calls.lock().unwrap(), ["2a"]);
        assert!(rt.state.gallery().is_empty());
        rt.click("empty-stats");
        assert!(rt.presented("reason-Old failure").is_none());
        rt.click("stats-Broken");
        rt.click("retry-broken");
        wait(&mut rt);
        assert!(rt.state.stat == Some(Stat::Broken));
        assert_eq!(rt.state.gallery().len(), 1, "{}", rt.state.notice);
        assert_eq!(rt.state.lib.items.len(), 7);
        assert_eq!(
            rt.state.lib.items[6].work.image,
            "https://example.org/fixed.png"
        );
        assert_eq!(rt.state.lib.items[2].work.issue, Work::WAITING_IPFS);
    }

    #[test]
    fn contract_form_reviews_only_requested_tokens_and_sync_catches_up() {
        use crate::{app::Panel, library::Store, tests::library_ui};
        let encode = |v: &str| {
            json!(format!(
                "0x{}",
                hex::encode(ethabi::encode(&[ethabi::Token::String(v.into())]))
            ))
        };
        let rpc = mock_rpc(move |req| match req["method"].as_str().unwrap() {
            "eth_chainId" => json!("0x1"),
            "eth_getCode" => json!("0x63c87b56dd"),
            "eth_call" => {
                let data = req["params"][0]["data"].as_str().unwrap();
                match &data[..10] {
                    "0x01ffc9a7" => json!(format!("0x{:064x}", 0)),
                    "0x06fdde03" => encode("Samples"),
                    "0x18160ddd" => json!(format!("0x{:064x}", 2)),
                    "0x4f6ccce7" => json!(format!(
                        "0x{:064x}",
                        if data.ends_with('0') { 42 } else { 43 }
                    )),
                    "0xc87b56dd" => {
                        encode(r#"data:application/json,{"image":"https://example.org/art.png"}"#)
                    }
                    _ => panic!("Unexpected call {data}"),
                }
            }
            _ => panic!("Unexpected request {req}"),
        });
        let db = Store::open(std::path::Path::new(":memory:")).unwrap();
        let lib = db.load().unwrap();
        let mut rt = library_ui(db, lib);
        rt.set_system_reduced_motion(true);
        let wait = |rt: &mut rune::Runtime<crate::app::State>| {
            let start = std::time::Instant::now();
            while rt.state.scan.is_some() || rt.state.pins.running.is_some() {
                assert!(start.elapsed().as_secs() < 10, "{}", rt.state.notice);
                std::thread::sleep(std::time::Duration::from_millis(10));
                rt.frame(0.);
            }
            rt.frame(0.);
        };
        rt.update(|s, _| {
            s.node = Some(Node::local(String::new()));
            s.lib.settings.rpc = rpc.url.clone();
            s.input = rune::TextEdit::new(CONTRACT);
            s.ids = rune::TextEdit::new("42");
            s.panel = Panel::Contract;
            s.lookup();
        });
        wait(&mut rt);
        assert_eq!(rt.state.review.rows.len(), 1, "{}", rt.state.notice);
        rt.update(|s, _| {
            s.db.save(&s.lib).unwrap();
            s.headless = false;
            s.db.0.execute_batch("PRAGMA query_only=ON").unwrap();
            s.accept();
            assert_eq!(s.panel, Panel::Review);
            assert!(!s.notice.is_empty());
            assert!(s.lib.manual.is_empty() && s.lib.items.is_empty());
            assert_eq!(s.review.rows.len(), 1);
            assert!(s.review.selected.contains(&0));
            s.db.0.execute_batch("PRAGMA query_only=OFF").unwrap();
            s.headless = true;
        });
        rt.frame(0.);
        rt.click("import");
        assert!(rt.state.lib.manual[CONTRACT].sync.is_none());
        rt.update(|s, _| {
            s.panel = Panel::Contract;
            s.ids.clear();
            s.lookup()
        });
        wait(&mut rt);
        assert_eq!(rt.state.panel, Panel::ConfirmSync);
        assert_eq!(rt.state.pins.supply.as_deref(), Some("2"));
        assert_eq!(rt.state.lib.items.len(), 1);
        rt.update(|s, _| {
            let node = s.node.take().unwrap();
            s.confirm_sync();
            let src = s.scope.clone().unwrap();
            s.run_collection(src, node.clone(), rpc, jiff::Timestamp::now().as_second());
            s.node = Some(node);
        });
        wait(&mut rt);
        let sync = rt.state.lib.manual[CONTRACT].sync.as_ref().unwrap();
        assert!(sync.error.is_empty(), "{}", sync.error);
        assert_eq!(sync.discovered.len(), 2);
        assert_eq!(rt.state.gallery().len(), 2);
        assert_eq!(rt.state.lib.items.len(), 2);
        assert!(
            rt.state
                .lib
                .items
                .iter()
                .all(|e| !e.work.media().is_empty())
        );
        let checked = sync.checked_at;
        let wrong_chain = mock_rpc(|_| json!("0x2"));
        rt.update(|s, _| {
            s.run_collection(
                s.scope.clone().unwrap(),
                s.node.clone().unwrap(),
                wrong_chain,
                jiff::Timestamp::now().as_second(),
            );
        });
        wait(&mut rt);
        let sync = rt.state.lib.manual[CONTRACT].sync.as_ref().unwrap();
        assert_eq!(sync.checked_at, checked);
        assert!(!sync.error.is_empty());
        assert!(rt.presented(&format!("retry-{CONTRACT}")).is_some());
        assert_eq!(rt.state.lib.items.len(), 2);
        rt.click(&format!("toggle-{CONTRACT}"));
        assert!(rt.state.lib.manual[CONTRACT].sync.as_ref().unwrap().paused);
        rt.click(&format!("manage-{CONTRACT}"));
        rt.click("unpin-all");
        rt.click("confirm");
        assert_eq!(rt.state.lib.items.len(), 1);
        assert_eq!(rt.state.lib.items[0].work.key(), format!("{CONTRACT}:42"));
        rt.update(|s, _| s.refresh(s.lib.sources[0].clone()));
        wait(&mut rt);
        assert_eq!(rt.state.review.rows.len(), 1);
        assert_eq!(rt.state.review.rows[0].key(), format!("{CONTRACT}:42"));
        assert!(rt.state.lib.manual[CONTRACT].sync.is_none());

        rt.update(|s, _| {
            s.lib.settings.rpc = mock_rpc(|_| json!("0x2")).url;
            s.panel = Panel::Contract;
            s.ids = rune::TextEdit::new("42, 44-46");
            s.scan(s.lib.sources[0].clone());
        });
        wait(&mut rt);
        assert_eq!(rt.state.panel, Panel::Contract);
        assert_eq!(rt.state.ids.text, "42, 44-46");
        assert!(!rt.state.notice.is_empty());
    }

    fn mock_rpc(handler: impl Fn(Value) -> Value + Send + 'static) -> Chain {
        mock_http(move |req| (200, json!({"id":1,"jsonrpc":"2.0","result":handler(req)})))
    }

    // Intercept the final URLs and headers without contacting any provider.
    fn routed_chain(
        url: &str,
        key: &str,
        reply: impl Fn(usize, ureq::http::Request<ureq::SendBody>) -> Result<(u16, Value), ureq::Error>
        + Send
        + Sync
        + 'static,
    ) -> Chain {
        let mut chain = Chain::new(url.into(), key.into());
        let calls = std::sync::atomic::AtomicUsize::new(0);
        chain.agent = ureq::Agent::config_builder()
            .middleware(
                move |request: ureq::http::Request<ureq::SendBody>,
                      _: ureq::middleware::MiddlewareNext| {
                    let (status, body) = reply(calls.fetch_add(1, Ordering::Relaxed), request)?;
                    Ok(ureq::http::Response::builder()
                        .status(status)
                        .body(ureq::Body::builder().data(body.to_string()))?)
                },
            )
            .build()
            .into();
        chain
    }

    #[test]
    fn rpc_and_discovery_settings_route_independently() {
        for rpc in [" ", "https://rpc.example/private"] {
            for key in [" ", "personal"] {
                let chain = routed_chain(rpc, key, move |n, req| {
                    let keyed = key == "personal" && matches!(n, 1 | 2);
                    assert_eq!(
                        req.headers().get("x-api-key").map(|v| v.to_str().unwrap()),
                        keyed.then_some(key)
                    );
                    match n {
                        0 => {
                            assert_eq!(req.method(), "POST");
                            assert_eq!(
                                req.uri(),
                                if rpc == " " {
                                    "https://archivist.1001.digital/evm/rpc"
                                } else {
                                    rpc
                                }
                            );
                            Ok((200, json!({"result":"0x1"})))
                        }
                        1 | 2 => {
                            let host = if keyed {
                                "https://api.evm.now"
                            } else {
                                "https://archivist.1001.digital/evm"
                            };
                            let query = if n == 1 { "" } else { "?cursor=42" };
                            assert_eq!(
                                req.uri().to_string(),
                                format!("{host}/tokens/{CONTRACT}{query}")
                            );
                            let cursor = (n == 1).then_some("42");
                            Ok((
                                200,
                                json!({"status":"completed","tokens":[{"tokenId":n.to_string()}],"cursor":cursor}),
                            ))
                        }
                        3 => {
                            assert_eq!(
                                req.uri().to_string(),
                                format!(
                                    "https://api.evm.now/address/{CONTRACT}/owned-tokens?pageSize=100"
                                )
                            );
                            Ok((200, json!({"items":[]})))
                        }
                        _ => panic!("unexpected request"),
                    }
                });
                chain.mainnet().unwrap();
                assert_eq!(
                    chain
                        .index(CONTRACT, false, false, &chain.stop)
                        .unwrap()
                        .len(),
                    2
                );
                assert!(
                    chain
                        .index(CONTRACT, true, false, &chain.stop)
                        .unwrap()
                        .is_empty()
                );
            }
        }
    }

    #[test]
    fn throttled_collection_retries_the_current_page() {
        let mut chain = Chain::new(String::new(), String::new());
        let calls = std::sync::atomic::AtomicUsize::new(0);
        chain.agent = ureq::Agent::config_builder()
            .middleware(
                move |req: ureq::http::Request<ureq::SendBody>,
                      _: ureq::middleware::MiddlewareNext| {
                    let n = calls.fetch_add(1, Ordering::Relaxed);
                    assert_eq!(req.uri().query(), (n > 0).then_some("cursor=42"));
                    let mut response = ureq::http::Response::builder();
                    let page = match n {
                        0 => json!({"status":"done","tokens":[{"tokenId":"1"}],"cursor":"42"}),
                        1 | 2 => {
                            response = response
                                .status(if n == 1 { 429 } else { 503 })
                                .header("Retry-After", "1");
                            Value::Null
                        }
                        3 => json!({"status":"done","tokens":[{"tokenId":"42"}]}),
                        _ => panic!("unexpected retry"),
                    };
                    Ok(response.body(ureq::Body::builder().data(page.to_string()))?)
                },
            )
            .build()
            .into();
        let started = Instant::now();
        let tokens = chain.index(CONTRACT, false, false, &chain.stop).unwrap();
        assert!(started.elapsed() >= Duration::from_secs(2));
        assert_eq!(
            tokens.iter().map(|t| t.id.as_str()).collect::<Vec<_>>(),
            ["1", "42"]
        );
    }

    #[test]
    fn collection_retry_stops_on_cancellation_or_unconfigured_relay() {
        let chain = routed_chain("", "", |n, _| {
            assert_eq!(n, 0);
            Ok((503, Value::Null))
        });
        assert!(chain.index(CONTRACT, false, false, &chain.stop).is_err());
        let stop = std::sync::Arc::new(AtomicBool::new(false));
        let cancelled = stop.clone();
        let chain = routed_chain("", "", move |n, _| {
            assert_eq!(n, 0);
            cancelled.store(true, Ordering::Relaxed);
            Ok((429, Value::Null))
        });
        let err = chain.index(CONTRACT, false, false, &stop).unwrap_err();
        assert_eq!(err.to_string(), "Scan cancelled");
    }

    #[test]
    fn unavailable_shared_rpc_switches_for_the_rest_of_the_lookup() {
        for failure in [401, 403, 404, 502, 503, 504, 0, 1] {
            let chain = routed_chain("", "personal", move |n, req| {
                assert!(!req.headers().contains_key("x-api-key"));
                let uri = req.uri().to_string();
                let rpc: Value = serde_json::from_reader(req.into_body().into_reader()).unwrap();
                if n < 2 {
                    assert_eq!(rpc["method"], "eth_getCode");
                    assert_eq!(rpc["params"], json!([CONTRACT, "latest"]));
                }
                if n == 0 {
                    assert_eq!(uri, "https://archivist.1001.digital/evm/rpc");
                    return match failure {
                        0 => Err(ureq::Error::HostNotFound),
                        1 => Err(ureq::Error::Timeout(ureq::Timeout::Global)),
                        status => Ok((status, Value::Null)),
                    };
                }
                assert_eq!(uri, "https://ethereum-rpc.publicnode.com/");
                Ok((200, json!({"result":"0x1"})))
            });
            chain
                .rpc("eth_getCode", json!([CONTRACT, "latest"]))
                .unwrap();
            chain.mainnet().unwrap();
        }
    }

    #[test]
    fn stalled_tls_handshake_uses_the_connection_deadline() {
        // The listener completes TCP setup but never answers the TLS ClientHello.
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("https://{}/private", listener.local_addr().unwrap());
        let chain = Chain::new(url, String::new());
        let start = Instant::now();
        let err = chain.rpc("eth_getLogs", json!([{}])).unwrap_err();
        assert!(start.elapsed() < Duration::from_secs(10));
        assert!(matches!(err.downcast_ref(), Some(RpcError::Provider(_))));
        assert!(err.to_string().contains("timed out"), "{err}");
        assert!(!err.to_string().contains("private"));
    }

    #[test]
    fn log_connection_timeouts_retry_the_same_range_on_the_public_fallback() {
        for phase in [ureq::Timeout::Connect, ureq::Timeout::Resolve] {
            let chain = routed_chain("", "", move |n, req| {
                let uri = req.uri().to_string();
                let rpc: Value = serde_json::from_reader(req.into_body().into_reader()).unwrap();
                assert_eq!(rpc["params"], json!([{"fromBlock":"0x1","toBlock":"0xff"}]));
                match n {
                    0 => {
                        assert_eq!(uri, "https://archivist.1001.digital/evm/rpc");
                        Err(ureq::Error::Timeout(phase))
                    }
                    1 => {
                        assert_eq!(uri, "https://ethereum-rpc.publicnode.com/");
                        Ok((200, json!({"result":[]})))
                    }
                    _ => panic!("unexpected retry"),
                }
            });
            chain
                .rpc("eth_getLogs", json!([{"fromBlock":"0x1","toBlock":"0xff"}]))
                .unwrap();
        }
    }

    #[test]
    fn explicit_rpc_errors_never_switch_providers() {
        for url in [
            "https://rpc.example/private",
            "https://archivist.1001.digital/evm/rpc",
        ] {
            let chain = routed_chain(url, "personal", move |n, req| {
                assert_eq!(req.uri(), url);
                assert!(!req.headers().contains_key("x-api-key"));
                match n {
                    0 => Ok((403, json!({"error":"private"}))),
                    1 => Err(ureq::Error::ConnectionFailed),
                    _ => panic!("unexpected retry"),
                }
            });
            assert!(chain.mainnet().unwrap_err().to_string().contains("403"));
            assert!(chain.mainnet().is_err());
        }
    }

    #[test]
    fn shared_rpc_preserves_throttling_and_log_range_errors() {
        let chain = routed_chain("", "", |n, req| {
            assert_eq!(req.uri(), "https://archivist.1001.digital/evm/rpc");
            match n {
                0 => Ok((429, Value::Null)),
                1 => Ok((200, json!({"result":"0x1"}))),
                2 => Ok((504, Value::Null)),
                3 => Err(ureq::Error::Timeout(ureq::Timeout::Global)),
                4 => Ok((200, json!({"error":{"code":-32005}}))),
                5 => Ok((200, json!({"error":{"code":3}}))),
                _ => panic!("unexpected retry"),
            }
        });
        chain.mainnet().unwrap();
        assert!(chain.next_request.lock().unwrap().take().is_some());
        for _ in 0..3 {
            let e = chain.rpc("eth_getLogs", json!([{}])).unwrap_err();
            assert!(matches!(e.downcast_ref(), Some(RpcError::Range)));
        }
        let e = chain.rpc("eth_call", json!([])).unwrap_err();
        assert_eq!(e.to_string(), "Contract call reverted");
    }

    fn mock_http(mut handler: impl FnMut(Value) -> (u16, Value) + Send + 'static) -> Chain {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        std::thread::spawn(move || {
            for socket in listener.incoming() {
                let Ok(mut socket) = socket else { break };
                let mut reader = BufReader::new(&socket);
                let mut len = 0;
                for line in reader.by_ref().lines() {
                    let line = line.unwrap();
                    if line.is_empty() {
                        break;
                    }
                    if let Some(v) = line.to_lowercase().strip_prefix("content-length:") {
                        len = v.trim().parse().unwrap()
                    }
                }
                let mut buf = vec![0; len];
                reader.read_exact(&mut buf).unwrap();
                let (status, result) = handler(serde_json::from_slice(&buf).unwrap());
                let body = result.to_string();
                write!(socket,"HTTP/1.1 {status} Test\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",body.len(),body).unwrap()
            }
        });
        let mut c = Chain::new(format!("http://{addr}"), String::new());
        c.use_index = false;
        c
    }

    #[test]
    fn accounts_include_only_current_balances_and_deduplicate_editions() {
        let account = "0x000000000000000000000000000000000000000a";
        let chain = mock_rpc(|req| match req["method"].as_str().unwrap() {
            "eth_blockNumber" => json!("0x9"),
            "eth_getLogs" => {
                let topics = &req["params"][0]["topics"];
                if topics[0].is_string() {
                    json!([{"address":CONTRACT,"topics":[topics[0],null,topics[2],"0x2"]},
                            {"address":CONTRACT,"topics":[topics[0],null,topics[2],"0x8"]}])
                } else {
                    let ids = ethabi::Token::Array(vec![
                        ethabi::Token::Uint(6.into()),
                        ethabi::Token::Uint(7.into()),
                    ]);
                    let data = hex::encode(ethabi::encode(&[ids.clone(), ids]));
                    json!([{"address":CONTRACT,"topics":[topics[0][1]],"data":format!("0x{data}")},
                            {"address":CONTRACT,"topics":[topics[0][0]],"data":format!("0x{:064x}{:064x}",7,12)}])
                }
            }
            "eth_call" => {
                let data = req["params"][0]["data"].as_str().unwrap();
                if data.starts_with("0x82ad56cb") {
                    return json!("0x"); // Exercise direct-call fallback.
                }
                let balance = if data.starts_with("0x6352211e") {
                    if data.ends_with('2') { 10 } else { 11 }
                } else {
                    assert!(data.starts_with("0x00fdd58e"));
                    if data.ends_with('7') { 12 } else { 0 }
                };
                json!(format!("0x{balance:064x}"))
            }
            _ => unreachable!(),
        });
        let (tokens, _) = chain.discover(account, true, false, |_| {}).unwrap();
        assert_eq!(
            tokens
                .iter()
                .map(|t| (t.id.as_str(), t.multi))
                .collect::<Vec<_>>(),
            [("2", false), ("7", true)]
        );
    }

    #[test]
    fn throttled_log_query_retries_the_same_range() {
        let mut requests = Vec::new();
        let chain = mock_http(move |req| {
            if req["method"] == "eth_blockNumber" {
                return (200, json!({"result":"0x1ffff"}));
            }
            assert_eq!(req["method"], "eth_getLogs");
            requests.push(req);
            match requests.len() {
                1 => (429, json!({"error":"slow down"})),
                2 => {
                    assert_eq!(requests[0], requests[1]);
                    (200, json!({"result":[]}))
                }
                3 => {
                    assert!(requests[2]["params"][0]["topics"][0].is_array());
                    (200, json!({"result":[]}))
                }
                _ => panic!("unexpected extra requests"),
            }
        });
        let result = chain.discover(CONTRACT, true, false, |_| {}).unwrap();
        assert!(result.0.is_empty());
    }

    #[test]
    fn range_errors_split_logs_but_access_errors_stop_immediately() {
        let chain = mock_http(|req| {
            if req["method"] == "eth_blockNumber" {
                return (200, json!({"result":"0xff"}));
            }
            let filter = &req["params"][0];
            if filter["fromBlock"] == "0x0" && filter["toBlock"] == "0xff" {
                return (
                    200,
                    json!({"error":{"code":-32602,"message":"narrow your filter"}}),
                );
            }
            (200, json!({"result":[]}))
        });
        let ranges = std::cell::RefCell::new(Vec::new());
        chain
            .discover(CONTRACT, true, false, |s| ranges.borrow_mut().push(s))
            .unwrap();
        assert_eq!(
            ranges.into_inner(),
            [
                "Scanning blocks 0–255 of 255",
                "Scanning blocks 0–127 of 255",
                "Scanning blocks 128–255 of 255"
            ]
        );
        let denied = mock_http(|_| (403, json!({"error":{"message":"secret"}})));
        let reason = denied.mainnet().unwrap_err().to_string();
        assert!(reason.contains("403") && !reason.contains("secret"));
    }

    #[test]
    fn grouped_token_reads_preserve_order_and_individual_failures() {
        use ethabi::Token;
        let chain = mock_rpc(|req| {
            let tx = &req["params"][0];
            assert_eq!(req["method"], "eth_call");
            assert_eq!(tx["to"], "0xca11bde05977b3631167028862be2a173976ca11");
            let data = tx["data"].as_str().unwrap();
            assert!(data.starts_with("0x82ad56cb"));
            assert!(data.contains("c87b56dd") && data.contains("0e89341c"));
            let outputs = (0..4)
                .map(|i| {
                    Token::Tuple(vec![
                        Token::Bool(i != 2),
                        Token::Bytes(ethabi::encode(&[Token::String(format!("uri-{i}"))])),
                    ])
                })
                .collect();
            json!(format!(
                "0x{}",
                hex::encode(ethabi::encode(&[Token::Array(outputs)]))
            ))
        });
        let mut tokens = (0..4)
            .map(|i| TokenId {
                contract: CONTRACT.into(),
                id: i.to_string(),
                multi: i % 2 == 0,
            })
            .collect::<Vec<_>>();
        tokens.insert(
            1,
            TokenId {
                contract: ENS_REGISTRAR.into(),
                id: "42".into(),
                multi: false,
            },
        );
        let results = chain.token_uris(&tokens).unwrap();
        assert_eq!(results[0].as_deref().unwrap(), "uri-0");
        assert_eq!(
            results[1].as_deref().unwrap(),
            format!("https://metadata.ens.domains/mainnet/{ENS_REGISTRAR}/42")
        );
        assert_eq!(results[2].as_deref().unwrap(), "uri-1");
        assert!(results[3].is_err());
        assert_eq!(results[4].as_deref().unwrap(), "uri-3");
    }

    #[test]
    fn incomplete_index_falls_back_to_contract_ids() {
        let c = routed_chain("", "", |n, req| {
            if n == 0 {
                assert_eq!(req.method(), "GET");
                return Ok((
                    200,
                    json!({"status":"completed","tokens":[{"tokenId":"042"},{"tokenId":"42"}]}),
                ));
            }
            let rpc: Value = serde_json::from_reader(req.into_body().into_reader()).unwrap();
            let input = rpc["params"][0]["data"].as_str().unwrap();
            let word = match n {
                1 => {
                    assert_eq!(input, "0x18160ddd");
                    2
                }
                2 => {
                    assert!(input.starts_with("0x4f6ccce7"));
                    42
                }
                3 => {
                    assert!(input.ends_with('1'));
                    917
                }
                _ => panic!("Unexpected extra RPC request"),
            };
            Ok((200, json!({"result":format!("0x{word:064x}")})))
        });
        let (tokens, notes) = c.discover(CONTRACT, false, false, |_| {}).unwrap();
        assert_eq!(
            tokens.iter().map(|t| t.id.as_str()).collect::<Vec<_>>(),
            ["42", "917"]
        );
        assert_eq!(notes, "Contract enumeration");
    }

    #[test]
    fn duplicate_enumeration_uses_index_and_logs_without_claiming_completeness() {
        let c = routed_chain("", "", |n, req| {
            if n == 0 {
                return Ok((
                    200,
                    json!({"status":"completed","tokens":[{"tokenId":"42"}]}),
                ));
            }
            let rpc: Value = serde_json::from_reader(req.into_body().into_reader()).unwrap();
            let result = match rpc["method"].as_str().unwrap() {
                "eth_call" => json!(format!("0x{:064x}", if n == 1 { 5 } else { 42 })),
                "eth_blockNumber" => json!("0x0"),
                "eth_getLogs" => json!([{"address":CONTRACT,"topics":[null,null,null,"0x3"]}]),
                _ => panic!("Unexpected RPC request"),
            };
            Ok((200, json!({"result":result})))
        });
        let (tokens, notes) = c.discover(CONTRACT, false, false, |_| {}).unwrap();
        assert_eq!(
            tokens.iter().map(|t| t.id.as_str()).collect::<Vec<_>>(),
            ["3", "42"]
        );
        assert!(notes.contains("Incomplete"));
    }

    #[test]
    fn editions_do_not_compare_token_count_to_copy_supply() {
        let c = routed_chain("", "", |n, req| {
            assert_eq!(n, 0);
            assert_eq!(req.method(), "GET");
            Ok((
                200,
                json!({"status":"completed","tokens":[{"tokenId":"0007"}]}),
            ))
        });
        let (tokens, _) = c.discover(CONTRACT, false, true, |_| {}).unwrap();
        assert_eq!(tokens[0].id, "7");
        assert!(tokens[0].multi);
    }

    #[test]
    fn collection_enumeration_is_not_assumed_sequential() {
        let c = mock_rpc(|req| {
            let data = req["params"][0]["data"].as_str().unwrap();
            let id = if data == "0x18160ddd" {
                2
            } else if data.ends_with('0') {
                42
            } else {
                917
            };
            json!(format!("0x{id:064x}"))
        });
        let (items, _) = c.discover(CONTRACT, false, false, |_| {}).unwrap();
        assert_eq!([&items[0].id, &items[1].id], ["42", "917"]);
        c.stop.store(true, Ordering::Release);
        assert!(c.discover(CONTRACT, false, false, |_| {}).is_err());
    }

    #[test]
    fn embedded_web_and_arweave_art_never_become_kubo_arguments() {
        let t = TokenId {
            contract: CONTRACT.into(),
            id: "7".into(),
            multi: true,
        };
        let tx = "HNrSPoJLkzNDXSWwREhYbI6jy-wvCsv2TPT1TrQfhXo";
        let w = work(
            &t,
            "Demo",
            Some(format!("https://arweave.net/{tx}/meta/7.json")),
            &json!({"image":"../image.png","animation_url":format!("ar://{tx}/movie.mp4"),
                    "properties":{"files":[{"uri":format!("ipfs://{ROOT}/{{id}}.png")}]}}),
        )
        .unwrap();
        assert_eq!(w.image, format!("https://arweave.net/{tx}/image.png"));
        assert_eq!(w.location(), "Arweave");
        assert_eq!(w.paths, [format!("{ROOT}/{:064x}.png", 7)]);
        let w = work(
            &t,
            "Web",
            Some("https://example.org/metadata/7".into()),
            &json!({"image":"../image.jpg"}),
        )
        .unwrap();
        assert!(w.paths.is_empty());
        assert_eq!(w.location(), "Web");
        let w = work(
            &t,
            "Onchain",
            None,
            &json!({"image_data":"<svg/>","animation_url":"data:text/html,%3Ccanvas%3E"}),
        )
        .unwrap();
        assert!(w.paths.is_empty());
        assert_eq!(w.location(), "Onchain");
        assert_eq!(media::inline(&w.image, 1024).unwrap(), b"<svg/>");
        assert_eq!(media::inline(w.media(), 1024).unwrap(), b"<canvas>");
    }

    #[test]
    #[ignore = "uses the bundled offline Kubo"]
    fn account_import_pins_only_ipfs_and_reopens_inline_art() {
        use crate::library::{Engine as Worker, Snapshot, Store};
        let home = tempfile::tempdir().unwrap();
        let daemon = kubo::Daemon::start(home.path(), true).unwrap();
        let add = |name: &str, data: &[u8]| crate::tests::local_add(home.path(), name, data);
        let cover = add("cover", b"<svg xmlns='http://www.w3.org/2000/svg'/>");
        let extra = add("extra", b"bonus file");
        let independent = add("independent", b"other");
        daemon.node.pin(&independent, "keep").unwrap();
        let metadata=add("metadata",&serde_json::to_vec(&json!({
            "name":"Mixed","image":format!("ipfs://{cover}"),"properties":{"files":[format!("ipfs://{extra}")]},
            "animation_url":"https://example.com/film.mp4"
        })).unwrap());
        let meta_uri = format!("ipfs://{metadata}");
        let mut c = mock_rpc(move |req| {
            let data = req["params"][0]["data"].as_str().unwrap();
            let text=match data.as_bytes().last() {
                Some(b'1')=>meta_uri.clone(),
                Some(b'2')=>format!("data:application/json;base64,{}",base64::engine::general_purpose::STANDARD.encode(
                    json!({"name":"Embedded","image_data":"<svg><circle r='6'/></svg>"}).to_string())),
                _=>"data:application/json,%7B%22image%22%3A%22ar%3A%2F%2FHNrSPoJLkzNDXSWwREhYbI6jy-wvCsv2TPT1TrQfhXo%22%7D".into()
            };
            json!(format!(
                "0x{}",
                hex::encode(ethabi::encode(&[ethabi::Token::String(text)]))
            ))
        });
        c.archive = Some(home.path().to_owned());
        let tokens: Vec<_> = (1..=3)
            .map(|id| TokenId {
                contract: CONTRACT.into(),
                id: id.to_string(),
                multi: id == 3,
            })
            .collect();
        let path = home.path().join("db");
        let db = Store::open(&path).unwrap();
        let mut lib = db.load().unwrap();
        lib.add(
            tokens.iter().map(|t| Work::pending(t, "Test")).collect(),
            None,
            Default::default(),
        );
        let missing = c
            .portfolio(
                &daemon.node,
                &tokens,
                &HashMap::from([(CONTRACT.into(), "Test".into())]),
                |batch, _| {
                    lib.add(batch, None, Default::default());
                },
            )
            .unwrap();
        assert_eq!(missing, 0);
        assert_eq!(lib.items.len(), 3);
        assert_eq!(lib.items[0].work.location(), "Web");
        assert_eq!(lib.items[1].work.location(), "Onchain");
        assert_eq!(lib.items[2].work.location(), "Arweave");
        assert_eq!(lib.items[0].work.paths.len(), 3);
        db.save(&lib).unwrap();
        let mut lib = db.load().unwrap();
        let mut worker = Worker {
            local: daemon.node.clone(),
            db,
            snap: Snapshot::default(),
            revision: Default::default(),
        };
        worker.reconcile(&lib, 0, |_| {}).unwrap();
        let pins = daemon.node.pins().unwrap();
        for path in [&cover, &extra, &metadata] {
            assert_eq!(pins[path], lib.tag);
        }
        assert_eq!(pins.values().filter(|v| *v == &lib.tag).count(), 3);
        let uri = lib.items[1].work.media();
        assert!(uri.starts_with("inline:"));
        assert!(crate::viewer::artwork(&daemon.node, home.path(), uri, uri, false).is_ok());
        lib.hidden.insert(CONTRACT.into(), "Test".into());
        worker.reconcile(&lib, 0, |_| {}).unwrap();
        assert_eq!(daemon.node.pins().unwrap(), pins);
        lib.remove_collection(CONTRACT);
        worker.reconcile(&lib, 0, |_| {}).unwrap();
        let pins = daemon.node.pins().unwrap();
        assert_eq!(pins[&independent], "keep");
        assert!(!pins.contains_key(&cover));
    }
}
