#![forbid(unsafe_code)]

use std::net::Ipv4Addr;
use url::{Host, Url};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InvalidAddress;

/// Only explicit web destinations can enter the navigation command path.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WebAddress(Url);

impl WebAddress {
    pub fn parse(input: &str) -> Result<Self, InvalidAddress> {
        let (scheme, rest) = input.split_once("://").ok_or(InvalidAddress)?;
        let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
        if !(scheme.eq_ignore_ascii_case("https") || scheme.eq_ignore_ascii_case("http"))
            || input.contains(['\\', '\r', '\n', '\t'])
            || authority.is_empty()
            || authority.contains('@')
            || input.chars().any(char::is_control)
        {
            return Err(InvalidAddress);
        }
        let url = Url::parse(input).map_err(|_| InvalidAddress)?;
        if !url.has_host() || !url.username().is_empty() || url.password().is_some() {
            return Err(InvalidAddress);
        }
        Ok(Self(url))
    }

    pub fn as_str(&self) -> &str {
        self.0.as_str()
    }

    pub fn host(&self) -> &str {
        self.0.host_str().unwrap_or_default()
    }

    /// Scheme, host and port. The port is left out when it is the usual one.
    pub fn origin(&self) -> String {
        self.0.origin().ascii_serialization()
    }

    /// The same address over HTTPS, or None when it already uses HTTPS or is on
    /// this computer or a local network, where certificates are uncommon.
    pub fn upgraded(&self) -> Option<Self> {
        if self.0.scheme() != "http" || self.is_local() {
            return None;
        }
        let mut url = self.0.clone();
        url.set_scheme("https").ok()?;
        Some(Self(url))
    }

    /// The same address over HTTP, or None when it already uses HTTP.
    pub fn downgraded(&self) -> Option<Self> {
        let mut url = self.0.clone();
        (url.scheme() == "https" && url.set_scheme("http").is_ok()).then_some(Self(url))
    }

    fn is_local(&self) -> bool {
        let v4 = |ip: Ipv4Addr| ip.is_loopback() || ip.is_private() || ip.is_link_local();
        match self.0.host() {
            Some(Host::Ipv4(ip)) => v4(ip),
            Some(Host::Ipv6(ip)) => {
                ip.is_loopback()
                    || ip.is_unique_local()
                    || ip.is_unicast_link_local()
                    || ip.to_ipv4_mapped().is_some_and(v4)
            }
            Some(Host::Domain(name)) => {
                let name = name.trim_end_matches('.');
                !name.contains('.')
                    || [".localhost", ".local", ".internal", ".home.arpa"]
                        .iter()
                        .any(|suffix| name.ends_with(suffix))
            }
            None => false,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Destination {
    StartPage,
    Web(WebAddress),
}

pub struct Navigation {
    pub home: Destination,
    search: WebAddress,
    parameter: String,
}

impl Default for Navigation {
    fn default() -> Self {
        Self::new(Destination::StartPage, "https://duckduckgo.com/", "q")
            .expect("valid built-in search provider")
    }
}

impl Navigation {
    pub fn new(home: Destination, endpoint: &str, parameter: &str) -> Result<Self, InvalidAddress> {
        let search = WebAddress::parse(endpoint)?;
        if search.0.scheme() != "https"
            || search.0.query().is_some()
            || search.0.fragment().is_some()
            || parameter.trim().is_empty()
        {
            return Err(InvalidAddress);
        }
        Ok(Self {
            home,
            search,
            parameter: parameter.into(),
        })
    }

    fn resolve(&self, input: &str) -> Result<WebAddress, InvalidAddress> {
        if input.chars().any(char::is_control) {
            return Err(InvalidAddress);
        }
        let input = input.trim();
        if input.is_empty() || input.contains('\\') {
            return Err(InvalidAddress);
        }
        let head = input.split(['/', '?', '#']).next().unwrap_or_default();
        if input.contains("://") {
            return WebAddress::parse(input);
        }
        if !head.contains(char::is_whitespace) {
            if head.is_empty() {
                return Err(InvalidAddress);
            }
            let host = head.split(':').next().unwrap_or_default();
            if host.contains('.') || host.eq_ignore_ascii_case("localhost") || head.starts_with('[')
            {
                return WebAddress::parse(&format!("https://{input}"));
            }
        }
        // A space after a scheme or inside userinfo must not turn it into a search.
        let first = head.split_whitespace().next().unwrap_or_default();
        if first.contains(':') || head.contains('@') {
            return Err(InvalidAddress);
        }
        let mut search = self.search.clone();
        search
            .0
            .query_pairs_mut()
            .append_pair(&self.parameter, input);
        Ok(search)
    }

    pub fn command(
        &self,
        action: Action<'_>,
        page: &Page,
    ) -> Result<Option<Command>, InvalidAddress> {
        Ok(match action {
            Action::Submit(input) => Some(Command::Load(Destination::Web(self.resolve(input)?))),
            Action::Home => Some(Command::Load(self.home.clone())),
            Action::Back => page.can_go_back.then_some(Command::Back),
            Action::Forward => page.can_go_forward.then_some(Command::Forward),
            Action::Reload => Some(Command::Reload),
            Action::Stop => page.loading.then_some(Command::Stop),
        })
    }
}

pub enum Action<'a> {
    Submit(&'a str),
    Home,
    Back,
    Forward,
    Reload,
    Stop,
}

#[derive(PartialEq, Eq)]
pub enum Command {
    Load(Destination),
    Back,
    Forward,
    Reload,
    Stop,
}

#[derive(Default, Debug, PartialEq, Eq)]
pub enum Security {
    #[default]
    Unknown,
    Insecure,
    Verified,
}

/// Delivered in order for the active main frame. Only report Verified
/// from engine security information, never from the address scheme.
pub enum Event {
    NavigationStarted,
    AddressChanged(String),
    TitleChanged(String),
    FaviconChanged(String),
    SecurityChanged(Security),
    LoadingChanged {
        loading: bool,
        back: bool,
        forward: bool,
    },
    LoadFailed(i32),
}

#[derive(Default)]
pub struct Page {
    pub title: String,
    pub address: String,
    pub security: Security,
    pub loading: bool,
    pub can_go_back: bool,
    pub can_go_forward: bool,
    pub error_code: Option<i32>,
    pub favicon: String,
}

impl Page {
    pub fn apply(&mut self, event: Event) {
        match event {
            Event::NavigationStarted => {
                self.security = Security::Unknown;
                self.title.clear();
                self.favicon.clear();
                self.error_code = None;
                self.loading = true;
            }
            Event::AddressChanged(address) => {
                self.address = address;
                self.security = Security::Unknown;
            }
            Event::TitleChanged(title) => self.title = title,
            Event::FaviconChanged(url) => self.favicon = url,
            Event::SecurityChanged(security) => self.security = security,
            Event::LoadingChanged {
                loading,
                back,
                forward,
            } => {
                self.loading = loading;
                self.can_go_back = back;
                self.can_go_forward = forward;
            }

            Event::LoadFailed(code) => {
                self.security = Security::Unknown;
                self.loading = false;
                self.error_code = Some(code);
            }
        }
    }
}

/// Text from websites and files, made fit for a native label: one line, bounded,
/// and without characters that change the reading direction of what follows.
pub fn label(text: &str, limit: usize) -> String {
    text.chars()
        .filter(|c| !matches!(c, '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{2069}' | '\u{feff}' | '\u{61c}'))
        .map(|c| if c.is_control() { ' ' } else { c })
        .take(limit)
        .collect()
}

/// How well a text answers a search in a list of commands: 0 when it starts with
/// the search, 1 when its words do, 2 when it only contains them.
pub fn rank(text: &str, query: &str) -> Option<u8> {
    let (text, query) = (text.to_lowercase(), query.trim().to_lowercase());
    if text.starts_with(&query) {
        return Some(0);
    }
    let begins = |word: &str| {
        let mut words = text.split(|c: char| !c.is_alphanumeric());
        words.any(|w| w.starts_with(word))
    };
    if !query.split_whitespace().all(|word| text.contains(word)) {
        return None;
    }
    Some(if query.split_whitespace().all(begins) {
        1
    } else {
        2
    })
}

/// Split "https://example.org/find?q=%s" into its endpoint and parameter.
pub fn search_template(text: &str) -> Result<(String, String), InvalidAddress> {
    let (endpoint, query) = text.trim().split_once('?').ok_or(InvalidAddress)?;
    let parameter = query.strip_suffix("=%s").ok_or(InvalidAddress)?;
    if parameter.contains(['&', '=', '#', '%', ' ']) {
        return Err(InvalidAddress);
    }
    Navigation::new(Destination::StartPage, endpoint, parameter)?;
    Ok((endpoint.into(), parameter.into()))
}

mod rest;
mod tabs;
pub use rest::{Keep, Rest, rest};
pub use tabs::{
    Entry, GROUP_COLORS, Group, GroupId, MAX_GROUP_NAME, MAX_TABS, RegularSession, SavedGroup, Tab,
    TabId, Tabs, fit,
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn web_addresses() {
        for (input, expected) in [
            (" example.com ", "https://example.com/"),
            ("localhost:8080/a b", "https://localhost:8080/a%20b"),
            ("[::1]:443", "https://[::1]/"),
            ("HTTP://127.0.0.1:8080", "http://127.0.0.1:8080/"),
            (
                "https://example.org/a?x=1#top",
                "https://example.org/a?x=1#top",
            ),
        ] {
            let Some(Command::Load(Destination::Web(url))) = Navigation::default()
                .command(Action::Submit(input), &Page::default())
                .unwrap()
            else {
                panic!()
            };
            assert_eq!(url.as_str(), expected);
        }
    }

    #[test]
    fn only_public_http_addresses_are_upgraded() {
        let upgraded = |url: &str| {
            WebAddress::parse(url)
                .unwrap()
                .upgraded()
                .map(|u| u.as_str().to_owned())
        };
        for (url, expected) in [
            ("http://example.com/a?b#c", "https://example.com/a?b#c"),
            ("http://example.com:80/", "https://example.com/"),
            ("http://example.com:8080/", "https://example.com:8080/"),
            ("http://8.8.8.8/", "https://8.8.8.8/"),
            ("http://localhost.example/", "https://localhost.example/"),
            ("http://172.32.0.1/", "https://172.32.0.1/"),
        ] {
            assert_eq!(upgraded(url).as_deref(), Some(expected));
        }
        for url in [
            "https://example.com/",
            "http://localhost:3000/",
            "http://localhost./",
            "http://app.localhost/",
            "http://router/",
            "http://nas.local/",
            "http://127.0.0.1/",
            "http://2130706433/",
            "http://192.168.1.1/",
            "http://169.254.1.1/",
            "http://[::1]/",
            "http://[fe80::1]/",
            "http://[fd00::1]/",
            "http://[::ffff:10.0.0.1]/",
        ] {
            assert_eq!(upgraded(url), None, "{url}");
        }
    }

    #[test]
    fn invalid_input_does_not_trigger_search() {
        for input in [
            " ",
            "https://",
            "http:///bad",
            "https://bad host/",
            "https ://bad",
            "javascript:alert(1)",
            "javascript: alert(1)",
            "http: internal.example/private",
            "user:secret phrase@example.org",
            "mailto: person@example.org",
            "file:///C:/test",
            "data:text/plain,test",
            "https://user:pass@example.com",
            "example.org:99999",
            "https:\\example.com",
            "a\nb",
            "https:example.org",
        ] {
            assert!(
                Navigation::default()
                    .command(Action::Submit(input), &Page::default())
                    .is_err(),
                "{input}"
            );
        }
    }

    #[test]
    fn custom_home_is_a_direct_navigation() {
        let home = Destination::Web(WebAddress::parse("https://example.org/start").unwrap());
        let nav = Navigation::new(home.clone(), "https://example.org/search", "q").unwrap();
        assert!(nav.command(Action::Home, &Page::default()).unwrap() == Some(Command::Load(home)));
    }

    #[test]
    fn search_is_one_encoded_parameter() {
        let nav = Navigation::default();
        assert_eq!(
            nav.resolve("rust & c++ #1").unwrap().as_str(),
            "https://duckduckgo.com/?q=rust+%26+c%2B%2B+%231"
        );
        let custom =
            Navigation::new(Destination::StartPage, "https://example.org/find", "term").unwrap();
        assert_eq!(
            custom.resolve("tea").unwrap().as_str(),
            "https://example.org/find?term=tea"
        );
        assert!(Navigation::new(Destination::StartPage, "http://example.org", "q").is_err());
    }

    #[test]
    fn search_templates_need_one_https_parameter() {
        assert_eq!(
            search_template(" https://example.org/find?term=%s ").unwrap(),
            ("https://example.org/find".into(), "term".into())
        );
        for bad in [
            "https://example.org/",
            "https://example.org/?q=",
            "https://example.org/?=%s",
            "https://example.org/?a=1&q=%s",
            "http://example.org/?q=%s",
            "https://me:pw@example.org/?q=%s",
            "javascript:alert(1)?q=%s",
        ] {
            assert!(search_template(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn labels_cannot_reorder_text() {
        assert_eq!(label("a\u{202e}gpj.exe\n", 20), "agpj.exe ");
        assert_eq!(label("abcdef", 3), "abc");
    }

    #[test]
    fn searches_match_every_word() {
        for (query, expected) in [
            ("", Some(0)),
            ("New T", Some(0)),
            ("tab new", Some(1)),
            ("ew ab", Some(2)),
            ("new window", None),
        ] {
            assert_eq!(rank("New tab", query), expected, "{query}");
        }
    }

    #[test]
    fn controls_follow_engine_state() {
        let mut page = Page::default();
        let nav = Navigation::default();
        for action in [Action::Back, Action::Forward, Action::Stop] {
            assert!(nav.command(action, &page).unwrap().is_none());
        }
        page.apply(Event::LoadingChanged {
            loading: true,
            back: true,
            forward: true,
        });
        for (action, expected) in [
            (Action::Back, Command::Back),
            (Action::Forward, Command::Forward),
            (Action::Stop, Command::Stop),
            (Action::Reload, Command::Reload),
            (Action::Home, Command::Load(Destination::StartPage)),
        ] {
            assert!(nav.command(action, &page).unwrap() == Some(expected));
        }
    }

    #[test]
    fn security_requires_engine_confirmation() {
        let mut page = Page::default();
        page.apply(Event::AddressChanged("https://example.org/".into()));
        page.apply(Event::TitleChanged("Example".into()));
        assert_eq!(page.address, "https://example.org/");
        assert_eq!(page.title, "Example");
        assert_eq!(page.security, Security::Unknown);
        page.apply(Event::SecurityChanged(Security::Verified));
        assert_eq!(page.security, Security::Verified);
        page.apply(Event::NavigationStarted);
        assert!(page.loading && page.title.is_empty());
        assert_eq!(page.security, Security::Unknown);
        page.apply(Event::SecurityChanged(Security::Verified));
        page.apply(Event::LoadFailed(-105));
        assert_eq!(page.security, Security::Unknown);
        assert!(!page.loading);
        assert_eq!(page.error_code, Some(-105));
        page.apply(Event::NavigationStarted);
        assert_eq!(page.error_code, None);
    }
}
