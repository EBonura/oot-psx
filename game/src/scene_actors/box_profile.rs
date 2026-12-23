//! Original En_Box 000A profile bank, module7/chunk131/80488000.
//! Init/Update/Draw/Destroy require a caller lease; no retained cold references.
use crate::{actors::{ActorSystem,Entry,chest},box_actor::{Actor,InitError,OfferInput},chest_clock,
    dyna_owners::Owners,save::{ActiveSceneFlags,SaveContext,item_get::{ItemGet,Contract}},
    skeleton::{Skm,Pose},collision::Col};

#[inline(never)]
#[cfg_attr(target_arch="mips",link_section=".overlay.oot_box.text")]
#[cfg_attr(target_arch="mips",export_name="oot_box_init")]
pub fn init(pool:&mut ActorSystem,dyna:&mut Owners,entry:Entry,room:u8,flags:&ActiveSceneFlags,model:&Skm,collision:&Col,pooled:bool)->Result<Actor,InitError>{Actor::init(pool,dyna,entry,room,flags,model,collision,pooled)}

#[inline(never)]
#[cfg_attr(target_arch="mips",link_section=".overlay.oot_box.text")]
#[cfg_attr(target_arch="mips",export_name="oot_box_destroy")]
pub fn destroy(actor:&mut Actor,pool:&mut ActorSystem,dyna:&mut Owners)->bool{actor.destroy(pool,dyna)}

#[inline(never)]
#[cfg_attr(target_arch="mips",link_section=".overlay.oot_box.text")]
#[cfg_attr(target_arch="mips",export_name="oot_box_request")]
pub fn request(actor:&mut Actor,pool:&ActorSystem,dyna:&Owners,flow:&mut ItemGet,save:&SaveContext,ready:Contract)->Result<Contract,chest::Error>{actor.request_open(pool,dyna,flow,save,ready)}

#[inline(never)]
#[cfg_attr(target_arch="mips",link_section=".overlay.oot_box.text")]
#[cfg_attr(target_arch="mips",export_name="oot_box_update")]
pub fn update(actor:&mut Actor,pool:&ActorSystem,dyna:&mut Owners,flags:&mut ActiveSceneFlags,model:&Skm,ground:Option<i32>)->Result<chest_clock::Events,chest::Error>{actor.update(pool,dyna,flags,model,ground)}

#[inline(never)]
#[cfg_attr(target_arch="mips",link_section=".overlay.oot_box.text")]
#[cfg_attr(target_arch="mips",export_name="oot_box_offer")]
pub fn offer(actor:&Actor,pool:&ActorSystem,dyna:&Owners,player:OfferInput)->bool{actor.offers(pool,dyna,player)}

#[inline(never)]
#[cfg_attr(target_arch="mips",link_section=".overlay.oot_box.text")]
#[cfg_attr(target_arch="mips",export_name="oot_box_draw")]
pub fn draw(actor:&Actor,pool:&ActorSystem,dyna:&Owners,model:&Skm,pose:&mut Pose,slots:&[crate::vram::TexSlot],camera:&psx_gte::math::Mat3I16,translation:[i32;3])->bool{actor.draw(pool,dyna,model,pose,slots,camera,translation)}
