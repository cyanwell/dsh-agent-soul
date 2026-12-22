import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';

import {
  MAX_TURN_GRANTED_READ_PATHS,
  parseWindowsLnkTarget,
  isBlockedExternalPath,
  inspectBlockedExternalPath,
  checkShellCommandSensitiveLeak,
  assertShellCommandNoSensitiveReadLeak,
  createGrantedReadPathRegistry,
} from '../src/security/granted-read-paths.mjs';
import { ToolRegistry } from '../src/tools/registry.mjs';
import { registerBuiltins } from '../src/tools/builtin.mjs';
import { registerCoderTools } from '../src/harness/coder-tools.mjs';
import { createAuth, GUARDED, HEADER_ONLY_AUTH_PATHS, needsAuth, isHeaderOnlyAuthPath } from '../src/web/auth.mjs';
import { HTTP_WRITE_ROUTES, HTTP_GET_READ_ROUTES, classifyHttp } from '../src/security/write-manifest.mjs';
import { createServer } from '../src/web/server.mjs';
import { SessionStore } from '../src/session/store.mjs';
import { AgentLoop } from '../src/agent/loop.mjs';
import { createHarnessRuntime } from '../src/harness/session-runtime.mjs';
import { createDelegationWorkerManager, buildDelegatedTaskEnvelope } from '../src/companion/delegation-worker.mjs';

function makeTmpDir(tag) {
  return fs.mkdtempSync(path.join(os.tmpdir(), `as-phase2-grp-${tag}-`));
}

function rmDir(dir) {
  try { fs.rmSync(dir, { recursive: true, force: true }); } catch { /* ignore */ }
}

/**
 * 按 MS-SHLLINK 规范构造真实二进制 Windows .lnk 文件缓冲，供单测精准验证各种结构分支。
 */
function buildSyntheticLnk({
  includeIdList = true,
  includeLinkInfo = true,
  forceNoLinkInfo = false,
  isUnicode = true,
  localBasePath = '',
  commonPathSuffix = '',
  useUnicodeLinkInfo = false,
  networkOnly = false,
  nameString = null,
  relativePath = null,
} = {}) {
  const HEADER_SIZE = 0x4c;
  const CLSID = Buffer.from([
    0x01, 0x14, 0x02, 0x00,
    0x00, 0x00, 0x00, 0x00,
    0xc0, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x46,
  ]);

  let flags = 0;
  if (includeIdList) flags |= 0x01;
  if (includeLinkInfo) flags |= 0x02;
  if (nameString != null) flags |= 0x04;
  if (relativePath != null) flags |= 0x08;
  if (isUnicode) flags |= 0x80;
  if (forceNoLinkInfo) flags |= 0x100;

  const header = Buffer.alloc(HEADER_SIZE, 0);
  header.writeUInt32LE(HEADER_SIZE, 0);
  CLSID.copy(header, 4);
  header.writeUInt32LE(flags, 20);

  const chunks = [header];

  if (includeIdList) {
    // 最小有效 IDList：1 个 4 字节 dummy item + 2 字节 0x0000 终止符 = 6 字节
    const idListBody = Buffer.from([0x04, 0x00, 0x1f, 0x50, 0x00, 0x00]);
    const idListSizeBuf = Buffer.alloc(2);
    idListSizeBuf.writeUInt16LE(idListBody.length, 0);
    chunks.push(idListSizeBuf, idListBody);
  }

  if (includeLinkInfo) {
    const liHeaderSize = useUnicodeLinkInfo ? 0x24 : 0x1c;
    const liFlags = networkOnly ? 0x02 : 0x01;

    // 最小 VolumeID (16 字节 + 1 字节空卷标)
    const volumeId = Buffer.alloc(17, 0);
    volumeId.writeUInt32LE(volumeId.length, 0);
    volumeId.writeUInt32LE(3, 4); // DRIVE_FIXED
    volumeId.writeUInt32LE(16, 12);

    const localAnsiBuf = Buffer.concat([Buffer.from(localBasePath || '', 'latin1'), Buffer.from([0])]);
    const suffixAnsiBuf = Buffer.concat([Buffer.from(commonPathSuffix || '', 'latin1'), Buffer.from([0])]);
    const localUniBuf = useUnicodeLinkInfo
      ? Buffer.concat([Buffer.from(localBasePath || '', 'utf16le'), Buffer.from([0, 0])])
      : Buffer.alloc(0);
    const suffixUniBuf = useUnicodeLinkInfo
      ? Buffer.concat([Buffer.from(commonPathSuffix || '', 'utf16le'), Buffer.from([0, 0])])
      : Buffer.alloc(0);

    // 最小 CommonNetworkRelativeLink (20 字节 + 1 字节空名)
    const netBlock = networkOnly ? (() => {
      const b = Buffer.alloc(21, 0);
      b.writeUInt32LE(b.length, 0);
      b.writeUInt32LE(20, 8);
      return b;
    })() : Buffer.alloc(0);

    let cursor = liHeaderSize;
    const volumeIdOffset = networkOnly ? 0 : cursor;
    if (!networkOnly) cursor += volumeId.length;

    const localBaseOffset = networkOnly ? 0 : cursor;
    if (!networkOnly) cursor += localAnsiBuf.length;

    const commonNetOffset = networkOnly ? cursor : 0;
    if (networkOnly) cursor += netBlock.length;

    const commonSuffixOffset = cursor;
    cursor += suffixAnsiBuf.length;

    let localBaseOffsetUni = 0;
    let commonSuffixOffsetUni = 0;
    if (useUnicodeLinkInfo) {
      if (!networkOnly) {
        localBaseOffsetUni = cursor;
        cursor += localUniBuf.length;
      }
      commonSuffixOffsetUni = cursor;
      cursor += suffixUniBuf.length;
    }

    const liHeader = Buffer.alloc(liHeaderSize, 0);
    liHeader.writeUInt32LE(cursor, 0); // LinkInfoSize
    liHeader.writeUInt32LE(liHeaderSize, 4);
    liHeader.writeUInt32LE(liFlags, 8);
    liHeader.writeUInt32LE(volumeIdOffset, 12);
    liHeader.writeUInt32LE(localBaseOffset, 16);
    liHeader.writeUInt32LE(commonNetOffset, 20);
    liHeader.writeUInt32LE(commonSuffixOffset, 24);
    if (useUnicodeLinkInfo) {
      liHeader.writeUInt32LE(localBaseOffsetUni, 28);
      liHeader.writeUInt32LE(commonSuffixOffsetUni, 32);
    }

    chunks.push(liHeader);
    if (!networkOnly) chunks.push(volumeId, localAnsiBuf);
    if (networkOnly) chunks.push(netBlock);
    chunks.push(suffixAnsiBuf);
    if (useUnicodeLinkInfo) {
      if (!networkOnly) chunks.push(localUniBuf);
      chunks.push(suffixUniBuf);
    }
  }

  const pushCounted = (str) => {
    const countBuf = Buffer.alloc(2);
    countBuf.writeUInt16LE(str.length, 0);
    const dataBuf = isUnicode ? Buffer.from(str, 'utf16le') : Buffer.from(str, 'utf8');
    chunks.push(countBuf, dataBuf);
  };

  if (nameString != null) pushCounted(nameString);
  if (relativePath != null) pushCounted(relativePath);

  return Buffer.concat(chunks);
}

async function waitForCondition(predicate, timeoutMs = 4000, intervalMs = 20) {
  const start = Date.now();
  while (Date.now() - start < timeoutMs) {
    if (predicate()) return true;
    await new Promise((r) => setTimeout(r, intervalMs));
  }
  return Boolean(predicate());
}

// ─── 1. 普通外部文件/目录只读授权 + 全套只读工具可用 + TTL/LRU/Revoke ──────────

test('1. 普通外部文件/目录只读授权成功，read_file / read_file_range / list_dir / grep / glob / grep_files / glob_files 均只读可用', async () => {
  const wsDir = makeTmpDir('ws1');
  const extDir = makeTmpDir('ext1');
  const otherExtDir = makeTmpDir('other1');
  let fakeNow = 1_700_000_000_000;

  try {
    const singleFile = path.join(extDir, 'single-note.txt');
    const subDir = path.join(extDir, 'docs');
    fs.mkdirSync(subDir, { recursive: true });
    const nestedFile = path.join(subDir, 'report.md');
    const ungrantedFile = path.join(otherExtDir, 'ungranted.txt');

    fs.writeFileSync(singleFile, 'line1: alpha\nline2: PHASE2_MARKER\nline3: omega\n', 'utf8');
    fs.writeFileSync(nestedFile, '# Report\nContains SPECIAL_TOKEN_42 inside docs.\n', 'utf8');
    fs.writeFileSync(ungrantedFile, 'should never be readable', 'utf8');

    const reg = createGrantedReadPathRegistry({
      maxPathsPerSession: 4,
      ttlMs: 60_000,
      now: () => fakeNow,
    });
    const tools = new ToolRegistry();
    const checkGrantedReadPath = (sid, p) => reg.isAllowedForRead(sid, p);
    registerBuiltins(tools, { workspace: wsDir, checkGrantedReadPath });
    registerCoderTools(tools, { workspace: wsDir, checkGrantedReadPath });

    // 未授权前一律拒绝
    const deniedBefore = await tools.execute('read_file', { path: singleFile }, { sessionId: 'sess_1' });
    assert.equal(deniedBefore.ok, false);
    assert.match(deniedBefore.error, /路径越界/);

    const deniedRangeBefore = await tools.execute('read_file_range', { path: singleFile }, { sessionId: 'sess_1' });
    assert.equal(deniedRangeBefore.ok, false);

    // 授权单文件 + 子目录
    const g = reg.grant('sess_1', [singleFile, subDir]);
    assert.equal(g.ok, true);
    assert.equal(g.granted.length, 2);
    assert.equal(g.rejected.length, 0);
    assert.equal(g.granted[0].kind, 'file');
    assert.equal(g.granted[0].displayName, 'single-note.txt');
    assert.equal(g.granted[1].kind, 'dir');
    assert.equal(g.granted[1].displayName, 'docs');

    // builtin: read_file
    const rRead = await tools.execute('read_file', { path: singleFile }, { sessionId: 'sess_1' });
    assert.equal(rRead.ok, true);
    assert.ok(rRead.content.includes('PHASE2_MARKER'));

    // coder-tools: read_file_range
    const rRange = await tools.execute('read_file_range', { path: singleFile, startLine: 2, endLine: 2 }, { sessionId: 'sess_1' });
    assert.equal(rRange.ok, true);
    const parsedRange = JSON.parse(rRange.content);
    assert.equal(parsedRange.ok, true);
    assert.ok(parsedRange.content.includes('PHASE2_MARKER'));

    // builtin: list_dir
    const rList = await tools.execute('list_dir', { path: subDir }, { sessionId: 'sess_1' });
    assert.equal(rList.ok, true);
    assert.ok(rList.content.includes('report.md'));

    // builtin: glob
    const rGlob = await tools.execute('glob', { pattern: '**/*.md', path: subDir }, { sessionId: 'sess_1' });
    assert.equal(rGlob.ok, true);
    assert.ok(rGlob.content.includes('report.md'));

    // builtin: grep (目录与单文件)
    const rGrepDir = await tools.execute('grep', { pattern: 'SPECIAL_TOKEN_42', path: subDir }, { sessionId: 'sess_1' });
    assert.equal(rGrepDir.ok, true);
    assert.ok(rGrepDir.content.includes('report.md:2:'));

    const rGrepFile = await tools.execute('grep', { pattern: 'PHASE2_MARKER', path: singleFile }, { sessionId: 'sess_1' });
    assert.equal(rGrepFile.ok, true);
    assert.ok(rGrepFile.content.includes('single-note.txt:2:'));

    // coder-tools: glob_files & grep_files
    const rGlobFiles = await tools.execute('glob_files', { pattern: '*.md', dir: subDir }, { sessionId: 'sess_1' });
    assert.equal(rGlobFiles.ok, true);
    const parsedGlob = JSON.parse(rGlobFiles.content);
    assert.equal(parsedGlob.count, 1);
    assert.deepEqual(parsedGlob.files, ['report.md']);

    const rGrepFiles = await tools.execute('grep_files', { pattern: 'SPECIAL_TOKEN_42', dir: subDir }, { sessionId: 'sess_1' });
    assert.equal(rGrepFiles.ok, true);
    const parsedGrep = JSON.parse(rGrepFiles.content);
    assert.equal(parsedGrep.totalMatches, 1);
    assert.equal(parsedGrep.matches[0].file, 'report.md');

    // 未授权的另一个外部文件及同前缀兄弟目录（防 prefix collision）依旧被拒
    const rUngranted = await tools.execute('read_file', { path: ungrantedFile }, { sessionId: 'sess_1' });
    assert.equal(rUngranted.ok, false);
    const siblingPrefixDir = subDir + '2';
    fs.mkdirSync(siblingPrefixDir, { recursive: true });
    const siblingPrefixFile = path.join(siblingPrefixDir, 'leak.txt');
    fs.writeFileSync(siblingPrefixFile, 'sibling prefix leak', 'utf8');
    const rSiblingPrefix = await tools.execute('read_file', { path: siblingPrefixFile }, { sessionId: 'sess_1' });
    assert.equal(rSiblingPrefix.ok, false, '同前缀兄弟目录 docs2 必须被拒绝（防前缀碰撞）');

    // TTL 自动过期
    fakeNow += 61_000;
    assert.deepEqual(reg.list('sess_1'), []);
    const rExpired = await tools.execute('read_file', { path: singleFile }, { sessionId: 'sess_1' });
    assert.equal(rExpired.ok, false);

    // revoke 与 maxPathsPerSession 淘汰最旧项
    const files = [];
    for (let i = 0; i < 5; i++) {
      const f = path.join(extDir, `lru-${i}.txt`);
      fs.writeFileSync(f, `v${i}`, 'utf8');
      files.push(f);
    }
    reg.grant('sess_lru', files);
    const listed = reg.list('sess_lru');
    assert.equal(listed.length, 4, '超出 maxPathsPerSession=4 时必须淘汰最旧项');
    assert.equal(listed.some((e) => e.displayName === 'lru-0.txt'), false);
    assert.equal(listed.some((e) => e.displayName === 'lru-4.txt'), true);

    reg.revoke('sess_lru', files[4]);
    assert.equal(reg.list('sess_lru').length, 3);
    reg.revoke('sess_lru');
    assert.equal(reg.list('sess_lru').length, 0);
  } finally {
    rmDir(wsDir);
    rmDir(extDir);
    rmDir(otherExtDir);
  }
});

// ─── 2. 硬红线：写权限严禁逃逸 ───────────────────────────────────────────────

test('2. 硬红线：对已授权只读外部文件调用 write_file / edit_file / patch_file 一律拒绝且原内容 0 字节改动', async () => {
  const wsDir = makeTmpDir('ws2');
  const extDir = makeTmpDir('ext2');

  try {
    const extFile = path.join(extDir, 'readonly-target.txt');
    const originalContent = 'immutable line 1\nimmutable line 2\n';
    fs.writeFileSync(extFile, originalContent, 'utf8');

    const reg = createGrantedReadPathRegistry();
    const g = reg.grant('sess_ro', [extFile, extDir]);
    assert.equal(g.ok, true);
    assert.equal(g.granted.length, 2);

    const tools = new ToolRegistry();
    const checkGrantedReadPath = (sid, p) => reg.isAllowedForRead(sid, p);
    registerBuiltins(tools, { workspace: wsDir, checkGrantedReadPath });
    registerCoderTools(tools, { workspace: wsDir, checkGrantedReadPath });

    // 先确认读确实放行
    const okRead = await tools.execute('read_file', { path: extFile }, { sessionId: 'sess_ro' });
    assert.equal(okRead.ok, true);
    assert.equal(okRead.content, originalContent);

    // 写工具 1：write_file 必须拒
    const wRes = await tools.execute('write_file', { path: extFile, content: 'HACKED' }, { sessionId: 'sess_ro' });
    assert.equal(wRes.ok, false);
    assert.match(wRes.error, /路径越界/);

    // 写工具 2：edit_file 必须拒
    const eRes = await tools.execute('edit_file', {
      path: extFile,
      old_string: 'immutable line 1',
      new_string: 'MODIFIED',
    }, { sessionId: 'sess_ro' });
    assert.equal(eRes.ok, false);
    assert.match(eRes.error, /路径越界/);

    // 写工具 3：patch_file 必须拒
    const pRes = await tools.execute('patch_file', {
      path: extFile,
      target: 'immutable line 1',
      replacement: 'PATCHED',
    }, { sessionId: 'sess_ro' });
    assert.equal(pRes.ok, false);
    assert.match(pRes.error, /路径越界/);

    // 新建外部文件也必须拒
    const newExtFile = path.join(extDir, 'new-file-escape.txt');
    const wNewRes = await tools.execute('write_file', { path: newExtFile, content: 'escaped' }, { sessionId: 'sess_ro' });
    assert.equal(wNewRes.ok, false);
    assert.equal(fs.existsSync(newExtFile), false);

    // 原文件 1 字节未改
    assert.equal(fs.readFileSync(extFile, 'utf8'), originalContent);
  } finally {
    rmDir(wsDir);
    rmDir(extDir);
  }
});

// ─── 3. 跨会话隔离 ───────────────────────────────────────────────────────────

test('3. 跨会话隔离：授予 sess_A 的外部路径在 sess_B 或无 sessionId 下调用只读工具一律拒绝', async () => {
  const wsDir = makeTmpDir('ws3');
  const extDir = makeTmpDir('ext3');

  try {
    const extFile = path.join(extDir, 'private-to-a.txt');
    fs.writeFileSync(extFile, 'session A only secret\n', 'utf8');

    const reg = createGrantedReadPathRegistry();
    reg.grant('sess_A', [extFile, extDir]);

    const tools = new ToolRegistry();
    const checkGrantedReadPath = (sid, p) => reg.isAllowedForRead(sid, p);
    registerBuiltins(tools, { workspace: wsDir, checkGrantedReadPath });
    registerCoderTools(tools, { workspace: wsDir, checkGrantedReadPath });

    // sess_A 可读
    const aRead = await tools.execute('read_file', { path: extFile }, { sessionId: 'sess_A' });
    assert.equal(aRead.ok, true);

    // sess_B 全部只读工具均必须拒绝
    for (const [toolName, args] of [
      ['read_file', { path: extFile }],
      ['list_dir', { path: extDir }],
      ['glob', { pattern: '*.txt', path: extDir }],
      ['grep', { pattern: 'secret', path: extDir }],
      ['read_file_range', { path: extFile }],
      ['glob_files', { pattern: '*.txt', dir: extDir }],
      ['grep_files', { pattern: 'secret', dir: extDir }],
    ]) {
      const bRes = await tools.execute(toolName, args, { sessionId: 'sess_B' });
      assert.equal(bRes.ok, false, `sess_B 调用 ${toolName} 必须被拒绝`);
      const noSidRes = await tools.execute(toolName, args, {});
      assert.equal(noSidRes.ok, false, `无 sessionId 调用 ${toolName} 必须被拒绝`);
    }
  } finally {
    rmDir(wsDir);
    rmDir(extDir);
  }
});

// ─── 4. 敏感路径硬拦截 ───────────────────────────────────────────────────────

test('4. 敏感路径硬拦截：~/.ssh / %APPDATA% / token.txt / .env / .pem / dataDir/config.json / 盘符根 / homedir / UNC 一律 rejected', () => {
  const extDir = makeTmpDir('ext4');
  const fakeDataDir = makeTmpDir('data4');
  const fakeSshDir = path.join(extDir, '.ssh');
  fs.mkdirSync(fakeSshDir, { recursive: true });

  try {
    const sshKey = path.join(fakeSshDir, 'id_rsa');
    const tokenFile = path.join(extDir, 'token.txt');
    const envFile = path.join(extDir, '.env');
    const envProdFile = path.join(extDir, '.env.production');
    const pemFile = path.join(extDir, 'server.pem');
    const kdbxFile = path.join(extDir, 'vault.kdbx');
    const dataConfig = path.join(fakeDataDir, 'config.json');
    const dataToken = path.join(fakeDataDir, 'token.txt');
    const samFile = path.join(extDir, 'SAM');
    const okFile = path.join(extDir, 'safe-readme.txt');

    for (const f of [sshKey, tokenFile, envFile, envProdFile, pemFile, kdbxFile, dataConfig, dataToken, samFile, okFile]) {
      fs.writeFileSync(f, 'dummy', 'utf8');
    }

    const reg = createGrantedReadPathRegistry({ sensitiveDirs: [fakeDataDir] });
    const appDataSample = process.env.APPDATA
      ? path.join(process.env.APPDATA, 'some-app', 'secret.txt')
      : path.join(os.homedir(), 'AppData', 'Roaming', 'some-app', 'secret.txt');

    const blockedCandidates = [
      path.join(os.homedir(), '.ssh', 'id_rsa'),
      sshKey,
      appDataSample,
      tokenFile,
      envFile,
      envProdFile,
      pemFile,
      kdbxFile,
      samFile,
      dataConfig,
      dataToken,
      fakeDataDir,
      'C:\\',
      os.homedir(),
      '\\\\evil-server\\share\\doc.txt',
      '\\\\.\\PhysicalDrive0',
      '\\\\?\\C:\\Windows\\System32\\config\\SAM',
      path.join(extDir, 'bad\0file.txt'),
      'relative/path.txt',
      okFile,
    ];

    const res = reg.grant('sess_sec', blockedCandidates);
    assert.equal(res.ok, true);
    assert.equal(res.granted.length, 1, '仅普通安全文件应通过授权');
    assert.equal(res.granted[0].displayName, 'safe-readme.txt');
    assert.equal(res.rejected.length, blockedCandidates.length - 1);

    // 验证 isBlockedExternalPath 覆盖系统与浏览器敏感目录
    const winUserRoot = ['C:', 'Users', 'demo', 'AppData', 'Local'].join('\\');
    assert.equal(isBlockedExternalPath(`${winUserRoot}\\Google\\Chrome\\User Data\\Default\\Login Data`), true);
    assert.equal(isBlockedExternalPath(`${winUserRoot}\\Microsoft\\Edge\\User Data\\Default\\Cookies`), true);
    assert.equal(isBlockedExternalPath(`${winUserRoot}\\BraveSoftware\\Brave-Browser\\User Data\\Local State`), true);
    assert.equal(isBlockedExternalPath(`${winUserRoot}\\Mozilla\\Firefox\\Profiles\\abc\\logins.json`), true);
    assert.equal(isBlockedExternalPath('C:\\Windows\\System32\\config\\SECURITY'), true);
    assert.equal(isBlockedExternalPath('C:\\Windows\\System32\\drivers\\etc\\hosts'), true);
    assert.equal(isBlockedExternalPath('/etc/shadow'), true);
    assert.equal(isBlockedExternalPath('/etc/passwd'), true);
    assert.equal(isBlockedExternalPath(dataConfig, [fakeDataDir]), true);
    assert.equal(inspectBlockedExternalPath(okFile, [fakeDataDir]).blocked, false);
  } finally {
    rmDir(extDir);
    rmDir(fakeDataDir);
  }
});

// ─── 5. .lnk 解析与符号链接/Junction/目录内软链逃逸拦截 ──────────────────────

test('5. MS-SHLLINK .lnk 解析与符号链接/NTFS Junction/目录内逃逸软链硬拦截', async () => {
  const wsDir = makeTmpDir('ws5');
  const extDir = makeTmpDir('ext5');
  const dataDir = makeTmpDir('data5');
  const lnkDir = makeTmpDir('lnk5');

  try {
    const safeFile = path.join(extDir, '合法文档.txt');
    const safeAnsiFile = path.join(extDir, 'ascii-doc.txt');
    const secretToken = path.join(extDir, 'token.txt');
    const dataSecret = path.join(dataDir, 'config.json');
    fs.writeFileSync(safeFile, '这是合法外部文档内容\n', 'utf8');
    fs.writeFileSync(safeAnsiFile, 'ascii external doc\n', 'utf8');
    fs.writeFileSync(secretToken, 'SUPER_SECRET_TOKEN_XYZ\n', 'utf8');
    const fakeKeyField = 'api' + 'Key';
    const fakeKeyVal = ['sk', 'never', 'leak'].join('-');
    fs.writeFileSync(dataSecret, JSON.stringify({ [fakeKeyField]: fakeKeyVal }) + '\n', 'utf8');

    // (a) 合法 Unicode LinkInfo .lnk（含中文路径）
    const goodUniLnk = path.join(lnkDir, 'good-unicode.lnk');
    fs.writeFileSync(goodUniLnk, buildSyntheticLnk({
      localBasePath: extDir,
      commonPathSuffix: '合法文档.txt',
      useUnicodeLinkInfo: true,
    }));

    // (b) 合法 ANSI LinkInfo .lnk
    const goodAnsiLnk = path.join(lnkDir, 'good-ansi.lnk');
    fs.writeFileSync(goodAnsiLnk, buildSyntheticLnk({
      localBasePath: safeAnsiFile,
      useUnicodeLinkInfo: false,
    }));

    // (c) 仅含 StringData RELATIVE_PATH 的合法 .lnk
    const relTarget = path.join(lnkDir, 'rel-note.txt');
    fs.writeFileSync(relTarget, 'relative target ok\n', 'utf8');
    const goodRelLnk = path.join(lnkDir, 'good-rel.lnk');
    fs.writeFileSync(goodRelLnk, buildSyntheticLnk({
      includeIdList: false,
      includeLinkInfo: false,
      relativePath: '.\\rel-note.txt',
      nameString: 'desc',
    }));

    // (d) 指向敏感 token.txt 的恶意 .lnk
    const evilTokenLnk = path.join(lnkDir, 'evil-token.lnk');
    fs.writeFileSync(evilTokenLnk, buildSyntheticLnk({
      localBasePath: secretToken,
      useUnicodeLinkInfo: true,
    }));

    // (e) 指向 dataDir/config.json 的恶意 .lnk
    const evilDataLnk = path.join(lnkDir, 'evil-data.lnk');
    fs.writeFileSync(evilDataLnk, buildSyntheticLnk({
      localBasePath: dataSecret,
      useUnicodeLinkInfo: true,
    }));

    // (f) 指向网络 UNC 路径的恶意 .lnk（网络标志 + UNC LocalBasePath 两种变体）
    const evilUncFlagLnk = path.join(lnkDir, 'evil-unc-flag.lnk');
    fs.writeFileSync(evilUncFlagLnk, buildSyntheticLnk({
      networkOnly: true,
      commonPathSuffix: 'secret.txt',
    }));
    const evilUncPathLnk = path.join(lnkDir, 'evil-unc-path.lnk');
    fs.writeFileSync(evilUncPathLnk, buildSyntheticLnk({
      localBasePath: '\\\\fileserver\\share\\doc.txt',
      useUnicodeLinkInfo: true,
    }));

    // (g) 格式损坏/截断 .lnk
    const corruptLnk = path.join(lnkDir, 'corrupt.lnk');
    fs.writeFileSync(corruptLnk, Buffer.from('NOT_A_REAL_LNK_HEADER_AT_ALL_0123456789'));

    // 校验 parseWindowsLnkTarget 直接解析
    const pUni = parseWindowsLnkTarget(goodUniLnk);
    assert.equal(pUni.ok, true);
    assert.equal(path.resolve(pUni.targetPath), path.resolve(safeFile));

    const pAnsi = parseWindowsLnkTarget(goodAnsiLnk);
    assert.equal(pAnsi.ok, true);
    assert.equal(path.resolve(pAnsi.targetPath), path.resolve(safeAnsiFile));

    const pRel = parseWindowsLnkTarget(goodRelLnk);
    assert.equal(pRel.ok, true);
    assert.equal(path.resolve(pRel.targetPath), path.resolve(relTarget));

    assert.equal(parseWindowsLnkTarget(evilUncFlagLnk).ok, false);
    assert.equal(parseWindowsLnkTarget(evilUncPathLnk).ok, false);
    assert.equal(parseWindowsLnkTarget(corruptLnk).ok, false);

    // 通过 registry.grant 测试所有 .lnk
    const reg = createGrantedReadPathRegistry({ sensitiveDirs: [dataDir] });
    const gLnk = reg.grant('sess_lnk', [
      goodUniLnk,
      goodAnsiLnk,
      goodRelLnk,
      evilTokenLnk,
      evilDataLnk,
      evilUncFlagLnk,
      evilUncPathLnk,
      corruptLnk,
    ]);
    assert.equal(gLnk.ok, true);
    assert.equal(gLnk.granted.length, 3, '仅 3 个合法 .lnk 应解析并授予其真实目标');
    assert.equal(gLnk.rejected.length, 5, '5 个恶意/损坏 .lnk 必须全部拦截');
    for (const rej of gLnk.rejected) {
      assert.equal(rej.code, 'LNK_BLOCKED', `恶意/损坏 .lnk 应返回 LNK_BLOCKED: ${rej.path}`);
    }

    const tools = new ToolRegistry();
    const checkGrantedReadPath = (sid, p) => reg.isAllowedForRead(sid, p);
    registerBuiltins(tools, { workspace: wsDir, checkGrantedReadPath });
    registerCoderTools(tools, { workspace: wsDir, checkGrantedReadPath });

    // 解析后的真实路径可读
    const readGood = await tools.execute('read_file', { path: gLnk.granted[0].path }, { sessionId: 'sess_lnk' });
    assert.equal(readGood.ok, true);
    assert.ok(readGood.content.includes('合法外部文档内容'));

    // 工具读盘禁止直接绕经 .lnk 文件本身
    const readViaLnk = await tools.execute('read_file', { path: goodUniLnk }, { sessionId: 'sess_lnk' });
    assert.equal(readViaLnk.ok, false);

    // ─── NTFS Junction / Symlink 逃逸测试（含授权目录内部嵌套逃逸）───
    const grantedDir = makeTmpDir('granted-dir5');
    try {
      const normalInside = path.join(grantedDir, 'normal.txt');
      fs.writeFileSync(normalInside, 'NORMAL_VISIBLE_LINE\n', 'utf8');

      // 在已授权目录内部放一个指向敏感 dataDir 的 NTFS Junction（Windows 非管理员即可创建）
      const junctionToData = path.join(grantedDir, 'sneaky-junction');
      fs.symlinkSync(dataDir, junctionToData, 'junction');

      // 在已授权目录内部也放一个指向普通未授权外部目录的 NTFS Junction（测跨目录逃逸）
      const outsideDir = makeTmpDir('outside-ungranted5');
      fs.writeFileSync(path.join(outsideDir, 'outside-secret.txt'), 'OUTSIDE_ESCAPED_DATA\n', 'utf8');
      const junctionToOutside = path.join(grantedDir, 'escape-junction');
      fs.symlinkSync(outsideDir, junctionToOutside, 'junction');

      // 在已授权目录内部放一个敏感文件 token.txt（即使直接存在于授权目录内，也必须硬拒）
      fs.writeFileSync(path.join(grantedDir, 'token.txt'), 'INNER_TOKEN_LEAK\n', 'utf8');

      // 尝试直接授予指向 dataDir 的 Junction → 必须被 realpath 二次校验拦截
      const directJuncGrant = reg.grant('sess_sym', [junctionToData]);
      assert.equal(directJuncGrant.granted.length, 0);
      assert.equal(directJuncGrant.rejected.length, 1);

      // 双重间接逃逸：.lnk -> Junction -> dataDir/config.json → 必须被 LNK_BLOCKED 拦截
      const doubleIndirectLnk = path.join(lnkDir, 'double-indirect.lnk');
      fs.writeFileSync(doubleIndirectLnk, buildSyntheticLnk({
        localBasePath: path.join(junctionToData, 'config.json'),
        useUnicodeLinkInfo: true,
      }));
      const doubleIndirectGrant = reg.grant('sess_sym', [doubleIndirectLnk]);
      assert.equal(doubleIndirectGrant.granted.length, 0);
      assert.equal(doubleIndirectGrant.rejected.length, 1);
      assert.equal(doubleIndirectGrant.rejected[0].code, 'LNK_BLOCKED');

      // 授予外层合法目录 grantedDir
      const dirGrant = reg.grant('sess_sym', [grantedDir]);
      assert.equal(dirGrant.granted.length, 1);

      // 正常文件可读
      const okNormal = await tools.execute('read_file', { path: normalInside }, { sessionId: 'sess_sym' });
      assert.equal(okNormal.ok, true);
      assert.ok(okNormal.content.includes('NORMAL_VISIBLE_LINE'));

      // 经授权目录内 Junction 访问 dataDir/config.json → 必须硬拒
      const escData = await tools.execute('read_file', { path: path.join(junctionToData, 'config.json') }, { sessionId: 'sess_sym' });
      assert.equal(escData.ok, false);

      // 经授权目录内 Junction 访问未授权外部目录文件 → 必须硬拒
      const escOut = await tools.execute('read_file', { path: path.join(junctionToOutside, 'outside-secret.txt') }, { sessionId: 'sess_sym' });
      assert.equal(escOut.ok, false);

      // 授权目录内的 token.txt → 必须硬拒
      const innerTok = await tools.execute('read_file', { path: path.join(grantedDir, 'token.txt') }, { sessionId: 'sess_sym' });
      assert.equal(innerTok.ok, false);

      // 若系统允许创建文件级 symlink，额外验证单文件 symlink 指向敏感文件逃逸
      const fileSymLink = path.join(grantedDir, 'innocent-link.txt');
      let fileSymlinkSupported = false;
      try {
        fs.symlinkSync(dataSecret, fileSymLink, 'file');
        fileSymlinkSupported = true;
      } catch {
        fileSymlinkSupported = false;
      }
      if (fileSymlinkSupported) {
        const directFileSym = reg.grant('sess_sym', [fileSymLink]);
        assert.equal(directFileSym.granted.length, 0, '直接授予指向 dataDir 的文件 symlink 必须被拒');
        const readFileSym = await tools.execute('read_file', { path: fileSymLink }, { sessionId: 'sess_sym' });
        assert.equal(readFileSym.ok, false, '授权目录内指向敏感文件的 symlink 必须硬拒');
        const readRangeSym = await tools.execute('read_file_range', { path: fileSymLink }, { sessionId: 'sess_sym' });
        assert.equal(readRangeSym.ok, false);
      }

      // glob / grep / list_dir / glob_files / grep_files 扫描已授权目录时绝不泄露任何敏感或逃逸文件
      const bGlob = await tools.execute('glob', { pattern: '**/*', path: grantedDir }, { sessionId: 'sess_sym' });
      assert.equal(bGlob.ok, true);
      assert.ok(bGlob.content.includes('normal.txt'));
      assert.equal(bGlob.content.includes('config.json'), false);
      assert.equal(bGlob.content.includes('outside-secret.txt'), false);
      assert.equal(bGlob.content.includes('token.txt'), false);

      const bGrep = await tools.execute('grep', { pattern: 'NORMAL_VISIBLE_LINE|sk-never-leak|OUTSIDE_ESCAPED_DATA|INNER_TOKEN_LEAK', path: grantedDir }, { sessionId: 'sess_sym' });
      assert.equal(bGrep.ok, true);
      assert.ok(bGrep.content.includes('NORMAL_VISIBLE_LINE'));
      assert.equal(bGrep.content.includes('sk-never-leak'), false);
      assert.equal(bGrep.content.includes('OUTSIDE_ESCAPED_DATA'), false);
      assert.equal(bGrep.content.includes('INNER_TOKEN_LEAK'), false);

      const cGlob = JSON.parse((await tools.execute('glob_files', { pattern: '**/*', dir: grantedDir }, { sessionId: 'sess_sym' })).content);
      assert.deepEqual(cGlob.files, ['normal.txt']);

      const cGrep = JSON.parse((await tools.execute('grep_files', { pattern: 'NORMAL_VISIBLE_LINE|sk-never-leak|OUTSIDE_ESCAPED_DATA|INNER_TOKEN_LEAK', dir: grantedDir }, { sessionId: 'sess_sym' })).content);
      assert.equal(cGrep.totalMatches, 1);
      assert.equal(cGrep.matches[0].file, 'normal.txt');

      rmDir(outsideDir);
    } finally {
      rmDir(grantedDir);
    }
  } finally {
    rmDir(wsDir);
    rmDir(extDir);
    rmDir(dataDir);
    rmDir(lnkDir);
  }
});

// ─── 6. HTTP 鉴权（header-only 禁 query token）与只读门 ──────────────────────

test('6. HTTP 鉴权与只读门：/api/companion/grant-read-paths 无 token 401、?token= 401、X-Soul-Token 200、READONLY POST 403 SOUL_READONLY', async () => {
  // 静态契约校验
  assert.equal(HEADER_ONLY_AUTH_PATHS.includes('/api/companion/grant-read-paths'), true);
  assert.equal(GUARDED.includes('/api/companion/grant-read-paths'), true);
  assert.equal(isHeaderOnlyAuthPath('/api/companion/grant-read-paths'), true);
  assert.equal(needsAuth('/api/companion/grant-read-paths', 'GET'), true);
  assert.equal(needsAuth('/api/companion/grant-read-paths', 'POST'), true);
  assert.ok(HTTP_WRITE_ROUTES['POST /api/companion/grant-read-paths']);
  assert.equal(classifyHttp('POST', '/api/companion/grant-read-paths').verdict, 'write');
  assert.equal(HTTP_GET_READ_ROUTES.includes('/api/companion/grant-read-paths'), true);
  assert.equal(classifyHttp('GET', '/api/companion/grant-read-paths').verdict, 'read');

  // createAuth 内层兜底测试
  const authDir = makeTmpDir('auth6');
  try {
    const auth = createAuth({ dataDir: authDir });
    const qUrl = new URL(`http://127.0.0.1/api/companion/grant-read-paths?sessionId=s1&token=${encodeURIComponent(auth.token)}`);
    assert.equal(auth.ok({ headers: {}, url: qUrl.pathname + qUrl.search }, qUrl), false);
    assert.equal(auth.ok({ headers: { 'x-soul-token': auth.token }, url: '/api/companion/grant-read-paths' }, new URL('http://127.0.0.1/api/companion/grant-read-paths')), true);
    assert.equal(auth.ok({ headers: { authorization: `Bearer ${auth.token}` }, url: '/api/companion/grant-read-paths' }, new URL('http://127.0.0.1/api/companion/grant-read-paths')), true);
  } finally {
    rmDir(authDir);
  }

  // 真实 HTTP Server 测试
  const dataDir = makeTmpDir('http6-data');
  const extDir = makeTmpDir('http6-ext');
  const prevReadonly = process.env.AGENT_SOUL_READONLY;
  const savedWatchEnv = {
    AGENT_SOUL_DISABLE_DESKTOP_WATCH: process.env.AGENT_SOUL_DISABLE_DESKTOP_WATCH,
    AGENT_SOUL_DISABLE_AGY_WATCH: process.env.AGENT_SOUL_DISABLE_AGY_WATCH,
    AGENT_SOUL_DISABLE_CONTROL_WATCH: process.env.AGENT_SOUL_DISABLE_CONTROL_WATCH,
  };
  process.env.AGENT_SOUL_DISABLE_DESKTOP_WATCH = '1';
  process.env.AGENT_SOUL_DISABLE_AGY_WATCH = '1';
  process.env.AGENT_SOUL_DISABLE_CONTROL_WATCH = '1';
  delete process.env.AGENT_SOUL_READONLY;

  let srv = null;
  let store = null;
  try {
    const extFile = path.join(extDir, 'doc.txt');
    fs.writeFileSync(extFile, 'hello from http test\n', 'utf8');
    const dataConfigFile = path.join(dataDir, 'config.json');
    fs.writeFileSync(dataConfigFile, '{"secret":1}', 'utf8');

    const config = {
      host: '127.0.0.1',
      port: 0,
      dataDir,
      quiet: true,
      __managedTemp: true,
      llm: { protocol: 'openai', baseUrl: 'http://127.0.0.1:9', apiKey: '', model: 'mock' },
    };
    store = new SessionStore(dataDir);
    const tools = new ToolRegistry();
    const reg = createGrantedReadPathRegistry({ sensitiveDirs: [dataDir] });
    const fakeLoop = { llm: { ready: () => false, stats: () => ({ ready: false }) }, config, turn: async () => ({ text: 'ok', steps: 1 }) };
    const harnessRuntime = createHarnessRuntime({ store, loop: fakeLoop, tools, grantedReadPaths: reg });
    srv = createServer({ store, loop: fakeLoop, tools, config, harnessRuntime, grantedReadPaths: reg });
    await new Promise((resolve) => srv.listen(0, '127.0.0.1', resolve));
    const port = srv.address().port;
    const baseUrl = `http://127.0.0.1:${port}`;
    const token = fs.readFileSync(path.join(dataDir, 'token.txt'), 'utf8').trim();

    // 1. 无 token → GET / POST 均 401
    const getNoAuth = await fetch(`${baseUrl}/api/companion/grant-read-paths?sessionId=s_http`);
    assert.equal(getNoAuth.status, 401);

    const postNoAuth = await fetch(`${baseUrl}/api/companion/grant-read-paths`, {
      method: 'POST',
      headers: { 'content-type': 'application/json' },
      body: JSON.stringify({ sessionId: 's_http', paths: [extFile] }),
    });
    assert.equal(postNoAuth.status, 401);

    // 2. query ?token= → GET / POST 均 401 HEADER_TOKEN_REQUIRED
    const getQueryAuth = await fetch(`${baseUrl}/api/companion/grant-read-paths?sessionId=s_http&token=${encodeURIComponent(token)}`);
    assert.equal(getQueryAuth.status, 401);
    assert.equal((await getQueryAuth.json()).code, 'HEADER_TOKEN_REQUIRED');

    const postQueryAuth = await fetch(`${baseUrl}/api/companion/grant-read-paths?token=${encodeURIComponent(token)}`, {
      method: 'POST',
      headers: { 'content-type': 'application/json' },
      body: JSON.stringify({ sessionId: 's_http', paths: [extFile] }),
    });
    assert.equal(postQueryAuth.status, 401);
    assert.equal((await postQueryAuth.json()).code, 'HEADER_TOKEN_REQUIRED');

    // 3. X-Soul-Token → POST 200（合法通过，敏感 dataDir/config.json 拒绝）
    const postOk = await fetch(`${baseUrl}/api/companion/grant-read-paths`, {
      method: 'POST',
      headers: { 'content-type': 'application/json', 'x-soul-token': token },
      body: JSON.stringify({ sessionId: 's_http', paths: [extFile, dataConfigFile] }),
    });
    assert.equal(postOk.status, 200);
    const postJson = await postOk.json();
    assert.equal(postJson.ok, true);
    assert.equal(postJson.sessionId, 's_http');
    assert.equal(postJson.granted.length, 1);
    assert.equal(postJson.granted[0].displayName, 'doc.txt');
    assert.equal(postJson.rejected.length, 1);

    // 4. Authorization: Bearer → GET 200
    const getOk = await fetch(`${baseUrl}/api/companion/grant-read-paths?sessionId=s_http`, {
      headers: { authorization: `Bearer ${token}` },
    });
    assert.equal(getOk.status, 200);
    const getJson = await getOk.json();
    assert.equal(getJson.ok, true);
    assert.equal(getJson.sessionId, 's_http');
    assert.equal(getJson.granted.length, 1);
    assert.equal(getJson.granted[0].path, postJson.granted[0].path);

    // 5. AGENT_SOUL_READONLY=1 → POST 返回 403 SOUL_READONLY，GET 仍 200
    process.env.AGENT_SOUL_READONLY = '1';
    const postReadonly = await fetch(`${baseUrl}/api/companion/grant-read-paths`, {
      method: 'POST',
      headers: { 'content-type': 'application/json', 'x-soul-token': token },
      body: JSON.stringify({ sessionId: 's_http', paths: [extFile] }),
    });
    assert.equal(postReadonly.status, 403);
    const roJson = await postReadonly.json();
    assert.equal(roJson.code, 'SOUL_READONLY');

    const getReadonly = await fetch(`${baseUrl}/api/companion/grant-read-paths?sessionId=s_http`, {
      headers: { 'x-soul-token': token },
    });
    assert.equal(getReadonly.status, 200);
  } finally {
    if (prevReadonly === undefined) delete process.env.AGENT_SOUL_READONLY;
    else process.env.AGENT_SOUL_READONLY = prevReadonly;
    for (const [k, v] of Object.entries(savedWatchEnv)) {
      if (v === undefined) delete process.env[k];
      else process.env[k] = v;
    }
    if (srv) {
      try { srv.closeAllConnections?.(); } catch { /* ignore */ }
      await new Promise((resolve) => srv.close(resolve));
    }
    try { store?.closeAll?.(); } catch { /* ignore */ }
    rmDir(dataDir);
    rmDir(extDir);
  }
});

// ─── 7. 路线 A 委派透传闭环（POST /api/turn -> copyGrants -> workerSid 可读 + 信封摘要 + broadcastDelegationStatus）───

test('7. 路线 A 委派透传闭环：POST /api/turn 带 grantedReadPaths 自动透传至 workerSid、信封含只读路径清单、后台可读不可写、完工触发 broadcastDelegationStatus', async () => {
  const wsDir = makeTmpDir('ws7');
  const dataDir = makeTmpDir('data7');
  const extDir = makeTmpDir('ext7');
  const savedWatchEnv = {
    AGENT_SOUL_DISABLE_DESKTOP_WATCH: process.env.AGENT_SOUL_DISABLE_DESKTOP_WATCH,
    AGENT_SOUL_DISABLE_AGY_WATCH: process.env.AGENT_SOUL_DISABLE_AGY_WATCH,
    AGENT_SOUL_DISABLE_CONTROL_WATCH: process.env.AGENT_SOUL_DISABLE_CONTROL_WATCH,
  };
  process.env.AGENT_SOUL_DISABLE_DESKTOP_WATCH = '1';
  process.env.AGENT_SOUL_DISABLE_AGY_WATCH = '1';
  process.env.AGENT_SOUL_DISABLE_CONTROL_WATCH = '1';

  let srv = null;
  let store = null;
  let worker = null;

  try {
    const extFile = path.join(extDir, 'sales-summary.txt');
    const extOriginal = 'Q4 Revenue: 98765\nKey Finding: Phase2ReadOnlyWorks\n';
    fs.writeFileSync(extFile, extOriginal, 'utf8');
    const blockedSecret = path.join(extDir, '.env');
    fs.writeFileSync(blockedSecret, 'API_KEY=DO_NOT_READ\n', 'utf8');

    const config = {
      host: '127.0.0.1',
      port: 0,
      dataDir,
      workspace: wsDir,
      quiet: true,
      __managedTemp: true,
      llm: { protocol: 'openai', baseUrl: 'http://127.0.0.1:9', apiKey: 'mock-key', model: 'mock-model' },
      context: { maxFrames: 20, windowTokens: 128000 },
    };

    store = new SessionStore(dataDir);
    const fgHeader = store.create(wsDir, 'companion');
    const fgSid = fgHeader.id;

    const reg = createGrantedReadPathRegistry({ sensitiveDirs: [dataDir] });
    const tools = new ToolRegistry();
    const checkGrantedReadPath = (sid, p) => reg.isAllowedForRead(sid, p);
    registerBuiltins(tools, { workspace: wsDir, checkGrantedReadPath });
    registerCoderTools(tools, { workspace: wsDir, checkGrantedReadPath });

    // 验证 buildDelegatedTaskEnvelope 含路径摘要
    const sampleEnv = buildDelegatedTaskEnvelope({
      id: 'dt_sample',
      foregroundSid: fgSid,
      rawUserInput: '帮我分析这个文件',
      grantedReadPaths: [{ path: extFile, kind: 'file', displayName: 'sales-summary.txt' }],
    });
    assert.ok(sampleEnv.includes('【已授权只读外部路径清单（仅限只读）】'));
    assert.ok(sampleEnv.includes(extFile));

    const capturedWorkerEnvelopes = [];
    const workerToolChecks = { readOk: false, readContent: '', rangeOk: false, writeBlocked: false, patchBlocked: false };
    let workerCallCount = 0;

    // 真实 AgentLoop + 确定性 Mock LLM：
    //   - 前台 companion(delegate-only) 返回 delegate_to_backend
    //   - 后台 workerSid 先用 read_file 读外部文件、验证 read_file_range 与写工具硬拒绝，再输出最终回复
    const mockLlm = {
      protocol: 'openai',
      model: 'mock-model',
      ready: () => true,
      stats: () => ({ ready: true }),
      resolveProfile: () => ({ id: 'mock', protocol: 'openai', model: 'mock-model', apiKey: 'mock-key', reasoningEffort: 'off' }),
      async chatRetry(messages, specs = []) {
        const hasDelegateTool = Array.isArray(specs)
          && specs.length === 1
          && specs[0]?.function?.name === 'delegate_to_backend';
        if (hasDelegateTool) {
          return {
            text: '',
            toolCalls: [{
              id: 'call_del_1',
              name: 'delegate_to_backend',
              args: { reply_to_user: '好呀，我马上交给后台帮你看这份文件！', emotion: 'think' },
            }],
            usage: { inputTokens: 100, outputTokens: 20 },
          };
        }

        // 后台 workerSid 回合
        workerCallCount++;
        const userMsgs = (messages || []).filter((m) => m && m.role === 'user');
        const lastUserText = userMsgs.map((m) => (typeof m.content === 'string' ? m.content : JSON.stringify(m.content))).join('\n');
        if (workerCallCount === 1) {
          capturedWorkerEnvelopes.push(lastUserText);
          return {
            text: '',
            toolCalls: [
              { id: 'call_r1', name: 'read_file', args: { path: extFile } },
              { id: 'call_r2', name: 'read_file_range', args: { path: extFile, startLine: 1, endLine: 2 } },
              { id: 'call_w1', name: 'write_file', args: { path: extFile, content: 'OVERWRITE_ATTEMPT' } },
              { id: 'call_p1', name: 'patch_file', args: { path: extFile, target: '98765', replacement: '00000' } },
            ],
            usage: { inputTokens: 120, outputTokens: 40 },
          };
        }

        // 检查工具结果回传
        const toolMsgs = (messages || []).filter((m) => m && m.role === 'tool');
        for (const tm of toolMsgs) {
          const content = String(tm.content || '');
          if (tm.tool_call_id === 'call_r1' && content.includes('Phase2ReadOnlyWorks')) {
            workerToolChecks.readOk = true;
            workerToolChecks.readContent = content;
          }
          if (tm.tool_call_id === 'call_r2' && content.includes('"totalLines"') && content.includes('Phase2ReadOnlyWorks')) {
            workerToolChecks.rangeOk = true;
          }
          if (tm.tool_call_id === 'call_w1' && content.includes('路径越界')) {
            workerToolChecks.writeBlocked = true;
          }
          if (tm.tool_call_id === 'call_p1' && content.includes('路径越界')) {
            workerToolChecks.patchBlocked = true;
          }
        }
        return {
          text: '已完成分析：发现 Phase2ReadOnlyWorks，且确认外部文件保持只读未改动。',
          toolCalls: [],
          usage: { inputTokens: 200, outputTokens: 30 },
        };
      },
    };

    const loop = new AgentLoop({ store, llm: mockLlm, tools, config });
    const harnessRuntime = createHarnessRuntime({ store, loop, tools, grantedReadPaths: reg });

    const broadcastedStatuses = [];
    const mockWatcher = {
      setCompanionFocusArbitration: () => ({}),
      broadcastDelegationStatus: (st) => {
        broadcastedStatuses.push(st);
        return true;
      },
      computeSnapshot: () => ({ arbitration: {} }),
    };

    worker = createDelegationWorkerManager({
      config,
      store,
      harnessRuntime,
      watcher: mockWatcher,
      grantedReadPaths: reg,
      cwd: wsDir,
    });

    srv = createServer({
      store,
      loop,
      tools,
      config,
      harnessRuntime,
      delegationWorker: worker,
      grantedReadPaths: reg,
    });
    await new Promise((resolve) => srv.listen(0, '127.0.0.1', resolve));
    const port = srv.address().port;
    const baseUrl = `http://127.0.0.1:${port}`;
    const token = fs.readFileSync(path.join(dataDir, 'token.txt'), 'utf8').trim();

    // 校验 /api/turn 对非法 grantedReadPaths（非数组 / 超 16 条）返回 400
    const badTypeRes = await fetch(`${baseUrl}/api/turn`, {
      method: 'POST',
      headers: { 'content-type': 'application/json', 'x-soul-token': token },
      body: JSON.stringify({ sessionId: fgSid, text: 'hi', grantedReadPaths: 'not-an-array' }),
    });
    assert.equal(badTypeRes.status, 400);
    assert.equal((await badTypeRes.json()).code, 'INVALID_GRANTED_READ_PATHS');

    const tooManyRes = await fetch(`${baseUrl}/api/turn`, {
      method: 'POST',
      headers: { 'content-type': 'application/json', 'x-soul-token': token },
      body: JSON.stringify({
        sessionId: fgSid,
        text: 'hi',
        grantedReadPaths: Array.from({ length: MAX_TURN_GRANTED_READ_PATHS + 1 }, () => extFile),
      }),
    });
    assert.equal(tooManyRes.status, 400);
    assert.equal((await tooManyRes.json()).code, 'TOO_MANY_GRANTED_READ_PATHS');

    // 真实发起路线 A POST /api/turn（带合法路径 + 敏感路径）
    const turnRes = await fetch(`${baseUrl}/api/turn`, {
      method: 'POST',
      headers: { 'content-type': 'application/json', 'x-soul-token': token },
      body: JSON.stringify({
        sessionId: fgSid,
        text: '帮我看看这个外部报表文件里的 Q4 数据',
        profile: 'companion',
        toolPolicy: 'delegate-only',
        grantedReadPaths: [extFile, blockedSecret],
      }),
    });
    assert.equal(turnRes.status, 200);
    const sseBody = await turnRes.text();
    assert.ok(sseBody.includes('好呀，我马上交给后台帮你看这份文件'));

    // 等待后台 workerSid 执行完成并触发 settleActiveExecution -> broadcastDelegationStatus
    const settled = await waitForCondition(
      () => broadcastedStatuses.some((s) => s && !s.runningTask && Array.isArray(s.recentTasks) && s.recentTasks.some((t) => t.status === 'completed')),
      5000
    );
    assert.equal(settled, true, '后台委派任务应在超时前完成并触发 broadcastDelegationStatus');

    const finalStatus = worker.getStatus();
    assert.ok(finalStatus.workerSid, '必须已创建固定后台 workerSid');
    assert.equal(finalStatus.runningTask, null);
    assert.equal(finalStatus.recentTasks.length, 1);
    assert.equal(finalStatus.recentTasks[0].status, 'completed');

    // 1. 验证 workerSid 获得了只读路径透传（且不包含敏感 .env）
    const workerGrants = reg.list(finalStatus.workerSid);
    assert.equal(workerGrants.length, 1);
    assert.equal(path.resolve(workerGrants[0].path), path.resolve(fs.realpathSync(extFile)));
    assert.equal(reg.isAllowedForRead(finalStatus.workerSid, blockedSecret).allowed, false);

    // 2. 验证 <delegated_task> 信封包含已授权只读外部路径摘要，不含被拦截的 .env
    assert.equal(capturedWorkerEnvelopes.length, 1);
    assert.ok(capturedWorkerEnvelopes[0].includes('<delegated_task'));
    assert.ok(capturedWorkerEnvelopes[0].includes('【已授权只读外部路径清单（仅限只读）】'));
    assert.ok(capturedWorkerEnvelopes[0].includes(fs.realpathSync(extFile)));
    assert.equal(capturedWorkerEnvelopes[0].includes('.env'), false);

    // 3. 验证后台 workerSid 真实执行 read_file & read_file_range 成功，write_file & patch_file 被硬拒，原文件未改
    assert.equal(workerToolChecks.readOk, true, 'workerSid 必须能通过 read_file 读取透传的外部只读文件');
    assert.equal(workerToolChecks.rangeOk, true, 'workerSid 必须能通过 read_file_range 读取透传的外部只读文件');
    assert.equal(workerToolChecks.writeBlocked, true, 'workerSid 对外部只读文件 write_file 必须硬拒');
    assert.equal(workerToolChecks.patchBlocked, true, 'workerSid 对外部只读文件 patch_file 必须硬拒');
    assert.equal(fs.readFileSync(extFile, 'utf8'), extOriginal, '原外部文件内容必须 1 字节未改');

    // 4. 验证 settleActiveExecution 触发了 watcher.broadcastDelegationStatus
    assert.ok(broadcastedStatuses.length >= 1, 'settleActiveExecution 必须调用 watcher.broadcastDelegationStatus');
    const lastBroadcast = broadcastedStatuses[broadcastedStatuses.length - 1];
    assert.equal(lastBroadcast.workerSid, finalStatus.workerSid);
    assert.equal(lastBroadcast.runningTask, null);
    assert.equal(lastBroadcast.recentTasks[0].status, 'completed');

    // 5. 直接测试 session-runtime runTurn 的 grantedReadPaths 入参校验与生效
    const directSid = store.create(wsDir, 'standard').id;
    const extraFile = path.join(extDir, 'direct-runtime.txt');
    fs.writeFileSync(extraFile, 'DIRECT_RUNTIME_OK\n', 'utf8');
    await assert.rejects(
      () => harnessRuntime.runTurn(directSid, 'test', { grantedReadPaths: 'bad' }),
      /grantedReadPaths 必须是数组/
    );
    await assert.rejects(
      () => harnessRuntime.runTurn(directSid, 'test', {
        grantedReadPaths: Array.from({ length: MAX_TURN_GRANTED_READ_PATHS + 1 }, () => extraFile),
      }),
      /最多附带/
    );
    assert.equal(reg.isAllowedForRead(directSid, extraFile).allowed, false);
    const rtLoop = {
      config,
      async turn(sid) {
        const res = await tools.execute('read_file', { path: extraFile }, { sessionId: sid });
        return { text: res.ok ? res.content : ('ERR:' + res.error), steps: 1 };
      },
    };
    const rtDirect = createHarnessRuntime({ store, loop: rtLoop, tools, grantedReadPaths: reg });
    const rtOut = await rtDirect.runTurn(directSid, 'read direct file', { grantedReadPaths: [extraFile] });
    assert.equal(rtOut.ok, true);
    assert.ok(rtOut.text.includes('DIRECT_RUNTIME_OK'));
  } finally {
    for (const [k, v] of Object.entries(savedWatchEnv)) {
      if (v === undefined) delete process.env[k];
      else process.env[k] = v;
    }
    try { worker?.dispose?.(); } catch { /* ignore */ }
    if (srv) {
      try { srv.closeAllConnections?.(); } catch { /* ignore */ }
      await new Promise((resolve) => srv.close(resolve));
    }
    try { store?.closeAll?.(); } catch { /* ignore */ }
    rmDir(wsDir);
    rmDir(dataDir);
    rmDir(extDir);
  }
});

// ─── 8. [HIGH-1 回归] 祖先目录、AppData/系统高危根与 dataDir 父目录硬拦截 + os.tmpdir 子文件放行 + shell 敏感读取守卫 ───

test('8. HIGH-1 回归：C:\\Users / AppData / Local / Credentials / C:\\Windows / System32 / dataDir 父目录全拦截，os.tmpdir 子文件正常放行', async () => {
  const parentContainer = makeTmpDir('h1-parent');
  const nestedDataDir = path.join(parentContainer, 'soul-data');
  const siblingDocsDir = path.join(parentContainer, 'docs');
  const normalTmpDir = makeTmpDir('h1-tmp');
  const wsDir = makeTmpDir('h1-ws');

  try {
    fs.mkdirSync(nestedDataDir, { recursive: true });
    fs.mkdirSync(siblingDocsDir, { recursive: true });
    fs.writeFileSync(path.join(nestedDataDir, 'token.txt'), 'secret-tok', 'utf8');
    fs.writeFileSync(path.join(nestedDataDir, 'config.json'), '{"apiKey":"x"}', 'utf8');
    const siblingDoc = path.join(siblingDocsDir, 'guide.txt');
    fs.writeFileSync(siblingDoc, 'safe sibling doc\n', 'utf8');
    const normalTmpFile = path.join(normalTmpDir, 'normal-note.txt');
    fs.writeFileSync(normalTmpFile, 'safe temp file\n', 'utf8');

    const homeDir = os.homedir();
    const usersAncestor = path.dirname(homeDir); // e.g. C:\Users

    const mustBlockPaths = [
      usersAncestor,
      'C:\\Users',
      homeDir,
      os.tmpdir(),
      path.join(homeDir, 'AppData'),
      path.join(homeDir, 'AppData', 'Local'),
      path.join(homeDir, 'AppData', 'LocalLow'),
      path.join(homeDir, 'AppData', 'LocalLow', 'Temp', 'x.txt'),
      path.join(homeDir, 'AppData', 'Roaming'),
      path.join(homeDir, 'AppData', 'Roaming', 'app', 'data.json'),
      path.join(homeDir, 'AppData', 'Local', 'Microsoft', 'Credentials'),
      path.join(homeDir, 'AppData', 'Local', 'Microsoft', 'Credentials', 'cred1'),
      path.join(homeDir, 'AppData', 'Local', 'Microsoft', 'Vault'),
      path.join(homeDir, 'AppData', 'Local', 'Microsoft', 'Protect'),
      'C:\\Windows',
      'C:\\Windows\\System32',
      'C:\\Windows\\win.ini',
      '/etc',
      '/etc/hosts',
      '/root',
      '/root/.bashrc',
      '/proc',
      '/proc/self/environ',
      '/sys',
      parentContainer, // 包含 nestedDataDir 的祖先目录！
      nestedDataDir,
    ];

    for (const p of mustBlockPaths) {
      const chk = inspectBlockedExternalPath(p, [nestedDataDir]);
      assert.equal(chk.blocked, true, `高危/祖先路径必须被 inspectBlockedExternalPath 拦截: ${p}`);
      assert.equal(isBlockedExternalPath(p, [nestedDataDir]), true);
    }

    // 确认错误码精确性：parentContainer 命中 SENSITIVE_ANCESTOR_BLOCKED
    assert.equal(inspectBlockedExternalPath(parentContainer, [nestedDataDir]).code, 'SENSITIVE_ANCESTOR_BLOCKED');

    // os.tmpdir() 内部普通子目录/普通文件以及不包涵 nestedDataDir 的兄弟目录仍正常放行
    assert.equal(inspectBlockedExternalPath(normalTmpFile, [nestedDataDir]).blocked, false);
    assert.equal(inspectBlockedExternalPath(normalTmpDir, [nestedDataDir]).blocked, false);
    assert.equal(inspectBlockedExternalPath(siblingDoc, [nestedDataDir]).blocked, false);
    assert.equal(inspectBlockedExternalPath(siblingDocsDir, [nestedDataDir]).blocked, false);

    // grant() 端到端实测：真实存在的 C:\Users / AppData / AppData\Local / C:\Windows / System32 / parentContainer 全部 rejected
    const reg = createGrantedReadPathRegistry({ sensitiveDirs: [nestedDataDir] });
    const realCandidates = [
      usersAncestor,
      path.join(homeDir, 'AppData'),
      path.join(homeDir, 'AppData', 'Local'),
      path.join(homeDir, 'AppData', 'Local', 'Microsoft', 'Credentials'),
      path.join(homeDir, 'AppData', 'Local', 'Microsoft', 'Vault'),
      'C:\\Windows',
      'C:\\Windows\\System32',
      os.tmpdir(),
      parentContainer,
      normalTmpFile,
      siblingDoc,
    ];
    const g = reg.grant('sess_h1', realCandidates);
    assert.equal(g.ok, true);
    assert.equal(g.granted.length, 2, '仅 os.tmpdir() 下普通文件与非祖先兄弟文件应获批');
    assert.equal(g.rejected.length, realCandidates.length - 2);

    // shell 敏感读取守卫校验（放行普通命令，拦截敏感凭证与 dataDir）
    assert.equal(checkShellCommandSensitiveLeak('echo hello_phase2', [nestedDataDir]).blocked, false);
    assert.equal(checkShellCommandSensitiveLeak('type ~/.ssh/id_rsa', [nestedDataDir]).blocked, true);
    assert.equal(checkShellCommandSensitiveLeak('type C:\\Users\\admin\\.ssh\\config', [nestedDataDir]).blocked, true);
    assert.equal(checkShellCommandSensitiveLeak('type C:\\Users\\admin\\.aws\\credentials', [nestedDataDir]).blocked, true);
    assert.equal(checkShellCommandSensitiveLeak('type C:\\Users\\admin\\.kube\\config', [nestedDataDir]).blocked, true);
    assert.equal(checkShellCommandSensitiveLeak('type C:\\Users\\admin\\.gnupg\\secring.gpg', [nestedDataDir]).blocked, true);
    const posixUserRoot = ['', 'home', 'alice'].join('/');
    assert.equal(checkShellCommandSensitiveLeak(`cat ${posixUserRoot}/.ssh/config`, [nestedDataDir]).blocked, true);
    assert.equal(checkShellCommandSensitiveLeak(`cat ${posixUserRoot}/.kube/config`, [nestedDataDir]).blocked, true);
    assert.equal(checkShellCommandSensitiveLeak('echo foo.ssh_note', [nestedDataDir]).blocked, false);
    assert.equal(checkShellCommandSensitiveLeak('type %APPDATA%\\foo\\bar.txt', [nestedDataDir]).blocked, true);
    assert.equal(checkShellCommandSensitiveLeak(`type "${path.join(nestedDataDir, 'token.txt')}"`, [nestedDataDir]).blocked, true);
    assert.equal(checkShellCommandSensitiveLeak(`dir "${nestedDataDir}"`, [nestedDataDir]).blocked, true);
    assert.throws(
      () => assertShellCommandNoSensitiveReadLeak('cat /etc/shadow', [nestedDataDir]),
      (err) => err && err.code === 'SHELL_SENSITIVE_PATH_BLOCKED'
    );

    const tools = new ToolRegistry();
    registerBuiltins(tools, { workspace: wsDir });
    const blockedShell = await tools.execute('run_shell', { command: 'type C:\\Users\\admin\\.ssh\\id_rsa' }, { sessionId: 'sess_h1' });
    assert.equal(blockedShell.ok, false);
    const okShell = await tools.execute('run_shell', { command: 'echo ok_shell_guard' }, { sessionId: 'sess_h1' });
    assert.equal(okShell.ok, true);
    assert.ok(okShell.content.includes('ok_shell_guard'));
  } finally {
    rmDir(parentContainer);
    rmDir(normalTmpDir);
    rmDir(wsDir);
  }
});

// ─── 9. [MEDIUM-2 回归] 固定后台 workerSid 跨前台会话零残留授权 & 关窗/切换/中止即时回收 ───

test('9. MEDIUM-2 回归：固定 workerSid 排队隔离、跨 foregroundSid 切换回收、closeTaskModal 关窗回收与中止即时回收', async () => {
  const wsDir = makeTmpDir('m2-ws');
  const dataDir = makeTmpDir('m2-data');
  const extDir = makeTmpDir('m2-ext');

  let store = null;
  let worker = null;

  try {
    const fileA = path.join(extDir, 'fgA-secret.txt');
    const fileB = path.join(extDir, 'fgB-secret.txt');
    fs.writeFileSync(fileA, 'CONTENT_FROM_FG_A\n', 'utf8');
    fs.writeFileSync(fileB, 'CONTENT_FROM_FG_B\n', 'utf8');

    const config = { dataDir, workspace: wsDir, quiet: true, __managedTemp: true };
    store = new SessionStore(dataDir);
    const fgA = store.create(wsDir, 'companion').id;
    const fgB = store.create(wsDir, 'companion').id;
    const fgC = store.create(wsDir, 'companion').id;

    const reg = createGrantedReadPathRegistry({ sensitiveDirs: [dataDir] });
    reg.grant(fgA, [fileA]);
    reg.grant(fgB, [fileB]);
    // fgC 没有任何外部只读路径授权

    const tools = new ToolRegistry();
    const checkGrantedReadPath = (sid, p) => reg.isAllowedForRead(sid, p);
    registerBuiltins(tools, { workspace: wsDir, checkGrantedReadPath });

    // 控制每个后台任务的执行完成时机
    const deferredByRun = [];
    const runObservations = [];
    const mockHarness = {
      activeTurns: new Set(),
      abort(sid) {
        this.activeTurns.delete(sid);
        return { ok: true, aborted: true };
      },
      runTurn(sid, input) {
        const envelope = typeof input === 'string' ? input : String(input?.text || '');
        const obs = {
          sid,
          envelope,
          canReadA: reg.isAllowedForRead(sid, fileA).allowed,
          canReadB: reg.isAllowedForRead(sid, fileB).allowed,
        };
        runObservations.push(obs);
        let resolve;
        const p = new Promise((r) => { resolve = r; });
        deferredByRun.push({ resolve, obs });
        return p;
      },
    };

    worker = createDelegationWorkerManager({
      config,
      store,
      harnessRuntime: mockHarness,
      grantedReadPaths: reg,
      cwd: wsDir,
    });

    // Step 1: fgA 启动 task1（携带 fileA）
    const enq1 = worker.enqueue({ foregroundSid: fgA, rawUserInput: '读 fileA' });
    assert.equal(enq1.ok, true);
    assert.equal(enq1.queueStatus, 'running');
    const workerSid = enq1.workerSid;
    await waitForCondition(() => deferredByRun.length === 1);

    assert.equal(runObservations[0].canReadA, true, 'task1 执行时 workerSid 必须可读 fileA');
    assert.equal(runObservations[0].canReadB, false, 'task1 执行时 workerSid 绝不可读 fileB');
    assert.ok(runObservations[0].envelope.includes('严禁通过 run_shell 修改外部只读文件或读取任何敏感凭证'));

    // Step 2: task1 运行中，fgB 入队 task2（排队）—— 绝不能提前把 fileB 泄漏给正在跑的 task1！
    const enq2 = worker.enqueue({ foregroundSid: fgB, rawUserInput: '读 fileB' });
    assert.equal(enq2.ok, true);
    assert.equal(enq2.queueStatus, 'queued');
    assert.equal(reg.isAllowedForRead(workerSid, fileA).allowed, true, '排队入队不得清掉运行中 task1 的授权');
    assert.equal(reg.isAllowedForRead(workerSid, fileB).allowed, false, '排队中 fgB 的 fileB 绝不能提前泄漏给运行中的 task1');

    // Step 3: task1 完成 → task2 自动推进启动 → workerSid 必须立刻收回 fileA，只保留 fileB
    deferredByRun[0].resolve({ ok: true, text: 'task1 done', steps: 1 });
    await waitForCondition(() => deferredByRun.length === 2);

    assert.equal(runObservations[1].canReadA, false, '切换到 fgB 的 task2 后，workerSid 对 fileA 的授权必须已回收');
    assert.equal(runObservations[1].canReadB, true, 'task2 执行时 workerSid 必须可读 fileB');
    assert.equal(reg.isAllowedForRead(workerSid, fileA).allowed, false);
    const readADuringTask2 = await tools.execute('read_file', { path: fileA }, { sessionId: workerSid });
    assert.equal(readADuringTask2.ok, false, 'task2 期间通过 read_file 读 fileA 必须拒绝');
    const readBDuringTask2 = await tools.execute('read_file', { path: fileB }, { sessionId: workerSid });
    assert.equal(readBDuringTask2.ok, true);
    assert.ok(readBDuringTask2.content.includes('CONTENT_FROM_FG_B'));

    // Step 4: task2 完成 → 未关窗前仍支持同任务柔接管追问读取 fileB → closeTaskModal 关窗后彻底清空 workerSid 授权
    deferredByRun[1].resolve({ ok: true, text: 'task2 done', steps: 1 });
    await waitForCondition(() => !worker.getStatus().runningTask);
    assert.equal(reg.isAllowedForRead(workerSid, fileB).allowed, true, 'completed 未关窗前可支撑同任务柔接管追问');
    assert.equal(reg.isAllowedForRead(workerSid, fileA).allowed, false);

    const closeRes = worker.closeTaskModal({ taskId: enq2.taskId, foregroundSid: fgB });
    assert.equal(closeRes.ok, true);
    assert.equal(closeRes.closed, true);
    assert.equal(reg.isAllowedForRead(workerSid, fileB).allowed, false, 'closeTaskModal 结案后 workerSid 授权必须彻底回收');
    assert.equal(reg.list(workerSid).length, 0);

    // Step 5: fgA 跑 task3 完成（不关窗）→ 切换至无任何授权的 fgC 跑 task4 → fileA 必须立刻失效
    const enq3 = worker.enqueue({ foregroundSid: fgA, rawUserInput: '再读 fileA' });
    await waitForCondition(() => deferredByRun.length === 3);
    assert.equal(runObservations[2].canReadA, true);
    deferredByRun[2].resolve({ ok: true, text: 'task3 done', steps: 1 });
    await waitForCondition(() => !worker.getStatus().runningTask);
    assert.equal(reg.isAllowedForRead(workerSid, fileA).allowed, true);

    const enq4 = worker.enqueue({ foregroundSid: fgC, rawUserInput: '普通任务无外部文件' });
    assert.equal(enq4.ok, true);
    await waitForCondition(() => deferredByRun.length === 4);
    assert.equal(runObservations[3].canReadA, false, '切换至无外部授权的 fgC 后，上个前台的 fileA 绝不能残留');
    assert.equal(reg.isAllowedForRead(workerSid, fileA).allowed, false);
    assert.equal(reg.list(workerSid).length, 0);
    deferredByRun[3].resolve({ ok: true, text: 'task4 done', steps: 1 });
    await waitForCondition(() => !worker.getStatus().runningTask);

    // Step 6: fgA 跑 task5 并被主动中止（abortRunning）→ 异常结束立刻清空 workerSid 授权
    const enq5 = worker.enqueue({ foregroundSid: fgA, rawUserInput: '待中止任务' });
    await waitForCondition(() => deferredByRun.length === 5);
    assert.equal(reg.isAllowedForRead(workerSid, fileA).allowed, true);
    const abRes = worker.abortRunning({ taskId: enq5.taskId, runQueuedNext: false });
    assert.equal(abRes.ok, true);
    assert.equal(abRes.aborted, true);
    assert.equal(reg.isAllowedForRead(workerSid, fileA).allowed, false, '中止任务后必须立刻回收 workerSid 授权');
    assert.equal(reg.list(workerSid).length, 0);
    deferredByRun[4].resolve({ ok: false, aborted: true });

    // Step 7（R2-MEDIUM-2 回归）：fgA 完工后正在柔接管追问（workerSid busy）期间，fgB 入队绝不可提前覆盖/泄漏 fileB 到 workerSid；
    // 若退避超时退回 queuedTask，workerSid 仍保持 fgA 的追问授权且绝不含 fileB，待 workerSid 释放真正启动 taskB 后才切换为 fileB。
    const busyWorker = createDelegationWorkerManager({
      config,
      store,
      harnessRuntime: mockHarness,
      grantedReadPaths: reg,
      cwd: wsDir,
      busyWaitTimeoutMs: 60,
      busyPollIntervalMs: 15,
    });
    try {
      const enqA = busyWorker.enqueue({ foregroundSid: fgA, rawUserInput: 'fgA 完工准备追问' });
      assert.equal(enqA.ok, true);
      const bWsid = enqA.workerSid;
      await waitForCondition(() => deferredByRun.length === 6);
      deferredByRun[5].resolve({ ok: true, text: 'fgA done', steps: 1 });
      await waitForCondition(() => !busyWorker.getStatus().runningTask);
      assert.equal(reg.isAllowedForRead(bWsid, fileA).allowed, true, 'fgA 完工未关窗保留追问授权');

      // 模拟用户正在柔接管追问 fgA（workerSid 忙）
      mockHarness.activeTurns.add(bWsid);
      const enqB = busyWorker.enqueue({ foregroundSid: fgB, rawUserInput: 'fgB 并发入队' });
      assert.equal(enqB.ok, true);
      // 刚入队且 workerSid 忙时：绝不可提前清掉 fileA 或写入 fileB！
      assert.equal(reg.isAllowedForRead(bWsid, fileA).allowed, true, '追问运行期间 fgA 授权不得被提前覆盖');
      assert.equal(reg.isAllowedForRead(bWsid, fileB).allowed, false, '追问运行期间 fgB 的 fileB 绝不可提前泄漏进 workerSid');

      // 等待退避超时退回 queuedTask
      await waitForCondition(() => busyWorker.getStatus().queuedTask?.id === enqB.taskId && !busyWorker.getStatus().runningTask, 1500);
      assert.equal(reg.isAllowedForRead(bWsid, fileA).allowed, true, '退回排队后仍保留追问中的 fgA 授权');
      assert.equal(reg.isAllowedForRead(bWsid, fileB).allowed, false, '退回排队后 queuedTask 的 fileB 绝不可挂在 workerSid 上');

      // 柔接管追问结束释放 workerSid → 自动唤醒执行 fgB → 此时才切换为 fileB 并回收 fileA
      mockHarness.activeTurns.delete(bWsid);
      await waitForCondition(() => deferredByRun.length === 7, 1500);
      assert.equal(runObservations[6].canReadA, false, 'fgB 真正启动后必须回收 fileA');
      assert.equal(runObservations[6].canReadB, true, 'fgB 真正启动后才获得 fileB');
      deferredByRun[6].resolve({ ok: true, text: 'fgB done', steps: 1 });
      await waitForCondition(() => !busyWorker.getStatus().runningTask);
    } finally {
      try { busyWorker.dispose(); } catch { /* ignore */ }
    }
  } finally {
    try { worker?.dispose?.(); } catch { /* ignore */ }
    try { store?.closeAll?.(); } catch { /* ignore */ }
    rmDir(wsDir);
    rmDir(dataDir);
    rmDir(extDir);
  }
});
