use super::text_index;

/// `bytes` as the LZSS stream `text_index::inflate` reads: the parse with the fewest bits (a literal costs 9, a match 17), found
/// backwards over every match length the window and token allow.
pub fn lzss(bytes: &[u8]) -> Vec<u8> {
    let window = 1usize << text_index::DISTANCE_BITS;
    let longest = (1usize << (16 - text_index::DISTANCE_BITS)) - 1 + text_index::MIN_MATCH;
    let n = bytes.len();
    // cost[i]: bits to encode bytes[i..]; step[i]: the item that starts there, `(length, distance)`, distance 0 for a literal.
    let mut cost = vec![0usize; n + 1];
    let mut step = vec![(1usize, 0usize); n];
    for i in (0..n).rev() {
        cost[i] = 9 + cost[i + 1];
        for from in i.saturating_sub(window)..i {
            let mut len = 0;
            while i + len < n && len < longest && bytes[from + len] == bytes[i + len] {
                len += 1;
            }
            for take in text_index::MIN_MATCH..=len {
                if 17 + cost[i + take] < cost[i] {
                    cost[i] = 17 + cost[i + take];
                    step[i] = (take, i - from);
                }
            }
        }
    }
    let mut stream = Vec::new();
    let (mut i, mut flag_at, mut items) = (0usize, 0usize, 8u32);
    while i < n {
        if items == 8 {
            flag_at = stream.len();
            stream.push(0);
            items = 0;
        }
        let (len, distance) = step[i];
        if distance == 0 {
            stream.push(bytes[i]);
        } else {
            stream[flag_at] |= 1 << items;
            let token = ((len - text_index::MIN_MATCH) << text_index::DISTANCE_BITS | (distance - 1)) as u16;
            stream.extend_from_slice(&token.to_le_bytes());
        }
        items += 1;
        i += len;
    }
    stream
}
