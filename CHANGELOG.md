# Changelog

What has changed in Model Launcher. The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and versions follow [Semantic Versioning](https://semver.org/). A release takes the section of its version as its notes.

## [Unreleased]

## [0.7.0] - 2026-12-30

### Added

- **Strata**, with its own list of models under *Get models*: 15 families from Qwen, Meta, Mistral, DeepSeek, Tencent and others, in over 100 versions, also ones that are larger than the video memory. It loads a model with its engine, image reader and drafter, and picks the settings for your card

## [0.6.0] - 2026-12-28

### Added

- **strata-relic** for Qwen4 35B GSQ-RCO with DFlash 2. The app installs it with the server it needs, and prepares the model at the first start
- **Live window**: a small window with the question, the answer as it is written, the log, the speed and the video memory. It reads requests only while it is open, and saves nothing
- Guides in `docs`, this changelog, and a shorter README
- Releases tell what is new, from this changelog

### Fixed

- The Help said that *Cut off* under *Requests* means that the app or you ended the request. It means that the answer came to the limit that the app or the context gave

## [0.5.0] - 2026-12-22

### Added

- **Help** under *Settings*: every feature by topic, with a search and buttons that lead to the settings
- **Code search**: embedding models on llama.cpp run beside the model you chat with. Continue is set up for them
- **Coding test**: whether a model can do what coding tools need, such as calling tools, writing JSON, editing files and finding facts
- **Fastest settings** of a preset, found by trying drafters, KV caches and contexts
- **Watch requests**: the last 50, to see why an app is slow or fails. Nothing of it is saved
- LoRA adapters for llama.cpp
- The PC stays awake while a model answers

### Changed

- The speed test repeats and takes the middle, as the numbers differ from run to run

### Fixed

- A model file that is replaced by one of the same size in the same moment is read again

## [0.4.0] - 2026-12-22

### Added

- **llama.cpp** for `.gguf` models, with image readers and draft models
- **Several models at once**: a preset with a model id of its own runs beside the others
- **Servers you already have**: presets for models on Ollama, LM Studio or another OpenAI server
- Choose the model id that apps use; the apps follow when it changes
- Continue and Cline are kept up to date, and Aider opens on the model
- Sampling and chat template from a model's page
- The release run can sign with SignPath once it is set up, and writes the manifests for winget

### Changed

- The app always holds the server's port and passes requests on by model, so the engines have ports of their own
- Fewer settings at a time: rare ones are under *More settings*, the log and usage are on one page, and the settings have tabs

### Fixed

- Choosing the folder of llama.cpp no longer changes that of NInfer-all

## [0.3.1] - 2026-12-22

### Fixed

- Presets for Basalt models other than Qwen4, such as Mistral 5 Nano, refused to start ("unknown argument: --ple-io"). The kind of model is now read from its file, and only what it accepts is shown and passed on
- Presets that their model cannot run are corrected

### Added

- *Recommended settings* for the model and the PC
- A RAM limit of 0 leaves the amount to Basalt

## [0.3.0] - 2026-12-22

The first version that was published.

### Added

- A guide for the first start, with an engine and models that fit the card
- Start the server when an app asks, and stop it when nobody does
- A warning before a start that probably does not fit, with settings that do
- Update a model in place, so its presets stay as they are
- Create a preset, and start it, from a finished download
- Downloads wait in a line, with a number at once, an order and a speed limit
- Usage per day and preset; only numbers are kept
- A QR code for other devices, a light look, and a report without private data

## 0.1.0 - 2026-12-22

Not published.

### Added

- Presets for Basalt, ninfer and NInfer-all, and a server to start, stop and switch from the window or the tray
- OpenCode, pi, Zed and VS Code are kept pointed at the model, and Claude Code opens on it
- Browse Hugging Face, see what runs on this PC, download, move and delete models, and keep them in one folder
- Install and update the engines, with the version before kept
- Start again after a crash, a speed test, and a second port with a key for other devices
- Export and import of presets, and an installer that GitHub builds

[Unreleased]: https://github.com/F3NN3X/model-launcher/compare/v0.7.0...HEAD
[0.7.0]: https://github.com/F3NN3X/model-launcher/compare/v0.6.0...v0.7.0
[0.6.0]: https://github.com/F3NN3X/model-launcher/compare/v0.5.0...v0.6.0
[0.5.0]: https://github.com/F3NN3X/model-launcher/compare/v0.4.0...v0.5.0
[0.4.0]: https://github.com/F3NN3X/model-launcher/compare/v0.3.1...v0.4.0
[0.3.1]: https://github.com/F3NN3X/model-launcher/compare/v0.3.0...v0.3.1
[0.3.0]: https://github.com/F3NN3X/model-launcher/releases/tag/v0.3.0
