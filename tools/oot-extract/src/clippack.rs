//! Packs the animation section of a cooked SKM blob (the encoder for `game/src/clip_pack.rs`, which documents the block format).
//!
//! Only whole blobs are rewritten: every clip whose packed block is smaller than its raw frames becomes `AnimDesc.flags |= 2`, the
//! others stay raw, the texture section moves up by the bytes saved and the absolute offsets after it (the SWAP trailer) follow.
//! The game decodes through `Skm::frame`, so nothing else changes.
#[path = "../../../game/src/clip_pack.rs"]
mod game_decoder;

const HEADER: usize = 28;
const ANIM_DESC: usize = 8;

fn u16_at(b: &[u8], at: usize) -> usize {
    usize::from(u16::from_le_bytes([b[at], b[at + 1]]))
}
fn u32_at(b: &[u8], at: usize) -> usize {
    u32::from_le_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]]) as usize
}
fn put_u32(b: &mut [u8], at: usize, v: usize) {
    b[at..at + 4].copy_from_slice(&u32::try_from(v).expect("offset fits u32").to_le_bytes());
}

/// One clip (`frames` frames of `channels` little-endian s16 values) as a packed block.
pub fn pack_clip(raw: &[u8], channels: usize, frames: usize) -> Vec<u8> {
    assert_eq!(raw.len(), channels * frames * 2);
    let value = |f: usize, c: usize| -> i16 { i16::from_le_bytes([raw[(f * channels + c) * 2], raw[(f * channels + c) * 2 + 1]]) };
    let header = 4 + 2 * channels + ((channels + 3) & !3);
    let mut bases = Vec::with_capacity(channels);
    let mut widths = Vec::with_capacity(channels);
    for c in 0..channels {
        let min = (0..frames).map(|f| value(f, c)).min().expect("a clip has frames");
        let max = (0..frames).map(|f| value(f, c)).max().expect("a clip has frames");
        let span = (i32::from(max) - i32::from(min)) as u32;
        bases.push(min);
        widths.push((32 - span.leading_zeros()) as u8);
    }
    let mut out = vec![0u8; header];
    for (c, base) in bases.iter().enumerate() {
        out[4 + 2 * c..6 + 2 * c].copy_from_slice(&base.to_le_bytes());
        out[4 + 2 * channels + c] = widths[c];
    }
    for c in 0..channels {
        let w = usize::from(widths[c]);
        let mut stream = vec![0u8; (frames * w).div_ceil(8)];
        for f in 0..frames {
            let raw_value = (i32::from(value(f, c)) - i32::from(bases[c])) as u32;
            for bit in 0..w {
                if raw_value >> bit & 1 != 0 {
                    let at = f * w + bit;
                    stream[at >> 3] |= 1 << (at & 7);
                }
            }
        }
        out.extend_from_slice(&stream);
    }
    out.extend_from_slice(&[0; 4]);
    while out.len() % 4 != 0 {
        out.push(0);
    }
    let total = out.len();
    put_u32(&mut out, 0, total);
    out
}

/// The blob with every clip packed that gets smaller. A blob without clips comes back unchanged.
pub fn pack_blob(blob: &[u8]) -> Vec<u8> {
    pack_blob_half(blob, usize::MAX, 0.0, Streams::Own)
}

/// Whether a packed clip may point at an identical channel stream of an earlier clip of the same blob (`game_decoder::SHARED`).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Streams {
    /// Every clip keeps its own streams.
    Own,
    /// Reuse a stream when the reference costs fewer bytes than the original.
    Shared,
    /// Share repeated streams and delta-code unique full-rate channels when smaller.
    Delta,
    /// Delta streams of stored frames with constant zero bases omitted.
    Sparse,
    /// Sparse streams with exact corrections between fourth-frame anchors.
    Predictive,
}

type Counts = std::collections::HashMap<Vec<i16>, usize>;

/// Equal motion shifted by a constant can reuse exactly the same stream.
fn motion(raw: &[u8], channels: usize, c: usize) -> Vec<i16> {
    let first = u16_at(raw, c * 2) as i16;
    raw.chunks_exact(channels * 2).map(|row| (u16_at(row, c * 2) as i16).wrapping_sub(first)).collect()
}

/// Store one absolute sample, then at most three signed changes. Width 0
/// remains the constant-channel marker. A stream must save at least one
/// byte to justify the additional work at playback.
fn delta_stream(raw: &[u8], channels: usize, c: usize, w: u8, counts: &Counts) -> Option<(i16, u8, Vec<u8>)> {
    if w < 3 || counts.get(&motion(raw, channels, c)) != Some(&1) { return None; }
    let values: Vec<i16> = raw.chunks_exact(channels * 2).map(|row| u16_at(row, c * 2) as i16).collect();
    let changes = |v: &[i16]| v[1].wrapping_sub(v[0]);
    let width = values.chunks(4).flat_map(|g| g.windows(2)).map(changes)
        .map(|x| (17 - x.leading_ones().max(x.leading_zeros())) as u8).max()?;
    if width + 1 >= w { return None; }
    // Only group starts are absolute. Drop the largest gap on the u16
    // circle to get their narrowest wrapping base. The existing code byte
    // requires at least two more bits here than in a delta.
    let mut starts: Vec<_> = values.iter().step_by(4).map(|x| *x as u16).collect();
    starts.sort_unstable();
    let mut base = starts[0];
    let mut span = starts[starts.len()-1] - base;
    for x in starts.windows(2) {
        let gap = x[0].wrapping_sub(x[1]);
        if x[0] != x[1] && gap < span { span = gap; base = x[1]; }
    }
    let bits = (16 - span.leading_zeros() as u8).max(width + 2);
    let code = ((bits - 1) << 4) | width;
    let n = game_decoder::stream_bytes(values.len(), code as usize);
    if n >= game_decoder::stream_bytes(values.len(), w as usize) { return None; }
    let mut bytes = vec![0u8; n];
    let mut at = 0;
    let mut put = |x: i16, bits: u8| {
        for k in 0..bits {
            bytes[at >> 3] |= (((x as u16 >> k) & 1) as u8) << (at & 7);
            at += 1;
        }
    };
    for group in values.chunks(4) {
        put(group[0].wrapping_sub(base as i16), bits);
        for x in group.windows(2).map(changes) { put(x, width); }
    }
    Some((base as i16, code, bytes))
}

/// Compare the direct or delta stream to a line between anchors with signed
/// corrections. Both endpoints are stored. A partial last group still uses
/// quarters so the decoder needs no division by a variable frame count.
fn choose_stream(raw: &[u8], channels: usize, c: usize, w: u8, counts: &Counts, predict: bool) -> Option<(i16, u8, Vec<u8>)> {
    let old = delta_stream(raw, channels, c, w, counts);
    let frames = raw.len() / (channels * 2);
    if !predict || frames < 5 || w < 3 || counts.get(&motion(raw, channels, c)) != Some(&1) { return old; }
    let sample = |f| u16_at(raw, (f * channels + c) * 2) as i16;
    let mut anchors: Vec<_> = (0..frames).step_by(4).map(sample).collect();
    if frames % 4 != 1 { anchors.push(sample(frames - 1)); }
    let mut residuals = Vec::new();
    for f in 1..frames - 1 {
        if f % 4 == 0 { continue; }
        let a = anchors[f / 4];
        let b = anchors[f / 4 + 1];
        let step = b.wrapping_sub(a) as i32 * (f as i32 & 3) >> 2;
        residuals.push(sample(f).wrapping_sub(a).wrapping_sub(step as i16));
    }
    let rw = residuals.iter().map(|x| (17 - x.leading_ones().max(x.leading_zeros())) as u8).max().unwrap();
    if rw + 1 >= w { return old; }
    let mut sorted: Vec<_> = anchors.iter().map(|x| *x as u16).collect();
    sorted.sort_unstable();
    let mut base = sorted[0];
    let mut span = sorted[sorted.len() - 1] - base;
    for pair in sorted.windows(2) {
        let gap = pair[0].wrapping_sub(pair[1]);
        if gap != 0 && gap < span { span = gap; base = pair[1]; }
    }
    let aw = (16 - span.leading_zeros() as u8).max(rw + 2);
    let code = (rw << 4) | (aw - 1);
    let size = game_decoder::stream_bytes(frames, code as usize);
    if size >= old.as_ref().map_or((frames * w as usize).div_ceil(8), |s| s.2.len()) { return old; }
    let mut bytes = vec![0; size];
    let mut at = 0;
    for (x, bits) in anchors.into_iter().map(|x| (x.wrapping_sub(base as i16), aw))
        .chain(residuals.into_iter().map(|x| (x, rw))) {
        for k in 0..bits {
            bytes[at >> 3] |= (((x as u16 >> k) & 1) as u8) << (at & 7);
            at += 1;
        }
    }
    Some((base as i16, code, bytes))
}

/// `block` (a packed block at section offset `block_at`) with every stream that `seen` already holds moved to the block's shared list
/// (`game_decoder::SHARED_LIST`), and whether it has one; the streams it keeps are added to `seen` at their section offsets.
fn share_streams(block: &[u8], channels: usize, stored: usize, block_at: usize, seen: &mut std::collections::HashMap<(u8, Vec<u8>), usize>, delta: Option<(&[u8], &Counts)>, streams: Streams) -> (Vec<u8>, bool) {
    let header = game_decoder::header_bytes(channels);
    // Compact before computing shared offsets. Zero-width shared placeholders
    // are created later and must keep their own (possibly nonzero) base.
    let compact = matches!(streams, Streams::Sparse | Streams::Predictive) && channels == 66 && game_decoder::ZERO_RUNS.iter().all(|&(lo,hi)| {
        (lo..hi).all(|c| block[4+2*channels+c] == 0 && block[4+2*c..6+2*c] == [0,0])
    });
    let layout = if compact { game_decoder::LINK_LAYOUT } else { 0 };
    let stored_n = game_decoder::stored_channels(channels,layout).unwrap();
    let codes = 4 + 2 * stored_n;
    let mut out = vec![0; game_decoder::header_bytes(stored_n)];
    let mut index = vec![0; channels];
    let mut next = 0;
    for c in 0..channels {
        if compact && game_decoder::ZERO_RUNS.iter().any(|&(lo,hi)| (lo..hi).contains(&c)) { continue; }
        index[c] = next;
        out[4+2*next..6+2*next].copy_from_slice(&block[4+2*c..6+2*c]);
        out[codes+next] = block[4+2*channels+c];
        next += 1;
    }
    assert_eq!(next,stored_n);
    let mut at = header;
    let mut shared = Vec::new();
    for c in 0..channels {
        let w = block[4 + 2 * channels + c];
        let len = (stored * usize::from(w)).div_ceil(8);
        let stream = &block[at..at + len];
        at += len;
        if w == 0 {
            continue;
        }
        if let Some((raw, counts)) = delta {
            if let Some((base, code, bytes)) = choose_stream(raw, channels, c, w, counts, streams == Streams::Predictive) {
                out[4+2*index[c]..6+2*index[c]].copy_from_slice(&base.to_le_bytes());
                out[codes + index[c]] = code;
                out.extend(bytes);
                continue;
            }
        }
        let key = (w, stream.to_vec());
        match seen.get(&key) {
            // An entry costs 4 bytes.
            Some(&src) if len > 4 => {
                out[codes + index[c]] = 0;
                shared.push((index[c], w, src));
            }
            _ => {
                seen.entry(key).or_insert(block_at + out.len());
                out.extend_from_slice(stream);
            }
        }
    }
    if !shared.is_empty() {
        out.push(u8::try_from(shared.len()).expect("at most MAX_CHANNELS entries"));
        for (c, w, src) in &shared {
            let back = block_at + out.len() - src;
            assert!(back < 1 << 20, "shared stream too far back");
            out.extend_from_slice(&((*c as u32) | u32::from(*w) << 7 | (back as u32) << 12).to_le_bytes());
        }
    }
    out.extend_from_slice(&[0; 4]);
    while out.len() % 4 != 0 {
        out.push(0);
    }
    let total = out.len();
    assert!(total <= game_decoder::SIZE_MASK); put_u32(&mut out, 0, total | (layout as usize) << 24);
    (out, !shared.is_empty())
}

/// Whether a half-rate clip stores frame `f` (`game_decoder::HALF_RATE`): the even ones, the last and the odd ones `keep` (its keep
/// words' bytes) names.
fn half_keeps(keep: &[u8], frames: usize, f: usize) -> bool {
    f % 2 == 0 || f + 1 == frames || keep.get(f / 16).is_some_and(|b| b >> (f / 2 & 7) & 1 != 0)
}

/// The frames a half-rate clip stores, in order.
fn half_frames(raw: &[u8], channels: usize, frames: usize, keep: &[u8]) -> Vec<u8> {
    let size = channels * 2;
    (0..frames).filter(|&f| half_keeps(keep, frames, f)).flat_map(|f| raw[f * size..(f + 1) * size].to_vec()).collect()
}

/// The skeleton of an SKM blob for [`joints`]: per limb its joint offset, first child and next sibling.
fn limbs(blob: &[u8]) -> Vec<([f64; 3], u8, u8)> {
    (0..usize::from(blob[4])).map(|i| {
        let at = HEADER + i * 12;
        let s = |k: usize| f64::from(i16::from_le_bytes([blob[at + 2 * k], blob[at + 2 * k + 1]]));
        ([s(0), s(1), s(2)], blob[at + 6], blob[at + 7])
    }).collect()
}

/// Every limb's position (model units) in one frame (`frame`: little-endian s16 root translation then Euler triples), by the
/// game's forward kinematics (`Pose::compute`: limb 0 at the root translation, each child at its joint in its parent's frame,
/// rotations `Rz * Ry * Rx`).
fn joints(limbs: &[([f64; 3], u8, u8)], frame: &[u8]) -> Vec<[f64; 3]> {
    let v = |c: usize| i16::from_le_bytes([frame[2 * c], frame[2 * c + 1]]);
    let rot = |l: usize| -> [[f64; 3]; 3] {
        let r = |x: i16| f64::from(x) * core::f64::consts::PI / 32768.0;
        let (x, y, z) = (r(v(3 + 3 * l)), r(v(4 + 3 * l)), r(v(5 + 3 * l)));
        let (sx, cx, sy, cy, sz, cz) = (x.sin(), x.cos(), y.sin(), y.cos(), z.sin(), z.cos());
        [[cz * cy, cz * sy * sx - sz * cx, cz * sy * cx + sz * sx], [sz * cy, sz * sy * sx + cz * cx, sz * sy * cx - cz * sx], [-sy, cy * sx, cy * cx]]
    };
    let mul = |a: &[[f64; 3]; 3], b: &[[f64; 3]; 3]| -> [[f64; 3]; 3] { core::array::from_fn(|i| core::array::from_fn(|j| (0..3).map(|k| a[i][k] * b[k][j]).sum())) };
    let apply = |m: &[[f64; 3]; 3], p: [f64; 3]| -> [f64; 3] { core::array::from_fn(|i| (0..3).map(|k| m[i][k] * p[k]).sum()) };
    let mut pos = vec![[0.0; 3]; limbs.len()];
    // A tree reaches each limb once; a link back to a limb already placed (bad data) is not followed, so the walk always ends.
    let mut placed = vec![false; limbs.len()];
    let mut stack = vec![(0usize, [f64::from(v(0)), f64::from(v(1)), f64::from(v(2))], [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]])];
    while let Some((l, base, parent)) = stack.pop() {
        if l >= limbs.len() || placed[l] { continue; }
        placed[l] = true;
        let (joint, child, sibling) = limbs[l];
        let off = apply(&parent, joint);
        let at = [base[0] + off[0], base[1] + off[1], base[2] + off[2]];
        pos[l] = at;
        let world = mul(&parent, &rot(l));
        if sibling != 0xFF { stack.push((usize::from(sibling), base, parent)); }
        if child != 0xFF { stack.push((usize::from(child), at, world)); }
    }
    pos
}

/// The largest distance (model units) any limb of `limbs` lies from where it should between two frames.
fn joint_error(limbs: &[([f64; 3], u8, u8)], got: &[u8], want: &[u8]) -> f64 {
    let (a, b) = (joints(limbs, got), joints(limbs, want));
    a.iter().zip(b.iter()).map(|(p, q)| (0..3).map(|k| (p[k] - q[k]).abs()).fold(0.0, f64::max)).fold(0.0, f64::max)
}

/// The `keep` words of a half-rate clip as bytes ([`game_decoder::keep_bytes`]; `raw`: its frames, Euler triples already unwrapped):
/// the odd frames whose halfway point turns some joint more than `keep_degrees` away from the original frame's rotation
/// ([`rotation_between`]).
fn half_keep(raw: &[u8], channels: usize, frames: usize, keep_degrees: f64) -> Vec<u8> {
    let v = |b: &[u8], c: usize| i16::from_le_bytes([b[2 * c], b[2 * c + 1]]);
    let mut keep = vec![0u8; game_decoder::keep_bytes(frames)];
    for f in (1..frames.saturating_sub(1)).step_by(2) {
        let got = half_expected(raw, channels, frames, f, &[]);
        let want = &raw[f * channels * 2..(f + 1) * channels * 2];
        let worst = (3..channels).step_by(3).map(|c| rotation_between([v(&got, c), v(&got, c + 1), v(&got, c + 2)], [v(want, c), v(want, c + 1), v(want, c + 2)])).fold(0.0, f64::max);
        if worst > keep_degrees { keep[f / 16] |= 1 << (f / 2 & 7); }
    }
    keep
}

/// The clip with each joint's rotation written as the one of its two Euler triples, `(x, y, z)` or `(x + 0x8000, 0x8000 - y, z + 0x8000)`
/// (the same rotation in either axis order), that lies nearest the previous frame's. The pose is unchanged; the halfway point of two
/// neighbours is then a rotation between them rather than a jump through an unrelated one.
pub fn unwrap_euler(raw: &[u8], channels: usize, frames: usize) -> Vec<u8> {
    let mut v: Vec<i16> = raw.chunks_exact(2).map(|b| i16::from_le_bytes([b[0], b[1]])).collect();
    let far = |a: [i16; 3], b: [i16; 3]| -> i32 { (0..3).map(|i| i32::from(a[i].wrapping_sub(b[i])).abs()).sum() };
    for f in 1..frames {
        for j in (3..channels).step_by(3) {
            let prev = [v[(f - 1) * channels + j], v[(f - 1) * channels + j + 1], v[(f - 1) * channels + j + 2]];
            let at = f * channels + j;
            let t = [v[at], v[at + 1], v[at + 2]];
            let alt = [t[0].wrapping_add(i16::MIN), i16::MIN.wrapping_sub(t[1]), t[2].wrapping_add(i16::MIN)];
            if far(alt, prev) < far(t, prev) {
                v[at..at + 3].copy_from_slice(&alt);
            }
        }
    }
    v.iter().flat_map(|x| x.to_le_bytes()).collect()
}

/// [`pack_blob`], with clips `half_from` and after stored at half the keyframe rate (`game_decoder::HALF_RATE`): always packed, the
/// odd frames rebuilt in play as the halfway point of their neighbours, except those whose halfway point turns a joint more than
/// `keep_degrees` degrees (stored as well: [`half_keep`]).
pub fn pack_blob_half(blob: &[u8], half_from: usize, keep_degrees: f64, streams: Streams) -> Vec<u8> {
    assert!(blob.len() >= HEADER && &blob[0..3] == b"SKM", "not an SKM blob");
    let (num_limbs, num_anims) = (usize::from(blob[4]), usize::from(blob[5]));
    let (anim_start, tex_start) = (u32_at(blob, 12), u32_at(blob, 16));
    assert!(HEADER <= anim_start && anim_start <= tex_start && tex_start <= blob.len());
    let channels = (num_limbs + 1) * 3;
    let data = anim_start + num_anims * ANIM_DESC;
    let mut previous_delta_block = false;
    let mut descs = Vec::with_capacity(num_anims * ANIM_DESC);
    let mut section = Vec::new();
    let mut seen = std::collections::HashMap::new();
    let mut counts = Counts::new();
    let delta = matches!(streams, Streams::Delta | Streams::Sparse | Streams::Predictive);
    // Use the same kept frames for counting, packing and delta selection.
    // A half-rate block still starts with its unmodified keep mask.
    let mut halves = vec![None; num_anims];
    for (i, slot) in halves.iter_mut().enumerate().skip(half_from) {
        let d = anim_start + i * ANIM_DESC;
        let frames = u16_at(blob, d);
        if frames <= 2 { continue; }
        let from = data + u32_at(blob, d + 4);
        let unwrapped = unwrap_euler(&blob[from..from + frames * channels * 2], channels, frames);
        let keep = half_keep(&unwrapped, channels, frames, keep_degrees);
        let stored = half_frames(&unwrapped, channels, frames, &keep);
        *slot = Some((keep, stored));
    }
    if delta {
        for (i, half) in halves.iter().enumerate() {
            let d = anim_start + i * ANIM_DESC;
            let frames = u16_at(blob, d);
            if frames == 0 { continue; }
            let from = data + u32_at(blob, d + 4);
            let raw = &blob[from..from + frames * channels * 2];
            let raw = half.as_ref().map_or(raw, |(_, kept)| kept.as_slice());
            for c in 0..channels { *counts.entry(motion(raw, channels, c)).or_default() += 1; }
        }
    }
    for i in 0..num_anims {
        let d = anim_start + i * ANIM_DESC;
        let frames = u16_at(blob, d);
        let flags = blob[d + 2];
        assert_eq!(flags & 2, 0, "clip {i} is already packed");
        let from = data + u32_at(blob, d + 4);
        let raw = &blob[from..from + frames * channels * 2];
        let half = halves[i].is_some();
        let raw = halves[i].as_ref().map_or(raw, |(_, kept)| kept.as_slice());
        let packed = if let Some((keep, _)) = &halves[i] {
            let mut block = keep.clone();
            block.extend(pack_clip(raw, channels, game_decoder::half_stored(keep, frames)));
            block
        } else if frames == 0 { Vec::new() } else { pack_clip(raw, channels, frames) }; // an empty slot (a bank without some clips) stays raw
        let (bytes, flags) = if half { (packed.as_slice(), flags | 2 | game_decoder::HALF_RATE) }
            else if frames > 0 && packed.len() < raw.len() { (packed.as_slice(), flags | 2) } else { (raw, flags) };
        // Every packed block includes a readable trailing word. Its contents
        // are masked out by both decoders. In delta banks let the next
        // packed block back those four bytes too. Never use
        // the last block's word or cross a raw clip or an empty slot.
        let delta_block = delta && flags & 2 != 0;
        if previous_delta_block && delta_block {
            assert!(section.ends_with(&[0; 4]));
            section.truncate(section.len() - 4);
        }
        previous_delta_block = delta_block;
        let shared;
        let (bytes, flags) = if streams != Streams::Own && flags & 2 != 0 {
            let keep = if half { game_decoder::keep_bytes(frames) } else { 0 };
            let stored = if half { game_decoder::half_stored(&bytes[..keep], frames) } else { frames };
            let mut b = bytes[..keep].to_vec();
            let (block, listed) = share_streams(&bytes[keep..], channels, stored, section.len() + keep, &mut seen, delta_block.then_some((raw, &counts)), streams);
            b.extend(block);
            shared = b;
            (shared.as_slice(), if listed { flags | game_decoder::SHARED_LIST } else { flags })
        } else { (bytes, flags) };
        let mut desc = [0u8; ANIM_DESC];
        desc[0..2].copy_from_slice(&(frames as u16).to_le_bytes());
        desc[2] = flags;
        desc[4..8].copy_from_slice(&(section.len() as u32).to_le_bytes());
        descs.extend_from_slice(&desc);
        section.extend_from_slice(bytes);
    }
    while section.len() % 4 != 0 {
        section.push(0);
    }
    let new_tex = data + section.len();
    let mut out = blob[..anim_start].to_vec();
    out.extend_from_slice(&descs);
    out.extend_from_slice(&section);
    out.extend_from_slice(&blob[tex_start..]);
    put_u32(&mut out, 16, new_tex);
    // The SWAP trailer's offsets are absolute: records at len-12, and each record's payload offset at +4.
    let len = out.len();
    if len >= 12 && &out[len - 4..] == b"SWAP" {
        let moved = |old: usize| old - tex_start + new_tex;
        let records = moved(u32_at(&out, len - 12));
        put_u32(&mut out, len - 12, records);
        let count = u16_at(&out, len - 8);
        for i in 0..count {
            let r = records + i * 8;
            let payload = moved(u32_at(&out, r + 4));
            put_u32(&mut out, r + 4, payload);
        }
    }
    out
}

/// Frame `f` of a half-rate clip as the game must rebuild it from `raw` (little-endian s16 bytes): the raw frame when it is stored,
/// else the halfway point of its neighbours.
fn half_expected(raw: &[u8], channels: usize, frames: usize, f: usize, keep: &[u8]) -> Vec<u8> {
    let v = |f: usize, c: usize| i16::from_le_bytes([raw[(f * channels + c) * 2], raw[(f * channels + c) * 2 + 1]]);
    let between = !half_keeps(keep, frames, f);
    (0..channels).flat_map(|c| {
        let x = if between { let a = v(f - 1, c); a.wrapping_add(v(f + 1, c).wrapping_sub(a) / 2) } else { v(f, c) };
        x.to_le_bytes()
    }).collect()
}

/// How far each half-rate clip's rebuilt frames are from the original ones: `(clip, frames, stored frames, largest joint error,
/// mean joint error over the rebuilt frames, largest limb displacement)`, the joint error being the angle (degrees) of the rotation
/// between the original joint rotation and the rebuilt one, the displacement in model units ([`joint_error`]).
pub fn half_rate_errors(raw: &[u8], packed: &[u8]) -> Vec<(usize, usize, usize, f64, f64, f64)> {
    let skeleton = limbs(raw);
    let channels = (usize::from(raw[4]) + 1) * 3;
    let num_anims = usize::from(raw[5]);
    let (ra, pa) = (u32_at(raw, 12), u32_at(packed, 12));
    let rd = ra + num_anims * ANIM_DESC;
    let mut out = Vec::new();
    for i in 0..num_anims {
        if packed[pa + i * ANIM_DESC + 2] & game_decoder::HALF_RATE == 0 { continue; }
        let r = ra + i * ANIM_DESC;
        let frames = u16_at(raw, r);
        let at = pa + num_anims * ANIM_DESC + u32_at(packed, pa + i * ANIM_DESC + 4);
        let keep = &packed[at..at + game_decoder::keep_bytes(frames)];
        let from = rd + u32_at(raw, r + 4);
        let clip = &raw[from..from + frames * channels * 2];
        let rebuilt = unwrap_euler(clip, channels, frames);
        let v = |b: &[u8], c: usize| i16::from_le_bytes([b[2 * c], b[2 * c + 1]]);
        let (mut worst, mut sum, mut n, mut moved) = (0f64, 0f64, 0usize, 0f64);
        for f in (1..frames).step_by(2) {
            let got = half_expected(&rebuilt, channels, frames, f, keep);
            let want = &clip[f * channels * 2..(f + 1) * channels * 2];
            moved = moved.max(joint_error(&skeleton, &got, want));
            for c in (3..channels).step_by(3) {
                let e = rotation_between([v(&got, c), v(&got, c + 1), v(&got, c + 2)], [v(want, c), v(want, c + 1), v(want, c + 2)]);
                worst = worst.max(e);
                sum += e;
                n += 1;
            }
        }
        out.push((i, frames, game_decoder::half_stored(keep, frames), worst, if n == 0 { 0.0 } else { sum / n as f64 }, moved));
    }
    out
}

/// Degrees between the rotations of two Euler triples (s16 binary angles, `Rz * Ry * Rx`).
fn rotation_between(a: [i16; 3], b: [i16; 3]) -> f64 {
    fn m(t: [i16; 3]) -> [[f64; 3]; 3] {
        let r = |x: i16| f64::from(x) * core::f64::consts::PI / 32768.0;
        let (sx, cx, sy, cy, sz, cz) = (r(t[0]).sin(), r(t[0]).cos(), r(t[1]).sin(), r(t[1]).cos(), r(t[2]).sin(), r(t[2]).cos());
        [[cz * cy, cz * sy * sx - sz * cx, cz * sy * cx + sz * sx], [sz * cy, sz * sy * sx + cz * cx, sz * sy * cx - cz * sx], [-sy, cy * sx, cy * cx]]
    }
    let (p, q) = (m(a), m(b));
    let trace: f64 = (0..3).map(|i| (0..3).map(|k| p[k][i] * q[k][i]).sum::<f64>()).sum();
    ((trace - 1.0) / 2.0).clamp(-1.0, 1.0).acos().to_degrees()
}

/// Every frame of every clip of `packed` equals the frame of `raw` it came from, decoded by the game's own decoder (a half-rate
/// clip: the frame `half_expected` rebuilds). Returns the number of frames compared.
#[cfg(test)]
pub fn frames_equal(raw: &[u8], packed: &[u8]) -> usize {
    compare(raw, packed).unwrap_or_else(|e| panic!("{e}"))
}

/// The same check for the cook (`--clip-check`): an error names the first clip and frame that differ.
pub fn compare(raw: &[u8], packed: &[u8]) -> Result<usize, String> {
    let channels = (usize::from(raw[4]) + 1) * 3;
    let num_anims = usize::from(raw[5]);
    if packed[4] != raw[4] || packed[5] != raw[5] {
        return Err("limb or clip counts differ".into());
    }
    let (ra, pa) = (u32_at(raw, 12), u32_at(packed, 12));
    let (rd, pd) = (ra + num_anims * ANIM_DESC, pa + num_anims * ANIM_DESC);
    let mut compared = 0;
    let mut out = [0i16; game_decoder::MAX_CHANNELS];
    for i in 0..num_anims {
        let (r, p) = (ra + i * ANIM_DESC, pa + i * ANIM_DESC);
        let frames = u16_at(raw, r);
        if u16_at(packed, p) != frames {
            return Err(format!("clip {i}: frame counts differ"));
        }
        let from = rd + u32_at(raw, r + 4);
        let at = pd + u32_at(packed, p + 4);
        let is_packed = packed[p + 2] & 2 != 0;
        let half = packed[p + 2] & game_decoder::HALF_RATE != 0;
        let listed = packed[p + 2] & game_decoder::SHARED_LIST != 0;
        let keep_len = if half { game_decoder::keep_bytes(frames) } else { 0 };
        let keep = &packed[at..at + keep_len];
        let at = at + keep_len;
        let block_len = if is_packed { u32_at(packed, at) & game_decoder::SIZE_MASK } else { frames * channels * 2 };
        let block = &packed[at..at + block_len];
        if is_packed && !game_decoder::valid(packed, at, channels, if half { game_decoder::half_stored(keep, frames) } else { frames }, listed) {
            return Err(format!("clip {i}: invalid packed block"));
        }
        let raw_clip = if half { unwrap_euler(&raw[from..from + frames * channels * 2], channels, frames) } else { Vec::new() };
        for f in 0..frames {
            let interpolated;
            let want = if half { interpolated = half_expected(&raw_clip, channels, frames, f, keep); interpolated.as_slice() }
                else { &raw[from + f * channels * 2..from + (f + 1) * channels * 2] };
            if is_packed {
                if half { game_decoder::decode_half(packed, at - keep_len, channels, frames, f, listed, &mut out) } else { game_decoder::decode(packed, at, channels, frames, f, listed, &mut out) }
                for c in 0..channels {
                    let v = i16::from_le_bytes([want[2 * c], want[2 * c + 1]]);
                    if out[c] != v {
                        return Err(format!("clip {i} frame {f} channel {c}: packed {} raw {v}", out[c]));
                    }
                }
            } else if &block[f * channels * 2..(f + 1) * channels * 2] != want {
                return Err(format!("clip {i} frame {f}: kept raw but differs"));
            }
            compared += 1;
        }
    }
    Ok(compared)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_limb_that_links_back_ends_the_joint_walk() {
        // Limb 0 is its own child and limb 1 its own sibling: bad data must not loop the walk.
        let limbs = [([0.0, 0.0, 0.0], 0u8, 1u8), ([10.0, 0.0, 0.0], 0xFF, 1)];
        let frame = [0u8; 2 * 9];
        assert_eq!(joints(&limbs, &frame).len(), 2);
    }

    /// A tiny SKM-shaped blob: header, 2 limbs, no mesh, the given clips, an empty texture section.
    fn blob(clips: &[Vec<Vec<i16>>]) -> Vec<u8> {
        let limbs = clips[0][0].len()/3 - 1;
        let channels = (limbs + 1) * 3;
        let mut b = vec![0u8; HEADER + limbs * 12];
        b[0..4].copy_from_slice(b"SKM\x05");
        b[4] = limbs as u8;
        b[5] = clips.len() as u8;
        // A chain of limbs (each the child of the one before, no siblings): zeroed links would make limb 0 its own child.
        for l in 0..limbs {
            let at = HEADER + l * 12;
            b[at + 6] = if l + 1 < limbs { (l + 1) as u8 } else { 0xFF };
            b[at + 7] = 0xFF;
        }
        let anim_start = b.len();
        put_u32(&mut b, 8, anim_start);
        put_u32(&mut b, 12, anim_start);
        let mut data = Vec::new();
        let mut descs = Vec::new();
        for clip in clips {
            descs.extend_from_slice(&(clip.len() as u16).to_le_bytes());
            descs.extend_from_slice(&[1, 0]);
            descs.extend_from_slice(&(data.len() as u32).to_le_bytes());
            for frame in clip {
                assert_eq!(frame.len(), channels);
                for v in frame {
                    data.extend_from_slice(&v.to_le_bytes());
                }
            }
        }
        b.extend_from_slice(&descs);
        b.extend_from_slice(&data);
        let tex = b.len();
        put_u32(&mut b, 16, tex);
        b
    }

    #[test]
    fn packing_is_lossless_for_every_width() {
        let mut state = 0x1234_5678u32;
        let mut rnd = move || {
            state = state.wrapping_mul(1664525).wrapping_add(1013904223);
            (state >> 8) as i32
        };
        let mut clips = Vec::new();
        for width in [0u32, 1, 2, 5, 8, 11, 15, 16] {
            let clip: Vec<Vec<i16>> = (0..9)
                .map(|_| (0..9).map(|c| if c % 3 == 0 && width == 16 { if rnd() & 1 == 0 { i16::MIN } else { i16::MAX } } else { ((rnd() as u32 & ((1u32 << width) - 1)) as i32 - (1i32 << width) / 2) as i16 }).collect())
                .collect();
            clips.push(clip);
        }
        // One frame, and an angle clip crossing the s16 wrap.
        clips.push(vec![vec![5, -5, 7, 100, -100, 32767, -32768, 0, 1]]);
        clips.push((0..4).map(|f| vec![0, 0, 0, 32760i16.wrapping_add(f * 4), (-32760i16).wrapping_sub(f * 4), 1, 2, 3, 4]).collect());
        let raw = blob(&clips);
        let packed = pack_blob(&raw);
        let n = frames_equal(&raw, &packed);
        assert_eq!(n, clips.iter().map(Vec::len).sum::<usize>());
        assert!(packed.len() < raw.len());
        // The texture section starts where the header says and nothing is left over.
        assert_eq!(u32_at(&packed, 16), packed.len());
    }

    #[test]
    fn a_clip_that_does_not_shrink_stays_raw() {
        let clip: Vec<Vec<i16>> = (0..2).map(|f| (0..9).map(|c| if f == 0 { i16::MIN } else { i16::MAX - c }).collect()).collect();
        let raw = blob(&[clip]);
        let packed = pack_blob(&raw);
        assert_eq!(packed[anim_flags(&packed)] & 2, 0);
        frames_equal(&raw, &packed);
    }

    #[test]
    fn half_rate_clips_keep_the_even_frames_and_halve_the_odd_ones() {
        for frames in [3usize, 6, 7, 20, 64, 65, 130, 184] {
            let clip: Vec<Vec<i16>> = (0..frames).map(|f| (0..9).map(|c| if c == 4 { (32000 + f as i32 * 300) as i16 } else { (f * f * 7 + c * 3) as i16 }).collect()).collect();
            let raw = blob(&[clip.clone(), clip.clone()]);
            let packed = pack_blob_half(&raw, 1, 1e9, Streams::Own);
            assert_eq!(packed[anim_flags(&packed)] & game_decoder::HALF_RATE, 0);
            assert_eq!(packed[anim_flags(&packed) + ANIM_DESC] & 6, 6);
            assert_eq!(frames_equal(&raw, &packed), 2 * frames);
            let errors = half_rate_errors(&raw, &packed);
            assert_eq!(errors.len(), 1);
            assert_eq!((errors[0].1, errors[0].2), (frames, (frames + 2) / 2));
            // A frame whose halfway point is off by more than the limit is stored as well, and then decodes exactly.
            let tight = pack_blob_half(&raw, 1, 0.01, Streams::Own);
            assert_eq!(frames_equal(&raw, &tight), 2 * frames);
            let all = half_rate_errors(&raw, &tight);
            assert!(all[0].2 == frames && all[0].3 < 1e-3, "{:?}", all[0]);
            // f*f*7: the second difference is 14, so an odd frame is off by 7 units (0.04 degrees) on one axis at most.
            assert!(errors[0].3 > 0.0 && errors[0].3 < 0.2, "{}", errors[0].3);
        }
    }

    #[test]
    fn the_other_euler_triple_is_the_same_rotation() {
        let t = [1234i16, -20000, 30000];
        let alt = [t[0].wrapping_add(i16::MIN), i16::MIN.wrapping_sub(t[1]), t[2].wrapping_add(i16::MIN)];
        assert!(rotation_between(t, alt) < 1e-6);
        assert!((rotation_between([0, 0, 0], [0, 0, 16384]) - 90.0).abs() < 1e-9);
    }

    fn anim_flags(b: &[u8]) -> usize {
        u32_at(b, 12) + 2
    }
    #[test]
    fn omit_only_constant_zero_bases_and_preserve_shared_stream_offsets() {
        for n in 25..34 {
            let clip: Vec<_> = (0..n).map(|i| {
                let x = i as i16 * 47;
                let mut a: Vec<_> = (0..66).map(|j| x + j).collect();
                for (lo,hi) in game_decoder::ZERO_RUNS { a[lo..hi].fill(0); }
                a
            }).collect();
            let raw = blob(&[clip.clone(), clip]);
            let compact = pack_blob_half(&raw, usize::MAX, 0.0, Streams::Sparse);
            let mixed = pack_blob_half(&raw, 1, 2.0, Streams::Sparse);
            assert_eq!(frames_equal(&raw, &mixed), 2 * n);
            let dense = pack_blob_half(&raw, usize::MAX, 0.0, Streams::Delta);
            assert!(compact.len() < dense.len());
            assert_eq!(frames_equal(&raw, &compact), 2 * n);
            assert_eq!(frames_equal(&raw, &dense), 2 * n);
            let first = u32_at(&compact, 12) + ANIM_DESC * 2;
            assert_eq!(compact[first + 3], game_decoder::LINK_LAYOUT);
            let mut bad = compact.clone();
            for code in [0, 2, 4, 10, 255] {
                bad[first + 3] = code;
                assert!(compare(&raw, &bad).is_err());
            }
            let mut active = raw.clone();
            active[first + 9 * 2] = 1;
            let fallback = pack_blob_half(&active, usize::MAX, 0.0, Streams::Sparse);
            assert_eq!(fallback[first + 3], 0);
            assert_eq!(frames_equal(&active, &fallback), 2*n);
        }
    }


    #[test]
    fn corrected_anchors_preserve_wrap_and_every_partial_group() {
        for n in 16..=23 {
            let frames: Vec<Vec<i16>> = (0..n).map(|i| {
                let v = 32750i16.wrapping_add(i as i16 * 136 + (i % 2) as i16);
                vec![v, v.wrapping_neg(), 0, 0, 0, 0, 0, 0, 0]
            }).collect();
            let raw = blob(&[frames]);
            let packed = pack_blob_half(&raw, usize::MAX, 0., Streams::Predictive);
            assert_eq!(frames_equal(&raw,&packed), n);
            let at = u32_at(&packed, 12) + ANIM_DESC;
            let w = packed[at + 4 + 2 * 9];
            assert!(w > 16 && (w & 15) > (w >> 4));
            assert!(!game_decoder::valid(&packed[..packed.len()-1], at, 9, n, false));
        }
    }

    #[test]
    fn independently_addressed_delta_groups_preserve_wrapping_and_partial_tails() {
        for n in 16..=23 {
            let frames: Vec<Vec<i16>> = (0..n).map(|i| {
                let a = (32763i16).wrapping_add(i as i16);
                let b = (i as i16 * 57).wrapping_sub(1444);
                vec![a, b, b + 3, -b, 0, 1, 100, 1, (i % 2) as i16]
            }).collect();
            let raw = blob(&[frames]);
            let old = pack_blob_half(&raw, usize::MAX, 0.0, Streams::Shared);
            let packed = pack_blob_half(&raw, usize::MAX, 0.0, Streams::Delta);
            assert!(packed.len() < old.len());
            assert_eq!(frames_equal(&raw, &packed), n);
            let at = u32_at(&packed, 12) + ANIM_DESC;
            assert!(packed[at + 4 + 2 * 9] > 16);
            assert_ne!(packed[anim_flags(&packed)] & game_decoder::SHARED_LIST, 0);
            for bad in [17, 32, 34, 255] {
                let mut bytes = packed.clone();
                bytes[at + 4 + 2 * 9] = bad;
                assert!(!game_decoder::valid(&bytes, at, 9, n, true));
            }
        }
    }

    #[test]
    fn adjacent_delta_clips_share_a_readable_word_and_stay_independently_decodable() {
        let clips: Vec<_> = [35, 33, 25].into_iter().enumerate().map(|(index, n)| {
            (0..n).map(|f| {
                let a = 32760i16.wrapping_add(f as i16 * (index as i16 + 1));
                let b = (f as i16 * 117).wrapping_sub(1310);
                vec![a, b, b + 8, 0, 1, (f % 2) as i16, 0, 3, a.wrapping_neg()]
            }).collect()
        }).collect();
        let raw = blob(&clips);
        let packed = pack_blob_half(&raw, usize::MAX, 0.0, Streams::Delta);
        assert_eq!(frames_equal(&raw, &packed), 93);
        let table = u32_at(&packed, 12);
        let start = |i| table + clips.len() * ANIM_DESC + u32_at(&packed, table + i * ANIM_DESC + 4);
        for i in 0..clips.len() {
            let at = start(i);
            let end = at + u32_at(&packed, at);
            let shared = packed[table + i * ANIM_DESC + 2] & game_decoder::SHARED_LIST != 0;
            assert!(game_decoder::valid(&packed, at, 9, clips[i].len(), shared));
            assert!(!game_decoder::valid(&packed[..end-1], at, 9, clips[i].len(), shared));
            if i + 1 < clips.len() {
                assert_eq!(end - 4, start(i + 1));
                assert_ne!(u32_at(&packed, end - 4), 0);
            } else {
                assert_eq!(u32_at(&packed, end - 4), 0);
            }
        }
    }

    #[test]
    fn corrupt_blocks_are_rejected() {
        let clip: Vec<Vec<i16>> = (0..6).map(|f| (0..9).map(|c| (f * c) as i16).collect()).collect();
        let packed = pack_blob(&blob(&[clip]));
        let at = u32_at(&packed, 12) + ANIM_DESC;
        let block = packed[at..].to_vec();
        let total = u32_at(&block, 0);
        let block = &block[..total];
        assert!(game_decoder::valid(block, 0, 9, 6, false));
        assert!(!game_decoder::valid(&block[..total - 4], 0, 9, 6, false));
        assert!(!game_decoder::valid(block, 0, 9, 7, false));
        let mut wide = block.to_vec();
        wide[4 + 18] = 17;
        assert!(!game_decoder::valid(&wide, 0, 9, 6, false));
        // A block without a list read as one: its guard bytes are a zero count.
        assert!(!game_decoder::valid(block, 0, 9, 6, true));
    }

    #[test]
    fn shared_streams_decode_like_their_own() {
        let a: Vec<Vec<i16>> = (0..12).map(|f| (0..9).map(|c| (f * 37 + c * 11) as i16 * if c % 2 == 0 { 1 } else { -3 }).collect()).collect();
        // The same motion on other channels, a different root, and a half-rate copy.
        let b: Vec<Vec<i16>> = a.iter().map(|fr| { let mut v = fr.clone(); v[0] = 7; v[1] = v[1].wrapping_add(500); v }).collect();
        let raw = blob(&[a.clone(), b, a.clone(), a]);
        let own = pack_blob_half(&raw, 3, 1e9, Streams::Own);
        let shared = pack_blob_half(&raw, 3, 1e9, Streams::Shared);
        assert!(shared.len() < own.len(), "{} {}", shared.len(), own.len());
        assert_eq!(frames_equal(&raw, &shared), 4 * 12);
        assert_eq!(frames_equal(&raw, &own), 4 * 12);
    }
}
