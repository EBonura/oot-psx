//! Pre-rendered room backgrounds (OoT Type-1 / `ROOM_SHAPE_TYPE_IMAGE`).
//!
//! The N64 stores these as a JFIF (JPEG) the RSP decodes into a 16-bit RGBA
//! framebuffer at runtime -- the same trick PS1 games (Resident Evil, the FF
//! pre-renders) used. We decode the JPEG on the host and emit a PS1 RGB
//! background asset (`OBG1`): an 8-byte header then `w*h` ABGR1555 pixels, ready
//! to blit straight into VRAM and composite 3D actors over.

use jpeg_decoder::{Decoder, PixelFormat};

/// Decode the room's JFIF and write an `OBG1` background asset to `out` (plus the
/// raw `.jpg` alongside, for inspection), then `tail` (the head of the scene's panorama) after its pixels. Returns the asset's byte length.
pub fn encode_bg(w: u16, h: u16, jpeg: &[u8], tail: &[u8], out: &str) -> Result<usize, String> {
    // Keep the raw JFIF next to the asset so the decode can be eyeballed.
    let _ = std::fs::write(format!("{out}.jpg"), jpeg);

    let mut dec = Decoder::new(jpeg);
    let pixels = dec.decode().map_err(|e| format!("jpeg decode: {e}"))?;
    let info = dec.info().ok_or("jpeg: no image info")?;
    let (jw, jh) = (info.width as usize, info.height as usize);
    let comps = match info.pixel_format {
        PixelFormat::RGB24 => 3,
        PixelFormat::L8 => 1,
        other => return Err(format!("unexpected jpeg pixel format {other:?}")),
    };

    let (w, h) = (w as usize, h as usize);
    let mut out_buf = Vec::with_capacity(8 + w * h * 2);
    out_buf.extend_from_slice(b"OBG1");
    out_buf.extend_from_slice(&(w as u16).to_le_bytes());
    out_buf.extend_from_slice(&(h as u16).to_le_bytes());

    for y in 0..h {
        for x in 0..w {
            // Sample the decoded image (clamped) in case its dims differ.
            let sx = x.min(jw.saturating_sub(1));
            let sy = y.min(jh.saturating_sub(1));
            let i = (sy * jw + sx) * comps;
            let (r, g, b) = if comps >= 3 {
                (pixels[i], pixels[i + 1], pixels[i + 2])
            } else {
                let v = pixels[i];
                (v, v, v)
            };
            // ABGR1555 (PS1 framebuffer): R bits 0..4, G 5..9, B 10..14, STP 15.
            let mut p = ((r as u16 >> 3) & 0x1F)
                | (((g as u16 >> 3) & 0x1F) << 5)
                | (((b as u16 >> 3) & 0x1F) << 10);
            // PS1 direct-color texture fetch treats 0x0000 as transparent.
            // Type-1 room geometry re-samples this image for actor occlusion,
            // so mark quantized black opaque while retaining visible RGB 0.
            if p == 0 { p = 0x8000; }
            out_buf.extend_from_slice(&p.to_le_bytes());
        }
    }

    out_buf.extend_from_slice(tail);
    std::fs::write(out, &out_buf).map_err(|e| e.to_string())?;
    Ok(out_buf.len())
}
