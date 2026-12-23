//! The room renderer computes one final colour per vertex in phase A,
//! then emits the whole batch from that cache in phase B. Old room files
//! can still have one corner shared between incompatible materials, even
//! when their expanded triangles match the newly cooked mesh exactly.

/// Check the static fields of room::color_key, in the same batches used by
/// render_chunk. A dynamic fog state cannot be inferred from the asset.
pub fn check(triangles: &[u8], vertices: usize, batch_size: usize) -> Result<(), String> {
    // See prm::Tri and oot-extract's Chunk::separate_materials.
    const FLAT: u8 = 4;
    const NO_SHADE: u8 = 16;
    const LIT: u8 = 32;
    if batch_size == 0 || triangles.len() % 8 != 0 {
        return Err("invalid room triangle batch".into());
    }
    for (batch, data) in triangles.chunks(batch_size * 8).enumerate() {
        let mut owner = [None; 256];
        for (offset, tri) in data.chunks_exact(8).enumerate() {
            let index = batch * batch_size + offset;
            let flags = tri[4] & (FLAT | NO_SHADE | LIT);
            let texture = if flags & FLAT == 0 { tri[3] } else { 0 };
            let key = (texture, flags, tri[5], tri[6], tri[7]);
            for &v in &tri[..3] {
                if usize::from(v) >= vertices {
                    return Err(format!(
                        "triangle {index} vertex {v} exceeds vertex count {vertices}"
                    ));
                }
                let (first, material) = *owner[usize::from(v)].get_or_insert((index, key));
                if material != key {
                    return Err(format!("vertex {v} has different colours or materials on triangles {first} and {index}. Recook this room with separate_materials"));
                }
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sharing_is_local_to_a_batch() {
        let mut tris = [0, 1, 2, 7, 0, 255, 255, 255, 2, 3, 4, 7, 0, 255, 255, 255];
        assert!(check(&tris, 5, 256).is_ok());
        for (at, delta) in [
            (11, 1),
            (12, 4),
            (12, 16),
            (12, 32),
            (13, 1),
            (14, 1),
            (15, 1),
        ] {
            tris[at] ^= delta;
            assert!(check(&tris, 5, 256).unwrap_err().contains("vertex 2"));
            assert!(check(&tris, 5, 1).is_ok());
            tris[at] ^= delta;
        }
        tris[8] = 5;
        assert!(check(&tris, 5, 256).is_err());
        assert!(check(&tris, 6, 256).is_ok());
    }

    #[test]
    fn flat_texture_ids_and_double_sidedness_do_not_change_colour() {
        let tris = [0, 1, 2, 7, 4, 10, 20, 30, 2, 3, 4, 8, 12, 10, 20, 30];
        assert!(check(&tris, 5, 256).is_ok());
    }
}
