//! Label an inspected N64/PS1 scene pair without changing the retail receipt.

use std::fs;
use std::path::PathBuf;
use std::process::Command;

fn arg(args: &[String], name: &str) -> Result<String, String> {
    args.windows(2)
        .find(|pair| pair[0] == name)
        .map(|pair| pair[1].clone())
        .ok_or_else(|| format!("missing {name}"))
}

fn sha256(path: &PathBuf) -> Result<String, String> {
    let output = Command::new("shasum")
        .args(["-a", "256"])
        .arg(path)
        .output()
        .map_err(|e| e.to_string())?;
    if !output.status.success() {
        return Err(format!("shasum failed for {}", path.display()));
    }
    Ok(String::from_utf8_lossy(&output.stdout)
        .split_whitespace()
        .next()
        .unwrap_or("")
        .to_owned())
}

fn xml_escape(input: &str) -> String {
    input
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

fn ppm_dimensions(path: &PathBuf) -> Result<(u32, u32), String> {
    let data = fs::read(path).map_err(|e| e.to_string())?;
    let mut lines = data.splitn(4, |byte| *byte == b'\n');
    let magic = lines.next().ok_or("empty PPM")?;
    let dims = lines.next().ok_or("missing PPM dimensions")?;
    let max = lines.next().ok_or("missing PPM max value")?;
    let pixels = lines.next().ok_or("missing PPM pixels")?;
    if magic != b"P6" || max != b"255" {
        return Err("unsupported PPM format".into());
    }
    let dims = String::from_utf8_lossy(dims);
    let mut values = dims.split_whitespace();
    let width: u32 = values
        .next()
        .ok_or("missing PPM width")?
        .parse()
        .map_err(|_| "bad PPM width")?;
    let height: u32 = values
        .next()
        .ok_or("missing PPM height")?
        .parse()
        .map_err(|_| "bad PPM height")?;
    if values.next().is_some() {
        return Err("extra PPM dimensions".into());
    }
    let expected = usize::try_from(width)
        .ok()
        .and_then(|w| usize::try_from(height).ok().and_then(|h| w.checked_mul(h)))
        .and_then(|n| n.checked_mul(3))
        .ok_or("PPM dimensions overflow")?;
    if pixels.len() != expected {
        return Err("PPM pixel byte count does not match dimensions".into());
    }
    Ok((width, height))
}

fn png_dimensions(path: &PathBuf) -> Result<(u32, u32), String> {
    let data = fs::read(path).map_err(|e| e.to_string())?;
    if data.len() < 24 || &data[..8] != b"\x89PNG\r\n\x1a\n" || &data[12..16] != b"IHDR" {
        return Err("port image is not a PNG with IHDR".into());
    }
    Ok((
        u32::from_be_bytes(data[16..20].try_into().unwrap()),
        u32::from_be_bytes(data[20..24].try_into().unwrap()),
    ))
}

fn run() -> Result<(), String> {
    let args: Vec<String> = std::env::args().collect();
    let n64 = PathBuf::from(arg(&args, "--n64")?);
    let psx = PathBuf::from(arg(&args, "--psx")?);
    let out = PathBuf::from(arg(&args, "--out")?);
    let n64_label = arg(&args, "--n64-label")?;
    let psx_label = arg(&args, "--psx-label")?;
    let status = arg(&args, "--status")?;
    let n64_aspect = arg(&args, "--n64-display-aspect")?;
    if !matches!(status.as_str(), "aligned" | "scene-only" | "unmatched") {
        return Err("--status must be aligned, scene-only, or unmatched".into());
    }
    if !n64.is_file() || !psx.is_file() {
        return Err("one or both input images are missing".into());
    }
    if n64_aspect != "4:3" {
        return Err("this comparison layout requires --n64-display-aspect 4:3".into());
    }
    let n64_dims = ppm_dimensions(&n64)?;
    let psx_dims = png_dimensions(&psx)?;
    if n64_dims != (640, 240) || psx_dims != (320, 240) {
        return Err(format!("unexpected image dimensions: N64 {n64_dims:?}, PS1 {psx_dims:?}; expected 640x240 and 320x240"));
    }
    if let Some(parent) = out.parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let header_svg = out.with_extension("header.svg");
    let header_png = out.with_extension("header.png");
    let svg = format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"640\" height=\"50\"><rect width=\"640\" height=\"50\" fill=\"#111\"/><text x=\"8\" y=\"19\" font-family=\"Arial,sans-serif\" font-size=\"14\" fill=\"white\">{}</text><text x=\"328\" y=\"19\" font-family=\"Arial,sans-serif\" font-size=\"14\" fill=\"white\">{}</text><text x=\"8\" y=\"42\" font-family=\"Arial,sans-serif\" font-size=\"14\" font-weight=\"bold\" fill=\"#ffcc55\">ALIGNMENT: {}</text></svg>",
        xml_escape(&n64_label), xml_escape(&psx_label), xml_escape(&status.to_ascii_uppercase()));
    fs::write(&header_svg, svg).map_err(|e| e.to_string())?;
    let header_result = Command::new("rsvg-convert")
        .arg("--output")
        .arg(&header_png)
        .arg(&header_svg)
        .status()
        .map_err(|e| e.to_string())?;
    if !header_result.success() {
        return Err("rsvg-convert failed".into());
    }
    let filter = "[0:v]scale=320:240:flags=neighbor[n];[1:v]scale=320:240:flags=neighbor[p];[n][p]hstack=inputs=2[body];[2:v][body]vstack=inputs=2";
    let result = Command::new("ffmpeg")
        .args(["-y", "-hide_banner", "-loglevel", "error"])
        .arg("-i")
        .arg(&n64)
        .arg("-i")
        .arg(&psx)
        .arg("-i")
        .arg(&header_png)
        .arg("-filter_complex")
        .arg(filter)
        .args(["-frames:v", "1"])
        .arg(&out)
        .status()
        .map_err(|e| e.to_string())?;
    if !result.success() {
        return Err("ffmpeg pair rendering failed".into());
    }
    let manifest = format!(
        "status={status}\nleft={n64_label}\nright={psx_label}\nretail_input={}\nretail_sha256={}\nport_input={}\nport_sha256={}\nretail_raw_dimensions={}x{}\nport_raw_dimensions={}x{}\nretail_declared_display_aspect={n64_aspect}\npanel_dimensions=320x240\noutput={}\noutput_sha256={}\n",
        n64.display(), sha256(&n64)?, psx.display(), sha256(&psx)?, n64_dims.0, n64_dims.1, psx_dims.0, psx_dims.1, out.display(), sha256(&out)?);
    fs::write(out.with_extension("txt"), manifest).map_err(|e| e.to_string())?;
    fs::remove_file(header_svg).map_err(|e| e.to_string())?;
    fs::remove_file(header_png).map_err(|e| e.to_string())?;
    Ok(())
}

fn main() {
    if let Err(error) = run() {
        eprintln!("retail-pair: {error}");
        std::process::exit(1);
    }
}
