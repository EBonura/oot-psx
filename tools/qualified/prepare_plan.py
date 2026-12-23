# Derives the publication plan (all owner images and call roots) from the SAME final development-link ELF.
# Env: WT STAGE ELF MAP TOOLS SOURCE. Copied from the qualified d58d5ec1 publication, paths parameterised.
from pathlib import Path
import re,json,struct,hashlib,subprocess,shutil
import os
wt=Path(os.environ['WT']);stage=Path(os.environ['STAGE'])
src=wt/'game/src/scene_actors'; files={p.stem:p.read_text() for p in src.glob('*.rs')}; calls=files['calls'];exports={}; pairs={}
for mod,s in files.items():
 for e,f in re.findall(r'export_name\s*=\s*"([^"]+)".*?pub (?:unsafe\s+)?fn\s+(\w+)',s,re.S):exports[mod,f]=e
 for f,v,e in re.findall(r'root!\(\s*(\w+)\s*,\s*(\w+)\s*,\s*"([^"]+)"',s):pairs[v]=e
 for v,f in re.findall(r'(?:mouth_call|box_call|veneer)!\(\s*(oot_\w+)\s*,\s*(\w+)',s):
  m={'mouth_call':'treemouth'}
  prefix=v.split('_call_')[0];pairs[v]=prefix+'_'+f
for m in re.finditer(r'pub (?:unsafe\s+)?fn\s+(oot_\w*call_\w+)\b',calls):
 pos=calls.index('{',m.end());end=pos+1;depth=1
 while depth:
  depth+=(calls[end]=='{')-(calls[end]=='}');end+=1
 body=calls[pos:end];target=re.search(r'super::(\w+)::(\w+)\(',body)
 assert target,(m[1],body)
 pairs[m[1]]=exports[target[1],target[2]]
for name in ['collision_engine']:
 s=files[name]
 for v in re.findall(r'pub fn (oot_\w+call_\w+)',s):pairs[v]=v.replace('_call_','_')
# Group map explicitly follows immutable registry ordinals.
owners=[('forest',85,'FOREST',25),('shop',45,'SHOP',11),('mode',2,'MODE',9),('player',5,'PLAYER',13),('treemouth',8,'TREEMOUTH',9),('box',7,'BOX',6),('en_karebaba',6,'EN_KAREBABA',8),('treasure_light',10,'TREASURE_LIGHT',4),('camera',11,'CAMERA',9),('collision_engine',12,'COLLISION_ENGINE',3),('player_action',13,'PLAYER_ACTION',5),('hud',14,'HUD',4),('dungeon',1,'DUNGEON',14),('skulltula',3,'SKULLTULA',7),('skullwall',4,'SKULLWALL',7),('door',15,'DOOR',2),('gohma',16,'GOHMA',1),('nightmare',17,'NIGHTMARE',1),('puzzles',19,'PUZZLES',1),('arrow',20,'ARROW',1),('lift',21,'LIFT',3),('pause',22,'PAUSE',5),('villager',23,'VILLAGER',11),('world',24,'WORLD',4),('sword',25,'SWORD',4),('room',26,'ROOM',1),('dive',27,'DIVE',3),('prologue',28,'PROLOGUE',3),('eggs',29,'EGGS',1),('story',30,'STORY',2),('ocarina',31,'OCARINA',1)]
consts={k:int(n) for k,n in re.findall(r'pub const (\w+)\s*:\s*u32\s*=\s*(\d+)\s*;',calls)}
# Actor-specific selector constants are authoritative when root wrappers are local.
localmods={'en_karebaba':'karebaba_profile','camera':'camera_profile','collision_engine':'collision_engine','dungeon':'dungeon','skulltula':'skulltula','skullwall':'skullwall','door':'door','gohma':'gohma','nightmare':'nightmare','puzzles':'puzzles','arrow':'arrow','lift':'lift','pause':'pause','villager':'villager','world':'world','sword':'sword','room':'room','dive':'dive','prologue':'prologue','eggs':'eggs','story':'story','ocarina':'ocarina'}
elf=stage/'game.elf';shutil.copyfile(os.environ['ELF'],elf)
shutil.copyfile(os.environ['MAP'],stage/'game.map')
b=elf.read_bytes();assert b[:4]==b'\x7fELF';off=struct.unpack_from('<I',b,32)[0];sz,num,idx=struct.unpack_from('<HHH',b,46);hs=[struct.unpack_from('<10I',b,off+i*sz) for i in range(num)];z=b[hs[idx][4]:hs[idx][4]+hs[idx][5]];sections={z[h[0]:].split(b'\0')[0].decode():h for h in hs if h[2]&2}
tools=Path(os.environ['TOOLS']);known=json.loads((tools/'SHA256.json').read_text());assert all(hashlib.sha256((tools/n).read_bytes()).hexdigest()==h for n,h in known.items())
cmd=[str(tools/'overlay-compose'),str(elf),str(stage/'raw') ,'--header','.ps_exe_head','--placement','anywhere']
for s in sections:
 if s!='.ps_exe_head' and not s.startswith('.overlay.'):cmd+=['--resident',s]
records=[]
for name,id,prefix,count in owners:
 rows=[]
 for v,e in pairs.items():
  if not v.startswith('oot_'+name+'_call_'):continue
  suffix=v.split('_call_')[1].upper(); key=prefix+'_'+suffix
  if name in localmods:
   cs={k:int(n) for k,n in re.findall(r'pub const (\w+)\s*:\s*u32\s*=\s*(\d+)\s*;',files[localmods[name]])};selector=cs[suffix]
  else:selector=consts[key]
  rows.append((selector,v,e))
 rows.sort();assert [r[0] for r in rows]==list(range(count)),(name,rows)
 for typ in ['text','rodata']:assert '.overlay.oot_'+name+'.'+typ in sections
 cmd+=['--image',name,'--id',str(id),'--code','.overlay.oot_'+name+'.text','--data','.overlay.oot_'+name+'.rodata','--descriptor','OOT_'+prefix+'_DESCRIPTOR','--sites','OOT_'+prefix+'_CALLS','--veneers','OOT_'+prefix+'_VENEERS','--trampoline-words','32','--trap','unloaded']
 for n,v,e in rows:cmd+=['--call',v+':'+e]
 records.append({'owner':name,'id':id,'calls':rows,'image_bytes':sections['.overlay.oot_'+name+'.text'][5]+sections['.overlay.oot_'+name+'.rodata'][5]})
assert sum(len(r["calls"]) for r in records)==178
plan={'source':os.environ.get('SOURCE','unknown'),'elf_sha256':hashlib.sha256(b).hexdigest(),'map_sha256':hashlib.sha256((stage/'game.map').read_bytes()).hexdigest(),'tools':{p.name:hashlib.sha256(p.read_bytes()).hexdigest() for p in tools.iterdir() if p.is_file() and p.name!='SHA256.json'},'command':cmd,'records':records}
(stage/'PUBLICATION-PLAN.json').write_text(json.dumps(plan,indent=2)+'\n');print('derived',len(records),'images',sum(len(r['calls']) for r in records),'roots')
