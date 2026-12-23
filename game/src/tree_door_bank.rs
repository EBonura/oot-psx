//! Borrowed original shutter object bank, kept until the dungeon arena retires.
use crate::prm::Prm;
pub struct Bank<'a> { pub models:[Prm<'a>;3] }
impl<'a> Bank<'a> {
 /// Parsed once by the Mode owner's kit load, so the parser costs no resident code.
 #[inline(never)]
 #[optimize(size)]
 #[cfg_attr(target_arch="mips",link_section=".overlay.oot_mode.text")]
 pub fn new(bytes:&'a[u8])->Option<Self> {
  if bytes.get(..4)?!=b"DDB1" {return None;}
  let mut at:usize=16;let mut parts=[&[][..];3];
  for (i,part) in parts.iter_mut().enumerate(){
   let off=4+i*4;let size=psx_math::le::get_u32(bytes,off)?as usize;
   *part=bytes.get(at..at.checked_add(size)?)?;at=(at+size+3)&!3;
  }
  if at!=bytes.len(){return None;}
  let models=[Prm::new(parts[0])?,Prm::new(parts[1])?,Prm::new(parts[2])?];
  // door 1, door 2: one texture each; the bars: three.
  if models[0].num_textures==0||models[1].num_textures==0||models[2].num_textures==0{return None;}
  Some(Self{models})
 }
}
