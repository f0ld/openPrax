//! Accessibility checks over the `.slint` sources (P2-25, spec 4). They run
//! with the unit tests, so a new screen cannot silently drop a label, a
//! keyboard path or contrast.

use std::fs;
use std::path::Path;

fn sources() -> Vec<(String, String)> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("ui");
    let mut out: Vec<(String, String)> = fs::read_dir(&dir)
        .unwrap()
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x == "slint"))
        .map(|p| {
            (
                p.file_name().unwrap().to_string_lossy().into_owned(),
                fs::read_to_string(&p).unwrap(),
            )
        })
        .collect();
    out.sort();
    out
}

/// The text of the `{ … }` block that starts at `start` (the opening brace).
fn block(src: &str, start: usize) -> &str {
    let mut depth = 0;
    for (i, c) in src[start..].char_indices() {
        match c {
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    return &src[start..=start + i];
                }
            }
            _ => {}
        }
    }
    &src[start..]
}

#[test]
fn every_input_has_a_screen_reader_label() {
    let mut missing = Vec::new();
    for (file, src) in sources() {
        for widget in [
            "LineEdit {",
            "TextEdit {",
            "ComboBox {",
            "SpinBox {",
            "Slider {",
        ] {
            for (pos, _) in src.match_indices(widget) {
                let body = block(&src, pos + widget.len() - 1);
                if !body.contains("accessible-label") {
                    let line = src[..pos].lines().count() + 1;
                    missing.push(format!("{file}:{line} {widget}"));
                }
            }
        }
    }
    assert!(
        missing.is_empty(),
        "inputs without accessible-label: {missing:#?}"
    );
}

#[test]
fn every_click_has_a_keyboard_path() {
    // A TouchArea that reacts to clicks must be part of `Pressable` (Tab,
    // Enter, Space) or say how the same is done by keyboard.
    let mut missing = Vec::new();
    for (file, src) in sources() {
        let lines: Vec<&str> = src.lines().collect();
        for (i, l) in lines.iter().enumerate() {
            if !l.contains("TouchArea") || file == "widgets.slint" {
                continue;
            }
            let body = block(
                &src,
                src.lines().take(i).map(|l| l.len() + 1).sum::<usize>() + l.find('{').unwrap_or(0),
            );
            let clicks = l.contains("clicked") || body.contains("clicked");
            let explained = i > 0 && lines[i - 1].contains("keyboard:");
            if clicks && !explained {
                missing.push(format!("{file}:{}", i + 1));
            }
        }
    }
    assert!(
        missing.is_empty(),
        "click targets without keyboard path: {missing:#?}"
    );
}

// --- Contrast (WCAG 2.2 AA: 4.5:1 for normal text) ---

fn channel(c: u8) -> f64 {
    let c = f64::from(c) / 255.0;
    if c <= 0.040_45 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

fn luminance([r, g, b]: [u8; 3]) -> f64 {
    0.2126 * channel(r) + 0.7152 * channel(g) + 0.0722 * channel(b)
}

fn contrast(a: [u8; 3], b: [u8; 3]) -> f64 {
    let (la, lb) = (luminance(a), luminance(b));
    (la.max(lb) + 0.05) / (la.min(lb) + 0.05)
}

fn hex(s: &str) -> [u8; 3] {
    let v = |i: usize| u8::from_str_radix(&s[i..i + 2], 16).unwrap();
    [v(0), v(2), v(4)]
}

fn blend(fg: [u8; 3], alpha: f64, bg: [u8; 3]) -> [u8; 3] {
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let mix = |f: u8, b: u8| (f64::from(f) * alpha + f64::from(b) * (1.0 - alpha)).round() as u8;
    [mix(fg[0], bg[0]), mix(fg[1], bg[1]), mix(fg[2], bg[2])]
}

/// Fluent style backgrounds (Slint 1.18): background, alternate-background.
const LIGHT_BG: [&str; 2] = ["fafafa", "f0f0f0"];
const DARK_BG: [&str; 2] = ["1c1c1c", "2c2c2c"];

/// Every hex colour in the UI with the background it is drawn on. Text
/// colours must reach 4.5:1; backgrounds and decoration are listed with
/// `None`.
const REVIEWED: &[(&str, Option<&str>)] = &[
    ("b3261e", Some("fafafa")), // ErrorText, light
    ("ff8a80", Some("1c1c1c")), // ErrorText, dark
    ("8a4b00", Some("fafafa")), // import: possible duplicate, light
    ("ffcc80", Some("1c1c1c")), // import: possible duplicate, dark
    ("8c1d18", Some("fde2e1")), // warning banner text, light
    ("ffb4ab", Some("5c1a1a")), // warning banner text, dark
    ("1d4e6e", Some("fff3c4")), // entry kind on a highlighted search hit, light
    ("8ecae6", Some("5a4a10")), // entry kind on a highlighted search hit, dark
    ("fde2e1", None),           // warning banner, light
    ("5c1a1a", None),           // warning banner, dark
    ("fff3c4", None),           // highlighted search hit, light
    ("5a4a10", None),           // highlighted search hit, dark
    ("22577a", None),           // recovery key frame
    ("000000", None),           // overlay backdrop and shadow (with alpha)
    // Appointments: text, and the block behind it; light, then dark.
    ("123a5c", Some("d6e6f7")),
    ("d6e6f7", None),
    ("14452a", Some("d7ecd9")),
    ("d7ecd9", None),
    ("5c3305", Some("fbe3c8")),
    ("fbe3c8", None),
    ("3f2a66", Some("e6ddf5")),
    ("e6ddf5", None),
    ("6b1730", Some("f8d9df")),
    ("f8d9df", None),
    ("0b4547", Some("cfecec")),
    ("cfecec", None),
    ("4a4206", Some("f4edbf")),
    ("f4edbf", None),
    ("2f3640", Some("e2e4e8")),
    ("e2e4e8", None),
    ("d3e7fb", Some("1f3c58")),
    ("1f3c58", None),
    ("d5f0db", Some("1f4630")),
    ("1f4630", None),
    ("fde3c3", Some("5a3a12")),
    ("5a3a12", None),
    ("e8dffb", Some("43326a")),
    ("43326a", None),
    ("fddbe2", Some("632538")),
    ("632538", None),
    ("cdf0f0", Some("16494b")),
    ("16494b", None),
    ("f6efbc", Some("4b4511")),
    ("4b4511", None),
    ("e3e7ee", Some("3b424c")),
    ("3b424c", None),
];

#[test]
fn every_colour_is_reviewed_and_text_meets_wcag_aa() {
    let mut unknown = Vec::new();
    for (file, src) in sources() {
        for (pos, _) in src.match_indices('#') {
            let rest = &src[pos + 1..];
            let digits: String = rest.chars().take_while(char::is_ascii_hexdigit).collect();
            if digits.len() != 6 && digits.len() != 8 {
                continue;
            }
            let rgb = digits[..6].to_lowercase();
            if !REVIEWED.iter().any(|(c, _)| *c == rgb) {
                unknown.push(format!("{file}: #{digits}"));
            }
        }
    }
    assert!(
        unknown.is_empty(),
        "colours to review (add to REVIEWED): {unknown:#?}"
    );
    for (fg, bg) in REVIEWED {
        if let Some(bg) = bg {
            let c = contrast(hex(fg), hex(bg));
            assert!(c >= 4.5, "#{fg} on #{bg}: {c:.2}:1");
        }
    }
}

#[test]
fn faded_text_stays_readable() {
    // Text drawn with the foreground colour at reduced opacity; 0.4 marks
    // disabled controls, which WCAG exempts.
    let mut low = Vec::new();
    for (file, src) in sources() {
        for l in src
            .lines()
            .filter(|l| l.contains("color:") && !l.contains("background"))
        {
            for (pos, _) in l.match_indices("foreground.with-alpha(") {
                let num: String = l[pos + 22..]
                    .chars()
                    .take_while(|c| *c == '.' || c.is_ascii_digit())
                    .collect();
                let alpha: f64 = num.parse().unwrap();
                let disabled = l.contains("enabled");
                if disabled {
                    continue;
                }
                let worst = LIGHT_BG
                    .iter()
                    .map(|bg| contrast(blend([0, 0, 0], alpha, hex(bg)), hex(bg)))
                    .chain(
                        DARK_BG
                            .iter()
                            .map(|bg| contrast(blend([255, 255, 255], alpha, hex(bg)), hex(bg))),
                    )
                    .fold(f64::INFINITY, f64::min);
                if worst < 4.5 {
                    low.push(format!("{file}: alpha {alpha} → {worst:.2}:1"));
                }
            }
        }
    }
    assert!(low.is_empty(), "text below 4.5:1: {low:#?}");
}
