#![forbid(unsafe_code)]

//! Local ad and tracker filtering: compiled rules, their files, and the
//! privacy choices of the user. Filter
//! lists are untrusted input. This crate does no networking.

mod filters;
mod scriptlets;
mod settings;
mod store;
mod worker;
pub use filters::{Filters, PageRules, WebRequest, third_party};
pub use settings::{Answers, DNS_SERVERS, Dns, Feature, Permission, Settings, WebRtc};
pub use store::{List, MAX_LIST, Rejected, Source, Status, load as load_list};
pub use worker::{Notice, Worker};

use std::{io, path::Path};

/// Create the custom rules file on first use and return its path.
pub fn custom_rules(dir: &Path) -> io::Result<std::path::PathBuf> {
    let path = dir.join(store::CUSTOM);
    if !path.try_exists()? {
        let text = "! Custom rules, one per line, in Adblock Plus syntax.\r\n\
            ! After saving, choose \"Reload custom rules\" in the shield menu.\r\n\
            ! Block a host:          ||ads.example^\r\n\
            ! Allow a host:          @@||cdn.example^\r\n\
            ! Hide page elements:    example.com##.banner\r\n";
        store::write(dir, store::CUSTOM, text.as_bytes())?;
    }
    Ok(path)
}
