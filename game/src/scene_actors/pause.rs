//! The Pause owner (module 22, WORLD chunk 147, mirror 0x80558000): the pause menu's code (`pause`, `pause_ui`, the brightness
//! row, Link's equipment-page portrait). Installed right after the HUD owner at the start of play and kept installed with every
//! gameplay owner (`layout.rs`: it is in every live group), so opening, using and closing the pause reads nothing from the disc.
//! Its art is in VRAM all session (`pause_ui::Ui::upload_art`, run by the Mode image at an area load), its frozen frame in the
//! storage owned by `pause_ui::Ui::open` until closing.
pub const MODULE_ID:u32=22;
pub const CHUNK:u32=147;
pub const LINK:u32=0x80558000;
macro_rules! root {
 ($name:ident,$veneer:ident,$export:literal,($($arg:ident:$ty:ty),*)->$ret:ty,$body:block)=>{
  #[inline(never)]
  #[cfg_attr(target_arch="mips",link_section=".overlay.oot_pause.text")]
  #[optimize(size)]
  #[cfg_attr(target_arch="mips",export_name=$export)]
  pub fn $name($($arg:$ty),*)->$ret $body
  #[inline(never)]
  #[no_mangle]
  #[cfg_attr(target_arch="mips",link_section=".text.oot_actor_veneer")]
  pub fn $veneer($($arg:$ty),*)->$ret { $name($($arg),*) }
 };
}
/// Start pressed: save the frame and prepare the page. False keeps the game running.
root!(pause_open,oot_pause_call_open,"oot_pause_open",(ui:&mut crate::pause_ui::Ui,page:crate::pause::Page,fb:&psx_gpu::framebuf::FrameBuffer,
    frame:crate::pause_ui::Source)->bool,{ui.open(page,fb,frame)});
/// One pause frame: the frozen frame, the box of pages, Link on the equipment page, and the brightness setting over all of it.
root!(pause_draw,oot_pause_call_draw,"oot_pause_draw",(ui:&mut crate::pause_ui::Ui,pause:&crate::pause::Pause,save:&crate::save::SaveContext,
    age:crate::pause::Age,fb:&psx_gpu::framebuf::FrameBuffer,child:Option<&crate::skeleton::Skm<'_>>,eyes:u8,scene:crate::scene_runtime::SceneId)->(),{
    ui.draw(pause,save,age,fb);
    if pause.owns_input() && pause.page==crate::pause::Page::Equipment && pause.turn().is_none() && pause.pitch()==0 && pause.flip()==0{
        if let (Some(child),Some(table))=(child,ui.joint_table(save.equipment.current>>4&15)){
            crate::draw_pause_portrait(fb,child,table,eyes,scene);
        }
    }
    ui.present_brightness();
});
/// One pause tick (the cursor, pages, equipping, the brightness row, the save prompt). True when the pause has closed.
root!(pause_tick,oot_pause_call_tick,"oot_pause_tick",(pause:&mut crate::pause::Pause,input:crate::pause::Input,save:&mut crate::save::SaveContext,
    age:crate::pause::Age,file:crate::manual_save::File<'_>)->bool,{
    // Yes asked for the file on the last tick, and that frame (SAVING) is on screen: write it now, before this tick's input.
    if core::mem::take(&mut pause.save_request){pause.save_result(crate::manual_save::save_file(save,file).is_ok());}
    let rebase=pause.update(input,save,age);
    if pause.brightness_step!=0{crate::brightness::step(core::mem::take(&mut pause.brightness_step));}
    if core::mem::take(&mut pause.brightness_commit){crate::brightness::save();}
    rebase
});
/// The save prompt after a death: the same file writer, its answer (false when the card refused it) given to the prompt.
root!(pause_save,oot_pause_call_save,"oot_pause_save",(save:&mut crate::save::SaveContext,file:crate::manual_save::File<'_>,
    over:&mut crate::game_over::GameOver)->(),{
    over.save_result(crate::manual_save::save_file(save,file).is_ok())
});
root!(pause_close,oot_pause_call_close,"oot_pause_close",(ui:&mut crate::pause_ui::Ui)->(),{ui.close()});
pub const OPEN:u32=0;
pub const DRAW:u32=1;
pub const TICK:u32=2;
pub const CLOSE:u32=3;
pub const SAVE:u32=4;
pub const CALL_COUNT:usize=5;
use psx_residency::arena::{PackedDescriptor,PackedCall};
#[used]
#[no_mangle]
#[link_section=".data.oot_actor_metadata"]
pub static mut OOT_PAUSE_DESCRIPTOR:PackedDescriptor=PackedDescriptor{words:0,id:0,linked:0,checksum:0,calls:0};
#[used]
#[no_mangle]
#[link_section=".data.oot_actor_metadata"]
pub static mut OOT_PAUSE_CALLS:[PackedCall;CALL_COUNT]=[PackedCall{selector:0,site:0,offset:0};CALL_COUNT];
pub unsafe fn publication()->super::consumer::Publication{
 super::consumer::Publication::new(core::ptr::addr_of!(OOT_PAUSE_DESCRIPTOR).read_volatile(),
 core::ptr::addr_of!(OOT_PAUSE_CALLS).cast(),CALL_COUNT)
}
