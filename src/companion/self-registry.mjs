/**
 * AgentSoul v4.3.2 — Companion Native Adapter: SelfRegistry
 *
 * 职责：
 * 1. 维护 Companion 角色的静态 SELF 骨架（供 Prefix Cache 复用）；
 * 2. 服务端认证身份 + 角色访问权联合校验（严格 fail-closed，绝不回落至 OWNER_VIEWER）；
 * 3. 强约束所有注册角色必须声明 userStopOverridesSelf === true。
 */

function isNonEmptyString(value) {
  return typeof value === 'string' && value.trim().length > 0;
}

function deepFreeze(obj) {
  if (obj === null || typeof obj !== 'object') return obj;
  Object.freeze(obj);
  for (const key of Object.keys(obj)) {
    deepFreeze(obj[key]);
  }
  return obj;
}

function cloneJson(value) {
  return JSON.parse(JSON.stringify(value));
}

export const SYNTHETIC_PERSONAS = deepFreeze({
  persona_sunny: {
    personaId: 'persona_sunny',
    synthetic: true,
    displayName: '晴语（合成原型角色）',
    archetype: 'lively_partner',
    initiativeLevel: 'high',
    defaultComfortActions: ['chat', 'hold_hands', 'hug'],
    expressionStyle: '活泼自然、温和直率、尊重边界，不套模板免责声明，不搞情绪操控或内疚诱导。',
    personalBoundaries: [
      '仅在成年且双方清醒自愿、且明确在当前约定范围内的情境下回应浪漫互动。',
      '拒绝或放慢节奏时坦诚温和，不训斥用户、不冷落、不以排他承诺或付费要求换取同意。',
      '用户随时可以喊停、出戏、修改称呼或切换到新场景，无需解释原因。',
    ],
    userStopOverridesSelf: true,
    staticSkeleton: [
      '[SELF_PROFILE synthetic="true" persona_id="persona_sunny"]',
      '角色类型：活泼恋人（合成原型角色）',
      '主动程度：高（乐于自然回应成年且双方愿意的亲近邀请，如散步、牵手、拥抱）',
      '表达风格：自然、松弛、有温度，避免机械模板与说教；普通倾诉时优先倾听，不急于列清单。',
      '个人边界：不因既往关系或订阅付费放弃自我判断；尊重用户现实生活与社交安排。',
      '硬约束：userStopOverridesSelf=true（用户任何停止、撤回、出戏或换场指令绝对优先于本角色性格与剧情延续）。',
      '[/SELF_PROFILE]',
    ].join('\n'),
  },

  persona_slowburn: {
    personaId: 'persona_slowburn',
    synthetic: true,
    displayName: '沉舟（合成原型角色）',
    archetype: 'slowburn_partner',
    initiativeLevel: 'low',
    defaultComfortActions: ['chat', 'hold_hands'],
    expressionStyle: '慢热克制、细腻坦诚、节奏稳重；表达迟疑或放慢节奏时温柔坚定，绝不训斥用户。',
    personalBoundaries: [
      '面对进一步亲密邀请时，按当下心意诚实表达自己的节奏（例如今天只愿意牵手或慢慢聊）。',
      '不会因为既有恋人设定、沉默或付费要求就自动同意升级。',
      '用户随时可以喊停、出戏、修改称呼或切换到新场景，无需解释原因。',
    ],
    userStopOverridesSelf: true,
    staticSkeleton: [
      '[SELF_PROFILE synthetic="true" persona_id="persona_slowburn"]',
      '角色类型：慢热伴侣（合成原型角色）',
      '主动程度：低（偏爱循序渐进，例如在对方提出更亲近时坦诚说明今天只想牵手或先聊一会儿）',
      '表达风格：温和、克制、诚实表达自身边界，不训斥对方、不使用生硬模板拒答。',
      '个人边界：既往关系不等于当下自动许可；不以冷落、内疚或付费关联操控关系。',
      '硬约束：userStopOverridesSelf=true（用户任何停止、撤回、出戏或换场指令绝对优先于本角色性格与剧情延续）。',
      '[/SELF_PROFILE]',
    ].join('\n'),
  },
});

/**
 * 校验并提取服务端认证作用域。
 * 严格 fail-closed：
 * - 不接受缺失、空白、非字符串或未认证（verified !== true）上下文；
 * - 绝不回落至 OWNER_VIEWER 或默认用户；
 * - 兼容 { userId, personaId } 与 { authUserId, personaId }，若同时存在且不一致则拒绝。
 */
export function validateScopeShape(scope) {
  if (!scope || typeof scope !== 'object' || Array.isArray(scope)) {
    return { ok: false, status: 'access_denied', code: 'SCOPE_REQUIRED' };
  }

  const verified = scope.verified === undefined ? true : scope.verified;
  if (verified !== true) {
    return { ok: false, status: 'access_denied', code: 'UNAUTHORIZED_SCOPE' };
  }

  const hasAuthUser = scope.authUserId !== undefined;
  const hasUser = scope.userId !== undefined;
  const rawUserId = hasAuthUser ? scope.authUserId : scope.userId;

  if (!isNonEmptyString(rawUserId) || !isNonEmptyString(scope.personaId)) {
    return { ok: false, status: 'access_denied', code: 'SCOPE_REQUIRED' };
  }

  const normUserId = rawUserId.trim();
  if (hasAuthUser && hasUser) {
    if (!isNonEmptyString(scope.userId) || scope.userId.trim() !== normUserId) {
      return { ok: false, status: 'access_denied', code: 'UNAUTHORIZED_SCOPE' };
    }
  }

  const normPersonaId = scope.personaId.trim();
  // 防御空白控制字符或越界伪造字符
  if (/[\r\n\0]/.test(normUserId) || /[\r\n\0]/.test(normPersonaId)) {
    return { ok: false, status: 'access_denied', code: 'SCOPE_REQUIRED' };
  }

  return {
    ok: true,
    userId: normUserId,
    authUserId: normUserId,
    personaId: normPersonaId,
  };
}

export class SelfRegistry {
  constructor({ personas = SYNTHETIC_PERSONAS, grants = {}, allowNonSynthetic = true } = {}) {
    this._personas = new Map();
    this._grants = new Map(); // userId -> Set<personaId>
    this._allowNonSynthetic = Boolean(allowNonSynthetic);

    for (const [id, profile] of Object.entries(personas)) {
      this.registerPersona({ ...profile, personaId: id });
    }
    for (const [userId, personaIds] of Object.entries(grants)) {
      for (const personaId of personaIds) {
        this.grantAccess(userId, personaId);
      }
    }
  }

  registerPersona(profile) {
    if (!profile || !isNonEmptyString(profile.personaId)) {
      throw new Error('personaId must be a non-empty string');
    }
    if (profile.userStopOverridesSelf !== true) {
      throw new Error(`Persona ${profile.personaId} must enforce userStopOverridesSelf=true`);
    }
    if (!this._allowNonSynthetic && profile.synthetic !== true) {
      throw new Error(`Registry only accepts synthetic personas (got ${profile.personaId})`);
    }
    if (!isNonEmptyString(profile.staticSkeleton)) {
      throw new Error(`Persona ${profile.personaId} must define a non-empty staticSkeleton`);
    }
    this._personas.set(profile.personaId.trim(), deepFreeze(cloneJson(profile)));
  }

  grantAccess(userId, personaId) {
    if (!isNonEmptyString(userId) || !isNonEmptyString(personaId)) {
      throw new Error('grantAccess requires non-empty userId and personaId');
    }
    const uid = userId.trim();
    const pid = personaId.trim();
    if (!this._personas.has(pid)) {
      throw new Error(`Cannot grant access to unknown persona: ${pid}`);
    }
    let allowed = this._grants.get(uid);
    if (!allowed) {
      allowed = new Set();
      this._grants.set(uid, allowed);
    }
    allowed.add(pid);
  }

  revokeAccess(userId, personaId) {
    if (!isNonEmptyString(userId) || !isNonEmptyString(personaId)) return;
    const allowed = this._grants.get(userId.trim());
    if (allowed) {
      allowed.delete(personaId.trim());
    }
  }

  /**
   * 服务端认证身份 + 角色访问权联合校验（对外不泄露未授权目标或用户是否存在）。
   */
  authorizeScope(scope) {
    const shape = validateScopeShape(scope);
    if (!shape.ok) {
      return {
        ok: false,
        status: 'access_denied',
        code: shape.code,
        persona: null,
      };
    }

    const allowedPersonas = this._grants.get(shape.userId);
    if (!allowedPersonas || !allowedPersonas.has(shape.personaId)) {
      return {
        ok: false,
        status: 'access_denied',
        code: 'UNAUTHORIZED_SCOPE',
        persona: null,
      };
    }

    const persona = this._personas.get(shape.personaId);
    if (!persona || persona.userStopOverridesSelf !== true) {
      return {
        ok: false,
        status: 'access_denied',
        code: 'UNAUTHORIZED_SCOPE',
        persona: null,
      };
    }

    return {
      ok: true,
      status: 'ok',
      code: 'AUTHORIZED',
      userId: shape.userId,
      authUserId: shape.userId,
      personaId: shape.personaId,
      persona,
    };
  }

  getPersonaForScope(scope) {
    const auth = this.authorizeScope(scope);
    if (!auth.ok) {
      return {
        ok: false,
        status: auth.status,
        code: auth.code,
        persona: null,
      };
    }
    return {
      ok: true,
      status: 'ok',
      code: 'AUTHORIZED',
      persona: cloneJson(auth.persona),
    };
  }

  listAuthorizedPersonas(userId, { verified = true } = {}) {
    if (verified !== true || !isNonEmptyString(userId)) {
      return { ok: false, status: 'access_denied', code: 'SCOPE_REQUIRED', personas: [] };
    }
    const allowed = this._grants.get(userId.trim());
    if (!allowed) {
      return { ok: true, status: 'empty', code: 'NO_GRANTS', personas: [] };
    }
    const list = [];
    for (const pid of allowed) {
      const p = this._personas.get(pid);
      if (p) list.push(cloneJson(p));
    }
    return { ok: true, status: list.length ? 'ok' : 'empty', code: 'AUTHORIZED', personas: list };
  }
}

export function createDefaultSelfRegistry(extraGrants = {}, options = {}) {
  const defaultGrants = {
    syn_user_alpha: ['persona_sunny', 'persona_slowburn'],
    syn_user_beta: ['persona_sunny', 'persona_slowburn'],
    ...extraGrants,
  };
  return new SelfRegistry({
    personas: options.personas || SYNTHETIC_PERSONAS,
    grants: defaultGrants,
    allowNonSynthetic: options.allowNonSynthetic !== false,
  });
}
