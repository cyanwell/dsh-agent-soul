import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import http from 'node:http';

import {
  parseAvatarHitAreasPayload,
  listAvatars,
  handleAvatarsApi,
} from '../src/web/avatars.mjs';

function makeTempDir(prefix) {
  return fs.mkdtempSync(path.join(os.tmpdir(), prefix));
}

function writeJson(filePath, obj) {
  fs.mkdirSync(path.dirname(filePath), { recursive: true });
  fs.writeFileSync(filePath, JSON.stringify(obj, null, 2), 'utf8');
}

// 1x1 transparent PNG
const TINY_PNG = Buffer.from(
  'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNkYAAAAAYAAjCB0C8AAAAASUVORK5CYII=',
  'base64',
);

test('1. manifest hitAreas polygon/rect/priority/zoneKind sanitization and clamping', () => {
  const longText = 'X'.repeat(100);
  const res = parseAvatarHitAreasPayload({
    hitAreas: [
      {
        // id omitted -> generated from name, polygon clamped to [0, 1], priority clamped to 100
        name: '  Left Butterfly Hairpin\x00\x07  ',
        priority: 999,
        polygon: [
          [-0.25, 0.1],
          [1.4, -0.05],
          [0.5, 1.8],
        ],
        actionCue: `  hairpin_sparkle_${longText}  `,
      },
      {
        // reversed rect normalized so x0 < x1 && y0 < y1, negative priority clamped to -100
        id: `  HitAreaCheek_${longText}  `,
        name: 'Right Cheek',
        priority: -500,
        rect: [1.3, 0.8, -0.2, 0.2],
      },
      {
        // explicit uppercase zoneKind normalized
        id: 'custom_tag',
        name: 'Tag',
        zoneKind: 'SKIRT',
        priority: 12.6,
        rect: [0.1, 0.6, 0.9, 0.95],
      },
      {
        // inferred zoneKinds: head, body, custom
        id: 'HitAreaHead',
        name: 'Head',
      },
      {
        id: 'HitAreaTorso',
        name: 'Torso',
      },
      {
        id: 'SpecialCharm',
        name: 'Charm',
      },
      {
        // duplicate id ignored
        id: 'HitAreaHead',
        name: 'Duplicate Head',
        priority: 50,
      },
    ],
    ceremonyCues: {
      enterFocus: `  enter_focus_ritual_${longText}  `,
      leaveFocus: '  leave_focus_ritual\n\r  ',
    },
  });

  assert.equal(res.hitAreas.length, 6);

  const hairpin = res.hitAreas[0];
  assert.equal(hairpin.id, 'left-butterfly-hairpin');
  assert.equal(hairpin.name, 'Left Butterfly Hairpin');
  assert.equal(hairpin.zoneKind, 'hairpin');
  assert.equal(hairpin.priority, 100);
  assert.deepEqual(hairpin.polygon, [
    [0, 0.1],
    [1, 0],
    [0.5, 1],
  ]);
  assert.equal(hairpin.rect, undefined);
  assert.equal(hairpin.actionCue.length, 64);
  assert.ok(hairpin.actionCue.startsWith('hairpin_sparkle_'));

  const cheek = res.hitAreas[1];
  assert.equal(cheek.id.length, 64);
  assert.equal(cheek.zoneKind, 'face');
  assert.equal(cheek.priority, -100);
  assert.deepEqual(cheek.rect, [0, 0.2, 1, 0.8]);
  assert.equal(cheek.polygon, undefined);

  const skirt = res.hitAreas[2];
  assert.equal(skirt.zoneKind, 'skirt');
  assert.equal(skirt.priority, 13);

  assert.equal(res.hitAreas[3].zoneKind, 'head');
  assert.equal(res.hitAreas[3].priority, undefined);
  assert.equal(res.hitAreas[4].zoneKind, 'body');
  assert.equal(res.hitAreas[5].zoneKind, 'custom');

  assert.ok(res.ceremonyCues);
  assert.equal(res.ceremonyCues.enterFocus.length, 64);
  assert.ok(res.ceremonyCues.enterFocus.startsWith('enter_focus_ritual_'));
  assert.equal(res.ceremonyCues.leaveFocus, 'leave_focus_ritual');
});

test('2. sibling hit_areas.json loading and Cubism *.model3.json HitAreas + CeremonyCues parsing', () => {
  // Pure model3.json parsing with HitAreaPolygons + CeremonyCues
  const model3Parsed = parseAvatarHitAreasPayload(null, {
    Version: 3,
    HitAreas: [
      { Target: 'Parameter', Id: 'HitAreaHead', Name: 'Head' },
      { Target: 'Parameter', Id: 'HitAreaButterfly', Name: 'Butterfly Pin' },
      { Target: 'Parameter', Id: 'HitAreaBody', Name: 'Body' },
      { Target: 'Parameter', Id: 'HitAreaTail', Name: 'Tail' },
    ],
    HitAreaPolygons: {
      HitAreaHead: [
        [0.3, 0.08],
        [0.7, 0.08],
        [0.72, 0.34],
        [0.28, 0.34],
      ],
      HitAreaButterfly: {
        polygon: [
          [0.25, 0.12],
          [0.42, 0.12],
          [0.36, 0.24],
        ],
        priority: 25,
        actionCue: 'butterfly_flutter',
      },
    },
    CeremonyCues: {
      EnterFocus: 'switch_to_focus_ceremony',
      LeaveFocus: 'switch_to_companion_ceremony',
    },
  });

  assert.equal(model3Parsed.hitAreas.length, 4);
  assert.equal(model3Parsed.hitAreas[0].zoneKind, 'head');
  assert.equal(model3Parsed.hitAreas[0].polygon.length, 4);
  assert.equal(model3Parsed.hitAreas[1].zoneKind, 'hairpin');
  assert.equal(model3Parsed.hitAreas[1].priority, 25);
  assert.equal(model3Parsed.hitAreas[1].actionCue, 'butterfly_flutter');
  assert.equal(model3Parsed.hitAreas[2].zoneKind, 'body');
  assert.equal(model3Parsed.hitAreas[2].polygon, undefined);
  assert.equal(model3Parsed.hitAreas[3].zoneKind, 'skirt');
  assert.deepEqual(model3Parsed.ceremonyCues, {
    enterFocus: 'switch_to_focus_ceremony',
    leaveFocus: 'switch_to_companion_ceremony',
  });

  // Filesystem source priority: manifest.hitAreas > hit_areas.json > model3.json
  const tmpDataDir = makeTempDir('agentsoul-avatars-src-');
  try {
    // Avatar A: sibling hit_areas.json overrides model3.json HitAreas
    const dirA = path.join(tmpDataDir, 'avatars', 'sib-avatar');
    fs.mkdirSync(dirA, { recursive: true });
    fs.writeFileSync(path.join(dirA, 'base.png'), TINY_PNG);
    writeJson(path.join(dirA, 'manifest.json'), {
      id: 'sib-avatar',
      name: 'Sibling Avatar',
      preview: 'base.png',
      layers: { base: 'base.png' },
      model3: 'rig.model3.json',
    });
    writeJson(path.join(dirA, 'hit_areas.json'), {
      hitAreas: [
        {
          id: 'sibling_face',
          name: 'Cheek',
          priority: 15,
          rect: [0.35, 0.22, 0.65, 0.36],
        },
      ],
      ceremonyCues: {
        enterFocus: 'sibling_enter',
      },
    });
    writeJson(path.join(dirA, 'rig.model3.json'), {
      Version: 3,
      HitAreas: [{ Id: 'HitAreaBody', Name: 'Body' }],
      CeremonyCues: {
        EnterFocus: 'model3_enter',
        LeaveFocus: 'model3_leave',
      },
    });

    // Avatar B: model3.json fallback when neither manifest.hitAreas nor hit_areas.json exists
    const dirB = path.join(tmpDataDir, 'avatars', 'cubism-avatar');
    fs.mkdirSync(dirB, { recursive: true });
    fs.writeFileSync(path.join(dirB, 'base.png'), TINY_PNG);
    writeJson(path.join(dirB, 'manifest.json'), {
      id: 'cubism-avatar',
      name: 'Cubism Rig',
      preview: 'base.png',
      layers: { base: 'base.png' },
      model3: 'character.model3.json',
    });
    writeJson(path.join(dirB, 'character.model3.json'), {
      Version: 3,
      HitAreas: [
        { Id: 'HitAreaHead', Name: 'Head' },
        { Id: 'HitAreaHairpin', Name: 'Hairpin' },
      ],
      CeremonyCues: {
        EnterFocus: 'custom_focus_in',
        LeaveFocus: 'custom_focus_out',
      },
    });

    // Avatar C: manifest.hitAreas takes highest priority over sibling hit_areas.json
    const dirC = path.join(tmpDataDir, 'avatars', 'manifest-priority');
    fs.mkdirSync(dirC, { recursive: true });
    fs.writeFileSync(path.join(dirC, 'base.png'), TINY_PNG);
    writeJson(path.join(dirC, 'manifest.json'), {
      id: 'manifest-priority',
      name: 'Manifest Wins',
      preview: 'base.png',
      layers: { base: 'base.png' },
      hitAreas: [{ id: 'mf_head', name: 'Head', rect: [0.2, 0.1, 0.8, 0.4] }],
      ceremonyCues: { enterFocus: 'mf_enter', leaveFocus: 'mf_leave' },
    });
    writeJson(path.join(dirC, 'hit_areas.json'), [
      { id: 'sib_should_not_win', name: 'Body', rect: [0.1, 0.4, 0.9, 0.9] },
    ]);

    const listing = listAvatars({ dataDir: tmpDataDir });
    const a = listing.avatars.find((x) => x.id === 'sib-avatar');
    const b = listing.avatars.find((x) => x.id === 'cubism-avatar');
    const c = listing.avatars.find((x) => x.id === 'manifest-priority');
    const proc = listing.avatars.find((x) => x.id === 'procedural-ink');

    assert.ok(a);
    assert.equal(a.kind, 'cubism-model3');
    assert.equal(a.hitAreas.length, 1);
    assert.equal(a.hitAreas[0].id, 'sibling_face');
    assert.equal(a.hitAreas[0].zoneKind, 'face');
    assert.deepEqual(a.ceremonyCues, { enterFocus: 'sibling_enter', leaveFocus: null });

    assert.ok(b);
    assert.equal(b.hitAreas.length, 2);
    assert.equal(b.hitAreas[0].id, 'HitAreaHead');
    assert.equal(b.hitAreas[0].priority, undefined);
    assert.equal(b.hitAreas[1].zoneKind, 'hairpin');
    assert.equal(b.hitAreas[1].priority, undefined);
    assert.deepEqual(b.ceremonyCues, { enterFocus: 'custom_focus_in', leaveFocus: 'custom_focus_out' });

    // Avatar D: traversal filename like ".." in manifest.model3 must be rejected cleanly
    const dirD = path.join(tmpDataDir, 'avatars', 'dotdot-guard');
    fs.mkdirSync(dirD, { recursive: true });
    fs.writeFileSync(path.join(dirD, 'base.png'), TINY_PNG);
    writeJson(path.join(dirD, 'manifest.json'), {
      id: 'dotdot-guard',
      name: 'DotDot Guard',
      preview: '..',
      layers: { base: 'base.png', evil: '..' },
      model3: '..',
    });
    const listing2 = listAvatars({ dataDir: tmpDataDir });
    const d = listing2.avatars.find((x) => x.id === 'dotdot-guard');
    assert.ok(d);
    assert.equal(d.model3Url, null);
    assert.equal(d.kind, 'portrait-2d');
    assert.equal(d.layers.evil, undefined);

    assert.ok(c);
    assert.equal(c.hitAreas.length, 1);
    assert.equal(c.hitAreas[0].id, 'mf_head');
    assert.deepEqual(c.ceremonyCues, { enterFocus: 'mf_enter', leaveFocus: 'mf_leave' });

    assert.ok(proc);
    assert.deepEqual(proc.hitAreas, []);
    assert.equal(proc.ceremonyCues, null);
  } finally {
    fs.rmSync(tmpDataDir, { recursive: true, force: true });
  }
});

test('3. malformed, oversized, NaN, and 2-vertex polygons rejected safely without throwing', () => {
  const oversized33 = Array.from({ length: 33 }, (_, i) => [i / 33, 0.5]);
  const exact32 = Array.from({ length: 32 }, (_, i) => [i / 32, (i % 2) * 0.5 + 0.1]);

  const res = parseAvatarHitAreasPayload([
    null,
    undefined,
    42,
    'not-an-object',
    [],
    {},
    { id: '   ', name: '\x00\x01' },
    { id: 'two_vertex', name: 'Too Few', polygon: [[0.1, 0.1], [0.5, 0.5]] },
    { id: 'oversized_poly', name: 'Too Many', polygon: oversized33 },
    { id: 'nan_poly', name: 'NaN', polygon: [[0.1, 0.1], [Number.NaN, 0.5], [0.9, 0.9]] },
    { id: 'inf_poly', name: 'Inf', polygon: [[0.1, 0.1], [Number.POSITIVE_INFINITY, 0.5], [0.9, 0.9]] },
    { id: 'bad_vertex_shape', name: 'Bad Pt', polygon: [[0.1, 0.1], [0.2], [0.3, 0.3]] },
    { id: 'str_vertex', name: 'Str Pt', polygon: [['0.1', 0.1], [0.5, 0.2], [0.8, 0.8]] },
    { id: 'degenerate_rect', name: 'Zero Width', rect: [0.4, 0.1, 0.4, 0.8] },
    { id: 'nan_rect', name: 'NaN Rect', rect: [0.1, Number.NaN, 0.5, 0.5] },
    { id: 'short_rect', name: 'Short Rect', rect: [0.1, 0.2, 0.3] },
    {
      // Malformed polygon paired with valid rect -> drops polygon, keeps valid rect
      id: 'fallback_valid_rect',
      name: 'Valid Rect Fallback',
      polygon: [[0.1, 0.1], [0.2, 0.2]],
      rect: [0.2, 0.3, 0.6, 0.7],
      priority: Number.NaN,
    },
    {
      // Boundary valid 32-vertex polygon -> accepted
      id: 'max_32_vertices',
      name: 'Head 32',
      polygon: exact32,
    },
  ]);

  assert.equal(res.hitAreas.length, 2);

  assert.equal(res.hitAreas[0].id, 'fallback_valid_rect');
  assert.equal(res.hitAreas[0].polygon, undefined);
  assert.deepEqual(res.hitAreas[0].rect, [0.2, 0.3, 0.6, 0.7]);
  assert.equal(res.hitAreas[0].priority, undefined);
  assert.equal(Object.prototype.hasOwnProperty.call(res.hitAreas[0], 'priority'), false);

  assert.equal(res.hitAreas[1].id, 'max_32_vertices');
  assert.equal(res.hitAreas[1].polygon.length, 32);
  assert.equal(res.hitAreas[1].zoneKind, 'head');

  // Non-object ceremonyCues / empty values safely become null without throwing
  assert.equal(parseAvatarHitAreasPayload({ ceremonyCues: 'bad' }).ceremonyCues, null);
  assert.equal(parseAvatarHitAreasPayload({ ceremonyCues: { enterFocus: '  \x00  ', leaveFocus: 123 } }).ceremonyCues, null);
  assert.deepEqual(parseAvatarHitAreasPayload(123, 'invalid'), { hitAreas: [], ceremonyCues: null });
});

test('4. HTTP GET /api/avatars returns hitAreas & ceremonyCues and preserves path-traversal protection', async () => {
  const tmpDataDir = makeTempDir('agentsoul-avatars-http-');
  const avatarDir = path.join(tmpDataDir, 'avatars', 'http-rig');
  fs.mkdirSync(avatarDir, { recursive: true });
  fs.writeFileSync(path.join(avatarDir, 'base.png'), TINY_PNG);
  fs.writeFileSync(path.join(tmpDataDir, 'secret.txt'), 'TOP_SECRET_DO_NOT_LEAK', 'utf8');
  writeJson(path.join(avatarDir, 'manifest.json'), {
    id: 'http-rig',
    name: 'HTTP Rig',
    preview: 'base.png',
    layers: { base: 'base.png' },
    hitAreas: [
      {
        id: 'HitAreaHairpin',
        name: 'Butterfly Hairpin',
        priority: 30,
        polygon: [
          [0.25, 0.1],
          [0.45, 0.1],
          [0.4, 0.25],
        ],
        actionCue: 'sparkle',
      },
    ],
    ceremonyCues: {
      enterFocus: 'focus_start',
      leaveFocus: 'focus_end',
    },
  });

  const server = http.createServer(async (req, res) => {
    const pathname = (req.url || '/').split('?')[0];
    await handleAvatarsApi(req, res, pathname, { dataDir: tmpDataDir });
  });

  await new Promise((resolve) => server.listen(0, '127.0.0.1', resolve));
  const { port } = server.address();
  const baseUrl = `http://127.0.0.1:${port}`;

  try {
    // End-to-end GET /api/avatars
    const listRes = await fetch(`${baseUrl}/api/avatars`);
    assert.equal(listRes.status, 200);
    const body = await listRes.json();
    assert.equal(body.ok, true);
    assert.ok(Array.isArray(body.avatars));

    const rig = body.avatars.find((a) => a.id === 'http-rig');
    assert.ok(rig);
    assert.equal(rig.hitAreas.length, 1);
    assert.equal(rig.hitAreas[0].id, 'HitAreaHairpin');
    assert.equal(rig.hitAreas[0].zoneKind, 'hairpin');
    assert.equal(rig.hitAreas[0].priority, 30);
    assert.equal(rig.hitAreas[0].actionCue, 'sparkle');
    assert.deepEqual(rig.ceremonyCues, {
      enterFocus: 'focus_start',
      leaveFocus: 'focus_end',
    });

    // Builtin & procedural avatars also expose hitAreas array and ceremonyCues field
    for (const av of body.avatars) {
      assert.ok(Array.isArray(av.hitAreas), `avatar ${av.id} must have hitAreas array`);
      assert.ok(av.ceremonyCues === null || typeof av.ceremonyCues === 'object');
    }

    // Legitimate asset fetch works
    const okAsset = await fetch(`${baseUrl}/api/avatars/asset/http-rig/base.png`);
    assert.equal(okAsset.status, 200);

    // Path traversal attempts remain hard blocked with 400 (raw http.request preserves unnormalized "..")
    const rawGet = (reqPath) => new Promise((resolve, reject) => {
      const req = http.request({ host: '127.0.0.1', port, path: reqPath, method: 'GET' }, (res) => {
        const chunks = [];
        res.on('data', (c) => chunks.push(c));
        res.on('end', () => resolve({ status: res.statusCode, text: Buffer.concat(chunks).toString('utf8') }));
      });
      req.on('error', reject);
      req.end();
    });
    const traversalPaths = [
      '/api/avatars/asset/http-rig/..%2F..%2Fsecret.txt',
      '/api/avatars/asset/..%2F/secret.txt',
      '/api/avatars/asset/http-rig/..%5C..%5Csecret.txt',
      '/api/avatars/asset/http-rig/../../secret.txt',
      '/api/avatars/asset/http-rig/..secret.txt',
      '/api/avatars/asset/http-rig/sub/file.png',
    ];
    for (const p of traversalPaths) {
      const r = await rawGet(p);
      assert.equal(r.status, 400, `traversal path ${p} must return 400`);
      assert.ok(!r.text.includes('TOP_SECRET_DO_NOT_LEAK'), `must never leak secret for ${p}`);
    }
  } finally {
    await new Promise((resolve) => server.close(resolve));
    fs.rmSync(tmpDataDir, { recursive: true, force: true });
  }
});
