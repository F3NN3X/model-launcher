# Model Launcher

**Runs local language models on Windows and keeps your coding tools pointed at them.**

Pick a preset, press *Start server*, and any app that speaks the OpenAI or Anthropic API can use the model at `http://127.0.0.1:8081/v1`, always under one name that you choose. Several models can run side by side, each under a name of its own.

[Download](https://github.com/F3NN3X/model-launcher/releases/latest) | [Docs](docs/README.md) | [Troubleshooting](docs/troubleshooting.md) | [API](docs/api.md) | [Changelog](CHANGELOG.md)

![A preset with its settings, and two models running](docs/preset.png)

| Get models | Light look | Help |
| --- | --- | --- |
| ![Models from Hugging Face, coloured by whether they run on this PC](docs/get-models.png) | ![The models on this computer](docs/models-light.png) | ![The Help page with its topics](docs/help.png) |

## What it does

- [Installs and updates the engines](docs/engines.md) that run the models, or uses copies you have
- [Finds models on Hugging Face](docs/models.md#get-models), shows which run on your PC, and downloads them
- [Presets](docs/presets.md) with the best settings for each model and your PC, and only the settings it takes
- [Keeps your apps up to date](docs/apps.md): OpenCode, pi, Zed, VS Code, Continue and Cline follow when you switch models. Claude Code and Aider open on the model
- [Several models at once](docs/serving.md#several-models-at-once), behind one address
- [Starts a model when an app asks](docs/serving.md#starting-on-request), and stops it when nobody does
- [Tests](docs/presets.md#tests) how fast a model is and whether it can do what coding tools need, and finds the fastest settings
- [Code search](docs/serving.md#code-search) with an embedding model beside the one you chat with
- [Other devices](docs/serving.md#other-devices) in your network can use the model, with a key
- [Shows why an app is slow or fails](docs/settings.md#activity), without saving what was asked
- [Live window](docs/settings.md#the-live-window) with the answer as it is written, the log, the speed and the video memory
- Help inside the app for every feature, with a search

## Engines

- [Basalt](https://github.com/jesdga95/basalt), for `.basalt` models
- [ninfer-windows](https://github.com/natpate/ninfer-windows), for `.ninfer` models
- [NInfer-all](https://github.com/iamwavecut/ninfer-all), a fork that also runs Qwen4
- [llama.cpp](https://github.com/ggml-org/llama.cpp), for `.gguf` models, on any card or without one
- [strata-relic](https://github.com/KyokoTanaami/strata-relic), for Qwen4 35B GSQ-RCO
- [Strata](https://github.com/Niko1221/Strata), for its own list of models, also ones that are larger than the video memory

A model on a server you already have, such as [Ollama](https://ollama.com), [LM Studio](https://lmstudio.ai) or one on another computer, can be a preset too.

## Install

Get the `-setup.exe` of the newest [release](https://github.com/F3NN3X/model-launcher/releases/latest) and run it. It installs for you alone and needs no administrator rights. It is not signed, so Windows may warn about it the first time.

**The first start of a server adds an entry to the settings of the coding tools you have.** It leaves a copy of each file, and you can switch every app off. [Apps](docs/apps.md) lists the files.

More in [Getting started](docs/getting-started.md).

## Documentation

- [Getting started](docs/getting-started.md): Install, the first model, starting and stopping, the tray
- [Presets](docs/presets.md): Every setting of a preset, and the tests
- [Models](docs/models.md): Finding, downloading, moving and updating models
- [Engines and servers](docs/engines.md): The engines, and servers you already have
- [Serving](docs/serving.md): Several models, starting on request, code search and other devices
- [Apps](docs/apps.md): What is kept up to date in which file
- [Settings and files](docs/settings.md): The settings, `config.toml`, and what is stored where
- [Troubleshooting](docs/troubleshooting.md): What to do when something does not work
- [API](docs/api.md): How a model is picked, and the errors
- [How it works](docs/how-it-works.md): The parts of the program, and the limits
- [Development](docs/development.md): Build, test and release

## License

[MIT](LICENSE)
