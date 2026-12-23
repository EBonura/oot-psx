//! The Prologue owner (module 28, WORLD chunk 114, mirror 0x805B8000): the new game's three prologue beats, Link's House sleep
//! narration (`gLinkHouseIntroSleepCs`), the flight over Kokiri Forest (`gKokiriForestIntroNaviFlyingCs`) and Navi waking Link
//! (`gLinkHouseIntroWakeUpCs`), with their drawing, their script text (`cs_text`), Navi's cutscene flight (`navi_cs`) and the flight
//! villagers' looks. Its own image so the Forest owner keeps room for gameplay code: main.rs `scoped_opening!` installs it for one
//! beat beside the HUD, Pause and Forest owners (`layout.rs` group 9) and retires it at the beat's end.
pub const MODULE_ID:u32=28;
pub const CHUNK:u32=114;
pub const LINK:u32=0x805B8000;
use crate::{actors::ActorSystem,skeleton::Skm};
macro_rules! root {
 ($name:ident,$veneer:ident,$export:literal,($($arg:ident:$ty:ty),*)->$ret:ty,$body:block)=>{
  #[inline(never)]
  #[cfg_attr(target_arch="mips",link_section=".overlay.oot_prologue.text")]
  #[cfg_attr(target_arch="mips",export_name=$export)]
  pub fn $name($($arg:$ty),*)->$ret $body
  #[inline(never)]
  #[no_mangle]
  #[cfg_attr(target_arch="mips",link_section=".text.oot_actor_veneer")]
  pub fn $veneer($($arg:$ty),*)->$ret { $name($($arg),*) }
 };
}
// The flight over Kokiri Forest (beat 3), then the wake-up (beat 4); the sleep narration (beat 1) runs before the nightmare.
root!(opening_navi,oot_prologue_call_opening_navi,"oot_prologue_opening_navi",(fb:&mut crate::FrameBuffer,prm:&crate::Prm,tree:Option<&crate::Prm>,sky:crate::Backdrop,
 props:Option<&ActorSystem>,gossip:Option<&crate::Prm>,grass:Option<&crate::Prm>,
 bush:Option<&crate::Prm>,stump:Option<&crate::Prm>,sign:Option<&crate::Prm>,boy:Option<&Skm>,girl:Option<&Skm>,mido:Option<&Skm>,mouth:Option<&crate::Prm>)->(),{
 // The flight draws room 0 on its own layer: the village's grass, bushes and Gossip Stone are not in it.
 let _=(gossip,grass,bush,stump);
 crate::play_kokiri_navi_opening(fb,prm,tree,sky,props,sign,boy,girl,mido,mouth)
});
root!(opening_wakeup,oot_prologue_call_opening_wakeup,"oot_prologue_opening_wakeup",(fb:&mut crate::FrameBuffer,bg:&crate::bg::Background,
 skm:Option<&Skm>,blob:&[u8])->(),{
 // The wake-up layer of Link's House (cutscene layer 4) names the House's own theme, sequence 31; it is the
 // end of the new game's prologue: play starts in the House under the same song (a test start in Kokiri Forest starts its music).
 // The flight's sound set stays through the wake-up (Navi's "Listen!" in her first text is in it); the forest's play sounds are
 // read over it as play starts, the song playing on.
 crate::music::play(crate::music::Cue::LinkHouse);
 crate::play_links_house_wakeup_intro(fb,bg,skm,blob);
 crate::music::cut_now(crate::music::CUT_OFF);
 crate::music::release_scene();
});
root!(opening_sleep,oot_prologue_call_opening_sleep,"oot_prologue_opening_sleep",(fb:&mut crate::FrameBuffer,bg:&crate::bg::Background,
 skm:Option<&Skm>)->(),{crate::play_links_house_sleep_intro(fb,bg,skm,&crate::LINKHOME_SLEEP_CS.0)});
pub const OPENING_NAVI:u32=0;
pub const OPENING_WAKEUP:u32=1;
pub const OPENING_SLEEP:u32=2;
pub const CALL_COUNT:usize=3;
use psx_residency::arena::{PackedDescriptor,PackedCall};
#[used]
#[no_mangle]
#[link_section=".data.oot_actor_metadata"]
pub static mut OOT_PROLOGUE_DESCRIPTOR:PackedDescriptor=PackedDescriptor{words:0,id:0,linked:0,checksum:0,calls:0};
#[used]
#[no_mangle]
#[link_section=".data.oot_actor_metadata"]
pub static mut OOT_PROLOGUE_CALLS:[PackedCall;CALL_COUNT]=[PackedCall{selector:0,site:0,offset:0};CALL_COUNT];
pub unsafe fn publication()->super::consumer::Publication{
 super::consumer::Publication::new(core::ptr::addr_of!(OOT_PROLOGUE_DESCRIPTOR).read_volatile(),
 core::ptr::addr_of!(OOT_PROLOGUE_CALLS).cast(),CALL_COUNT)
}
