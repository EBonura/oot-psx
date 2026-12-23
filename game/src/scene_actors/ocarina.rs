//! The Ocarina owner (module 31, WORLD chunk 160, mirror 0x805E8000): free play on the Fairy Ocarina (`Player_Action_8084E3C4`,
//! `Message_StartOcarina(OCARINA_ACTION_FREE_PLAY)`, `AudioOcarina_PlayControllerInput`). It is read into the Pause owner's slot a
//! few sectors a frame once the ocarina's C button is pressed (no frame waits for the whole read) and retired once the ocarina is away,
//! so neither its code nor its data (Link's three ocarina clips and his right hand holding the ocarina) is resident or takes
//! extra workspace. Pause is already disabled throughout free play. The resident part is the state below and [`step`], which reads the image and retires it; its one
//! root runs in the Player phase's lease (`main.rs`), and the hand is drawn by the farewell's hand draw (the Player owner's).
use super::{admission::Scene, consumer::Consumer};
use crate::gameplay_objects::Models;
use crate::player::Player;
use crate::skeleton::Skm;
use psx_pad::{button, ButtonState, PadState};
pub const MODULE_ID:u32=31;
pub const CHUNK:u32=160;
pub const LINK:u32=0x805E8000;
macro_rules! root {
 ($name:ident,$veneer:ident,$export:literal,($($arg:ident:$ty:ty),*)->$ret:ty,$body:block)=>{
  #[inline(never)]
  #[cfg_attr(target_arch="mips",link_section=".overlay.oot_ocarina.text")]
  #[optimize(size)]
  #[cfg_attr(target_arch="mips",export_name=$export)]
  pub fn $name($($arg:$ty),*)->$ret $body
  #[inline(never)]
  #[no_mangle]
  #[cfg_attr(target_arch="mips",link_section=".text.oot_actor_veneer")]
  pub fn $veneer($($arg:$ty),*)->$ret { $name($($arg),*) }
 };
}

#[repr(C, align(4))]
struct Aligned<const N: usize>([u8; N]);
/// okarina_start, okarina_swing, okarina_end (`oot-extract --ocarina-bank`), in this order.
#[cfg_attr(target_arch="mips",link_section=".overlay.oot_ocarina.rodata")]
static CLIPS:Aligned<{include_bytes!("../../../data/actors/ocarina_link.skm").len()}>=Aligned(*include_bytes!("../../../data/actors/ocarina_link.skm"));
/// gLinkChildRightHandHoldingFairyOcarinaNearDL (`PLAYER_MODELTYPE_RH_OCARINA`).
#[cfg_attr(target_arch="mips",link_section=".overlay.oot_ocarina.rodata")]
static HAND_PRM:Aligned<{include_bytes!("../../../data/actors/link_ocarina_hand.prm").len()}>=Aligned(*include_bytes!("../../../data/actors/link_ocarina_hand.prm"));
/// NA_SE_OC_OCARINA as the Fairy Ocarina plays it, at OCARINA_PITCH_C4 (`oot-extract --ocarina-voice`): its table
/// (`crate::sfx::ocarina_voice`). Its SPU-ADPCM is a disc chunk of its own the image streams to SPU RAM while Link raises the ocarina.
#[cfg_attr(target_arch="mips",link_section=".overlay.oot_ocarina.rodata")]
static VOICE:Aligned<{include_bytes!("../../../data/audio/ocarina_voice.bin").len()}>=Aligned(*include_bytes!("../../../data/audio/ocarina_voice.bin"));
/// B's "Stop" (DO_ACTION_STOP) and the "Throw" it borrows the HUD page cell of, 48x16 4-bit each (`oot-extract --ocarina-labels`).
#[cfg_attr(target_arch="mips",link_section=".overlay.oot_ocarina.rodata")]
static LABELS:Aligned<768>=Aligned(*include_bytes!("../../../data/actors/ocarina_labels.bin"));
/// Put label `k` (0 "Stop", 1 "Throw") in the cell (`hud::draw_ocarina_stop`).
#[inline(never)]
#[cfg_attr(target_arch="mips",link_section=".overlay.oot_ocarina.text")]
fn label(k:usize){
 crate::vram_map::put(crate::vram_map::HUD,psx_vram::VramRect::new(960,crate::hud::OCARINA_STOP_V,12,16),&LABELS.0[k*384..k*384+384]);
}
/// The voice's ADPCM bytes (`music::ocarina_voice_read`) and sectors.
const ADPCM:u32=include_bytes!("../../../data/audio/ocarina_voice.adpcm").len() as u32;
const ADPCM_SECTORS:u8=ADPCM.div_ceil(2048) as u8;
const _: () = assert!(ADPCM_SECTORS == 7); // audio_cook checks the seven-sector loan
const CLIP_START:usize=0;
const CLIP_SWING:usize=1;
const CLIP_END:usize=2;

/// Where free play is: [`Play::phase`].
pub const IDLE:u8=0;
/// The ocarina's C button was pressed: the image is being read ([`Play::read`] steps so far); Link stands still.
pub const READING:u8=1;
/// okarina_start (`Player_Action_8084E3C4`'s first part).
pub const RAISING:u8=2;
/// okarina_swing loops while free play takes the notes.
pub const PLAYING:u8=3;
/// B ("Stop"): okarina_end, then Link is his own again (`func_8083A098`).
pub const LOWERING:u8=4;
/// okarina_end is over and the image has undone what it did: [`step`] retires it.
pub const DONE:u8=5;
/// The notes are off. Reinstall Pause in the same bounded reads before yielding control.
const RESTORING:u8=6;
/// Sectors of the image read a frame ([`Consumer::stream_modal`]).
const SECTORS_A_FRAME:u32=2;
/// Free play's state: resident, a few words. `OOT_OCARINA` for the journeys (phase first).
#[repr(C)]
pub struct Play{
 pub phase:u8,
 /// Read steps of the image so far ([`READING`]).
 pub read:u8,
 /// The hand's textures are in VRAM and the music is ducked.
 uploaded:bool,
 /// The note sounding (0..=4: D4, F4, A4, B4, D5; 0xFF none), its pitch in semitones above C4 as last struck (R and Z included), the
 /// note buttons pressed and still held (`sOcarinaInputButtonPress`) and the ones held as free play began, which play nothing until
 /// the held set changes (`sOcarinaInputButtonStart`).
 note:u8,
 pitch:i8,
 held:u16,
 start:u16,
 /// The clip's frame, Q12.
 frame:u32,
 /// The vibrato's phase.
 lfo:u16,
 /// The hand model's copy for this frame's draw ([`hand`]).
 hand:Option<crate::prm::Prm<'static>>,
 /// Where the voice's ADPCM is in SPU RAM (0: nowhere, the note is silent) and the mixer's handle of the note sounding.
 spu:u32,
 voice:Option<u16>,
 /// Sectors of the area's play sounds the voice went over (0: it found room of its own) and how many are back so far.
 swap:u8,
 restored:u8,
 /// Sectors of the voice's ADPCM in SPU RAM so far (the notes sound once all are).
 voiced:u8,
 /// The SPU pitch of the note sounding, 0 for none (for the journeys).
 sounding:u16,
}
impl Play{pub const fn new()->Self{Self{phase:IDLE,read:0,uploaded:false,note:0xFF,pitch:0,held:0,start:0,frame:0,lfo:0,hand:None,spu:0,voice:None,swap:0,restored:0,voiced:0,sounding:0}}}
#[no_mangle]
pub static mut OOT_OCARINA:Play=Play::new();

/// Free play is on (the ocarina's read included): Link takes no input, the pause does not open, the sword does not swing.
#[inline(always)]
pub fn active()->bool{unsafe{OOT_OCARINA.phase!=IDLE}}
/// Free play's HUD (B reading "Stop" and nothing else) is up: from okarina_start's end until B.
#[inline(always)]
pub fn stop_hud()->bool{unsafe{OOT_OCARINA.phase==PLAYING}}

/// Sounding note after the initial held-button suppression.
#[inline(always)]
pub fn sounding_key() -> u8 { unsafe { OOT_OCARINA.note } }
/// Link's pose comes from the ocarina's clips (the image posed him this frame).
#[inline(always)]
pub fn posing()->bool{unsafe{OOT_OCARINA.phase>=RAISING&&OOT_OCARINA.phase<DONE}}
/// His right hand holding the ocarina, for this frame's draw: a copy the image made above everything loaded (nothing is read between
/// its update and the draw while the ocarina plays).
#[inline(always)]
pub fn hand()->Option<&'static crate::prm::Prm<'static>>{
 unsafe{if posing(){(*core::ptr::addr_of!(OOT_OCARINA.hand)).as_ref()}else{None}}
}

/// Free play's resident step, once a frame before Link's update: start it on `request` (the ocarina's C button, `held_items`), read the
/// image a few sectors a frame, retire it once its put-away is over. Out of line and outside `run_game`.
#[inline(never)]
#[optimize(size)]
pub fn step(code:&mut Consumer,request:bool,link:&mut Player){
 let play=unsafe{&mut *core::ptr::addr_of_mut!(OOT_OCARINA)};
 #[cfg(feature="ocadiag")] unsafe{let d=&mut *core::ptr::addr_of_mut!(crate::held_items::OOT_OCA_DIAG);d[11]=u8::from(request)|play.phase<<4;d[12]=d[12].wrapping_add(1);if request{d[13]=d[13].wrapping_add(1);}}
 match play.phase{
  // Only what the read needs is set here; the image sets the rest when it first runs (`ocarina_run`).
  // No pause call or binding survives this boundary. Its image is larger than free play even in
  // rooms where the last byte of the actor workspace is occupied (Kokiri and the Tree).
  IDLE=>{if request&&unsafe{code.retire(Scene::Pause)}.is_ok(){play.phase=READING;play.read=0;play.uploaded=false;link.speed_xz=0;}}
  READING|RESTORING=>{
   let raising=play.phase==READING;
   let owner=if raising{Scene::Ocarina}else{Scene::Pause};
   let read=code.stream_modal(owner,u32::from(play.read)*SECTORS_A_FRAME,SECTORS_A_FRAME);
   if code.contains(owner){play.phase=if raising{RAISING}else{IDLE};}
   else if read.is_ok(){play.read+=1;}
   // A failed load never leaves an unpublished owner in the workspace. Roll back to
   // Pause and retry a transient disc fault from sector zero before enabling Start.
   else{code.abandon_modal();play.read=0;play.phase=RESTORING;}
  }
  // The hand reference is clear before DONE and the last Player lease has ended.
  DONE=>{if unsafe{code.retire(Scene::Ocarina)}.is_ok(){play.read=0;play.phase=RESTORING;}}
  _=>{}
 }
}

#[inline(always)]
fn bank()->Option<Skm<'static>>{Skm::new(&CLIPS.0)}
const HAND_BYTES:usize=include_bytes!("../../../data/actors/link_ocarina_hand.prm").len();

/// Each note in semitones above C4 (the cooked voice's pitch): D4 (A), F4 (C-down), A4 (C-right), B4 (C-left), D5 (C-up)
/// (`AudioOcarina_PlayControllerInput`: OCARINA_PITCH_D4, _F4, _A4, _B4, _D5).
const NOTE_SEMITONES:[i8;5]=[2,5,9,11,14];
/// 2^(n/12) in Q12 for n = -2..=19: a note (one semitone up or down with R or Z) and the stick's bend of up to two semitones either
/// way (`AudioOcarina_BendPitchTwoSemitones`), between two entries by the bend's fraction.
const SEMITONE_Q12:[u16;22]=[3649,3866,4096,4340,4598,4871,5161,5468,5793,6137,6502,6889,7298,7732,8192,8679,9195,9742,10321,10935,11585,12274];

// One update of free play, in the Player phase's lease after Link's update: the clips' time, the notes, B, Link's pose from the clips,
// the hand's copy for the draw. At the end of okarina_end it undoes what it did (the music back up, the reward's texture slots back)
// and leaves the image to `step`.
root!(ocarina_run,oot_ocarina_call_run,"oot_ocarina_run",(link:&mut Player,pad:&PadState,before:&ButtonState,objects:&Models)->(),{
 let play=unsafe{&mut *core::ptr::addr_of_mut!(OOT_OCARINA)};
 let Some(bank)=bank() else{return};
 link.speed_xz=0;
 use crate::bind::OCARINA_KEYS as KEYS;
 let notes=|b:&ButtonState|KEYS.iter().fold(0u16,|m,&k|if b.is_held(k){m|k}else{m});
 if !play.uploaded{
  play.uploaded=true;play.note=0xFF;play.held=0;play.frame=0;play.lfo=0;play.hand=None;play.voice=None;play.swap=0;play.restored=0;play.voiced=0;
  if let Some(hand)=crate::prm::Prm::new(&HAND_PRM.0){crate::vram::upload_ocarina_hand(objects,&hand);}
  // The voice's samples after everything the area brought where they fit (the Field, the shop); in Kokiri Forest and its houses over
  // the start of the play sounds, whose effects there are muted until the put-away reads them back.
  play.spu=crate::music::ocarina_room(ADPCM)
   .or_else(||crate::music::ocarina_over_movement(ADPCM).inspect(|_|play.swap=ADPCM_SECTORS)).unwrap_or(0);
 }
 // The voice's ADPCM comes in a few sectors a frame from its own chunk while Link raises the ocarina (a failed read tries again).
 if play.spu!=0&&play.voiced<ADPCM_SECTORS&&play.phase<LOWERING{
  let n=(ADPCM_SECTORS-play.voiced).min(SECTORS_A_FRAME as u8);
  if crate::music::ocarina_voice_read(play.spu,play.voiced.into(),n.into()).is_ok(){play.voiced+=n;}
 }
 let frames=|clip:usize|bank.anims().get(clip).map_or(1,|a|u32::from(a.frame_count.max(1)));
 play.frame+=crate::fixed::UPDATE_SCALE as u32;
 let edge=|b:u16|pad.buttons.is_held(b)&&!before.is_held(b);
 match play.phase{
  RAISING=>{if play.frame>=(frames(CLIP_START)-1)<<12{
   // Message_StartOcarina at okarina_start's end: AudioOcarina_SetInstrument lowers the music and keeps the buttons held now, which
   // play nothing until the held set changes (sOcarinaInputButtonStart).
   play.phase=PLAYING;play.frame=0;play.start=notes(&pad.buttons)|0x8000;
   crate::music::duck_ocarina(true);label(0);
  }}
  PLAYING=>{
   if play.frame>=frames(CLIP_SWING)<<12{play.frame-=frames(CLIP_SWING)<<12;}
   let was=play.note;
   if edge(button::SQUARE){
    // B: "Stop" (DO_ACTION_STOP, OCARINA_INSTRUMENT_OFF): the note ends, the music comes back up and the ocarina comes down.
    play.phase=LOWERING;play.frame=0;play.note=0xFF;
    crate::music::duck_ocarina(false);label(1);
   }else{
    // AudioOcarina_PlayControllerInput: the note buttons pressed and still held; a press with none of them held takes all held now.
    // The first of A, C-down, C-right, C-left, C-up among them sounds.
    let (cur,prev)=(notes(&pad.buttons),notes(before));
    if play.start==0||play.start&0x7FFF!=cur{
     play.start=0;
     let held=cur&prev;
     play.held=if play.held&held==0&&cur!=0{cur}else{play.held&held};
     play.note=KEYS.iter().position(|&k|play.held&k!=0).map_or(0xFF,|k|k as u8);
    }
   }
   let note=(play.note!=0xFF).then(||{
    // R up a semitone, Z down one (R1, L1 here); the stick's Y bends up to two semitones either way (full at 64 of the N64 stick's
    // range), its X sets the vibrato's depth (|x| >> 2, the ocarina channel's IO port 6).
    let (lx,ly)=if pad.mode.has_sticks(){pad.sticks.left_centered()}else{(0,0)};
    let (sx,sy)=(i32::from(lx)*70/127,-(i32::from(ly)*70/127));
    let semis=NOTE_SEMITONES[usize::from(play.note)]
     +i8::from(pad.buttons.is_held(button::R1))-i8::from(pad.buttons.is_held(button::L1));
    // A new pitch is a new note (Audio_PlaySfxGeneral when sCurOcarinaPitch changes): the old one is let go first.
    if was==0xFF||semis!=play.pitch{
     if play.voiced==ADPCM_SECTORS{play.sounding=crate::sfx::ocarina_voice(&VOICE.0,play.spu,&mut play.voice,None);}
     play.pitch=semis;
    }
    let q8=i32::from(semis)*256+sy.clamp(-64,64)*8;
    let i=((q8>>8)+2) as usize;
    let (a,b)=(i32::from(SEMITONE_Q12[i]),i32::from(SEMITONE_Q12[i+1]));
    let base=a+(((b-a)*(q8&255))>>8);
    play.lfo=play.lfo.wrapping_add(0x1800);
    let vib=4096+((crate::fixed::sin(play.lfo as i16)*(sx.abs()>>2))>>9);
    (base*vib)>>12
   });
   if play.voiced==ADPCM_SECTORS{play.sounding=crate::sfx::ocarina_voice(&VOICE.0,play.spu,&mut play.voice,note);}
  }
  _=>{
   // The play sounds the voice went over come back from the disc a few sectors a frame; their effects play again once all are in.
   if play.restored<play.swap{
    let n=(play.swap-play.restored).min(SECTORS_A_FRAME as u8);
    if crate::music::ocarina_restore_movement(play.spu,play.restored.into(),n.into()).is_ok(){
     play.restored+=n;
     if play.restored==play.swap{let _=crate::sfx::ocarina_mute_area(0,false);}
    }
   }
   let last=(frames(CLIP_END)-1)<<12;
   if play.frame>=last{
    play.frame=last;
    if play.restored==play.swap{
     crate::vram::ocarina_restore(objects);
     play.phase=DONE;play.hand=None;
     return;
    }
   }
  }
 }
 let clip=match play.phase{RAISING=>CLIP_START,PLAYING=>CLIP_SWING,_=>CLIP_END};
 unsafe{(*core::ptr::addr_of_mut!(crate::LINK_POSE)).compute_q12_with_root(&bank,clip,play.frame,&crate::skeleton::rot_y16(link.shape_yaw),None);}
 // The hand's copy above everything loaded, for the draw.
 play.hand=match crate::loader::transient_words(HAND_BYTES.div_ceil(4)){
  Ok(words)=>{let bytes=unsafe{core::slice::from_raw_parts_mut(words.as_mut_ptr().cast::<u8>(),HAND_BYTES)};bytes.copy_from_slice(&HAND_PRM.0);crate::prm::Prm::new(bytes)}
  Err(_)=>None,
 };
});

pub const RUN:u32=0;
pub const CALL_COUNT:usize=1;
use psx_residency::arena::{PackedDescriptor,PackedCall};
#[used]
#[no_mangle]
#[link_section=".data.oot_actor_metadata"]
pub static mut OOT_OCARINA_DESCRIPTOR:PackedDescriptor=PackedDescriptor{words:0,id:0,linked:0,checksum:0,calls:0};
#[used]
#[no_mangle]
#[link_section=".data.oot_actor_metadata"]
pub static mut OOT_OCARINA_CALLS:[PackedCall;CALL_COUNT]=[PackedCall{selector:0,site:0,offset:0};CALL_COUNT];
pub unsafe fn publication()->super::consumer::Publication{
 super::consumer::Publication::new(core::ptr::addr_of!(OOT_OCARINA_DESCRIPTOR).read_volatile(),
 core::ptr::addr_of!(OOT_OCARINA_CALLS).cast(),CALL_COUNT)
}
