// src/web/routes/llm-routes.mjs — Auto-extracted domain routes from src/web/server.mjs
// Preserves exact behavior of server.mjs lines 5203–5711.

export async function handleLlmDomainRoutes(req, res, p, url, ctx) {
  if (!(p === '/api/llm/provider-models' || p === '/api/llm/probe-models' || p === '/api/llm/custom-providers')) return false;
  const { MAX_MODEL_ID_LEN, actualPort, appRoot, config, configFile, execSecretStore, extractContextWindowFromModelEntry, extractUpstreamModelProfile, fs, isLoopbackReq, isValidProviderId, json, llm, normalizeDpapiProviderId, normalizeModelOverrideEntry, normalizeProviderModels, readBody, readConfigFile, reloadLlmFromConfigDisk, resolveProviderPreset, safeErrorText, secretStorePath, secretStoreRunner, validateCustomProviderBaseUrl, validateProbeBaseUrl, withConfigWriteLock, writeFileAtomic } = ctx;

      // —— 保存指定供应商的模型清单（POST /api/llm/provider-models）——
      if (p === '/api/llm/provider-models' && req.method === 'POST') {
        if (!isLoopbackReq(req)) return json(res, 403, { ok: false, error: '只接受本机操作' });
        const body = await readBody(req);
        const providerId = String((body && body.provider) || '').trim();
        if (!isValidProviderId(providerId)) {
          return json(res, 400, { ok: false, error: 'provider ID 格式不合法（须为小写字母/数字开头，仅含小写字母、数字、_、-，1~48 位）' });
        }
        const parsedModels = normalizeProviderModels(body && body.models);
        if (!parsedModels.ok) return json(res, 400, { ok: false, error: parsedModels.error });
        const models = parsedModels.models;
        const modelSet = new Set(models);
        const replaceOverrides = Boolean(body && body.replaceOverrides === true);

        return await withConfigWriteLock(configFile(), async () => {
        const before = readConfigFile();
        if (before.error) return json(res, 500, { ok: false, error: before.error });
        const next = structuredClone((before.data && typeof before.data === 'object') ? before.data : {});
        next.llm = (next.llm && typeof next.llm === 'object' && !Array.isArray(next.llm)) ? next.llm : {};
        const prevDict = (next.llm.providers && typeof next.llm.providers === 'object' && !Array.isArray(next.llm.providers))
          ? next.llm.providers
          : {};
        const dict = { ...prevDict };
        const prev = Object.prototype.hasOwnProperty.call(dict, providerId) && dict[providerId] && typeof dict[providerId] === 'object'
          ? dict[providerId]
          : {};

        // ★ P0-2：除非 replaceOverrides === true，先继承 prev.modelOverrides 中仍在 models 列表里的已有覆写
        const mergedOverrides = {};
        if (!replaceOverrides) {
          if (Array.isArray(prev.models)) {
            for (const item of prev.models) {
              if (!item || typeof item !== 'object') continue;
              const norm = normalizeModelOverrideEntry(item, { maxIdLen: MAX_MODEL_ID_LEN });
              if (norm && !norm.error && norm.id && modelSet.has(norm.id) && norm.hasCustomOverride) {
                const cleanObj = { ...norm };
                delete cleanObj.hasCustomOverride;
                mergedOverrides[norm.id] = cleanObj;
              }
            }
          }
          if (prev.modelOverrides && typeof prev.modelOverrides === 'object' && !Array.isArray(prev.modelOverrides)) {
            for (const [mid, ov] of Object.entries(prev.modelOverrides)) {
              if (!ov || typeof ov !== 'object') continue;
              const norm = normalizeModelOverrideEntry({ ...ov, id: ov.id || mid }, { maxIdLen: MAX_MODEL_ID_LEN });
              if (norm && !norm.error && norm.id && modelSet.has(norm.id)) {
                const cleanObj = { ...norm };
                delete cleanObj.hasCustomOverride;
                mergedOverrides[norm.id] = cleanObj;
              }
            }
          }
        }
        // 叠入本次 body.models 数组内携带的对象覆写
        for (const [mid, ov] of Object.entries(parsedModels.modelOverrides || {})) {
          if (!ov || typeof ov !== 'object') continue;
          const cleanObj = { ...ov };
          delete cleanObj.hasCustomOverride;
          mergedOverrides[mid] = cleanObj;
        }
        // 按 key 合并 body.modelOverrides；若显式传 null 则删除该模型覆写（恢复默认）
        if (body && body.modelOverrides && typeof body.modelOverrides === 'object' && !Array.isArray(body.modelOverrides)) {
          for (const [mid, ov] of Object.entries(body.modelOverrides)) {
            const cleanMid = String(mid || '').trim();
            if (!cleanMid) continue;
            if (ov === null) {
              delete mergedOverrides[cleanMid];
              continue;
            }
            if (typeof ov !== 'object' || Array.isArray(ov)) continue;
            const norm = normalizeModelOverrideEntry({ ...ov, id: ov.id || cleanMid }, { maxIdLen: MAX_MODEL_ID_LEN });
            if (norm && !norm.error && norm.id) {
              const cleanObj = { ...norm };
              delete cleanObj.hasCustomOverride;
              mergedOverrides[norm.id] = cleanObj;
            }
          }
        }
        const entries = models.map((mid) => (
          Object.prototype.hasOwnProperty.call(mergedOverrides, mid) ? mergedOverrides[mid] : mid
        ));

        const isCurrentActive = String(next.llm.provider || '').trim() === providerId;
        const requestedDefaultModel = (body && typeof body.defaultModel === 'string' && body.defaultModel.trim())
          ? body.defaultModel.trim()
          : '';
        const resolvedDefaultModel = String(
          requestedDefaultModel || prev.defaultModel || prev.model || (isCurrentActive && next.llm.model ? next.llm.model : '')
        ).trim();
        dict[providerId] = {
          ...prev,
          provider: providerId,
          ...(isCurrentActive && !prev.protocol && next.llm.protocol ? { protocol: next.llm.protocol } : {}),
          ...(isCurrentActive && !prev.baseUrl && next.llm.baseUrl ? { baseUrl: next.llm.baseUrl } : {}),
          ...(isCurrentActive && !prev.apiKeyRef && next.llm.apiKeyRef ? { apiKeyRef: next.llm.apiKeyRef } : {}),
          ...(resolvedDefaultModel ? { defaultModel: resolvedDefaultModel, model: resolvedDefaultModel } : {}),
          models: entries,
          modelOverrides: mergedOverrides,
          ...(prev.createdAt ? {} : { modelsUpdatedAt: Date.now() }),
        };
        next.llm.providers = dict;
        if (body && body.setGlobalDefault === true && resolvedDefaultModel) {
          const preset = resolveProviderPreset(providerId);
          next.llm.provider = providerId;
          next.llm.model = resolvedDefaultModel;
          const targetProto = String(dict[providerId].protocol || (preset && preset.protocol) || '').trim().toLowerCase();
          if (targetProto) next.llm.protocol = targetProto;
          const targetBase = String(dict[providerId].baseUrl || (preset && preset.baseUrl) || '').trim();
          if (targetBase) next.llm.baseUrl = targetBase;
          const targetKeyRef = String(dict[providerId].apiKeyRef || (preset && preset.keyless ? '' : ('dpapi:' + providerId))).trim();
          if (targetKeyRef) next.llm.apiKeyRef = targetKeyRef;
        }

        try {
          await writeFileAtomic(before.file, JSON.stringify(next, null, 2) + '\n');
        } catch (e) {
          return json(res, 500, { ok: false, error: '写入失败：' + safeErrorText(e) });
        }
        const hotReloaded = await reloadLlmFromConfigDisk(before.file);
        return json(res, 200, {
          ok: true,
          provider: providerId,
          models,
          modelOverrides: mergedOverrides,
          count: models.length,
          hotReloaded,
        });
        });
      }

      // —— 探测端点可用模型清单（POST /api/llm/probe-models，反 SSRF + 同源密钥隔离 + Gemini Header 鉴权）——
      if (p === '/api/llm/probe-models' && req.method === 'POST') {
        if (!isLoopbackReq(req)) return json(res, 403, { ok: false, error: '只接受本机操作' });
        const body = await readBody(req);
        const protocol = String((body && body.protocol) || 'openai').trim().toLowerCase();
        if (protocol !== 'openai' && protocol !== 'anthropic' && protocol !== 'gemini') {
          return json(res, 400, { ok: false, error: '协议只能是 openai / anthropic / gemini' });
        }
        const probeCheck = await validateProbeBaseUrl(body && body.baseUrl, { selfPort: Number(actualPort) || Number(config && config.port) || 0 });
        if (!probeCheck.ok) {
          return json(res, 400, { ok: false, error: probeCheck.error });
        }

        // ★ 绝不回退到全局 config.llm.apiKey！仅当显式指定 provider 且目标 origin 与该供应商已配置 baseUrl 的 origin 严格一致时才注入其已存密钥
        let apiKey = String((body && body.apiKey) || '').trim();
        if (!apiKey) {
          const provId = String((body && body.provider) || '').trim();
          if (provId && isValidProviderId(provId)) {
            let savedSpec = null;
            if (llm && llm.providers && typeof llm.providers.get === 'function' && llm.providers.has(provId)) {
              savedSpec = llm.providers.get(provId);
            } else if (config && config.llm && config.llm.providers && typeof config.llm.providers === 'object'
              && Object.prototype.hasOwnProperty.call(config.llm.providers, provId)) {
              savedSpec = config.llm.providers[provId];
            } else if (config && config.llm && String(config.llm.provider || '').trim() === provId) {
              savedSpec = {
                baseUrl: config.llm.baseUrl || (resolveProviderPreset(provId) && resolveProviderPreset(provId).baseUrl) || '',
                apiKey: config.llm.apiKey || '',
              };
            }
            if (savedSpec && typeof savedSpec === 'object' && typeof savedSpec.apiKey === 'string' && savedSpec.apiKey.trim()) {
              const savedBaseRaw = String(savedSpec.baseUrl || (resolveProviderPreset(provId) && resolveProviderPreset(provId).baseUrl) || '').trim();
              if (savedBaseRaw) {
                try {
                  const savedOrigin = new URL(savedBaseRaw).origin;
                  if (savedOrigin === probeCheck.origin) {
                    apiKey = savedSpec.apiKey.trim();
                  }
                } catch { /* 无法确认 origin 严格一致 → 不注入任何密钥 */ }
              }
            }
          }
        }

        const redactProbeErr = (rawErr) => {
          let s = safeErrorText(rawErr);
          if (apiKey && apiKey.length >= 4) s = s.split(apiKey).join('***');
          return s;
        };

        const headers = { Accept: 'application/json' };
        let targetUrl = '';
        if (protocol === 'anthropic') {
          targetUrl = probeCheck.cleanBaseUrl.endsWith('/v1')
            ? (probeCheck.cleanBaseUrl + '/models')
            : (probeCheck.cleanBaseUrl + '/v1/models');
          if (apiKey) {
            headers['x-api-key'] = apiKey;
            headers['anthropic-version'] = '2023-06-01';
          }
        } else if (protocol === 'gemini') {
          // ★ Gemini 密钥一律走 x-goog-api-key 请求头，绝不拼进 ?key= 查询串
          targetUrl = probeCheck.cleanBaseUrl.endsWith('/v1beta')
            ? (probeCheck.cleanBaseUrl + '/models')
            : (probeCheck.cleanBaseUrl + '/v1beta/models');
          if (apiKey) {
            headers['x-goog-api-key'] = apiKey;
          }
        } else {
          targetUrl = probeCheck.cleanBaseUrl + '/models';
          if (apiKey) {
            headers['Authorization'] = 'Bearer ' + apiKey;
          }
        }

        const epUrl = new URL(targetUrl);
        epUrl.username = '';
        epUrl.password = '';
        epUrl.search = '';
        epUrl.hash = '';
        const safeEndpoint = epUrl.toString();

        let resp;
        try {
          resp = await fetch(targetUrl, {
            method: 'GET',
            headers,
            redirect: 'error',
            signal: AbortSignal.timeout(12000),
          });
        } catch (e) {
          return json(res, 200, {
            ok: false,
            error: '连不上：' + redactProbeErr(e),
            endpoint: safeEndpoint,
            hint: '检查 Base URL 是否可达（已禁止自动重定向与受限地址探测）',
          });
        }
        const readRespBounded = async (response, maxBytes = 2 * 1024 * 1024) => {
          if (!response || !response.body || typeof response.body.getReader !== 'function') {
            const txt = await response.text();
            if (Buffer.byteLength(txt, 'utf8') > maxBytes) throw new Error('PROBE_BODY_TOO_LARGE');
            return txt;
          }
          const reader = response.body.getReader();
          const chunks = [];
          let total = 0;
          try {
            while (true) {
              const { done, value } = await reader.read();
              if (done) break;
              if (value) {
                total += value.byteLength;
                if (total > maxBytes) {
                  try { await reader.cancel(); } catch {}
                  throw new Error('PROBE_BODY_TOO_LARGE');
                }
                chunks.push(Buffer.from(value));
              }
            }
          } finally {
            try { reader.releaseLock(); } catch {}
          }
          return Buffer.concat(chunks).toString('utf8');
        };
        if (!resp.ok) {
          const t = await readRespBounded(resp, 256 * 1024).catch((e) =>
            e && e.message === 'PROBE_BODY_TOO_LARGE' ? '[error body truncated >256KB]' : ''
          );
          return json(res, 200, {
            ok: false,
            error: '端点返回 HTTP ' + resp.status,
            detail: redactProbeErr(t),
            endpoint: safeEndpoint,
            hint: resp.status === 401 || resp.status === 403
              ? '鉴权没过 —— Key 可能不对，或这个端点不认这种鉴权头'
              : (resp.status === 404 ? '这个地址下没有 models 端点' : ''),
          });
        }
        let payload;
        try {
          const rawJson = await readRespBounded(resp, 2 * 1024 * 1024);
          payload = JSON.parse(rawJson);
        } catch (e) {
          const msg = e && e.message === 'PROBE_BODY_TOO_LARGE'
            ? '响应体超过 2MB 安全上限'
            : '返回的不是 JSON';
          return json(res, 200, { ok: false, error: msg, endpoint: safeEndpoint });
        }

        const rawList = Array.isArray(payload && payload.data)
          ? payload.data
          : (Array.isArray(payload && payload.models) ? payload.models : (Array.isArray(payload) ? payload : []));
        const ids = [];
        const modelProfiles = [];
        const seenIds = new Set();
        const probeProvId = String((body && (body.provider || body.providerId)) || '').trim();
        const modelWindows = {};
        for (const m of rawList) {
          const prof = extractUpstreamModelProfile(m, probeProvId);
          if (!prof || !prof.id) continue;
          const clean = prof.id;
          if (clean.length <= MAX_MODEL_ID_LEN && !seenIds.has(clean)) {
            seenIds.add(clean);
            ids.push(clean);
            modelProfiles.push(prof);
            const w = (prof.contextWindowSource === 'upstream' && Number(prof.contextWindow) >= 2048)
              ? Number(prof.contextWindow)
              : (typeof m === 'object' ? extractContextWindowFromModelEntry(m) : null);
            if (w) {
              modelWindows[clean] = w;
              if (llm && typeof llm.recordUpstreamContextWindow === 'function') {
                llm.recordUpstreamContextWindow(probeProvId, clean, w, probeCheck.cleanBaseUrl);
              }
            }
            if (ids.length >= 500) break;
          }
        }
        ids.sort();
        modelProfiles.sort((a, b) => a.id.localeCompare(b.id));
        return json(res, 200, {
          ok: true,
          models: ids,
          modelProfiles,
          modelWindows,
          count: ids.length,
          endpoint: safeEndpoint,
        });
      }

      // —— 自定义供应商：增 / 改 / 删（POST /api/llm/custom-providers，DPAPI 存密 + 原子写盘 + 热重载）——
      if (p === '/api/llm/custom-providers' && req.method === 'POST') {
        if (!isLoopbackReq(req)) return json(res, 403, { ok: false, error: '只接受本机操作' });
        const body = await readBody(req);
        const action = String((body && body.action) || 'save').trim().toLowerCase();
        if (action !== 'save' && action !== 'remove') {
          return json(res, 400, { ok: false, error: 'action 仅支持 save 或 remove' });
        }

        return await withConfigWriteLock(configFile(), async () => {
        const before = readConfigFile();
        if (before.error) return json(res, 500, { ok: false, error: before.error });
        const next = structuredClone((before.data && typeof before.data === 'object') ? before.data : {});
        next.llm = (next.llm && typeof next.llm === 'object' && !Array.isArray(next.llm)) ? next.llm : {};
        const prevDict = (next.llm.providers && typeof next.llm.providers === 'object' && !Array.isArray(next.llm.providers))
          ? next.llm.providers
          : {};
        const dict = { ...prevDict };

        if (action === 'remove') {
          const rid = String((body && body.id) || '').trim();
          if (!isValidProviderId(rid)) {
            return json(res, 400, { ok: false, error: 'id 格式不合法' });
          }
          if (resolveProviderPreset(rid)) {
            return json(res, 400, { ok: false, error: '不能删除内置供应商：' + rid });
          }
          if (!Object.prototype.hasOwnProperty.call(dict, rid)) {
            return json(res, 404, { ok: false, error: '没有这个自定义供应商' });
          }
          const existing = dict[rid];
          if (existing && typeof existing.apiKeyRef === 'string' && existing.apiKeyRef.startsWith('dpapi:')) {
            const slot = existing.apiKeyRef.slice(6).trim();
            const hasStore = typeof secretStoreRunner === 'function' || fs.existsSync(secretStorePath(appRoot()));
            if (slot && hasStore) {
              await execSecretStore(['delete', '--provider', slot]).catch(() => null);
            }
          }
          delete dict[rid];
        } else {
          const spec = (body && body.spec && typeof body.spec === 'object' && !Array.isArray(body.spec)) ? body.spec : {};
          const id = String(spec.id || '').trim();
          if (!isValidProviderId(id)) {
            return json(res, 400, { ok: false, error: 'id 必须以小写字母或数字开头，仅含小写字母/数字/_/-，1~48 位，且禁用保留键名' });
          }
          if (resolveProviderPreset(id)) {
            return json(res, 400, { ok: false, error: '不能占用内置供应商 id：' + id });
          }
          const name = String(spec.name || '').trim();
          if (!name || name.length > 80) {
            return json(res, 400, { ok: false, error: '名字不能为空且不超过 80 字符' });
          }
          const protocol = String(spec.protocol || 'openai').trim().toLowerCase();
          if (protocol !== 'openai' && protocol !== 'anthropic' && protocol !== 'gemini') {
            return json(res, 400, { ok: false, error: '协议只能是 openai / anthropic / gemini' });
          }
          const urlCheck = validateCustomProviderBaseUrl(spec.baseUrl);
          if (!urlCheck.ok) {
            return json(res, 400, { ok: false, error: urlCheck.error });
          }
          const modelId = String(spec.model || '').trim();
          if (modelId.length > MAX_MODEL_ID_LEN || /[\r\n\0]/.test(modelId)) {
            return json(res, 400, { ok: false, error: '默认模型名格式不合法' });
          }
          const prev = Object.prototype.hasOwnProperty.call(dict, id) && dict[id] && typeof dict[id] === 'object'
            ? dict[id]
            : null;
          let modelsList = [];
          let modelsEntries = [];
          let modelOverridesMap = {};
          if (spec.models !== undefined) {
            const parsedModels = normalizeProviderModels(spec.models);
            if (!parsedModels.ok) return json(res, 400, { ok: false, error: parsedModels.error });
            modelsList = parsedModels.models;
            modelsEntries = parsedModels.entries;
            modelOverridesMap = { ...(parsedModels.modelOverrides || {}) };
          } else if (prev && Array.isArray(prev.models) && prev.models.length > 0) {
            const parsedPrev = normalizeProviderModels(prev.models);
            if (parsedPrev.ok) {
              modelsList = parsedPrev.models;
              modelsEntries = parsedPrev.entries;
              modelOverridesMap = { ...(parsedPrev.modelOverrides || {}) };
            }
          }

          const allowedModelIds = new Set(modelsList);
          if (modelId) allowedModelIds.add(modelId);
          // ★ P0-2：若 spec.modelOverrides 未显式传入，保留 prev.modelOverrides 中仍在模型列表内的条目
          if (spec.modelOverrides === undefined) {
            if (prev && prev.modelOverrides && typeof prev.modelOverrides === 'object' && !Array.isArray(prev.modelOverrides)) {
              for (const [mid, ov] of Object.entries(prev.modelOverrides)) {
                if (!ov || typeof ov !== 'object') continue;
                const norm = normalizeModelOverrideEntry({ ...ov, id: ov.id || mid }, { maxIdLen: MAX_MODEL_ID_LEN });
                if (norm && !norm.error && norm.id && (allowedModelIds.size === 0 || allowedModelIds.has(norm.id))) {
                  if (!Object.prototype.hasOwnProperty.call(modelOverridesMap, norm.id)) {
                    const cleanObj = { ...norm };
                    delete cleanObj.hasCustomOverride;
                    modelOverridesMap[norm.id] = cleanObj;
                  }
                }
              }
            }
          } else if (spec.modelOverrides && typeof spec.modelOverrides === 'object' && !Array.isArray(spec.modelOverrides)) {
            for (const [mid, ov] of Object.entries(spec.modelOverrides)) {
              const cleanMid = String(mid || '').trim();
              if (!cleanMid) continue;
              if (ov === null) {
                delete modelOverridesMap[cleanMid];
                continue;
              }
              if (typeof ov !== 'object' || Array.isArray(ov)) continue;
              const norm = normalizeModelOverrideEntry({ ...ov, id: ov.id || cleanMid }, { maxIdLen: MAX_MODEL_ID_LEN });
              if (norm && !norm.error && norm.id) {
                const cleanObj = { ...norm };
                delete cleanObj.hasCustomOverride;
                modelOverridesMap[norm.id] = cleanObj;
              }
            }
          }
          if (modelsList.length > 0) {
            modelsEntries = modelsList.map((mid) => (
              Object.prototype.hasOwnProperty.call(modelOverridesMap, mid) ? modelOverridesMap[mid] : mid
            ));
          }
          const keyVal = String(spec.apiKey || '').trim();
          if (keyVal && (/\s/.test(keyVal) || keyVal.length > 512)) {
            return json(res, 400, { ok: false, error: 'API Key 不能包含空白字符且不超过 512 字符' });
          }

          let keyFields = {};
          if (keyVal) {
            const hasSecretStore = typeof secretStoreRunner === 'function' || fs.existsSync(secretStorePath(appRoot()));
            if (hasSecretStore) {
              const dpapiSlot = normalizeDpapiProviderId(id);
              if (!dpapiSlot) {
                return json(res, 400, { ok: false, error: '无法为该供应商推导合法 DPAPI 槽位名' });
              }
              const st = await execSecretStore(['set', '--provider', dpapiSlot], keyVal);
              if (!st || !st.ok) {
                return json(res, 400, { ok: false, error: '写不进 DPAPI：' + safeErrorText(st && st.error) });
              }
              keyFields = { apiKey: '', apiKeyRef: 'dpapi:' + dpapiSlot };
            } else {
              keyFields = { apiKey: keyVal, apiKeyRef: '' };
            }
          } else if (prev) {
            if (prev.apiKeyRef) {
              keyFields = { apiKey: '', apiKeyRef: prev.apiKeyRef };
            } else if (prev.apiKey) {
              keyFields = { apiKey: prev.apiKey };
            }
          }

          const finalModelId = modelId || String((prev && (prev.model || prev.defaultModel)) || '').trim();
          dict[id] = {
            provider: id,
            providerName: name,
            protocol,
            baseUrl: urlCheck.cleanBaseUrl,
            ...(finalModelId ? { model: finalModelId, defaultModel: finalModelId } : {}),
            ...(modelsEntries.length ? { models: modelsEntries } : {}),
            ...(Object.keys(modelOverridesMap).length ? { modelOverrides: modelOverridesMap } : {}),
            ...keyFields,
            enabled: true,
            custom: true,
            createdAt: (prev && Number(prev.createdAt)) || Date.now(),
          };
        }

        next.llm.providers = dict;
        try {
          await writeFileAtomic(before.file, JSON.stringify(next, null, 2) + '\n');
        } catch (e) {
          return json(res, 500, { ok: false, error: '写入失败：' + safeErrorText(e) });
        }
        const hotReloaded = await reloadLlmFromConfigDisk(before.file);
        return json(res, 200, {
          ok: true,
          action,
          providers: Object.keys(dict),
          hotReloaded,
          restartRequired: !hotReloaded,
          restartNote: hotReloaded
            ? '自定义供应商已原子落盘并原地热生效（无需重启）'
            : '自定义供应商已落盘，重启后生效',
        });
        });
      }


  return Boolean(res.writableEnded || res.headersSent);
}
