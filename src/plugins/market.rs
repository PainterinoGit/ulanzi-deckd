//! The two plugin lists deckd offers: Ulanzi's marketplace (the undocumented list Ulanzi Studio reads) and the
//! community store. Everything in them is foreign text; downloads go only to the hosts named here.
use serde::Serialize;
use serde_json::Value;
use std::time::Duration;

const ULANZI: &str = "https://www.ulanzistudio.com/product/list?os=3&type=1";
const COMMUNITY: &str = "https://narlei.github.io/ulanzicommunitystore/catalog.json";
const HOSTS: [&str; 4] = ["www.ulanzistudio.com", "cdn.ulanzistudio.com", "github.com", "narlei.github.io"];
const LIST_MAX: u64 = 4 << 20;
const PLUGIN_MAX: u64 = 80 << 20;
const ENTRIES_MAX: usize = 1000;

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Entry {
    /// "ulanzi" or "community".
    pub source: &'static str,
    pub id: String,
    /// The plugin folder it installs, where the list tells.
    pub folder: Option<String>,
    pub name: String,
    pub author: String,
    pub description: String,
    pub version: String,
    pub size: String,
    #[serde(skip)]
    pub url: String,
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
}

fn parse(body: &[u8], source: &'static str, f: Fields) -> Option<Vec<Entry>> {
    let v: Value = serde_json::from_slice(body).ok()?;
    let found = v[f.list].as_array()?.iter().filter_map(|p| {
        let url = p[f.url].as_str()?.to_string();
        let (id, name) = (text(&p[f.id], 200), text(&p[f.name], 100));
        (allowed(&url) && !id.is_empty() && !name.is_empty() && windows(&p[f.platforms])).then(|| Entry {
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
    Some(found.take(ENTRIES_MAX).collect())
}

fn parse_ulanzi(body: &[u8]) -> Option<Vec<Entry>> {
    parse(body, "ulanzi", Fields { list: "data", id: "uuid", name: "productName", description: "overview", url: "fileUrl", platforms: "os" })
}

fn parse_community(body: &[u8]) -> Option<Vec<Entry>> {
    parse(body, "community", Fields { list: "plugins", id: "id", name: "name", description: "description", url: "downloadUrl", platforms: "platforms" })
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
    ok: fn(&str) -> bool,
}

impl Market {
    pub fn new() -> Market {
        Market { ulanzi: ULANZI.into(), community: COMMUNITY.into(), ok: allowed }
    }

    #[cfg(test)]
    pub fn with(ulanzi: String, community: String, ok: fn(&str) -> bool) -> Market {
        Market { ulanzi, community, ok }
    }

    /// Everything both lists offer, and the sources that did not answer.
    pub fn list(&self) -> (Vec<Entry>, Vec<&'static str>) {
        let (mut all, mut failed) = (Vec::new(), Vec::new());
        type Parse = fn(&[u8]) -> Option<Vec<Entry>>;
        let sources: [(&str, &'static str, Parse); 2] = [(&self.ulanzi, "ulanzi", parse_ulanzi), (&self.community, "community", parse_community)];
        std::thread::scope(|s| {
            let asked = sources.map(|(url, name, parse)| (name, s.spawn(move || get(url, LIST_MAX, 15, self.ok).ok().and_then(|b| parse(&b)))));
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

    pub fn download(&self, entry: &Entry) -> anyhow::Result<Vec<u8>> {
        get(&entry.url, PLUGIN_MAX, 120, self.ok)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};

    #[test]
    fn only_https_to_listed_hosts() {
        for good in ["https://github.com/a/b.zip", "https://objects.githubusercontent.com/x", "https://cdn.ulanzistudio.com/u/1.zip", "https://www.ulanzistudio.com/product/list?os=3"] {
            assert!(allowed(good), "{good}");
        }
        for bad in ["http://github.com/a.zip", "https://github.com.evil.de/a", "https://github.com@evil.de/a", "https://evil.de/https://github.com/",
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
        println!("{} entries", entries.len());
    }
}
