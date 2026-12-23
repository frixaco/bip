mod catalog;
mod files;
mod history;

pub use catalog::{Catalog, Row};
pub use files::FileSource;

use async_channel::{Receiver, Sender};
use bip_platform::Hotkeys;
use std::sync::LazyLock;

static TOGGLE: LazyLock<(Sender<()>, Receiver<()>)> = LazyLock::new(|| async_channel::bounded(1));

pub fn listen(platform: &impl Hotkeys) -> Result<Receiver<()>, String> {
    platform.register_toggle(|| {
        let _ = TOGGLE.0.try_send(());
    })?;
    Ok(TOGGLE.1.clone())
}
