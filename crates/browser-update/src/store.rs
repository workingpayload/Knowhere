use super::{PREFIX, Problem, Release, SUFFIX, Version, from_hex, to_hex};
use ring::digest::{Context, SHA256};
use serde::{Deserialize, Serialize};
use std::{
    fs::{self, File, OpenOptions},
    io::{self, Read, Write},
    os::windows::fs::OpenOptionsExt,
    path::{Path, PathBuf},
    process::{Child, Command},
};

const STATE: &str = "state.json";
/// Others may read the file while it is open, but not change or replace it.
const READ_ONLY: u32 = 1;

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct State {
    /// The newest version that was announced with a valid signature.
    seen: Option<Version>,
    /// When the server was last asked, in seconds since 1970.
    asked: u64,
}

/// The folder for updates. All profiles share it.
#[derive(Clone)]
pub struct Store {
    folder: PathBuf,
}

impl Store {
    pub fn new(folder: PathBuf) -> Self {
        Self { folder }
    }

    fn state(&self) -> State {
        let mut text = String::new();
        let read = File::open(self.folder.join(STATE))
            .and_then(|f| f.take(1024).read_to_string(&mut text));
        // A damaged file only forgets what was seen. The installer still
        // refuses versions older than the installed one.
        read.ok()
            .and_then(|_| serde_json::from_str(&text).ok())
            .unwrap_or_default()
    }

    fn save(&self, state: &State) -> io::Result<()> {
        fs::create_dir_all(&self.folder)?;
        let staging = self
            .folder
            .join(format!("state-{}.tmp", std::process::id()));
        fs::write(&staging, serde_json::to_vec(state)?)?;
        fs::rename(staging, self.folder.join(STATE))
    }

    /// Whether it is time to ask again. A clock that went back counts as time.
    pub fn is_due(&self, now: u64, interval: u64) -> bool {
        let asked = self.state().asked;
        asked > now || now - asked >= interval
    }

    /// Remember that the server was asked, whatever it says.
    pub fn asked(&self, now: u64) {
        let state = State {
            asked: now,
            ..self.state()
        };
        let _ = self.save(&state);
    }

    /// The release to offer, or None if this version is the newest.
    pub fn judge(
        &self,
        announcement: &[u8],
        key: &[u8],
        current: Version,
        now: u64,
    ) -> Result<Option<Release>, Problem> {
        let release = Release::verify(announcement, key)?;
        let state = self.state();
        if state.seen.is_some_and(|seen| release.version < seen) {
            return Err(Problem::Older);
        }
        if state.seen != Some(release.version) {
            let seen = Some(release.version);
            self.save(&State { seen, ..state })
                .map_err(|_| Problem::Disk)?;
        }
        if release.version > current {
            return Ok(Some(release));
        }
        if release.expires < now {
            return Err(Problem::Expired);
        }
        Ok(None)
    }

    fn path(&self, release: &Release) -> PathBuf {
        self.folder.join(release.file_name())
    }

    /// Open the installer so that nobody can change it, and check it.
    fn open(&self, release: &Release) -> io::Result<File> {
        let mut file = OpenOptions::new()
            .read(true)
            .share_mode(READ_ONLY)
            .open(self.path(release))?;
        let mut sum = Context::new(&SHA256);
        let mut buffer = vec![0; 1 << 20];
        let mut size = 0;
        loop {
            let read = file.read(&mut buffer)?;
            if read == 0 {
                break;
            }
            size += read as u64;
            sum.update(&buffer[..read]);
        }
        if size != release.size
            || from_hex(release.sha256.as_bytes()).as_deref() != Some(sum.finish().as_ref())
        {
            return Err(io::ErrorKind::InvalidData.into());
        }
        Ok(file)
    }

    /// Whether the installer was already downloaded completely.
    pub fn is_ready(&self, release: &Release) -> bool {
        self.open(release).is_ok()
    }

    /// Check the installer once more and start it while it cannot change.
    pub fn install(&self, release: &Release, arguments: &[String]) -> io::Result<Child> {
        let file = self.open(release)?;
        let child = Command::new(self.path(release)).args(arguments).spawn();
        drop(file);
        child
    }

    /// Delete installers that are not needed any more. Another profile may be
    /// about to use the newest one.
    pub fn tidy(&self, current: Version) {
        let seen = self.state().seen;
        let useful = |name: &str| {
            let version = name.strip_prefix(PREFIX)?.strip_suffix(SUFFIX)?;
            let version: Version = version.parse().ok()?;
            Some(version > current && Some(version) >= seen)
        };
        for entry in fs::read_dir(&self.folder).into_iter().flatten().flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if name != STATE && useful(&name) != Some(true) {
                // Fails for a file that another profile is writing.
                let _ = fs::remove_file(entry.path());
            }
        }
    }

    pub fn receive(&self, release: &Release) -> io::Result<Incoming> {
        fs::create_dir_all(&self.folder)?;
        let staging = self
            .folder
            .join(format!("setup-{}.tmp", std::process::id()));
        Ok(Incoming {
            file: Some(
                OpenOptions::new()
                    .write(true)
                    .create(true)
                    .truncate(true)
                    .share_mode(READ_ONLY)
                    .open(&staging)?,
            ),
            staging,
            target: self.path(release),
            left: release.size,
            sum: Context::new(&SHA256),
            expected: release.sha256.clone(),
        })
    }
}

/// An installer on its way. It gets its real name only if it is the right one.
pub struct Incoming {
    file: Option<File>,
    staging: PathBuf,
    target: PathBuf,
    left: u64,
    sum: Context,
    expected: String,
}

impl Incoming {
    pub fn write(&mut self, data: &[u8]) -> io::Result<()> {
        self.left = self
            .left
            .checked_sub(data.len() as u64)
            .ok_or(io::ErrorKind::InvalidData)?;
        self.sum.update(data);
        let file = self.file.as_mut().ok_or(io::ErrorKind::BrokenPipe)?;
        file.write_all(data)
    }

    pub fn finish(mut self) -> io::Result<()> {
        let sum = to_hex(self.sum.clone().finish().as_ref());
        if self.left != 0 || sum != self.expected {
            return Err(io::ErrorKind::InvalidData.into());
        }
        if let Some(file) = self.file.take() {
            file.sync_all()?;
        }
        fs::rename(&self.staging, &self.target)
    }
}

impl Drop for Incoming {
    fn drop(&mut self) {
        self.file = None;
        remove(&self.staging);
    }
}

fn remove(path: &Path) {
    let _ = fs::remove_file(path);
}

#[cfg(test)]
mod tests {
    use super::*;
    use ring::{
        rand::SystemRandom,
        signature::{Ed25519KeyPair, KeyPair},
    };

    fn store(name: &str) -> Store {
        let name = format!("browser-update-{}-{name}", std::process::id());
        Store::new(std::env::temp_dir().join(name))
    }
    fn release(version: &str, data: &[u8]) -> Release {
        Release {
            version: version.parse().unwrap(),
            size: data.len() as u64,
            sha256: to_hex(ring::digest::digest(&SHA256, data).as_ref()),
            expires: 1000,
        }
    }

    #[test]
    fn versions_never_go_back() {
        let store = store("order");
        let document = Ed25519KeyPair::generate_pkcs8(&SystemRandom::new()).unwrap();
        let pair = Ed25519KeyPair::from_pkcs8(document.as_ref()).unwrap();
        let judge = |version: &str, now: u64| {
            let text = release(version, b"x")
                .announce(|t| pair.sign(t).as_ref().to_vec())
                .unwrap();
            let current = "1.0.0".parse().unwrap();
            store
                .judge(&text, pair.public_key().as_ref(), current, now)
                .map(|r| r.map(|r| r.version.to_string()))
        };
        assert_eq!(judge("0.9.0", 1), Ok(None));
        assert_eq!(judge("1.0.0", 1), Ok(None));
        assert_eq!(judge("1.0.0", 1001), Err(Problem::Expired));
        assert_eq!(judge("1.3.0", 1), Ok(Some("1.3.0".into())));
        // Newer than the installed one, but not the newest known.
        assert_eq!(judge("1.2.0", 1), Err(Problem::Older));
        assert_eq!(judge("1.0.0", 1), Err(Problem::Older));
        // A late update is still better than none.
        assert_eq!(judge("1.3.0", 1001), Ok(Some("1.3.0".into())));
        store.asked(50);
        assert_eq!(judge("1.2.0", 1), Err(Problem::Older));
        assert!(!store.is_due(60, 20) && store.is_due(70, 20) && store.is_due(10, 20));
        fs::remove_dir_all(store.folder).unwrap();
    }

    #[test]
    fn only_the_announced_file_is_kept_and_started() {
        let store = store("file");
        let wanted = release("1.1.0", b"installer");
        let receive = |parts: &[&[u8]]| {
            let mut incoming = store.receive(&wanted).unwrap();
            for part in parts {
                incoming.write(part)?;
            }
            incoming.finish()
        };
        let bad: [&[&[u8]]; 4] = [&[b"installex"], &[b"install"], &[b"installer", b"!"], &[]];
        for bad in bad {
            assert!(receive(bad).is_err());
            assert!(!store.is_ready(&wanted));
            assert_eq!(fs::read_dir(&store.folder).unwrap().count(), 0);
        }
        receive(&[b"inst", b"aller"]).unwrap();
        assert!(store.is_ready(&wanted));
        // It cannot be changed or replaced between the check and the start.
        let open = store.open(&wanted).unwrap();
        assert!(fs::write(store.path(&wanted), b"other").is_err());
        assert!(fs::remove_file(store.path(&wanted)).is_err());
        drop(open);
        fs::write(store.path(&wanted), b"installes").unwrap();
        let refused = store.install(&wanted, &[]).unwrap_err();
        assert_eq!(refused.kind(), io::ErrorKind::InvalidData);
        store.tidy("1.0.0".parse().unwrap());
        assert!(store.path(&wanted).exists());
        let other = store.receive(&wanted).unwrap();
        store.tidy("1.1.0".parse().unwrap());
        assert!(!store.path(&wanted).exists() && other.staging.exists());
        drop(other);
        assert_eq!(fs::read_dir(&store.folder).unwrap().count(), 0);
        fs::remove_dir_all(store.folder).unwrap();
    }
}
