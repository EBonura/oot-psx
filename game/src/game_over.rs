//! Native child no-fairy game-over ownership (z_game_over/z_kaleido_scope).
//! SaveRequested is an explicit manual operation: only acknowledged storage
//! success enters Saved. Continue retains current Play progress in RAM.
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum Phase {Inactive,WaitGround,DelayMenu,ShowMessage,WindowDelay,ShowWindow,SavePrompt,SaveRequested,SaveError,Saved,ContinuePrompt,FadeOut,Respawning,Done}
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum Effect {None,PrepareUi,ManualSave,Continue,Title}
#[derive(Clone,Copy,Default)]
pub struct Input {pub x:i8,pub confirm:bool,pub start:bool}
pub struct GameOver {pub phase:Phase,pub choice:u8,pub timer:u16,pub fade:u8,pub colors:[i16;7],pub cursor_alpha:i16,cursor_state:u8,cursor_timer:u8}
// KaleidoScope_SetPageVertices uses the game-over YREG(60..64) offsets
// (z_construct.c) instead of the pause prompt's Y table. Screen Y grows down.
pub const PROMPT_Y: i16 = 120 - 14;
pub const CURSOR_Y: i16 = 120 + 2;
pub const CHOICE_Y: i16 = 120 + 18;
impl GameOver {
    #[inline(always)]
    pub fn banner_y(&self) -> i16 {
        match self.phase {
            Phase::ShowMessage | Phase::WindowDelay => 98,
            Phase::ShowWindow => (98 - 3 * (10 - self.timer) as i16).max(66),
            _ => 66,
        }
    }

    #[inline(always)]
    pub fn prompt_tile(&self) -> Option<usize> {
        match self.phase {
            // The original shows only the page while its banner moves.
            Phase::SavePrompt | Phase::SaveRequested | Phase::SaveError => Some(15),
            Phase::Saved => Some(16),
            Phase::ContinuePrompt | Phase::FadeOut => Some(17),
            _ => None,
        }
    }

    pub const fn new()->Self{Self{phase:Phase::Inactive,choice:0,timer:0,fade:0,colors:[255,130,0,0,30,0,0],cursor_alpha:100,cursor_state:0,cursor_timer:10}}
    pub fn pauses_world(&self)->bool{!matches!(self.phase,Phase::Inactive|Phase::WaitGround|Phase::DelayMenu|Phase::Respawning)}
    pub fn owns_input(&self)->bool{self.phase!=Phase::Inactive}
    pub fn respawn_succeeded(&mut self){if self.phase==Phase::Respawning{*self=Self::new();}}
    pub fn start(&mut self){if self.phase==Phase::Inactive{self.phase=Phase::WaitGround;}}
    pub fn save_result(&mut self,success:bool){
        if self.phase==Phase::SaveRequested {
            self.phase=if success{Phase::Saved}else{Phase::SaveError};
            self.timer=90;self.choice=0;
        }
    }
    pub fn ui_ready(&mut self){if self.phase==Phase::DelayMenu&&self.timer==0{self.phase=Phase::ShowMessage;self.timer=30;}}
    /// Resident entry runs while the last death scene is still admitted.
    /// It cannot execute a menu leaf before the mode image is installed.
    pub fn tick_entry(&mut self,death_complete:bool)->Effect {
        match self.phase {
            Phase::WaitGround=>{if death_complete{self.phase=Phase::DelayMenu;self.timer=20;}},
            Phase::DelayMenu=>{if self.timer>0{self.timer-=1;}if self.timer==0{return Effect::PrepareUi;}},
            _=>{},
        }
        Effect::None
    }
    #[cfg(not(target_arch="mips"))]
    pub fn tick(&mut self,death_complete:bool,input:Input)->Effect {
        if matches!(self.phase,Phase::WaitGround|Phase::DelayMenu){return self.tick_entry(death_complete);}
        self.tick_modal(input)
    }
    #[inline(never)]
    #[cfg_attr(target_arch="mips",link_section=".overlay.oot_mode.text")]
    #[optimize(size)]
    pub fn tick_modal(&mut self,input:Input)->Effect {
        use Phase::*;
        if self.phase==ShowMessage {
            for (value,target) in self.colors.iter_mut().zip([30,0,0,255,255,130,0]){
                let step=(*value-target).abs()/self.timer as i16;
                *value+=if target>=*value{step}else{-step};
            }
        }
        match self.phase {
            ShowMessage|WindowDelay|ShowWindow=>{
                self.timer-=1;
                if self.timer==0{match self.phase{
                    ShowMessage=>{self.phase=WindowDelay;self.timer=40;},
                    WindowDelay=>{self.phase=ShowWindow;self.timer=10;},
                    _=>self.phase=SavePrompt,
                }}
            },
            SavePrompt|SaveError=>{if input.confirm {
                if self.choice==0{self.phase=SaveRequested;return Effect::None;}
                // No: NA_SE_SY_DECIDE (z_kaleido_scope.c, the game over save prompt). Yes sounds as the file is written (`save_file`).
                else{crate::sfx::play_id(0x4808);self.choice=0;self.phase=ContinuePrompt;}
            }},
            // The frame after Yes (SAVING on screen): the file is written, `save_result` answers.
            SaveRequested=>return Effect::ManualSave,
            Saved=>{self.timer-=1;if self.timer==0||(self.timer<=80&&(input.confirm||input.start)){self.phase=ContinuePrompt;}},
            ContinuePrompt=>{if input.confirm||input.start{crate::sfx::play_id(if self.choice!=0{0x4808}else{crate::sfx_ids::NA_SE_SY_PIECE_OF_HEART});self.phase=FadeOut;self.fade=0;}},
            FadeOut=>{self.fade=self.fade.saturating_add(10);if self.fade==255{
                self.phase=if self.choice==0{Respawning}else{Done};return if self.choice==0{Effect::Continue}else{Effect::Title};
            }},
            // The title replaces the program: still here means its read failed, so ask again.
            Done=>return Effect::Title,
            _=>{},
        }
        // KaleidoScope_Update confirms the visible choice. UpdatePrompt runs
        // later in DrawPages, on the prompt that remains after confirmation.
        if matches!(self.phase,SavePrompt|SaveError|ContinuePrompt){
            if (self.choice==0&&input.x>=30)||(self.choice!=0&&input.x<=-30) {
                self.choice ^= 4;
                crate::sfx::play_id(0x4809);
            }
            let target=if self.cursor_state==0{100}else{255};
            let step=(target-self.cursor_alpha).abs()/i16::from(self.cursor_timer);
            self.cursor_alpha+=if target>=self.cursor_alpha{step}else{-step};
            self.cursor_timer-=1;
            if self.cursor_timer==0{self.cursor_alpha=target;self.cursor_timer=20+self.cursor_state;self.cursor_state^=1;}
        }
        Effect::None
    }
}
#[cfg(test)]mod tests{
    use super::*;
    fn prompt()->GameOver{let mut over=GameOver::new();over.start();over.tick(true,Input::default());
        for _ in 0..20{over.tick(true,Input::default());}assert_eq!(over.phase,Phase::DelayMenu);
        over.ui_ready();for _ in 0..80{over.tick(true,Input::default());}assert_eq!(over.phase,Phase::SavePrompt);over}
    #[test]fn explicit_write_success_and_failure_never_fake_saved(){let mut over=prompt();
        assert_eq!(over.tick(true,Input{confirm:true,..Input::default()}),Effect::None);
        assert_eq!(over.tick(true,Input::default()),Effect::ManualSave);
        for _ in 0..100{over.tick(true,Input::default());}assert_eq!(over.phase,Phase::SaveRequested);
        over.save_result(false);assert_eq!(over.phase,Phase::SaveError);
        assert_eq!(over.tick(true,Input{confirm:true,..Input::default()}),Effect::None);
        assert_eq!(over.tick(true,Input::default()),Effect::ManualSave);
        over.save_result(true);for _ in 0..10{over.tick(true,Input::default());}
        over.tick(true,Input{start:true,..Input::default()});assert_eq!(over.phase,Phase::ContinuePrompt);
    }
    fn select_no(over:&mut GameOver){
        assert_eq!(over.tick(true,Input{x:30,..Input::default()}),Effect::None);
        assert_eq!(over.choice,4);
    }
    #[test]
    fn confirming_the_displayed_no_cannot_redirect_to_a_write_or_respawn() {
        let mut over=prompt();
        select_no(&mut over);
        over.tick(true,Input{x:-30,confirm:true,start:false});
        assert_eq!(over.phase,Phase::ContinuePrompt);
        select_no(&mut over);
        over.tick(true,Input{x:-30,start:true,confirm:false});
        assert_eq!(over.phase,Phase::FadeOut);
        assert_eq!(over.choice,4);
        for _ in 0..25 {assert_eq!(over.tick(true,Input::default()),Effect::None);}
        assert_eq!(over.tick(true,Input::default()),Effect::Title);
    }
    #[test]
    fn explicit_save_then_quit_reopens_the_same_file_at_the_tree() {
        use crate::{manual_save, save::SaveContext, save_startup};
        use psx_mc::{Card, RamCard};
        let mut card=Card::new(RamCard::new());
        card.format().unwrap();
        let mut save=SaveContext::new_game();
        manual_save::write_slot(&mut card,1,&save).unwrap();
        save.health=0;
        save.deaths=1;
        save.entrance_index=0x40f;
        save.give_item(0x07,None).unwrap();
        let mut over=prompt();
        let start=Input{start:true,..Input::default()};
        assert_eq!(over.tick(true,start),Effect::None);
        assert_eq!(over.phase,Phase::SavePrompt);
        let confirm=Input{confirm:true,..Input::default()};
        assert_eq!(over.tick(true,confirm),Effect::None);
        assert_eq!(over.tick(true,Input::default()),Effect::ManualSave);
        let flags=save.enter_scene(0x11).unwrap();
        save.manual_save_scene(0x11,&flags).unwrap();
        over.save_result(manual_save::write_slot(&mut card,1,&save).is_ok());
        assert_eq!(over.phase,Phase::Saved);
        for _ in 0..89 {
            assert_eq!(over.tick(true,Input::default()),Effect::None);
            assert_eq!(over.phase,Phase::Saved);
        }
        // Stick motion on the last Saved tick applies to the new Continue prompt.
        assert_eq!(over.tick(true,Input{x:30,..Input::default()}),Effect::None);
        assert_eq!(over.phase,Phase::ContinuePrompt);
        assert_eq!(over.choice,4);
        assert_eq!(over.tick(true,confirm),Effect::None);
        for _ in 0..25 {assert_eq!(over.tick(true,Input::default()),Effect::None);}
        assert_eq!(over.tick(true,Input::default()),Effect::Title);
        let mut loaded=SaveContext::new_game();
        let file=save_startup::select(&mut card,1,&mut loaded).unwrap();
        assert_eq!(file.entrance,Some(0));
        assert_eq!((loaded.health,loaded.deaths,loaded.inventory.items[7]),(0x30,1,0x07));
        assert_eq!(save_startup::probe(&mut card,0,&mut loaded),save_startup::Slot::Empty);
    }
    #[test]fn no_save_continue_emits_one_respawn_after_original_fade(){let mut over=prompt();
        select_no(&mut over);
        over.tick(true,Input{confirm:true,..Input::default()});assert_eq!(over.phase,Phase::ContinuePrompt);
        assert_eq!(over.choice,0);over.tick(true,Input{start:true,..Input::default()});
        for _ in 0..25{assert_eq!(over.tick(true,Input::default()),Effect::None);}
        assert_eq!(over.tick(true,Input::default()),Effect::Continue);
        assert_eq!(over.tick(true,Input::default()),Effect::None);
    }
    /// Continue playing? No: after the fade the title is asked for until the program is replaced (a failed read asks again).
    #[test]fn no_at_continue_asks_for_the_title_until_it_comes(){let mut over=prompt();
        select_no(&mut over);
        over.tick(true,Input{confirm:true,..Input::default()});assert_eq!(over.phase,Phase::ContinuePrompt);
        select_no(&mut over);
        over.tick(true,Input{confirm:true,..Input::default()});assert_eq!(over.phase,Phase::FadeOut);
        for _ in 0..25{assert_eq!(over.tick(true,Input::default()),Effect::None);}
        for _ in 0..3{assert_eq!(over.tick(true,Input::default()),Effect::Title);}
    }
    #[test]fn failed_respawn_keeps_black_owner_and_cd_retry_unpaused_until_success(){
        let mut over=GameOver::new();over.phase=Phase::FadeOut;over.fade=250;
        assert_eq!(over.tick(true,Input::default()),Effect::Continue);
        for _ in 0..3{over.start();assert_eq!(over.tick(true,Input{confirm:true,..Input::default()}),Effect::None);
            assert_eq!(over.phase,Phase::Respawning);assert!(over.owns_input());assert!(!over.pauses_world());assert_eq!(over.fade,255);}
        over.respawn_succeeded();assert_eq!(over.phase,Phase::Inactive);assert_eq!(over.fade,0);
    }

}
