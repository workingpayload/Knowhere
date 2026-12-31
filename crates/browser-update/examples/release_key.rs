//! Makes the key for updates and signs announcements. It belongs on the
//! computer that holds the private key, never on a build server.

use browser_update::{Release, to_hex};
use ring::{
    digest::{SHA256, digest},
    rand::SystemRandom,
    signature::{Ed25519KeyPair, KeyPair},
};
use std::{error::Error, fs, io::Write, time::SystemTime};

const USAGE: &str = "release_key new KEY_FILE
release_key public KEY_FILE
release_key sign KEY_FILE VERSION INSTALLER DAYS OUTPUT";

fn main() -> Result<(), Box<dyn Error>> {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let arguments: Vec<&str> = arguments.iter().map(String::as_str).collect();
    let pair = |file: &str| -> Result<Ed25519KeyPair, Box<dyn Error>> {
        Ed25519KeyPair::from_pkcs8(&fs::read(file)?).map_err(|_| "not a key file".into())
    };
    match arguments[..] {
        ["new", file] => {
            let key = Ed25519KeyPair::generate_pkcs8(&SystemRandom::new())
                .map_err(|_| "no random numbers")?;
            // Never replace a key: everybody who has the browser relies on it.
            fs::File::create_new(file)?.write_all(key.as_ref())?;
            println!("{}", to_hex(pair(file)?.public_key().as_ref()));
        }
        ["public", file] => println!("{}", to_hex(pair(file)?.public_key().as_ref())),
        ["sign", file, version, installer, days, output] => {
            let pair = pair(file)?;
            let data = fs::read(installer)?;
            let now = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH)?;
            let release = Release {
                version: version.parse()?,
                size: data.len() as u64,
                sha256: to_hex(digest(&SHA256, &data).as_ref()),
                expires: now.as_secs() + days.parse::<u64>()? * 86400,
            };
            if !installer.ends_with(&release.file_name()) {
                return Err(format!("the installer must be called {}", release.file_name()).into());
            }
            let text = release.announce(|text| pair.sign(text).as_ref().to_vec())?;
            if Release::verify(&text, pair.public_key().as_ref()).as_ref() != Ok(&release) {
                return Err("the result would not be accepted".into());
            }
            fs::write(output, text)?;
            println!("{output}: version {version}, valid for {days} days");
        }
        _ => return Err(USAGE.into()),
    }
    Ok(())
}
