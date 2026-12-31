mod local;

use anyhow::{Context, Result, anyhow, bail, ensure};
use serde_json::Value;
use std::{
    collections::BTreeMap,
    fs,
    io::Read,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    time::Duration,
};
use url::Url;

pub fn client(seconds: u64) -> ureq::Agent {
    ureq::Agent::config_builder()
        .proxy(None)
        .max_redirects(0)
        .timeout_global(Some(Duration::from_secs(seconds)))
        .build()
        .into()
}
/// Accept immutable IPFS addresses only. Never fetch the host of a pasted gateway URL.
pub fn path(input: &str) -> Option<String> {
    let s = input.trim();
    let raw = if s.starts_with("https://") || s.starts_with("http://") {
        let u = Url::parse(s).ok()?;
        if let Some((cid, _)) = u.host_str()?.split_once(".ipfs.") {
            format!("{cid}{}", u.path())
        } else {
            u.path().strip_prefix("/ipfs/")?.to_owned()
        }
    } else {
        s.trim_start_matches("ipfs://")
            .trim_start_matches('/')
            .trim_start_matches("ipfs/")
            .to_owned()
    };
    let raw = raw.split(['?', '#']).next()?.trim_end_matches('/');
    let mut segs = raw.split('/');
    let root = segs.next()?;
    if root.len() > 256 || root.parse::<cid::Cid>().is_err() {
        return None;
    }
    let mut result = root.to_owned();
    for piece in segs {
        let v = percent_encoding::percent_decode_str(piece)
            .decode_utf8()
            .ok()?;
        if v.is_empty() || matches!(v.as_ref(), "." | "..") || v.contains(['/', '\\', '\0']) {
            return None;
        }
        result.push('/');
        result.push_str(&v);
    }
    Some(result)
}
pub fn local_url(s: &str) -> Result<String> {
    let u = Url::parse(s)?;
    ensure!(
        u.scheme() == "http"
            && matches!(u.host_str(), Some("127.0.0.1" | "localhost" | "[::1]"))
            && u.port().is_some()
            && u.path() == "/"
            && u.username().is_empty()
            && u.password().is_none()
            && u.query().is_none()
            && u.fragment().is_none(),
        "Use a local Kubo API such as http://127.0.0.1:5001"
    );
    Ok(u.as_str().trim_end_matches('/').to_owned())
}
#[derive(Clone, Debug)]
pub struct Node(pub String);
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct File {
    pub cid: String,
    pub name: String,
    pub size: u64,
    pub dir: bool,
    #[serde(default)]
    pub mime: Option<String>,
}
impl File {
    pub fn html(&self) -> bool {
        self.mime.as_deref() == Some("text/html")
    }
    pub fn json(&self) -> bool {
        self.mime.as_deref() == Some("application/json")
    }
    pub fn image_type(&self) -> Option<&str> {
        self.mime
            .as_deref()?
            .strip_prefix("image/")?
            .split('+')
            .next()
    }
}
impl Node {
    pub fn file_type(&self, file: &File) -> Result<&'static str> {
        if file.dir {
            let index = format!("{}/index.html", file.cid);
            return Ok(match self.local_prefix(&index) {
                Ok(bytes) if crate::viewer::mime("index.html", &bytes) == "text/html" => {
                    "text/html"
                }
                _ => "inode/directory",
            });
        }
        let prefix = self.local_prefix(&file.cid)?;
        Ok(crate::viewer::mime(&file.name, &prefix))
    }
    pub fn read(
        &self,
        op: &str,
        args: &[(&str, &str)],
        limit: u64,
        seconds: u64,
    ) -> Result<Vec<u8>> {
        let mut u = Url::parse(&format!("{}/api/v0/{op}", self.0))?;
        u.query_pairs_mut().extend_pairs(args.iter().copied());
        let res = client(seconds)
            .post(u.as_str())
            .config()
            .http_status_as_error(false)
            .build()
            .send_empty()?;
        let status = res.status();
        let mut bytes = Vec::new();
        res.into_body()
            .into_reader()
            .take(limit + 1)
            .read_to_end(&mut bytes)?;
        ensure!(
            bytes.len() as u64 <= limit,
            "File exceeds the preview limit"
        );
        if !status.is_success() {
            let v = serde_json::from_slice::<Value>(&bytes).unwrap_or_default();
            bail!(
                "Kubo {op}: {}",
                v["Message"].as_str().unwrap_or("request failed")
            )
        }
        Ok(bytes)
    }
    pub fn rpc(&self, op: &str, args: &[(&str, &str)], seconds: u64) -> Result<Value> {
        Ok(serde_json::from_slice(&self.read(
            op,
            args,
            64 << 20,
            seconds,
        )?)?)
    }
    pub fn id(&self) -> Result<String> {
        self.rpc("id", &[], 3)?["ID"]
            .as_str()
            .map(String::from)
            .context("No node ID")
    }
    pub fn stat(&self, path: &str) -> Result<File> {
        self.stat_mode(path, false)
    }
    pub fn stat_mode(&self, path: &str, offline: bool) -> Result<File> {
        let v = self.rpc(
            "files/stat",
            &[
                ("arg", &format!("/ipfs/{path}")),
                ("offline", if offline { "true" } else { "false" }),
            ],
            30,
        )?;
        let cid = v["Hash"].as_str().context("Missing CID")?.to_owned();
        ensure!(cid.parse::<cid::Cid>().is_ok(), "Invalid CID from node");
        let name = path.rsplit('/').next().unwrap_or(path).to_owned();
        let dir = v["Type"] == "directory";
        Ok(File {
            cid,
            name,
            dir,
            mime: None,
            size: v[if dir { "CumulativeSize" } else { "Size" }]
                .as_u64()
                .unwrap_or(0),
        })
    }
    pub fn list(&self, cid: &str) -> Result<Vec<File>> {
        let v = self.rpc("ls", &[("arg", cid)], 30)?;
        Ok(v["Objects"][0]["Links"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|l| {
                Some(File {
                    cid: l["Hash"].as_str()?.into(),
                    name: l["Name"].as_str()?.into(),
                    size: l["Size"].as_u64().unwrap_or_default(),
                    dir: l["Type"] == 1,
                    mime: None,
                })
            })
            .collect())
    }
    pub fn pins(&self) -> Result<BTreeMap<String, String>> {
        let mut all = BTreeMap::new();
        for kind in ["recursive", "direct"] {
            let v = self.rpc("pin/ls", &[("type", kind), ("names", "true")], 15)?;
            if let Some(map) = v["Keys"].as_object() {
                for (cid, item) in map {
                    ensure!(cid.parse::<cid::Cid>().is_ok(), "Unexpected pin CID");
                    all.insert(cid.clone(), item["Name"].as_str().unwrap_or("").into());
                }
            }
        }
        Ok(all)
    }
    pub fn pin(&self, cid: &str, tag: &str) -> Result<()> {
        let v = self.rpc(
            "pin/add",
            &[("arg", cid), ("recursive", "true"), ("name", tag)],
            120,
        )?;
        ensure!(
            v["Pins"]
                .as_array()
                .is_some_and(|p| p.iter().any(|k| k == cid)),
            "Pin was not acknowledged"
        );
        Ok(())
    }
    pub fn unpin(&self, cid: &str) -> Result<()> {
        self.rpc("pin/rm", &[("arg", cid)], 20)?;
        Ok(())
    }
    pub fn cat(&self, cid: &str, max: u64) -> Result<Vec<u8>> {
        self.read("cat", &[("arg", cid)], max, 45)
    }
    pub fn local_prefix(&self, cid: &str) -> Result<Vec<u8>> {
        self.read(
            "cat",
            &[("arg", cid), ("offline", "true"), ("length", "4096")],
            4096,
            5,
        )
    }
}
pub fn executable() -> PathBuf {
    if let Some(p) = std::env::var_os("ARCHIVIST_KUBO") {
        return p.into();
    }
    if let Ok(p) = std::env::current_exe() {
        let b = p.with_file_name("ipfs");
        if b.is_file() {
            return b;
        }
    }
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(".build/kubo/ipfs")
}
pub struct Daemon {
    child: Child,
    pub node: Node,
}
impl Daemon {
    pub fn running(&mut self) -> bool {
        matches!(self.child.try_wait(), Ok(None))
    }
    pub fn start(repo: &Path, offline: bool) -> Result<Self> {
        Self::launch(repo, offline, None)
    }
    pub fn reopen(repo: &Path, offline: bool, peer: &str) -> Result<Self> {
        Self::launch(repo, offline, Some(peer))
    }
    fn launch(repo: &Path, offline: bool, peer: Option<&str>) -> Result<Self> {
        let cmd = || {
            let mut c = Command::new(executable());
            c.env("IPFS_PATH", repo).stdin(Stdio::null());
            c
        };
        let config = repo.join("config");
        if !config.exists() {
            ensure!(peer.is_none(), "Missing local IPFS identity");
            fs::create_dir_all(repo)?;
            ensure!(
                cmd()
                    .arg("init")
                    .output()
                    .context("Install Kubo with scripts/kubo.sh")?
                    .status
                    .success(),
                "Could not initialize the desktop repository"
            );
            let mut j: Value = serde_json::from_slice(&fs::read(&config)?)?;
            j["Addresses"]["API"] = "/ip4/127.0.0.1/tcp/0".into();
            j["Addresses"]["Gateway"] = "/ip4/127.0.0.1/tcp/0".into();
            j["Addresses"]["Swarm"] = serde_json::json!([
                "/ip4/0.0.0.0/tcp/0",
                "/ip4/0.0.0.0/udp/0/quic-v1",
                "/ip6/::/tcp/0",
                "/ip6/::/udp/0/quic-v1"
            ]);
            fs::write(&config, serde_json::to_vec_pretty(&j)?)?;
        }
        let expect =
            serde_json::from_slice::<Value>(&fs::read(&config)?)?["Identity"]["PeerID"].clone();
        if let Some(peer) = peer {
            ensure!(
                !peer.is_empty() && expect == peer,
                "Unexpected local IPFS identity"
            );
        }
        let log = fs::File::create(repo.join("desktop.log"))?;
        let mut c = cmd();
        c.arg("daemon").arg("--migrate=false");
        if offline {
            c.arg("--offline");
        }

        #[cfg(target_os = "linux")]
        if peer.is_some() {
            use rustix::process::{Signal, getppid, set_parent_process_death_signal};
            use std::os::unix::process::CommandExt;
            // Rune can terminate a slow replacement before its first frame.
            // Only the replacement's main thread launches Kubo in this mode.
            let parent = rustix::process::getpid();
            // SAFETY: the post-fork callback only makes raw process syscalls.
            unsafe {
                c.pre_exec(move || {
                    set_parent_process_death_signal(Some(Signal::TERM))?;
                    if getppid() != Some(parent) {
                        return Err(std::io::ErrorKind::Interrupted.into());
                    }
                    Ok(())
                });
            }
        }
        let mut child = c.stdout(log.try_clone()?).stderr(log).spawn()?;
        for _ in 0..180 {
            std::thread::sleep(Duration::from_millis(100));
            if let Some(status) = child.try_wait()? {
                bail!("Kubo exited ({status}). Check desktop.log")
            }
            if let Ok(s) = fs::read_to_string(repo.join("api"))
                && let Some(port) = s.trim().strip_prefix("/ip4/127.0.0.1/tcp/")
                && let Ok(port) = port.parse::<u16>()
            {
                let node = Node(format!("http://127.0.0.1:{port}"));
                if let Ok(id) = node.id()
                    && expect == id
                {
                    return Ok(Self { node, child });
                }
            }
        }
        let _ = child.kill();
        let _ = child.wait();
        Err(anyhow!("Kubo failed to open a local RPC port"))
    }
}
impl Drop for Daemon {
    fn drop(&mut self) {
        if self.child.try_wait().ok().flatten().is_some() {
            return;
        }
        let _ = self.node.read("shutdown", &[], 4096, 2);
        for _ in 0..40 {
            if self.child.try_wait().ok().flatten().is_some() {
                return;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Node {
    /// Move verified blocks directly between loopback nodes. Import without
    /// pinning so the destination can apply the library's ownership tag.
    pub fn copy_from(&self, source: &Node, cid: &str) -> Result<()> {
        let car = client(600)
            .post(format!("{}/api/v0/dag/export", source.0))
            .query("arg", cid)
            .query("offline", "true")
            .send_empty()?
            .into_body()
            .into_reader();
        let boundary = format!(
            "archivist-{:016x}",
            getrandom::u64().map_err(|_| anyhow!("No system randomness"))?
        );
        let start = format!(
            "--{boundary}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"blocks.car\"\r\nContent-Type: application/vnd.ipld.car\r\n\r\n"
        );
        let end = format!("\r\n--{boundary}--\r\n");
        let mut payload = start.as_bytes().chain(car).chain(end.as_bytes());
        let res = client(600)
            .post(format!("{}/api/v0/dag/import", self.0))
            .query("pin-roots", "false")
            .header(
                "Content-Type",
                format!("multipart/form-data; boundary={boundary}"),
            )
            .send(ureq::SendBody::from_reader(&mut payload))?;
        let _ = res.into_body().read_to_vec()?;
        Ok(())
    }
}
