import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { createRequire } from 'node:module';
import { Readable } from 'node:stream';

import { extractSubtaskLiveActivity, buildSubtaskReportMessage } from '../src/harness/subtask-comm.mjs';
import { resolveTargetModel, buildAurabotModelConfig, syncGlobalModel } from '../src/harness/global-model-sync.mjs';
import { createHarnessRuntime } from '../src/harness/session-runtime.mjs';
import { registerSoulToolsBridge, HARNESS_ORCHESTRATION_TOOL_NAMES } from '../src/harness/soul-tools-bridge.mjs';
import { handleHarnessApi } from '../src/harness/http.mjs';
import { SessionStore } from '../src/session/store.mjs';
import { FRAME } from '../src/session/frame.mjs';
import { openMetaStore } from '../src/db/store.mjs';
import { searchEcho } from '../src/db/echo.mjs';
import { buildSearchText } from '../src/db/search.mjs';

const require = createRequire(import.meta.url);
const REPO_ROOT = path.resolve(import.meta.dirname, '..');

function mkTmp(prefix) {
  return fs.mkdtempSync(path.join(os.tmpdir(), prefix));
}

function createMockReq({ method = 'POST', url = '/', headers = {}, body = null }) {
  const payload = body == null ? '' : JSON.stringify(body);
  const stream = Readable.from(payload ? [Buffer.from(payload, 'utf8')] : []);
  stream.method = method;
  stream.url = url;
  stream.headers = Object.fromEntries(Object.entries(headers).map(([k, v]) => [k.toLowerCase(), v]));
  stream.socket = { remoteAddress: '127.0.0.1' };
  return stream;
}

function createMockRes() {
  const chunks = [];
  return {
    statusCode: 200,
    headers: {},
    setHeader(k, v) { this.headers[k.toLowerCase()] = v; },
    writeHead(code, hdrs = {}) {
      this.statusCode = code;
      for (const [k, v] of Object.entries(hdrs)) this.headers[k.toLowerCase()] = v;
    },
    end(data) {
      if (data) chunks.push(Buffer.isBuffer(data) ? data : Buffer.from(String(data)));
    },
    json() {
      return JSON.parse(Buffer.concat(chunks).toString('utf8') || '{}');
    },
  };
}

// ── 1. aurabot/adapter/native-runtime.mjs sid hoist ──────────────────────────
test('native-runtime.mjs hoists const sid above outer try block', () => {
  const src = fs.readFileSync(path.join(REPO_ROOT, 'src/aurabot/adapter/native-runtime.mjs'), 'utf8');
  const sidDecl = '  const sid = sanitizeChatSessionId(chatKey);';
  const sidIdx = src.indexOf(sidDecl);
  assert.ok(sidIdx > 0, 'const sid = sanitizeChatSessionId(chatKey) must exist at function top level');
  assert.equal(src.split('const sid = sanitizeChatSessionId(chatKey);').length - 1, 1, 'no duplicate sid declaration');
  const outerTryIdx = src.indexOf('\n  try {', sidIdx);
  assert.ok(outerTryIdx > sidIdx, 'outer try block must follow top-level const sid declaration');
  const between = src.slice(sidIdx, outerTryIdx);
  assert.ok(!/\btry\s*\{/.test(between), 'no try block should start before the outer try block after sid');
});

// ── 2. db/echo.mjs mixed bigram FTS prefilter & rank order ───────────────────
test('db/echo.mjs uses fts-prefilter for mixed CJK+ASCII terms and rank ordering', () => {
  const dir = mkTmp('as-echo-');
  const store = openMetaStore({ path: path.join(dir, 'meta.sqlite'), migrateOnOpen: true });
  const db = store.db;
  try {
    const sha = 'a'.repeat(64);
    db.prepare(`
      INSERT INTO echo_index_sources (
        echo_source_id, source_path, source_version, namespace, generation, state,
        cursor_seq, cursor_json, words_count, summaries_count, src_seq_count,
        source_sha256, source_bytes, built_at, imported_at, importer
      ) VALUES ('src1', 'D:/tmp/echo.jsonl', 'v1', 'v4log', 1, 'committed', 2, '{}', 2, 0, 0, ?, 100, '2026-12-25T00:00:00Z', '2026-12-25T00:00:00Z', 'test')
    `).run(sha);

    const rows = [
      { ord: 0, seq: 1, text: '你好世界 AgentSoul 测试记录' },
      { ord: 1, seq: 2, text: '你好世界 OtherTool 记录' },
    ];
    for (const r of rows) {
      const info = db.prepare(`
        INSERT INTO echo_words (
          echo_source_id, word_ord, src_line, t, session, seq, role, kind, len, truncated, text, content_hash, content_class
        ) VALUES ('src1', ?, ?, '2026-12-25T00:00:00Z', 's1', ?, 'assistant', 'message', ?, 0, ?, ?, 'dialogue')
      `).run(r.ord, r.ord + 1, r.seq, r.text.length, r.text, sha);
      const built = buildSearchText(r.text);
      db.prepare(`
        INSERT INTO echo_words_fts (rowid, search_text, raw_text, echo_source_id, word_ord, session, seq)
        VALUES (?, ?, ?, 'src1', ?, 's1', ?)
      `).run(info.lastInsertRowid, built.searchText, r.text, r.ord, r.seq);
    }

    // Verify mixed CJK + ASCII triggers fts-prefilter with zero false positives/negatives
    const mixedRes = searchEcho(db, { terms: ['你好世界 AgentSoul'], surface: 'words', limit: 10 });
    assert.equal(mixedRes.words.scanPath, 'fts-prefilter');
    assert.equal(mixedRes.words.results.length, 1);
    assert.equal(mixedRes.words.results[0].seq, 1);

    // Verify pure CJK uses bigram-fts
    const cjkRes = searchEcho(db, { terms: ['你好世界'], surface: 'words', limit: 10 });
    assert.equal(cjkRes.words.scanPath, 'bigram-fts');
    assert.equal(cjkRes.words.results.length, 2);

    // Verify pure ASCII uses raw-scan
    const asciiRes = searchEcho(db, { terms: ['OtherTool'], surface: 'words', limit: 10 });
    assert.equal(asciiRes.words.scanPath, 'raw-scan');
    assert.equal(asciiRes.words.results.length, 1);
    assert.equal(asciiRes.words.results[0].seq, 2);

    // Verify SQL uses rank rather than bm25() in main ftsSql/ftsOrder
    const echoSrc = fs.readFileSync(path.join(REPO_ROOT, 'src/db/echo.mjs'), 'utf8');
    assert.match(echoSrc, /ftsOrder:\s*'rank, f\.rowid'/);
    assert.match(echoSrc, /rank as score/);
  } finally {
    try { store.close(); } catch {}
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

// ── 3. harness/subtask-comm.mjs ──────────────────────────────────────────────
test('subtask-comm extracts live activity and builds structured reports', () => {
  const act = extractSubtaskLiveActivity([
    { type: 'tool_call', toolName: 'read_file' },
    { type: 'assistant', text: 'Tool call: read_file' },
    { type: 'assistant', text: '已找到问题根因并完成分析' },
    { type: 'tool_call', name: 'edit_file' },
  ]);
  assert.deepEqual(act.recentTools, ['read_file', 'edit_file']);
  assert.equal(act.lastText, '已找到问题根因并完成分析');

  const doneMsg = buildSubtaskReportMessage(
    { id: 'sub-1', sessionId: 'sess-c1', status: 'done', durationMs: 2500, task: '排查问题' },
    { summaryText: '修复完成' },
  );
  assert.match(doneMsg, /已完成/);
  assert.match(doneMsg, /2\.5s/);
  assert.match(doneMsg, /修复完成/);
  assert.match(doneMsg, /harness_output_subtask\(id="sub-1"\)/);

  const fallbackMsg = buildSubtaskReportMessage(
    { id: 'sub-2', sessionId: 'sess-c2', status: 'aborted', durationMs: 5000, task: '长任务', abortReason: 'timeout' },
    { fallbackText: '部分结果文本' },
  );
  assert.match(fallbackMsg, /已中止\/超时/);
  assert.match(fallbackMsg, /部分结果文本/);
  assert.match(fallbackMsg, /中止原因：timeout/);
});

// ── 4. harness/global-model-sync.mjs ─────────────────────────────────────────
test('global-model-sync handles fixed and follow-host modes cleanly', async () => {
  const dir = mkTmp('as-gms-');
  try {
    const mainCfgFile = path.join(dir, 'config.json');
    const abCfgFile = path.join(dir, 'aurabot', 'config.json');
    const smFile = path.join(dir, 'session-model-configs.json');
    fs.mkdirSync(path.dirname(abCfgFile), { recursive: true });
    fs.writeFileSync(mainCfgFile, JSON.stringify({ llm: { provider: 'oldp', model: 'old-m' } }), 'utf8');
    fs.writeFileSync(abCfgFile, JSON.stringify({
      model: { provider: 'oldp', model: 'old-m' },
      chatModels: {
        groupDefault: { provider: 'oldp', model: 'old-m' },
        groups: { g1: { provider: 'oldp', model: 'old-m' } },
        'private:123': { provider: 'oldp', model: 'old-m' },
      },
    }), 'utf8');
    fs.writeFileSync(smFile, JSON.stringify({ s1: { provider: 'oldp', model: 'old-m' } }), 'utf8');

    assert.equal(resolveTargetModel({ mainConfig: { llm: { model: 'old-m', provider: 'oldp' } } }).model, 'old-m');
    const abFollow = buildAurabotModelConfig(JSON.parse(fs.readFileSync(abCfgFile, 'utf8')), {
      mode: 'follow-host',
      target: { model: 'host-m', provider: 'host-p' },
    });
    assert.equal(abFollow.model.model, '');
    assert.equal(abFollow.chatModels.groupDefault.model, '');
    assert.equal(abFollow.chatModels.groups.g1.model, '');
    assert.equal(abFollow.chatModels['private:123'].model, '');

    let coreReloaded = false;
    let abReloaded = false;
    const fixedRes = await syncGlobalModel({
      mode: 'fixed',
      model: 'kimi-k3.2-flash',
      provider: 'ssll',
      mainConfigFile: mainCfgFile,
      aurabotConfigFile: abCfgFile,
      reloadCoreLlm: async () => { coreReloaded = true; },
      reloadAurabot: async () => { abReloaded = true; },
    });
    assert.equal(fixedRes.ok, true);
    assert.equal(fixedRes.effectiveModel, 'kimi-k3.2-flash');
    assert.equal(coreReloaded, true);
    assert.equal(abReloaded, true);
    assert.equal(JSON.parse(fs.readFileSync(mainCfgFile, 'utf8')).llm.model, 'kimi-k3.2-flash');
    assert.equal(JSON.parse(fs.readFileSync(abCfgFile, 'utf8')).chatModels['private:123'].model, 'kimi-k3.2-flash');
    assert.equal(JSON.parse(fs.readFileSync(smFile, 'utf8')).s1.model, 'kimi-k3.2-flash');

    const followRes = await syncGlobalModel({
      mode: 'follow-host',
      sessionOverridePolicy: 'clear',
      mainConfigFile: mainCfgFile,
      aurabotConfigFile: abCfgFile,
    });
    assert.equal(followRes.ok, true);
    assert.equal(followRes.sessionOverrides.cleared, 1);
    assert.equal(JSON.parse(fs.readFileSync(abCfgFile, 'utf8')).model.model, '');
    assert.deepEqual(JSON.parse(fs.readFileSync(smFile, 'utf8')), {});
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

// ── 5. session-runtime.mjs new APIs + real sessionModelConfigs Map fix ──────
test('session-runtime listSessionModelConfigs/clearSessionModelConfig/getSubtaskOutput/followupSession work', () => {
  const dir = mkTmp('as-rt-');
  try {
    const store = new SessionStore(dir);
    const rt = createHarnessRuntime({
      store,
      dataDir: dir,
      loop: { turn: async () => ({ ok: true, text: 'ok' }) },
      logger: () => {},
    });
    rt.setSessionModelConfig('s-alpha', { provider: 'ssll', model: 'm1' });
    assert.equal(rt.listSessionModelConfigs()['s-alpha']?.model, 'm1');
    const cleared = rt.clearSessionModelConfig('s-alpha');
    assert.equal(cleared.ok, true);
    assert.equal(cleared.removed, true);
    assert.equal(rt.listSessionModelConfigs()['s-alpha'], undefined);

    const outMiss = rt.getSubtaskOutput('nonexistent-sub');
    assert.equal(outMiss.ok, false);

    const steerRes = rt.steer('s-alpha', '纠偏指令', { source: 'test' }, 'operator');
    assert.equal(steerRes.ok, true);
    const consumed = rt.consumeSteers('s-alpha');
    assert.equal(consumed.length, 1);
    assert.equal(consumed[0].actor, 'operator');

    assert.equal(typeof rt.followupSession, 'function');
    assert.equal(rt.followupSession('', '').ok, false);
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

// ── 6. soul-tools-bridge.mjs registers harness_output_subtask & followup ────
test('soul-tools-bridge registers harness_output_subtask and harness_followup_subtask', async () => {
  assert.ok(HARNESS_ORCHESTRATION_TOOL_NAMES.includes('harness_output_subtask'));
  assert.ok(HARNESS_ORCHESTRATION_TOOL_NAMES.includes('harness_followup_subtask'));

  const registered = new Map();
  const mockRegistry = {
    tools: registered,
    register(def) { registered.set(def.name, def); return () => registered.delete(def.name); },
    has(name) { return registered.has(name); },
  };
  const calls = [];
  const mockRuntime = {
    spawnSubtask: async () => ({ ok: true }),
    listSubtasks: () => ({ ok: true, subtasks: [] }),
    steer: (sid, text, meta) => ({ ok: true, sid, text, meta }),
    abort: () => ({ ok: true }),
    getSubtaskOutput: (id, opts) => {
      calls.push(['output', id, opts]);
      return { ok: true, id, sessionId: 'child-sid-1', status: 'running', outputText: 'hello' };
    },
    followupSession: (sid, text, opts) => {
      calls.push(['followup', sid, text, opts]);
      return { ok: true, mode: 'started', sessionId: sid };
    },
  };
  const bridge = registerSoulToolsBridge(mockRegistry, { harnessRuntime: mockRuntime });
  try {
    assert.ok(registered.has('harness_output_subtask'));
    assert.ok(registered.has('harness_followup_subtask'));
    const out = await registered.get('harness_output_subtask').handler({ id: 'sub-9', maxChars: 500 });
    assert.equal(out.outputText, 'hello');
    const fol = await registered.get('harness_followup_subtask').handler({ id: 'sub-9', text: '继续' });
    assert.equal(fol.sessionId, 'child-sid-1');
    assert.equal(calls.some((c) => c[0] === 'followup' && c[1] === 'child-sid-1' && c[2] === '继续'), true);
  } finally {
    bridge?.dispose?.();
  }
});

// ── 7. session/store.mjs participation.v1.json + localRoutingToken + confirm ─
test('session/store.mjs isolates participation evidence, strips localRoutingToken, and enforces removeConfirmed', () => {
  const dir = mkTmp('as-store-');
  try {
    const store = new SessionStore(dir);
    const hdr = store.create(dir, null, { id: 'deleg-1' }, 'delegation');
    assert.equal(hdr.id, 'deleg-1');

    // localRoutingToken must NEVER leak through public APIs or sidecar meta.json
    const meta = store.getSessionMeta('deleg-1');
    assert.equal(meta.localRoutingToken, undefined);
    const updated = store.updateSessionMeta('deleg-1', { title: '委派子会话' });
    assert.equal(updated.localRoutingToken, undefined);
    const sidecarPath = path.join(dir, 'sessions', 'deleg-1', 'meta.json');
    assert.equal(JSON.parse(fs.readFileSync(sidecarPath, 'utf8')).localRoutingToken, undefined);

    // Participation starts false for internal delegation
    let enriched = store.enrichSession({ id: 'deleg-1', mtime: Date.now() });
    assert.equal(enriched.activityEvidence?.participated, false);
    assert.equal(enriched.activityEvidence?.origin, 'delegation');
    assert.ok(typeof enriched.deleteIdentity === 'string' && enriched.deleteIdentity.startsWith('live-'));

    // Internal user frame keeps participated = false
    store.append('deleg-1', FRAME.USER, { text: 'internal prompt' }, 'internal');
    store.append('deleg-1', FRAME.ASSISTANT, { text: 'internal reply' }, 'internal');
    enriched = store.enrichSession({ id: 'deleg-1', mtime: Date.now() });
    assert.equal(enriched.activityEvidence?.participated, false);
    assert.ok(enriched.activityEvidence?.lastReply >= 2);

    // Operator input flips participated = true stickily
    store.append('deleg-1', FRAME.USER, { text: 'operator message' }, 'operator');
    enriched = store.enrichSession({ id: 'deleg-1', mtime: Date.now() });
    assert.equal(enriched.activityEvidence?.participated, true);
    store.append('deleg-1', FRAME.USER, { text: 'uncertain later' }, 'uncertain');
    enriched = store.enrichSession({ id: 'deleg-1', mtime: Date.now() });
    assert.equal(enriched.activityEvidence?.participated, true);

    // Uncertain append on a fresh delegation flips false -> null (unknown)
    store.create(dir, null, { id: 'deleg-2' }, 'delegation');
    store.append('deleg-2', FRAME.USER, { text: 'who sent this?' }, 'uncertain');
    const e2 = store.enrichSession({ id: 'deleg-2', mtime: Date.now() });
    assert.equal(e2.activityEvidence?.participated, null);

    // External byte drift on a fresh delegation invalidates false -> null
    store.create(dir, null, { id: 'deleg-3' }, 'system');
    fs.appendFileSync(path.join(dir, 'sessions', 'deleg-3', 'frames.jsonl'), '{"seq":1,"t":1,"type":"event"}\n', 'utf8');
    const e3 = store.enrichSession({ id: 'deleg-3', mtime: Date.now() });
    assert.equal(e3.activityEvidence?.participated, null);

    // removeConfirmed rejects stale identity & wrong area, succeeds on exact match
    const curId = e3.deleteIdentity;
    assert.equal(store.removeConfirmed('deleg-3', 'live', 'stale-id'), false);
    assert.equal(store.removeConfirmed('deleg-3', 'archive', curId), false);
    assert.equal(fs.existsSync(path.join(dir, 'sessions', 'deleg-3')), true);
    assert.equal(store.removeConfirmed('deleg-3', 'live', curId), true);
    assert.equal(fs.existsSync(path.join(dir, 'sessions', 'deleg-3')), false);
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

// ── 8. harness/http.mjs forwards x-agentsoul-input actor ─────────────────────
test('harness/http.mjs maps x-agentsoul-input: desktop-composer to operator actor', async () => {
  const seen = [];
  const runtime = {
    steer(sid, text, meta, actor) {
      seen.push({ sid, text, meta, actor });
      return { ok: true, actor };
    },
  };
  const req1 = createMockReq({
    method: 'POST',
    url: '/api/harness/steer',
    headers: { 'x-agentsoul-input': 'desktop-composer' },
    body: { sessionId: 's1', text: 'hi' },
  });
  const res1 = createMockRes();
  await handleHarnessApi(req1, res1, '/api/harness/steer', { harnessRuntime: runtime });
  assert.equal(res1.statusCode, 200);
  assert.equal(seen[0].actor, 'operator');

  const req2 = createMockReq({
    method: 'POST',
    url: '/api/harness/steer',
    body: { sessionId: 's1', text: 'hi' },
  });
  const res2 = createMockRes();
  await handleHarnessApi(req2, res2, '/api/harness/steer', { harnessRuntime: runtime });
  assert.equal(res2.statusCode, 200);
  assert.equal(seen[1].actor, 'uncertain');
});

// ── 9. server.mjs auth unification + confirmed delete + settings.html modal ──
test('server.mjs guards global-model/echo/cognitive routes and settings.html avoids window.prompt', () => {
  const serverSrc = fs.readFileSync(path.join(REPO_ROOT, 'src/web/server.mjs'), 'utf8');
  assert.match(serverSrc, /p === '\/api\/model\/global' \|\| p === '\/api\/model\/follow-host'/);
  assert.match(serverSrc, /p === '\/api\/echo\/kernel\/status' \|\| p === '\/api\/echo\/darwin\/status' \|\| p === '\/api\/echo\/hmm\/state'/);
  assert.match(serverSrc, /p === '\/api\/cognitive\/overview' && !auth\.ok\(req, url\)/);
  assert.match(serverSrc, /INVALID_CONFIG_PATH/);
  assert.match(serverSrc, /fs\.realpathSync/);
  assert.match(serverSrc, /\\\/api\\\/sessions\\\/\(\[\^\/\]\+\)\(\\\/confirmed\)\?\$/);
  assert.match(serverSrc, /SESSION_CHANGED/);
  assert.match(serverSrc, /req\.headers\['x-agentsoul-input'\] === 'desktop-composer'/);

  const settingsSrc = fs.readFileSync(path.join(REPO_ROOT, 'src/web/settings.html'), 'utf8');
  assert.equal(settingsSrc.includes('window.prompt'), false, 'settings.html must not use window.prompt');
  assert.match(settingsSrc, /id="global-model-sync-modal"/);
  assert.match(settingsSrc, /id="gm-input-model"/);
  assert.equal(settingsSrc.includes('value="ssll"'), false, 'settings.html must not hardcode ssll provider value');
  assert.match(settingsSrc, /\.\.\.getSettingsAuthHeaders\(\)/, 'global-model-sync UI must send X-Soul-Token auth headers');
  assert.match(settingsSrc, /sessionOverrides\.cleared/, 'global-model-sync UI must show cleared count');
  const cardIdx = settingsSrc.indexOf('id="global-model-sync-card"');
  const bodyCloseIdx = settingsSrc.lastIndexOf('</body>');
  const htmlCloseIdx = settingsSrc.lastIndexOf('</html>');
  assert.ok(cardIdx > 0 && bodyCloseIdx > cardIdx && htmlCloseIdx > bodyCloseIdx, 'global-model-sync markup must live inside <body> before </body></html>');
});

// ── 10. DesktopCanvas companion isolation & skill registration ───────────────
test('DesktopCanvas companion is isolated with no executables and skill notes port alignment', () => {
  const companionDir = path.join(REPO_ROOT, 'companions/desktop-canvas');
  assert.equal(fs.existsSync(path.join(companionDir, 'app/acp_adapter.py')), true);
  assert.equal(fs.existsSync(path.join(companionDir, 'app/soul_pair.py')), true);
  assert.equal(fs.existsSync(path.join(companionDir, 'app/themes.json')), true);
  assert.equal(fs.existsSync(path.join(companionDir, 'NON_NATIVE_ISOLATION.md')), true);
  assert.equal(fs.existsSync(path.join(companionDir, 'DesktopCanvas.exe')), false);
  assert.equal(fs.existsSync(path.join(companionDir, 'app/CanvasStage.exe')), false);

  const skill = fs.readFileSync(path.join(REPO_ROOT, 'skills/desktop-canvas/SKILL.md'), 'utf8');
  assert.match(skill, /8898/);
  assert.match(skill, /8901/);
  assert.match(skill, /remoteAcp/);
});
