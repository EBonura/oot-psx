//! Publication for the original Player focused-action code partition.
//! Numeric state remains in Player; animation views are synchronous loans.
use psx_residency::arena::{PackedCall,PackedDescriptor};
pub const MODULE_ID:u32=13;
pub const CHUNK:u32=143;
pub const LINK:u32=0x804e8000;
pub const UPDATE:u32=0;
pub const POSE:u32=1;
pub const CALL_COUNT:usize=5;
#[used] #[no_mangle]
#[cfg_attr(target_arch="mips",link_section=".data.oot_actor_publication")]
pub static mut OOT_PLAYER_ACTION_DESCRIPTOR:PackedDescriptor=PackedDescriptor{words:0,id:0,linked:0,checksum:0,calls:0};
#[used] #[no_mangle]
#[cfg_attr(target_arch="mips",link_section=".data.oot_actor_publication")]
pub static mut OOT_PLAYER_ACTION_CALLS:[PackedCall;CALL_COUNT]=[PackedCall{selector:0,site:0,offset:0};CALL_COUNT];
pub unsafe fn publication()->super::consumer::Publication{
 super::consumer::Publication::new(core::ptr::addr_of!(OOT_PLAYER_ACTION_DESCRIPTOR).read_volatile(),core::ptr::addr_of!(OOT_PLAYER_ACTION_CALLS).cast(),CALL_COUNT)
}
