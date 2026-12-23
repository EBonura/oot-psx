//! Normal-defense native z_lifemeter heart texture selection. Double-defense
//! textures/colors are outside the ordinary child opening inventory.
pub fn beating(health:u16)->i32{let full=i32::from(health/16);if health%16==0{full-1}else{full}}
///0 empty,1 quarter,2 half,3 three-quarter,4 full. Native fractions1..5,
///6..10 and11..15 choose quarter/half/three-quarter respectively.
pub fn glyph(index:i32,health:u16)->usize{
 let full=beating(health);if index<full{return 4;}if index>full{return 0;}
 match health%16{0=>4,1..=5=>1,6..=10=>2,_=>3}
}
pub fn parts(bytes:&[u8])->Option<[&[u8];4]>{
 if bytes.len()!=708||bytes.get(..4)?!=b"HRT1"{return None;}
 let mut parts=[&[][..];4];
 for(i,part)in parts.iter_mut().enumerate(){*part=bytes.get(4+i*176..4+(i+1)*176)?;
  if part.get(..4)?!=b"OSPR"||part.get(4..14)?!=[1,0,16,0,16,0,0,0,16,0]{return None;}
 }
 Some(parts)
}
#[cfg(test)]
mod tests{
 use super::*;
 #[test]
 fn native_damage_recovery_and_zero_health_choose_original_shapes(){
  assert_eq!((0..3).map(|i|glyph(i,48)).collect::<Vec<_>>(),[4,4,4]);assert_eq!(beating(48),2);
  assert_eq!((0..3).map(|i|glyph(i,40)).collect::<Vec<_>>(),[4,4,2]);assert_eq!(beating(40),2);
  assert_eq!((0..3).map(|i|glyph(i,32)).collect::<Vec<_>>(),[4,4,0]);assert_eq!(beating(32),1);
  assert_eq!((0..3).map(|i|glyph(i,0)).collect::<Vec<_>>(),[0,0,0]);assert_eq!(beating(0),-1);
  assert_eq!(glyph(0,5),1);assert_eq!(glyph(0,6),2);assert_eq!(glyph(0,10),2);assert_eq!(glyph(0,11),3);
 }
 #[test]
 #[ignore="requires original cooked HRT bank through OOT_HEALTH_HUD"]
 fn original_health_bank_contains_all_native_partial_shapes(){
  let raw=std::fs::read(std::env::var("OOT_HEALTH_HUD").unwrap()).unwrap();let p=parts(&raw).unwrap();
  for i in 1..4{assert_eq!(&p[0][144..176],&p[i][144..176]);assert_ne!(&p[0][16..144],&p[i][16..144]);}
 }
}
