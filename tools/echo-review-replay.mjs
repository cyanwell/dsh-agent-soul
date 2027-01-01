#!/usr/bin/env node
// Input is a consented, deidentified outcome file, never an auto-discovered library.
import {readFileSync} from 'node:fs';
import {auditOpportunities} from '../src/memory/research/echo-shadow.mjs';

if(process.argv.length!==3){
  console.error('Usage: node tools/echo-review-replay.mjs observations.json');
  process.exitCode=2;
}else{
  console.log(JSON.stringify(auditOpportunities(JSON.parse(readFileSync(process.argv[2],'utf8'))),null,2));
}
