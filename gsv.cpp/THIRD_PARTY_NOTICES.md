# Third-party notices

This project is MIT licensed (see [GSV.CPP license](licenses/GSV.CPP-LICENSE.txt)). It builds on, links against or
redistributes code and data from the following projects:

| component | license | where |
|---|---|---|
| [ggml](https://github.com/ggml-org/ggml) / [llama.cpp](https://github.com/ggml-org/llama.cpp) | MIT | linked at build time (`patches/` contains our ggml patch) |
| [cpp-httplib](https://github.com/yhirose/cpp-httplib) | MIT | `third_party/httplib/httplib.h` |
| [nlohmann/json](https://github.com/nlohmann/json) | MIT | `third_party/nlohmann/json.hpp`, `third_party/nlohmann/LICENSE.MIT` |
| [pocketfft](https://gitlab.mpcdf.mpg.de/mtr/pocketfft) | BSD-3-Clause | `third_party/pocketfft_hdronly.h` |
| [xxHash](https://github.com/Cyan4973/xxHash) | BSD-2-Clause | `third_party/xxhash/xxhash.h` |
| [GPT-SoVITS](https://github.com/RVC-Boss/GPT-SoVITS) | MIT | vendored text frontend (`frontend/GPT_SoVITS/text`); model weights derived from its checkpoints; see `licenses/GPT-SoVITS-LICENSE.txt` |
| [G2PW](https://github.com/GitYCC/g2pW) | Apache-2.0 | `frontend/GPT_SoVITS/text/g2pw/` (vendored) and the `g2pW.onnx` model distributed separately; see `licenses/G2PW-LICENSE.txt` |
| [GAG - GPT-SoVITS-Api-GUI](https://github.com/AliceNavigator/GPT-SoVITS-Api-GUI) | MIT | GUI bundled in the Windows one-click package (modified fork: https://github.com/KakaruHayate/GPT-SoVITS-Api-GUI); see `licenses/GAG-LICENSE.txt` |

Model weights published at <https://huggingface.co/KakaruHayate/GSV.CPP> are conversions of
GPT-SoVITS pretrained/fine-tuned checkpoints and remain under the upstream project's license.

The text frontend under `frontend/` is a vendored copy of GPT-SoVITS's `GPT_SoVITS/text`
(MIT). Its G2PW components (`text/g2pw/`, and the `g2pW.onnx` model distributed separately on
Hugging Face) come from the G2PW project and are Apache-2.0 licensed.

## v4Soul integration

- [GSV.CPP upstream](https://huggingface.co/KakaruHayate/GSV.CPP) Windows 0.1.0 and cumulative patch 0.1.3. The bundled engine and ggml DLLs were rebuilt for the startup voice option.
- [Node.js](https://nodejs.org/) v24.18.0. See [Node.js license](licenses/Node.js-LICENSE.txt).
- [GSV.CPP license](licenses/GSV.CPP-LICENSE.txt).
