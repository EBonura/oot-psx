//! Camera setting data read from the ROM's `code` file (`z_camera_data.inc.c`).
//!
//! `--camera-talk <out>` writes `sSetNormal0ModeTalkData`, the `CAM_FUNCDATA_KEEP3` row that
//! `Camera_KeepOn3` reads when Link talks in the NORMAL0 and DUNGEON0 settings (Kokiri Forest and the
//! Deku Tree; `sCamSetNormal0Modes` and `sCamSetDungeon0Modes` both point their CAM_MODE_TALK at it).
//!
//! A `CameraModeValue` is `{ s16 val; s16 dataType; }`, big endian. A KEEP3 row is twelve of them with
//! the data types below in this order. The rows sit in the data section in source order and
//! `sSetNormal0ModeTalkData` is the first KEEP3 row of the file, so the first match is the one.
//!
//! Output: the twelve `val`s as little-endian `i16` (24 bytes), in the row's order.

/// `CAM_FUNCDATA_KEEP3`'s data types (`CameraDataType`, camera.h).
const KEEP3_TYPES: [i16; 12] = [
    0x00, // CAM_DATA_Y_OFFSET
    0x01, // CAM_DATA_EYE_DIST
    0x02, // CAM_DATA_EYE_DIST_NEXT
    0x0D, // CAM_DATA_SWING_YAW_INIT
    0x0E, // CAM_DATA_SWING_YAW_FINAL
    0x0F, // CAM_DATA_SWING_PITCH_INIT
    0x10, // CAM_DATA_SWING_PITCH_FINAL
    0x11, // CAM_DATA_SWING_PITCH_ADJ
    0x07, // CAM_DATA_FOV
    0x08, // CAM_DATA_AT_LERP_STEP_SCALE
    0x04, // CAM_DATA_YAW_UPDATE_RATE_TARGET
    0x09, // CAM_DATA_INTERFACE_FIELD
];

/// The KEEP3 rows of `code` in file order, each as its twelve values.
fn keep3_rows(code: &[u8]) -> Vec<(usize, [i16; 12])> {
    let row_bytes = KEEP3_TYPES.len() * 4;
    let mut rows = Vec::new();
    let mut offset = 0;
    while offset + row_bytes <= code.len() {
        let half = |at: usize| i16::from_be_bytes([code[at], code[at + 1]]);
        if KEEP3_TYPES.iter().enumerate().all(|(k, ty)| half(offset + 4 * k + 2) == *ty) {
            let values = std::array::from_fn(|k| half(offset + 4 * k));
            rows.push((offset, values));
            offset += row_bytes;
        } else {
            offset += 4;
        }
    }
    rows
}

/// `sSetNormal0ModeTalkData` as 24 bytes, or why it could not be found.
pub fn extract_talk(code: &[u8]) -> Result<(usize, Vec<u8>), String> {
    let rows = keep3_rows(code);
    // z_camera_data.inc.c defines seven KEEP3 rows (Normal0, Dungeon1, Normal3, Horse, Fishing, DirectedYaw, Normal4).
    if rows.len() != 7 {
        return Err(format!("expected the KEEP3 rows of z_camera_data, found {}", rows.len()));
    }
    let (offset, values) = rows[0];
    // CAM_INTERFACE_FIELD(CAM_LETTERBOX_LARGE, CAM_HUD_VISIBILITY_A_HEARTS_MAGIC_FORCE, 0).
    if values[11] != 0x3500 {
        return Err(format!("first KEEP3 row at code+{offset:#x} has interface field {:#06x}, not 0x3500", values[11]));
    }
    Ok((offset, values.iter().flat_map(|v| v.to_le_bytes()).collect()))
}
