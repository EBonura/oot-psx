//! Native scene Path entries, selected by the actor's high parameter byte.
use crate::rom::Rom;

fn word(bytes: &[u8], offset: usize) -> Option<u32> {
    Some(u32::from_be_bytes(
        bytes.get(offset..offset.checked_add(4)?)?.try_into().ok()?,
    ))
}

fn scene_pointer(pointer: u32) -> Option<usize> {
    (pointer >> 24 == 2).then_some((pointer & 0xFFFFFF) as usize)
}

pub fn extract(rom: &Rom, scene_name: &str, index: usize) -> Option<Vec<u8>> {
    let scene = rom.file_by_name(scene_name).ok()?;
    extract_bytes(&scene, index)
}

fn extract_bytes(scene: &[u8], index: usize) -> Option<Vec<u8>> {
    let mut offset = 0;
    let list = loop {
        let command = scene.get(offset..offset + 8)?;
        match command[0] {
            0x0D => break scene_pointer(word(command, 4)?)?,
            0x14 => return None,
            _ => offset += 8,
        }
    };
    let entry = list.checked_add(index.checked_mul(8)?)?;
    let count = *scene.get(entry)? as usize;
    if count == 0 {
        return None;
    }
    let points = scene_pointer(word(scene, entry + 4)?)?;
    let source = scene.get(points..points.checked_add(count.checked_mul(6)?)?)?;
    let mut result = Vec::with_capacity(8 + source.len());
    result.extend_from_slice(b"OPTH");
    result.extend_from_slice(&1u16.to_le_bytes());
    result.extend_from_slice(&(count as u16).to_le_bytes());
    for coordinate in source.chunks_exact(2) {
        result.extend_from_slice(&i16::from_be_bytes([coordinate[0], coordinate[1]]).to_le_bytes());
    }
    Some(result)
}

#[cfg(test)]
mod tests {
    use super::extract_bytes;

    #[test]
    fn selected_native_path_preserves_signed_coordinates() {
        let mut scene = vec![0; 48];
        scene[0] = 0x0D;
        scene[4..8].copy_from_slice(&0x02000010u32.to_be_bytes());
        scene[16] = 2;
        scene[20..24].copy_from_slice(&0x02000020u32.to_be_bytes());
        for (index, value) in [-12i16, 0, 300, 1522, 1, -99].iter().enumerate() {
            scene[32 + index * 2..34 + index * 2].copy_from_slice(&value.to_be_bytes());
        }
        let result = extract_bytes(&scene, 0).unwrap();
        assert_eq!(&result[..8], b"OPTH\x01\x00\x02\x00");
        assert_eq!(i16::from_le_bytes([result[8], result[9]]), -12);
        assert_eq!(i16::from_le_bytes([result[18], result[19]]), -99);
        assert!(extract_bytes(&scene[..40], 0).is_none());
        scene[20] = 3;
        assert!(extract_bytes(&scene, 0).is_none());
    }
}
