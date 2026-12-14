//! Loads the installed packages on a background thread, so that the window
//! opens without waiting for them. The result is taken by the interface on a
//! later frame.

use std::{
    io,
    sync::{Arc, mpsc},
    thread,
};

use eframe::egui;
use openpaintr_engine::operations::{Origin, Registry};
use openpaintr_plugins::{
    discovery::{default_searches, discover},
    i18n::PackageTranslations,
};

use super::plugin_text::{Catalogs, PluginTexts};

/// What the background load produced.
pub struct Loaded {
    pub registry: Arc<Registry>,
    pub texts: PluginTexts,
    pub problems: Vec<Problem>,
}

/// A package that was not loaded, or an entry the registry refused.
pub enum Problem {
    Package { path: String, error: io::Error },
    Entry { id: String, error: io::Error },
}

/// Starts the load and returns the channel that receives its result once,
/// requesting one repaint when the background load finishes.
pub fn spawn(ctx: egui::Context) -> mpsc::Receiver<Loaded> {
    struct RepaintOnDrop(egui::Context);

    impl Drop for RepaintOnDrop {
        fn drop(&mut self) {
            self.0.request_repaint();
        }
    }

    let (sender, receiver) = mpsc::channel();
    thread::spawn(move || {
        // Declared before `sender` so `sender` drops first on unwind,
        // guaranteeing the UI observes `Disconnected` when woken.
        let _repaint = RepaintOnDrop(ctx);
        let sender = sender;
        // The receiver may be gone when the window closes first; then nothing
        // is waiting for the result.
        let _ = sender.send(load());
        drop(sender);
    });
    receiver
}

fn load() -> Loaded {
    let discovery = discover(&default_searches());
    let mut problems: Vec<Problem> = discovery
        .refused
        .into_iter()
        .map(|refusal| Problem::Package {
            path: refusal.path.display().to_string(),
            error: refusal.error,
        })
        .collect();

    let mut texts = PluginTexts::default();
    for provider in &discovery.loaded {
        texts.insert(provider.id().to_owned(), catalogs(provider.translations()));
    }

    let providers: Vec<_> = discovery
        .loaded
        .iter()
        .map(|provider| {
            (
                provider as &dyn openpaintr_engine::operations::OperationProvider,
                Origin::External,
            )
        })
        .collect();
    let (registry, rejected) = Registry::from_providers(&providers);
    for (id, error) in rejected {
        problems.push(Problem::Entry {
            id: id.as_str().to_owned(),
            error,
        });
    }
    Loaded {
        registry: Arc::new(registry),
        texts,
        problems,
    }
}

fn catalogs(translations: &PackageTranslations) -> Catalogs {
    translations.catalogs.clone()
}
