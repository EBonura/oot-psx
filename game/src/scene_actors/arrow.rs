//! The Arrow owner (module 20, WORLD chunk 141, mirror 0x80538000): `Attention_Draw`'s arrow over `arrowHoverActor`
//! (`attention_arrow`: the hover actor's lookup and the facets). Its own small image, installed right after the Camera owner in the
//! scenes that run the attention search (Kokiri Forest, the Deku Tree, Gohma's lair; `layout.rs`), so the Forest image, whose
//! unprofiled twin link has little window left, does not carry it. One typed root, the draw, called once the frame's overlay is
//! built; the resident `attention_arrow::present` draws its triangles before the HUD when that frame is presented.
pub const MODULE_ID:u32=20;
/// Just after the Camera's chunk (139) in the pack: both are read by one request, the Camera's package first (`Consumer::ensure` of the Camera brings it wherever the Forest owner is).
pub const CHUNK:u32=141;
pub const LINK:u32=0x80538000;
macro_rules! root {
 ($name:ident,$veneer:ident,$export:literal,($($arg:ident:$ty:ty),*)->$ret:ty,$body:block)=>{
  #[inline(never)]
  #[cfg_attr(target_arch="mips",link_section=".overlay.oot_arrow.text")]
  #[optimize(size)]
  #[cfg_attr(target_arch="mips",export_name=$export)]
  pub fn $name($($arg:$ty),*)->$ret $body
  #[inline(never)]
  #[no_mangle]
  #[cfg_attr(target_arch="mips",link_section=".text.oot_actor_veneer")]
  pub fn $veneer($($arg:$ty),*)->$ret { $name($($arg),*) }
 };
}
/// The arrow's triangles into the overlay of the frame being built, seen through its camera; none when the actor is gone.
root!(arrow_draw,oot_arrow_call_draw,"oot_arrow_draw",(hover:crate::dyna_owners::ActorOwner,actors:&crate::attention_arrow::Actors<'_>,
    o:&mut crate::Overlay<'_>)->(),{
 let projection=crate::attention_frame::Projection{rotation:o.cam.0.m,translation:o.cam.1,plane:o.plane as u16};
 match actors.find(hover){Some(target)=>crate::attention_arrow::draw(target,o.tick,projection,&mut o.arrow),None=>o.arrow.count=0}
});
pub const DRAW:u32=0;
pub const CALL_COUNT:usize=1;
use psx_residency::arena::{PackedDescriptor,PackedCall};
#[used]
#[no_mangle]
#[link_section=".data.oot_actor_metadata"]
pub static mut OOT_ARROW_DESCRIPTOR:PackedDescriptor=PackedDescriptor{words:0,id:0,linked:0,checksum:0,calls:0};
#[used]
#[no_mangle]
#[link_section=".data.oot_actor_metadata"]
pub static mut OOT_ARROW_CALLS:[PackedCall;CALL_COUNT]=[PackedCall{selector:0,site:0,offset:0};CALL_COUNT];
pub unsafe fn publication()->super::consumer::Publication{
 super::consumer::Publication::new(core::ptr::addr_of!(OOT_ARROW_DESCRIPTOR).read_volatile(),
 core::ptr::addr_of!(OOT_ARROW_CALLS).cast(),CALL_COUNT)
}
