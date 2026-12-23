//! Native player shield AC and body cylinder snapshots, copied by value.
//! Collision results are produced after registration and consumed by the actor
//! on its next update; no model/resource reference escapes this module.
use crate::{nf::{self, W}, skeleton::Pose, sword_collision::{Point, Quad, cylinder_quad_hit}};

#[derive(Clone, Copy, Debug)]
pub struct ShieldQuad { pub vertices: Quad, pub matrix_yaw: i16 }
#[derive(Clone, Copy, Debug)]
pub struct Body { pub bottom: [i32; 3], pub height: i16, pub radius:i16, pub oc:bool, pub immovable:bool }
impl Body {pub fn from_cylinder(c:crate::player_body::Cylinder)->Self {Self{bottom:[i32::from(c.pos[0]),i32::from(c.pos[1])+i32::from(c.y_shift),i32::from(c.pos[2])],height:c.height,radius:c.radius,oc:c.oc,immovable:c.immovable}}}
#[derive(Clone, Copy, Debug)]
pub struct Frame { pub shield: Option<ShieldQuad>, pub body: Option<Body>, pub body_ac_enabled: bool }
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Hit { Bounce { shield_matrix_yaw: i16, point: Point }, BodyHit, BodyOcOnly }

impl Frame {
    pub const EMPTY: Self = Self { shield: None, body: None, body_ac_enabled: false };
    /// Independent OC response: C7 MASS_HEAVY versus ordinary Player mass50.
    /// CollisionCheck_SetOCvsOC gives all displacement to the normal actor.
    pub fn heavy_oc(self,pos:[i32;3],radius:W,height:W)->Option<[i32;2]> {
        let body=self.body?;
        if !body.oc||body.immovable||radius<=W::ZERO||height<=W::ZERO||W::units(pos[1])+height<W::units(body.bottom[1])
            ||body.bottom[1]+i32::from(body.height)<pos[1]{return None;}
        let dx=body.bottom[0]-pos[0];let dz=body.bottom[2]-pos[2];
        let distance=(W::units(dx)*W::units(dx)+W::units(dz)*W::units(dz)).sqrt();
        let overlap=W::units(i32::from(body.radius))+radius-distance;if overlap<W::ZERO{return None;}
        if distance>=W(2) {
            // dx * overlap / distance * 256 in Q8, truncated toward zero
            Some([crate::wdiv::mul_div(dx<<8,overlap.0,distance.0),crate::wdiv::mul_div(dz<<8,overlap.0,distance.0)])
        }
        else if overlap!=W::ZERO {Some([-overlap.0,0])}
        else {Some([-256,0])}
    }
    /// EnNutsball AT_TYPE_ENEMY, original damage flags and13x13 cylinder.
    /// A reflected AT_TYPE_PLAYER ball must never target the player again.
    pub fn nutsball(self, pos: [i32; 3], damage_flags: u32, enemy: bool) -> Option<Hit> {
        self.enemy_cylinder(pos,W::units(13),W::units(13),damage_flags,enemy)
    }
    /// Also accepts the actual C7 head cylinder dimensions supplied by its
    /// actor owner; generic body geometry remains the native player's radius12.
    pub fn enemy_cylinder(self,pos:[i32;3],radius:W,height:W,damage_flags:u32,enemy:bool)->Option<Hit> {
        if radius<=W::ZERO || height<=W::ZERO {return None;}
        if enemy && damage_flags & 0xDFCFFFFF != 0 {
            if let Some(shield) = self.shield {
                if let Some(point) = cylinder_quad_hit(&shield.vertices, pos, radius, height) {
                    return Some(Hit::Bounce { shield_matrix_yaw: shield.matrix_yaw, point });
                }
            }
        }
        if let Some(body) = self.body {
                if !body.oc && !self.body_ac_enabled {return None;}
                let dx = W::units(pos[0] - body.bottom[0]);
                let dz = W::units(pos[2] - body.bottom[2]);
                let reach = W::units(i32::from(body.radius)) + radius;
                // Math3D_CylVsCylOverlap includes touching boundaries.
                if dx*dx+dz*dz <= reach*reach && W::units(pos[1])+height >= W::units(body.bottom[1])
                    && body.bottom[1]+i32::from(body.height) >= pos[1] {
                    return Some(if enemy && self.body_ac_enabled && damage_flags & 0xFFCFFFFF != 0 {
                        Hit::BodyHit
                    } else { Hit::BodyOcOnly });
                }
        }
        None
    }
}

/// One shared transform for all four corners and three axes. Keep the whole rotation sum
/// intact until from_limb performs the single signed Q8 rounding.
// The composited moving pose uses the same collider outside the Player
// overlay. Keep the complete transform resident when both owners use it.
#[cfg_attr(all(target_arch="mips",not(feature="moving-guard")), link_section=".overlay.oot_player.text")]
#[inline(never)]
#[optimize(size)]
fn corners(pose: &Pose, origin: &[i32; 3]) -> Quad {
    let mut vertices = [[W::ZERO; 3]; 4];
    for (i, vertex) in vertices.iter_mut().enumerate() {
        // Left then right on each row, in the collider's original winding.
        let x = if i & 1 == 0 { -4500 } else { 1500 };
        let y = if i < 2 { -3000 } else { 3000 };
        for (axis, out) in vertex.iter_mut().enumerate() {
            let [a, b, c] = pose.rot[18].m[axis];
            let rotated = i32::from(a) * x + i32::from(b) * y - i32::from(c) * 600;
            *out = nf::from_limb(origin[axis], pose.pos[18][axis], rotated);
        }
    }
    vertices
}

/// Player_UpdateShieldCollider, right-hand limb18 (original0x13).
/// Only live native shielding registers the quad; a drawn equipped model alone
/// is insufficient. Geometry is two-sided in the native AC-quad test.
pub fn right_hand(pose: &Pose, origin_q8: [i32; 3], shielding: bool) -> Option<ShieldQuad> {
    if !shielding || pose.num_limbs != 21 { return None; }
    let r = &pose.rot[18].m;
    let vertices = corners(pose, &origin_q8);
    // Matrix_MtxFToYXZRotS(flag0), including the vertical singularity.
    let matrix_yaw = if r[0][2] == 0 && r[2][2] == 0 {
        crate::fixed::yaw_of(-i32::from(r[2][0]),i32::from(r[0][0]))
    } else { crate::fixed::yaw_of(i32::from(r[0][2]),i32::from(r[2][2])) };
    Some(ShieldQuad { vertices, matrix_yaw })
}

#[cfg(test)]
pub(crate) fn check_hand(pose: &Pose, origin_q8: [i32; 3]) {
    let actual = right_hand(pose, origin_q8, true).unwrap();
    let r = &pose.rot[18].m;
    // Pre-sharing expression is the oracle, including corner order.
    let vertices = [[-4500,-3000,-600],[1500,-3000,-600],[-4500,3000,-600],[1500,3000,-600]].map(|offset| {
        core::array::from_fn(|axis| {
            let rotated = i32::from(r[axis][0])*offset[0]+i32::from(r[axis][1])*offset[1]+i32::from(r[axis][2])*offset[2];
            nf::from_limb(origin_q8[axis],pose.pos[18][axis],rotated)
        })
    });
    // Matrix_MtxFToYXZRotS(flag0), including the vertical singularity.
    let matrix_yaw = if r[0][2] == 0 && r[2][2] == 0 {
        crate::fixed::yaw_of(-i32::from(r[2][0]),i32::from(r[0][0]))
    } else { crate::fixed::yaw_of(i32::from(r[0][2]),i32::from(r[2][2])) };
    assert_eq!(actual.vertices, vertices);
    assert_eq!(actual.matrix_yaw, matrix_yaw);
}

#[test]
fn hand_transform_preserves_boundaries_singular_yaw_and_signed_half_steps() {
    let mut pose = Pose::new();
    let origin = [-32768 * 256, 3, 32767 * 256 + 255];
    assert!(right_hand(&pose, origin, true).is_none());
    pose.num_limbs = 21;
    assert!(right_hand(&pose, origin, false).is_none());
    pose.pos[18] = [-32768, 32767, -1];
    for yaw in [i16::MIN, -16384, -1, 0, 1, 16384, i16::MAX] {
        pose.rot[18] = crate::skeleton::rot_y16(yaw);
        check_hand(&pose, origin);
    }
    pose.rot[18] = crate::skeleton::rot_x16(16384);
    assert_eq!([pose.rot[18].m[0][2], pose.rot[18].m[2][2]], [0, 0]);
    check_hand(&pose, origin);
    // Synthetic low bits isolate +/-2400 / 1600, and 1800 / 1600.
    pose.pos[18] = [0; 3];
    pose.rot[18].m = [[0,0,4],[0,0,-4],[0,0,-3]];
    check_hand(&pose, origin);
    assert_eq!(corners(&pose, &origin)[1],
        [W(origin[0]-2), W(origin[1]+2), W(origin[2]+1)]);
}
