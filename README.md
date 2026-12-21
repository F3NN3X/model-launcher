# Model Launcher

A small Windows app that runs local language models and keeps your coding tools
pointed at them. Pick a preset, press *Start server*, and any app that speaks
the OpenAI or Anthropic API can use the model at `http://127.0.0.1:8081/v1`,
always under the name `qwen-local`.

It starts servers you have installed yourself:

- [Basalt](https://github.com/jesdga95/basalt), for `.basalt` models
- [ninfer-windows](https://github.com/natpate/ninfer-windows), for `.ninfer`
  models
- [NInfer-all](https://github.com/iamwavecut/ninfer-all), a fork that also runs
  Qwen4

The defaults were measured on an RTX 5090 with 64 GB of RAM. The UI is
[gpui](https://github.com/zed-industries/zed) with
[GPUI Kit](https://github.com/longbridge/gpui-kit).

## Using it

First set the engines' folders in *Settings*. Then choose a model in a preset.

- **Presets** hold a model and its settings, such as context, KV cache, drafting
  and vision. The settings shown depend on the model's engine. Changes are saved
  as you make them and used at the next start.
- **The mark** beside a preset tells its engine: Basalt, ninfer or NInfer-all.
- **Models** are the files directly in each engine's models folder, and in the
  folders you moved some to. A new file shows up when you return to the window.
- **Start server** checks the engine, the model and the port first. With a server
  running, selecting another preset turns the button into *Switch to …*, and
  changing the running one offers *Restart to apply*.
- **Stop** presses Ctrl+C for the engine, so it can finish its work. It is ended
  by force after 30 seconds, or at once while it still loads.
- **Unload when idle** (Basalt) frees the video memory after a while without
  requests. The next request waits while the model loads again.
- **The bar below** shows the speed while a model answers, the video memory of
  the first NVIDIA card and the free RAM. You get a warning when less than 3 GiB
  of RAM is free.

Closing the window leaves the app and its server running in the tray. Its menu
starts, stops and switches presets, and is where you quit. If the app crashes,
Windows ends the server with it, so no video memory stays taken.

Only one copy runs at a time; starting it again shows the first one's window.

| Option | What it does |
| --- | --- |
| `--start` | Starts the preset selected last, also in a copy that already runs |
| `--hidden` | Opens in the tray, as *Start with Windows* does |

## Models

The *Models* page lists the model files with their size and presets. *New preset*
makes one with the defaults of the model's engine.

- **Get models** searches [Hugging Face](https://huggingface.co) for models made
  for an engine, most downloaded first. Files go to that engine's models folder.
- A download can be paused, and carries on after the connection or the app was
  gone. The file only gets its name once its SHA-256 is right; until then it is
  in `.model-launcher` inside the models folder.
- **Move** takes a model to any folder, also on another drive. Its presets keep
  working. The original is deleted once the copy is complete.
- **Delete** removes the file for good, not to the Recycle Bin.
- A file the running server uses can be neither moved nor deleted.
- Qwen4 on NInfer-all needs an n-gram table in a file of its own. *Find table*
  searches for one; with several, the largest one that fits the model is used.

Which of the two ninfers a `.ninfer` model is for is read from its name and tags,
so a few may be listed under the wrong one.

## Settings

Some settings give way to others. A context of 1,048,576 always uses the nvfp4 KV
cache, and so does bf16 above 150,000 tokens, because nothing larger fits on a
32 GB card.

Settings live in `%LOCALAPPDATA%\ModelLauncher\config.toml`. A file that cannot
be read is never written over; the window says what is wrong with it.

## Apps

Other apps need one entry whatever model runs. The *Apps* page keeps that entry
up to date in the apps switched on there, at every start or with *Update now*:

| App | File | Entry |
| --- | --- | --- |
| OpenCode | `~/.config/opencode/opencode.json` | `provider.local` |
| pi | `~/.pi/agent/models.json` | `providers.local` |
| Zed | `%APPDATA%\Zed\settings.json` | `language_models.openai_compatible.local` |
| VS Code | `%APPDATA%\Code\User\chatLanguageModels.json` | the provider named `local` |

All four are switched on at first, so **the first start edits the files of those
you have**. The entry carries the port, the context and whether images work. It
belongs to this app, so changes made to it by hand are replaced; nothing else in
the file is touched. The first change leaves a copy beside it, ending in
`.before-model-launcher`. An app without its file is left alone.

- Zed asks for a key for the address once. Any text works.
- OpenCode reads its settings when it starts, so restart it after a change.
- For Claude Code, set `ANTHROPIC_BASE_URL` to `http://127.0.0.1:8081`,
  `ANTHROPIC_AUTH_TOKEN` to any text and `ANTHROPIC_MODEL` to `qwen-local`.

The server only listens on this computer and asks for no key.

## Build

Needs Windows, and Rust 1.100 or newer with the MSVC toolchain.

```powershell
$env:RUSTC_WRAPPER = ''   # sccache fails on gpui-component (os error 206)
cargo build --release     # target\release\model-launcher.exe
cargo test
```

To click through and screenshot a debug build from a script, use the kit's
driver, which reads one command per line:

```powershell
$env:GPUI_KIT_DRIVER = 'stdin'
"wait 1000`nscreenshot shot.png" | cargo run --features driver
```

Set `MODEL_LAUNCHER_HOME` to a folder to have a debug build use it in place of
your home folder, for its own settings and those of the other apps. It then also
runs beside a normal copy.

## Code

| File | What it does |
| --- | --- |
| `src/engine.rs` | The engines |
| `src/preset.rs` | A preset and the choices for each setting, with their texts |
| `src/packs.rs` | Finds models; names and abilities of the known ones |
| `src/hub.rs` | Searches Hugging Face and reads files from it |
| `src/transfer.rs`, `src/jobs.rs` | Downloads and moves, and the list of them |
| `src/launch.rs` | Builds an engine's command and checks it can run |
| `src/process.rs` | Runs it in a job object, reads its output, stops it |
| `src/server.rs` | The server's status, speed, log and lifecycle |
| `src/apps.rs` | The `local` entry in other apps' settings |
| `src/config.rs`, `src/files.rs` | The settings file, folders and safe writing |
| `src/tray.rs`, `src/instance.rs`, `src/startup.rs` | Tray, single copy, autostart |
| `src/monitor.rs`, `src/system.rs` | Memory in use, and who holds a port |
| `src/view.rs`, `src/view/` | The window |
| `src/ui.rs` | Colours, type scale and the card and row building blocks |

## License

[MIT](LICENSE)
