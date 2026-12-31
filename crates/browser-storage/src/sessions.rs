use browser_core::{
    Destination, GROUP_COLORS, MAX_GROUP_NAME, MAX_TABS, RegularSession, SavedGroup, WebAddress,
    label,
};
use serde::{Deserialize, Serialize};
use std::{
    fs::{self, File},
    io::{self, Read, Write},
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread,
};

const FILE: &str = "session.json";
const LIMIT: u64 = 1024 * 1024;
// Keeps a full session under LIMIT. Longer addresses restore as the start page.
const MAX_URL: usize = 8 * 1024;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Snapshot {
    version: u32,
    unclean: bool,
    tabs: Vec<Option<String>>,
    active: usize,
    closed: Vec<Option<String>>,
    // Files from before there were pinned tabs and groups do not have these.
    #[serde(default)]
    pinned: usize,
    #[serde(default)]
    groups: Vec<Group>,
}

/// Tabs from `first` on, after the pinned ones and the group before.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Group {
    name: String,
    color: u8,
    collapsed: bool,
    first: usize,
    count: usize,
}

fn valid(groups: &[Group], pinned: usize, tabs: usize) -> bool {
    let mut free = pinned;
    let in_order = groups.iter().all(|g| {
        let next = g.first.checked_add(g.count);
        let fits = g.first >= free && g.count > 0 && next.is_some_and(|n| n <= tabs);
        free = next.unwrap_or(free);
        fits && usize::from(g.color) < GROUP_COLORS.len()
            && label(&g.name, MAX_GROUP_NAME) == g.name
    });
    pinned <= tabs && in_order
}

fn invalid() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, "invalid session snapshot")
}

fn decode(url: Option<String>) -> io::Result<Destination> {
    match url {
        None => Ok(Destination::StartPage),
        Some(url) => WebAddress::parse(&url)
            .map(Destination::Web)
            .map_err(|_| invalid()),
    }
}

fn encode(dest: Destination) -> Option<String> {
    match dest {
        Destination::StartPage => None,
        Destination::Web(url) if url.as_str().len() > MAX_URL => None,
        Destination::Web(url) => Some(url.as_str().into()),
    }
}

pub fn load_session(profile: &Path) -> io::Result<(RegularSession, bool)> {
    let file = match File::open(profile.join(FILE)) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            return Ok((RegularSession::default(), false));
        }
        other => other?,
    };
    let mut bytes = Vec::new();
    file.take(LIMIT + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > LIMIT {
        return Err(invalid());
    }
    let value: Snapshot = serde_json::from_slice(&bytes).map_err(|_| invalid())?;
    if value.version != 1
        || value.tabs.len() > MAX_TABS
        || value.closed.len() > 20
        || (value.tabs.is_empty() && value.active != 0)
        || (!value.tabs.is_empty() && value.active >= value.tabs.len())
        || !valid(&value.groups, value.pinned, value.tabs.len())
    {
        return Err(invalid());
    }
    Ok((
        RegularSession {
            destinations: value
                .tabs
                .into_iter()
                .map(decode)
                .collect::<io::Result<_>>()?,
            active: value.active,
            closed: value
                .closed
                .into_iter()
                .map(decode)
                .collect::<io::Result<_>>()?,
            pinned: value.pinned,
            groups: value
                .groups
                .into_iter()
                .map(|g| SavedGroup {
                    name: g.name,
                    color: g.color,
                    collapsed: g.collapsed,
                    first: g.first,
                    count: g.count,
                })
                .collect(),
        },
        value.unclean,
    ))
}

fn save(profile: &Path, session: RegularSession, unclean: bool) -> io::Result<()> {
    let bytes = serde_json::to_vec(&Snapshot {
        version: 1,
        unclean,
        tabs: session.destinations.into_iter().map(encode).collect(),
        active: session.active,
        closed: session.closed.into_iter().map(encode).collect(),
        pinned: session.pinned,
        groups: session
            .groups
            .into_iter()
            .map(|g| Group {
                name: g.name,
                color: g.color,
                collapsed: g.collapsed,
                first: g.first,
                count: g.count,
            })
            .collect(),
    })
    .map_err(io::Error::other)?;
    if bytes.len() as u64 > LIMIT {
        return Err(invalid());
    }
    fs::create_dir_all(profile)?;
    let staging = profile.join(format!(".session-{}.tmp", std::process::id()));
    let mut file = File::create(&staging)?;
    let result = file.write_all(&bytes).and_then(|()| file.sync_all());
    drop(file);
    let result = result.and_then(|()| fs::rename(&staging, profile.join(FILE)));
    if result.is_err() {
        let _ = fs::remove_file(staging);
    }
    result
}

enum Work {
    Save,
    Finish(mpsc::Sender<io::Result<()>>),
}

/// A single bounded writer keeps filesystem work off CEF callbacks. Superseded
/// checkpoints are coalesced; clean shutdown waits for the latest snapshot.
pub struct SessionWriter {
    sender: mpsc::SyncSender<Work>,
    thread: Option<thread::JoinHandle<()>>,
    latest: Arc<Mutex<RegularSession>>,
    failed: Arc<AtomicBool>,
}

impl SessionWriter {
    pub fn start(profile: PathBuf, initial: RegularSession) -> io::Result<Self> {
        save(&profile, initial.clone(), true)?;
        let latest = Arc::new(Mutex::new(initial));
        let pending = latest.clone();
        let failed = Arc::new(AtomicBool::new(false));
        let failure = failed.clone();
        let (sender, receiver) = mpsc::sync_channel(1);
        let thread = thread::spawn(move || {
            while let Ok(work) = receiver.recv() {
                let snapshot = pending.lock().expect("session snapshot").clone();
                match work {
                    Work::Save => {
                        failure.store(save(&profile, snapshot, true).is_err(), Ordering::Relaxed);
                    }
                    Work::Finish(reply) => {
                        let _ = reply.send(save(&profile, snapshot, false));
                        break;
                    }
                }
            }
        });
        Ok(Self {
            sender,
            thread: Some(thread),
            latest,
            failed,
        })
    }

    pub fn checkpoint(&self, snapshot: RegularSession) -> bool {
        *self.latest.lock().expect("session snapshot") = snapshot;
        match self.sender.try_send(Work::Save) {
            Ok(()) | Err(mpsc::TrySendError::Full(_)) => !self.failed.load(Ordering::Relaxed),
            Err(mpsc::TrySendError::Disconnected(_)) => false,
        }
    }

    pub fn finish(mut self) -> io::Result<()> {
        let (reply, result) = mpsc::channel();
        self.sender
            .send(Work::Finish(reply))
            .map_err(|_| io::Error::other("session writer stopped"))?;
        let saved = result
            .recv()
            .map_err(|_| io::Error::other("session writer stopped"))?;
        if let Some(thread) = self.thread.take() {
            thread
                .join()
                .map_err(|_| io::Error::other("session writer panicked"))?;
        }
        saved
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checkpoint_recovery_and_clean_restart() {
        let dir = std::env::temp_dir().join(format!("browser-session-{}", std::process::id()));
        let session = RegularSession {
            destinations: vec![
                Destination::StartPage,
                decode(Some("https://example.org/".into())).unwrap(),
            ],
            active: 1,
            closed: vec![Destination::StartPage],
            pinned: 1,
            groups: vec![SavedGroup {
                name: "Work".into(),
                color: 2,
                collapsed: true,
                first: 1,
                count: 1,
            }],
        };
        let writer = SessionWriter::start(dir.clone(), session.clone()).unwrap();
        assert_eq!(load_session(&dir).unwrap(), (session.clone(), true));
        let changed = RegularSession {
            active: 0,
            ..session
        };
        assert!(writer.checkpoint(changed.clone()));
        writer.finish().unwrap();
        assert_eq!(load_session(&dir).unwrap(), (changed, false));
        fs::remove_file(dir.join(FILE)).unwrap();
        fs::remove_dir(dir).unwrap();
    }

    #[test]
    fn one_oversized_address_does_not_block_saving() {
        let dir = std::env::temp_dir().join(format!("browser-session-long-{}", std::process::id()));
        let long = format!("https://example.org/{}", "a".repeat(LIMIT as usize));
        let session = RegularSession {
            destinations: vec![
                decode(Some(long)).unwrap(),
                decode(Some("https://example.org/".into())).unwrap(),
            ],
            active: 1,
            ..Default::default()
        };
        save(&dir, session, true).unwrap();
        let (loaded, _) = load_session(&dir).unwrap();
        assert_eq!(loaded.destinations[0], Destination::StartPage);
        assert_eq!(loaded.destinations.len(), 2);
        fs::remove_file(dir.join(FILE)).unwrap();
        fs::remove_dir(dir).unwrap();
    }

    #[test]
    fn files_without_a_layout_still_load() {
        let dir = std::env::temp_dir().join(format!("browser-session-old-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let old = r#"{"version":1,"unclean":false,"tabs":[null,null],"active":1,"closed":[]}"#;
        fs::write(dir.join(FILE), old).unwrap();
        let (session, _) = load_session(&dir).unwrap();
        assert_eq!((session.destinations.len(), session.active), (2, 1));
        assert_eq!((session.pinned, session.groups.len()), (0, 0));
        fs::remove_file(dir.join(FILE)).unwrap();
        fs::remove_dir(dir).unwrap();
    }

    #[test]
    fn malformed_recovery_is_preserved_not_reset() {
        let dir =
            std::env::temp_dir().join(format!("browser-session-invalid-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        for bytes in [
            r#"{"version":1,"unclean":true,"tabs":["javascript:alert(1)"],"active":0,"closed":[]}"#,
            r#"{"version":1,"unclean":false,"tabs":[null],"active":2,"closed":[]}"#,
            r#"{"version":2,"unclean":false,"tabs":[],"active":0,"closed":[]}"#,
            r#"{"version":1,"unclean":false,"tabs":[null],"active":0,"closed":[],"pinned":2}"#,
            r#"{"version":1,"unclean":false,"tabs":[null,null],"active":0,"closed":[],"pinned":1,
                "groups":[{"name":"","color":0,"collapsed":false,"first":0,"count":2}]}"#,
            r#"{"version":1,"unclean":false,"tabs":[null],"active":0,"closed":[],
                "groups":[{"name":"","color":99,"collapsed":false,"first":0,"count":1}]}"#,
            r#"{}"#,
        ] {
            fs::write(dir.join(FILE), bytes).unwrap();
            assert!(load_session(&dir).is_err());
            assert_eq!(fs::read_to_string(dir.join(FILE)).unwrap(), bytes);
        }
        fs::remove_file(dir.join(FILE)).unwrap();
        fs::remove_dir(dir).unwrap();
    }
}
