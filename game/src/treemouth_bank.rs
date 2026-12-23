//! Borrowed native mouth collision, cameras, dialogue and original CS commands (read by `cutscene::Commands`).
use crate::{collision::Col,cutscene::Commands,message::Message,titlecam::TitleCam,treemouth::Script};
pub struct Bank<'a>{bytes:&'a[u8],parts:[(usize,usize);14]}
impl<'a> Bank<'a>{
 #[inline(never)]
 #[cfg_attr(target_arch="mips",link_section=".overlay.oot_treemouth.text")]
 #[optimize(size)]
 pub fn new(bytes:&'a[u8])->Option<Self>{
  if bytes.as_ptr()as usize%4!=0||bytes.get(..4)?!=b"TMB1" {return None;}
  let mut parts=[(0,0);14];let mut cursor=60usize;
  for (i,p) in parts.iter_mut().enumerate(){let off=4+i*4;let n=psx_math::le::get_u32(bytes,off)?as usize;
   let end=cursor.checked_add(n)?;bytes.get(cursor..end)?;*p=(cursor,n);cursor=end.checked_add(3)?&!3;}
  if cursor!=bytes.len(){return None;}
  let bank=Self{bytes,parts};Col::new_dynamic(bank.part(0))?;
  for i in 1..5 {TitleCam::new(bank.part(i))?;}
  for i in 5..10 {Message::new(bank.part(i))?;}
  for i in 10..14 {Commands::new(bank.part(i))?;}
  Some(bank)
 }
 #[inline(never)]
 #[cfg_attr(target_arch="mips",link_section=".overlay.oot_treemouth.text")]
 pub fn part(&self,i:usize)->&'a[u8]{let(o,n)=self.parts[i];&self.bytes[o..o+n]}
 #[inline(never)]
 #[cfg_attr(target_arch="mips",link_section=".overlay.oot_treemouth.text")]
 #[optimize(size)]
 pub fn camera(&self,script:Script)->Option<TitleCam<'a>>{TitleCam::new(self.part(1+script as usize))}
 #[inline(never)]
 #[cfg_attr(target_arch="mips",link_section=".overlay.oot_treemouth.text")]
 pub fn message(&self,id:u16)->Option<Message<'a>>{let i=[0x107d,0x1015,0x1016,0x1017,0x1018].iter().position(|x|*x==id)?;Message::new(self.part(5+i))}
 #[inline(never)]
 #[cfg_attr(target_arch="mips",link_section=".overlay.oot_treemouth.text")]
 pub fn collision(&self)->Option<Col<'a>>{Col::new_dynamic(self.part(0))}
 /// The script's command stream (checked when the bank was built): its text and stop entries read by the shared reader.
 pub fn commands(&self,script:Script)->Commands<'a>{Commands::checked(self.part(10+script as usize))}
}
