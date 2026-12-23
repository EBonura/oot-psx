//! Copied file-selection state. Card I/O finishes before the boot bank retires.
use crate::{manual_save,save::SaveContext,scene_runtime};
use psx_mc::{Block,Card};
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum ReadError {Storage(manual_save::Error),Scene(u8)}
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum Slot {Empty,Occupied{health:u16,capacity:u16,rupees:u16,deaths:u16,quest_items:u32,name:[u8;8]},Failed(ReadError)}
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub struct Startup {pub slot:usize,pub entrance:Option<u16>,pub ignored_read_error:Option<ReadError>}
impl Startup {pub const fn new_file(slot:usize,reason:Option<ReadError>)->Self{Self{slot,entrance:None,ignored_read_error:reason}}}
fn require_directory<B:Block>(card:&mut Card<B>)->Result<(),ReadError>{
    match card.is_formatted(){
        Ok(true)=>Ok(()),
        Ok(false)=>Err(ReadError::Storage(manual_save::Error::Card(psx_mc::Error::NotFormatted))),
        Err(error)=>Err(ReadError::Storage(manual_save::Error::Card(error))),
    }
}
/// Only a genuinely absent file is empty. No-card and corrupt data stay errors.
#[inline(never)]
#[cfg_attr(target_arch="mips",link_section=".oot_boot")]
pub fn probe<B:Block>(card:&mut Card<B>,slot:usize,save:&mut SaveContext)->Slot {
    if let Err(error)=require_directory(card){return Slot::Failed(error);}
    match manual_save::read_slot(card,slot,save){
        Ok(())=>Slot::Occupied{health:save.health,capacity:save.health_capacity,rupees:save.rupees(),deaths:save.deaths,quest_items:save.inventory.quest_items,name:save.player_name},
        Err(manual_save::Error::Card(psx_mc::Error::NotFound))=>Slot::Empty,
        Err(error)=>Slot::Failed(ReadError::Storage(error)),
    }
}
/// Re-read the selected slot; the card may have changed since the menu probe.
#[inline(never)]
#[optimize(size)]
#[cfg_attr(target_arch="mips",link_section=".oot_boot")]
pub fn select<B:Block>(card:&mut Card<B>,slot:usize,save:&mut SaveContext)->Result<Startup,ReadError>{
    require_directory(card)?;
    match manual_save::read_slot(card,slot,save){
        // A file made at the name entry and not saved since: the new game, with its name (`cutsceneIndex` 0xFFF1's prologue).
        Ok(()) if save.saved_scene==manual_save::FRESH_SCENE=>{save.reset_new_game();Ok(Startup::new_file(slot,None))},
        Ok(())=>{
            let scene=save.saved_scene;
            let entrance=save.open_saved_child().ok_or(ReadError::Scene(scene))?;
            if scene_runtime::respawn(entrance).is_none(){return Err(ReadError::Scene(scene));}
            Ok(Startup{slot,entrance:Some(entrance),ignored_read_error:None})
        },
        Err(manual_save::Error::Card(psx_mc::Error::NotFound))=>{
            save.reset_new_game();Ok(Startup::new_file(slot,None))
        },
        Err(error)=>Err(ReadError::Storage(error)),
    }
}
/// Explicit cardless/read-error new-game choice initializes RAM only.
pub fn new_without_loading(slot:usize,error:ReadError,save:&mut SaveContext)->Startup{
    save.reset_new_game();Startup::new_file(slot,Some(error))
}
#[cfg(test)]mod tests{
    use super::*;use psx_mc::RamCard;
    #[test]
    fn route_saves_reopen_at_child_entrances_with_earned_progress() {
        let mut card = Card::new(RamCard::new());
        card.format().unwrap();
        for scene in [0x51, 0x5b, 0x26, 0x27, 0x28, 0x29, 0x55, 0x34, 0x2d, 0x00, 0x11] {
            let mut save = SaveContext::new_game();
            save.health = 8;
            save.inventory.quest_items |= 1 << 18;
            save.give_item(0x07, None).unwrap();
            save.set_event_check(0x1c, true).unwrap();
            let flags = save.enter_scene(scene).unwrap();
            save.manual_save_scene(scene, &flags).unwrap();
            manual_save::write_slot(&mut card, 1, &save).unwrap();

            let mut loaded = SaveContext::new_game();
            let startup = select(&mut card, 1, &mut loaded).unwrap();
            let entrance = if matches!(scene, 0x00 | 0x11) { 0x000 } else { 0x0bb };
            assert_eq!(startup.entrance, Some(entrance));
            assert_eq!(loaded.saved_scene, scene);
            assert_eq!(loaded.health, 0x30);
            assert_ne!(loaded.inventory.quest_items & (1 << 18), 0);
            assert_eq!(loaded.inventory.items[7], 0x07);
            assert!(loaded.event_check(0x1c).unwrap());
        }
        let mut save = SaveContext::new_game();
        save.saved_scene = 0x47; // Cutscene map has no playable entrance.
        manual_save::write_slot(&mut card, 1, &save).unwrap();
        assert_eq!(select(&mut card, 1, &mut save), Err(ReadError::Scene(0x47)));
    }
    #[test]fn selected_slot_cold_open_and_read_errors_are_distinct(){
        let mut card=Card::new(RamCard::new());let mut save=SaveContext::new_game();
        assert!(matches!(probe(&mut card,0,&mut save),Slot::Failed(_)));
        card.format().unwrap();assert_eq!(probe(&mut card,0,&mut save),Slot::Empty);
        save.entrance_index=0x266;save.saved_scene=0x55;save.fill_wallet(41);save.health=8;save.deaths=3;save.player_name=[0xB0;8];
        manual_save::write_slot(&mut card,2,&save).unwrap();
        assert_eq!(probe(&mut card,2,&mut save),Slot::Occupied{health:8,capacity:48,rupees:41,deaths:3,quest_items:0,name:[0xB0;8]});
        let startup=select(&mut card,2,&mut save).unwrap();assert_eq!(startup.entrance,Some(0xbb));
        assert_eq!(startup.slot,2);assert_eq!(save.health,48);assert_eq!(save.rupees(),41);
        card.write("BASLUS-00000OOTPSX03","OOT PSX",b"bad data").unwrap();
        assert!(select(&mut card,2,&mut save).is_err());assert_eq!(save.rupees(),41);
        let error=ReadError::Storage(manual_save::Error::Card(psx_mc::Error::NoCard));
        let explicit=new_without_loading(2,error,&mut save);assert_eq!(explicit.ignored_read_error,Some(error));
        assert_eq!(save.rupees(),0);
    }
    /// The control scheme (`bind::SCHEME_INFO_FLAG`) is written with a new file and with a manual save, and read back with the
    /// file: a file made as Modern opens as Modern before and after its first save, one made as Classic as Classic; nothing
    /// else of a new game changes with it.
    #[test]
    fn the_control_scheme_travels_with_the_file_through_creation_and_a_manual_save() {
        const F: u16 = crate::bind::SCHEME_INFO_FLAG;
        let mut card = Card::new(RamCard::new());
        card.format().unwrap();
        for (slot, modern) in [(0, true), (1, false)] {
            let mut save = SaveContext::new_game();
            save.set_info(F, modern).unwrap();
            manual_save::create_slot(&mut card, slot, &mut save, [0xAB; 8]).unwrap();
            // Another file's read leaves its own scheme in memory; opening this one brings this one's back.
            let mut loaded = SaveContext::new_game();
            loaded.set_info(F, !modern).unwrap();
            assert_eq!(select(&mut card, slot, &mut loaded).unwrap().entrance, None, "a fresh file is the new game");
            assert_eq!(loaded.info(F), Ok(modern));
            let mut plain = SaveContext::new_game();
            plain.reset_new_game();
            plain.player_name = loaded.player_name;
            plain.set_info(F, modern).unwrap();
            let (mut a, mut b) = ([0u8; crate::save::codec::SIZE], [0u8; crate::save::codec::SIZE]);
            crate::save::codec::encode(&loaded, &mut a).unwrap();
            crate::save::codec::encode(&plain, &mut b).unwrap();
            assert!(a == b, "the scheme bit is the only difference from a plain new game");
            // The game's manual save, then a cold read.
            let flags = loaded.enter_scene(0x34).unwrap();
            loaded.manual_save_scene(0x34, &flags).unwrap();
            manual_save::write_slot(&mut card, slot, &loaded).unwrap();
            let mut cold = SaveContext::new_game();
            cold.set_info(F, !modern).unwrap();
            assert!(select(&mut card, slot, &mut cold).unwrap().entrance.is_some());
            assert_eq!(cold.info(F), Ok(modern));
        }
        // No file: the new game keeps the scheme chosen in this visit.
        let mut save = SaveContext::new_game();
        save.set_info(F, true).unwrap();
        assert_eq!(select(&mut card, 2, &mut save).unwrap().entrance, None);
        assert_eq!(save.info(F), Ok(true));
    }
}
