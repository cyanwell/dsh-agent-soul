# Desktop Canvas 3.7.0

为 Windows 和 AgentSoul 准备的透明桌面对话前端。独立输入框接收消息，画层按当前桌面选择留白。接入方也可以从宿主代码直接控制画布。

**想先看效果**　打开 [画笺素材册](app/gallery.html)。浏览器离线就能看 8 套风格、混搭 40 件素材，并导出布局参数。预览页不会读取桌面。

**想接到宿主**　从 [SDK 示例](sdk/example.mjs) 和 [接口指南](API.md) 开始。[画层技能说明](skills/desktop-canvas/SKILL.md) 可按宿主的工具注册方式接入。AgentSoul 本机配对和宿主开发接口是两条独立的连接路径。

## 安装与试写

1. 在 Windows x64 完整解压到当前用户可写的目录。基线环境为 Windows 11、.NET Framework 4.8 和 64 位 Python 3.11。源码和可执行程序都在包内，无需先编译。
2. 双击 **setup.cmd**。它用 Python 3.11 在解压目录创建独立的 `.venv`，联网安装 [requirements.txt](requirements.txt) 中的 Python 依赖，并运行离线检查。已有合适环境时，可通过 `CANVAS_PYTHONW` 指定该环境的 pythonw.exe，再运行 **check.cmd**。启动时依次检查这个变量、包内 .venv 和 PATH。
3. 双击 **practice.cmd**，点「开启」。试发 `/画笺 青岚` 或粘贴一篇长文。试写只用本地渲染，不需要配对、模型或网络。
4. 按 Esc 收起输入框。托盘图标可再次呼出。退出程序请用托盘菜单。已经运行时，第二次启动只会呼出原输入框。切换宿主请先关掉输入框左上角的桌面交互，再点底部宿主名选择。

普通文字、图片、画笺、中英文笔迹和标注不要求浏览器进程。运行实时图表需本机能找到 Node.js 和 Chrome 或 Edge。JavaScript 示例也需要 Node.js。按键语音依赖 Windows 本机可用的语音识别组件。

## 接入 AgentSoul

适配基线为 [AgentSoul v4.6.1](https://github.com/cyanwell/dsh-agent-soul/releases/tag/v4.6.1)，核验提交 `62fc66d4ca7b44ff602b11ef7a78accc0d115653`。使用 PC 端的设备配对和远程 ACP v1 服务。此包不包含 AgentSoul 主程序、账户、模型、原有会话或上游仓库。

1. 在本机启动 AgentSoul。确认 [聊天服务](https://github.com/cyanwell/dsh-agent-soul/blob/v4.6.1/src/chat/mobile.mjs) 可用且允许远程 ACP，使用设备配对鉴权。桌面只连接 `127.0.0.1`，无需为桌面额外开放公网端口。
2. 在 PC 管理界面打开[设备配对页](https://github.com/cyanwell/dsh-agent-soul/blob/v4.6.1/src/web/pairing.html)，生成六位一次性配对码。双击 **pair.cmd**，填聊天服务的端口与配对码。默认端口 8898。不要输入登录密码或模型密钥。
3. 启动 **DesktopCanvas.exe**。选择「AgentSoul」，开启桌面交互，按 Ctrl + L 选择会话。「新建对话」在第一次发送时才创建。可在列表中搜索已加载的条目，或点「加载更多」。收到权限询问时请在宿主处理。
4. 第一个公开文字片段抵达后，本机获取这一页的画面，用于选择位置。直接配对路径把用户输入和主动附加的可提取文本交给宿主。它不上传屏幕，不把推理、工具日志或历史回放写入画层。当前入口只接受文字，图片附件会连同正文一起退回草稿。
5. 配对文件在当前用户的 `%LOCALAPPDATA%\DesktopCanvas-AgentSoul\soul-device.bin`，由 Windows DPAPI 保护。撤销权限请在 AgentSoul 管理界面撤销对应设备。如需更换设备，重新配对。不要把使用后的目录、配对文件或环境变量打包分发。

会话忙时后续输入留在草稿里。断开桌面显示不会发送取消宿主任务的指令。遇到连接中断、失去配对或超时请先核对原会话。桌面不会自动补发。

## 操作

| 操作 | 用法 |
| --- | --- |
| 呼出 | Ctrl + Alt + U。被占用时依次尝试 J 和 H，或点击托盘图标 |
| 发送与换行 | Enter 发送，Shift + Enter 换行。发送后保留输入框 |
| 按键听写 | 按住 F4，松开后可编辑。Esc 收起输入框 |
| 清屏 | Ctrl + Alt + Backspace。在「···」选择只清画面，或让本轮不再显示。也可单次执行任一种 |
| 画笺和位置 | 「··· → 默认画笺」选风格。可以为呼出前的应用单独记住输入框的相对位置和偏好。应用路径仅用于在本机生成带密钥摘要 |
| 手记 | Ctrl + Shift + J 记下选区与时间。Ctrl + Shift + M 读一次系统当前播放器的位置。点「随手记」插入草稿，手动发送。关闭桌面连接时清空 |
| 随动 | 标注默认尝试跟随系统提供的元素位置。「··· → 标注随动」可改为固定位置，或主动开启局部像素比对 |

只清当前画面后，旧页的坐标和内容失效。下一条可识别的新消息会重新取景。没有独立消息编号的连续流会被视作同一条。若希望本轮不再显示，选择「清屏并静默本轮」。下一次提交会开启新一轮。局部比对仅在用户选择后读取目标附近的小块像素，无法稳定定位时允许标注失去跟随。固定在屏幕上的正文不随页面滚动。

## 开发与复验

| 位置 | 职责 |
| --- | --- |
| `app/dialogue.py` | 输入、切换、画面生命周期、关闭与清屏 |
| `app/acp_adapter.py` 和 `app/host_routes.py` | AgentSoul 的认证会话、会话目录、公开流 |
| `app/surface.py` 和 `app/adaptive.py` | 模块、文字、动态调整、手绘与容量估计 |
| `app/themes.py`、`app/themes.json`、`app/assets`、`app/skins` | 图层、素材、色板与画笺索引 |
| `source/input` 和 `source/stage` | WinForms 输入框与每块显示器的透明绘制程序 |
| `sdk` 与 `app/canvas_client.py` | 供宿主使用的本机 JavaScript 和 Python 接口 |

以下命令在解压根目录运行。常规检查使用合成画面与原生离屏渲染，不启动真实桌面连接。

```powershell
.\check.cmd
.\.venv\Scripts\python.exe -I -B -X utf8 tests\bridge.py
.\.venv\Scripts\python.exe -I -B -X utf8 tests\chart.py
.\.venv\Scripts\python.exe -I -B -X utf8 tests\wire.py <AgentSoul源代码目录>
```

最后三项为可选开发检查。bridge 需要 Node.js 和空闲的外接管道。chart 还需要浏览器。wire 需要 AgentSoul v4.6.1 源码与支持上游运行时的 Node.js，在临时目录启动本机聊天服务，以固定测试模型验证配对、恢复、幂等和流式显示。它不会接入日常账号。实际模型质量、账户额度及各第三方播放器的可用性不属于该测试。

重新编译可在退出此画层后运行 `powershell.exe -NoProfile -ExecutionPolicy Bypass -File .\build.ps1`。此命令只对本次编译进程设置执行策略。原包的 `SHA256SUMS` 针对出厂文件。修改源码或换图后使用 `.\.venv\Scripts\python.exe -I -B -X utf8 tests\check.py --source` 跳过出厂摘要检查，仍执行渲染测试。

第三方素材与软件声明见 [THIRD_PARTY.md](THIRD_PARTY.md)。可执行程序未做代码签名。请在信任来源、核对文件后运行。
