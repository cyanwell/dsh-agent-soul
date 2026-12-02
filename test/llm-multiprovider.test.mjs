import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';

import {
  LlmClient,
  DEFAULT_BASE,
  normalizeProtocol,
  normalizeBaseUrl,
  toAnthropicMessages,
  toGeminiRequest,
  toOpenAIMessages,
} from '../src/llm/client.mjs';
import { PROVIDER_PRESETS, resolveProviderPreset, resolveStaticModelInfo } from '../src/llm/providers.mjs';
import { createAurabotLlm } from '../src/aurabot/adapter/llm-adapter.mjs';
import { loadManagedConfig } from '../src/config.mjs';

test('normalizeProtocol and normalizeBaseUrl support openai / anthropic / gemini', () => {
  assert.equal(normalizeProtocol(''), 'openai');
  assert.equal(normalizeProtocol('anthropic'), 'anthropic');
  assert.equal(normalizeProtocol('gemini'), 'gemini');
  assert.equal(normalizeProtocol('google-gemini'), 'gemini');
  assert.throws(() => normalizeProtocol('unknown-proto'), /未知协议/);

  assert.equal(normalizeBaseUrl('', 'openai'), DEFAULT_BASE.openai);
  assert.equal(normalizeBaseUrl('', 'anthropic'), DEFAULT_BASE.anthropic);
  assert.equal(normalizeBaseUrl('', 'gemini'), DEFAULT_BASE.gemini);
  assert.equal(normalizeBaseUrl('https://generativelanguage.googleapis.com/v1beta/models/gemini-2.5-flash:streamGenerateContent', 'gemini'), 'https://generativelanguage.googleapis.com/v1beta');
  assert.equal(normalizeBaseUrl('', 'openai', 'openrouter'), 'https://openrouter.ai/api/v1');
});

test('multimodal conversion preserves text + base64 images across openai / anthropic / gemini', () => {
  const msgs = [
    { role: 'system', content: 'sys rule' },
    {
      role: 'user',
      content: [
        { type: 'text', text: 'look at this' },
        { type: 'image', data: 'QUJDRA==', mediaType: 'image/png' },
      ],
    },
  ];
  const oai = toOpenAIMessages(msgs);
  assert.equal(oai[1].content[1].type, 'image_url');
  assert.match(oai[1].content[1].image_url.url, /^data:image\/png;base64,QUJDRA==$/);

  const ant = toAnthropicMessages(msgs);
  assert.equal(ant.system, 'sys rule');
  assert.equal(ant.messages[0].content[1].type, 'image');
  assert.equal(ant.messages[0].content[1].source.data, 'QUJDRA==');

  const gem = toGeminiRequest(msgs, [{ function: { name: 'ping', description: 'p', parameters: { type: 'object', properties: {} } } }]);
  assert.equal(gem.systemInstruction.parts[0].text, 'sys rule');
  assert.equal(gem.contents[0].parts[1].inlineData.data, 'QUJDRA==');
  assert.equal(gem.tools[0].functionDeclarations[0].name, 'ping');
});

test('LlmClient multi-provider profiles resolve endpoints, headers, listProviders, listModels and resolveModelInfo', async () => {
  const cli = new LlmClient({
    provider: 'deepseek-official',
    protocol: 'openai',
    apiKey: 'sk-ds-test',
    model: 'deepseek-chat',
    providers: {
      gemini: {
        protocol: 'gemini',
        apiKey: 'AIzaTestKey123456',
        model: 'gemini-2.5-flash',
      },
      anthropic: {
        protocol: 'anthropic',
        apiKey: 'sk-ant-test',
        model: 'claude-sonnet-4-5',
      },
    },
  });

  const providers = cli.listProviders();
  assert.ok(providers.length >= PROVIDER_PRESETS.length);
  const gemProv = providers.find((p) => p.id === 'gemini');
  assert.equal(gemProv.configured, true);
  assert.equal(cli.endpoint(cli.resolveProfile({ provider: 'gemini', model: 'gemini-2.5-pro' })),
    'https://generativelanguage.googleapis.com/v1beta/models/gemini-2.5-pro:streamGenerateContent?alt=sse');
  assert.equal(cli.headers(cli.resolveProfile({ provider: 'gemini' }))['x-goog-api-key'], 'AIzaTestKey123456');

  const antInfo = cli.resolveModelInfo('anthropic', 'claude-sonnet-4-5');
  assert.ok(antInfo.inputModalities.includes('image'));
  assert.ok(antInfo.reasoning.efforts.includes('high'));
  assert.ok(resolveProviderPreset('google').id === 'gemini');
  assert.equal(resolveStaticModelInfo('deepseek-official', 'deepseek-chat').reasoning, null);

  // Aurabot llm adapter forwards provider/model
  const abLlm = createAurabotLlm(cli);
  assert.equal(abLlm.ready('gemini'), true);
  assert.ok((await abLlm.listModels('gemini')).some((m) => m.model === 'gemini-2.5-flash'));
});

test('loadManagedConfig rejects keys inside llm.providers', () => {
  const home = fs.mkdtempSync(path.join(os.tmpdir(), 'as-managed-llm-'));
  const cfgPath = path.join(home, 'config.json');
  fs.writeFileSync(cfgPath, JSON.stringify({
    dataDir: 'data',
    workspace: 'ws',
    llm: {
      providers: {
        openai: { protocol: 'openai', apiKey: 'sk-test-forbidden' },
      },
    },
  }), 'utf8');
  try {
    assert.throws(() => loadManagedConfig(cfgPath, { home }), /forbids LLM provider key/i);
  } finally {
    fs.rmSync(home, { recursive: true, force: true });
  }
});
