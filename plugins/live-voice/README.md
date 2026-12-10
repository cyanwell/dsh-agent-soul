# 实时语音插件（live-voice）

AgentSoul v4 / HPA 一等原生插件：把「说话」变成一条可用的语音链路。

```
浏览器采集 → 前端 VAD 断句 → POST WAV → 服务端 ASR → 文本
                                                  ↓
                                    宿主回合（由前端自行投递）
                                                  ↓
                         分句 → POST /tts 逐句合成 → 边收边播
```

## 它负责什么，不负责什么

**负责**：音频采集、静音断句、WAV 编码、ASR 调用、文本分句、TTS 合成、前端播放调度。

**不负责**：不替你起对话回合。转写出来的文本要不要送进模型、送给哪个会话，
由前端按宿主自己的回合接口决定。所以本插件装在任何兼容 HPA 的宿主上都能跑，
装不上也只是路由没挂，不会拖垮宿主。

## 能力清单

| 类型 | 内容 |
| --- | --- |
| HTTP | `/api/p/live-voice/*`（标准命名空间）+ `/api/live-voice/*`（薄壳别名） |
| MCP | `live_voice_status`、`live_voice_transcribe`、`live_voice_segments`、`live_voice_speak` |
| 服务 | `liveVoice`（供宿主或其他插件消费） |
| UI | `/api/p/live-voice/ui` 调试面板（导航名「实时语音」） |

### 路由

| 方法 | 路径 | 说明 |
| --- | --- | --- |
| GET | `/status` | ASR/TTS 就绪状态、引擎探测延迟、VAD 参数 |
| POST | `/asr` | 收 16k/16bit/mono WAV，返回 `{ text, seconds, elapsedMs }` |
| POST | `/tts` | 收 `{ text }`，返回音频二进制（单句） |
| POST | `/tts/segments` | 收 `{ text }`，返回分句后的 `[{ text, gapMs }]` |
| GET | `/ui` | 内置调试面板 |
| GET | `/ui/<file>` | 面板同源静态资源（app.js 等），仅限 ui 目录内 |

## 配置

**零个人硬编码**。所有可变项按「默认值 → 环境变量 → `<pluginDataDir>/config.json`」三级覆盖。

```json
{
  "asr": {
    "provider": "deepseek",
    "endpoint": "",
    "apiKeyEnv": "DEEPSEEK_API_KEY",
    "model": "",
    "timeoutMs": 30000
  },
  "tts": {
    "provider": "local-gsv",
    "endpoint": "http://127.0.0.1:18767",
    "voice": "neutral",
    "speed": 1.0,
    "maxCharsPerSentence": 60,
    "sentenceGapMs": 120
  },
  "client": {
    "vadThreshold": 0.009,
    "silenceMs": 900,
    "minSpeechMs": 250,
    "maxSpeechMs": 30000
  }
}
```

凭据只从环境变量读（`config.asr.apiKeyEnv` 指定，未指定则按 provider 惯例变量名依次尝试），
**不读任何个人文件**。需要文件凭据时由部署方自行 export 到环境变量。

### ASR provider

- `deepseek` —— `POST multipart` 到 `/v1/tools/asr`，返回 `{ text }`
- `openai-compatible` —— `POST multipart` 到 `/v1/audio/transcriptions`
- `none` —— 关闭（`/status` 会如实报 not ready）

### TTS provider

- `local-gsv` —— 本机 gsv.cpp 服务，`POST { text, voice, speed, lang }` 返回音频二进制
- `http` —— 任意兼容 HTTP TTS 端点，协议同上
- `none` —— 关闭

## 前端 VAD 是怎么断句的

1. `getUserMedia` 拿单声道流，接 `ScriptProcessor(4096)`；
2. 每块算 RMS，画电平表，同时累积语音/静音时长；
3. `rms >= vadThreshold` 记语音，否则记静音；
4. 满足「语音够长 + 静音够久」或「达到最长时长」就截句；
5. 重采样到 16k、编码成 16bit PCM WAV，POST 给 `/asr`。

阈值和时长全部走 `/status` 下发的 `client` 配置，前端不写死。

## 为什么分句播报

长文本一次性合成，首字延迟会很难看。这里先按标点切句，
逐句请求 `/tts`、逐句播放，做到「第一句已经在响，后面的还在合成」。
最后一句不带句间停顿，避免尾巴拖沓。

## 文件

```
plugins/live-voice/
  plugin.json          清单（id / version / capabilities / ui）
  index.mjs            activate：注册路由、MCP 工具、共享服务、启动自检
  lib/config.mjs       三级配置合并、凭据与端点解析
  lib/asr.mjs          ASR 调用（超时/超大/空转写重试都有明确错误码）
  lib/tts.mjs          分句策略 + TTS 合成 + 健康探测
  lib/http.mjs         HTTP 路由与静态资源（含路径越界防护）
  ui/live-voice.html   面板结构
  ui/app.js            面板逻辑（采集、VAD、播放调度）
```

## 已知边界

- 浏览器需要 `getUserMedia` 权限；非 HTTPS 或非 localhost 环境浏览器会拒绝。
- `ScriptProcessorNode` 已废弃但兼容性最好；后续可换 `AudioWorklet`。
- ASR/TTS 的凭据、音色、端点全部由部署方配置，插件不提供默认可用凭据。
- 未做流式 ASR（边说边出字），当前是「一句一请求」。
