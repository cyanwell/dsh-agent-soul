// src/chat/memsync-http.mjs —— 记忆同步三条路由的业务层（不碰 socket；HTTP 细节在 mobile.mjs）
// ============================================================================
//   GET  /api/memory/status?instance=<手机实例 ID>
//   GET  /api/memory/export?after=<row>&limit=<n>
//   POST /api/memory/import            （请求体是一页）
// 每个方法返回 { status, body }，错误体统一 { ok:false, error, hint }。
// 同时给 7310 管理口（admin-http.mjs）用：view() / setAccept() / resetEpoch()。

import os from 'node:os';
import { getInstanceId } from '../util/instance-id.mjs';
import { setSyncOriginLabelResolver } from '../organs/ledger-service.mjs';
import {
  MEMSYNC_FORMAT, MemsyncError, ACCEPT_MODES, IMPORT_MAX_BODY_BYTES,
  acceptAllows, buildExportPage, clampLimit, desktopLabel, effectiveAccept, firstRowHashOf,
  importPageRows, normalizeAccept, readMemsyncState, receivedFrom, syncOriginLabel,
  updateMemsyncState, validatePage,
} from './memsync.mjs';

const fail = (status, error, hint) => ({ status, body: { ok: false, error, hint: hint || '' } });

// 记忆同步的开关只在网页面板的 /pairing 页，桌面版「设置 → 手机配对」只管配对码，没有这个开关。
// 手机端优先显示这里的 hint，措辞和手机端兜底文案保持同一句。
const DISABLED_HINT = {
  pull: '电脑端没开「手机从电脑拉」。用电脑浏览器打开 AgentSoul 网页面板的「手机配对」页（/pairing），在「记忆同步」里打开，选 pull 或 both（桌面版的设置里没有这个开关）。',
  push: '电脑端没开「手机推给电脑」。用电脑浏览器打开 AgentSoul 网页面板的「手机配对」页（/pairing），在「记忆同步」里打开，选 push 或 both（桌面版的设置里没有这个开关）。',
};

/** 让本进程里所有 ledger 服务召回导入行时都能标出「来自 <手机名>」。 */
export function registerSyncOriginLabels(dataDir) {
  if (!dataDir) return;
  setSyncOriginLabelResolver((id) => syncOriginLabel(dataDir, id));
}

/**
 * @param {{ config:object, ledgerService?:object|null, hostname?:string, log?:Function }} deps
 */
export function createMemsync({ config, ledgerService = null, hostname = os.hostname(), log = () => {} } = {}) {
  const dataDir = config && config.dataDir ? String(config.dataDir) : '';
  registerSyncOriginLabels(dataDir);

  const readState = () => readMemsyncState(dataDir);
  const acceptNow = () => {
    let st = null;
    try { st = readState(); } catch { st = null; }   // 状态文件坏了：按 config / off，不因此放开
    return effectiveAccept(config, st);
  };
  const unavailable = () => {
    if (!dataDir) return fail(503, 'MEMSYNC_UNAVAILABLE', '没有 dataDir，记忆同步无处存放状态。');
    if (!ledgerService) return fail(503, 'MEMSYNC_UNAVAILABLE', '账本服务没有接进手机通道（meta.sqlite 不存在或打不开）。');
    return null;
  };
  const originOf = (db) => ({
    instanceId: getInstanceId(dataDir),
    kind: 'desktop',
    label: desktopLabel(config, hostname),
    firstRowHash: firstRowHashOf(db),
  });

  return {
    acceptNow,

    status({ instance } = {}) {
      const u = unavailable(); if (u) return u;
      let st;
      try { st = readState(); } catch (e) { return fail(500, 'MEMSYNC_STATE_UNREADABLE', String(e.message || e)); }
      const a = effectiveAccept(config, st);
      return ledgerService.syncRead((db) => {
        const o = originOf(db);
        return {
          status: 200,
          body: {
            ok: true,
            format: MEMSYNC_FORMAT,
            instanceId: o.instanceId,
            label: o.label,
            accept: a.accept,
            firstRowHash: o.firstRowHash,
            received: instance ? receivedFrom(db, st, String(instance)) : null,
            ...(o.instanceId ? {} : { hint: '只读部署且还没有 instance-id.json：本机实例 ID 生成不了，导出会被拒。' }),
          },
        };
      });
    },

    exportPage({ after, limit } = {}) {
      const u = unavailable(); if (u) return u;
      const a = acceptNow();
      if (!acceptAllows(a.accept, 'pull')) return fail(403, 'MEMSYNC_DISABLED', DISABLED_HINT.pull);
      const afterNum = after === undefined || after === null || String(after).trim() === '' ? 0 : Number(after);
      if (!Number.isSafeInteger(afterNum) || afterNum < 0) return fail(400, 'MEMSYNC_BAD_REQUEST', 'after 必须是非负整数');
      return ledgerService.syncRead((db) => {
        const origin = originOf(db);
        if (!origin.instanceId) return fail(503, 'MEMSYNC_NO_INSTANCE', '本机实例 ID 生成不了（只读部署且没有 instance-id.json）。');
        return { status: 200, body: buildExportPage(db, { after: afterNum, limit: clampLimit(limit), origin }) };
      });
    },

    /**
     * @param {{ raw:Buffer, device:{id:string,label?:string} }} args
     */
    async importPage({ raw, device } = {}) {
      const u = unavailable(); if (u) return u;
      const a = acceptNow();
      if (!acceptAllows(a.accept, 'push')) return fail(403, 'MEMSYNC_DISABLED', DISABLED_HINT.push);
      if (!Buffer.isBuffer(raw)) return fail(400, 'MEMSYNC_BAD_PAGE', '请求体为空');
      if (raw.length > IMPORT_MAX_BODY_BYTES) return fail(413, 'BODY_TOO_LARGE', '一页最多 ' + IMPORT_MAX_BODY_BYTES + ' 字节');
      let page;
      try { page = JSON.parse(raw.toString('utf8')); }
      catch { return fail(400, 'MEMSYNC_BAD_PAGE', '请求体不是合法 JSON'); }
      try {
        const origin = validatePage(page);
        const selfId = getInstanceId(dataDir);
        if (!selfId) return fail(503, 'MEMSYNC_NO_INSTANCE', '本机实例 ID 生成不了。');
        if (origin.instanceId === selfId) {
          return fail(409, 'MEMSYNC_SELF_LOOP', '这一页来自本机自己（origin.instanceId 等于电脑的实例 ID），拒收。');
        }
        const deviceId = String((device && device.id) || 'unknown');
        let st;
        try { st = readState(); } catch (e) { return fail(500, 'MEMSYNC_STATE_UNREADABLE', String(e.message || e)); }
        // 实例绑定：一台配对设备只认它第一次推来的那个实例 ID
        const bound = st.bindings[deviceId];
        if (bound && bound !== origin.instanceId) {
          return fail(403, 'MEMSYNC_INSTANCE_MISMATCH', '这台已配对设备之前推送用的是另一个实例 ID（' + String(bound).slice(0, 8) + '…）。如果手机重装过，请在电脑上撤销这台设备后重新配对。');
        }
        // 纪元：第一次见到的**非空** firstRowHash 之后对不上，停下等用户确认。
        //   ★ 空串不算纪元：对端账本是空的时候记下 ''，等它写了第一条，指纹必然变 —— 那不是换了账本。
        //   反过来（记下的非空、现在是空串）照样算变了：对端账本被清空了。
        const prev = st.origins[origin.instanceId];
        if (prev && typeof prev.firstRowHash === 'string' && prev.firstRowHash !== '' && prev.firstRowHash !== origin.firstRowHash) {
          return fail(409, 'MEMSYNC_ORIGIN_CHANGED', '手机的账本像是被替换过（首行指纹变了），没有写入任何东西。确认无误后，用电脑浏览器打开 AgentSoul 网页面板的「手机配对」页（/pairing），在「记忆同步」里点「重置这台手机的同步纪元」。');
        }
        if (!bound) {
          updateMemsyncState(dataDir, (s) => { s.bindings[deviceId] = origin.instanceId; });
        }
        const r = await ledgerService.syncWrite('memsync', (db) => importPageRows(db, { page, origin, rawBytes: raw }));
        if (r && r.ok === false && r.code === 'READONLY') {
          return fail(403, 'MEMSYNC_READONLY', '电脑端账本是只读的（只读部署或 ledger.readonly），不收推送。');
        }
        const nowIso = new Date().toISOString();
        const nextClaim = Number.isSafeInteger(page.next) && page.next > 0 ? page.next : 0;
        updateMemsyncState(dataDir, (s) => {
          const o = s.origins[origin.instanceId] || { firstSeenAt: nowIso };
          o.label = origin.label || o.label || '';
          o.kind = origin.kind;
          o.deviceId = deviceId;
          if ((typeof o.firstRowHash !== 'string' || o.firstRowHash === '') && origin.firstRowHash) {
            o.firstRowHash = origin.firstRowHash;
            o.epochSetAt = nowIso;
          }
          o.lastRow = Math.max(Number.isSafeInteger(o.lastRow) ? o.lastRow : 0, Number(r.lastRow) || 0, nextClaim);
          o.lastSeenAt = nowIso;
          s.origins[origin.instanceId] = o;
        });
        if (r.imported) log('记忆同步：从 ' + (origin.label || origin.instanceId.slice(0, 8)) + ' 导入 ' + r.imported + ' 条');
        return { status: 200, body: { ok: true, imported: r.imported, skipped: r.skipped, lastRow: r.lastRow, replayed: r.replayed } };
      } catch (e) {
        if (e instanceof MemsyncError) return fail(e.status, e.code, e.hint);
        if (e && e.code === 'META_LOCK_BUSY') return fail(503, 'MEMSYNC_BUSY', '账本正被别的写入占着，稍后重试。');
        if (e && String(e.code || '').startsWith('MEMSYNC_STATE')) return fail(500, e.code, String(e.message || e));
        throw e;
      }
    },

    // —— 7310 管理口用 ——

    view() {
      let st = null;
      let stateError = null;
      try { st = readState(); } catch (e) { stateError = String(e.message || e); }
      const a = effectiveAccept(config, st);
      const origins = [];
      const counts = {};
      if (st && ledgerService) {
        try {
          ledgerService.syncRead((db) => {
            for (const id of Object.keys(st.origins)) counts[id] = receivedFrom(db, st, id);
          });
        } catch { /* 库打不开就不给条数 */ }
      }
      if (st) {
        for (const [id, o] of Object.entries(st.origins)) {
          origins.push({
            instanceId: id,
            label: o.label || '',
            kind: o.kind || 'mobile',
            deviceId: o.deviceId || null,
            epochRecorded: typeof o.firstRowHash === 'string',
            lastRow: counts[id] ? counts[id].lastRow : (o.lastRow || 0),
            rows: counts[id] ? counts[id].rows : null,
            firstSeenAt: o.firstSeenAt || null,
            lastSeenAt: o.lastSeenAt || null,
          });
        }
      }
      return {
        accept: a.accept,
        source: a.source,
        configDefault: a.configDefault,
        modes: [...ACCEPT_MODES],
        instanceId: dataDir ? getInstanceId(dataDir, { create: false }) : null,
        label: desktopLabel(config, hostname),
        ledgerAttached: Boolean(ledgerService),
        origins,
        ...(stateError ? { stateError } : {}),
      };
    },

    setAccept(mode) {
      const m = normalizeAccept(mode);
      if (!m) return fail(400, 'BAD_MODE', 'accept 只能是 ' + ACCEPT_MODES.join(' / '));
      if (!dataDir) return fail(503, 'NO_DATADIR', '没有 dataDir，设置无处保存。');
      updateMemsyncState(dataDir, (s) => { s.accept = m; s.acceptSetAt = new Date().toISOString(); });
      return { status: 200, body: { ok: true, accept: m } };
    },

    resetEpoch(instanceId) {
      const id = String(instanceId || '').trim();
      if (!/^[0-9a-f]{32}$/.test(id)) return fail(400, 'BAD_INSTANCE', 'instance 必须是 32 位小写十六进制');
      if (!dataDir) return fail(503, 'NO_DATADIR', '没有 dataDir。');
      let found = false;
      updateMemsyncState(dataDir, (s) => {
        const o = s.origins[id];
        if (!o) return false;
        found = true;
        // 游标按纪元：旧纪元的进度作废，手机下次从 0 推，重复的由 DUP_CONTENT 挡住
        delete o.firstRowHash;
        delete o.epochSetAt;
        o.lastRow = 0;
        o.epochResetAt = new Date().toISOString();
      });
      if (!found) return fail(404, 'NO_SUCH_ORIGIN', '没有从这个实例收到过记忆。');
      return { status: 200, body: { ok: true, instanceId: id, reset: true } };
    },
  };
}
