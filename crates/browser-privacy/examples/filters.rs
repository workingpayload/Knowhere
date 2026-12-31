//! Times the filter lists of a profile: `filters DIR`, the `Filters` folder.
//! It only reads the folder if the caches in it are current.

use browser_privacy::{List, WebRequest, load_list};
use std::{hint::black_box, path::PathBuf, time::Instant};

const KINDS: [&str; 5] = ["script", "image", "xmlhttprequest", "stylesheet", "font"];
const HOSTS: [&str; 6] = [
    "cdn.news.test",
    "www.googletagmanager.com",
    "securepubads.g.doubleclick.net",
    "static.shop.test",
    "connect.facebook.net",
    "images.example.org",
];

fn main() {
    let dir = PathBuf::from(std::env::args_os().nth(1).expect("the Filters folder"));
    let mut loads = Vec::new();
    let mut lists = Vec::new();
    for _ in 0..7 {
        let start = Instant::now();
        lists = List::ALL.map(|list| load_list(&dir, list)).into();
        loads.push(start.elapsed());
    }
    loads.sort();
    let cached = lists.iter().all(|(_, status)| status.cached);
    println!("load both lists: {:?} (cached: {cached})", loads[3]);

    let source = "https://www.news.test/";
    let urls: Vec<_> = (0..3000)
        .map(|i| {
            let host = HOSTS[i % HOSTS.len()];
            (
                format!("https://{host}/assets/v{i}/module-{i}/file.js?session={i}&page=home"),
                KINDS[i % KINDS.len()],
            )
        })
        .collect();
    let mut times = Vec::new();
    let mut blocked = 0;
    for _ in 0..7 {
        blocked = 0;
        let start = Instant::now();
        for (url, kind) in &urls {
            let request = WebRequest::new(url, source, kind, "GET").expect("a web address");
            black_box(request.third_party());
            blocked += usize::from(lists.iter().any(|(filters, _)| filters.blocks(&request)));
        }
        times.push(start.elapsed());
    }
    times.sort();
    println!(
        "judge one request: {:?} ({blocked} of {} blocked)",
        times[3] / urls.len() as u32,
        urls.len()
    );
}
