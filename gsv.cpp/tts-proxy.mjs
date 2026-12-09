import http from 'node:http'
import fs from 'node:fs'
import net from 'node:net'
import { spawn } from 'node:child_process'
import { fileURLToPath } from 'node:url'
import { dirname, join } from 'node:path'
import { createHash } from 'node:crypto'

const HERE = dirname(fs.realpathSync(fileURLToPath(import.meta.url)))
const GSV_ROOT = fs.existsSync(join(HERE, 'runtime')) ? HERE : dirname(HERE)
const REF_ROOT = join(GSV_ROOT, 'references')
const GSV_EXE = join(GSV_ROOT, 'runtime', 'gsv', 'gsv_server.exe')
const SIDE_PY = join(GSV_ROOT, 'runtime', 'python', 'python.exe')
const SIDE_JS = join(GSV_ROOT, 'runtime', 'frontend', 'text_sidecar.py')
const GSV_WEIGHTS = 'v5turbo'
const REQUEST_MS = 110_000
const VOICE_LANG = 'zh'

const options = new Map()
const argv = process.argv.slice(2)
const stopOnly = argv[0] === '--stop'
if (stopOnly) argv.shift()
for (let i = 0; i < argv.length; i += 2) {
  const key = argv[i]
  const value = argv[i + 1]
  if (!['--port', '--gsv-port', '--side-port', '--gsv-idle'].includes(key) || !/^\d+(?:\.\d+)?$/.test(value ?? '') || options.has(key)) {
    throw new Error(`Invalid option: ${key}`)
  }
  options.set(key, Number(value))
}
function port(key, fallback) {
  const value = options.get(key) ?? fallback
  if (!Number.isInteger(value) || value < 1 || value > 65535) throw new Error(`Invalid ${key}: ${value}`)
  return value
}
const PORT = port('--port', 8767)
const GSV_PORT = port('--gsv-port', 9883)
const SIDE_PORT = port('--side-port', 9882)
if (new Set([PORT, GSV_PORT, SIDE_PORT]).size !== 3) throw new Error('Ports must be distinct')
const GSV_IDLE_MIN = options.get('--gsv-idle') ?? 60
const controlId = createHash('sha256').update(`${HERE.toLowerCase()}\0${PORT}`).digest('hex')
const controlPipe = String.raw`\\.\pipe\v4soul-${controlId}`

const sleep = (ms) => new Promise((r) => setTimeout(r, ms))
const say = (m) => console.log(new Date().toISOString().slice(11, 19) + ' ' + m)

function portOpen(port, ms = 700) {
  return new Promise((res) => {
    const s = net.connect({ host: '127.0.0.1', port })
    const done = (v) => { try { s.destroy() } catch {} res(v) }
    s.setTimeout(ms)
    s.once('connect', () => done(true))
    s.once('timeout', () => done(false))
    s.once('error', () => done(false))
  })
}

// Bundled age12 reference and sampling settings.
class VoiceError extends Error {}
const defaultVoiceId = () => 'age12'
const ref = join(REF_ROOT, 'age12', 'ref.wav')
function resolveVoice(wanted) {
  if (wanted && !['age12', 'loli12-gsv'].includes(wanted)) throw new VoiceError(`Unknown voice: ${wanted}`)
  if (!fs.existsSync(ref)) throw new VoiceError(`Missing reference audio: ${ref}`)
  return {
    id: wanted || defaultVoiceId(), ref,
    refText: '今天天气不错，下午要不要出去走走？',
    temperature: 0.85, top_k: 15, top_p: 0.85, steps: 8, seed: 1,
  }
}
function listVoices() {
  const hasRef = fs.existsSync(ref)
  return ['age12', 'loli12-gsv'].map(id => ({ id, desc: 'age12', needs: ['clone'], has_ref: hasRef }))
}

let gsvStarting = null
let gsvLastUse = 0
let active = 0
let stopping = null
let closing = false
const children = new Map()
const engineUrl = `http://127.0.0.1:${GSV_PORT}`
const sideUrl = `http://127.0.0.1:${SIDE_PORT}`

async function health(url) {
  try {
    const r = await fetch(url + '/health', { signal: AbortSignal.timeout(1200) })
    return r.ok ? await r.json() : null
  } catch { return null }
}

function launch(key, exe, args, cwd, env) {
  let out = 'ignore'
  try { out = fs.openSync(join(GSV_ROOT, `logs`, `keeper_${PORT}_${key}.log`), 'a') } catch {}
  try {
    const p = spawn(exe, args, { cwd, env, stdio: ['ignore', out, out], windowsHide: true, detached: true })
    children.set(key, p)
    p.once('error', e => say(`${key}: ${e.message}`))
    p.once('close', () => { if (children.get(key) === p) children.delete(key) })

  } finally { if (typeof out === 'number') fs.closeSync(out) }
}

async function waitReady(deadline, check) {
  while (Date.now() < deadline) {
    if (closing) throw new Error('Proxy is shutting down')
    if (!children.has('sidecar') || !children.has('gsv')) throw new Error('GSV child exited before readiness')
    const value = await check()
    if (value) return value
    await sleep(250)
  }
  throw new Error('GSV readiness timeout')
}

async function ensureGsv(deadline) {
  if (stopping) await stopping
  if (closing) throw new Error('Proxy is shutting down')
  if (gsvStarting) return gsvStarting
  gsvStarting = (async () => {
    const end = Math.min(deadline, Date.now() + 45_000)
    const [sideBusy, engineBusy] = await Promise.all([portOpen(SIDE_PORT), portOpen(GSV_PORT)])
    if (closing) throw new Error('Proxy is shutting down')
    if ((sideBusy && !children.has('sidecar')) || (engineBusy && !children.has('gsv'))) {
      throw new Error('Backend port already belongs to another process. Choose isolated --gsv-port and --side-port values.')
    }
    if (!children.has('sidecar')) {
      const fe = join(GSV_ROOT, 'runtime', 'models', 'frontend')
      launch('sidecar', SIDE_PY, [SIDE_JS, '--port', String(SIDE_PORT), '--parent-pid', String(process.pid)], dirname(SIDE_JS), {
        ...process.env, GSV_G2PW_MODEL: join(fe, 'g2pw'), GSV_BERT_DIR: join(fe, 'bert_tokenizer'), NLTK_DATA: join(fe, 'nltk_data'), GSV_FAST_LANGDETECT: join(fe, 'fast_langdetect'), OPENBLAS_NUM_THREADS: process.env.OPENBLAS_NUM_THREADS || '1'
      })
    }
    if (!children.has('gsv')) {
      launch('gsv', GSV_EXE, ['--models', join(GSV_ROOT, 'runtime', 'models'), '--device', 'vulkan', '--voice', GSV_WEIGHTS, '--port', String(GSV_PORT), '--sidecar', `127.0.0.1:${SIDE_PORT}`, '--allow-path', REF_ROOT, '--parent-pid', String(process.pid)], dirname(GSV_EXE), process.env)
    }
    await waitReady(end, async () => {
      const [s, g] = await Promise.all([health(sideUrl), health(engineUrl)])
      return s?.ready && g?.engine === 'ready' && g.sidecar && !g.reloading && g.voice === GSV_WEIGHTS
    })
    return true
  })().finally(() => { gsvStarting = null; gsvLastUse = Date.now() })
  return gsvStarting
}

async function sleepGsv(why) {
  if (active || gsvStarting) return false
  if (stopping) return stopping
  stopping = (async () => {
    for (const p of children.values()) { try { p.kill() } catch {} }
    const end = Date.now() + 5000
    while (children.size && Date.now() < end) await sleep(100)
    gsvLastUse = children.size ? Date.now() : 0
    say('GSV 回收：' + why + ' remaining=' + children.size)
    return children.size === 0
  })().finally(() => { stopping = null })
  return stopping
}
setInterval(() => {
  if (GSV_IDLE_MIN > 0 && gsvLastUse && Date.now() - gsvLastUse >= GSV_IDLE_MIN * 60_000) void sleepGsv('idle')
}, 30_000).unref()
// ── 合成 ─────────────────────────────────────────────────────────
/**
 * **质量优先于速度**（老大 2026-11-27 定的）：
 * 引擎没起来就等它起来，别立刻失败 —— aurabot 那边任何失败都会掉回 Windows 机械音。
 * 代价：冷态第一句要等引擎起来（实测 GSV 冷启约 6 秒），之后热路径 1 秒内。
 */
async function speak(text, voiceWanted) {
  // 点名的音色用不了（改名 / 文件被挪走）时退回默认音色，而不是让整句话失败 ——
  // aurabot 那边任何失败都会静默掉回 Windows 机械音，那比"声音换了一个人"更难发现。
  let v
  try {
    v = resolveVoice(voiceWanted)
  } catch (e) {
    const dflt = defaultVoiceId()
    if (!(e instanceof VoiceError) || !voiceWanted || voiceWanted === dflt) throw e
    console.log(`音色「${voiceWanted}」用不了（${e.message}），退回默认「${dflt}」`)
    v = resolveVoice(dflt)
  }
  const deadline = Date.now() + REQUEST_MS
  active++
  try {
  const up = await ensureGsv(deadline)
  if (!up) throw Object.assign(new Error('GSV 起不来'), { code: 'GSV_DOWN' })
  gsvLastUse = Date.now()

  const body = {
    text,
    text_lang: VOICE_LANG,
    ref_audio_path: v.ref,
    prompt_text: v.refText,
    prompt_lang: VOICE_LANG,
    media_type: 'wav',
    voice: GSV_WEIGHTS,
  }
  if (v.temperature !== undefined) body.temperature = v.temperature
  if (v.top_k !== undefined) body.top_k = v.top_k
  if (v.top_p !== undefined) body.top_p = v.top_p
  if (v.seed !== undefined) body.seed = Math.trunc(v.seed)
  if (v.steps !== undefined) body.sample_steps = Math.trunc(v.steps)
  if (v.speed !== undefined && v.speed !== 1) body.speed_factor = v.speed

  // 引擎刚起来时 snapshot 可能还没就绪（503 engine not ready）：等它，别把这一句推给机械音

  for (;;) {
    const r = await fetch(`http://127.0.0.1:${GSV_PORT}/tts`, {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify(body),
      signal: AbortSignal.timeout(Math.max(1, deadline - Date.now())),
    })
    if (r.ok) return { buf: Buffer.from(await r.arrayBuffer()), voice: v.id }
    const detail = (await r.text()).slice(0, 200)
    if (r.status === 503 && /not ready/i.test(detail) && Date.now() < deadline) {
      await sleep(800)
      continue
    }
    throw new Error(`GSV HTTP ${r.status} ${detail}`)
  }
  } finally { active--; gsvLastUse = Date.now() }
}

// ── HTTP 口 ─────────────────────────────────────────────────────
const server = http.createServer(async (req, res) => {
  const u = new URL(req.url, 'http://x')
  const send = (code, obj) => {
    res.writeHead(code, { 'Content-Type': 'application/json; charset=utf-8' })
    res.end(JSON.stringify(obj))
  }

  try {
    if (u.pathname === '/health') {
      // ★ 只探不拉：健康检查绝不能唤起任何引擎（这条是槽位隔离的底线）
      return send(200, {
        ok: true,
        gsv: children.has('gsv') && await portOpen(GSV_PORT),
        gsv_voice: children.has('gsv') ? (await health(engineUrl))?.voice ?? null : null,
        expected_voice: GSV_WEIGHTS, active, warming: !!gsvStarting,
        voice_default: defaultVoiceId(),
        gsv_idle_min: GSV_IDLE_MIN,
        port: PORT,
      })
    }
    if (u.pathname === '/gsv/wake') {
      const ok = await ensureGsv(Date.now() + 45_000)
      return send(ok ? 200 : 502, { ok, gsv: children.has('gsv') && await portOpen(GSV_PORT) })
    }
    if (u.pathname === '/gsv/sleep') {
      if (!(await sleepGsv('manual'))) return send(409, {ok:false, error:'busy'})
      return send(200, { ok: true, gsv: children.has('gsv') && await portOpen(GSV_PORT) })
    }
    if (u.pathname === '/voices') {
      return send(200, { voices: listVoices(), default: defaultVoiceId() })
    }
    if (u.pathname === '/tts' || u.pathname === '/') {
      const text = String(u.searchParams.get('text') || '').trim()
      const voice = String(u.searchParams.get('voice') || '').trim() || undefined
      if (!text) return send(400, { ok: false, error: '缺 text' })
      const { buf, voice: used } = await speak(text, voice)
      console.log(`${new Date().toISOString().slice(11, 19)} ${buf.length}B ${used} ${text.slice(0, 30)}`)
      res.writeHead(200, { 'Content-Type': 'audio/wav', 'Content-Length': buf.length, 'X-Voice': used })
      return res.end(buf)
    }
    send(404, { ok: false, error: 'not found' })
  } catch (e) {
    const code = e instanceof VoiceError ? 400 : 502
    if (!(e instanceof VoiceError)) console.error('合成失败：', e.message)
    else console.log('音色不对：', e.message)
    send(code, { ok: false, code: e instanceof VoiceError ? 'VOICE' : 'TTS_FAILED', error: String(e.message || e) })
  }
})

// The package-and-port-specific Windows pipe holds live ownership. Stop never
// reads a PID from disk or issues a process-wide name/port-based kill.
if (stopOnly) {
  const socket = net.createConnection(controlPipe)
  socket.setTimeout(8000, () => socket.destroy(new Error('Stop timed out')))
  let response = ''
  socket.setEncoding('utf8')
  socket.on('data', chunk => { response += chunk })
  socket.on('end', () => {
    if (response.trim() !== 'stopped') {
      console.error('Proxy did not acknowledge shutdown')
      process.exitCode = 1
    } else console.log(`Stopped v4Soul proxy on port ${PORT}`)
  })
  socket.on('error', error => {
    console.error(`Cannot stop package proxy on port ${PORT}: ${error.message}`)
    process.exitCode = 1
  })
} else {
  const control = net.createServer(socket => {
    socket.on('error', () => {})
    void shutdown().then(ok => socket.end(ok ? 'stopped\n' : 'shutdown failed\n'))
  })
  let shutdownTask
  function shutdown() {
    if (shutdownTask) return shutdownTask
    closing = true
    server.close()
    server.closeAllConnections()
    control.close()
    shutdownTask = (async () => {
      if (stopping) await stopping
      for (const child of children.values()) { try { child.kill() } catch {} }
      const until = Date.now() + 5000
      while (children.size && Date.now() < until) await sleep(50)
      if (children.size) {
        process.exitCode = 1
        for (const child of children.values()) child.unref()
      }
      return children.size === 0
    })()
    return shutdownTask
  }
  const fail = error => {
    console.error(error.message)
    process.exitCode = 1
    void shutdown()
  }
  process.on('SIGINT', () => void shutdown())
  process.on('SIGTERM', () => void shutdown())
  server.on('error', fail)
  control.on('error', fail)
  server.listen(PORT, '127.0.0.1', () => {
    control.listen(controlPipe, () => {
      console.log(`v4Soul TTS: http://127.0.0.1:${PORT}/tts?text={text}`)
      console.log(`Voice: ${defaultVoiceId()} (${GSV_WEIGHTS}). Child ports: ${GSV_PORT}/${SIDE_PORT}. Idle minutes: ${GSV_IDLE_MIN}.`)
    })
  })
}
