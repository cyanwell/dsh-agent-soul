import test from 'node:test';
import assert from 'node:assert/strict';
import http from 'node:http';
import { LlmClient, isKeylessProfile, defaultAuthStyleFor } from '../src/llm/client.mjs';
import { resolveProviderPreset } from '../src/llm/providers.mjs';

function startMockServer(handler) {
  return new Promise((resolve, reject) => {
    const srv = http.createServer(handler);
    srv.on('error', reject);
    srv.listen(0, '127.0.0.1', () => {
      const addr = srv.address();
      resolve({
        server: srv,
        url: `http://127.0.0.1:${addr.port}`,
        close: () => new Promise((r) => srv.close(() => r())),
      });
    });
  });
}

test('P0 Anthropic streaming: does not drop text/thinking/tool deltas when upstream omits content_block_start', async () => {
  const srv = await startMockServer((req, res) => {
    res.writeHead(200, { 'Content-Type': 'text/event-stream; charset=utf-8' });
    // 故意省略 content_block_start，直接发 content_block_delta
    res.write('event: message_start\ndata: {"type":"message_start","message":{"usage":{"input_tokens":12}}}\n\n');
    res.write('event: content_block_delta\ndata: {"type":"content_block_delta","index":0,"delta":{"type":"thinking_delta","thinking":"先想一步"}}\n\n');
    res.write('event: content_block_delta\ndata: {"type":"content_block_delta","index":1,"delta":{"type":"text_delta","text":"你好，"}}\n\n');
    res.write('event: content_block_delta\ndata: {"type":"content_block_delta","index":1,"delta":{"type":"text_delta","text":"世界！"}}\n\n');
    res.write('event: content_block_delta\ndata: {"type":"content_block_delta","index":2,"delta":{"type":"input_json_delta","id":"toolu_1","name":"lookup","partial_json":"{\\"q\\":\\"ok\\"}"}}\n\n');
    res.write('event: message_delta\ndata: {"type":"message_delta","usage":{"output_tokens":8}}\n\n');
    res.write('event: message_stop\ndata: {"type":"message_stop"}\n\n');
    res.end();
  });

  try {
    const cli = new LlmClient({
      protocol: 'anthropic',
      baseUrl: srv.url,
      apiKey: 'sk-ant-test',
      model: 'claude-sonnet-4-5',
      stream: true,
    });
    const deltas = [];
    const r = await cli.chat([{ role: 'user', content: 'hi' }], [], (d) => deltas.push(d));
    assert.equal(r.text, '你好，世界！');
    assert.equal(r.reasoning, '先想一步');
    assert.equal(r.toolCalls.length, 1);
    assert.equal(r.toolCalls[0].name, 'lookup');
    assert.deepEqual(r.toolCalls[0].args, { q: 'ok' });
    assert.equal(deltas.filter((d) => d.type === 'text').map((d) => d.delta).join(''), '你好，世界！');
    assert.equal(deltas.filter((d) => d.type === 'reasoning').map((d) => d.delta).join(''), '先想一步');
  } finally {
    await srv.close();
  }
});

test('P0 Anthropic streaming: initializes thinking content_block_start with initial thinking text', async () => {
  const srv = await startMockServer((req, res) => {
    res.writeHead(200, { 'Content-Type': 'text/event-stream; charset=utf-8' });
    res.write('event: content_block_start\ndata: {"type":"content_block_start","index":0,"content_block":{"type":"thinking","thinking":"初始思考"}}\n\n');
    res.write('event: content_block_delta\ndata: {"type":"content_block_delta","index":0,"delta":{"type":"thinking_delta","thinking":"+补充"}}\n\n');
    res.write('event: content_block_start\ndata: {"type":"content_block_start","index":1,"content_block":{"type":"text","text":"答："}}\n\n');
    res.write('event: content_block_delta\ndata: {"type":"content_block_delta","index":1,"delta":{"type":"text_delta","text":"完成"}}\n\n');
    res.write('event: message_stop\ndata: {"type":"message_stop"}\n\n');
    res.end();
  });

  try {
    const cli = new LlmClient({
      protocol: 'anthropic',
      baseUrl: srv.url,
      apiKey: 'sk-ant-test',
      model: 'claude-sonnet-4-5',
      stream: true,
    });
    const r = await cli.chat([{ role: 'user', content: 'hi' }]);
    assert.equal(r.reasoning, '初始思考+补充');
    assert.equal(r.text, '答：完成');
  } finally {
    await srv.close();
  }
});

test('P1 Anthropic authStyle defaults to x-api-key (no Authorization header) and supports bearer / both', async () => {
  const seenHeaders = [];
  const srv = await startMockServer((req, res) => {
    seenHeaders.push({ ...req.headers });
    res.writeHead(200, { 'Content-Type': 'application/json' });
    res.end(JSON.stringify({ content: [{ type: 'text', text: 'ok' }] }));
  });

  try {
    assert.equal(defaultAuthStyleFor('anthropic'), 'x-api-key');
    assert.equal(defaultAuthStyleFor('openai'), 'bearer');

    // 1. 默认：只发 x-api-key，不发 authorization
    const cliDefault = new LlmClient({ protocol: 'anthropic', baseUrl: srv.url, apiKey: 'test-key-default', model: 'claude-sonnet-4-5', stream: false });
    assert.equal(cliDefault.authStyle, 'x-api-key');
    await cliDefault.chat([{ role: 'user', content: 'test' }]);
    assert.equal(seenHeaders[0]['x-api-key'], 'test-key-default');
    assert.equal(seenHeaders[0]['authorization'], undefined, '默认不应同时发 Authorization 头');

    // 2. 显式 bearer：只发 authorization，不发 x-api-key
    const cliBearer = new LlmClient({ protocol: 'anthropic', baseUrl: srv.url, apiKey: 'test-key-bearer', authStyle: 'bearer', model: 'claude-sonnet-4-5', stream: false });
    await cliBearer.chat([{ role: 'user', content: 'test' }]);
    assert.equal(seenHeaders[1]['x-api-key'], undefined);
    assert.equal(seenHeaders[1]['authorization'], 'Bearer test-key-bearer');

    // 3. 显式 both：双头并存
    const cliBoth = new LlmClient({ protocol: 'anthropic', baseUrl: srv.url, apiKey: 'test-key-both', authStyle: 'both', model: 'claude-sonnet-4-5', stream: false });
    await cliBoth.chat([{ role: 'user', content: 'test' }]);
    assert.equal(seenHeaders[2]['x-api-key'], 'test-key-both');
    assert.equal(seenHeaders[2]['authorization'], 'Bearer test-key-both');
  } finally {
    await srv.close();
  }
});

test('PR #37 M7A local keyless endpoints: Ollama / LM Studio / vLLM / localhost work without API key; remote endpoints still require key', async () => {
  // 预设存在
  assert.ok(resolveProviderPreset('ollama'));
  assert.ok(resolveProviderPreset('lmstudio'));
  assert.ok(resolveProviderPreset('lm-studio'));
  assert.ok(resolveProviderPreset('vllm'));

  // isKeylessProfile 判据
  assert.equal(isKeylessProfile({ id: 'ollama', baseUrl: 'http://127.0.0.1:11434/v1', protocol: 'openai' }), true);
  assert.equal(isKeylessProfile({ id: 'lmstudio', baseUrl: 'http://127.0.0.1:1234/v1', protocol: 'openai' }), true);
  assert.equal(isKeylessProfile({ id: 'vllm', baseUrl: 'http://localhost:8000/v1', protocol: 'openai' }), true);
  assert.equal(isKeylessProfile({ id: 'custom-local', baseUrl: 'http://localhost:9999/v1', protocol: 'openai' }), true);
  assert.equal(isKeylessProfile({ id: 'ollama', baseUrl: 'http://192.168.1.20:11434/v1', protocol: 'openai' }), true);
  // 远端地址绝不判为免 key
  assert.equal(isKeylessProfile({ id: 'lmstudio', baseUrl: 'https://api.openai.com/v1', protocol: 'openai' }), false);
  assert.equal(isKeylessProfile({ id: 'anthropic', baseUrl: 'https://api.anthropic.com', protocol: 'anthropic' }), false);

  // 实测：无 apiKey 调本地 mock server（OpenAI 协议，模拟 Ollama / LM Studio）
  const srv = await startMockServer((req, res) => {
    res.writeHead(200, { 'Content-Type': 'application/json' });
    res.end(JSON.stringify({
      choices: [{ message: { role: 'assistant', content: '本地模型响应成功' } }],
      usage: { prompt_tokens: 5, completion_tokens: 4, total_tokens: 9 },
    }));
  });

  try {
    const localCli = new LlmClient({
      provider: 'lmstudio',
      protocol: 'openai',
      baseUrl: srv.url + '/v1',
      apiKey: '',
      model: 'qwen2.5-7b-instruct',
      stream: false,
    });
    assert.equal(localCli.ready(), true, '本地端点无 key 也应 ready() === true');
    assert.equal(localCli.ready('lmstudio'), true);
    assert.ok(localCli.stats().configuredProviders.includes('lmstudio'));
    const r = await localCli.chat([{ role: 'user', content: '你好' }]);
    assert.equal(r.text, '本地模型响应成功');

    // 远端无 key 应 ready() === false 且 chat() 拒绝
    const remoteCli = new LlmClient({
      provider: 'openai',
      protocol: 'openai',
      baseUrl: 'https://api.openai.com/v1',
      apiKey: '',
      model: 'gpt-4.1-mini',
      stream: false,
    });
    assert.equal(remoteCli.ready(), false);
    await assert.rejects(() => remoteCli.chat([{ role: 'user', content: 'hi' }]), /缺 baseUrl 或 apiKey/);
  } finally {
    await srv.close();
  }
});
