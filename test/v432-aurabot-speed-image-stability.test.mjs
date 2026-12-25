import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import http from 'node:http';
import { pathToFileURL } from 'node:url';

import { SessionStore } from '../src/session/store.mjs';
import { FRAME } from '../src/session/frame.mjs';
import {
  AURABOT_TURN_DEFAULTS,
  executeInternalAurabotTurn,
  getAurabotTurnRuntimeStats,
} from '../src/aurabot/adapter/native-runtime.mjs';
import { createWsReconnectWatchdog } from '../src/aurabot/qq-connect.mjs';
import {
  createPresenceCoordinationBridge,
  prepareOutboundImageSegments,
} from '../src/presence/coordination-bridge.mjs';
import { createChannelLeaseManager } from '../src/presence/lease.mjs';
import { handlePresenceApi } from '../src/presence/http.mjs';
import { savePresenceConfig } from '../src/presence/config.mjs';

function makeTmpDir(prefix = 'as-v432-ab-') {
  return fs.mkdtempSync(path.join(os.tmpdir(), prefix));
}

function makePngBuffer(width = 1024, height = 1024, extraBytes = 0) {
  const b = Buffer.alloc(24 + Math.max(0, extraBytes));
  Buffer.from([137, 80, 78, 71, 13, 10, 26, 10]).copy(b);
  b.write('IHDR', 12, 'ascii');
  b.writeUInt32BE(width, 16);
  b.writeUInt32BE(height, 20);
  return b;
}

function makeStubLlm(overrides = {}) {
  return {
    provider: 'mock-provider',
    model: 'deepseek-v4.1-flash',
    ready: () => true,
    resolveProfile: () => ({ provider: 'mock-provider', model: 'deepseek-v4.1-flash' }),
    async chat() {
      return { text: 'direct-fallback', usage: { promptTokens: 12, completionTokens: 6, totalTokens: 18 } };
    },
    ...overrides,
  };
}

function makeHttpReq(baseUrl, reqPath, { method = 'GET', headers = {}, body = null } = {}) {
  return new Promise((resolve, reject) => {
    const u = new URL(reqPath, baseUrl);
    const payload = body != null ? JSON.stringify(body) : null;
    const req = http.request(u, {
      method,
      headers: {
        ...(payload ? { 'Content-Type': 'application/json', 'Content-Length': Buffer.byteLength(payload) } : {}),
        ...headers,
      },
    }, (res) => {
      const chunks = [];
      res.on('data', (c) => chunks.push(c));
      res.on('end', () => {
        const text = Buffer.concat(chunks).toString('utf8');
        let json = null;
        try { json = JSON.parse(text); } catch {}
        resolve({ status: res.statusCode, text, json });
      });
    });
    req.on('error', reject);
    if (payload) req.write(payload);
    req.end();
  });
}

test('1. Per-chat concurrency isolation: slow group A never blocks group B/private, while same chatKey serializes safely', async () => {
  const dir = makeTmpDir('as-v432-conc-');
  try {
    const store = new SessionStore(dir);
    const llm = makeStubLlm();
    const order = [];
    let releaseGroupA1;
    const groupA1Gate = new Promise((r) => { releaseGroupA1 = r; });

    const loop = {
      llm,
      async turn(sid) {
        order.push(`start:${sid}`);
        if (sid === 'ab-rust-group-a' && order.filter((x) => x === 'start:ab-rust-group-a').length === 1) {
          await groupA1Gate;
        }
        order.push(`end:${sid}`);
        return { text: `ok:${sid}`, usage: { promptTokens: 10, completionTokens: 5, totalTokens: 15 } };
      },
    };

    // 启动慢群 A 第 1 轮，同时发起慢群 A 第 2 轮（应排队）与快群 B 第 1 轮（应立刻完成）
    const pA1 = executeInternalAurabotTurn(
      { chatKey: 'group:A', isGroup: true, groupId: 'A', userMessage: '第一条慢消息' },
      { llm, loop, store, config: { dataDir: dir, workspace: dir } },
    );
    const pA2 = executeInternalAurabotTurn(
      { chatKey: 'group:A', isGroup: true, groupId: 'A', userMessage: '第二条同群消息' },
      { llm, loop, store, config: { dataDir: dir, workspace: dir } },
    );
    const pB = executeInternalAurabotTurn(
      { chatKey: 'group:B', isGroup: true, groupId: 'B', userMessage: '另一群快消息' },
      { llm, loop, store, config: { dataDir: dir, workspace: dir } },
    );

    const resB = await pB;
    assert.equal(resB.ok, true);
    assert.equal(resB.reply, 'ok:ab-rust-group-b');
    // 群 B 必须在群 A 第 1 轮释放前就已完成
    assert.ok(order.includes('end:ab-rust-group-b'));
    assert.equal(order.includes('end:ab-rust-group-a'), false);
    // 同群第 2 轮必须在第 1 轮结束前绝不开始
    assert.equal(order.filter((x) => x === 'start:ab-rust-group-a').length, 1);

    releaseGroupA1();
    const [resA1, resA2] = await Promise.all([pA1, pA2]);
    assert.equal(resA1.ok, true);
    assert.equal(resA2.ok, true);
    const idxEndA1 = order.indexOf('end:ab-rust-group-a');
    const idxStartA2 = order.lastIndexOf('start:ab-rust-group-a');
    assert.ok(idxEndA1 < idxStartA2, '同一 chatKey 必须严格串行，防止并发踩踏帧序列');

    const stats = getAurabotTurnRuntimeStats();
    assert.ok(stats.totalTurns >= 3);
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

test('2. Social context budget, prefix-cache preservation & history deduplication prevent 110k+ token inflation', async () => {
  const dir = makeTmpDir('as-v432-budget-');
  try {
    const store = new SessionStore(dir);
    const llm = makeStubLlm();
    const captured = [];
    const loop = {
      llm,
      async turn(_sid, _onEv, opts) {
        captured.push({
          maxTokens: opts.maxTokens,
          compactWatermarkRatio: opts.compactWatermarkRatio,
          keepTailFrames: opts.keepTailFrames,
          autoCompact: opts.autoCompact,
          hasSignal: Boolean(opts.signal),
          systemContext: opts.systemContext ? opts.systemContext() : '',
          runtimeContext: opts.runtimeContext ? opts.runtimeContext() : '',
        });
        return { text: '收到', usage: { promptTokens: 20, completionTokens: 4, totalTokens: 24 } };
      },
    };

    // 预填充 8 条本地历史帧，模拟长期活跃群聊
    const sid = 'ab-rust-group-777';
    store.create(dir, 'aurabot-social', { id: sid });
    for (let i = 1; i <= 8; i++) {
      store.append(sid, FRAME.USER, { text: `旧消息-${i}` });
      store.append(sid, FRAME.ASSISTANT, { text: `旧回复-${i}` });
    }

    const dupHistory = [];
    for (let i = 1; i <= 16; i++) {
      dupHistory.push({ role: 'user', content: i <= 8 ? `旧消息-${i}` : `群友旁白-${i}` });
    }

    const rGroup = await executeInternalAurabotTurn({
      chatKey: 'group:777',
      isGroup: true,
      groupId: '777',
      userMessage: '新消息',
      systemPrompt: '固定静态人格前缀',
      dynamicContext: '当前时间：下午三点',
      history: dupHistory,
    }, { llm, loop, store, config: { dataDir: dir, workspace: dir } });

    assert.equal(rGroup.ok, true);
    assert.equal(captured[0].maxTokens, AURABOT_TURN_DEFAULTS.groupContextMaxTokens);
    assert.equal(captured[0].compactWatermarkRatio, AURABOT_TURN_DEFAULTS.compactWatermarkRatio);
    assert.equal(captured[0].keepTailFrames, AURABOT_TURN_DEFAULTS.groupKeepTailFrames);
    assert.equal(captured[0].autoCompact, true);
    assert.equal(captured[0].hasSignal, true);
    assert.equal(captured[0].systemContext, '固定静态人格前缀');
    assert.equal(captured[0].systemContext.includes('当前时间'), false, '动态内容不得污染静态 systemContext');
    // Wave 3 统一契约：本地 SessionStore 已有连续对话帧（existingDialogFrames > 0）时，不再重复把 Rust history 塞入 runtimeContext
    assert.equal(captured[0].runtimeContext.includes('旧消息-1'), false);
    assert.equal(captured[0].runtimeContext.includes('群友旁白-16'), false);
    assert.equal(captured[0].runtimeContext.includes('当前时间：下午三点'), true);

    // 私聊使用更高预算 56k
    await executeInternalAurabotTurn({
      chatKey: 'private:888',
      isGroup: false,
      userId: '888',
      isOwner: true,
      userMessage: '私聊测试',
      systemPrompt: '固定静态人格前缀',
    }, { llm, loop, store, config: { dataDir: dir, workspace: dir } });
    assert.equal(captured[1].maxTokens, AURABOT_TURN_DEFAULTS.privateContextMaxTokens);
    assert.equal(captured[1].keepTailFrames, AURABOT_TURN_DEFAULTS.privateKeepTailFrames);
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

test('3. Group image generation anti-drop: post-draw deadline fast finish, safe ASCII path, and fallback preservation', async () => {
  const dir = makeTmpDir('as-v432-draw-');
  try {
    const store = new SessionStore(dir);
    const llm = makeStubLlm();

    // A) 生图成功（含中文全角标点文件名），随后收尾 LLM 卡死 -> 看门狗快速收尾，不丢图且改用安全 ASCII 副本路径
    const cjkSrc = path.join(dir, '20261218-165742-【形象锁死：测试画风】.png');
    fs.writeFileSync(cjkSrc, makePngBuffer(1024, 1536));

    const loopHungAfterDraw = {
      llm,
      async turn(_sid, _onEv, opts) {
        const dRes = await opts.tools.execute('qq_draw_image', { prompt: '雪夜灯塔' });
        assert.equal(dRes.ok, true);
        // 模拟收尾 LLM 长时间卡住直到收到 post_draw_deadline abort 信号
        await new Promise((resolve) => {
          if (opts.signal.aborted) return resolve();
          opts.signal.addEventListener('abort', resolve, { once: true });
        });
        return { text: '', aborted: true };
      },
    };

    const resFast = await executeInternalAurabotTurn({
      chatKey: 'group:3001',
      isGroup: true,
      groupId: '3001',
      userMessage: '帮我画个雪夜灯塔',
      imageGenEnabled: true,
      webSearchEnabled: false,
    }, {
      llm,
      loop: loopHungAfterDraw,
      store,
      config: { dataDir: dir, workspace: dir },
      postDrawTailBudgetMs: 500,
      turnBudgetMs: 4000,
      drawImage: async () => ({ ok: true, path: cjkSrc, model: 'mock-img', mode: 'img2img' }),
    });

    assert.equal(resFast.ok, true);
    assert.equal(resFast.postDrawFastFinish, true);
    assert.equal(Array.isArray(resFast.generatedImages), true);
    assert.equal(resFast.generatedImages.length, 1);
    assert.ok(/^[A-Za-z0-9._-]+$/.test(path.basename(resFast.generatedImages[0])), '含中文全角符号的原路径必须切换为安全 ASCII 副本路径');
    assert.equal(fs.existsSync(resFast.generatedImages[0]), true);
    assert.ok(resFast.reply.length > 0, '快速收尾必须给出自然兜底回复');

    // B) 生图成功后 AgentLoop 抛异常：Wave 3 统一契约严禁绕开 SessionStore 裸调 direct LlmClient，
    //    改为保留 generatedImages 并向 SessionStore 落盘一致的 assistant/image 收尾帧
    const asciiSrc = path.join(dir, 'clean-draw.png');
    fs.writeFileSync(asciiSrc, makePngBuffer(1024, 1024));
    const loopThrowAfterDraw = {
      llm,
      async turn(_sid, _onEv, opts) {
        await opts.tools.execute('qq_draw_image', { prompt: '海边日落' });
        throw new Error('upstream 502 after draw');
      },
    };
    const resFallbackOk = await executeInternalAurabotTurn({
      chatKey: 'group:3002',
      isGroup: true,
      groupId: '3002',
      userMessage: '画海边日落',
      imageGenEnabled: true,
      webSearchEnabled: false,
    }, {
      llm,
      loop: loopThrowAfterDraw,
      store,
      config: { dataDir: dir, workspace: dir },
      turnBudgetMs: 25000,
      drawImage: async () => ({ ok: true, path: asciiSrc, model: 'mock-img' }),
    });
    assert.equal(resFallbackOk.ok, true);
    assert.equal(resFallbackOk.degradedAfterDraw, true);
    assert.equal(resFallbackOk.reply, AURABOT_TURN_DEFAULTS.postDrawFallbackReply);
    assert.equal(resFallbackOk.generatedImages.length, 1);
    assert.ok(resFallbackOk.generatedImages[0].endsWith('clean-draw.png'));
    const closingFramesB = (store.load('ab-rust-group-3002')?.frames || [])
      .filter((f) => f && f.type === FRAME.ASSISTANT && Array.isArray(f.generatedImages) && f.generatedImages.length === 1);
    assert.equal(closingFramesB.length, 1, '生图后异常必须向 SessionStore 落盘一致的 assistant/image 收尾帧');

    // C) 即使降级直调 LlmClient 也报错，只要图已生成仍必须带图成功返回，绝不静默丢图
    const llmFail = makeStubLlm({
      async chat() { throw new Error('direct fallback also failed'); },
    });
    const resFallbackErr = await executeInternalAurabotTurn({
      chatKey: 'group:3003',
      isGroup: true,
      groupId: '3003',
      userMessage: '画星空',
      imageGenEnabled: true,
      webSearchEnabled: false,
    }, {
      llm: llmFail,
      loop: { ...loopThrowAfterDraw, llm: llmFail },
      store,
      config: { dataDir: dir, workspace: dir },
      turnBudgetMs: 25000,
      drawImage: async () => ({ ok: true, path: asciiSrc, model: 'mock-img' }),
    });
    assert.equal(resFallbackErr.ok, true);
    assert.equal(resFallbackErr.degradedAfterDraw, true);
    assert.equal(resFallbackErr.generatedImages.length, 1);
    assert.ok(resFallbackErr.reply.length > 0);
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

test('4. Real usage & cachedTokens telemetry captured from AgentLoop turn events (fixes all-zero token_usage)', async () => {
  const dir = makeTmpDir('as-v432-usage-');
  try {
    const store = new SessionStore(dir);
    const llm = makeStubLlm();
    const loopNoReturnUsage = {
      llm,
      async turn(_sid, onEvent) {
        // 真实 AgentLoop.turn 通过 onEvent 报告每步 usage，而最终 return { text, steps, maxSteps } 不含 usage
        if (typeof onEvent === 'function') {
          onEvent({
            kind: 'step_done',
            usage: { inputTokens: 12000, outputTokens: 120, cacheReadTokens: 10500, totalTokens: 12120 },
          });
          onEvent({
            kind: 'step_done',
            usage: { inputTokens: 12400, outputTokens: 80, cacheReadTokens: 11800, totalTokens: 12480 },
          });
        }
        return { text: '两步汇总完成', steps: 2, maxSteps: 6 };
      },
    };

    const res = await executeInternalAurabotTurn({
      chatKey: 'group:4001',
      isGroup: true,
      groupId: '4001',
      userMessage: '统计下 token',
    }, { llm, loop: loopNoReturnUsage, store, config: { dataDir: dir, workspace: dir } });

    assert.equal(res.ok, true);
    assert.equal(res.usage.promptTokens, 24400);
    assert.equal(res.usage.completionTokens, 200);
    assert.equal(res.usage.cachedTokens, 22300);
    assert.equal(res.usage.totalTokens, 24600);
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

test('5. Outbound image resilience: file:// -> base64:// fallback, 4MB size guard + compression hook, and unconfirmed tombstone non-retry', async () => {
  const dir = makeTmpDir('as-v432-outbox-img-');
  try {
    const smallImg = path.join(dir, 'small.png');
    fs.writeFileSync(smallImg, makePngBuffer(256, 256, 2048));
    const bigImg = path.join(dir, 'big.png');
    fs.writeFileSync(bigImg, makePngBuffer(1024, 1024, 30 * 1024)); // 30KB，用 maxBytes=16KB 测超限

    // A) prepareOutboundImageSegments 单元测试：超限无压缩拒绝 + 有压缩回调通过
    const segsBig = [{ type: 'image', data: { file: pathToFileURL(bigImg).href } }];
    const tooLarge = await prepareOutboundImageSegments(segsBig, { maxBytes: 16 * 1024 });
    assert.equal(tooLarge.ok, false);
    assert.equal(tooLarge.code, 'IMAGE_PAYLOAD_TOO_LARGE');

    const compressedOk = await prepareOutboundImageSegments(segsBig, {
      maxBytes: 16 * 1024,
      compressImage: async () => makePngBuffer(512, 512, 512),
    });
    assert.equal(compressedOk.ok, true);
    assert.equal(compressedOk.convertedCount, 1);
    assert.ok(compressedOk.segments[0].data.file.startsWith('base64://'));

    // B) dispatchOutbound：首次 file:// 路径发送被网关明确拒收 -> 自动转 base64:// 重试成功
    const sentPayloads = [];
    const gatewayA = {
      async send(chatId, segments, opts) {
        sentPayloads.push({ chatId, segments, opts });
        if (sentPayloads.length === 1) {
          return { ok: false, code: 'ONEBOT_FILE_PATH_REJECTED', error: 'file path inaccessible in container' };
        }
        return { ok: true, messageId: '998877' };
      },
    };
    const bridgeA = createPresenceCoordinationBridge({ dataDir: dir, coreOutbox: gatewayA, persist: true });
    const resFallback = await bridgeA.dispatchOutbound({
      channelId: 'qq_onebot',
      chatId: 'group:5001',
      kind: 'message',
      action: 'send_group_msg',
      segments: [{ type: 'image', data: { file: smallImg } }],
      idempotencyKey: 'img-send-1',
    });
    assert.equal(resFallback.ok, true);
    assert.equal(resFallback.state, 'sent');
    assert.equal(resFallback.delivered, true);
    assert.equal(resFallback.record.deliveryFallback, 'base64');
    assert.equal(sentPayloads.length, 2);
    assert.equal(sentPayloads[0].segments[0].data.file, smallImg);
    assert.ok(sentPayloads[1].segments[0].data.file.startsWith('base64://'));

    // C) 超限未压缩时返回结构化 IMAGE_PAYLOAD_TOO_LARGE（绝不静默吞错）
    const gatewayReject = {
      async send() { return { ok: false, code: 'PATH_REJECTED' }; },
    };
    const bridgeTooBig = createPresenceCoordinationBridge({
      dataDir: dir,
      coreOutbox: gatewayReject,
      persist: false,
      imageDelivery: { maxBytes: 16 * 1024 },
    });
    const resTooBig = await bridgeTooBig.dispatchOutbound({
      channelId: 'qq_onebot',
      chatId: 'group:5002',
      kind: 'message',
      action: 'send_group_msg',
      segments: [{ type: 'image', data: { file: bigImg } }],
      idempotencyKey: 'img-send-big',
    });
    assert.equal(resTooBig.ok, false);
    assert.equal(resTooBig.state, 'failed');
    assert.equal(resTooBig.code, 'IMAGE_PAYLOAD_TOO_LARGE');

    // D) 首次返回 unconfirmed 墓碑时绝不触发自动重试（0 次二次联网）
    let unconfirmedCalls = 0;
    const gatewayUnc = {
      async send() {
        unconfirmedCalls += 1;
        return { ok: false, unconfirmed: true, state: 'unconfirmed' };
      },
    };
    const bridgeUnc = createPresenceCoordinationBridge({ dataDir: dir, coreOutbox: gatewayUnc, persist: false });
    const resUnc = await bridgeUnc.dispatchOutbound({
      channelId: 'qq_onebot',
      chatId: 'group:5003',
      kind: 'message',
      action: 'send_group_msg',
      segments: [{ type: 'image', data: { file: smallImg } }],
      idempotencyKey: 'img-send-unc',
    });
    assert.equal(resUnc.state, 'unconfirmed');
    assert.equal(unconfirmedCalls, 1, 'unconfirmed 墓碑严禁自动重试');
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

test('6. Presence lease fast-verify eliminates per-message leases.json fsync storm while keeping renew & corrupt fail-closed', async () => {
  const dir = makeTmpDir('as-v432-lease-');
  let clock = Date.UTC(2026, 11, 18, 12, 0, 0);
  const now = () => clock;
  const authSecret = 'v432-test-token-001';

  try {
    const saved = savePresenceConfig({
      dataDir: dir,
      now,
      allowSecretStorage: true,
      patch: {
        enabled: true,
        channels: {
          qq_onebot: {
            kind: 'qq_onebot',
            enabled: true,
            runtime: 'rust_connector',
          },
        },
      },
    });
    assert.equal(saved.ok, true);

    const leaseManager = createChannelLeaseManager({ dataDir: dir, now, defaultTtlMs: 30_000, persist: true });
    let sendCount = 0;
    const bridge = createPresenceCoordinationBridge({
      dataDir: dir,
      now,
      persist: true,
      coreOutbox: {
        async send() {
          sendCount += 1;
          return { ok: true, messageId: String(1000 + sendCount) };
        },
      },
    });

    const server = http.createServer(async (req, res) => {
      const p = new URL(req.url, 'http://127.0.0.1').pathname;
      const handled = await handlePresenceApi(req, res, p, {
        dataDir: dir,
        leaseManager,
        bridge,
        auth: authSecret,
        requireAuth: true,
        now,
      });
      if (!handled) {
        res.writeHead(404);
        res.end();
      }
    });
    await new Promise((resolve) => server.listen(0, '127.0.0.1', resolve));
    const { port } = server.address();
    const baseUrl = `http://127.0.0.1:${port}`;
    const headers = { 'X-Soul-Token': authSecret };

    try {
      const acq = await makeHttpReq(baseUrl, '/api/presence/leases/acquire', {
        method: 'POST',
        headers,
        body: { channelId: 'qq_onebot', runtime: 'rust_connector', instanceId: 'rust-1', ttlMs: 30_000 },
      });
      assert.equal(acq.status, 200);
      assert.equal(acq.json.ok, true);
      const { leaseEpoch, leaseHandle } = acq.json;

      const leasesPath = path.join(dir, 'presence', 'leases.json');
      const beforeDoc = JSON.parse(fs.readFileSync(leasesPath, 'utf8'));
      const beforeStoreVersion = beforeDoc.storeVersion;

      // 租约刚获取（剩余 > 50% TTL），连续发 3 条出站消息应走零写盘 verifyActiveLease，不递增 storeVersion
      clock += 2_000;
      for (let i = 0; i < 3; i++) {
        const d = await makeHttpReq(baseUrl, '/api/presence/outbox/dispatch', {
          method: 'POST',
          headers,
          body: {
            channelId: 'qq_onebot',
            runtime: 'rust_connector',
            instanceId: 'rust-1',
            leaseEpoch,
            leaseHandle,
            chatId: 'group:6001',
            content: `hello-${i}`,
            idempotencyKey: `fast-verify-${i}`,
          },
        });
        assert.equal(d.status, 200);
        assert.equal(d.json.state, 'sent');
      }
      const afterFastDoc = JSON.parse(fs.readFileSync(leasesPath, 'utf8'));
      assert.equal(afterFastDoc.storeVersion, beforeStoreVersion, '新鲜租约期 outbox/dispatch 不应触发冗余 leases.json 写盘');

      // 推进时钟至剩余不足 50% TTL（已过 18s / 30s），再发消息应自动顺带续期写盘
      clock += 16_000;
      const dRenew = await makeHttpReq(baseUrl, '/api/presence/outbox/dispatch', {
        method: 'POST',
        headers,
        body: {
          channelId: 'qq_onebot',
          runtime: 'rust_connector',
          instanceId: 'rust-1',
          leaseEpoch,
          leaseHandle,
          chatId: 'group:6001',
          content: 'trigger-renew',
          idempotencyKey: 'fast-verify-renew',
        },
      });
      assert.equal(dRenew.status, 200);
      const afterRenewDoc = JSON.parse(fs.readFileSync(leasesPath, 'utf8'));
      assert.equal(afterRenewDoc.storeVersion, beforeStoreVersion + 1, '剩余 TTL < 50% 时应顺带续期写盘');

      // 损坏 leases.json 后 verifyActiveLease 必须严格 fail-closed 503 LEASE_STORE_CORRUPT
      fs.writeFileSync(leasesPath, '{not-valid-json', 'utf8');
      const dCorrupt = await makeHttpReq(baseUrl, '/api/presence/outbox/dispatch', {
        method: 'POST',
        headers,
        body: {
          channelId: 'qq_onebot',
          runtime: 'rust_connector',
          instanceId: 'rust-1',
          leaseEpoch,
          leaseHandle,
          chatId: 'group:6001',
          content: 'should-reject',
          idempotencyKey: 'corrupt-check',
        },
      });
      assert.equal(dCorrupt.status, 503);
      assert.equal(dCorrupt.json.code, 'LEASE_STORE_CORRUPT');
    } finally {
      await new Promise((resolve) => server.close(resolve));
    }
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

test('7. WS reconnect watchdog: exponential backoff, healthy reset, and zombie heartbeat detection', () => {
  let clock = 1_000_000;
  const scheduled = [];
  const reconnectEvents = [];
  const zombieEvents = [];
  let pings = 0;

  const wd = createWsReconnectWatchdog({
    baseDelayMs: 1000,
    maxDelayMs: 8000,
    factor: 2,
    jitterRatio: 0,
    heartbeatIntervalMs: 10_000,
    zombieTimeoutMs: 30_000,
    healthyResetMs: 20_000,
    now: () => clock,
    onReconnect: (ev) => reconnectEvents.push(ev),
    onPing: () => { pings += 1; },
    onZombieDetected: (ev) => zombieEvents.push(ev),
    scheduleTimeout: (fn, ms) => {
      const item = { fn, ms, cleared: false };
      scheduled.push(item);
      return item;
    },
    clearScheduledTimeout: (item) => { if (item) item.cleared = true; },
    scheduleInterval: () => ({ id: 'iv' }),
    clearScheduledInterval: () => {},
  });

  // 连续断连：退避严格按 1000 -> 2000 -> 4000 -> 8000 -> 8000（封顶）增长
  assert.equal(wd.markDisconnected('net_err').delayMs, 1000);
  assert.equal(wd.markDisconnected('net_err').delayMs, 2000);
  assert.equal(wd.markDisconnected('net_err').delayMs, 4000);
  assert.equal(wd.markDisconnected('net_err').delayMs, 8000);
  assert.equal(wd.markDisconnected('net_err').delayMs, 8000);

  // 触发最近一次重连定时器
  const lastTimer = scheduled[scheduled.length - 1];
  lastTimer.fn();
  assert.equal(reconnectEvents.length, 1);
  assert.equal(reconnectEvents[0].attempt, 5);

  // 重连成功并保持活跃超过 healthyResetMs，退避归零
  wd.markConnected();
  clock += 10_000;
  const okTick1 = wd.tick();
  assert.equal(okTick1.zombie, false);
  assert.equal(pings, 1);
  wd.markActivity();

  clock += 15_000; // 已稳定连接 25s >= 20s healthyResetMs，距上次活动 15s < 30s zombieTimeoutMs
  const okTick2 = wd.tick();
  assert.equal(okTick2.zombie, false);
  assert.equal(wd.getState().attempt, 0, '稳定连接满 healthyResetMs 后退避计数必须归零');

  // 长时间无任何消息/pong，超过 zombieTimeoutMs 触发僵尸检测并自动调度首次退避重连 (1000ms)
  clock += 35_000;
  const zTick = wd.tick();
  assert.equal(zTick.zombie, true);
  assert.equal(zombieEvents.length, 1);
  assert.equal(zTick.scheduled.delayMs, 1000);
  assert.equal(wd.getState().state, 'reconnecting');

  wd.stop();
  assert.equal(wd.getState().state, 'stopped');
});
