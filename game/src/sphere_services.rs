//! Link's body cylinder against an enemy owner's sphere. Defined per owner by a macro, like `skel_anim!`: an overlay owner
//! cannot call another owner's functions. A blade or shield quad against a sphere is resident (`sword_collision::sphere_quad`).

/// `sphere_services!(section)` defines `sphere_body_overlap(body, centre, radius)` in the calling module, its code linked into
/// `section`.
#[macro_export]
macro_rules! sphere_services {
    ($section:literal) => {
        /// Whether a sphere and Link's body cylinder overlap in the ground plane and in height: (overlap, distance).
        #[cfg_attr(target_arch = "mips", link_section = $section)]
        #[inline(never)]
        #[optimize(size)]
        fn sphere_body_overlap(body: &$crate::shield_collision::Body, center: [i16; 3], radius: i16)
            -> Option<($crate::nf::W, $crate::nf::W)> {
            use $crate::nf::W;
            if radius <= 0 || body.radius <= 0 { return None; }
            let dx = W::units(i32::from(center[0]) - body.bottom[0]);
            let dz = W::units(i32::from(center[2]) - body.bottom[2]);
            let distance = (dx * dx + dz * dz).sqrt();
            let overlap = W::units(i32::from(radius) + i32::from(body.radius)) - distance;
            let (y, r) = (i32::from(center[1]), i32::from(radius));
            if overlap < W::ZERO || y + r < body.bottom[1] || y - r > body.bottom[1] + i32::from(body.height) { return None; }
            Some((overlap, distance))
        }
    };
}
