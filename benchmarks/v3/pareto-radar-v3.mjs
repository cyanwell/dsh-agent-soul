import { cli, main, here, atomic, requireThat as check, read } from './io.mjs';
import { release, validate } from './validate-benchmark-v3.mjs';
import { website } from './standard.mjs';
import { panorama, html } from './panorama.mjs';
import { guide } from './guide.mjs';

export function artifacts(data){
  const view=validate(data);
  const files={'bench-viz-v3.generated.js':website(view),'README-KIT-v3.md':guide(view)};
  for(const theme of ['porcelain','void']){
    const svg=panorama(view,theme);
    files['panorama-'+theme+'.svg']=svg;
    files['panorama-'+theme+'.html']=html(view,theme,svg);
  }
  for(const text of Object.values(files))check(!/\b(?:undefined|NaN|Infinity)\b/.test(text),'产物含非法值');
  return files;
}
export function generate(verifyOnly=false){
  const data=release(),files=artifacts(data);
  for(const [name,text] of Object.entries(files)){
    if(!verifyOnly)atomic(here(name),text);
    check(read(here(name))===text,'产物不一致 '+name);
  }
  validate(data,{compiled:read(here('bench-viz-v3.generated.js'))});
  console.log('OK 12/12 · '+(verifyOnly?'已核对':'已生成')+' '+Object.keys(files).length+' 份产物 · porcelain / void');
}
if(main(import.meta.url))cli(()=>generate(process.argv.includes('--check')));
