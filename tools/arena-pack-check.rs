//! loader.rs294..317: each DMA writes full sectors, then retains ceil(bytes/4).
//! Marks/order match gameplay_objects::load and main's cached-mode retirement.
use std::{cell::RefCell,collections::BTreeSet,env,fs,path::Path};
#[path="arena-kits.rs"] mod kits;
#[path="room-materials.rs"] mod room_materials;
// The bundle decoder the game runs, and the bytes a room kit's models keep once their textures are in VRAM (`settled_len`).
#[path="../game/src/chunk_bundle.rs"]
#[allow(dead_code)]
mod chunk_bundle;
#[cfg(feature="pausemem")]
#[path="../game/src/pause_memory.rs"] mod pause_memory;
// The scene manifest (scenes/scenes.toml): the bundles' chunk lists and slot sizes are read from it, not repeated here.
#[path="oot-extract/src/scenes.rs"]
#[allow(dead_code)]
mod scenes;
fn rounded(size:usize,alignment:usize)->usize {
    size.checked_add(alignment-1).expect("rounding overflow")/alignment*alignment
}
/// A streamed room chunk (`room_stream.rs`, a slot scene with `stream_textures`): the slot bytes it needs (its head, every sector up
/// to the end of the texture table read whole, then its trailers moved down to the table's end) and the ring its texture data passes
/// through (the largest blob rounded to a word, plus one sector). The blobs must lie in table order.
fn stream_need(id:u32,b:&[u8])->(usize,usize){
    assert!(b.len()>=20&&&b[..3]==b"PRM","chunk {id} is not a PRM room");
    let stride=if b[3]==3{8}else{12};
    let u32_at=|at:usize|u32::from_le_bytes([b[at],b[at+1],b[at+2],b[at+3]]) as usize;
    let count=usize::from(u16::from_le_bytes([b[10],b[11]]));
    assert!(count&0x8000==0,"chunk {id}: texture count {count:#x} has the streamed flag");
    let table=u32_at(16);let base=table+count*stride;
    let (mut end,mut largest)=(0,0);
    for i in 0..count{
        let (offset,len)=(u32_at(table+i*stride),u32_at(table+i*stride+4));
        assert!(offset>=end,"arena-check FAIL: chunk {id} texture {i} is out of table order (room_stream uploads each blob as its last byte arrives)");
        end=offset+len;largest=largest.max(len);
    }
    let trailer=b.len()-(base+end);
    (rounded(base,2048).max(base+trailer),rounded(largest,4)+2048)
}
fn load_sizes(sizes:&[usize],mut cursor:usize)->(usize,usize){
    let mut peak=cursor;
    for &size in sizes {
        assert!(size>0,"empty chunk");
        peak=peak.max(cursor.checked_add(rounded(size,2048)).expect("DMA overflow"));
        cursor=cursor.checked_add(rounded(size,4)).expect("cursor overflow");
    }
    (cursor,peak)
}
// Scalar layout is checked by chest_light_bank's target-side size asserts.
// Resources load curve THEN geometry; workspace persists below the Guard mark.
fn light_workspace(directory:&Path)->usize {
    let curve=fs::read(directory.join("room_138.psxc")).expect("chest light curve");
    let geometry=fs::read(directory.join("room_137.psxc")).expect("chest light geometry");
    assert!(curve.len()>=16 && &curve[..4]==b"OCVL" && curve[4..6]==[2,0],"chest curve format");
    assert!(geometry.len()>=20 && &geometry[..3]==b"PRM" && matches!(geometry[3],3|4|5),"chest geometry format");
    let limbs=usize::from(u16::from_le_bytes([curve[6],curve[7]]));
    let vertices=usize::from(u16::from_le_bytes([geometry[6],geometry[7]]));
    assert!(limbs>0&&limbs<=32&&vertices>0,"empty chest workspace");
    rounded(limbs*48+vertices*8+1024+2*28,4)
}
/// The chunk of every owner image, from `scene_actors/consumer.rs` `fn chunk` (a number, or `super::NAME::CHUNK` read from that module).
fn owner_code_chunks(game_dir:&Path)->BTreeSet<u32>{
    let actors=game_dir.join("scene_actors");
    let consumer=fs::read_to_string(actors.join("consumer.rs")).expect("consumer source");
    let body=consumer.lines().find(|line|line.starts_with("fn chunk(scene:Scene)->u32{")).expect("consumer.rs fn chunk");
    let mut chunks=BTreeSet::new();
    for arm in body.split("=>").skip(1){
        let value=arm.split(&[',','}'][..]).next().expect("chunk arm").trim();
        let id=match value.strip_prefix("super::").and_then(|v|v.strip_suffix("::CHUNK")){
            Some(module)=>fs::read_to_string(actors.join(format!("{module}.rs"))).unwrap_or_else(|_|panic!("scene_actors/{module}.rs")).lines()
                .find_map(|line|line.strip_prefix("pub const CHUNK").and_then(|rest|rest.split_once('=')).and_then(|(_,n)|n.trim().trim_end_matches(';').parse().ok())).unwrap_or_else(||panic!("scene_actors/{module}.rs CHUNK")),
            None=>value.parse().unwrap_or_else(|_|panic!("consumer.rs chunk arm {value}")),
        };
        chunks.insert(id);
    }
    assert!(chunks.len()>=20&&chunks.iter().all(|id|*id<1000),"consumer.rs fn chunk: {chunks:?}");
    chunks
}
fn main(){
    // Retained data fits, but the next DMA exceeds the same ceiling.
    let (retained,dma)=load_sizes(&[2049,1],0);
    assert_eq!((retained,dma),(2056,4100));
    assert!(dma>3000 && retained<=3000);
    let args:Vec<_>=env::args().collect();assert_eq!(args.len(),5);
    let manifest=fs::read_to_string(Path::new(&args[3]).with_file_name("../../scenes/scenes.toml")).expect("scenes/scenes.toml");
    let rows=scenes::scenes_of(&scenes::parse_manifest(&manifest).expect("scene manifest")).expect("scene manifest rows");
    let row=|name:&str|rows.iter().find(|s|s.konst==name).unwrap_or_else(||panic!("scene {name} is not in the manifest")).clone();
    let (kokiri_row,deku_row,boss_row)=(row("Kokiri"),row("DekuTree"),row("DekuBoss"));
    // Reusing the first sector after a fanfare requires one immutable
    // background sequence across every room using this area bank.
    for scene in rows.iter().filter(|row|row.music.0=="Deku"){
        assert_eq!((scene.music.1, scene.music.2), (198, 28), "Deku Tree has a new room song");
    }
    let loader=fs::read_to_string(&args[3]).expect("actual loader source");
    let game_dir=Path::new(&args[3]).parent().expect("game source directory");
    let models_src=fs::read_to_string(game_dir.join("gameplay_objects.rs")).expect("gameplay_objects source");
    let consts=kits::chunk_constants(&fs::read_to_string(game_dir.join("main.rs")).expect("main source"));
    // `K * 1024;` or `K * 1024 + W;` (game/build.rs arena_words): the 2 MB arena is sized to the word.
    let words_of=|expr:&str|->Option<usize>{let expr=expr.strip_suffix(';')?;let (kilo,extra)=match expr.split_once(" + "){Some((k,w))=>(k,w.parse::<usize>().ok()?),None=>(expr,0)};Some(kilo.strip_suffix(" * 1024")?.parse::<usize>().ok()?*1024+extra)};
    let arena_words=loader.lines().find_map(|line|line.strip_prefix("const ARENA_WORDS: usize = ").and_then(words_of)).expect("actual ARENA_WORDS");
    let arena=arena_words.checked_mul(4).expect("arena overflow");
    let directory=Path::new(&args[1]);let code:usize=args[2].parse().expect("actual code capacity");
    assert!(code>0&&code%4==0);
    let tree_code:usize=args[4].parse().expect("actual Deku Tree code capacity");
    assert!(tree_code>0&&tree_code%4==0);
    // Texture-table capacities (game/src/vram.rs): an upload keeps only the first `capacity` textures, so a cooked chunk with
    // more would lose textures silently. Header u16 at +10 is the texture count; a PRMA wraps a PRM at +16, a PRMK at +20.
    let vram_src=fs::read_to_string(Path::new(&args[3]).with_file_name("vram.rs")).expect("actual vram source");
    let capacity=|name:&str|->usize{
        let prefix=format!("const {name}: usize = ");
        vram_src.lines().find_map(|line|line.trim_start_matches("pub ").strip_prefix(prefix.as_str()).and_then(|n|n.strip_suffix(';')).and_then(|n|n.parse().ok())).unwrap_or_else(||panic!("vram.rs capacity {name}"))
    };
    let field_chunk = consts["CHUNK_FIELD_ARRIVAL"];
    let bytes = fs::read(directory.join(format!("room_{field_chunk}.psxc"))).expect("missing Field bundle");
    let mut parts = [None; 9];
    assert_eq!(chunk_bundle::parts(&bytes, &mut parts), Some(9), "Field visit bundle");
    for (index, name) in [(4, "KOKIRI_GIRL_TEX"), (5, "MIDO_TEX")] {
        let model = parts[index].expect("missing Field owl model");
        assert_eq!(&model[..3], b"SKM");
        let n = usize::from(u16::from_le_bytes([model[6], model[7]]));
        assert!(n <= capacity(name), "Field owl needs {n} slots in {name}");
    }
    let tex_count=|id:u32,at:usize|->usize{
        let bytes=fs::read(directory.join(format!("room_{id}.psxc"))).expect("missing texture chunk");
        usize::from(u16::from_le_bytes([bytes[at+10],bytes[at+11]]))
    };
    // The Deku Tree's room meshes are CHUNK_YDAN_ROOM + room (the rooms with a chunk in the pack) and their actor lists CHUNK_YDAN_ACTORS + room
    // (main.rs change_tree_room); a list is peeked at with the old room kit already retired, so it loads on top of the clip bank.
    let (ydan_room,ydan_actors)=(consts["CHUNK_YDAN_ROOM"],consts["CHUNK_YDAN_ACTORS"]);
    let in_pack=|id:u32|directory.join(format!("room_{id}.psxc")).exists();
    // Rooms 1.. of the manifest row's room count only: the chunk ids after the last room belong to other things.
    let tree_rooms:Vec<u32>=(1u32..u32::from(deku_row.rooms)).filter(|d|in_pack(ydan_room+d)).collect();
    assert!(!tree_rooms.is_empty(),"no Deku Tree room chunks in the pack");
    // Every room mesh of every manifest scene (and the interior scenes' prim chunk, their last interior chunk) is a room-texture chunk: nothing is listed by hand.
    let mut room_tex:Vec<u32>=vec![0];
    for scene in &rows {room_tex.extend(scene.room_chunks.iter().copied());room_tex.extend(scene.interior_chunks.last().copied());}
    room_tex.extend(tree_rooms.iter().map(|d|ydan_room+d));
    room_tex.sort_unstable();room_tex.dedup();
    let mut tables:Vec<(&str,usize,Vec<(u32,usize)>)>=Vec::new();
    tables.push(("room textures",capacity("MAX_TEX"),room_tex.iter().map(|&id|(id,0)).collect()));
    tables.push(("Link",capacity("MAX_SKM_TEX"),vec![(2,0),(7,0)]));
    tables.push(("Kokiri boy",capacity("KOKIRI_BOY_TEX"),vec![(13,0)]));
    // Chunk 13 holds the boy and the girl (game/src/chunk_bundle.rs skm_pair): the girl's SKM sits at the tail's second_at.
    let kokiri=fs::read(directory.join("room_13.psxc")).expect("Kokiri bodies chunk");
    let girl_at={let t=kokiri.len()-12;assert!(&kokiri[t+8..]==b"SKP1","arena-check FAIL: chunk 13 is not a skm pair");u32::from_le_bytes([kokiri[t],kokiri[t+1],kokiri[t+2],kokiri[t+3]]) as usize};
    tables.push(("Kokiri girl",capacity("KOKIRI_GIRL_TEX"),vec![(13,girl_at)]));
    tables.push(("Kokiri girl alone (the shop's)",capacity("KOKIRI_GIRL_TEX"),vec![(287,0)]));
    tables.push(("Zelda rider",capacity("ZELDA_RIDER_TEX"),vec![(11,0)]));
    tables.push(("Impa rider",capacity("IMPA_RIDER_TEX"),vec![(12,0)]));
    tables.push(("Ganondorf rider",capacity("GANON_RIDER_TEX"),vec![(10,0)]));
    tables.push(("Epona",capacity("EPONA_TEX"),vec![(1,20)]));
    tables.push(("Zelda horse",capacity("ZELDA_HORSE_TEX"),vec![(8,20)]));
    tables.push(("Ganon horse",capacity("GANON_HORSE_TEX"),vec![(9,20)]));
    tables.push(("actor models",capacity("MAX_ACTOR_MODEL_TEX"),[34u32,36,37,44,47,50,51,53,54,57,58,59,60,61].iter().map(|&id|(id,0)).collect()));
    for (name,cap,chunks) in &tables {
        for &(id,at) in chunks {
            // SKM header: texture count is u16 at +6; PRM/PRMA: +10.
            let n=if matches!((*name,id),("Link",_)|("Kokiri boy",_)|("Kokiri girl",_)|("Zelda rider",_)|("Impa rider",_)|("Ganondorf rider",_)){
                let bytes=fs::read(directory.join(format!("room_{id}.psxc"))).expect("missing skm chunk");
                usize::from(u16::from_le_bytes([bytes[at+6],bytes[at+7]]))
            } else {tex_count(id,at)};
            assert!(n<=*cap,"arena-check FAIL: {name} chunk {id} has {n} textures, the vram.rs table holds {cap}");
        }
    }
    let accounted:RefCell<BTreeSet<u32>>=RefCell::new(BTreeSet::new());
    // The owner code chunks (scene_actors/consumer.rs `chunk`): `Banks::install` reads each package straight into its place in the
    // code workspace (`loader::read_into`), so an install stages nothing in the arena. Its scratch sector is the skeleton scratch's, not one
    // above the cursor: the check holds only while the install's read says so, and `Banks::install` is the one place that reads an owner.
    let code_chunks=owner_code_chunks(game_dir);
    {
        let admission=fs::read_to_string(game_dir.join("scene_actors/admission.rs")).expect("scene_actors/admission.rs");
        let consumer=fs::read_to_string(game_dir.join("scene_actors/consumer.rs")).expect("scene_actors/consumer.rs");
        assert!(admission.matches("loader::read_with_scratch(").count()==1
            &&admission.contains("let sector=unsafe{crate::room::pause_sector()};\n            let result=loader::read_with_scratch(chunk,owners.len(),&mut sink,Some(sector),window);"),
            "arena-check FAIL: Banks::install no longer reads through the skeleton scratch's sector: an install needs a sector of arena again");
        assert!(consumer.matches("banks.install(").count()==1&&!consumer.contains("read_with_scratch"),
            "arena-check FAIL: an owner is read somewhere other than the one Banks::install call");
    }
    // A compressed text pack reserves its own decode buffer in the scene arena.
    let text_buffers = ["CHUNK_TEXT_FOREST","CHUNK_TEXT_HOUSE"].map(|name| {
        let id=consts[name];
        let b=fs::read(directory.join(format!("room_{id}.psxc"))).expect("missing text pack chunk");
        assert!(b.len()>=4,"chunk {id} is not a text pack");
        let bytes=usize::from(u16::from_le_bytes([b[2],b[3]]))*4;
        println!("arena-check: text pack chunk {id} decode buffer {bytes} B");
        (id,bytes)
    });
    let load=|ids:&[u32],cursor:usize|{
        accounted.borrow_mut().extend(ids.iter().copied());
        // An owner code chunk in a list (a beat installing its owner once its assets are loaded) is installed the same way: nothing in
        // the arena, neither kept nor in passing (scene_actors/admission.rs `install` hands the loader the skeleton scratch's sector).
        let (mut cursor,mut peak)=(cursor,cursor);
        for id in ids {
            if code_chunks.contains(id){continue;}
            let size=fs::metadata(directory.join(format!("room_{id}.psxc"))).expect("missing canonical chunk").len() as usize;
            let (next,next_peak)=load_sizes(&[size],cursor);
            cursor=next;peak=peak.max(next_peak);
            // A text pack's decode buffer (text_pack::admit, reserve_scene_words): the words its header asks for, just above it.
            if let Some((_,bytes))=text_buffers.iter().find(|(chunk,_)|chunk==id){cursor+=bytes;peak=peak.max(cursor);}
        }
        (cursor,peak)
    };
    // Common Link and original numeric Dyna backing survive genuine doors.
    // Scene room/COL data is below Models and retires completely at a door.
    let (child,child_peak)=load(&[7],0);
    #[cfg(feature="pausemem")]
    {
        let link=fs::read(directory.join("room_7.psxc")).expect("child Link");
        let tris=pause_memory::portrait_triangles(&link).expect("invalid or oversized pause portrait");
        println!("pause-check: child Link {tris} tris, {} portrait packets, {} bytes left strip, {} bytes right strip",
            pause_memory::PORTRAIT,pause_memory::LEFT_WORDS*4,pause_memory::RIGHT_WORDS*4);
    }
    // 3600 Dyna slots, 320 Box geometry words, 480 web floor geometry words (main.rs reserve_scene_words).
    let common=child.checked_add(3600+320+480).expect("original Dyna backing overflow");
    let kokiri_ids:Vec<u32>=kokiri_row.room_chunks.iter().copied().chain([kokiri_row.col_chunk]).collect();
    let (whole_base,scene_peak)=load(&kokiri_ids,common);
    let bundle=whole_base;
    let bundle_peak=child_peak.max(common).max(scene_peak);
    // `vram_rooms` (game/src/vram.rs room_set_*): once every room's textures are in VRAM the rooms keep their head and trailers
    // (stream_need's head, packed to words) and the set's block (a fixed header and each member's slot table) follows them, then the
    // collision. Until then (a new game's prologue) the rooms are whole, as loaded. `set_bytes` is the block; `settle_peak` the
    // most a settle holds (the whole rooms and collision with the block above them, `run_game`).
    let set_const=|name:&str|->usize{
        let prefix=format!("pub const {name}: usize = ");
        vram_src.lines().find_map(|line|line.strip_prefix(prefix.as_str()).and_then(|n|n.strip_suffix(';')).and_then(|n|n.parse().ok())).unwrap_or_else(||panic!("vram.rs {name}"))
    };
    let (scene_base,set_bytes,settle_peak,settled_rooms)=if kokiri_row.vram_rooms{
        let mut kept=0usize;let mut slots=0usize;
        for &id in &kokiri_row.room_chunks{
            let b=fs::read(directory.join(format!("room_{id}.psxc"))).expect("missing Kokiri room chunk");
            let stride=if b[3]==3{8}else{12};
            let u32_at=|at:usize|u32::from_le_bytes([b[at],b[at+1],b[at+2],b[at+3]]) as usize;
            let count=usize::from(u16::from_le_bytes([b[10],b[11]]));
            let table=u32_at(16);
            let end=(0..count).map(|i|u32_at(table+i*stride)+u32_at(table+i*stride+4)).max().unwrap_or(0);
            kept+=rounded(b.len()-end,4);slots+=count;
        }
        let set_bytes=rounded(set_const("ROOM_SET_HEADER_BYTES")+slots*set_const("TEX_SLOT_BYTES"),4);
        let settled_rooms=common+kept;
        let (settled,col_peak)=load(&[kokiri_row.col_chunk],settled_rooms+set_bytes);
        println!("arena-kokiri: vram_rooms: rooms whole {} B, kept {kept} B, set block {set_bytes} B ({slots} slots)",whole_base-common-rounded(fs::metadata(directory.join(format!("room_{}.psxc",kokiri_row.col_chunk))).expect("Kokiri collision").len() as usize,4));
        (settled,set_bytes,(whole_base+set_bytes).max(col_peak),settled_rooms)
    }else{(whole_base,0,whole_base,common)};
    // The kits' chunk lists come from `Models::load` itself (tools/arena-kits.rs), never from a hand-kept list.
    let (forest_ids,interior_ids,dungeon_ids,boss_ids)=(kits::kit_chunks(&models_src,&consts,"Forest"),kits::kit_chunks(&models_src,&consts,"Interior"),kits::kit_chunks(&models_src,&consts,"Dungeon"),kits::kit_chunks(&models_src,&consts,"Boss"));
    // The return after the Slingshot replaces one read. Its resident size and
    // sector-rounded peak must both fit inside the original sword read.
    let seeded=kits::kit_chunks_with(&models_src,&consts,"Forest",&[("cast",true),("seed_cast",true)]);
    let sword=consts["CHUNK_KOKIRI_SWORD_GET"];
    let seeds=consts["CHUNK_SEED_ITEMS"];
    assert!(forest_ids.contains(&sword) && dungeon_ids.contains(&seeds) && boss_ids.contains(&seeds));
    assert_eq!(seeded,forest_ids.iter().map(|&id|if id==sword{seeds}else{id}).collect::<Vec<_>>());
    let size=|id:u32|fs::metadata(directory.join(format!("room_{id}.psxc"))).unwrap().len();
    assert!(size(seeds)<=size(sword),"seed reward exceeds sword read");
    println!("arena-seeds: {} B replaces {} B after collecting Slingshot",size(seeds),size(sword));
    // The Kokiri Forest cast's texel bundle (gameplay_objects::cast_views) is read last, after the chest light's workspace: the actor atlas
    // upload puts its texel tail (the bundle's last part) in VRAM and gives the tail back to the arena (vram::upload_gameplay_actors), so
    // the kit holds the whole bundle only until that upload, and the clips load over what is left.
    let cast_texels=consts["CHUNK_CAST_TEXELS"];
    assert!(forest_ids.ends_with(&[138,137,cast_texels]),"the Forest kit must end with the chest light curve and geometry (the light workspace follows them), then the cast's texel bundle");
    let kept_cast={
        let b=fs::read(directory.join(format!("room_{cast_texels}.psxc"))).expect("the cast's texel bundle");
        let word=|at:usize|u32::from_le_bytes([b[at],b[at+1],b[at+2],b[at+3]]) as usize;
        let count=word(0);
        assert_eq!(count, if cfg!(feature="castgear"){9}else{6}, "cast bundle and checker features disagree");
        let tail_at=(0..count-1).fold(4+4*count,|at,i|at+rounded(word(4+4*i),4));
        assert_eq!(tail_at+word(4*count),b.len(),"the texel tail must end the cast's bundle");
        println!("arena-kokiri: cast bundle {} B, texel tail {} B given back after the actor upload",b.len(),b.len()-tail_at);
        tail_at
    };
    let kit_ids=&forest_ids[..forest_ids.len()-1];
    let cast_load=|kit_end:usize|->(usize,usize){let (_,peak)=load(&[cast_texels],kit_end);(kit_end+kept_cast,peak)};
    let (light_resources,base_object_peak)=load(kit_ids,scene_base);
    let (objects,cast_peak)=cast_load(light_resources.checked_add(light_workspace(directory)).expect("chest workspace overflow"));
    let object_peak=base_object_peak.max(cast_peak);
    // A new game's prologue (Navi's flight, the wake-up) loads the kit over the whole rooms: they settle after it.
    let (whole_resources,whole_object_peak)=load(kit_ids,whole_base);
    let (objects_whole,whole_cast_peak)=cast_load(whole_resources.checked_add(light_workspace(directory)).expect("chest workspace overflow"));
    let whole_object_peak=whole_object_peak.max(whole_cast_peak);
    let (focus,focus_peak)=load(&[149],objects);
    let (guard,guard_peak)=load(&[56],focus);
    let (forest,forest_peak)=load(&[120],guard);
    // The universal clip bank loads above the hurt clips with the other action clips (gameplay_objects::admit_clip_bank) and stays resident; the old
    // comment follows: they
    // are released before every mid-gameplay code install (main::ensure_live), so only their
    // own DMA and the forest steady state with them resident must fit.
    let clips=consts["CHUNK_CLIPS"];
    // Kokiri Forest reads the bank without the block clips (gameplay_objects::admit_clip_bank: the Forest kit with its cast).
    let (ledge_held,ledge_held_peak)=load(&[consts["CHUNK_CLIPS_NO_BLOCKS"]],forest);
    let (ledge_free,ledge_free_peak)=(ledge_held,ledge_held_peak);
    let (interior_objects,interior_object_peak)=load(&interior_ids,common);
    let (interior,interior_clip_peak)=load(&[149,56],interior_objects);
    let interior_peak=interior_object_peak.max(interior_clip_peak);
    // Inside the Deku Tree: the dungeon bundle (room 0 mesh, scene collision) in the forest
    // bundle's place above the common backing, then the sword and shield banks (the Dungeon kit
    // loads like the interior kit, plus the grass bank for room 0's bushes) and the combat clip set,
    // with the ledge clips on top.
    // The room slot (the Deku Tree row's slot_sectors in scenes/scenes.toml) is reserved whole and every Deku Tree room streams into it,
    // so the largest packed room must fit it; the scene collision loads above.
    let slot_sectors:usize=deku_row.slot_sectors as usize;
    // The scrubs' world follows the slot in the same reservation (scene_bundle::load_dungeon).
    let world_words:usize=fs::read_to_string(Path::new(&args[3]).with_file_name("hintnuts_world.rs")).expect("actual hintnuts_world source")
        .lines().find_map(|line|line.strip_prefix("pub const WORLD_WORDS: usize = ").and_then(|n|n.strip_suffix(";")).and_then(|n|n.parse().ok())).expect("actual WORLD_WORDS");
    let slot=slot_sectors*2048;
    // The Deku Tree's room meshes are CHUNK_YDAN_ROOM + room (the rooms with a chunk in the pack) and their actor lists CHUNK_YDAN_ACTORS + room
    // (main.rs change_tree_room); a list is peeked at with the old room kit already retired, so it loads on top of the clip bank.
    let chunk_len=|id:u32|fs::metadata(directory.join(format!("room_{id}.psxc"))).unwrap_or_else(|_|panic!("missing chunk {id}")).len();
    // With `stream_textures` a room takes only its head and trailers in the slot (stream_need), and its textures pass through a ring
    // above whatever is loaded when it is read (`ring`: room number -> ring bytes).
    let mut ring:Vec<(u32,usize)>=Vec::new();
    let mut slot_used=0;
    for (room,id) in std::iter::once((0,deku_row.room_chunks[0])).chain(tree_rooms.iter().map(|&d|(d,ydan_room+d))) {
        let bytes=fs::read(directory.join(format!("room_{id}.psxc"))).expect("missing Deku Tree room chunk");
        let need=if deku_row.stream_textures{let (need,r)=stream_need(id,&bytes);ring.push((room,r));need}else{rounded(bytes.len(),2048)};
        slot_used=slot_used.max(need);
        assert!(need<=slot,"Deku Tree room chunk {id} outgrew the room slot ({need} B, slot {slot})");
    }
    println!("arena-tree: room slot {slot} B, largest room need {slot_used} B ({} sectors), stream rings {ring:?}",slot_used.div_ceil(2048));
    let (deku_slot,_)=load_sizes(&[slot+world_words*4],common);
    let (deku_base,deku_col_peak)=load(&[deku_row.col_chunk,deku_row.trn_chunk],deku_slot);
    let deku_base_peak=deku_col_peak.max(deku_slot);
    let (deku_loaded,deku_object_peak)=load(&dungeon_ids,deku_base);
    // The Dyna pool's COL images (dyna_pool::IMAGE_WORDS: 6 boxes of 72 words) are reserved scene words after the kit's chunks (`Models::load`).
    let deku_objects=deku_loaded.checked_add(6*72*4).expect("Dyna pool images overflow");
    let deku_object_peak=deku_object_peak.max(deku_objects);
    let (deku_focus,deku_focus_peak)=load(&[149],deku_objects);
    let (deku_guard,deku_guard_peak)=load(&[56],deku_focus);
    let (deku,deku_hurt_peak)=load(&[120],deku_guard);
    // The Deku Tree reads its own bank (gameplay_objects::admit_clip_bank: the Dungeon kit, no slope clips).
    let (deku_ledge_held,deku_ledge_held_peak)=load(&[consts["CHUNK_CLIPS_TREE"]],deku);
    let (deku_ledge_free,deku_ledge_free_peak)=(deku_ledge_held,deku_ledge_held_peak);
    // Gohma's lair: the world slab (the lair row's slab_sectors) first, then both rooms, the transition actors and the
    // collision, then the boss kit (sword and shield banks, bushes, Nut and heart drops, Gohma's bank, the larva, its egg and shell fragment, the door surprise) and the clips.
    let boss_sectors:usize=boss_row.slab_sectors as usize;
    let (boss_slab,_)=load_sizes(&[boss_sectors*2048],common);
    let boss_base_ids:Vec<u32>=boss_row.room_chunks.iter().copied().chain([boss_row.trn_chunk,boss_row.col_chunk]).collect();
    let (boss_base,boss_base_peak)=load(&boss_base_ids,boss_slab);
    let (boss_objects,boss_object_peak)=load(&boss_ids,boss_base);
    let (boss_focus,boss_focus_peak)=load(&[149],boss_objects);
    let (boss_guard,boss_guard_peak)=load(&[56],boss_focus);
    let (boss,boss_hurt_peak)=load(&[120],boss_guard);
    // Gohma's lair reads its own bank (gameplay_objects::admit_clip_bank: the Boss kit).
    let (boss_ledge_held,boss_ledge_held_peak)=load(&[consts["CHUNK_CLIPS_LAIR"]],boss);
    let (boss_ledge_free,boss_ledge_free_peak)=(boss_ledge_held,boss_ledge_held_peak);
    let mut phases=Vec::new();
    // `class`: 0 no code workspace, 1 the overworld workspace (Kokiri, the shop, the house, the nightmare), 2 the Deku Tree workspace (scene_actors::layout::Class,
    // `Consumer::resize`). Entering the Tree loads its bundle and kit through Mode under the overworld workspace and takes the Tree one when Mode leaves;
    // leaving it takes the overworld one before Mode loads the next bundle.
    // The scene table (collision bounding boxes) sits below the workspace of its class (`Class::table_bytes`).
    let collision_src=fs::read_to_string(Path::new(&args[3]).with_file_name("collision.rs")).expect("actual collision source");
    let polys_of=|name:&str|->usize{
        let prefix=format!("pub const {name}: usize = ");
        collision_src.lines().find_map(|line|line.strip_prefix(prefix.as_str()).and_then(|n|n.strip_suffix(';')).and_then(|n|n.parse().ok())).unwrap_or_else(||panic!("collision.rs constant {name}"))
    };
    let (over_polys,tree_polys)=(polys_of("OVERWORLD_CACHED_POLYS"),polys_of("TREE_CACHED_POLYS"));
    let bbox_bytes=polys_of("BBOX_BYTES");
    // A cooked scene with more polys than its class's table caches nothing and queries through the vertex tests: slow, silently.
    let col_of=|s:&scenes::Scene|if s.bundle=="interior"{s.interior_chunks[1]}else{s.col_chunk};
    let cols_of=|class:&str|->Vec<u32>{rows.iter().filter(|s|s.class==class).map(col_of).collect()};
    for (class,cap,ids) in [("overworld",over_polys,cols_of("overworld")),("tree",tree_polys,cols_of("tree"))] {
        for id in ids {
            let bytes=fs::read(directory.join(format!("room_{id}.psxc"))).expect("missing collision chunk");
            assert!(bytes.len()>=8&&&bytes[..3]==b"COL","chunk {id} is not a collision blob");
            let n=usize::from(u16::from_le_bytes([bytes[6],bytes[7]]));
            assert!(n<=cap,"arena-check FAIL: collision chunk {id} has {n} polys, the {class} scene table caches {cap}");
        }
    }
    // The room pool of flat (untextured) primitives (room.rs MAX_FLAT_PRIMS) holds a frame's flat triangles of the drawn room mesh, a triangle becoming a few primitives
    // when subdivided; a room mesh with more than a quarter of the pool in flat triangles would lose some silently. The interior backgrounds (each interior scene row's last interior chunk, its prim chunk: the
    // shop and the house are drawn as pre-rendered views, their meshes only feed lighting and collision) never reach the pool.
    {
        let room_src=fs::read_to_string(game_dir.join("room.rs")).expect("room source");
        let flat_cap:usize=room_src.lines().find_map(|line|line.strip_prefix("const MAX_FLAT_PRIMS: usize = ").and_then(|n|n.strip_suffix(';')).and_then(|n|n.parse().ok())).expect("room.rs MAX_FLAT_PRIMS");
        // The renderer colours every triangle by itself since it draws from packed vertices, so it no longer needs a vertex to keep one
        // material within 256 triangles. The cook still separates them, and this holds it to that.
        let batch_size=256;
        let interior:Vec<u32>=rows.iter().filter_map(|scene|scene.interior_chunks.last().copied()).collect();
        // A read plan's copies (scenes/load-plans.txt) are the same bytes as their chunk: a copy of an interior background is one too.
        let plans=fs::read_to_string(Path::new(&args[3]).with_file_name("../../scenes/load-plans.txt")).expect("scenes/load-plans.txt");
        let mut copy_of=std::collections::BTreeMap::new();
        for line in plans.lines().filter(|l|l.starts_with("plan ")){
            let (head,ids)=line.split_once(':').expect("plan <scene> <base> : <ids>");
            let base:u32=head.split_whitespace().nth(2).and_then(|n|n.parse().ok()).expect("plan base");
            for(k,id)in ids.split_whitespace().enumerate(){copy_of.insert(base+k as u32,id.parse::<u32>().expect("plan chunk id"));}
        }
        let (mut worst,mut worst_id)=(0usize,0u32);
        for entry in fs::read_dir(directory).expect("pak directory"){
            let path=entry.expect("pak entry").path();
            let Some(id)=path.file_stem().and_then(|s|s.to_str()).and_then(|s|s.strip_prefix("room_")).and_then(|n|n.parse::<u32>().ok()) else{continue};
            let b=fs::read(&path).expect("pak chunk");
            if b.len()<20||&b[..3]!=b"PRM"||!(3..=5).contains(&b[3])||interior.contains(copy_of.get(&id).unwrap_or(&id)){continue;}
            let u16_at=|at:usize|usize::from(u16::from_le_bytes([b[at],b[at+1]]));
            let data_start=u32::from_le_bytes([b[12],b[13],b[14],b[15]]) as usize;
            let mut flat=0usize;
            for chunk in 0..u16_at(4){
                let c=20+chunk*16;
                let (nv,nt)=(u16_at(c+8),u16_at(c+10));
                let off=data_start+u32::from_le_bytes([b[c+12],b[c+13],b[c+14],b[c+15]]) as usize;
                let tris=off+nv*12+((nv*2+3)&!3);
                room_materials::check(&b[tris..tris+nt*8],nv,batch_size)
                    .unwrap_or_else(|e|panic!("arena-check FAIL: room {id}, chunk {chunk}: {e}"));
                flat+=(0..nt).filter(|t|b[tris+t*8+4]&4!=0).count();
            }
            if flat>worst{worst=flat;worst_id=id;}
        }
        println!("arena-check: most flat triangles in a drawn room mesh {worst} (chunk {worst_id}), pool {flat_cap}");
        assert!(worst*4<=flat_cap,"arena-check FAIL: room mesh chunk {worst_id} has {worst} flat triangles, the room pool (room.rs MAX_FLAT_PRIMS = {flat_cap}) needs four times that");
    }
    // The loader keeps the whole pack directory resident (loader.rs TABLE, 8 bytes a chunk, TABLE_MAX entries): a pack with more chunks falls back to
    // reading directory sectors from the disc (21 vblanks a lookup on the emulator), so it fails the pack instead of slowing every room change.
    {
        let loader_src=fs::read_to_string(game_dir.join("loader.rs")).expect("loader source");
        let table_max:usize=loader_src.lines().find_map(|line|line.strip_prefix("const TABLE_MAX: usize = ").and_then(|n|n.strip_suffix(';')).and_then(|n|n.parse().ok())).expect("loader.rs TABLE_MAX");
        // The read plans' copies sort after every chunk and stay out of the table (loader.rs build_table stops at the first one).
        let plans=fs::read_to_string(Path::new(&args[3]).with_file_name("../../scenes/load-plans.txt")).expect("scenes/load-plans.txt");
        let first_copy=plans.lines().filter(|l|l.starts_with("plan ")).filter_map(|l|l.split_whitespace().nth(2)?.parse::<u32>().ok()).min().unwrap_or(u32::MAX);
        let chunks=fs::read_dir(directory).expect("pak directory").filter_map(|e|e.ok()?.path().file_stem()?.to_str()?.strip_prefix("room_")?.parse::<u32>().ok()).filter(|&id|id<first_copy).count();
        println!("arena-check: {chunks} chunks in the pack, resident directory table holds {table_max} ({} B)",table_max*8);
        assert!(chunks<=table_max,"arena-check FAIL: the pack has {chunks} chunks, the resident directory table (loader.rs TABLE_MAX = {table_max}) holds fewer; raise it (8 B a chunk of the padding)");
    }
    let (code,tree_code)=(code+over_polys*bbox_bytes,tree_code+tree_polys*bbox_bytes);
    let mut record=|name:&str,peak:usize,class:u8|phases.push((name.to_owned(),peak.checked_add(match class{0=>0,1=>code,_=>tree_code}).expect("code plus assets overflow")));
    record("initial-bundle",bundle_peak,0);
    // The two horses (PRMK, chunks 8 and 9) share one skinning workspace reserved after the beat's chunks (main.rs
    // reserve_scene_words), the larger of the words their headers ask for (u16 at +18).
    let skin_words=[8u32,9].iter().map(|id|{
        let b=fs::read(directory.join(format!("room_{id}.psxc"))).expect("missing horse chunk");
        assert!(b.len()>=20&&&b[..4]==b"PRMK","chunk {id} is not a PRMK horse");
        usize::from(u16::from_le_bytes([b[18],b[19]]))
    }).max().unwrap_or(0);
    let nightmare_load=|ids:&[u32]|{let (cursor,peak)=load(ids,bundle);peak.max(cursor+skin_words*4)};
    record("nightmare",nightmare_load(&[0,8,9,10,11,12,223]),0);
    // The beat's code is the Nightmare owner's own small image (chunk 225), admitted alone: its workspace is the image plus at most
    // one 64K window of alignment slack (layout.rs), on top of the beat's assets.
    let nightmare_image=fs::metadata(directory.join("room_225.psxc")).expect("Nightmare owner package").len() as usize;
    record("nightmare-code",nightmare_load(&[0,8,9,10,11,12,223])+nightmare_image+0x10000,0);
    record("sfx-upload",load(&[41],bundle).1,0);
    record("sleep-hud-code",load(&[144],bundle).1,1);
    record("sleep-opening-code",load(&[23],bundle).1,1);
    record("sleep",load(&[17,28],bundle).1,1);
    // Each prologue beat installs the Prologue owner (chunk 114) once its own assets are loaded, and retires it at the beat's end.
    record("sleep-prologue-code",load(&[17,28,114],bundle).1,1);
    // Wakeup follows Navi, but retires its model kit before background DMA.
    // Without that retirement the historical objects + background peak is
    // 1,125,880 bytes at C=320452, exceeding the unchanged arena by 19,960.
    // A VR box's pixels go from the disc straight into VRAM (panorama.rs upload): the arena holds none of them.
    record("wakeup-after-model-retirement",load(&[17,237],bundle).1,1);
    record("wakeup-prologue-code",load(&[17,114],bundle).1,1);
    record("wakeup-model-retirement-mode",load(&[126],objects_whole).1,1);
    record("post-wakeup-model-readmission",object_peak,1);
    // The title's Epona (PRMK, chunk 1) poses into a workspace reserved after the title's chunks (boot_assets.rs, loader.rs
    // reserve_frontend_words), the words her header asks for (u16 at +18).
    let epona_words={
        let b=fs::read(directory.join("room_1.psxc")).expect("missing Epona chunk");
        assert!(b.len()>=20&&&b[..4]==b"PRMK","chunk 1 is not a PRMK Epona");
        usize::from(u16::from_le_bytes([b[18],b[19]]))
    };
    record("title",{let (cursor,peak)=load(&[0,16,1,2,15],90112);peak.max(cursor+epona_words*4)},0);
    // boot_assets::gameplay_init: the arena is reset to the live bank (90,112 B, loader.rs BOOT_BANK_WORDS), then each upload
    // chunk is read and released in turn (HUD buttons 224, item icons 227, minimap 241, Navi 226, hit marks 267, sound effects 41).
    record("gameplay-init",[224,227,241,226,267,41].iter().map(|id|load(&[*id],90112).1).max().unwrap_or(0),0);
    for id in [23,24,114,116,119,125,126,127,128,145,134,135,136,146,147,150,151,207,225,233,129,130,131,133,140,141,142,143,144] { record(&format!("code-parse-{id}"),load(&[id],bundle).1,0); }
    record("initial-mode",load(&[126],bundle).1,1);
    record("native-common-backing",common,1);
    record("native-forest-bundle",scene_peak,1);
    // A scene start (scene_bundle::load): the rooms whole and the set's block above them, then the collision over what they keep.
    record("return-forest-bundle",if kokiri_row.vram_rooms{
        let (rooms_end,rooms_peak)=load(&kokiri_row.room_chunks,common);
        rooms_peak.max(rooms_end+set_bytes).max(load(&[kokiri_row.col_chunk],settled_rooms+set_bytes).1)
    }else{load(&[3,4,5,6],common).1},1);
    if kokiri_row.vram_rooms{record("kokiri-room-set-settle",settle_peak,1);}
    record("objects",object_peak,1);
    record("prologue-objects",whole_object_peak,1);
    record("forest-clips",focus_peak.max(guard_peak).max(forest_peak),1);
    record("ledge-load",ledge_held_peak.max(ledge_free_peak),1);
    record("ledge-resident",ledge_held.max(ledge_free),1);
    // Scenes cooked from their manifest row alone (chunk_base) with the forest kit (Hyrule Field, the Lost Woods): the Forest kit as they
    // load it (without the Kokiri Forest cast: gameplay_objects::KIT_CAST), the focus, guard and hurt clips and the clip bank over their own
    // bundle (rooms, transition actors, collision; a slot bundle reserves its slot whole and streams its rooms through it), under the
    // workspace of their class. The Lost Woods load that carries Saria's farewell (gameplay_objects::farewell_views) plays it as a
    // cutscene: the farewell bundle rides in the kit, and only the focus and guard clips follow (gameplay_objects::admit_action_clips).

    for g in rows.iter().filter(|s|s.chunk_base!=0&&s.kit=="forest") {
        let class=if g.class=="tree"{2}else{1};
        let (g_base,g_peak)=if g.bundle=="slot"{
            let (g_slot,_)=load_sizes(&[g.slot_sectors as usize*2048],common);
            load(&[g.col_chunk,g.trn_chunk],g_slot)
        }else{
            let ids:Vec<u32>=g.room_chunks.iter().copied().chain([g.trn_chunk,g.col_chunk]).collect();
            load(&ids,common)
        };
        // Hyrule Field's kit also reads the Field's bundle (gameplay_objects::field_views: its minimap, and its first-arrival pan kept
        // while the pan waits); the bundle is counted as kept.
        let field = g.konst == "HyruleField";
        let mut g_ids=kits::kit_chunks_with(&models_src,&consts,"Forest",&[("cast",false), ("seed_cast",true), ("field_set", field)]);
        if field{g_ids.push(consts["CHUNK_FIELD_ARRIVAL"]);}
        let (g_objects,g_objects_peak)=load(&g_ids,g_base);
        if g.konst == "LostWoods" {
            // field_views uploads the map and releases its temporary read
            // before the rest of the kit. Count it above the complete kit
            // for a conservative bound. The farewell uses its own phase.
            let map_peak = load(&[consts["CHUNK_WOODS_MINIMAP"]], g_objects).1;
            record("woods-map-upload", map_peak, class);
        }
        let (g_focus,g_focus_peak)=load(&[149],g_objects);
        let (g_guard,g_guard_peak)=load(&[56],g_focus);
        let (g_hurt,g_hurt_peak)=load(&[120],g_guard);
        let (g_held,g_held_peak)=load(&[if field { consts["CHUNK_CLIPS_NO_BLOCKS"] } else { clips }],g_hurt);
        let worst=[g_peak,g_objects_peak,g_focus_peak,g_guard_peak,g_hurt_peak,g_held_peak,g_held].into_iter().max().unwrap();
        record(&format!("{}-gameplay",g.name),worst,class);
        #[cfg(feature="pausemem")]
        record(&format!("{}-pause-side",g.name),g_held,class);
        // A creation-story scene (ending::bundle_chunk): the ending's destination loads it with the Forest kit, and the kit reads the
        // part's bundle (scripts, lights, actors, the goddess, its skies) beside it (gameplay_objects::ending_views); the part plays as a
        // cutscene, so the focus and guard clips follow, as at the ending's arrival.
        let story=match g.konst.as_str(){"CutsceneMap"=>Some(269),"GerudoValley"=>Some(270),"DeathMountainTrail"=>Some(271),_=>None};
        if let Some(chunk)=story{
            // The bundle's own actors' state (story.rs `bind`) is reserved on top of it while the kit reads it.
            let story_words=kits::story_words(&fs::read_to_string(game_dir.join("story.rs")).expect("actual story.rs"));
            let (s_bundle,s_bundle_peak)=load(&[chunk],g_objects);
            let s_objects=s_bundle.checked_add(story_words*4).expect("story state overflow");
            let s_objects_peak=s_bundle_peak.max(s_objects);
            let (s_focus,s_focus_peak)=load(&[149],s_objects);
            let s_guard_peak=load(&[56],s_focus).1;
            record(&format!("{}-ending-part",g.name),s_objects_peak.max(s_focus_peak).max(s_guard_peak),class);
        }
        if g.konst=="LostWoods"{
            let (f_objects,f_objects_peak)=load(&[consts["CHUNK_FAREWELL"]],g_objects);
            let (f_focus,f_focus_peak)=load(&[149],f_objects);
            let f_guard_peak=load(&[56],f_focus).1;
            record("farewell-lost-woods",f_objects_peak.max(f_focus_peak).max(f_guard_peak),class);
        }
    }
    // The Deku Tree's ending: its bundle rides in the Forest kit (gameplay_objects::ending_views) while the blue warp's arrival waits,
    // with the scene and the forest's own code installed as in any Kokiri visit; it plays as a cutscene, so only the focus and guard
    // clips follow the kit (gameplay_objects::admit_action_clips).
    {
        let (e_objects,e_objects_peak)=load(&[consts["CHUNK_ENDING"]],objects);
        let (e_focus,e_focus_peak)=load(&[149],e_objects);
        let e_guard_peak=load(&[56],e_focus).1;
        record("ending-arrival",e_objects_peak.max(e_focus_peak).max(e_guard_peak),1);
    }
    record("forest-install",load(&[23],objects).1,1);
    // The flight over Kokiri Forest (the prologue's third beat) plays over the Forest kit with the Forest owner installed, the Prologue code and
    // the Deku Shield lying in the village (Item_Shield, read before the flight clock and released at its end).
    record("flight-prologue-code",load(&[114,consts["CHUNK_ITEM_SHIELD"]],objects_whole).1,1);
    record("prologue-forest-install",load(&[23],objects_whole).1,1);
    record("forest-player-install",load(&[129],objects).1,1);
    record("initial-hud-install",load(&[144],bundle).1,1);
    // The Pause owner follows the HUD owner and stays all play; its art pack (148) is staged above the arena mark at an area load
    // while Mode is installed (main.rs `upload_pause_art`) and released before the scene's bundle loads.
    record("initial-pause-install",load(&[147],bundle).1,1);
    record("initial-pause-art",load(&[148],bundle).1,1);
    record("forest-action-install",load(&[143],objects).1,1);
    record("forest-engine-install",load(&[136],objects).1,1);
    // The Camera, Sword and Arrow owners (and the World outside the meadow): one read brings the packages (chunks 139 to 142, adjacent) straight into place.
    record("forest-camera-install",load(&[139,140,141,142],objects).1,1);
    // The Lift and Villager owners: one read brings both packages (chunks 134 and 135, adjacent) straight into place.
    record("forest-lift-install",load(&[134,135],objects).1,1);
    record("meadow-c7-install",load(&[130],ledge_held).1,1);
    record("mouth-profile-install",load(&[133],ledge_held).1,1);
    //872 bytes temporary transformed geometry lives on the scene stack, not arena.
    record("room2-box-install",load(&[131],ledge_held).1,1);
    record("room2-light-install",load(&[146],ledge_held).1,1);
    #[cfg(feature="pausemem")]
    record("forest-pause-side",ledge_held,1);
    record("interior-kit",interior_peak,1);
    record("interior-mode-after-clip-retirement",load(&[126],interior_objects).1,1);
    record("forest-kit-mode-after-clip-retirement",load(&[126],objects).1,1);
    // The pause art is staged only with the scene's models and clips released: before the kit loads at the first area load (main.rs, the
    // initial-pause-art phase) and, at a scene change, after `retire_scene_models` and before the old bundle goes (scene_change.rs). So it
    // stages over a scene bundle, never over a loaded kit; the Kokiri bundle is the largest overworld one (the Lost Woods slot and Hyrule
    // Field's rooms are smaller), the Deku Tree's and the lair's are counted below.
    record("pause-art-upload",load(&[148],scene_base).1,1);
    record("interior-pause-art-upload",load(&[148],interior_objects).1,1);
    record("house",load(&[17,18,19],interior).1,1);
    // The Kokiri Shop (kit "shop"): the interior kit plus the girl alone (En_Ko type 10, chunk 287), the shop's text pack (hers, Navi's, the
    // keeper's and the goods') and the blue rupee (its En_Wonder_Item's drop); the clips; its actor list (scene_change.rs: read, run on the
    // Forest owner, released); then the room, keeper, shield, shelves, goods and panorama. The owners install over the kit before the clips,
    // as in a house.
    let shop_ids=kits::kit_chunks(&models_src,&consts,"Shop");
    let (shop_objects,shop_object_peak)=load(&shop_ids,common);
    let (shop_kit,shop_clip_peak)=load(&[149,56],shop_objects);
    record("shop-kit",shop_object_peak.max(shop_clip_peak),1);
    let shop_list=row("KokiriShop").actor_chunk;
    record("shop-actor-list",load(&[shop_list],shop_kit).1,1);
    record("shop-forest-install",load(&[23],shop_objects).1,1);
    record("shop-owner-install",load(&[24],shop_objects).1,1);
    record("shop-player-install",load(&[129],shop_objects).1,1);
    record("shop-action-install",load(&[143],shop_objects).1,1);
    record("shop-engine-install",load(&[136],shop_objects).1,1);
    record("shop-villager-install",load(&[135],shop_objects).1,1);
    record("shop-camera-install",load(&[139,140,141,142],shop_objects).1,1);
    record("shop-mode-after-clip-retirement",load(&[126],shop_objects).1,1);
    record("shop-pause-art-upload",load(&[148],shop_objects).1,1);
    let shop=load(&[20,21,22,35,36,37,242],shop_kit);
    record("shop",shop.1,1);
    // A pause takes no arena here or in the houses: the packet pool and VRAM hold its frame. Page reads use the idle projection
    // buffer (pause_ui::read_side).
    // The interiors cooked from their manifest rows (the Kokiri houses): background, collision and depth proxy over the interior kit, as the house.
    for scene in rows.iter().filter(|s|s.chunk_base!=0&&s.bundle=="interior"&&s.kit=="interior") {
        record(&format!("interior-{}",scene.name),load(&scene.interior_chunks,interior).1,1);
    }
    // The Kokiri houses (kit "house"): the house kit (the interior kit, the Kokiri bodies, the recovery heart, the house text pack) and
    // its clips, then each house's background, collision and depth proxy; the Forest owner (which runs their actor lists) and the
    // Lift and Villager pair install over the kit as in Kokiri Forest.
    // Models::admit_action_clips: the focus clips, the guard's, and the whole clip bank, whose lift and carry clips the pots need.
    const HOUSE_CLIPS:[u32;3]=[149,56,240];
    let house_ids=kits::kit_chunks(&models_src,&consts,"House");
    let (house_objects,house_object_peak)=load(&house_ids,common);
    let (house_kit,house_clip_peak)=load(&HOUSE_CLIPS,house_objects);
    record("house-kit",house_object_peak.max(house_clip_peak),1);
    // Link's House keeps its own chunks (no chunk_base) but runs its actor list the same way, and its En_Wonder_Talk2 brings the World owner.
    for scene in rows.iter().filter(|s|s.bundle=="interior"&&s.kit=="house") {
        record(&format!("house-{}",scene.name),load(&scene.interior_chunks,house_kit).1,1);
    }
    let saria_ids=kits::kit_chunks_with(&models_src,&consts,"House",&[("cast",false),("saria_house",true)]);
    assert!(saria_ids.contains(&consts["CHUNK_SARIA"]) && !saria_ids.contains(&consts["CHUNK_KOKIRI_BODIES"]));
    let (saria_objects,saria_peak)=load(&saria_ids,common);
    let (saria_kit,saria_clip_peak)=load(&HOUSE_CLIPS,saria_objects);
    record("house-saria-kit",saria_peak.max(saria_clip_peak),1);
    for scene in rows.iter().filter(|s|s.bundle=="interior"&&s.kit=="house"&&s.name=="kokiri_home5") {
        record("house-kokiri_home5-saria",load(&scene.interior_chunks,saria_kit).1,1);
    }
    // Mido's house (chest_site::house_bundle): its house kit also reads the chest bundle (gameplay_objects::house_chest_views: the chest
    // skeleton and collision, the rupees' get-item models, three messages), and the Box owner installs above the kit's clips.
    let chest_site=fs::read_to_string(game_dir.join("chest_site.rs")).ok();
    if let Some(bundle)=chest_site.as_deref().map(|src|kits::chest_site_const(src,"HOUSE_CHEST_BUNDLE")) {
        let mido_ids=kits::kit_chunks_with(&models_src,&consts,"House",&[("cast",false),("mido_house",true)]);
        assert!(mido_ids.contains(&consts["CHUNK_MIDO"]) && !mido_ids.contains(&consts["CHUNK_KOKIRI_BODIES"]));
        let (mido_objects,mido_peak)=load(&mido_ids,common);
        let (chest_objects,chest_object_peak)=load(&[bundle],mido_objects);
        let (chest_kit,chest_clip_peak)=load(&HOUSE_CLIPS,chest_objects);
        record("house-chests-kit",mido_peak.max(chest_object_peak).max(chest_clip_peak),1);
        for scene in rows.iter().filter(|s|s.bundle=="interior"&&s.kit=="house"&&s.name=="kokiri_home4") {
            record(&format!("house-{}-chests",scene.name),load(&scene.interior_chunks,chest_kit).1,1);
        }
        record("house-box-install",load(&[131],chest_kit).1,1);
    }
    record("house-forest-install",load(&[23],house_objects).1,1);
    record("house-world-install",load(&[141],house_objects).1,1);
    record("house-lift-install",load(&[134,135],house_objects).1,1);
    record("forest-to-shop-code",load(&[24],interior_objects).1,1);
    record("interior-player-install",load(&[129],interior_objects).1,1);
    record("interior-action-install",load(&[143],interior_objects).1,1);
    record("interior-engine-install",load(&[136],interior_objects).1,1);
    record("interior-camera-install",load(&[139,140],interior_objects).1,1);
    record("pause-mode",load(&[126],objects).1,1);
    record("interior-pause-mode",load(&[126],interior_objects).1,1);
    record("pause-live",objects.checked_add(14336+4096).expect("pause overflow"),1);
    record("gameover-mode-after-clip-retirement",load(&[126],objects).1,1);
    record("gameover-live",load(&[112],scene_base).1,1);
    record("continue-mode",load(&[126],scene_base).1,1);
    record("return-forest",load(&[23],objects).1,1);
    record("return-player",load(&[129],objects).1,1);
    record("deku-bundle",deku_base_peak,1);
    record("deku-kit",deku_object_peak,1);
    record("deku-kit-resident",deku_objects,2);
    record("deku-hud-reinstall",load(&[144],deku_objects).1,2);
    record("deku-pause-reinstall",load(&[147],deku_objects).1,2);
    record("deku-pause-art-upload",load(&[148],deku_base).1,1);
    record("boss-pause-art-upload",load(&[148],boss_base).1,1);
    record("deku-clips",deku_focus_peak.max(deku_guard_peak).max(deku_hurt_peak),2);
    record("deku-ledge-load",deku_ledge_held_peak.max(deku_ledge_free_peak),2);
    record("deku-ledge-resident",deku_ledge_held.max(deku_ledge_free),2);
    let list_rooms=kits::list_bundle_rooms(chest_site.as_deref().expect("room kit source required"));
    // List bundles land in the retired room slot, then copy only retained words
    // above the clips. Plain lists still use the ordinary loader.
    let staged_list=|room:u32,floor:usize|{
        assert!(list_rooms.contains(&room));
        let id=ydan_actors+room;
        accounted.borrow_mut().insert(id);
        let bytes=fs::read(directory.join(format!("room_{id}.psxc"))).expect("missing list bundle");
        assert!(rounded(bytes.len(),2048)<=slot,"room {room} list sectors exceed the retired room slot");
        let mut views=[None;chunk_bundle::MAX_PARTS];
        let n=chunk_bundle::parts(&bytes,&mut views).expect("invalid list bundle");
        let held=chunk_bundle::retained_words(&views[..n])*4;
        assert!(held>0 && held<=slot);
        floor.checked_add(held).expect("list storage overflow")
    };
    let deku_list=tree_rooms.iter().filter(|d|!list_rooms.contains(d)).map(|d|ydan_actors+d).max_by_key(|&id|chunk_len(id)).expect("Deku Tree plain actor lists");
    record("deku-room-change-list",load(&[deku_list],deku_ledge_held.max(deku_ledge_free)).1,2);
    // A list room with placed Gohma eggs (chest_site::eggs_part, room 7): its bundle is the room kit and the eggs' world is reserved on top
    // of it (main.rs change_tree_room `room_kit_reserve(goma_eggs::EGGS_WORDS)`), live for the whole room.
    if let Some(src)=chest_site.as_deref(){
        let eggs_words=kits::eggs_words(&fs::read_to_string(game_dir.join("goma.rs")).expect("actual goma.rs"));
        for room in kits::eggs_rooms(src){
            let kit=staged_list(room,deku_ledge_held.max(deku_ledge_free));
            record(&format!("deku-room-{room}-eggs-world"),kit.checked_add(eggs_words*4).expect("eggs world overflow"),2);
            #[cfg(feature="pausemem")]
            record(&format!("deku-room-{room}-eggs-pause-side"),kit+eggs_words*4,2);
        }
    }
    // The scene's start room (room_stream::whole) is read whole above the slot and given back once its head and trailers are in the slot. A room
    // change's ring sits above the clip bank, with a list bundle room's kit on it (change_tree_room reads that kit first; a chest room's kit comes
    // after the mesh).
    if deku_row.stream_textures{record("deku-bundle-room-whole",load(&[deku_row.room_chunks[0]],deku_slot).1,1);}
    let paired=|id:u32|[(252u32,2u32),(254,10)].iter().any(|&(bundle,room)|bundle==id
        &&chunk_bundle::slot_tail(&fs::read(directory.join(format!("room_{}.psxc",ydan_room+room))).expect("missing slot room")).is_some());
    // The Gold Skulltulas' set and world (gold.rs GOLD_WORDS) on top of the kits of the rooms that place them, read as gameplay_objects.rs
    // `room_kit_reads` does: the set's head (chunk_bundle::split_head) lands on the settled kit and keeps all but its texel tail, then the
    // token lands right there and keeps what the header names; the world is reserved last.
    let gold_bytes=kits::gold_words(&fs::read_to_string(game_dir.join("gold.rs")).expect("actual gold.rs"))*4;
    let gold_rooms=kits::gold_rooms(chest_site.as_deref().expect("chest_site.rs"));
    let gold_chunks=kits::chest_site_array(chest_site.as_deref().expect("chest_site.rs"),"GOLD_CHUNKS");
    let gold_reads=|cursor:usize|->(usize,usize){
        let [head,token]=gold_chunks[..] else{panic!("arena-check FAIL: chest_site::GOLD_CHUNKS is the gold set's head and its token")};
        let bytes=fs::read(directory.join(format!("room_{head}.psxc"))).expect("missing gold set head");
        let (_,texels,keep)=chunk_bundle::split_head(&bytes).expect("arena-check FAIL: the gold set's head is not a split set");
        assert!(keep as u64<=chunk_len(token),"arena-check FAIL: the gold token keeps more than it holds");
        let (_,head_peak)=load(&[head],cursor);
        let cursor=cursor+(bytes.len()-texels.len());
        let (_,token_peak)=load(&[token],cursor);
        (cursor+rounded(keep,4),head_peak.max(token_peak))
    };
    for &(room,r) in &ring {
        let floor=deku_ledge_held.max(deku_ledge_free);
        let below=if list_rooms.contains(&room){let end=staged_list(room,floor);record(&format!("deku-room-{room}-list-kit"),end,2);end}else{floor};
        // A list room's gold comes with its kit, before the room streams on top of both.
        let below=if list_rooms.contains(&room)&&gold_rooms.contains(&room){
            let (set,peak)=gold_reads(below);
            record(&format!("deku-room-{room}-gold-world"),peak.max(set+gold_bytes),2);
            set+gold_bytes
        }else{below};
        record(&format!("deku-room-{room}-stream"),below+r,2);
    }
    accounted.borrow_mut().extend(tree_rooms.iter().map(|d|ydan_room+d).chain([ydan_room,ydan_actors]));
    record("deku-mode-after-clip-retirement",load(&[126],deku_objects).1,2);
    record("deku-player-install",load(&[129],deku_ledge_held).1,2);
    record("deku-action-install",load(&[143],deku_ledge_held).1,2);
    record("deku-engine-install",load(&[136],deku_ledge_held).1,2);
    record("deku-camera-install",load(&[139,140,141],deku_ledge_held).1,2);
    record("deku-pause-mode",load(&[126],deku_objects).1,2);
    record("deku-forest-install",load(&[23],deku_ledge_held).1,2);
    record("deku-dungeon-install",load(&[125],deku_ledge_held).1,2);
    record("deku-skulltula-install",load(&[128],deku_ledge_held).1,2);
    record("deku-skullwall-install",load(&[127],deku_ledge_held).1,2);
    record("deku-door-install",load(&[145],deku_ledge_held).1,2);
    record("deku-puzzles-install",load(&[233],deku_ledge_held).1,2);
    // The Room owner (room_actors: a room's moving actors) installs with the rooms that place them, like the chest rooms' Box owner.
    record("deku-room-actors-install",load(&[150],deku_ledge_held).1,2);
    // The Dive owner (Link's dive) installs with the rooms whose bundle has the dive clips, after the Room owner.
    record("deku-dive-install",load(&[151],deku_ledge_held).1,2);
    // A Deku Tree room with a chest (`gameplay_objects::RoomKit`): the Box and TreasureLight owner packages stage above the clips and the clip bank and install, then the
    // chest set (skeleton 33, collision 132, light curve 138 and geometry 137, the light workspace) and the reward's model and message load on top of the bank.
    record("deku-room-box-install",load(&[131],deku_ledge_held).1,2);
    record("deku-room-light-install",load(&[146],deku_ledge_held).1,2);
    // The kit is one bundle chunk (chest_site::kit_bundle: the chest set of skeleton, collision, light curve and light geometry plus the reward's model and
    // message), one candidate per reward the chests hold (chest_site::reward_bundle) and one for the chests whose reward is resident. Without chest_site.rs
    // the kit is the chest set with a 4 KB budget for the reward.
    let candidates:Vec<(String,Vec<u32>,usize)>=match &chest_site{
        Some(src)=>kits::reward_bundles(src).into_iter().chain([kits::chest_site_const(src,"PLAIN_KIT_BUNDLE")]).map(|bundle|(format!("bundle-{bundle}"),vec![bundle],0)).collect(),
        None=>vec![("budget".to_owned(),vec![33,132,138,137],4096)],
    };
    let ws=light_workspace(directory);
    // The chest rooms' own actor lists that change_tree_room loads again after their kit (longer than the peek's copy): the room lists that
    // are not list bundles and outgrow `kept_list`. None today (the chest rooms' lists are a few hundred bytes).
    let bundled=chest_site.as_deref().map(kits::list_bundle_rooms).unwrap_or_default();
    let kept=kits::kept_list_bytes(&fs::read_to_string(game_dir.join("main.rs")).expect("actual main.rs"));
    let kit_list=tree_rooms.iter().filter(|d|!bundled.contains(d)).map(|d|ydan_actors+d).filter(|&id|chunk_len(id)>kept).max_by_key(|&id|chunk_len(id));
    println!("arena-tree: list bundle rooms {bundled:?}, the peek keeps {kept} B, list read over a kit: {kit_list:?}");
    println!("arena-tree: ceiling {} base {} clip bank end {} free above the bank {} (workspace {} table {})",arena-tree_code,deku,deku_ledge_held,(arena-tree_code).saturating_sub(deku_ledge_held),tree_code-tree_polys*bbox_bytes,tree_polys*bbox_bytes);
    // gameplay_objects.rs `room_kit_reads` for a chest kit, read for read: the bundle; once its textures are up, the reward, its message and the
    // models after them (only the reward and its message in a kit paired with its room slot) close up over their texture bytes and the chest
    // skeleton's texel tail (the bundle's last part) goes; room 3's torch stand (the heart's bundle, chest_site::kit_model_chunk) lands on that
    // and settles; the gold set (chest_site::bundle_gold); the light workspace; the gold's world. Each read's sectors land on what was kept.
    let kit_src=chest_site.as_deref();
    let heart_bundle=kit_src.map(kits::heart_bundle);
    let gold_bundles=kit_src.map(kits::gold_bundles).unwrap_or_default();
    let torch=kit_src.map(|src|kits::chest_site_const(src,"KIT_TORCH_CHUNK"));
    let kit_reads=|id:u32|->(usize,usize){
        let bytes=fs::read(directory.join(format!("room_{id}.psxc"))).expect("missing kit bundle");
        let mut view=[None;chunk_bundle::MAX_PARTS];
        let count=chunk_bundle::parts(&bytes,&mut view).expect("arena-check FAIL: a room kit is not a bundle");
        assert!(count>4,"arena-check FAIL: kit {id} has no texel tail after its chest set");
        let (skm,texels)=(view[0].unwrap(),view[count-1].unwrap());
        // The tail is the chest skeleton's pixels: every texture of part 0 is cooked out to it (skeleton.rs TexDesc::tail_offset).
        let le=|b:&[u8],at:usize,n:usize|(0..n).fold(0usize,|v,k|v|usize::from(b[at+k])<<(8*k));
        assert!(skm.len()>=20&&&skm[..3]==b"SKM","arena-check FAIL: kit {id} part 0 is not the chest skeleton");
        let (textures,table)=(le(skm,6,2),le(skm,16,4));
        let pixels=(0..textures).map(|i|{let d=table+i*12;let tail=le(skm,d+6,2);
            assert!(tail!=0,"arena-check FAIL: kit {id} chest texture {i} keeps its pixels (chunk-cp --texel-tail)");
            (tail-1)*4+(le(skm,d,2)*le(skm,d+2,2)+usize::from(skm[d+4]==0))/if skm[d+4]==0{2}else{1}}).max().unwrap_or(0);
        assert!(rounded(pixels,4)==rounded(texels.len(),4),"arena-check FAIL: kit {id}'s last part is not its chest skeleton's texel tail");
        let (_,mut peak)=load(&[id],deku_ledge_held);
        let at=|p:&[u8]|p.as_ptr() as usize-bytes.as_ptr() as usize;
        let last=if paired(id){6}else{count-1};
        let mut cursor=deku_ledge_held+at(view[4].unwrap())+view[4..last].iter().flatten().map(|p|rounded(chunk_bundle::settled_len(p),4)).sum::<usize>();
        if Some(id)==heart_bundle{
            let torch=torch.expect("chest_site::KIT_TORCH_CHUNK");
            let (_,torch_peak)=load(&[torch],cursor);
            peak=peak.max(torch_peak);
            cursor+=rounded(chunk_bundle::settled_len(&fs::read(directory.join(format!("room_{torch}.psxc"))).expect("missing torch stand")),4);
        }
        let gold=gold_bundles.contains(&id);
        if gold{let (set,set_peak)=gold_reads(cursor);cursor=set;peak=peak.max(set_peak);}
        if id == 253 {
            assert_eq!(chunk_len(385), 11872, "Map chest instrument and fall wave");
            let (end, read) = load(&[385], cursor);
            peak = peak.max(read);
            cursor = end;
        }
        cursor+=ws+if gold{gold_bytes}else{0};
        (cursor,peak.max(cursor))
    };
    for (name,ids,budget) in &candidates{
        // The kit sits above the clip bank, which stays resident for the whole scene: a room change retires and admits the kit only.
        let (kit_resident,kit_peak)=match ids[..]{
            [id] if chest_site.is_some()=>kit_reads(id),
            _=>{let (room_kit,room_kit_peak)=load(ids,deku_ledge_held);let resident=room_kit.checked_add(ws+budget).expect("room kit overflow");(resident,room_kit_peak.max(resident))}
        };
        println!("arena-tree: kit {name} resident {} peak {} (above the bank)",kit_resident-deku_ledge_held,kit_peak-deku_ledge_held);
        record(&format!("deku-room-kit-{name}"),kit_peak,2);
        #[cfg(feature="pausemem")]
        record(&format!("deku-room-pause-side-{name}"),kit_resident,2);
        // A list read on top of the resident kit: change_tree_room retires the old room's kit before it peeks at the next room's list, and
        // a list room (chest_site::list_bundle) reads its list as its own kit, so the only list loaded above a kit is the kit room's own list
        // when it is longer than the peek keeps (`kept_list`).
        if let Some(list)=kit_list{record(&format!("deku-room-kit-list-{name}"),load(&[list],kit_resident).1,2);}
    }
    record("deku-return-forest",load(&[23],objects).1,1);
    record("boss-bundle",boss_base_peak,1);
    record("boss-kit",boss_object_peak,1);
    record("boss-kit-resident",boss_objects,2);
    record("boss-hud-reinstall",load(&[144],boss_objects).1,2);
    record("boss-clips",boss_focus_peak.max(boss_guard_peak).max(boss_hurt_peak),2);
    record("boss-ledge-load",boss_ledge_held_peak.max(boss_ledge_free_peak),2);
    record("boss-ledge-resident",boss_ledge_held.max(boss_ledge_free),2);
    // The lair's actor lists (main.rs: CHUNK_BOSS_ACTORS for the room 1 door arrival, CHUNK_BOSS_ROOM0_ACTORS for room 0) load on top of the resident clips.
    for name in ["CHUNK_BOSS_ACTORS","CHUNK_BOSS_ROOM0_ACTORS"]{record(&format!("boss-actor-list-{}",consts[name]),load(&[consts[name]],boss_ledge_held.max(boss_ledge_free)).1,2);}
    for (name,id) in [("forest",23u32),("player",129),("action",143),("engine",136),("door",145),("gohma",207),("dive",151),("mode",126)] { record(&format!("boss-{name}-install"),load(&[id],boss_objects).1, 2); }
    record("boss-camera-install",load(&[139,140,141],boss_objects).1,2);
    println!("arena-check: arena={arena} code={code} objects={objects} guard={guard} forest={forest}");
    for (name,peak) in &phases {println!("  {name}: {peak}");}
    // The arena slack of the tightest phase and of the tightest gameplay phase (everything but the title/nightmare beat that sizes the arena).
    let slack=|keep:&dyn Fn(&str)->bool|phases.iter().filter(|(name,_)|keep(name)).max_by_key(|(_,peak)|*peak).map(|(name,peak)|format!("{name} {} B",arena.saturating_sub(*peak)));
    println!("arena-slack: tightest {} | tightest gameplay {}",slack(&|_|true).unwrap_or_default(),slack(&|name|!name.starts_with("nightmare")&&!name.starts_with("sleep")&&!name.starts_with("wakeup")&&!name.starts_with("post-wakeup")&&!name.starts_with("title")&&!name.starts_with("initial-bundle")).unwrap_or_default());
    {let acc=accounted.borrow();let named=kits::named_chunks(game_dir,&consts);
     // Streamed through a mark that is released at once while the game starts (main.rs `stream(..)`, before any scene is resident): no scene phase holds them.
     let boot_streamed=["CHUNK_HEALTH_HUD","CHUNK_HUD_BUTTONS","CHUNK_NAVI_FX","CHUNK_HIT_MARK","CHUNK_ITEM_ICONS","CHUNK_MINIMAP"];
     let missing:Vec<_>=named.iter().filter(|(id,names)|!acc.contains(id)&&!names.iter().all(|n|boot_streamed.contains(&n.as_str()))).collect();
     assert!(missing.is_empty(),"arena-check FAIL: the game loads chunks no arena phase accounts for (add a phase in tools/arena-pack-check.rs): {missing:?}");}
    // Feature devram (8 MB development RAM, never shipped; build-disc.sh exports the development arena's size): every phase
    // still has to fit the development arena, and each one over the 2 MB build's arena is listed with what it lacks.
    if let Some(dev)=env::var("OOT_DEVRAM_ARENA_BYTES").ok().map(|n|n.parse::<usize>().expect("OOT_DEVRAM_ARENA_BYTES")){
        for (name,peak) in phases.iter().filter(|(_,peak)|*peak>arena) {println!("arena-over: {name} +{} B over the 2 MB build",peak-arena);}
        assert!(phases.iter().all(|(_,peak)|*peak<=dev),"arena-check FAIL: a phase outgrows the development arena too");
        return;
    }
    assert!(phases.iter().all(|(_,peak)|*peak<=arena),"arena-check FAIL: inspect exact native lifetimes; limits unchanged");
}
