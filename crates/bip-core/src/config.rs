//! The merged document contains only explicit settings. Defaults belong to the
//! consumers; in particular, an empty prototype profile must not index `~`.
mod schema;
mod watch;

pub use schema::schema;

use std::{
    collections::HashMap,
    fs,
    io::{self, Write},
    os::unix::fs::OpenOptionsExt,
    path::{Path, PathBuf},
};
use toml_edit::{Document, DocumentMut, Item, Table, Value};

#[derive(Debug, Clone)]
pub struct Config {
    pub doc: DocumentMut,
    path: PathBuf,
    host: String,
    sources: HashMap<(String, String), PathBuf>,
}

pub fn check(path: &Path, host: &str) -> Result<(), String> {
    Config::load(path, host).map(|_| ())
}

fn paths(path: &Path, host: &str) -> Result<Vec<PathBuf>, String> {
    let root = path.parent().ok_or("Expected a config.toml path")?;
    let fragments = root.join("config.d");
    let mut paths = vec![path.to_owned()];
    match fs::read_dir(&fragments) {
        Ok(entries) => {
            for entry in entries {
                let file = entry
                    .map_err(|e| format!("{}: {e}", fragments.display()))?
                    .path();
                if file.extension().is_some_and(|ext| ext == "toml") && !file.is_dir() {
                    paths.push(file);
                }
            }
            paths[1..].sort();
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound && !fragments.is_symlink() => {}
        Err(e) => return Err(format!("{}: {e}", fragments.display())),
    }
    paths.push(root.join("os/macos.toml"));
    if host.contains('/') {
        return Err("Expected a host name, not a path".into());
    }
    if !host.is_empty() {
        paths.push(root.join("hosts").join(format!("{host}.toml")));
    }
    Ok(paths)
}

#[derive(Clone, PartialEq)]
struct Layer {
    path: PathBuf,
    target: PathBuf,
    text: Option<String>,
}

impl Layer {
    fn read(path: PathBuf) -> Result<Self, String> {
        let target = match path.canonicalize() {
            Ok(target) => target,
            Err(e) if e.kind() == io::ErrorKind::NotFound && !path.is_symlink() => {
                return Ok(Self {
                    target: path.clone(),
                    path,
                    text: None,
                });
            }
            Err(e) => return Err(format!("{}: {e}", path.display())),
        };
        if !target.is_file() {
            return Err(format!("{}: expected a regular file", path.display()));
        }
        let text = fs::read_to_string(&target).map_err(|e| format!("{}: {e}", path.display()))?;
        Ok(Self {
            path,
            target,
            text: Some(text),
        })
    }

    fn replace(&self, contents: &str) -> io::Result<()> {
        let parent = self.target.parent().unwrap();
        fs::create_dir_all(parent)?;
        // Create next to the resolved file so rename is atomic and never
        // replaces the stow link. Never truncate a pre-existing staging file.
        let tmp = parent.join(format!(".bip-{}.tmp", std::process::id()));
        let mut file = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&tmp)?;
        let result = (|| {
            file.write_all(contents.as_bytes())?;
            if self.text.is_some() {
                file.set_permissions(fs::metadata(&self.target)?.permissions())?;
            }
            file.sync_all()?;
            if Self::read(self.path.clone()).as_ref() != Ok(self) {
                return Err(io::Error::other(
                    "Configuration changed while saving; try again",
                ));
            }
            fs::rename(&tmp, &self.target)
        })();
        if result.is_err() {
            let _ = fs::remove_file(tmp);
        }
        result
    }
}

fn layers(path: &Path, host: &str) -> Result<Vec<Layer>, String> {
    paths(path, host)?.into_iter().map(Layer::read).collect()
}

impl Config {
    pub fn load(path: &Path, host: &str) -> Result<Self, String> {
        Self::merge(&layers(path, host)?, host)
    }

    fn merge(layers: &[Layer], host: &str) -> Result<Self, String> {
        let mut doc = DocumentMut::new();
        let mut sources = HashMap::new();
        let mut chords = HashMap::new();
        for layer in layers {
            let Some(text) = &layer.text else { continue };
            let parsed = schema::validate(&layer.path, text, &mut chords)?;
            for (section, table) in parsed.iter() {
                let merged = doc.entry(section).or_insert(Item::Table(Table::new()));
                for (key, item) in table.as_table_like().unwrap().iter() {
                    merged[key] = item.clone();
                    sources.insert((section.to_owned(), key.to_owned()), layer.path.clone());
                }
            }
        }
        Ok(Self {
            doc,
            path: layers[0].path.clone(),
            host: host.to_owned(),
            sources,
        })
    }

    pub fn source(&self, section: &str, key: &str) -> PathBuf {
        self.sources
            .get(&(section.to_owned(), key.to_owned()))
            .unwrap_or(&self.path)
            .clone()
    }

    /// Removing an override reveals the previous layer. Re-read before editing
    /// so a stale palette never writes its own snapshot over an editor's save.
    pub fn set(&mut self, section: &str, key: &str, value: Option<Value>) -> Result<(), String> {
        let mut files = layers(&self.path, &self.host)?;
        let current = Self::merge(&files, &self.host)?;
        let path = current.source(section, key);
        let original = files.iter().find(|file| file.path == path).unwrap().clone();
        let text = original.text.as_deref().unwrap_or_default();
        let edited = edit(text, section, key, value)?;
        if edited == text {
            *self = current;
            return Ok(());
        }
        // Two symlinks can point to the same file. Validate the exact state
        // a fresh load will see before replacing that file.
        for file in &mut files {
            if file.target == original.target {
                file.text = Some(edited.clone());
            }
        }
        let updated = Self::merge(&files, &self.host)?;
        original
            .replace(&edited)
            .map_err(|e| format!("{}: {e}", path.display()))?;
        *self = updated;
        Ok(())
    }
}

fn edit(text: &str, section: &str, key: &str, value: Option<Value>) -> Result<String, String> {
    let doc = Document::parse(text).map_err(|e| e.to_string())?;
    let table = doc.get(section).and_then(Item::as_table_like);
    let existing = table.and_then(|table| table.get_key_value(key));
    if let Some((name, old)) = existing {
        // Splice only the value so spacing, comments, line endings and even
        // interleaved dotted keys outside the setting stay byte-for-byte intact.
        let range = old.span().unwrap();
        if let Some(mut value) = value {
            if old.is_str() && old.as_str() == value.as_str() {
                return Ok(text.to_owned());
            }
            value.decor_mut().clear();
            let mut result = text.to_owned();
            result.replace_range(range, &value.to_string());
            return Ok(result);
        }
        if doc[section].is_table() {
            let start = text[..name.span().unwrap().start]
                .rfind('\n')
                .map_or(0, |i| i + 1);
            let end = text[range.end..]
                .find('\n')
                .map_or(text.len(), |i| range.end + i + 1);
            return Ok(format!("{}{}", &text[..start], &text[end..]));
        }
    } else if value.is_none() {
        return Ok(text.to_owned());
    }
    let mut doc = doc.into_mut();
    let table = doc
        .entry(section)
        .or_insert(Item::Table(Table::new()))
        .as_table_like_mut()
        .unwrap();
    match value {
        Some(mut value) => {
            value.decor_mut().clear();
            table.insert(key, Item::Value(value));
        }
        None => {
            table.remove(key);
        }
    }
    let mut result = doc.to_string();
    if text.contains("\r\n") {
        result = result.replace('\n', "\r\n");
    }
    Ok(result)
}

#[cfg(test)]
mod tests;
