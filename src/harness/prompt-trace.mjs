import crypto from 'node:crypto';
import fs from 'node:fs';
import path from 'node:path';
import { redactBody } from '../organs/guard.mjs';

const SOURCES = new Set(['focus', 'echo', 'hmm', 'plugin', 'runtime', 'steer']);

export class PromptTraceStore {
  constructor({ maxEntries = 100_000, now = Date.now, filePath = '' } = {}) {
    this.maxEntries = Math.max(1, Number(maxEntries) || 100_000);
    this.now = now;
    this.filePath = filePath ? path.resolve(filePath) : '';
    this.bySession = new Map();
    if (this.filePath) {
      try {
        for (const line of fs.readFileSync(this.filePath, 'utf8').split(/\r?\n/u)) {
          if (!line.trim()) continue;
          const row = JSON.parse(line);
          if (!row?.sessionId || !row?.traceId) continue;
          const rows = this.bySession.get(row.sessionId) || [];
          rows.push(Object.freeze(row));
          if (rows.length > this.maxEntries) rows.shift();
          this.bySession.set(row.sessionId, rows);
        }
      } catch { /* a malformed final trace record does not block runtime startup */ }
    }
  }

  record({ sessionId, runId, turnId, step, sections = [] } = {}) {
    if (!sessionId || !turnId || !Array.isArray(sections)) return [];
    const at = this.now();
    const createdAt = new Date(at).toISOString();
    const rows = sections.map((section, index) => {
      const content = sanitizePromptText(String(section?.text ?? section?.content ?? ''));
      const sectionId = String(section?.id || `section-${index}`);
      const source = SOURCES.has(section?.source) ? section.source : inferSource(sectionId);
      const contentHash = crypto.createHash('sha256').update(content, 'utf8').digest('hex');
      return Object.freeze({
        traceId: crypto.randomUUID(), sessionId: String(sessionId), ...(runId ? { runId: String(runId) } : {}),
        turnId: String(turnId), step: Math.max(0, Number(step) || 0), sectionId, source,
        revision: String(section?.revision || 'v1'), contentHash,
        chars: content.length, bytes: Buffer.byteLength(content, 'utf8'),
        ...(section?.pointer ? { pointer: sanitizePointer(section.pointer) } : {}), createdAt,
      });
    });
    const list = this.bySession.get(String(sessionId)) || [];
    list.push(...rows);
    if (list.length > this.maxEntries) list.splice(0, list.length - this.maxEntries);
    this.bySession.set(String(sessionId), list);
    if (this.filePath && rows.length) {
      fs.mkdirSync(path.dirname(this.filePath), { recursive: true });
      fs.appendFileSync(this.filePath, rows.map((row) => JSON.stringify(row)).join('\n') + '\n', 'utf8');
    }
    return rows;
  }

  query(sessionId, { limit = 500, after = null } = {}) {
    const rows = this.bySession.get(String(sessionId)) || [];
    const start = after ? Math.max(0, rows.findIndex((row) => row.traceId === after) + 1) : 0;
    return rows.slice(start, start + Math.max(1, Math.min(5000, Number(limit) || 500))).map((row) => ({ ...row }));
  }
}

function inferSource(id) {
  const value = String(id).toLowerCase();
  if (value.includes('focus')) return 'focus';
  if (value.includes('echo')) return 'echo';
  if (value.includes('hmm')) return 'hmm';
  if (value.includes('plugin')) return 'plugin';
  if (value.includes('steer')) return 'steer';
  return 'runtime';
}

function sanitizePromptText(text) {
  let redacted = String(text);
  try { redacted = String(redactBody(redacted)); } catch { redacted = '<REDACTED>'; }
  return redacted
    .replace(/\b(?:sk-[A-Za-z0-9_-]{12,}|gh[pousr]_[A-Za-z0-9]{16,}|Bearer\s+[A-Za-z0-9._~+/=-]{8,})\b/giu, '<REDACTED>')
    .replace(/((?:x-soul-token|authorization|api[_-]?key|password)\s*[:=]\s*)[^\s,;]+/giu, '$1<REDACTED>')
    .replace(/[A-Za-z]:[\\/]+Users[\\/]+[^\\/\s:'"]+/giu, '<USER_HOME>')
    .replace(/\/(?:Users|home)\/[^/\s:'"]+/gu, '<USER_HOME>');
}

function sanitizePointer(pointer) {
  return sanitizePromptText(String(pointer)).replace(/(^|[\s"'=])([A-Za-z]):[\\/](?![\\/])[^\s]*/gu, '$1<PATH>').slice(0, 500);
}

export function createPromptTraceStore(options) { return new PromptTraceStore(options); }
