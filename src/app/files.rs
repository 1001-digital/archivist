use super::*;
use rune_kit_core::SortDir;

pub const PAGE: usize = 100;

pub struct FileRow {
    pub id: String,
    pub file: File,
    pub artwork: Option<usize>,
}

impl State {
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
