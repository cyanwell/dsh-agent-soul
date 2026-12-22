/**
 * AgentSoul 统一项目执行层（Project Execution Layer）— 单一 SQLite 事务账本
 *
 * 将「项目身份、稳定会话键、7 态状态机、只读项目接管体检、测试证据、
 * 审查指纹绑定、恢复前检查、结构化交付报告」统一收口到同一条持久化链。
 *
 * 工程铁律：
 * - 数据统一存放在 AgentSoul 数据目录（SQLite WAL + BEGIN IMMEDIATE），绝不污染目标 Git 仓库；
 * - 测试证据与审查结论强绑定 `workspaceFingerprint = sha256(headCommit + dirtyDiff + untracked)`，
 *   哪怕未 commit 改了 1 行代码，旧测试与旧审查自动失效（stale: true）；
 * - 禁止 AI 自行将项目标为 `COMPLETED`（必须经已核实主人确认且通过交付门禁）。
 */

import fs from 'node:fs';
import path from 'node:path';
import crypto from 'node:crypto';
import { execFileSync } from 'node:child_process';
import { createRequire } from 'node:module';

const require = createRequire(import.meta.url);
const { DatabaseSync } = require('node:sqlite');

export const PROJECT_STATES = Object.freeze([
  'ONBOARDING',
  'PLANNING',
  'IMPLEMENTING',
  'VERIFYING',
  'BLOCKED',
  'NEEDS_RECONCILE',
  'READY_FOR_DELIVERY',
  'COMPLETED',
]);

export const TEST_EVIDENCE_STATUSES = Object.freeze([
  'verified',
  'failed',
  'not_run',
  'env_missing',
  'uncertain',
]);

function nowIso() {
  return new Date().toISOString();
}

function sha256(input) {
  return crypto.createHash('sha256').update(String(input ?? ''), 'utf8').digest('hex');
}

function safeJsonParse(str, fallback = null) {
  if (typeof str !== 'string' || !str) return fallback;
  try {
    return JSON.parse(str);
  } catch {
    return fallback;
  }
}

function runGitRaw(cwd, args) {
  try {
    const stdout = execFileSync('git', args, {
      cwd,
      encoding: 'utf8',
      stdio: ['ignore', 'pipe', 'ignore'],
      timeout: 5000,
      maxBuffer: 16 * 1024 * 1024,
    });
    return { ok: true, stdout };
  } catch {
    return { ok: false, stdout: '' };
  }
}

function runGitSafe(cwd, args) {
  const r = runGitRaw(cwd, args);
  return r.ok ? r.stdout.replace(/[\r\n]+$/, '') : null;
}

/**
 * 计算工作区真实指纹（包含 headCommit + git diff HEAD + 未跟踪文件完整展开摘要）。
 * 只要工作区改了哪怕 1 行代码（无论是否 commit、包括未跟踪子目录），指纹立刻变化。
 */
export function computeWorkspaceFingerprint(cwd) {
  const absCwd = path.resolve(String(cwd || process.cwd()));
  const headCommit = runGitSafe(absCwd, ['rev-parse', 'HEAD']);
  const branch = runGitSafe(absCwd, ['rev-parse', '--abbrev-ref', 'HEAD']);

  if (headCommit) {
    const statusRes = runGitRaw(absCwd, ['status', '--porcelain=v1', '-z', '-uall']);
    const diffRes = runGitRaw(absCwd, ['diff', 'HEAD']);
    const statusRaw = statusRes.ok ? statusRes.stdout : 'GIT_STATUS_FAILED';
    const diffHash = diffRes.ok ? sha256(diffRes.stdout) : `GIT_DIFF_FAILED:${Date.now()}`;

    const changedFiles = [];
    const untrackedHashes = [];
    if (statusRes.ok && statusRaw) {
      const entries = statusRaw.split('\0').filter(Boolean);
      for (const entry of entries) {
        if (entry.length < 4) continue;
        const xy = entry.slice(0, 2);
        const rel = entry.slice(3);
        changedFiles.push(rel);
        if (xy === '??') {
          const full = path.join(absCwd, rel);
          try {
            const lst = fs.lstatSync(full);
            if (lst.isSymbolicLink()) {
              untrackedHashes.push(`${rel}:symlink:${fs.readlinkSync(full)}`);
            } else if (lst.isFile() && lst.size <= 512 * 1024) {
              untrackedHashes.push(`${rel}:${sha256(fs.readFileSync(full))}`);
            } else {
              untrackedHashes.push(`${rel}:${lst.size}:${Math.floor(lst.mtimeMs)}`);
            }
          } catch {
            untrackedHashes.push(`${rel}:missing`);
          }
        }
      }
    }
    const dirty = changedFiles.length > 0 || !statusRes.ok;
    const fingerprint = sha256(
      JSON.stringify({
        headCommit,
        statusRaw,
        diffHash,
        untrackedHashes: untrackedHashes.sort(),
      }),
    );
    return {
      isGit: true,
      cwd: absCwd,
      branch: branch || 'HEAD',
      headCommit,
      dirty,
      changedFiles,
      workspaceFingerprint: fingerprint,
    };
  }

  // 非 Git 目录兜底：扫描顶层关键文件元数据
  let entries = [];
  try {
    entries = fs
      .readdirSync(absCwd)
      .sort()
      .slice(0, 60)
      .map((name) => {
        try {
          const st = fs.statSync(path.join(absCwd, name));
          return `${name}:${st.isDirectory() ? 'd' : st.size}:${Math.floor(st.mtimeMs)}`;
        } catch {
          return `${name}:err`;
        }
      });
  } catch {
    entries = [];
  }
  return {
    isGit: false,
    cwd: absCwd,
    branch: null,
    headCommit: null,
    dirty: false,
    changedFiles: [],
    workspaceFingerprint: sha256(JSON.stringify({ cwd: absCwd, entries })),
  };
}

/**
 * 只读「项目接管体检」：一次性采集仓库结构、约定、测试命令、CI 与最近提交，生成可复用的项目地图。
 */
export function inspectProjectMap(cwd) {
  const absCwd = path.resolve(String(cwd || process.cwd()));
  const fp = computeWorkspaceFingerprint(absCwd);
  const exists = (rel) => fs.existsSync(path.join(absCwd, rel));

  // 1. 项目类型、入口与包管理器
  const projectTypes = [];
  const entryFiles = [];
  let packageManager = null;
  const testCommands = [];

  if (exists('package.json')) {
    projectTypes.push('node');
    entryFiles.push('package.json');
    if (exists('pnpm-lock.yaml')) packageManager = 'pnpm';
    else if (exists('yarn.lock')) packageManager = 'yarn';
    else if (exists('bun.lockb') || exists('bun.lock')) packageManager = 'bun';
    else packageManager = 'npm';
    try {
      const pkg = JSON.parse(fs.readFileSync(path.join(absCwd, 'package.json'), 'utf8'));
      if (pkg.main) entryFiles.push(String(pkg.main));
      if (pkg.scripts && typeof pkg.scripts === 'object') {
        for (const [k, v] of Object.entries(pkg.scripts)) {
          if (k === 'test' || k.startsWith('test:') || k === 'check') {
            testCommands.push({ name: k, command: String(v) });
          }
        }
      }
    } catch { /* ignore */ }
  }
  if (exists('Cargo.toml')) {
    projectTypes.push('rust');
    entryFiles.push('Cargo.toml');
    packageManager = packageManager || 'cargo';
    testCommands.push({ name: 'cargo-test', command: 'cargo test' });
  }
  if (exists('pyproject.toml') || exists('requirements.txt')) {
    projectTypes.push('python');
    if (exists('pyproject.toml')) entryFiles.push('pyproject.toml');
    if (exists('requirements.txt')) entryFiles.push('requirements.txt');
    packageManager = packageManager || (exists('uv.lock') ? 'uv' : 'pip');
    testCommands.push({ name: 'pytest', command: 'pytest' });
  }
  if (exists('go.mod')) {
    projectTypes.push('go');
    entryFiles.push('go.mod');
    packageManager = packageManager || 'go';
    testCommands.push({ name: 'go-test', command: 'go test ./...' });
  }

  // 2. CI 配置
  const ciConfigs = [];
  const ghWorkflowsDir = path.join(absCwd, '.github', 'workflows');
  if (fs.existsSync(ghWorkflowsDir)) {
    try {
      for (const f of fs.readdirSync(ghWorkflowsDir)) {
        if (f.endsWith('.yml') || f.endsWith('.yaml')) ciConfigs.push(`.github/workflows/${f}`);
      }
    } catch { /* ignore */ }
  }
  if (exists('.gitlab-ci.yml')) ciConfigs.push('.gitlab-ci.yml');

  // 3. 项目约定文件
  const conventionFiles = [
    'CLAUDE.md',
    'AGENTS.md',
    'GEMINI.md',
    'CONTRIBUTING.md',
    'README.md',
    'SELF.md',
  ].filter((f) => exists(f));

  // 4. 最近提交
  const recentCommitsRaw = fp.isGit
    ? runGitSafe(absCwd, ['log', '-n', '5', '--pretty=format:%h|%s|%ci']) || ''
    : '';
  const recentCommits = recentCommitsRaw
    ? recentCommitsRaw.split(/\r?\n/).filter(Boolean).map((line) => {
        const [hash, subject, date] = line.split('|');
        return { hash, subject, date };
      })
    : [];

  return {
    inspectedAt: nowIso(),
    cwd: absCwd,
    isGit: fp.isGit,
    branch: fp.branch,
    headCommit: fp.headCommit,
    dirty: fp.dirty,
    changedFiles: fp.changedFiles,
    workspaceFingerprint: fp.workspaceFingerprint,
    projectTypes,
    entryFiles: [...new Set(entryFiles)],
    packageManager,
    testCommands,
    ciConfigs,
    conventionFiles,
    recentCommits,
  };
}

export class ProjectLedger {
  /**
   * @param {string} dbPath SQLite 文件路径（支持 ':memory:'）
   * @param {object} [opts]
   * @param {boolean} [opts.readOnly] 只读打开，不建目录、不建表、不写 WAL
   */
  constructor(dbPath, { readOnly = false } = {}) {
    this.dbPath = dbPath;
    this.readOnly = Boolean(readOnly);
    if (!this.readOnly && dbPath && dbPath !== ':memory:') {
      fs.mkdirSync(path.dirname(dbPath), { recursive: true });
    }
    this.db = this.readOnly
      ? new DatabaseSync(dbPath, { readOnly: true })
      : new DatabaseSync(dbPath);
    if (!this.readOnly) {
      if (dbPath !== ':memory:') {
        this.db.exec('PRAGMA journal_mode = WAL;');
        this.db.exec('PRAGMA synchronous = NORMAL;');
      }
      this.db.exec('PRAGMA foreign_keys = ON;');
      this.db.exec('PRAGMA busy_timeout = 5000;');
      this._initSchema();
    }
  }

  close() {
    try {
      this.db.close();
    } catch {
      // ignore
    }
  }

  _initSchema() {
    this.db.exec(`
      CREATE TABLE IF NOT EXISTS projects (
        project_id TEXT PRIMARY KEY,
        name TEXT NOT NULL,
        goal TEXT NOT NULL DEFAULT '',
        root_cwd TEXT NOT NULL,
        active_worktree TEXT,
        state TEXT NOT NULL DEFAULT 'ONBOARDING',
        completed_steps INTEGER NOT NULL DEFAULT 0,
        total_steps INTEGER NOT NULL DEFAULT 0,
        blocker_reason TEXT,
        pending_action TEXT,
        last_branch TEXT,
        last_head_commit TEXT,
        last_workspace_fingerprint TEXT,
        last_checkpoint_ref TEXT,
        hosts_json TEXT NOT NULL DEFAULT '[]',
        project_map_json TEXT NOT NULL DEFAULT '{}',
        last_delivery_json TEXT,
        created_at TEXT NOT NULL,
        updated_at TEXT NOT NULL
      );

      CREATE TABLE IF NOT EXISTS project_events (
        event_id INTEGER PRIMARY KEY AUTOINCREMENT,
        project_id TEXT NOT NULL,
        event_type TEXT NOT NULL,
        from_state TEXT,
        to_state TEXT,
        reason TEXT NOT NULL DEFAULT '',
        actor TEXT NOT NULL DEFAULT 'system',
        workspace_fingerprint TEXT,
        detail_json TEXT NOT NULL DEFAULT '{}',
        created_at TEXT NOT NULL,
        FOREIGN KEY (project_id) REFERENCES projects(project_id) ON DELETE CASCADE
      );

      CREATE TABLE IF NOT EXISTS project_session_bindings (
        project_id TEXT NOT NULL,
        room_id TEXT NOT NULL,
        member_id TEXT NOT NULL,
        workspace_id TEXT NOT NULL,
        context_epoch INTEGER NOT NULL DEFAULT 1,
        host TEXT NOT NULL DEFAULT 'soul',
        native_session_id TEXT NOT NULL,
        active INTEGER NOT NULL DEFAULT 1,
        turn_count INTEGER NOT NULL DEFAULT 0,
        created_at TEXT NOT NULL,
        updated_at TEXT NOT NULL,
        PRIMARY KEY (project_id, room_id, member_id, workspace_id, context_epoch),
        FOREIGN KEY (project_id) REFERENCES projects(project_id) ON DELETE CASCADE
      );

      CREATE TABLE IF NOT EXISTS test_evidences (
        evidence_id TEXT PRIMARY KEY,
        project_id TEXT NOT NULL,
        command TEXT NOT NULL,
        cwd TEXT NOT NULL,
        started_at TEXT NOT NULL,
        ended_at TEXT NOT NULL,
        exit_code INTEGER,
        output_summary TEXT NOT NULL DEFAULT '',
        framework TEXT NOT NULL DEFAULT 'unknown',
        passed_count INTEGER NOT NULL DEFAULT 0,
        failed_count INTEGER NOT NULL DEFAULT 0,
        timed_out INTEGER NOT NULL DEFAULT 0,
        status TEXT NOT NULL,
        head_commit TEXT,
        workspace_fingerprint TEXT NOT NULL,
        created_at TEXT NOT NULL,
        FOREIGN KEY (project_id) REFERENCES projects(project_id) ON DELETE CASCADE
      );

      CREATE TABLE IF NOT EXISTS review_bindings (
        review_id TEXT PRIMARY KEY,
        project_id TEXT NOT NULL,
        base_commit TEXT,
        head_commit TEXT,
        workspace_fingerprint TEXT NOT NULL,
        candidate_artifact_hash TEXT,
        test_evidence_ids_json TEXT NOT NULL DEFAULT '[]',
        review_round INTEGER NOT NULL DEFAULT 1,
        status TEXT NOT NULL,
        blocking_count INTEGER NOT NULL DEFAULT 0,
        summary TEXT NOT NULL DEFAULT '',
        receipt_json TEXT,
        reviewer TEXT NOT NULL DEFAULT 'review-engine',
        created_at TEXT NOT NULL,
        FOREIGN KEY (project_id) REFERENCES projects(project_id) ON DELETE CASCADE
      );
    `);
  }

  runInTransaction(fn) {
    this.db.exec('BEGIN IMMEDIATE;');
    try {
      const res = fn();
      this.db.exec('COMMIT;');
      return res;
    } catch (err) {
      try {
        this.db.exec('ROLLBACK;');
      } catch {
        // ignore
      }
      throw err;
    }
  }

  /**
   * 接管或创建项目：自动执行只读项目体检，落盘项目身份与初始指纹，不污染目标代码仓。
   */
  onboardProject({
    projectId = null,
    name = '',
    goal = '',
    rootCwd,
    activeWorktree = null,
    hosts = ['soul'],
    totalSteps = 0,
    actor = 'owner',
  }) {
    const absCwd = path.resolve(String(rootCwd || process.cwd()));
    const pid =
      String(projectId || '').trim() ||
      `proj_${Date.now().toString(36)}_${crypto.randomBytes(3).toString('hex')}`;
    const cleanName = String(name || path.basename(absCwd) || pid).trim().slice(0, 80);
    const projectMap = inspectProjectMap(activeWorktree || absCwd);
    const ts = nowIso();

    return this.runInTransaction(() => {
      const existing = this.getProject(pid);
      if (existing) {
        return { ok: false, code: 'PROJECT_EXISTS', error: `项目已存在: ${pid}` };
      }
      this.db
        .prepare(`
          INSERT INTO projects (
            project_id, name, goal, root_cwd, active_worktree, state,
            completed_steps, total_steps, last_branch, last_head_commit,
            last_workspace_fingerprint, hosts_json, project_map_json,
            created_at, updated_at
          ) VALUES (?, ?, ?, ?, ?, 'ONBOARDING', 0, ?, ?, ?, ?, ?, ?, ?, ?)
        `)
        .run(
          pid,
          cleanName,
          String(goal || ''),
          absCwd,
          activeWorktree ? path.resolve(String(activeWorktree)) : null,
          Math.max(0, Number(totalSteps) || 0),
          projectMap.branch,
          projectMap.headCommit,
          projectMap.workspaceFingerprint,
          JSON.stringify(Array.isArray(hosts) ? hosts : ['soul']),
          JSON.stringify(projectMap),
          ts,
          ts,
        );

      this._appendEvent(pid, {
        eventType: 'project.onboarded',
        fromState: null,
        toState: 'ONBOARDING',
        reason: '项目接管只读体检完成',
        actor,
        workspaceFingerprint: projectMap.workspaceFingerprint,
        detail: { branch: projectMap.branch, headCommit: projectMap.headCommit, projectTypes: projectMap.projectTypes },
      });

      return { ok: true, project: this.getProject(pid) };
    });
  }

  getProject(projectId) {
    const row = this.db.prepare('SELECT * FROM projects WHERE project_id = ?').get(projectId);
    if (!row) return null;
    return {
      projectId: row.project_id,
      name: row.name,
      goal: row.goal,
      rootCwd: row.root_cwd,
      activeWorktree: row.active_worktree || null,
      state: row.state,
      completedSteps: row.completed_steps,
      totalSteps: row.total_steps,
      blockerReason: row.blocker_reason || null,
      pendingAction: row.pending_action || null,
      lastBranch: row.last_branch || null,
      lastHeadCommit: row.last_head_commit || null,
      lastWorkspaceFingerprint: row.last_workspace_fingerprint || null,
      lastCheckpointRef: row.last_checkpoint_ref || null,
      hosts: safeJsonParse(row.hosts_json, []),
      projectMap: safeJsonParse(row.project_map_json, {}),
      lastDelivery: safeJsonParse(row.last_delivery_json, null),
      createdAt: row.created_at,
      updatedAt: row.updated_at,
    };
  }

  listProjects() {
    return this.db
      .prepare('SELECT project_id FROM projects ORDER BY updated_at DESC')
      .all()
      .map((r) => this.getProject(r.project_id));
  }

  _appendEvent(projectId, { eventType, fromState, toState, reason, actor, workspaceFingerprint, detail = {} }) {
    this.db
      .prepare(`
        INSERT INTO project_events (
          project_id, event_type, from_state, to_state, reason, actor,
          workspace_fingerprint, detail_json, created_at
        ) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)
      `)
      .run(
        projectId,
        eventType,
        fromState || null,
        toState || null,
        String(reason || ''),
        String(actor || 'system'),
        workspaceFingerprint || null,
        JSON.stringify(detail || {}),
        nowIso(),
      );
  }

  listEvents(projectId, limit = 50) {
    return this.db
      .prepare('SELECT * FROM project_events WHERE project_id = ? ORDER BY event_id DESC LIMIT ?')
      .all(projectId, Math.max(1, Math.min(200, Number(limit) || 50)))
      .map((r) => ({
        eventId: r.event_id,
        projectId: r.project_id,
        eventType: r.event_type,
        fromState: r.from_state,
        toState: r.to_state,
        reason: r.reason,
        actor: r.actor,
        workspaceFingerprint: r.workspace_fingerprint,
        detail: safeJsonParse(r.detail_json, {}),
        createdAt: r.created_at,
      }));
  }

  /**
   * 稳定会话键绑定与复用：(projectId, roomId, memberId, workspaceId, contextEpoch) -> nativeSessionId
   * 默认复用当前活跃 epoch 的原生会话；除非显式调用 rotateSessionEpoch，绝不新建会话。
   */
  resolveOrBindSession({
    projectId,
    roomId = 'default',
    memberId,
    workspaceId = 'main',
    host = 'soul',
    createSessionIdFn = null,
  }) {
    if (!projectId || !memberId) {
      return { ok: false, code: 'BAD_SESSION_KEY', error: 'projectId 与 memberId 不能为空' };
    }
    const ts = nowIso();
    return this.runInTransaction(() => {
      const proj = this.getProject(projectId);
      if (!proj) return { ok: false, code: 'PROJECT_NOT_FOUND', error: `项目不存在: ${projectId}` };

      const existing = this.db
        .prepare(`
          SELECT * FROM project_session_bindings
          WHERE project_id = ? AND room_id = ? AND member_id = ? AND workspace_id = ? AND active = 1
          ORDER BY context_epoch DESC LIMIT 1
        `)
        .get(projectId, String(roomId), String(memberId), String(workspaceId));

      if (existing) {
        this.db
          .prepare(`
            UPDATE project_session_bindings
            SET turn_count = turn_count + 1, updated_at = ?
            WHERE project_id = ? AND room_id = ? AND member_id = ? AND workspace_id = ? AND context_epoch = ?
          `)
          .run(ts, projectId, String(roomId), String(memberId), String(workspaceId), existing.context_epoch);

        return {
          ok: true,
          reused: true,
          binding: {
            projectId,
            roomId: existing.room_id,
            memberId: existing.member_id,
            workspaceId: existing.workspace_id,
            contextEpoch: existing.context_epoch,
            host: existing.host,
            nativeSessionId: existing.native_session_id,
            turnCount: existing.turn_count + 1,
          },
        };
      }

      const maxEpochRow = this.db
        .prepare(`
          SELECT COALESCE(MAX(context_epoch), 0) AS max_e
          FROM project_session_bindings
          WHERE project_id = ? AND room_id = ? AND member_id = ? AND workspace_id = ?
        `)
        .get(projectId, String(roomId), String(memberId), String(workspaceId));
      const nextEpoch = (Number(maxEpochRow.max_e) || 0) + 1;
      const nativeSessionId =
        typeof createSessionIdFn === 'function'
          ? String(createSessionIdFn({ projectId, roomId, memberId, workspaceId, contextEpoch: nextEpoch }))
          : `ps_${projectId}_${roomId}_${memberId}_e${nextEpoch}`;

      this.db
        .prepare(`
          INSERT INTO project_session_bindings (
            project_id, room_id, member_id, workspace_id, context_epoch,
            host, native_session_id, active, turn_count, created_at, updated_at
          ) VALUES (?, ?, ?, ?, ?, ?, ?, 1, 1, ?, ?)
        `)
        .run(
          projectId,
          String(roomId),
          String(memberId),
          String(workspaceId),
          nextEpoch,
          String(host || 'soul'),
          nativeSessionId,
          ts,
          ts,
        );

      return {
        ok: true,
        reused: false,
        binding: {
          projectId,
          roomId: String(roomId),
          memberId: String(memberId),
          workspaceId: String(workspaceId),
          contextEpoch: nextEpoch,
          host: String(host || 'soul'),
          nativeSessionId,
          turnCount: 1,
        },
      };
    });
  }

  /**
   * 仅当用户执行 /new-session 或达到上下文上限时，停用旧 epoch，下次 resolveOrBindSession 自动开启新 epoch。
   */
  rotateSessionEpoch({ projectId, roomId = 'default', memberId, workspaceId = 'main', reason = '/new-session' }) {
    const ts = nowIso();
    return this.runInTransaction(() => {
      this.db
        .prepare(`
          UPDATE project_session_bindings
          SET active = 0, updated_at = ?
          WHERE project_id = ? AND room_id = ? AND member_id = ? AND workspace_id = ? AND active = 1
        `)
        .run(ts, projectId, String(roomId), String(memberId), String(workspaceId));

      this._appendEvent(projectId, {
        eventType: 'session.rotated',
        fromState: null,
        toState: null,
        reason,
        actor: 'owner',
        detail: { roomId, memberId, workspaceId },
      });
      return { ok: true };
    });
  }

  /**
   * 写入测试证据（强绑定当前 workspaceFingerprint 与五态分类）。
   */
  recordTestEvidence(projectId, {
    command,
    cwd = null,
    startedAt = null,
    endedAt = null,
    exitCode = null,
    outputSummary = '',
    framework = 'unknown',
    passedCount = 0,
    failedCount = 0,
    timedOut = false,
    status = null,
  }) {
    const proj = this.getProject(projectId);
    if (!proj) return { ok: false, code: 'PROJECT_NOT_FOUND', error: `项目不存在: ${projectId}` };

    const baseDir = path.resolve(String(proj.activeWorktree || proj.rootCwd));
    const targetCwd = cwd ? path.resolve(String(cwd)) : baseDir;
    const relToBase = path.relative(baseDir, targetCwd);
    if (relToBase.startsWith('..') || path.isAbsolute(relToBase)) {
      return { ok: false, code: 'CWD_OUT_OF_PROJECT', error: '测试目录必须在项目工作区范围内' };
    }
    const fp = computeWorkspaceFingerprint(baseDir);
    const ts = nowIso();

    // 强制一致性判定：超时 / 非零退出码 / 存在失败用例时严禁伪造为 verified
    const numExit = exitCode === null || exitCode === undefined ? null : Number(exitCode);
    const numFailed = Math.max(0, Number(failedCount) || 0);
    let resolvedStatus = TEST_EVIDENCE_STATUSES.includes(status) ? status : null;
    if (timedOut || (typeof numExit === 'number' && numExit !== 0) || numFailed > 0) {
      resolvedStatus = 'failed';
    } else if (!resolvedStatus) {
      if (numExit === 0 && numFailed === 0) resolvedStatus = 'verified';
      else resolvedStatus = 'uncertain';
    }

    const evidenceId = `te_${Date.now().toString(36)}_${crypto.randomBytes(3).toString('hex')}`;
    return this.runInTransaction(() => {
      this.db
        .prepare(`
          INSERT INTO test_evidences (
            evidence_id, project_id, command, cwd, started_at, ended_at,
            exit_code, output_summary, framework, passed_count, failed_count,
            timed_out, status, head_commit, workspace_fingerprint, created_at
          ) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
        `)
        .run(
          evidenceId,
          projectId,
          String(command || ''),
          targetCwd,
          String(startedAt || ts),
          String(endedAt || ts),
          exitCode === null || exitCode === undefined ? null : Number(exitCode),
          String(outputSummary || '').slice(0, 4000),
          String(framework || 'unknown'),
          Math.max(0, Number(passedCount) || 0),
          Math.max(0, Number(failedCount) || 0),
          timedOut ? 1 : 0,
          resolvedStatus,
          fp.headCommit,
          fp.workspaceFingerprint,
          ts,
        );

      // 同步项目最新已知指纹
      this.db
        .prepare(`
          UPDATE projects
          SET last_branch = ?, last_head_commit = ?, last_workspace_fingerprint = ?, updated_at = ?
          WHERE project_id = ?
        `)
        .run(fp.branch, fp.headCommit, fp.workspaceFingerprint, ts, projectId);

      this._appendEvent(projectId, {
        eventType: 'test.recorded',
        fromState: proj.state,
        toState: proj.state,
        reason: `测试执行 (${resolvedStatus}): ${String(command || '').slice(0, 80)}`,
        actor: 'verifier',
        workspaceFingerprint: fp.workspaceFingerprint,
        detail: { evidenceId, exitCode, passedCount, failedCount, status: resolvedStatus },
      });

      return { ok: true, evidenceId, status: resolvedStatus, workspaceFingerprint: fp.workspaceFingerprint };
    });
  }

  listTestEvidences(projectId, { currentFingerprint = null } = {}) {
    const proj = this.getProject(projectId);
    if (!proj) return [];
    const curFp =
      currentFingerprint || computeWorkspaceFingerprint(proj.activeWorktree || proj.rootCwd).workspaceFingerprint;

    return this.db
      .prepare('SELECT * FROM test_evidences WHERE project_id = ? ORDER BY created_at DESC, rowid DESC')
      .all(projectId)
      .map((r) => ({
        evidenceId: r.evidence_id,
        projectId: r.project_id,
        command: r.command,
        cwd: r.cwd,
        startedAt: r.started_at,
        endedAt: r.ended_at,
        exitCode: r.exit_code,
        outputSummary: r.output_summary,
        framework: r.framework,
        passedCount: r.passed_count,
        failedCount: r.failed_count,
        timedOut: Boolean(r.timed_out),
        status: r.status,
        headCommit: r.head_commit,
        workspaceFingerprint: r.workspace_fingerprint,
        stale: r.workspace_fingerprint !== curFp,
        createdAt: r.created_at,
      }));
  }

  /**
   * 绑定审查结果到当前代码指纹（代码一变自动 stale: true）。
   */
  recordReviewBinding(projectId, {
    baseCommit = null,
    candidateArtifactHash = null,
    testEvidenceIds = [],
    reviewRound = 1,
    status = 'passed',
    blockingCount = 0,
    summary = '',
    receipt = null,
    reviewer = 'review-engine',
  }) {
    const proj = this.getProject(projectId);
    if (!proj) return { ok: false, code: 'PROJECT_NOT_FOUND', error: `项目不存在: ${projectId}` };

    const fp = computeWorkspaceFingerprint(proj.activeWorktree || proj.rootCwd);
    const reviewId = `rev_${Date.now().toString(36)}_${crypto.randomBytes(3).toString('hex')}`;
    const ts = nowIso();

    return this.runInTransaction(() => {
      this.db
        .prepare(`
          INSERT INTO review_bindings (
            review_id, project_id, base_commit, head_commit, workspace_fingerprint,
            candidate_artifact_hash, test_evidence_ids_json, review_round,
            status, blocking_count, summary, receipt_json, reviewer, created_at
          ) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
        `)
        .run(
          reviewId,
          projectId,
          baseCommit || fp.headCommit,
          fp.headCommit,
          fp.workspaceFingerprint,
          candidateArtifactHash || null,
          JSON.stringify(Array.isArray(testEvidenceIds) ? testEvidenceIds : []),
          Math.max(1, Number(reviewRound) || 1),
          status === 'passed' && Number(blockingCount) === 0 ? 'passed' : 'blocked',
          Math.max(0, Number(blockingCount) || 0),
          String(summary || ''),
          receipt ? JSON.stringify(receipt) : null,
          String(reviewer || 'review-engine'),
          ts,
        );

      this._appendEvent(projectId, {
        eventType: 'review.recorded',
        fromState: proj.state,
        toState: proj.state,
        reason: `审查完成 (${status}, blocking=${blockingCount})`,
        actor: reviewer,
        workspaceFingerprint: fp.workspaceFingerprint,
        detail: { reviewId, reviewRound, blockingCount },
      });

      return { ok: true, reviewId, workspaceFingerprint: fp.workspaceFingerprint };
    });
  }

  listReviewBindings(projectId, { currentFingerprint = null } = {}) {
    const proj = this.getProject(projectId);
    if (!proj) return [];
    const curFp =
      currentFingerprint || computeWorkspaceFingerprint(proj.activeWorktree || proj.rootCwd).workspaceFingerprint;

    return this.db
      .prepare('SELECT * FROM review_bindings WHERE project_id = ? ORDER BY created_at DESC, rowid DESC')
      .all(projectId)
      .map((r) => ({
        reviewId: r.review_id,
        projectId: r.project_id,
        baseCommit: r.base_commit,
        headCommit: r.head_commit,
        workspaceFingerprint: r.workspace_fingerprint,
        candidateArtifactHash: r.candidate_artifact_hash,
        testEvidenceIds: safeJsonParse(r.test_evidence_ids_json, []),
        reviewRound: r.review_round,
        status: r.status,
        blockingCount: r.blocking_count,
        summary: r.summary,
        receipt: safeJsonParse(r.receipt_json, null),
        reviewer: r.reviewer,
        stale: r.workspace_fingerprint !== curFp,
        createdAt: r.created_at,
      }));
  }

  /**
   * 恢复前检查：核对分支变化、外部修改、checkpoint 一致性；不一致自动推进至 NEEDS_RECONCILE。
   */
  checkPreResume(projectId, { hasUnknownSubtasks = false, checkpointExists = true } = {}) {
    const proj = this.getProject(projectId);
    if (!proj) return { ok: false, code: 'PROJECT_NOT_FOUND', error: `项目不存在: ${projectId}` };

    const cur = computeWorkspaceFingerprint(proj.activeWorktree || proj.rootCwd);
    const driftReasons = [];

    if (proj.lastBranch && cur.branch && proj.lastBranch !== cur.branch) {
      driftReasons.push(`分支已变化: ${proj.lastBranch} -> ${cur.branch}`);
    }
    if (proj.lastHeadCommit && cur.headCommit && proj.lastHeadCommit !== cur.headCommit) {
      driftReasons.push(`HEAD 提交已变化: ${proj.lastHeadCommit.slice(0, 8)} -> ${cur.headCommit.slice(0, 8)}`);
    }
    if (proj.lastWorkspaceFingerprint && proj.lastWorkspaceFingerprint !== cur.workspaceFingerprint) {
      driftReasons.push('工作区存在外部未同步修改（fingerprint 不一致）');
    }
    if (!checkpointExists) {
      driftReasons.push('原 checkpoint 对应的代码版本已失效');
    }
    if (hasUnknownSubtasks) {
      driftReasons.push('存在处于未知状态的子任务尚未对账');
    }

    if (driftReasons.length > 0) {
      this.transitionState(projectId, {
        toState: 'NEEDS_RECONCILE',
        reason: driftReasons.join('；'),
        actor: 'resume-guard',
        pendingAction: '需要主人确认外部变更后再继续执行',
      });
      return {
        ok: false,
        needsReconcile: true,
        driftReasons,
        currentFingerprint: cur.workspaceFingerprint,
        project: this.getProject(projectId),
      };
    }

    return {
      ok: true,
      needsReconcile: false,
      driftReasons: [],
      currentFingerprint: cur.workspaceFingerprint,
      project: proj,
    };
  }

  /**
   * 状态机流转（带交付硬门禁与事件审计）：
   * - READY_FOR_DELIVERY 要求当前指纹下存在有效 verified 测试证据 + 有效 passed 审查（除非主人显式豁免）
   * - COMPLETED 必须 ownerVerified === true，任何 AI 无权自判完成！
   */
  transitionState(projectId, {
    toState,
    reason = '',
    actor = 'system',
    ownerVerified = false,
    waiveEvidenceGate = false,
    completedSteps = null,
    totalSteps = null,
    blockerReason = undefined,
    pendingAction = undefined,
    checkpointRef = undefined,
  }) {
    if (!PROJECT_STATES.includes(toState)) {
      return { ok: false, code: 'INVALID_STATE', error: `非法项目状态: ${toState}` };
    }

    const projPre = this.getProject(projectId);
    if (!projPre) return { ok: false, code: 'PROJECT_NOT_FOUND', error: `项目不存在: ${projectId}` };
    const curFp = computeWorkspaceFingerprint(projPre.activeWorktree || projPre.rootCwd);
    const safeActor = !ownerVerified && String(actor).toLowerCase() === 'owner' ? 'agent' : String(actor || 'system');

    return this.runInTransaction(() => {
      const proj = this.getProject(projectId);
      if (!proj) return { ok: false, code: 'PROJECT_NOT_FOUND', error: `项目不存在: ${projectId}` };

      // 硬门禁 1：离开 NEEDS_RECONCILE 或从 COMPLETED 回退必须经主人确认
      if (proj.state === 'NEEDS_RECONCILE' && toState !== 'NEEDS_RECONCILE' && !ownerVerified) {
        return {
          ok: false,
          code: 'RECONCILE_CONFIRM_REQUIRED',
          error: '项目处于 NEEDS_RECONCILE，必须由主人确认外部变更后才能继续',
        };
      }
      if (proj.state === 'COMPLETED' && toState !== 'COMPLETED' && !ownerVerified) {
        return {
          ok: false,
          code: 'OWNER_CONFIRM_REQUIRED',
          error: '已完成的交付项目禁止非主人回退状态',
        };
      }

      // 硬门禁 2：COMPLETED 必须由已核实主人确认，且必须先经过 READY_FOR_DELIVERY（除非主人显式豁免）
      if (toState === 'COMPLETED') {
        if (!ownerVerified) {
          return {
            ok: false,
            code: 'OWNER_CONFIRM_REQUIRED',
            error: '任何 AI 无权自行将项目标为 COMPLETED，必须由主人点击确认交付',
          };
        }
        if (proj.state !== 'READY_FOR_DELIVERY' && !waiveEvidenceGate) {
          return {
            ok: false,
            code: 'MUST_BE_READY_FOR_DELIVERY',
            error: `不能从 ${proj.state} 直接跳关至 COMPLETED，请先通过 READY_FOR_DELIVERY 交付门禁`,
          };
        }
      }

      // 硬门禁 2：READY_FOR_DELIVERY 必须绑定当前指纹的有效测试与有效审查
      if (toState === 'READY_FOR_DELIVERY' && !(ownerVerified && waiveEvidenceGate)) {
        const evidences = this.listTestEvidences(projectId, { currentFingerprint: curFp.workspaceFingerprint });
        const reviews = this.listReviewBindings(projectId, { currentFingerprint: curFp.workspaceFingerprint });
        const hasFreshVerifiedTest = evidences.some((e) => !e.stale && e.status === 'verified');
        const hasFreshPassedReview = reviews.some((r) => !r.stale && r.status === 'passed' && r.blockingCount === 0);

        const missing = [];
        if (!hasFreshVerifiedTest) missing.push('缺少针对当前代码版本的已通过测试证据 (verified)');
        if (!hasFreshPassedReview) missing.push('缺少针对当前代码版本的有效通过审查 (non-stale passed)');
        if (missing.length > 0) {
          return {
            ok: false,
            code: 'DELIVERY_GATE_BLOCKED',
            error: `交付门禁拦截：${missing.join('；')}`,
            missing,
          };
        }
      }

      const ts = nowIso();
      this.db
        .prepare(`
          UPDATE projects
          SET state = ?,
              completed_steps = COALESCE(?, completed_steps),
              total_steps = COALESCE(?, total_steps),
              blocker_reason = ?,
              pending_action = ?,
              last_checkpoint_ref = COALESCE(?, last_checkpoint_ref),
              last_branch = ?,
              last_head_commit = ?,
              last_workspace_fingerprint = ?,
              updated_at = ?
          WHERE project_id = ?
        `)
        .run(
          toState,
          completedSteps === null || completedSteps === undefined ? null : Math.max(0, Number(completedSteps) || 0),
          totalSteps === null || totalSteps === undefined ? null : Math.max(0, Number(totalSteps) || 0),
          blockerReason === undefined ? (toState === 'BLOCKED' ? reason : null) : blockerReason,
          pendingAction === undefined ? proj.pendingAction : pendingAction,
          checkpointRef === undefined ? null : checkpointRef,
          curFp.branch,
          curFp.headCommit,
          curFp.workspaceFingerprint,
          ts,
          projectId,
        );

      this._appendEvent(projectId, {
        eventType: 'project.state_changed',
        fromState: proj.state,
        toState,
        reason,
        actor: safeActor,
        workspaceFingerprint: curFp.workspaceFingerprint,
      });

      return { ok: true, project: this.getProject(projectId) };
    });
  }

  /**
   * 生成结构化项目级交付报告（默认 persist=false 严格只读，绝不在 GET/SOUL_READONLY 下写盘）。
   */
  generateDeliveryReport(projectId, { persist = false } = {}) {
    const proj = this.getProject(projectId);
    if (!proj) return { ok: false, code: 'PROJECT_NOT_FOUND', error: `项目不存在: ${projectId}` };

    const curFp = computeWorkspaceFingerprint(proj.activeWorktree || proj.rootCwd);
    const evidences = this.listTestEvidences(projectId, { currentFingerprint: curFp.workspaceFingerprint });
    const reviews = this.listReviewBindings(projectId, { currentFingerprint: curFp.workspaceFingerprint });
    const freshTests = evidences.filter((e) => !e.stale);
    const freshReviews = reviews.filter((r) => !r.stale);

    const testSummary = {
      overallStatus: freshTests.some((e) => e.status === 'verified')
        ? 'verified'
        : freshTests.some((e) => e.status === 'failed')
          ? 'failed'
          : evidences.length === 0
            ? 'not_run'
            : 'stale',
      freshCount: freshTests.length,
      staleCount: evidences.length - freshTests.length,
      latest: evidences[0] || null,
    };

    const reviewSummary = {
      overallStatus: freshReviews.some((r) => r.status === 'passed' && r.blockingCount === 0)
        ? 'passed'
        : freshReviews.some((r) => r.status === 'blocked')
          ? 'blocked'
          : reviews.length === 0
            ? 'not_reviewed'
            : 'stale',
      freshCount: freshReviews.length,
      staleCount: reviews.length - freshReviews.length,
      latest: reviews[0] || null,
    };

    const canMarkCompleted = testSummary.overallStatus === 'verified' && reviewSummary.overallStatus === 'passed';
    const report = {
      generatedAt: nowIso(),
      projectId: proj.projectId,
      name: proj.name,
      goal: proj.goal,
      state: proj.state,
      progress: `${proj.completedSteps} / ${proj.totalSteps}`,
      branch: curFp.branch,
      headCommit: curFp.headCommit,
      workspaceFingerprint: curFp.workspaceFingerprint,
      modifiedFiles: curFp.changedFiles,
      rollbackPoint: proj.lastCheckpointRef || curFp.headCommit,
      testSummary,
      reviewSummary,
      knownIssues: proj.blockerReason ? [proj.blockerReason] : [],
      pendingAction: proj.pendingAction,
      actions: [
        { id: 'continue_fix', label: '继续修复', enabled: true },
        { id: 'create_pr', label: '生成 PR', enabled: Boolean(curFp.isGit && curFp.branch) },
        { id: 'mark_completed', label: '标记完成', enabled: canMarkCompleted },
      ],
    };

    if (persist && !this.readOnly) {
      this.db
        .prepare('UPDATE projects SET last_delivery_json = ?, updated_at = ? WHERE project_id = ?')
        .run(JSON.stringify(report), nowIso(), projectId);
    }

    return { ok: true, report };
  }
}
