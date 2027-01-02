use serde::Serialize;

const MAX_RULES: usize = 5000;

/// Lists can only name these scriptlets. They cannot supply code.
const NAMES: [(&str, &[&str]); 5] = [
    ("set-constant", &["set"]),
    ("abort-on-property-read", &["aopr"]),
    ("abort-on-property-write", &["aopw"]),
    ("no-setTimeout-if", &["nostif"]),
    ("skip-player-ads", &[]),
];

/// YouTube sends its video ads in the same answer as the video, so blocking
/// requests cannot stop them, and EasyList has no scriptlets. They are cut out of
/// the first page. Later videos fetch their answer, and YouTube delays each one
/// whose ads are missing by many seconds, so there the player jumps over the ad.
pub(crate) const BUILT_IN: &str = "\
youtube.com,youtube-nocookie.com,youtubekids.com##+js(set-constant, ytInitialPlayerResponse.adPlacements, undefined)
youtube.com,youtube-nocookie.com,youtubekids.com##+js(set-constant, ytInitialPlayerResponse.adSlots, undefined)
youtube.com,youtube-nocookie.com,youtubekids.com##+js(set-constant, ytInitialPlayerResponse.playerAds, undefined)
youtube.com,youtube-nocookie.com,youtubekids.com##+js(skip-player-ads, .ad-showing)
";

#[derive(Serialize)]
struct Rule {
    on: Vec<String>,
    off: Vec<String>,
    name: &'static str,
    args: Vec<String>,
}

/// Scriptlet rules, kept as data for one loader that picks by host when each
/// document starts. Chromium accepts no new scripts during a navigation, so
/// choosing them per page in the browser would be too late.
#[derive(Default)]
pub(crate) struct Scriptlets(Vec<Rule>);

fn hosts(text: &str) -> (Vec<String>, Vec<String>) {
    let valid = |h: &&str| {
        !h.is_empty()
            && h.bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"-_.*".contains(&b))
            && !h.trim_end_matches(".*").contains('*')
    };
    let (off, on): (Vec<&str>, _) = text
        .split(',')
        .map(str::trim)
        .partition(|h| h.starts_with('~'));
    let lower = |list: Vec<&str>| {
        list.iter()
            .map(|h| h.trim_start_matches('~'))
            .filter(valid)
            .map(str::to_ascii_lowercase)
            .collect()
    };
    (lower(on), lower(off))
}

/// Arguments are separated by commas; `\,` is a literal comma.
fn call(text: &str) -> Option<(&'static str, Vec<String>)> {
    let mut args = vec![String::new()];
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\\' if chars.peek() == Some(&',') => args.last_mut()?.extend(chars.next()),
            ',' => args.push(String::new()),
            _ => args.last_mut()?.push(c),
        }
    }
    let mut args = args.into_iter().map(|a| a.trim().to_owned());
    let asked = args.next()?;
    let asked = asked.trim_end_matches(".js");
    let (name, _) = NAMES
        .iter()
        .find(|(name, short)| *name == asked || short.contains(&asked))?;
    Some((name, args.collect()))
}

impl Scriptlets {
    pub fn parse(lists: &[&str]) -> Self {
        let mut rules = Vec::new();
        let mut exceptions = Vec::new();
        for line in lists.iter().flat_map(|l| l.lines()).map(str::trim) {
            let Some((head, body)) = line.split_once("#+js(") else {
                continue;
            };
            let Some(body) = body.strip_suffix(')') else {
                continue;
            };
            if line.starts_with('!') {
                continue;
            }
            if let Some(head) = head.strip_suffix("#@") {
                exceptions.push((hosts(head).0, head.is_empty(), body.is_empty(), call(body)));
            } else if let Some(head) = head.strip_suffix('#')
                && let Some((name, args)) = call(body)
                && rules.len() < MAX_RULES
            {
                let (on, off) = hosts(head);
                // Generic scriptlets would run everywhere, so they are ignored.
                if !on.is_empty() {
                    rules.push(Rule {
                        on,
                        off,
                        name,
                        args,
                    });
                }
            }
        }
        for (hosts, everywhere, all, call) in exceptions {
            let same = |r: &Rule| {
                all || call
                    .as_ref()
                    .is_some_and(|(name, args)| *name == r.name && *args == r.args)
            };
            if everywhere {
                rules.retain(|r| !same(r));
            }
            for rule in rules.iter_mut().filter(|r| same(r)) {
                rule.off.extend(hosts.iter().cloned());
            }
        }
        Self(rules)
    }

    /// Main-world code for every document of a tab.
    pub fn program(&self, allowed: &[&str]) -> Option<String> {
        if self.0.is_empty() {
            return None;
        }
        Some(format!(
            "(() => {{\nconst rules = {};\nconst allowed = {};\n{}\n}})()",
            serde_json::to_string(&self.0).ok()?,
            serde_json::to_string(allowed).ok()?,
            include_str!("scriptlets.js")
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_bundled_scriptlets_with_hosts_are_kept_and_arguments_stay_data() {
        let s = Scriptlets::parse(&[
            "news.test,~calm.news.test##+js(set, ads.on, false)\n\
             news.test##+js(not-bundled, x)\n\
             ##+js(aopr, everywhere)\n\
             ! news.test##+js(aopr, comment)\n\
             shop.*##+js(nostif.js, a\\,b)\n\
             evil.test##+js(aopw, \"]);alert(1);//)\n",
            "",
        ]);
        let calls: Vec<_> = s.0.iter().map(|r| (r.name, r.args.join("|"))).collect();
        assert_eq!(
            calls,
            [
                ("set-constant", "ads.on|false".to_owned()),
                ("no-setTimeout-if", "a,b".to_owned()),
                ("abort-on-property-write", "\"]);alert(1);//".to_owned()),
            ]
        );
        assert_eq!(s.0[0].off, ["calm.news.test"]);
        let code = s.program(&["allowed.test"]).unwrap();
        assert!(code.contains(r#"["\"]);alert(1);//"]"#), "{code}");
        assert!(code.contains(r#"const allowed = ["allowed.test"]"#));
        assert!(Scriptlets::default().program(&["allowed.test"]).is_none());
    }

    #[test]
    fn built_in_rules_are_valid_and_can_be_switched_off() {
        let s = Scriptlets::parse(&[BUILT_IN]);
        assert_eq!(s.0.len(), BUILT_IN.lines().count());
        assert!(s.0.iter().all(|r| r.on.len() == 3));
        assert_eq!(s.0[3].args.len(), 1);
        let s = Scriptlets::parse(&[BUILT_IN, "youtube.com#@#+js()"]);
        assert!(s.0.iter().all(|r| r.off == ["youtube.com"]));
    }

    #[test]
    fn exceptions_from_any_list_apply() {
        let list = "a.test,b.test##+js(set, x, 1)\nb.test##+js(aopr, y)\n";
        let s = Scriptlets::parse(&[list, "b.test#@#+js(set, x, 1)\n"]);
        assert_eq!(s.0[0].off, ["b.test"]);
        assert!(s.0[1].off.is_empty());
        let s = Scriptlets::parse(&[list, "b.test#@#+js()\n#@#+js(set, x, 1)\n"]);
        assert_eq!((s.0.len(), &*s.0[0].off), (1, &["b.test".to_owned()][..]));
    }
}
