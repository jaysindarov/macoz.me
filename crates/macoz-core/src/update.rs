//! Update channels and version rules (`plan.md` Phase 7).
//!
//! A release feed is one small JSON file per channel and processor architecture
//! ([`feed_file`]: `feed-stable-x64.json`, `feed-beta-arm64.json`), listing the newest package
//! for that architecture with its SHA-256. One file per architecture, so an Arm64 PC is never
//! offered the x64 installer: both release builds used to write the same `feed-stable.json`, and
//! the last one uploaded won. This module decides *whether* to update and checks
//! the download; fetching and installing live elsewhere. Rules: never downgrade, `stable` never
//! offers a pre-release, `beta` offers whichever of beta and stable is newer.

use std::cmp::Ordering;

use serde::{Deserialize, Serialize};

/// `major.minor.patch` with an optional `-pre.release` tag.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Version {
    pub major: u32,
    pub minor: u32,
    pub patch: u32,
    pub pre: Option<String>,
}

impl Version {
    pub fn parse(text: &str) -> Option<Self> {
        let text = text.trim().trim_start_matches('v');
        let (core, pre) = match text.split_once('-') {
            Some((c, p)) if !p.is_empty() => (c, Some(p.to_string())),
            Some(_) => return None,
            None => (text, None),
        };
        let mut it = core.split('.');
        let v = Version {
            major: it.next()?.parse().ok()?,
            minor: it.next()?.parse().ok()?,
            patch: it.next()?.parse().ok()?,
            pre,
        };
        it.next().is_none().then_some(v)
    }

    pub fn is_prerelease(&self) -> bool {
        self.pre.is_some()
    }
}

impl Ord for Version {
    fn cmp(&self, o: &Self) -> Ordering {
        (self.major, self.minor, self.patch)
            .cmp(&(o.major, o.minor, o.patch))
            .then_with(|| match (&self.pre, &o.pre) {
                (None, None) => Ordering::Equal,
                (None, Some(_)) => Ordering::Greater, // 1.0.0 is newer than 1.0.0-beta.2
                (Some(_), None) => Ordering::Less,
                (Some(a), Some(b)) => compare_pre(a, b),
            })
    }
}

impl PartialOrd for Version {
    fn partial_cmp(&self, o: &Self) -> Option<Ordering> {
        Some(self.cmp(o))
    }
}

/// `beta.2` < `beta.10`: dotted parts compare as numbers when both are numbers.
fn compare_pre(a: &str, b: &str) -> Ordering {
    let (mut x, mut y) = (a.split('.'), b.split('.'));
    loop {
        match (x.next(), y.next()) {
            (None, None) => return Ordering::Equal,
            (None, Some(_)) => return Ordering::Less,
            (Some(_), None) => return Ordering::Greater,
            (Some(p), Some(q)) => {
                let o = match (p.parse::<u64>(), q.parse::<u64>()) {
                    (Ok(m), Ok(n)) => m.cmp(&n),
                    _ => p.cmp(q),
                };
                if o != Ordering::Equal {
                    return o;
                }
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Channel {
    Stable,
    Beta,
}

/// One published package.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Release {
    pub version: String,
    pub url: String,
    pub sha256: String,
    pub size: u64,
    #[serde(default)]
    pub notes: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Feed {
    pub schema: u32,
    #[serde(default)]
    pub stable: Option<Release>,
    #[serde(default)]
    pub beta: Option<Release>,
}

/// The processor architecture name used in release file names (`Macoz-0.1.0-x64.exe`), for a
/// Rust `target_arch` (`std::env::consts::ARCH`). `None` for one Macoz does not ship.
pub fn arch_name(target_arch: &str) -> Option<&'static str> {
    match target_arch {
        "x86_64" => Some("x64"),
        "aarch64" => Some("arm64"),
        _ => None,
    }
}

/// The feed file for `channel` on `arch` (an [`arch_name`]): `feed-stable-x64.json`.
pub fn feed_file(channel: Channel, arch: &str) -> String {
    let channel = match channel {
        Channel::Stable => "stable",
        Channel::Beta => "beta",
    };
    format!("feed-{channel}-{arch}.json")
}

/// The feed file this build reads, `None` on an architecture Macoz does not ship.
pub fn own_feed_file(channel: Channel) -> Option<String> {
    arch_name(std::env::consts::ARCH).map(|a| feed_file(channel, a))
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Decision {
    UpToDate,
    Available(Release),
    /// The feed names something we will not install, and why.
    Refused(String),
}

/// What to do about `feed` for someone running `current` on `channel`.
pub fn decide(current: &str, channel: Channel, feed: &Feed) -> Decision {
    let Some(cur) = Version::parse(current) else {
        return Decision::Refused(format!(
            "this build's version '{current}' is not understood"
        ));
    };
    let mut candidates: Vec<&Release> = Vec::new();
    candidates.extend(feed.stable.iter());
    if channel == Channel::Beta {
        candidates.extend(feed.beta.iter());
    }
    let mut best: Option<(Version, &Release)> = None;
    for r in candidates {
        let Some(v) = Version::parse(&r.version) else {
            continue;
        };
        // The stable channel is never handed a pre-release, whatever the feed says.
        if channel == Channel::Stable && v.is_prerelease() {
            continue;
        }
        if best.as_ref().map_or(true, |(b, _)| v > *b) {
            best = Some((v, r));
        }
    }
    match best {
        Some((v, r)) if v > cur => {
            if r.sha256.len() != 64 || !r.sha256.bytes().all(|b| b.is_ascii_hexdigit()) {
                return Decision::Refused("the release has no valid checksum".into());
            }
            if !r.url.starts_with("https://") {
                return Decision::Refused("the release is not served over HTTPS".into());
            }
            Decision::Available(r.clone())
        }
        _ => Decision::UpToDate,
    }
}

/// Does the downloaded package match what the feed promised?
pub fn verify(bytes: &[u8], release: &Release) -> Result<(), String> {
    if bytes.len() as u64 != release.size {
        return Err(format!(
            "expected {} bytes, got {}",
            release.size,
            bytes.len()
        ));
    }
    let got = crate::sha256::hex(bytes);
    if !got.eq_ignore_ascii_case(&release.sha256) {
        return Err("the download's checksum does not match the feed".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rel(version: &str) -> Release {
        Release {
            version: version.into(),
            url: "https://example.org/x".into(),
            sha256: "a".repeat(64),
            size: 10,
            notes: String::new(),
        }
    }

    #[test]
    fn each_architecture_has_its_own_feed() {
        assert_eq!(arch_name("x86_64"), Some("x64"));
        assert_eq!(arch_name("aarch64"), Some("arm64"));
        assert_eq!(arch_name("x86"), None);
        assert_eq!(feed_file(Channel::Stable, "x64"), "feed-stable-x64.json");
        assert_eq!(feed_file(Channel::Beta, "arm64"), "feed-beta-arm64.json");
        assert_ne!(
            feed_file(Channel::Stable, "x64"),
            feed_file(Channel::Stable, "arm64")
        );
    }

    #[test]
    fn versions_order_like_semver() {
        let v = |s| Version::parse(s).unwrap();
        assert!(v("1.0.0") > v("0.9.9"));
        assert!(v("1.0.0") > v("1.0.0-beta.2"));
        assert!(v("1.0.0-beta.10") > v("1.0.0-beta.2"));
        assert!(v("1.0.1-beta.1") > v("1.0.0"));
        assert_eq!(v("v2.3.4"), v("2.3.4"));
        assert!(Version::parse("1.2").is_none());
        assert!(Version::parse("1.2.3.4").is_none());
        assert!(Version::parse("x.y.z").is_none());
        assert!(Version::parse("1.0.0-").is_none());
    }

    #[test]
    fn stable_never_gets_a_prerelease() {
        let feed = Feed {
            schema: 1,
            stable: Some(rel("1.2.0-rc.1")),
            beta: Some(rel("1.3.0-beta.1")),
        };
        assert_eq!(decide("1.0.0", Channel::Stable, &feed), Decision::UpToDate);
        let feed = Feed {
            schema: 1,
            stable: Some(rel("1.1.0")),
            beta: Some(rel("1.2.0-beta.1")),
        };
        assert_eq!(
            decide("1.0.0", Channel::Stable, &feed),
            Decision::Available(rel("1.1.0"))
        );
        assert_eq!(
            decide("1.0.0", Channel::Beta, &feed),
            Decision::Available(rel("1.2.0-beta.1"))
        );
    }

    #[test]
    fn beta_takes_stable_when_stable_is_newer() {
        let feed = Feed {
            schema: 1,
            stable: Some(rel("1.2.0")),
            beta: Some(rel("1.2.0-beta.3")),
        };
        assert_eq!(
            decide("1.2.0-beta.1", Channel::Beta, &feed),
            Decision::Available(rel("1.2.0"))
        );
    }

    #[test]
    fn never_downgrades_or_repeats() {
        let feed = Feed {
            schema: 1,
            stable: Some(rel("1.0.0")),
            beta: None,
        };
        assert_eq!(decide("1.0.0", Channel::Stable, &feed), Decision::UpToDate);
        assert_eq!(decide("1.4.0", Channel::Stable, &feed), Decision::UpToDate);
        assert_eq!(
            decide("1.0.0", Channel::Stable, &Feed::default()),
            Decision::UpToDate
        );
    }

    #[test]
    fn unsafe_feed_entries_are_refused() {
        let mut r = rel("2.0.0");
        r.url = "http://example.org/x".into();
        let feed = Feed {
            schema: 1,
            stable: Some(r),
            beta: None,
        };
        assert!(matches!(
            decide("1.0.0", Channel::Stable, &feed),
            Decision::Refused(_)
        ));
        let mut r = rel("2.0.0");
        r.sha256 = "zz".into();
        let feed = Feed {
            schema: 1,
            stable: Some(r),
            beta: None,
        };
        assert!(matches!(
            decide("1.0.0", Channel::Stable, &feed),
            Decision::Refused(_)
        ));
        assert!(matches!(
            decide("nonsense", Channel::Stable, &Feed::default()),
            Decision::Refused(_)
        ));
    }

    #[test]
    fn downloads_are_checked() {
        let data = b"abc";
        let r = Release {
            version: "1.0.0".into(),
            url: "https://x".into(),
            sha256: crate::sha256::hex(data),
            size: 3,
            notes: String::new(),
        };
        assert!(verify(data, &r).is_ok());
        assert!(verify(b"abd", &r).is_err());
        assert!(verify(b"abcd", &r).is_err());
    }

    #[test]
    fn feed_json_round_trips() {
        let text = r#"{"schema":1,"stable":{"version":"1.0.0","url":"https://x/y","sha256":"00","size":1}}"#;
        let feed: Feed = serde_json::from_str(text).unwrap();
        assert_eq!(feed.stable.unwrap().version, "1.0.0");
        assert!(feed.beta.is_none());
    }
}
