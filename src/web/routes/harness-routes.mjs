// src/web/routes/harness-routes.mjs — Auto-extracted domain routes from src/web/server.mjs
// Preserves exact behavior of server.mjs lines 3780–3924.

export async function handleHarnessDomainRoutes(req, res, p, url, ctx) {
  if (!(p === '/api/vms' || p.startsWith('/api/vms/') || p.startsWith('/api/harness/') || p === '/api/model/global' || p === '/api/model/follow-host')) return false;
  const { appRoot, auth, classifyHttp, codingRepoRoot, config, configFile, fs, handleHarnessApi, handleVmHttp, harnessRuntime, hasForbiddenQueryToken, http, isHeaderAuthorized, isLoopbackReq, json, path, pluginHost, readBody, readonlyEnabled, rejection, reloadLlmFromConfigDisk, store } = ctx;

      // —— v4.5.0：Soul VM 轻量内置虚拟机控制面 (/api/vms/*，强制回环 + 写面与截屏 X-Soul-Token 401 + SOUL_READONLY 403) ——
      if (p === '/api/vms' || p.startsWith('/api/vms/')) {
        if (!isLoopbackReq(req)) {
          return json(res, 403, { ok: false, code: 'LOOPBACK_ONLY', error: 'Soul VM 控制面仅允许本机回环访问' }, { 'Cache-Control': 'no-store' });
        }
        const isVmScreenCapture = /^\/api\/vms\/[^/]+\/screen\.png$/.test(p);
        const vmIsWrite = (req.method !== 'GET' && req.method !== 'HEAD') || isVmScreenCapture;
        if (vmIsWrite) {
          if (hasForbiddenQueryToken(url)) {
            return json(res, 401, {
              ok: false,
              code: 'QUERY_TOKEN_FORBIDDEN',
              error: '禁止通过 URL 查询参数传递认证凭据，请使用 X-Soul-Token 请求头',
            }, { 'Cache-Control': 'no-store' });
          }
          if (!isHeaderAuthorized(req)) {
            return json(res, 401, {
              ok: false,
              code: 'UNAUTHORIZED',
              error: 'missing-or-bad-token',
              hint: 'Soul VM 写与截屏接口需要通过 X-Soul-Token 或 Authorization: Bearer 请求头提供有效宿主鉴权 token',
            }, { 'Cache-Control': 'no-store' });
          }
          if (readonlyEnabled()) {
            return json(res, 403, rejection('http', classifyHttp(req.method, p), { method: req.method, path: p }), { 'Cache-Control': 'no-store' });
          }
        }
        const vmDataDir = (config && config.dataDir) || process.env.AGENT_SOUL_DATA || path.join(appRoot(), 'data');
        const vmHandled = await handleVmHttp(req, res, {
          pathname: p,
          dataDir: vmDataDir,
          readBody,
          json,
        });
        if (vmHandled) return;
      }

      // —— v4.3.2 Wave 11 / v4.5.0：Harness 重启就绪度、排空控制、工作区巡检与项目执行账本 (/api/harness/{readiness,drain,workspace,projects}) ——
      if (p === '/api/harness/readiness' || p === '/api/harness/drain' || p === '/api/harness/workspace' || p === '/api/harness/projects') {
        if (await handleHarnessApi(req, res, p, { harnessRuntime, pluginHost, workspace: codingRepoRoot, dataDir: (config && config.dataDir) || null, auth })) return;
      }

      // —— v2.0.0：内置 Harness 六槽位/前缀缓存遥测与会话模型/思考强度 (/api/harness/engine & /api/harness/model) ——
      if (p === '/api/harness/engine' && (req.method === 'GET' || req.method === 'HEAD')) {
        const sid = String(url.searchParams.get('sessionId') || '').trim();
        const snap = (harnessRuntime && typeof harnessRuntime.getSessionEngineSnapshot === 'function')
          ? harnessRuntime.getSessionEngineSnapshot(sid)
          : { ok: true, sessionId: sid || null, active: false, cache: null, sixSlotBreakdown: null, subtasks: [] };
        const body = JSON.stringify(snap);
        res.writeHead(200, { 'Content-Type': 'application/json; charset=utf-8', 'Content-Length': Buffer.byteLength(body), 'Cache-Control': 'no-store' });
        return res.end(req.method === 'HEAD' ? undefined : body);
      }
      if (p === '/api/harness/model' && req.method === 'POST') {
        if (readonlyEnabled()) {
          return json(res, 403, { ok: false, reason: 'UNAVAILABLE', code: 'SOUL_READONLY', error: '只读模式禁止修改会话模型配置' });
        }
        const body = await readBody(req);
        const sid = String((body && body.sessionId) || '').trim();
        if (!sid) return json(res, 400, { ok: false, error: '缺 sessionId' });
        const patch = {};
        if (body.provider !== undefined) patch.provider = String(body.provider || '').trim();
        if (body.model !== undefined) patch.model = String(body.model || '').trim();
        if (body.reasoningEffort !== undefined) {
          patch.reasoningEffort = body.reasoningEffort;
        }
        if (harnessRuntime && typeof harnessRuntime.setSessionModelConfig === 'function') {
          const updated = harnessRuntime.setSessionModelConfig(sid, patch);
          return json(res, updated && updated.ok === false ? 400 : 200, updated);
        }
        return json(res, 503, { ok: false, error: 'harnessRuntime 尚未就绪' });
      }

      // —— 一键全局模型同步 & aurabot 跟随宿主模型（打通 核心config.llm ↔ 会话覆盖 ↔ aurabot 三处存储）——
      if ((p === '/api/model/global' || p === '/api/model/follow-host') && req.method === 'POST') {
        if (!auth.ok(req, url)) {
          return json(res, 401, {
            ok: false,
            code: 'AUTH_REQUIRED',
            error: '该接口需要鉴权 token（请通过 x-soul-token 或 Authorization: Bearer 提供）',
          }, { 'Cache-Control': 'no-store' });
        }
        if (readonlyEnabled()) {
          return json(res, 403, { ok: false, reason: 'UNAVAILABLE', code: 'SOUL_READONLY', error: '只读模式禁止修改全局模型配置' });
        }
        try {
          const body = (await readBody(req)) || {};
          const isFollow = p === '/api/model/follow-host' || body.mode === 'follow-host';
          const { syncGlobalModel } = await import('../../harness/global-model-sync.mjs');
          const resolveCanonical = (targetPath) => {
            let cur = path.resolve(targetPath);
            const suffix = [];
            while (!fs.existsSync(cur)) {
              const parent = path.dirname(cur);
              if (parent === cur) break;
              suffix.unshift(path.basename(cur));
              cur = parent;
            }
            let base = cur;
            try { base = fs.realpathSync(cur); } catch { base = path.resolve(cur); }
            return suffix.length ? path.join(base, ...suffix) : base;
          };
          const allowedRoots = [
            resolveCanonical(appRoot()),
            config && config.dataDir ? resolveCanonical(config.dataDir) : null,
          ].filter(Boolean);
          const isInsideAllowedRoot = (candidate) => {
            const resolved = resolveCanonical(candidate);
            return allowedRoots.some((root) => resolved === root || resolved.startsWith(root + path.sep));
          };
          let customAbFile = null;
          if (typeof body.aurabotConfigFile === 'string' && body.aurabotConfigFile.trim()) {
            const rawCandidate = path.resolve(body.aurabotConfigFile.trim());
            if (!isInsideAllowedRoot(rawCandidate)) {
              return json(res, 400, { ok: false, code: 'INVALID_CONFIG_PATH', error: 'aurabotConfigFile 必须位于应用目录或 dataDir 内' });
            }
            customAbFile = rawCandidate;
          }
          const abCandidates = [
            customAbFile,
            process.env.AURABOT_CONFIG_FILE ? path.resolve(process.env.AURABOT_CONFIG_FILE) : null,
            config && config.dataDir ? path.join(config.dataDir, 'aurabot', 'config.json') : null,
            path.join(appRoot(), 'data', 'aurabot', 'config.json'),
          ].filter(Boolean);
          const abFile = abCandidates.find((f) => fs.existsSync(f)) || abCandidates[0];
          const result = await syncGlobalModel({
            mode: isFollow ? 'follow-host' : 'fixed',
            model: body.model,
            provider: body.provider,
            reasoningEffort: body.reasoningEffort,
            sessionOverridePolicy: body.sessionOverridePolicy === 'clear' ? 'clear' : (isFollow ? 'clear' : 'unify'),
            mainConfigFile: configFile(),
            aurabotConfigFile: abFile,
            harnessRuntime,
            reloadCoreLlm: async () => {
              if (typeof reloadLlmFromConfigDisk === 'function') {
                await reloadLlmFromConfigDisk(configFile());
              }
            },
          });
          return json(res, result.ok ? 200 : 500, result);
        } catch (e) {
          return json(res, 500, { ok: false, error: String((e && e.message) || e) });
        }
      }


  return Boolean(res.writableEnded || res.headersSent);
}
