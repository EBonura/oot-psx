# Compose -> hazard-patch -> hazard-scan -> stack-guard -> final compose, with the qualified SDK tools.
# Env: STAGE WT. Copied from the qualified d58d5ec1 publication, paths parameterised.
from pathlib import Path
import json,hashlib,subprocess,shlex,shutil,os
import os
stage=Path(os.environ['STAGE']);WT=os.environ['WT'];plan=json.loads((stage/'PUBLICATION-PLAN.json').read_text());tools=Path(plan['command'][0]).parent
assert hashlib.sha256((stage/'game.elf').read_bytes()).hexdigest()==plan['elf_sha256']
assert all(hashlib.sha256((tools/n).read_bytes()).hexdigest()==h for n,h in plan['tools'].items())
assert shutil.disk_usage(stage).free//1024>2929688+131072
assert not(stage/'raw').exists()
r={'source':plan['source'],'elf_sha256':plan['elf_sha256'],'map_sha256':plan['map_sha256'],'tool_sha256':plan['tools'],'expected_roots':180,'expected_images':31,'steps':[]}
def run(label,cmd):
 print('starting',label,flush=True)
 with(stage/(label+'.stdout')).open('w')as out,(stage/(label+'.stderr')).open('w')as err:p=subprocess.run(cmd,stdout=out,stderr=err)
 r['steps'].append({'label':label,'argv':cmd,'exit':p.returncode});r['status']='IN_PROGRESS' if not p.returncode else 'FAILED';(stage/'GUARD-RECEIPT.json').write_text(json.dumps(r,indent=2)+'\n');print(label,'terminal',p.returncode,flush=True)
 assert sum(p.stat().st_size for p in stage.rglob('*') if p.is_file())<=131072*1024,'phase growth cap'
 if p.returncode:raise SystemExit(p.returncode)
def args_for(d):
 args=shlex.split((d/'guard-args').read_text());mods=[]
 for i,x in enumerate(args):
  if x=='--module':mods+=args[i:i+2]
 return args,mods
run('compose-raw',plan['command']);args,mods=args_for(stage/'raw');mp=str(stage/'game.map');shutil.copyfile(stage/'raw/guard.exe',stage/'hardened.exe');guard=str(stage/'hardened.exe')
run('hazard-patch',[str(tools/'hazard-patch'),guard,'--map',mp,*args]);run('hazard-scan',[str(tools/'hazard-scan'),guard,'--map',mp,*args]);run('full-stack',[str(tools/'stack-guard'),guard,mp,*mods,'--forbid','__psx_rt_flush_i_cache'])
c=plan['command'].copy();c[2]=str(stage/'final');c+=['--final-guard',guard];run('compose-final',c);args,mods=args_for(stage/'final');guard=str(stage/'final/guard.exe')
run('final-patch-check',[str(tools/'hazard-patch'),guard,'--map',mp,*args,'--check']);run('final-scan',[str(tools/'hazard-scan'),guard,'--map',mp,*args]);run('cache-gate',[str(tools/'cache-gate'),guard,'--map',mp]);run('final-full-stack',[str(tools/'stack-guard'),guard,mp,*mods,'--forbid','__psx_rt_flush_i_cache']);r['status']='PASS';r['files']={p.name:hashlib.sha256(p.read_bytes()).hexdigest() for p in (stage/'final').iterdir() if p.is_file()};(stage/'GUARD-RECEIPT.json').write_text(json.dumps(r,indent=2)+'\n')
