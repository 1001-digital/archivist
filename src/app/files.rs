use super::*;
use rune_kit_core::SortDir;

pub const PAGE: usize = 100;

pub struct FileRow {
    pub id: String,
    pub file: File,
    pub artwork: Option<usize>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LocalPin {
    pub items: Vec<(PathBuf, bool)>,
    pub dropped: bool,
}

impl LocalPin {
    fn from_paths(paths: Vec<PathBuf>, dropped: bool) -> Result<Self> {
        let mut items = Vec::new();
        let mut seen = HashSet::new();
        for path in paths {
            let path: PathBuf = path.components().collect();
            if !seen.insert(path.clone()) {
                continue;
            }
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            let kind = std::fs::symlink_metadata(&path)
                .map_err(|e| anyhow::anyhow!("Check that “{name}” exists and is readable. {e}"))?
                .file_type();
            ensure!(
                kind.is_file() || kind.is_dir(),
                "Choose regular files and folders. “{name}” is a link or special file."
            );
            items.push((path, kind.is_dir()));
        }
        Ok(Self { items, dropped })
    }
}

impl State {
    pub fn new_pin_request(&mut self) -> u64 {
        // Closing the pipe dismisses any outstanding GTK picker.
        #[cfg(target_os = "linux")]
        self.picker.take();
        self.pin_request += 1;
        self.pin_request
    }

    pub fn can_drop_files(&self) -> bool {
        self.tab == Tab::Files
            && self.panel == Panel::None
            && self.scan.is_none()
            && !self.importing
            && self.opening_folder.is_none()
    }

    pub fn drop_files(&mut self, paths: &[PathBuf]) {
        self.drop_hover = false;
        if self.can_drop_files() {
            self.review_local(paths.to_vec(), true);
        }
    }

    pub fn review_local(&mut self, paths: Vec<PathBuf>, dropped: bool) {
        if paths.is_empty() {
            return;
        }
        // Selections can include slow mounted volumes. Only inspect the root types here.
        // Reading file contents and starting Kubo's add command require confirmation.
        let request = self.new_pin_request();
        let h = self.h.clone();
        if dropped {
            self.notice = "Checking dropped items…".into();
        } else {
            self.field_error = None;
            self.notice.clear();
        }
        thread::spawn(move || {
            let result = LocalPin::from_paths(paths, dropped);
            h.update(move |s, tx| {
                let ready = if dropped {
                    s.can_drop_files()
                } else {
                    s.panel == Panel::Pin && s.scan.is_none()
                };
                if request != s.pin_request || !ready {
                    return;
                }
                match result {
                    Ok(selection) => {
                        if dropped {
                            s.show(Panel::Pin, tx);
                        }
                        s.local_pin = Some(selection);
                        tx.focus("change-pin", true);
                    }
                    Err(e) if dropped => s.notice = e.to_string(),
                    Err(e) => s.field_error = Some(("pin-picker", e.to_string())),
                }
            });
        });
    }

    pub fn pin_local(&mut self) {
        let Some(selection) = &self.local_pin else {
            return;
        };
        let total = selection.items.len();
        if self.panel != Panel::Pin || self.scan.is_some() || total == 0 {
            return;
        }
        let Some(node) = self.node.clone() else {
            self.notice = "Wait for the local node to start, then try again.".into();
            return;
        };
        let cancel = Arc::new(AtomicBool::new(false));
        self.scan = Some(cancel.clone());
        self.notice.clear();
        self.pin_next(node, cancel, total);
    }

    fn pin_next(&mut self, node: Node, cancel: Arc<AtomicBool>, total: usize) {
        let Some(selection) = &self.local_pin else {
            return;
        };
        let (path, directory) = selection.items[0].clone();
        let current = total - selection.items.len() + 1;
        self.progress = if total > 1 {
            format!("Adding to IPFS · {current} of {total}")
        } else if directory {
            "Adding folder to IPFS…".into()
        } else {
            "Adding file to IPFS…".into()
        };
        let root = self.root.clone();
        let h = self.h.clone();
        thread::spawn(move || {
            let result = node.add_local(&root, &path, directory, &cancel);
            h.update(move |s, tx| {
                if cancel.load(Ordering::Acquire) {
                    return;
                }
                let file = match result {
                    Ok(file) => file,
                    Err(e) => {
                        s.cancel_scan();
                        let name = path.file_name().unwrap_or_default().to_string_lossy();
                        s.notice = format!("Could not add “{name}” to IPFS. {e:#}");
                        tx.focus("change-pin", true);
                        return;
                    }
                };
                let cid = file.cid.clone();
                if let Err(e) = s.manage_file(file) {
                    s.cancel_scan();
                    s.notice = format!(
                        "Could not save this pin. Check available disk space and try again. {e}"
                    );
                    tx.focus("pin-local", true);
                    return;
                }
                // Save each pin before adding the next. Stop and Retry only affect
                // the remaining selection, even if a later file becomes unreadable.
                if current == total {
                    s.reveal_pin(&cid, tx);
                } else if let Some(selection) = &mut s.local_pin {
                    selection.items.remove(0);
                    s.pin_next(node, cancel, total);
                }
            });
        });
    }

    fn reveal_pin(&mut self, cid: &str, tx: &mut Tx) {
        self.query.clear();
        self.goto(Tab::Files);
        if let Some(i) = self.file_rows().iter().position(|row| row.file.cid == cid) {
            let id = self.file_rows()[i].id.clone();
            if self.file_page != i / PAGE {
                self.file_page = i / PAGE;
                self.load_thumbs();
            }
            self.file_table.reveal(id, tx);
            tx.focus("files-list", true);
        }
    }

    pub(super) fn manage_file(&mut self, file: File) -> Result<()> {
        let cid = &file.cid;
        if let Some(entry) = self
            .lib
            .items
            .iter_mut()
            .find(|e| e.work.token.is_none() && e.work.fingerprint == *cid)
        {
            entry.paused = false;
            if entry.work.title == *cid {
                entry.work.title.clone_from(&file.name);
            }
        } else {
            let work = Work {
                title: file.name.clone(),
                paths: vec![cid.clone()],
                image: cid.clone(),
                fingerprint: cid.clone(),
                ..Default::default()
            };
            self.lib.add(vec![work], None, Default::default());
        }
        if let Err(e) = self.db.save_pin(&self.lib, &file) {
            self.lib = self.db.load()?;
            return Err(e);
        }
        self.jobs_page = 0;
        self.snap.files.insert(cid.clone(), file);
        self.file_rows.take();
        self.retry();
        Ok(())
    }

    pub fn current_folder(&self) -> Option<&File> {
        self.folders.last().map(|(folder, _)| folder)
    }

    pub fn enter_folder(&mut self, folder: File, files: Vec<File>, tx: &mut Tx) {
        self.folders.push((folder, files));
        self.file_page = 0;
        self.file_table.reset_selection();
        self.panel = Panel::None;
        self.notice.clear();
        tx.scroll_to_instant("files-list/viewport", 0., 0.);
        self.load_thumbs();
    }

    // Invalidated together with the thumbnail requests on library, folder, query or sort changes.
    pub fn file_rows(&self) -> &[FileRow] {
        self.file_rows.get_or_init(|| {
            let files = if let Some((_, children)) = self.folders.last() {
                children.clone()
            } else {
                self.snap
                    .visible(&self.lib)
                    .into_iter()
                    .map(|(f, _)| f)
                    .collect()
            };
            let term = self.query.text.to_lowercase();
            let folder = self
                .folders
                .iter()
                .map(|(f, _)| (&f.name, &f.cid))
                .collect::<Vec<_>>();
            let folder = format!("{folder:?}");
            let mut entries = HashMap::new();
            for (i, e) in self.lib.items.iter().enumerate() {
                for path in &e.work.paths {
                    if let Some(f) = self.snap.files.get(path) {
                        entries.insert(&f.cid, i);
                    }
                }
            }
            let mut rows: Vec<_> = files
                .into_iter()
                .filter(|f| {
                    term.is_empty()
                        || f.name.to_lowercase().contains(&term)
                        || f.cid.to_lowercase().contains(&term)
                })
                .map(|file| FileRow {
                    id: format!("{folder}/{:?}/{}", file.name, file.cid),
                    artwork: entries.get(&file.cid).copied(),
                    file,
                })
                .collect();
            rows.sort_by_cached_key(|r| {
                (!r.file.dir, r.file.name.to_lowercase(), r.file.cid.clone())
            });
            if self.file_table.sort() == Some(("name", SortDir::Descending)) {
                rows.reverse();
            }
            rows
        })
    }

    pub fn file_page_index(&self) -> usize {
        self.file_page
            .min(self.file_rows().len().saturating_sub(1) / PAGE)
    }
    pub fn page_files(&self) -> &[FileRow] {
        let start = self.file_page_index() * PAGE;
        let rows = self.file_rows();
        &rows[start..(start + PAGE).min(rows.len())]
    }
    pub fn parent_folder(&mut self) {
        self.opening_folder = None;
        if self.folders.pop().is_some() {
            self.file_page = 0;
            self.file_table.reset_selection();
            self.load_thumbs();
        }
    }
}
