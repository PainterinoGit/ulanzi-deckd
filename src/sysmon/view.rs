//! Dashboard key: sparkline + bar as a shapes-only SVG (the D200 cannot draw SVG <text>), value in the title.
use super::format::{fmt, spark_points};
use crate::device::KeyView;

/// (label, unit, color) per metric, as METRICS in the old plugin.
pub fn metric_info(metric: &str) -> Option<(&'static str, &'static str, &'static str)> {
    Some(match metric {
        "cpu" => ("CPU", "%", "#3b82f6"),
        "ram" => ("RAM", "%", "#a855f7"),
        "gpu" => ("GPU", "%", "#22c55e"),
        "gputemp" => ("GPU", "°C", "#f97316"),
        "vram" => ("VRAM", "GB", "#eab308"),
        "netdown" => ("DOWN", "MB/s", "#06b6d4"),
        "netup" => ("UP", "MB/s", "#ec4899"),
        "battery" => ("BAT", "%", "#22c55e"),
        _ => return None,
    })
}

/// Scale top of the sparkline: 100 for %/°C, total VRAM for VRAM, the history peak (at least 1) for network.
fn scale(metric: &str, hist: &[f64], vram_total: Option<f64>) -> f64 {
    match metric {
        "vram" => vram_total.filter(|t| *t > 0.0).unwrap_or(1.0),
        "netdown" | "netup" => hist.iter().copied().fold(1.0, f64::max),
        _ => 100.0,
    }
}

pub fn metric_view(metric: &str, value: Option<f64>, hist: &[f64], vram_total: Option<f64>, font: &serde_json::Value) -> KeyView {
    let (label, unit, c) = metric_info(metric).unwrap_or(("?", "", "#64748b"));
    let max = scale(metric, hist, vram_total);
    let (text, unit) = fmt(value, unit);
    let pct = (value.unwrap_or(0.0) / max).clamp(0.0, 1.0);
    // The device draws rect + path in its own 196 px box (polyline/polygon/scaled viewBox showed wrong):
    // the ported 144 px sparkline points are scaled to 196 and drawn as paths.
    let k = 196.0 / 144.0;
    let pts: Vec<(f64, f64)> = spark_points(hist, max)
        .split(' ')
        .filter_map(|p| p.split_once(',').and_then(|(x, y)| Some((x.parse::<f64>().ok()? * k, y.parse::<f64>().ok()? * k))))
        .filter(|(x, y)| x.is_finite() && y.is_finite())
        .collect();
    let curve = if pts.len() > 1 {
        let line: Vec<String> = pts.iter().map(|(x, y)| format!("{x:.1} {y:.1}")).collect();
        let (base, end) = (136.0 * k, pts.last().map_or(0.0, |p| p.0));
        format!(
            r#"<path d="M0 {base:.1} L{} L{end:.1} {base:.1} Z" fill="{c}" fill-opacity="0.25"/><path d="M{}" stroke="{c}" stroke-width="4" fill="none"/>"#,
            line.join(" L"),
            line.join(" L")
        )
    } else {
        String::new()
    };
    let svg = format!(
        r##"<svg width="196" height="196" viewBox="0 0 196 196" fill="none" xmlns="http://www.w3.org/2000/svg"><rect width="196" height="196" fill="#0b0b0f"/>{curve}<rect x="0" y="188" width="{:.1}" height="8" fill="{c}"/></svg>"##,
        196.0 * pct
    );
    // Two lines: "DOWN 250 kB/s" in one line was cut off on the key.
    let title = if unit.is_empty() { format!("{label}\n{text}") } else { format!("{label}\n{text} {unit}") };
    KeyView { text: title, font: font.clone(), icon: Some(("svg".into(), svg.into_bytes())) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn svg(v: &KeyView) -> String { String::from_utf8(v.icon.clone().unwrap().1).unwrap() }

    #[test]
    fn metric_view_title() {
        assert_eq!(metric_view("cpu", Some(15.4), &[15.4], None, &json!({})).text, "CPU
15 %");
        assert_eq!(metric_view("netdown", Some(0.25), &[0.25], None, &json!({})).text, "DOWN
250 kB/s");
        assert_eq!(metric_view("gputemp", None, &[], None, &json!({})).text, "GPU
-");
    }

    #[test]
    fn metric_svg_shapes_only() {
        let s = svg(&metric_view("ram", Some(80.0), &[70.0, 80.0], None, &json!({})));
        assert!(!s.contains("<text") && !s.contains("Gradient"), "{s}");
        // Same shape vocabulary as the SVGs the device is known to draw: rect + path, no scaling viewBox.
        assert!(s.starts_with(r#"<svg width="196" height="196" viewBox="0 0 196 196""#), "{s}");
        assert!(!s.contains("<polyline") && !s.contains("<polygon"), "{s}");
        assert!(s.contains("<path d=\"M") && s.contains("#a855f7"));
    }

    #[test]
    fn high_values_scale() {
        assert_eq!(scale("netdown", &[100.0, 950.0], None), 950.0);
        assert_eq!(scale("netup", &[0.1], None), 1.0);
        assert_eq!(scale("vram", &[2.4], Some(10.0)), 10.0);
        assert_eq!(scale("cpu", &[50.0], None), 100.0);
        assert_eq!(metric_view("netdown", Some(950.0), &[950.0], None, &json!({})).text, "DOWN
950 MB/s");
    }
}
