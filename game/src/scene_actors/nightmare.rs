//! The Nightmare owner (module 17, WORLD chunk 225, mirror 0x80518000): the drawing and cue code of the new game's Hyrule Field nightmare
//! beat (`intro::run_nightmare` and what only it calls: rain, torches and their flames, the chain, the riders' channels).
//! The beat's assets (field, two horses, three riders, the chain) leave the loader arena about 98 KB, so this image is a small owner of its
//! own, admitted alone for the beat (`layout.rs`, its own live group), not part of the Forest owner, whose 64 KB window would need up to
//! twice that. One typed root, called under a lease like the Gohma owner's.
pub const MODULE_ID: u32 = 17;
pub const CHUNK: u32 = 225;
pub const LINK: u32 = 0x80518000;
macro_rules! root {
 ($name:ident,$veneer:ident,$export:literal,($($arg:ident:$ty:ty),*),$body:block)=>{
  #[inline(never)]
  #[cfg_attr(target_arch="mips",link_section=".overlay.oot_nightmare.text")]
  #[optimize(size)]
  #[cfg_attr(target_arch="mips",export_name=$export)]
  pub fn $name($($arg:$ty),*) $body
  #[inline(never)]
  #[no_mangle]
  #[cfg_attr(target_arch="mips",link_section=".text.oot_actor_veneer")]
  pub fn $veneer($($arg:$ty),*) { $name($($arg),*) }
 };
}
/// The beat's arguments, passed as one reference so the resident veneer stays tiny.
pub struct Args<'a>{
 pub fb:&'a mut crate::FrameBuffer,pub field:&'a crate::Prm<'a>,
 pub zelda_horse:Option<&'a crate::skin::PrmSkin<'a>>,pub ganon_horse:Option<&'a crate::skin::PrmSkin<'a>>,
 /// The horses' shared skinning workspace (`PrmSkin::pose`), reserved in the loader arena with the beat's assets.
 pub skin_ws:&'a mut [u32],
 pub zelda:Option<&'a crate::skeleton::Skm<'a>>,pub impa:Option<&'a crate::skeleton::Skm<'a>>,pub ganondorf:Option<&'a crate::skeleton::Skm<'a>>,
 pub link:Option<&'a crate::skeleton::Skm<'a>>,
 /// The drawbridge, uploaded with the actors.
 pub drawbridge:Option<&'a crate::Prm<'a>>,pub env:Option<&'a crate::env::Env<'a>>,pub sky:Option<&'a crate::env::Sky<'a>>,
}
// The test builds without the prologue never run the beat; there the root is empty, so the beat's resident callees stay out of the image.
root!(nightmare_run,oot_nightmare_call_run,"oot_nightmare_run",(a:&mut Args<'_>),{
 // The actors' textures go up first (the upload is this image's code: the beat is its one user).
 #[cfg(not(any(feature="roomtest",feature="skipprologue")))]
 if let (Some(zh),Some(gh),Some(z),Some(i),Some(g))=(a.zelda_horse,a.ganon_horse,a.zelda,a.impa,a.ganondorf){
  crate::vram::upload_nightmare_actors(zh.base(),gh.base(),z,i,g,a.drawbridge,a.link);
 }
 #[cfg(not(any(feature="roomtest",feature="skipprologue")))]
 // The camera blob is this image's rodata (main.rs HYRULE_FIELD_NIGHTMARE_CS), addressed here so the image's fixups relocate it.
 crate::intro::run_nightmare(a.fb,a.field,&crate::HYRULE_FIELD_NIGHTMARE_CS.0,a.zelda_horse,a.ganon_horse,&mut *a.skin_ws,a.zelda,a.impa,a.ganondorf,a.link,a.env,a.sky);
 #[cfg(any(feature="roomtest",feature="skipprologue"))]
 core::hint::black_box(a);
});

pub const RUN:u32=0;
pub const CALL_COUNT:usize=1;
use psx_residency::arena::{PackedDescriptor,PackedCall};
#[used]
#[no_mangle]
#[link_section=".data.oot_actor_metadata"]
pub static mut OOT_NIGHTMARE_DESCRIPTOR:PackedDescriptor=PackedDescriptor{words:0,id:0,linked:0,checksum:0,calls:0};
#[used]
#[no_mangle]
#[link_section=".data.oot_actor_metadata"]
pub static mut OOT_NIGHTMARE_CALLS:[PackedCall;CALL_COUNT]=[PackedCall{selector:0,site:0,offset:0};CALL_COUNT];
pub unsafe fn publication()->super::consumer::Publication{
 // The root stays linked in builds that never call it (the plan and the package expect it).
 core::hint::black_box(oot_nightmare_call_run as fn(&mut Args<'_>));
 super::consumer::Publication::new(core::ptr::addr_of!(OOT_NIGHTMARE_DESCRIPTOR).read_volatile(),
 core::ptr::addr_of!(OOT_NIGHTMARE_CALLS).cast(),CALL_COUNT)
}
