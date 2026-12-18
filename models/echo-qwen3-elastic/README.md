# ECHO-Qwen3-Elastic — 硬件自适应弹性语义向量模型家族

> AgentSoul v4.3.2 · 面向全硬件梯度的单一模型家族（基于 Qwen3-Embedding 架构 + Matryoshka 维度弹性截断 + 层剪枝 / 量化自适应）

## 目录定位与环境变量

本目录 (`models/echo-qwen3-elastic/`) 是 **ECHO-Qwen3-Elastic** 模型家族的默认本地托管目录。运行时按以下优先级自动探测模型目录：

1. 调用方显式参数 `modelDir`
2. 环境变量 `ECHO_QWEN3_ELASTIC_DIR`
3. `<modelsRoot>/echo-qwen3-elastic`
4. `<appRoot>/models/echo-qwen3-elastic`（即本目录，发布包跨版本共享）
5. `<dataDir>/models/embedder/echo-qwen3-elastic`

输出向量维度支持通过配置或环境变量 `ECHO_EMBEDDER_DIM` 覆盖，允许值：`1024 | 512 | 256 | 128`（在 `last_token` pooling 后自动执行 Matryoshka 截断并重新进行 L2 单位归一化）。

---

## 四档硬件自适应规格表

| 档位 ID (`subtier`) | 层数 & 精度 | 默认维度 | 预计体积 | 硬件自动推荐条件 | 定位说明 |
|---|---|---:|---:|---|---|
| `tier-mobile-lite` | 14L · INT8 | `256d` | ~310 MB | 内存 < 8 GB 或轻薄本 / 核显低配（≤ 4 核且 < 12 GB RAM） | 极速省电，低内存高吞吐 |
| `tier-balanced-q4` | 28L · Q4 / INT8 | `512d` | ~330–600 MB | 8–15 GB RAM（无 ≥ 4 GB 独显），或 2–3 GB 独显 | 主流笔记本均衡主力，体积与精度兼得 |
| `tier-standard-int8` | 28L · INT8 | `1024d` | ~600 MB | ≥ 16 GB RAM 或 4–7 GB 独立显卡 | 完整 28 层语义精度，1024d 满维检索 |
| `tier-flagship-fp16` | 28L · FP16 | `1024d` | ~1.2 GB | ≥ 8 GB 独立显卡显存（或 ≥ 32 GB RAM 且 ≥ 6 GB 独显） | 旗舰全精度 GPU 加速，最高语义保真度 |

> 向后兼容承诺：本模型家族与既有的内置轻量底座 `bge-small-zh` (512d) 及旗舰单档 `qwen3-0.6b` (1024d) 在 SQLite `echo_vector_models` / `echo_word_windows` 中按独立 `model_key`（含维度与模型指纹哈希）物理隔离共存，绝不覆盖旧向量，随时无损切换回退。

---

## `elastic_manifest.json` 规范

将导出的 ONNX 权重与 `tokenizer.json`、`config.json` 放入本目录（或 `ECHO_QWEN3_ELASTIC_DIR` 指向的目录）时，可附带 `elastic_manifest.json` 描述本目录携带的弹性档位与权重文件：

```json
{
  "schemaVersion": 1,
  "family": "echo-qwen3-elastic",
  "modelId": "agentsoul/ECHO-Qwen3-Elastic-ONNX",
  "modelRevision": "v1-elastic-matryoshka",
  "pooling": "last_token",
  "matryoshka": true,
  "supportedDims": [1024, 512, 256, 128],
  "defaultSubtier": "tier-balanced-q4",
  "defaultDim": 512,
  "queryPrefix": "Instruct: Given a query, retrieve relevant passages\nQuery: ",
  "tiers": {
    "tier-mobile-lite": {
      "layers": 14,
      "dtype": "int8",
      "dimension": 256,
      "onnxFile": "onnx/model_14l_int8.onnx",
      "approxSizeMb": 310
    },
    "tier-balanced-q4": {
      "layers": 28,
      "dtype": "q4",
      "dimension": 512,
      "onnxFile": "onnx/model_q4.onnx",
      "fallbackOnnxFile": "onnx/model_int8.onnx",
      "approxSizeMb": 450
    },
    "tier-standard-int8": {
      "layers": 28,
      "dtype": "int8",
      "dimension": 1024,
      "onnxFile": "onnx/model_int8.onnx",
      "approxSizeMb": 600
    },
    "tier-flagship-fp16": {
      "layers": 28,
      "dtype": "fp16",
      "dimension": 1024,
      "onnxFile": "onnx/model_fp16.onnx",
      "approxSizeMb": 1200
    }
  }
}
```

## 一键拉取与 GitHub Releases 分档托管

因 GitHub Git 分支限制单文件 ≤ 100 MB，已训练的公开 `ECHO-Qwen3-Elastic-Public` ONNX 权重托管在官方 GitHub Releases（单资产 2 GB 免费 CDN，仓库 `cyanwell/dsh-agent-soul`）：

- `tier-mobile-lite`（14L · INT8 · 256d）：~829 MB
- `tier-standard-int8`（28L · INT8 · 1024d，同时服务 `tier-balanced-q4` 512d Matryoshka）：~1.06 GB
- `tier-flagship-fp16`（28L · FP16 · 1024d）：~1.14 GB

一键自动检测本机硬件、下载最优公开档位并强制执行 SHA-256 校验与原子落盘到 `<modelsRoot>/echo-qwen3-elastic/<tier>/`：

```bash
node tools/fetch-echo-qwen3-elastic.mjs                # 自动检测硬件并安装推荐档位
node tools/fetch-echo-qwen3-elastic.mjs --dry-run      # 仅预览硬件推荐与 GitHub Release 下载计划
node tools/fetch-echo-qwen3-elastic.mjs --tier tier-standard-int8
```

## 最小目录结构示例

支持两种本地布局（自动检测）：

```text
# 1) 分档隔离布局（GitHub Release 一键下载默认落盘）
models/echo-qwen3-elastic/
├── README.md
├── elastic_manifest.json
├── tier-mobile-lite/
│   ├── config.json
│   ├── tokenizer.json
│   └── onnx/model_14l_int8.onnx
├── tier-standard-int8/
│   ├── config.json
│   ├── tokenizer.json
│   └── onnx/model_int8.onnx
└── tier-flagship-fp16/
    ├── config.json
    ├── tokenizer.json
    └── onnx/model_fp16.onnx

# 2) 单目录扁平布局（兼容本地手工导出）
models/echo-qwen3-elastic/
├── README.md
├── elastic_manifest.json
├── config.json
├── tokenizer.json
└── onnx/
    ├── model_14l_int8.onnx
    ├── model_q4.onnx
    ├── model_int8.onnx
    └── model_fp16.onnx
```

## Matryoshka 截断与归一化数学定义

对任意 `last_token` 池化输出向量 $v \in \mathbb{R}^{D}$ 与目标维度 $d \in \{1024, 512, 256, 128\}$（且 $d \le D$）：

$$
v'_{i} = \frac{v_i}{\sqrt{\sum_{j=0}^{d-1} v_j^2}}, \quad i \in [0, d)
$$

截断后必执行一次 L2 重归一化，确保余弦相似度等价于内积且单位模长误差 $< 10^{-5}$。
