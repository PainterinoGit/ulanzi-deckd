//! Pictures plugins send. The D200 draws only rects and paths from SVG, so SVG becomes PNG here.
use super::{proto::Picture, Plugin};
use resvg::{tiny_skia, usvg};

const MAX: usize = 1 << 20;
/// A key on the D200.
const SIZE: u32 = 196;

pub struct Renderer {
    options: usvg::Options<'static>,
}

impl Renderer {
    /// Reads the system fonts: only make one while a plugin runs.
    pub fn new() -> Renderer {
        let mut options = usvg::Options::default();
        // A plugin picture must not pull in other files.
        options.image_href_resolver.resolve_string = Box::new(|_, _| None);
        options.fontdb_mut().load_system_fonts();
        Renderer { options }
    }

    /// Extension and bytes for the deck; None for GIF, oversized or unreadable pictures.
    pub fn picture(&self, p: &Picture, plugin: &Plugin, action: &str) -> Option<(String, Vec<u8>)> {
        let bytes = match p {
            Picture::State(n) => file(plugin.actions.iter().find(|a| a.uuid == action)?.states.get(*n)?)?,
            // The SDK allows "/..." and "./..." for files of the plugin.
            Picture::Path(path) => file(&super::inside(&plugin.dir, path.trim_start_matches('/'))?)?,
            Picture::Data(data) => decode(data)?,
        };
        if bytes.starts_with(b"\x89PNG") {
            Some(("png".into(), bytes))
        } else if bytes.starts_with(&[0xff, 0xd8, 0xff]) {
            Some(("jpg".into(), bytes))
        } else {
            self.svg(&bytes).map(|png| ("png".into(), png))
        }
    }

    fn svg(&self, bytes: &[u8]) -> Option<Vec<u8>> {
        // from_data would unpack a compressed file of any size.
        let text = std::str::from_utf8(bytes).ok()?;
        let tree = usvg::Tree::from_str(text, &self.options).ok()?;
        let mut canvas = tiny_skia::Pixmap::new(SIZE, SIZE)?;
        let size = tree.size();
        let fit = tiny_skia::Transform::from_scale(SIZE as f32 / size.width(), SIZE as f32 / size.height());
        resvg::render(&tree, fit, &mut canvas.as_mut());
        canvas.encode_png().ok()
    }
}

fn file(path: &std::path::Path) -> Option<Vec<u8>> {
    use std::io::Read;
    let mut bytes = Vec::new();
    std::fs::File::open(path).ok()?.take(MAX as u64 + 1).read_to_end(&mut bytes).ok()?;
    (bytes.len() <= MAX).then_some(bytes)
}

/// Base64, bare or as a data URL.
fn decode(data: &str) -> Option<Vec<u8>> {
    use base64::Engine;
    let body = match data.strip_prefix("data:") {
        Some(url) => url.split_once(";base64,")?.1,
        None => data,
    };
    if body.len() > MAX / 3 * 4 + 4 {
        return None;
    }
    base64::engine::general_purpose::STANDARD.decode(body.trim()).ok().filter(|b| b.len() <= MAX)
}

#[cfg(test)]
mod tests {
    use super::*;
    use base64::Engine;

    const SVG: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" width="144" height="144"><defs><radialGradient id="g"><stop offset="0" stop-color="#f00"/><stop offset="1" stop-color="#000"/></radialGradient></defs><rect width="144" height="144" fill="url(#g)"/><text x="72" y="90" text-anchor="middle" fill="#fff" font-family="Segoe UI" font-size="60">42</text></svg>"##;

    fn demo() -> Plugin {
        super::super::store::scan(std::path::Path::new("tests/fixtures/plugins")).remove(0)
    }
    fn b64(bytes: &[u8]) -> String {
        base64::engine::general_purpose::STANDARD.encode(bytes)
    }
    fn data(r: &Renderer, d: &str) -> Option<(String, Vec<u8>)> {
        r.picture(&Picture::Data(d.into()), &demo(), "dev.deckd.test.demo.one")
    }
    fn pixels(v: (String, Vec<u8>)) -> tiny_skia::Pixmap {
        assert_eq!(v.0, "png");
        let p = tiny_skia::Pixmap::decode_png(&v.1).unwrap();
        assert_eq!((p.width(), p.height()), (196, 196));
        p
    }

    #[test]
    fn svg_text_and_gradient_become_png() {
        let r = Renderer::new();
        let p = pixels(data(&r, &b64(SVG.as_bytes())).unwrap());
        let colours: std::collections::HashSet<_> = p.pixels().iter().map(|c| (c.red(), c.green(), c.blue())).collect();
        assert!(colours.len() > 20, "{}", colours.len());
        assert!(p.pixels().iter().any(|c| c.red() > 240 && c.green() > 240 && c.blue() > 240), "the text is drawn");
    }

    #[test]
    fn base64_with_and_without_data_url() {
        let r = Renderer::new();
        let url = format!("data:image/svg+xml;base64,{}", b64(SVG.as_bytes()));
        assert!(data(&r, &url).is_some());
        let png = b"\x89PNG\r\n\x1a\nrest";
        assert_eq!(data(&r, &b64(png)), Some(("png".into(), png.to_vec())));
        assert_eq!(data(&r, &b64(&[0xff, 0xd8, 0xff, 1])).unwrap().0, "jpg");
    }

    #[test]
    fn state_number_uses_manifest_image() {
        let (r, p) = (Renderer::new(), demo());
        let on = r.picture(&Picture::State(1), &p, "dev.deckd.test.demo.one").unwrap();
        assert_eq!(on.1, std::fs::read(&p.actions[0].states[1]).unwrap());
        assert_eq!(r.picture(&Picture::State(9), &p, "dev.deckd.test.demo.one"), None);
        assert_eq!(r.picture(&Picture::State(1), &p, "other"), None);
        assert!(r.picture(&Picture::Path("./assets/on.png".into()), &p, "x").is_some());
        assert!(r.picture(&Picture::Path("/assets/on.png".into()), &p, "x").is_some());
    }

    #[test]
    fn path_outside_plugin_is_refused() {
        let (r, p) = (Renderer::new(), demo());
        let outside = std::fs::canonicalize("tests/fixtures/plugins/demo.ulanziPlugin/assets/on.png").unwrap();
        for bad in ["../demo.ulanziPlugin/assets/on.png", r"..\x.png", outside.to_str().unwrap(), r"\\host\x.png"] {
            assert_eq!(r.picture(&Picture::Path(bad.into()), &p, "x"), None, "{bad}");
        }
    }

    #[test]
    fn oversized_or_broken_is_none() {
        let r = Renderer::new();
        assert_eq!(data(&r, &b64(&vec![b' '; (1 << 20) + 1])), None);
        for bad in ["!!!", "bm90IGFuIGltYWdl", "data:image/svg+xml;utf8,<svg/>", &b64(&[0x1f, 0x8b, 8, 0])] {
            assert_eq!(data(&r, bad), None, "{bad}");
        }
        let huge = r#"<svg xmlns="http://www.w3.org/2000/svg" width="100000" height="100000"><rect width="100000" height="100000"/></svg>"#;
        pixels(data(&r, &b64(huge.as_bytes())).unwrap());
    }

    #[test]
    fn external_references_are_not_loaded() {
        let dir = crate::profile::testutil::temp("plug-href");
        let mut red = tiny_skia::Pixmap::new(8, 8).unwrap();
        red.fill(tiny_skia::Color::from_rgba8(255, 0, 0, 255));
        let file = dir.join("red.png");
        std::fs::write(&file, red.encode_png().unwrap()).unwrap();
        let svg = format!(r#"<svg xmlns="http://www.w3.org/2000/svg" width="196" height="196"><image href="{}" width="196" height="196"/></svg>"#, file.display().to_string().replace('\\', "/"));
        let p = pixels(data(&Renderer::new(), &b64(svg.as_bytes())).unwrap());
        assert_eq!(p.pixel(98, 98).unwrap().alpha(), 0);
    }
}
