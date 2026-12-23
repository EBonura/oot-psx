//! Published PSOXWPAK v1 directory, read through one reusable sector window.
//! The byte layout is `psx-pack`'s (header, 24-byte entries, `entry_location`); this adds the bounds
//! checks OoT needs before it trusts an entry, and no whole-table buffer.
use psx_pack::{entry_location, parse_entry_at, parse_header, ENTRY_BYTES, HEADER_BYTES};
pub use psx_pack::SECTOR_BYTES;
#[derive(Clone,Copy,Debug,PartialEq,Eq)]pub struct Directory{pub count:u32,pub total_sectors:u32,pub header_sectors:u32}
#[derive(Clone,Copy,Debug,PartialEq,Eq)]pub struct Chunk{pub id:u32,pub sector:u32,pub sectors:u32,pub bytes:usize}
#[derive(Clone,Copy,Debug,PartialEq,Eq)]pub enum Error<E>{Format,Transport(E)}
impl Directory{
    pub fn parse(header:&[u8])->Option<Self>{
        let h=parse_header(header)?;
        let table=h.chunk_count.checked_mul(ENTRY_BYTES as u32)?;
        if h.table_bytes!=table{return None;}
        let extent=table.checked_add(HEADER_BYTES as u32)?;
        let expected=extent.div_ceil(SECTOR_BYTES as u32);
        if h.header_sectors!=expected||h.header_sectors>h.total_sectors{return None;}
        Some(Self{count:h.chunk_count,total_sectors:h.total_sectors,header_sectors:h.header_sectors})
    }
    pub fn chunk(&self,bytes:&[u8;ENTRY_BYTES])->Option<Chunk>{
        let e=parse_entry_at(bytes,0)?;
        let chunk=Chunk{id:e.chunk_id,sector:e.sector_offset,sectors:e.sector_count,bytes:e.byte_size as usize};
        if chunk.sector<self.header_sectors||chunk.sectors==0||chunk.bytes==0
            || chunk.sector.checked_add(chunk.sectors)?>self.total_sectors
            || chunk.bytes>usize::try_from(chunk.sectors).ok()?.checked_mul(SECTOR_BYTES)? {return None;}
        Some(chunk)
    }
    /// The table is packed right after the header with no sector alignment, so entry 85 (and every 85th
    /// after) straddles two sectors. Copy its two pieces before changing the window; a transport failure
    /// publishes no entry.
    pub fn read_entry<E>(&self,index:u32,mut copy:impl FnMut(u32,usize,&mut[u8])->Result<(),E>)->Result<Chunk,Error<E>>{
        if index>=self.count{return Err(Error::Format);}
        let (page,offset)=entry_location(index);
        let first=(SECTOR_BYTES-offset).min(ENTRY_BYTES);let mut entry=[0u8;ENTRY_BYTES];
        copy(page,offset,&mut entry[..first]).map_err(Error::Transport)?;
        if first<ENTRY_BYTES{copy(page+1,0,&mut entry[first..]).map_err(Error::Transport)?;}
        self.chunk(&entry).ok_or(Error::Format)
    }
}
/// A directory entry in 8 bytes, for the loader's resident table: `[id | first_sector << 16, first_sector >> 16 | bytes << 8]`. The sector count is the byte size
/// rounded up to sectors (the cook writes it that way; `pack_entry` refuses an entry where it is not), and ids ascend, so a table is searched by id.
/// Limits: id < 65,536, first sector < 2^24 (32 GB), bytes < 2^24 (16 MB).
pub fn pack_entry(c:&Chunk)->Option<[u32;2]>{
    if c.id>0xFFFF||c.sector>=1<<24||c.bytes>=1<<24||c.sectors as usize!=c.bytes.div_ceil(SECTOR_BYTES){return None;}
    Some([c.id|(c.sector&0xFFFF)<<16,(c.sector>>16)|(c.bytes as u32)<<8])
}
/// The id of a packed entry.
#[inline(always)]pub fn packed_id(e:&[u32;2])->u32{e[0]&0xFFFF}
/// `(first sector, sector count, bytes)` of a packed entry.
#[inline(always)]pub fn unpack_entry(e:&[u32;2])->(u32,u32,usize){
    let bytes=(e[1]>>8) as usize;
    ((e[0]>>16)|(e[1]&0xFF)<<16,bytes.div_ceil(SECTOR_BYTES) as u32,bytes)
}
#[cfg(test)]mod tests{
    use super::*;
    fn put(b:&mut[u8],at:usize,v:u32){b[at..at+4].copy_from_slice(&v.to_le_bytes());}
    fn fixture(count:u32)->Vec<u8>{
        let pages=(28+count as usize*24).div_ceil(2048);let mut bytes=vec![0;pages*2048];bytes[..8].copy_from_slice(b"PSOXWPAK");
        for(at,v)in[(8,1),(12,count),(16,pages as u32+count),(20,pages as u32),(24,count*24)]{put(&mut bytes,at,v);}
        for index in 0..count{let at=28+index as usize*24;for(off,v)in[(0,index),(4,pages as u32+index),(8,1),(12,17)]{put(&mut bytes,at+off,v);}}
        bytes
    }
    #[test]fn actual_directory_boundaries_84_85_89_and_later_resources(){
        for count in [84,85,89,118]{let bytes=fixture(count);let dir=Directory::parse(&bytes[..2048]).unwrap();
            let mut pieces=0;let entry=dir.read_entry(count-1,|page,offset,out:&mut[u8]|{pieces+=1;let start=page as usize*2048+offset;out.copy_from_slice(bytes.get(start..start+out.len()).ok_or(())?);Ok::<_,()>(())}).unwrap();
            assert_eq!(entry.id,count-1);assert_eq!(pieces,if count==85{2}else{1});
        }
    }
    #[test]fn bad_or_truncated_directory_never_publishes_entry(){
        let mut bytes=fixture(89);put(&mut bytes,20,1);assert!(Directory::parse(&bytes[..2048]).is_none());
        put(&mut bytes,20,2);let dir=Directory::parse(&bytes[..2048]).unwrap();let truncated=&bytes[..2048];
        assert_eq!(dir.read_entry(84,|page,offset,out:&mut[u8]|{let start=page as usize*2048+offset;out.copy_from_slice(truncated.get(start..start+out.len()).ok_or(())?);Ok::<_,()>(())}),Err(Error::Transport(())));
        put(&mut bytes,28+88*24+4,0);assert_eq!(dir.read_entry(88,|page,offset,out:&mut[u8]|{let start=page as usize*2048+offset;out.copy_from_slice(&bytes[start..start+out.len()]);Ok::<_,()>(())}),Err(Error::Format));
        put(&mut bytes,12,u32::MAX);assert!(Directory::parse(&bytes[..2048]).is_none());
    }
}
#[cfg(test)]mod packed_tests{
    use super::*;
    #[test]fn packed_entries_round_trip_and_refuse_what_does_not_fit(){
        for (id,sector,bytes) in [(0u32,3u32,1usize),(65535,0xFF_FFFF,0xFF_FFFF),(240,1234567,59036),(7,70000,2048),(8,70000,2049)]{
            let c=Chunk{id,sector,sectors:bytes.div_ceil(2048) as u32,bytes};
            let e=pack_entry(&c).unwrap();
            assert_eq!(packed_id(&e),id);assert_eq!(unpack_entry(&e),(sector,c.sectors,bytes));
        }
        let ok=Chunk{id:1,sector:5,sectors:2,bytes:4000};
        assert!(pack_entry(&ok).is_some());
        assert!(pack_entry(&Chunk{id:65536,..ok}).is_none());
        assert!(pack_entry(&Chunk{sector:1<<24,..ok}).is_none());
        assert!(pack_entry(&Chunk{bytes:1<<24,sectors:8192,..ok}).is_none());
        assert!(pack_entry(&Chunk{sectors:3,..ok}).is_none());
    }
}
