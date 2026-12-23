//! Original Actor_AddToCategory/RemoveFromCategory numeric linkage, for the
//! SAME96 ActorSystem slots. This is not another actor pool or identity source.
pub const NONE:u8=255;
#[repr(C)]
pub struct Links {heads:[u8;12],next:[u8;96],category:[u8;96]}
const _:()=assert!(core::mem::size_of::<Links>()==204);
impl Links {
 pub const fn new()->Self{Self{heads:[NONE;12],next:[NONE;96],category:[NONE;96]}}
 pub fn clear(&mut self){*self=Self::new();}
 pub fn category(&self,slot:u8)->Option<u8>{let n=*self.category.get(usize::from(slot))?;(n!=NONE).then_some(n)}
 /// Original Actor_ChangeCategory removes then prepends without changing key.
 #[optimize(size)]
 pub fn prepend(&mut self,slot:u8,category:u8)->bool{
  if usize::from(slot)>=self.next.len()||usize::from(category)>=self.heads.len(){return false;}
  self.remove(slot);let head=&mut self.heads[usize::from(category)];
  self.next[usize::from(slot)]=*head;*head=slot;self.category[usize::from(slot)]=category;true
 }
 pub fn remove(&mut self,slot:u8){
  let Some(category)=self.category(slot)else{return;};
  let mut current=self.heads[usize::from(category)];let mut previous=NONE;
  for _ in 0..96{
   if current==NONE{break;}
   if current==slot{
    let next=self.next[usize::from(current)];
    if previous==NONE{self.heads[usize::from(category)]=next;}else{self.next[usize::from(previous)]=next;}
    self.next[usize::from(slot)]=NONE;self.category[usize::from(slot)]=NONE;return;
   }
   previous=current;current=self.next[usize::from(current)];
  }
  panic!("original actor category linkage lost its slot");
 }
 pub fn slots(&self,category:u8)->Slots<'_>{Slots{links:self,next:self.heads.get(usize::from(category)).copied().unwrap_or(NONE),remaining:96}}
}
pub struct Slots<'a>{links:&'a Links,next:u8,remaining:u8}
impl Iterator for Slots<'_>{type Item=u8;fn next(&mut self)->Option<u8>{
 if self.next==NONE{return None;}assert!(self.remaining!=0,"actor category cycle");self.remaining-=1;
 let slot=self.next;self.next=self.links.next[usize::from(slot)];Some(slot)
}}
#[cfg(test)]mod tests{use super::*;
 #[test]fn original_prepend_move_remove_and_slot_reuse(){let mut l=Links::new();
 assert!(l.prepend(3,5));assert!(l.prepend(8,5));assert_eq!(l.slots(5).collect::<Vec<_>>(),vec![8,3]);
 assert!(l.prepend(3,8));assert_eq!(l.slots(5).collect::<Vec<_>>(),vec![8]);assert_eq!(l.slots(8).collect::<Vec<_>>(),vec![3]);
 assert!(l.prepend(3,5));assert_eq!(l.slots(5).collect::<Vec<_>>(),vec![3,8]);l.remove(3);l.remove(8);
 assert!(l.prepend(3,1));assert_eq!(l.slots(1).collect::<Vec<_>>(),vec![3]);assert_eq!(l.category(8),None);
 }
}
