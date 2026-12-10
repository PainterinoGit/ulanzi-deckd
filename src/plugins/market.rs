//! The plugin lists deckd offers: Ulanzi's marketplace (the undocumented list Ulanzi Studio reads), the community
//! store, and for Stream Deck plugins the OpenAction list and the archive OpenDeck uses. Everything in them is
//! foreign text; downloads go only to the hosts named here.
use anyhow::Context;
use serde::Serialize;
use serde_json::Value;
use std::time::Duration;

const ULANZI: &str = "https://www.ulanzistudio.com/product/list?os=3&type=1";
const COMMUNITY: &str = "https://narlei.github.io/ulanzicommunitystore/catalog.json";
const OPENACTION: &str = "https://openactionapi.github.io/plugins/catalogue.json";
const ARCHIVE: &str = "https://plugins.amankhanna.me/catalogue.json";
const HOSTS: [&str; 7] = ["www.ulanzistudio.com", "cdn.ulanzistudio.com", "github.com", "narlei.github.io",
    "openactionapi.github.io", "plugins.amankhanna.me", "api.github.com"];
/// An address ending like this names a repository's releases, not the plugin itself.
const RELEASES: &str = "/releases?per_page=10";
const LIST_MAX: u64 = 4 << 20;
const PLUGIN_MAX: u64 = 80 << 20;
const ENTRIES_MAX: usize = 1000;
const PICTURE_MAX: u64 = 3 << 20;
const SHOTS_MAX: usize = 8;
/// Where an entry's own web page may be.
const LINKS: [&str; 2] = ["https://github.com/", "https://bbs.ulanzistudio.com/"];

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Entry {
    /// "ulanzi", "community", "openaction" or "elgato".
    pub source: &'static str,
    pub id: String,
    /// The plugin folder it installs, where the list tells.
    pub folder: Option<String>,
    pub name: String,
    pub author: String,
    pub description: String,
    pub version: String,
    pub size: String,
    pub category: String,
    pub downloads: u64,
    /// Day of the last change, "2026-06-01".
    pub updated: String,
    pub long: String,
    pub changes: String,
    pub link: String,
    pub security: String,
    /// Which pictures there are; their addresses stay here.
    pub icon: bool,
    pub cover: bool,
    pub shots: usize,
    #[serde(skip)]
    pub pictures: Pictures,
    #[serde(skip)]
    pub url: String,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Pictures {
    icon: Option<String>,
    cover: Option<String>,
    shots: Vec<String>,
}

impl Entry {
    #[cfg(test)]
    pub fn set_icon(&mut self, url: &str) {
        self.pictures.icon = Some(url.into());
    }

    /// "icon", "cover" or a screenshot's number.
    pub fn picture_url(&self, which: &str) -> Option<&str> {
        match which {
            "icon" => self.pictures.icon.as_deref(),
            "cover" => self.pictures.cover.as_deref(),
            n => self.pictures.shots.get(n.parse::<usize>().ok()?).map(String::as_str),
        }
    }
}

/// https to a listed host, no tricks in the authority.
pub fn allowed(url: &str) -> bool {
    let Some(rest) = url.strip_prefix("https://") else { return false };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    !url.contains('\\') && (HOSTS.contains(&authority)
        || authority.strip_suffix(".githubusercontent.com").is_some_and(|sub| !sub.is_empty() && sub.bytes().all(|b| b.is_ascii_alphanumeric() || b"-.".contains(&b))))
}

fn text(v: &Value, max: usize) -> String {
    v.as_str().unwrap_or_default().chars().filter(|c| !c.is_control()).take(max).collect()
}

/// Like `text`, but paragraphs stay. The community store writes Markdown; its bold marks disturb as plain text.
fn prose(v: &Value) -> String {
    v.as_str().unwrap_or_default().replace("**", "").chars().filter(|&c| c == '\n' || !c.is_control()).take(4000).collect()
}

fn picture(v: &Value) -> Option<String> {
    // Ulanzi's second name for the same files; an underscore is no proper host name.
    let url = v.as_str()?.replace(' ', "%20").replacen("https://api_global.ulanzistudio.com/", "https://www.ulanzistudio.com/", 1);
    allowed(&url).then_some(url)
}

/// A data address for what really is a picture; the page shows it in an <img>, where an SVG runs nothing.
fn data_address(b: &[u8]) -> Option<String> {
    use base64::Engine;
    let kind = if b.starts_with(b"\x89PNG") {
        "png"
    } else if b.starts_with(b"\xff\xd8\xff") {
        "jpeg"
    } else if b.starts_with(b"GIF8") {
        "gif"
    } else if b.starts_with(b"RIFF") && b.get(8..12) == Some(b"WEBP") {
        "webp"
    } else {
        let head = String::from_utf8_lossy(&b[..b.len().min(1000)]);
        let head = head.trim_start_matches('\u{feff}').trim_start();
        let svg = head.starts_with("<svg") || (head.starts_with("<?xml") || head.starts_with("<!--")) && head.contains("<svg");
        svg.then_some("svg+xml")?
    };
    Some(format!("data:image/{kind};base64,{}", base64::engine::general_purpose::STANDARD.encode(b)))
}

/// "x.ulanziPlugin" from a download address, with or without a version behind it.
fn folder_of(url: &str) -> Option<String> {
    let file = url.rsplit('/').next()?;
    let end = file.find(".ulanziPlugin")? + ".ulanziPlugin".len();
    Some(file[..end].to_string())
}

/// Listed for Windows, or for no system at all.
fn windows(platforms: &Value) -> bool {
    platforms.as_array().is_none_or(|a| a.is_empty() || a.iter().any(|p| p.as_str().is_some_and(|p| p.to_ascii_lowercase().starts_with("win"))))
}

struct Fields {
    list: &'static str,
    id: &'static str,
    name: &'static str,
    description: &'static str,
    url: &'static str,
    platforms: &'static str,
    category: &'static str,
    downloads: &'static str,
    updated: &'static str,
    icon: &'static str,
}

fn parse(body: &[u8], source: &'static str, f: Fields) -> Option<Vec<Entry>> {
    let v: Value = serde_json::from_slice(body).ok()?;
    let found = v[f.list].as_array()?.iter().filter_map(|p| {
        let url = p[f.url].as_str()?.to_string();
        let (id, name) = (text(&p[f.id], 200), text(&p[f.name], 100));
        let pictures = Pictures {
            icon: picture(&p[f.icon]),
            cover: picture(&p["cover"]),
            shots: p["screenshots"].as_array().into_iter().flatten().filter_map(picture).take(SHOTS_MAX).collect(),
        };
        // The community store names one page, Ulanzi a list.
        let link = text(p["sourceUrl"].as_str().map_or(&p["additionalLink"][0], |_| &p["sourceUrl"]), 300);
        (allowed(&url) && !id.is_empty() && !name.is_empty() && windows(&p[f.platforms])).then(|| Entry {
            category: text(&p[f.category], 40),
            downloads: p[f.downloads].as_u64().unwrap_or_default(),
            updated: text(&p[f.updated], 10),
            long: prose(&p["longDescription"]),
            changes: prose(&p["changelog"]),
            link: if LINKS.iter().any(|l| link.starts_with(l)) { link } else { String::new() },
            security: text(&p["security"]["status"], 20),
            icon: pictures.icon.is_some(),
            cover: pictures.cover.is_some(),
            shots: pictures.shots.len(),
            pictures,
            source,
            folder: folder_of(&url),
            id,
            name,
            author: text(&p["author"], 100),
            description: text(&p[f.description], 600),
            version: text(&p["version"], 30),
            size: text(&p["size"], 20),
            url,
        })
    });
    Some(unique(found))
}

fn unique(found: impl Iterator<Item = Entry>) -> Vec<Entry> {
    let mut seen = std::collections::HashSet::new();
    found.filter(|e| seen.insert(e.id.clone())).take(ENTRIES_MAX).collect()
}

fn parse_ulanzi(body: &[u8]) -> Option<Vec<Entry>> {
    parse(body, "ulanzi", Fields { list: "data", id: "uuid", name: "productName", description: "overview", url: "fileUrl", platforms: "os",
        category: "contentType", downloads: "download", updated: "updateTime", icon: "iconUrl" })
}

pub(crate) fn parse_community(body: &[u8]) -> Option<Vec<Entry>> {
    parse(body, "community", Fields { list: "plugins", id: "id", name: "name", description: "description", url: "downloadUrl", platforms: "platforms",
        category: "category", downloads: "downloads", updated: "publishedAt", icon: "icon" })
}

/// An ID or repository name that can go into an address as it is.
fn word(s: &str) -> bool {
    !s.is_empty() && s.len() <= 200 && !s.starts_with('.') && s.bytes().all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
}

/// What both Stream Deck lists tell about a plugin.
fn stream_deck(source: &'static str, id: &str, p: &Value, url: String, icon: String, link: &str) -> Option<Entry> {
    let name = text(&p["name"], 100);
    let icon = Some(icon).filter(|i| allowed(i));
    let link = link.chars().filter(|c| !c.is_control()).take(300).collect::<String>();
    (word(id) && !name.is_empty() && allowed(&url)).then(|| Entry {
        source,
        id: id.to_string(),
        folder: Some(format!("{id}.sdPlugin")),
        name,
        author: text(&p["author"], 100),
        description: text(&p["description"], 600),
        version: text(&p["version"], 30),
        link: if LINKS.iter().any(|l| link.starts_with(l)) { link } else { String::new() },
        icon: icon.is_some(),
        pictures: Pictures { icon, ..Default::default() },
        url,
        ..Default::default()
    })
}

/// An object by plugin ID. Most entries name only their repository.
fn parse_openaction(body: &[u8]) -> Option<Vec<Entry>> {
    let v: Value = serde_json::from_slice(body).ok()?;
    Some(unique(v.as_object()?.iter().filter_map(|(id, p)| {
        let repository = p["repository"].as_str().unwrap_or_default().trim_end_matches('/');
        let url = match p["download_url"].as_str() {
            Some(url) => url.to_string(),
            None => {
                let (owner, name) = repository.strip_prefix("https://github.com/")?.split_once('/')?;
                (word(owner) && word(name)).then(|| format!("https://api.github.com/repos/{owner}/{name}{RELEASES}"))?
            }
        };
        stream_deck("openaction", id, p, url, format!("https://openactionapi.github.io/plugins/icons/{id}.png"), repository)
    })))
}

/// Old Elgato marketplace plugins. The list's own addresses point to Elgato; the mirror has the files.
fn parse_archive(body: &[u8]) -> Option<Vec<Entry>> {
    let v: Value = serde_json::from_slice(body).ok()?;
    Some(unique(v.as_array()?.iter().filter_map(|p| {
        let id = p["id"].as_str()?;
        let url = format!("https://plugins.amankhanna.me/rezipped/{id}.zip");
        stream_deck("elgato", id, p, url, format!("https://plugins.amankhanna.me/icons/{id}.png"), p["link"].as_str().unwrap_or_default())
    })))
}

/// The address of the file that is the plugin, from GitHub's list of releases: the newest that is no prerelease.
/// None: no such file, or several and nothing tells which is meant.
fn release_file(body: &[u8], id: &str) -> Option<String> {
    let v: Value = serde_json::from_slice(body).ok()?;
    let releases = v.as_array()?;
    let release = releases.iter().find(|r| r["prerelease"] != true).or(releases.first())?;
    let id = id.to_ascii_lowercase();
    let ranked: Vec<_> = release["assets"].as_array()?.iter().filter_map(|a| {
        let name = a["name"].as_str()?.to_ascii_lowercase();
        let package = name.ends_with(".streamdeckplugin");
        let other = ["linux", "darwin", "macos", "-mac", "_mac", "dsym", "apple"].iter().any(|o| name.contains(o));
        let windows = name.contains("windows") || name.contains("win64") || name.contains("-win");
        (package || name.ends_with(".zip")).then(|| ((!other, name.contains(&id), windows, package), a["browser_download_url"].as_str()))
    }).collect();
    let best = ranked.iter().map(|r| r.0).max()?;
    let mut first = ranked.iter().filter(|r| r.0 == best);
    match (first.next(), first.next()) {
        (Some(only), None) => only.1.map(str::to_string),
        _ => None,
    }
}

/// Follows at most three redirects, each one checked.
pub(super) fn get(url: &str, max: u64, timeout: u64, ok: fn(&str) -> bool) -> anyhow::Result<Vec<u8>> {
    let agent: ureq::Agent = ureq::Agent::config_builder().max_redirects(0).timeout_global(Some(Duration::from_secs(timeout))).build().into();
    let mut url = url.to_string();
    for _ in 0..4 {
        anyhow::ensure!(ok(&url), "the address leads somewhere deckd does not download from");
        // Not the error itself: it may name a signed download address.
        let mut r = agent.get(&url).header("User-Agent", "deckd").call().map_err(|e| match e {
            ureq::Error::StatusCode(code) => anyhow::anyhow!("the server answered {code}"),
            _ => anyhow::anyhow!("the server cannot be reached"),
        })?;
        match r.status().as_u16() {
            200 => return r.body_mut().with_config().limit(max).read_to_vec().map_err(|_| anyhow::anyhow!("the download broke off or is too large")),
            301 | 302 | 303 | 307 | 308 => {
                let to = r.headers().get("location").and_then(|l| l.to_str().ok()).unwrap_or_default();
                url = match to.strip_prefix('/').filter(|rest| !rest.starts_with('/')) {
                    Some(rest) => {
                        let (scheme, after) = url.split_once("://").unwrap_or_default();
                        format!("{scheme}://{}/{rest}", after.split('/').next().unwrap_or_default())
                    }
                    None => to.to_string(),
                };
            }
            code => anyhow::bail!("the server answered {code}"),
        }
    }
    anyhow::bail!("too many redirects")
}

#[derive(Clone)]
pub struct Market {
    ulanzi: String,
    community: String,
    openaction: String,
    archive: String,
    ok: fn(&str) -> bool,
}

impl Market {
    pub fn new() -> Market {
        Market { ulanzi: ULANZI.into(), community: COMMUNITY.into(), openaction: OPENACTION.into(), archive: ARCHIVE.into(), ok: allowed }
    }

    #[cfg(test)]
    pub fn with(ulanzi: String, community: String, ok: fn(&str) -> bool) -> Market {
        Market { ulanzi, community, openaction: String::new(), archive: String::new(), ok }
    }

    /// Everything the lists offer, and the sources that did not answer.
    pub fn list(&self) -> (Vec<Entry>, Vec<&'static str>) {
        let (mut all, mut failed) = (Vec::new(), Vec::new());
        type Parse = fn(&[u8]) -> Option<Vec<Entry>>;
        let sources: [(&str, &'static str, Parse); 4] = [(&self.ulanzi, "ulanzi", parse_ulanzi), (&self.community, "community", parse_community),
            (&self.openaction, "openaction", parse_openaction), (&self.archive, "elgato", parse_archive)];
        std::thread::scope(|s| {
            // An empty address: a test that does without this source.
            let asked: Vec<_> = sources.into_iter().filter(|source| !source.0.is_empty())
                .map(|(url, name, parse)| (name, s.spawn(move || get(url, LIST_MAX, 15, self.ok).ok().and_then(|b| parse(&b))))).collect();
            for (name, answer) in asked {
                match answer.join().ok().flatten() {
                    Some(entries) => all.extend(entries),
                    None => failed.push(name),
                }
            }
        });
        all.sort_by_key(|e| e.name.to_lowercase());
        (all, failed)
    }

    pub fn picture(&self, url: &str) -> Option<String> {
        data_address(&get(url, PICTURE_MAX, 15, self.ok).ok()?)
    }

    pub fn download(&self, entry: &Entry) -> anyhow::Result<Vec<u8>> {
        if !entry.url.ends_with(RELEASES) {
            return get(&entry.url, PLUGIN_MAX, 120, self.ok);
        }
        let releases = get(&entry.url, LIST_MAX, 15, self.ok)?;
        let file = release_file(&releases, &entry.id).context("its newest release has no file deckd can choose; download it from the plugin's page and install it from a file")?;
        get(&file, PLUGIN_MAX, 120, self.ok)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};

    #[test]
    fn only_https_to_listed_hosts() {
        for good in ["https://api.github.com/repos/a/b/releases", "https://plugins.amankhanna.me/rezipped/a.zip", "https://openactionapi.github.io/plugins/catalogue.json", "https://github.com/a/b.zip", "https://objects.githubusercontent.com/x", "https://cdn.ulanzistudio.com/u/1.zip", "https://www.ulanzistudio.com/product/list?os=3"] {
            assert!(allowed(good), "{good}");
        }
        for bad in ["https://appstore.elgato.com/a.streamDeckPlugin", "http://github.com/a.zip", "https://github.com.evil.de/a", "https://github.com@evil.de/a", "https://evil.de/https://github.com/",
            "https://github.com:8443/a", r"https://evil.de\@github.com/", "https://.githubusercontent.com/", "https://evilgithubusercontent.com/", "file:///c:/x", ""] {
            assert!(!allowed(bad), "{bad}");
        }
    }

    const U: &str = r#"{"code":0,"data":[
        {"uuid":"com.x.a","productName":"A\u0007lpha","author":"x","overview":"o","version":"1.0","size":"4KB","os":["Windows","Mac"],"fileUrl":"https://www.ulanzistudio.com/p/com.x.a.ulanziPlugin.zip"},
        {"uuid":"com.x.hash","productName":"Hashed","os":["Windows"],"fileUrl":"https://cdn.ulanzistudio.com/u/70b837.zip"},
        {"uuid":"com.x.mac","productName":"Mac","os":["Mac"],"fileUrl":"https://cdn.ulanzistudio.com/u/m.zip"},
        {"uuid":"com.x.evil","productName":"Evil","os":["Windows"],"fileUrl":"https://evil.de/e.zip"},
        {"productName":"no id","fileUrl":"https://cdn.ulanzistudio.com/u/n.zip"}]}"#;
    const C: &str = r#"{"plugins":[
        {"id":"me.x.c.ulanziPlugin","name":"charlie","description":"d","version":"2","platforms":["windows","mac"],"downloadUrl":"https://github.com/x/c/releases/latest/download/me.x.c.ulanziPlugin-1.5.0.zip"},
        {"id":"me.x.m.ulanziPlugin","name":"maconly","platforms":["mac"],"downloadUrl":"https://github.com/x/m/m.zip"}]}"#;

    #[test]
    fn both_lists_become_windows_entries_from_listed_hosts() {
        let u = parse_ulanzi(U.as_bytes()).unwrap();
        assert_eq!(u.iter().map(|e| e.name.as_str()).collect::<Vec<_>>(), ["Alpha", "Hashed"]);
        assert_eq!((u[0].folder.as_deref(), u[1].folder.as_deref(), u[0].size.as_str()), (Some("com.x.a.ulanziPlugin"), None, "4KB"));
        let c = parse_community(C.as_bytes()).unwrap();
        assert_eq!((c.len(), c[0].id.as_str(), c[0].folder.as_deref()), (1, "me.x.c.ulanziPlugin", Some("me.x.c.ulanziPlugin")));
        assert!(!serde_json::to_string(&c[0]).unwrap().contains("https"), "the page never needs the address");
    }

    #[test]
    fn entries_carry_what_the_store_shows() {
        let u = parse_ulanzi(br#"{"data":[{"uuid":"a","productName":"A","fileUrl":"https://github.com/a.zip","contentType":"Tools","download":7,"updateTime":"2026-06-01",
            "iconUrl":"https://api_global.ulanzistudio.com/an i.png","additionalLink":["https://bbs.ulanzistudio.com/t"]}]}"#).unwrap();
        assert_eq!((u[0].category.as_str(), u[0].downloads, u[0].updated.as_str(), u[0].link.as_str()), ("Tools", 7, "2026-06-01", "https://bbs.ulanzistudio.com/t"));
        assert_eq!((u[0].picture_url("icon"), u[0].picture_url("cover")), (Some("https://www.ulanzistudio.com/an%20i.png"), None));
        let c = parse_community(br#"{"plugins":[{"id":"c","name":"c","downloadUrl":"https://github.com/c.zip","category":"Audio","downloads":3,"publishedAt":"2026-12-04T13:12:34Z",
            "longDescription":"**one**\ntwo\u0007","changelog":"new","sourceUrl":"https://evil.de/x","security":{"status":"clean"},
            "icon":"https://raw.githubusercontent.com/i.svg","cover":"https://evil.de/c.png","screenshots":["https://raw.githubusercontent.com/s.png","http://github.com/t.png"]}]}"#).unwrap();
        let e = &c[0];
        assert_eq!((e.long.as_str(), e.changes.as_str(), e.updated.as_str(), e.security.as_str(), e.link.as_str()), ("one\ntwo", "new", "2026-12-04", "clean", ""));
        assert_eq!((e.icon, e.cover, e.shots), (true, false, 1));
        assert_eq!(e.picture_url("0"), Some("https://raw.githubusercontent.com/s.png"));
        assert_eq!((e.picture_url("1"), e.picture_url("x")), (None, None));
        assert!(!serde_json::to_string(e).unwrap().contains("raw.githubusercontent"), "the page gets no picture addresses");
    }

    #[test]
    fn only_pictures_become_data_addresses() {
        assert!(data_address(b"\x89PNG\r\n\x1a\nrest").unwrap().starts_with("data:image/png;base64,"));
        assert!(data_address(b"\xff\xd8\xffrest").unwrap().starts_with("data:image/jpeg;"));
        assert!(data_address(b"GIF89a..").unwrap().starts_with("data:image/gif;"));
        assert!(data_address(b"RIFF\0\0\0\0WEBPVP8 ").unwrap().starts_with("data:image/webp;"));
        assert!(data_address(b"<?xml version=\"1.0\"?><svg/>").unwrap().starts_with("data:image/svg+xml;"));
        assert!(data_address(b"<svg viewBox=\"0 0 1 1\"/>").is_some());
        for no in [&b"<html><svg/></html>"[..], b"PK\x03\x04", b""] {
            assert_eq!(data_address(no), None);
        }
    }

    /// The community store has listed one id twice; the page and `install` know an entry by it.
    #[test]
    fn one_entry_per_id() {
        let c = parse_community(br#"{"plugins":[{"id":"a","name":"first","downloadUrl":"https://github.com/a.zip"},{"id":"a","name":"second","downloadUrl":"https://github.com/b.zip"}]}"#).unwrap();
        assert_eq!(c.iter().map(|e| e.name.as_str()).collect::<Vec<_>>(), ["first"]);
    }

    #[test]
    fn stream_deck_lists() {
        let o = parse_openaction(br#"{
            "com.x.repo":{"name":"Repo","author":"a","repository":"https://github.com/me/thing/","description":"d"},
            "com.x.file":{"name":"File","repository":"https://github.com/me/f","download_url":"https://github.com/me/f/raw/main/f.streamDeckPlugin"},
            "com.x.deep":{"name":"Deep","repository":"https://github.com/me/thing/tree/main"},
            "com.x.dots":{"name":"Dots","repository":"https://github.com/../x"},
            "com.x.evil":{"name":"Evil","repository":"https://github.com/me/e","download_url":"https://evil.de/e.zip"},
            "../up":{"name":"Up","repository":"https://github.com/me/u"}}"#).unwrap();
        assert_eq!(o.iter().map(|e| (e.id.as_str(), e.url.as_str())).collect::<Vec<_>>(), [
            ("com.x.repo", "https://api.github.com/repos/me/thing/releases?per_page=10"),
            ("com.x.file", "https://github.com/me/f/raw/main/f.streamDeckPlugin")]);
        assert_eq!((o[0].folder.as_deref(), o[0].link.as_str(), o[0].icon), (Some("com.x.repo.sdPlugin"), "https://github.com/me/thing", true));
        let a = parse_archive(br#"[{"id":"com.x.a","name":"A","version":"1.6","link":"https://evil.de","download":"https://appstore.elgato.com/a"},{"id":"a/../b","name":"B"}]"#).unwrap();
        assert_eq!((a.len(), a[0].url.as_str(), a[0].link.as_str(), a[0].version.as_str()), (1, "https://plugins.amankhanna.me/rezipped/com.x.a.zip", "", "1.6"));
    }

    #[test]
    fn the_release_file_for_windows() {
        let release = |names: &[&str]| serde_json::json!({"prerelease": false, "assets": names.iter().map(|n| serde_json::json!({"name": n, "browser_download_url": n})).collect::<Vec<_>>()});
        let pick = |names: &[&str], id: &str| release_file(serde_json::json!([release(names)]).to_string().as_bytes(), id);
        for (names, id, want) in [
            (&["cz-0.2.0.zip", "cz-0.2.0.zip.sha256"][..], "x", Some("cz-0.2.0.zip")),
            (&["com.f.mute.streamDeckPlugin", "sdmicmute.dSYM.zip", "sdmicmute.pdb"], "com.f.mute", Some("com.f.mute.streamDeckPlugin")),
            (&["com.s.scriptdeck.streamDeckPlugin", "com.s.windowsscriptdeck.streamDeckPlugin"], "com.s.scriptdeck", Some("com.s.scriptdeck.streamDeckPlugin")),
            (&["p-linux.zip", "p-windows.zip", "p-macos.zip"], "x", Some("p-windows.zip")),
            (&["macrodeck.zip"], "x", Some("macrodeck.zip")),
            (&["build.zip", "Harvest.zip"], "x", None),
            (&["a.jar"], "x", None),
        ] {
            assert_eq!(pick(names, id).as_deref(), want, "{names:?}");
        }
        let mut early = release(&["beta.zip"]);
        early["prerelease"] = true.into();
        let both = serde_json::json!([early, release(&["stable.zip"])]).to_string();
        assert_eq!(release_file(both.as_bytes(), "x").as_deref(), Some("stable.zip"));
        assert_eq!(release_file(serde_json::json!([early]).to_string().as_bytes(), "x").as_deref(), Some("beta.zip"));
        assert_eq!(release_file(br#"{"message":"Not Found"}"#, "x"), None);
    }

    #[test]
    fn no_list_gives_none() {
        for body in ["<html>", "{}", r#"{"data":null}"#, ""] {
            assert!(parse_ulanzi(body.as_bytes()).is_none(), "{body}");
        }
    }

    /// Answers every request with the answer for its path.
    fn serve(answer: fn(&str) -> String) -> String {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        std::thread::spawn(move || {
            for mut s in listener.incoming().flatten() {
                let mut buf = [0; 2048];
                let n = s.read(&mut buf).unwrap_or(0);
                let path = String::from_utf8_lossy(&buf[..n]).split(' ').nth(1).unwrap_or_default().to_string();
                let _ = s.write_all(answer(&path).as_bytes());
            }
        });
        base
    }

    fn local(url: &str) -> bool {
        url.starts_with("http://127.0.0.1:")
    }

    fn ok_body(body: &str) -> String {
        format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len())
    }

    fn moved(to: &str) -> String {
        format!("HTTP/1.1 302 Found\r\nLocation: {to}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
    }

    #[test]
    fn redirects_are_followed_only_to_allowed_places() {
        let base = serve(|path| match path {
            "/start" => moved("/file"),
            "/file" => ok_body("zip"),
            "/out" => moved("http://evil.invalid/x"),
            "/round" => moved("/round"),
            _ => "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".into(),
        });
        assert_eq!(get(&format!("{base}/start"), 100, 5, local).unwrap(), b"zip");
        let why = |p: &str, max| get(&format!("{base}{p}"), max, 5, local).unwrap_err().to_string();
        assert!(why("/out", 100).contains("somewhere"));
        assert!(why("/round", 100).contains("redirects"));
        assert!(why("/gone", 100).contains("404"));
        assert!(why("/file", 2).contains("too large"));
    }

    #[test]
    fn one_broken_source_leaves_the_other() {
        let base = serve(|path| if path == "/u" { ok_body("<html>") } else { ok_body(r#"{"plugins":[{"id":"a","name":"a","downloadUrl":"https://github.com/a.zip"}]}"#) });
        let (entries, failed) = Market::with(format!("{base}/u"), format!("{base}/c"), local).list();
        assert_eq!((entries.len(), failed), (1, vec!["ulanzi"]));
    }

    #[test]
    #[ignore = "needs the internet: cargo test real_lists -- --ignored"]
    fn real_lists_answer() {
        let m = Market::new();
        let (entries, failed) = m.list();
        assert!(failed.is_empty(), "{failed:?}");
        for source in ["ulanzi", "community"] {
            let e = entries.iter().find(|e| e.source == source).unwrap();
            assert!(m.download(e).unwrap().starts_with(b"PK"), "{source}");
        }
        // One of each Stream Deck list, all the way into a plugin folder: a release's .exe, and a zip with
        // backslashes whose manifest leaves out ".exe".
        let root = crate::profile::testutil::temp("market-real");
        for (source, id) in [("openaction", "me.amankhanna.oadiscord"), ("elgato", "com.barraider.soundpad")] {
            let e = entries.iter().find(|e| e.source == source && e.id == id).unwrap();
            let zip = std::io::Cursor::new(m.download(e).unwrap());
            assert_eq!(crate::plugins::install::from_zip(&root, zip, &|| {}).unwrap(), id);
        }
        for p in crate::plugins::store::scan(&root, &mut Default::default()) {
            assert!(p.problem.is_none() && p.exe(), "{}: {:?}", p.id, p.problem);
        }
        // A download address of OpenAction's own, through GitHub's redirect. Whether it runs here is its affair.
        let e = entries.iter().find(|e| e.source == "openaction" && e.id == "com.5e.hwinfo-reader").unwrap();
        let zip = std::io::Cursor::new(m.download(e).unwrap());
        crate::plugins::install::from_zip(&crate::profile::testutil::temp("market-direct"), zip, &|| {}).unwrap();
        let lost: Vec<_> = std::thread::scope(|s| {
            let m = &m;
            let asked: Vec<_> = entries.iter().filter_map(|e| e.picture_url("icon").map(|u| (u, s.spawn(move || m.picture(u))))).collect();
            asked.into_iter().filter_map(|(u, t)| t.join().ok().flatten().is_none().then_some(u)).collect()
        });
        assert!(lost.len() < entries.len() / 10, "{lost:?}");
        println!("{} entries, icons lost: {}, of these still lost alone: {:?}", entries.len(), lost.len(), lost.iter().filter(|u| m.picture(u).is_none()).collect::<Vec<_>>());
        println!("entries with downloads: {}", entries.iter().filter(|e| e.downloads > 0).count());
    }
}
