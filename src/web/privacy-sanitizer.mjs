// src/web/privacy-sanitizer.mjs
// 自包含运行时隐私与密钥扫描/脱敏引擎（与 .githooks/privacy-guard.mjs 规则同源对齐）
//
// ★ 为什么独立在 src/web/ 内而不是静态 import ../../.githooks/privacy-guard.mjs：
//   发行版/便携包载荷白名单（tools/payload-policy.mjs PAYLOAD_TREES）仅打包 src/sql/seed/bin/themes，
//   不包含开发仓根目录的 .githooks/。若运行时模块静态依赖 ../../.githooks/privacy-guard.mjs，
//   便携版 app/<ver>/ 启动 Core 时会直接抛 ERR_MODULE_NOT_FOUND 崩服。
//   本模块零外部仓库依赖、零 git 子进程调用，100% 随 src/ 打包闭环。

import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';

const SECRET_PATTERNS = [
  { name: 'OpenAI/DeepSeek API key (sk-)', re: /\bsk-[A-Za-z0-9_-]{20,}/g },
  { name: 'Anthropic key (sk-ant-)', re: /\bsk-ant-[A-Za-z0-9_-]{20,}/g },
  { name: 'GitHub token', re: /\bgh[pousr]_[A-Za-z0-9]{30,}/g },
  { name: 'GitHub fine-grained PAT', re: /\bgithub_pat_[A-Za-z0-9_]{50,}/g },
  { name: 'AWS Access Key', re: /\bAKIA[0-9A-Z]{16}/g },
  { name: 'Google API key', re: /\bAIza[0-9A-Za-z_-]{35}/g },
  { name: 'Slack token', re: /\bxox[baprs]-[0-9A-Za-z-]{10,}/g },
  { name: 'Private key block', re: /-----BEGIN (?:RSA |EC |OPENSSH |PGP )?PRIVATE KEY-----/g },
  {
    name: 'Hardcoded secret/token literal',
    re: /["']?(?:api[_-]?key|secret[_-]?key|access[_-]?token|auth[_-]?token|client[_-]?secret|password|passwd)["']?\s*[:=]\s*["'][^"'\s]{10,}["']/gi,
  },
];

const SECRET_VALUE_ALLOW = [
  /x{8,}/i, /your[_-]?/i, /<[^>]*>/, /example/i, /placeholder/i, /changeme/i, /redacted/i, /\*{3,}/,
  /mock/i, /dummy/i, /fake/i, /sample/i, /test/i, /canary/i, /overwrite[-_]?attempt/i, /\$\{/,
  /[:=]\s*["'][A-Z][A-Z0-9_]{3,}["']$/,
  /[:=]\s*["'](?:dpapi|env):[A-Za-z0-9_.-]+["']$/i,
];

const SAFE_TEST_IDS = new Set([
  '10001', '10002', '10003', '12345',
  '123456', '1234567', '12345678', '123456789', '1234567890',
  '111111', '222222', '333333', '444444', '555555', '666666', '777777', '888888', '999999',
  '10000001', '10000002', '10000003', '10000004', '10000005', '10000006', '10000007', '10000008', '10000009',
  '90000001', '90000002', '90000003',
]);

const SEP = '(?:\\\\{1,4}|/)';
const TERM_CHARS = '"\'`;,)\\s\\uFF09\\uFF0C\\u3002\\uFF1B\\uFF1A\\u3001\\u300D\\u300F\\u201D\\u2019';
const HOME_EXCLUDE = '(?!(?:<[^>]+>|%[^%]+%|…)|(?:your|example|user|users|public|default|All Users|name|runner|runneradmin|PRIVATE-[A-Za-z0-9-]+'
  + '|node|linuxbrew|Shared|ubuntu|vagrant|ec2-user|admin|guest|git|app|codespace|vscode|jovyan|root|nobody)(?:' + SEP + '|[' + TERM_CHARS + ']|$))';
const NAME_HEAD = '[^\\\\/:*?"\'`<>|\\r\\n\\t\\s$%\\[{(.…]';
const NAME_SPACED = NAME_HEAD + '[^\\\\/:*?"\'`<>|\\r\\n\\t]{0,63}?(?=' + SEP + ')';
const NAME_TAIL = NAME_HEAD + '[^\\\\/:*?"\'`<>|\\r\\n\\t' + TERM_CHARS + ']{0,63}(?=[' + TERM_CHARS + ']|$)';
const homeReplace = (_m, pre, root, sep) => pre + root + sep + '<USER>';

const GENERIC_RULES = [
  {
    name: 'Windows user home directory',
    re: new RegExp('([A-Za-z]:' + SEP + ')(Users)(' + SEP + ')' + HOME_EXCLUDE + '(?:(' + NAME_SPACED + ')|(' + NAME_TAIL + '))', 'gi'),
    replace: homeReplace,
  },
  {
    name: 'POSIX user home directory',
    re: new RegExp('((?:^|[\\s"\'`(=:]|file://|(?:/mnt)?/[A-Za-z](?=/' + 'Users/)))(/(?:ho' + 'me|Us' + 'ers))(/)' + HOME_EXCLUDE + '(?:(' + NAME_SPACED.replace('(?=' + SEP + ')', '(?=/)') + ')|(' + NAME_TAIL + '))', 'gm'),
    replace: homeReplace,
  },
  {
    name: 'Personal OneBot config filename',
    re: /\bonebot_(\d{5,})\.json\b/gi,
    replace: (m, id) => (SAFE_TEST_IDS.has(String(id)) ? m : 'onebot_<botQQ>.json'),
  },
];

const QQ_ID_PATTERNS = [
  /(?:\[CQ:at,qq=|\bqq\b["']?\s*(?:={2,3}|[=:：])\s*["']?(?:群|私聊)?|Q\s*Q\s*号(?:码)?\s*[:：]?\s*|群\s*号(?:码)?\s*[:：]?\s*|<at:|<reply:)(\d{5,11})(?!\d)/gi,
  /\b(?:group_id|user_id|self_id|target_id|operator_id|groupId|userId|selfId|targetId|uin|ownerQQ|botQQ|masterQQ|adminQQ|selfQQ|qqId|qqNumber)\b["']?\s*(?:[!=]={1,2}|[:=：])\s*["']?(\d{6,11})(?!\d)/gi,
  /\b(?:group|private):(\d{6,11})(?!\d)/gi,
];

function isPlaceholderId(id) {
  const n = Number(id);
  return SAFE_TEST_IDS.has(id) || /^(\d)\1+$/.test(id)
    || /^[1-9]0{2,}\d{0,3}$/.test(id)
    || (n >= 10000000 && n <= 10000100) || (n >= 90000000 && n <= 90000100);
}

function escapeRe(s) {
  return s.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
}

export function loadLocalPrivacyRules() {
  const rulesPath = process.env.AGENT_SOUL_PRIVACY_RULES
    || path.join(os.homedir(), '.config', 'agent-soul', 'privacy-rules.json');
  try {
    if (!rulesPath || !fs.existsSync(rulesPath)) return { literals: [] };
    const raw = JSON.parse(fs.readFileSync(rulesPath, 'utf8').replace(/^\uFEFF/, ''));
    const literals = Array.isArray(raw?.literals) ? raw.literals : [];
    const compiled = literals
      .filter((x) => x && typeof x.match === 'string' && x.match.length > 0 && typeof x.replace === 'string')
      .sort((a, b) => b.match.length - a.match.length)
      .map((x) => ({
        name: x.name || 'Local privacy rule',
        re: new RegExp(escapeRe(x.match), x.flags || 'g'),
        replace: x.replace,
      }));
    return { literals: compiled };
  } catch {
    return { literals: [] };
  }
}

export function scanAndSanitizeText(relPath, content, localRules, opts = {}) {
  const secretHits = [];
  const privacyHits = [];
  const unknownIdHits = [];
  const text = String(content == null ? '' : content);
  const normPath = String(relPath || '').replace(/\\/g, '/');
  const skipSanitizeSelf = normPath === '.githooks/privacy-guard.mjs'
    || normPath === '.githooks/secret-scan.mjs'
    || normPath === 'src/web/privacy-sanitizer.mjs';

  const lines = text.split(/\r?\n/);
  lines.forEach((line, i) => {
    const ln = i + 1;
    for (const p of SECRET_PATTERNS) {
      p.re.lastIndex = 0;
      for (const m of line.matchAll(p.re)) {
        if (!SECRET_VALUE_ALLOW.some((a) => a.test(m[0]))) {
          secretHits.push({ file: relPath, line: ln, kind: p.name });
          break;
        }
      }
    }
    if (!skipSanitizeSelf) {
      for (const r of [...(localRules?.literals || []), ...GENERIC_RULES]) {
        r.re.lastIndex = 0;
        if (r.re.test(line)) {
          privacyHits.push({ file: relPath, line: ln, kind: r.name });
        }
      }
      if (!opts.skipUnknownQqCheck) {
        for (const re of QQ_ID_PATTERNS) {
          re.lastIndex = 0;
          let m;
          while ((m = re.exec(line)) !== null) {
            if (!isPlaceholderId(m[1])) {
              unknownIdHits.push({ file: relPath, line: ln, kind: 'Non-placeholder numeric ID in chat/QQ context' });
            }
          }
        }
      }
    }
  });

  let sanitized = text;
  if (opts.autoFix && !skipSanitizeSelf) {
    for (const r of [...(localRules?.literals || []), ...GENERIC_RULES]) {
      r.re.lastIndex = 0;
      sanitized = sanitized.replace(r.re, r.replace);
    }
  }

  return {
    secretHits,
    privacyHits,
    unknownIdHits,
    contractErrors: [],
    changed: sanitized !== text,
    sanitized,
  };
}
