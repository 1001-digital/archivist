use super::{File, Node, executable};
use anyhow::{Context, Result, bail, ensure};
use std::{
    fs,
    path::{Path, PathBuf},
    process::{Child, Command, ExitStatus, Stdio},
    sync::atomic::{AtomicBool, Ordering},
    time::Duration,
};

fn check(cancel: &AtomicBool) -> Result<()> {
    ensure!(!cancel.load(Ordering::Relaxed), "Import cancelled");
    Ok(())
}

// Kubo normally stores symlinks, including the target path, in the public DAG.
// Check visible entries before handing the folder to its recursive importer.
fn check_folder(path: &Path, cancel: &AtomicBool) -> Result<()> {
    let mut pending = vec![path.to_owned()];
    while let Some(dir) = pending.pop() {
        check(cancel)?;
        for item in fs::read_dir(dir)? {
            check(cancel)?;
            let item = item?;
            if item.file_name().as_encoded_bytes().starts_with(b".") {
                continue;
            }
            let kind = item.file_type()?;
            if kind.is_dir() {
                pending.push(item.path());
            } else {
                ensure!(
                    kind.is_file(),
                    "Cannot add “{}”. Choose a folder without symbolic links or special files.",
                    item.file_name().to_string_lossy()
                );
            }
        }
    }
    Ok(())
}

fn wait_for_add(child: &mut Child, cancel: &AtomicBool) -> Result<ExitStatus> {
    loop {
        check(cancel)?;
        if let Some(status) = child.try_wait()? {
            return Ok(status);
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

impl Node {
    /// Add bytes to the bundled node. The library worker owns the subsequent pin.
    pub fn add_local(
        &self,
        data: &Path,
        path: &Path,
        directory: bool,
        cancel: &AtomicBool,
    ) -> Result<File> {
        check(cancel)?;
        let port = self
            .url
            .strip_prefix("http://127.0.0.1:")
            .and_then(|s| s.parse::<u16>().ok())
            .context("Local imports require the bundled node")?;
        // Strip a trailing slash so lstat cannot follow a directory symlink.
        let path: PathBuf = path.components().collect();
        let name = path.file_name().context("Choose a named file or folder")?;
        let kind = fs::symlink_metadata(&path)
            .context("Check that the selection still exists and is readable.")?
            .file_type();
        // A recursive add must never read our live repository or node identity.
        let selected = path.canonicalize()?;
        let data = data.canonicalize()?;
        ensure!(
            !selected.starts_with(&data) && !data.starts_with(&selected),
            "Choose a location separate from the Archivist data folder."
        );
        let mut cmd = Command::new(executable());
        // Keep CLI configuration separate from the user's default IPFS repo.
        cmd.env("IPFS_PATH", data.join("kubo"))
            .arg(format!("--api=/ip4/127.0.0.1/tcp/{port}"))
            .args(["add", "--quieter", "--pin=false", "--progress=false"]);
        if directory {
            ensure!(
                kind.is_dir(),
                "Choose a folder directly. Symbolic links are unsupported."
            );
            check_folder(&path, cancel)?;
            cmd.args(["--recursive", "--hidden=false"]);
        } else {
            ensure!(kind.is_file(), "Choose a regular file");
        }
        check(cancel)?;
        // --quieter writes only the final CID, so the pipe cannot fill while polling.
        let mut child = cmd
            .arg("--")
            .arg(&path)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .context("Could not start Kubo for import")?;
        let status = wait_for_add(&mut child, cancel).inspect_err(|_| {
            let _ = child.kill();
            let _ = child.wait();
        })?;
        if !status.success() {
            if self.id().is_err() {
                bail!("Wait for the local node to restart and try again.");
            }
            bail!(
                "Check that Archivist can read the selected files and that the disk has free space."
            );
        }
        let output = child.wait_with_output()?;
        let cid = std::str::from_utf8(&output.stdout)?.trim();
        ensure!(cid.parse::<cid::Cid>().is_ok(), "Invalid CID from Kubo");
        let mut file = self.stat_mode(cid, true)?;
        file.name = name.to_string_lossy().into_owned();
        file.mime = self.file_type(&file).ok().map(str::to_owned);
        check(cancel)?;
        Ok(file)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kubo::Daemon;
    use std::os::unix::{fs::symlink, net::UnixListener};

    #[test]
    fn reject_invalid_selections_before_import() -> Result<()> {
        let home = tempfile::tempdir()?;
        let data = tempfile::tempdir()?;
        let folder = home.path().join("folder");
        fs::create_dir(&folder)?;
        let file = home.path().join("file");
        fs::write(&file, "test")?;
        let node = Node::local("http://127.0.0.1:0".into());
        let cancel = AtomicBool::new(false);
        let error = |path: &Path, directory| {
            node.add_local(data.path(), path, directory, &cancel)
                .unwrap_err()
                .to_string()
        };
        assert!(error(&file, true).contains("folder"));
        assert!(error(&folder, false).contains("regular file"));
        let link = folder.join("link");
        symlink(&folder, &link)?;
        assert!(error(&link.join(""), true).contains("folder"));
        assert!(error(&folder, true).contains("symbolic links"));
        fs::remove_file(link)?;
        let _socket = UnixListener::bind(folder.join("socket"))?;
        assert!(error(&folder, true).contains("special files"));
        cancel.store(true, Ordering::Relaxed);
        assert_eq!(error(&file, false), "Import cancelled");
        Ok(())
    }

    #[test]
    #[ignore = "uses the bundled offline Kubo"]
    fn import_file_and_nested_folder_without_pinning() -> Result<()> {
        let home = tempfile::tempdir()?;
        let data = tempfile::tempdir()?;
        let daemon = Daemon::start(&data.path().join("kubo"), true)?;
        let node = &daemon.node;
        let cancel = AtomicBool::new(false);
        let folder = home.path().join("Web art");
        let assets = folder.join("my assets");
        fs::create_dir_all(assets.join("empty"))?;
        fs::write(folder.join("index.html"), "<html></html>")?;
        fs::write(assets.join(".hidden"), "private")?;
        fs::create_dir(folder.join(".hidden folder"))?;
        symlink(home.path(), folder.join(".hidden folder/link"))?;
        let path = assets.join("--my file.json");
        fs::write(&path, "{}")?;
        let file = node.add_local(data.path(), &path, false, &cancel)?;
        assert_eq!(file.name, "--my file.json");
        assert_eq!(file.size, 2);
        assert!(!file.dir);
        assert!(file.json());
        assert_eq!(node.cat(&file.cid, 2)?, b"{}");
        let root = node.add_local(data.path(), &folder, true, &cancel)?;
        assert_eq!(root.name, "Web art");
        assert!(root.dir && root.html());
        let files = node.list(&root.cid)?;
        assert_eq!(files.len(), 2);
        let dir = files.iter().find(|f| f.name == "my assets").unwrap();
        let nested = node.list(&dir.cid)?;
        assert_eq!(nested.len(), 2);
        assert!(nested.iter().any(|f| f.name == "empty" && f.dir));
        assert!(
            nested
                .iter()
                .any(|f| f.name == file.name && f.cid == file.cid)
        );
        let pins = node.pins()?;
        assert!(!pins.contains_key(&file.cid));
        assert!(!pins.contains_key(&root.cid));
        Ok(())
    }

    #[test]
    #[ignore = "uses the bundled Kubo CLI against a stalled loopback endpoint"]
    fn cancel_during_add() -> Result<()> {
        let socket = std::net::TcpListener::bind("127.0.0.1:0")?;
        let node = Node::local(format!("http://{}", socket.local_addr()?));
        let file = tempfile::NamedTempFile::new()?;
        let data = tempfile::tempdir()?;
        let cancel = AtomicBool::new(false);
        std::thread::scope(|scope| {
            scope.spawn(|| {
                std::thread::sleep(Duration::from_millis(150));
                cancel.store(true, Ordering::Relaxed);
            });
            let err = node
                .add_local(data.path(), file.path(), false, &cancel)
                .unwrap_err();
            assert_eq!(err.to_string(), "Import cancelled");
        });
        Ok(())
    }
}
