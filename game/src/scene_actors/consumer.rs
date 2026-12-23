//! Same supported SDK transport/registry as the frozen Forest/Shop consumer.
//! Publications are SAME-final-link resident metadata, never cold callbacks.
use super::{admission::{Banks,Error,Scene,SiteRange,MAX_LEASE_CALLS,MAX_MIXED_CALLS,CallRequest},layout::Class,typed_callback};
use crate::loader::{self,ActorWorkspace};
use psx_residency::{arena::{PackedDescriptor,PackedCall,Descriptor},overlay};
#[derive(Clone,Copy)]
pub struct Publication{pub descriptor:PackedDescriptor,pub records:*const PackedCall,pub count:usize}
impl Publication{
 /// # Safety
 /// Records must be this runtime's live resident published table. No cold
 /// pointer/table or earlier compilation may be supplied. The central same-link
 /// publisher is the authority for every selector/site/export pairing. This
 /// resident table is immutable for the complete Consumer lifetime.
 pub const unsafe fn new(descriptor:PackedDescriptor,records:*const PackedCall,count:usize)->Self{Self{descriptor,records,count}}
 fn valid(self,scene:Scene)->bool{let d=self.descriptor;d.words!=0&&d.id==scene.module_id()&&d.linked!=0&&d.calls==self.count as u32&&self.count!=0&&!self.records.is_null()&&self.records as usize&3==0}
 fn record(self,index:usize)->Option<PackedCall>{if index>=self.count{return None;}Some(unsafe{self.records.add(index).read_volatile()})}
}
fn chunk(scene:Scene)->u32{match scene{Scene::Forest=>23,Scene::Shop=>24,Scene::Dungeon=>125,Scene::Mode=>126,Scene::Player=>129,Scene::Treemouth=>133,Scene::Box=>131,Scene::Karebaba=>130,Scene::TreasureLight=>146,Scene::Camera=>super::camera_profile::CHUNK,Scene::CollisionEngine=>super::collision_engine::CHUNK,Scene::PlayerAction=>143,Scene::Hud=>144,Scene::Skulltula=>super::skulltula::CHUNK,Scene::Skullwall=>super::skullwall::CHUNK,Scene::Door=>145,Scene::Gohma=>207,Scene::Nightmare=>225,Scene::Puzzles=>233,Scene::Arrow=>super::arrow::CHUNK,Scene::Pause=>super::pause::CHUNK,Scene::Lift=>super::lift::CHUNK,Scene::Villager=>super::villager::CHUNK,Scene::World=>super::world::CHUNK,Scene::Room=>super::room::CHUNK,Scene::Dive=>super::dive::CHUNK,Scene::Sword=>super::sword::CHUNK,Scene::Prologue=>super::prologue::CHUNK,Scene::Eggs=>super::eggs::CHUNK,Scene::Story=>super::story::CHUNK,Scene::Ocarina=>super::ocarina::CHUNK}}
/// The owner installed with `scene` from the same read (`loader::read_into`: its chunk is the one just after `scene`'s, so the read
/// brings `scene`'s package first and it installs first, as `layout.rs` lays them out) and retired with it, and the owner whose
/// presence brings it: the Arrow owner comes with the Camera's in every scene that has the Forest owner (the attention search's
/// scenes; `layout.rs`), which is installed before both.
const fn companion(scene:Scene)->Option<(Scene,Scene)>{match scene{Scene::Camera=>Some((Scene::Arrow,Scene::Forest)),Scene::Lift=>Some((Scene::Villager,Scene::Forest)),_=>None}}
const _:()=assert!(super::camera_profile::CHUNK+1==super::sword::CHUNK&&super::sword::CHUNK+1==super::arrow::CHUNK&&super::lift::CHUNK+1==super::villager::CHUNK&&super::arrow::CHUNK+1==super::world::CHUNK);
/// One package's header checked against its publication, before anything of the package is placed (the SDK then checks the
/// whole package's checksum against the same descriptor before it publishes: `Registry::finish_stream`).
#[inline(never)]
#[optimize(size)]
fn check_header(scene:Scene,p:Publication,sites:SiteRange,header:&[u32])->Result<(),Error>{
 if !p.valid(scene){return Err(Error::Metadata);}
 let d=p.descriptor;
 let header=header.get(..5).ok_or(Error::Metadata)?;
 let image=header[2] as usize;
 if header[0]!=overlay::MAGIC_ANYWHERE||header[1]!=d.id||header[4]==0
  ||5usize.checked_add(image).and_then(|n|n.checked_add(header[3] as usize))!=Some(d.words as usize){return Err(Error::Metadata);}
 let size=u32::try_from(image).ok().and_then(|n|n.checked_mul(4)).ok_or(Error::Words)?;
 if size==0||size>0x10000||header[4]&3!=0||header[4]>size{return Err(Error::Words);}
 let code_end=header[4];
 // Validate the COMPLETE immutable resident table once, before installing
 // or forming any instruction reference. `Banks::bind` then checks each record against the installed image.
 if sites.start&3!=0||sites.end&3!=0||sites.start>=sites.end{return Err(Error::Metadata);}
 for index in 0..p.count{
  let record=p.record(index).ok_or(Error::Metadata)?;
  if record.selector>=d.calls||record.offset&3!=0||record.offset>=code_end||record.site&3!=0
   ||record.site<sites.start||record.site.checked_add(4).map_or(true,|end|end>sites.end){return Err(Error::Metadata);}
  for earlier in 0..index{let other=p.record(earlier).ok_or(Error::Metadata)?;
   if other.selector==record.selector||other.site==record.site{return Err(Error::Metadata);}}
 }
 Ok(())
}
/// The workspace size of `class` from the pack's capacity table (chunk `layout::TABLE_CHUNK`), read once per call.
/// The header check of an owner's first install ([`check_header`]; `unproven` has its bit).
#[inline(always)]
fn prover(unproven:u32,publications:&'static [Option<Publication>;31],sites:SiteRange)->impl Fn(Scene,&[u32])->Result<(),Error>{
 move|owner,header|if unproven>>(owner as u8)&1==0{Ok(())}else{check_header(owner,publications[owner as usize].ok_or(Error::Metadata)?,sites,header)}
}
fn table_capacity(class:Class)->Result<u32,Error>{
 let mark=loader::mark();
 let n=loader::load_result(super::layout::TABLE_CHUNK).ok().and_then(|bytes|super::layout::from_table(bytes,class));
 loader::release(mark);
 n.ok_or(Error::Transport(loader::LoadError::Arena))
}
/// Bytes of scene table (`loader::scene_table`) reserved below the workspace of `class`: the collision bounding boxes of the biggest scene of the class.
fn table_bytes(class:Class)->usize{match class{Class::Overworld=>crate::collision::OVERWORLD_CACHED_POLYS*crate::collision::BBOX_BYTES,Class::Tree=>crate::collision::TREE_CACHED_POLYS*crate::collision::BBOX_BYTES,Class::Nightmare=>0}}
pub struct Consumer{banks:Banks,workspace:ActorWorkspace,publications:&'static [Option<Publication>;31],sites:SiteRange,class:Class,
 /// Owners whose package has not been checked yet; bit `scene as u32` per owner. Each is checked (`check_header`: descriptor,
 /// package header, the whole record table; the SDK checks the checksum) on its first install, before the SDK places it and before
 /// any of its calls, so no owner is read only to be checked.
 unproven:u32,
 /// Owners `ensure` only noted while [`DEFERRING`] is set (`defer`); bit `scene as u32` per owner.
 deferred:u32,
 /// Link is in a Kokiri Forest room with the World owner's actors (0 or 2, not the meadow): `ensure` reads that owner with the
 /// Lift and Villager owners. The scene sets it before the room's owners are installed (`main.rs`, the room change).
 pub world_room:bool,
 /// Lost Woods (a `Tree` class scene with the Forest owner): `ensure` reads the Villager owner before the Camera's, for Saria's farewell
 /// (its root and the script player live there). The Kokiri Shop too, for its girl, without the Lift owner. The scene change sets it
 /// before the scene's owners are installed (`scene_change.rs`).
 pub villager_room:bool,
 /// The sectors `ensure`'s read takes ((0, all) but while the Ocarina owner comes in a few a frame, [`Consumer::stream_modal`]).
 window:(u32,u32)}
/// `deferred`'s flag bit: `ensure` notes the owner instead of installing it.
const DEFERRING:u32=1<<31;
impl Consumer{
 #[optimize(size)]
 pub fn new(publications:&'static [Option<Publication>;31],initial:Scene,sites:SiteRange,class:Class)->Result<Self,Error>{
  let capacity=table_capacity(class)?;
  let workspace=loader::reserve_actor_workspace(capacity as usize,table_bytes(class))?;
  crate::collision::refresh_cache();
  let mut owner=Self{banks:Banks::new(capacity),workspace,publications,sites,class,unproven:u32::MAX>>1,deferred:0,world_room:true,villager_room:false,window:(0,u32::MAX)};owner.ensure(initial)?;Ok(owner)
 }
 /// Finish a temporary presentation epoch before nightmare data reuses the
 /// tail. This never resets a live actor registry or leaves a published import.
 /// # Safety
 /// All callbacks and GPU/CD presentation users have drained; every installed
 /// owner has been explicitly retired, and no handles/data loans survive.
 #[optimize(size)] #[inline(never)] // two run_game sites (sleep opening, nightmare beat)
 pub unsafe fn release_empty(self)->Result<(),Error>{
  if self.banks.installed()!=0{return Err(Error::Metadata);}
  crate::collision::forget_cache();
  loader::release_actor_workspace(self.workspace).map_err(Error::Transport)
 }
 /// Give the code workspace the size of the scene about to run: the Deku Tree's group span is reserved only inside the tree, the
 /// Kokiri phases keep the smaller one. Every owner must be retired and no lease may be open; the arena must hold the new
 /// workspace above what is loaded (`arena-check` proves each phase against its class). Leaves the HUD and Pause owners installed.
 #[optimize(size)]
 pub fn resize(&mut self,class:Class)->Result<(),Error>{
  // The HUD owner stays installed across scenes: it is the first image of every group, so it leaves with the old workspace and
  // comes back first in the new one.
  // The Pause owner stays with it (`layout.rs`): both leave and come back, in that order. They are asked for even when the class stays:
  // a resize whose read failed left them out, and the retry comes back here.
  if class!=self.class{
   if self.banks.installed()&!(1u32<<(Scene::Hud as u8)|1u32<<(Scene::Pause as u8))!=0{return Err(Error::Metadata);}
   unsafe{self.retire_present(&[Scene::Pause,Scene::Hud])}?;
   let capacity=table_capacity(class)?;
   crate::collision::forget_cache();
   loader::resize_actor_workspace(&mut self.workspace,capacity as usize,table_bytes(class))?;
   crate::collision::refresh_cache();
   self.banks=Banks::new(capacity);self.class=class;
  }
  self.ensure(Scene::Hud)?;
  self.ensure(Scene::Pause)
 }
 pub fn contains(&self,scene:Scene)->bool{self.banks.contains(scene)}
 /// Kokiri Forest's room change, after the Forest's room entry has swapped the placements: the World owner's actors live in rooms 0
 /// and 2 only and the meadow's group (`layout.rs` row 0) has no room for it beside the Karebaba owner, so it leaves as Link walks into
 /// the meadow and is read again as he walks out (until now it came only with the Camera's read).
 #[optimize(size)]
 pub fn enter_kokiri_room(&mut self,world_room:bool)->Result<(),Error>{
  if self.banks.contains(Scene::Dive){unsafe{self.retire(Scene::Dive)}?;}
  self.world_room=world_room;
  let live=self.banks.contains(Scene::World);
  if !world_room&&live{unsafe{self.retire(Scene::World)}?;}
  else if world_room&&!live&&self.class==Class::Overworld&&self.banks.contains(Scene::Arrow){self.ensure(Scene::World)?;}
  Ok(())
 }
 /// With `on`, `ensure` only notes the owners asked for (checked when they are installed) until [`Self::take_deferred`] returns them; `false`
 /// forgets them. The pause resume asks for the scene's owners before `admit_treasure_materials`, which retires Mode first:
 /// deferred, each owner is read once, after Mode, instead of being installed, retired and read again.
 pub fn defer(&mut self,on:bool){self.deferred=if on{DEFERRING}else{0};}
 /// The owners noted since `defer(true)` (bit `scene as u32` each); `ensure` installs again.
 pub fn take_deferred(&mut self)->u32{core::mem::take(&mut self.deferred)&!DEFERRING}
 pub fn preflight(&self,scene:Scene)->Result<(),Error>{if self.publications[scene as usize].map_or(false,|p|p.valid(scene)){Ok(())}else{Err(Error::Metadata)}}
 /// Install `scene` (and its companion, from the same read, where its anchor is installed: `companion`).
 #[optimize(size)]
 pub fn ensure(&mut self,scene:Scene)->Result<(),Error>{
  if self.banks.contains(scene){return Ok(());}
  if self.deferred&DEFERRING!=0{self.deferred|=1u32<<(scene as u8);return Ok(());}
  // The Lift owner and its companion the Villager owner (one read; the leader installs first) go in just before the Camera's (and the Arrow's) in Kokiri Forest, the overworld scene with the Forest owner
  // (`layout.rs` rows 0 and 1: there it fits the windows the Camera leaves; after the Arrow it grows the workspace by a window's
  // gap), and leaves with the Camera (`retire`).
  // The Kokiri Shop (`villager_room` in the overworld) has nothing to lift: the Villager owner alone, as in the Lost Woods (`layout.rs` row 2).
  if scene==Scene::Camera&&self.class==Class::Overworld&&!self.villager_room&&self.banks.contains(Scene::Forest){self.ensure(Scene::Lift)?;}
  else if scene==Scene::Camera&&self.villager_room&&self.banks.contains(Scene::Forest){self.ensure(Scene::Villager)?;}
  // The Sword owner rides the Camera's read right after it (chunks 139, 140), in every scene: the Camera's read is the Player's
  // groups' last. Then the Arrow (141) where the Forest owner is, and the World (142) in Kokiri Forest outside its meadow (`world_room`).
  let sword=if scene==Scene::Camera&&!self.banks.contains(Scene::Sword){Scene::Sword}else{scene};
  let second=match companion(scene){Some((other,anchor)) if self.banks.contains(anchor)&&!self.banks.contains(other)=>other,_=>scene};
  let third=if second==Scene::Arrow&&self.class==Class::Overworld&&self.world_room&&!self.banks.contains(Scene::World){Scene::World}else{scene};
  // Pack order: each part's chunk is the one just after the part before it, and the read installs in pack order.
  let owners=[scene,sword,second,third];let mut parts=[scene;4];let mut count=0usize;
  for owner in owners{if count==0||owner!=scene{parts[count]=owner;count+=1;}}
  let owners=&parts[..count];
  let mut mask=0u32;let mut rows=[(scene,Descriptor{id:0,linked:0,checksum:0},0);4];
  for (row,owner) in rows.iter_mut().zip(owners){
   self.preflight(*owner)?;mask|=1u32<<(*owner as u8);
   let d=self.publications[*owner as usize].unwrap().descriptor;*row=(*owner,Descriptor{id:d.id,linked:d.linked,checksum:d.checksum},d.words as usize*4);
  }
  // One declared live group must contain the complete installed set.
  // This checks triples/quartets, not just pairwise compatibility. Teardown
  // is explicit; no install evicts a controller/renderer or loads mid-tick.
  let mask=mask|self.banks.installed();
  if !super::layout::permits(mask){return Err(Error::Missing);}
  let read=self.banks.install(&mut self.workspace,chunk(owners[0]),&rows[..owners.len()],prover(self.unproven,self.publications,self.sites),self.window);
  if read.is_ok(){self.unproven&=!mask;}
  // An owner read a few sectors a frame (`window`) is bound once its last sector has installed it. A read that failed after that (its
  // closing Pause refused) binds what it installed too: the next `ensure` finds the owner there and reads nothing.
  for &owner in owners{
   if self.banks.contains(owner){let p=self.publications[owner as usize].ok_or(Error::Metadata)?;unsafe{self.banks.bind(owner,p.records,p.count,trap())}?;}
  }
  read
 }
 /// Read `count` more sectors of the Ocarina or Pause owner from sector `from` (0 starts it) into the workspace's free room: a few a frame
 /// while Link raises the ocarina, so no frame waits for the whole read. It is installed once `contains` says so, even when that call
 /// failed (the closing Pause refused after the last sector); any other failure leaves nothing of it placed (the next try starts again at 0).
 #[inline(always)]
 pub fn stream_modal(&mut self,scene:Scene,from:u32,count:u32)->Result<(),Error>{
  self.window=(from,from+count);let read=self.ensure(scene);self.window=(0,u32::MAX);
  read
 }
 /// Give up a part-read Ocarina or Pause owner.
 pub fn abandon_modal(&mut self){self.banks.abandon_pending();}
 /// # Safety
 /// The resident callback may invoke only its explicitly named typed veneers;
 /// no cold reference/function/vtable or asynchronous user may escape.
#[inline(always)]
 pub unsafe fn call<R>(&mut self,scene:Scene,selector:u32,call:impl FnOnce()->R)->Result<R,Error>{
  // One typed result bridge for one import. Do not add the generic batch
  // wrapper/copying layer when the caller has only this single selector.
  typed_callback::run(call,|callback|self.execute(scene,selector,callback),Error::Metadata)
 }
 /// Dungeon and Ledge borrow one Player tick in one shared SDK admission.
 /// No nested Consumer borrow, second registry, callback or cold pointer escapes.
#[inline(always)]
 pub unsafe fn call_mixed<R>(&mut self,requests:&[CallRequest],call:impl FnOnce()->R)->Result<R,Error>{
  if requests.is_empty()||requests.len()>MAX_MIXED_CALLS{return Err(Error::Metadata);}
  typed_callback::run(call,|callback|self.execute_requests(requests,callback),Error::Metadata)
 }
 /// One shared SDK admission for a whole phase of a tick: every selector the phase may call is
 /// bound once, so the phase pays one patch and two I-cache flushes instead of one pair per call.
 /// The closure must call only listed roots and must not touch this Consumer.
#[inline(always)]
 pub unsafe fn call_leased<R>(&mut self,requests:&[CallRequest],call:impl FnOnce()->R)->Result<R,Error>{
  if requests.len()>MAX_LEASE_CALLS{return Err(Error::Metadata);}
  // A phase none of whose owners is admitted calls no root (a trapped root would never return).
  if requests.is_empty(){return Ok(call());}
  typed_callback::run(call,|callback|self.execute_requests(requests,callback),Error::Metadata)
 }
 /// Which of `wanted` can be leased now: owners that are admitted, in order, written to `out`. Out of line (eight sites).
 #[inline(never)]
 pub fn leasable(&self,wanted:&[CallRequest],out:&mut [CallRequest;MAX_LEASE_CALLS])->usize{
  let mut count=0;
  for request in wanted{if self.banks.contains(request.scene)&&count<MAX_LEASE_CALLS{out[count]=*request;count+=1;}}
  count
 }
 #[inline(never)]
 unsafe fn execute(&mut self,scene:Scene,selector:u32,call:&mut dyn FnMut())->Result<(),Error>{
  self.execute_requests(&[CallRequest{scene,selector}],call)
 }
 #[inline(never)]
 unsafe fn execute_requests(&mut self,requests:&[CallRequest],call:&mut dyn FnMut())->Result<(),Error>{
  if requests.is_empty()||requests.len()>MAX_LEASE_CALLS{return Err(Error::Metadata);}
  #[cfg(not(feature="gatetrace"))]
  return self.banks.invoke(&mut self.workspace,requests,trap(),||call());
  #[cfg(feature="gatetrace")]
  {
   let lease_outer=crate::frametime::phase::enter_lease();
   let result=self.banks.invoke(&mut self.workspace,requests,trap(),||{
     let body_outer=crate::frametime::phase::enter_body(requests[0].scene as usize);
     call();
     crate::frametime::phase::leave(body_outer);
    });
   crate::frametime::phase::leave(lease_outer);
   result
  }
 }
 /// [`Self::retire`] of each of `owners` that is installed, in order.
 /// # Safety
 /// As [`Self::retire`].
 #[inline(never)]
 #[optimize(size)]
 pub unsafe fn retire_present(&mut self,owners:&[Scene])->Result<(),Error>{
  for &owner in owners {if self.banks.contains(owner){self.retire(owner)?;}}
  Ok(())
 }
 /// # Safety
 /// Actual profile/controller teardown, GPU/CD drain and borrowed-view
 /// retirement must precede this; persistent generations are never reset.
 /// `scene`'s companion (`companion`: installed after it, it holds no actor state) goes first.
 /// The World, Villager and Lift owners (overworld scenes with the Forest owner, and Lost Woods' Villager) leave with the Camera's,
 /// last installed first, then its companion and the Sword; a scene change names them too, for a Camera read that failed.
 #[inline(never)]
 #[optimize(size)]
 pub unsafe fn retire(&mut self,scene:Scene)->Result<(),Error>{
  // Match companion() without building and copying a five-element Option array on every swap.
  let before:&[Scene]=match scene{
   Scene::Camera=>&[Scene::World,Scene::Villager,Scene::Lift,Scene::Arrow,Scene::Sword],
   Scene::Lift=>&[Scene::Villager],
   _=>&[],
  };
  for &owner in before{
   if self.banks.contains(owner){self.banks.unload_after_teardown(owner)?;}
  }
  self.banks.unload_after_teardown(scene)
 }
}
#[inline(never)]
#[no_mangle]
#[cfg_attr(target_arch="mips",link_section=".text.oot_actor_veneer")]
pub extern "C" fn unloaded()->!{loop{core::hint::spin_loop();}}
/// Where every veneer points while no lease is live.
fn trap()->u32{unloaded as *const () as usize as u32}
pub fn transport(error:Error)->loader::LoadError{match error{Error::Transport(error)=>error,_=>loader::LoadError::Format}}
