//! Builds the comparison page (`index.html`) from `study.tsv`, `rooms.tsv` and the frame list.
//!
//!   tex4bit page <out-dir> <frames.tsv>
//!
//! `frames.tsv` lines: `label <tab> caption <tab> before.png <tab> after.png <tab> diff.png <tab> stats`
//! (paths relative to the out dir). The page is plain HTML with the data inlined as JSON-like
//! arrays; the slider and the cut line run in a few lines of script.

use std::fmt::Write as _;
use std::path::Path;

const TEMPLATE: &str = include_str!("page.html");

fn esc(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

fn js(s: &str) -> String {
    format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\""))
}

fn why_text(kind: &str, w: Option<&Vec<&str>>) -> String {
    if let Some(w) = w {
        let fmt = match w[2] {
            "0" => "RGBA",
            "2" => "CI",
            "3" => "IA",
            _ => "I",
        };
        let bits = match w[3] {
            "0" => 4,
            "1" => 8,
            "2" => 16,
            _ => 32,
        };
        let mae: f64 = w[7].parse().unwrap_or(0.0);
        let verdict = if mae > 4.0 {
            format!("the old 16-colour crush costs {mae:.1} RGB error, over its limit of 4.0, so it stayed 8-bit")
        } else {
            format!("the old crush would cost only {mae:.1} (limit 4.0) but baked composites are exempt from it")
        };
        let native = if w[2] == "2" && w[3] == "1" {
            "native CI8"
        } else {
            "converted"
        };
        return format!(
            "{native} {fmt}{bits} source, {} colours after decode; {verdict}",
            w[6]
        );
    }
    match kind {
        "oshp" => "pre-rendered CI8 panorama face with its own 256-entry palette; loader is fixed at 8-bit".into(),
        "oskb" => "native CI8 sky faces sharing one 128-colour palette; loader is fixed at 8-bit".into(),
        "ttl" => "RGBA32 title art, 256-colour palette by design (16 colours posterised it)".into(),
        _ => "actor texture cooked by the skeleton path (not traced individually)".into(),
    }
}

pub fn build(out: &Path, frames: &Path) {
    let study = std::fs::read_to_string(out.join("study.tsv")).expect("study.tsv");
    let rooms = std::fs::read_to_string(out.join("rooms.tsv")).expect("rooms.tsv");
    let frames = std::fs::read_to_string(frames).unwrap_or_default();
    let why8 = std::fs::read_to_string(out.join("why8.tsv")).unwrap_or_default();
    let why: std::collections::HashMap<&str, Vec<&str>> = why8
        .lines()
        .map(|l| (l.split('\t').next().unwrap_or(""), l.split('\t').collect()))
        .collect();

    let mut rows = String::from("[");
    for line in study.lines().skip(1) {
        let c: Vec<&str> = line.split('\t').collect();
        let locs: Vec<&str> = c[2].split(';').collect();
        let kind = if locs[0].contains(".oshp") {
            "oshp"
        } else if locs[0].contains(".oskb") {
            "oskb"
        } else if locs[0].contains(".skm") {
            "skm"
        } else if locs[0].contains(".ttl") {
            "ttl"
        } else if locs[0].contains(".prma") || locs[0].contains(".gkb") || locs[0].contains('@') {
            "other"
        } else {
            "prm"
        };
        // id, name, locs, role, w, h, colours, trans, tris, area%, nd mean/p95/max/ssim/blur/mae,
        // d mean/p95/ssim/blur/mae, split, vram8, vram4, scale, kind
        let num = |i: usize| {
            if c[i] == "NaN" {
                "null".to_string()
            } else {
                c[i].to_string()
            }
        };
        let mut fields = vec![
            js(c[0]),
            js(c[1]),
            js(&locs.iter().take(4).copied().collect::<Vec<_>>().join(", ")),
            js(c[3]),
        ];
        for i in [
            4, 5, 6, 7, 8, 11, 12, 13, 14, 15, 16, 26, 17, 18, 20, 21, 27, 22, 23, 24, 28,
        ] {
            fields.push(num(i));
        }
        fields.push(js(kind));
        fields.push(js(&why_text(kind, why.get(c[0]))));
        fields.push(locs.len().to_string());
        let _ = writeln!(rows, "[{}],", fields.join(","));
    }
    rows.push(']');

    let mut room_js = String::from("[");
    for line in rooms.lines().skip(1) {
        let c: Vec<&str> = line.split('\t').collect();
        let ids: Vec<String> = c[5]
            .split(',')
            .filter(|s| !s.is_empty())
            .map(|s| {
                let (id, t) = s.split_once(':').unwrap_or((s, "0"));
                format!("[{},{}]", js(id), t)
            })
            .collect();
        let _ = write!(
            room_js,
            "[{},{},{},{},{},[{}]],\n",
            js(c[0]),
            c[1],
            c[2],
            c[3],
            c[4],
            ids.join(",")
        );
    }
    room_js.push(']');

    let mut frame_html = String::new();
    for line in frames.lines() {
        let c: Vec<&str> = line.split('\t').collect();
        if c.len() < 6 {
            continue;
        }
        let _ = write!(
            frame_html,
            "<figure class=\"frame\"><figcaption><b>{}</b><span>{}</span></figcaption>\
             <div class=\"pair\"><div><img src=\"{}\" alt=\"{} with the shipped 8-bit textures\"><small>8-bit (shipped)</small></div>\
             <div><img src=\"{}\" alt=\"{} with every convertible texture at 4-bit\"><small>all 4-bit</small></div>\
             <div><img src=\"{}\" alt=\"difference\"><small>difference x8</small></div></div>\
             <p class=\"fstat\">{}</p></figure>\n",
            esc(c[0]), esc(c[1]), esc(c[2]), esc(c[0]), esc(c[3]), esc(c[0]), esc(c[4]), esc(c[5])
        );
    }

    let read = |name: &str| std::fs::read_to_string(out.join(name)).unwrap_or_default();
    let rooms_js = |text: &str| -> String {
        let mut s = String::from("[");
        for line in text.lines().skip(1) {
            let c: Vec<&str> = line.split('\t').collect();
            if c.len() >= 5 {
                let _ = write!(s, "[{},{},{},{},{}],\n", js(c[0]), c[1], c[2], c[3], c[4]);
            }
        }
        s.push(']');
        s
    };
    let mut panos = String::from("[");
    for line in read("pano.tsv").lines().skip(1) {
        let c: Vec<&str> = line.split('\t').collect();
        if c.len() >= 5 {
            let _ = write!(
                panos,
                "[{},{},{},{},{}],\n",
                js(c[0]),
                c[1],
                c[2],
                c[3],
                c[4]
            );
        }
    }
    panos.push(']');

    let html = TEMPLATE
        .replace("/*ROWS*/[]", &rows)
        .replace("/*ROOMS*/[]", &room_js)
        .replace("/*ROOMS_NEW*/[]", &rooms_js(&read("rooms-new.tsv")))
        .replace("/*PANOS*/[]", &panos)
        .replace("<!--STATS-->", &read("stats.html"))
        .replace("<!--SAVED-->", &read("saved.html"))
        .replace("<!--FRAMES-->", &frame_html);
    std::fs::write(out.join("index.html"), html).expect("write index");
}
