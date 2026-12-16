// src/security/audience-policy.mjs —— 记忆受众/场景隔离与读写双向脱敏策略（Clean-Room MIT）
// ============================================================================
// 结构化可见性模型（Issue #35）：
//   audience : 'self' | 'owner' | 'group:<id>' | 'peer:<id>' | 'public'（历史未标记记录默认 'self'）
//   scene    : 'direct' | 'group' | 'federation' | 'system'（历史未标记记录默认 'direct'）
//
// 安全硬线：
//   1. Fail-closed：畸形/未知 viewer 或未知 audience 一律拒绝（allowed === false）；
//   2. 严格最小可见：group 仅可见 public 与本群 group:<id>；peer 仅可见 public 与本对端 peer:<id>；
//      public 仅可见 public；owner / self 本地特权视图可见全部合法受众记录；
//   3. 读写双向脱敏：写前 redactBeforePersist 清除凭据密钥，读侧 redactForViewer 按 viewer 级别
//      对非 owner 额外遮蔽用户目录、手机号、邮箱、证件号等个人隐私，同时保持 owner 可读技术输出完整。

import { redactHome } from '../util/redact-home.mjs';

export const DEFAULT_AUDIENCE = 'self';
export const DEFAULT_SCENE = 'direct';

export const SCENES = Object.freeze(['direct', 'group', 'federation', 'system']);
export const VIEWER_ROLES = Object.freeze(['owner', 'self', 'group', 'peer', 'public']);
export const PRIVILEGED_ROLES = Object.freeze(['owner', 'self']);

export const OWNER_VIEWER = Object.freeze({ role: 'owner', scene: 'direct' });
export const SELF_VIEWER = Object.freeze({ role: 'self', scene: 'direct' });
export const PUBLIC_VIEWER = Object.freeze({ role: 'public', scene: 'direct' });

const SCOPED_ID_RE = /^[^\s\0\r\n]{1,128}$/;
const STATIC_AUDIENCES = new Set(['self', 'owner', 'public']);
const SCENE_SET = new Set(SCENES);
const VIEWER_ROLE_SET = new Set(VIEWER_ROLES);

function extractScopedId(raw, prefix) {
  if (raw === undefined || raw === null) return null;
  if (typeof raw !== 'string' && typeof raw !== 'number') return null;
  const s = String(raw).trim();
  if (!s) return null;
  const head = prefix + ':';
  const id = s.startsWith(head) ? s.slice(head.length) : s;
  if (!id || !SCOPED_ID_RE.test(id)) return null;
  return id;
}

/**
 * 校验 audience 是否合法：'self' | 'owner' | 'public' | 'group:<id>' | 'peer:<id>'。
 */
export function isValidAudience(audience) {
  if (typeof audience !== 'string' || audience.length === 0) return false;
  if (STATIC_AUDIENCES.has(audience)) return true;
  if (audience.startsWith('group:')) {
    const id = audience.slice(6);
    return id.length > 0 && SCOPED_ID_RE.test(id);
  }
  if (audience.startsWith('peer:')) {
    const id = audience.slice(5);
    return id.length > 0 && SCOPED_ID_RE.test(id);
  }
  return false;
}

/**
 * 校验 scene 是否合法：'direct' | 'group' | 'federation' | 'system'。
 */
export function isValidScene(scene) {
  return typeof scene === 'string' && SCENE_SET.has(scene);
}

/**
 * 规范化并严格校验 viewer；畸形或未知角色返回 null（fail-closed）。
 */
export function normalizeViewer(viewer) {
  if (!viewer || typeof viewer !== 'object' || Array.isArray(viewer)) return null;
  const role = viewer.role;
  if (typeof role !== 'string' || !VIEWER_ROLE_SET.has(role)) return null;

  let scene = DEFAULT_SCENE;
  if (viewer.scene !== undefined && viewer.scene !== null) {
    if (!isValidScene(viewer.scene)) return null;
    scene = viewer.scene;
  } else if (role === 'group') {
    scene = 'group';
  } else if (role === 'peer') {
    scene = 'federation';
  }

  if (role === 'group') {
    const fromGroup = viewer.groupId !== undefined && viewer.groupId !== null
      ? extractScopedId(viewer.groupId, 'group')
      : null;
    const fromAud = viewer.audienceId !== undefined && viewer.audienceId !== null
      ? extractScopedId(viewer.audienceId, 'group')
      : null;
    if (viewer.groupId !== undefined && viewer.groupId !== null && !fromGroup) return null;
    if (viewer.audienceId !== undefined && viewer.audienceId !== null && !fromAud) return null;
    if (fromGroup && fromAud && fromGroup !== fromAud) return null;
    const gid = fromGroup || fromAud;
    if (!gid) return null;
    return {
      role: 'group',
      groupId: gid,
      peerId: null,
      audienceId: 'group:' + gid,
      scene,
    };
  }

  if (role === 'peer') {
    const fromPeer = viewer.peerId !== undefined && viewer.peerId !== null
      ? extractScopedId(viewer.peerId, 'peer')
      : null;
    const fromAud = viewer.audienceId !== undefined && viewer.audienceId !== null
      ? extractScopedId(viewer.audienceId, 'peer')
      : null;
    if (viewer.peerId !== undefined && viewer.peerId !== null && !fromPeer) return null;
    if (viewer.audienceId !== undefined && viewer.audienceId !== null && !fromAud) return null;
    if (fromPeer && fromAud && fromPeer !== fromAud) return null;
    const pid = fromPeer || fromAud;
    if (!pid) return null;
    return {
      role: 'peer',
      groupId: null,
      peerId: pid,
      audienceId: 'peer:' + pid,
      scene,
    };
  }

  return {
    role,
    groupId: null,
    peerId: null,
    audienceId: role,
    scene,
  };
}

/**
 * 仅在调用方完全省略 viewer（=== undefined）时回退到本地特权 owner 视图（向后兼容）；
 * 显式传入 null 或畸形对象时原样透传以便 fail-closed 拦截。
 */
export function resolveViewerOrDefault(viewer, fallback = OWNER_VIEWER) {
  if (viewer === undefined) return fallback;
  return viewer;
}

/**
 * 判断 viewer 是否为合法的本地特权视角（owner 或 self）。
 */
export function isPrivilegedViewer(viewer) {
  const v = normalizeViewer(viewer);
  return Boolean(v && (v.role === 'owner' || v.role === 'self'));
}

/**
 * 提取记录的 audience；显式但非法的 audience 返回 null（fail-closed）；缺失时按历史默认 'self'。
 */
export function extractRecordAudience(record) {
  if (!record || typeof record !== 'object') return null;
  if (record.audience !== undefined && record.audience !== null) {
    return isValidAudience(record.audience) ? record.audience : null;
  }
  if (record.metadata && typeof record.metadata === 'object'
    && record.metadata.audience !== undefined && record.metadata.audience !== null) {
    return isValidAudience(record.metadata.audience) ? record.metadata.audience : null;
  }
  return DEFAULT_AUDIENCE;
}

/**
 * 提取记录的 scene；显式但非法的 scene 返回 null（fail-closed）；缺失时按历史默认 'direct'。
 */
export function extractRecordScene(record) {
  if (!record || typeof record !== 'object') return null;
  if (record.scene !== undefined && record.scene !== null) {
    return isValidScene(record.scene) ? record.scene : null;
  }
  if (record.metadata && typeof record.metadata === 'object'
    && record.metadata.scene !== undefined && record.metadata.scene !== null) {
    return isValidScene(record.metadata.scene) ? record.metadata.scene : null;
  }
  return DEFAULT_SCENE;
}

/**
 * 纯函数访问控制判定：给定记忆记录与 viewer，判断该 viewer 是否有权读取该记录。
 * 任何未知/畸形 viewer、未知/畸形 audience 或 scene 一律 fail-closed 返回 false。
 */
export function allowed(record, viewer) {
  const v = normalizeViewer(viewer);
  if (!v) return false;

  const aud = extractRecordAudience(record);
  if (!aud) return false;

  const scn = extractRecordScene(record);
  if (!scn) return false;

  if (v.role === 'owner' || v.role === 'self') {
    return true;
  }
  if (v.role === 'group') {
    return aud === 'public' || aud === ('group:' + v.groupId);
  }
  if (v.role === 'peer') {
    return aud === 'public' || aud === ('peer:' + v.peerId);
  }
  if (v.role === 'public') {
    return aud === 'public';
  }
  return false;
}

/**
 * 根据上下文自动推导新记录的 { audience, scene } 标签。
 * 遇到未知/畸形显式 audience 时 fail-closed 回落到最严格的 'self'。
 */
export function inferAudienceFromContext({ source, scene, groupId, peerId, audience } = {}) {
  const validScene = isValidScene(scene) ? scene : null;

  // 1. 显式 audience
  if (audience !== undefined && audience !== null && String(audience) !== '') {
    if (isValidAudience(audience)) {
      let derivedScene = validScene;
      if (!derivedScene) {
        if (audience.startsWith('group:')) derivedScene = 'group';
        else if (audience.startsWith('peer:')) derivedScene = 'federation';
        else derivedScene = DEFAULT_SCENE;
      }
      return { audience, scene: derivedScene };
    }
    // 显式但畸形：fail-closed 收敛到最严格私有作用域 'self'
    return { audience: DEFAULT_AUDIENCE, scene: validScene || DEFAULT_SCENE };
  }

  // 2. 显式 groupId
  const gid = extractScopedId(groupId, 'group');
  if (gid) {
    return { audience: 'group:' + gid, scene: validScene || 'group' };
  }

  // 3. 显式 peerId
  const pid = extractScopedId(peerId, 'peer');
  if (pid) {
    return { audience: 'peer:' + pid, scene: validScene || 'federation' };
  }

  // 4. 从 source 字符串推导
  const src = typeof source === 'string' ? source.trim() : '';
  if (src) {
    const grpMatch = /^(?:qq:)?group:([^\s\0\r\n]{1,128})$/i.exec(src);
    if (grpMatch) {
      return { audience: 'group:' + grpMatch[1], scene: validScene || 'group' };
    }
    const peerMatch = /^(?:peer|federation):([^\s\0\r\n]{1,128})$/i.exec(src);
    if (peerMatch) {
      return { audience: 'peer:' + peerMatch[1], scene: validScene || 'federation' };
    }
    if (/^public(?:$|:)/i.test(src)) {
      return { audience: 'public', scene: validScene || DEFAULT_SCENE };
    }
    if (/^(?:owner|private)(?:$|:)/i.test(src)) {
      return { audience: 'owner', scene: validScene || DEFAULT_SCENE };
    }
    if (/^system(?:$|:)/i.test(src)) {
      return { audience: DEFAULT_AUDIENCE, scene: validScene || 'system' };
    }
  }

  // 5. 无显式作用域时回落到 'self'（绝不自动降格为 public）
  return {
    audience: DEFAULT_AUDIENCE,
    scene: validScene || DEFAULT_SCENE,
  };
}

/**
 * 从存储行（echo_words / echo_summaries / gn / activeChain）推导可见性元数据。
 * 优先级：显式 audience 列 → full_json.audience → ws 标签（audience:* / group:* / peer:* / public）
 * → session 前缀（group:* / peer:* / public）→ 历史默认 'self'。
 */
export function inferAudienceFromStorageRow(row) {
  if (!row || typeof row !== 'object') {
    return { audience: DEFAULT_AUDIENCE, scene: DEFAULT_SCENE };
  }
  if (row.audience !== undefined && row.audience !== null) {
    return {
      audience: row.audience,
      scene: row.scene !== undefined && row.scene !== null ? row.scene : DEFAULT_SCENE,
    };
  }
  const fullJsonRaw = row.full_json !== undefined ? row.full_json : row.fullJson;
  if (typeof fullJsonRaw === 'string' && fullJsonRaw.includes('audience')) {
    try {
      const parsed = JSON.parse(fullJsonRaw);
      if (parsed && typeof parsed === 'object' && parsed.audience !== undefined && parsed.audience !== null) {
        return {
          audience: parsed.audience,
          scene: parsed.scene !== undefined && parsed.scene !== null ? parsed.scene : DEFAULT_SCENE,
        };
      }
    } catch { /* 非法 JSON 不放宽，继续走保守判定 */ }
  }
  if (typeof row.ws === 'string' && row.ws.trim() !== '') {
    const ws = row.ws.trim();
    if (ws.startsWith('audience:')) {
      const tagged = ws.slice(9).trim();
      return {
        audience: tagged,
        scene: tagged.startsWith('group:') ? 'group' : (tagged.startsWith('peer:') ? 'federation' : DEFAULT_SCENE),
      };
    }
    if (ws === 'public' || ws.startsWith('group:') || ws.startsWith('peer:')) {
      return inferAudienceFromContext({ audience: ws });
    }
  }
  if (typeof row.session === 'string' && row.session.trim() !== '') {
    const sess = row.session.trim();
    if (sess.startsWith('group:') || sess.startsWith('peer:') || sess === 'public' || sess.startsWith('public:')) {
      return inferAudienceFromContext({ source: sess });
    }
  }
  return { audience: DEFAULT_AUDIENCE, scene: DEFAULT_SCENE };
}

// ── 读写双向脱敏规则 ────────────────────────────────────────────────────────

const PERSIST_SECRET_RULES = [
  [/-----BEGIN [A-Z0-9 ]*PRIVATE KEY-----[\s\S]*?-----END [A-Z0-9 ]*PRIVATE KEY-----/g, '[REDACTED_PRIVATE_KEY]'],
  [/\b(?:sk-ant-|sk-|rk-|pk-)[A-Za-z0-9._-]{8,}\b/g, 'sk-***'],
  [/\b(?:gh[pousr]_[A-Za-z0-9]{16,}|github_pat_[A-Za-z0-9_]{20,}|glpat[-_][A-Za-z0-9_-]{16,}|xox[abprs]-[A-Za-z0-9-]{10,}|AKIA[0-9A-Z]{16}|AIza[0-9A-Za-z_-]{20,})\b/g, '[REDACTED_TOKEN]'],
  // Authorization: Bearer <token>（兼容普通文本、HTTP 头与 JSON 带双引号键值）
  [/(["']?\bauthorization\b["']?\s*[:=]\s*["']?Bearer\s+)(?!\*{3,}|\[REDACTED)([^\s"',;}\]]{4,})(["']?)/gi, '$1***$3'],
  [/\b(Bearer\s+)(?!\*{3,}|\[REDACTED)[A-Za-z0-9._~+/=-]{6,}/gi, '$1***'],
  // 设备 Cookie（as_chat=<token>）与 X-Chat-Token（兼容 JSON 带引号键与 HTTP 头）
  [/\b(as_chat\s*=\s*)(?!\*{3,}|\[REDACTED)([^\s;"',}\]]{4,})/gi, '$1***'],
  [/(["']?\bx[-_]chat[-_]token\b["']?\s*[:=]\s*["']?)(?!\*{3,}|\[REDACTED)([^\s"',;}\]]{4,})(["']?)/gi, '$1***$3'],
  // 通用键值凭据（兼容裸键、单引号/双引号 JSON 键，例如 {"token":"..."} / {"apiKey":"..."}）
  [/(["']?\b(?:api[_-]?key|apikey|access[_-]?token|auth[_-]?token|refresh[_-]?token|client[_-]?secret|secret[_-]?key|device[_-]?token|session[_-]?token|chat[_-]?token|token|secret|password|passwd|authorization|cookie)\b["']?\s*[:=]\s*["']?)(?!Bearer\b|\*{3,}|\[REDACTED)([^\s"',;}\]]{4,})(["']?)/gi, '$1***$3'],
  [/(https?:\/\/)[^/\s@:]+:[^/\s@]+@/gi, '$1***@'],
];

const NON_OWNER_PRIVACY_RULES = [
  // Windows 用户目录路径（任意盘符）
  [/[A-Za-z]:(?:\\|\/)Users(?:\\|\/)[^\\/\s'"`,;)}\]]+/gi, '<HOME>'],
  // POSIX 用户目录路径（/Users/<name> 或 /home/<name>）
  [/(^|[\s"'`(=:,;[])\/(?:Users|home)\/[^/\s'"`,;)}\]]+/g, '$1<HOME>'],
  // 电子邮箱
  [/\b[A-Za-z0-9._%+-]+@[A-Za-z0-9.-]+\.[A-Za-z]{2,}\b/g, '[REDACTED_EMAIL]'],
  // 18 位中国大陆居民身份证号
  [/(?<!\d)[1-9]\d{5}(?:19|20)\d{2}(?:0[1-9]|1[0-2])(?:0[1-9]|[12]\d|3[01])\d{3}[\dXx](?!\d)/g, '[REDACTED_ID]'],
  // SSN 格式证件号（NNN-NN-NNNN）
  [/(?<![A-Za-z0-9-])\d{3}-\d{2}-\d{4}(?![A-Za-z0-9-])/g, '[REDACTED_ID]'],
  // 中国大陆手机号（含可选 +86 与分隔符）
  [/(?<!\d)(?:\+?86[-\s]?)?1[3-9]\d[-\s]?\d{4}[-\s]?\d{4}(?!\d)/g, '[REDACTED_PHONE]'],
  // 常见带区号/分隔符电话号码（避免误伤 YYYY-MM-DD 与 UUID）
  [/(?<![A-Za-z0-9-])(?:\+\d{1,3}[-\s])?(?:\(\d{3}\)[-\s]?|\d{3}[-\s])\d{3}[-\s]\d{4}(?![A-Za-z0-9-])/g, '[REDACTED_PHONE]'],
];

/**
 * 写前脱敏：持久化前屏蔽所有高敏凭据模式（sk-... / Bearer / token= / 私钥块 / URL 凭据），
 * 保持正常技术文本完整可读。
 */
export function redactBeforePersist(text) {
  if (text === null || text === undefined) return '';
  let out = String(text);
  for (const [re, rep] of PERSIST_SECRET_RULES) {
    out = out.replace(re, rep);
  }
  return out;
}

/**
 * 读侧按视角脱敏：
 * - owner / self 本地特权视角：屏蔽高敏凭据模式，保留完整可读的技术路径、诊断输出与联系信息；
 * - 非特权视角（group / peer / public）及畸形/未知 viewer（fail-closed）：额外遮蔽用户目录路径、
 *   邮箱、手机号与证件号等个人隐私。
 */
export function redactForViewer(text, viewer) {
  if (text === null || text === undefined) return '';
  let out = redactBeforePersist(String(text));
  if (isPrivilegedViewer(viewer)) {
    return out;
  }
  for (const [re, rep] of NON_OWNER_PRIVACY_RULES) {
    out = out.replace(re, rep);
  }
  out = redactHome(out);
  return out;
}
