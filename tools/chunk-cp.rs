//! `chunk-cp <source> <destination>`: copies one asset into the pack directory and refuses to replace a chunk copied earlier.
//!
//! `make pack-assets` copies every input to `pak/room_<id>.psxc`; two inputs that claim one id used to leave the later copy
//! in place without a word, and the game then read the wrong data under that id (the nightmare chain and the HUD button atlas
//! sat on the Gohma code and bank this way). With this tool the second claim fails the pack and names both inputs.
//!
//! `chunk-cp --bundle <destination> <part>...`: writes one chunk that holds the parts in order (`game/src/chunk_bundle.rs` has the layout and
//! the decoder), so the game reads them with one CD command. The destination is claimed like any other chunk.
//!
//! `chunk-cp --text-pack <destination> <omsg>...`: writes the text pack (`game/src/text_index.rs` has the layout): the messages, keyed by the
//! text id in each OMSG header, loaded with an object kit (`game/src/text_pack.rs`). Every message is read back through the game's decoder
//! and compared byte for byte with its file before the chunk is written, so a pack that builds holds every cooked text exactly.
//! `chunk-cp --text-pack-lzss <destination> <omsg>...` writes the same pack with each message an LZSS stream (`text_index::inflate`), and
//! decodes every one through the game's decoder and compares it with its file the same way.
//!
//! `chunk-cp --skm-pair <destination> <first.skm> <second.skm>`: writes two skeletons as one chunk (`game/src/chunk_bundle.rs` `skm_pair` has the
//! layout) in which each clip of the first that the second holds byte for byte is stored once. Both views are read back and
//! compared with their files (every clip, the textures, the head) before the chunk is written.
//!
//! Host test: `rustc --edition=2021 --test tools/chunk-cp.rs -o /tmp/chunk-cp-test && /tmp/chunk-cp-test` (or `make chunk-cp-test`).
use std::fs;
use std::path::{Path, PathBuf};

#[path = "../game/src/chunk_bundle.rs"]
mod chunk_bundle;
#[path = "../game/src/text_index.rs"]
mod text_index;
#[path = "../game/src/clip_pack.rs"]
#[allow(dead_code)]
mod clip_pack;

/// Where each destination's first claimant is remembered, so the error can name it: `<pack dir>.claims/<file>.from`, a
/// sibling of the pack directory (the pack directory itself holds only chunks).
fn claim_file(destination: &Path) -> PathBuf {
    let dir = destination.parent().unwrap_or_else(|| Path::new("."));
    let mut claims = dir.as_os_str().to_owned();
    claims.push(".claims");
    let mut name = destination.file_name().unwrap_or_default().to_owned();
    name.push(".from");
    PathBuf::from(claims).join(name)
}

pub fn copy_chunk(source: &Path, destination: &Path) -> Result<(), String> {
    copy_chunk_labelled(source, destination, &source.display().to_string())
}

/// `copy_chunk`, recording `label` as the claimant (the source file's name unless the chunk is built from several).
fn copy_chunk_labelled(source: &Path, destination: &Path, label: &str) -> Result<(), String> {
    if destination.exists() {
        let first = fs::read_to_string(claim_file(destination)).unwrap_or_else(|_| "an earlier input".to_owned());
        return Err(format!(
            "chunk id clash: {} is claimed twice, by {} and by {}; give one of them an unused id (the chunk-id map is in the Makefile)",
            destination.display(),
            first.trim(),
            label
        ));
    }
    fs::copy(source, destination).map_err(|e| format!("copy {} to {}: {e}", source.display(), destination.display()))?;
    let claim = claim_file(destination);
    fs::create_dir_all(claim.parent().unwrap()).map_err(|e| format!("record the claim: {e}"))?;
    fs::write(claim, label).map_err(|e| format!("record the claim: {e}"))?;
    Ok(())
}

/// The bytes of a bundle of `parts` in the layout `chunk_bundle::parts` reads.
pub fn encode_bundle(parts: &[Vec<u8>]) -> Result<Vec<u8>, String> {
    if parts.is_empty() || parts.len() > chunk_bundle::MAX_WRITE_PARTS {
        return Err(format!("a bundle holds 1 to {} parts, not {}", chunk_bundle::MAX_WRITE_PARTS, parts.len()));
    }
    let mut out = Vec::new();
    out.extend_from_slice(&(parts.len() as u32).to_le_bytes());
    for part in parts {
        out.extend_from_slice(&(part.len() as u32).to_le_bytes());
    }
    for (i, part) in parts.iter().enumerate() {
        out.extend_from_slice(part);
        if i + 1 < parts.len() {
            while out.len() % 4 != 0 {
                out.push(0);
            }
        }
    }
    Ok(out)
}

/// `chunk-cp --bundle [--texel-tail]`: bundle the files `parts` into the chunk `destination` (with `texels`, every SKM part's pixels
/// cooked out to a texel tail that ends the bundle, [`texel_tail`]).
pub fn bundle_chunks(parts: &[PathBuf], destination: &Path, texels: bool) -> Result<(), String> {
    let mut bytes = Vec::new();
    for part in parts {
        bytes.push(fs::read(part).map_err(|e| format!("read {}: {e}", part.display()))?);
    }
    if texels {
        texel_tail(&mut bytes)?;
    }
    let bundle = encode_bundle(&bytes)?;
    // The decoder the game runs must read back exactly the parts that went in.
    let mut view = [None; chunk_bundle::MAX_WRITE_PARTS];
    if chunk_bundle::parts(&bundle, &mut view) != Some(bytes.len()) || view.iter().zip(&bytes).any(|(v, b)| *v != Some(b.as_slice())) {
        return Err("the bundle does not decode to its parts".to_owned());
    }
    let staging = destination.with_extension("bundle-part");
    fs::write(&staging, &bundle).map_err(|e| format!("write {}: {e}", staging.display()))?;
    let names: Vec<String> = parts.iter().map(|p| p.display().to_string()).collect();
    let claimed = copy_chunk_labelled(&staging, destination, &format!("a bundle of {}", names.join(" + ")));
    let _ = fs::remove_file(&staging);
    claimed
}

/// The text id an OMSG file carries (the `u16` at byte 6 of its header, which `message::Message::new` checks against its first page).
fn omsg_text_id(bytes: &[u8]) -> Result<u16, String> {
    if bytes.get(..4) != Some(b"OMSG".as_slice()) || bytes.len() < 8 {
        return Err("not an OMSG file".to_owned());
    }
    Ok(u16::from_le_bytes([bytes[6], bytes[7]]))
}

/// How a text pack stores its messages.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextStorage {
    /// Each message its OMSG bytes, word aligned (`text_index::find`).
    Verbatim,
    /// Each message an LZSS stream (`text_index::decode`).
    Lzss,
}

mod lzss;
pub use lzss::lzss;

/// The bytes of a text pack holding `messages` (`(text id, OMSG bytes)`) in the layout `text_index` reads, each read back and compared.
pub fn encode_text_pack(messages: &[(u16, Vec<u8>)], storage: TextStorage) -> Result<Vec<u8>, String> {
    use text_index::{ENTRY_BYTES, HEADER_BYTES};
    if messages.is_empty() || messages.len() > usize::from(u16::MAX) {
        return Err(format!("a text pack holds 1 to {} messages, not {}", u16::MAX, messages.len()));
    }
    let mut sorted: Vec<&(u16, Vec<u8>)> = messages.iter().collect();
    sorted.sort_by_key(|(id, _)| *id);
    if let Some(pair) = sorted.windows(2).find(|pair| pair[0].0 == pair[1].0) {
        return Err(format!("text id {:#06x} is given twice", pair[0].0));
    }
    let mut pack = vec![0u8; HEADER_BYTES + sorted.len() * ENTRY_BYTES];
    pack[..2].copy_from_slice(&(sorted.len() as u16).to_le_bytes());
    for (i, (id, bytes)) in sorted.iter().enumerate() {
        if bytes.is_empty() || bytes.len() > usize::from(u16::MAX) {
            return Err(format!("text {id:#06x} is {} bytes; a message is 1 to {} bytes", bytes.len(), u16::MAX));
        }
        let offset = match storage {
            TextStorage::Verbatim => {
                let offset = pack.len().next_multiple_of(4);
                pack.resize(offset, 0);
                pack.extend_from_slice(bytes);
                offset
            }
            TextStorage::Lzss => {
                // A halfword offset keeps the entry at six bytes. Align just
                // the starts, so the final stream needs no trailing padding.
                let offset = (pack.len() + 1) & !1;
                pack.resize(offset, 0);
                pack.extend_from_slice(&lzss(bytes));
                offset
            }
        };
        let entry = HEADER_BYTES + i * ENTRY_BYTES;
        pack[entry..entry + 2].copy_from_slice(&id.to_le_bytes());
        pack[entry + 2..entry + 4].copy_from_slice(&(bytes.len() as u16).to_le_bytes());
        let halfwords = u16::try_from(offset / 2)
            .map_err(|_| format!("text {id:#06x} starts beyond the 16-bit halfword index at byte {offset}"))?;
        pack[entry + 4..entry + ENTRY_BYTES].copy_from_slice(&halfwords.to_le_bytes());
    }
    if storage == TextStorage::Lzss {
        let longest = sorted.iter().map(|(_, bytes)| bytes.len()).max().unwrap_or(0);
        pack[2..4].copy_from_slice(&(longest.div_ceil(4) as u16).to_le_bytes());
    }
    // The decoder the game runs must find every message, byte for byte.
    let mut buffer = vec![0u8; text_index::buffer_bytes(&pack).unwrap_or(0)];
    for (id, bytes) in messages {
        let read = match storage {
            TextStorage::Verbatim => text_index::find(&pack, *id),
            TextStorage::Lzss => text_index::read(&pack, *id, &mut buffer),
        };
        if read != Some(bytes.as_slice()) {
            return Err(format!("text {id:#06x} does not read back as its file"));
        }
    }
    Ok(pack)
}

/// `chunk-cp --text-pack` and `--text-pack-lzss`: pack the OMSG files `sources` into the chunk `destination`.
pub fn text_pack_chunk(sources: &[PathBuf], destination: &Path, storage: TextStorage) -> Result<(), String> {
    let mut messages = Vec::new();
    for source in sources {
        let bytes = fs::read(source).map_err(|e| format!("read {}: {e}", source.display()))?;
        let id = omsg_text_id(&bytes).map_err(|e| format!("{}: {e}", source.display()))?;
        messages.push((id, bytes));
    }
    let pack = encode_text_pack(&messages, storage)?;
    let staging = destination.with_extension("text-pack");
    fs::write(&staging, &pack).map_err(|e| format!("write {}: {e}", staging.display()))?;
    let claimed = copy_chunk_labelled(&staging, destination, &format!("the text pack of {} messages", messages.len()));
    let _ = fs::remove_file(&staging);
    claimed?;
    let raw: usize = messages.iter().map(|(_, bytes)| bytes.len()).sum();
    println!(
        "chunk-cp: text pack {} ({storage:?}): {} messages of {raw} bytes, {} bytes, decode buffer {} bytes, every one read back byte for byte",
        destination.display(),
        messages.len(),
        pack.len(),
        text_index::buffer_bytes(&pack).unwrap_or(0)
    );
    Ok(())
}

fn le32(b: &[u8], at: usize) -> usize {
    u32::from_le_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]]) as usize
}

/// The clips of an SKM: (descriptor offset, data start, data end), each clip's extent running to the next distinct data offset
/// (the last to the texture section), so a copy of the extent carries the clip whole.
fn skm_clips(b: &[u8]) -> Result<(usize, usize, Vec<(usize, usize, usize)>), String> {
    if b.len() < 28 || &b[0..3] != b"SKM" {
        return Err("not an SKM".to_owned());
    }
    let (anims, anim, tex) = (b[5] as usize, le32(b, 12), le32(b, 16));
    let base = anim + anims * 8;
    if base > tex || tex > b.len() {
        return Err("SKM sections out of order".to_owned());
    }
    let offsets: Vec<usize> = (0..anims).map(|i| le32(b, anim + i * 8 + 4)).collect();
    let mut ends: Vec<usize> = offsets.iter().map(|o| base + o).collect();
    ends.push(tex);
    ends.sort_unstable();
    ends.dedup();
    let mut clips = Vec::new();
    for (i, o) in offsets.iter().enumerate() {
        let start = base + o;
        let end = *ends.iter().find(|&&e| e > start).ok_or("clip at the texture section")?;
        clips.push((anim + i * 8, start, end));
    }
    Ok((base, tex, clips))
}

/// The bytes of a pair chunk: `first` relaid around `second` (kept verbatim), each first clip found in the second's clip data
/// pointing there. Returns the chunk and the bytes saved against the two files.
pub fn encode_skm_pair(first: &[u8], second: &[u8]) -> Result<(Vec<u8>, usize), String> {
    if first.len() >= 4 && &first[first.len() - 4..] == b"SWAP" {
        return Err("the first skeleton carries a SWAP trailer (absolute offsets); put it second".to_owned());
    }
    if first.len() % 4 != 0 || second.len() % 4 != 0 {
        return Err("SKM sizes must be word multiples".to_owned());
    }
    let (head, tex, clips) = skm_clips(first)?;
    let (second_base, second_tex, _) = skm_clips(second)?;
    let second_at = head;
    let mut out = first[..head].to_vec();
    out.extend_from_slice(second);
    let mut placed: Vec<(usize, usize)> = Vec::new(); // (old start, new start)
    for &(desc, start, end) in &clips {
        let data = &first[start..end];
        let new = if let Some(&(_, n)) = placed.iter().find(|&&(o, _)| o == start) {
            n
        } else if let Some(i) = (second_base..second_tex.saturating_sub(data.len()) + 1).step_by(4).find(|&i| &second[i..i + data.len()] == data) {
            second_at + i
        } else {
            let n = out.len();
            out.extend_from_slice(data);
            n
        };
        placed.push((start, new));
        out[desc + 4..desc + 8].copy_from_slice(&((new - head) as u32).to_le_bytes());
    }
    let new_tex = out.len();
    out.extend_from_slice(&first[tex..]);
    out[16..20].copy_from_slice(&(new_tex as u32).to_le_bytes());
    out.extend_from_slice(&(second_at as u32).to_le_bytes());
    out.extend_from_slice(&(second.len() as u32).to_le_bytes());
    out.extend_from_slice(chunk_bundle::SKM_PAIR_MAGIC);
    // Read back through the game's split: the second verbatim, the first's head (but the texture offset), clips and textures equal.
    let (a, b) = chunk_bundle::skm_pair(&out).ok_or("the pair does not decode")?;
    if b != second {
        return Err("the second view differs from its file".to_owned());
    }
    // The head is the first's but for the texture section's offset (bytes 16..20) and the clips' data offsets.
    let moved = |i: usize| (16..20).contains(&i) || clips.iter().any(|&(d, _, _)| (d + 4..d + 8).contains(&i));
    if (0..head).any(|i| !moved(i) && a[i] != first[i]) {
        return Err("the first view's head differs".to_owned());
    }
    let (a_base, a_tex, a_clips) = skm_clips(a)?;
    if a_base != head || a[a_tex..] != first[tex..] {
        return Err("the first view's textures differ".to_owned());
    }
    for (&(_, s, e), &(_, ns, _)) in clips.iter().zip(&a_clips) {
        if a[ns..ns + (e - s)] != first[s..e] {
            return Err("a clip of the first view differs".to_owned());
        }
    }
    let saved = first.len() + second.len() - out.len();
    Ok((out, saved))
}

/// `chunk-cp --skm-pair`: the pair chunk of `first` and `second` into `destination`.
pub fn skm_pair_chunk(first: &Path, second: &Path, destination: &Path) -> Result<(), String> {
    let a = fs::read(first).map_err(|e| format!("read {}: {e}", first.display()))?;
    let b = fs::read(second).map_err(|e| format!("read {}: {e}", second.display()))?;
    let (bytes, saved) = encode_skm_pair(&a, &b)?;
    let staging = destination.with_extension("pair-part");
    fs::write(&staging, &bytes).map_err(|e| format!("write {}: {e}", staging.display()))?;
    let claimed = copy_chunk_labelled(&staging, destination, &format!("a skm pair of {} + {} ({saved} B shared)", first.display(), second.display()));
    let _ = fs::remove_file(&staging);
    claimed
}

fn le16(b: &[u8], at: usize) -> usize {
    u16::from_le_bytes([b[at], b[at + 1]]) as usize
}

/// An SKM's textures as the game reads them: each texture's (pixels, CLUT), the pixels of a texture cooked out of the SKM taken from
/// `tail` at the offset its descriptor names (`TexDesc::tail_offset`, game/src/skeleton.rs). Then every swap alternate's (pixels, CLUT)
/// and the face block. `None` when a range leaves the bytes.
#[allow(clippy::type_complexity)]
fn skm_texels<'a>(b: &'a [u8], tail: &'a [u8]) -> Option<(Vec<(&'a [u8], &'a [u8])>, Vec<(&'a [u8], &'a [u8])>, &'a [u8])> {
    let (count, tex) = (le16(b, 6), le32(b, 16));
    let base = tex + count * 12;
    let mut textures = Vec::new();
    for i in 0..count {
        let d = tex + i * 12;
        let pixels = (le16(b, d) * le16(b, d + 2) + usize::from(b[d + 4] == 0)) / if b[d + 4] == 0 { 2 } else { 1 };
        let colors = if b[d + 5] == 0 { 256 } else { usize::from(b[d + 5]) };
        let at = base + le32(b, d + 8);
        let streamed = le16(b, d + 6);
        let (texels, clut_at) = if streamed == 0 {
            (b.get(at..at + pixels)?, at + pixels)
        } else {
            let t = (streamed - 1) * 4;
            (tail.get(t..t + pixels)?, at)
        };
        textures.push((texels, b.get(clut_at..clut_at + colors * 2)?));
    }
    let (mut alternates, mut face): (Vec<(&[u8], &[u8])>, &[u8]) = (Vec::new(), &[]);
    let n = b.len();
    if n >= 12 && &b[n - 4..] == b"SWAP" {
        let (records, swaps, version) = (le32(b, n - 12), le16(b, n - 8), le16(b, n - 6));
        if version == 2 {
            let start = n - 16 - ((le32(b, n - 16) + 3) & !3);
            face = b.get(start..n - 16)?;
        }
        for r in 0..swaps {
            let mut at = le32(b, records + r * 8 + 4);
            for _ in 0..le16(b, records + r * 8 + 2) {
                let (pixels, colors) = (le32(b, at), le32(b, at + 4));
                let clut = at + 8 + ((pixels + 3) & !3);
                alternates.push((b.get(at + 8..at + 8 + pixels)?, b.get(clut..clut + colors * 2)?));
                at = clut + ((colors * 2 + 3) & !3);
            }
        }
    }
    Some((textures, alternates, face))
}

/// `skm` with the pixels of every texture that no swap record rewrites cooked out to the end of `tail` (word aligned): the texture's
/// descriptor keeps its size and format, its `reserved` halfword becomes `1 + tail offset / 4` (game/src/skeleton.rs
/// `TexDesc::tail_offset`) and its data offset names its CLUT. A swap target keeps its pixels, which a blink uploads again. The SWAP
/// trailer's absolute offsets move down by what left. Read back against the original (every texture, alternate and face byte).
pub fn strip_skm_texels(skm: &[u8], tail: &mut Vec<u8>) -> Result<Vec<u8>, String> {
    if skm.len() < 28 || &skm[..3] != b"SKM" || skm.len() % 4 != 0 {
        return Err("not a word-sized SKM".to_owned());
    }
    let (count, tex, n) = (le16(skm, 6), le32(skm, 16), skm.len());
    let base = tex + count * 12;
    let swap = n >= 12 && &skm[n - 4..] == b"SWAP";
    let (records, swaps) = if swap { (le32(skm, n - 12), le16(skm, n - 8)) } else { (n, 0) };
    let targets: Vec<usize> = (0..swaps).map(|r| le16(skm, records + r * 8)).collect();
    let (original, _, _) = skm_texels(skm, &[]).ok_or("the SKM's textures leave its bytes")?;
    let mut end = base;
    for i in 0..count {
        let d = tex + i * 12;
        if le16(skm, d + 6) != 0 {
            return Err(format!("texture {i} is already cooked out"));
        }
        end = end.max(base + le32(skm, d + 8) + original[i].0.len() + original[i].1.len());
    }
    let trailer = (end + 3) & !3;
    if swap {
        let face = if le16(skm, n - 6) == 2 { n - 16 - ((le32(skm, n - 16) + 3) & !3) } else { n - 12 };
        let first = (0..swaps).map(|r| le32(skm, records + r * 8 + 4)).chain([records, face]).min().unwrap_or(n);
        if first < trailer {
            return Err("the SWAP trailer starts inside the texture data".to_owned());
        }
    } else if trailer != n {
        return Err("bytes after the texture data of an SKM without a SWAP trailer".to_owned());
    }
    let mut out = skm[..base].to_vec();
    for (i, (pixels, clut)) in original.iter().enumerate() {
        let d = tex + i * 12;
        let at = out.len() - base;
        if targets.contains(&i) {
            out.extend_from_slice(pixels);
        } else {
            while tail.len() % 4 != 0 {
                tail.push(0);
            }
            let streamed = tail.len() / 4 + 1;
            let streamed = u16::try_from(streamed).map_err(|_| "the texel tail outgrew 256 KB".to_owned())?;
            tail.extend_from_slice(pixels);
            out[d + 6..d + 8].copy_from_slice(&streamed.to_le_bytes());
        }
        out[d + 8..d + 12].copy_from_slice(&(at as u32).to_le_bytes());
        out.extend_from_slice(clut);
        while out.len() % 4 != 0 {
            out.push(0);
        }
    }
    let moved = trailer - out.len();
    let start = out.len();
    out.extend_from_slice(&skm[trailer..]);
    if swap {
        let m = out.len();
        let fix = |out: &mut Vec<u8>, at: usize| {
            let value = (le32(out, at) - moved) as u32;
            out[at..at + 4].copy_from_slice(&value.to_le_bytes());
        };
        let new_records = records - moved;
        for r in 0..swaps {
            fix(&mut out, new_records + r * 8 + 4);
        }
        fix(&mut out, m - 12);
        debug_assert!(start <= new_records);
    }
    // Read back: the head up to the descriptors' data words, every texture, alternate and the face block.
    let (textures, alternates, face) = skm_texels(&out, tail).ok_or("the stripped SKM does not read back")?;
    let (_, old_alternates, old_face) = skm_texels(skm, &[]).ok_or("the SKM does not read")?;
    let head_same = (0..base).all(|i| out[i] == skm[i] || (i >= tex && (i - tex) % 12 >= 6));
    if !head_same || textures != original || alternates != old_alternates || face != old_face {
        return Err("the stripped SKM does not read back as the original".to_owned());
    }
    Ok(out)
}

/// Equipment banks carry a magic followed by one u32 length per SKM and
/// then exactly those SKMs. Retain the wire format and patch the lengths.
fn strip_bank(bank: &[u8], magic: &[u8; 4], tail: &mut Vec<u8>) -> Result<Vec<u8>, String> {
    let count = if magic == b"DSB1" { 3 } else { 2 };
    let mut at = 4 + count * 4;
    if bank.len() < at || &bank[..4] != magic {
        return Err("missing or out-of-order equipment bank".into());
    }
    let mut out = bank[..at].to_vec();
    for i in 1..=count {
        let end = at.checked_add(le32(bank, i * 4)).ok_or("bank length overflow")?;
        let model = strip_skm_texels(bank.get(at..end).ok_or("truncated equipment")?, tail)?;
        out[i * 4..i * 4 + 4].copy_from_slice(&u32::try_from(model.len()).map_err(|_| "large SKM")?.to_le_bytes());
        out.extend(model);
        at = end;
    }
    if at != bank.len() {
        return Err("bytes after equipment bank".into());
    }
    Ok(out)
}

/// A room kit's parts with every SKM's pixels cooked out ([`strip_skm_texels`]) to one texel tail, appended as the last part: the game
/// uploads the skeleton's textures with the tail bound (game/src/vram.rs `bind_texel_tail`), then gives the tail back to the arena
/// before its next read (gameplay_objects.rs `room_kit_load`). Every cooked texture is read back against its original. Returns the
/// tail's length.
pub fn texel_tail(parts: &mut Vec<Vec<u8>>) -> Result<usize, String> {
    let mut tail = Vec::new();
    for part in parts.iter_mut().filter(|p| p.starts_with(b"SKM")) {
        *part = strip_skm_texels(part, &mut tail)?;
    }
    if tail.is_empty() {
        return Err("--texel-tail: no SKM part has pixels to cook out".to_owned());
    }
    let len = tail.len();
    parts.push(tail);
    Ok(len)
}

/// A PRM whose texture blobs `keep` (texture indices, in that order) come first, then the others in table order, each on a word; the
/// table follows the bytes. Returns the model and how many of its bytes the game keeps once its textures are in VRAM: the header,
/// mesh, table and the kept blobs, which a reader of the model's pixels after the upload still finds (game/src/gold_draw.rs
/// `mix_flame` reads the token's flame and noise every frame). Every blob is read back against the original.
pub fn keep_blobs_first(prm: &[u8], keep: &[usize]) -> Result<(Vec<u8>, usize), String> {
    if prm.len() < 20 || &prm[..3] != b"PRM" || !matches!(prm[3], 3 | 4 | 5) {
        return Err("not a PRM".to_owned());
    }
    let stride = if prm[3] == 3 { 8 } else { 12 };
    let (count, table) = (le16(prm, 10), le32(prm, 16));
    let base = table + count * stride;
    if count & 0x8000 != 0 || table % 4 != 0 || base > prm.len() || keep.iter().any(|&k| k >= count) {
        return Err("a PRM texture table the split set cannot keep from".to_owned());
    }
    let blob = |b: &[u8], i: usize| -> Option<Vec<u8>> {
        let at = base + le32(b, table + i * stride);
        b.get(at..at + le32(b, table + i * stride + 4)).map(<[u8]>::to_vec)
    };
    let blobs: Vec<Vec<u8>> = (0..count).map(|i| blob(prm, i).ok_or(format!("texture {i} leaves the model"))).collect::<Result<_, _>>()?;
    let mut order: Vec<usize> = keep.to_vec();
    order.extend((0..count).filter(|i| !keep.contains(i)));
    if order.len() != count {
        return Err("a texture is kept twice".to_owned());
    }
    // The blobs must fill the model's tail exactly (no trailer names them by offset).
    if base + blobs.iter().map(|b| (b.len() + 3) & !3).sum::<usize>() != (prm.len() + 3) & !3 {
        return Err("bytes after the texture blobs of a model the split set reorders".to_owned());
    }
    let mut out = prm[..base].to_vec();
    let mut kept = base;
    for (n, &i) in order.iter().enumerate() {
        while out.len() % 4 != 0 {
            out.push(0);
        }
        let at = (out.len() - base) as u32;
        out[table + i * stride..table + i * stride + 4].copy_from_slice(&at.to_le_bytes());
        out.extend_from_slice(&blobs[i]);
        if n < keep.len() {
            kept = out.len();
        }
    }
    if (0..count).any(|i| blob(&out, i).as_ref() != Some(&blobs[i])) || out[..table] != prm[..table] {
        return Err("the reordered model does not read back as the original".to_owned());
    }
    Ok((out, kept))
}

/// `chunk-cp --split-set <first> <second> <keep> <part>...`: a set the game reads as two chunks (game/src/chunk_bundle.rs `split_head`),
/// each read landing on what the one before kept: the first chunk holds the bundle header, every part but the last (an SKM with its
/// pixels cooked out to the texel tail behind them), then that tail; the second holds the last part, a PRM whose blobs `keep` come
/// first ([`keep_blobs_first`]). The header names what each part keeps. Both chunks are read back the way the game reads them.
pub fn encode_split_set(parts: &[Vec<u8>], keep: &[usize]) -> Result<(Vec<u8>, Vec<u8>), String> {
    let Some((last, head)) = parts.split_last().filter(|(_, head)| !head.is_empty()) else {
        return Err("a split set has a last part and at least one before it".to_owned());
    };
    let mut tail = Vec::new();
    let mut kept = Vec::new();
    for part in head {
        kept.push(if part.starts_with(b"SKM") { strip_skm_texels(part, &mut tail)? } else { part.clone() });
    }
    let (last, last_len) = keep_blobs_first(last, keep)?;
    let mut lens: Vec<Vec<u8>> = kept.clone();
    lens.push(last[..last_len].to_vec());
    // The kept bytes are the bundle of the kept parts and the last part's kept bytes.
    let resident = encode_bundle(&lens)?;
    let mut first = resident[..resident.len() - last_len].to_vec();
    while first.len() % 4 != 0 {
        first.push(0);
    }
    let start = first.len();
    first.extend_from_slice(&tail);
    // Read back as the game does: the head, the first part and the tail, then the kept bytes as a bundle.
    let (part, texels, len) = chunk_bundle::split_head(&first).ok_or("the split set's head does not read")?;
    let mut joined = first[..start].to_vec();
    joined.extend_from_slice(&last[..len]);
    let mut view = [None; chunk_bundle::MAX_PARTS];
    if part != kept[0].as_slice() || texels != tail.as_slice() || texels.as_ptr() != first[start..].as_ptr() || len != last_len
        || chunk_bundle::parts(&joined, &mut view) != Some(lens.len()) || view.iter().zip(&lens).any(|(v, b)| *v != Some(b.as_slice()))
    {
        return Err("the split set does not read back as its parts".to_owned());
    }
    for (stripped, original) in kept.iter().zip(head).filter(|(_, o)| o.starts_with(b"SKM")) {
        if skm_texels(stripped, &tail).map(|t| t.0) != skm_texels(original, &[]).map(|t| t.0) {
            return Err("a split set skeleton's textures do not read back".to_owned());
        }
    }
    Ok((first, last))
}

/// [`encode_split_set`] of the files `parts` into the chunks `first` and `second`.
pub fn split_set_chunks(first: &Path, second: &Path, keep: &[usize], parts: &[PathBuf]) -> Result<(), String> {
    let mut bytes = Vec::new();
    for part in parts {
        bytes.push(fs::read(part).map_err(|e| format!("read {}: {e}", part.display()))?);
    }
    let (head, last) = encode_split_set(&bytes, keep)?;
    let names: Vec<String> = parts.iter().map(|p| p.display().to_string()).collect();
    for (destination, chunk) in [(first, head), (second, last)] {
        let staging = destination.with_extension("split-part");
        fs::write(&staging, &chunk).map_err(|e| format!("write {}: {e}", staging.display()))?;
        let claimed = copy_chunk_labelled(&staging, destination, &format!("a split set of {}", names.join(" + ")));
        let _ = fs::remove_file(&staging);
        claimed?;
    }
    Ok(())
}

/// The Forest kit's cast as one chunk (`chunk-cp --texel-bundle <destination> <first.skm> <second.skm> <skm>...`): the skeleton pair of
/// the first two, then each further skeleton, every one with its non-swap texels cooked out, and the texel tail as the last part. The
/// game uploads the textures, then gives the tail back to the arena (game/src/gameplay_objects.rs `Models::load`, vram.rs).
pub fn encode_texel_bundle(first: &[u8], second: &[u8], rest: &[Vec<u8>]) -> Result<(Vec<u8>, usize), String> {
    let mut tail = Vec::new();
    let first = strip_skm_texels(first, &mut tail)?;
    let second = strip_skm_texels(second, &mut tail)?;
    let (pair, _) = encode_skm_pair(&first, &second)?;
    let mut parts = vec![pair];
    // The full Kokiri cast optionally ends with SWB1, DSB1 and SLB1.
    // These cannot be mistaken for an SKM. Keep all three in slot order.
    let (skms, banks) = if rest.len() == 7 && rest[4].starts_with(b"SWB1") {
        rest.split_at(4)
    } else {
        rest.split_at(rest.len())
    };
    for skm in skms {
        parts.push(strip_skm_texels(skm, &mut tail)?);
    }
    for (bank, magic) in banks.iter().zip([b"SWB1", b"DSB1", b"SLB1"]) {
        parts.push(strip_bank(bank, magic, &mut tail)?);
    }
    let texels = tail.len();
    parts.push(tail);
    let bundle = encode_bundle(&parts)?;
    let mut view = [None; chunk_bundle::MAX_WRITE_PARTS];
    if chunk_bundle::parts(&bundle, &mut view) != Some(parts.len()) || view.iter().zip(&parts).any(|(v, b)| *v != Some(b.as_slice())) {
        return Err("the texel bundle does not decode to its parts".to_owned());
    }
    Ok((bundle, texels))
}

/// Frame `frame` of clip `anim` of `skm`, decoded as the game does (`Skm::frame`: raw, packed, half rate, shared list).
fn skm_frame(skm: &[u8], anim: usize, frame: usize) -> Vec<i16> {
    let (limbs, anims, anim_start) = (usize::from(skm[4]), usize::from(skm[5]), le32(skm, 12));
    let channels = 3 * (limbs + 1);
    let d = anim_start + anim * 8;
    let (frames, flags) = (le16(skm, d), skm[d + 2]);
    let at = anim_start + anims * 8 + le32(skm, d + 4);
    if flags & 2 == 0 {
        let first = at + frame * channels * 2;
        return (0..channels).map(|c| i16::from_le_bytes([skm[first + 2 * c], skm[first + 2 * c + 1]])).collect();
    }
    let mut out = [0i16; clip_pack::MAX_CHANNELS];
    let shared = flags & clip_pack::SHARED_LIST != 0;
    if flags & clip_pack::HALF_RATE != 0 {
        clip_pack::decode_half(skm, at, channels, frames, frame, shared, &mut out);
    } else {
        clip_pack::decode(skm, at, channels, frames, frame, shared, &mut out);
    }
    out[..channels].to_vec()
}

/// `borrower` without its clips (no animation section, `num_anims` 0) when each of them is `lender`'s clip of the same index
/// played on more limbs: the same frame count and loop flag, and every decoded frame the lender's followed by zeros (the
/// borrower's extra limbs never turn). Fado's skeleton is the girl's plus her split head limb (`oot-extract --split-limbs`), so
/// the game poses her from the girl's clips (`actors::pose_villager`). The SWAP trailer's absolute offsets move down by what
/// left; the textures, alternates and the head are read back against the original.
pub fn borrow_clips(borrower: &[u8], lender: &[u8]) -> Result<Vec<u8>, String> {
    for b in [borrower, lender] {
        if b.len() < 28 || &b[..3] != b"SKM" || b.len() % 4 != 0 {
            return Err("not a word-sized SKM".to_owned());
        }
    }
    let (anims, anim, tex, n) = (usize::from(borrower[5]), le32(borrower, 12), le32(borrower, 16), borrower.len());
    if anims == 0 || anims != usize::from(lender[5]) || borrower[4] < lender[4] {
        return Err("the lender does not have the borrower's clips on fewer limbs".to_owned());
    }
    let lent = 3 * (usize::from(lender[4]) + 1);
    let mut frames_checked = 0;
    for a in 0..anims {
        let (b, l) = (anim + a * 8, le32(lender, 12) + a * 8);
        let frames = le16(borrower, b);
        if frames != le16(lender, l) || (borrower[b + 2] ^ lender[l + 2]) & 1 != 0 {
            return Err(format!("clip {a}: frame count or loop flag differs"));
        }
        for f in 0..frames {
            let (mine, theirs) = (skm_frame(borrower, a, f), skm_frame(lender, a, f));
            if mine[..lent] != theirs[..] || mine[lent..].iter().any(|&v| v != 0) {
                return Err(format!("clip {a} frame {f} differs from the lender's"));
            }
            frames_checked += 1;
        }
    }
    let moved = tex - anim;
    let mut out = borrower[..anim].to_vec();
    out.extend_from_slice(&borrower[tex..]);
    out[5] = 0;
    out[16..20].copy_from_slice(&(anim as u32).to_le_bytes());
    if &borrower[n - 4..] == b"SWAP" {
        let m = out.len();
        let records = le32(&out, m - 12) - moved;
        out[m - 12..m - 8].copy_from_slice(&(records as u32).to_le_bytes());
        for r in 0..le16(&out, m - 8) {
            let at = records + r * 8 + 4;
            let value = (le32(&out, at) - moved) as u32;
            out[at..at + 4].copy_from_slice(&value.to_le_bytes());
        }
    }
    let (textures, alternates, face) = skm_texels(&out, &[]).ok_or("the borrowing SKM does not read back")?;
    let (old_textures, old_alternates, old_face) = skm_texels(borrower, &[]).ok_or("the SKM does not read")?;
    if out[..anim] != {
        let mut head = borrower[..anim].to_vec();
        head[5] = 0;
        head[16..20].copy_from_slice(&(anim as u32).to_le_bytes());
        head
    } || textures != old_textures
        || alternates != old_alternates
        || face != old_face
    {
        return Err("the borrowing SKM does not read back as the original".to_owned());
    }
    println!("chunk-cp: borrow clips: {anims} clips, {frames_checked} frames equal to the lender's, {moved} B left");
    Ok(out)
}

/// `chunk-cp --borrow-clips <destination.skm> <borrower.skm> <lender.skm>`: [`borrow_clips`] into `destination` (not a chunk).
pub fn borrow_clips_file(destination: &Path, borrower: &Path, lender: &Path) -> Result<(), String> {
    let b = fs::read(borrower).map_err(|e| format!("read {}: {e}", borrower.display()))?;
    let l = fs::read(lender).map_err(|e| format!("read {}: {e}", lender.display()))?;
    let out = borrow_clips(&b, &l).map_err(|e| format!("{}: {e}", borrower.display()))?;
    fs::write(destination, out).map_err(|e| format!("write {}: {e}", destination.display()))
}

/// `chunk-cp --texel-bundle`: [`encode_texel_bundle`] of the files into `destination`.
pub fn texel_bundle_chunk(skms: &[PathBuf], destination: &Path) -> Result<(), String> {
    let mut bytes = Vec::new();
    for skm in skms {
        bytes.push(fs::read(skm).map_err(|e| format!("read {}: {e}", skm.display()))?);
    }
    let (bundle, texels) = encode_texel_bundle(&bytes[0], &bytes[1], &bytes[2..])?;
    let staging = destination.with_extension("texel-part");
    fs::write(&staging, &bundle).map_err(|e| format!("write {}: {e}", staging.display()))?;
    let names: Vec<String> = skms.iter().map(|p| p.display().to_string()).collect();
    let claimed = copy_chunk_labelled(&staging, destination, &format!("a texel bundle of {}", names.join(" + ")));
    let _ = fs::remove_file(&staging);
    claimed?;
    println!("chunk-cp: texel bundle {}: {} inputs, {} B, texel tail {texels} B, every texture read back", destination.display(), skms.len(), bundle.len());
    Ok(())
}

/// Move four of the ten kit parts into a streamed trailer. Reject
/// future meshes that would need a pre-existing footer fixed up or a larger
/// slot, and never grow total sector count.
fn slot_kit(kit: &Path, room: &Path, source: &Path, paths: &[PathBuf], texels: bool) -> Result<(), String> {
    let read = |p: &Path| fs::read(p).map_err(|e| format!("read {}: {e}", p.display()));
    let mut mesh = read(source)?;
    let mut parts = paths
        .iter()
        .map(|p| read(p))
        .collect::<Result<Vec<_>, _>>()?;
    if texels {
        texel_tail(&mut parts)?;
    }
    if parts.len() != 10 || mesh.len() < 20 || &mesh[..4] != b"PRM\x04" || mesh.len() % 4 != 0 {
        return Err("slotkit needs a nine-part room kit with its texel tail as the tenth and aligned v4 mesh".into());
    }
    let table = u32::from_le_bytes(mesh[16..20].try_into().unwrap()) as usize;
    let count = u16::from_le_bytes(mesh[10..12].try_into().unwrap()) as usize;
    let base = table + count * 12;
    if count == 0 || table < 20 || base > mesh.len() || base % 4 != 0 {
        return Err("invalid room texture table".into());
    }
    let last = u32::from_le_bytes(mesh[base - 12..base - 8].try_into().unwrap()) as usize;
    let length = u32::from_le_bytes(mesh[base - 8..base - 4].try_into().unwrap()) as usize;
    if base + last + length != mesh.len() {
        return Err("cannot append slotkit after an existing trailer".into());
    }
    let sectors = |bytes: usize| bytes.div_ceil(2048);
    let previous = sectors(mesh.len()) + sectors(encode_bundle(&parts)?.len());
    chunk_bundle::slot_order(&mut parts);
    // The texel tail (the tenth part) stays in the kit, after its six; the slot carries the three before it.
    let first = encode_bundle(&[&parts[..6], &parts[9..]].concat())?;
    let tail = encode_bundle(&parts[6..9])?;
    chunk_bundle::slot_order(&mut parts);
    if base + tail.len() + 8 > 14 * 2048 {
        return Err("slotkit exceeds room slot".into());
    }
    let original = mesh.len();
    mesh.extend_from_slice(&tail);
    mesh.extend_from_slice(&(tail.len() as u32).to_le_bytes());
    mesh.extend_from_slice(chunk_bundle::SLOT_MAGIC);
    if sectors(mesh.len()) + sectors(first.len()) > previous {
        return Err("slotkit increases disc reads".into());
    }
    let (view, extra) = chunk_bundle::slot_tail(&mesh).ok_or("missing trailer")?;
    let mut out = [None; 12];
    if view.len() != original
        || !chunk_bundle::slot_parts(&first, extra, &mut out)
        || out
            .iter()
            .zip(&parts)
            .any(|(a, b)| *a != Some(b.as_slice()))
    {
        return Err("slotkit round trip failed".into());
    }
    for (dest, bytes) in [(room, mesh), (kit, first)] {
        let stage = dest.with_extension("bundle-part");
        fs::write(&stage, bytes).map_err(|e| format!("write {}: {e}", stage.display()))?;
        let result = copy_chunk_labelled(&stage, dest, "paired chest kit and room");
        let _ = fs::remove_file(&stage);
        result?;
    }
    Ok(())
}

/// `--size`: a source whose reader takes a fixed layout (the item icons, `game/src/hud.rs` init_item_icons) must be exactly that long;
/// a stale shorter cook would otherwise pack and the game would skip it silently.
fn check_size(source: &Path, bytes: u64) -> Result<(), String> {
    let len = fs::metadata(source).map_err(|e| format!("{}: {e}", source.display()))?.len();
    if len == bytes { Ok(()) } else { Err(format!("{}: {len} bytes, expected {bytes}", source.display())) }
}

#[cfg(not(test))]
fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.get(1).map(String::as_str) == Some("--split-set") {
        let keep: Option<Vec<usize>> = args.get(4).map(|k| if k == "-" { Some(Vec::new()) } else { k.split(',').map(|n| n.parse().ok()).collect() }).flatten();
        let (Some(keep), true) = (keep, args.len() >= 7) else {
            eprintln!("usage: chunk-cp --split-set <first> <second> <kept textures of the last part, e.g. 1,3, or -> <part>... <last part>");
            std::process::exit(2);
        };
        let parts: Vec<PathBuf> = args[5..].iter().map(PathBuf::from).collect();
        if let Err(message) = split_set_chunks(Path::new(&args[2]), Path::new(&args[3]), &keep, &parts) {
            eprintln!("chunk-cp: {message}");
            std::process::exit(1);
        }
        return;
    }
    if args.get(1).map(String::as_str) == Some("--slot-kit") {
        let texels = args.get(2).map(String::as_str) == Some("--texel-tail");
        let args: Vec<String> = args.iter().enumerate().filter(|&(i, _)| !(texels && i == 2)).map(|(_, a)| a.clone()).collect();
        if args.len() != 5 + 10 - usize::from(texels) {
            eprintln!("usage: chunk-cp --slot-kit [--texel-tail] <kit> <room> <mesh> <nine parts> [texel tail, without --texel-tail]");
            std::process::exit(2);
        }
        let parts = args[5..].iter().map(PathBuf::from).collect::<Vec<_>>();
        if let Err(e) = slot_kit(Path::new(&args[2]), Path::new(&args[3]), Path::new(&args[4]), &parts, texels) {
            eprintln!("chunk-cp: {e}");
            std::process::exit(1);
        }
        return;
    }
    if args.get(1).map(String::as_str) == Some("--borrow-clips") {
        if args.len() != 5 {
            eprintln!("usage: chunk-cp --borrow-clips <destination.skm> <borrower.skm> <lender.skm>");
            std::process::exit(2);
        }
        if let Err(message) = borrow_clips_file(Path::new(&args[2]), Path::new(&args[3]), Path::new(&args[4])) {
            eprintln!("chunk-cp: {message}");
            std::process::exit(1);
        }
        return;
    }
    if args.get(1).map(String::as_str) == Some("--texel-bundle") {
        if args.len() < 5 {
            eprintln!("usage: chunk-cp --texel-bundle <destination> <first.skm> <second.skm> <skm>... [sword.swb shield.dsb sling.slb]");
            std::process::exit(2);
        }
        let skms: Vec<PathBuf> = args[3..].iter().map(PathBuf::from).collect();
        if let Err(message) = texel_bundle_chunk(&skms, Path::new(&args[2])) {
            eprintln!("chunk-cp: {message}");
            std::process::exit(1);
        }
        return;
    }
    let storage = match args.get(1).map(String::as_str) {
        Some("--text-pack") => Some(TextStorage::Verbatim),
        Some("--text-pack-lzss") => Some(TextStorage::Lzss),
        _ => None,
    };
    if let Some(storage) = storage {
        if args.len() < 4 {
            eprintln!("usage: chunk-cp {} <destination> <omsg>...", args[1]);
            std::process::exit(2);
        }
        let sources: Vec<PathBuf> = args[3..].iter().map(PathBuf::from).collect();
        if let Err(message) = text_pack_chunk(&sources, Path::new(&args[2]), storage) {
            eprintln!("chunk-cp: {message}");
            std::process::exit(1);
        }
        return;
    }
    if args.get(1).map(String::as_str) == Some("--skm-pair") {
        if args.len() != 5 {
            eprintln!("usage: chunk-cp --skm-pair <destination> <first.skm> <second.skm>");
            std::process::exit(2);
        }
        if let Err(message) = skm_pair_chunk(Path::new(&args[3]), Path::new(&args[4]), Path::new(&args[2])) {
            eprintln!("chunk-cp: {message}");
            std::process::exit(1);
        }
        return;
    }
    if args.get(1).map(String::as_str) == Some("--bundle") {
        let texels = args.get(2).map(String::as_str) == Some("--texel-tail");
        let at = 2 + usize::from(texels);
        if args.len() < at + 2 {
            eprintln!("usage: chunk-cp --bundle [--texel-tail] <destination> <part>...");
            std::process::exit(2);
        }
        let parts: Vec<PathBuf> = args[at + 1..].iter().map(PathBuf::from).collect();
        if let Err(message) = bundle_chunks(&parts, Path::new(&args[at]), texels) {
            eprintln!("chunk-cp: {message}");
            std::process::exit(1);
        }
        return;
    }
    if args.get(1).map(String::as_str) == Some("--size") {
        let bytes = args.get(2).and_then(|n| n.parse::<u64>().ok());
        let (Some(bytes), 5) = (bytes, args.len()) else {
            eprintln!("usage: chunk-cp --size <bytes> <source> <destination>");
            std::process::exit(2);
        };
        if let Err(message) = check_size(Path::new(&args[3]), bytes).and_then(|()| copy_chunk(Path::new(&args[3]), Path::new(&args[4]))) {
            eprintln!("chunk-cp: {message}");
            std::process::exit(1);
        }
        return;
    }
    if args.len() != 3 {
        eprintln!("usage: chunk-cp <source> <destination>");
        std::process::exit(2);
    }
    if let Err(message) = copy_chunk(Path::new(&args[1]), Path::new(&args[2])) {
        eprintln!("chunk-cp: {message}");
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("chunk-cp-test-{}-{name}", std::process::id()));
        let mut claims = dir.as_os_str().to_owned();
        claims.push(".claims");
        let _ = fs::remove_dir_all(&claims);
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn a_sized_source_of_another_length_is_refused() {
        let dir = scratch("sized");
        let source = dir.join("icons.itm");
        fs::write(&source, vec![0u8; 2244]).unwrap();
        assert!(check_size(&source, 2804).unwrap_err().contains("2244 bytes, expected 2804"));
        fs::write(&source, vec![0u8; 2804]).unwrap();
        assert!(check_size(&source, 2804).is_ok());
    }

    #[test]
    fn slotkit_keeps_mapped_slingshot_room_within_34_sectors() {
        // Sizes from a full room 2 cook with its 48x48 map and chest marker.
        // Putting the four trailing parts in the slot unchanged cost 35 sectors.
        let dir = scratch("slotkit-room2");
        let src = dir.join("mesh");
        let mut mesh = vec![0u8; 36636];
        mesh[..4].copy_from_slice(b"PRM\x04");
        mesh[10] = 1;
        mesh[16] = 20;
        mesh[24..28].copy_from_slice(&36604u32.to_le_bytes());
        fs::write(&src, mesh).unwrap();
        // The chest skeleton cooked without its pixels (2828 B), its texel tail (6144 B) last; the small chest's heart is the Dungeon
        // kit's placed heart, so only its message (197 B) rides.
        let lengths = [2828, 3824, 2320, 2954, 6568, 1145, 1856, 3116, 197, 6144];
        let paths: Vec<_> = lengths.iter().enumerate().map(|(i, &len)| {
            let p = dir.join(format!("part-{i}"));
            fs::write(&p, vec![i as u8; len]).unwrap();
            p
        }).collect();
        let kit = dir.join("room_252.psxc");
        let room = dir.join("room_162.psxc");
        slot_kit(&kit, &room, &src, &paths, false).unwrap();
        let sectors = |p: &Path| fs::metadata(p).unwrap().len().div_ceil(2048);
        assert_eq!(sectors(&kit) + sectors(&room), 34);
    }

    #[test]
    fn slotkit_preserves_every_part_and_rejects_truncated_or_conflicting_tails() {
        let dir = scratch("slotkit");
        let src = dir.join("mesh");
        let kit = dir.join("room_254.psxc");
        let room = dir.join("room_170.psxc");
        let mut mesh = vec![0u8; 36];
        mesh[..4].copy_from_slice(b"PRM\x04");
        mesh[10] = 1;
        mesh[16] = 20;
        mesh[24] = 4;
        fs::write(&src, &mesh).unwrap();
        let paths: Vec<_> = (0..10u8).map(|i| {
            let p = dir.join(format!("part-{i}"));
            fs::write(&p, vec![i; i as usize + 1]).unwrap();
            p
        }).collect();
        slot_kit(&kit, &room, &src, &paths, false).unwrap();
        let packed = fs::read(&room).unwrap();
        let (view, tail) = chunk_bundle::slot_tail(&packed).unwrap();
        assert_eq!(view, mesh);
        assert!(chunk_bundle::slot_tail(&packed[..packed.len()-1]).is_none());
        let mut old_format = packed.clone();
        old_format[packed.len()-4..].copy_from_slice(b"RKIT");
        assert!(chunk_bundle::slot_tail(&old_format).is_none());
        let first = fs::read(&kit).unwrap();
        let mut out = [None; 12];
        assert!(chunk_bundle::slot_parts(&first, tail, &mut out));
        for (path, part) in paths.iter().zip(&out) {
            assert_eq!(part.unwrap(), fs::read(path).unwrap());
        }
        assert!(out[10..].iter().all(Option::is_none));
        // Nine parts and no texel tail, or an eleventh part, are refused.
        assert!(slot_kit(&dir.join("room_255.psxc"), &dir.join("room_171.psxc"), &src, &paths[..9], false).unwrap_err().contains("nine-part"));
        let eleven: Vec<_> = paths.iter().cloned().chain([paths[0].clone()]).collect();
        assert!(slot_kit(&dir.join("room_255.psxc"), &dir.join("room_171.psxc"), &src, &eleven, false).unwrap_err().contains("nine-part"));
        // With --texel-tail the kit's skeleton is cooked and its tail becomes the tenth part.
        let skm = dir.join("part-skm");
        fs::write(&skm, texel_skm(5)).unwrap();
        let mut nine: Vec<_> = paths[..9].to_vec();
        nine[0] = skm.clone();
        let (kit_t, room_t) = (dir.join("room_256.psxc"), dir.join("room_172.psxc"));
        slot_kit(&kit_t, &room_t, &src, &nine, true).unwrap();
        let (first_t, packed_t) = (fs::read(&kit_t).unwrap(), fs::read(&room_t).unwrap());
        let mut all = [None; 12];
        assert!(chunk_bundle::slot_parts(&first_t, chunk_bundle::slot_tail(&packed_t).unwrap().1, &mut all));
        assert!(all[1..9] == out[1..9] && all[10..].iter().all(Option::is_none));
        assert_eq!(skm_texels(all[0].unwrap(), all[9].unwrap()).unwrap().0, skm_texels(&texel_skm(5), &[]).unwrap().0);
        assert!(!chunk_bundle::slot_parts(&first, &tail[..tail.len()-1], &mut out));
        let with_trailer = dir.join("with-trailer");
        mesh.extend_from_slice(b"INST");
        fs::write(&with_trailer, mesh).unwrap();
        assert!(slot_kit(&kit, &room, &with_trailer, &paths, false).unwrap_err().contains("existing trailer"));
        fs::write(&paths[6], vec![0; 14 * 2048]).unwrap();
        assert!(slot_kit(&kit, &room, &src, &paths, false).unwrap_err().contains("exceeds room slot"));
    }

    #[test]
    fn a_settled_model_keeps_its_mesh_and_table_and_loses_only_its_texture_bytes() {
        // Header 20, 4 B of mesh, a two-texture v4 table at 24, then the blobs.
        let mut model = vec![7u8; 24 + 24 + 100];
        model[..4].copy_from_slice(b"PRM\x04");
        model[10..12].copy_from_slice(&2u16.to_le_bytes());
        model[16..20].copy_from_slice(&24u32.to_le_bytes());
        assert_eq!(chunk_bundle::settled_len(&model), 48);
        // An animated model's trailer names its textures by offset: it stays whole, as does anything that is not a model.
        let mut animated = model.clone();
        animated.extend_from_slice(b"TANM");
        assert_eq!(chunk_bundle::settled_len(&animated), animated.len());
        assert_eq!(chunk_bundle::settled_len(b"OMSGxxxxxxxxxxxxxxxxxxxxxxxx"), 28);
        assert_eq!(chunk_bundle::settled_len(&model[..12]), 12);
        // A model cut already stays as it is.
        assert_eq!(chunk_bundle::settled_len(&model[..48]), 48);
    }

    #[test]
    fn first_claim_copies_and_second_claim_fails_naming_both_inputs() {
        let dir = scratch("clash");
        let (a, b) = (dir.join("gohma.pak"), dir.join("chain.prm"));
        fs::write(&a, b"gohma").unwrap();
        fs::write(&b, b"chain").unwrap();
        let destination = dir.join("room_207.psxc");
        copy_chunk(&a, &destination).unwrap();
        assert_eq!(fs::read(&destination).unwrap(), b"gohma");
        let error = copy_chunk(&b, &destination).unwrap_err();
        assert!(error.contains("room_207.psxc") && error.contains("gohma.pak") && error.contains("chain.prm"), "{error}");
        assert_eq!(fs::read(&destination).unwrap(), b"gohma", "the first claim stays");
    }

    #[test]
    fn a_bundle_chunk_reads_back_as_its_parts_and_claims_its_id() {
        let dir = scratch("bundle");
        let files = [("a.bin", b"abc".to_vec()), ("b.bin", Vec::new()), ("c.bin", vec![7u8; 4097]), ("d.bin", b"z".to_vec())];
        let paths: Vec<PathBuf> = files.iter().map(|(name, bytes)| {
            fs::write(dir.join(name), bytes).unwrap();
            dir.join(name)
        }).collect();
        let destination = dir.join("room_252.psxc");
        bundle_chunks(&paths, &destination, false).unwrap();
        let bundle = fs::read(&destination).unwrap();
        let mut view = [None; chunk_bundle::MAX_WRITE_PARTS];
        assert_eq!(chunk_bundle::parts(&bundle, &mut view), Some(4));
        for (i, (_, bytes)) in files.iter().enumerate() {
            assert_eq!(view[i], Some(bytes.as_slice()));
            assert_eq!((view[i].unwrap().as_ptr() as usize - bundle.as_ptr() as usize) % 4, 0);
        }
        assert!(bundle_chunks(&paths, &destination, false).unwrap_err().contains("a bundle of"));
        assert!(!dir.join("room_252.bundle-part").exists());
    }

    #[test]
    fn a_damaged_bundle_is_refused() {
        let bundle = encode_bundle(&[b"abcd".to_vec(), b"efgh".to_vec()]).unwrap();
        let mut view = [None; chunk_bundle::MAX_WRITE_PARTS];
        assert!(chunk_bundle::parts(&bundle[..bundle.len() - 1], &mut view).is_none());
        let mut long = bundle.clone();
        long.push(0);
        assert!(chunk_bundle::parts(&long, &mut view).is_none());
        assert!(chunk_bundle::parts(&bundle, &mut [None; 1]).is_none());
        assert!(chunk_bundle::parts(&[], &mut view).is_none());
        assert!(chunk_bundle::parts(&[0, 0, 0, 0], &mut view).is_none());
        assert!(encode_bundle(&[]).is_err());
    }

    fn omsg(id: u16, len: usize) -> Vec<u8> {
        let mut bytes = vec![(id as u8) ^ 0x5A; len];
        bytes[..4].copy_from_slice(b"OMSG");
        bytes[6..8].copy_from_slice(&id.to_le_bytes());
        bytes
    }

    #[test]
    fn a_text_pack_finds_every_message_and_nothing_else() {
        let messages: Vec<(u16, Vec<u8>)> =
            [(0x345, 307), (0x00a4, 479), (0x340, 1463), (0x102F, 757), (0x31F, 61), (0x10D7, 2048), (0x0001, 9)]
                .into_iter()
                .map(|(id, len)| (id, omsg(id, len)))
                .collect();
        let pack = encode_text_pack(&messages, TextStorage::Verbatim).unwrap();
        for (id, bytes) in &messages {
            let found = text_index::find(&pack, *id).unwrap();
            assert_eq!(found, bytes.as_slice());
            assert_eq!((found.as_ptr() as usize - pack.as_ptr() as usize) % 4, 0, "{id:#x} is word aligned");
        }
        for missing in [0u16, 0x2, 0x344, 0x346, 0xFFFF] {
            assert_eq!(text_index::find(&pack, missing), None);
        }
    }

    #[test]
    fn large_text_offsets_never_wrap_into_an_earlier_message() {
        let messages = [(1, omsg(1, 65535)), (2, omsg(2, 65535)), (3, omsg(3, 8))];
        let pack = encode_text_pack(&messages[..2], TextStorage::Verbatim).unwrap();
        assert_eq!(text_index::find(&pack, 2), Some(messages[1].1.as_slice()));
        let error = encode_text_pack(&messages, TextStorage::Verbatim).unwrap_err();
        assert!(error.contains("starts beyond"), "{error}");
    }

    #[test]
    fn a_text_pack_refuses_twins_and_damaged_indexes() {
        assert!(encode_text_pack(&[(1, omsg(1, 10)), (1, omsg(1, 12))], TextStorage::Verbatim).unwrap_err().contains("twice"));
        assert!(encode_text_pack(&[], TextStorage::Verbatim).is_err());
        let pack = encode_text_pack(&[(7, omsg(7, 100))], TextStorage::Verbatim).unwrap();
        let mut damaged = pack.clone();
        damaged[4 + 2..4 + 4].copy_from_slice(&3000u16.to_le_bytes());
        assert_eq!(text_index::find(&damaged, 7), None, "an entry that leaves the pack");
        let mut damaged = pack.clone();
        damaged[..2].copy_from_slice(&300u16.to_le_bytes());
        assert_eq!(text_index::find(&damaged, 8), None, "a count past the end");
        assert_eq!(text_index::find(&pack[..3], 7), None);
        assert!(omsg_text_id(b"OMSX\0\0\0\0").is_err());
    }

    /// An OMSG-shaped message with text that repeats, runs and does not: what the LZSS parse meets in the real ones.
    fn wordy(id: u16, len: usize) -> Vec<u8> {
        let mut bytes = omsg(id, 8);
        let mut seed = u32::from(id).wrapping_mul(2_654_435_761);
        while bytes.len() < len {
            seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            match seed >> 29 {
                0 => bytes.extend_from_slice(b"Hey, Link! "),
                1 => bytes.extend(core::iter::repeat(b'z').take((seed >> 8) as usize % 90)),
                2 => bytes.extend_from_slice(b"the Great Deku Tree"),
                _ => bytes.push((seed >> 16) as u8),
            }
        }
        bytes.truncate(len);
        bytes
    }

    #[test]
    fn an_lzss_text_pack_decodes_every_message_and_nothing_else() {
        let messages: Vec<(u16, Vec<u8>)> = [(0x345, 307), (0x00a4, 479), (0x340, 1498), (0x102F, 757), (0x31F, 61), (0x0001, 9), (0x7, 2600)]
            .into_iter()
            .map(|(id, len)| (id, wordy(id, len)))
            .collect();
        let pack = encode_text_pack(&messages, TextStorage::Lzss).unwrap();
        let raw: usize = messages.iter().map(|(_, bytes)| bytes.len()).sum();
        assert!(pack.len() < raw, "{} bytes packed from {raw}", pack.len());
        assert_eq!(text_index::buffer_bytes(&pack), Some(2600));
        let mut buffer = vec![0u8; 2600];
        for (id, bytes) in &messages {
            assert_eq!(text_index::read(&pack, *id, &mut buffer).map(|b| b.to_vec()), Some(bytes.clone()), "{id:#x}");
        }
        for missing in [0u16, 0x2, 0x344, 0x346, 0xFFFF] {
            assert_eq!(text_index::read(&pack, missing, &mut buffer), None);
        }
        assert_eq!(text_index::find(&pack, 0x345), None, "a compressed pack is not read verbatim");
        assert_eq!(text_index::read(&pack, 0x7, &mut buffer[..2599]), None, "a buffer too short");
    }

    #[test]
    fn lzss_refuses_damaged_streams() {
        let bytes = wordy(9, 700);
        let stream = lzss(&bytes);
        let mut out = vec![0u8; bytes.len()];
        assert_eq!(text_index::inflate(&stream, &mut out), Some(()));
        assert_eq!(out, bytes);
        assert_eq!(text_index::inflate(&stream[..stream.len() - 1], &mut out), None, "a stream that ends early");
        // A first item that is a match reaches before the output.
        assert_eq!(text_index::inflate(&[1, 0, 0], &mut [0u8; 4]), None);
        // A match that runs past the end of the output.
        assert_eq!(text_index::inflate(&[2, b'a', 0x00, 0xfc], &mut [0u8; 8]), None);
        // An overlapping copy repeats what it writes.
        let mut run = [0u8; 6];
        assert_eq!(text_index::inflate(&[2, b'a', 0x00, 0x0c], &mut run), Some(()));
        assert_eq!(&run, b"aaaaaa");
    }

    /// A two-texture SKM (no limbs, no clips): texture 0 8x8 4-bit with 16 colours, texture 1 8x8 4-bit with 4 colours whose one
    /// alternate a SWAP trailer (version 1) carries.
    fn texel_skm(seed: u8) -> Vec<u8> {
        let mut b = b"SKM\x01".to_vec();
        b.extend_from_slice(&[0, 0, 2, 0]);
        b.extend_from_slice(&[20, 0, 0, 0, 20, 0, 0, 0, 20, 0, 0, 0]);
        for (colors, offset) in [(16u8, 0u32), (4, 64)] {
            b.extend_from_slice(&[8, 0, 8, 0, 0, colors, 0, 0]);
            b.extend_from_slice(&offset.to_le_bytes());
        }
        b.extend((0..64).map(|i| seed.wrapping_add(i)));
        b.extend((0..40).map(|i| seed ^ i));
        let records = b.len() as u32;
        b.extend_from_slice(&[1, 0, 1, 0]);
        b.extend_from_slice(&(records + 8).to_le_bytes());
        b.extend_from_slice(&[32, 0, 0, 0, 4, 0, 0, 0]);
        b.extend((0..40).map(|i| seed.wrapping_mul(3) ^ i));
        b.extend_from_slice(&records.to_le_bytes());
        b.extend_from_slice(&[1, 0, 1, 0]);
        b.extend_from_slice(b"SWAP");
        b
    }

    #[test]
    fn equipment_preserves_swaps_and_rejects_broken_banks() {
        let model = texel_skm(9);
        let mut bank = b"DSB1".to_vec();
        bank.extend((model.len() as u32).to_le_bytes().repeat(3));
        bank.extend(model.repeat(3));
        let mut tail = vec![0; 8];
        let stripped = strip_bank(&bank, b"DSB1", &mut tail).unwrap();
        let mut at = 16;
        for i in 1..=3 {
            let len = le32(&stripped, 4*i);
            assert_eq!(len, model.len()-32);
            assert_eq!(skm_texels(&stripped[at..at+len], &tail).unwrap(), skm_texels(&model, &[]).unwrap());
            at += len;
        }
        assert_eq!(at, stripped.len());
        assert_eq!(tail.len(), 8+3*32);
        assert!(strip_bank(&bank, b"SLB1", &mut vec![]).is_err());
        assert!(strip_bank(&bank[..bank.len()-1], b"DSB1", &mut vec![]).is_err());
        bank.push(0);
        assert!(strip_bank(&bank, b"DSB1", &mut vec![]).is_err());
    }

    /// A v4 model: header, no mesh, a table at 20 of three textures (8, 12 and 4 bytes), then the blobs in table order.
    fn three_blob_prm() -> Vec<u8> {
        let mut b = b"PRM\x04".to_vec();
        b.extend_from_slice(&[0, 0, 0, 0, 0, 0, 3, 0, 20, 0, 0, 0, 20, 0, 0, 0]);
        for (offset, len) in [(0u32, 8u32), (8, 12), (20, 4)] {
            b.extend_from_slice(&offset.to_le_bytes());
            b.extend_from_slice(&len.to_le_bytes());
            b.extend_from_slice(&[255, 255, 255, 0]);
        }
        b.extend((0..24).map(|i| 100 + i as u8));
        b
    }

    #[test]
    fn kept_blobs_come_first_and_every_texture_reads_back() {
        let prm = three_blob_prm();
        let (out, kept) = keep_blobs_first(&prm, &[1]).unwrap();
        assert_eq!((out.len(), kept), (prm.len(), 56 + 12));
        assert_eq!(&out[56..68], &prm[64..76], "texture 1 first");
        assert_eq!(le32(&out, 20 + 12), 0);
        // Nothing kept: the game keeps what `settled_len` keeps.
        let (out, kept) = keep_blobs_first(&prm, &[]).unwrap();
        assert_eq!((out, kept), (prm.clone(), chunk_bundle::settled_len(&prm)));
        assert!(keep_blobs_first(&prm, &[3]).is_err());
        assert!(keep_blobs_first(&prm, &[1, 1]).is_err());
        let mut trailer = prm.clone();
        trailer.extend_from_slice(b"TANM");
        assert!(keep_blobs_first(&trailer, &[1]).is_err());
    }

    #[test]
    fn a_split_set_reads_as_two_chunks_and_keeps_a_bundle() {
        let (skm, msg, prm) = (texel_skm(3), b"OMSG-text".to_vec(), three_blob_prm());
        let (first, second) = encode_split_set(&[skm.clone(), msg.clone(), prm.clone()], &[2, 0]).unwrap();
        let (part, texels, len) = chunk_bundle::split_head(&first).unwrap();
        assert_eq!(len, 56 + 4 + 8);
        assert_eq!(skm_texels(part, texels).unwrap().0, skm_texels(&skm, &[]).unwrap().0);
        // The game keeps the head up to the tail, then the second chunk's first `len` bytes right after it.
        let kept = texels.as_ptr() as usize - first.as_ptr() as usize;
        let mut resident = first[..kept].to_vec();
        resident.extend_from_slice(&second[..len]);
        let mut view = [None; chunk_bundle::MAX_PARTS];
        assert_eq!(chunk_bundle::parts(&resident, &mut view), Some(3));
        assert_eq!((view[0], view[1]), (Some(part), Some(msg.as_slice())));
        assert_eq!(texels.len(), 32, "texture 0's pixels (texture 1 is the swap target)");
        // The kept textures still read from the kept bytes.
        let token = view[2].unwrap();
        let blob = |b: &[u8], i: usize| { let at = 56 + le32(b, 20 + 12 * i); b[at..at + le32(b, 24 + 12 * i)].to_vec() };
        assert_eq!((blob(token, 2), blob(token, 0)), (blob(&prm, 2), blob(&prm, 0)));
        assert!(encode_split_set(&[prm.clone()], &[]).is_err());
        assert!(chunk_bundle::split_head(&first[..12]).is_none());
    }

    #[test]
    fn a_texel_tail_bundle_ends_with_the_skeletons_pixels() {
        let mut parts = vec![texel_skm(7), b"COL-bytes".to_vec()];
        assert_eq!(texel_tail(&mut parts).unwrap(), 32);
        assert_eq!(parts.len(), 3);
        assert_eq!(skm_texels(&parts[0], &parts[2]).unwrap().0, skm_texels(&texel_skm(7), &[]).unwrap().0);
        assert!(texel_tail(&mut vec![b"COL".to_vec()]).is_err());
    }

    #[test]
    fn settling_moves_each_part_onto_the_kept_end_of_the_one_before() {
        // Three parts in words: a 6 byte message, a model whose 8 texture bytes go, and a part that keeps all 4 bytes.
        let mut model = vec![9u8; 48 + 8];
        model[..4].copy_from_slice(b"PRM\x04");
        model[10..12].copy_from_slice(&2u16.to_le_bytes());
        model[16..20].copy_from_slice(&24u32.to_le_bytes());
        let bundle = encode_bundle(&[b"OMSG-x".to_vec(), model.clone(), b"tail".to_vec()]).unwrap();
        let words: &'static mut [u32] = Box::leak(vec![0u32; bundle.len().div_ceil(4)].into_boxed_slice());
        let bytes: &'static mut [u8] = unsafe { core::slice::from_raw_parts_mut(words.as_mut_ptr().cast(), bundle.len()) };
        bytes.copy_from_slice(&bundle);
        let bytes: &'static [u8] = bytes;
        let mut views = [None; 3];
        assert_eq!(chunk_bundle::parts(bytes, &mut views), Some(3));
        let start = views[0].unwrap().as_ptr() as usize;
        let to = views[1].unwrap().as_ptr() as usize;
        let end = unsafe { chunk_bundle::settle(&mut views[1..], to) };
        assert_eq!(end - start, 8 + 48 + 4);
        assert_eq!(views[1].unwrap(), &model[..48]);
        assert_eq!(views[2].unwrap(), b"tail");
        assert_eq!(views[2].unwrap().as_ptr() as usize, start + 8 + 48);
    }

    #[test]
    fn stripped_texels_read_back_from_the_tail() {
        let skm = texel_skm(9);
        let mut tail = vec![1, 2, 3];
        let out = strip_skm_texels(&skm, &mut tail).unwrap();
        assert_eq!(tail.len(), 4 + 32, "texture 0's pixels after the word-aligned tail");
        assert_eq!(out.len(), skm.len() - 32);
        assert_eq!(le16(&out, 20 + 6), 2, "texture 0 is in the tail at word 1");
        assert_eq!(le16(&out, 32 + 6), 0, "the swap target keeps its pixels");
        let (a, b) = (skm_texels(&skm, &[]).unwrap(), skm_texels(&out, &tail).unwrap());
        assert_eq!(a, b);
        assert!(strip_skm_texels(&out, &mut tail).is_err(), "stripped twice");
        let mut damaged = skm.clone();
        damaged.truncate(damaged.len() - 4);
        assert!(strip_skm_texels(&damaged, &mut Vec::new()).is_err());
    }

    /// [`texel_skm`] with `limbs` limbs (no mesh) and one raw looping clip whose frames are `frames`.
    fn clip_skm(limbs: u8, frames: &[Vec<i16>]) -> Vec<u8> {
        let skm = texel_skm(5);
        let mut b = skm[..20].to_vec();
        b[4] = limbs;
        b[5] = 1;
        for i in 0..limbs {
            b.extend_from_slice(&[0, 0, 0, 0, 0, 0, if i == 0 && limbs > 1 { 1 } else { 0xFF }, 0xFF, 0, 0, 0, 0]);
        }
        let anim = b.len();
        b.extend_from_slice(&(frames.len() as u16).to_le_bytes());
        b.extend_from_slice(&[1, 0, 0, 0, 0, 0]);
        for f in frames {
            assert_eq!(f.len(), 3 * (usize::from(limbs) + 1));
            f.iter().for_each(|v| b.extend_from_slice(&v.to_le_bytes()));
        }
        while b.len() % 4 != 0 {
            b.push(0);
        }
        let shift = b.len() - 20;
        b[8..12].copy_from_slice(&(anim as u32).to_le_bytes());
        b[12..16].copy_from_slice(&(anim as u32).to_le_bytes());
        let tex = b.len() as u32;
        b[16..20].copy_from_slice(&tex.to_le_bytes());
        b.extend_from_slice(&skm[20..]);
        let n = b.len();
        let records = le32(&b, n - 12) + shift;
        b[n - 12..n - 8].copy_from_slice(&(records as u32).to_le_bytes());
        let payload = (le32(&b, records + 4) + shift) as u32;
        b[records + 4..records + 8].copy_from_slice(&payload.to_le_bytes());
        b
    }

    #[test]
    fn borrowed_clips_must_decode_as_the_lenders_on_the_extra_limbs_at_zero() {
        let lender = clip_skm(1, &[vec![1, 2, 3, 4, 5, 6], vec![7, 8, 9, 10, 11, 12]]);
        let borrower = clip_skm(2, &[vec![1, 2, 3, 4, 5, 6, 0, 0, 0], vec![7, 8, 9, 10, 11, 12, 0, 0, 0]]);
        assert_eq!(skm_frame(&borrower, 0, 1), vec![7, 8, 9, 10, 11, 12, 0, 0, 0]);
        let out = borrow_clips(&borrower, &lender).unwrap();
        assert_eq!(out.len(), borrower.len() - 8 - 36);
        assert_eq!((out[5], le32(&out, 12), le32(&out, 16)), (0, le32(&borrower, 12), le32(&borrower, 12)));
        assert_eq!(skm_texels(&out, &[]).unwrap(), skm_texels(&borrower, &[]).unwrap());
        let turned = clip_skm(2, &[vec![1, 2, 3, 4, 5, 6, 0, 1, 0], vec![7, 8, 9, 10, 11, 12, 0, 0, 0]]);
        assert!(borrow_clips(&turned, &lender).is_err(), "an extra limb that turns");
        let other = clip_skm(2, &[vec![1, 2, 3, 4, 5, 6, 0, 0, 0], vec![7, 8, 9, 10, 11, 13, 0, 0, 0]]);
        assert!(borrow_clips(&other, &lender).is_err(), "a frame that differs");
        assert!(borrow_clips(&lender, &borrower).is_err(), "a lender on more limbs");
    }

    #[test]
    fn distinct_ids_both_copy() {
        let dir = scratch("distinct");
        let a = dir.join("a.bin");
        fs::write(&a, b"x").unwrap();
        copy_chunk(&a, &dir.join("room_1.psxc")).unwrap();
        copy_chunk(&a, &dir.join("room_2.psxc")).unwrap();
    }

    #[test]
    fn a_missing_source_is_an_error() {
        let dir = scratch("missing");
        assert!(copy_chunk(&dir.join("nope"), &dir.join("room_3.psxc")).is_err());
    }
}
