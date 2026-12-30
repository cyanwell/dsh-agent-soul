import test from 'node:test';
import assert from 'node:assert/strict';
import {createUpdateChecker} from '../src/web/update-checker.mjs';
const build=(version,ref='v4main')=>{
 const tag_name='v'+version;
 const url='https://github.com/cyanwell/dsh-agent-soul/releases/download/'+tag_name+'/';
 const assets=['AgentSoul-Setup-'+version+'.exe','AgentSoul-'+version+'-portable.zip','SHA256SUMS-'+version+'.txt'].map(name=>({name,browser_download_url:url+name,state:'uploaded',size:10,digest:'sha256:'+'f'.repeat(64)}));
 return {tag_name,prerelease:version.includes('-'),draft:false,target_commitish:ref,assets};
};
const list=[
 build('4.4.0','ASstable'),build('4.6.4'),build('4.6.5-preview.2','d'.repeat(40)),
 {...build('4.7.0'),draft:true},{...build('4.9.1'),prerelease:true},
 {...build('4.9.2'),assets:[]},{...build('4.9.3'),assets:build('4.9.3').assets.map(a=>({...a,state:'starter'}))}
];
test('An official existing stable tag with a default branch target wins against an older stable branch and a newer preview',async()=>{
 const ck=createUpdateChecker({dataDir:process.cwd(),currentVersion:'4.6.2',installMode:'portable',fetch:async()=>new Response(JSON.stringify(list))});
 const v=await ck.checkUpdate({channel:'stable'});
 assert.equal(v.latestVersion,'4.6.4');
 assert.equal(v.hasUpdate,true);assert.equal(v.recommendedAsset.name,'AgentSoul-4.6.4-portable.zip');
 const p=await ck.checkUpdate({channel:'preview'});
 assert.equal(p.latestVersion,'4.6.5-preview.2');
});
test('An unrelated server cannot opt into the official pre-existing tag policy',async()=>{
 const ck=createUpdateChecker({dataDir:process.cwd(),currentVersion:'4.6.2',releaseUrl:'https://example.invalid/repos/cyanwell/dsh-agent-soul/releases',fetch:async()=>new Response(JSON.stringify(list.slice(0,2)))});
 assert.equal((await ck.checkUpdate({channel:'stable'})).latestVersion,'4.4.0');
});
