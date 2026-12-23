//! Original Deku Tree shutter styles and shared metal bars, unchanged geometry.
use crate::{rom::{Rom,Segments},dl::{Extractor,MAX_VALUE_8BIT},model::{Chunk,Rgba,Tri,Uv,Vtx,TRI_CUTOUT},prm};

/// Every shutter doorway of the tree and the lair is a straight passage 60 units wide and 100 high, through the door's plane. The slab
/// (80 by 110) is wider: the original's depth buffer hides its rim in the wall. The runtime sorts whole triangles, so the rim goes here.
const DOORWAY:[i32;2]=[30,100];

/// A slab's display list, cut to the doorway.
fn slab(segs:&Segments,addr:u32)->Option<Vec<u8>> {
 let mut ex=Extractor::new(segs);ex.uv_max=MAX_VALUE_8BIT;ex.extract_object_dls(&[addr]);
 ex.compute_needs_alpha();let textures=ex.decode_textures();
 if ex.chunks.is_empty()||textures.is_empty(){eprintln!("door DL {addr:08x}: {} chunks, {} textures",ex.chunks.len(),textures.len());return None;}
 // Native vertex colors retained: no actor flat-color texture bake.
 for chunk in &mut ex.chunks {for axis in 0..2 {crop(chunk,axis)?;}}
 Some(prm::write_prm(&ex.chunks,&textures))
}

/// Move every corner outside the doorway on one axis (0 x, 1 y) along its triangle's edge on that axis to the doorway's.
fn crop(chunk:&mut Chunk,axis:usize)->Option<()> {
 if chunk.uv_hi.iter().any(|&hi|hi!=0) {return None;}
 let at=|v:&Vtx|[i32::from(v.x),i32::from(v.y),i32::from(v.z)];
 let (verts,uvs,colors)=(chunk.verts.clone(),chunk.uvs.clone(),chunk.colors.clone());
 let mut done=vec![false;verts.len()];
 for tri in &chunk.tris {
  let ids=[tri.v0,tri.v1,tri.v2].map(usize::from);
  for i in ids {
   let p=at(&verts[i]);let edge=p[axis].clamp(-DOORWAY[axis],DOORWAY[axis]);
   if edge==p[axis]||done[i] {continue;}
   let Some(j)=ids.into_iter().find(|&j|{let q=at(&verts[j]);q[axis]!=p[axis]&&(0..3).all(|k|k==axis||q[k]==p[k])}) else {continue};
   let (step,span)=((edge-p[axis]).abs(),(at(&verts[j])[axis]-p[axis]).abs());
   let mix=|a:u8,b:u8|((i32::from(a)*(span-step)+i32::from(b)*step+span/2)/span) as u8;
   if axis==0 {chunk.verts[i].x=edge as i16;} else {chunk.verts[i].y=edge as i16;}
   let (a,b)=(uvs[i],uvs[j]);chunk.uvs[i]=Uv{u:mix(a.u,b.u),v:mix(a.v,b.v)};
   let (a,b)=(colors[i],colors[j]);chunk.colors[i]=Rgba{r:mix(a.r,b.r),g:mix(a.g,b.g),b:mix(a.b,b.b),a:mix(a.a,b.a)};
   done[i]=true;
  }
 }
 chunk.verts.iter().all(|v|{let q=at(v)[axis];q.abs()<=DOORWAY[axis]}).then_some(())
}

/// Columns the bars are cooked in.
const COLUMNS:i32=4;

/// The bars. Their display list blends by its texel alpha (`G_RM_AA_ZB_XLU_SURF2`), which is 0 or 15 in every texel: a cut-out.
/// They stand 2 units in front of the door's face, less than one step of the runtime's depth table, so they are a decal on it
/// (sorted by their nearest corner). In columns, so that corner is never much nearer than what a column covers: Link stands before them.
fn bars(segs:&Segments,addr:u32)->Option<Vec<u8>> {
 let mut ex=Extractor::new(segs);ex.uv_max=MAX_VALUE_8BIT;ex.extract_object_dls(&[addr]);
 ex.compute_needs_alpha();
 for texture in &mut ex.textures {texture.needs_alpha=true;}
 let textures=ex.decode_textures();
 let [quad]=&ex.chunks[..] else {return None;};
 if textures.is_empty(){return None;}
 Some(prm::write_prm(&[columns(quad)?],&textures))
}

fn columns(quad:&Chunk)->Option<Chunk> {
 if quad.verts.len()!=4||quad.tris.len()!=2||quad.uv_hi.iter().any(|&hi|hi!=0) {return None;}
 let x=|v:&Vtx|v.x;let (left,right)=(quad.verts.iter().map(x).min()?,quad.verts.iter().map(x).max()?);
 let corner=|x:i16,top:bool|{let mut c=(0..4).filter(|&i|quad.verts[i].x==x).collect::<Vec<_>>();c.sort_by_key(|&i|quad.verts[i].y);
  if c.len()==2{Some(c[usize::from(top)])}else{None}};
 let ends=[[corner(left,true)?,corner(right,true)?],[corner(left,false)?,corner(right,false)?]];
 let mix=|a:i32,b:i32,k:i32|(a*(COLUMNS-k)+b*k)/COLUMNS;
 let mut out=Chunk{center:quad.center,radius:quad.radius,..Default::default()};
 for k in 0..=COLUMNS {for [a,b] in ends {
  let ((p,q),(s,t),(c,d))=((quad.verts[a],quad.verts[b]),(quad.uvs[a],quad.uvs[b]),(quad.colors[a],quad.colors[b]));
  let m8=|a:u8,b:u8|mix(a.into(),b.into(),k) as u8;
  out.verts.push(Vtx{x:mix(p.x.into(),q.x.into(),k) as i16,y:p.y,z:mix(p.z.into(),q.z.into(),k) as i16});
  out.uvs.push(Uv{u:m8(s.u,t.u),v:m8(s.v,t.v)});
  out.colors.push(Rgba{r:m8(c.r,d.r),g:m8(c.g,d.g),b:m8(c.b,d.b),a:m8(c.a,d.a)});
 }}
 // Top left, bottom left, bottom right, top right, as the original's quad winds.
 let source=quad.tris[0];let at=|i:u8|quad.verts[usize::from(i)];
 let area=|a:Vtx,b:Vtx,c:Vtx|i32::from(b.x-a.x)*i32::from(c.y-a.y)-i32::from(c.x-a.x)*i32::from(b.y-a.y);
 let counter=area(at(source.v0),at(source.v1),at(source.v2))>0;
 for k in 0..COLUMNS as u8 {
  let (tl,bl,tr,br)=(k*2,k*2+1,k*2+2,k*2+3);
  for [a,b,c] in [[tl,bl,br],[tl,br,tr]] {
   let (b,c)=if counter{(b,c)}else{(c,b)};
   out.tris.push(Tri{v0:a,v1:b,v2:c,flags:source.flags&!3|2|TRI_CUTOUT,..source});
  }
 }
 Some(out)
}
pub fn extract(rom:&Rom)->Option<Vec<u8>> {
 let mut segs=Segments::new();
 segs.set(6,rom.file_by_name("object_ydan_objects").ok()?);
 segs.set(4,rom.file_by_name("gameplay_keep").ok()?);
 // Bind the actual NTSC1.2 sGfxInfo[0] rather than assuming the source
 // file's linker offset is identical between revisions.
 let overlay=rom.file_by_name("ovl_Door_Shutter").ok()?;
 let mut matches=overlay.windows(12).filter(|w|w[..4]==[6,0,0x67,0xa0]
     &&w[8..]==[130,12,20,15]);
 let info=matches.next()?;if matches.next().is_some(){return None;}
 let bars_dl=u32::from_be_bytes(info[4..8].try_into().ok()?);
 if bars_dl>>24!=4 {return None;}
 let mut parts=Vec::new();
 for addr in [0x060067a0,0x06006910] {parts.push(slab(&segs,addr)?);}
 parts.push(bars(&segs,bars_dl)?);
 let mut out=b"DDB1".to_vec();
 for part in &parts {out.extend_from_slice(&(part.len()as u32).to_le_bytes());}
 for part in &parts {out.extend_from_slice(part);while out.len()%4!=0 {out.push(0);}}
 Some(out)
}

/// Gohma's lair uses `DOORSHUTTER_STYLE_GENERIC` for its one door (`sSceneInfo` has no row for the boss scene): the dungeon door of
/// gameplay_keep on both sides, and the shared metal bars. `sGfxInfo[DOORSHUTTER_GFX_GENERIC]` is the one row of the NTSC overlay whose
/// two display lists are both gameplay_keep addresses and whose ranges are (130, 12, 20, 15).
pub fn extract_lair(rom:&Rom)->Option<Vec<u8>> {
 let mut segs=Segments::new();
 segs.set(4,rom.file_by_name("gameplay_keep").ok()?);
 let overlay=rom.file_by_name("ovl_Door_Shutter").ok()?;
 let mut matches=overlay.windows(12).filter(|w|w[0]==4&&w[4]==4&&w[8..]==[130,12,20,15]);
 let info=matches.next()?;if matches.next().is_some(){return None;}
 let door=u32::from_be_bytes(info[..4].try_into().ok()?);
 let bars_dl=u32::from_be_bytes(info[4..8].try_into().ok()?);
 let mut parts=Vec::new();
 for addr in [door,door] {parts.push(slab(&segs,addr)?);}
 parts.push(bars(&segs,bars_dl)?);
 let mut out=b"DDB1".to_vec();
 for part in &parts {out.extend_from_slice(&(part.len()as u32).to_le_bytes());}
 for part in &parts {out.extend_from_slice(part);while out.len()%4!=0 {out.push(0);}}
 Some(out)
}

#[cfg(test)]
mod tests {
 use super::*;

 /// gDoorMetalBarsDL's quad: the columns cover it once, wind as it does, stay textured alike and are a cut-out decal.
 #[test]
 fn the_bars_are_a_cut_out_decal_in_columns() {
  let mut quad=Chunk{colors:vec![Rgba{r:255,g:255,b:255,a:255};4],..Default::default()};
  for (x,y,u,v) in [(-30,100,120,128),(-30,-20,120,0),(30,-20,248,0),(30,100,248,128)] {quad.verts.push(Vtx{x,y,z:0});quad.uvs.push(Uv{u,v});}
  quad.tris=vec![Tri{v0:0,v1:1,v2:2,tex_id:0,flags:0,prim:[255;3]},Tri{v0:0,v1:2,v2:3,tex_id:0,flags:0,prim:[255;3]}];
  let area=|c:&Chunk|c.tris.iter().map(|t|{let [a,b,d]=[t.v0,t.v1,t.v2].map(|i|c.verts[usize::from(i)]);
   let n=i32::from(b.x-a.x)*i32::from(d.y-a.y)-i32::from(d.x-a.x)*i32::from(b.y-a.y);assert!(n>0);n}).sum::<i32>();
  let out=columns(&quad).unwrap();
  assert_eq!((area(&quad),out.tris.len()),(area(&out),8));
  assert!(out.tris.iter().all(|t|t.flags==2|TRI_CUTOUT));
  for (v,uv) in out.verts.iter().zip(&out.uvs) {assert_eq!((i32::from(uv.u),uv.v),(120+(i32::from(v.x)+30)*128/60,if v.y==100{128}else{0}));}
 }

 /// A slab face cut to the doorway: the texture stays where it was on what is left.
 #[test]
 fn a_slab_is_cut_to_its_doorway() {
  let mut face=Chunk{colors:vec![Rgba{r:255,g:255,b:255,a:255};4],..Default::default()};
  for (x,y,u,v) in [(-40,110,0,0),(-40,0,0,220),(40,0,160,220),(40,110,160,0)] {face.verts.push(Vtx{x,y,z:10});face.uvs.push(Uv{u,v});}
  face.tris=vec![Tri{v0:0,v1:1,v2:2,..Default::default()},Tri{v0:0,v1:2,v2:3,..Default::default()}];
  for axis in 0..2 {crop(&mut face,axis).unwrap();}
  for ((v,uv),want) in face.verts.iter().zip(&face.uvs).zip([(-30,100),(-30,0),(30,0),(30,100)]) {
   assert_eq!((v.x,v.y),want);
   assert_eq!((i32::from(uv.u),i32::from(uv.v)),((i32::from(v.x)+40)*2,(110-i32::from(v.y))*2));
  }
 }
}
