//! Original native game-over page/prompt and IA8 message bundle, chunk112.
use crate::pause_asset::Texture;
pub const CHUNK:u32=112;
pub const COUNT:usize=25;
pub struct Bundle<'a>{bytes:&'a[u8]}
impl<'a> Bundle<'a>{
    fn word(b:&[u8],o:usize)->Option<usize>{psx_math::le::get_u32(b,o).map(|v| v as usize)}
    pub fn new(bytes:&'a[u8])->Option<Self>{
        if bytes.get(..4)?!=b"OGOV"||Self::word(bytes,4)?!=1||Self::word(bytes,8)?!=COUNT{return None;}
        let bundle=Self{bytes};let mut end=12+COUNT*8;
        for i in 0..COUNT{
            let start=Self::word(bytes,12+i*8)?;let len=Self::word(bytes,16+i*8)?;
            if start!=end{return None;}end=start.checked_add(len)?;
            let b=bytes.get(start..end)?;
            if i<21{let t=Texture::parse(b)?;let expected=if i<15{(80,32,4)}else if i<18{(152,16,8)}else if i<20{(48,16,8)}else{(48,48,4)};
                if (t.width,t.height,t.depth)!=expected{return None;}
            }else if len!=2048{return None;}
        }
        if end!=bytes.len(){return None;}Some(bundle)
    }
    /// Called only from the Mode image (the game-over page), so it lives there (12-06 round 21).
    #[cfg_attr(target_arch = "mips", link_section = ".overlay.oot_mode.text")]
    pub fn bytes(&self,index:usize)->Option<&'a[u8]>{if index>=COUNT{return None;}
        let o=Self::word(self.bytes,12+index*8)?;let n=Self::word(self.bytes,16+index*8)?;
        self.bytes.get(o..o.checked_add(n)?)
    }
    #[cfg_attr(target_arch="mips",link_section=".overlay.oot_mode.text")] // only the mode image calls it, and it calls Texture::parse there
    pub fn tile(&self,index:usize)->Option<Texture<'a>>{if index>=21{return None;}Texture::parse(self.bytes(index)?)}
}
#[cfg(test)]mod tests{use super::*;
#[test]fn original_bundle_validates_all_native_sizes_and_unmodified_ia8(){let bytes=include_bytes!("../../data/game-over.ogov");let b=Bundle::new(bytes).unwrap();assert_eq!(b.bytes(24).unwrap().len(),2048);assert_eq!(b.tile(17).unwrap().width,152);
let mut bad=bytes.to_vec();bad[12]^=4;assert!(Bundle::new(&bad).is_none());}
}

#[cfg(test)]
mod layout {
    use super::Bundle;
    use crate::game_over::{GameOver, Phase, CHOICE_Y, CURSOR_Y, PROMPT_Y};

    #[test]
    fn question_waits_until_the_banner_has_moved_up() {
        let mut over = GameOver::new();
        over.phase = Phase::ShowWindow;
        for timer in (1..=10).rev() {
            over.timer = timer;
            assert_eq!(over.prompt_tile(), None);
        }
    }

    #[test]
    fn game_over_message_clears_banner_and_choices_center_in_cursor() {
        let art = Bundle::new(include_bytes!("../../data/game-over.ogov")).unwrap();
        let mut over = GameOver::new();
        for (phase, tile) in [
            (Phase::SavePrompt, 15), (Phase::SaveRequested, 15), (Phase::SaveError, 15),
            (Phase::Saved, 16), (Phase::ContinuePrompt, 17), (Phase::FadeOut, 17)
        ] {
            over.phase = phase;
            assert_eq!(over.prompt_tile(), Some(tile));
            let banner_end = over.banner_y() + (art.bytes(21).unwrap().len() / 64) as i16;
            let message_end = PROMPT_Y + art.tile(tile).unwrap().height as i16;
            let cursor_height = art.tile(20).unwrap().height as i16;
            let choice_height = art.tile(18).unwrap().height as i16;
            assert!(banner_end <= PROMPT_Y, "{phase:?}: banner ends at {banner_end}, question starts at {PROMPT_Y}");
            assert!(message_end <= CURSOR_Y);
            assert_eq!(2 * CHOICE_Y + choice_height, 2 * CURSOR_Y + cursor_height);
            assert!(CURSOR_Y + cursor_height <= 176, "keep status text clear");
            assert_eq!([over.banner_y(), PROMPT_Y, CURSOR_Y, CHOICE_Y], [66, 106, 122, 138]);
        }
    }
}
