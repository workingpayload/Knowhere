use crate::store;
use browser_core::WebAddress;
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::File,
    io::{self, ErrorKind, Read},
    path::Path,
};

const FILE: &str = "settings.json";
const LIMIT: usize = 1024 * 1024;

/// A protection with a switch for all sites and one for each site.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Feature {
    Ads,
    Trackers,
    /// Block third-party cookies.
    Cookies,
    /// Try HTTPS before HTTP.
    Https,
}

impl Feature {
    pub const ALL: [Self; 4] = [Self::Ads, Self::Trackers, Self::Cookies, Self::Https];
}

/// Something that a page may only do after the user agreed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Permission {
    Location,
    Camera,
    Microphone,
    Notifications,
    /// Read what was copied.
    Clipboard,
    /// Connect to this computer and to others near it.
    LocalNetwork,
    /// The list of installed fonts.
    Fonts,
    /// Motion and light. Chromium allows these without asking.
    Sensors,
}

impl Permission {
    pub const ALL: [Self; 8] = [
        Self::Location,
        Self::Camera,
        Self::Microphone,
        Self::Notifications,
        Self::Clipboard,
        Self::LocalNetwork,
        Self::Fonts,
        Self::Sensors,
    ];
}

/// The answers of the user, by origin.
pub type Answers = BTreeMap<String, BTreeMap<Permission, bool>>;

/// Which addresses of this computer WebRTC may use, and so tell to a page.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum WebRtc {
    /// Whatever Chromium does.
    Standard,
    /// Only the connection that websites see anyway.
    #[default]
    Public,
    /// No direct UDP.
    Proxied,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Dns {
    /// The server that Windows uses.
    #[default]
    System,
    /// The secure server, and the one of Windows when that does not answer.
    Preferred,
    /// Only the secure server.
    Required,
}

pub const DNS_SERVERS: [(&str, &str); 3] = [
    ("Quad9", "https://dns.quad9.net/dns-query"),
    ("Cloudflare", "https://cloudflare-dns.com/dns-query"),
    ("Mullvad", "https://dns.mullvad.net/dns-query"),
];

// Fields with a default were added later. Older files do not have them.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Settings {
    version: u32,
    enabled: bool,
    /// HTTPS only, except for a list served from this computer.
    pub list_url: String,
    /// Exact hosts of sites where ads are not blocked.
    allowed: BTreeSet<String>,
    #[serde(default = "on")]
    trackers: bool,
    #[serde(default = "tracker_url")]
    pub tracker_url: String,
    #[serde(default)]
    trackers_allowed: BTreeSet<String>,
    #[serde(default = "on")]
    block_cookies: bool,
    #[serde(default)]
    cookies_allowed: BTreeSet<String>,
    #[serde(default = "on")]
    https: bool,
    #[serde(default)]
    http_allowed: BTreeSet<String>,
    #[serde(default)]
    pub webrtc: WebRtc,
    #[serde(default)]
    pub dns: Dns,
    #[serde(default = "dns_server")]
    pub dns_server: String,
    /// Read at the start only.
    #[serde(default)]
    pub limit_fingerprinting: bool,
    /// Refused without asking.
    #[serde(default = "refused")]
    refused: BTreeSet<Permission>,
    #[serde(default)]
    answers: Answers,
}

fn dns_server() -> String {
    DNS_SERVERS[0].1.into()
}
fn refused() -> BTreeSet<Permission> {
    [Permission::Fonts, Permission::Sensors].into()
}
fn on() -> bool {
    true
}
fn tracker_url() -> String {
    "https://easylist.to/easylist/easyprivacy.txt".into()
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            version: 1,
            enabled: true,
            list_url: "https://easylist.to/easylist/easylist.txt".into(),
            allowed: BTreeSet::new(),
            trackers: true,
            tracker_url: tracker_url(),
            trackers_allowed: BTreeSet::new(),
            block_cookies: true,
            cookies_allowed: BTreeSet::new(),
            https: true,
            http_allowed: BTreeSet::new(),
            webrtc: WebRtc::default(),
            dns: Dns::default(),
            dns_server: dns_server(),
            limit_fingerprinting: false,
            refused: refused(),
            answers: Answers::new(),
        }
    }
}
fn invalid() -> io::Error {
    io::Error::new(ErrorKind::InvalidData, "invalid filter settings")
}

fn safe(url: &str) -> bool {
    WebAddress::parse(url).is_ok_and(|url| {
        url.as_str().starts_with("https:")
            || matches!(url.host(), "127.0.0.1" | "localhost" | "[::1]")
    })
}

/// Chromium separates servers by spaces and replaces what is in braces.
fn usable_dns(url: &str) -> bool {
    url.starts_with("https://")
        && !url.contains(['{', '}'])
        && !url.contains(char::is_whitespace)
        && WebAddress::parse(url).is_ok()
}

impl Settings {
    /// Whether all sites are refused without asking, unless they have an answer.
    pub fn refuses(&self, permission: Permission) -> bool {
        self.refused.contains(&permission)
    }

    pub fn toggle_permission(&mut self, permission: Permission) {
        if !self.refused.remove(&permission) {
            self.refused.insert(permission);
        }
    }

    pub fn answers(&self) -> &Answers {
        &self.answers
    }

    pub fn answers_mut(&mut self) -> &mut Answers {
        &mut self.answers
    }

    pub fn is_on(&self, feature: Feature) -> bool {
        match feature {
            Feature::Ads => self.enabled,
            Feature::Trackers => self.trackers,
            Feature::Cookies => self.block_cookies,
            Feature::Https => self.https,
        }
    }

    pub fn toggle(&mut self, feature: Feature) {
        let value = match feature {
            Feature::Ads => &mut self.enabled,
            Feature::Trackers => &mut self.trackers,
            Feature::Cookies => &mut self.block_cookies,
            Feature::Https => &mut self.https,
        };
        *value = !*value;
    }

    /// Exact hosts of sites where the feature is off.
    pub fn exceptions(&self, feature: Feature) -> &BTreeSet<String> {
        match feature {
            Feature::Ads => &self.allowed,
            Feature::Trackers => &self.trackers_allowed,
            Feature::Cookies => &self.cookies_allowed,
            Feature::Https => &self.http_allowed,
        }
    }

    pub fn toggle_site(&mut self, feature: Feature, site: String) {
        let sites = match feature {
            Feature::Ads => &mut self.allowed,
            Feature::Trackers => &mut self.trackers_allowed,
            Feature::Cookies => &mut self.cookies_allowed,
            Feature::Https => &mut self.http_allowed,
        };
        if !sites.remove(&site) {
            sites.insert(site);
        }
    }

    /// Site choices name visited sites, so they are cleared like history.
    pub fn forget_sites(&mut self) {
        self.allowed.clear();
        self.trackers_allowed.clear();
        self.cookies_allowed.clear();
        self.http_allowed.clear();
        self.answers.clear();
    }

    /// Only a missing file means first run, as for the other profile files.
    pub fn load(dir: &Path) -> io::Result<Self> {
        let file = match File::open(dir.join(FILE)) {
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(Self::default()),
            other => other?,
        };
        let mut bytes = Vec::new();
        file.take(LIMIT as u64 + 1).read_to_end(&mut bytes)?;
        if bytes.len() > LIMIT {
            return Err(invalid());
        }
        let value: Self = serde_json::from_slice(&bytes).map_err(|_| invalid())?;
        if value.version != 1
            || !safe(&value.list_url)
            || !safe(&value.tracker_url)
            || !usable_dns(&value.dns_server)
        {
            return Err(invalid());
        }
        Ok(value)
    }

    pub(crate) fn save(&self, dir: &Path) -> io::Result<()> {
        let bytes = serde_json::to_vec_pretty(self).map_err(io::Error::other)?;
        if bytes.len() > LIMIT {
            return Err(invalid());
        }
        store::write(dir, FILE, &bytes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn choices_persist_and_unsafe_sources_are_refused() {
        let dir = std::env::temp_dir().join(format!("browser-shield-{}", std::process::id()));
        assert_eq!(Settings::load(&dir).unwrap(), Settings::default());
        let mut settings = Settings::default();
        for (i, feature) in Feature::ALL.into_iter().enumerate() {
            settings.toggle(feature);
            settings.toggle_site(feature, format!("site{i}.test"));
        }
        settings.toggle_permission(Permission::Camera);
        settings.toggle_permission(Permission::Fonts);
        settings.webrtc = WebRtc::Proxied;
        settings.dns = Dns::Required;
        let answer = [(Permission::LocalNetwork, false)].into();
        settings
            .answers_mut()
            .insert("https://site.test:8443".into(), answer);
        settings.save(&dir).unwrap();
        let loaded = Settings::load(&dir).unwrap();
        assert_eq!(loaded, settings);
        for (i, feature) in Feature::ALL.into_iter().enumerate() {
            assert!(!loaded.is_on(feature));
            let sites: Vec<_> = loaded.exceptions(feature).iter().collect();
            assert_eq!(sites, [&format!("site{i}.test")]);
        }
        // A file from before trackers, cookies and HTTPS were added.
        let old =
            r#"{"version":1,"enabled":false,"list_url":"https://l.test/","allowed":["a.test"]}"#;
        fs::write(dir.join(FILE), old).unwrap();
        let loaded = Settings::load(&dir).unwrap();
        assert!(!loaded.is_on(Feature::Ads) && loaded.exceptions(Feature::Ads).contains("a.test"));
        assert!(Feature::ALL[1..].iter().all(|f| loaded.is_on(*f)));
        assert_eq!(loaded.tracker_url, tracker_url());
        // It gets the careful defaults for what came after them.
        let blocked = Permission::ALL.map(|p| loaded.refuses(p));
        assert_eq!(
            blocked,
            [false, false, false, false, false, false, true, true]
        );
        assert_eq!(
            (loaded.webrtc, loaded.dns, loaded.limit_fingerprinting),
            (WebRtc::Public, Dns::System, false)
        );
        for (url, ok) in [
            ("https://dns.test/dns-query", true),
            ("http://127.0.0.1/dns-query", false),
            ("https://dns.test/{?dns}", false),
            ("https://dns.test/a https://other.test/b", false),
        ] {
            let mut settings = settings.clone();
            settings.dns_server = url.into();
            settings.save(&dir).unwrap();
            assert_eq!(Settings::load(&dir).is_ok(), ok, "{url}");
        }
        settings.forget_sites();
        assert!(settings.answers().is_empty());
        for (url, ok) in [
            ("http://127.0.0.1:9/l.txt", true),
            ("http://lists.test/l.txt", false),
            ("http://localhost.evil.test/l.txt", false),
            ("file:///c:/l.txt", false),
        ] {
            for tracker in [false, true] {
                let mut settings = settings.clone();
                if tracker {
                    settings.tracker_url = url.into();
                } else {
                    settings.list_url = url.into();
                }
                settings.save(&dir).unwrap();
                assert_eq!(Settings::load(&dir).is_ok(), ok, "{url}");
            }
        }
        fs::remove_dir_all(dir).unwrap();
    }
}
