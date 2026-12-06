import test from 'node:test';
import assert from 'node:assert/strict';
import zlib from 'node:zlib';

import {
  analyzeDanmakuXml,
  createBiliCompanionClient,
  parseBiliMediaDescriptor,
} from '../src/companion/bili-builtin.mjs';
import { createDesktopContextWatcher, sampleTriangularSeconds } from '../src/companion/desktop-context-watcher.mjs';
import { createSessionWatcher } from '../src/companion/session-watcher.mjs';

test('parseBiliMediaDescriptor distinguishes bilibili live, video and homepage cleanly', () => {
  const live = parseBiliMediaDescriptor(
    '接触派的溃败 - 瓜熟迪落拉 - 哔哩哔哩直播，二次元弹幕直播平台',
    '',
  );
  assert.equal(live.kind, 'bilibili_live');
  assert.equal(live.cleanTitle, '接触派的溃败');
  assert.equal(live.author, '瓜熟迪落拉');
  assert.equal(live.bvid, '');

  const vid = parseBiliMediaDescriptor('【深度测评】某游戏剧情解析_哔哩哔哩_bilibili', '某UP主');
  assert.equal(vid.kind, 'bilibili_video');
  assert.equal(vid.cleanTitle, '【深度测评】某游戏剧情解析');
  assert.equal(vid.author, '某UP主');

  const home = parseBiliMediaDescriptor('哔哩哔哩 (゜-゜)つロ 干杯~-bilibili', '');
  assert.equal(home.kind, 'none');
});

test('bili-builtin extracts compact brief from view, top comments, deflated danmaku and subtitle with cache', async () => {
  const xml = [
    '<i>',
    ...Array.from({ length: 24 }, (_, i) => `<d p="${10 + i},1,25,16777215">打卡签到</d>`),
    '<d p="65,1,25,16777215">这段转场封神了</d>',
    '<d p="66,1,25,16777215">这段转场封神了</d>',
    '<d p="67,1,25,16777215">泪目了家人们</d>',
    '<d p="125,1,25,16777215">前面高能</d>',
    '</i>',
  ].join('');
  const dmParsed = analyzeDanmakuXml(xml);
  assert.equal(dmParsed.ok, true);
  assert.ok(!dmParsed.keywords.some((k) => k.includes('打卡签到')), '刷屏弹幕应被剔除');
  assert.ok(dmParsed.keywords.some((k) => k.includes('这段转场封神了')));

  const deflated = zlib.deflateRawSync(Buffer.from(xml, 'utf8'));
  let fetchCalls = 0;
  const mockFetch = async (url) => {
    fetchCalls++;
    const u = String(url);
    const jsonResp = (obj) => ({
      ok: true,
      status: 200,
      headers: { get: () => 'application/json' },
      text: async () => JSON.stringify(obj),
    });
    if (u.includes('/x/web-interface/nav')) {
      return jsonResp({
        code: 0,
        data: {
          wbi_img: {
            img_url: 'https://i0.hdslb.com/bfs/wbi/7cd084941338484aae1ad9425b84077c.png',
            sub_url: 'https://i0.hdslb.com/bfs/wbi/4932caff0ff746eab6f01bf08b70ac45.png',
          },
        },
      });
    }
    if (u.includes('/x/web-interface/search/type')) {
      return jsonResp({
        code: 0,
        data: {
          result: [
            { bvid: 'BV1Ab411c7mD', title: '<em>深度学习</em>手把手入门', author: '技术UP' },
          ],
        },
      });
    }
    if (u.includes('/x/web-interface/view')) {
      return jsonResp({
        code: 0,
        data: {
          aid: 123456,
          cid: 654321,
          title: '深度学习手把手入门',
          tname: '知识',
          duration: 612,
          desc: '从零讲透神经网络反向传播和实战避坑指南。',
          owner: { name: '技术UP' },
          stat: { view: 98000 },
          pages: [{ cid: 654321, duration: 612 }],
        },
      });
    }
    if (u.includes('/x/v2/reply/main')) {
      return jsonResp({
        code: 0,
        data: {
          top: { upper: { content: { message: '课件已放在简介区自取' } } },
          replies: [{ content: { message: '讲得太通透了，终于听懂反向传播！' } }],
        },
      });
    }
    if (u.includes('comment.bilibili.com/654321.xml')) {
      return {
        ok: true,
        status: 200,
        headers: { get: () => 'application/octet-stream' },
        arrayBuffer: async () => deflated,
      };
    }
    if (u.includes('/x/player/wbi/v2')) {
      return jsonResp({
        code: 0,
        data: { subtitle: { subtitles: [{ subtitle_url: '//aisub.test/sub.json' }] } },
      });
    }
    if (u.includes('aisub.test/sub.json')) {
      return jsonResp({ body: [{ content: '大家好今天聊聊反向传播的直观理解' }] });
    }
    return jsonResp({ code: -404 });
  };

  let now = 1_796_400_000_000;
  const client = createBiliCompanionClient({ fetchImpl: mockFetch, nowFn: () => now });
  const brief1 = await client.fetchVideoBrief({ title: '深度学习手把手入门', author: '技术UP' });
  assert.ok(brief1 && brief1.ok);
  assert.equal(brief1.bvid, 'BV1Ab411c7mD');
  assert.ok(brief1.compactPromptText.includes('深度学习手把手入门'));
  assert.ok(brief1.compactPromptText.includes('课件已放在简介区自取'));
  assert.ok(brief1.compactPromptText.includes('这段转场封神了'));
  assert.ok(brief1.compactPromptText.length <= 440);

  const callsBeforeCache = fetchCalls;
  const brief2 = await client.fetchVideoBrief({ title: '深度学习手把手入门', author: '技术UP' });
  assert.equal(brief2.bvid, 'BV1Ab411c7mD');
  assert.equal(fetchCalls, callsBeforeCache, '15 分钟内重复查询应命中内存缓存');
});

test('desktop watcher handles hybrid processes, host priority, drift tolerance, switch freeze and pseudo-random chatter', async () => {
  let now = 1_796_400_000_000;
  const emittedLlmPayloads = [];

  const hostWatcher = createSessionWatcher({
    config: {
      companion: {
        watch: {
          enabled: true,
          llmMode: 'low',
          desktop: {
            enabled: true,
            chatterEnabled: true,
            pace: 'chatty', // 360~840s
            biliEnrich: true,
            hostIdleGraceSec: 30,
            minStableSec: 120,
          },
        },
      },
    },
    nowFn: () => now,
  });

  const mockBili = {
    fetchVideoBrief: async ({ title }) => ({
      ok: true,
      bvid: 'BV1TestVideo1',
      title,
      author: '某UP',
      compactPromptText: `视频：${title}（热评：这期太好笑了）`,
    }),
  };

  const deskWatcher = createDesktopContextWatcher({
    config: {
      companion: {
        watch: {
          enabled: true,
          llmMode: 'low',
          desktop: {
            enabled: true,
            chatterEnabled: true,
            pace: 'chatty',
            biliEnrich: true,
            hostIdleGraceSec: 30,
            minStableSec: 120,
          },
        },
      },
    },
    watcher: hostWatcher,
    biliClient: mockBili,
    nowFn: () => now,
    randFn: () => 0.5, // 三角分布中位：chatty = (360 + 840) / 2 = 600s
    enableSystemMediaProbe: false,
    decideWithLlm: async (snap, biliBrief) => {
      emittedLlmPayloads.push({ snap, biliBrief });
      return { notify: true, action: 'happy', text: '边打老头环边黑听杂谈，电子榨菜配齐啦' };
    },
  });
  hostWatcher.setDesktopContextProvider(deskWatcher);

  // 1. 混合进程叠加：Steam 打游戏 + 后台黑听 B 站直播
  deskWatcher.reportDesktopSample({
    primary: { category: 'game', processName: 'eldenring.exe', appLabel: 'Steam · ELDEN RING', safeTitle: 'ELDEN RING', platform: 'steam', pid: 10 },
    idleSec: 2,
    isFullscreen: true,
  });
  deskWatcher.updateMediaSessions([
    {
      app: 'Chrome',
      status: 'Playing',
      type: 'Music',
      title: '接触派的溃败 - 瓜熟迪落拉 - 哔哩哔哩直播，二次元弹幕直播平台',
      artist: '',
      positionSec: 120,
      durationSec: 0,
    },
  ]);

  // 初始未稳满 120s：warming
  let snap = deskWatcher.computeContextSnapshot();
  assert.equal(snap.sceneKey, 'game+bilibili_live');
  assert.equal(snap.sceneLabel, '打游戏 · 黑听直播');
  assert.equal(snap.stability, 'warming');

  // 中途短暂切出去回 15 秒聊天消息再切回游戏：容忍漂移，不打断主场景稳态
  now += 65_000;
  deskWatcher.reportDesktopSample({
    primary: { category: 'chat', processName: 'wechat.exe', appLabel: '聊天软件', safeTitle: '', platform: '', pid: 20 },
    idleSec: 1,
  });
  now += 15_000;
  deskWatcher.reportDesktopSample({
    primary: { category: 'game', processName: 'eldenring.exe', appLabel: 'Steam · ELDEN RING', safeTitle: 'ELDEN RING', platform: 'steam', pid: 10 },
    idleSec: 1,
  });
  now += 50_000; // 累计已达 130s >= 120s
  snap = deskWatcher.computeContextSnapshot();
  assert.equal(snap.stability, 'stable', '短漂移回消息后应保持游戏主场景稳态');
  assert.equal(snap.primary.safeTitle, 'ELDEN RING');

  // 2. 宿主优先仲裁：宿主开工时 P3 焦点绝不覆盖宿主，且倒计时冻结
  hostWatcher.reportTurnStart({ sessionId: 'dsh-main', title: 'DSH 工作中', origin: 'dsh' });
  const hostSnap = hostWatcher.computeSnapshot();
  assert.equal(hostSnap.focus.sessionId, 'dsh-main');
  assert.equal(hostWatcher.isHostIdleForDesktop(30), false);

  // 推进 30 秒但宿主一直在忙，accumulatedStableSec 应保持为 0
  deskWatcher.tickOnce();
  for (let i = 0; i < 10; i++) {
    now += 3_000;
    deskWatcher.tickOnce();
  }
  assert.equal(deskWatcher.computeContextSnapshot().scheduler.accumulatedStableSec, 0);

  // 宿主结束回合，但仍在 30s 缓冲期内，依然不能切到 P3
  hostWatcher.reportTurnEnd({ sessionId: 'dsh-main', result: { ok: true, stopReason: 'done' } });
  now += 20_000;
  assert.equal(hostWatcher.isHostIdleForDesktop(30), false);

  // 宿主彻底静默满 35s：P3 接管视觉焦点并开始累计伪随机倒计时
  now += 20_000;
  assert.equal(hostWatcher.isHostIdleForDesktop(30), true);
  const p3HostSnap = hostWatcher.computeSnapshot();
  assert.equal(p3HostSnap.focus.origin, 'desktop');
  assert.equal(p3HostSnap.focus.phaseLabel, '打游戏 · 黑听直播');

  // 推进伪随机目标 600s（每次 tick 最多累加 30s）
  deskWatcher.tickOnce();
  for (let i = 0; i < 21; i++) {
    now += 30_000;
    deskWatcher.tickOnce();
  }
  // 等异步 LLM 决策落地
  await new Promise((r) => setTimeout(r, 20));
  assert.equal(emittedLlmPayloads.length, 1);
  assert.equal(emittedLlmPayloads[0].snap.sceneKey, 'game+bilibili_live');
  assert.equal(emittedLlmPayloads[0].snap.audio.author, '瓜熟迪落拉');
  const finalHostSnap = hostWatcher.computeSnapshot();
  assert.ok(finalHostSnap.recentReminders.some((r) => r.priority === 'P3' && r.text.includes('电子榨菜')));

  // 3. 频繁切进程保护：短时间连续切 4 次不同大类应用 -> switching，冻结倒计时
  const switchApps = [
    { category: 'creative', processName: 'photoshop.exe', appLabel: '绘画创作中', safeTitle: '', platform: '', pid: 31 },
    { category: 'video', processName: 'potplayermini64.exe', appLabel: '本地视频播放器', safeTitle: '番剧01', platform: 'local_player', pid: 32 },
    { category: 'music', processName: 'cloudmusic.exe', appLabel: '网易云音乐', safeTitle: '夜曲', platform: 'music_app', pid: 33 },
    { category: 'game', processName: 'starrail.exe', appLabel: '游戏中 · 星穹铁道', safeTitle: '星穹铁道', platform: 'game', pid: 34 },
  ];
  for (const app of switchApps) {
    now += 8_000;
    deskWatcher.reportDesktopSample({ primary: app, idleSec: 1 });
    now += 8_000;
    deskWatcher.reportDesktopSample({ primary: app, idleSec: 1 });
  }
  const swSnap = deskWatcher.computeContextSnapshot();
  assert.equal(swSnap.stability, 'switching');

  // 4. 久离电脑 5 分钟（且不在看视频）：0 Token 切 sleepy 打盹
  deskWatcher.updateMediaSessions([]);
  now += 20_000;
  deskWatcher.reportDesktopSample({
    primary: { category: 'other', processName: 'notepad.exe', appLabel: '使用桌面应用中', safeTitle: '', platform: '', pid: 40 },
    idleSec: 360,
  });
  const awaySnap = deskWatcher.computeContextSnapshot();
  assert.equal(awaySnap.presence, 'away');
  assert.equal(awaySnap.action, 'sleepy');
  assert.equal(hostWatcher.computeSnapshot().focus.action, 'sleepy');

  // 5. 三角分布伪随机边界校验
  const lo = sampleTriangularSeconds(720, 1680, () => 0);
  const hi = sampleTriangularSeconds(720, 1680, () => 1);
  assert.equal(lo, 720);
  assert.equal(hi, 1680);

  deskWatcher.stop();
  hostWatcher.dispose();
});

test('browser Bilibili video with Chromium GSMTC type=Music is never misclassified as music', async () => {
  let now = 1_796_402_000_000;
  let biliLookups = 0;
  const hostWatcher = createSessionWatcher({ nowFn: () => now });
  const deskWatcher = createDesktopContextWatcher({
    config: { companion: { watch: { desktop: { enabled: true, biliEnrich: true } } } },
    watcher: hostWatcher,
    biliClient: {
      fetchVideoBrief: async ({ title }) => {
        biliLookups++;
        return {
          ok: true,
          bvid: 'BV1DoW4Demo1',
          title,
          author: '战锤UP',
          compactPromptText: `视频：${title}（热评：机械教开局太猛了）`,
        };
      },
    },
    nowFn: () => now,
    enableSystemMediaProbe: false,
    decideWithLlm: async (snap, biliBrief) => ({
      notify: true,
      action: 'happy',
      text: biliBrief ? '机械教这波开局流程好凶呀' : '在看什么精彩视频呢',
    }),
  });

  // 1. 复现实机 Chrome GSMTC：type 硬报 Music 且 B 站剥掉了后缀
  deskWatcher.updateMediaSessions([
    {
      app: 'Chrome',
      status: 'Playing',
      type: 'Music',
      title: '战争黎明4 pvp机械教vs兽人 开局流程_演示',
      artist: '',
      albumTitle: '',
      positionSec: 66,
      durationSec: 1261,
    },
  ]);

  // 即使还没有窗口标题线索，也绝不能误判成 music，应判为 video 且允许 B 站高匹配查询
  let snap = deskWatcher.computeContextSnapshot();
  assert.equal(snap.audio.kind, 'video');
  assert.equal(snap.audio.mayBeBilibili, true);
  assert.notEqual(snap.sceneKey, 'music');

  // 2. 一旦 Rust 后台媒体窗口线索（即便 Chrome 被最小化）上报了 _哔哩哔哩_bilibili 标题，立刻升级为精准 bilibili_video
  now += 3_000;
  deskWatcher.reportDesktopSample({
    primary: { category: 'work', processName: 'antigravity.exe', appLabel: '专注工作中', safeTitle: '', platform: '', pid: 100 },
    mediaWindows: [
      {
        category: 'video',
        processName: 'chrome.exe',
        appLabel: '哔哩哔哩',
        safeTitle: '战争黎明4 pvp机械教vs兽人 开局流程_演示_哔哩哔哩_bilibili',
        platform: 'bilibili',
        pid: 200,
      },
    ],
    idleSec: 0,
  });

  snap = deskWatcher.computeContextSnapshot();
  assert.equal(snap.audio.kind, 'bilibili_video');
  assert.equal(snap.audio.platform, 'bilibili');
  assert.equal(snap.sceneLabel, '工作中 · 听着 B 站');

  // 3. 试测休闲搭话应成功命中内置 B 站纯文本解析
  const testOut = await deskWatcher.triggerTestChatter();
  assert.equal(testOut.ok, true);
  assert.equal(biliLookups, 1);
  assert.ok(testOut.biliBrief && testOut.biliBrief.bvid === 'BV1DoW4Demo1');

  deskWatcher.stop();
  hostWatcher.dispose();
});
