// Offline deterministic ZIP32. The manifest is deliberately closed to unreviewed files.
import fs from 'node:fs';
import { crc32, deflateRawSync } from 'node:zlib';
import { spawnSync } from 'node:child_process';
import { cli, main, here, atomic, hash, requireThat as check } from './io.mjs';
import { generate } from './pareto-radar-v3.mjs';
import { selfCheck } from './self-check.mjs';
import { validate, release } from './validate-benchmark-v3.mjs';

export const archive='agentsoul-benchmark-kit-v3.zip';
export const manifest=[
  'BENCHMARK-STANDARD-v3.md','README-KIT-v3.md','unified-results.v3.json','unified-results.v3.schema.json',
  'reviewed-v3.sha256','io.mjs','standard.mjs','cases.mjs','validate-benchmark-v3.mjs','run-unified-bench.mjs',
  'import-audit.mjs','replay-lme-v401.mjs','pareto-radar-v3.mjs','panorama.mjs','guide.mjs',
  'bench-viz-v3.generated.js','panorama-porcelain.svg','panorama-void.svg','panorama-porcelain.html','panorama-void.html',
  'self-check.mjs','build-kit-v3.mjs'
];
function syntax(name){
  const r=spawnSync(process.execPath,['--check',here(name)],{windowsHide:true,encoding:'utf8'});
  check(r.status===0&&!r.stderr,'语法检查失败 '+name+' '+r.stderr);
}
function zip(files){
  const records=[],directory=[];
  let offset=0;
  for(const name of files){
    const file=here(name);
    check(fs.lstatSync(file).isFile(),'非普通文件 '+name);
    const data=fs.readFileSync(file),label=Buffer.from(name),compressed=deflateRawSync(data,{level:9});
    const h=Buffer.alloc(30);
    h.writeUInt32LE(0x04034b50);
    h.writeUInt16LE(20,4);
    h.writeUInt16LE(0x800,6);
    h.writeUInt16LE(8,8);
    h.writeUInt16LE(33,12); // 1980-01-01, no local timestamps.
    h.writeUInt32LE(crc32(data),14);
    h.writeUInt32LE(compressed.length,18);
    h.writeUInt32LE(data.length,22);
    h.writeUInt16LE(label.length,26);
    const central=Buffer.alloc(46);
    central.writeUInt32LE(0x02014b50);
    central.writeUInt16LE(20,4);
    h.copy(central,6,4);
    central.writeUInt32LE(offset,42);
    records.push(h,label,compressed);
    directory.push(central,label);
    offset+=h.length+label.length+compressed.length;
  }
  const index=Buffer.concat(directory),end=Buffer.alloc(22);
  end.writeUInt32LE(0x06054b50);
  end.writeUInt16LE(files.length,8);
  end.writeUInt16LE(files.length,10);
  end.writeUInt32LE(index.length,12);
  end.writeUInt32LE(offset,16);
  return Buffer.concat([...records,index,end]);
}
export async function build(){
  const code=manifest.filter(n=>n.endsWith('.mjs'));
  code.forEach(syntax);
  generate();
  syntax('bench-viz-v3.generated.js');
  console.log('OK  '+(code.length+1)+' scripts · syntax');
  await selfCheck();
  generate(true);
  const data=zip(manifest);
  atomic(here(archive),data);
  validate(release(),{zipFile:here(archive)});
  console.log('OK  '+manifest.length+' files · '+archive+' · sha256 '+hash(data));
}
if(main(import.meta.url))cli(build);
