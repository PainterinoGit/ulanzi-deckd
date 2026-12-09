//! Pictures plugins send. The D200 draws only rects and paths from SVG, so SVG becomes PNG here.
use super::{proto::Picture, Plugin};
use resvg::{tiny_skia, usvg};
use std::sync::mpsc::Receiver;
use std::sync::{Arc, Condvar, Mutex};

const MAX: usize = 1 << 20;
/// A key on the D200.
const SIZE: u32 = 196;
/// usvg's own limit assumes a far larger stack than a hostile picture may use.
const DEPTH: u32 = 64;
/// Largest side of a pixel picture, embedded or sent: bigger ones are not unpacked.
const SIDE: usize = 2048;

pub struct Renderer {
    options: usvg::Options<'static>,
}

impl Renderer {
    /// Reads the system fonts: only make one while a plugin runs.
    pub fn new() -> Renderer {
        let mut options = usvg::Options { max_depth: DEPTH, ..Default::default() };
        // Embedded pictures: PNG and JPEG of sane size only (an SVG inside would start the limits anew).
        let pixels = usvg::ImageHrefResolver::default_data_resolver();
        options.image_href_resolver.resolve_data = Box::new(move |mime, data, o| small_raster(&data).then(|| pixels(mime, data, o)).flatten());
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
            Picture::Path(path) => file(&super::picture_file(&plugin.dir, path.trim_start_matches('/'))?)?,
            Picture::Data(data) => decode(data)?,
        };
        let mime = if bytes.starts_with(b"\x89PNG") {
            "image/png"
        } else if bytes.starts_with(&[0xff, 0xd8, 0xff]) {
            "image/jpeg"
        } else {
            return self.svg(&bytes).and_then(|c| c.encode_png().ok()).map(|png| ("png".into(), png));
        };
        // Pixel pictures are drawn anew too: the deck gets a checked picture of its own size.
        if !small_raster(&bytes) {
            return None;
        }
        use base64::Engine;
        let data = base64::engine::general_purpose::STANDARD.encode(&bytes);
        let wrapped = format!(r#"<svg xmlns="http://www.w3.org/2000/svg" width="{SIZE}" height="{SIZE}"><image href="data:{mime};base64,{data}" width="{SIZE}" height="{SIZE}" preserveAspectRatio="none"/></svg>"#);
        let canvas = self.svg(wrapped.as_bytes())?;
        // Nothing drawn: the data was not a picture after all.
        canvas.pixels().iter().any(|p| p.alpha() > 0).then(|| canvas.encode_png().ok()).flatten().map(|png| ("png".into(), png))
    }

    fn svg(&self, bytes: &[u8]) -> Option<tiny_skia::Pixmap> {
        // from_data would unpack a compressed file of any size.
        let text = std::str::from_utf8(bytes).ok()?;
        let tree = usvg::Tree::from_str(text, &self.options).ok()?;
        let mut canvas = tiny_skia::Pixmap::new(SIZE, SIZE)?;
        let size = tree.size();
        let fit = tiny_skia::Transform::from_scale(SIZE as f32 / size.width(), SIZE as f32 / size.height());
        resvg::render(&tree, fit, &mut canvas.as_mut());
        Some(canvas)
    }
}

fn small_raster(bytes: &[u8]) -> bool {
    (bytes.starts_with(b"\x89PNG") || bytes.starts_with(&[0xff, 0xd8, 0xff]))
        && imagesize::blob_size(bytes).is_ok_and(|s| s.width <= SIDE && s.height <= SIDE)
}

/// One picture to draw, with what the host needs to place it afterwards.
pub struct Job {
    pub actionid: String,
    pub plugin: Plugin,
    pub action: String,
    pub picture: Picture,
    pub text: Option<String>,
}

#[derive(Default)]
struct Queue {
    /// The newest wish per key: bounded by the number of keys.
    jobs: std::collections::BTreeMap<String, Job>,
    closed: bool,
}

/// A drawn picture as (file type, bytes).
type Drawn = Option<(String, Vec<u8>)>;

/// Draws on its own thread: a slow picture must not stop the deck.
pub struct Painter {
    queue: Arc<(Mutex<Queue>, Condvar)>,
    done: Receiver<(Job, Drawn)>,
}

impl Painter {
    pub fn start() -> std::io::Result<Painter> {
        let queue: Arc<(Mutex<Queue>, Condvar)> = Default::default();
        let (to, done) = std::sync::mpsc::channel();
        let from = queue.clone();
        std::thread::Builder::new().name("plugin-pictures".into()).stack_size(8 << 20).spawn(move || {
            let renderer = Renderer::new();
            loop {
                let job = {
                    let mut q = from.0.lock().unwrap_or_else(|e| e.into_inner());
                    loop {
                        if q.closed {
                            return;
                        }
                        if let Some((_, job)) = q.jobs.pop_first() {
                            break job;
                        }
                        q = from.1.wait(q).unwrap_or_else(|e| e.into_inner());
                    }
                };
                let picture = renderer.picture(&job.picture, &job.plugin, &job.action);
                if to.send((job, picture)).is_err() {
                    return;
                }
            }
        })?;
        Ok(Painter { queue, done })
    }

    pub fn draw(&self, job: Job) {
        self.queue.0.lock().unwrap_or_else(|e| e.into_inner()).jobs.insert(job.actionid.clone(), job);
        self.queue.1.notify_one();
    }

    pub fn done(&self) -> Vec<(Job, Drawn)> {
        self.done.try_iter().collect()
    }
}

impl Drop for Painter {
    /// Not waited for: it may be busy with a slow picture and ends after it.
    fn drop(&mut self) {
        self.queue.0.lock().unwrap_or_else(|e| e.into_inner()).closed = true;
        self.queue.1.notify_one();
    }
}

fn file(path: &std::path::Path) -> Option<Vec<u8>> {
    use std::io::Read;
    let mut bytes = Vec::new();
    std::fs::File::open(path).ok()?.take(MAX as u64 + 1).read_to_end(&mut bytes).ok()?;
    (bytes.len() <= MAX).then_some(bytes)
}

/// Base64, bare or as a data URL; SVG also as it is, bare or percent-encoded in a data URL.
fn decode(data: &str) -> Option<Vec<u8>> {
    use base64::Engine;
    if data.trim_start().starts_with('<') {
        return (data.len() <= MAX).then(|| data.as_bytes().to_vec());
    }
    if let Some((head, text)) = data.strip_prefix("data:image/svg+xml").and_then(|d| d.split_once(','))
        && !head.ends_with(";base64") {
            // A bare "%" (as in width="100%") makes the decoding fail: then it was not encoded.
            let svg = if text.starts_with('<') { None } else { super::pages::decode(text) }.unwrap_or_else(|| text.to_string());
            return (svg.len() <= MAX).then(|| svg.into_bytes());
        }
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
        super::super::store::scan(std::path::Path::new("tests/fixtures/plugins"), &mut Default::default()).remove(0)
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
    fn svg_as_elgato_plugins_send_it() {
        let svg = r#"<svg width="100%"/>"#;
        for sent in [svg.to_string(), format!("data:image/svg+xml,{svg}"), format!("data:image/svg+xml;charset=utf8,{svg}"), "data:image/svg+xml,%3Csvg%20width%3D%22100%25%22%2F%3E".to_string()] {
            assert_eq!(decode(&sent).as_deref(), Some(svg.as_bytes()), "{sent}");
        }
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
    }

    #[test]
    fn state_number_uses_manifest_image() {
        let (r, p) = (Renderer::new(), demo());
        let on = r.picture(&Picture::State(1), &p, "dev.deckd.test.demo.one").unwrap();
        assert_eq!(pixels(on).pixel(98, 98).unwrap().red(), 255, "the manifest picture");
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
        for bad in ["!!!", "bm90IGFuIGltYWdl", "data:image/png;utf8,<svg/>", &b64(&[0x1f, 0x8b, 8, 0])] {
            assert_eq!(data(&r, bad), None, "{bad}");
        }
        let huge = r#"<svg xmlns="http://www.w3.org/2000/svg" width="100000" height="100000"><rect width="100000" height="100000"/></svg>"#;
        pixels(data(&r, &b64(huge.as_bytes())).unwrap());
    }

    fn png(side: u32) -> Vec<u8> {
        let mut p = tiny_skia::Pixmap::new(side, side).unwrap();
        p.fill(tiny_skia::Color::from_rgba8(0, 0, 255, 255));
        p.encode_png().unwrap()
    }

    #[test]
    fn raster_pictures_are_checked_and_cut_to_key_size() {
        let r = Renderer::new();
        assert_eq!(pixels(data(&r, &b64(&png(400))).unwrap()).pixel(98, 98).unwrap().blue(), 255);
        assert_eq!(data(&r, &b64(b"\x89PNG\r\n\x1a\nrest")), None, "broken data never reaches the deck");
        assert_eq!(data(&r, &b64(&[0xff, 0xd8, 0xff, 1])), None);
        // A header that promises a huge picture is refused before anything is unpacked.
        let mut big = png(4);
        big[16..24].copy_from_slice(&[0, 0, 0x40, 0, 0, 0, 0x40, 0]);
        assert_eq!(data(&r, &b64(&big)), None);
    }

    #[test]
    fn embedded_pictures_are_limited() {
        let r = Renderer::new();
        let embed = |mime: &str, bytes: &[u8]| format!(r#"<svg xmlns="http://www.w3.org/2000/svg" width="196" height="196"><image href="data:{mime};base64,{}" width="196" height="196"/></svg>"#, b64(bytes));
        let alpha = |svg: String| pixels(data(&r, &b64(svg.as_bytes())).unwrap()).pixel(98, 98).unwrap().alpha();
        assert_eq!(alpha(embed("image/png", &png(8))), 255);
        assert_eq!(alpha(embed("image/png", &png(2100))), 0, "too large");
        let nested = r#"<svg xmlns="http://www.w3.org/2000/svg" width="8" height="8"><rect width="8" height="8"/></svg>"#;
        assert_eq!(alpha(embed("image/svg+xml", nested.as_bytes())), 0, "no SVG inside SVG");
    }

    #[test]
    fn deeply_nested_svg_is_refused() {
        let svg = format!(r#"<svg xmlns="http://www.w3.org/2000/svg" width="8" height="8">{}<rect width="8" height="8"/>{}</svg>"#, "<g opacity='0.9'>".repeat(1000), "</g>".repeat(1000));
        assert_eq!(data(&Renderer::new(), &b64(svg.as_bytes())), None);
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
