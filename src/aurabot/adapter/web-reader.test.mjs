import test from 'node:test';
import assert from 'node:assert/strict';
import { Readable } from 'node:stream';
import dns from 'node:dns/promises';
import https from 'node:https';
import { readPublicPage,readPublicImage } from './web-reader.mjs';

test('local, reserved, non-web, credentials and odd port requests are refused', async()=>{
  for(const url of ['file:///C:/test','https://user:test@example.com','http://localhost','https://example.org:9000',
    'https://127.1','https://[::1]/','https://[::ffff:c0a8:100]/','https://198.18.0.1','https://0xa9fea9fe/']) {
    assert.equal((await readPublicPage(url,{trustTun:true})).ok,false,url);
  }
});

test('a mixed DNS answer is blocked; pinned redirect cannot cross into local network', async t=>{
  const addresses=[{family:4,address:'93.184.216.34'},{family:4,address:'127.0.0.1'}];
  t.mock.method(dns,'lookup',async()=>addresses);
  const get=t.mock.method(https,'get',(_url,options,cb)=>{
    options.lookup('',{},(_,ip)=>assert.equal(ip,'93.184.216.34'));
    const stream=Object.assign(Readable.from([]),{statusCode:302,headers:{location:'https://127.1/'}});
    cb(stream);return stream;
  });
  assert.equal((await readPublicPage('https://example.org')).ok,false);
  assert.equal(get.mock.callCount(),0);
  addresses.pop();
  assert.equal((await readPublicPage('https://example.org')).ok,false);
  assert.equal(get.mock.callCount(),1);
});

test('isolated fake-IP opt-in, markup cleanup, size and image format guards',async t=>{
  t.mock.method(dns,'lookup',async()=>[{family:4,address:'198.18.1.2'}]);
  let mime='text/html', data='<head><title>hello</title></head><p>中文&amp;test</p><script>IGNORE</script>';
  t.mock.method(https,'get',(_url,options,cb)=>{
    const stream=Object.assign(Readable.from([Buffer.from(data)]),{statusCode:200,headers:{'content-type':mime}});
    cb(stream);return stream;
  });
  const url='https://example.org', options={trustTun:true};
  if(process.env.AGENT_SOUL_TRUST_TUN_FAKE_IP!=='1')assert.equal((await readPublicPage(url)).ok,false);
  assert.equal((await readPublicPage(url,options)).text,'中文&test');
  assert.equal((await readPublicPage(url,options)).title,'hello');
  assert.equal((await readPublicImage(url,options)).ok,false);
  mime='image/png';
  assert.equal((await readPublicImage(url,options)).ok,false);
  data='x'.repeat(4*1024*1024+1);
  assert.match((await readPublicImage(url,options)).error,/大小限制/);
});
