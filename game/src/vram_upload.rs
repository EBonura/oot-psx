//! Bounded staging for exact indexed texture uploads. Geometry, texture depth,
//! palette ownership and destination allocation are supplied by the caller.
pub const STAGE_BYTES: usize = 128 * 4;

pub fn indexed(
    src: &[u8],
    four_bit: bool,
    width: u16,
    height: u16,
    stored_width: u16,
    stored_height: u16,
    stage: &mut [u8; STAGE_BYTES],
    mut upload: impl FnMut(u16, u16, &[u8]),
) {
    assert!(width > 0 && height > 0);
    assert!(stored_width > 0 && stored_width <= 128 && stored_width % 2 == 0);
    let stride = stored_width as usize;
    let mut row = 0;
    while row < stored_height {
        let rows = (stored_height - row).min(4);
        for y in 0..rows as usize {
            let source_row = ((row as usize + y) % height as usize) * width as usize;
            for x in 0..stride {
                let i = source_row + x % width as usize;
                stage[y * stride + x] = if four_bit {
                    let byte = src.get(i / 2).copied().unwrap_or(0);
                    if i % 2 == 0 {
                        byte & 15
                    } else {
                        byte >> 4
                    }
                } else {
                    src.get(i).copied().unwrap_or(0)
                };
            }
        }
        upload(row, rows, &stage[..rows as usize * stride]);
        row += rows;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_reconstruct_every_supported_indexed_texture() {
        // The independent oracle starts with logical texels, packs only the
        // source, then checks the reconstructed destination and row coverage.
        for width in [1, 2, 4, 8, 16, 32, 64, 128] {
            for height in [1, 2, 4, 8, 16, 32, 64, 128] {
                for four_bit in [false, true] {
                    let logical: Vec<u8> = (0..width * height)
                        .map(|i| {
                            ((i * 37 + i / width * 11 + 7) & if four_bit { 15 } else { 255 }) as u8
                        })
                        .collect();
                    let source = if four_bit {
                        logical
                            .chunks(2)
                            .map(|p| p[0] | p.get(1).copied().unwrap_or(0) << 4)
                            .collect()
                    } else {
                        logical.clone()
                    };
                    let (dw, dh) = (width.max(8), height.max(8));
                    let mut actual = vec![0xff; dw * dh];
                    let mut visited = vec![false; dh];
                    let mut stage = [0xa5; STAGE_BYTES];
                    indexed(
                        &source,
                        four_bit,
                        width as u16,
                        height as u16,
                        dw as u16,
                        dh as u16,
                        &mut stage,
                        |row, rows, bytes| {
                            assert_eq!(bytes.len(), rows as usize * dw);
                            assert!(bytes.len() <= STAGE_BYTES);
                            for y in row as usize..(row + rows) as usize {
                                assert!(!visited[y]);
                                visited[y] = true;
                            }
                            actual[row as usize * dw..(row + rows) as usize * dw]
                                .copy_from_slice(bytes);
                        },
                    );
                    assert!(visited.iter().all(|v| *v));
                    for y in 0..dh {
                        for x in 0..dw {
                            assert_eq!(
                                actual[y * dw + x],
                                logical[(y % height) * width + x % width]
                            );
                        }
                    }
                }
            }
        }
    }
}
