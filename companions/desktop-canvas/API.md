# 在宿主前端接入透明画布

## 两种连接方式

| 路径 | 会话所有权 | 排版 |
| --- | --- | --- |
| AgentSoul 配对 | AgentSoul 负责会话、模型、审批和历史 | 程序只接收当前请求的公开文字。桌面端按当前屏幕和输入框位置编排 |
| 外接宿主 | 你的前端适配器领取本轮输入，自己选择会话和模型 | 适配器能请求画面、投放任意独立模块、更新内容、传笔迹和驱动可视化 |

配对连接不执行模型文字中的 JSON、HTML 或命令。若希望模型自己决定布局，在宿主工具层显式注册本页的绘制操作。只向可信的本机适配器开放外接入口。开启期间，同一 Windows 用户、同一登录会话的其他本机程序也可能尝试领取尚未领取的输入。

## 五分钟走通外接

1. 运行 `bridge.cmd`，选择并开启「外接宿主」。发一条练习消息。
2. 在解压根目录运行 `node sdk/example.mjs`。程序只领取一条待处理输入，画图、书写并发送两段正文。示例不调用任何模型，不获取屏幕图片。
3. 将 [example.mjs](sdk/example.mjs) 中的示例文字替换为宿主的公开回复流。加载 [canvas.mjs](sdk/canvas.mjs) 即可调用，无需安装 npm 包。Python 可以直接导入 [canvas_client.py](app/canvas_client.py) 的 `ask(op, turn, args)`。

```js
import {status,take} from './sdk/canvas.mjs'

if ((await status()).pending) {
  const board = await take()
  const {geometry} = await board.beginOutput()
  const theme = geometry.library.preferred_theme || 'river'
  const result = await board.draw({
    theme,
    reply: {id:'body', size:[440,260], max_busy:0.22, reading:{start:'first'}},
    pieces: [{id:'emblem',size:[100,100],part:{type:'image',src:'@stamp',fit:'contain'}}]
  })
  if (!result.cleared) {
    await board.text('**先给结论**\n\n', {cps:26})
    await board.text('正文按照字形的实际高度分页。', {cps:34})
  }
  await board.finish()
}
```

领取结果在 `board.request`，包含 question、attachments、names 和 features。JS 封装在内存中维护本轮凭证。不要把它写入模型上下文、日志或分享文件。每条输入只领取一次，服务端会拒绝过期凭证。主动开启外接入口前不要在后台反复尝试读取。

## 一轮交互

| JavaScript | 原始操作 | 用法 |
| --- | --- | --- |
| `status()` | status | 未开启则停止。只有 pending 才领取 |
| `take()` | take | 接受当前输入，保存此轮对象 |
| `board.beginOutput()` | begin_output | 输出前获取一次布局信息。传 `{image:true}` 才返回本页 PNG data URL。重复调用只返几何 |
| `board.draw(layout)` | surface_draw | 组合 pieces、marks、reply、theme、assets、choices 和 avoid。检查 placed 与 omitted |
| `board.text(chunk,options)` | text | 用同一个 messageId 发送同一段增量文字。可选 phase 为 progress 或 answer，cps 为显示速度，0 表示立即显示 |
| `board.change(actions)` | surface_change | 增量换图、换肤、移动、笔画、追加、数据更新。参数为操作数组 |
| `board.resize(id,layout)` | 单项 reflow | 对独立正文区重新排版。保留原文及其他物件。空间不足时 applied 为 0 |
| `board.theme(id,theme,images)` | theme | 给现有模块替换配色。images 可单独指定已存在的图层槽 |
| `board.check()` | check | 查看 page、muted、needs_layout。切屏后用它确认页面状态 |
| `board.finish()` | finish | 收束一次，画面留给用户阅读。完成后只能领取下一轮 |

原始管道请求的外层为 `{op,turn,args}`，其中 status 与 take 不需要 turn。JS 的 messageId 对应原始的 message_id，change 的 args 为 `{actions}`。原始响应为 `{ok:true,data}` 或 `{ok:false,error}`。JS 客户端把失败转换为异常，不会自动重放。

### 布局和清屏

- 按 `geometry.units`、`size` 和 `work` 使用当前显示器的逻辑坐标。`spaces` 返回候选留白区，`composer` 表示输入框占用区域。不要把物理像素或其他显示器的原点直接拿来用。
- 给物件 `size:[宽,高]` 让排版器找位置，或 `rect:[左,上,宽,高]` 明确指定。`avoid` 是本页需要保护的矩形。位置不足时优先保留结论，缩减配图。没有预设 reply 时，第一段正文会自动创建自适应阅读区。
- 进展和正文使用不同的 messageId。自动阅读区收到 `phase:'answer'` 会替换前面的进度内容。完整的长篇正文可传 `complete:true` 从首页阅读。显式布局用 `reading:{start:'first'}`。已知输出很长时，调用 `await board.resize('body',{size:[660,410],reading:{start:'first'}})`。调整时只选 size 或 rect 之一。
- 用户「只清当前画面」后，如果收到 `needs_layout`，先重新调用 beginOutput，再为新内容排版。旧坐标、旧图、旧消息剩余分段都不应重新出现。若本轮被静默，停止绘制，照常完成宿主任务和 finish。新输入会使前一轮凭证失效。
- 只有存在保留全文的主会话时，才适合在桌面用结论、关键依据和全文位置代替冗长内容。桌面是唯一渠道时应留齐所需信息。

### 素材与换装

画笺键为 `selene` 星港、`river` 青岚、`maple` 枫渡、`mori` 苔灯、`soda` 橘子汽水、`pixel` 像素夜航、`bloom` 花信、`bay` 海盐。可在[素材册](app/gallery.html)把整组或混搭结果复制为 draw 参数。宿主仍需用 text 发送正文。

- 顶层 theme 是本批默认值。物件内可以指定另一主题或用 `theme:false` 保留原状。trim 支持 `paper`、`frame`、`both` 和 `none`。
- 插画、小图、底纹、边框和分隔线分别写作 `@scene`、`@stamp`、`@paper`、`@frame`、`@rule`。指定具体资源时用 `bay.frame` 这样的完整名称。`await board.theme('body','river',{themeFrame:'bay.frame'})` 会保留其他槽。
- 自有素材可放到 `app/assets/<包名>/<名称>.png`，重启后以 `包名.名称` 引用。图层用 `layers:[{slot:'badge',src:'bay.stamp',position:'front',fit:'contain',rect:[8,6,48,48]}]`。尺寸按物件的局部设计坐标。避免遮挡正文和点击目标。也可在 `app/skins` 放色板，在 `app/themes.json` 登记新主题并备齐五件同名资源。素材册展示出厂八套主题。
- 临时图片通过 `assets:{'temp.figure':pngBase64}` 与同批绘制请求发送。使用原始 PNG 的 Base64 字符串，去掉 data URL 前缀。将图层或图像的 src 设为 `temp.figure`。每页最多 18 张临时图，单张至多 2,300,000 字节、长边 3072、总像素 500 万。请求整体上限 3.35 MB。图片应来自用户提供或已获许可的来源。

### 手绘与标注

后面两个示例都放在同一轮 beginOutput 与 finish 之间。先检查对象是否真的排进了当前页，再对它发送增量操作。

```js
const ink = await board.draw({
  pieces:[{id:'pen',size:[250,112],ink:[
    {op:'write',path:'words',text:'核对 OK',x:8,y:4,size:30,cps:6},
    {op:'stroke',path:'line',phase:'begin',points:[[8,68,.2],[90,66,.8]],width:4,ms:150}
  ]}]
})
if (ink.placed?.some(item => item.id === 'pen')) {
  await board.change([{op:'stroke',id:'pen',path:'line',phase:'end',points:[[164,60,.15]],ms:120}])
} else if (!ink.cleared && !ink.muted) {
  await board.text('核对 OK')
}
```

只对已经定位的目标发标记。例如 `marks:[{id:'focus',kind:'ring',target:[x,y,w,h]}]`。支持 ring、underline、arrow、link，箭头用 from 指明起点。若未取得画面，不能臆造桌面元素的位置。系统跟随依赖可定位的 UI 元素。局部比对由用户在输入框选择。

### 可视化

```js
const plot = await board.draw({pieces:[{
  id:'trend',size:[440,300],visual:{chart:{
    kind:'bar',title:'样例数据',labels:['甲','乙','丙'],
    series:[{name:'次数',values:[2,6,9]}]
  }}
}]})
if (plot.placed?.some(item => item.id === 'trend')) {
  await board.change([{op:'data',id:'trend',data:{
    kind:'bar',title:'第二组样例',labels:['甲','乙','丙'],
    series:[{name:'次数',values:[19,2,7]}]
  }}])
} else if (!plot.cleared && !plot.muted) {
  await board.text('第二组数据里，甲为 19 次，乙为 2 次，丙为 7 次。')
}
```

图表支持 bar、line、area。优先使用结构化数据。可信的本机开发者可以提供 `visual.html` 片段接收点击、拖动和 `canvas:data` 事件。图表使用独立临时浏览器资料和本地依赖，不接受外部页面、任意文件路径、表单或网络资源。不要直接运行模型或网页给出的未经检查的脚本。宿主的授权、模型调用和工具权限始终由接入方负责。

## 配对路径的扩展点

AgentSoul 连接使用 `POST /api/pair`、`/api/acp/ws`、initialize、session/list、session/new 或 session/resume、session/prompt。按 sessionId 及存在时的 `dev.agentsoul/requestId` 过滤事件。恢复阶段不显示历史回放。只转发 agent_message_chunk 中的文本。权限请求由 PC 处理，桌面回送 cancelled，不自动选中任何授权。

要做产品级自定义编排，可以在 `app/host_routes.py` 的 `PublicOutput.flush` 首次 begin_output 后，使用宿主生成并验证过的布局调用 `self.send("surface_draw",layout)`，再继续 text。把是否提供屏幕图像交给用户明确控制。外接路径支持更多绘制命令，不需要修改 AgentSoul 的代码即可先验证。
