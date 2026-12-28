# Engines and servers

Basalt, ninfer, NInfer-all, llama.cpp, strata-relic, and servers you already have

[Back to README](../README.md) · [All docs](README.md)

## Which one

| Engine | Model files | Good for |
| --- | --- | --- |
| [Basalt](https://github.com/jesdga95/basalt) | `.basalt` | The fastest on RTX 50 cards. Can keep parts of large models in RAM |
| [ninfer](https://github.com/natpate/ninfer-windows) | `.ninfer` | Qwen3.8 and Qwen3.6 |
| [NInfer-all](https://github.com/iamwavecut/ninfer-all) | `.ninfer` | A fork of ninfer that also runs Qwen4 and DeepSeek |
| [llama.cpp](https://github.com/ggml-org/llama.cpp) | `.gguf` | Any card, or none. Has the most models by far |
| [strata-relic](https://github.com/KyokoTanaami/strata-relic) | `.gguf`, one model | Qwen4 35B GSQ-RCO with DFlash 2, on NVIDIA cards from the RTX 20 and GTX 16 on |

You can install several and use them side by side.

## Install and update

*Install* and *Update* on the *Engines* page load the maker's release from GitHub, check its SHA-256 and unpack it in `%LOCALAPPDATA%\ModelLauncher\engines`. Each version has a folder of its own, so a running server is not touched. The new version is used from the next start, and the one before is kept to go back to.

- **Basalt** also gets its Python environment, made with [uv](https://docs.astral.sh/uv/). Without uv on the `PATH`, the app loads its own. It needs cuBLAS from NVIDIA's CUDA 13 toolkit, which is not installed for you. *Check this PC* says whether that or anything else is missing.
- **NInfer-all** has several builds; the one for your card is picked.
- **llama.cpp** comes with NVIDIA's CUDA files. Without an NVIDIA card, its Vulkan build is installed, for cards from AMD and Intel. It decides itself how much of a model goes on the card; the rest runs from RAM, which is slower.
- **strata-relic** is only an engine, without a server. The app also loads the server from the release of [Strata](https://github.com/Niko1221/Strata) that the engine was made from, into the folder `control` of the engine.

To use a copy that you unpacked yourself, set its folder under *Use engines you have unpacked yourself*. *Use my own copy* goes back to it when the app has a version of its own. For Basalt, run `uv sync` in its folder first.

## strata-relic

It runs Qwen4 35B A3B in the GSQ-RCO version and nothing else. It needs three files: the model, its n-gram table, and for drafting the DFlash 2 file. [Get models](models.md#files-of-strata-relic) finds them.

- **The first start prepares the model**, once. This makes a copy in the layout that the engine reads, in the folder `prepared` beside the model, and takes about 14 GB more. The copy moves with the model and is deleted with it.
- **RAM**: it keeps as much of the n-gram table in RAM as there is room for. On a PC with 64 GB, free RAM went from about 30 to 6 GB. `--ple-ram-heads 0` in *Extra options* reads the table from the SSD, and the server then took about 12 GB.
- It reads text only, and answers one request at a time.

## What the app tells them

The server log starts with the full command. Besides the settings of the preset, the app always gives these:

| Engine | Option | Why |
| --- | --- | --- |
| all | `--host 127.0.0.1` | Only this computer can reach the engine |
| Basalt | `--fit-max-tokens` | Shortens an answer to what is left of the context, in place of an error |
| Basalt | `--totals-file` | Keeps the totals of its web page over a restart |
| ninfer, NInfer-all | `--prefill-chunk 4096` | Reads a long new prompt about 13% faster than the default |
| ninfer, NInfer-all | `--max-shared-prefixes 16` | Agents with the same system prompt do not push out each other's |
| ninfer, NInfer-all | `--default-max-tokens 32768` | For requests that name no limit |
| llama.cpp | `--kv-unified` | Else each request only gets its part of the context |
| strata-relic | `--fit-max-tokens` | As for Basalt; given to its server, as is the address |

*Extra options* in a preset come after these and win over them.

## Servers you already have

A model on a server that something else runs can be a preset too, and apps then reach it at the usual address under the usual name.

1. The *Engines* page finds [Ollama](https://ollama.com) (port 11434) and [LM Studio](https://lmstudio.ai) (port 1234) while they run on this computer. For others, enter the address up to the port, such as `http://192.168.1.5:11434`, and a key if they ask for one.
2. Press *Connect*, then *Models*, and *Create preset* on the one you want.

- *Start server* only connects to it, and *Stop* leaves it running. Its model is loaded and kept as that server does.
- *Context* and *Vision* only say what your apps are told.
- Only `http` addresses work, so the way to another computer is not encrypted. The key is kept in Windows' Credential Manager.
- The server has to speak the OpenAI API, with its list of models at `/v1/models`.
