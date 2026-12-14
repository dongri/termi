//! Notices when the settings file is saved.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

use notify::{Event, EventKind, RecommendedWatcher, RecursiveMode, Watcher};

pub struct ConfigWatcher {
    watcher: RecommendedWatcher,
    /// The settings file.
    path: PathBuf,
    /// The directory being watched.
    watched: Option<PathBuf>,
}

impl ConfigWatcher {
    /// Watch the settings file at `path`. `changed` is called, on another
    /// thread, whenever the file may have changed.
    pub fn new(path: PathBuf, changed: impl Fn() + Send + 'static) -> notify::Result<Self> {
        // Editors save by writing another file and renaming it, so it is the
        // directory that is watched. Of all that goes on in it, only the file
        // itself and (while it does not exist yet) its directory are of interest.
        let names: Vec<OsString> = [Some(path.as_path()), path.parent()]
            .into_iter()
            .flatten()
            .filter_map(Path::file_name)
            .map(OsString::from)
            .collect();
        let handler = move |event: notify::Result<Event>| match event {
            // Reading the file is reported as well on some systems.
            Ok(event) if matches!(event.kind, EventKind::Access(_)) => (),
            Ok(event) => {
                let concerned = |path: &PathBuf| {
                    path.file_name()
                        .is_some_and(|name| names.iter().any(|known| known == name))
                };
                if event.paths.iter().any(concerned) {
                    changed();
                }
            }
            Err(err) => log::warn!("watching the settings file: {err}"),
        };
        let mut watcher = Self {
            watcher: notify::recommended_watcher(handler)?,
            path,
            watched: None,
        };
        watcher.rearm();
        Ok(watcher)
    }

    /// Watch the directory of the settings file or, until that exists, the
    /// place where it will appear. Call again when it may have appeared.
    pub fn rearm(&mut self) {
        let directory = self.path.parent();
        let target = [directory, directory.and_then(Path::parent)]
            .into_iter()
            .flatten()
            .find(|path| path.is_dir())
            .map(Path::to_path_buf);
        if target == self.watched {
            return;
        }
        if let Some(old) = self.watched.take() {
            // Fails if the directory is gone, and then there is nothing to stop.
            let _ = self.watcher.unwatch(&old);
        }
        let Some(target) = target else {
            return;
        };
        match self.watcher.watch(&target, RecursiveMode::NonRecursive) {
            Ok(()) => {
                log::debug!("watching {}", target.display());
                self.watched = Some(target);
            }
            Err(err) => log::warn!("cannot watch {}: {err}", target.display()),
        }
    }
}
