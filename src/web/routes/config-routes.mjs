// src/web/routes/config-routes.mjs — Auto-extracted domain routes from src/web/server.mjs
// Preserves exact behavior of server.mjs lines 4641–5118.

export async function handleConfigRoutes(req, res, p, url, ctx) {
  if (!(p === '/api/config')) return false;
  const { CFG_FIELD_INDEX, DEFAULTS, HOT_RELOAD_GROUPS, UPDATE_PREFS_FILENAME, autonomy, buildConfigView, config, configFile, describeApiKeyRef, displayOf, dualUpdateRouter, execSecretStore, getIn, isFieldHotReloadable, isSensitiveField, isValidProviderId, json, llm, loadConfig, loadUpdatePrefs, normalizeDpapiProviderId, normalizeField, path, readBody, readConfigFile, resolvePath, resolveProviderPreset, safeDisplayOf, sameValue, saveUpdatePrefsAtomic, setIn, validateField, withConfigWriteLock, writeFileAtomic } = ctx;

      //   路径也会被 resolvePath 解析。页面上看到的数，就是程序下一次真会用的数。
      if (p === '/api/config' && req.method === 'GET') {
        const view = buildConfigView();
        return json(res, view.ok ? 200 : 500, view);
      }

      // —— 配置 · 写（/settings 用）——
      if (p === '/api/config' && req.method === 'POST') {
        const t0 = Date.now();
        const body = await readBody(req);
        const patch = (body && typeof body === 'object' && body.patch && typeof body.patch === 'object' && !Array.isArray(body.patch))
          ? body.patch
          : (body && typeof body === 'object' && !Array.isArray(body) ? body : {});

        const errors = [];
        const clean = {};
        const pendingSecrets = [];
        let dpapiSecretSaved = false;   // 这一次请求里有没有把 key 写进 DPAPI（影响回执文案）

        // ① 未知键先拦 —— 打错一个字母不该被悄悄忽略
        for (const k of Object.keys(patch)) {
          if (!CFG_FIELD_INDEX.has(k)) errors.push({ field: k, message: '没有这个参数（字段表里没登记）' });
        }

        // ② 逐字段纯校验（零副作用），全部收齐再返回 —— 不做「边校验边写 DPAPI」
        for (const [key, raw] of Object.entries(patch)) {
          const fd = CFG_FIELD_INDEX.get(key);
          if (!fd) continue;
          if (fd.wired===false) {
            errors.push({field:key,message:'此项只读，'+fd.note});
            continue;
          }

          if (fd.type === 'secret') {
            // ★ 凭据单独一条路：null = 明确清除；空串/空白 = 拒。
            //   错误信息里绝不回显提交上来的内容，一个字都不带。
            if (raw === null) {
              pendingSecrets.push({ key, raw: null, value: null });
              continue;
            }
            if (typeof raw !== 'string') { errors.push({ field: key, message: 'API Key 必须是文本' }); continue; }
            const s = raw.trim();
            if (!s) { errors.push({ field: key, message: 'API Key 不能是空白；要清除请提交 null' }); continue; }
            if (/\s/.test(s)) { errors.push({ field: key, message: 'API Key 里不能有空格或换行' }); continue; }
            if (s.length > 512) { errors.push({ field: key, message: 'API Key 太长（超过 512 字符）' }); continue; }
            pendingSecrets.push({ key, raw, value: s });
            continue;
          }

          const errs = validateField(fd, raw);
          if (errs.length) errors.push({ field: key, message: errs.join('；') });
          else clean[key] = normalizeField(fd, raw);
        }

        if (!Object.keys(clean).length && !pendingSecrets.length && !errors.length) {
          errors.push({ field: '(patch)', message: '没有要改的项' });
        }

        // ★ 校验没过就到此为止 —— 一个字都不写盘，也不碰 DPAPI。这条是硬规矩。
        if (errors.length) {
          return json(res, 400, {
            ok: false, written: false, wrote: false,
            tookMs: Date.now() - t0,
            errors,
            note: '校验没过 —— 一个字都没写盘',
            file: configFile(),
          });
        }

        // ③ 用磁盘上的最新内容当底 —— 串行互斥写锁保护读-改-写全链路，杜绝并发覆盖（Lost Update）。
        return await withConfigWriteLock(configFile(), async () => {
        const before = readConfigFile();
        if (before.error) {
          return json(res, 500, {
            ok: false, written: false, tookMs: Date.now() - t0,
            errors: [{ field: 'config.json', message: before.error }],
            note: '现存的 config.json 就读不出来，不敢往里写',
          });
        }

        // 跨字段阈值校验：watchAt 必须严格小于 interveneAt
        const effWatch = clean['organs.degradation.watchAt'] !== undefined
          ? clean['organs.degradation.watchAt']
          : (getIn(before.data || {}, 'organs.degradation.watchAt') ?? getIn(DEFAULTS, 'organs.degradation.watchAt'));
        const effIntervene = clean['organs.degradation.interveneAt'] !== undefined
          ? clean['organs.degradation.interveneAt']
          : (getIn(before.data || {}, 'organs.degradation.interveneAt') ?? getIn(DEFAULTS, 'organs.degradation.interveneAt'));
        if (Number.isFinite(Number(effWatch)) && Number.isFinite(Number(effIntervene)) && Number(effWatch) >= Number(effIntervene)) {
          return json(res, 400, {
            ok: false, written: false, tookMs: Date.now() - t0,
            errors: [{ field: 'organs.degradation.watchAt', message: '观察档分数（' + effWatch + '）必须严格小于干预档分数（' + effIntervene + '）' }],
          });
        }

        // ③-b 全部校验通过后再写 DPAPI 凭据：严格防串味，绝不把新供应商的 Key 覆写进旧供应商的 DPAPI 槽位！
        if (pendingSecrets.length) {
          const secretErrors = [];
          const preRef = (before.data && before.data.llm && typeof before.data.llm.apiKeyRef === 'string')
            ? before.data.llm.apiKeyRef.trim() : '';
          const preRefDesc = describeApiKeyRef(preRef);
          const preDpapiSlot = (preRefDesc.valid && preRefDesc.kind === 'dpapi') ? preRef.slice(6).trim() : '';
          const preProviderDisk = (before.data && before.data.llm && typeof before.data.llm.provider === 'string')
            ? before.data.llm.provider.trim() : '';
          const effectivePreProvider = preProviderDisk || (config && config.llm && config.llm.provider) || DEFAULTS.llm.provider || '';
          const hasExplicitRef = Object.prototype.hasOwnProperty.call(clean, 'llm.apiKeyRef');

          for (const sec of pendingSecrets) {
            let dpapiProvider = '';
            let switchedWithoutExplicitRef = false;
            let explicitEnvRef = false;

            if (hasExplicitRef) {
              // 优先采用本次 patch 提交并已过白名单校验的 llm.apiKeyRef
              const explicitRef = clean['llm.apiKeyRef'] == null ? '' : String(clean['llm.apiKeyRef']).trim();
              const expDesc = describeApiKeyRef(explicitRef);
              if (expDesc.valid && expDesc.kind === 'dpapi') {
                dpapiProvider = explicitRef.slice(6).trim();
              } else if (expDesc.valid && expDesc.kind === 'env') {
                explicitEnvRef = true;
              }
            } else if (preDpapiSlot) {
              // 未显式提交 llm.apiKeyRef 但切换了 llm.provider：自动推导 dpapi:<safeNewProvider> 并同步写入 clean['llm.apiKeyRef']
              const nextProvider = Object.prototype.hasOwnProperty.call(clean, 'llm.provider') && clean['llm.provider'] != null
                ? String(clean['llm.provider']).trim()
                : '';
              const normNext = normalizeDpapiProviderId(nextProvider);
              const normPre = normalizeDpapiProviderId(effectivePreProvider);
              const providerChanged = Boolean(nextProvider && nextProvider !== effectivePreProvider);
              const oldSlotMatchesOldProvider = Boolean(normPre && preDpapiSlot === normPre);
              if (providerChanged) {
                switchedWithoutExplicitRef = true;
                if (!normNext) {
                  if (sec.raw !== null) {
                    secretErrors.push({
                      field: 'llm.apiKeyRef',
                      message: '切换至非 ASCII 供应商名称时必须显式提供合法的 llm.apiKeyRef（如 dpapi:<id>），拒绝覆写旧 DPAPI 槽位',
                    });
                    continue;
                  }
                  dpapiProvider = '';
                } else if (oldSlotMatchesOldProvider || normNext !== preDpapiSlot) {
                  dpapiProvider = normNext;
                } else {
                  dpapiProvider = preDpapiSlot;
                }
              } else {
                dpapiProvider = preDpapiSlot;
              }
            }

            if (sec.raw === null) {
              if (dpapiProvider && !switchedWithoutExplicitRef) {
                const del = await execSecretStore(['delete', '--provider', dpapiProvider]);
                if (!del.ok) { secretErrors.push({ field: sec.key, message: '清不掉 DPAPI 里的秘密：' + del.error }); continue; }
              }
              if (switchedWithoutExplicitRef) {
                clean['llm.apiKeyRef'] = '';
              }
              clean[sec.key] = '';
              continue;
            }

            if (explicitEnvRef) {
              secretErrors.push({
                field: sec.key,
                message: '已指定 env:* 环境变量引用时不可同时提交明文 API Key（请直接设置对应环境变量或改用 dpapi:<providerId>）',
              });
              continue;
            }

            if (dpapiProvider) {
              const st = await execSecretStore(['set', '--provider', dpapiProvider], sec.value);
              if (!st.ok) { secretErrors.push({ field: sec.key, message: '写不进 DPAPI：' + st.error }); continue; }
              clean[sec.key] = '';           // ★ 明文一个字都不落进 config.json
              dpapiSecretSaved = true;
              if (switchedWithoutExplicitRef) {
                clean['llm.apiKeyRef'] = 'dpapi:' + dpapiProvider;
              }
              continue;
            }
            clean[sec.key] = sec.value;
          }

          if (secretErrors.length) {
            return json(res, 400, {
              ok: false, written: false, wrote: false,
              tookMs: Date.now() - t0,
              errors: secretErrors,
              note: '凭据写入失败 —— 一个字都没写盘',
              file: before.file,
            });
          }
        }

        // ★ 必须拷贝。直接改 before.data 会让下面「改前 → 改后」的对照两头都变成新值 ——
        //   第一版就是这么错的：界面显示「90 → 90」，看着像没改过。
        const next = structuredClone((before.data && typeof before.data === 'object') ? before.data : {});
        for (const k of Object.keys(clean)) setIn(next, k, clean[k]);

        // ★ 同步更新 next.llm.providers[activePid]：用户在主设置页改填供应商/Base URL/模型/槽位并点「保存并原子生效」后，
        //   不仅顶层 config.llm 生效，providers 字典里对应条目也同步落盘，避免切卡/刷新后被旧条目弹回。
        // ★ 零串味护栏（v2.6.0）：当本次仅切换 llm.provider 到已存在的 providers[activePid] 而未显式提交
        //   llm.protocol / llm.baseUrl / llm.apiKeyRef 时，绝不把旧供应商残留在顶层的字段覆写进目标供应商！
        const touchedLlmEndpoint = Object.keys(clean).some((k) => (
          k === 'llm.provider' || k === 'llm.protocol' || k === 'llm.baseUrl' || k === 'llm.model' || k === 'llm.apiKeyRef'
        ));
        if (touchedLlmEndpoint && next.llm && typeof next.llm === 'object') {
          const activePid = String(next.llm.provider || '').trim();
          const prevActivePid = (before.data && before.data.llm && typeof before.data.llm.provider === 'string')
            ? before.data.llm.provider.trim()
            : '';
          const providerSwitched = Boolean(
            Object.prototype.hasOwnProperty.call(clean, 'llm.provider') && activePid && activePid !== prevActivePid
          );
          if (activePid && isValidProviderId(activePid)) {
            const pdict = (next.llm.providers && typeof next.llm.providers === 'object' && !Array.isArray(next.llm.providers))
              ? next.llm.providers
              : {};
            const hasExisting = Object.prototype.hasOwnProperty.call(pdict, activePid)
              && pdict[activePid] && typeof pdict[activePid] === 'object';
            const preset = resolveProviderPreset(activePid);
            const isBuiltin = Boolean(preset);
            const explicitProtocol = Object.prototype.hasOwnProperty.call(clean, 'llm.protocol');
            const explicitBaseUrl = Object.prototype.hasOwnProperty.call(clean, 'llm.baseUrl');
            const explicitModel = Object.prototype.hasOwnProperty.call(clean, 'llm.model');
            const explicitApiKeyRef = Object.prototype.hasOwnProperty.call(clean, 'llm.apiKeyRef');
            const explicitApiKey = Object.prototype.hasOwnProperty.call(clean, 'llm.apiKey');

            // ★ 跨供应商切换全局默认时，将目标供应商已存的 protocol / baseUrl / apiKeyRef 自动同步到顶层 next.llm，
            //   彻底避免旧供应商的 baseUrl 或 apiKeyRef 残留在顶层导致串味（对标 DSH 全局模型选用）。
            if (providerSwitched) {
              const targetEntry = hasExisting ? pdict[activePid] : null;
              if (!explicitProtocol) {
                const targetProto = String((targetEntry && targetEntry.protocol) || (preset && preset.protocol) || '').trim().toLowerCase();
                if (targetProto) next.llm.protocol = targetProto;
              }
              if (!explicitBaseUrl) {
                const targetBaseUrl = String((targetEntry && targetEntry.baseUrl) || (preset && preset.baseUrl) || '').trim();
                if (targetBaseUrl) next.llm.baseUrl = targetBaseUrl;
              }
              if (!explicitApiKeyRef) {
                const targetKeyRef = String(
                  (targetEntry && targetEntry.apiKeyRef)
                  || (preset && preset.keyless ? '' : ('dpapi:' + activePid))
                ).trim();
                if (targetKeyRef) next.llm.apiKeyRef = targetKeyRef;
                else delete next.llm.apiKeyRef;
              }
              if (!explicitApiKey && Object.prototype.hasOwnProperty.call(next.llm, 'apiKey')) {
                delete next.llm.apiKey;
              }
            }

            if (hasExisting || !isBuiltin) {
              const prevEntry = hasExisting ? { ...pdict[activePid] } : {
                provider: activePid,
                name: activePid,
                custom: !isBuiltin,
                createdAt: Date.now(),
              };
              if (next.llm.protocol && (explicitProtocol || (!providerSwitched && !prevEntry.protocol))) {
                prevEntry.protocol = String(next.llm.protocol).trim().toLowerCase();
              }
              if (next.llm.baseUrl && (explicitBaseUrl || (!providerSwitched && !prevEntry.baseUrl))) {
                prevEntry.baseUrl = String(next.llm.baseUrl).trim();
              }
              if (next.llm.model && (explicitModel || !providerSwitched || (!prevEntry.defaultModel && !prevEntry.model))) {
                const m = String(next.llm.model).trim();
                if (m && m.toLowerCase() !== '[object object]') {
                  prevEntry.defaultModel = m;
                  prevEntry.model = m;
                  const curModels = Array.isArray(prevEntry.models) ? prevEntry.models : [];
                  const hasModel = curModels.some((item) => (
                    typeof item === 'string' ? item.trim() === m : (item && typeof item === 'object' && String(item.id || '').trim() === m)
                  ));
                  if (!hasModel) prevEntry.models = [m, ...curModels];
                }
              }
              if (
                typeof next.llm.apiKeyRef === 'string' && next.llm.apiKeyRef.trim()
                && (explicitApiKeyRef || (!providerSwitched && !prevEntry.apiKeyRef))
              ) {
                prevEntry.apiKeyRef = next.llm.apiKeyRef.trim();
              }
              pdict[activePid] = prevEntry;
              next.llm.providers = pdict;
            }
          }
        }

        let text;
        try { text = JSON.stringify(next, null, 2) + '\n'; }
        catch (e) {
          return json(res, 500, { ok: false, written: false, tookMs: Date.now() - t0,
            errors: [{ field: 'config.json', message: '序列化失败：' + String((e && e.message) || e) }] });
        }

        // ④ 原子写：.tmp → rename。要么旧文件整份还在，要么新文件整份在位。
        try { await writeFileAtomic(before.file, text); }
        catch (e) {
          return json(res, 500, { ok: false, written: false, tookMs: Date.now() - t0,
            errors: [{ field: 'config.json', message: '写盘失败：' + String((e && e.message) || e) }] });
        }

        // ⑤ 读回来 —— 响应里所有值都来自磁盘重新解析，不是来自刚拼的那个对象
        const back = buildConfigView();
        const backRaw = readConfigFile();
        const changed = [];
        const verify = [];
        for (const k of Object.keys(clean)) {
          const fd = CFG_FIELD_INDEX.get(k);
          const prev = getIn(before.data || {}, k);
          const now = backRaw.data ? getIn(backRaw.data, k) : undefined;
          verify.push({ key: k, match: sameValue(now, clean[k], fd ? fd.type : 'string') });
          // ★★ 1.0.4（独立验收 F-1）：before / after 一律走 safeDisplayOf。
          //   1.0.3 的错就错在这里：secret 走了一条安全分支，而 llm.apiKeyRef 是普通 string，
          //   于是 before: displayOf(fd, prev) 把磁盘上的原始 Key 原样拼进了回执，
          //   再被 restartRequired（同一个对象）带第二遍。
          //   现在敏感字段在这条回执里只可能是「已配置 / 未配置 / 合法引用 / unknown / invalid」。
          // ★ secret 写进 DPAPI 时 config.json 里留的是空串 —— 光看磁盘会说「未配置」，
          //   那是错的（key 在 DPAPI 里）。这一格仍然只是布尔语义，不含秘密本体。
          const afterShown = (fd && fd.type === 'secret' && dpapiSecretSaved && !now)
            ? '已配置' : safeDisplayOf(fd, now);
          const item = {
            key: k,
            label: fd ? fd.label : k,
            before: safeDisplayOf(fd, prev),
            after: afterShown,
            restart: fd ? !isFieldHotReloadable(fd) : true,
            hotReload: fd ? isFieldHotReloadable(fd) : false,
          };
          if (isSensitiveField(fd)) {
            // 给页面一个明确标记：这一项已经脱敏过 —— settings.html 据此再兜一层，
            // 服务端万一回退，页面也只显示「已脱敏」，不会把原值送上屏。
            item.sensitive = true;
            if (fd.type === 'secret' && dpapiSecretSaved) {
              item.note = '这次写进 DPAPI（SecretStore）—— config.json 里只留引用';
            }
            if (fd.key === 'llm.apiKeyRef') {
              const rdNow = describeApiKeyRef(now);
              item.refKind = rdNow.kind;
              item.refValid = rdNow.valid;
            }
          }
          changed.push(item);
        }
        const matchAll = verify.every((x) => x.match);

        // ★ 写成功但读回对不上 —— 必须报出来，不能报成功。
        if (!matchAll) {
          const restartRequired = changed.filter((c) => c.restart);
          return json(res, 500, {
            ok: false, written: true, tookMs: Date.now() - t0,
            errors: [{ field: 'config.json', message: '写盘后读回的值与提交的不一致（可能被别的程序改过）' }],
            verify, changed, restartRequired, file: before.file,
          });
        }

        // ★ P1-4 + v2.5 + 上下文窗口热生效：原子写盘并通过读回核对后，同步热生效 llm.* 及全部 HOT_RELOAD_GROUPS
        const touchedLlmKeys = Object.keys(clean).filter((k) => k.startsWith('llm.'));
        const touchedCtxKeys = Object.keys(clean).filter((k) => k.startsWith('context.'));
        let llmHotReloaded = false;
        let runtimeHotReloaded = false;
        if (touchedLlmKeys.length > 0 || touchedCtxKeys.length > 0) {
          try {
            const fresh = loadConfig(before.file);
            if (touchedLlmKeys.length > 0 && fresh && fresh.llm && llm && typeof llm.reconfigure === 'function') {
              llm.reconfigure(fresh.llm);
              if (config && typeof config === 'object') config.llm = fresh.llm;
              llmHotReloaded = true;
              if (typeof llm.probeUpstreamContextWindow === 'function' && llm.ready() && !fresh.llm.contextWindow) {
                llm.probeUpstreamContextWindow({ timeoutMs: 3000 }).catch(() => null);
              }
              for (const item of changed) {
                if (item.key && item.key.startsWith('llm.')) { item.restart = false; item.hotReload = true; item.hotReloaded = true; }
              }
            }
            if (touchedCtxKeys.length > 0 && fresh && fresh.context && config && typeof config === 'object') {
              config.context = fresh.context;
            }
          } catch {
            // 热重载异常时不伪造热生效标记，保持 restart: true 让运维可见
            for (const item of changed) {
              if (item.key && item.key.startsWith('llm.')) { item.restart = true; item.hotReload = false; item.hotReloaded = false; }
            }
          }
        }
        const hotRuntimeKeys = Object.keys(clean).filter((k) => {
          const fd = CFG_FIELD_INDEX.get(k);
          return fd && isFieldHotReloadable(fd) && fd.group !== 'llm';
        });
        if (hotRuntimeKeys.length > 0 && config && typeof config === 'object') {
          for (const k of hotRuntimeKeys) {
            setIn(config, k, clean[k]);
          }
          const touchedAutonomyKeys = hotRuntimeKeys.filter((k) => k.startsWith('autonomy.'));
          let autonomyHotOk = true;
          if (touchedAutonomyKeys.length > 0 && autonomy && typeof autonomy.reconfigure === 'function') {
            try {
              autonomy.reconfigure(config.autonomy || {});
            } catch {
              autonomyHotOk = false;
            }
          }
          let updatePrefsSyncOk = true;
          if (hotRuntimeKeys.includes('update.channel')) {
            try {
              const nextCh = String(clean['update.channel'] || '').trim().toLowerCase() === 'preview' ? 'preview' : 'stable';
              const prefsPatch = { channel: nextCh, enablePreviewUpdates: nextCh === 'preview' };
              if (dualUpdateRouter && dualUpdateRouter.updater && typeof dualUpdateRouter.updater.updatePrefs === 'function') {
                dualUpdateRouter.updater.updatePrefs(prefsPatch);
              } else if (config.dataDir) {
                const prefsPath = path.join(config.dataDir, UPDATE_PREFS_FILENAME);
                const curPrefs = loadUpdatePrefs(prefsPath);
                saveUpdatePrefsAtomic(prefsPath, { ...curPrefs, ...prefsPatch });
              } else {
                updatePrefsSyncOk = false;
              }
            } catch {
              updatePrefsSyncOk = false;
            }
          }
          runtimeHotReloaded = true;
          for (const item of changed) {
            if (item.key && hotRuntimeKeys.includes(item.key)) {
              if (item.key.startsWith('autonomy.') && !autonomyHotOk) {
                item.restart = true;
                item.hotReload = false;
                item.hotReloaded = false;
                continue;
              }
              if (item.key === 'update.channel' && !updatePrefsSyncOk) {
                item.restart = true;
                item.hotReload = false;
                item.hotReloaded = false;
                continue;
              }
              item.restart = false;
              item.hotReload = true;
              item.hotReloaded = true;
            }
          }
        }

        const anyHotReloaded = llmHotReloaded || runtimeHotReloaded;
        const restartRequired = changed.filter((c) => c.restart);
        const restartNote = restartRequired.length
          ? (llmHotReloaded && !runtimeHotReloaded
              ? '模型配置已实时热生效；其余项已落盘，但进程里还是旧值 —— 重启后生效'
              : (anyHotReloaded
                  ? '支持热重载的参数已实时生效；其余项已落盘，重启后生效'
                  : '这些项已经落盘，但进程里还是旧值 —— 重启后生效'))
          : (llmHotReloaded && !runtimeHotReloaded
              ? '模型配置已实时热生效（无需重启）'
              : (anyHotReloaded
                  ? '全部配置已实时热生效（无需重启）'
                  : '没有需要重启的项'));

        return json(res, 200, {
          ok: true,
          written: true,
          tookMs: Date.now() - t0,
          at: new Date().toISOString(),
          file: back.file,
          exists: back.exists,
          sha256: back.sha256,
          bytes: back.bytes,
          mtime: back.mtime,
          changed,
          restartRequired,
          restartNote,
          readBack: { checked: verify.length, match: matchAll },
          groups: back.groups,
          stats: back.stats,
        });
        });
      }


  return Boolean(res.writableEnded || res.headersSent);
}
