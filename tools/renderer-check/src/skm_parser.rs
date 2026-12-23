use crate::skeleton::Skm;

#[repr(align(4))]
struct Blob { bytes:[u8;2048], len:usize, mesh:usize, anim:usize, tex:usize }
fn w16(b:&mut [u8],at:usize,value:u16) { b[at..at+2].copy_from_slice(&value.to_le_bytes()); }
fn w32(b:&mut [u8],at:usize,value:u32) { b[at..at+4].copy_from_slice(&value.to_le_bytes()); }
fn fixture(materials:usize)->Blob {
    let mesh=40+materials*4;
    let anim=mesh+28;
    let tex=anim+20;
    let len=tex+12+64;
    let mut b=Blob {bytes:[0;2048],len,mesh,anim,tex};
    b.bytes[..4].copy_from_slice(b"SKM\x05");
    b.bytes[4]=1; b.bytes[5]=1; w16(&mut b.bytes,6,1);
    w32(&mut b.bytes,8,mesh as u32); w32(&mut b.bytes,12,anim as u32); w32(&mut b.bytes,16,tex as u32);
    w16(&mut b.bytes,20,materials as u16); w32(&mut b.bytes,24,40);
    b.bytes[34]=255; b.bytes[35]=255;
    w16(&mut b.bytes,36,1); w16(&mut b.bytes,38,1);
    b.bytes[mesh+8..mesh+12].copy_from_slice(&[21,53,77,255]);
    b.bytes[mesh+19]=materials.saturating_sub(1) as u8;
    w16(&mut b.bytes,anim,1); b.bytes[anim+2]=1;
    w16(&mut b.bytes,tex,8); w16(&mut b.bytes,tex+2,8); b.bytes[tex+5]=16;
    b
}

#[test]
fn only_the_current_version_is_accepted_and_its_vertices_read_back() {
    for version in 0..=6 {
        let mut b=fixture(1);
        b.bytes[3]=version;
        assert_eq!(Skm::new(&b.bytes[..b.len]).is_some(),version==5);
    }
    let mut b=fixture(1);
    w16(&mut b.bytes,22,40_000);
    for (at,value) in [(b.mesh,-3i16),(b.mesh+2,5),(b.mesh+4,-7),(b.mesh+6,4095),(b.mesh+24,-4096),(b.mesh+26,33)] {
        w16(&mut b.bytes,at,value as u16);
    }
    let s=Skm::new(&b.bytes[..b.len]).unwrap();
    let mesh=s.limb_mesh_at(0,0);
    assert_eq!(s.reach(),40_000);
    assert_eq!([mesh.pos[0].x,mesh.pos[0].y,mesh.pos[0].z,mesh.pos[0].nz],[-3,5,-7,4095]);
    assert_eq!((mesh.mtx,mesh.nxy),(&[0u8][..],&[[-4096i16,33]][..]));
    assert_eq!([mesh.col[0].r,mesh.col[0].g,mesh.col[0].b,mesh.col[0].a],[21,53,77,255]);
    assert_eq!(s.frame(0,0).unwrap().len(),6);
    assert_eq!(mesh.next,28);
}

#[test]
fn every_normal_byte_reads_back_from_its_cooked_component() {
    for n in i8::MIN..=i8::MAX {
        let q12=(i16::from(n)<<5)+i16::from(n>>2);
        assert_ne!(q12,crate::skeleton::UNLIT);
        assert_eq!(crate::skeleton::normal_s8(q12),n);
    }
}

#[test]
fn all_128_entries_and_index127_are_valid_and_slice_access_is_checked() {
    let b=fixture(128);
    let s=Skm::new(&b.bytes[..b.len]).unwrap();
    let table=s.materials();
    assert_eq!(table.len(),128); assert_eq!(table[127],0); assert_eq!(table.get(128),None);
    assert_eq!(s.limb_mesh_at(0,0).tris[0].tex_id,127);
    let b=fixture(129);
    assert!(Skm::new(&b.bytes[..b.len]).is_none());
}

#[test]
fn malformed_flags_references_alignment_and_ranges_fail_before_slices() {
    let base=fixture(1);
    for (at,value) in [(40,1),(41,1),(43,2),(28+6,0),
        (base.mesh+16,1),(base.mesh+19,1),(base.mesh+20,1),
        (base.anim+3,1),(base.tex+4,2),(base.tex+5,17)] {
        let mut b=fixture(1); b.bytes[at]=value;
        assert!(Skm::new(&b.bytes[..b.len]).is_none(),"offset{at} value{value}");
    }
    for at in [8,12,16,24,base.anim+4,base.tex+8] {
        let mut b=fixture(1); w32(&mut b.bytes,at,0xFFFF_FFFC);
        assert!(Skm::new(&b.bytes[..b.len]).is_none(),"range offset{at}");
    }
    let mut b=fixture(1); w32(&mut b.bytes,24,41);
    assert!(Skm::new(&b.bytes[..b.len]).is_none());
    assert!(Skm::new(&base.bytes[..base.len-1]).is_none());
    assert!(Skm::new(&base.bytes[1..base.len]).is_none());
}

#[test]
fn texel_tail_offsets_leave_only_the_clut_in_the_skm() {
    let mut b = fixture( 1);
    let clut = b.tex + 12;
    b.bytes[clut..clut + 32].fill(0x5a);
    for encoded in [1, 2, u16::MAX] {
        w16(&mut b.bytes, b.tex + 6, encoded);
        let skm = Skm::new(&b.bytes[..clut + 32]).unwrap();
        assert_eq!(skm.textures()[0].tail_offset(), Some(4 * usize::from(encoded - 1)));
        assert_eq!(skm.clut_of(0, false), Some(&[0x5a; 32][..]));
        assert!(Skm::new(&b.bytes[..clut + 31]).is_none());
    }
    w16(&mut b.bytes, b.tex + 6, 0);
    assert!(Skm::new(&b.bytes[..clut + 32]).is_none());
}

#[test]
fn flat_tag_ignores_texture_slot_but_ds_is_independent() {
    let mut b=fixture(1); w32(&mut b.bytes,40,crate::skm_material::shaded_flat([17;3]));
    b.bytes[b.mesh+19]=128;
    let s=Skm::new(&b.bytes[..b.len]).unwrap();
    assert!(s.has_flat_materials());
    assert!(s.render_materials().is_some());
    assert_eq!(s.materials()[0],0x0111_1111);
    assert_eq!(s.limb_mesh_at(0,0).tris[0].tex_id,128);
}

#[test]
fn identity_render_path_is_proven_and_general_tables_remain_available() {
    let mut b=fixture(2);
    w16(&mut b.bytes,6,2);
    let desc=b.bytes[b.tex..b.tex+12].to_vec();
    b.bytes[b.tex+12..b.tex+24].copy_from_slice(&desc);
    b.len+=12;
    for (words,direct) in [([0,1],true),([1,0],false),
        ([0,crate::skm_material::shaded_flat([17;3])],false)] {
        for (i,word) in words.into_iter().enumerate() {
            w32(&mut b.bytes,40+i*4,word);
        }
        let s=Skm::new(&b.bytes[..b.len]).unwrap();
        assert_eq!(s.materials(),words);
        assert_eq!(s.render_materials().is_none(),direct);
    }
    // The properties share the original bool byte, with no live-set growth.
    #[cfg(target_pointer_width="64")]
    assert_eq!(core::mem::size_of::<Skm<'_>>(),40);
}

fn swap_fixture() -> Blob {
    let mut b=fixture(1);
    let records=b.len;
    let data=records+8;
    w16(&mut b.bytes,records+2,1);
    w32(&mut b.bytes,records+4,data as u32);
    w32(&mut b.bytes,data,32); w32(&mut b.bytes,data+4,16);
    b.bytes[data+8..data+40].fill(0x12);
    b.bytes[data+40..data+72].fill(0x34);
    let footer=data+72;
    w32(&mut b.bytes,footer,records as u32);
    w16(&mut b.bytes,footer+4,1); w16(&mut b.bytes,footer+6,1);
    b.bytes[footer+8..footer+12].copy_from_slice(b"SWAP");
    b.len=footer+12;
    b
}

#[test]
fn swap_slots_payloads_and_footer_are_validated_before_access() {
    let b=swap_fixture(); let s=Skm::new(&b.bytes[..b.len]).unwrap();
    assert_eq!(s.swap_target(),Some((0,1)));
    let (pixels,clut)=s.swap_alt(0).unwrap();
    assert_eq!(pixels,&[0x12;32]); assert_eq!(clut,&[0x34;32]);
    assert!(s.swap_alt(1).is_none());
    let records=fixture(1).len;
    for (at,value) in [(records,1),(records+2,0),(records+8,31),
                      (records+12,17),(b.len-6,2)] {
        let mut bad=swap_fixture(); bad.bytes[at]=value;
        assert!(Skm::new(&bad.bytes[..bad.len]).is_none(),"swap offset{at}");
    }
    for at in [records+4,b.len-12] {
        let mut bad=swap_fixture(); w32(&mut bad.bytes,at,0xFFFF_FFFC);
        assert!(Skm::new(&bad.bytes[..bad.len]).is_none());
    }
    let mut bad=swap_fixture(); w32(&mut bad.bytes,records+4,records as u32);
    assert!(Skm::new(&bad.bytes[..bad.len]).is_none());
}

#[test]
fn source_bound_cooked_assets_when_requested() {
    for key in ["OOT_SKM_BASELINE_DIR","OOT_SKM_CANDIDATE_DIR"] {
        let Some(dir)=std::env::var_os(key) else {continue};
        for name in ["link","link_adult","kokiri_boy","kokiri_girl","zelda_horse","impa_horse","ganondorf_horse"] {
            let bytes=std::fs::read(std::path::Path::new(&dir).join(format!("{name}.skm"))).unwrap();
            // Use storage whose alignment is guaranteed by its Rust type.
            let mut words=vec![0u32;(bytes.len()+3)/4];
            let aligned=unsafe {std::slice::from_raw_parts_mut(words.as_mut_ptr() as *mut u8,words.len()*4)};
            aligned[..bytes.len()].copy_from_slice(&bytes);
            assert!(Skm::new(&aligned[..bytes.len()]).is_some(),"{key}/{name}");
        }
    }
}
