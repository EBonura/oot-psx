//! Original Demo_Tre_Lgt00AA: module10/code146/mirror804B8000, actual append8.
//! Init attaches category7 in the SAME ActorSystem; admitted Destroy releases
//! that exact child/parent generation pair. No second actor pool.
//! Copied samples are produced by validated shared pool/Box services, never
//! cached actor pointers or cross-cold Box calls from the child.
use crate::{
    actors::{ActorSystem, Entry},
    chest_light::{Events, Light},
    chest_light_bank::{Resources, Workspace},
    chest_light_draw,
    dyna_owners::ActorOwner,
};

#[derive(Clone, Copy)]
pub struct ParentFrame {
    pub owner: ActorOwner,
    pub frame_q12: i32,
    pub speed_q12: i32,
}
pub struct World {
    owner: ActorOwner,
    parent: ActorOwner,
    room: u8,
    position: [i32; 3],
    rotation: [i16; 3],
    pub light: Light,
}
impl World {
    #[inline(always)]
    pub fn owner(&self) -> ActorOwner {
        self.owner
    }
    #[inline(always)]
    pub fn parent(&self) -> ActorOwner {
        self.parent
    }
    #[inline(always)]
    pub fn position(&self)->[i32;3]{self.position}
    #[inline(always)]
    pub fn room(&self) -> u8 {
        self.room
    }
}

#[inline(never)]
#[cfg_attr(
    target_arch = "mips",
    link_section = ".overlay.oot_treasure_light.text"
)]
#[cfg_attr(target_arch = "mips", export_name = "oot_treasure_light_init")]
pub fn init(
    pool: &mut ActorSystem,
    entry: Entry,
    room: u8,
    parent: ActorOwner,
    position: [i32; 3],
    rotation: [i16; 3],
    resources: &Resources,
) -> Option<World> {
    if entry.id != 0x00aa
        || entry.params != 0xffff
        || parent.profile != 0x000a
        || resources.curve.limbs() != 14
        || resources.geometry.model.num_chunks != 5
    {
        return None;
    }
    // All resource validation precedes attachment: failure publishes no child.
    let owner = pool.bind_treasure_light_child(entry, room, parent)?;
    let mut light = Light::empty();
    light.spawn();
    Some(World {
        owner,
        parent,
        room,
        position,
        rotation,
        light,
    })
}

/// GPU must be drained by the shared caller BEFORE this root. This root then
/// clears the actual material slots/loan before shared parent/category/slot
/// generation release. Pause calls the same material-clear path but preserves
/// World/Light; scene/room teardown calls Destroy and then releases the slot.
#[inline(never)]
#[cfg_attr(
    target_arch = "mips",
    link_section = ".overlay.oot_treasure_light.text"
)]
#[cfg_attr(target_arch = "mips", export_name = "oot_treasure_light_destroy")]
pub fn destroy(pool: &mut ActorSystem, world: &mut World, workspace: &mut Workspace) -> bool {
    if pool.treasure_light_parent(world.owner) != Some(world.parent) {
        return false;
    }
    // Drain here as well: the temporal invariant is executable, not a comment.
    psx_gpu::wait_idle();
    workspace.clear_materials();
    world.light = Light::empty();
    pool.release_treasure_light_after_destroy(world.owner, world.parent)
}

/// Native categoryITEMACTION executes BEFORE parentCHEST. A missing/changed
/// parent never grants a frame10 trigger; after ANIMATE starts, its own356
/// clock continues independently even when the parent finishes its opening.
#[inline(never)]
#[cfg_attr(
    target_arch = "mips",
    link_section = ".overlay.oot_treasure_light.text"
)]
#[cfg_attr(target_arch = "mips", export_name = "oot_treasure_light_update")]
pub fn update(
    world: &mut World,
    pool: &mut ActorSystem,
    parent: Option<ParentFrame>,
) -> Option<Events> {
    if !pool.treasure_light_alive(world.owner) {
        return None;
    }
    let live_parent = pool.treasure_light_live_parent(world.owner);
    let sample = parent.filter(|p| Some(p.owner) == live_parent && p.owner == world.parent);
    let events = match sample {
        Some(p) => world.light.update(p.frame_q12, p.speed_q12),
        None => world.light.update(0, 0),
    };
    if events.finished {
        pool.kill_treasure_light_child(world.owner);
    }
    Some(events)
}

/// Native00AA disables UPDATE culling only. The actual shared culling producer
/// supplies draw eligibility; do not replace it with room-active=true.
#[inline(never)]
#[cfg_attr(
    target_arch = "mips",
    link_section = ".overlay.oot_treasure_light.text"
)]
#[cfg_attr(target_arch = "mips", export_name = "oot_treasure_light_draw")]
pub fn draw(
    world: &World,
    pool: &ActorSystem,
    inside_culling_volume: bool,
    resources: &Resources,
    workspace: &mut Workspace,
    gameplay_frame: u32,
    camera: &psx_gte::math::Mat3I16,
    translation: [i32; 3],
) -> bool {
    if !pool.treasure_light_alive(world.owner) {
        return false;
    }
    if !inside_culling_volume || !world.light.visible() {
        return true;
    }
    let Some(compositor) = workspace.compositor.as_ref() else {
        return false;
    };
    chest_light_draw::draw(
        &world.light,
        &resources.curve,
        &resources.geometry,
        workspace.transforms,
        workspace.vertices,
        compositor,
        workspace.strip,
        gameplay_frame,
        workspace.slots,
        camera,
        translation,
        world.position,
        world.rotation,
    )
}

macro_rules! veneer {
 ($name:ident,$root:ident,($($arg:ident:$ty:ty),*)->$ret:ty)=>{
  #[inline(never)] #[no_mangle]
  #[cfg_attr(target_arch="mips",link_section=".text.oot_actor_veneer")]
  pub fn $name($($arg:$ty),*)->$ret{$root($($arg),*)}
 };
}
veneer!(oot_treasure_light_call_init,init,(pool:&mut ActorSystem,entry:Entry,room:u8,parent:ActorOwner,position:[i32;3],rotation:[i16;3],resources:&Resources)->Option<World>);
veneer!(oot_treasure_light_call_destroy,destroy,(pool:&mut ActorSystem,world:&mut World,workspace:&mut Workspace)->bool);
veneer!(oot_treasure_light_call_update,update,(world:&mut World,pool:&mut ActorSystem,parent:Option<ParentFrame>)->Option<Events>);
veneer!(oot_treasure_light_call_draw,draw,(world:&World,pool:&ActorSystem,inside_culling_volume:bool,resources:&Resources,workspace:&mut Workspace,gameplay_frame:u32,camera:&psx_gte::math::Mat3I16,translation:[i32;3])->bool);
pub const INIT:u32=0;
pub const DESTROY:u32=1;
pub const UPDATE:u32=2;
pub const DRAW:u32=3;
pub const CALL_COUNT:usize=4;
use psx_residency::arena::{PackedCall,PackedDescriptor};
#[used] #[no_mangle] #[link_section=".data.oot_actor_metadata"]
pub static mut OOT_TREASURE_LIGHT_DESCRIPTOR:PackedDescriptor=PackedDescriptor{words:0,id:0,linked:0,checksum:0,calls:0};
#[used] #[no_mangle] #[link_section=".data.oot_actor_metadata"]
pub static mut OOT_TREASURE_LIGHT_CALLS:[PackedCall;CALL_COUNT]=[PackedCall{selector:0,site:0,offset:0};CALL_COUNT];
pub unsafe fn publication()->super::consumer::Publication{
 super::consumer::Publication::new(core::ptr::addr_of!(OOT_TREASURE_LIGHT_DESCRIPTOR).read_volatile(),core::ptr::addr_of!(OOT_TREASURE_LIGHT_CALLS).cast(),CALL_COUNT)
}
