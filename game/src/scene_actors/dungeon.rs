//! The Deku Tree dungeon owner (module 1, WORLD chunk 125, mirror 0x80428000): the room actors that
//! the Forest owner does not carry. One typed root per original actor callback, called under a lease
//! like the Mouth, the Box and the Babas; no root keeps a code or data reference after it returns.
//! Room 0's floor web is the first resident (`web_world.rs`).
use psx_gte::math::Mat3I16;
use crate::{actors::{ActorSystem,Entry,Oact},collision::Col,dyna_owners::{ActorOwner,Owners},prm::Prm,save::ActiveSceneFlags,
 vram::TexSlot,web_world::{self,World as Web},skeleton::{Pose,Skm},dekubaba_bank::Bank,nf::Sq,sword_collision::Quad,
 dekubaba_world::{World as Babas,Output as BabaOut,Error as BabaError,SwordHit,Offer},shield_collision::Frame,player::Player,shield_guard::Guard,player_hit::Hurt,item_hits::ItemHits};
pub const MODULE_ID:u32=1;
pub const CHUNK:u32=125;
pub const LINK:u32=0x80428000;
macro_rules! root {
 ($name:ident,$veneer:ident,$export:literal,($($arg:ident:$ty:ty),*)->$ret:ty,$body:block)=>{
  #[inline(never)]
  #[cfg_attr(target_arch="mips",link_section=".overlay.oot_dungeon.text")]
  #[optimize(size)]
  #[cfg_attr(target_arch="mips",export_name=$export)]
  pub fn $name($($arg:$ty),*)->$ret $body
  #[inline(never)]
  #[no_mangle]
  #[cfg_attr(target_arch="mips",link_section=".text.oot_actor_veneer")]
  pub fn $veneer($($arg:$ty),*)->$ret { $name($($arg),*) }
 };
}
root!(web_init,oot_dungeon_call_web_init,"oot_dungeon_web_init",(pool:&mut ActorSystem,dyna:&mut Owners<'_>,entry:Entry,room:u8,flags:&ActiveSceneFlags,source:&Col<'_>)->Result<Option<Web>,web_world::Error>,{
 Web::init(pool,dyna,entry,room,flags,source)
});
root!(web_update,oot_dungeon_call_web_update,"oot_dungeon_web_update",(world:&mut Option<Web>,pool:&mut ActorSystem,dyna:&mut Owners<'_>,flags:&mut ActiveSceneFlags,input:web_world::Input)->Result<web_world::Output,web_world::Error>,{
 Web::update(world,pool,dyna,flags,input)
});
root!(web_draw,oot_dungeon_call_web_draw,"oot_dungeon_web_draw",(world:&Web,pool:&ActorSystem,floor:&Prm<'_>,floor_slots:&[TexSlot],fragment:&Prm<'_>,fragment_slots:&[TexSlot],camera:&Mat3I16,camera_t:[i32;3])->(),{
 world.draw(pool,floor,floor_slots,fragment,fragment_slots,camera,camera_t)
});
root!(web_destroy,oot_dungeon_call_web_destroy,"oot_dungeon_web_destroy",(world:&mut Option<Web>,pool:&mut ActorSystem,dyna:&mut Owners<'_>)->Result<(),web_world::Error>,{
 Web::destroy(world,pool,dyna)
});
root!(baba_init,oot_dungeon_call_baba_init,"oot_dungeon_baba_init",(pool:&mut ActorSystem,placements:&Oact<'_>,model:&Skm<'_>,room:u8)->Result<Babas,BabaError>,{
 Babas::init(pool,placements,model,room)
});
root!(baba_update,oot_dungeon_call_baba_update,"oot_dungeon_baba_update",(world:&mut Babas,pool:&mut ActorSystem,player:[i32;3],col:Option<&Col<'_>>,model:&Skm<'_>,hits:&mut ItemHits,view:Option<&(Mat3I16,[i32;3],u16)>)->Result<BabaOut,BabaError>,{
 let mut out=BabaOut::default();
 world.update(pool,player,col,model,hits,view,&mut out)?;
 Ok(out)
});
root!(baba_draw,oot_dungeon_call_baba_draw,"oot_dungeon_baba_draw",(world:&mut Babas,pool:&ActorSystem,bank:&Bank<'_>,pose:&mut Pose,camera:&Mat3I16,camera_t:[i32;3],plane:u16)->(),{
 world.draw(pool,bank,pose,camera,camera_t,plane)
});
root!(baba_destroy,oot_dungeon_call_baba_destroy,"oot_dungeon_baba_destroy",(world:&mut Option<Babas>,pool:&mut ActorSystem)->(),{
 Babas::destroy(world,pool)
});
root!(baba_nearest,oot_dungeon_call_baba_nearest,"oot_dungeon_baba_nearest",(world:&Babas,pool:&ActorSystem,quads:&[Option<Quad>;2])->[Option<SwordHit>;2],{
 core::array::from_fn(|i|quads[i].as_ref().and_then(|quad|world.nearest_sword(pool,quad,Sq::MAX)))
});
root!(baba_apply,oot_dungeon_call_baba_apply,"oot_dungeon_baba_apply",(world:&mut Babas,pool:&ActorSystem,hit:SwordHit)->bool,{
 world.register_sword(pool,hit)
});
root!(baba_contacts,oot_dungeon_call_baba_contacts,"oot_dungeon_baba_contacts",(world:&mut Babas,pool:&ActorSystem,frame:Frame,player:&mut Player,guard:&mut Guard,hurt:&mut Hurt)->(),{
 world.publish_player_contacts(pool,frame,player,guard,hurt)
});
root!(baba_offer,oot_dungeon_call_baba_offer,"oot_dungeon_baba_offer",(world:&Babas,pool:&ActorSystem,player_q8:[i32;3])->Option<Offer>,{
 world.offered(pool,player_q8)
});
root!(baba_parent,oot_dungeon_call_baba_parent,"oot_dungeon_baba_parent",(world:&mut Babas,pool:&ActorSystem,offer:Offer)->bool,{
 world.parent(pool,offer)
});
root!(elf_navi,oot_dungeon_call_elf_navi,"oot_dungeon_elf_navi",(navi:&mut crate::navi::Navi,pool:&mut ActorSystem,spots:&[u8],room:u8,flags:&mut ActiveSceneFlags,link:&Player,focus:Option<ActorOwner>,door:bool,eggs:Option<&crate::goma_eggs::Eggs>)->(),{
 let talking=link.talk_actor()==Some(crate::navi::TALK_HANDLE);
 let lock=focus.and_then(|key|pool.navi_lock_entry(key));
 let text=lock.map(|entry|{
     let egg=eggs.and_then(|set|{
         let brood=&set.brood;
         let key=focus?;
         let i=brood.owners.iter().position(|owner|*owner==key)?;
         Some(brood.larvae[i].as_ref()?.egg)
     });
     crate::navi::lock_message(entry,egg)
 });
 navi.elf_spots(spots,room,flags,link.pos,talking,text,door);
 // The Elf_Msg2 spots update after Navi (ACTORCAT_BG): the one Link targets offered her text when it is hers.
 let offered=lock.is_some_and(|e|e.id==crate::actors::ELF_MSG2&&!navi.forced()&&navi.text_id()==0x100+(e.params&0xFF));
 pool.elf_msg2_update(flags,focus,talking,offered)
});

pub const WEB_INIT:u32=0;pub const WEB_UPDATE:u32=1;pub const WEB_DRAW:u32=2;pub const WEB_DESTROY:u32=3;
pub const BABA_INIT:u32=4;pub const BABA_UPDATE:u32=5;pub const BABA_DRAW:u32=6;pub const BABA_DESTROY:u32=7;
pub const BABA_NEAREST:u32=8;pub const BABA_APPLY:u32=9;pub const BABA_CONTACTS:u32=10;pub const BABA_OFFER:u32=11;pub const BABA_PARENT:u32=12;
pub const ELF_NAVI:u32=13;
pub const CALL_COUNT:usize=14;
use psx_residency::arena::{PackedDescriptor,PackedCall};
#[used]
#[no_mangle]
#[link_section=".data.oot_actor_metadata"]
pub static mut OOT_DUNGEON_DESCRIPTOR:PackedDescriptor=PackedDescriptor{words:0,id:0,linked:0,checksum:0,calls:0};
#[used]
#[no_mangle]
#[link_section=".data.oot_actor_metadata"]
pub static mut OOT_DUNGEON_CALLS:[PackedCall;CALL_COUNT]=[PackedCall{selector:0,site:0,offset:0};CALL_COUNT];
pub unsafe fn publication()->super::consumer::Publication{
 super::consumer::Publication::new(core::ptr::addr_of!(OOT_DUNGEON_DESCRIPTOR).read_volatile(),
 core::ptr::addr_of!(OOT_DUNGEON_CALLS).cast(),CALL_COUNT)
}
