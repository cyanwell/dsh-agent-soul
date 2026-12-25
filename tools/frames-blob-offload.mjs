#!/usr/bin/env node
// Standalone CLI & library for offloading inline base64 images in frames.jsonl to CAS blobs.
//
// Usage:
//   node tools/frames-blob-offload.mjs --session-dir <dir> --attachments-dir <dir> --dry-run
//   node tools/frames-blob-offload.mjs --session-dir <dir> --attachments-dir <dir> --apply
//   node tools/frames-blob-offload.mjs --session-dir <dir> --rollback

import fs from 'node:fs';
import path from 'node:path';
import crypto from 'node:crypto';
import { pathToFileURL } from 'node:url';

export const DEFAULT_MIN_DATA_CHARS = 16384;
export const BACKUP_FILENAME = 'frames.jsonl.pre-offload.bak';

function mediaTypeToExt(mediaType) {
  const mt = String(mediaType || '').toLowerCase().split(';')[0].trim();
  if (mt === 'image/png') return 'png';
  if (mt === 'image/jpeg' || mt === 'image/jpg') return 'jpg';
  if (mt === 'image/webp') return 'webp';
  if (mt === 'image/gif') return 'gif';
  if (mt === 'image/bmp') return 'bmp';
  if (mt === 'image/svg+xml') return 'svg';
  if (mt === 'image/avif') return 'avif';
  return 'bin';
}

function parseInlineImage(img, minDataChars) {
  if (!img || typeof img !== 'object') return null;
  if (img.type !== undefined && img.type !== 'image') return null;
  if (typeof img.data !== 'string' || img.data.length <= minDataChars) return null;

  let rawB64 = img.data;
  let mediaType = String(img.mediaType || img.media_type || 'image/png').trim() || 'image/png';
  if (rawB64.startsWith('data:')) {
    const m = rawB64.match(/^data:([^;,\s]+);base64,(.+)$/s);
    if (m) {
      if (!img.mediaType && !img.media_type && m[1]) mediaType = m[1].trim();
      rawB64 = m[2];
    }
  }
  const buf = Buffer.from(rawB64, 'base64');
  if (!buf.length) return null;

  const casSha256 = crypto.createHash('sha256').update(buf).digest('hex');
  const shard = casSha256.slice(0, 2);
  const ext = mediaTypeToExt(mediaType);
  const fileName = `${casSha256}.${ext}`;
  const relPath = `cas/${shard}/${fileName}`;
  const ref = {
    type: 'image_ref',
    casSha256,
    mediaType,
    bytes: buf.length,
    relPath,
    ...(img.name ? { name: img.name } : {}),
  };
  return { buf, shard, fileName, relPath, ref };
}

function writeCasBlobAtomic(attachmentsDir, shard, fileName, buf) {
  const targetDir = path.join(attachmentsDir, 'cas', shard);
  const targetPath = path.join(targetDir, fileName);
  if (fs.existsSync(targetPath)) {
    return { targetPath, deduplicated: true };
  }
  fs.mkdirSync(targetDir, { recursive: true });
  const tmpPath = `${targetPath}.tmp.${process.pid}.${Math.random().toString(36).slice(2, 8)}`;
  fs.writeFileSync(tmpPath, buf);
  try {
    fs.renameSync(tmpPath, targetPath);
  } catch (err) {
    try { fs.unlinkSync(tmpPath); } catch { /* ignore */ }
    if (!fs.existsSync(targetPath)) throw err;
    return { targetPath, deduplicated: true };
  }
  return { targetPath, deduplicated: false };
}

function canonicalNonImageFrameLine(frame) {
  if (!frame || typeof frame !== 'object') return JSON.stringify(frame);
  const keys = Object.keys(frame).filter((k) => k !== 'images').sort();
  const out = {};
  for (const k of keys) out[k] = frame[k];
  return JSON.stringify(out);
}

function computeNonImageInvariant(filePath) {
  const raw = fs.readFileSync(filePath, 'utf8');
  const hash = crypto.createHash('sha256');
  let frameCount = 0;
  for (const line of raw.split('\n')) {
    if (!line.trim()) continue;
    frameCount += 1;
    try {
      const parsed = JSON.parse(line);
      hash.update(canonicalNonImageFrameLine(parsed));
      hash.update('\n');
    } catch {
      hash.update(line);
      hash.update('\n');
    }
  }
  return { frameCount, sha256: hash.digest('hex') };
}

/**
 * Offload inline base64 images (> minDataChars) from a session's frames.jsonl into CAS blobs.
 *
 * @param {object} options
 * @param {string} options.sessionDir
 * @param {string} options.attachmentsDir
 * @param {boolean} [options.apply=false]
 * @param {boolean} [options.dryRun=true]
 * @param {number} [options.minDataChars=16384]
 */
export function offloadSessionFrames({
  sessionDir,
  attachmentsDir,
  apply = false,
  dryRun = !apply,
  minDataChars = DEFAULT_MIN_DATA_CHARS,
} = {}) {
  const sDir = path.resolve(String(sessionDir || ''));
  const framesPath = path.join(sDir, 'frames.jsonl');
  if (!fs.existsSync(framesPath)) {
    throw new Error(`frames.jsonl not found: ${framesPath}`);
  }
  const shouldApply = Boolean(apply) && !dryRun;
  const attDir = attachmentsDir ? path.resolve(String(attachmentsDir)) : '';
  if (shouldApply && !attDir) {
    throw new Error('--attachments-dir is required when --apply is set');
  }

  const rawText = fs.readFileSync(framesPath, 'utf8');
  const currentBytes = Buffer.byteLength(rawText, 'utf8');
  const originalInvariantHash = crypto.createHash('sha256');

  let totalFrames = 0;
  let inlineImageCount = 0;
  let blobsWritten = 0;
  let blobsDeduplicated = 0;
  const outLines = [];

  for (const line of rawText.split('\n')) {
    if (!line.trim()) continue;
    totalFrames += 1;
    let frame;
    try {
      frame = JSON.parse(line);
    } catch {
      originalInvariantHash.update(line);
      originalInvariantHash.update('\n');
      outLines.push(line);
      continue;
    }

    originalInvariantHash.update(canonicalNonImageFrameLine(frame));
    originalInvariantHash.update('\n');

    if (Array.isArray(frame.images) && frame.images.length > 0) {
      let modified = false;
      const nextImages = frame.images.map((img) => {
        const parsed = parseInlineImage(img, minDataChars);
        if (!parsed) return img;
        inlineImageCount += 1;
        modified = true;
        if (shouldApply) {
          const w = writeCasBlobAtomic(attDir, parsed.shard, parsed.fileName, parsed.buf);
          if (w.deduplicated) blobsDeduplicated += 1;
          else blobsWritten += 1;
        }
        return parsed.ref;
      });
      if (modified) {
        const nextFrame = { ...frame, images: nextImages };
        outLines.push(JSON.stringify(nextFrame));
      } else {
        outLines.push(line);
      }
    } else {
      outLines.push(line);
    }
  }

  const nextContent = outLines.length ? outLines.join('\n') + '\n' : '';
  const projectedBytes = Buffer.byteLength(nextContent, 'utf8');
  const bytesSaved = Math.max(0, currentBytes - projectedBytes);
  const originalNonImageSha256 = originalInvariantHash.digest('hex');

  const result = {
    mode: shouldApply ? 'apply' : 'dry-run',
    sessionDir: sDir,
    attachmentsDir: attDir || null,
    framesPath,
    backupPath: path.join(sDir, BACKUP_FILENAME),
    totalFrames,
    inlineImageCount,
    blobsWritten,
    blobsDeduplicated,
    currentBytes,
    projectedBytes,
    bytesSaved,
    invariantVerified: false,
    nonImageSha256: originalNonImageSha256,
    applied: false,
  };

  if (!shouldApply) {
    return result;
  }

  const bakPath = path.join(sDir, BACKUP_FILENAME);
  if (!fs.existsSync(bakPath)) {
    fs.copyFileSync(framesPath, bakPath);
  }

  const tmpPath = `${framesPath}.offload.tmp.${process.pid}.${Math.random().toString(36).slice(2, 8)}`;
  try {
    fs.writeFileSync(tmpPath, nextContent, 'utf8');
    const verified = computeNonImageInvariant(tmpPath);
    if (verified.frameCount !== totalFrames || verified.sha256 !== originalNonImageSha256) {
      throw new Error(
        `Invariant verification failed: frames ${verified.frameCount} vs ${totalFrames}, `
        + `sha256 ${verified.sha256} vs ${originalNonImageSha256}`
      );
    }
    fs.renameSync(tmpPath, framesPath);
    result.invariantVerified = true;
    result.applied = true;
    return result;
  } catch (err) {
    try { if (fs.existsSync(tmpPath)) fs.unlinkSync(tmpPath); } catch { /* ignore */ }
    throw err;
  }
}

/**
 * Atomically restore frames.jsonl from frames.jsonl.pre-offload.bak.
 *
 * @param {object} options
 * @param {string} options.sessionDir
 */
export function rollbackSessionFrames({ sessionDir } = {}) {
  const sDir = path.resolve(String(sessionDir || ''));
  const framesPath = path.join(sDir, 'frames.jsonl');
  const bakPath = path.join(sDir, BACKUP_FILENAME);
  if (!fs.existsSync(bakPath)) {
    throw new Error(`Backup not found: ${bakPath}`);
  }
  const tmpRestore = `${framesPath}.restore.tmp.${process.pid}.${Math.random().toString(36).slice(2, 8)}`;
  try {
    fs.copyFileSync(bakPath, tmpRestore);
    fs.renameSync(tmpRestore, framesPath);
    const restoredBytes = fs.statSync(framesPath).size;
    return {
      mode: 'rollback',
      sessionDir: sDir,
      framesPath,
      backupPath: bakPath,
      restoredBytes,
      rolledBack: true,
    };
  } catch (err) {
    try { if (fs.existsSync(tmpRestore)) fs.unlinkSync(tmpRestore); } catch { /* ignore */ }
    throw err;
  }
}

function parseCliArgs(argv) {
  const opts = {
    sessionDir: '',
    attachmentsDir: '',
    dryRun: false,
    apply: false,
    rollback: false,
  };
  for (let i = 0; i < argv.length; i += 1) {
    const arg = argv[i];
    if (arg === '--session-dir' && i + 1 < argv.length) {
      opts.sessionDir = argv[++i];
    } else if (arg === '--attachments-dir' && i + 1 < argv.length) {
      opts.attachmentsDir = argv[++i];
    } else if (arg === '--dry-run') {
      opts.dryRun = true;
    } else if (arg === '--apply') {
      opts.apply = true;
    } else if (arg === '--rollback') {
      opts.rollback = true;
    }
  }
  return opts;
}

function main() {
  const opts = parseCliArgs(process.argv.slice(2));
  if (!opts.sessionDir) {
    console.error('Usage: node tools/frames-blob-offload.mjs --session-dir <dir> --attachments-dir <dir> [--dry-run | --apply | --rollback]');
    process.exit(1);
  }
  if (opts.rollback) {
    const res = rollbackSessionFrames({ sessionDir: opts.sessionDir });
    console.log(JSON.stringify(res, null, 2));
    return;
  }
  const apply = Boolean(opts.apply) && !opts.dryRun;
  const res = offloadSessionFrames({
    sessionDir: opts.sessionDir,
    attachmentsDir: opts.attachmentsDir,
    apply,
    dryRun: !apply,
  });
  console.log(JSON.stringify(res, null, 2));
}

if (process.argv[1] && import.meta.url === pathToFileURL(path.resolve(process.argv[1])).href) {
  main();
}
