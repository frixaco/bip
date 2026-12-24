//! Resolve static ES imports on a virtual filesystem. Package metadata and
//! transitive imports must stay under the same Dir as the selected entry.
use super::manifest::read;
use cap_std::fs::Dir;
use oxc::{allocator::Allocator, parser::Parser, span::SourceType};
use oxc_resolver::{FileMetadata, FileSystem, ResolveError, ResolveOptions, ResolverGeneric};
use std::{
    io,
    path::{Path, PathBuf},
    sync::Arc,
};

const ROOT: &str = "/extension";

fn relative(path: &Path) -> io::Result<&str> {
    match path.strip_prefix(ROOT).ok().and_then(Path::to_str) {
        Some("") => Ok("."),
        Some(name) => Ok(name),
        None => Err(io::ErrorKind::NotFound.into()),
    }
}

struct Folder(Arc<Dir>);

impl FileSystem for Folder {
    fn new() -> Self {
        unreachable!("an extension resolver requires an open directory")
    }

    fn read(&self, path: &Path) -> io::Result<Vec<u8>> {
        self.read_to_string(path).map(String::into_bytes)
    }

    fn read_to_string(&self, path: &Path) -> io::Result<String> {
        read(&self.0, relative(path)?).map_err(io::Error::other)
    }

    fn metadata(&self, path: &Path) -> io::Result<FileMetadata> {
        let m = self.0.metadata(relative(path)?)?;
        Ok(FileMetadata::new(m.is_file(), m.is_dir(), false))
    }

    fn symlink_metadata(&self, path: &Path) -> io::Result<FileMetadata> {
        let m = self.0.symlink_metadata(relative(path)?)?;
        Ok(FileMetadata::new(
            m.is_file(),
            m.is_dir(),
            m.file_type().is_symlink(),
        ))
    }

    fn read_link(&self, path: &Path) -> Result<PathBuf, ResolveError> {
        Ok(self.0.read_link(relative(path)?)?)
    }

    fn canonicalize(&self, path: &Path) -> io::Result<PathBuf> {
        Ok(Path::new(ROOT).join(self.0.canonicalize(relative(path)?)?))
    }
}

#[derive(Debug, PartialEq)]
pub(super) struct Module {
    pub path: String,
    pub source: String,
}

pub(super) fn load(dir: Option<Dir>, path: String, source: String) -> Result<Vec<Module>, String> {
    let dir = dir.map(Arc::new);
    let resolver = std::cell::OnceCell::new();
    let mut bytes = source.len();
    let mut files = vec![Module { path, source }];
    // Resolve in source order. Assign an id before walking a dependency so
    // cycles and re-exports share a single module in the guest VM.
    let mut index = 0;
    while index < files.len() {
        let from = files[index].path.clone();
        let source = std::mem::take(&mut files[index].source);
        let mapped = rewrite(&from, &source, |specifier| {
            let dir = dir
                .as_ref()
                .ok_or("Only @bip/api is available to bundled extensions")?;
            if specifier.starts_with(['/', '\\'])
                || specifier.contains(':')
                || matches!(specifier.split('/').next(), Some("nsh" | "bip-native"))
            {
                return Err("Not an extension module".into());
            }
            let resolver = resolver.get_or_init(|| {
                ResolverGeneric::new_with_file_system(
                    Folder(dir.clone()),
                    ResolveOptions {
                        cwd: Some(ROOT.into()),
                        node_path: false,
                        builtin_modules: true,
                        condition_names: vec!["import".into(), "browser".into()],
                        main_fields: vec!["module".into(), "main".into()],
                        extensions: [".ts", ".tsx", ".js", ".jsx", ".mjs"]
                            .map(String::from)
                            .into(),
                        ..Default::default()
                    },
                )
            });
            let base = Path::new(ROOT).join(&from);
            let result = resolver
                .resolve(base.parent().unwrap(), specifier)
                .map_err(|e| e.to_string())?;
            let path = relative(result.path()).map_err(|e| e.to_string())?;
            if let Some(id) = files.iter().position(|file| file.path == path) {
                return Ok(id);
            }
            if !matches!(
                result.path().extension().and_then(|e| e.to_str()),
                Some("js" | "jsx" | "mjs" | "ts" | "tsx")
            ) {
                return Err("Expected a JavaScript or TypeScript ES module".into());
            }
            let source = read(dir, path)?;
            bytes += source.len();
            if files.len() >= 128 || bytes > 4 * 1024 * 1024 {
                return Err("Extension exceeds 128 modules or 4 MiB of source".into());
            }
            files.push(Module {
                path: path.into(),
                source,
            });
            Ok(files.len() - 1)
        })?;
        files[index].source = mapped;
        index += 1;
    }
    Ok(files)
}

fn rewrite(
    path: &str,
    source: &str,
    mut resolve: impl FnMut(&str) -> Result<usize, String>,
) -> Result<String, String> {
    let arena = Allocator::default();
    let kind = SourceType::from_path(path).map_err(|e| format!("{path}: {e}"))?;
    let parsed = Parser::new(&arena, source, kind).parse();
    let line_at = |offset: u32| {
        source
            .bytes()
            .take(offset as usize)
            .filter(|b| *b == b'\n')
            .count()
            + 1
    };
    if let Some(error) = parsed.diagnostics.first() {
        let line = error
            .labels
            .first()
            .map_or(1, |span| line_at(span.offset()));
        return Err(format!("{path}:{line}: {}", error.message));
    }
    let record = parsed.module_record;
    if let Some(request) = record.dynamic_imports.first() {
        return Err(format!(
            "{path}:{}: use static imports",
            line_at(request.span.start)
        ));
    }
    let mut requests = Vec::new();
    for (name, imports) in &record.requested_modules {
        if name.as_str() == "@bip/api" {
            continue;
        }
        for import in imports.iter().filter(|i| !i.is_type) {
            requests.push((import.span, name.as_str()));
        }
    }
    requests.sort_unstable_by_key(|(span, _)| span.start);
    let mut out = String::with_capacity(source.len());
    let mut at = 0;
    for (span, name) in requests {
        let id =
            resolve(name).map_err(|e| format!("{path}:{}: {name}: {e}", line_at(span.start)))?;
        out.push_str(&source[at..span.start as usize]);
        out.push_str(&format!("\"@bip/module/{id}\""));
        at = span.end as usize;
    }
    out.push_str(&source[at..]);
    Ok(out)
}
