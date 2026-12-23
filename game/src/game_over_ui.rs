//! Native game-over textures in the retired title VRAM band. Bundle borrows
//! end before any scene handoff; only copied GPU coordinates survive uploads.
use crate::{game_over::{GameOver,Phase,CHOICE_Y,CURSOR_Y,PROMPT_Y},game_over_asset::{Bundle,CHUNK},loader,pause_asset,room};
use psx_gpu::{self as gpu,material::TextureMaterial};
use psx_vram::{Clut,TextureDepth,TexturePage,VramRect};use crate::vram_map;
pub struct Ui{bundle:Option<Bundle<'static>>,mark:usize,mask_scroll:u8,draw_tick:u32}
impl Ui{
    pub const fn new()->Self{Self{bundle:None,mark:0,mask_scroll:0,draw_tick:0}}
    #[inline(never)]
    #[cfg_attr(target_arch="mips",link_section=".overlay.oot_mode.text")]
    #[optimize(size)]
    pub fn prepare(&mut self)->Result<(),loader::LoadError>{
        if self.bundle.is_some(){return Ok(());}
        room::flush_wait();self.mark=loader::mark();
        let bundle=match loader::load_result(CHUNK).and_then(|b|Bundle::new(b).ok_or(loader::LoadError::Format)) {
            Ok(bundle)=>bundle,Err(error)=>{loader::release(self.mark);return Err(error);}
        };
        let before=gpu::recovery_stats();vram_map::modal_begin();
        for i in 0..15{let t=bundle.tile(i).unwrap();let(x,y)=pause_asset::location(i).unwrap();vram_map::put(vram_map::MODAL,VramRect::new(x,y,20,32),t.pixels);}
        let page=bundle.tile(0).unwrap();vram_map::put(vram_map::MODAL_CLUTS,VramRect::new(640,498,16,1),page.palette);
        for i in 18..20{let t=bundle.tile(i).unwrap();vram_map::put(vram_map::MODAL,VramRect::new(640+(i-18)as u16*24,464,24,16),t.pixels);}
        let prompt=bundle.tile(15).unwrap();vram_map::put(vram_map::MODAL_CLUTS,VramRect::new(640,499,32,1),&prompt.palette[..64]);
        // Later Slingshot merge: Ui.invalidate_owned_items MUST precede this
        // upload (native item icon also owns736,448). Continue restores owned
        // icons only after flush/draw_sync via Ui.prepare_owned_items.
        // That owner remains on its separate WP04 branch, not merged here.
        let cursor=bundle.tile(20).unwrap();vram_map::put(vram_map::MODAL,VramRect::new(736,448,12,48),cursor.pixels);
        gpu::draw_sync();
        if gpu::recovery_stats()!=before {
            // GPU recovery may have lost the cached scene and prompt. A
            // CD/format retry cannot reconstruct that modal ownership boundary.
            loader::release(self.mark);return Err(loader::LoadError::Stop);
        }
        self.bundle=Some(bundle);Ok(())
    }
    #[inline(never)]
    #[cfg_attr(target_arch="mips",link_section=".overlay.oot_mode.text")]
    #[optimize(size)]
    pub fn close(&mut self){if self.bundle.take().is_some(){room::flush_wait();loader::release(self.mark);vram_map::unlend(vram_map::MODAL);vram_map::unlend(vram_map::MODAL_CLUTS);}}
    #[inline(never)]
    #[cfg_attr(target_arch="mips",link_section=".overlay.oot_mode.text")]
    fn quad(vx:u16,vy:u16,depth:u16,clut:(u16,u16),size:(u16,u16),xy:(i16,i16),draw:(i16,i16),colors:[(u8,u8,u8);4]){
        let px=vx/64*64;let py=vy/256*256;let scale=16/depth;
        let(u,v)=(((vx-px)*scale)as u8,(vy-py)as u8);
        let material=TextureMaterial::new(Clut::new(clut.0,clut.1).uv_word(),TexturePage::new(px,py,if depth==4{TextureDepth::Bit4}else{TextureDepth::Bit8}).uv_word(0));
        let(x,y)=xy;let(w,h)=draw;
        gpu::draw_quad_textured_gouraud_material([(x,y),(x+w,y),(x,y+h),(x+w,y+h)],[(u,v),(u.wrapping_add(size.0 as u8-1),v),(u,v.wrapping_add(size.1 as u8-1)),(u.wrapping_add(size.0 as u8-1),v.wrapping_add(size.1 as u8-1))],colors,material);
    }
    #[inline(never)]
    #[cfg_attr(target_arch="mips",link_section=".overlay.oot_mode.text")]
    #[optimize(size)]
    fn glyphs(&mut self,over:&GameOver,y:i16){
        let b=self.bundle.as_ref().unwrap();let mask=b.bytes(24).unwrap();
        // Native two-cycle combine: mix mask/TEXEL0 with PRIM_LOD_FRAC80,
        // then interpolate ENV/PRIM RGB. All original IA8 alpha levels remain
        // represented by temporal coverage on PS1's one-bit texture opacity.
        let mut lookup=[0u8;256];let mut palette=[0u8;256];let mut count=0usize;let mut previous=0xffff;
        for i in 0..256i32{
            let mut rgb=[0u16;3];for c in 0..3{rgb[c]=(i32::from(over.colors[4+c])+(i32::from(over.colors[c]-over.colors[4+c])*i/255)).clamp(0,255)as u16;}
            let mut color=(rgb[0]>>3)|((rgb[1]>>3)<<5)|((rgb[2]>>3)<<10);if color==0{color=0x8000;}
            if color!=previous{count+=1;debug_assert!(count<128);palette[count*2..count*2+2].copy_from_slice(&color.to_le_bytes());previous=color;}
            lookup[i as usize]=count as u8;
        }
        vram_map::put(vram_map::MODAL_CLUTS,VramRect::new(640,497,128,1),&palette);
        self.mask_scroll=self.mask_scroll.wrapping_sub(2)&127;
        for part in 0..3usize{
            let glyph=b.bytes(21+part).unwrap();let mut pixels=[0u8;2048];
            for p in 0..2048{
                let x=p%64;let t=((p/64)*4+usize::from(self.mask_scroll))&127;let row=t/4;let frac=t&3;
                let m0=i32::from(mask[row*64+x]>>4)*17;let m1=i32::from(mask[((row+1)&31)*64+x]>>4)*17;
                let mi=(m0*(4-frac as i32)+m1*frac as i32)/4;let gi=i32::from(glyph[p]>>4)*17;
                let intensity=(gi+(mi-gi)*80/255).clamp(0,255)as usize;
                let threshold=((x+(p/64)*4+self.draw_tick as usize)%15)as i32*255;
                if threshold<i32::from(glyph[p]&15)*i32::from(over.colors[3]){pixels[p]=lookup[intensity];}
            }
            let vx=640+part as u16*32;vram_map::put(vram_map::MODAL,VramRect::new(vx,416,32,32),&pixels);
            Self::quad(vx,416,8,(640,497),(64,32),(64+part as i16*64,y),(64,32),[(128,128,128);4]);
        }
    }
    #[inline(never)]
    #[cfg_attr(target_arch="mips",link_section=".overlay.oot_mode.text")]
    #[optimize(size)]
    pub fn draw(&mut self,over:&GameOver){
        if self.bundle.is_none(){return;}
        let prompt=over.prompt_tile();
        if over.phase==Phase::ShowWindow||prompt.is_some(){
            let shades=[50u8,110,110,50];
            for c in 0..3{for r in 0..5{let(x,y)=pause_asset::location(c*5+r).unwrap();let a=shades[c]/2;let z=shades[c+1]/2;
                Self::quad(x,y,4,(640,498),(80,32),(40+c as i16*80,40+r as i16*32),(80,32),[(a,a,a),(z,z,z),(a,a,a),(z,z,z)]);
            }}
        }
        if let Some(index)=prompt{
            let t=self.bundle.as_ref().unwrap().tile(index).unwrap();vram_map::put(vram_map::MODAL,VramRect::new(640,448,76,16),t.pixels);
            Self::quad(640,448,8,(640,499),(152,16),(84,PROMPT_Y),(152,16),[(128,128,128);4]);
            if over.phase!=Phase::Saved{
                let cursor=self.bundle.as_ref().unwrap().tile(20).unwrap();let mut pixels=[0u8;1152];
                for p in 0..2304{let src=cursor.pixels[p/2];let intensity=if p&1==0{src&15}else{src>>4};
                    if ((p%48+p/48*4+self.draw_tick as usize)%15)as i16*255<i16::from(intensity)*over.cursor_alpha{pixels[p/2]|=intensity<<((p&1)*4);}}
                let mut palette=[0u8;32];for i in 1..16u16{let intensity=i*17;let color=((intensity*100/255)>>3)|(((intensity*100/255)>>3)<<5)|((intensity>>3)<<10);palette[i as usize*2..i as usize*2+2].copy_from_slice(&color.to_le_bytes());}
                vram_map::put(vram_map::MODAL_CLUTS,VramRect::new(672,499,16,1),&palette);vram_map::put(vram_map::MODAL,VramRect::new(736,448,12,48),&pixels);
                Self::quad(736,448,4,(672,499),(48,48),(if over.choice==0{102}else{170},CURSOR_Y),(48,48),[(128,128,128);4]);
                // The choices go over the cursor (KaleidoScope_DrawPages).
                for c in 0..2{Self::quad(640+c*24,464,8,(640,499),(48,16),(102+c as i16*68,CHOICE_Y),(48,16),[(128,128,128);4]);}
            }
        }
        if over.phase==Phase::SaveError && crate::font::ready(){crate::pause_ui::draw_refusal(176);}
        if over.phase==Phase::SaveRequested && crate::font::ready(){crate::font::draw_text(124,176,"SAVING...",(255,255,255));}
        self.glyphs(over,over.banner_y());self.draw_tick=self.draw_tick.wrapping_add(1);
    }
}
