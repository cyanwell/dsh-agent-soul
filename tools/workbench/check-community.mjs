// One community submission was written against the directory layout of an
// installed 4.2.7 preview. Test its original fixtures against current exports
// in a temporary portable layout. Never touch installed plugins or bindings.
import fs from 'node:fs';
import path from 'node:path';
import {tmpdir} from 'node:os';
import {spawnSync} from 'node:child_process';
import {pathToFileURL,fileURLToPath} from 'node:url';

const project=path.resolve(fileURLToPath(new URL('../..',import.meta.url)));
const fixture=path.join(project,'community','submissions','roundtable-doorbell');
const temp=fs.realpathSync(tmpdir());
const root=fs.mkdtempSync(path.join(temp,'as-community-'));
const destination=path.join(root,'data','plugins');
const samples={
  doorbell:['commands','index','knock','readonly','routing','doorbell.test'],
  roundtable:['index','summary','roundtable.test'],
};
const stop=message=>{throw Error(message);};
try{
  for(const [name,files] of Object.entries(samples)){
    const folder=path.join(destination,name);
    fs.mkdirSync(folder,{recursive:true});
    for(const stem of files){
      const file=path.join(fixture,name,stem+'.mjs');
      if(!fs.lstatSync(file).isFile()||fs.realpathSync(file)!==file)stop('Unexpected fixture entry');
      fs.copyFileSync(file,path.join(folder,stem+'.mjs'),fs.constants.COPYFILE_EXCL);
    }
  }
  for(const [layout,owner,symbol] of [
    ['app/4.2.7-preview.1/src/team/team-hub.mjs','src/team/team-hub.mjs','createTeamHub'],
    ['plugins/soul-swarm/lib/swarm-manager.mjs','plugins/soul-swarm/lib/swarm-manager.mjs','SwarmManager'],
  ]){
    const file=path.join(root,layout);
    fs.mkdirSync(path.dirname(file),{recursive:true});
    fs.writeFileSync(file,'export { '+symbol+' } from '+JSON.stringify(pathToFileURL(path.join(project,owner)).href)+';\n',{flag:'wx'});
  }
  const home=path.join(root,'profile');
  fs.mkdirSync(home);
  const env={HOME:home,USERPROFILE:home,AGENT_SOUL_HOME:home,LOCALAPPDATA:home,APPDATA:home,TMPDIR:home,TEMP:home,TMP:home,
    AGENT_SOUL_NO_UPDATE_CHECK:'1',NODE_NO_WARNINGS:'1',NODE_OPTIONS:'--require="'+path.join(project,'tools/ui/loopback-only.cjs').replaceAll('\\','/')+'"'};
  for(const key of ['SystemRoot','WINDIR','ComSpec','OS','PATHEXT'])if(process.env[key])env[key]=process.env[key];
  const args=Object.keys(samples).map(name=>path.join(destination,name,name+'.test.mjs'));
  const run=spawnSync(process.execPath,['--test','--test-reporter=tap','--test-concurrency=1',...args],{
    cwd:root,env,encoding:'utf8',windowsHide:true,timeout:120000,maxBuffer:8*1024*1024,
  });
  if(run.error)throw run.error;
  process.stdout.write(run.stdout);
  if(run.stderr)process.stderr.write(run.stderr);
  process.exitCode=run.status??1;
}finally{
  const resolved=fs.realpathSync(root);
  if(path.dirname(resolved)!==temp||!path.basename(resolved).startsWith('as-community-'))stop('Unexpected staging folder');
  fs.rmSync(resolved,{recursive:true,force:true,maxRetries:3});
}
