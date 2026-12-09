//! An animated GIF or WebP as the wide display's background: every frame cut to the display and kept as a PNG.
use std::time::Duration;

const W: u32 = 458;
const H: u32 = 196;
/// Frames closer than this are dropped (a frame takes the deck about this long to take).
const MIN_GAP: Duration = Duration::from_millis(120);
const MAX_FRAMES: usize = 150;

pub struct Frames {
    /// PNG and how long it stays.
    pub list: Vec<(Vec<u8>, Duration)>,
    pub total: Duration,
}

impl Frames {
    /// The number of the frame shown `at` into the loop.
    pub fn index_at(&self, at: Duration) -> usize {
        let mut t = Duration::from_nanos((at.as_nanos() % self.total.as_nanos().max(1)) as u64);
        for (i, (_, d)) in self.list.iter().enumerate() {
            if t < *d {
                return i;
            }
            t -= *d;
        }
        0
    }

}

/// `None` when the file is no animation (or cannot be read): the caller shows it as a still.
pub fn load(bytes: &[u8]) -> Option<Frames> {
    let raw = if bytes.starts_with(b"GIF8") { gif_frames(bytes)? } else if bytes.starts_with(b"RIFF") { webp_frames(bytes)? } else { return None };
    if raw.len() < 2 {
        return None;
    }
    // Drop frames that come too close and give their time to the one before.
    let mut list: Vec<(Vec<u8>, Duration)> = Vec::new();
    let mut pending = Duration::ZERO;
    let mut last: Option<Vec<u8>> = None;
    for (rgba, d) in raw {
        pending += d;
        if last.is_none() || pending >= MIN_GAP {
            if let Some(prev) = last.take() {
                list.push((prev, pending - d));
                pending = d;
            }
            last = Some(rgba);
        }
    }
    if let Some(prev) = last {
        list.push((prev, pending.max(MIN_GAP)));
    }
    list.truncate(MAX_FRAMES);
    let list: Vec<_> = list.into_iter().filter_map(|(rgba, d)| Some((cover(&rgba)?, d))).collect();
    let total = list.iter().map(|(_, d)| *d).sum();
    (list.len() > 1).then_some(Frames { list, total })
}

/// Full-size frames as W x H RGBA after `cover`, to be encoded; here still raw "size + pixels".
fn gif_frames(bytes: &[u8]) -> Option<Vec<(Vec<u8>, Duration)>> {
    let mut o = gif::DecodeOptions::new();
    o.set_color_output(gif::ColorOutput::RGBA);
    let mut dec = o.read_info(std::io::Cursor::new(bytes)).ok()?;
    let (w, h) = (dec.width() as usize, dec.height() as usize);
    let mut canvas = vec![0u8; w * h * 4];
    let mut out = Vec::new();
    while let Some(f) = dec.read_next_frame().ok()? {
        let before = (f.dispose == gif::DisposalMethod::Previous).then(|| canvas.clone());
        for y in 0..f.height as usize {
            for x in 0..f.width as usize {
                let (cx, cy) = (f.left as usize + x, f.top as usize + y);
                let src = (y * f.width as usize + x) * 4;
                if cx < w && cy < h && f.buffer[src + 3] > 0 {
                    let dst = (cy * w + cx) * 4;
                    canvas[dst..dst + 4].copy_from_slice(&f.buffer[src..src + 4]);
                }
            }
        }
        out.push((pack(w, h, &canvas), Duration::from_millis(f.delay.max(2) as u64 * 10)));
        match f.dispose {
            gif::DisposalMethod::Background => {
                for y in f.top as usize..(f.top as usize + f.height as usize).min(h) {
                    let (a, b) = ((y * w + f.left as usize) * 4, (y * w + (f.left as usize + f.width as usize).min(w)) * 4);
                    canvas[a..b].fill(0);
                }
            }
            gif::DisposalMethod::Previous => canvas = before?,
            _ => {}
        }
        if out.len() > 600 {
            return None;
        }
    }
    Some(out)
}

fn webp_frames(bytes: &[u8]) -> Option<Vec<(Vec<u8>, Duration)>> {
    let mut dec = image_webp::WebPDecoder::new(std::io::Cursor::new(bytes)).ok()?;
    if !dec.is_animated() || dec.num_frames() > 600 {
        return None;
    }
    let (w, h) = dec.dimensions();
    let alpha = dec.has_alpha();
    let mut buf = vec![0u8; dec.output_buffer_size()?];
    let mut out = Vec::new();
    for _ in 0..dec.num_frames() {
        let ms = dec.read_frame(&mut buf).ok()?;
        let rgba: Vec<u8> = if alpha { buf.clone() } else { buf.chunks(3).flat_map(|p| [p[0], p[1], p[2], 255]).collect() };
        out.push((pack(w as usize, h as usize, &rgba), Duration::from_millis(ms.max(20) as u64)));
    }
    Some(out)
}

/// Width and height in front of the pixels, so one list holds a frame of any size.
fn pack(w: usize, h: usize, rgba: &[u8]) -> Vec<u8> {
    let mut v = Vec::with_capacity(8 + rgba.len());
    v.extend((w as u32).to_le_bytes());
    v.extend((h as u32).to_le_bytes());
    v.extend_from_slice(rgba);
    v
}

/// The packed frame scaled to fill W x H (centred, cut), as a PNG.
fn cover(packed: &[u8]) -> Option<Vec<u8>> {
    use resvg::tiny_skia::{FilterQuality, Pixmap, PixmapPaint, PremultipliedColorU8, Transform};
    let (w, h) = (u32::from_le_bytes(packed[0..4].try_into().ok()?), u32::from_le_bytes(packed[4..8].try_into().ok()?));
    let mut src = Pixmap::new(w, h)?;
    for (px, c) in src.pixels_mut().iter_mut().zip(packed[8..].chunks_exact(4)) {
        let a = c[3] as u16;
        let m = |v: u8| ((v as u16 * a + 127) / 255) as u8;
        *px = PremultipliedColorU8::from_rgba(m(c[0]), m(c[1]), m(c[2]), c[3])?;
    }
    let scale = (W as f32 / w as f32).max(H as f32 / h as f32);
    let (tx, ty) = ((W as f32 - w as f32 * scale) / 2.0, (H as f32 - h as f32 * scale) / 2.0);
    let mut canvas = Pixmap::new(W, H)?;
    canvas.fill(resvg::tiny_skia::Color::BLACK);
    let paint = PixmapPaint { quality: FilterQuality::Bilinear, ..Default::default() };
    canvas.draw_pixmap(0, 0, src.as_ref(), &paint, Transform::from_row(scale, 0.0, 0.0, scale, tx, ty), None);
    quantized_png(&canvas)
}

/// 256 colours, stored as 8-bit RGBA like every picture the deck has shown so far (it showed black for RGB and indexed PNGs): few distinct colours still compress small.
fn quantized_png(canvas: &resvg::tiny_skia::Pixmap) -> Option<Vec<u8>> {
    let rgba: Vec<u8> = canvas.pixels().iter().flat_map(|p| { let c = p.demultiply(); [c.red(), c.green(), c.blue(), 255] }).collect();
    let nq = color_quant::NeuQuant::new(30, 256, &rgba);
    let map = nq.color_map_rgb();
    let out_px: Vec<u8> = rgba.chunks_exact(4).flat_map(|p| { let i = nq.index_of(p) * 3; [map[i], map[i + 1], map[i + 2], 255] }).collect();
    let mut out = Vec::new();
    let mut e = png::Encoder::new(&mut out, canvas.width(), canvas.height());
    e.set_color(png::ColorType::Rgba);
    e.set_depth(png::BitDepth::Eight);
    e.set_compression(png::Compression::High);
    let mut w = e.write_header().ok()?;
    w.write_image_data(&out_px).ok()?;
    w.finish().ok()?;
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A tiny two-frame GIF: red then blue, 100 ms each.
    fn gif() -> Vec<u8> {
        let mut out = Vec::new();
        {
            let mut e = gif::Encoder::new(&mut out, 2, 2, &[]).unwrap();
            for rgb in [[255u8, 0, 0], [0, 0, 255]] {
                let mut f = gif::Frame::from_rgb(2, 2, &[rgb[0], rgb[1], rgb[2]].repeat(4));
                f.delay = 30;
                e.write_frame(&f).unwrap();
            }
        }
        out
    }

    #[test]
    fn a_gif_becomes_png_frames_that_loop() {
        let f = load(&gif()).expect("two frames");
        assert_eq!(f.list.len(), 2);
        assert_ne!(f.index_at(Duration::ZERO), f.index_at(Duration::from_millis(400)));
        assert_eq!(f.index_at(Duration::ZERO), f.index_at(f.total));
        assert!(f.list[0].0.starts_with(b"\x89PNG"));
    }

    #[test]
    fn a_still_or_junk_is_no_animation() {
        assert!(load(b"not a picture").is_none());
        assert!(load(b"\x89PNG\r\n\x1a\n").is_none());
    }
}
