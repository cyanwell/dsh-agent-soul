# GPT-SoVITS v5turbo 音色微调实操指南

> 面向：需要在本地环境复现「少量干净素材 → 可用音色」的工程师。
> 适用版本：GPT-SoVITS v5turbo（CFM + DiT + 独立 48 kHz 声码器）。
> 全部数字来自一次真实训练（102 条素材 / 360 秒音频），不是估算。

---

## 0. 基础使用与微调的起点

v5turbo 底模配合一段合适的参考音及准确的参考文本，已经能够正常进行基础语音合成。微调可用于进一步改善目标说话人的语调、表达习惯和音色稳定性。

随附参考音交付包 `交付_参考音_age12_01` 提供 `ref.wav`、`prompt.txt` 和 `params.json`。参考音为 3.12 秒、24 kHz，配套文本为「今天天气不错，下午要不要出去走走？」。测试参数为 sample_steps=8、top_k=15、top_p=0.85、temperature=0.85、speed=1.0。v5turbo 底模使用该参考音测试 20 句随机中文，记录为 20/20 通过、崩条 0，听感整体干净。该结果来自交付包验收记录，可作为基础使用的起点。

### 0.1 发行包实机占用

测试配置为 Windows x64、16 个逻辑 CPU、RTX 4060 Ti（16 GiB）、Vulkan、v5turbo 底模、age12 参考音和 8 步采样。CPU 百分比按整机 16 个逻辑 CPU 计算，内存统计代理、引擎与文本前端的进程合计。

| 状态 | CPU 平均 / 采样峰值 | 内存工作集 | 私有提交量 |
|---|---:|---:|---:|
| 待机，仅代理 | 约 0% / 0% | 约 50 MiB | 约 28 MiB |
| 冷启动至首句完成 | 7.8% / 14.3% | 采样峰值 1.29 GiB | 采样峰值 3.60 GiB |
| 热态合成一条短句 | 5.3% / 13.3% | 采样峰值 1.34 GiB | 采样峰值 3.68 GiB |
| 模型已加载，等待下一句 | 平均约 0.1% | 约 1.30 GiB | 约 3.43 GiB |

- **显存**：合成后整卡读数较待机增加约 1.87–1.89 GiB。差值可能受同卡其他程序影响。
- **磁盘**：ZIP 约 3.17 GiB，解压后约 3.97 GiB，两份都保留约 7.14 GiB。默认链路模型文件占其中 2.30 GiB（GGUF 1.71 GiB、G2PW 0.59 GiB）。
- **延迟**：一轮解压版短句测试中，冷启至收到完整首句为 5.89 秒，随后两条热态短句为 0.66 秒和 0.72 秒。

工作集表示物理内存中的驻留页，私有提交表示 Windows 为进程承诺的私有内存。二者分别统计，不相加。CPU 和内存峰值来自约 100 毫秒间隔的短句采样。最低硬件需求、长句和并发峰值仍待测。

---

## 1. 先搞清楚架构差异（这一步不搞清，后面全白做）

| | v1 / v2 / v2Pro / v2ProPlus | **v5turbo** |
|---|---|---|
| 声学模型 | VITS 一次性解码 | **CFM + DiT 迭代采样** |
| 输出采样率 | 32 kHz | **48 kHz**（独立声码器） |
| `sample_steps` | 无意义 | 真正生效，且同时影响音高与质量 |
| s2 训练脚本 | `s2_train.py`（全参数） | **`s2_train_v3_lora.py`（LoRA）** |
| LoRA 规格 | — | r=32 / alpha=32，作用于 `net_g.cfm` 的 to_k/to_q/to_v/to_out.0 |
| `gin_channels` | v2ProPlus 为 1024 | **512** |

**结论一：v5turbo 必须用 LoRA 微调。** 用全参数微调会把模型训崩——
我们实测输出 CER 达 0.886（整句乱词），且这个过程不可逆，只能重训。

**结论二：v5 的 s2 权重带 LoRA 头，加载时框架会按文件大小猜版本，
v5 的权重（>700 MB、PK 头）容易被误判成 v3，导致 `time_mlp` 随机初始化。**
解决方式：导出的权重保持 LoRA 格式（带 2 字节头），或显式修正版本判定。

---

## 2. 数据规范（决定上限，改不了）

### 2.1 硬性要求

- 单声道 **32 kHz**，切在词边界，首尾不留半截字
- 尾静音**补到** 150 ms（不是加 150 ms）；超过 1000 ms 的裁到 300 ms
- 一条一句；文本以 `。` / `？` / `…` 结尾；全角标点
- **不能出现拉丁字母和数字**：G2P 会静默丢弃（实测整段英文被吞，音素缺失 3 个）
- 不能有引号、括号（会被剥掉）；`~` 会被规范成 `…`；`嗯` 会被读成 `en1`
- 繁简统一（繁体会被转写成一个字，CER 统计前必须转换，见 5.2）

### 2.2 素材来源

- **不要混合成音频。** 实测混入 19% 合成数据，输出音高从 259 Hz 漂到 274 Hz；
  合成音频普遍没有环境底噪（数字静音）、谱平坦偏高，与真实录音不同分布
- 素材电平**不需要逐条归一**：自然波动是训练的一部分；只归一**参考音**
- 数据量：5~10 分钟干净素材足够做出可用音色；再往上收益递减，瓶颈会转移到参考音和推理参数

---

## 3. 训练流程（五步）

以下命令在整合包根目录执行，Python 用整合包自带解释器。

### 3.1 预处理

需要设置的环境变量（以 `dry8` 为例）：

    inp_text    = <root>/dataset/list.txt
    inp_wav_dir = <root>/dataset/wav
    exp_name    = dry8
    opt_dir     = <root>/logs/dry8
    bert_pretrained_dir = <root>/GPT_SoVITS/pretrained_models/chinese-roberta-wwm-ext-large
    cnhubert_base_dir   = <root>/GPT_SoVITS/pretrained_models/chinese-hubert-base
    pretrained_s2G      = <root>/GPT_SoVITS/pretrained_models/gsv-v5-pretrained/s2Gv5turbo.pth
    s2config_path       = <root>/GPT_SoVITS/configs/s2v5turbo_semantic.json
    i_part=0, all_parts=1, is_half=True

依次执行：

    python GPT_SoVITS/prepare_datasets/1-get-text.py
    python GPT_SoVITS/prepare_datasets/2-get-hubert-wav32k.py
    python GPT_SoVITS/prepare_datasets/3-get-semantic.py

**两个容易漏的手工步骤**：

1. 产物名是 `2-name2text-0.txt`、`6-name2semantic-0.tsv`，需要去掉 `-0`；
2. semantic 文件需要补表头 `item_name<TAB>semantic_audio`。

### 3.2 训练 s1（GPT / 自回归）

    python -s GPT_SoVITS/s1_train.py -c logs/dry8/s1_dry8.yaml

配置里需要改的字段：`train.exp_name`、`train.epochs`、`train.save_every_n_epoch`、
`train_semantic_path`、`train_phoneme_path`、`output_dir`。

- 建议 `save_every_n_epoch: 1`：轮次是需要挑选的，隔轮保存等于放弃最优点
- 每轮产物 148 MB；训练中间 checkpoint 约 888 MB/轮（含优化器状态，训完可删）

### 3.3 训练 s2（SoVITS，LoRA）

    python GPT_SoVITS/s2_train_v3_lora.py -c GPT_SoVITS/configs/s2v5turbo_dry8.json

配置关键项：`train.epochs`、`lora_rank: 32`、`save_every_epoch: 1`、`model.gin_channels: 512`，
以及 `data.exp_dir`、`s2_ckpt_dir`、`name` **三处必须指向同一个实验目录**。

**续训陷阱**：训练脚本从 `data.exp_dir` 里找上次的 checkpoint 续训。
在同一个目录重复启动，epoch 计数会接着上次继续（表现为「从 epoch 5 开始」且只保存最后一轮）。
要重训就换一个 exp 目录，或把预处理产物复制到新目录。

### 3.4 合并 LoRA

LoRA 权重只是增量，导出 GGUF 前必须合并进底模：

    base = torch.load("s2Gv5turbo.pth")["weight"]
    model.load_state_dict(base, strict=False)
    peft_model = get_peft_model(model.cfm, LoraConfig(
        target_modules=["to_k","to_q","to_v","to_out.0"], r=32, lora_alpha=32))
    peft_model.load_state_dict({k[4:]: v for k, v in lora_sd.items() if k.startswith("cfm.")}, strict=False)
    model.cfm = peft_model.merge_and_unload()
    torch.save({"weight": model.state_dict()}, "merged.pth")

合并后约 1.46 GB，仅用于导出，导出完成可删。

### 3.5 导出 GGUF 并部署

    export.py --kind cond    --ckpt merged.pth --spec "wns1=f16,bridge=f16,enc_p.ffn=f16"
    export.py --kind dit     --ckpt merged.pth --spec "lin=f16"
    export.py --kind refcode --ckpt merged.pth
    export.py --kind ar      --ckpt <s1>.ckpt  --spec "attn=f16,ffn=f16,predict=f16"

**关键约束：AR 分量不能用 `--f16` 简写。** 简写会把 `text_emb` / `audio_emb` 一并转成 f16，
而推理引擎要求这两个张量保持 F32（host 侧直读），否则启动直接报错并加载失败。
必须显式列出 `--spec`，让 embedding 保持默认精度。

导出后自检张量数应为：**ar 295 / cond 298 / dit 365 / refcode 4**（`--self-test` 会校验）。

部署只需把四个 gguf 放进引擎的音色目录并注册 manifest；切换音色是热操作，不需要重启服务。

---

## 4. 轮次怎么选（本文最有价值的部分）

### 4.1 三条独立指标

| 手段 | 回答什么 | 局限 |
|---|---|---|
| 留出集 loss（留 10 条不训，只测曲线） | 是否训练过头——曲线拐点可靠 | 平台区内无法区分优劣 |
| 多轮次稳健性（15 句 × 3 种子 = 45 次/轮） | 这一轮的崩坏率 | 分辨率约 ±4% |
| 主观听感 | 最终选型 | 不可量化 |

### 4.2 实测数据（102 条素材）

| s1 轮次 | 留出 loss | 45 次通过率 |
|---|---|---|
| e1 | 265.9 | — |
| e2 | 249.6 | 87% |
| e3 | 244.9（最低） | 91% |
| e4 | 248.2 | 93% |
| e5 | 255.2 | 98% |
| e6 | 263.4 | 89% |
| e7 | 270.0 | 93% |
| e8 | 277.6 | 98% |

s2 在 s1 固定时扫描 e3/e4/e5/e6（45 次/轮）：91% / 89% / 93% / 89%，
**四档输出总时长完全一致** —— s2 只影响音色与音质，不影响节奏。

### 4.3 两个容易踩的认知错误

1. **留出 loss 最低 ≠ 生成质量最好。** 我们实测 e3 的 loss 最低，但 e5 的崩坏率更低。
   teacher-forcing 的交叉熵看不到自回归解码时的串词/吞字，
   所以 loss 只适合判断「是否过拟合」，不适合在平台区内挑最优点。
2. **v2 时代的步数经验不能套到 v5。** 每轮迭代数随数据量变化
   （96 条素材 96 迭代/轮，102 条素材 49 迭代/轮），步数不可跨数据集比较；
   而且 LoRA 收敛比全参数快得多。**v5 只谈轮次。**

---

## 5. 验收方法

### 5.1 指标可信度

| 指标 | 可信度 | 用途 |
|---|---|---|
| 主观听感 | 最高 | 唯一终审 |
| ASR CER（whisper large-v3） | 高（需规范） | 抓崩句、乱码、吞字 |
| 输出 F0 中位数 | 高 | 抓音高偏移，直接对应参考音 |
| 声纹相似度 | 中 | 仅在**同一模板**内可比，跨批次不可比 |
| 谱平坦度 | 低 | 受语音内容影响极大，不能当质量指标 |

### 5.2 三条计算纪律

1. **CER 计算前必须做繁体→简体归一**（OpenCC `t2s`）。
   ASR 对中文常输出繁体，不转换会把同音异体算成全错——实测可把 90% 的通过率压到 50%，
   直接导出相反结论。
2. **ASR 只用于发现灾难级失败**（CER > 0.5）；0.1–0.4 区间的差异多为转写误判，
   我们在多组模型上复现过「指标 0.33、听感正常」的例子。
3. **短句（<5 字）CER 噪声极大**，不要用单条结果判定版本好坏。

---

## 6. 参考音规范

| 项 | 要求 |
|---|---|
| 时长 | **3–10 秒**（超出直接报错；部分引擎只取前 10 秒） |
| 起头 | 从原始录音切，首个词前留 **0.75 秒**（素材常贴词头切，首字天然断裂） |
| 降噪 | **不做**（STFT 往返会吃尾音并引入失真） |
| 高频处理 | 只对**无基频帧**磨峰 50%，浊音帧不动 |
| 尾部 | 补 0.5 秒真静音 |
| 电平 | **RMS 归一到 −18 dBFS** |
| prompt_text | **必须与音频逐字一致**，人工核对 |

**电平实测**（同一段参考音，只改电平）：−14 dBFS → CER 0.188；**−18 dBFS → 0.000**；
−22 dBFS → 0.188；−26 dBFS → 0.250。−18 dBFS 不是惯例，是实测定值。

**一票否决检查**（任一项不过就重切）：时长 3–10 s；首 10 ms 电平相对峰值 < −25 dB；
最长内部停顿 < 0.8 s；转写结果等于 prompt；文件名与内容一致。

---

## 7. 常见故障对照表

| 症状 | 根因 | 处理 |
|---|---|---|
| 训练后完全变形、整句乱词 | 用了全参数微调 | 改用 `s2_train_v3_lora.py` |
| 加载权重不生效、声音没变 | 切换权重的函数是**生成器**，未迭代即静默 no-op | `for _ in fn(...): pass` |
| 启动报 `time_mlp` 随机初始化 | 版本嗅探按文件大小误判 v5 为 v3 | 保持 LoRA 权重格式或修正判定 |
| `size mismatch ref_enc.fc 512x128 vs 1024x128` | `gin_channels` 用了 v2 的 1024 | v5 用 512 |
| 重启后「从 epoch N 开始」 | 复用了同一 exp 目录续训 | 换目录或复制预处理产物 |
| `PermissionError: train.log` | stdout 与日志器争同一文件 | 重定向到独立文件 |
| 引擎报 `text_emb/audio_emb 必须为 F32` | AR 导出用了 `--f16` | 显式 `--spec`，embedding 保持 F32 |
| 合成念出参考音 / 时长暴涨 | `prompt_text` 与实际音频不一致 | 逐字核对参考音文本 |

---

## 8. 磁盘预算与清理

| 阶段 | 102 条素材（360 秒）的实测占用 |
|---|---|
| 素材 | 21 MB |
| 预处理特征 | 49 MB（约 0.14 GB / 千秒音频） |
| s1 中间 checkpoint | 888 MB / 轮 |
| s2 中间 checkpoint | 1.75 GB（单份，每轮覆盖） |
| LoRA 合并临时文件 | 1.46 GB |
| 导出 GGUF | 930 MB |

**峰值约 13.6 GB；训练完成清理中间件后约 2.5 GB。建议预留 15 GB。**

训练后应删除：`logs/<exp>/logs_s1_v3/ckpt/`、`logs/<exp>/logs_s2_*/G_*.pth`、`*_merged.pth`。
保留：预处理特征（体积小，重训省时间）、导出权重、GGUF、素材。

---

## 9. 起始配置建议（**不是通用配方，必须按数据量换算**）

下面的数字全部来自 **102 条 / 约 360 秒** 这一批素材。换一批数据不能照搬，
尤其是轮次——轮次和素材条数成反比。

**起步算法**：先估一条你要的「总优化步数」，再换算成轮次。

    每轮迭代数 ≈ 素材条数 ÷ batch_size(2)
    总步数     ≈ 250 ± 50            ← 我们实测的最佳区间（LoRA，小数据集）
    轮次       ≈ 250 × 2 ÷ 素材条数

| 素材条数 | 每轮迭代 | 建议轮次 |
|---|---|---|
| 50 | ~25 | 8~10 |
| 100 | ~50 | **5~6**（本指南的数据点） |
| 300 | ~150 | 2 |
| 600 | ~300 | 1 |

**条数不到 50 或超过 300，这套参数都不该直接套用**：太少训不动，太多要按上表往下降，
并且必须用留出集重新确认拐点（见第 4 节）。

其余参数（与数据量无关，可以沿用）：

    s2: lora_rank 32，gin_channels 512，save_every_epoch 1
    推理: sample_steps 8，top_k 15，top_p 0.85，temperature 0.85，speed 1.0
    参考音: 3~10 秒，RMS −18 dBFS，prompt 与音频逐字一致
    验收: CER（繁简归一后）+ F0 + 45 次/轮稳健性 + 主观听感


---

## 10. 推理部署审计与微调对照（2026-12-07）

### 10.1 权重、参考音与验收

用同一参考音、同一目标文本、同一 seed、同一采样参数对比底模与微调模型，并另设不同说话人的参考音对照。参考音是素材的一部分，主要影响音色，LoRA 对语调仍有影响。底模与微调的 AR 权重及精度也可能不同，整套权重对比不能单独归因于 LoRA。若要隔离 LoRA 效果，应固定 AR、精度和其余权重，仅改变合并后的 s2。

本次两句对照经繁简归一后 CER 均为 0.091 / 0.000。换参考音明显改变音高及语速。合成音作为参考能够出音，但单句对照中部分样本 CER 增至 0.20，尚不足以证明普遍退化或多轮累积效应。保留真实参考音作为质量基准，避免将同一训练素材的重切版当作独立留出样本。

### 10.2 推理链路与资源

GSV.CPP 负责 BERT、HuBERT、AR、条件编码、DiT、48 kHz 声码器。Python sidecar 仍负责文本规整、分词、多音字 G2PW、音素映射与 BERT token ID。G2PW 通过 ONNX Runtime CPU 执行，公开模型约 606 MiB。作者文档所述去 ONNX 的优化适用于声学引擎内的声码器。

隔离测量（Windows、RTX 4060 Ti、CPU ORT 两线程、OpenBLAS 单线程）如下。RSS 为驻留工作集，提交量为私有内存，二者分别统计。

| 组件 | RSS | 私有提交 |
|---|---:|---:|
| Python + NumPy + ORT 导入 | 44 MiB | 26 MiB |
| 加载 G2PW 并运行简单测试张量 | 748 MiB | 774 MiB |
| 完整中文前端预热并合成音素 | 1116 MiB | 1145 MiB |

限制 OpenBLAS 线程数降低了无效提交。单纯把 ORT 调用迁移至 C++ 仍需加载同一权重，完整移植则要验证分词、变调、音素和 token 对齐。量化 G2PW 仍是待验证方案，需要另做多音字及完整前端对拍。

### 10.3 冷启动、生命周期与超时

建议由轻量入口统一按需启动声学引擎与文本前端。健康探测不触发启动，并发请求共享预热任务，双端就绪且目标权重正确后才合成。通过模型 manifest 直接加载目标权重，可省去先加载默认模型再切换的一次初始化。本地扩展的 `--voice NAME` 启动参数完成了这一点，上游发行版是否提供该参数需按版本核对。

本机同一句话、同采样参数、相同 v5turbo 底模的单次冷启动对照为 19.01 秒 → 9.87 秒，两次均为 HTTP 200、149804 字节 WAV。需要多轮交错测试确认收益分布。资源回收应跟踪自己启动的子进程，并在请求完成后计算闲置时间。

示例超时预算为内部预热 45 秒、入口总预算 110 秒、调用方 HTTP 超时 120 秒。专用音色合成失败后可回退原文，分别标记 `[tts超时]` 和 `[tts失败]`。调用方失败回退及并发、闲置回收仍需端到端验证。


### 10.4 可复现的源码坐标和改动

参考工程：[gsv.cpp](https://github.com/KakaruHayate/gsv.cpp)、[预编译包与模型](https://huggingface.co/KakaruHayate/GSV.CPP)、[G2PW](https://github.com/GitYCC/g2pW)。以下路径均相对于对应工程根目录。源码版本不同会导致行号漂移，按函数名和代码锚点定位。

**直接加载指定权重（已实现）**

文件 `tools/gsv_server.cpp`，`main()` 中 `State st` 附近新增 `std::string initial_voice = "default";`。在命令行参数解析的 `--models` 分支之后增加：

```cpp
else if (a == "--voice") initial_voice = next("--voice");
```

在 `st.voices.init(st.base.model_dir)` 后的初始加载分支，将 `switch_voice(st, "default", err, ms)` 改为 `switch_voice(st, initial_voice, err, ms)`，日志及 `--help` 同步增加该参数。`tools/svc_core.h` 中 `VoiceRegistry::init()` 已负责解析 `models/voices/<name>/manifest.json` 的权重路径，因此可直接复用。保留原有加载失败检查和退出码。

```powershell
cmake --build <已有构建目录> --config Release --target gsv_server
```

启动时在原有 `--models <模型根目录> --device vulkan --port 9883 --sidecar 127.0.0.1:9882` 参数之外追加 `--voice <manifest 名称>`。本次部署的默认权重与对照组如下。

| 用途 | 参数 | 权重 |
|---|---|---|
| 默认微调音色 | `--voice baifei4` | v5turbo + 已合并 LoRA，manifest `voices/baifei4/manifest.json` |
| 底模对照 | `--voice v5turbo` | 官方底模，manifest `voices/v5turbo/manifest.json` |

两组对照使用同一参考音、参考文本、目标文本、seed 和采样参数。底模冷启至首句完成的单次前后对照为 19.01 秒 → 9.87 秒，微调权重直接启动另测 11.79 秒。不同权重的耗时不能直接用于计算优化比例。

底模 manifest 使用共享的 `gsv-ar-q8.gguf`、`gsv-cond-f16.gguf`、`gsv-dit-f16all.gguf`、`gsv-refcode.gguf` 及 BERT、HuBERT、声码器。0.1.3 累积补丁已经附带 v5turbo/v5dev 两份 manifest。验证 `/health` 的 `voice` 字段与启动目标一致，再请求 `/tts` 检查 WAV。

**前端进程与内存（已实现）**

`tools/text_sidecar.py` 是源码仓库中的 HTTP 前端入口，一键包部署位置为 `runtime/frontend/text_sidecar.py`。在启动它的父进程中设置 `OPENBLAS_NUM_THREADS=1`，同时保留 `GSV_G2PW_MODEL`、`GSV_BERT_DIR`、`NLTK_DATA`、`GSV_FAST_LANGDETECT` 对应的模型数据目录。这个环境变量必须在 NumPy 首次导入前生效。本机 NumPy 导入阶段的私有提交从约 497 MiB 降至约 15 MiB（含解释器）。

`frontend/GPT_SoVITS/text/g2pw/onnx_api.py` 的 `G2PWOnnxConverter.__init__()` 创建 ORT session，现有代码包含：

```python
sess_options = onnxruntime.SessionOptions()
sess_options.graph_optimization_level = onnxruntime.GraphOptimizationLevel.ORT_ENABLE_ALL
sess_options.execution_mode = onnxruntime.ExecutionMode.ORT_SEQUENTIAL
sess_options.intra_op_num_threads = 2
```

CPU 版本使用 `providers=["CPUExecutionProvider"]`。同文件构造 `self.char_phoneme_masks` 的列表推导式是约 38.6 MiB 的 Python 数据分配来源。紧凑掩码或按需构造、INT8 量化属于待验证方案，保留基线权重与逐句音素输出以便回归对拍。

**轻量代理实现坐标（本地扩展，可自行实现同一契约）**

本地 Node.js 入口命名为 `tts-proxy.mjs`。`ensureGsv(deadline)` 保存一个共享 Promise，启动两个子进程并轮询 `/health`，检查 sidecar 的 `ready`、引擎的 `engine === 'ready'`、`sidecar`、`!reloading`。若实际 `voice` 不符，调用 `/set_gpt_weights?weights_path=<name>` 并校验 HTTP 成功及返回的 `voice`。`speak()` 向引擎 POST JSON，带 `voice`、参考音频、参考文本和采样参数。HTTP 请求使用 `AbortSignal.timeout(Math.max(1, deadline - Date.now()))`，期限覆盖完整响应。`sleepGsv()` 保存并回收代理启动的 ChildProcess 对象，`speak()` 的 finally 递减活跃计数并记录最后完成时间。健康接口仅探测。两个子进程支持 `--parent-pid` 与代理生命周期绑定。

验证顺序为冷态 `/health`、两条同时到达的 `/tts`、实际权重检查、手动回收、再次 `/health`。若借用外部已启动的引擎，回收时应尊重其所有权。实测单次冷启动通过，完整并发与长闲置验收仍待执行。

**调用方失败处理（已编辑，待加载验证）**

Aurabot 代码中的 `src/voice/tts.js`，`fetchAudio()` 使用 `AbortSignal.timeout(120000)`，将 HTTP 408/504 及超时错误识别为 `TTS_TIMEOUT`。`textToSpeech()` 的 HTTP 引擎 catch 分支向上抛出带 `TTS_TIMEOUT` 或 `TTS_FAILED` code 的异常。`src/chat/hub.js` 的 `sendVoice()` catch 分支调用原有 `sendText()`，根据 code 添加 `[tts超时] ` 或 `[tts失败] ` 前缀，保留原文与原发送参数。专用 HTTP 引擎失败时由此直接进入文字回退。升级宿主后须核对补丁是否仍有效。

## 本发行包

上游为 [KakaruHayate/GSV.CPP](https://huggingface.co/KakaruHayate/GSV.CPP)。组件与许可见 [THIRD_PARTY_NOTICES.md](../THIRD_PARTY_NOTICES.md)。随包默认使用官方 v5turbo 底模和 age12 参考音。参考音与配套说明位于发行 ZIP 内的 `references/age12/`，下载方式见 [语音整合包说明](../README.md#下载与使用)。文中 baifei4 是微调对照案例。
