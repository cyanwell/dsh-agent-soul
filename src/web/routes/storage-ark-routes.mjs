// src/web/routes/storage-ark-routes.mjs — Auto-extracted domain routes from src/web/server.mjs
// Preserves exact behavior of server.mjs lines 3925–4081.

export async function handleStorageArkRoutes(req, res, p, url, ctx) {
  if (!(p === '/api/storage/health' || p === '/api/storage/maintain' || p.startsWith('/api/ark/'))) return false;
  const { HERE, Worker, appRoot, config, exportSoulArk, extractMetaPath, fs, importSoulArk, json, path, pathToFileURL, readBody, readonlyEnabled, resolveMetaDbPath, store, verifySoulArk } = ctx;

      // —— v2.0.0：四域分层存储健康体检与库维护 (/api/storage/health & /api/storage/maintain) ——
      // ★ 独立 worker_threads + 30s 单飞行缓存 + fast 大库零全表扫通道，严格保证 HTTP 主事件循环 0ms 阻塞
      if (!globalThis.__storageHealthCache) {
        globalThis.__storageHealthCache = { at: 0, key: '', statusCode: 200, payload: null, inflight: null };
      }
      if (p === '/api/storage/health' && (req.method === 'GET' || req.method === 'HEAD')) {
        const metaPath = extractMetaPath(resolveMetaDbPath(config));
        const libraryDir = metaPath ? path.dirname(metaPath) : null;
        const freshHealth = url.searchParams.get('fresh') === '1';
        const cacheKey = `${libraryDir || ''}::${metaPath || ''}`;
        const shc = globalThis.__storageHealthCache;

        if (!freshHealth && shc.payload && shc.key === cacheKey && Date.now() - shc.at < 30000) {
          const body = JSON.stringify(shc.payload);
          res.writeHead(shc.statusCode || 200, { 'Content-Type': 'application/json; charset=utf-8', 'Content-Length': Buffer.byteLength(body), 'Cache-Control': 'no-store' });
          return res.end(req.method === 'HEAD' ? undefined : body);
        }

        const runWorkerHealth = () => new Promise((resolve) => {
          if (!metaPath || !fs.existsSync(metaPath)) {
            return resolve({
              statusCode: 404,
              report: { ok: false, code: 'META_DB_NOT_FOUND', error: 'meta.sqlite not found at: ' + String(metaPath) },
            });
          }
          const workerUrl = pathToFileURL(path.resolve(HERE, '../db/storage-health-worker.mjs'));
          let settled = false;
          let worker = null;
          const finish = (out) => {
            if (settled) return;
            settled = true;
            clearTimeout(timer);
            if (worker) { try { worker.terminate(); } catch { /* ignore */ } }
            resolve(out);
          };
          const timer = setTimeout(() => {
            finish({
              statusCode: 504,
              report: { ok: false, code: 'STORAGE_HEALTH_TIMEOUT', error: '四域存储体检超时（25000ms），主事件循环未受阻塞' },
            });
          }, 25000);
          timer.unref?.();
          try {
            worker = new Worker(workerUrl, {
              workerData: { libraryDir, metaPath },
              execArgv: [],
            });
            worker.on('message', (msg) => {
              if (msg && msg.ok && msg.report) {
                const statusCode = msg.report.ok === false ? 503 : 200;
                finish({ statusCode, report: msg.report });
              } else {
                const statusCode = (msg && msg.code === 'META_DB_NOT_FOUND') ? 404 : 503;
                finish({ statusCode, report: { ok: false, code: (msg && msg.code) || 'STORAGE_HEALTH_ERROR', error: (msg && msg.error) || '四域存储体检失败' } });
              }
            });
            worker.on('error', (err) => {
              finish({
                statusCode: 503,
                report: { ok: false, code: 'STORAGE_HEALTH_WORKER_ERROR', error: String((err && err.message) || err).slice(0, 200) },
              });
            });
            worker.on('exit', (code) => {
              if (!settled) {
                finish({
                  statusCode: 503,
                  report: { ok: false, code: 'STORAGE_HEALTH_WORKER_EXIT', error: `存储体检工作线程异常退出 (${code})` },
                });
              }
            });
          } catch (err) {
            finish({
              statusCode: 503,
              report: { ok: false, code: 'STORAGE_HEALTH_SPAWN_ERROR', error: String((err && err.message) || err).slice(0, 200) },
            });
          }
        });

        let out;
        if (!freshHealth && shc.inflight && shc.key === cacheKey) {
          out = await shc.inflight;
        } else {
          const pReq = runWorkerHealth();
          shc.key = cacheKey;
          shc.inflight = pReq;
          try {
            out = await pReq;
            if (out && out.statusCode === 200 && out.report && out.report.ok !== false) {
              shc.at = Date.now();
              shc.statusCode = out.statusCode;
              shc.payload = out.report;
            }
          } finally {
            if (shc.inflight === pReq) shc.inflight = null;
          }
        }
        const body = JSON.stringify(out.report);
        res.writeHead(out.statusCode, { 'Content-Type': 'application/json; charset=utf-8', 'Content-Length': Buffer.byteLength(body), 'Cache-Control': 'no-store' });
        return res.end(req.method === 'HEAD' ? undefined : body);
      }
      if (p === '/api/storage/maintain' && req.method === 'POST') {
        if (readonlyEnabled()) {
          return json(res, 403, { ok: false, reason: 'UNAVAILABLE', code: 'SOUL_READONLY', error: '只读模式禁止执行库维护写操作' });
        }
        const metaPath = extractMetaPath(resolveMetaDbPath(config));
        if (!metaPath || !fs.existsSync(metaPath)) {
          return json(res, 404, { ok: false, error: '未找到 meta.sqlite' });
        }
        try {
          const { runDatabaseMaintenanceOffThread } = await import('../../db/maintenance-worker.mjs');
          const resMaint = await runDatabaseMaintenanceOffThread(metaPath, { vacuum: false });
          return json(res, 200, { ok: true, ...resMaint });
        } catch (err) {
          return json(res, 500, { ok: false, error: String((err && err.message) || err).slice(0, 200) });
        }
      }

      // —— v2.0.0：灵魂方舟 Soul Ark 一键脱敏打包 / 校验 / 恢复 (/api/ark/*) ——
      if (p === '/api/ark/verify' && (req.method === 'GET' || req.method === 'HEAD')) {
        const arkPath = String(url.searchParams.get('path') || '').trim();
        if (!arkPath) return json(res, 400, { ok: false, error: '缺 path 参数' });
        const result = verifySoulArk(arkPath);
        const body = JSON.stringify(result);
        res.writeHead(result.ok ? 200 : 400, { 'Content-Type': 'application/json; charset=utf-8', 'Content-Length': Buffer.byteLength(body), 'Cache-Control': 'no-store' });
        return res.end(req.method === 'HEAD' ? undefined : body);
      }
      if (p === '/api/ark/export' && req.method === 'POST') {
        if (readonlyEnabled()) {
          return json(res, 403, { ok: false, reason: 'UNAVAILABLE', code: 'SOUL_READONLY', error: '只读模式禁止导出落盘灵魂方舟' });
        }
        const body = await readBody(req);
        const outDir = String((body && body.outDir) || path.join(config.dataDir || appRoot(), 'soul-arks')).trim();
        const label = String((body && body.label) || '').trim();
        const metaPath = extractMetaPath(resolveMetaDbPath(config));
        const graphPath = metaPath ? path.join(path.dirname(metaPath), 'echo-graph.db') : null;
        const result = exportSoulArk({
          config,
          metaDb: metaPath && fs.existsSync(metaPath) ? metaPath : null,
          graphDb: graphPath && fs.existsSync(graphPath) ? graphPath : null,
          outDir,
          label,
        });
        return json(res, result.httpStatus || (result.ok ? 200 : 400), result);
      }
      if (p === '/api/ark/import' && req.method === 'POST') {
        if (readonlyEnabled()) {
          return json(res, 403, { ok: false, reason: 'UNAVAILABLE', code: 'SOUL_READONLY', error: '只读模式禁止执行灵魂方舟导入接口' });
        }
        const body = await readBody(req);
        const arkPath = String((body && body.arkPath) || '').trim();
        const targetDir = String((body && body.targetDir) || '').trim();
        const dryRun = Boolean(body && body.dryRun === true);
        if (!arkPath) return json(res, 400, { ok: false, error: '缺 arkPath' });
        const result = importSoulArk({ arkPath, targetDir: targetDir || path.join(config.dataDir || appRoot(), 'soul-ark-restored'), dryRun });
        return json(res, result.ok ? 200 : 400, result);
      }


  return Boolean(res.writableEnded || res.headersSent);
}
