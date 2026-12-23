use bip_core::Catalog;
use bip_platform::{Desktop, Mac};
use nsh_core::prelude::*;
use std::{
    path::PathBuf,
    sync::{OnceLock, RwLock},
};

static CATALOG: OnceLock<RwLock<Catalog>> = OnceLock::new();

fn catalog() -> Result<&'static RwLock<Catalog>, String> {
    CATALOG.get().ok_or_else(|| "Catalog not ready".to_string())
}

fn file_rows(query: &str) -> Result<Vec<bip_core::Row>, String> {
    // Don't hold the catalog lock during indexing or ranking.
    let files = catalog()?.read().unwrap().files.clone();
    match files {
        Some(source) => source.search(query),
        None => Ok(Vec::new()),
    }
}

#[derive(Clone, Debug, JsObject)]
pub struct ResultRow {
    /// Stable result key.
    pub id: String,
    /// Primary text.
    pub label: String,
    /// Source name.
    pub kind: String,
    /// Section title.
    pub group: String,
    /// Available commands, primary first.
    pub actions: Vec<String>,
    /// Path, URL or calculator answer for copying.
    pub target: String,
}

impl From<bip_core::Row> for ResultRow {
    fn from(row: bip_core::Row) -> Self {
        Self {
            id: row.id,
            label: row.label,
            kind: row.kind.into(),
            group: row.group.into(),
            actions: row.actions.into_iter().map(String::from).collect(),
            target: row.target,
        }
    }
}

#[native_module("bip-native")]
fn native(registry: &mut Registry) {
    registry.module::<Bip>();
}

#[derive(Clone, Debug, JsObject)]
pub struct CatalogStatus {
    /// Is a file root configured?
    pub files: bool,
    /// An optional provider could not start.
    pub warning: Option<String>,
}

/// Local launcher kernel.
#[module]
pub struct Bip;

#[module]
impl Bip {
    /// Scan bundles once across UI reloads.
    pub async fn start() -> Result<CatalogStatus, String> {
        if CATALOG.get().is_none() {
            let loaded = blocking(|| {
                let home = std::env::home_dir().ok_or("Home folder unavailable")?;
                let config = std::env::var_os("BIP_CONFIG_DIR")
                    .map(PathBuf::from)
                    .unwrap_or_else(|| home.join(".config/bip-prototype"));
                let data = home.join("Library/Application Support/com.frixaco.bip.prototype");
                Catalog::load(&Mac, data, config.join("config.toml"))
            })
            .await
            .map_err(|e| e.to_string())??;
            let _ = CATALOG.set(RwLock::new(loaded));
        }
        let catalog = catalog()?.read().unwrap();
        Ok(CatalogStatus {
            files: catalog.files.is_some(),
            warning: catalog.warning.clone(),
        })
    }

    /// Rank catalog results synchronously.
    pub fn search(query: String) -> Result<Vec<ResultRow>, String> {
        Ok(catalog()?
            .read()
            .unwrap()
            .search(&query)
            .into_iter()
            .map(Into::into)
            .collect())
    }

    /// Append the best files without blocking catalog search.
    pub async fn files(query: String) -> Result<Vec<ResultRow>, String> {
        let rows = blocking(move || file_rows(&query))
            .await
            .map_err(|e| e.to_string())??;
        Ok(rows.into_iter().map(Into::into).collect())
    }

    /// Fetch the system icon for a visible row.
    pub async fn icon(id: String) -> Result<Option<String>, String> {
        let Some(path) = catalog()?.read().unwrap().icon_path(&id) else {
            return Ok(None);
        };
        blocking(move || Mac.icon(&path))
            .await
            .map_err(|e| e.to_string())
    }

    /// Run an action on a matching result, never a path supplied by a view.
    pub async fn perform(id: String, query: String, action: String) -> Result<(), String> {
        blocking(move || {
            let catalog = catalog()?;
            let rows = if id.starts_with("file:") {
                file_rows(&query)?
            } else {
                catalog.read().unwrap().search(&query)
            };
            let row = rows
                .into_iter()
                .find(|row| row.id == id && row.actions.contains(&action.as_str()))
                .ok_or("Result no longer available")?;
            match action.as_str() {
                "favorite" | "unfavorite" => catalog
                    .write()
                    .unwrap()
                    .set_favorite(&id, action == "favorite"),
                "open" | "reveal" => {
                    Mac.open(&row.target, action == "reveal")?;
                    if matches!(row.kind, "Quicklink" | "File") {
                        return Ok(());
                    }
                    catalog.write().unwrap().picked(&id, &query)
                }
                _ => Err("Unknown action".into()),
            }
        })
        .await
        .map_err(|e| e.to_string())?
    }

    /// Listen for the prototype shortcut. A nonempty message means registration failed.
    pub fn on_toggle(handler: Callback<String>, cx: &mut ModuleCx) -> Stop {
        let registration = cx.run_on_main_thread(|| bip_core::listen(&Mac));
        let task = spawn(async move {
            match registration
                .await
                .map_err(|e| e.to_string())
                .and_then(|r| r)
            {
                Ok(events) => {
                    while events.recv().await.is_ok() {
                        handler.post(String::new());
                    }
                }
                Err(error) => handler.post(error),
            }
        });
        Stop::new(move || task.cancel())
    }
}
