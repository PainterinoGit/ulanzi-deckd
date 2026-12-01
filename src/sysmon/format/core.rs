//! Port of `reference/sysmon-plugin/format/format.js` (rust-anything: reference/sysmon-plugin/rust/format-rs,
//! verified with `rust-anything diff/gate` against the recorded JavaScript). Keeps JS number semantics:
//! `toFixed` rounds exact halves up, `Math.round`, and JS number-to-string.

pub const HISTORY: usize = 30;

/// -> (text, unit); network switches to kB/s below 1 MB/s; no value -> ("-", "").
pub fn fmt(v: Option<f64>, unit: &str) -> (String, String) {
    let Some(v) = v.filter(|v| !v.is_nan()) else {
        return ("-".into(), String::new());
    };
    match unit {
        "MB/s" if v < 1.0 => (to_fixed(v * 1000.0, 0), "kB/s".into()),
        "MB/s" => (to_fixed(v, if v >= 10.0 { 0 } else { 1 }), unit.into()),
        "GB" => (to_fixed(v, 1), unit.into()),
        _ => (js_string(math_round(v)), unit.into()),
    }
}

/// Sparkline points in the 144x144 key box: x spreads over HISTORY slots, y from 136 up by at most 50.
pub fn spark_points(hist: &[f64], max: f64) -> String {
    hist.iter()
        .enumerate()
        .map(|(i, v)| {
            let x = (i * 144) as f64 / (HISTORY - 1) as f64;
            let y = 136.0 - js_min(1.0, v / max) * 50.0;
            format!("{},{}", js_string(x), js_string(y))
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// Math.min: NaN wins (Rust's f64::min would ignore it).
fn js_min(a: f64, b: f64) -> f64 {
    if a.is_nan() || b.is_nan() {
        f64::NAN
    } else {
        a.min(b)
    }
}

/// Math.round: halves go up (towards +inf), unlike f64::round.
fn math_round(v: f64) -> f64 {
    let f = v.floor();
    if v - f >= 0.5 { f + 1.0 } else { f }
}

/// Number.prototype.toFixed: rounds the exact binary value, exact halves up (0.25 -> "0.3", 0.5 -> "1").
fn to_fixed(x: f64, digits: usize) -> String {
    if !x.is_finite() || x.abs() >= 1e21 {
        return js_string(x);
    }
    // 1100 digits is the full exact expansion of any f64.
    let exact = format!("{:.1100}", x.abs());
    let (int, frac) = exact.split_once('.').unwrap_or((&exact, ""));
    let mut digits_vec: Vec<u8> = int
        .bytes()
        .chain(frac.bytes().take(digits))
        .map(|b| b - b'0')
        .collect();
    if frac.as_bytes().get(digits).is_some_and(|&d| d >= b'5') {
        let mut i = digits_vec.len();
        loop {
            if i == 0 {
                digits_vec.insert(0, 1);
                break;
            }
            i -= 1;
            if digits_vec[i] == 9 {
                digits_vec[i] = 0;
            } else {
                digits_vec[i] += 1;
                break;
            }
        }
    }
    let s: String = digits_vec.iter().map(|d| (b'0' + d) as char).collect();
    let (ip, fp) = s.split_at(s.len() - digits);
    let body = if digits == 0 {
        ip.to_string()
    } else {
        format!("{ip}.{fp}")
    };
    if x < 0.0 { format!("-{body}") } else { body }
}

/// Number to string exactly like JavaScript (ryu-js: shortest digits, exponent below 1e-6 and from 1e21, -0 -> "0").
fn js_string(x: f64) -> String {
    ryu_js::Buffer::new().format(x).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn js_number_semantics() {
        assert_eq!(to_fixed(0.25, 1), "0.3");
        assert_eq!(to_fixed(0.5, 0), "1");
        assert_eq!(to_fixed(9.95, 1), "9.9"); // 9.95 is 9.9499... in binary
        assert_eq!(to_fixed(0.9995 * 1000.0, 0), "1000");
        assert_eq!(math_round(42.5), 43.0);
        assert_eq!(math_round(0.49999999999999994), 0.0);
        assert_eq!(js_string(1e-7), "1e-7");
        assert_eq!(js_string(136.0), "136");
        assert_eq!(js_string(-0.0), "0");
    }
}
