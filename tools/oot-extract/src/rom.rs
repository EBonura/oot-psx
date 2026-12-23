//! ROM access: the DMA file table, Yaz0 decompression, and the N64 segment
//! resolver the display-list walker reads through.

use std::path::Path;

use crate::n64::{be_u32, seg_split};

/// NTSC 1.2 file offset of `gDmaDataTable`.
const DMA_TABLE_OFFSET: usize = 0x7960;

struct DmaEntry {
    vrom_start: u32,
    vrom_end: u32,
    rom_start: u32,
    rom_end: u32,
}

/// The loaded ROM plus its parsed DMA table and the decomp's file-name list
/// (one name per DMA entry, in table order).
pub struct Rom {
    data: Vec<u8>,
    dma: Vec<DmaEntry>,
    names: Vec<String>,
}

impl Rom {
    /// Load a ROM and the decomp `segments.csv` (whose rows map 1:1 onto DMA
    /// table entries, giving each file a name).
    pub fn load(rom_path: &Path, segments_csv: &Path) -> Result<Rom, String> {
        let data = std::fs::read(rom_path).map_err(|e| format!("read ROM: {e}"))?;
        let csv = std::fs::read_to_string(segments_csv)
            .map_err(|e| format!("read segments.csv ({}): {e}", segments_csv.display()))?;

        // Names: skip the header row, take the first CSV column of each row.
        let names: Vec<String> = csv
            .lines()
            .skip(1)
            .map(|line| line.split(',').next().unwrap_or("").to_string())
            .collect();

        // DMA table: entries until vromEnd == 0 (the decomp's terminator rule).
        let mut dma = Vec::new();
        let mut off = DMA_TABLE_OFFSET;
        while off + 16 <= data.len() {
            let vrom_end = be_u32(&data, off + 4);
            if vrom_end == 0 {
                break;
            }
            dma.push(DmaEntry {
                vrom_start: be_u32(&data, off),
                vrom_end,
                rom_start: be_u32(&data, off + 8),
                rom_end: be_u32(&data, off + 12),
            });
            off += 16;
        }

        Ok(Rom { data, dma, names })
    }

    pub fn file_names(&self) -> Vec<String> {
        self.names.clone()
    }

    /// The decompressed bytes of a file by its decomp name (e.g. `ydan_room_0`).
    pub fn file_by_name(&self, name: &str) -> Result<Vec<u8>, String> {
        let idx = self
            .names
            .iter()
            .position(|n| n == name)
            .ok_or_else(|| self.suggest(name))?;
        let e = self
            .dma
            .get(idx)
            .ok_or_else(|| format!("'{name}' has no DMA entry (index {idx})"))?;
        let start = e.rom_start as usize;
        // romEnd == 0 -> uncompressed; else Yaz0-compressed in [romStart, romEnd).
        if e.rom_end == 0 {
            let len = (e.vrom_end - e.vrom_start) as usize;
            Ok(self.data[start..start + len].to_vec())
        } else {
            yaz0_decode(&self.data[start..e.rom_end as usize])
        }
    }

    fn suggest(&self, name: &str) -> String {
        let near: Vec<&String> = self
            .names
            .iter()
            .filter(|n| n.contains(name) || name.contains(n.as_str()))
            .take(6)
            .collect();
        if near.is_empty() {
            format!("file '{name}' not found in segments.csv")
        } else {
            format!("file '{name}' not found; did you mean: {near:?}")
        }
    }
}

/// Decode a Yaz0-compressed blob.
fn yaz0_decode(src: &[u8]) -> Result<Vec<u8>, String> {
    if src.len() < 16 || &src[0..4] != b"Yaz0" {
        return Err("not a Yaz0 stream".into());
    }
    let size = be_u32(src, 4) as usize;
    let mut out = Vec::with_capacity(size);
    let mut pos = 16usize;
    let mut group = 0u8;
    let mut bits = 0u8;
    while out.len() < size {
        if bits == 0 {
            group = src[pos];
            pos += 1;
            bits = 8;
        }
        if group & 0x80 != 0 {
            // Literal byte.
            out.push(src[pos]);
            pos += 1;
        } else {
            // Back-reference: 12-bit distance + run length.
            let b0 = src[pos] as usize;
            let b1 = src[pos + 1] as usize;
            pos += 2;
            let dist = ((b0 & 0x0F) << 8 | b1) + 1;
            let len = match b0 >> 4 {
                0 => {
                    let l = src[pos] as usize + 0x12;
                    pos += 1;
                    l
                }
                n => n + 2,
            };
            if dist > out.len() {
                return Err("Yaz0 back-ref before start".into());
            }
            let mut rp = out.len() - dist;
            for _ in 0..len {
                let c = out[rp];
                out.push(c);
                rp += 1;
            }
        }
        group <<= 1;
        bits -= 1;
    }
    Ok(out)
}

/// The N64 segment table: segment number -> loaded file bytes. The room is
/// bound to segment 3 and the scene to segment 2.
#[derive(Default)]
pub struct Segments {
    bufs: [Option<Vec<u8>>; 16],
}

impl Segments {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn set(&mut self, seg: usize, data: Vec<u8>) {
        self.bufs[seg & 0x0F] = Some(data);
    }

    /// The buffer + offset a segment address points at, if loaded and in range.
    pub fn resolve(&self, addr: u32) -> Option<(&[u8], usize)> {
        let (seg, off) = seg_split(addr);
        let buf = self.bufs[seg].as_deref()?;
        if off < buf.len() {
            Some((buf, off))
        } else {
            None
        }
    }

    /// Read a big-endian (w0, w1) GBI command pair at a segment address.
    pub fn read_cmd(&self, addr: u32) -> Option<(u32, u32)> {
        let (buf, off) = self.resolve(addr)?;
        if off + 8 > buf.len() {
            return None;
        }
        Some((be_u32(buf, off), be_u32(buf, off + 4)))
    }

    /// A bytes slice of `len` at a segment address.
    pub fn slice(&self, addr: u32, len: usize) -> Option<&[u8]> {
        let (buf, off) = self.resolve(addr)?;
        buf.get(off..off + len)
    }
}
