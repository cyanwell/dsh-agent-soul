# 组件与素材来源

Desktop Canvas 供宿主开发团队评估和接入。这个交付件未另行指定整体开源许可证。下列上游组件各自保留原许可证。未随包附带宿主程序、模型权重、浏览器、Python、Node.js 或宿主的账户配置。

## 字形

手写笔迹使用 Hanzi Writer Data 2.0.1 的中文笔形数据，源自 Make Me a Hanzi。详见[上游说明](app/glyphs/README.md)、[Arphic Public License 英文原件](app/glyphs/ARPHICPL.TXT)及[中文原件](app/glyphs/APL/zh_CN.UTF-8/ARPHICPL.TXT)。分发目录与字形压缩文件内均保留许可证。9,565 份字形 JSON 按原始内容存放，仅去掉与运行无关的包管理信息。英文使用包内的独立笔画表。

## 离线图形库

上游包地址、版本和各文件摘要见 [origin.json](app/visual/vendor/origin.json)。程序只加载本地副本。

| 组件 | 版本 | 许可原件 |
| --- | --- | --- |
| D3 | 7.9.0 | [ISC](app/visual/vendor/LICENSE-d3.txt) |
| Observable Plot | 0.6.17 | [ISC](app/visual/vendor/LICENSE-plot.txt) |
| Floating UI Core | 1.7.3 | [MIT](app/visual/vendor/LICENSE-floating-ui-core.txt) |
| Floating UI DOM | 1.7.4 | [MIT](app/visual/vendor/LICENSE-floating-ui-dom.txt) |
| Lucide | 1.17.0 | [随库许可](app/visual/vendor/LICENSE-lucide.txt) |

## 画笺

八套画笺的风景插画和通用徽记使用本地生成模型制作。配套底纹、边饰和分隔线由本地绘制程序生成。交付物只包含渲染所需的 PNG 和色板。正式对外发行前，接入团队可以按项目的素材规范替换整套资源。

## 互操作性

AgentSoul 的配对协议及会话行为以 [v4.6.1](https://github.com/cyanwell/dsh-agent-soul/releases/tag/v4.6.1) 为基线。[运行时联调脚本](tests/agentsoul-server.mjs) 从开发者提供的源码目录导入上游模块，不随本包转发上游实现。
