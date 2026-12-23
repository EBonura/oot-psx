//! Original curve hierarchy: TranslateRotateZYX then independent XYZ scale,
//! including inherited nonuniform scale. Scratch belongs to the scene arena,
//! never a new resident Pose/static bank or a full-frame animation expansion.
use psx_math::Wide;
use crate::{chest_curve::Curve,chest_light::Light,chest_light_geometry::Geometry,prm::Pos};
use psx_gte::math::Mat3I16;

/// A limb's model-to-world transform. Rotation (with the curve's scale folded in) is Q16, position Q8.
#[derive(Clone,Copy)]
pub struct Transform{pub rotation:[[i32;3];3],pub position:[i32;3]}
impl Transform{
    #[inline(always)]
    fn local(joint:[i16;9])->Self{
        let r=crate::skeleton::euler_zyx((joint[3],joint[4],joint[5]));
        // rotation (Q12) * scale (joint / 1024), in Q16: product / 64.
        Self{rotation:core::array::from_fn(|row|core::array::from_fn(|col|
            crate::wdiv::div_nearest(Wide::mul(i32::from(r.m[row][col]),i32::from(joint[col])),64))),
            position:[i32::from(joint[6])<<8,i32::from(joint[7])<<8,i32::from(joint[8])<<8]}
    }
    #[inline(always)]
    fn compose(self,local:Self)->Self{
        let q16=|sum:Wide|->i32{sum.plus(32768).shr_i32(16)};
        Self{rotation:core::array::from_fn(|row|core::array::from_fn(|col|
            q16(Wide::mul(self.rotation[row][0],local.rotation[0][col])
            .mul_add(self.rotation[row][1],local.rotation[1][col])
            .mul_add(self.rotation[row][2],local.rotation[2][col])))),
            position:core::array::from_fn(|row|self.position[row]
                +q16(Wide::mul(self.rotation[row][0],local.position[0])
                .mul_add(self.rotation[row][1],local.position[1])
                .mul_add(self.rotation[row][2],local.position[2])))}
    }
    #[inline(always)]
    fn vertex(self,p:Pos)->Option<Pos>{
        let input=[i32::from(p.x),i32::from(p.y),i32::from(p.z)];
        let value=core::array::from_fn::<_,3,_>(|row|self.position[row]
            +Wide::mul(self.rotation[row][0],input[0]).mul_add(self.rotation[row][1],input[1])
                .mul_add(self.rotation[row][2],input[2]).plus(128).shr_i32(8));
        // Q8 value in [-32768, 32768) units, truncated toward zero to s16.
        if value.iter().any(|v|*v< -32768*256||*v>=32768*256){return None;}
        Some(Pos{x:(value[0]/256)as i16,y:(value[1]/256)as i16,z:(value[2]/256)as i16,pad:p.pad})
    }
}

#[inline(never)]
#[cfg_attr(target_arch="mips",link_section=".overlay.oot_treasure_light.text")]
#[cfg_attr(target_arch="mips",optimize(size))]
pub fn draw(light:&Light,curve:&Curve,geometry:&Geometry,transforms:&mut[Transform],vertices:&mut[Pos],
    compositor:&crate::chest_light_geometry::compositor::Compositor,words:&mut[u32],gameplay_frame:u32,
    slots:&mut[crate::vram::TexSlot],camera:&Mat3I16,translation:[i32;3],
    child_position:[i32;3],child_rotation:[i16;3])->bool{
    if !light.visible(){return true;}
    if transforms.len()<curve.limbs()||vertices.len()<geometry.model.num_verts as usize{return false;}
    // DemoTreLgt_Init has no scale init-chain: original Actor_Init sets0.01.
    let root_rotation=crate::skeleton::euler_zyx((child_rotation[0],child_rotation[1],child_rotation[2]));
    // Q12 * 0.01 as Q16 is * 0.16.
    let root=Transform{rotation:core::array::from_fn(|row|core::array::from_fn(|col|
        crate::wdiv::div_nearest(Wide::mul(i32::from(root_rotation.m[row][col]),4),25))),position:child_position};
    let mut limbs=[0u8;32];let mut parents=[255u8;32];let mut pending=1;
    let mut alphas=[255u8;32];let mut current_alpha=255;
    while pending!=0{
        pending-=1;let limb=limbs[pending]as usize;let parent=parents[pending];
        let Some(joint)=curve.joint(limb,light.frame_q12)else{return false;};
        transforms[limb]=if parent==255{root}else{transforms[parent as usize]}.compose(Transform::local(joint));
        current_alpha=light.primitive_alpha(limb,current_alpha);
        alphas[limb]=current_alpha; // Overrides also run on limbs with no DL.
        let Some((child,sibling))=curve.links(limb)else{return false;};
        for (next,ancestor) in [(sibling,parent),(child,limb as u8)]{
            if next==255{continue;}
            if pending==32{return false;}
            limbs[pending]=next;parents[pending]=ancestor;pending+=1;
        }
    }
    // Prepare EVERY transformed vertex before emitting draw commands. A bad
    // original resource cannot leave half a child rendered/published.
    let mut offset=0;
    for (chunk_index,chunk) in geometry.model.chunks().iter().enumerate(){
        let Some((limb,_lod))=geometry.record(chunk_index)else{return false;};
        for original in geometry.model.positions(chunk){
            let Some(position)=transforms[limb].vertex(*original)else{return false;};
            let Some(target)=vertices.get_mut(offset)else{return false;};
            *target=position;offset+=1;
        }
    }
    if offset!=geometry.model.num_verts as usize{return false;}
    // Both original material layers are completed before any child primitive
    // is emitted. Each destination uses its own native primary/secondary
    // alpha; the packet must not multiply it by the primitive alpha again.
    if !compositor.update(&geometry.materials,slots,gameplay_frame,light.alpha_main,light.alpha_secondary,words){return false;}
    offset=0;
    unsafe{crate::room::TREASURE_LIGHT_SLOT=0;}
    for (chunk_index,chunk) in geometry.model.chunks().iter().enumerate(){
        let Some((limb,_lod))=geometry.record(chunk_index)else{return false;};
        let end=offset+chunk.num_verts as usize;
        if !crate::room::render_treasure_light_chunk(&geometry.model,chunk,&vertices[offset..end],slots,
            camera,translation,if alphas[limb]==0{0}else{255}){return false;}
        offset=end;
    }
    true
}
