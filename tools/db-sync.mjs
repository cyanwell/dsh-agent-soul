// db-sync —— 把 v4 会话帧灌进索引（② 的接线，真增量 + 跨进程单写者互斥）
// ============================================================================
// ★ 增量怎么做：v4 的 frames.jsonl 是只追加的，所以「读到第几行」就是最好的游标。
//   游标存在 index-cursors.json：{ [sessionId]: { lines: N, mtime, size } }
//   ★ 文件变短了（被截断/重建）→ 从头读，并把游标清零。
//   ★ 2026-12-02：
//     · 游标文件里另记 __db 与 __dbBirth；库是新建的或换了库 → 游标作废并立刻落盘；
//     · 全程受 src/db/meta-lock.mjs 跨进程单写者锁保护，避免与 echo-live 并发写库撞出 SQLITE_BUSY；
//     · 由 core 拉起时（AGENT_SOUL_PARENT）周期性检查父进程存活，防止孤儿进程锁库。
//
// 用法：
//   node tools/db-sync.mjs            # 全量（首次或重建）
//   node tools/db-sync.mjs --incr     # 增量（只读新行）
//   node tools/db-sync.mjs --limit=3  # 只处理前 3 个会话（调试）
// ============================================================================
import fs from 'node:fs'
import path from 'node:path'
import { openMetaStore, V4_NAMESPACE } from '../src/db/index.mjs'
import { loadConfig, ROOT as REPO_ROOT } from '../src/config.mjs'
import { resolveMetaDbPath } from '../src/db/meta-path.mjs'
import { withMetaWriteLock } from '../src/db/meta-lock.mjs'

const CFG = (() => {
  try { return loadConfig() } catch (e) { return { __error: String((e && e.message) || e) } }
})()

// ★ 配置读不出来时，若没有 core 显式指定的 AGENT_SOUL_META_DB + AGENT_SOUL_DATA，则不猜路径、以退出码 2 报错退出。
if (CFG.__error && !(process.env.AGENT_SOUL_META_DB && process.env.AGENT_SOUL_DATA)) {
  console.error('  配置读不出来：' + CFG.__error.slice(0, 200) + ' —— 不猜库的位置，先修好 config.json')
  process.exit(2)
}

const DATA_DIR = (() => {
  const d = (!CFG.__error && CFG.dataDir) || process.env.AGENT_SOUL_DATA || 'data'
  return path.isAbsolute(d) ? d : path.join(REPO_ROOT, d)
})()
const ROOT = DATA_DIR
const SESS = path.join(ROOT, 'sessions')

const MEM = (() => {
  try {
    const cfg = CFG.__error ? {} : CFG
    const m = cfg.memory || {}
    const db = resolveMetaDbPath({ ...cfg, dataDir: DATA_DIR })
    const cursors = (!process.env.AGENT_SOUL_META_DB && m.libraryDir)
      ? path.join(m.libraryDir, m.cursorsFile || 'index-cursors.json')
      : path.join(path.dirname(db), 'index-cursors.json')
    return { db, cursors }
  } catch (e) {}
  return { db: path.join(ROOT, 'meta.sqlite'), cursors: path.join(ROOT, 'index-cursors.json') }
})()
const DB = MEM.db
const CURSORS = MEM.cursors

const args = process.argv.slice(2)
const INCR = args.includes('--incr')
const LIMIT = Number((args.find((a) => a.startsWith('--limit=')) || '').split('=')[1]) || 0

fs.mkdirSync(path.dirname(DB), { recursive: true })

const PARENT = Number(process.env.AGENT_SOUL_PARENT || 0)
let parentCheckedAt = Date.now()
function parentGone () {
  if (!PARENT) return false
  const now = Date.now()
  if (now - parentCheckedAt < 2000) return false
  parentCheckedAt = now
  try { process.kill(PARENT, 0); return false } catch (e) { return !(e && e.code === 'EPERM') }
}

const isStoreLevelError = (e) => Boolean(e && typeof e.code === 'string' && (
  e.code === 'STORE_BUSY' || e.code === 'META_LOCK_BUSY' || e.code === 'READONLY' || e.code === 'STORE_CLOSED'
  || e.code === 'ERR_SQLITE_ERROR' || /^SQLITE_/.test(e.code) || /^E[A-Z]+$/.test(e.code)))

const sameDb = (a, b) => {
  const n = (p) => { const r = path.resolve(String(p)); return process.platform === 'win32' ? r.toLowerCase() : r }
  return n(a) === n(b)
}

// Publish only complete progress. A failed replacement may leave the old
// cursor, but must never leave an owned temporary file or a partial JSON.
function publishCursors(cursor) {
  fs.mkdirSync(path.dirname(CURSORS), { recursive:true })
  const tmp=CURSORS+'.tmp-'+process.pid+'-'+Date.now()
  const fd=fs.openSync(tmp,'wx')
  let open=true
  try {
    fs.writeFileSync(fd,JSON.stringify(cursor),'utf8')
    fs.fsyncSync(fd)
    fs.closeSync(fd)
    open=false
    fs.renameSync(tmp,CURSORS)
  } finally {
    if(open)try{fs.closeSync(fd)}catch{}
    try{fs.unlinkSync(tmp)}catch(e){if(e.code!=='ENOENT')throw e}
  }
}

const lockWaitMs = Number.isFinite(Number(process.env.AGENT_SOUL_META_LOCK_WAIT_MS))
  ? Math.max(0, Number(process.env.AGENT_SOUL_META_LOCK_WAIT_MS))
  : 15000

try {
  await withMetaWriteLock(DB, 'db-sync', async () => {
    const DB_EXISTED = Boolean(fs.statSync(DB,{throwIfNoEntry:false}))
    // A crash between creation and migration must not resurrect old offsets,
    // even if the filesystem reuses birth time when a file is recreated.
    if (!DB_EXISTED && fs.statSync(CURSORS,{throwIfNoEntry:false})) {
      publishCursors({__db:DB,__dbBirth:null})
      console.log('  游标作废（新库创建前），从头建')
    }
    const store = openMetaStore({ path: DB, mode: 'readwrite', cacheFrameStatements:true })
    let abortCode = 0
    let abortWhy = ''

    try {
      store.migrate()

      const source = {
        sourceId: 'v4-self',
        kind: 'v4-mirror',
        namespace: V4_NAMESPACE,
        authority: 'mirror',
        rawPath: SESS,
        pathKind: 'dir',
      }

      let cursors = {}
      try { cursors = JSON.parse(fs.readFileSync(CURSORS, 'utf8')) } catch (e) { cursors = {} }
      if (!cursors || typeof cursors !== 'object' || Array.isArray(cursors)) cursors = {}

      const dbBirth = (() => { try { const b = fs.statSync(DB).birthtimeMs; return b > 0 ? Math.round(b) : null } catch { return null } })()
      const birthMismatch = cursors.__dbBirth != null && dbBirth != null && cursors.__dbBirth !== dbBirth
      const identity = fs.statSync(DB,{bigint:true})
      const fileKey = String(identity.dev)+'/'+String(identity.ino)
      const replaced = cursors.__dbFileKey!=null && cursors.__dbFileKey!==fileKey
      const noRows = Object.keys(cursors).some(k=>!k.startsWith('__')) &&
        !store.db.prepare('SELECT 1 AS found FROM frame_index WHERE source_id=? LIMIT 1').get(source.sourceId)
      if (!DB_EXISTED || (cursors.__db && !sameDb(cursors.__db, DB)) || birthMismatch || replaced || noRows) {
        if (DB_EXISTED && Object.keys(cursors).length) {
          console.log('  游标作废（'+(noRows?'目标来源为空':birthMismatch||replaced?'数据库文件已替换':'数据库路径变化')+'），从头建')
        }
        cursors = {}
      }
      cursors.__db = DB
      cursors.__dbBirth = dbBirth

      cursors.__dbFileKey=fileKey
      const saveCursors = () => publishCursors(cursors)

      // ★ 游标作废后在入库前立刻落盘，防重建中途被杀后旧游标复活
      saveCursors()
      let cursorsSavedAt = Date.now()
      const maybeSaveCursors = () => {
        if (Date.now() - cursorsSavedAt >= 2000) {
          saveCursors()
          cursorsSavedAt = Date.now()
        }
      }

      if (!fs.existsSync(SESS)) {
        console.log((INCR ? '[增量] ' : '[全量] ') + '会话 0（还没有 ' + SESS + '）· 库已就绪 ' + DB)
        saveCursors()
        return
      }

      let ingested = 0, skipped = 0, failed = 0, touched = 0
      const dirs = fs.readdirSync(SESS, { withFileTypes: true }).filter((d) => d.isDirectory()).slice(0, LIMIT || undefined)

      sessions: for (const d of dirs) {
        if (parentGone()) { abortCode = 4; abortWhy = '父进程（core）已退出，停在这里（游标已保存，下次接着来）'; break }
        const f = path.join(SESS, d.name, 'frames.jsonl')
        if (!fs.existsSync(f)) continue
        const st = fs.statSync(f)
        const cur = cursors[d.name]
        if (INCR && cur && cur.mtime === st.mtimeMs && cur.size === st.size) continue
        const startLine = (INCR && cur && cur.lines >= 0 && st.size >= (cur.size || 0)) ? cur.lines : 0

        const text = fs.readFileSync(f, 'utf8')
        const lines = text.split('\n')
        const complete = lines.length - 1
        if (complete <= startLine) { cursors[d.name] = { lines: complete, mtime: st.mtimeMs, size: st.size }; continue }

        // An outer transaction amortizes WAL commits. ingestRecord keeps
        // its own per-row savepoint (including source/FTS and no-op undo).
        // Runtimes without an isTransaction flag keep single-row commits.
        const batchSize = typeof store.db.isTransaction === 'boolean' ? 128 : 1
        for (let first=startLine;first<complete;first+=batchSize) {
          if (parentGone()) {
            cursors[d.name]={lines:first,mtime:0,size:st.size}
            abortCode=4
            abortWhy='父进程已退出，保留已提交的进度'
            break sessions
          }
          const stop=Math.min(complete,first+batchSize)
          let staged=0
          try {
            if (batchSize>1) store.db.exec('BEGIN IMMEDIATE')
            for (let i=first;i<stop;i++) {
              if (!lines[i]) continue
              let rec
              try{rec=JSON.parse(lines[i])}catch{failed++;continue}
              if(!rec || typeof rec.seq!=='number'){failed++;continue}
              if(rec.type==='session') continue
              const text=typeof rec.text==='string'?rec.text:''
              if (!text){skipped++;continue}
              try {
                const result=store.ingest({
                  source,
                  session:{sessionId:d.name,containerId:null},
                  frame:{seq:rec.seq,frameOrdinal:i,rawPath:f,text,
                    type:String(rec.type||'unknown').slice(0,64),
                    eventAt:rec.t?new Date(rec.t).toISOString():null},
                })
                if(result?.skipped)skipped++
                else staged++
              } catch(e) {
                if (isStoreLevelError(e) || (batchSize>1 && !store.db.isTransaction))throw e
                failed++
                if(failed<=3)console.log('  失败 '+String(e?.code||e?.name||'unknown').slice(0,64))
              }
            }
            if(batchSize>1)store.db.exec('COMMIT')
          } catch(e) {
            if (batchSize>1 && store.db.isTransaction)try{store.db.exec('ROLLBACK')}catch{}
            cursors[d.name]={lines:first,mtime:0,size:st.size}
            abortCode=3
            abortWhy='写库出错（'+String(e?.code||e?.name||'unknown').slice(0,64)+'），下次从未提交的批次重新读取'
            break sessions
          }
          ingested+=staged
          if(stop<complete){
            cursors[d.name]={lines:stop,mtime:0,size:st.size}
            maybeSaveCursors()
          }
        }
        cursors[d.name] = { lines: complete, mtime: st.mtimeMs, size: st.size }
        touched++
        maybeSaveCursors()
      }

      saveCursors()

      console.log((INCR ? '[增量] ' : '[全量] ') + '会话 ' + dirs.length + ' · 有变化 ' + touched +
        ' · 入库 ' + ingested + ' · 跳过 ' + skipped + ' · 失败 ' + failed +
        ' · 库 ' + Math.round(fs.statSync(DB).size / 1024 / 1024) + 'MB')
    } finally {
      try { store.close() } catch {}
    }

    if (abortCode) {
      console.error('  中止：' + abortWhy)
      process.exitCode = abortCode
    }
  }, { waitMs: lockWaitMs })
} catch (e) {
  if (e && e.code === 'META_LOCK_BUSY') {
    console.error('  中止：库忙（META_LOCK_BUSY：' + String(e.message || e).slice(0, 200) + '），下一轮接着来')
    process.exit(3)
  }
  console.error('  写库失败：' + String((e && e.message) || e).slice(0, 300))
  process.exit(1)
}
