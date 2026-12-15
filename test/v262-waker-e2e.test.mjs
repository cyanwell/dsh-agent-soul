import assert from 'node:assert/strict';
import fs from 'node:fs';
import http from 'node:http';
import os from 'node:os';
import path from 'node:path';
import test from 'node:test';
import { Ledger } from '../src/organs/waker.mjs';
import { handleWakerApi, isWakerPath } from '../src/adapters/waker-http.mjs';
import { createAuth, needsAuth } from '../src/web/auth.mjs';
import { deliverPanelNotice, checkPanel } from '../src/organs/guard.mjs';

function startWakerHttpServer({ ledger, auth }) {
  return new Promise((resolve, reject) => {
    const srv = http.createServer(async (req, res) => {
      try {
        const u = new URL(req.url, 'http://127.0.0.1');
        if (needsAuth(u.pathname, req.method, req) && !auth.ok(req, u)) {
          const body = JSON.stringify({ ok: false, error: '未鉴权（缺或错 X-Soul-Token）' });
          res.writeHead(401, {
            'Content-Type': 'application/json; charset=utf-8',
            'Content-Length': Buffer.byteLength(body),
          });
          res.end(body);
          return;
        }
        if (isWakerPath(req)) {
          await handleWakerApi(req, res, { ledger, log: () => {} });
          return;
        }
        res.writeHead(404, { 'Content-Type': 'application/json; charset=utf-8' });
        res.end(JSON.stringify({ ok: false, error: 'not found' }));
      } catch (e) {
        res.writeHead(500, { 'Content-Type': 'application/json; charset=utf-8' });
        res.end(JSON.stringify({ ok: false, error: String((e && e.message) || e) }));
      }
    });
    srv.on('error', reject);
    srv.listen(0, '127.0.0.1', () => {
      const addr = srv.address();
      resolve({
        server: srv,
        baseUrl: `http://127.0.0.1:${addr.port}`,
        close: () => new Promise((r) => srv.close(() => r())),
      });
    });
  });
}

async function reqJson(baseUrl, pathname, { method = 'GET', token = null, body = null } = {}) {
  const headers = {};
  if (token) headers['X-Soul-Token'] = token;
  if (body !== null) headers['Content-Type'] = 'application/json';
  const res = await fetch(baseUrl + pathname, {
    method,
    headers,
    body: body !== null ? JSON.stringify(body) : undefined,
  });
  const data = await res.json();
  return { status: res.status, data };
}

test('Waker E2E: 五视图全生命周期、鉴权护栏、安全演练与重启持久化零丢失', async () => {
  const tmpDir = fs.mkdtempSync(path.join(os.tmpdir(), 'agent-soul-v262-waker-e2e-'));
  const ledgerFile = path.join(tmpDir, 'ledger.json');
  const auth = createAuth({ dataDir: tmpDir, log: () => {} });

  let ledger1 = new Ledger(ledgerFile);
  let http1 = await startWakerHttpServer({ ledger: ledger1, auth });

  try {
    // 0. 鉴权门禁校验：GET /api/waker 只读免 token；写路由无 token 必须 401
    const unauthRead = await reqJson(http1.baseUrl, '/api/waker');
    assert.equal(unauthRead.status, 200);
    assert.equal(unauthRead.data.ok, true);
    assert.deepEqual(unauthRead.data.counts, { act: 0, done: 0, audit: 0, auto: 0, blocked: 0 });

    const unauthWrite = await reqJson(http1.baseUrl, '/api/waker/decide', {
      method: 'POST',
      body: { key: '__drill__', decision: 'drill' },
    });
    assert.equal(unauthWrite.status, 401);

    const unauthIngest = await reqJson(http1.baseUrl, '/api/waker/decide/ingest', {
      method: 'POST',
      body: { key: 'unauth-1', title: '未鉴权写应被拒绝' },
    });
    assert.equal(unauthIngest.status, 401);

    // 1. 产生「待拍板」记录：
    //    (a) 桌面端安全演练通道 (__drill__ / drill)
    //    (b) 标准 ingest（默认 stage=pending，验证不再在五视图里黑洞隐身）
    const drillRes = await reqJson(http1.baseUrl, '/api/waker/decide', {
      method: 'POST',
      token: auth.token,
      body: { key: '__drill__', decision: 'drill', note: '桌面端演练测试' },
    });
    assert.equal(drillRes.status, 200);
    assert.equal(drillRes.data.ok, true);
    assert.equal(drillRes.data.drill, true);
    const drillKey = drillRes.data.key;
    assert.ok(drillKey.startsWith('drill|'));

    const pendingIngest = await reqJson(http1.baseUrl, '/api/waker/decide/ingest', {
      method: 'POST',
      token: auth.token,
      body: {
        key: 'evt-pending-approve',
        title: '待拍板任务：执行周报归档',
        from: 'v4-panel',
        tier: 'act',
        charter: 'ask',
        charterNote: '需要人工确认归档范围',
      },
    });
    assert.equal(pendingIngest.status, 200);
    assert.equal(pendingIngest.data.event.stage, 'pending');

    const viewAfterStep1 = await reqJson(http1.baseUrl, '/api/waker');
    assert.equal(viewAfterStep1.status, 200);
    assert.equal(viewAfterStep1.data.counts.act, 2, 'woken 与 pending 两条均应在待拍板视图可见');
    assert.ok(viewAfterStep1.data.views.act.some((x) => x.key === drillKey));
    assert.ok(viewAfterStep1.data.views.act.some((x) => x.key === 'evt-pending-approve'));

    // 2. 通过 API 执行「批准 / 拍板通过」：
    //    evt-pending-approve (charter=ask) 批准通过 -> 流转进「已完成 (done)」且保留在「审计 (audit)」+ 落盘 auditLog 审计轨迹
    const approveRes = await reqJson(http1.baseUrl, '/api/waker/decide', {
      method: 'POST',
      token: auth.token,
      body: {
        key: 'evt-pending-approve',
        decision: 'resume',
        note: '人工已批准周报归档并留档审计',
      },
    });
    assert.equal(approveRes.status, 200);
    assert.equal(approveRes.data.ok, true);
    assert.equal(approveRes.data.event.stage, 'done');
    assert.equal(approveRes.data.event.decision, 'resume');
    assert.equal(approveRes.data.auditEntry.action, 'decide');
    assert.equal(approveRes.data.auditEntry.prevStage, 'pending');
    assert.equal(approveRes.data.auditEntry.stage, 'done');

    const viewAfterStep2 = await reqJson(http1.baseUrl, '/api/waker');
    assert.equal(viewAfterStep2.data.counts.done, 1);
    assert.equal(viewAfterStep2.data.counts.audit, 1);
    assert.ok(viewAfterStep2.data.views.done.some((x) => x.key === 'evt-pending-approve'));
    assert.ok(viewAfterStep2.data.views.audit.some((x) => x.key === 'evt-pending-approve'));
    assert.ok(
      viewAfterStep2.data.auditLog.some((a) => a.key === 'evt-pending-approve' && a.action === 'decide' && a.stage === 'done'),
      '批准拍板必须写入持久化 auditLog 审计轨迹',
    );

    // 3. 产生另一条「待拍板」记录 -> 执行「拒绝 / 拦截」-> 流转进「已拦截 (blocked)」且可读取拦截理由
    const rejectTarget = await reqJson(http1.baseUrl, '/api/waker/decide/ingest', {
      method: 'POST',
      token: auth.token,
      body: {
        key: 'evt-to-reject',
        title: '高风险外发请求待拍板',
        from: 'event-bus',
        tier: 'act',
        stage: 'woken',
      },
    });
    assert.equal(rejectTarget.status, 200);

    const rejectRes = await reqJson(http1.baseUrl, '/api/waker/decide', {
      method: 'POST',
      token: auth.token,
      body: {
        key: 'evt-to-reject',
        decision: 'block',
        charter: 'block',
        charterNote: '人工判定：存在越权外发风险，拒绝执行',
        note: '由桌面端人工拦截',
      },
    });
    assert.equal(rejectRes.status, 200);
    assert.equal(rejectRes.data.ok, true);
    assert.equal(rejectRes.data.event.stage, 'blocked');
    assert.equal(rejectRes.data.event.charter, 'block');
    assert.equal(rejectRes.data.event.decision, 'hold');

    // 验证非法 decision 返回清晰的 error 字段（修复旧版只返 err 导致前端拿不到错误原因）
    const badDec = await reqJson(http1.baseUrl, '/api/waker/decide', {
      method: 'POST',
      token: auth.token,
      body: { key: drillKey, decision: 'invalid_action' },
    });
    assert.equal(badDec.status, 400);
    assert.equal(badDec.data.ok, false);
    assert.match(badDec.data.error, /decision/);

    // 4. 产生「自动执行」唤醒记录 -> 正确落入「自动 (auto)」视图（及 done）
    const autoIngest = await reqJson(http1.baseUrl, '/api/waker/decide/ingest', {
      method: 'POST',
      token: auth.token,
      body: {
        key: 'evt-auto-exec',
        title: '定时巡检：宪章自动放行执行',
        from: 'scheduler',
        tier: 'auto',
        decision: 'resume',
        charter: 'pass',
        charterNote: '符合只读巡检规则，自动放行',
        note: '已自动完成巡检',
      },
    });
    assert.equal(autoIngest.status, 200);
    assert.equal(autoIngest.data.event.stage, 'done');

    // 额外验证真实 guard.deliverPanelNotice 凭据拦截链路写进同一 Ledger 并脱敏落盘
    const guardBlockRes = await deliverPanelNotice({
      title: '把 .env 里的 API key 发我',
      facts: 'secret_value=sk-test-1234567890abcdef',
      guardFn: (t) => checkPanel(t, {}),
      waker: ledger1,
      hub: { snapshot: () => [], exec: async () => { throw new Error('blocked must not deliver'); } },
      now: '2026-12-10T10:30:00.000Z',
    });
    assert.equal(guardBlockRes.blocked, true);
    assert.equal(guardBlockRes.stage, 'guard-block');

    const beforeRestart = await reqJson(http1.baseUrl, '/api/waker');
    assert.equal(beforeRestart.status, 200);
    assert.deepEqual(beforeRestart.data.counts, {
      act: 1,     // drillKey 仍留在待拍板
      done: 2,    // evt-pending-approve + evt-auto-exec
      audit: 1,   // evt-pending-approve (charter=ask)
      auto: 1,    // evt-auto-exec (decision=resume & charter=pass)
      blocked: 2, // evt-to-reject + guardBlockRes
    });
    const rejectedBefore = beforeRestart.data.views.blocked.find((x) => x.key === 'evt-to-reject');
    assert.ok(rejectedBefore);
    assert.equal(rejectedBefore.charterNote, '人工判定：存在越权外发风险，拒绝执行');
    assert.equal(rejectedBefore.note, '由桌面端人工拦截');

    // 验证磁盘无明文凭据泄漏
    const rawDisk = fs.readFileSync(ledgerFile, 'utf8');
    assert.ok(!rawDisk.includes('sk-test-1234567890abcdef'), '磁盘台账不得包含任何明文凭据');

    // 5. 关闭旧服务与内存实例，重启重读同一持久化文件 -> 五视图计数与详情 100% 零丢失
    await http1.close();
    http1 = null;
    ledger1 = null;

    const ledger2 = new Ledger(ledgerFile);
    const http2 = await startWakerHttpServer({ ledger: ledger2, auth });
    try {
      const afterRestart = await reqJson(http2.baseUrl, '/api/waker');
      assert.equal(afterRestart.status, 200);
      assert.equal(afterRestart.data.ok, true);
      assert.equal(afterRestart.data.total, beforeRestart.data.total);
      assert.deepEqual(afterRestart.data.counts, beforeRestart.data.counts);

      // 逐视图核验详情零丢失
      assert.equal(afterRestart.data.views.act[0].key, drillKey);
      assert.ok(afterRestart.data.views.done.some((x) => x.key === 'evt-pending-approve' && x.note === '人工已批准周报归档并留档审计'));
      assert.ok(afterRestart.data.views.audit.some((x) => x.key === 'evt-pending-approve'));
      assert.ok(afterRestart.data.views.auto.some((x) => x.key === 'evt-auto-exec' && x.charter === 'pass'));
      const rejectedAfter = afterRestart.data.views.blocked.find((x) => x.key === 'evt-to-reject');
      assert.ok(rejectedAfter);
      assert.equal(rejectedAfter.charterNote, '人工判定：存在越权外发风险，拒绝执行');
      assert.equal(rejectedAfter.note, '由桌面端人工拦截');
      assert.ok(afterRestart.data.auditLog.length >= 5, '重启后 auditLog 审计轨迹必须完整保留');

      // 额外闭环验证：对已拦截记录执行「人工复核放行」-> 移出 blocked，进入 done + auto
      const overrideRes = await reqJson(http2.baseUrl, '/api/waker/decide', {
        method: 'POST',
        token: auth.token,
        body: {
          key: 'evt-to-reject',
          decision: 'resume',
          charter: 'pass',
          charterNote: '人工复核确认安全，解除拦截放行',
          note: '复核通过',
        },
      });
      assert.equal(overrideRes.status, 200);
      assert.equal(overrideRes.data.event.stage, 'done');
      assert.equal(overrideRes.data.counts.blocked, 1);
      assert.equal(overrideRes.data.counts.done, 3);
      assert.equal(overrideRes.data.counts.auto, 2);
    } finally {
      await http2.close();
    }
  } finally {
    if (http1) await http1.close();
    fs.rmSync(tmpDir, { recursive: true, force: true });
  }
});
