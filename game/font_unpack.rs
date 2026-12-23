//! One presence mask per eight FNT6 bytes, followed by the nonzero bytes in order.
//! Shared by the build-time round trip and the one-shot frontend upload.
#[inline(always)]
pub fn unpack(mut src: &[u8], dst: &mut [u8]) -> Option<()> {
    if dst.len() % 8 != 0 { return None; }
    for group in dst.chunks_exact_mut(8) {
        let (&mask, rest) = src.split_first()?;
        src = rest;
        for (i, byte) in group.iter_mut().enumerate() {
            *byte = if mask & (1 << i) == 0 {
                0
            } else {
                let (&value, rest) = src.split_first()?;
                src = rest;
                value
            };
        }
    }
    src.is_empty().then_some(())
}
