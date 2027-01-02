use crate::scriptlets::{BUILT_IN, Scriptlets};
use adblock::{
    Engine,
    cosmetic_filter_cache::ProceduralOrActionFilter,
    filters::cosmetic::{CosmeticFilterAction, CosmeticFilterOperator},
    lists::{FilterSet, ParseOptions, RuleTypes},
    request::Request,
};
use std::{collections::HashSet, fmt::Write};

/// The compiled rules. All decisions are local.
pub struct Filters(Engine, Scriptlets);

/// One request of a page, parsed once for all lists.
pub struct WebRequest(Request);

impl WebRequest {
    /// `source` is the origin that asked for the resource. `kind` uses filter
    /// list names such as `script` and `subdocument`.
    pub fn new(url: &str, source: &str, kind: &str, method: &str) -> Option<Self> {
        Request::new(url, source, kind, method).ok().map(Self)
    }

    /// Whether the source belongs to another registrable domain.
    pub fn third_party(&self) -> bool {
        self.0.is_third_party
    }
}

/// What one document needs beyond network blocking.
pub struct PageRules {
    pub css: String,
    /// Supported procedural rules, each a JSON object.
    pub procedural: Vec<String>,
    /// Selectors that generic rules must not hide here.
    pub exceptions: HashSet<String>,
    pub generic: bool,
}

fn hide(selector: &str) -> String {
    format!("{selector}{{display:none!important}}")
}

fn supported(rule: &ProceduralOrActionFilter) -> bool {
    !matches!(rule.action, Some(CosmeticFilterAction::Style(_)))
        && matches!(
            rule.selector.first(),
            Some(CosmeticFilterOperator::CssSelector(_))
        )
        && rule.selector.iter().all(|op| match op {
            CosmeticFilterOperator::CssSelector(_)
            | CosmeticFilterOperator::MinTextLength(_)
            | CosmeticFilterOperator::Upward(_) => true,
            // List expressions never run as page-side regular expressions.
            CosmeticFilterOperator::HasText(text) => !text.starts_with('/'),
            _ => false,
        })
}

/// Whether the two addresses belong to different registrable domains.
pub fn third_party(url: &str, source: &str) -> bool {
    WebRequest::new(url, source, "other", "GET").is_some_and(|r| r.third_party())
}

impl Filters {
    /// `pages` also keeps the rules that change documents.
    pub fn compile(list: &str, custom: &str, pages: bool) -> Self {
        let mut set = FilterSet::new(false);
        let options = ParseOptions {
            rule_types: if pages {
                RuleTypes::All
            } else {
                RuleTypes::NetworkOnly
            },
            ..Default::default()
        };
        for text in [list, custom] {
            set.add_filter_list(text.into(), options);
        }
        Self(
            Engine::new_with_filter_set(set),
            Self::scripts(list, custom, pages),
        )
    }

    fn scripts(list: &str, custom: &str, pages: bool) -> Scriptlets {
        if !pages {
            return Scriptlets::default();
        }
        Scriptlets::parse(&[BUILT_IN, list, custom])
    }

    /// The cache holds only the engine, so the texts are still needed.
    pub(crate) fn from_cache(bytes: &[u8], list: &str, custom: &str, pages: bool) -> Option<Self> {
        let mut engine = Engine::new_with_filter_set(FilterSet::new(false));
        engine.deserialize(bytes).ok()?;
        Some(Self(engine, Self::scripts(list, custom, pages)))
    }

    pub(crate) fn to_cache(&self) -> Vec<u8> {
        self.0.serialize()
    }

    pub fn blocks(&self, request: &WebRequest) -> bool {
        self.0.check_network_request(&request.0).should_block()
    }

    pub fn page(&self, url: &str) -> PageRules {
        let found = self.0.url_cosmetic_resources(url);
        let mut css = String::new();
        let mut procedural = Vec::new();
        // One rule per selector, so a selector that this Chromium rejects
        // cannot disable the others.
        for selector in &found.hide_selectors {
            css += &hide(selector);
        }
        for json in found.procedural_actions {
            let Ok(rule) = serde_json::from_str::<ProceduralOrActionFilter>(&json) else {
                continue;
            };
            if let Some((selector, style)) = rule.as_css() {
                let _ = write!(css, "{selector}{{{style}}}");
            } else if supported(&rule) {
                procedural.push(json);
            }
        }
        PageRules {
            css,
            procedural,
            exceptions: found.exceptions,
            generic: !found.generichide,
        }
    }

    /// Main-world scriptlet code for every document of a tab, or None when the
    /// lists hold no usable scriptlets. Sites in `allowed` are left alone.
    pub fn scriptlets(&self, allowed: &[&str]) -> Option<String> {
        self.1.program(allowed)
    }

    /// Rules for class and ID names that appeared in a document.
    pub fn generic(
        &self,
        classes: &[String],
        ids: &[String],
        exceptions: &HashSet<String>,
    ) -> Vec<String> {
        self.0
            .hidden_class_id_selectors(classes, ids, exceptions)
            .iter()
            .map(|selector| hide(selector))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn judged(f: &Filters, url: &str, source: &str, kind: &str) -> bool {
        WebRequest::new(url, source, kind, "GET").is_some_and(|r| f.blocks(&r))
    }

    const LIST: &str = "[Adblock Plus 2.0]\n\
        ||ads.test^$third-party\n\
        /banner/*$image\n\
        @@||ads.test/needed.js$script\n\
        ||frames.test^$subdocument\n\
        ##.ad-box\n\
        ###sponsor\n\
        ##div[data-ad]\n\
        news.test##.promo\n\
        calm.test#@#.ad-box\n\
        news.test##.card:has-text(Sponsored):upward(1)\n\
        news.test##.card:has-text(/Spon.*/)\n\
        news.test##.wide:style(margin: 0)\n\
        news.test##+js(set-constant, ads.on, false)\n\
        news.test##+js(not-bundled, x)\n";

    #[test]
    fn network_rules_use_url_source_type_and_exceptions() {
        let f = Filters::compile(
            LIST,
            "||mine.test^\n@@||ads.test^$domain=trusted.test\n",
            true,
        );
        let blocks = |url, source, kind| judged(&f, url, source, kind);
        assert!(blocks(
            "https://ads.test/a.js",
            "https://news.test",
            "script"
        ));
        assert!(blocks(
            "https://x.ads.test/a",
            "https://news.test",
            "xmlhttprequest"
        ));
        // First-party, list exception and custom exception.
        assert!(!blocks(
            "https://ads.test/a.js",
            "https://ads.test",
            "script"
        ));
        assert!(!blocks(
            "https://ads.test/needed.js",
            "https://news.test",
            "script"
        ));
        assert!(!blocks(
            "https://ads.test/a.js",
            "https://trusted.test",
            "script"
        ));
        // The type decides.
        assert!(blocks(
            "https://news.test/banner/1",
            "https://news.test",
            "image"
        ));
        assert!(!blocks(
            "https://news.test/banner/1",
            "https://news.test",
            "script"
        ));
        assert!(blocks(
            "https://frames.test/",
            "https://news.test",
            "subdocument"
        ));
        assert!(!blocks(
            "https://frames.test/",
            "https://news.test",
            "script"
        ));
        assert!(blocks("https://mine.test/", "https://news.test", "image"));
        // Loopback hosts and requests with no usable source.
        let f = Filters::compile("||127.0.0.1^*/ad^\n", "", true);
        let ad = "http://127.0.0.1:81/ad";
        assert!(judged(&f, ad, "http://localhost:81", "script"));
        assert!(judged(&f, ad, "", "script"));
        assert!(!judged(&f, "not a url", "", "script"));
    }

    #[test]
    fn cosmetic_rules_are_scoped_and_unsupported_ones_dropped() {
        let f = Filters::compile(LIST, "", true);
        let page = f.page("https://news.test/story");
        assert!(page.css.contains(".promo{display:none!important}"));
        assert!(page.css.contains("div[data-ad]"));
        assert!(page.css.contains(".wide{margin: 0}"));
        assert_eq!(page.procedural.len(), 1);
        assert!(page.procedural[0].contains("Sponsored"));
        assert!(!f.page("https://other.test/").css.contains(".promo"));

        let names = |s: &str| vec![s.to_string()];
        let hidden =
            |url: &str| f.generic(&names("ad-box"), &names("sponsor"), &f.page(url).exceptions);
        assert_eq!(hidden("https://news.test/").len(), 2);
        assert_eq!(hidden("https://calm.test/").len(), 1);
    }

    #[test]
    fn a_network_only_list_never_changes_pages() {
        let f = Filters::compile(LIST, "news.test##.mine\n", false);
        assert!(judged(
            &f,
            "https://ads.test/a.js",
            "https://news.test",
            "script"
        ));
        assert!(f.page("https://news.test/").css.is_empty());
        assert!(f.scriptlets(&[]).is_none());
        let cached = Filters::from_cache(&f.to_cache(), LIST, "", false).unwrap();
        assert!(cached.scriptlets(&[]).is_none());
    }

    #[test]
    fn third_parties_are_other_registrable_domains() {
        let third = |url| third_party(url, "https://www.news.co.uk/");
        assert!(!third("https://cdn.news.co.uk/a"));
        assert!(third("https://other.co.uk/a"));
    }

    #[test]
    fn cache_round_trip_keeps_decisions() {
        let f = Filters::compile(LIST, "", true);
        let mut bytes = f.to_cache();
        let cached = Filters::from_cache(&bytes, LIST, "", true).unwrap();
        assert!(judged(
            &cached,
            "https://ads.test/a.js",
            "https://news.test",
            "script"
        ));
        assert!(cached.scriptlets(&[]).is_some());
        let middle = bytes.len() / 2;
        bytes[middle] ^= 0xff;
        assert!(Filters::from_cache(&bytes, LIST, "", true).is_none());
        assert!(Filters::from_cache(b"", LIST, "", true).is_none());
    }
}
