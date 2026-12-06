# 内嵌模板的来源

这些文件在首次启动时由 `Bootstrap::ensure` 写进设备上的数据根（DESIGN.md v0.2 §3.2）。
它们是**原始字节**，由仓库外的脚本 `_audit/copy-templates.mjs` 用 `git cat-file blob` 取出，
不经过任何换行或编码转换（`.gitattributes` 把本目录标为 `-text`）。

| 设备上的位置 | 来源 |
|---|---|
| `soul/00-即位.md` | v3 `kit/templates/00-即位.src.md` |
| `soul/00-灵魂.md` | v3 `kit/templates/00-灵魂.src.md` |
| `soul/00-书房地图.md` | v3 `kit/templates/00-书房地图.src.md` |
| `soul/AGENTS.template.md` | v3 `kit/echo/scaffold.mjs` 里内联的 `AGENTS_MD`（只还原了 \` 转义） |
| `soul/GLOSSARY.md` | v3 `kit/echo/scaffold.mjs` 里内联的 `GLOSSARY_MD` |
| `soul/10-宪章/*.md`（10 份） | v3 `kit/templates/charter/*.md` |
| `soul/30-状态/VITAL.md` | v3 `kit/templates/VITAL.src.md` |
| `soul/authority/*.md`（5 份） | v3 `skeleton/*.md` |
| `hub/SELF.src.md` | v4 `seed/SELF.src.md`（v4 胜出，不用 v3 那份） |
| `manifest/04-manifest.json` | v3 `soul/04-manifest.json`（能力清单，只读，不写进设备） |

- v3 = 提交 `0a9e48d^`（即 `325b39b`），在作者**清洗后**的历史线上；复制前做过隐私扫描（6 位以上数字串、本机路径、邮箱），零命中。
- v4 = 当前分支所基于的 `80b532a`（2.1.0）。
- 占位符（`<...>`、`[hub]`、`[soul]` 等）在 P5 的首启向导里替换；P1 只原样写入。
