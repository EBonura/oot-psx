//! Frame presentation owner retained across gameplay and modal transitions.
//! Captured Overlay/message loans end before their source arena can retire.
use psx_residency::arena::{PackedCall,PackedDescriptor};
pub const MODULE_ID:u32=14;
pub const CHUNK:u32=144;
pub const LINK:u32=0x804f8000;
pub const DRAW:u32=0;
pub const MESSAGE:u32=1;
pub const PANORAMA_UPLOAD:u32=2;
pub const PANORAMA_DRAW:u32=3;
pub const CALL_COUNT:usize=4;
#[used] #[no_mangle]
#[cfg_attr(target_arch="mips",link_section=".data.oot_actor_publication")]
pub static mut OOT_HUD_DESCRIPTOR:PackedDescriptor=PackedDescriptor{words:0,id:0,linked:0,checksum:0,calls:0};
#[used] #[no_mangle]
#[cfg_attr(target_arch="mips",link_section=".data.oot_actor_publication")]
pub static mut OOT_HUD_CALLS:[PackedCall;CALL_COUNT]=[PackedCall{selector:0,site:0,offset:0};CALL_COUNT];
pub unsafe fn publication()->super::consumer::Publication{
 super::consumer::Publication::new(core::ptr::addr_of!(OOT_HUD_DESCRIPTOR).read_volatile(),core::ptr::addr_of!(OOT_HUD_CALLS).cast(),CALL_COUNT)
}
#[inline(never)]
#[cfg_attr(target_arch="mips",link_section=".overlay.oot_hud.text")]
#[cfg_attr(target_arch="mips",export_name="oot_hud_draw")]
pub fn draw(overlay:&crate::Overlay<'_>){crate::draw_overlay(overlay)}
#[inline(never)]
#[cfg_attr(target_arch="mips",link_section=".overlay.oot_hud.text")]
#[cfg_attr(target_arch="mips",export_name="oot_hud_message")]
pub fn message(message:&crate::message::Message<'_>,revealed:usize,age:u32,await_input:bool,choice:Option<u8>){
 crate::message::draw_owned(message,revealed,age,await_input,choice)
}
#[inline(never)]
#[cfg_attr(target_arch="mips",link_section=".overlay.oot_hud.text")]
#[cfg_attr(target_arch="mips",export_name="oot_hud_panorama_upload")]
pub fn panorama_upload(page_x:u16,chunk:u32){crate::panorama::upload(page_x,chunk)}
#[inline(never)]
#[cfg_attr(target_arch="mips",link_section=".overlay.oot_hud.text")]
#[cfg_attr(target_arch="mips",export_name="oot_hud_panorama_draw")]
pub fn panorama_draw(view:&psx_gte::math::Mat3I16,page_x:u16){crate::panorama::draw(view,page_x)}
