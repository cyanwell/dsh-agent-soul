// src/web/routes/echo-routes.mjs — Auto-extracted domain routes from src/web/server.mjs
// Preserves exact behavior of server.mjs lines 3640–3748.

export async function handleEchoDomainRoutes(req, res, p, url, ctx) {
  if (!(p === '/api/echo/authority-view' || p === '/api/echo-live' || p.startsWith('/api/ledger/') || p.startsWith('/api/echo/') || p.startsWith('/api/waker') || ctx.isEchoQueryPath(p) || ctx.isWakerPath(req))) return false;
  const { OWNER_VIEWER, auth, cleanup, config, crypto, echoAuthorityView, echoLive, echoStore, fs, handleEchoQueryHttp, handleLedgerHttp, handleRerankerHttp, handleWakerApi, hmmDispatcher, hmmTracker, isEchoQueryPath, isLoopbackReq, isWakerPath, json, kernel, ledger, ledgerService, localLedger, memoryKernel, path, pulseDispatcher, readonlyEnabled, store, verifiedEchoCaller } = ctx;

      if (p === '/api/echo/authority-view' && req.method === 'GET') {
        // Explicit detailed read path: open read-only, serve one snapshot, then close.
        // Liveness health never enters this synchronous path.
        let snapshot = null;
        try { snapshot = typeof echoStore === 'function' ? echoStore() : echoStore; } catch { snapshot = null; }
        if (!snapshot || (typeof snapshot.echoSourceStatus !== 'function' && typeof snapshot.echoSourceStatusAsync !== 'function')) {
          return json(res, 503, { ok: false, code: 'ECHO_STORE_UNAVAILABLE', issue: 'database-not-wired' }, { 'Cache-Control': 'no-store' });
        }
        try {
          if (typeof snapshot.echoSourceStatusAsync === 'function') {
            const rawStatus = await snapshot.echoSourceStatusAsync();
            const asyncStore = { echoSourceStatus: () => rawStatus };
            return json(res, 200, echoAuthorityView({ store: asyncStore, echoLive }), { 'Cache-Control': 'no-store' });
          }
          return json(res, 200, echoAuthorityView({ store: snapshot, echoLive }), { 'Cache-Control': 'no-store' });
        } finally { try { if (typeof snapshot.close === 'function') snapshot.close(); } catch { /* read cleanup */ } }
      }
      if (p === '/api/echo-live' && req.method === 'GET') {
        if (!echoLive) return json(res, 200, { ok: false, enabled: false, reason: '本进程没有接 echoLive 器官' });
        return json(res, 200, Object.assign({ ok: true }, echoLive.view()));
      }

      // —— v1.5.0：《墨》SQLite 主动记忆账本 HTTP 路由 (/api/ledger/*) ——
      if (p.startsWith('/api/ledger/')) {
        const handled = await handleLedgerHttp(req, res, {
          ledgerService,
          getEchoStore: typeof echoStore === 'function' ? echoStore : () => echoStore,
          readonly: readonlyEnabled(),
        });
        if (handled) return;
      }

      // —— 唤醒台账 HTTP 路由 (/api/waker*) —— 与 core-entry 共享同一份 handleWakerApi
      if (isWakerPath(req)) {
        const handled = await handleWakerApi(req, res, {
          ledger,
          config,
          log: (m) => { if (!config || !config.quiet) console.log(m); },
        });
        if (handled) return;
      }

      // —— v1.5.0 / v2.0.0 / v3.0.0 / v4.5.1：真 ECHO 词/摘要/图检索、3D 星图拓扑、织网、候选《墨》、HMM 脉冲、GeneVault 4 重硬门禁与统一神经总线 (/api/echo/*) ——
      if (isEchoQueryPath(p)) {
        const resolveVaultTicketSecret = () => {
          const envSec = typeof process.env.ECHO_RSI_TICKET_SECRET === 'string'
            ? process.env.ECHO_RSI_TICKET_SECRET.trim()
            : '';
          if (envSec.length >= 16) return envSec;
          const dDir = config && config.dataDir ? String(config.dataDir).trim() : '';
          if (!dDir) return null;
          const secFile = path.join(dDir, 'echo-vault-ticket.secret');
          try {
            if (fs.existsSync(secFile)) {
              const disk = String(fs.readFileSync(secFile, 'utf8') || '').trim();
              if (disk.length >= 32) return disk;
            }
          } catch { /* fail-closed below */ }
          if (readonlyEnabled()) return null;
          try {
            fs.mkdirSync(dDir, { recursive: true });
            const generated = crypto.randomBytes(32).toString('hex');
            try {
              fs.writeFileSync(secFile, generated, { mode: 0o600, flag: 'wx' });
              return generated;
            } catch (e) {
              if (e && e.code === 'EEXIST') {
                const raced = String(fs.readFileSync(secFile, 'utf8') || '').trim();
                if (raced.length >= 32) return raced;
              }
            }
          } catch { /* fail-closed */ }
          return null;
        };
        const vaultTicketSecret = p==='/api/echo/evidence-review' ? null : resolveVaultTicketSecret();
        // 统一鉴权口径：与 /api/echo/v31/overview 一致，对观测端点强制要求有效 token
        if ((p === '/api/echo/kernel/status' || p === '/api/echo/darwin/status' || p === '/api/echo/hmm/state') && !auth.ok(req, url)) {
          return json(res, 401, {
            ok: false,
            code: 'AUTH_REQUIRED',
            error: '该接口需要鉴权 token（请通过 x-soul-token 或 Authorization: Bearer 提供）',
          }, { 'Cache-Control': 'no-store' });
        }
        const handled = await handleEchoQueryHttp(req, res, {
          ...(p === '/api/echo/hybrid-search' && verifiedEchoCaller() ? { viewer: OWNER_VIEWER } : {}),
          config,
          hmmTracker,
          hmmDispatcher: pulseDispatcher,
          echoKernel: memoryKernel,
          ledgerService: localLedger,
          auth,
          vaultTicketSecret,
          verifyVaultApproval: ({ req: vaultReq, ticket, digest }) => {
            // 4 重硬门禁：X-Soul-Token（外层+checkVaultAuth）+ 本机环回 + 同源持久化高熵 HMAC-SHA256 验签 + 人工确认/CAS
            if (!isLoopbackReq(vaultReq)) return false;
            if (!vaultTicketSecret || !ticket || typeof ticket.signature !== 'string' || !/^[0-9a-f]{64}$/i.test(ticket.signature)) {
              return false;
            }
            if (typeof digest !== 'string' || !/^[0-9a-f]{64}$/i.test(digest)) return false;
            const expectedSig = crypto.createHmac('sha256', vaultTicketSecret).update(digest, 'utf8').digest();
            const actualSig = Buffer.from(ticket.signature, 'hex');
            return actualSig.length === expectedSig.length && crypto.timingSafeEqual(actualSig, expectedSig);
          },
          readonly: readonlyEnabled(),
        });
        if (handled) return;
      }
      if (p.startsWith('/api/echo/reranker/') && await handleRerankerHttp(req, res, { config, dataDir: config.dataDir, auth, isLoopbackReq, readonly: readonlyEnabled() })) return;


  return Boolean(res.writableEnded || res.headersSent);
}
