use super::{read_preferences, write_preferences};
use browser_core::{Destination, InvalidAddress, Navigation, WebAddress};
use serde::{Deserialize, Serialize};
use std::{io, path::Path};

/// A search engine that the user can choose.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Engine {
    pub name: String,
    pub url: String,
    pub parameter: String,
}

const BUILT_IN: [(&str, &str, &str); 6] = [
    ("DuckDuckGo", "https://duckduckgo.com/", "q"),
    ("Startpage", "https://www.startpage.com/sp/search", "query"),
    ("Brave Search", "https://search.brave.com/search", "q"),
    ("Bing", "https://www.bing.com/search", "q"),
    ("Google", "https://www.google.com/search", "q"),
    (
        "Wikipedia",
        "https://en.wikipedia.org/w/index.php",
        "search",
    ),
];
const MAX_ENGINES: usize = 20;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Theme {
    /// Follow Windows.
    #[default]
    System,
    Light,
    Dark,
}

/// What happens to tabs that were in the background for a while.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Sleep {
    Off,
    /// They stay in memory but do nothing.
    #[default]
    Pause,
    /// Later they also leave the memory.
    Unload,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Preferences {
    pub width: i32,
    pub height: i32,
    pub maximized: bool,
    home: Option<String>,
    search_url: String,
    search_parameter: String,
    /// Search engines that the user added.
    engines: Vec<Engine>,
    pub save_history: bool,
    pub theme: Theme,
    /// Show the tabs in a column at the side.
    pub vertical_tabs: bool,
    pub sleep: Sleep,
    /// Ask once a day whether there is a new version.
    pub check_updates: bool,
    /// More than these wait.
    pub downloads_at_once: u8,
}

impl Default for Preferences {
    fn default() -> Self {
        Self {
            width: 1120,
            height: 760,
            maximized: false,
            home: None,
            search_url: "https://duckduckgo.com/".into(),
            search_parameter: "q".into(),
            engines: Vec::new(),
            save_history: true,
            theme: Theme::System,
            vertical_tabs: false,
            sleep: Sleep::default(),
            check_updates: true,
            downloads_at_once: 3,
        }
    }
}

impl Preferences {
    pub fn load(profile: &Path) -> io::Result<(Self, Navigation)> {
        let prefs: Self = match read_preferences(profile)? {
            None => Self::default(),
            Some(raw) => serde_json::from_str(&raw).map_err(|_| io::ErrorKind::InvalidData)?,
        };
        if !(640..=16384).contains(&prefs.width)
            || !(400..=16384).contains(&prefs.height)
            || !(1..=20).contains(&prefs.downloads_at_once)
        {
            return Err(io::ErrorKind::InvalidData.into());
        }
        let nav = prefs.navigation().map_err(|_| io::ErrorKind::InvalidData)?;
        Ok((prefs, nav))
    }

    fn navigation(&self) -> Result<Navigation, InvalidAddress> {
        let home = match &self.home {
            Some(url) => Destination::Web(WebAddress::parse(url)?),
            None => Destination::StartPage,
        };
        Navigation::new(home, &self.search_url, &self.search_parameter)
    }

    /// Built-in engines, then added ones, each with whether it is in use. An
    /// endpoint that was only set in the file is listed too.
    pub fn engines(&self) -> Vec<(Engine, bool)> {
        let mut all: Vec<_> = BUILT_IN
            .iter()
            .map(|(name, url, parameter)| Engine {
                name: (*name).into(),
                url: (*url).into(),
                parameter: (*parameter).into(),
            })
            .chain(self.engines.iter().cloned())
            .collect();
        let used = |e: &Engine| e.url == self.search_url && e.parameter == self.search_parameter;
        if !all.iter().any(used) {
            all.push(Engine {
                name: WebAddress::parse(&self.search_url)
                    .map_or_else(|_| String::new(), |u| u.host().into()),
                url: self.search_url.clone(),
                parameter: self.search_parameter.clone(),
            });
        }
        all.into_iter().map(|e| (e.clone(), used(&e))).collect()
    }

    pub fn is_added(&self, engine: &Engine) -> bool {
        self.engines.contains(engine)
    }

    pub fn use_engine(&mut self, engine: &Engine) -> Result<Navigation, InvalidAddress> {
        let mut changed = self.clone();
        changed.search_url = engine.url.clone();
        changed.search_parameter = engine.parameter.clone();
        let navigation = changed.navigation()?;
        *self = changed;
        Ok(navigation)
    }

    /// Add an address with %s in place of the words, named after its host.
    pub fn add_engine(&mut self, template: &str) -> Result<Engine, InvalidAddress> {
        let (url, parameter) = browser_core::search_template(template)?;
        let name = WebAddress::parse(&url)?.host().to_owned();
        let engine = Engine {
            name,
            url,
            parameter,
        };
        if let Some((known, _)) = self
            .engines()
            .into_iter()
            .find(|(e, _)| e.url == engine.url && e.parameter == engine.parameter)
        {
            return Ok(known);
        }
        if self.engines.len() >= MAX_ENGINES {
            return Err(InvalidAddress);
        }
        self.engines.push(engine.clone());
        Ok(engine)
    }

    /// The first built-in engine replaces a removed one that was in use.
    pub fn remove_engine(&mut self, engine: &Engine) -> Result<Navigation, InvalidAddress> {
        let used = engine.url == self.search_url && engine.parameter == self.search_parameter;
        self.engines.retain(|e| e != engine);
        if used {
            let (first, _) = self.engines().swap_remove(0);
            return self.use_engine(&first);
        }
        self.navigation()
    }

    pub fn save(&self, profile: &Path) -> io::Result<()> {
        write_preferences(profile, &serde_json::to_string_pretty(self)?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use browser_core::{Action, Command, Page};

    #[test]
    fn added_engines_are_chosen_and_removed() {
        let mut prefs = Preferences::default();
        let used = |p: &Preferences| {
            let all = p.engines().into_iter().filter(|e| e.1).map(|e| e.0.name);
            all.collect::<Vec<_>>()
        };
        assert_eq!(used(&prefs), ["DuckDuckGo"]);
        assert!(prefs.add_engine("http://example.org/?q=%s").is_err());
        let engine = prefs
            .add_engine("https://example.org/find?term=%s")
            .unwrap();
        assert_eq!(
            prefs
                .add_engine("https://example.org/find?term=%s")
                .unwrap(),
            engine
        );
        prefs.use_engine(&engine).unwrap();
        assert_eq!(used(&prefs), ["example.org"]);
        prefs.remove_engine(&engine).unwrap();
        assert_eq!(used(&prefs), ["DuckDuckGo"]);
        assert_eq!(prefs.engines().len(), BUILT_IN.len());
    }

    #[test]
    fn restore_validated_settings() {
        let dir = std::env::temp_dir().join(format!("preferences-{}", std::process::id()));
        std::fs::create_dir(&dir).unwrap();
        let prefs = Preferences {
            width: 924,
            height: 650,
            maximized: true,
            home: Some("https://example.com/".into()),
            search_url: "https://example.org/find".into(),
            search_parameter: "term".into(),
            theme: Theme::Light,
            vertical_tabs: true,
            sleep: Sleep::Unload,
            ..Default::default()
        };
        prefs.save(&dir).unwrap();
        let (loaded, nav) = Preferences::load(&dir).unwrap();
        assert_eq!(
            (loaded.width, loaded.height, loaded.maximized),
            (924, 650, true)
        );
        assert_eq!((loaded.theme, loaded.vertical_tabs), (Theme::Light, true));
        assert_eq!(loaded.sleep, Sleep::Unload);
        for (action, expected) in [
            (Action::Home, "https://example.com/"),
            (Action::Submit("a b"), "https://example.org/find?term=a+b"),
        ] {
            let Some(Command::Load(Destination::Web(url))) =
                nav.command(action, &Page::default()).unwrap()
            else {
                panic!()
            };
            assert_eq!(url.as_str(), expected);
        }
        for bad in [
            r#"{"home":"file:///C:/secret"}"#,
            r#"{"search_url":"http://example.org"}"#,
            r#"{"width":2}"#,
            r#"{"theme":"pink"}"#,
            r#"{"downloads_at_once":0}"#,
            "{",
        ] {
            write_preferences(&dir, bad).unwrap();
            assert!(Preferences::load(&dir).is_err());
            assert_eq!(read_preferences(&dir).unwrap().as_deref(), Some(bad));
        }
        std::fs::remove_file(dir.join(super::super::SETTINGS)).unwrap();
        std::fs::remove_dir(dir).unwrap();
    }
}
