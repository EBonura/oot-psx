//! Actual production Skm/Pose check for original EnBox mesh ownership.
use oot_player_check::skeleton::{Pose,Skm};
use psx_gte::math::Mat3I16;
fn main() {
        let raw=std::fs::read(std::env::var("OOT_CHEST_SKM").unwrap()).unwrap();
        assert_eq!(raw.len()%4,0);
        let words:Vec<u32>=raw.chunks_exact(4).map(|b|u32::from_le_bytes(b.try_into().unwrap())).collect();
        let bytes=unsafe{core::slice::from_raw_parts(words.as_ptr().cast(),words.len()*4)};
        let bank=Skm::new(bytes).unwrap();let limbs=bank.limbs();
        assert_eq!(limbs.len(),4);
        // Original EnBox_PostLimbDraw uses1/3; SKM storage uses0/2.
        assert!(limbs[0].num_verts>0&&limbs[0].num_tris>0);
        assert_eq!((limbs[1].num_verts,limbs[1].num_tris),(0,0));
        assert!(limbs[2].num_verts>0&&limbs[2].num_tris>0);
        assert_eq!((limbs[3].num_verts,limbs[3].num_tris),(0,0));
        let clip=bank.anims()[0];assert_eq!(clip.frame_count,130);
        assert_eq!(bank.frame(0,0).unwrap()[11],i16::MIN);
        assert_eq!(bank.frame(0,129).unwrap()[11],13493);
        let mut pose=Pose::new();assert!(pose.compute(&bank,0,0,&Mat3I16::IDENTITY));
        let closed=pose.rot[2];let hinge=pose.pos[2];
        assert!(pose.compute(&bank,0,129,&Mat3I16::IDENTITY));
        assert_ne!(closed.m,pose.rot[2].m);
        assert_eq!(hinge,pose.pos[2]);
    println!("PASS: original front0/lid2, closed/open native joints and fixed hinge");
}
