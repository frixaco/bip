use crate::Row;
use fff_search::{FilePicker, FilePickerOptions, FuzzySearchOptions, PaginationArgs, QueryParser};
use std::{path::PathBuf, sync::OnceLock};
use toml_edit::DocumentMut;

trait FileSearch: Send + Sync {
    fn search(&self, query: &str, limit: usize) -> Result<Vec<PathBuf>, String>;
}

pub struct FileSource {
    root: PathBuf,
    open_first: bool,
    index: OnceLock<Result<Box<dyn FileSearch>, String>>,
}

impl FileSource {
    pub(crate) fn configured(doc: &DocumentMut) -> Result<Option<Self>, String> {
        let Some(files) = doc.get("files") else {
            return Ok(None);
        };
        let Some(roots) = files.get("roots") else {
            return Ok(None);
        };
        let roots = roots.as_array().ok_or("Expected an array of file roots")?;
        if roots.is_empty() {
            return Ok(None);
        }
        if roots.len() > 1 {
            return Err("The prototype supports one file root".into());
        }
        let root = roots
            .get(0)
            .and_then(|v| v.as_str())
            .ok_or("Expected a directory path")?;
        let root = match root.strip_prefix("~/") {
            Some(relative) if relative.is_empty() || relative.starts_with('/') => {
                return Err("Choose a subfolder for file search".into());
            }
            Some(relative) => std::env::home_dir()
                .ok_or("Home folder unavailable")?
                .join(relative),
            None => PathBuf::from(root),
        };
        if !root.is_absolute() {
            return Err("Use an absolute path or ~/folder for file search".into());
        }
        let open_first = match files.get("enter").and_then(|v| v.as_str()) {
            None | Some("reveal") => false,
            Some("open") => true,
            _ => return Err("File Enter must be open or reveal".into()),
        };
        Ok(Some(Self {
            root,
            open_first,
            index: OnceLock::new(),
        }))
    }

    /// The first eligible query builds the snapshot off the UI thread.
    pub fn search(&self, input: &str) -> Result<Vec<Row>, String> {
        let query = input.trim();
        if query.len() > 256 || query.chars().count() < 3 {
            return Ok(vec![]);
        }
        let index = self
            .index
            .get_or_init(|| {
                Files::new(self.root.clone()).map(|files| Box::new(files) as Box<dyn FileSearch>)
            })
            .as_ref()
            .map_err(Clone::clone)?;
        Ok(index
            .search(query, 5)?
            .into_iter()
            .filter_map(|path| {
                let label = path.file_name()?.to_str()?.to_owned();
                let target = path.into_os_string().into_string().ok()?;
                let mut actions = vec!["reveal", "open", "path", "name"];
                if self.open_first {
                    actions.swap(0, 1);
                }
                Some(Row {
                    id: format!("file:{target}"),
                    label,
                    kind: "File",
                    group: "Files",
                    actions,
                    target,
                })
            })
            .collect())
    }
}

struct Files {
    picker: FilePicker,
}

impl Files {
    /// Build a single-root snapshot synchronously on the caller's worker thread.
    pub fn new(root: PathBuf) -> Result<Self, String> {
        let root = root.canonicalize().map_err(|e| e.to_string())?;
        if !root.is_dir() {
            return Err("File search needs a directory".into());
        }
        let mut picker = FilePicker::new(FilePickerOptions {
            base_path: root
                .into_os_string()
                .into_string()
                .map_err(|_| "Invalid UTF-8 root")?,
            watch: false,
            ..Default::default()
        })
        .map_err(|e| e.to_string())?;
        picker.collect_files().map_err(|e| e.to_string())?;

        // fff's default walker can't take custom rules. Remove from the in-memory
        // index once, before ranking, so excluded hits never consume the limit.
        for i in 0..picker.get_files().len() {
            let file = &picker.get_files()[i];
            let mut path = file.relative_path(&picker);
            path.make_ascii_lowercase();
            if path.split('/').any(excluded) {
                let absolute = file.absolute_path(&picker, picker.base_path());
                if !picker.remove_file_by_path(absolute) {
                    return Err("Could not exclude a file from the index".into());
                }
            }
        }
        Ok(Self { picker })
    }
}

fn excluded(name: &str) -> bool {
    name.starts_with('.')
        || matches!(name, "cache" | "caches" | "__pycache__" | "node_modules")
        || name.ends_with(".app")
        || name.ends_with(".photoslibrary")
        || name.ends_with(".photolibrary")
}

impl FileSearch for Files {
    fn search(&self, query: &str, limit: usize) -> Result<Vec<PathBuf>, String> {
        if limit == 0 {
            return Ok(Vec::new());
        }
        let results = self.picker.fuzzy_search(
            &QueryParser::default().parse(query),
            None,
            FuzzySearchOptions {
                pagination: PaginationArgs { offset: 0, limit },
                ..Default::default()
            },
        );
        // fff allows at least two typos even for three letters. Its matched
        // byte ranges let us enforce the app budget for plain ASCII words.
        let minimum = if query.bytes().all(|b| b.is_ascii_alphanumeric()) {
            query.len() - crate::catalog::typo_budget(query)
        } else {
            0
        };
        let mut paths: Vec<_> = results
            .items
            .into_iter()
            .zip(results.match_byte_offsets)
            .filter(|(_, ranges)| {
                ranges.iter().map(|(a, b)| (b - a) as usize).sum::<usize>() >= minimum
            })
            .map(|(file, _)| file.absolute_path(&self.picker, self.picker.base_path()))
            .collect();
        paths.sort_by_key(|p| !p.file_stem().is_some_and(|s| s.eq_ignore_ascii_case(query)));
        Ok(paths)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn excludes_hidden_and_generated_entries_before_limiting() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        fs::create_dir_all(root.join(".git/objects")).unwrap();
        fs::create_dir_all(root.join(".git/refs")).unwrap();
        fs::write(root.join(".git/HEAD"), "ref: refs/heads/main\n").unwrap();
        for path in [
            ".zshrc",
            ".private/quartz.md",
            "project/.secret",
            "Tools/Editor.app/Contents/quartz.md",
            "Pictures/Album.photoslibrary/quartz.md",
            "Pictures/Legacy.photolibrary/quartz.md",
            "Library/Caches/quartz.md",
            "project/cache/quartz.md",
            "project/__pycache__/quartz.md",
            "node_modules/pkg/quartz.md",
            "project/Node_Modules/pkg/quartz.md",
            "project/quartz-notes.md",
        ] {
            let path = root.join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, "").unwrap();
        }
        let files = Files::new(root.clone()).unwrap();
        let expected = [root.join("project/quartz-notes.md")];
        assert_eq!(files.search("", 100).unwrap(), expected);
        assert_eq!(files.search("*.md", 100).unwrap(), expected);
        assert_eq!(files.search("quartz.md", 1).unwrap(), expected);
    }

    #[test]
    fn returns_ranked_absolute_paths_and_honors_the_limit() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let expected = [root.join("quartz.md"), root.join("quartz-notes.md")];
        for path in &expected {
            fs::write(path, "").unwrap();
        }
        fs::create_dir(root.join("Studio")).unwrap();
        fs::write(root.join("Studio/Calendar reminders.txt"), "").unwrap();
        let files = Files::new(root).unwrap();
        assert_eq!(files.search("quartz", 5).unwrap(), expected);
        assert_eq!(files.search("quartz.md", 10).unwrap(), expected);
        assert_eq!(files.search("quatz.md", 1).unwrap(), expected[..1]);
        assert!(files.search("quartz", 0).unwrap().is_empty());
        assert!(files.search("unrelated", 10).unwrap().is_empty());
        assert!(Files::new(expected[0].clone()).is_err());
    }
}
