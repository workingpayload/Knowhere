#![forbid(unsafe_code)]

//! Decides whether an update may be installed. Everything that comes from the
//! network is untrusted until its signature or checksum was verified here.
//!
//! The announcement is one line with an Ed25519 signature in hexadecimal digits
//! and, after it, the signed JSON text.

mod store;
pub use store::{Incoming, Store};

use ring::signature::{ED25519, UnparsedPublicKey};
use serde::{Deserialize, Serialize};
use std::{fmt, str::FromStr};

/// An announcement is a few hundred bytes.
pub const MAX_ANNOUNCEMENT: usize = 4096;
const PREFIX: &str = "Knowhere-";
const SUFFIX: &str = "-x64-setup.exe";
const MAX_INSTALLER: u64 = 1 << 30;
/// Keeps a signature for something else from being valid here.
const PURPOSE: &[u8] = b"Knowhere update, format 1\n";

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Version(u16, u16, u16);

impl FromStr for Version {
    type Err = &'static str;
    fn from_str(text: &str) -> Result<Self, Self::Err> {
        let bad = "not a version";
        let mut parts = text.split('.').map(|part| {
            // Exactly one way to write each version.
            let number: u16 = part.parse().map_err(|_| bad)?;
            if number.to_string() == part {
                Ok(number)
            } else {
                Err(bad)
            }
        });
        let mut next = || parts.next().ok_or(bad)?;
        let version = Self(next()?, next()?, next()?);
        if parts.next().is_some() {
            return Err(bad);
        }
        Ok(version)
    }
}
impl TryFrom<String> for Version {
    type Error = &'static str;
    fn try_from(text: String) -> Result<Self, Self::Error> {
        text.parse()
    }
}
impl From<Version> for String {
    fn from(v: Version) -> Self {
        v.to_string()
    }
}
impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "{}.{}.{}", self.0, self.1, self.2)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Release {
    pub version: Version,
    pub size: u64,
    pub sha256: String,
    /// Seconds since 1970. After this the announcement may hide a newer one.
    pub expires: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Problem {
    /// Not signed with the right key, or not readable.
    Invalid,
    /// Older than an announcement that was seen before.
    Older,
    /// Nothing newer is known, but that information is too old to rely on.
    Expired,
    /// The update folder cannot be read or written.
    Disk,
}
impl Problem {
    pub fn text(self) -> &'static str {
        match self {
            Self::Invalid => "The update information is not genuine and was ignored.",
            Self::Older => "The server offers an older version than before. It was ignored.",
            Self::Expired => {
                "The update information is out of date, so there may be a newer version. \
                 Check the clock of this computer."
            }
            Self::Disk => "The update folder cannot be used.",
        }
    }
}

impl Release {
    /// The name follows from the version, so the server cannot choose it.
    pub fn file_name(&self) -> String {
        format!("{PREFIX}{}{SUFFIX}", self.version)
    }

    /// Check the signature first and only then look at the content.
    pub fn verify(announcement: &[u8], key: &[u8]) -> Result<Self, Problem> {
        if announcement.len() > MAX_ANNOUNCEMENT {
            return Err(Problem::Invalid);
        }
        let end = announcement.iter().position(|b| *b == b'\n');
        let (line, rest) = announcement.split_at(end.ok_or(Problem::Invalid)?);
        let signature = from_hex(line).ok_or(Problem::Invalid)?;
        let text = &rest[1..];
        UnparsedPublicKey::new(&ED25519, key)
            .verify(&[PURPOSE, text].concat(), &signature)
            .map_err(|_| Problem::Invalid)?;
        let release: Self = serde_json::from_slice(text).map_err(|_| Problem::Invalid)?;
        let sum = from_hex(release.sha256.as_bytes());
        if sum.is_none_or(|s| s.len() != 32) || !(1..=MAX_INSTALLER).contains(&release.size) {
            return Err(Problem::Invalid);
        }
        Ok(release)
    }

    /// The text that belongs in the announcement, with room for a signature.
    pub fn announce(&self, sign: impl FnOnce(&[u8]) -> Vec<u8>) -> serde_json::Result<Vec<u8>> {
        let text = serde_json::to_vec(self)?;
        let mut all = to_hex(&sign(&[PURPOSE, &text].concat())).into_bytes();
        all.push(b'\n');
        all.extend(text);
        Ok(all)
    }
}

pub fn from_hex(text: &[u8]) -> Option<Vec<u8>> {
    let digit = |b: u8| match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        _ => None,
    };
    if !text.len().is_multiple_of(2) {
        return None;
    }
    text.chunks_exact(2)
        .map(|pair| Some(digit(pair[0])? << 4 | digit(pair[1])?))
        .collect()
}

pub fn to_hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use ring::{
        rand::SystemRandom,
        signature::{Ed25519KeyPair, KeyPair},
    };

    fn pair() -> Ed25519KeyPair {
        let document = Ed25519KeyPair::generate_pkcs8(&SystemRandom::new()).unwrap();
        Ed25519KeyPair::from_pkcs8(document.as_ref()).unwrap()
    }
    fn release() -> Release {
        Release {
            version: "1.2.3".parse().unwrap(),
            size: 10,
            sha256: "ab".repeat(32),
            expires: 5,
        }
    }

    #[test]
    fn only_the_signed_text_is_accepted() {
        let (ours, other) = (pair(), pair());
        let key = ours.public_key().as_ref();
        let sign = |with: &Ed25519KeyPair, r: &Release| {
            r.announce(|text| with.sign(text).as_ref().to_vec())
                .unwrap()
        };
        let good = sign(&ours, &release());
        assert_eq!(Release::verify(&good, key), Ok(release()));
        assert!(Release::verify(&sign(&other, &release()), key).is_err());
        assert!(Release::verify(&good, &[]).is_err());
        for at in 0..good.len() {
            let mut changed = good.clone();
            changed[at] ^= 1;
            assert_eq!(Release::verify(&changed, key), Err(Problem::Invalid));
        }
        for end in 0..good.len() {
            assert!(Release::verify(&good[..end], key).is_err());
        }
        // The same text, signed without the purpose.
        let line = good.iter().position(|b| *b == b'\n').unwrap();
        let mut plain = to_hex(ours.sign(&good[line + 1..]).as_ref()).into_bytes();
        plain.extend(&good[line..]);
        assert!(Release::verify(&plain, key).is_err());
        // Signed, but useless.
        for bad in [
            Release {
                size: 0,
                ..release()
            },
            Release {
                size: u64::MAX,
                ..release()
            },
            Release {
                sha256: "ab".into(),
                ..release()
            },
        ] {
            assert!(Release::verify(&sign(&ours, &bad), key).is_err());
        }
    }

    #[test]
    fn versions_have_one_form_and_a_numeric_order() {
        let version = |t: &str| t.parse::<Version>();
        assert!(version("0.10.0").unwrap() > version("0.9.9").unwrap());
        for bad in [
            "1.2",
            "1.2.3.4",
            "01.2.3",
            "+1.2.3",
            "1.2.x",
            "1.2.70000",
            "..\\a.1.2",
            "",
        ] {
            assert!(version(bad).is_err(), "{bad}");
        }
    }
}
