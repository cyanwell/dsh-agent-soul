/**
 * AgentSoul v4.0 (Wave 6) — Developer Package Publisher
 *
 * One-click contribution bundler & preflight gate for Developer Workbench:
 *   - Kinds: pr | issue | plugin | theme | code_pack
 *   - Strict 20 MB single-package hard ceiling (aligned with dev-account-spec.md)
 *   - Mandatory preflight privacy & secret scan reusing `.githooks/privacy-guard.mjs`
 *     (gracefully falling back to `src/web/privacy-sanitizer.mjs` in packaged builds)
 *   - Canonical `manifest.json` with timestamp, submitter, project declaration,
 *     per-file SHA-256, and deterministic bundle SHA-256
 *   - Idempotent submission keys & lifecycle status tracking without holding server write secrets
 */

import crypto from 'node:crypto';
import fs from 'node:fs';
import path from 'node:path';
import { loadPrivacyScanner } from './project-hooks.mjs';

export const PACKAGE_KINDS = Object.freeze([
  'pr',
  'issue',
  'plugin',
  'theme',
  'code_pack',
]);

export const MAX_PACKAGE_BYTES = 20 * 1024 * 1024; // 20 MiB hard limit
export const MAX_PACKAGE_FILES = 2000;

export const SUBMISSION_STATUSES = Object.freeze([
  'draft',
  'preflight_passed',
  'rejected_scan',
  'uploading',
  'received',
  'scanning',
  'pending_admin_review',
  'pr_opened',
  'merged',
  'closed',
  'failed',
]);

const PROJECT_SLUG_RE = /^[a-zA-Z0-9][a-zA-Z0-9._-]{0,79}$/;
const WINDOWS_DRIVE_RE = /^[A-Za-z]:[\\/]/;
const BINARY_EXT_RE = /\.(?:png|jpg|jpeg|gif|webp|ico|woff2?|ttf|otf|mp4|mp3|wav|zip|gz|7z|wasm|onnx|bin)$/i;

function sha256Buf(buf) {
  return crypto.createHash('sha256').update(buf).digest('hex');
}

function sha256Text(text) {
  return crypto.createHash('sha256').update(String(text), 'utf8').digest('hex');
}

function validateRelativePath(rawPath) {
  if (typeof rawPath !== 'string' || !rawPath.trim()) {
    return { ok: false, error: 'empty file path' };
  }
  const trimmed = rawPath.trim();
  if (WINDOWS_DRIVE_RE.test(trimmed) || path.isAbsolute(trimmed) || trimmed.startsWith('/') || trimmed.startsWith('\\')) {
    return { ok: false, error: 'absolute path is forbidden in package manifest' };
  }
  const posix = trimmed.replace(/\\/g, '/').replace(/^\.\//, '');
  const segments = posix.split('/');
  if (segments.some((s) => s === '' || s === '.' || s === '..')) {
    return { ok: false, error: 'path traversal or malformed segment is forbidden' };
  }
  if (posix.includes('\0')) {
    return { ok: false, error: 'NUL byte in file path is forbidden' };
  }
  return { ok: true, path: posix };
}

function collectFilesFromDir(sourceDir, baseDir = sourceDir, acc = []) {
  const entries = fs.readdirSync(baseDir, { withFileTypes: true });
  entries.sort((a, b) => (a.name < b.name ? -1 : a.name > b.name ? 1 : 0));
  for (const entry of entries) {
    const abs = path.join(baseDir, entry.name);
    const rel = path.relative(sourceDir, abs).replace(/\\/g, '/');
    if (entry.isSymbolicLink()) {
      acc.push({ path: rel, isSymlink: true, absPath: abs });
      continue;
    }
    if (entry.isDirectory()) {
      if (entry.name === '.git') continue;
      collectFilesFromDir(sourceDir, abs, acc);
    } else if (entry.isFile()) {
      acc.push({ path: rel, isSymlink: false, absPath: abs });
    }
  }
  return acc;
}

function normalizeSubmitter(submitter) {
  if (!submitter || typeof submitter !== 'object') {
    return { ok: false, error: 'submitter object is required' };
  }
  const id = typeof submitter.id === 'string' && submitter.id.trim()
    ? submitter.id.trim()
    : (typeof submitter.userId === 'string' ? submitter.userId.trim() : '');
  const displayName = typeof submitter.displayName === 'string' ? submitter.displayName.trim() : '';
  const githubHandle = typeof submitter.githubHandle === 'string' ? submitter.githubHandle.trim() : '';
  if (!id && !displayName && !githubHandle) {
    return { ok: false, error: 'submitter must include id, displayName, or githubHandle' };
  }
  return {
    ok: true,
    value: {
      id: id || githubHandle || displayName,
      displayName: displayName || githubHandle || id,
      githubHandle: githubHandle || null,
    },
  };
}

function normalizeDeclaration(declaration, license) {
  if (typeof declaration === 'string' && declaration.trim()) {
    return {
      ok: true,
      value: {
        statement: declaration.trim(),
        license: typeof license === 'string' && license.trim() ? license.trim() : 'MIT',
        originalityConfirmed: true,
      },
    };
  }
  if (declaration && typeof declaration === 'object') {
    const statement = typeof declaration.statement === 'string' ? declaration.statement.trim() : '';
    if (!statement) {
      return { ok: false, error: 'declaration.statement must be a non-empty string' };
    }
    if (declaration.originalityConfirmed === false) {
      return { ok: false, error: 'declaration.originalityConfirmed must be true to publish' };
    }
    return {
      ok: true,
      value: {
        statement,
        license: typeof declaration.license === 'string' && declaration.license.trim()
          ? declaration.license.trim()
          : (typeof license === 'string' && license.trim() ? license.trim() : 'MIT'),
        originalityConfirmed: true,
      },
    };
  }
  return { ok: false, error: 'project declaration is required' };
}

/**
 * Compute deterministic bundle SHA-256 from sorted manifest file entries.
 */
export function computeBundleSha256(fileEntries) {
  const sorted = [...(fileEntries || [])].sort((a, b) => (a.path < b.path ? -1 : a.path > b.path ? 1 : 0));
  const hash = crypto.createHash('sha256');
  for (const f of sorted) {
    hash.update(`${f.path}:${f.sha256}:${f.bytes}\n`);
  }
  return hash.digest('hex');
}

/**
 * Derive an idempotency key from canonical submission coordinates + bundle digest.
 */
export function deriveIdempotencyKey({ kind, project, submitterId, bundleSha256 }) {
  return 'idem_' + sha256Text(`${kind}|${project}|${submitterId}|${bundleSha256}`).slice(0, 24);
}

/**
 * Resolve input files from either in-memory `files` array or `sourceDir`.
 * Returns normalized entries plus any structural/path blockers.
 */
function resolvePackageInputs(input) {
  const blockers = [];
  const entries = [];
  const seenPaths = new Set();

  const sourceDir = input.sourceDir ? path.resolve(input.sourceDir) : null;

  if (Array.isArray(input.files) && input.files.length > 0) {
    for (const item of input.files) {
      if (typeof item === 'string') {
        const checked = validateRelativePath(item);
        if (!checked.ok) {
          blockers.push({ file: item, line: 0, kind: checked.error });
          continue;
        }
        if (seenPaths.has(checked.path)) {
          blockers.push({ file: checked.path, line: 0, kind: 'duplicate file path in package' });
          continue;
        }
        seenPaths.add(checked.path);
        if (!sourceDir) {
          blockers.push({ file: checked.path, line: 0, kind: 'sourceDir is required for path-only file entries' });
          continue;
        }
        const abs = path.resolve(sourceDir, checked.path);
        const relCheck = path.relative(sourceDir, abs);
        if (relCheck.startsWith('..') || path.isAbsolute(relCheck)) {
          blockers.push({ file: checked.path, line: 0, kind: 'resolved path escapes sourceDir' });
          continue;
        }
        if (!fs.existsSync(abs)) {
          blockers.push({ file: checked.path, line: 0, kind: 'file does not exist' });
          continue;
        }
        const st = fs.lstatSync(abs);
        if (st.isSymbolicLink()) {
          blockers.push({ file: checked.path, line: 0, kind: 'symbolic links are forbidden in submission packages' });
          continue;
        }
        if (!st.isFile()) {
          blockers.push({ file: checked.path, line: 0, kind: 'only regular files are allowed' });
          continue;
        }
        entries.push({ path: checked.path, buffer: fs.readFileSync(abs) });
      } else if (item && typeof item === 'object') {
        const checked = validateRelativePath(item.path);
        if (!checked.ok) {
          blockers.push({ file: String(item.path || ''), line: 0, kind: checked.error });
          continue;
        }
        if (seenPaths.has(checked.path)) {
          blockers.push({ file: checked.path, line: 0, kind: 'duplicate file path in package' });
          continue;
        }
        seenPaths.add(checked.path);
        if (item.content !== undefined && item.content !== null) {
          const buf = Buffer.isBuffer(item.content) ? item.content : Buffer.from(String(item.content), 'utf8');
          entries.push({ path: checked.path, buffer: buf });
        } else if (sourceDir) {
          const abs = path.resolve(sourceDir, checked.path);
          if (!fs.existsSync(abs)) {
            blockers.push({ file: checked.path, line: 0, kind: 'file does not exist' });
            continue;
          }
          const st = fs.lstatSync(abs);
          if (st.isSymbolicLink()) {
            blockers.push({ file: checked.path, line: 0, kind: 'symbolic links are forbidden in submission packages' });
            continue;
          }
          entries.push({ path: checked.path, buffer: fs.readFileSync(abs) });
        } else {
          blockers.push({ file: checked.path, line: 0, kind: 'file entry missing content' });
        }
      } else {
        blockers.push({ file: '', line: 0, kind: 'invalid file entry type' });
      }
    }
  } else if (sourceDir) {
    if (!fs.existsSync(sourceDir) || !fs.statSync(sourceDir).isDirectory()) {
      blockers.push({ file: '.', line: 0, kind: 'sourceDir does not exist or is not a directory' });
    } else {
      const discovered = collectFilesFromDir(sourceDir);
      for (const item of discovered) {
        const checked = validateRelativePath(item.path);
        if (!checked.ok) {
          blockers.push({ file: item.path, line: 0, kind: checked.error });
          continue;
        }
        if (item.isSymlink) {
          blockers.push({ file: checked.path, line: 0, kind: 'symbolic links are forbidden in submission packages' });
          continue;
        }
        if (seenPaths.has(checked.path)) continue;
        seenPaths.add(checked.path);
        entries.push({ path: checked.path, buffer: fs.readFileSync(item.absPath) });
      }
    }
  } else {
    blockers.push({ file: '.', line: 0, kind: 'either files or sourceDir must be provided' });
  }

  entries.sort((a, b) => (a.path < b.path ? -1 : a.path > b.path ? 1 : 0));
  return { entries, blockers };
}

/**
 * Run mandatory privacy, secret, path, and size preflight checks on a candidate package.
 */
export async function runPackagePreflight(input = {}, options = {}) {
  const maxBytes = Math.min(
    Number.isFinite(options.maxBytes) && options.maxBytes > 0 ? options.maxBytes : MAX_PACKAGE_BYTES,
    MAX_PACKAGE_BYTES,
  );
  const maxFiles = Number.isInteger(options.maxFiles) && options.maxFiles > 0
    ? Math.min(options.maxFiles, MAX_PACKAGE_FILES)
    : MAX_PACKAGE_FILES;

  const blockers = [];

  // 1. Validate required metadata
  const kind = typeof input.kind === 'string' ? input.kind.trim() : '';
  if (!PACKAGE_KINDS.includes(kind)) {
    blockers.push({ file: 'manifest.json', line: 0, kind: `unsupported package kind "${input.kind}"` });
  }

  const project = typeof input.project === 'string' ? input.project.trim() : '';
  if (!project || !PROJECT_SLUG_RE.test(project)) {
    blockers.push({ file: 'manifest.json', line: 0, kind: 'invalid or missing project identifier' });
  }

  const title = typeof input.title === 'string' ? input.title.trim() : '';
  if (!title) {
    blockers.push({ file: 'manifest.json', line: 0, kind: 'title is required' });
  }

  const submitterNorm = normalizeSubmitter(input.submitter);
  if (!submitterNorm.ok) {
    blockers.push({ file: 'manifest.json', line: 0, kind: submitterNorm.error });
  }

  const declarationNorm = normalizeDeclaration(input.declaration, input.license);
  if (!declarationNorm.ok) {
    blockers.push({ file: 'manifest.json', line: 0, kind: declarationNorm.error });
  }

  // 2. Load privacy-guard scanner (with packaged fallback)
  const scanner = await loadPrivacyScanner();
  const localRules = options.localRules || scanner.loadLocalPrivacyRules();

  // Scan metadata text fields so secrets / host paths cannot hide in title or declaration
  const metaFields = [
    ['manifest.title', title],
    ['manifest.project', project],
    ['manifest.declaration', declarationNorm.ok ? declarationNorm.value.statement : ''],
    ['manifest.submitter', submitterNorm.ok ? JSON.stringify(submitterNorm.value) : ''],
    ['manifest.metadata', input.metadata ? JSON.stringify(input.metadata) : ''],
  ];
  for (const [fieldName, text] of metaFields) {
    if (!text) continue;
    const res = scanner.scanAndSanitizeText(fieldName, text, localRules, { autoFix: false });
    for (const h of res.secretHits || []) blockers.push(h);
    for (const h of res.privacyHits || []) blockers.push(h);
    for (const h of res.unknownIdHits || []) blockers.push(h);
  }

  // 3. Collect and inspect files
  const { entries, blockers: inputBlockers } = resolvePackageInputs(input);
  blockers.push(...inputBlockers);

  if (entries.length === 0 && inputBlockers.length === 0) {
    blockers.push({ file: '.', line: 0, kind: 'package must contain at least one file' });
  }
  if (entries.length > maxFiles) {
    blockers.push({ file: '.', line: 0, kind: `file count (${entries.length}) exceeds limit (${maxFiles})` });
  }

  let totalBytes = 0;
  let scannedTextFiles = 0;
  let skippedBinaryFiles = 0;
  const manifestFiles = [];

  for (const entry of entries) {
    const forbidden = scanner.isForbiddenRepoPath(entry.path);
    if (forbidden) {
      blockers.push({ file: entry.path, line: 0, kind: `Forbidden path (${forbidden})` });
      continue;
    }

    const bytes = entry.buffer.length;
    totalBytes += bytes;
    const fileSha = sha256Buf(entry.buffer);
    const isBinaryExt = BINARY_EXT_RE.test(entry.path);
    const decoded = isBinaryExt ? null : scanner.decodeForScan(entry.buffer);

    if (!decoded) {
      skippedBinaryFiles++;
      manifestFiles.push({ path: entry.path, bytes, sha256: fileSha, binary: true });
      continue;
    }

    scannedTextFiles++;
    const scanRes = scanner.scanAndSanitizeText(entry.path, decoded.text, localRules, {
      autoFix: false,
      skipUnknownQqCheck: Boolean(options.skipUnknownQqCheck),
    });

    for (const h of scanRes.secretHits || []) blockers.push(h);
    for (const h of scanRes.privacyHits || []) blockers.push(h);
    for (const h of scanRes.unknownIdHits || []) blockers.push(h);
    for (const c of scanRes.contractErrors || []) blockers.push({ file: entry.path, line: 1, kind: c });

    manifestFiles.push({ path: entry.path, bytes, sha256: fileSha, binary: false });
  }

  if (totalBytes > maxBytes) {
    blockers.push({
      file: '.',
      line: 0,
      kind: `package size (${totalBytes} bytes) exceeds 20 MB limit (${maxBytes} bytes)`,
    });
  }

  const passed = blockers.length === 0;
  const bundleSha256 = computeBundleSha256(manifestFiles);

  return {
    passed,
    scanner: scanner.source,
    blockers,
    totalFiles: manifestFiles.length,
    totalBytes,
    scannedTextFiles,
    skippedBinaryFiles,
    bundleSha256,
    files: manifestFiles,
    normalizedMeta: {
      kind,
      project,
      title,
      submitter: submitterNorm.ok ? submitterNorm.value : null,
      declaration: declarationNorm.ok ? declarationNorm.value : null,
    },
    checkedAt: new Date().toISOString(),
  };
}

/**
 * Verify a manifest against either in-memory files (`[{ path, content }]`) or a directory path.
 */
export function verifyManifest(manifest, source) {
  const errors = [];
  if (!manifest || typeof manifest !== 'object') {
    return { valid: false, errors: ['manifest must be an object'] };
  }
  if (manifest.schemaVersion !== 1) {
    errors.push(`unsupported schemaVersion: ${manifest.schemaVersion}`);
  }
  if (!PACKAGE_KINDS.includes(manifest.kind)) {
    errors.push(`invalid kind: ${manifest.kind}`);
  }
  if (!manifest.createdAt || Number.isNaN(Date.parse(manifest.createdAt))) {
    errors.push('missing or invalid createdAt timestamp');
  }
  if (!manifest.submitter || !manifest.submitter.id) {
    errors.push('missing submitter identity');
  }
  if (!manifest.declaration || !manifest.declaration.statement) {
    errors.push('missing project declaration');
  }
  if (!Array.isArray(manifest.files) || manifest.files.length === 0) {
    errors.push('manifest.files must be a non-empty array');
    return { valid: false, errors };
  }

  const expectedBundleSha = computeBundleSha256(manifest.files);
  if (manifest.bundleSha256 !== expectedBundleSha) {
    errors.push(`bundleSha256 mismatch: expected ${expectedBundleSha}, got ${manifest.bundleSha256}`);
  }

  const computedTotalBytes = manifest.files.reduce((sum, f) => sum + Number(f.bytes || 0), 0);
  if (manifest.totalBytes !== computedTotalBytes) {
    errors.push(`totalBytes mismatch: expected ${computedTotalBytes}, got ${manifest.totalBytes}`);
  }
  if (manifest.totalFiles !== manifest.files.length) {
    errors.push(`totalFiles mismatch: expected ${manifest.files.length}, got ${manifest.totalFiles}`);
  }

  if (source !== undefined && source !== null) {
    const fileMap = new Map();
    if (typeof source === 'string') {
      const resolvedDir = path.resolve(source);
      for (const f of manifest.files) {
        const abs = path.resolve(resolvedDir, f.path);
        const rel = path.relative(resolvedDir, abs);
        if (rel.startsWith('..') || path.isAbsolute(rel) || !fs.existsSync(abs)) {
          errors.push(`missing file on disk: ${f.path}`);
          continue;
        }
        fileMap.set(f.path, fs.readFileSync(abs));
      }
    } else if (Array.isArray(source)) {
      for (const item of source) {
        const norm = String(item?.path || '').replace(/\\/g, '/').replace(/^\.\//, '');
        const buf = Buffer.isBuffer(item?.content) ? item.content : Buffer.from(String(item?.content ?? ''), 'utf8');
        fileMap.set(norm, buf);
      }
    }

    for (const f of manifest.files) {
      if (!fileMap.has(f.path)) {
        if (!errors.some((e) => e.includes(f.path))) errors.push(`missing file: ${f.path}`);
        continue;
      }
      const buf = fileMap.get(f.path);
      if (buf.length !== f.bytes) {
        errors.push(`byte size mismatch for ${f.path}: expected ${f.bytes}, got ${buf.length}`);
      }
      const actualSha = sha256Buf(buf);
      if (actualSha !== f.sha256) {
        errors.push(`sha256 mismatch for ${f.path}: expected ${f.sha256}, got ${actualSha}`);
      }
    }
  }

  return { valid: errors.length === 0, errors };
}

/**
 * Build a website `/api/plugins/submit` Workshop payload from a preflighted package manifest.
 */
export function buildWorkshopSubmissionPayload(manifest, extra = {}) {
  if (!manifest || typeof manifest !== 'object') {
    throw new Error('manifest is required to build a Workshop submission payload');
  }
  const pluginId = String(extra.pluginId || manifest.project || '').trim();
  const version = String(extra.version || '1.0.0').trim();
  const category = String(extra.category || 'tools').trim().toLowerCase();
  const repositoryUrl = String(extra.repositoryUrl || extra.repoUrl || '').trim();
  const downloadUrl = String(extra.downloadUrl || repositoryUrl).trim();
  const manifestUrl = String(extra.manifestUrl || '').trim();
  const description = String(
    extra.description || extra.summary || manifest.declaration?.statement || manifest.title || '',
  ).trim();
  const installCommand = String(extra.installCommand || `agentsoul plugin install ${pluginId}`).trim();
  const permissions = String(extra.permissions || '').trim();
  const sha256 = String(extra.sha256 || manifest.bundleSha256 || '').trim().toLowerCase();

  return {
    pluginId,
    name: String(extra.name || manifest.title || pluginId).trim(),
    version,
    category,
    repositoryUrl,
    downloadUrl,
    ...(manifestUrl ? { manifestUrl } : {}),
    description,
    installCommand,
    permissions,
    sha256,
    manifest,
  };
}

/**
 * PackagePublisher: preflight, manifest generation, idempotent submission, and status tracking.
 */
export class PackagePublisher {
  constructor(options = {}) {
    this.maxBytes = Math.min(
      Number.isFinite(options.maxBytes) && options.maxBytes > 0 ? options.maxBytes : MAX_PACKAGE_BYTES,
      MAX_PACKAGE_BYTES,
    );
    this.transport = options.transport || null;
    this.localRules = options.localRules || null;
    this._submissionsById = new Map();
    this._submissionsByKey = new Map();
  }

  getSubmission(idOrKey) {
    return this._submissionsById.get(idOrKey) || this._submissionsByKey.get(idOrKey) || null;
  }

  listSubmissions(filter = {}) {
    return Array.from(this._submissionsById.values()).filter((sub) => {
      if (filter.kind && sub.kind !== filter.kind) return false;
      if (filter.project && sub.project !== filter.project) return false;
      if (filter.status && sub.status !== filter.status) return false;
      if (filter.submitterId && sub.manifest?.submitter?.id !== filter.submitterId) return false;
      return true;
    });
  }

  updateSubmissionStatus(submissionId, nextStatus, extra = {}) {
    if (!SUBMISSION_STATUSES.includes(nextStatus)) {
      throw new Error(`Invalid submission status: ${nextStatus}`);
    }
    const sub = this._submissionsById.get(submissionId);
    if (!sub) return null;
    const nowIso = new Date().toISOString();
    sub.status = nextStatus;
    sub.updatedAt = nowIso;
    if (extra.prUrl) sub.prUrl = extra.prUrl;
    if (extra.reason) sub.reason = extra.reason;
    sub.history.push({
      status: nextStatus,
      at: nowIso,
      note: extra.note || extra.reason || null,
    });
    return sub;
  }

  /**
   * Preflight + build normalized manifest (and optionally write `manifest.json` to `outputDir`).
   * Hard-blocks immediately if any privacy/secret/path/size check fails.
   */
  async buildPackage(input = {}, options = {}) {
    const preflight = await runPackagePreflight(input, {
      maxBytes: options.maxBytes ?? this.maxBytes,
      maxFiles: options.maxFiles,
      localRules: options.localRules ?? this.localRules,
      skipUnknownQqCheck: options.skipUnknownQqCheck,
    });

    if (!preflight.passed) {
      return {
        ok: false,
        status: 'rejected_scan',
        preflightPassed: false,
        blockers: preflight.blockers,
        scanner: preflight.scanner,
        manifest: null,
        manifestPath: null,
      };
    }

    const { kind, project, title, submitter, declaration } = preflight.normalizedMeta;
    const createdAt = input.createdAt || new Date().toISOString();
    const idempotencyKey = typeof input.idempotencyKey === 'string' && input.idempotencyKey.trim()
      ? input.idempotencyKey.trim()
      : deriveIdempotencyKey({
          kind,
          project,
          submitterId: submitter.id,
          bundleSha256: preflight.bundleSha256,
        });
    const packageId = input.packageId || `pkg_${crypto.randomUUID().slice(0, 12)}`;

    const manifest = {
      schemaVersion: 1,
      packageId,
      idempotencyKey,
      kind,
      project,
      title,
      createdAt,
      submitter,
      declaration,
      privacyPreflight: {
        passed: true,
        scanner: preflight.scanner,
        scannedTextFiles: preflight.scannedTextFiles,
        skippedBinaryFiles: preflight.skippedBinaryFiles,
        blockerCount: 0,
        checkedAt: preflight.checkedAt,
      },
      totalFiles: preflight.totalFiles,
      totalBytes: preflight.totalBytes,
      bundleSha256: preflight.bundleSha256,
      files: preflight.files,
    };

    let manifestPath = null;
    if (options.outputDir) {
      fs.mkdirSync(options.outputDir, { recursive: true });
      manifestPath = path.join(options.outputDir, 'manifest.json');
      fs.writeFileSync(manifestPath, JSON.stringify(manifest, null, 2) + '\n', 'utf8');
    }

    return {
      ok: true,
      status: 'preflight_passed',
      preflightPassed: true,
      blockers: [],
      scanner: preflight.scanner,
      manifest,
      manifestPath,
    };
  }

  /**
   * One-click publish pipeline:
   *   preflight -> manifest -> idempotency check -> upload/finalize (via transport if provided) -> status tracking
   */
  async publish(input = {}, options = {}) {
    const built = await this.buildPackage(input, options);
    if (!built.ok) {
      const rejectedId = `sub_${crypto.randomUUID().slice(0, 12)}`;
      const nowIso = new Date().toISOString();
      const record = {
        submissionId: rejectedId,
        idempotencyKey: input.idempotencyKey || null,
        kind: input.kind || null,
        project: input.project || null,
        status: 'rejected_scan',
        preflightPassed: false,
        blockers: built.blockers,
        manifest: null,
        prUrl: null,
        createdAt: nowIso,
        updatedAt: nowIso,
        history: [{ status: 'rejected_scan', at: nowIso, note: `blocked by ${built.blockers.length} preflight finding(s)` }],
      };
      this._submissionsById.set(rejectedId, record);
      return {
        ok: false,
        idempotentReplay: false,
        conflict: false,
        submission: record,
        blockers: built.blockers,
      };
    }

    const { manifest } = built;
    const key = manifest.idempotencyKey;
    const payloadDigest = sha256Text(JSON.stringify({
      kind: manifest.kind,
      project: manifest.project,
      title: manifest.title,
      bundleSha256: manifest.bundleSha256,
      declaration: manifest.declaration,
    }));

    // Idempotency check
    const existing = this._submissionsByKey.get(key);
    if (existing) {
      if (existing._payloadDigest === payloadDigest) {
        return {
          ok: existing.status !== 'failed' && existing.status !== 'rejected_scan',
          idempotentReplay: true,
          conflict: false,
          submission: existing,
          manifest: existing.manifest,
          manifestPath: built.manifestPath,
        };
      }
      return {
        ok: false,
        idempotentReplay: false,
        conflict: true,
        error: `idempotencyKey "${key}" already used with a different package payload`,
        existingSubmissionId: existing.submissionId,
        submission: null,
      };
    }

    const submissionId = `sub_${crypto.randomUUID().slice(0, 12)}`;
    const nowIso = new Date().toISOString();
    const record = {
      submissionId,
      idempotencyKey: key,
      kind: manifest.kind,
      project: manifest.project,
      title: manifest.title,
      status: 'preflight_passed',
      preflightPassed: true,
      blockers: [],
      manifest,
      manifestPath: built.manifestPath,
      prUrl: null,
      remoteSubmissionId: null,
      createdAt: nowIso,
      updatedAt: nowIso,
      history: [{ status: 'preflight_passed', at: nowIso, note: 'local privacy & manifest preflight passed' }],
      _payloadDigest: payloadDigest,
    };

    this._submissionsById.set(submissionId, record);
    this._submissionsByKey.set(key, record);

    const transport = options.transport || this.transport;
    if (!transport) {
      return {
        ok: true,
        idempotentReplay: false,
        conflict: false,
        submission: record,
        manifest,
        manifestPath: built.manifestPath,
      };
    }

    try {
      this.updateSubmissionStatus(submissionId, 'uploading', { note: 'creating remote submission and uploading package' });
      let created = null;
      if (typeof transport.createSubmission === 'function') {
        created = await transport.createSubmission({
          idempotencyKey: key,
          manifest,
        });
        if (created?.submissionId) record.remoteSubmissionId = created.submissionId;
      }

      if (typeof transport.uploadBundle === 'function') {
        await transport.uploadBundle({
          submissionId: record.remoteSubmissionId || submissionId,
          uploadUrl: created?.uploadUrl || null,
          manifest,
        });
      }
      this.updateSubmissionStatus(submissionId, 'received', { note: 'package uploaded' });

      if (typeof transport.finalizeSubmission === 'function') {
        this.updateSubmissionStatus(submissionId, 'scanning', { note: 'server-side verification & scan' });
        const fin = await transport.finalizeSubmission({
          submissionId: record.remoteSubmissionId || submissionId,
          idempotencyKey: key,
          manifest,
        });
        const finalStatus = SUBMISSION_STATUSES.includes(fin?.status)
          ? fin.status
          : (fin?.prUrl ? 'pr_opened' : 'received');
        this.updateSubmissionStatus(submissionId, finalStatus, {
          prUrl: fin?.prUrl || null,
          reason: fin?.reason || null,
          note: fin?.prUrl ? `PR opened: ${fin.prUrl}` : 'finalized',
        });
      }

      return {
        ok: record.status !== 'rejected_scan' && record.status !== 'failed',
        idempotentReplay: false,
        conflict: false,
        submission: record,
        manifest,
        manifestPath: built.manifestPath,
      };
    } catch (err) {
      this.updateSubmissionStatus(submissionId, 'failed', {
        reason: err?.message || 'publish transport failed',
      });
      return {
        ok: false,
        idempotentReplay: false,
        conflict: false,
        error: err?.message || 'publish transport failed',
        submission: record,
        manifest,
      };
    }
  }

  /**
   * Direct Workshop publisher:
   *   mandatory local privacy preflight -> manifest -> POST /api/plugins/submit -> Admin Console review queue
   */
  async publishToWorkshop(input = {}, options = {}) {
    const built = await this.buildPackage({ ...input, kind: input.kind || 'plugin' }, options);
    if (!built.ok) {
      return {
        ok: false,
        status: 'rejected_scan',
        preflightPassed: false,
        blockers: built.blockers,
        manifest: null,
      };
    }

    const { manifest } = built;
    const workshopPayload = buildWorkshopSubmissionPayload(manifest, {
      pluginId: input.pluginId || manifest.project,
      name: input.name || manifest.title,
      version: input.version || '1.0.0',
      category: input.category || 'tools',
      repositoryUrl: input.repositoryUrl || input.repoUrl,
      downloadUrl: input.downloadUrl,
      manifestUrl: input.manifestUrl,
      description: input.description || input.summary || manifest.declaration?.statement,
      installCommand: input.installCommand,
      permissions: input.permissions,
      sha256: input.sha256 || manifest.bundleSha256,
    });

    const submissionId = `sub_${crypto.randomUUID().slice(0, 12)}`;
    const nowIso = new Date().toISOString();
    const record = {
      submissionId,
      idempotencyKey: manifest.idempotencyKey,
      kind: 'plugin',
      project: manifest.project,
      title: manifest.title,
      status: 'uploading',
      preflightPassed: true,
      blockers: [],
      manifest,
      remoteSubmissionId: null,
      emailNotifyStatus: null,
      createdAt: nowIso,
      updatedAt: nowIso,
      history: [{ status: 'preflight_passed', at: nowIso, note: 'local privacy & manifest preflight passed' }],
    };
    this._submissionsById.set(submissionId, record);

    try {
      let resData;
      if (typeof options.submitWorkshopPlugin === 'function') {
        const out = await options.submitWorkshopPlugin(workshopPayload);
        if (!out || out.ok === false) {
          throw new Error(out?.error || 'workshop submission rejected');
        }
        resData = out;
      } else {
        const accessToken = String(options.accessToken || '').trim();
        if (!accessToken) {
          throw new Error('developer accessToken is required to publish to Workshop');
        }
        const cloudBaseUrl = String(options.cloudBaseUrl || 'https://agentsoul.ink').replace(/\/+$/, '');
        const doFetch = typeof options.fetchImpl === 'function' ? options.fetchImpl : globalThis.fetch;
        if (typeof doFetch !== 'function') {
          throw new Error('fetch implementation is unavailable');
        }
        const resp = await doFetch(`${cloudBaseUrl}/api/plugins/submit`, {
          method: 'POST',
          headers: {
            'Content-Type': 'application/json; charset=utf-8',
            Accept: 'application/json',
            Authorization: `Bearer ${accessToken}`,
          },
          body: JSON.stringify(workshopPayload),
        });
        let parsed = {};
        try { parsed = await resp.json(); } catch {}
        if (!resp.ok || !parsed.ok) {
          throw new Error(parsed.error || `HTTP ${resp.status}`);
        }
        resData = parsed;
      }

      record.remoteSubmissionId = resData.id || null;
      record.emailNotifyStatus = resData.emailNotifyStatus || 'queued_no_provider';
      this.updateSubmissionStatus(submissionId, 'pending_admin_review', {
        note: 'submitted to Workshop Admin Console approval queue',
      });

      return {
        ok: true,
        status: 'pending_admin_review',
        remoteSubmissionId: record.remoteSubmissionId,
        pluginId: resData.pluginId || workshopPayload.pluginId,
        emailNotifyStatus: record.emailNotifyStatus,
        sha256: workshopPayload.sha256,
        submission: record,
        manifest,
      };
    } catch (err) {
      this.updateSubmissionStatus(submissionId, 'failed', {
        reason: err?.message || 'workshop submit failed',
      });
      return {
        ok: false,
        status: 'failed',
        error: err?.message || 'workshop submit failed',
        submission: record,
        manifest,
      };
    }
  }
}

export function createPackagePublisher(options = {}) {
  return new PackagePublisher(options);
}
