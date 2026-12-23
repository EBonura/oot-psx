/// Damage flags of the blade quads (`func_80837918` with `D_80854488`'s child rows): the Kokiri Sword's slash, its jump
/// slash, and the Deku Stick (its jump slash is the Master Sword's jump flag, the table's fourth row).
pub const DMG_DEKU_STICK: u32 = 1 << 1;
pub const DMG_SLASH_KOKIRI: u32 = 1 << 8;
pub const DMG_JUMP_KOKIRI: u32 = 1 << 25;
pub const DMG_JUMP_MASTER: u32 = 1 << 27;

/// En_St and En_Sw use damage table presets 2 and 14. Both count the
/// stick jump as Master jump (8), unlike Gohma's sword-damage check.
#[inline(always)]
pub const fn skulltula_damage(flags: u32) -> u8 {
    if flags & DMG_JUMP_MASTER != 0 { 8 }
    else if flags & (DMG_DEKU_STICK | DMG_JUMP_KOKIRI) != 0 { 2 }
    else { 1 }
}

/// `CollisionCheck_GetSwordDamage`: what a blade's flags take off an actor that counts sword damage (Gohma): the Kokiri slash 1,
/// its jump slash and the Deku Stick 2, the Master jump flag (the stick's jump slash) 4.
#[inline(always)]
pub const fn sword_damage(flags: u32) -> u8 {
    if flags & DMG_SLASH_KOKIRI != 0 { 1 } else if flags & (DMG_JUMP_KOKIRI | DMG_DEKU_STICK) != 0 { 2 } else if flags & DMG_JUMP_MASTER != 0 { 4 } else { 0 }
}
