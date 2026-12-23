//! Explicit OoT manual memory-card operation using the published SDK API.
//! No formatting, automatic write or foreign-payload replacement.
use crate::save::{SaveContext,codec};
use psx_mc::{Block,Card};
pub const NAME:&str="BASLUS-00000OOTPSX01";
const NAMES:[&str;3]=[NAME,"BASLUS-00000OOTPSX02","BASLUS-00000OOTPSX03"];
const TITLE:&str="OOT PSX";
#[derive(Clone,Copy,Debug,PartialEq,Eq)]pub enum Error{Card(psx_mc::Error),Codec(codec::Error),Verify,Slot}
impl From<psx_mc::Error> for Error{fn from(v:psx_mc::Error)->Self{Self::Card(v)}}
impl From<codec::Error> for Error{fn from(v:codec::Error)->Self{Self::Codec(v)}}
/// The card in slot 1, every use of it in the game (one instance of the filesystem code). Its commit waits are spent a video period
/// at a time with the music pumped, instead of in one held spin: each frame write is sent without the driver's commit spin and
/// followed by [`psx_mc::SETTLE_VBLANKS`] periods (the wait `psx_mc::CardJob` keeps). Inside [`paced`] every third frame read also
/// gives up a period. The frame on screen stays up and the music plays while a save of seconds runs; input is not read until it ends.
pub struct Paced(pub psx_mc::HardwareCard);
pub type GameCard=Card<Paced>;
#[inline(always)]
pub fn game_card()->GameCard{Card::new(Paced(psx_mc::HardwareCard::new(psx_mc::Slot::One)))}
static mut PACING:bool=false;
static mut PACED_READS:u8=0;
#[inline(never)]
fn pace(){crate::frametime::pump_music();crate::vbl::wait();}
impl Block for Paced{
    fn read_frame(&mut self,frame:u16,out:&mut [u8;psx_mc::FRAME_SIZE])->psx_mc::Result<()>{
        let read=self.0.read_frame(frame,out);
        // SAFETY: single-threaded.
        unsafe{if PACING{PACED_READS+=1;if PACED_READS>=3{PACED_READS=0;pace();}}}
        read
    }
    // Every write is paced, a save's or the brightness setting's: the commit wait is never a held spin (one transaction path).
    fn write_frame(&mut self,frame:u16,data:&[u8;psx_mc::FRAME_SIZE])->psx_mc::Result<()>{
        self.0.write_frame_unsettled(frame,data)?;
        for _ in 0..psx_mc::SETTLE_VBLANKS{pace();}
        Ok(())
    }
}
/// Run `f` (a save) with the card's waits spent on video periods ([`Paced`]).
#[inline(always)]
pub fn paced<R>(f:impl FnOnce()->R)->R{
    // SAFETY: single-threaded.
    unsafe{PACING=true;PACED_READS=0;}
    let result=f();
    unsafe{PACING=false;}
    result
}
#[inline(never)]
#[cfg_attr(target_arch="mips",link_section=".overlay.oot_pause.text")]
pub fn write<B:Block>(card:&mut Card<B>,save:&SaveContext)->Result<(),Error>{write_slot(card,0,save)}
#[inline(never)]
#[cfg_attr(target_arch="mips",link_section=".overlay.oot_pause.text")]
#[optimize(size)]
pub fn write_slot<B:Block>(card:&mut Card<B>,slot:usize,save:&SaveContext)->Result<(),Error>{write_body(card,slot,save)}
/// `Sram_InitSave`: the file select writes a new file as its name is confirmed (z_file_nameset.c), from the boot bank. The file is
/// marked [`FRESH_SCENE`] in place of a saved scene, as the original's file carries `cutsceneIndex` 0xFFF1: opening it starts the
/// new game's prologue. `save` is left as the new game it wrote.
#[inline(never)]
#[cfg_attr(target_arch="mips",link_section=".oot_boot")]
#[optimize(size)]
pub fn create_slot<B:Block>(card:&mut Card<B>,slot:usize,save:&mut SaveContext,name:[u8;8])->Result<(),Error>{
    save.player_name=name;save.reset_new_game();
    save.saved_scene=FRESH_SCENE;let result=write_boot(card,slot,save);save.saved_scene=0x34;result
}
/// The saved-scene byte of a file made at the name entry and never saved since (no scene has this id).
pub const FRESH_SCENE:u8=0xff;
#[inline(always)]
fn write_body<B:Block>(card:&mut Card<B>,slot:usize,save:&SaveContext)->Result<(),Error>{
    let name=*NAMES.get(slot).ok_or(Error::Slot)?;
    let mut prior=[0u8;codec::SIZE];
    match card.read(name,&mut prior){
        Ok(n)=>codec::validate(&prior[..n])?,
        Err(psx_mc::Error::NotFound)=>{},
        Err(e)=>return Err(e.into()),
    }
    let mut payload=[0u8;codec::SIZE];codec::encode(save,&mut payload)?;
    // Every frame is read back before the next is written, and the previous file is released only after that.
    match card.write_verified(name,TITLE,&payload,None){
        Err(psx_mc::Error::BadChecksum)=>Err(Error::Verify),
        // An unformatted card has no free block either: tell the two apart.
        Err(psx_mc::Error::NoSpace) if card.is_formatted()==Ok(false)=>Err(Error::Card(psx_mc::Error::NotFormatted)),
        other=>other.map_err(Error::Card),
    }
}
#[inline(never)]
pub fn read<B:Block>(card:&mut Card<B>,save:&mut SaveContext)->Result<(),Error>{read_slot(card,0,save)}
#[inline(never)]
#[cfg_attr(target_arch="mips",link_section=".oot_boot")]
#[optimize(size)]
pub fn read_slot<B:Block>(card:&mut Card<B>,slot:usize,save:&mut SaveContext)->Result<(),Error>{
    let name=*NAMES.get(slot).ok_or(Error::Slot)?;
    let mut payload=[0u8;codec::SIZE];let n=card.read(name,&mut payload)?;
    codec::decode(&payload[..n],save)?;Ok(())
}
/// `Sram_EraseSave` from the file select (z_file_copy_erase.c FileSelect_EraseAnim1): the file leaves the card. Only a file that reads
/// back as one of this game's is deleted (it is decoded into `save`, which the caller reads again); anything else under the name stays.
#[inline(never)]
#[cfg_attr(target_arch="mips",link_section=".oot_boot")]
#[optimize(size)]
pub fn erase_slot<B:Block>(card:&mut Card<B>,slot:usize,save:&mut SaveContext)->Result<(),Error>{
    read_slot(card,slot,save)?;
    card.delete(NAMES[slot])?;
    Ok(())
}
/// `Sram_CopySave` from the file select (FileSelect_CopyConfirm): file `from` is read and written as the empty file `to`, which is
/// read back and compared. A file already under `to`'s name is never replaced. `save` is scratch.
#[inline(never)]
#[cfg_attr(target_arch="mips",link_section=".oot_boot")]
#[optimize(size)]
pub fn copy_slot<B:Block>(card:&mut Card<B>,from:usize,to:usize,save:&mut SaveContext)->Result<(),Error>{
    match read_slot(card,to,save){Err(Error::Card(psx_mc::Error::NotFound))=>{},Ok(())=>return Err(Error::Slot),Err(e)=>return Err(e)}
    read_slot(card,from,save)?;
    write_boot(card,to,save)
}
/// [`write_body`] once for the boot bank (a new file, a copy).
#[inline(never)]
#[cfg_attr(target_arch="mips",link_section=".oot_boot")]
#[optimize(size)]
fn write_boot<B:Block>(card:&mut Card<B>,slot:usize,save:&SaveContext)->Result<(),Error>{write_body(card,slot,save)}
/// Why the card refused a write, and what the player can do about it: `REFUSALS[refusal(error)]`. A replacement is written before the
/// old file goes, and a save is one block (`tests::a_full_card_needs_exactly_one_free_block`), so one free block is always enough.
pub const REFUSALS:[[&str;2];4]=[
    ["THE MEMORY CARD FAILED","CHECK THE CARD AND TRY AGAIN"],
    ["NO MEMORY CARD","INSERT ONE AND TRY AGAIN"],
    ["THE MEMORY CARD IS FULL","FREE 1 BLOCK AND TRY AGAIN"],
    ["THE CARD IS NOT FORMATTED","INSERT A FORMATTED CARD"],
];
#[inline(always)]
pub fn refusal(error:Error)->u8{match error{
    Error::Card(psx_mc::Error::NoCard)=>1,Error::Card(psx_mc::Error::NoSpace)=>2,Error::Card(psx_mc::Error::NotFormatted)=>3,_=>0,
}}
/// The refusal of the last [`save_file`] that failed.
pub static mut REFUSED:u8=0;
/// Save Yes in the pause menu and after a death alike, from the Pause image (installed all play, and beside Mode).
#[inline(never)]
#[cfg_attr(target_arch="mips",link_section=".overlay.oot_pause.text")]
#[optimize(size)]
pub fn save_file(save:&mut SaveContext,(slot,scene,flags):File<'_>)->Result<(),Error>{
    crate::sfx::play_id(crate::sfx_ids::NA_SE_SY_PIECE_OF_HEART);
    save.manual_save_scene(scene,flags).map_err(|_|Error::Verify)?;
    let mut card=game_card();
    let result=paced(||write_slot(&mut card,slot,save));
    // SAFETY: single-threaded.
    if let Err(error)=result{unsafe{REFUSED=refusal(error);}}
    result
}
/// The file slot, the scene's original number and its flags.
pub type File<'a>=(usize,u8,&'a crate::save::ActiveSceneFlags);
#[cfg(test)]mod tests{use super::*;use psx_mc::RamCard;
#[test]fn manual_storage_roundtrip_replacement_and_foreign_refusal(){
    let mut card=Card::new(RamCard::new());card.format().unwrap();
    let mut save=SaveContext::new_game();save.fill_wallet(41);save.equipment.current=0x1111;
    write(&mut card,&save).unwrap();save.fill_wallet(1);write(&mut card,&save).unwrap();
    let mut cold=SaveContext::new_game();read(&mut card,&mut cold).unwrap();assert_eq!(cold.rupees(),42);assert_eq!(cold.equipment.current,0x1111);
    card.write(NAME,TITLE,b"foreign payload").unwrap();assert_eq!(write(&mut card,&save),Err(Error::Codec(codec::Error::Size)));
    let mut prior=[0u8;32];let n=card.read(NAME,&mut prior).unwrap();assert_eq!(&prior[..n],b"foreign payload");
}
#[test]fn selected_file_slots_keep_independent_progress(){let mut card=Card::new(RamCard::new());card.format().unwrap();let mut first=SaveContext::new_game();first.fill_wallet(41);write_slot(&mut card,0,&first).unwrap();let mut second=SaveContext::new_game();second.fill_wallet(2);write_slot(&mut card,2,&second).unwrap();read_slot(&mut card,0,&mut second).unwrap();assert_eq!(second.rupees(),41);read_slot(&mut card,2,&mut first).unwrap();assert_eq!(first.rupees(),2);assert_eq!(write_slot(&mut card,3,&first),Err(Error::Slot));}
#[test]fn erase_removes_only_this_games_file_and_copy_fills_only_an_empty_file(){
    let mut card=Card::new(RamCard::new());card.format().unwrap();
    let mut save=SaveContext::new_game();save.fill_wallet(41);write_slot(&mut card,0,&save).unwrap();
    let mut scratch=SaveContext::new_game();
    // Copy: the empty file 2 becomes file 0 byte for byte; an occupied target and an empty source are refused, nothing changes.
    copy_slot(&mut card,0,2,&mut scratch).unwrap();
    let (mut a,mut b)=([0u8;codec::SIZE],[0u8;codec::SIZE]);
    let n=card.read(NAMES[0],&mut a).unwrap();assert_eq!(card.read(NAMES[2],&mut b).unwrap(),n);assert_eq!(a,b);
    assert_eq!(copy_slot(&mut card,0,2,&mut scratch),Err(Error::Slot));
    assert_eq!(copy_slot(&mut card,1,2,&mut scratch),Err(Error::Slot));
    assert_eq!(copy_slot(&mut card,1,1,&mut scratch),Err(Error::Card(psx_mc::Error::NotFound)));
    assert_eq!(copy_slot(&mut card,0,3,&mut scratch),Err(Error::Slot));
    // Erase: file 0 goes, file 2 stays; an empty file and a foreign payload are refused and left alone.
    erase_slot(&mut card,0,&mut scratch).unwrap();
    let mut cold=SaveContext::new_game();
    assert_eq!(read_slot(&mut card,0,&mut cold),Err(Error::Card(psx_mc::Error::NotFound)));
    read_slot(&mut card,2,&mut cold).unwrap();assert_eq!(cold.rupees(),41);
    assert_eq!(erase_slot(&mut card,0,&mut scratch),Err(Error::Card(psx_mc::Error::NotFound)));
    card.write(NAMES[1],TITLE,b"foreign payload").unwrap();
    assert!(matches!(erase_slot(&mut card,1,&mut scratch),Err(Error::Codec(_))));
    let n=card.read(NAMES[1],&mut a).unwrap();assert_eq!(&a[..n],b"foreign payload");
    assert_eq!(erase_slot(&mut card,3,&mut scratch),Err(Error::Slot));
    // The card after an erase is the card after the SDK's delete, frame for frame.
    let mut cards=[Card::new(RamCard::new()),Card::new(RamCard::new())];
    for c in &mut cards{c.format().unwrap();write_slot(c,1,&save).unwrap();write_slot(c,0,&save).unwrap();write_slot(c,2,&save).unwrap();}
    erase_slot(&mut cards[0],0,&mut scratch).unwrap();cards[1].delete(NAMES[0]).unwrap();
    for frame in 0..psx_mc::FRAME_COUNT as u16{
        let (mut x,mut y)=([0u8;psx_mc::FRAME_SIZE],[0u8;psx_mc::FRAME_SIZE]);
        cards[0].device().read_frame(frame,&mut x).unwrap();cards[1].device().read_frame(frame,&mut y).unwrap();assert_eq!(x,y,"frame {frame}");
    }
}
/// A card that acknowledges write number `drop` and does not keep it.
struct Forgetful{card:RamCard,writes:usize,drop:usize}
impl Block for Forgetful{
    fn read_frame(&mut self,frame:u16,out:&mut [u8;psx_mc::FRAME_SIZE])->psx_mc::Result<()>{self.card.read_frame(frame,out)}
    fn write_frame(&mut self,frame:u16,data:&[u8;psx_mc::FRAME_SIZE])->psx_mc::Result<()>{
        self.writes+=1;if self.writes-1==self.drop{return Ok(());}
        self.card.write_frame(frame,data)
    }
}
#[test]fn a_write_the_card_drops_never_costs_a_save(){
    const OTHER:&str="BASCUS-94163OTHER";
    let mut old=SaveContext::new_game();old.fill_wallet(41);let mut new=SaveContext::new_game();new.fill_wallet(77);
    // Save over a file, save a first file, copy into an empty one, erase.
    for operation in 0..4{
        for drop in 0..{
            let mut card=Card::new(Forgetful{card:RamCard::new(),writes:0,drop:usize::MAX});card.format().unwrap();
            card.write(OTHER,"OTHER",&[7;3000]).unwrap();if operation!=1{write_slot(&mut card,0,&old).unwrap();}
            let start=card.device().writes;card.device().drop=start+drop;
            let mut scratch=SaveContext::new_game();
            let result=match operation{0|1=>write_slot(&mut card,0,&new),2=>copy_slot(&mut card,0,2,&mut scratch),_=>erase_slot(&mut card,0,&mut scratch)};
            let done=card.device().writes-start<=drop;card.device().drop=usize::MAX;
            let mut load=|slot|{let mut save=SaveContext::new_game();read_slot(&mut card,slot,&mut save).map(|()|save.rupees())};
            let (first,third)=(load(0),load(2));
            match operation{
                0=>{assert!(matches!(first,Ok(41|77)),"write {drop}: {result:?} {first:?}");if result.is_ok(){assert_eq!(first,Ok(77),"write {drop}");}}
                1=>if result.is_ok(){assert_eq!(first,Ok(77),"first write {drop}");}
                2=>{assert_eq!(first,Ok(41));if result.is_ok(){assert_eq!(third,Ok(41),"copy {drop}");}}
                _=>assert!(matches!(first,Ok(41)|Err(Error::Card(psx_mc::Error::NotFound))),"erase {drop}: {first:?}"),
            }
            let mut other=[0u8;3000];assert_eq!(card.read(OTHER,&mut other),Ok(3000));assert_eq!(other,[7;3000]);
            if done{assert!(result.is_ok());assert!(drop>0);break;}
        }
    }
}
#[test]fn unformatted_card_is_reported_and_never_formatted(){let mut card=Card::new(RamCard::new());assert_eq!(write(&mut card,&SaveContext::new_game()).map_err(refusal),Err(3));assert!(!card.is_formatted().unwrap());}
#[test]fn a_full_card_needs_exactly_one_free_block(){
    // Over an old file and as a first one: no free block refuses the save and changes nothing, one takes it.
    for replace in [false,true]{
        let mut card=Card::new(RamCard::new());card.format().unwrap();
        let mut save=SaveContext::new_game();save.fill_wallet(41);
        if replace{write_slot(&mut card,0,&save).unwrap();}
        let mut fill=0;while card.free_blocks().unwrap()>0{card.write(&format!("BASCUS-FILL{fill:02}"),"FILL",b"other").unwrap();fill+=1;}
        save.fill_wallet(77);assert_eq!(write_slot(&mut card,0,&save).map_err(refusal),Err(2));
        let mut old=SaveContext::new_game();
        assert_eq!(read_slot(&mut card,0,&mut old).map(|()|old.rupees()),if replace{Ok(41)}else{Err(Error::Card(psx_mc::Error::NotFound))});
        card.delete("BASCUS-FILL00").unwrap();assert_eq!(card.free_blocks(),Ok(1));
        write_slot(&mut card,0,&save).unwrap();read_slot(&mut card,0,&mut old).unwrap();assert_eq!(old.rupees(),99);
    }
}
}
