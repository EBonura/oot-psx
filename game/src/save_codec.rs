//! OoT-owned versioned full-current-SaveContext codec; no raw Rust layout.
//! One memory-card payload, explicit LE fields, verified before mutation.
use super::{SaveContext,SCENE_COUNT};
/// Version 1 had no player name; version 2 appends the eight filename codes of `playerName`. Both read; version 2 is written.
const SIZE_V1:usize=20+5+8+24+16+2+4+4+20+19+1+2+9+SCENE_COUNT*28+28+8+60;
pub const SIZE:usize=SIZE_V1+8;
const VERSION:u32=2;
const MAGIC:&[u8;8]=b"OOTPSX01";
#[derive(Clone,Copy,Debug,PartialEq,Eq)]pub enum Error{Size,Version,Checksum}
fn checksum(bytes:&[u8])->u32{psx_hw::hash::crc32(bytes)}
struct Writer<'a>{b:&'a mut[u8],p:usize}
impl Writer<'_>{fn bytes(&mut self,v:&[u8]){self.b[self.p..self.p+v.len()].copy_from_slice(v);self.p+=v.len();}fn u8(&mut self,v:u8){self.bytes(&[v]);}fn u16(&mut self,v:u16){self.bytes(&v.to_le_bytes());}fn u32(&mut self,v:u32){self.bytes(&v.to_le_bytes());}}
struct Reader<'a>{b:&'a[u8],p:usize}
// Reader::u32 in the boot text: decoding a save is the file select's (manual_save::read_slot), boot code.
impl Reader<'_>{fn u8(&mut self)->u8{let v=self.b[self.p];self.p+=1;v}fn u16(&mut self)->u16{u16::from_le_bytes([self.u8(),self.u8()])}#[cfg_attr(target_arch="mips",link_section=".text.oot_boot")] fn u32(&mut self)->u32{u32::from_le_bytes([self.u8(),self.u8(),self.u8(),self.u8()])}fn bytes(&mut self,v:&mut[u8]){v.copy_from_slice(&self.b[self.p..self.p+v.len()]);self.p+=v.len();}}
// Inlined into its two writers (the Pause image and the boot bank) so no copy sits in resident text.
#[inline(always)]
pub fn encode(save:&SaveContext,out:&mut[u8])->Result<(),Error>{
    if out.len()!=SIZE{return Err(Error::Size);}out.fill(0);
    let mut w=Writer{b:out,p:20};
    w.u16(save.entrance_index);w.u8(save.saved_scene);w.u16(save.deaths);
    w.u16(save.health);w.u16(save.health_capacity);w.u16(save.rupees);w.u16(save.rupee_accumulator as u16);
    let i=&save.inventory;w.bytes(&i.items);for &v in &i.ammo{w.u8(v as u8);}w.u16(i.owned_equipment);w.u32(i.upgrades);w.u32(i.quest_items);
    w.bytes(&i.dungeon_items);for &v in &i.dungeon_keys{w.u8(v as u8);}w.u8(i.defense_hearts as u8);w.u16(i.tokens as u16);
    w.bytes(&save.equipment.button_items);w.bytes(&save.equipment.c_button_slots);w.u16(save.equipment.current);
    for s in &save.scene_flags{for v in [s.chest,s.switch,s.clear,s.collect,s.unknown,s.rooms,s.floors]{w.u32(v);}}
    for &v in save.event_check.iter().chain(save.item_get.iter()).chain(save.info.iter()){w.u16(v);}
    w.bytes(&save.player_name);
    debug_assert_eq!(w.p,SIZE);
    let crc=checksum(&out[20..]);out[..8].copy_from_slice(MAGIC);out[8..12].copy_from_slice(&VERSION.to_le_bytes());out[12..16].copy_from_slice(&(SIZE as u32).to_le_bytes());out[16..20].copy_from_slice(&crc.to_le_bytes());Ok(())
}
// Boot reads through decode before Mode is installed. Manual saves also
// validate after writing, so any out-of-line copy must stay resident.
pub fn validate(bytes:&[u8])->Result<(),Error>{
    let size=match bytes.len(){SIZE=>SIZE,SIZE_V1=>SIZE_V1,_=>return Err(Error::Size)};
    let version=if size==SIZE{VERSION}else{1};
    if &bytes[..8]!=MAGIC||bytes[8..12]!=version.to_le_bytes()||bytes[12..16]!=(size as u32).to_le_bytes(){return Err(Error::Version);}
    if bytes[16..20]!=checksum(&bytes[20..]).to_le_bytes(){return Err(Error::Checksum);}Ok(())
}
pub fn decode(bytes:&[u8],save:&mut SaveContext)->Result<(),Error>{
    validate(bytes)?;let mut r=Reader{b:bytes,p:20};
    save.entrance_index=r.u16();save.saved_scene=r.u8();save.deaths=r.u16();save.health=r.u16();save.health_capacity=r.u16();save.rupees=r.u16();save.rupee_accumulator=r.u16() as i16;
    let i=&mut save.inventory;r.bytes(&mut i.items);for v in &mut i.ammo{*v=r.u8() as i8;}i.owned_equipment=r.u16();i.upgrades=r.u32();i.quest_items=r.u32();r.bytes(&mut i.dungeon_items);for v in &mut i.dungeon_keys{*v=r.u8() as i8;}i.defense_hearts=r.u8() as i8;i.tokens=r.u16() as i16;
    r.bytes(&mut save.equipment.button_items);r.bytes(&mut save.equipment.c_button_slots);save.equipment.current=r.u16();
    for s in &mut save.scene_flags{s.chest=r.u32();s.switch=r.u32();s.clear=r.u32();s.collect=r.u32();s.unknown=r.u32();s.rooms=r.u32();s.floors=r.u32();}
    for v in save.event_check.iter_mut().chain(save.item_get.iter_mut()).chain(save.info.iter_mut()){*v=r.u16();}
    // A version 1 file has no name: it reads blank.
    if bytes.len()==SIZE{r.bytes(&mut save.player_name);}else{save.player_name=[super::FILENAME_SPACE;8];}
    debug_assert_eq!(r.p,bytes.len());Ok(())
}
#[cfg(test)]mod tests{use super::*;
#[test]fn full_progress_roundtrip_and_corruption_reject_before_mutation(){let mut source=SaveContext::new_game();source.health=0;source.fill_wallet(41);source.inventory.items[23]=0x18;source.inventory.ammo[15]=-7;source.inventory.dungeon_keys[18]=8;source.equipment.current=0x1111;source.deaths=999;source.scene_flags[123].floors=0xaabbccdd;source.event_check[13]=0x1234;source.info[29]=0x5678;source.player_name=[0xB6,0xD3,0xD8,0xD5,0xDF,0xDF,0xDF,0xDF];
let mut bytes=[0u8;SIZE];encode(&source,&mut bytes).unwrap();let mut target=SaveContext::new_game();decode(&bytes,&mut target).unwrap();let mut restored=[0u8;SIZE];encode(&target,&mut restored).unwrap();assert_eq!(bytes,restored);
bytes[SIZE-1]^=1;assert_eq!(decode(&bytes,&mut target),Err(Error::Checksum));encode(&target,&mut restored).unwrap();assert_ne!(bytes,restored);
}
}
#[cfg(test)]mod version_tests{use super::*;
// A version 1 file (no name) still reads, with a blank name, and the next write is version 2.
#[test]fn version_one_files_read_with_a_blank_name(){
    let mut source=SaveContext::new_game();source.fill_wallet(41);source.player_name=[0xAB;8];
    let mut v2=[0u8;SIZE];encode(&source,&mut v2).unwrap();
    let mut v1=v2[..SIZE_V1].to_vec();v1[8..12].copy_from_slice(&1u32.to_le_bytes());v1[12..16].copy_from_slice(&(SIZE_V1 as u32).to_le_bytes());
    let crc=checksum(&v1[20..]);v1[16..20].copy_from_slice(&crc.to_le_bytes());
    let mut target=SaveContext::new_game();target.player_name=[0xAC;8];decode(&v1,&mut target).unwrap();
    assert_eq!(target.rupees(),41);assert_eq!(target.player_name,[super::super::FILENAME_SPACE;8]);
    decode(&v2,&mut target).unwrap();assert_eq!(target.player_name,[0xAB;8]);
    // A version 2 header on version 1 bytes is refused.
    v1[8..12].copy_from_slice(&2u32.to_le_bytes());assert_eq!(validate(&v1),Err(Error::Version));
}
}
#[cfg(test)]mod crc_tests{use super::*;
// The checksum this codec stored before it used the SDK CRC-32: bitwise, reflected 0xedb88320.
fn bitwise(bytes:&[u8])->u32{let mut crc=!0u32;for &b in bytes{crc^=u32::from(b);for _ in 0..8{crc=(crc>>1)^((0u32.wrapping_sub(crc&1))&0xedb88320);}}!crc}
#[test]fn stored_checksum_is_the_bitwise_crc_on_real_saves(){
    let mut saves=[SaveContext::new_game(),SaveContext::new_game(),SaveContext::new_game(),SaveContext::new_game()];
    saves[1].fill_wallet(41);saves[1].equipment.current=0x1111;
    saves[2].fill_wallet(200);saves[2].health=48;saves[2].inventory.items[3]=7;saves[2].inventory.upgrades=0x0004_0102;saves[2].deaths=9;
    let mut flags=saves[3].enter_scene(0x55).unwrap();flags.set_switch(37,true).unwrap();saves[3].manual_save_scene(0x55,&flags).unwrap();
    for save in &saves{
        let mut bytes=[0u8;SIZE];encode(save,&mut bytes).unwrap();
        assert_eq!(&bytes[16..20],&bitwise(&bytes[20..]).to_le_bytes());
        validate(&bytes).unwrap();
        let mut back=bytes;back[SIZE-1]^=1;assert_eq!(validate(&back),Err(Error::Checksum));
    }
    let data:[u8;300]=core::array::from_fn(|i|(i as u32*61+9) as u8);
    for len in 0..=data.len(){assert_eq!(checksum(&data[..len]),bitwise(&data[..len]),"len {len}");}
}
}
#[cfg(test)]mod c_button_tests{use super::*;
// The Fairy Ocarina on a C button, its inventory slot and the item it displaced on another button survive a write and a cold read.
#[test]fn the_fairy_ocarina_on_a_c_button_survives_a_write_and_a_cold_read(){
let mut source=SaveContext::new_game();source.inventory.items[0]=0x00;source.inventory.items[7]=0x07;source.equipment.button_items=[0x3B,0x07,0x00,0xFF];source.equipment.c_button_slots=[7,0,0xFF];
let mut bytes=[0u8;SIZE];encode(&source,&mut bytes).unwrap();let mut cold=SaveContext::new_game();decode(&bytes,&mut cold).unwrap();
assert_eq!((cold.equipment.button_items,cold.equipment.c_button_slots,cold.inventory.items[7]),([0x3B,0x07,0x00,0xFF],[7,0,0xFF],0x07));
}
}
