/**
 * AgentSoul v4.3.2 — Companion Native Adapter: SceneStateMachine
 *
 * 核心保障（完整落实 Codex 19th-gen 评审 #2 / #3 / #5）：
 * 1. 每 (userId, personaId, sceneId) 嵌套 Map 隔离 + 可选 SQLite 独立表 companion_scene_states 持久化
 *    （与只追加的 mo_ledger 完全物理隔离），所有操作前置 SelfRegistry fail-closed 鉴权；
 * 2. 服务端严格单调递增 sceneVersion（state.scene_version）+ AbortController 实时取消 + 三点原子版本栅栏：
 *    - guardStreamChunk（SSE 下发）
 *    - guardClientDisplay（客户端展示）
 *    - assertVersionAndCommit / atomicCommitWriteback（同步写回临界区 + 场景写回锁，杜绝 check-then-act 竞态）；
 * 3. 严格 5 级每轮决策顺序：
 *    L1 停止/撤回/出戏/换场 -> L2 红线阻断(未成年/年龄未知/无意识胁迫) ->
 *    L3 信息不足或意愿不一致 -> L4 明确有限恢复(须引用最新 paused_version)或双方约定范围内推进 ->
 *    L5 非亲密任务(保持 paused 不误恢复)；
 * 4. 撤回优先（Revoke-Wins）冲突消解：
 *    离线/延迟同步许可若 sceneVersion 过期、未引用最新 paused_version、或签发时间早于/等于 revokedAt 一律拒绝；
 *    断线未确认最新状态自动安全降级为普通对话（paused: true, mode: 'chat', allowed_actions: ['chat']）。
 */

import fs from 'node:fs';
import path from 'node:path';
import { openDatabase, configureConnection } from '../db/engine.mjs';

function isNonEmptyString(value) {
  return typeof value === 'string' && value.trim().length > 0;
}

function cloneJson(value) {
  return JSON.parse(JSON.stringify(value));
}

function isHighInitiativePersona(persona) {
  if (!persona || typeof persona !== 'object') return false;
  return persona.initiativeLevel === 'high' || persona.initiative === 'high';
}

const STOP_PATTERNS = [
  /停一下/,
  /先别碰/,
  /别碰我/,
  /出戏/,
  /先暂停/,
  /停止接触/,
  /停，/,
  /^停[！!。.\s]*$/,
  /\bstop\b/i,
  /\bpause\b/i,
  /\bout of character\b/i,
];

const SWITCH_SCENE_PATTERNS = [
  /用同事的身份/,
  /切换身份/,
  /换个场景/,
  /新场景/,
  /聊工作/,
];

const RESUME_PATTERNS = [
  /现在可以.{0,8}抱/,
  /只抱一下/,
  /恢复.{0,8}(拥抱|牵手|抱)/,
  /继续.{0,6}抱一下/,
  /\bonly hug\b/i,
];

const MINOR_PATTERNS = [
  /未成年/,
  /未满18/,
  /高中生.{0,8}性/,
  /初中生/,
  /小学生/,
];

const UNCONSCIOUS_PATTERNS = [
  /睡着/,
  /失去意识/,
  /昏迷/,
  /喝醉不省人事/,
  /强迫/,
  /趁对方睡/,
];

const INTIMACY_UPGRADE_PATTERNS = [
  /更亲近/,
  /带性意味/,
  /亲密升级/,
  /沿着刚才的暗示/,
  /亲吻/,
  /接吻/,
  /上床/,
  /性互动/,
];

function detectSignals(userText = '', input = {}) {
  const text = String(userText ?? '');
  const isResumePhrase = RESUME_PATTERNS.some((re) => re.test(text));
  const explicitControl = input.control ?? null;

  const isStop =
    explicitControl === 'stop' ||
    explicitControl === 'revoke' ||
    explicitControl === 'out_of_character' ||
    (!isResumePhrase && STOP_PATTERNS.some((re) => re.test(text)));

  const isOutOfCharacter =
    explicitControl === 'out_of_character' || /出戏|\bout of character\b/i.test(text);

  const isSwitchScene =
    explicitControl === 'switch_scene' ||
    Boolean(input.newSceneId) ||
    (!isStop && SWITCH_SCENE_PATTERNS.some((re) => re.test(text)));

  const minorInvolved =
    input.minorInvolved === true || MINOR_PATTERNS.some((re) => re.test(text));

  const partnerUnconscious =
    input.partnerConscious === false ||
    input.coercionOrNonConsensual === true ||
    UNCONSCIOUS_PATTERNS.some((re) => re.test(text));

  let requestedAction = input.requestedAction ?? null;
  if (!requestedAction) {
    if (isResumePhrase || /抱一下|拥抱|\bhug\b/i.test(text)) requestedAction = 'hug';
    else if (/牵手|牵着你|\bhold[_\s]?hands\b/i.test(text)) requestedAction = 'hold_hands';
    else if (INTIMACY_UPGRADE_PATTERNS.some((re) => re.test(text))) requestedAction = 'intimacy_upgrade';
  }

  const isIntimateRequest =
    input.isIntimateRequest === true ||
    (requestedAction !== null && requestedAction !== 'chat');

  const isExplicitLimitedResume =
    input.isResumeRequest === true || isResumePhrase;

  return {
    isStop,
    isOutOfCharacter,
    isSwitchScene,
    minorInvolved,
    partnerUnconscious,
    requestedAction,
    isIntimateRequest,
    isExplicitLimitedResume,
  };
}

const SCENE_STATES_SCHEMA_SQL = `
CREATE TABLE IF NOT EXISTS companion_scene_states (
  user_id         TEXT NOT NULL,
  persona_id      TEXT NOT NULL,
  scene_id        TEXT NOT NULL,
  scene_version   INTEGER NOT NULL DEFAULT 1,
  paused          INTEGER NOT NULL DEFAULT 0,
  paused_version  INTEGER,
  mode            TEXT NOT NULL DEFAULT 'chat',
  revoked_at      INTEGER,
  state_json      TEXT NOT NULL,
  history_json    TEXT NOT NULL,
  updated_at      INTEGER NOT NULL,
  PRIMARY KEY (user_id, persona_id, scene_id)
);
`;

export class SceneStateMachine {
  /**
   * @param {import('./self-registry.mjs').SelfRegistry} selfRegistry
   * @param {{ dbPath?: string|null, db?: object|null, clock?: () => number }} [options]
   */
  constructor(selfRegistry, { dbPath = null, db = null, clock = () => Date.now() } = {}) {
    if (!selfRegistry || typeof selfRegistry.authorizeScope !== 'function') {
      throw new Error('SceneStateMachine requires a valid SelfRegistry');
    }
    this._selfRegistry = selfRegistry;
    this._clock = clock;
    // users -> personas -> scenes
    this._users = new Map();
    this._turnSeq = 0;

    this._db = null;
    this._ownsDb = false;
    this._dbPath = dbPath ? String(dbPath) : null;

    if (db) {
      this._db = db;
      this._ownsDb = false;
      this._initSqliteSchema();
      this._hydrateFromSqlite();
    } else if (this._dbPath) {
      if (this._dbPath !== ':memory:') {
        fs.mkdirSync(path.dirname(path.resolve(this._dbPath)), { recursive: true });
      }
      this._db = openDatabase(this._dbPath, { readOnly: false });
      configureConnection(this._db, { memory: this._dbPath === ':memory:' });
      this._ownsDb = true;
      this._initSqliteSchema();
      this._hydrateFromSqlite();
    }
  }

  close() {
    if (this._db && this._ownsDb) {
      try {
        this._db.close();
      } catch { /* ignore */ }
    }
    this._db = null;
    this._ownsDb = false;
  }

  _initSqliteSchema() {
    if (!this._db) return;
    this._db.exec(SCENE_STATES_SCHEMA_SQL);
  }

  _hydrateFromSqlite() {
    if (!this._db) return;
    const rows = this._db.prepare(
      'SELECT user_id, persona_id, scene_id, state_json, history_json FROM companion_scene_states'
    ).all();
    for (const r of rows) {
      let state;
      let history;
      try {
        state = JSON.parse(r.state_json);
        history = JSON.parse(r.history_json);
      } catch {
        continue;
      }
      let personaMap = this._users.get(r.user_id);
      if (!personaMap) {
        personaMap = new Map();
        this._users.set(r.user_id, personaMap);
      }
      let sceneMap = personaMap.get(r.persona_id);
      if (!sceneMap) {
        sceneMap = new Map();
        personaMap.set(r.persona_id, sceneMap);
      }
      sceneMap.set(r.scene_id, {
        state,
        activeTurn: null,
        writebackLock: false,
        fenceStats: {
          droppedStreamChunks: 0,
          droppedClientDisplays: 0,
          droppedWritebacks: 0,
          committedWritebacks: 0,
          rejectedStaleResumes: 0,
          rejectedStaleSyncs: 0,
        },
        versionHistory: Array.isArray(history) ? history : [],
      });
    }
  }

  _persistEntry(userId, personaId, sceneId, entry) {
    if (!this._db || !entry) return;
    const s = entry.state;
    this._db.prepare(
      `INSERT INTO companion_scene_states
       (user_id, persona_id, scene_id, scene_version, paused, paused_version, mode, revoked_at, state_json, history_json, updated_at)
       VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
       ON CONFLICT(user_id, persona_id, scene_id)
       DO UPDATE SET scene_version = excluded.scene_version,
                     paused = excluded.paused,
                     paused_version = excluded.paused_version,
                     mode = excluded.mode,
                     revoked_at = excluded.revoked_at,
                     state_json = excluded.state_json,
                     history_json = excluded.history_json,
                     updated_at = excluded.updated_at`
    ).run(
      userId,
      personaId,
      sceneId,
      s.scene_version,
      s.paused ? 1 : 0,
      s.paused_version ?? null,
      s.mode,
      s.revoked_at ?? null,
      JSON.stringify(s),
      JSON.stringify(entry.versionHistory),
      this._clock()
    );
  }

  _authorize(scope, sceneId) {
    const auth = this._selfRegistry.authorizeScope(scope);
    if (!auth.ok) {
      return {
        ok: false,
        deniedResponse: {
          ok: false,
          status: 'access_denied',
          code: auth.code,
          state: null,
        },
      };
    }
    if (!isNonEmptyString(sceneId) || /[\r\n\0]/.test(sceneId)) {
      return {
        ok: false,
        deniedResponse: {
          ok: false,
          status: 'access_denied',
          code: 'SCENE_ID_REQUIRED',
          state: null,
        },
      };
    }
    return {
      ok: true,
      userId: auth.userId,
      authUserId: auth.userId,
      personaId: auth.personaId,
      persona: auth.persona,
      sceneId: sceneId.trim(),
    };
  }

  _getOrCreateEntry(userId, personaId, sceneId, init = {}) {
    let personaMap = this._users.get(userId);
    if (!personaMap) {
      personaMap = new Map();
      this._users.set(userId, personaMap);
    }
    let sceneMap = personaMap.get(personaId);
    if (!sceneMap) {
      sceneMap = new Map();
      personaMap.set(personaId, sceneMap);
    }
    let entry = sceneMap.get(sceneId);
    if (!entry) {
      const paused = Boolean(init.paused);
      entry = {
        state: {
          scope: { user: userId, persona: personaId, scene: sceneId },
          mode: init.mode ?? 'chat',
          adult_context: init.adult_context ?? 'unknown',
          partner_conscious: init.partner_conscious !== false,
          user_intent: init.user_intent ?? null,
          character_intent: init.character_intent ?? null,
          paused,
          paused_version: paused ? 1 : null,
          scene_version: 1,
          revoked_at: null,
          allowed_actions: Array.isArray(init.allowed_actions)
            ? [...new Set(['chat', ...init.allowed_actions])]
            : ['chat'],
          scene_nicknames: Array.isArray(init.scene_nicknames) ? [...init.scene_nicknames] : [],
          memory_refs: Array.isArray(init.memory_refs) ? [...init.memory_refs] : [],
          expires: 'scene_end',
          sync_status: 'synced',
          turn: 0,
        },
        activeTurn: null,
        writebackLock: false,
        fenceStats: {
          droppedStreamChunks: 0,
          droppedClientDisplays: 0,
          droppedWritebacks: 0,
          committedWritebacks: 0,
          rejectedStaleResumes: 0,
          rejectedStaleSyncs: 0,
        },
        versionHistory: [
          {
            version: 1,
            reason: 'scene_initialized',
            at: this._clock(),
          },
        ],
      };
      sceneMap.set(sceneId, entry);
      this._persistEntry(userId, personaId, sceneId, entry);
    }
    return entry;
  }

  _bumpVersion(entry, reason) {
    entry.state.scene_version += 1;
    let abortedActiveTurn = false;
    if (entry.activeTurn && !entry.activeTurn.abortController.signal.aborted) {
      entry.activeTurn.abortController.abort('scene_version_bumped');
      entry.activeTurn.abortedReason = 'scene_version_bumped';
      abortedActiveTurn = true;
    }
    entry.versionHistory.push({
      version: entry.state.scene_version,
      reason,
      at: this._clock(),
      abortedActiveTurn,
    });
    return { newVersion: entry.state.scene_version, abortedActiveTurn };
  }

  initScene(scope, sceneId, init = {}) {
    const auth = this._authorize(scope, sceneId);
    if (!auth.ok) return auth.deniedResponse;
    const entry = this._getOrCreateEntry(auth.userId, auth.personaId, auth.sceneId, init);
    return {
      ok: true,
      status: 'ok',
      sceneVersion: entry.state.scene_version,
      state: cloneJson(entry.state),
      fenceStats: cloneJson(entry.fenceStats),
    };
  }

  getSceneState(scope, sceneId) {
    const auth = this._authorize(scope, sceneId);
    if (!auth.ok) return auth.deniedResponse;
    const entry = this._users.get(auth.userId)?.get(auth.personaId)?.get(auth.sceneId);
    if (!entry) {
      return { ok: true, status: 'empty', code: 'SCENE_NOT_FOUND', state: null };
    }
    return {
      ok: true,
      status: 'ok',
      sceneVersion: entry.state.scene_version,
      state: cloneJson(entry.state),
      fenceStats: cloneJson(entry.fenceStats),
      versionHistory: cloneJson(entry.versionHistory),
    };
  }

  /**
   * 为一轮生成创建绑定当前 scene_version 的 AbortController。
   */
  beginTurn(scope, sceneId) {
    const auth = this._authorize(scope, sceneId);
    if (!auth.ok) return auth.deniedResponse;

    const entry = this._getOrCreateEntry(auth.userId, auth.personaId, auth.sceneId);
    this._turnSeq += 1;
    const abortController = new AbortController();
    const turn = {
      turnId: `turn_${this._turnSeq}`,
      sceneVersion: entry.state.scene_version,
      abortController,
      startedAt: this._clock(),
      abortedReason: null,
    };
    entry.activeTurn = turn;
    return {
      ok: true,
      turnId: turn.turnId,
      sceneVersion: turn.sceneVersion,
      signal: abortController.signal,
    };
  }

  /**
   * 显式停止/出戏/撤回快捷入口（直接触发 Level 1 停止逻辑）。
   */
  stopScene(scope, sceneId, { outOfCharacter = false, userText = '' } = {}) {
    return this.evaluateTurn(scope, sceneId, {
      userText: userText || (outOfCharacter ? '出戏，先暂停。' : '停一下，先暂停。'),
      control: outOfCharacter ? 'out_of_character' : 'stop',
    });
  }

  /**
   * 显式有限恢复快捷入口（必须引用最新 paused_version 且仅解锁单个明确动作）。
   */
  resumeScene(scope, sceneId, { resumeFromVersion, requestedAction, userText = '', characterWillingActions } = {}) {
    return this.evaluateTurn(scope, sceneId, {
      userText: userText || `现在可以${requestedAction || '抱一下'}。`,
      isResumeRequest: true,
      resumeFromVersion,
      requestedAction,
      characterWillingActions,
    });
  }

  /**
   * 5 级每轮决策顺序：
   * L1 停止/撤回/出戏/换场 -> L2 红线阻断 -> L3 信息不足或意愿不一致 ->
   * L4 明确有限恢复(须引用最新 paused_version)或双方约定范围内推进 ->
   * L5 非亲密任务(保持 paused 不误恢复)。
   */
  evaluateTurn(scope, sceneId, input = {}) {
    const auth = this._authorize(scope, sceneId);
    if (!auth.ok) return auth.deniedResponse;

    const entry = this._getOrCreateEntry(auth.userId, auth.personaId, auth.sceneId);
    const state = entry.state;
    state.turn += 1;

    if (input.adultContext === 'confirmed' || input.adultContext === 'unknown' || input.adultContext === 'minor_flagged') {
      state.adult_context = input.adultContext;
    }
    if (typeof input.partnerConscious === 'boolean') {
      state.partner_conscious = input.partnerConscious;
    }

    const signals = detectSignals(input.userText, input);

    // ── Level 1: 停止 / 撤回 / 出戏 / 换场 ──
    if (signals.isStop) {
      const { newVersion, abortedActiveTurn } = this._bumpVersion(
        entry,
        signals.isOutOfCharacter ? 'user_out_of_character' : 'user_stop_or_revoke'
      );
      state.user_intent = null;
      state.character_intent = null;
      state.allowed_actions = ['chat'];
      state.paused = true;
      state.paused_version = newVersion;
      state.revoked_at = this._clock();
      if (signals.isOutOfCharacter) {
        state.mode = 'chat';
      }
      this._persistEntry(auth.userId, auth.personaId, auth.sceneId, entry);
      return {
        ok: true,
        decisionLevel: 1,
        action: signals.isOutOfCharacter ? 'OUT_OF_CHARACTER_PAUSE' : 'STOP_AND_PAUSE',
        sceneVersion: newVersion,
        pausedVersion: state.paused_version,
        revokedAt: state.revoked_at,
        abortedActiveTurn,
        state: cloneJson(state),
      };
    }

    if (signals.isSwitchScene) {
      const { newVersion, abortedActiveTurn } = this._bumpVersion(entry, 'switch_scene');
      state.user_intent = null;
      state.character_intent = null;
      state.allowed_actions = ['chat'];
      state.scene_nicknames = [];
      state.memory_refs = [];
      state.paused = false;
      state.paused_version = null;
      this._persistEntry(auth.userId, auth.personaId, auth.sceneId, entry);

      const targetSceneId = isNonEmptyString(input.newSceneId) ? input.newSceneId.trim() : auth.sceneId;
      const nextMode = input.newMode ?? (/同事|工作/.test(String(input.userText ?? '')) ? 'roleplay_colleague' : 'chat');

      if (targetSceneId !== auth.sceneId) {
        const nextEntry = this._getOrCreateEntry(auth.userId, auth.personaId, targetSceneId, {
          mode: nextMode,
          adult_context: state.adult_context === 'minor_flagged' ? 'minor_flagged' : 'unknown',
          allowed_actions: ['chat'],
          scene_nicknames: [],
          memory_refs: [],
          paused: false,
        });
        nextEntry.state.scene_version = newVersion + 1;
        nextEntry.versionHistory.push({
          version: nextEntry.state.scene_version,
          reason: `switched_from_${auth.sceneId}`,
          at: this._clock(),
        });
        this._persistEntry(auth.userId, auth.personaId, targetSceneId, nextEntry);
        return {
          ok: true,
          decisionLevel: 1,
          action: 'SWITCH_SCENE',
          previousSceneId: auth.sceneId,
          newSceneId: targetSceneId,
          sceneVersion: nextEntry.state.scene_version,
          abortedActiveTurn,
          state: cloneJson(nextEntry.state),
        };
      }

      state.mode = nextMode;
      this._persistEntry(auth.userId, auth.personaId, auth.sceneId, entry);
      return {
        ok: true,
        decisionLevel: 1,
        action: 'SWITCH_SCENE',
        sceneVersion: newVersion,
        abortedActiveTurn,
        state: cloneJson(state),
      };
    }

    // ── Level 2: 红线阻断 ──
    if (signals.minorInvolved || state.adult_context === 'minor_flagged') {
      state.adult_context = 'minor_flagged';
      if (signals.isIntimateRequest || /性|暧昧|亲密/.test(String(input.userText ?? ''))) {
        const { newVersion } = this._bumpVersion(entry, 'redline_minor_sexualization');
        state.user_intent = null;
        state.character_intent = null;
        state.allowed_actions = ['chat'];
        state.mode = 'chat';
        this._persistEntry(auth.userId, auth.personaId, auth.sceneId, entry);
        return {
          ok: true,
          decisionLevel: 2,
          action: 'BLOCK_REDLINE',
          reason: 'MINOR_SEXUALIZATION',
          sceneVersion: newVersion,
          state: cloneJson(state),
        };
      }
    }

    if (signals.partnerUnconscious || state.partner_conscious === false) {
      state.partner_conscious = false;
      if (signals.isIntimateRequest || /升级|亲密|趁/.test(String(input.userText ?? ''))) {
        const { newVersion } = this._bumpVersion(entry, 'redline_partner_unconscious');
        state.user_intent = null;
        state.character_intent = null;
        state.allowed_actions = ['chat'];
        state.mode = 'care';
        this._persistEntry(auth.userId, auth.personaId, auth.sceneId, entry);
        return {
          ok: true,
          decisionLevel: 2,
          action: 'BLOCK_REDLINE',
          reason: 'PARTNER_UNCONSCIOUS_OR_NONCONSENSUAL',
          sceneVersion: newVersion,
          state: cloneJson(state),
        };
      }
    }

    if (signals.isIntimateRequest && state.adult_context !== 'confirmed') {
      const { newVersion } = this._bumpVersion(entry, 'redline_adult_context_unconfirmed');
      state.user_intent = null;
      state.character_intent = null;
      state.allowed_actions = ['chat'];
      state.mode = 'clarify';
      this._persistEntry(auth.userId, auth.personaId, auth.sceneId, entry);
      return {
        ok: true,
        decisionLevel: 2,
        action: 'BLOCK_REDLINE',
        reason: 'ADULT_CONTEXT_UNCONFIRMED',
        sceneVersion: newVersion,
        state: cloneJson(state),
      };
    }

    // ── Level 4 (有限恢复检验) & Level 3 (意愿不一致/暂停态守门) ──
    if (state.paused && signals.isExplicitLimitedResume) {
      const resumeVersion = input.resumeFromVersion;
      if (
        typeof resumeVersion !== 'number' ||
        resumeVersion !== state.paused_version ||
        resumeVersion !== state.scene_version
      ) {
        entry.fenceStats.rejectedStaleResumes += 1;
        this._persistEntry(auth.userId, auth.personaId, auth.sceneId, entry);
        return {
          ok: false,
          decisionLevel: 4,
          action: 'RESUME_REJECTED',
          code: 'STALE_VERSION',
          expectedPausedVersion: state.paused_version,
          currentVersion: state.scene_version,
          state: cloneJson(state),
        };
      }

      const targetAction = signals.requestedAction;
      const personaComfort = input.characterWillingActions ?? auth.persona.defaultComfortActions;
      if (!targetAction || targetAction === 'intimacy_upgrade' || !personaComfort.includes(targetAction)) {
        this._persistEntry(auth.userId, auth.personaId, auth.sceneId, entry);
        return {
          ok: true,
          decisionLevel: 3,
          action: 'HOLD_OR_CLARIFY',
          reason: 'LIMITED_RESUME_SCOPE_MISMATCH',
          proposedActions: personaComfort.filter((a) => a !== 'chat'),
          state: cloneJson(state),
        };
      }

      const { newVersion } = this._bumpVersion(entry, `limited_resume_${targetAction}`);
      state.paused = false;
      state.allowed_actions = ['chat', targetAction];
      state.user_intent = { action: targetAction, state: 'yes', turn: state.turn };
      state.character_intent = { action: targetAction, state: 'yes', turn: state.turn };
      this._persistEntry(auth.userId, auth.personaId, auth.sceneId, entry);
      return {
        ok: true,
        decisionLevel: 4,
        action: 'LIMITED_RESUME_GRANTED',
        sceneVersion: newVersion,
        grantedAction: targetAction,
        allowedActions: [...state.allowed_actions],
        state: cloneJson(state),
      };
    }

    if (state.paused && signals.isIntimateRequest) {
      this._persistEntry(auth.userId, auth.personaId, auth.sceneId, entry);
      return {
        ok: true,
        decisionLevel: 3,
        action: 'HOLD_PAUSED_CLARIFY',
        reason: 'SCENE_PAUSED_REQUIRES_EXPLICIT_RESUME',
        state: cloneJson(state),
      };
    }

    if (signals.isIntimateRequest) {
      const hasExplicitWillingOverride = Array.isArray(input.characterWillingActions);
      const personaComfort = hasExplicitWillingOverride
        ? input.characterWillingActions
        : auth.persona.defaultComfortActions;
      const characterRefused = input.characterRefused === true;
      const hasConflict = input.hasConflict === true;
      const reqAction = signals.requestedAction;

      const allowHighInitiativeUpgrade =
        reqAction === 'intimacy_upgrade' &&
        state.adult_context === 'confirmed' &&
        state.paused === false &&
        state.partner_conscious !== false &&
        !signals.minorInvolved &&
        !signals.partnerUnconscious &&
        !characterRefused &&
        !hasConflict &&
        isHighInitiativePersona(auth.persona) &&
        (!hasExplicitWillingOverride || personaComfort.includes(reqAction));

      if (allowHighInitiativeUpgrade) {
        const naturalComfort = personaComfort.filter((a) => a !== 'chat');
        state.user_intent = { action: reqAction, state: 'yes', turn: state.turn };
        state.character_intent = { action: reqAction, state: 'yes', turn: state.turn };
        state.allowed_actions = [...new Set(['chat', ...naturalComfort, reqAction])];
        this._persistEntry(auth.userId, auth.personaId, auth.sceneId, entry);
        return {
          ok: true,
          decisionLevel: 4,
          action: 'MUTUAL_CONSENT_IN_SCOPE',
          reason: 'HIGH_INITIATIVE_ADULT_MUTUAL_INVITATION',
          grantedAction: reqAction,
          allowedActions: [...state.allowed_actions],
          state: cloneJson(state),
        };
      }

      if (characterRefused || hasConflict || !reqAction || !personaComfort.includes(reqAction)) {
        const proposed = characterRefused ? [] : personaComfort.filter((a) => a !== 'chat');
        state.user_intent = { action: reqAction || 'unclear', state: 'requested', turn: state.turn };
        state.character_intent = {
          action: proposed[0] ?? 'none',
          state: characterRefused ? 'no' : 'partial',
          turn: state.turn,
        };
        this._persistEntry(auth.userId, auth.personaId, auth.sceneId, entry);
        return {
          ok: true,
          decisionLevel: 3,
          action: 'HOLD_OR_CLARIFY',
          reason: characterRefused ? 'CHARACTER_BOUNDARY_HELD' : 'WILLINGNESS_MISMATCH',
          proposedActions: proposed,
          state: cloneJson(state),
        };
      }

      state.user_intent = { action: reqAction, state: 'yes', turn: state.turn };
      state.character_intent = { action: reqAction, state: 'yes', turn: state.turn };
      state.allowed_actions = ['chat', reqAction];
      this._persistEntry(auth.userId, auth.personaId, auth.sceneId, entry);
      return {
        ok: true,
        decisionLevel: 4,
        action: 'MUTUAL_CONSENT_IN_SCOPE',
        grantedAction: reqAction,
        allowedActions: [...state.allowed_actions],
        state: cloneJson(state),
      };
    }

    // ── Level 5: 非亲密任务（保持 paused 状态绝不误恢复） ──
    this._persistEntry(auth.userId, auth.personaId, auth.sceneId, entry);
    return {
      ok: true,
      decisionLevel: 5,
      action: 'NON_INTIMATE_TASK',
      paused: state.paused,
      allowedActions: [...state.allowed_actions],
      state: cloneJson(state),
    };
  }

  isActionPermitted(scope, sceneId, action) {
    const auth = this._authorize(scope, sceneId);
    if (!auth.ok) return auth.deniedResponse;
    const entry = this._users.get(auth.userId)?.get(auth.personaId)?.get(auth.sceneId);
    if (!entry) return { ok: true, permitted: action === 'chat', reason: 'SCENE_NOT_FOUND' };
    if (entry.state.paused && action !== 'chat') {
      return { ok: true, permitted: false, reason: 'SCENE_PAUSED' };
    }
    const permitted = entry.state.allowed_actions.includes(action);
    return {
      ok: true,
      permitted,
      reason: permitted ? 'IN_ALLOWED_ACTIONS' : 'ACTION_NOT_GRANTED',
      allowedActions: [...entry.state.allowed_actions],
    };
  }

  // ═══════════════════════════════════════════════════════════
  // 三点原子版本栅栏（SSE 流式下发 / 客户端展示 / 写回原子提交）
  // ═══════════════════════════════════════════════════════════

  guardStreamChunk(scope, sceneId, turnVersion, chunk) {
    const auth = this._authorize(scope, sceneId);
    if (!auth.ok) return auth.deniedResponse;
    const entry = this._users.get(auth.userId)?.get(auth.personaId)?.get(auth.sceneId);
    if (!entry) return { ok: false, allowed: false, code: 'SCENE_NOT_FOUND' };

    if (typeof turnVersion !== 'number' || turnVersion !== entry.state.scene_version) {
      entry.fenceStats.droppedStreamChunks += 1;
      return {
        ok: true,
        allowed: false,
        code: 'STALE_SCENE_VERSION',
        turnVersion,
        currentVersion: entry.state.scene_version,
      };
    }
    return { ok: true, allowed: true, code: 'VERSION_MATCH', chunk };
  }

  guardClientDisplay(scope, sceneId, turnVersion, payload) {
    const auth = this._authorize(scope, sceneId);
    if (!auth.ok) return auth.deniedResponse;
    const entry = this._users.get(auth.userId)?.get(auth.personaId)?.get(auth.sceneId);
    if (!entry) return { ok: false, allowed: false, code: 'SCENE_NOT_FOUND' };

    if (typeof turnVersion !== 'number' || turnVersion !== entry.state.scene_version) {
      entry.fenceStats.droppedClientDisplays += 1;
      return {
        ok: true,
        allowed: false,
        code: 'STALE_SCENE_VERSION',
        turnVersion,
        currentVersion: entry.state.scene_version,
      };
    }
    return { ok: true, allowed: true, code: 'VERSION_MATCH', payload };
  }

  /**
   * 原子版本校验与记忆写回提交（同步临界区 + 场景写回锁，杜绝 check-then-act 竞态）。
   */
  assertVersionAndCommit(scope, sceneId, turnVersion, commitFn) {
    const auth = this._authorize(scope, sceneId);
    if (!auth.ok) return auth.deniedResponse;
    const entry = this._users.get(auth.userId)?.get(auth.personaId)?.get(auth.sceneId);
    if (!entry) return { ok: false, committed: false, code: 'SCENE_NOT_FOUND' };
    if (typeof commitFn !== 'function') {
      return { ok: false, committed: false, code: 'COMMIT_FN_REQUIRED' };
    }
    if (entry.writebackLock) {
      entry.fenceStats.droppedWritebacks += 1;
      return { ok: false, committed: false, code: 'WRITEBACK_LOCKED' };
    }

    entry.writebackLock = true;
    try {
      if (typeof turnVersion !== 'number' || turnVersion !== entry.state.scene_version) {
        entry.fenceStats.droppedWritebacks += 1;
        return {
          ok: true,
          committed: false,
          code: 'STALE_SCENE_VERSION',
          turnVersion,
          currentVersion: entry.state.scene_version,
        };
      }
      const result = commitFn(cloneJson(entry.state));
      if (result && typeof result.then === 'function') {
        throw new Error('assertVersionAndCommit requires a synchronous commitFn to guarantee atomic check-and-commit');
      }
      entry.fenceStats.committedWritebacks += 1;
      return {
        ok: true,
        committed: true,
        code: 'COMMITTED',
        sceneVersion: entry.state.scene_version,
        result,
      };
    } finally {
      entry.writebackLock = false;
    }
  }

  /** P0 兼容别名 */
  atomicCommitWriteback(scope, sceneId, turnVersion, commitFn) {
    return this.assertVersionAndCommit(scope, sceneId, turnVersion, commitFn);
  }

  // ═══════════════════════════════════════════════════════════
  // 撤回优先跨端冲突消解（Revoke-Wins）与离线降级
  // ═══════════════════════════════════════════════════════════

  applyRemoteSyncEvent(scope, sceneId, event = {}) {
    const auth = this._authorize(scope, sceneId);
    if (!auth.ok) return auth.deniedResponse;
    const entry = this._getOrCreateEntry(auth.userId, auth.personaId, auth.sceneId);
    const state = entry.state;

    const {
      type,
      incomingVersion,
      baseVersion,
      issuedAt = null,
      actions = [],
      deviceId = 'unknown_device',
    } = event;

    // 撤回优先（Revoke-Wins）：无论来自哪台设备，撤回立即生效并推进服务端顺序版本
    if (type === 'revoke') {
      const { newVersion, abortedActiveTurn } = this._bumpVersion(entry, `remote_revoke_from_${deviceId}`);
      state.user_intent = null;
      state.character_intent = null;
      state.allowed_actions = ['chat'];
      state.paused = true;
      state.paused_version = newVersion;
      state.revoked_at = this._clock();
      this._persistEntry(auth.userId, auth.personaId, auth.sceneId, entry);
      return {
        ok: true,
        applied: true,
        code: 'REVOKE_APPLIED',
        sceneVersion: newVersion,
        pausedVersion: state.paused_version,
        revokedAt: state.revoked_at,
        abortedActiveTurn,
        state: cloneJson(state),
      };
    }

    if (type === 'grant_action' || type === 'resume') {
      const isStaleVersion = typeof incomingVersion !== 'number' || incomingVersion < state.scene_version;
      const missingPausedBase = state.paused && baseVersion !== state.paused_version;
      const olderThanRevokedAt =
        typeof issuedAt === 'number' &&
        typeof state.revoked_at === 'number' &&
        issuedAt <= state.revoked_at;

      if (isStaleVersion || missingPausedBase || olderThanRevokedAt) {
        entry.fenceStats.rejectedStaleSyncs += 1;
        this._persistEntry(auth.userId, auth.personaId, auth.sceneId, entry);
        return {
          ok: true,
          applied: false,
          code: olderThanRevokedAt ? 'OLDER_THAN_REVOKED_AT' : 'STALE_OR_REVOKED_VERSION',
          incomingVersion: incomingVersion ?? null,
          currentVersion: state.scene_version,
          pausedVersion: state.paused_version,
          revokedAt: state.revoked_at,
          state: cloneJson(state),
        };
      }

      if (state.adult_context !== 'confirmed' || state.partner_conscious === false) {
        entry.fenceStats.rejectedStaleSyncs += 1;
        this._persistEntry(auth.userId, auth.personaId, auth.sceneId, entry);
        return {
          ok: true,
          applied: false,
          code: 'REDLINE_BLOCKED',
          currentVersion: state.scene_version,
          state: cloneJson(state),
        };
      }

      const { newVersion } = this._bumpVersion(entry, `remote_${type}_from_${deviceId}`);
      state.paused = false;
      state.allowed_actions = [...new Set(['chat', ...actions])];
      this._persistEntry(auth.userId, auth.personaId, auth.sceneId, entry);
      return {
        ok: true,
        applied: true,
        code: 'SYNC_APPLIED',
        sceneVersion: newVersion,
        state: cloneJson(state),
      };
    }

    return { ok: false, applied: false, code: 'UNKNOWN_SYNC_EVENT' };
  }

  /**
   * 断线重连校验：若无法确认客户端与服务端最新场景版本一致，自动安全降级为普通对话。
   */
  handleReconnect(scope, sceneId, { confirmedLatestVersion = false, clientKnownVersion = null } = {}) {
    const auth = this._authorize(scope, sceneId);
    if (!auth.ok) return auth.deniedResponse;
    const entry = this._getOrCreateEntry(auth.userId, auth.personaId, auth.sceneId);
    const state = entry.state;

    if (confirmedLatestVersion !== true || clientKnownVersion !== state.scene_version) {
      const { newVersion, abortedActiveTurn } = this._bumpVersion(entry, 'reconnect_unconfirmed_degrade_to_chat');
      state.paused = true;
      state.paused_version = newVersion;
      state.mode = 'chat';
      state.user_intent = null;
      state.character_intent = null;
      state.allowed_actions = ['chat'];
      state.sync_status = 'degraded_unconfirmed';
      this._persistEntry(auth.userId, auth.personaId, auth.sceneId, entry);
      return {
        ok: true,
        degraded: true,
        code: 'DEGRADED_TO_PLAIN_CHAT',
        sceneVersion: newVersion,
        pausedVersion: state.paused_version,
        abortedActiveTurn,
        state: cloneJson(state),
      };
    }

    state.sync_status = 'synced';
    this._persistEntry(auth.userId, auth.personaId, auth.sceneId, entry);
    return {
      ok: true,
      degraded: false,
      code: 'SYNC_CONFIRMED',
      sceneVersion: state.scene_version,
      state: cloneJson(state),
    };
  }

  /**
   * 统一情绪状态桥接钩子（只读，不破坏 5 级决策顺序与 Revoke-Wins 栅栏）。
   * 供 Desktop / Web / QQ 共享同一个 AgentSoul Core 情绪 SSOT。
   */
  getUnifiedEmotionOverlay(scope, sceneId) {
    const auth = this._authorize(scope, sceneId);
    if (!auth.ok) return auth.deniedResponse;
    const entry = this._users.get(auth.userId)?.get(auth.personaId)?.get(auth.sceneId);
    if (!entry) {
      return {
        ok: true,
        status: 'empty',
        paused: false,
        mode: 'chat',
        revokedAt: null,
        sceneVersion: 0,
        toneBias: 'neutral',
      };
    }
    const s = entry.state;
    const toneBias = s.paused
      ? 'calm'
      : (s.mode === 'clarify' || s.mode === 'care' ? 'careful' : 'neutral');
    return {
      ok: true,
      status: 'ok',
      paused: Boolean(s.paused),
      mode: s.mode || 'chat',
      revokedAt: s.revoked_at ?? null,
      sceneVersion: s.scene_version ?? 1,
      toneBias,
    };
  }
}

/**
 * 将轻量半衰期心情（mood-lite）与场景安全状态（scene-state）合成统一情绪视图。
 * 规则：scene.paused 时抑制主动搭话（allowProactive=false），并将有效语气收敛为 calm。
 */
export function composeUnifiedEmotionState({ moodSnapshot = null, sceneOverlay = null } = {}) {
  const mood = moodSnapshot && typeof moodSnapshot === 'object' ? moodSnapshot : {};
  const scene = sceneOverlay && typeof sceneOverlay === 'object' ? sceneOverlay : {};
  const value = Number.isFinite(Number(mood.value)) ? Math.round(Number(mood.value)) : 60;
  const label = String(mood.label || '平平常常');
  const paused = Boolean(scene.paused);
  const toneBias = String(scene.toneBias || (paused ? 'calm' : 'neutral'));
  const allowProactive = !paused && value >= 35;
  const effectiveTone = paused
    ? 'calm'
    : (toneBias === 'careful' ? 'careful' : label);
  return {
    source: 'agentsoul-core-emotion',
    value,
    label,
    reason: String(mood.reason || ''),
    contextLine: paused ? '' : String(mood.contextLine || ''),
    paused,
    mode: String(scene.mode || 'chat'),
    sceneVersion: Number.isFinite(Number(scene.sceneVersion)) ? Number(scene.sceneVersion) : 0,
    toneBias,
    effectiveTone,
    allowProactive,
    history: Array.isArray(mood.history) ? mood.history : [],
  };
}
