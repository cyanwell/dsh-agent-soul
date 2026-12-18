/**
 * AgentSoul · 受控模型白名单流式下载公共引擎（Reranker & Embedder 共用唯一真相源）
 *
 * 铁律：
 *   1. 仅允许 https://hf-mirror.com、https://huggingface.co 与官方 GitHub Release 资产入口
 *      （https://github.com/cyanwell/dsh-agent-soul/releases/download/...），
 *      302 仅允许受控 HF/mirror LFS 域与 GitHub 官方 Release CDN 域（objects.githubusercontent.com / release-assets.githubusercontent.com）；
 *   2. 严防路径遍历、单文件超上限、空文件、凭据头外泄、内网 SSRF 与敏感路径泄漏；
 *   3. 统一单飞防重 + AbortController 取消 + 超时控制 + 可选 SHA-256 强制校验 + `.tmp -> rename` 原子落盘。
 */

import fs from 'node:fs';
import path from 'node:path';
import crypto from 'node:crypto';
import { pipeline } from 'node:stream/promises';
import { Readable } from 'node:stream';

export const ALLOWED_MODEL_HOSTS = Object.freeze([
  'hf-mirror.com',
  'huggingface.co',
]);

const ALLOWED_MODEL_HOST_SET = new Set(ALLOWED_MODEL_HOSTS);

// 官方 GitHub Release 资产白名单：仅限本项目官方仓库的 /releases/download/<tag>/<asset>
export const ALLOWED_GITHUB_RELEASE_REPOS = Object.freeze([
  'cyanwell/dsh-agent-soul',
]);

const ALLOWED_GITHUB_RELEASE_REPO_SET = new Set(
  ALLOWED_GITHUB_RELEASE_REPOS.map((r) => r.toLowerCase()),
);

// GitHub Releases 下载大资产（最大 2 GB）时会 302 到官方对象存储 CDN，仅允许精确白名单主机
export const ALLOWED_GITHUB_REDIRECT_HOSTS = Object.freeze([
  'objects.githubusercontent.com',
  'release-assets.githubusercontent.com',
]);

const ALLOWED_GITHUB_REDIRECT_HOST_SET = new Set(ALLOWED_GITHUB_REDIRECT_HOSTS);

// HuggingFace / hf-mirror 下载大模型权重时会 302 到其受控 LFS/CDN 节点，仅允许 https 且匹配受控后缀
export const ALLOWED_REDIRECT_HOST_SUFFIXES = Object.freeze([
  '.hf.co',
  '.huggingface.co',
  '.hf-mirror.com',
]);

export const DEFAULT_MAX_SINGLE_MODEL_FILE_BYTES = 2048 * 1024 * 1024; // 2 GB 硬顶（覆盖 GitHub Releases 单资产上限并防磁盘撑爆）
export const DEFAULT_MAX_REDIRECTS = 5;

export function sanitizeErrorMessage(err) {
  const raw = String((err && err.message) || err || 'unknown error').slice(0, 260);
  return raw
    .replace(/[A-Za-z]:\\[^\s"',;)]+/g, '<local-path>')
    .replace(/\/(?:Users|home)\/[^\s"',;)]+/g, '<local-path>');
}

export function isWithinDir(baseDir, targetPath) {
  const rel = path.relative(path.resolve(baseDir), path.resolve(targetPath));
  return Boolean(rel) && !rel.startsWith('..') && !path.isAbsolute(rel);
}

export function isPrivateOrLocalHost(hostname) {
  const h = String(hostname || '').trim().toLowerCase().replace(/^\[|\]$/g, '');
  if (!h) return true;
  if (h === 'localhost' || h === '::1' || h === '::' || h.endsWith('.local') || h.endsWith('.internal')) return true;
  if (/^::ffff:/i.test(h)) {
    const mapped = h.slice(7);
    if (isPrivateOrLocalHost(mapped)) return true;
  }
  if (/^(?:fc|fd)[0-9a-f]{2}:/i.test(h) || /^fe[89ab][0-9a-f]:/i.test(h)) return true;
  if (/^127\./.test(h) || /^10\./.test(h) || /^192\.168\./.test(h) || /^169\.254\./.test(h) || /^0\./.test(h)) return true;
  const m172 = /^172\.(\d+)\./.exec(h);
  if (m172) {
    const oct = Number(m172[1]);
    if (oct >= 16 && oct <= 31) return true;
  }
  return false;
}

/**
 * 严格校验官方 GitHub Release 资产下载 URL：
 * 仅允许 https://github.com/<allowed-owner>/<allowed-repo>/releases/download/<tag>/<asset>
 * 拦截任意第三方仓库、非 releases/download 路径、明文 http、非 443 端口、内嵌凭据和路径穿越。
 */
export function isAllowedGithubReleaseUrl(rawUrl) {
  if (typeof rawUrl !== 'string' || !rawUrl.trim()) return false;
  let u;
  try {
    u = new URL(rawUrl.trim());
  } catch {
    return false;
  }
  if (u.protocol !== 'https:') return false;
  if (u.username || u.password) return false;
  if (u.port && u.port !== '443') return false;
  const host = u.hostname.toLowerCase();
  if (host !== 'github.com' || isPrivateOrLocalHost(host)) return false;

  const rawPath = u.pathname;
  if (rawPath.includes('\\') || rawPath.includes('..') || /%2e%2e|%2f|%5c/i.test(rawPath)) {
    return false;
  }
  const m = /^\/([A-Za-z0-9_.-]+)\/([A-Za-z0-9_.-]+)\/releases\/download\/([^/]+)\/([^/]+)$/.exec(rawPath);
  if (!m) return false;
  const repoKey = `${m[1]}/${m[2]}`.toLowerCase();
  if (!ALLOWED_GITHUB_RELEASE_REPO_SET.has(repoKey)) return false;
  let decodedTag;
  let decodedAsset;
  try {
    decodedTag = decodeURIComponent(m[3]);
    decodedAsset = decodeURIComponent(m[4]);
  } catch {
    return false;
  }
  if (!decodedTag || !decodedAsset) return false;
  if (decodedTag === '.' || decodedTag === '..' || decodedTag.includes('/') || decodedTag.includes('\\')) return false;
  if (decodedAsset === '.' || decodedAsset === '..' || decodedAsset.includes('/') || decodedAsset.includes('\\')) return false;
  return true;
}

/**
 * 严格白名单校验：入口模型下载 URL 仅允许
 *   - https://hf-mirror.com/...
 *   - https://huggingface.co/...
 *   - https://github.com/cyanwell/dsh-agent-soul/releases/download/<tag>/<asset>
 */
export function isAllowedModelUrl(rawUrl) {
  if (typeof rawUrl !== 'string' || !rawUrl.trim()) return false;
  let u;
  try {
    u = new URL(rawUrl.trim());
  } catch {
    return false;
  }
  if (u.protocol !== 'https:') return false;
  if (u.username || u.password) return false;
  if (u.port && u.port !== '443') return false;
  const host = u.hostname.toLowerCase();
  if (isPrivateOrLocalHost(host)) return false;
  if (ALLOWED_MODEL_HOST_SET.has(host)) return true;
  return isAllowedGithubReleaseUrl(rawUrl);
}

/**
 * 重定向目标校验：仅允许 https、无凭据、非内网，且域名为主白名单、受控 HF/mirror LFS 域或 GitHub 官方 Release CDN 域。
 */
export function isAllowedRedirectUrl(rawUrl) {
  if (isAllowedModelUrl(rawUrl)) return true;
  if (typeof rawUrl !== 'string' || !rawUrl.trim()) return false;
  let u;
  try {
    u = new URL(rawUrl.trim());
  } catch {
    return false;
  }
  if (u.protocol !== 'https:') return false;
  if (u.username || u.password) return false;
  if (u.port && u.port !== '443') return false;
  const host = u.hostname.toLowerCase();
  if (isPrivateOrLocalHost(host)) return false;
  if (ALLOWED_GITHUB_REDIRECT_HOST_SET.has(host)) return true;
  return ALLOWED_REDIRECT_HOST_SUFFIXES.some((sfx) => host.endsWith(sfx) && host.length > sfx.length);
}

export function buildWhitelistedGithubReleaseUrl(tag, assetName, { repo = ALLOWED_GITHUB_RELEASE_REPOS[0] } = {}) {
  const cleanRepo = String(repo || '').trim().replace(/^\/+|\/+$/g, '');
  if (!ALLOWED_GITHUB_RELEASE_REPO_SET.has(cleanRepo.toLowerCase())) {
    throw Object.assign(new Error(`非法的 GitHub Release 仓库标识：${cleanRepo}`), { code: 'DISALLOWED_URL' });
  }
  const cleanTag = String(tag || '').trim();
  const cleanAsset = String(assetName || '').trim();
  if (!cleanTag || cleanTag.includes('/') || cleanTag.includes('\\') || cleanTag.includes('..')) {
    throw Object.assign(new Error(`非法的 Release Tag：${cleanTag}`), { code: 'INVALID_PATH' });
  }
  if (!cleanAsset || cleanAsset.includes('/') || cleanAsset.includes('\\') || cleanAsset.includes('..')) {
    throw Object.assign(new Error(`非法的 Release 资产文件名：${cleanAsset}`), { code: 'INVALID_PATH' });
  }
  const url = `https://github.com/${cleanRepo}/releases/download/${encodeURIComponent(cleanTag)}/${encodeURIComponent(cleanAsset)}`;
  if (!isAllowedGithubReleaseUrl(url)) {
    throw Object.assign(new Error('GitHub Release 下载 URL 未通过白名单校验'), { code: 'DISALLOWED_URL' });
  }
  return url;
}

export function normalizeSha256Hex(raw) {
  if (raw === null || raw === undefined || raw === '') return null;
  const s = String(raw).trim().toLowerCase();
  if (!/^[0-9a-f]{64}$/.test(s)) {
    throw Object.assign(new Error(`非法的 SHA-256 摘要格式：${s.slice(0, 32)}`), { code: 'INVALID_SHA256' });
  }
  return s;
}

export function buildWhitelistedHfFileUrl(repoId, remotePath, { useMirror = true } = {}) {
  const cleanRepo = String(repoId || '').trim().replace(/^\/+|\/+$/g, '');
  if (!cleanRepo || cleanRepo.includes('..') || cleanRepo.includes('\\')) {
    throw Object.assign(new Error(`非法的模型仓库标识：${cleanRepo}`), { code: 'INVALID_REPO' });
  }
  const cleanRel = String(remotePath || '').replace(/^\/+/, '');
  if (!cleanRel || cleanRel.includes('..') || cleanRel.includes('\\')) {
    throw Object.assign(new Error(`非法的模型文件相对路径：${cleanRel}`), { code: 'INVALID_PATH' });
  }
  const origin = useMirror ? 'https://hf-mirror.com' : 'https://huggingface.co';
  const url = `${origin}/${cleanRepo}/resolve/main/${cleanRel}`;
  if (!isAllowedModelUrl(url)) {
    throw Object.assign(new Error('模型下载 URL 未通过白名单校验'), { code: 'DISALLOWED_URL' });
  }
  return url;
}

export function cleanupTmpFiles(dir) {
  if (!dir || !fs.existsSync(dir)) return;
  try {
    for (const ent of fs.readdirSync(dir, { withFileTypes: true })) {
      const full = path.join(dir, ent.name);
      if (ent.isFile() && /\.tmp-/.test(ent.name)) {
        try { fs.unlinkSync(full); } catch {}
      } else if (ent.isDirectory()) {
        cleanupTmpFiles(full);
      }
    }
  } catch {}
}

export function atomicWriteJson(filePath, obj) {
  fs.mkdirSync(path.dirname(filePath), { recursive: true });
  const tmp = `${filePath}.tmp-${process.pid}-${crypto.randomBytes(4).toString('hex')}`;
  try {
    fs.writeFileSync(tmp, JSON.stringify(obj, null, 2) + '\n', 'utf8');
    fs.renameSync(tmp, filePath);
  } catch (err) {
    try { fs.unlinkSync(tmp); } catch {}
    throw err;
  }
}

export async function fetchWithAllowedRedirects(
  initialUrl,
  {
    fetchFn = globalThis.fetch,
    signal,
    maxRedirects = DEFAULT_MAX_REDIRECTS,
    userAgent = 'AgentSoul-Model-Downloader/3.2.0',
  } = {},
) {
  if (!isAllowedModelUrl(initialUrl)) {
    const err = new Error('模型下载源不在白名单内（仅允许 https://hf-mirror.com、https://huggingface.co 与官方 GitHub Releases）');
    err.code = 'DISALLOWED_URL';
    throw err;
  }
  let currentUrl = initialUrl;
  for (let hops = 0; hops <= maxRedirects; hops += 1) {
    const res = await fetchFn(currentUrl, {
      method: 'GET',
      redirect: 'manual',
      signal,
      headers: {
        'User-Agent': userAgent,
      },
    });
    if (res && res.status >= 300 && res.status < 400) {
      const loc = res.headers && typeof res.headers.get === 'function' ? res.headers.get('location') : null;
      if (!loc) {
        const err = new Error(`重定向响应缺少 Location 头（HTTP ${res.status}）`);
        err.code = 'INVALID_REDIRECT';
        throw err;
      }
      let nextUrl;
      try {
        nextUrl = new URL(loc, currentUrl).toString();
      } catch {
        const err = new Error('重定向目标 URL 非法');
        err.code = 'INVALID_REDIRECT';
        throw err;
      }
      if (!isAllowedRedirectUrl(nextUrl)) {
        const err = new Error('重定向目标超出模型白名单域名范围（已拦截潜在 SSRF）');
        err.code = 'DISALLOWED_REDIRECT';
        throw err;
      }
      currentUrl = nextUrl;
      continue;
    }
    return { response: res, finalUrl: currentUrl };
  }
  const err = new Error(`重定向次数超过上限（${maxRedirects} 次）`);
  err.code = 'TOO_MANY_REDIRECTS';
  throw err;
}

export async function downloadFileAtomic(
  url,
  destFile,
  {
    fetchFn = globalThis.fetch,
    signal,
    maxSingleFileBytes = DEFAULT_MAX_SINGLE_MODEL_FILE_BYTES,
    maxRedirects = DEFAULT_MAX_REDIRECTS,
    userAgent = 'AgentSoul-Model-Downloader/3.2.0',
    expectedSha256 = null,
    onChunkBytes = null,
  } = {},
) {
  const normalizedExpectedSha256 = normalizeSha256Hex(expectedSha256);
  fs.mkdirSync(path.dirname(destFile), { recursive: true });
  const tmpFile = `${destFile}.tmp-${process.pid}-${crypto.randomBytes(4).toString('hex')}`;
  const { response } = await fetchWithAllowedRedirects(url, { fetchFn, signal, maxRedirects, userAgent });
  if (!response || !response.ok) {
    const code = response ? response.status : 0;
    const err = new Error(`模型文件下载失败（HTTP ${code}）`);
    err.code = 'DOWNLOAD_HTTP_ERROR';
    err.httpStatus = code;
    throw err;
  }

  const clHeader = response.headers && typeof response.headers.get === 'function'
    ? response.headers.get('content-length')
    : null;
  const contentLength = clHeader ? Number(clHeader) : 0;
  if (Number.isFinite(contentLength) && contentLength > maxSingleFileBytes) {
    const err = new Error('单个模型文件超过体积上限');
    err.code = 'FILE_TOO_LARGE';
    throw err;
  }

  let written = 0;
  const hasher = crypto.createHash('sha256');
  const outStream = fs.createWriteStream(tmpFile);
  const reportChunk = (len, totalLen) => {
    if (typeof onChunkBytes === 'function') onChunkBytes(len, totalLen);
  };
  const validCl = Number.isFinite(contentLength) && contentLength > 0 ? contentLength : 0;

  try {
    if (response.body && typeof response.body.getReader === 'function') {
      const reader = response.body.getReader();
      try {
        while (true) {
          if (signal && signal.aborted) {
            const abortErr = new Error('下载已取消');
            abortErr.name = 'AbortError';
            throw abortErr;
          }
          const { done, value } = await reader.read();
          if (done) break;
          if (!value || value.byteLength === 0) continue;
          const buf = Buffer.isBuffer(value)
            ? value
            : Buffer.from(value.buffer, value.byteOffset, value.byteLength);
          written += buf.length;
          if (written > maxSingleFileBytes) {
            const err = new Error('下载字节数超过体积上限');
            err.code = 'FILE_TOO_LARGE';
            throw err;
          }
          hasher.update(buf);
          if (!outStream.write(buf)) {
            await new Promise((resolve, reject) => {
              outStream.once('drain', resolve);
              outStream.once('error', reject);
            });
          }
          reportChunk(buf.length, validCl);
        }
      } finally {
        try { reader.releaseLock(); } catch {}
      }
      await new Promise((resolve, reject) => {
        outStream.once('finish', resolve);
        outStream.once('error', reject);
        outStream.end();
      });
    } else if (response.body && typeof response.body[Symbol.asyncIterator] === 'function') {
      const nodeReadable = Readable.from(async function* () {
        for await (const chunk of response.body) {
          if (signal && signal.aborted) {
            const abortErr = new Error('下载已取消');
            abortErr.name = 'AbortError';
            throw abortErr;
          }
          const buf = Buffer.isBuffer(chunk) ? chunk : Buffer.from(chunk);
          written += buf.length;
          if (written > maxSingleFileBytes) {
            const err = new Error('下载字节数超过体积上限');
            err.code = 'FILE_TOO_LARGE';
            throw err;
          }
          hasher.update(buf);
          reportChunk(buf.length, validCl);
          yield buf;
        }
      }());
      await pipeline(nodeReadable, outStream);
    } else if (typeof response.arrayBuffer === 'function') {
      const ab = await response.arrayBuffer();
      const buf = Buffer.from(ab);
      written = buf.length;
      if (written > maxSingleFileBytes) {
        const err = new Error('下载字节数超过体积上限');
        err.code = 'FILE_TOO_LARGE';
        throw err;
      }
      hasher.update(buf);
      await new Promise((resolve, reject) => {
        outStream.once('finish', resolve);
        outStream.once('error', reject);
        outStream.end(buf);
      });
      reportChunk(buf.length, buf.length);
    } else {
      throw new Error('响应体不支持流式读取');
    }

    if (written <= 0) {
      const err = new Error('下载的模型文件为空');
      err.code = 'EMPTY_FILE';
      throw err;
    }

    const actualSha256 = hasher.digest('hex');
    if (normalizedExpectedSha256 && actualSha256 !== normalizedExpectedSha256) {
      const err = new Error(
        `模型文件 SHA-256 校验不匹配（expected=${normalizedExpectedSha256.slice(0, 12)}..., actual=${actualSha256.slice(0, 12)}...）`,
      );
      err.code = 'SHA256_MISMATCH';
      err.expectedSha256 = normalizedExpectedSha256;
      err.actualSha256 = actualSha256;
      throw err;
    }

    fs.renameSync(tmpFile, destFile);
    return { bytes: written, sha256: actualSha256, verifiedSha256: Boolean(normalizedExpectedSha256) };
  } catch (err) {
    try { outStream.destroy(); } catch {}
    try { if (fs.existsSync(tmpFile)) fs.unlinkSync(tmpFile); } catch {}
    throw err;
  }
}

/**
 * 统一受控模型下载状态机（单飞防重 + 进度追踪 + 取消 + 原子清单落盘）。
 * 供 echo-reranker.mjs 与 echo-embedder-manager.mjs 共享，消除两份重复下载代码。
 */
export function createManagedModelDownloader({
  fetchFn = globalThis.fetch,
  downloadTimeoutMs = 30 * 60 * 1000,
  maxSingleFileBytes = DEFAULT_MAX_SINGLE_MODEL_FILE_BYTES,
  maxRedirects = DEFAULT_MAX_REDIRECTS,
  userAgent = 'AgentSoul-Model-Downloader/3.2.0',
  tierField = 'activeTier',
} = {}) {
  let activeController = null;
  let activePromise = null;
  let activeTargetDir = null;

  const progress = {
    state: 'idle', // 'idle' | 'downloading' | 'ready' | 'error' | 'cancelled'
    [tierField]: null,
    useMirror: true,
    currentFile: null,
    filesCompleted: 0,
    filesTotal: 0,
    bytesDownloaded: 0,
    bytesTotal: 0,
    pct: 0,
    startedAt: null,
    finishedAt: null,
    error: null,
  };

  function snapshot() {
    return { ...progress };
  }

  function updatePct() {
    if (progress.bytesTotal > 0) {
      progress.pct = Math.max(0, Math.min(100, Math.round((progress.bytesDownloaded / progress.bytesTotal) * 100)));
    } else if (progress.filesTotal > 0) {
      progress.pct = Math.max(0, Math.min(100, Math.round((progress.filesCompleted / progress.filesTotal) * 100)));
    } else {
      progress.pct = 0;
    }
  }

  function resetIfTierMatches(tier) {
    if (progress[tierField] === tier && progress.state !== 'downloading') {
      progress.state = 'idle';
      progress[tierField] = null;
      progress.bytesDownloaded = 0;
      progress.bytesTotal = 0;
      progress.pct = 0;
      progress.filesCompleted = 0;
      progress.filesTotal = 0;
      progress.currentFile = null;
      progress.error = null;
    }
  }

  function markReady(tier) {
    progress.state = 'ready';
    progress[tierField] = tier;
    progress.pct = 100;
    progress.error = null;
    progress.finishedAt = progress.finishedAt || new Date().toISOString();
  }

  function startBatch({
    tier,
    targetDir,
    files,
    useMirror = true,
    buildUrl,
    buildManifest,
    cancelMessage = '已取消模型下载',
  }) {
    const controller = new AbortController();
    activeController = controller;
    activeTargetDir = targetDir;

    let timeoutTimer = null;
    if (Number.isFinite(downloadTimeoutMs) && downloadTimeoutMs > 0) {
      timeoutTimer = setTimeout(() => {
        try { controller.abort(new Error('模型下载超时')); } catch {}
      }, downloadTimeoutMs);
      if (typeof timeoutTimer.unref === 'function') timeoutTimer.unref();
    }

    const estimatedTotal = files.reduce((sum, f) => sum + (Number(f.approxBytes) || 0), 0);
    progress.state = 'downloading';
    progress[tierField] = tier;
    progress.useMirror = Boolean(useMirror);
    progress.currentFile = files[0] ? (files[0].localPath || files[0].name || null) : null;
    progress.filesCompleted = 0;
    progress.filesTotal = files.length;
    progress.bytesDownloaded = 0;
    progress.bytesTotal = estimatedTotal;
    progress.pct = 0;
    progress.startedAt = new Date().toISOString();
    progress.finishedAt = null;
    progress.error = null;

    const task = (async () => {
      const fileRecords = [];
      let knownTotalAdjustment = 0;
      let exactBytesSum = 0;
      let allContentLengthsKnown = true;

      try {
        fs.mkdirSync(targetDir, { recursive: true });
        for (let i = 0; i < files.length; i += 1) {
          const f = files[i];
          if (controller.signal.aborted) {
            const abortErr = new Error('下载已取消');
            abortErr.name = 'AbortError';
            throw abortErr;
          }
          const relName = f.localPath || f.name;
          progress.currentFile = relName;
          const fileUrl = typeof buildUrl === 'function' ? buildUrl(f) : f.url;
          const destFile = path.join(targetDir, relName);
          if (!isWithinDir(targetDir, destFile)) {
            throw Object.assign(new Error('目标文件路径越界'), { code: 'PATH_TRAVERSAL' });
          }

          let reportedLengthForFile = false;
          try {
            const res = await downloadFileAtomic(fileUrl, destFile, {
              fetchFn,
              signal: controller.signal,
              maxSingleFileBytes,
              maxRedirects,
              userAgent,
              expectedSha256: f.expectedSha256 || f.sha256 || null,
              onChunkBytes: (deltaBytes, fileContentLength) => {
                progress.bytesDownloaded += deltaBytes;
                if (!reportedLengthForFile) {
                  reportedLengthForFile = true;
                  if (fileContentLength > 0) {
                    knownTotalAdjustment += (fileContentLength - (Number(f.approxBytes) || 0));
                    exactBytesSum += fileContentLength;
                    progress.bytesTotal = Math.max(progress.bytesDownloaded, estimatedTotal + knownTotalAdjustment);
                  } else {
                    allContentLengthsKnown = false;
                  }
                }
                if (progress.bytesDownloaded > progress.bytesTotal) {
                  progress.bytesTotal = progress.bytesDownloaded;
                }
                updatePct();
              },
            });

            fileRecords.push({
              name: f.name || relName,
              localPath: relName,
              remotePath: f.remotePath || null,
              url: fileUrl,
              bytes: res.bytes,
              sha256: res.sha256,
              verifiedSha256: Boolean(res.verifiedSha256),
            });
            progress.filesCompleted = i + 1;
            if (!reportedLengthForFile) exactBytesSum += res.bytes;
            updatePct();
          } catch (fileErr) {
            if (f.required === false && fileErr && fileErr.httpStatus === 404) {
              progress.filesCompleted = i + 1;
              updatePct();
              continue;
            }
            throw fileErr;
          }
        }

        progress.bytesTotal = (allContentLengthsKnown && exactBytesSum > 0)
          ? exactBytesSum
          : progress.bytesDownloaded;
        progress.pct = 100;
        progress.currentFile = null;

        if (typeof buildManifest === 'function') {
          atomicWriteJson(path.join(targetDir, 'manifest.json'), buildManifest(fileRecords));
        }

        progress.state = 'ready';
        progress.finishedAt = new Date().toISOString();
        progress.error = null;
        return { ok: true, tier, download: snapshot() };
      } catch (err) {
        cleanupTmpFiles(targetDir);
        const aborted = Boolean(controller.signal.aborted || (err && err.name === 'AbortError'));
        if (aborted) {
          progress.state = 'cancelled';
          progress.error = null;
        } else {
          progress.state = 'error';
          progress.error = sanitizeErrorMessage(err);
        }
        progress.currentFile = null;
        progress.finishedAt = new Date().toISOString();
        return {
          ok: false,
          cancelled: aborted,
          code: aborted ? 'DOWNLOAD_CANCELLED' : ((err && err.code) || 'DOWNLOAD_FAILED'),
          error: aborted ? cancelMessage : progress.error,
          download: snapshot(),
        };
      } finally {
        if (timeoutTimer) clearTimeout(timeoutTimer);
        if (activeController === controller) activeController = null;
        if (activePromise === task) activePromise = null;
        if (activeTargetDir === targetDir) activeTargetDir = null;
      }
    })();

    activePromise = task;
    return task;
  }

  function cancel({ cleanupDir = null } = {}) {
    if (!activeController) {
      return {
        ok: true,
        cancelled: false,
        reason: 'no-active-download',
        download: snapshot(),
      };
    }
    const tier = progress[tierField];
    const dirToClean = cleanupDir || activeTargetDir;
    try { activeController.abort(new Error('用户取消下载')); } catch {}
    progress.state = 'cancelled';
    progress.currentFile = null;
    progress.finishedAt = new Date().toISOString();
    progress.error = null;
    if (dirToClean) {
      try { cleanupTmpFiles(dirToClean); } catch {}
    }
    return {
      ok: true,
      cancelled: true,
      tier,
      download: snapshot(),
    };
  }

  return {
    progress,
    snapshot,
    startBatch,
    cancel,
    markReady,
    resetIfTierMatches,
    isActive: () => Boolean(activePromise),
    isDownloading: () => Boolean(activePromise && progress.state === 'downloading'),
    getActiveTier: () => progress[tierField],
    waitForActive: () => activePromise,
  };
}
