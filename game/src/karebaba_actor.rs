//! Scene-owned native EnKarebaba placements, animation and preceding-tick AC.
use crate::{actors::Oact, collision::Col, karebaba::{State,Stage,Event}, nf::{S,Sq,W}, skeleton::Skm,
    sword_collision::{Quad,cylinder_hit_distance}};

pub const MAX_PLACED: usize = 5;
pub struct Actor {
    pub owner:crate::dyna_owners::ActorOwner,
    pub focus:[W;3],
    pub attention_enabled:bool,pub attention_priority:u8,
    pub cached_world:[W;3],pub cached_player_q8:[i32;3],
    pub state: State,
    pub home_yaw: i16,
    pub joints: [i16;24],
    morph: [i16;24],
    pub frame: S,
    speed: S,
    end: S,
    looping: bool,
    weight: S,
    ac_hit: bool,
    ground: bool,
    touch: bool,
    wall: bool,
    pub item_parent: bool,
}
impl Actor {
    #[cfg_attr(target_arch="mips",link_section=".overlay.oot_en_karebaba.text")]
    #[cfg_attr(target_arch="mips",inline(never))]
    #[optimize(size)]
    fn new(state: State, model: &Skm<'_>) -> Option<Self> {
        let mut joints = [0;24];
        joints.copy_from_slice(model.frame(1,0)?);
        let home_yaw = state.yaw;
        Some(Self {attention_enabled:true,attention_priority:0,cached_world:state.pos,cached_player_q8:[0;3],focus:state.home,owner:crate::dyna_owners::ActorOwner{profile:0,slot:0,generation:0},state,home_yaw,joints,morph:joints,frame:S::ZERO,speed:S::ONE,end:S::int(23),
            looping:true,weight:S::ZERO,ac_hit:false,ground:false,touch:false,wall:false,item_parent:false})
    }
    #[cfg_attr(target_arch="mips",link_section=".overlay.oot_en_karebaba.text")]
    #[cfg_attr(target_arch="mips",inline(never))]
    fn change(&mut self, speed:S,start:S,end:S,looping:bool,morph:bool) {
        self.morph = self.joints; self.weight = if morph {S::ONE} else {S::ZERO};
        self.frame = start; self.speed = speed; self.end = end; self.looping = looping;
    }
    #[cfg_attr(target_arch="mips",link_section=".overlay.oot_en_karebaba.text")]
    #[cfg_attr(target_arch="mips",inline(never))]
    #[optimize(size)]
    fn animate(&mut self, model:&Skm<'_>) {
        // SkelAnime uses R_UPDATE_RATE/3=1, unlike LinkAnimation's1.5.
        self.frame += self.speed;
        if self.looping {
            if self.frame >= S::int(24) { self.frame -= S::int(24); }
            if self.frame < S::ZERO { self.frame += S::int(24); }
        } else if (self.speed >= S::ZERO && self.frame > self.end)
            || (self.speed < S::ZERO && self.frame < self.end) { self.frame = self.end; }
        if let Some(frame) = model.frame(1,self.frame.max(S::ZERO).trunc() as usize) {
            self.joints.copy_from_slice(frame);
            if self.weight != S::ZERO {
                // 1/3, rounded up so the morph ends after three steps like the float.
                self.weight = (self.weight - S(1366)).max(S::ZERO);
                if self.weight > S::ZERO {
                    for (joint,previous) in self.joints.iter_mut().zip(self.morph) {
                        let delta = previous.wrapping_sub(*joint);
                        *joint = joint.wrapping_add(((i32::from(delta)*self.weight.0)/4096) as i16);
                    }
                }
            }
        }
    }
    #[cfg_attr(target_arch="mips",link_section=".overlay.oot_en_karebaba.text")]
    #[cfg_attr(target_arch="mips",inline(never))]
    #[optimize(size)]
    pub fn update_q8(&mut self, player_q8:[i32;3],model:&Skm<'_>,col:Option<&Col<'_>>) -> Event {
        let old = self.state.stage;
        let clear_attention=old==Stage::Dying&&self.state.params==0&&self.state.scale>5000&&(self.touch||self.wall);
        if matches!(old,Stage::Awaken|Stage::Upright|Stage::Spin|Stage::Retract|Stage::Dead) {
            self.animate(model);
        }
        if crate::karebaba::chomp(old, self.frame) { crate::enemy_sfx(0x3860); }
        let event = self.state.tick_player(player_q8,
            core::mem::take(&mut self.ac_hit),self.touch,self.wall,self.item_parent).unwrap();
        if let Some(id) = crate::karebaba::cue(event) { crate::enemy_sfx(id); }
        match event {
            Event::AwakenFastChomp => self.change(S::int(4),S::ZERO,S::int(23),true,true),
            Event::RetractFastChomp => self.change(S::int(-3),S::int(23),S::ZERO,false,true),
            Event::Dead => {self.change(S::ZERO,S::ZERO,S::ZERO,false,false);
                self.joints.copy_from_slice(model.frame(1,0).unwrap());self.item_parent=false;},
            _=>{},
        }
        if self.state.stage == Stage::Dying {
            let previous = self.state.pos.map(W::trunc);
            self.state.move_dying();
            self.touch=false; self.wall=false;
            if let Some(col) = col {
                let next = self.state.pos.map(W::trunc);
                if let Some((position,_)) = col.sph_vs_wall(next,previous,15,10) {
                    self.state.pos[0]=W::units(position[0]);self.state.pos[2]=W::units(position[2]);self.wall=true;
                }
                if let Some((floor,_)) = col.entity_floor(self.state.pos[0].trunc(),
                    (self.state.pos[1]+W::units(50)).trunc(),self.state.pos[2].trunc()) {
                    if self.state.pos[1] <= W::units(floor) && self.state.velocity_y <= S::ZERO {
                        self.state.pos[1]=W::units(floor);self.state.velocity_y=S::ZERO;
                        self.touch=!self.ground;self.ground=true;
                    } else {self.ground=false;}
                } else {self.ground=false;}
            }
        }
        if clear_attention{self.attention_enabled=false;}
        if old==Stage::Regrow&&self.state.stage==Stage::Idle{self.attention_enabled=true;}
        if !matches!(self.state.stage,Stage::Dying|Stage::DeadItemDrop|Stage::Dead){
            // pos.y + scale * 10 / 0.01 units, with the scale in millionths.
            let lift=W(crate::wdiv::mul_div(self.state.scale,256,1000));
            self.focus=[self.state.home[0],(self.state.pos[1]+lift).min(self.state.home[1]+W::units(40)),self.state.home[2]];
        }
        event
    }
    #[cfg_attr(target_arch="mips",link_section=".overlay.oot_en_karebaba.text")]
    #[cfg_attr(target_arch="mips",inline(never))]
    pub fn collision_enabled(&self)->bool {
        matches!(self.state.stage,Stage::Idle|Stage::Awaken|Stage::Upright|Stage::Spin|Stage::Retract)
    }
}
/// `room`: the room the placements belong to (Kokiri Forest's meadow is room 1; the Deku Tree's Withered Babas stand in rooms 3, 6, 7 and 10).
pub struct World { pub actors:[Option<Actor>;MAX_PLACED], pub cuts:u32, pub room:u8 }
impl World {
    #[cfg_attr(target_arch="mips",link_section=".overlay.oot_en_karebaba.text")]
    #[cfg_attr(target_arch="mips",inline(never))]
    #[optimize(size)]
    pub fn new(placements:&Oact<'_>,model:&Skm<'_>,room:u8)->Option<Self> {
        if model.num_limbs != 7 || model.anims().get(1)?.frame_count != 24 {return None;}
        let mut actors = core::array::from_fn(|_|None);
        let mut count=0;
        for entry in placements.entries().iter().filter(|entry|entry.id==crate::karebaba::ACTOR_ID) {
            if count==MAX_PLACED {return None;}
            actors[count]=Some(Actor::new(State::from_entry(entry)?,model)?);count+=1;
        }
        Some(Self{actors,cuts:0,room})
    }
    /// Numeric pre-action cache publication. Targeting and action use the same Player Q8.
    #[cfg_attr(target_arch="mips",link_section=".overlay.oot_en_karebaba.text")]
    pub fn cache_attention(&mut self,player_q8:[i32;3]){
        for actor in self.actors.iter_mut().flatten(){actor.cached_world=actor.state.pos;actor.cached_player_q8=player_q8;}
    }
    #[cfg_attr(target_arch="mips",link_section=".overlay.oot_en_karebaba.text")]
    pub fn publish_attention(&self,pool:&crate::actors::ActorSystem,out:&mut crate::attention::Frame)->Result<(),()>{
        // Walk the actual same-pool category links after native reinsertion.
        for category in [5,8]{for slot in pool.category_slots(category){
            let Some(actor)=self.actors.iter().flatten().find(|a|a.owner.slot==slot)else{continue;};
            if !pool.native_enemy_active(actor.owner){continue;}
            out.push(crate::attention::Snapshot{owner:actor.owner,world:crate::nf::raw3(actor.state.pos),focus:crate::nf::raw3(actor.focus),
                cached_world:crate::nf::raw3(actor.cached_world),cached_player_q8:actor.cached_player_q8,
                category,enabled:actor.attention_enabled,hostile:actor.attention_enabled,
                lock_disabled:false,range:1,priority:actor.attention_priority,active:true})?;
        }}Ok(())
    }
    #[cfg_attr(target_arch="mips",link_section=".overlay.oot_en_karebaba.text")]
    pub fn prioritize_attention(&mut self,pool:&crate::actors::ActorSystem,key:crate::dyna_owners::ActorOwner)->bool{
        if !pool.native_enemy_active(key){return false;}
        if let Some(actor)=self.actors.iter_mut().flatten().find(|a|a.owner==key){actor.attention_priority=40;true}else{false}
    }
    /// Metadata-only binding; existing C7 action/animation kernel is unchanged.
    #[cfg_attr(target_arch="mips",link_section=".overlay.oot_en_karebaba.text")]
    #[cfg_attr(target_arch="mips",inline(never))]
    #[optimize(size)]
    pub fn bind_identity(&mut self,pool:&mut crate::actors::ActorSystem,placements:&Oact)->bool{
        if self.actors.iter().flatten().any(|actor|actor.owner.generation!=0){return false;}
        let entries=placements.entries().iter().filter(|e|e.id==crate::karebaba::ACTOR_ID);
        if entries.clone().count()!=self.actors.iter().flatten().count(){return false;}
        for (i,&entry)in entries.enumerate(){
            let Some(key)=pool.bind_native_enemy(entry,self.room)else{
                for actor in self.actors.iter_mut().flatten(){if actor.owner.generation!=0{let key=actor.owner;assert!(pool.release_native_enemy_after_destroy(key));actor.owner=crate::dyna_owners::ActorOwner{profile:0,slot:0,generation:0};}}
                return false;
            };
            self.actors[i].as_mut().unwrap().owner=key;
        }true
    }
    #[cfg_attr(target_arch="mips",link_section=".overlay.oot_en_karebaba.text")]
    #[cfg_attr(target_arch="mips",inline(never))]
    #[optimize(size)]
    pub fn destroy_owned(&mut self,pool:&mut crate::actors::ActorSystem){
        // Original two collider destructors have no heap allocation. Drain all
        // copied AC/AT/parent state BEFORE releasing their original identities.
        for actor in self.actors.iter_mut().flatten(){
            actor.ac_hit=false;actor.item_parent=false;
            if actor.owner.generation!=0{let key=actor.owner;assert!(pool.release_native_enemy_after_destroy(key));actor.owner=crate::dyna_owners::ActorOwner{profile:0,slot:0,generation:0};}
        }
    }
    #[cfg_attr(target_arch="mips",link_section=".overlay.oot_en_karebaba.text")]
    #[cfg_attr(target_arch="mips",inline(never))]
    /// Native EnKarebaba_Update registers the Init-position head cylinder
    /// after its action. AT excludes Grow/Regrow; OC retains those stages.
    /// Copies flags/origin for next Player update; it never applies damage now.
    pub fn publish_player_contacts(&self,frame:crate::shield_collision::Frame,
        player:&mut crate::player::Player,guard:&mut crate::shield_guard::Guard,hurt:&mut crate::player_hit::Hurt) {
        for actor in self.actors.iter().rev().flatten() {
            if matches!(actor.state.stage,Stage::Dying|Stage::Dead|Stage::DeadItemDrop){continue;}
            let center=actor.state.home.map(|v|i32::from(v.s16()));
            let radius=W::units(i32::from(actor.state.head_radius));let height=W::units(i32::from(actor.state.head_height));
            if let Some(displacement)=frame.heavy_oc(center,radius,height){player.queue_oc_displacement(displacement);}
            if !actor.collision_enabled(){continue;}
            match frame.enemy_cylinder(center,radius,height,0xFFCFFFFF,true) {
                Some(hit@crate::shield_collision::Hit::Bounce{..})=>guard.record_hit(hit),
                Some(crate::shield_collision::Hit::BodyHit)=>hurt.record_hit(actor.state.pos.map(W::trunc),8),
                _=>{},
            }
        }
    }
    #[cfg_attr(target_arch="mips",link_section=".overlay.oot_en_karebaba.text")]
    #[cfg_attr(target_arch="mips",inline(never))]
    pub fn consume_at(&mut self,quads:[Option<Quad>;2]) {
        for quad in quads.into_iter().flatten() {
            if let Some((index,_))=self.nearest_at(&quad,Sq::MAX) {self.register_at(index);}
        }
    }
    #[cfg_attr(target_arch="mips",link_section=".overlay.oot_en_karebaba.text")]
    #[cfg_attr(target_arch="mips",inline(never))]
    pub fn nearest_at(&self,quad:&Quad,mut distance:Sq)->Option<(usize,Sq)> {
            let mut nearest=None;
            for (index,actor) in self.actors.iter().enumerate() {
                if let Some(actor)=actor {
                    // This standalone probe models an ordinary Kokiri Sword slash.
                    if actor.collision_enabled() && crate::karebaba::accepts_blade(actor.state.damage_mask,crate::sword::DMG_SLASH_KOKIRI) {
                        // Native cylinders are set at Init only, at home before
                        // SetupIdle raises the head. Their dimensions change.
                        if let Some(hit)=cylinder_hit_distance(quad,actor.state.home.map(W::trunc),
                            W::units(i32::from(actor.state.body_radius)),W::units(i32::from(actor.state.body_height)),distance) {
                            nearest=Some((index,hit));distance=hit;
                        }
                    }
                }
            }
            nearest
    }
    #[cfg_attr(target_arch="mips",link_section=".overlay.oot_en_karebaba.text")]
    #[cfg_attr(target_arch="mips",inline(never))]
    pub fn register_at(&mut self,index:usize) {
        if let Some(actor)=self.actors.get_mut(index).and_then(Option::as_mut) {
            actor.ac_hit=true;
            if actor.state.hard {crate::actors::ActorSystem::bounce_contact();}
        }
    }

    /// Actor_OfferGetItem overwrites the previous positive item offer. Drops
    /// enter MISC at the head, so the last live offer in list order wins.
    #[cfg_attr(target_arch="mips",link_section=".overlay.oot_en_karebaba.text")]
    #[cfg_attr(target_arch="mips",inline(never))]
    #[optimize(size)]
    pub fn offered_stick(&self,player_q8:[i32;3],misc:impl Iterator<Item=u8>,
        active:impl Fn(crate::dyna_owners::ActorOwner)->bool)->Option<crate::dyna_owners::ActorOwner> {
        let mut offer=None;
        for slot in misc {
            for actor in self.actors.iter().flatten() {
                if actor.owner.slot==slot && actor.state.stage==Stage::DeadItemDrop && !actor.item_parent
                    && active(actor.owner) && crate::collectible::nearby_item(actor.state.pos,player_q8) {
                    offer=Some(actor.owner);
                }
            }
        }
        offer
    }
    #[cfg_attr(target_arch="mips",link_section=".overlay.oot_en_karebaba.text")]
    #[cfg_attr(target_arch="mips",inline(never))]
    pub fn parent_stick(&mut self,index:usize)->bool {
        let Some(actor)=self.actors.get_mut(index).and_then(Option::as_mut) else{return false;};
        if actor.state.stage!=Stage::DeadItemDrop || actor.item_parent {return false;}
        actor.item_parent=true;true
    }
    #[cfg_attr(target_arch="mips",link_section=".overlay.oot_en_karebaba.text")]
    #[cfg_attr(target_arch="mips",inline(never))]
    pub fn update(&mut self,player:[i32;3],model:&Skm<'_>,col:Option<&Col<'_>>) {
        for actor in self.actors.iter_mut().flatten() {
            if actor.update_q8(player.map(|v|v*256),model,col)==Event::Dying {self.cuts=self.cuts.wrapping_add(1);}
        }
    }
}

/// Original AT_NEAREST across enemy and prop AC owners. Both native hand
/// sweeps select one owner before the scene owner mutates any AC flag.
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum SwordOwner {Grass(usize),Baba(usize)}
#[inline(never)]
#[cfg_attr(target_arch="mips",link_section=".overlay.oot_en_karebaba.text")]
pub fn nearest_sword_hits(babas:Option<&World>,quads:[Option<Quad>;2],
    mut grass:impl FnMut(&Quad,Sq)->Option<(usize,Sq)>)->[Option<SwordOwner>;2] {
    let mut selected=[None,None];
    for (i,quad) in quads.iter().enumerate() {
        let Some(quad)=quad else{continue;};
        // Enemy AC precedes prop AC in original actor-category update order.
        let enemy=babas.and_then(|world|world.nearest_at(quad,Sq::MAX));
        let prop=grass(quad,enemy.map_or(Sq::MAX,|(_,distance)|distance));
        selected[i]=prop.map(|(slot,_)|SwordOwner::Grass(slot))
            .or_else(||enemy.map(|(slot,_)|SwordOwner::Baba(slot)));
    }
    selected
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dekubaba_bank::Bank;
    #[repr(C,align(4))]
    struct Aligned<const N:usize>([u8;N]);
    static ROOM:Aligned<{include_bytes!("../../data/scenes/spot04_room_1.oact").len()}>=Aligned(*include_bytes!("../../data/scenes/spot04_room_1.oact"));
    static BANK:Aligned<{include_bytes!("../../data/actors/dekubaba.dbb").len()}>=Aligned(*include_bytes!("../../data/actors/dekubaba.dbb"));
    static COL:Aligned<{include_bytes!("../../data/scenes/spot04_scene.col").len()}>=Aligned(*include_bytes!("../../data/scenes/spot04_scene.col"));
    static LINK:Aligned<{include_bytes!("../../data/link.skm").len()}>=Aligned(*include_bytes!("../../data/link.skm"));
    static HURT:Aligned<{include_bytes!("../../data/hurt.skm").len()}>=Aligned(*include_bytes!("../../data/hurt.skm"));
    #[test]
    fn meadow_stick_overlap_uses_last_live_misc_offer() {
        use crate::{actor_categories::Links,dyna_owners::ActorOwner};
        let bank=Bank::new(&BANK.0).unwrap();let model=bank.part(0).unwrap();
        let room=Oact::new(&ROOM.0).unwrap();let col=Col::new(&COL.0).unwrap();
        let mut world=World::new(&room,&model,1).unwrap();
        let mut misc=Links::new();
        let owners=[7,3].map(|slot|ActorOwner{profile:0xc7,slot,generation:1});
        for (i,owner) in owners.into_iter().enumerate(){world.actors[i].as_mut().unwrap().owner=owner;}
        // Two different hits, 24 updates apart. Both real trajectories land within one offer radius.
        for t in 0..=185 {
            if t==139 {world.register_at(0);}
            if t==163 {world.register_at(1);}
            world.update([2172,0,-300],&model,Some(&col));
            for actor in world.actors[..2].iter().flatten() {
                if actor.state.stage==Stage::DeadItemDrop && misc.category(actor.owner.slot)!=Some(8){
                    assert!(misc.prepend(actor.owner.slot,8));
                }
            }
        }
        assert!(misc.slots(8).eq([3,7]));
        let [p,q]=[0,1].map(|i|world.actors[i].as_ref().unwrap().state.pos);
        let center=core::array::from_fn(|i|(p[i].0+q[i].0)/2);
        assert!(crate::collectible::nearby_item(p,center)&&crate::collectible::nearby_item(q,center));
        assert_eq!(world.offered_stick(center,misc.slots(8),|_|true),Some(owners[0]));
        assert_eq!(world.offered_stick(center,misc.slots(8),|key|key!=owners[0]),Some(owners[1]));
        assert_eq!(world.offered_stick(center,misc.slots(8),|_|false),None);
        assert!(misc.prepend(3,5));
        assert_eq!(world.offered_stick(center,misc.slots(8),|key|key!=owners[0]),None);
        assert!(misc.prepend(3,8));assert!(misc.prepend(7,8));
        assert_eq!(world.offered_stick(center,misc.slots(8),|_|true),Some(owners[1]));
        assert!(world.parent_stick(1));
        assert_eq!(world.offered_stick(center,misc.slots(8),|_|true),Some(owners[0]));
        assert!(world.parent_stick(0));
        assert_eq!(world.offered_stick(center,misc.slots(8),|_|true),None);
    }
    #[test]
    fn original_c7_contact_queues_next_tick_damage_and_real_guard_bounce_blocks_it() {
        use crate::{player::{Player,Input},shield_guard::{Guard,Tick as GuardTick},player_hit::{Hurt,Tick},shield::{Equipment},save::SaveContext,skeleton::Pose,shield_collision::{Frame,Hit}};
        let bank=Bank::new(&BANK.0).unwrap();let model=bank.part(0).unwrap();let room=Oact::new(&ROOM.0).unwrap();let col=Col::new(&COL.0).unwrap();
        let base=Skm::new(&LINK.0).unwrap();let guard_bank=crate::shield_guard::test_bank();let hurt_bank=Skm::new(&HURT.0).unwrap();let mut world=World::new(&room,&model,1).unwrap();
        let home=world.actors[0].as_ref().unwrap().state.home.map(W::trunc);
        let mut player=Player::new(home,0);player.on_ground=true;let mut guard=Guard::new(player.pos);let mut hurt=Hurt::new();let mut save=SaveContext::new_game();
        let mut pose=Pose::new();pose.root_scale=2621;pose.compute_q12_with_root(&base,0,0,&crate::skeleton::rot_y16(0),None);
        player.record_body_draw(&pose,player.pos_units());
        player.publish_body(crate::player_body::State::default());
        guard.register_tick(Some(&guard_bank),&player,&pose,true);
        world.publish_player_contacts(guard.collision,&mut player,&mut guard,&mut hurt);
        assert_eq!(save.health,0x30,"actor collision publishes flags, not immediate health damage");
        let equipment=Equipment{deku:false,kokiri_on_b:false};
        let ev=player.update_with_combat(&Input::default(),0,Some(&col),&base,&mut guard,
            GuardTick{equipment,bank:Some(&guard_bank),r_held:false,gameplay_owned:true,parallel:false,focus:false,sword_in_hand:false},
            Tick{state:&mut hurt,save:&mut save,bank:&hurt_bank,gameplay_owned:true,r_held:false,b_press:false,melee_at_hit:Some(false)});
        assert!(ev.body_hurt);assert_eq!(save.health,0x28);assert_eq!(hurt.invincibility,20);
        assert!(player.pos[0]<home[0]*256,"Player registers LEFT before C7: coincident heavy OC pushes negative X on next integration");
        for _ in 0..61{world.update(home,&model,Some(&col));}
        let actor=world.actors[0].as_ref().unwrap();let radius=W::units(i32::from(actor.state.head_radius));let height=W::units(i32::from(actor.state.head_height));
        let equipment=Equipment{deku:true,kokiri_on_b:false};let mut found=None;
        for x in -36..=36 {for z in -36..=36 {
            let mut p=Player::new([home[0]+x,home[1],home[2]+z],0);p.on_ground=true;let mut g=Guard::new(p.pos);
            g.tick(&mut p,&Input::default(),0,equipment,Some(&guard_bank),true,true,false,false,false);
            let mut pose=Pose::new();assert!(g.compute_pose(&guard_bank,&p,&mut pose));p.record_body_draw(&pose,p.pos_units());p.publish_body(crate::player_body::State{flags1:crate::player_body::SHIELDING,..Default::default()});g.register_tick(Some(&guard_bank),&p,&pose,true);
            let f=g.collision;let unshield=Frame{shield:None,..f};
            if matches!(unshield.enemy_cylinder(home,radius,height,0xFFCFFFFF,true),Some(Hit::BodyHit))
                &&matches!(f.enemy_cylinder(home,radius,height,0xFFCFFFFF,true),Some(Hit::Bounce{..})){found=Some((p,g));break;}
        }if found.is_some(){break;}}
        let(mut player,mut guard)=found.expect("native C7 head and original guard quad share a real body-threatening contact");let mut hurt=Hurt::new();let mut save=SaveContext::new_game();
        world.publish_player_contacts(guard.collision,&mut player,&mut guard,&mut hurt);assert!(guard.has_bounce());
        let ev=player.update_with_combat(&Input::default(),0,Some(&col),&base,&mut guard,
            GuardTick{equipment,bank:Some(&guard_bank),r_held:true,gameplay_owned:true,parallel:false,focus:false,sword_in_hand:false},
            Tick{state:&mut hurt,save:&mut save,bank:&hurt_bank,gameplay_owned:true,r_held:true,b_press:false,melee_at_hit:Some(false)});
        assert!(!ev.body_hurt);assert_eq!(save.health,0x30);assert_eq!(hurt.invincibility,0);
    }
    #[test]
    fn real_meadow_cylinder_owns_hit_before_native_landing_offer_and_regrowth() {
        let bank=Bank::new(&BANK.0).unwrap();let model=bank.part(0).unwrap();
        let room=Oact::new(&ROOM.0).unwrap();let col=Col::new(&COL.0).unwrap();
        let mut world=World::new(&room,&model,1).unwrap();
        assert_eq!(world.actors.iter().flatten().count(),5);
        let home=world.actors[0].as_ref().unwrap().state.home;
        let player=home.map(W::trunc);
        for _ in 0..11 {world.update(player,&model,Some(&col));}
        assert_eq!(world.actors[0].as_ref().unwrap().state.stage,Stage::Upright);
        let quad=[[-20,70,-2],[20,70,-2],[-20,70,2],[20,70,2]]
            .map(|p|core::array::from_fn(|axis|W::units(p[axis])+home[axis]));
        let selected=nearest_sword_hits(Some(&world),[Some(quad),None],|q,bound|
            crate::sword_collision::grass_hit_distance(q,player,bound).map(|d|(0,d)));
        assert_eq!(selected,[Some(SwordOwner::Baba(0)),None]);
        world.register_at(0);
        assert_eq!(world.actors[0].as_ref().unwrap().state.stage,Stage::Upright);
        world.update(player,&model,Some(&col));
        assert_eq!(world.cuts,1);assert_eq!(world.actors[0].as_ref().unwrap().state.stage,Stage::Dying);
        for _ in 0..100 {
            world.update(player,&model,Some(&col));
            if world.actors[0].as_ref().unwrap().state.stage==Stage::DeadItemDrop {break;}
        }
        let drop=world.actors[0].as_ref().unwrap();
        assert_eq!(drop.state.stage,Stage::DeadItemDrop);
        let pickup=drop.state.pos.map(|v|v.0);
        let offer=|pos|world.offered_stick(pos,core::iter::once(drop.owner.slot),|key|key==drop.owner);
        assert_eq!(offer(pickup),Some(drop.owner));
        assert_eq!(offer([pickup[0]+50*256,pickup[1],pickup[2]]),None);
        assert_eq!(offer([pickup[0],pickup[1]+10*256,pickup[2]]),None);
        assert!(world.parent_stick(0));assert!(!world.parent_stick(0));
        world.update(player,&model,Some(&col));
        let dead=world.actors[0].as_ref().unwrap();
        assert_eq!(dead.state.stage,Stage::Dead);assert_eq!(dead.frame,S::ZERO);
        assert_eq!(dead.joints.as_slice(),model.frame(1,0).unwrap());
        for _ in 0..200 {world.update(player,&model,Some(&col));}
        assert_eq!(world.actors[0].as_ref().unwrap().state.stage,Stage::Regrow);
        for _ in 0..20 {world.update(player,&model,Some(&col));}
        assert_eq!(world.actors[0].as_ref().unwrap().state.stage,Stage::Idle);
    }
}
