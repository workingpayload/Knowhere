use crate::{Filters, List, Rejected, Settings, Status, store};
use std::{
    io,
    path::PathBuf,
    sync::{Arc, mpsc},
    thread,
};

pub enum Notice {
    /// A full load reports every list, in the order of `List::ALL`.
    Ready(List, Arc<Filters>, Status),
    Rejected(List, Rejected),
    SettingsNotSaved,
}

enum Work {
    Reload,
    Install(List, String, Vec<u8>),
    Save(Settings),
}

/// One thread compiles rules and writes filter files, so CEF threads never
/// wait for either.
pub struct Worker {
    sender: mpsc::Sender<Work>,
    thread: thread::JoinHandle<bool>,
}

impl Worker {
    /// Loads the rules at once. `notify` runs on the worker thread.
    pub fn start(dir: PathBuf, notify: impl Fn(Notice) + Send + 'static) -> io::Result<Self> {
        let (sender, receiver) = mpsc::channel();
        let thread = thread::Builder::new()
            .name("filters".into())
            .spawn(move || {
                let load = |list| {
                    let (filters, status) = store::load(&dir, list);
                    notify(Notice::Ready(list, Arc::new(filters), status));
                };
                // The window waits for both lists, so they load side by side.
                let [first, second] = List::ALL;
                thread::scope(|scope| {
                    let other = thread::Builder::new()
                        .spawn_scoped(scope, || store::load(&dir, second))
                        .ok();
                    load(first);
                    match other.and_then(|t| t.join().ok()) {
                        Some((filters, status)) => {
                            notify(Notice::Ready(second, Arc::new(filters), status));
                        }
                        None => load(second),
                    }
                });
                let mut saved = true;
                for work in receiver {
                    match work {
                        Work::Reload => List::ALL.into_iter().for_each(load),
                        Work::Install(list, url, bytes) => {
                            match store::install(&dir, list, &url, bytes) {
                                Ok(()) => load(list),
                                Err(reason) => notify(Notice::Rejected(list, reason)),
                            }
                        }
                        Work::Save(settings) => {
                            saved = settings.save(&dir).is_ok();
                            if !saved {
                                notify(Notice::SettingsNotSaved);
                            }
                        }
                    }
                }
                saved
            })?;
        Ok(Self { sender, thread })
    }

    pub fn reload(&self) {
        let _ = self.sender.send(Work::Reload);
    }

    pub fn install(&self, list: List, url: String, bytes: Vec<u8>) {
        let _ = self.sender.send(Work::Install(list, url, bytes));
    }

    pub fn save(&self, settings: Settings) {
        let _ = self.sender.send(Work::Save(settings));
    }

    /// Finish queued work. False means that the latest settings are not saved.
    pub fn finish(self) -> bool {
        drop(self.sender);
        self.thread.join().unwrap_or(false)
    }
}
