//! Icons for the editor: own files and the packs Ulanzi Studio downloaded (read only). A chosen icon is checked,
//! cleaned and copied into the profile's own `icons/`.

use crate::profile::own;
use anyhow::Context;
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashSet};
use std::path::{Component, Path, PathBuf};

/// Largest icon file taken.
const MAX: usize = 2 * 1024 * 1024;

/// The bytes to store for a picture of type `ext`; refused when it is not that, too large or not readable.
pub fn clean(bytes: &[u8], ext: &str) -> anyhow::Result<Vec<u8>> {
    anyhow::ensure!(bytes.len() <= MAX, "the picture is larger than 2 MB");
    let magic: &[&[u8]] = match ext {
        "png" => &[b"\x89PNG\r\n\x1a\n"],
        "jpg" | "jpeg" => &[b"\xff\xd8\xff"],
        "gif" => &[b"GIF87a", b"GIF89a"],
        "webp" => {
            anyhow::ensure!(bytes.len() > 12 && bytes.starts_with(b"RIFF") && &bytes[8..12] == b"WEBP", "the file is not a webp picture");
            return Ok(bytes.to_vec());
        }
        "svg" => return Ok(clean_svg(std::str::from_utf8(bytes).context("not a text file")?)?.into_bytes()),
        _ => anyhow::bail!("only PNG, JPG, GIF, WebP and SVG pictures"),
    };
    anyhow::ensure!(magic.iter().any(|m| bytes.starts_with(m)), "the file is not a {ext} picture");
    Ok(bytes.to_vec())
}

/// Elements that can run code, load something or rewrite a link; they go with everything inside.
const DROPPED: [&str; 10] = ["script", "foreignobject", "iframe", "embed", "object", "audio", "video", "handler", "set", "animate"];

/// A link or `url()` target that stays inside the file.
fn local(target: &str) -> bool {
    let t = target.trim().trim_matches(|c| c == '"' || c == '\'');
    t.starts_with('#') || ["data:image/png", "data:image/jpeg", "data:image/gif"].iter().any(|p| t.starts_with(p))
}

fn urls_are_local(css: &str) -> bool {
    let lower = css.to_ascii_lowercase();
    !lower.contains("@import") && lower.match_indices("url(").all(|(i, _)| local(css[i + 4..].split(')').next().unwrap_or_default()))
}

/// CSS escapes and character references could hide a url(.
fn style_is_safe(css: &str) -> bool {
    !css.contains('\\') && !css.contains("&#") && urls_are_local(css)
}

fn attribute_is_safe(name: &str, value: &str) -> bool {
    let name = name.to_ascii_lowercase();
    if name.starts_with("on") || value.contains("&#") {
        // Character references could spell anything the checks below look for.
        return false;
    }
    if name == "href" || name.ends_with(":href") || name == "src" {
        return local(value);
    }
    // CSS escapes and entities could hide a url( in a style.
    if name == "style" && (value.contains('\\') || value.contains('&')) {
        return false;
    }
    urls_are_local(value)
}

/// Rewrites an SVG keeping only what draws; anything it cannot follow is refused.
fn clean_svg(text: &str) -> anyhow::Result<String> {
    let mut rest = text.trim_start_matches('\u{feff}').trim();
    let mut out = String::new();
    // Open elements with "is inside something dropped".
    let mut open: Vec<(String, bool)> = Vec::new();
    let mut roots = 0;
    let broken = || anyhow::anyhow!("the SVG file cannot be read");
    while !rest.is_empty() {
        let hidden = open.last().is_some_and(|(_, d)| *d);
        if let Some(after) = rest.strip_prefix("<!--") {
            rest = &after[after.find("-->").ok_or_else(broken)? + 3..];
        } else if let Some(after) = rest.strip_prefix("<![CDATA[") {
            let end = after.find("]]>").ok_or_else(broken)?;
            if !hidden {
                anyhow::ensure!(!open.is_empty(), "the SVG file cannot be read");
                out.push_str(&rest[..9 + end + 3]);
            }
            rest = &after[end + 3..];
        } else if rest.starts_with("<?") {
            rest = &rest[rest.find("?>").ok_or_else(broken)? + 2..];
        } else if rest.starts_with("<!") {
            let end = rest.find('>').ok_or_else(broken)?;
            anyhow::ensure!(!rest[..end].contains('['), "SVG files with their own entities are not taken");
            rest = &rest[end + 1..];
        } else if let Some(after) = rest.strip_prefix("</") {
            let end = after.find('>').ok_or_else(broken)?;
            let (name, dropped) = open.pop().ok_or_else(broken)?;
            anyhow::ensure!(after[..end].trim_end() == name, "the SVG file cannot be read");
            if !dropped {
                out.push_str(&format!("</{name}>"));
            }
            rest = &after[end + 1..];
        } else if let Some(after) = rest.strip_prefix('<') {
            let (name, attributes, closed, used) = tag(after).ok_or_else(broken)?;
            if open.is_empty() {
                roots += 1;
                anyhow::ensure!(roots == 1 && local_name(&name) == "svg", "not an SVG picture");
            }
            let dropped = hidden || DROPPED.contains(&local_name(&name).as_str()) || local_name(&name).starts_with("animate");
            if !dropped {
                out.push('<');
                out.push_str(&name);
                for (k, v) in attributes.iter().filter(|(k, v)| attribute_is_safe(k, v)) {
                    out.push_str(&format!(" {k}=\"{}\"", v.replace('"', "&quot;")));
                }
                out.push_str(if closed { "/>" } else { ">" });
            }
            if !closed && !dropped && local_name(&name) == "style" {
                // The whole sheet at once: comments and CDATA could otherwise split a url( between checks.
                let (sheet, used_after) = style_sheet(&after[used..], &name).ok_or_else(broken)?;
                out.push_str(&sheet);
                out.push_str(&format!("</{name}>"));
                rest = &after[used + used_after..];
                continue;
            }
            if !closed {
                open.push((name, dropped));
            }
            rest = &after[used..];
        } else {
            let end = rest.find('<').unwrap_or(rest.len());
            let content = &rest[..end];
            // Between the declaration, comments and the picture there are only line ends.
            if !hidden && !(open.is_empty() && content.trim().is_empty()) {
                anyhow::ensure!(!open.is_empty(), "the SVG file cannot be read");
                out.push_str(content);
            }
            rest = &rest[end..];
        }
    }
    anyhow::ensure!(roots == 1 && open.is_empty(), "the SVG file cannot be read");
    Ok(out)
}

/// The content of a `<style>` element behind its start tag: text and CDATA joined, comments gone, checked as one
/// piece (and left empty when it loads from elsewhere). Returns it and the bytes used up to behind `</name>`.
fn style_sheet(s: &str, name: &str) -> Option<(String, usize)> {
    let mut rest = s;
    let (mut css, mut wrapped) = (String::new(), false);
    loop {
        if let Some(after) = rest.strip_prefix("<!--") {
            rest = &after[after.find("-->")? + 3..];
        } else if let Some(after) = rest.strip_prefix("<![CDATA[") {
            let end = after.find("]]>")?;
            css.push_str(&after[..end]);
            wrapped = true;
            rest = &after[end + 3..];
        } else if let Some(after) = rest.strip_prefix("</") {
            let end = after.find('>')?;
            if after[..end].trim_end() != name || css.contains("]]>") {
                return None;
            }
            let used = s.len() - after.len() + end + 1;
            let sheet = match (style_is_safe(&css), wrapped) {
                (false, _) => String::new(),
                (true, true) => format!("<![CDATA[{css}]]>"),
                (true, false) => css,
            };
            return Some((sheet, used));
        } else if rest.starts_with('<') || rest.is_empty() {
            return None;
        } else {
            let end = rest.find('<').unwrap_or(rest.len());
            css.push_str(&rest[..end]);
            rest = &rest[end..];
        }
    }
}

fn local_name(name: &str) -> String {
    name.rsplit(':').next().unwrap_or_default().to_ascii_lowercase()
}

/// Name, attributes, self-closing, bytes used.
pub(super) type Tag = (String, Vec<(String, String)>, bool, usize);

/// Reads a start tag behind its `<`: name, attributes, self-closing, bytes used. Attributes must be quoted.
pub(super) fn tag(s: &str) -> Option<Tag> {
    let name_end = s.find(|c: char| c.is_whitespace() || c == '/' || c == '>')?;
    let name = &s[..name_end];
    if name.is_empty() || !name.chars().all(|c| c.is_ascii_alphanumeric() || ":-_.".contains(c)) {
        return None;
    }
    let mut rest = &s[name_end..];
    let mut attributes = Vec::new();
    loop {
        rest = rest.trim_start();
        let used = |tail: &str| s.len() - tail.len();
        if let Some(tail) = rest.strip_prefix("/>") {
            return Some((name.into(), attributes, true, used(tail)));
        }
        if let Some(tail) = rest.strip_prefix('>') {
            return Some((name.into(), attributes, false, used(tail)));
        }
        let eq = rest.find('=')?;
        let key = rest[..eq].trim_end();
        if key.is_empty() || !key.chars().all(|c| c.is_ascii_alphanumeric() || ":-_.".contains(c)) {
            return None;
        }
        let value = rest[eq + 1..].trim_start();
        let quote = value.chars().next().filter(|c| *c == '"' || *c == '\'')?;
        let end = value[1..].find(quote)? + 1;
        attributes.push((key.to_string(), value[1..end].to_string()));
        rest = &value[end + 1..];
    }
}

pub(super) fn is_picture(path: &Path) -> bool {
    matches!(extension(path).as_str(), "png" | "jpg" | "jpeg" | "gif" | "svg")
}

fn extension(path: &Path) -> String {
    path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default()
}

/// Checks, cleans and copies a picture into `profile_dir/icons`; returns its name as the profile writes it.
pub fn add_file(profile_dir: &Path, source: &Path) -> anyhow::Result<String> {
    let size = std::fs::metadata(source).context("the file cannot be read")?.len();
    // Before reading: a huge file never gets into memory.
    anyhow::ensure!(size <= MAX as u64, "the picture is larger than 2 MB");
    let ext = extension(source);
    add_bytes(profile_dir, &std::fs::read(source).context("the file cannot be read")?, &ext)
}

/// The same for a picture already in memory.
pub fn add_bytes(profile_dir: &Path, bytes: &[u8], ext: &str) -> anyhow::Result<String> {
    let bytes = clean(bytes, ext)?;
    let name = format!("{}.{ext}", own::hash16(&bytes));
    let dir = profile_dir.join("icons");
    std::fs::create_dir_all(&dir)?;
    if !dir.join(&name).exists() {
        std::fs::write(dir.join(&name), bytes)?;
    }
    Ok(format!("icons/{name}"))
}

pub(super) fn data_url(path: &Path) -> Option<String> {
    use base64::Engine;
    let mime = match extension(path).as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "svg" => "image/svg+xml",
        _ => return None,
    };
    if std::fs::metadata(path).ok()?.len() > MAX as u64 {
        return None;
    }
    let mut bytes = std::fs::read(path).ok()?;
    // Ulanzi's packs and taken-over icons were never checked: cleaned before they are shown.
    if mime == "image/svg+xml" {
        bytes = clean(&bytes, "svg").ok()?;
    }
    Some(format!("data:{mime};base64,{}", base64::engine::general_purpose::STANDARD.encode(bytes)))
}

/// Profile icons ("icons/…") as data addresses for the window; names pointing outside are left out.
pub fn data(profile_dir: &Path, refs: &[String]) -> BTreeMap<String, String> {
    refs.iter()
        .filter(|r| !r.is_empty() && own::is_inside(r))
        .filter_map(|r| Some((r.clone(), data_url(&profile_dir.join(r))?)))
        .collect()
}

pub(super) fn single(name: &str) -> bool {
    let mut parts = Path::new(name).components();
    matches!((parts.next(), parts.next()), (Some(Component::Normal(n)), None) if n == name)
}

/// A picture inside one of Ulanzi Studio's icon packs.
pub fn pack_file(root: &Path, pack: &str, icon: &str) -> anyhow::Result<PathBuf> {
    anyhow::ensure!(single(pack) && single(icon), "no such icon");
    Ok(root.join(pack).join(icon))
}

/// The icon packs Ulanzi Studio downloaded: `[{id, name, icons: [{id, name}]}]`, read only.
pub fn packs(root: &Path) -> Value {
    let entries = |dir: &Path| {
        let mut all: Vec<PathBuf> = std::fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.path()).collect();
        all.sort();
        all
    };
    let file_name = |p: &Path| p.file_name().unwrap_or_default().to_string_lossy().into_owned();
    let list: Vec<Value> = entries(root).into_iter().filter(|p| p.is_dir()).filter_map(|dir| {
        let icons: Vec<Value> = entries(&dir).into_iter()
            .filter(|f| f.is_file() && is_picture(f))
            .map(|f| json!({"id": file_name(&f), "name": f.file_stem().unwrap_or_default().to_string_lossy()}))
            .collect();
        let manifest = std::fs::read_to_string(dir.join("manifest.json")).unwrap_or_default();
        let name = serde_json::from_str::<Value>(manifest.trim_start_matches('\u{feff}')).ok()
            .and_then(|m| m["Name"].as_str().map(str::to_string))
            .unwrap_or_else(|| file_name(&dir));
        (!icons.is_empty()).then(|| json!({"id": file_name(&dir), "name": name, "icons": icons}))
    }).collect();
    json!(list)
}

/// Names of every icon a profile document uses.
fn used(doc: &Value, into: &mut HashSet<String>) {
    into.extend(["standby_picture", "clock_background"].iter().filter_map(|k| doc[*k].as_str())
        .filter_map(|i| Path::new(i).file_name()).map(|n| n.to_string_lossy().to_lowercase()));
    for page in doc["pages"].as_object().into_iter().flatten() {
        for key in page.1["keys"].as_object().into_iter().flatten() {
            into.extend(key.1["icons"].as_array().into_iter().flatten()
                .filter_map(|i| i.as_str()).filter_map(|i| Path::new(i).file_name()).map(|n| n.to_string_lossy().to_lowercase()));
        }
    }
}

/// Deletes icons deckd stored (16 hex digits) that no profile file refers to. Nothing is deleted when one of the
/// files cannot be read.
pub fn remove_unused(profile_dir: &Path) {
    let mut keep = HashSet::new();
    for (i, file) in [own::FILE, own::LAST_GOOD, "profile.before-edit.json"].iter().enumerate() {
        match std::fs::read(profile_dir.join(file)) {
            Ok(bytes) => match serde_json::from_slice::<Value>(bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&bytes)) {
                Ok(doc) => used(&doc, &mut keep),
                Err(_) => return,
            },
            Err(e) if i > 0 && e.kind() == std::io::ErrorKind::NotFound => {}
            Err(_) => return,
        }
    }
    for e in std::fs::read_dir(profile_dir.join("icons")).into_iter().flatten().flatten() {
        let name = e.file_name().to_string_lossy().to_lowercase();
        let ours = name.split_once('.').is_some_and(|(stem, _)| stem.len() == 16 && stem.bytes().all(|b| b.is_ascii_hexdigit()));
        if ours && !keep.contains(&name)
            && let Err(err) = std::fs::remove_file(e.path()) {
                tracing::debug!("unused icon not deleted: {err}");
            }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::profile::testutil::{temp, walk};

    const PNG: &[u8] = b"\x89PNG\r\n\x1a\nrest";

    fn svg(text: &str) -> anyhow::Result<String> {
        clean(text.as_bytes(), "svg").map(|b| String::from_utf8(b).unwrap())
    }

    #[test]
    fn device_pictures_are_in_use() {
        let mut keep = HashSet::new();
        used(&json!({"standby_picture": "icons/A.jpg", "clock_background": "icons/b.png"}), &mut keep);
        assert_eq!(keep, HashSet::from(["a.jpg".to_string(), "b.png".to_string()]));
    }

    #[test]
    fn svg_is_cleaned() {
        let out = svg(r##"<?xml version="1.0"?><!DOCTYPE svg PUBLIC "a" "b"><svg xmlns="http://www.w3.org/2000/svg" onload="x()">
            <!-- <script>c</script> --><script>alert(1)</script><SCRIPT><![CDATA[x]]></SCRIPT>
            <foreignObject><body><img src="http://e/x"/></body></foreignObject>
            <set attributeName="href" to="javascript:1"/>
            <a href="javascript:alert(1)"><circle r="1" fill="url(#g)" OnClick='y()'/></a>
            <image xlink:href="https://evil.example/p.png"/><image href="data:image/png;base64,AA"/><use href="#g"/>
            <rect style="fill:url(http://evil.example/x)"/><rect fill="u&#114;l(http://evil.example)"/>
            <style>@import url(http://evil.example/c.css);</style><path d="M0 0" stroke="a&amp;b"/></svg>"##).unwrap();
        for bad in ["script", "alert", "foreignObject", "onload", "OnClick", "evil.example", "javascript", "@import", "DOCTYPE", "<set"] {
            assert!(!out.contains(bad), "{bad} kept:\n{out}");
        }
        for good in ["xmlns=\"http://www.w3.org/2000/svg\"", "fill=\"url(#g)\"", "data:image/png;base64,AA", "href=\"#g\"", "d=\"M0 0\"", "a&amp;b"] {
            assert!(out.contains(good), "{good} lost:\n{out}");
        }
        assert_eq!(svg("<svg><g/></svg>").unwrap(), "<svg><g/></svg>");
        // Real files have line ends between the declaration, comments and the picture.
        assert!(svg("<?xml version='1.0'?>
<!-- made by x -->
<svg>
  <g/>
</svg>
<!-- end -->").unwrap().starts_with("<svg>"));
    }

    #[test]
    fn style_cannot_be_smuggled_in_pieces() {
        for sneaky in [
            "<svg><style>.a{fill:ur<!---->l(http://evil.example/x)}</style></svg>",
            "<svg><style>@imp<!---->ort 'http://evil.example/c.css';</style></svg>",
            "<svg><style>.a{fill:ur<![CDATA[l(http://evil.example/x)]]>}</style></svg>",
            "<svg><style><![CDATA[.a{fill:ur]]><![CDATA[l(http://evil.example/x)}]]></style></svg>",
        ] {
            let out = svg(sneaky).unwrap();
            assert!(!out.contains("evil.example"), "{sneaky} -> {out}");
        }
        let kept = svg("<svg><style type='text/css'><![CDATA[.a > .b{fill:url(#g)}]]></style><rect class='a'/></svg>").unwrap();
        assert!(kept.contains("<![CDATA[.a > .b{fill:url(#g)}]]></style>"), "{kept}");
        assert!(svg("<svg><style><b/></style></svg>").is_err(), "no elements inside a style sheet");
    }

    #[test]
    fn broken_or_foreign_svg_is_refused() {
        for bad in ["<svg><g></svg>", "<svg", "<html></html>", "text", "<!DOCTYPE svg [<!ENTITY a \"b\">]><svg/>", "<svg a=b/>", "<svg></svg><svg></svg>"] {
            assert!(svg(bad).is_err(), "{bad} accepted");
        }
    }

    #[test]
    fn fake_png_is_refused() {
        assert!(clean(PNG, "png").is_ok());
        assert!(clean(b"MZ\x90\x00", "png").is_err());
        assert!(clean(PNG, "exe").is_err());
        assert!(clean(b"\xff\xd8\xff\xe0", "jpeg").is_ok() && clean(b"GIF89a..", "gif").is_ok());
    }

    #[test]
    fn too_large_is_refused() {
        let mut big = PNG.to_vec();
        big.resize(MAX + 1, 0);
        assert!(clean(&big, "png").is_err());
        let d = temp("icon-big");
        std::fs::write(d.join("b.png"), &big).unwrap();
        assert!(add_file(&d.join("profile"), &d.join("b.png")).unwrap_err().to_string().contains("2 MB"));
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn added_icon_lands_in_profile_once() {
        let d = temp("icon-add");
        let profile = d.join("profile");
        std::fs::write(d.join("a.PNG"), PNG).unwrap();
        std::fs::write(d.join("b.png"), PNG).unwrap();
        let a = add_file(&profile, &d.join("a.PNG")).unwrap();
        assert_eq!(add_file(&profile, &d.join("b.png")).unwrap(), a);
        assert!(a.starts_with("icons/") && a.ends_with(".png") && a.len() == "icons/".len() + 16 + 4, "{a}");
        assert_eq!(walk(&profile.join("icons")).len(), 1);
        assert_eq!(data(&profile, &[a.clone(), "../a.PNG".into(), "icons/gone.png".into()]).into_iter().collect::<Vec<_>>(),
            [(a, "data:image/png;base64,iVBORw0KGgpyZXN0".to_string())]);
        std::fs::remove_dir_all(d).unwrap();
    }

    fn pack_root(tag: &str) -> PathBuf {
        let d = temp(tag);
        std::fs::create_dir_all(d.join("Pack A")).unwrap();
        std::fs::write(d.join("Pack A/manifest.json"), "\u{feff}{\"Name\":\"Nice icons\"}").unwrap();
        std::fs::write(d.join("Pack A/one.png"), PNG).unwrap();
        std::fs::write(d.join("Pack A/notes.txt"), "x").unwrap();
        std::fs::create_dir_all(d.join("Empty")).unwrap();
        std::fs::write(d.join("README.md"), "x").unwrap();
        d
    }

    #[test]
    fn shown_svgs_are_cleaned_too() {
        let d = temp("icon-shown");
        std::fs::create_dir_all(d.join("icons")).unwrap();
        std::fs::write(d.join("icons/a.svg"), "<svg onload='x()'><script>y</script><g/></svg>").unwrap();
        std::fs::write(d.join("icons/b.svg"), "<svg>").unwrap();
        let out = data(&d, &["icons/a.svg".into(), "icons/b.svg".into()]);
        use base64::Engine;
        let svg = base64::engine::general_purpose::STANDARD.decode(out["icons/a.svg"].split(',').nth(1).unwrap()).unwrap();
        assert_eq!(String::from_utf8(svg).unwrap(), "<svg><g/></svg>");
        assert!(!out.contains_key("icons/b.svg"), "unreadable: not shown");
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn packs_are_listed_with_their_names() {
        let root = pack_root("icon-packs");
        assert_eq!(packs(&root), serde_json::json!([{"id": "Pack A", "name": "Nice icons", "icons": [{"id": "one.png", "name": "one"}]}]));
        assert_eq!(packs(&root.join("missing")), serde_json::json!([]));
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn pack_ids_cannot_escape() {
        let root = pack_root("icon-escape");
        assert!(pack_file(&root, "Pack A", "one.png").is_ok());
        for (p, i) in [("..", "x.png"), ("Pack A", "../README.md"), ("Pack A", r"C:\x.png"), (r"Pack A\..", "one.png"), ("", "one.png"), ("Pack A", "")] {
            assert!(pack_file(&root, p, i).is_err(), "{p} / {i}");
        }
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn ulanzi_packs_are_only_read() {
        let (root, d) = (pack_root("icon-ro"), temp("icon-ro-d"));
        let snapshot = || walk(&root).into_iter().map(|f| (f.clone(), std::fs::read(f).unwrap())).collect::<Vec<_>>();
        let before = snapshot();
        packs(&root);
        add_file(&d.join("profile"), &pack_file(&root, "Pack A", "one.png").unwrap()).unwrap();
        assert!(before == snapshot());
        std::fs::remove_dir_all(root).unwrap();
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn remove_unused_keeps_referenced_and_foreign_files() {
        let d = temp("icon-gc");
        std::fs::create_dir_all(d.join("icons")).unwrap();
        for f in ["aaaaaaaaaaaaaaaa.png", "bbbbbbbbbbbbbbbb.svg", "cccccccccccccccc.png", "dddddddddddddddd.png", "mine.png"] {
            std::fs::write(d.join("icons").join(f), "x").unwrap();
        }
        let doc = |icon: &str| format!(r#"{{"pages":{{"p":{{"keys":{{"0_0":{{"icons":["","icons/{icon}"]}}}}}}}}}}"#);
        let left = || walk(&d.join("icons")).iter().map(|f| f.file_name().unwrap().to_string_lossy().into_owned()).collect::<Vec<_>>();
        std::fs::write(d.join("profile.json"), "{ broken").unwrap();
        remove_unused(&d);
        assert_eq!(left().len(), 5, "unreadable profile: nothing is deleted");
        std::fs::write(d.join("profile.json"), doc("aaaaaaaaaaaaaaaa.png")).unwrap();
        std::fs::write(d.join("profile.last-good.json"), doc("bbbbbbbbbbbbbbbb.svg")).unwrap();
        std::fs::write(d.join("profile.before-edit.json"), doc("cccccccccccccccc.png")).unwrap();
        remove_unused(&d);
        assert_eq!(left(), ["aaaaaaaaaaaaaaaa.png", "bbbbbbbbbbbbbbbb.svg", "cccccccccccccccc.png", "mine.png"]);
        std::fs::remove_dir_all(d).unwrap();
    }
}
