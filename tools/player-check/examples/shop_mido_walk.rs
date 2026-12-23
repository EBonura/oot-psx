use oot_player_check::{collision::Col,player::{Input,Player},skeleton::Skm};
fn main(){
let root=std::env::var("OOT_ROUTE_DATA").unwrap();
let cb=std::fs::read(format!("{root}/scenes/spot04_scene.col")).unwrap();let col=Col::new(&cb).unwrap();
let sb=std::fs::read(format!("{root}/link.skm")).unwrap();let skm=Skm::new(&sb).unwrap();
let spawn=std::fs::read(format!("{root}/scenes/spot04_scene.spawns")).unwrap();let e=&spawn[48..60];let v:Vec<i32>=e.chunks_exact(2).map(|b|i16::from_le_bytes([b[0],b[1]])as i32).collect();
let mut p=Player::new([v[0],v[1],v[2]],v[4] as i16);
// Geometry-only continuation past Mido is conditional on native final-close/event04
// and his path-aside completion; this helper never mutates inventory or Mido.
for target in [[854,573],[1070,573],[1070,175],[1412,175],[1480,105],[1720,105],[1900,135],[2070,135],[2070,-317]] {
 let mut reached=false;
 for tick in 0..600 {let pos=p.pos_units();let dx=target[0]-pos[0];let dz=target[1]-pos[2];if dx*dx+dz*dz<=64 {println!("target={target:?} reached {:?} ticks={tick} yaw={}",pos,p.shape_yaw);reached=true;break;}
 let mag=((dx*dx+dz*dz)as f64).sqrt();let scale=if mag<30.0 {28.0}else{60.0};
 p.update(&Input{stick_x:(-dx as f64*scale/mag)as i32,stick_y:(dz as f64*scale/mag)as i32,a_press:false,a_held:false,c_up_press:false,b_press: false, jump_press: false},0,Some(&col),&skm);
 }
 if !reached {println!("blocked target={target:?} pos={:?} wall={}",p.pos_units(),p.touching_wall);std::process::exit(1);}
}
}
