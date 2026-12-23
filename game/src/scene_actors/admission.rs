//! Scene-code ownership using the supported shared SDK, not a private loader.
//! Packaging supplies SDK descriptors/import offsets; no sample packer is used.
use crate::loader::{self,ActorWorkspace,LoadError};
use psx_residency::{Handle,arena::{self,BoundCalls,CallerArena,Descriptor,Registry,PackedCall}};
#[derive(Clone,Copy,Debug,PartialEq,Eq)]pub enum Error{Transport(LoadError),Admission(arena::Error),Missing,Words,Metadata}
impl From<LoadError> for Error{fn from(error:LoadError)->Self{Self::Transport(error)}}
impl From<arena::Error> for Error{fn from(error:arena::Error)->Self{Self::Admission(error)}}
/// Keep this registry across scene switches/re-admission. State only retains
/// the SDK generation identity; code/data addresses never escape a lease.
pub struct Banks{registry:Registry<31>,handles:[Option<Handle>;31],
    /// The checked call table of each installed owner ([`Banks::bind`]).
    calls:[Option<BoundCalls<MAX_OWNER_CALLS>>;31],
    /// An owner [`Banks::install_step`] is part way through: placed, not published.
    pending:Option<arena::Streaming>}
#[derive(Clone,Copy,Debug,PartialEq,Eq)]#[repr(u8)]pub enum Scene{Forest=0,Shop=1,Dungeon=2,Mode=3,Player=4,Treemouth=5,Box=6,Karebaba=7,TreasureLight=8,Camera=9,CollisionEngine=10,PlayerAction=11,Hud=12,Skulltula=13,Skullwall=14,Door=15,Gohma=16,Nightmare=17,Puzzles=18,Arrow=19,Pause=20,Lift=21,Villager=22,World=23,Room=24,Dive=25,Sword=26,Prologue=27,Eggs=28,Story=29,Ocarina=30}
impl Scene{pub const fn module_id(self)->u32{match self{Self::Forest=>85,Self::Shop=>45,Self::Dungeon=>1,Self::Mode=>2,Self::Player=>5,Self::Treemouth=>8,Self::Box=>7,Self::Karebaba=>6,Self::TreasureLight=>10,Self::Camera=>11,Self::CollisionEngine=>12,Self::PlayerAction=>13,Self::Hud=>14,Self::Skulltula=>3,Self::Skullwall=>4,Self::Door=>15,Self::Gohma=>16,Self::Nightmare=>17,Self::Puzzles=>19,Self::Arrow=>20,Self::Pause=>super::pause::MODULE_ID,Self::Lift=>21,Self::Villager=>super::villager::MODULE_ID,Self::World=>super::world::MODULE_ID,Self::Room=>super::room::MODULE_ID,Self::Dive=>super::dive::MODULE_ID,Self::Sword=>super::sword::MODULE_ID,Self::Prologue=>super::prologue::MODULE_ID,Self::Eggs=>super::eggs::MODULE_ID,Self::Story=>super::story::MODULE_ID,Self::Ocarina=>super::ocarina::MODULE_ID}}}
impl Banks{
    /// Out of line: the consumer builds one in two places (`Consumer::new`, `resize`).
    #[inline(never)]
    #[optimize(size)]
    pub const fn new(capacity_bytes:u32)->Self{Self{registry:Registry::new(0,capacity_bytes),handles:[None;31],calls:[const{None};31],pending:None}}
    fn index(scene:Scene)->usize{scene as usize}
    pub fn contains(&self,scene:Scene)->bool{self.handle(scene).is_some()}
    /// A bit per installed owner (`1 << scene`). Out of line and a loop: inlined, it unrolls into a compare per owner.
    #[inline(never)]
    #[optimize(size)]
    pub fn installed(&self)->u32{let mut bits=0u32;for (i,h) in self.handles.iter().enumerate(){if h.is_some(){bits|=1<<i;}}bits}
    fn handle(&self,scene:Scene)->Option<Handle>{self.handles[Self::index(scene)]}
    fn slot(&mut self,scene:Scene)->&mut Option<Handle>{&mut self.handles[Self::index(scene)]}
    /// Read and install `owners` (scene, descriptor, package bytes): one owner, or two whose chunks lie next to each other in the
    /// pack (`chunk` is the first one's), installed in pack order, the first chunk's owner first. Both are read by ONE request
    /// (`loader::read_into`: one seek, the same sectors as a staged read), and each package goes straight into its place in the
    /// workspace: the SDK places the image from its header (`Registry::begin_stream`), the sectors wholly inside the image are read
    /// there, the others (the header's, the image's last, the fixups') arrive in one scratch sector outside the arena and are fed in
    /// package order (fixups relocate the image in place). No package is staged in the arena, and the scratch sector is the
    /// skeleton scratch's (`room::pause_sector`), so an install needs no arena above what is loaded.
    /// `prove` checks each package's header (against its publication) before anything of it is placed; the SDK checks the whole
    /// package's checksum before it publishes (`finish_stream`), and a failed owner leaves nothing installed.
    /// `window` = (first, end) reads only those sectors of the read: an owner may come in a few sectors a frame (the Ocarina's,
    /// `consumer::Consumer::stream_modal`), its place (taken at sector 0) kept between the calls. Any failure frees the place, so the
    /// next try starts again at sector 0.
    #[optimize(size)]
    pub fn install(&mut self,workspace:&mut ActorWorkspace,chunk:u32,owners:&[(Scene,Descriptor,usize)],
        prove:impl Fn(Scene,&[u32])->Result<(),Error>,window:(u32,u32))->Result<(),Error>{
        if window.0==0{
            if owners.iter().any(|o|self.handle(o.0).is_some()){return Err(Error::Missing);}
            self.abandon_pending();
        }
        let mut error=None;
        let read=loader::with_actor_workspace(workspace,|words,address|{
            let mut arena=match CallerArena::new(words,address){Ok(arena)=>arena,Err(e)=>{error=Some(Error::Admission(e));return Err(loader::LoadError::Arena);}};
            // The part-read owner stays where it is (`pending`): a `Streaming` is large, and every move of it is a long copy.
            let mut sink=Sink{registry:&mut self.registry,handles:&mut self.handles,arena:&mut arena,owners,prove:&prove,
                stream:&mut self.pending,direct:false,error:None};
            // The sectors that are not read straight into the image arrive in the skeleton scratch's sector (as the pause pages do),
            // not in a sector at the arena cursor: an install needs no arena at all.
            // SAFETY: the read is synchronous and the sink consumes each sector as it arrives; nothing projects, sorts or decodes a
            // HUD strip during it (`room::pause_sector`).
            let sector=unsafe{crate::room::pause_sector()};
            let result=loader::read_with_scratch(chunk,owners.len(),&mut sink,Some(sector),window);
            error=sink.error;
            result
        });
        if error.is_some()||!matches!(read,Ok(Ok(()))){self.abandon_pending();}
        match (error,read){(Some(e),_)=>Err(e),(None,Ok(Ok(())))=>Ok(()),(None,Ok(Err(e))|Err(e))=>Err(Error::Transport(e))}
    }
    /// Give up the owner [`Banks::install`] is part way through (a scene change, a cancel): its place is freed.
    #[inline(never)]
    #[optimize(size)]
    pub fn abandon_pending(&mut self){if let Some(stream)=self.pending.take(){self.registry.abandon_stream(stream);}}
    /// Check the whole call table of the installed `scene` once ([`Registry::bind_calls`]): every lease then names its calls by selector.
    /// The packer writes the records in export order and gives record `i` veneer `i`.
    /// # Safety
    /// `records` is `scene`'s published call table: `count` resident records of this final link that never change.
    #[optimize(size)]
    pub unsafe fn bind(&mut self,scene:Scene,records:*const PackedCall,count:usize,trap:u32)->Result<(),Error>{
        let handle=self.handle(scene).ok_or(Error::Missing)?;
        let veneers=super::veneers::table(scene);
        self.calls[Self::index(scene)]=Some(self.registry.bind_calls(handle,records,veneers,veneers as usize as u32,count,trap)?);
        Ok(())
    }
    /// One shared SDK admission for every call of `requests`. Each owner must already be installed; this performs no mid-tick CD
    /// admission. A call whose owner is not installed, or one named twice, refuses the lease.
    /// # Safety
    /// `call` may enter only the typed roots `requests` names, and must not touch this registry or the workspace.
    #[inline(always)]
    pub unsafe fn invoke<R>(&self,workspace:&mut ActorWorkspace,requests:&[CallRequest],trap:u32,call:impl FnOnce()->R)->Result<R,Error>{
        loader::with_actor_workspace(workspace,|words,address|{
            let mut arena=CallerArena::new(words,address)?;
            let calls=requests.iter().map(|request|self.calls[Self::index(request.scene)].as_ref().map(|table|(table,request.selector)));
            self.registry.invoke_bound::<R,MAX_LEASE_CALLS,MAX_OWNER_CALLS>(&mut arena,calls,trap,call)
        })?.map_err(Error::Admission)
    }
    /// # Safety
    /// Run the actual actor teardown while admitted first. All typed imports
    /// must be trapped on scope exit, with no CPU/GPU/CD callback/data user left.
    #[optimize(size)]
    pub unsafe fn unload_after_teardown(&mut self,scene:Scene)->Result<(),Error>{
        let handle=self.handle(scene).ok_or(Error::Missing)?;
        if !self.registry.unload(handle){return Err(Error::Admission(arena::Error::Stale));}
        *self.slot(scene)=None;self.calls[Self::index(scene)]=None;Ok(())
    }
    /// # Safety
    /// Both actor owners have completed teardown and all external users ended.
    /// Preserve this registry rather than constructing a new generation epoch.
    pub unsafe fn invalidate_after_teardown(&mut self){self.pending=None;self.registry.invalidate_all();self.handles=[None;31];self.calls=[const{None};31];}
}

/// `Banks::install`'s reader: the package of `owners[part]` streams into the SDK placement of its image.
struct Sink<'s,'a,'w,P:Fn(Scene,&[u32])->Result<(),Error>>{registry:&'s mut Registry<31>,handles:&'s mut [Option<Handle>;31],
    arena:&'s mut CallerArena<'a>,owners:&'w [(Scene,Descriptor,usize)],prove:&'w P,
    stream:&'s mut Option<psx_residency::arena::Streaming>,direct:bool,error:Option<Error>}
impl<P:Fn(Scene,&[u32])->Result<(),Error>> loader::SectorSink for Sink<'_,'_,'_,P>{
    fn place(&mut self,_part:usize,index:u32)->Option<*mut u32>{
        // A sector wholly inside the image goes straight to its place (the package's sectors after the first start at a whole
        // sector of words: the stream has taken exactly `index` sectors of this package).
        self.direct=false;
        let stream=self.stream.as_ref()?;
        if index==0||stream.seen()!=index as usize*loader::SECTOR_WORDS{return None;}
        let image=self.registry.stream_image(self.arena,stream).ok()?;
        self.direct=image.len()>=loader::SECTOR_WORDS;
        self.direct.then(||image.as_mut_ptr())
    }
    fn take(&mut self,part:usize,index:u32,scratch:&[u32],bytes:usize)->bool{
        match self.step(part,index,scratch,bytes){Ok(())=>true,Err(e)=>{self.error=Some(e);false}}
    }
}
impl<P:Fn(Scene,&[u32])->Result<(),Error>> Sink<'_,'_,'_,P>{
    #[optimize(size)]
    fn step(&mut self,part:usize,index:u32,scratch:&[u32],bytes:usize)->Result<(),Error>{
        let (scene,descriptor,len)=*self.owners.get(part).ok_or(Error::Words)?;
        let registry=&mut *self.registry;
        if index==0{
            if bytes!=len||len&3!=0||len<20{return Err(Error::Words);}
            (self.prove)(scene,&scratch[..5])?;
            let stream=registry.begin_stream(self.arena,&scratch[..5],len/4,descriptor)?;
            *self.stream=Some(stream);
        }
        let stream=self.stream.as_mut().ok_or(Error::Words)?;
        let at=index as usize*loader::SECTOR_WORDS;
        let valid=(len/4).checked_sub(at).ok_or(Error::Words)?.min(loader::SECTOR_WORDS);
        if index!=0&&stream.seen()!=at{return Err(Error::Words);}
        let from=if index==0{5}else{0};
        if self.direct{
            // `place` gave this sector the image's own words: the SDK checks the count against what is left of the image.
            registry.stream_landed(self.arena,stream,valid)?;
        }else{
            registry.stream_feed(self.arena,stream,&scratch[from..valid])?;
        }
        if stream.seen()==stream.words(){
            let stream=self.stream.take().ok_or(Error::Words)?;
            let handle=registry.finish_stream(self.arena,stream)?;
            self.handles[Banks::index(scene)]=Some(handle);
        }
        Ok(())
    }
}

/// The longest phase lease the scene takes (run_game's 31-request phase; each lease checks its length against this): every lease buffer is
/// this long, on the stack of the deepest calls.
pub const MAX_LEASE_CALLS:usize=31;
/// The most calls one owner publishes (Forest's); a larger table refuses to bind.
pub const MAX_OWNER_CALLS:usize=super::calls::FOREST_CALL_COUNT;
#[derive(Clone,Copy)]pub struct SiteRange{pub start:u32,pub end:u32}
/// Same supported multi-owner lease; mouth cue movement scopes Player once.
/// No nested mutable Consumer borrow or second actor registry.
pub const MAX_MIXED_CALLS:usize=12;
#[derive(Clone,Copy)]pub struct CallRequest{pub scene:Scene,pub selector:u32}
