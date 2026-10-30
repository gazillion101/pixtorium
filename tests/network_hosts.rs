//! PV-2: the program talks to a short, known list of hosts. The site says
//! the program has no analytics, crash reports or update checks and sends a
//! picture only to the AI service the person set up; a new host in the
//! source fails this test until it is added here with its reason (and the
//! claim is looked at again).

use std::collections::BTreeSet;

/// Every host the source may name, and why.
const ALLOWED: &[&str] = &[
    // Models the program downloads when a feature first needs them (pinned by
    // SHA-256): their publishers and our own site.
    "huggingface.co",
    "qaihub-public-assets.s3.us-west-2.amazonaws.com",
    "pixtorium.com",
    // The AI services a person sets up with their own key; the picture goes
    // straight to the one chosen. Each also has its key page linked.
    "api.openai.com",
    "api.anthropic.com",
    "api.deepseek.com",
    "openrouter.ai",
    "generativelanguage.googleapis.com",
    "api.moonshot.ai",
    "api.z.ai",
    "dashscope-intl.aliyuncs.com",
    "platform.openai.com",
    "platform.deepseek.com",
    "platform.moonshot.ai",
    "console.anthropic.com",
    "aistudio.google.com",
    "z.ai",
    "www.alibabacloud.com",
    // Links in About and in the file formats' XML.
    "github.com",
    "www.w3.org",
    "ns.adobe.com",
    // XMP namespace names of HDR gain maps and Dublin Core, in the photo
    // details read and written (F-19): names, never contacted.
    "ns.apple.com",
    "ns.google.com",
    "purl.org",
    // This computer and the local network: a picture server or a language
    // model the person runs.
    "127.0.0.1",
    "localhost",
];

fn hosts_in(text: &str, found: &mut BTreeSet<String>) {
    for part in text.split("http").skip(1) {
        let Some(rest) = part
            .strip_prefix("://")
            .or_else(|| part.strip_prefix("s://"))
        else {
            continue;
        };
        let host: String = rest
            .chars()
            .take_while(|c| c.is_ascii_alphanumeric() || *c == '.' || *c == '-')
            .collect();
        if !host.is_empty() {
            found.insert(host.trim_end_matches('.').to_string());
        }
    }
}

fn walk(dir: &std::path::Path, found: &mut BTreeSet<String>) {
    for e in std::fs::read_dir(dir).unwrap() {
        let p = e.unwrap().path();
        if p.is_dir() {
            walk(&p, found);
        } else if p.extension().is_some_and(|x| x == "rs" || x == "js") {
            hosts_in(&std::fs::read_to_string(&p).unwrap(), found);
        }
    }
}

/// A host only tests and examples use: documentation names and private
/// network addresses.
fn is_placeholder(h: &str) -> bool {
    h == "x"
        || h == "h"
        || h.ends_with(".example")
        || h.ends_with(".example.com")
        || h.starts_with("192.168.")
        || h.starts_with("10.")
}

#[test]
fn the_program_names_only_the_hosts_it_is_known_to_talk_to() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut found = BTreeSet::new();
    for dir in ["src", "web"] {
        walk(&root.join(dir), &mut found);
    }
    assert!(found.len() > 10, "the scan found nothing: {found:?}");
    let unknown: Vec<_> = found
        .iter()
        .filter(|h| !is_placeholder(h) && !ALLOWED.contains(&h.as_str()))
        .collect();
    assert!(
        unknown.is_empty(),
        "new hosts in the source: {unknown:?}; add each to ALLOWED in tests/network_hosts.rs with its reason, and check the privacy text on the site"
    );
    for h in ALLOWED {
        assert!(
            found.contains(*h),
            "{h} is allowed but no longer used; remove it"
        );
    }
}
