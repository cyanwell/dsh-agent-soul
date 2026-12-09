# GSV.CPP 语音整合包

适用于 Windows x64 上的 AgentSoul / Aurabot。引擎及模型来自 [KakaruHayate/GSV.CPP](https://huggingface.co/KakaruHayate/GSV.CPP)。组件署名见 [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md)。

## 下载与使用

在 [AgentSoul Releases](https://github.com/cyanwell/dsh-agent-soul/releases) 找到语音整合包发行条目，将 `gvs.cpp-v5turbo.zip.part1` 和 `gvs.cpp-v5turbo.zip.part2` 下载到同一个目录。语音发行条目尚待发布。

在该目录打开 Windows 命令提示符，按顺序合并两个文件。

```cmd
copy /b gvs.cpp-v5turbo.zip.part1+gvs.cpp-v5turbo.zip.part2 gvs.cpp-v5turbo.zip
certutil -hashfile gvs.cpp-v5turbo.zip SHA256
```

与 [SHA256SUMS.txt](SHA256SUMS.txt) 最后一行比对，一致后解压 ZIP，运行 `start-tts.cmd`。在 Aurabot 语音设置中选择 HTTP 引擎，填入 `http://127.0.0.1:8767/tts?text={text}`。使用完可运行 `stop-tts.cmd`。

此目录中的脚本用于查阅和维护。运行时、模型与参考音由发行附件提供。微调和硬件占用见 [实操指南](docs/v5turbo-finetuning-guide.md)。

端口和超时排查见 [诊断说明](docs/tts-diagnostics.md)。
