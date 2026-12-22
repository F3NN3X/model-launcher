# Model Launcher

A small Windows app that runs local language models and keeps your coding tools
pointed at them. Pick a preset, press *Start server*, and any app that speaks
the OpenAI or Anthropic API can use the model at `http://127.0.0.1:8081/v1`,
always under one name that you choose. Several models can run side by side, each
under a name of its own.

![A preset with its settings, and two models running](docs/preset.png)

| Get models | Light look |
| --- | --- |
| ![Models from Hugging Face, coloured by whether they run on this PC](docs/get-models.png) | ![The models on this computer](docs/models-light.png) |

It installs and updates the servers for you, or uses copies you have:

- [Basalt](https://github.com/jesdga95/basalt), for `.basalt` models
- [ninfer-windows](https://github.com/natpate/ninfer-windows), for `.ninfer`
  models
- [NInfer-all](https://github.com/iamwavecut/ninfer-all), a fork that also runs
  Qwen4
- [llama.cpp](https://github.com/ggml-org/llama.cpp), for `.gguf` models, on any
  card or without one

A model on a server you already have, such as [Ollama](https://ollama.com),
[LM Studio](https://lmstudio.ai) or one on another computer, can be a preset too.

The defaults were measured on an RTX 5090 with 64 GB of RAM. The UI is
[gpui](https://github.com/zed-industries/zed) with
[GPUI Kit](https://github.com/longbridge/gpui-kit).

## Install

Get the `-setup.exe` of the newest
[release](https://github.com/F3NN3X/model-launcher/releases), if there is one yet,
or [build it](#build). It installs for you alone and needs no administrator
rights. It is not signed, so Windows may warn about it the first time.

The app looks for a newer version of itself when it starts. *Settings* offers to
install it, which stops a running server first.

## Using it

The first start opens *Get started*, which suggests an engine and a few models that
fit your card, and starts the first one. *Settings* opens it again. You can also do
it by hand: install an engine on the *Engines* page or set the folder of your own
copy there, get a model on the *Models* page and choose it in a preset.

*Help*, under *Settings*, explains every part of the app, can be searched, and leads to the
settings it is about.

- **Presets** hold a model and its settings, such as context, KV cache, drafting
  and vision. The settings shown depend on the model's engine, and those that few
  need are under *More settings*. Changes are saved as you make them and used at
  the next start.
- **The mark** beside a preset tells its engine: Basalt, ninfer,
  NInfer-all, llama.cpp or another server.
- **Models** are the files directly in each engine's models folder, and in the
  folders you moved some to. A new file shows up when you return to the window.
- **Start server** checks the engine, the model and the port first. With a server
  running, selecting another preset turns the button into *Switch to …*, and
  changing the running one offers *Restart to apply*.
- **Settings follow the model.** Basalt's and llama.cpp's models each take other
  settings, which the app reads from the model file. It lists only what the model accepts, and a new
  preset starts with what suits the model and your PC. *Recommended settings* goes
  back to that.
- **Will probably not fit** shows on a preset that needs more video memory than the
  card has or other apps leave free, and *Start server* asks first. *Use settings
  that fit* picks a smaller KV cache, then a shorter context. It is an estimate.
- **Stop** presses Ctrl+C for the engine, so it can finish its work. It is ended
  by force after 30 seconds, or at once while it still loads.
- **After a crash** a server that had been working is started again, once. If it
  ends again within ten minutes, it stays off and the bar says why.
- **Speed**, under *Tests* on a preset, has the model read a long prompt and write a long
  answer, up to five times, and takes the middle. The result is kept with the preset, and shown beside those of the
  others. The test is the same for all, so the numbers can be compared. It needs a
  context of 16,384 tokens or more.
- **Coding** gives the model ten small tasks of the kinds that coding tools
  do all the time: calling tools, writing JSON, editing a file and finding a fact in
  a long prompt. It shows how many went well and what went wrong. A model that writes
  fast can still fail here, and is then likely to fail in OpenCode or Claude Code too. It does not
  say how clever a model is.
- **Fastest settings** tries the drafters, KV caches and a longer and a
  shorter context, with a start and a speed test for each, and shows what each came
  to. Speeds differ from start to start, so those within 12% count as the same, and the
  one with the longest context is marked. Nothing changes until you press *Use*, and the server then goes back to what ran
  before. It takes some minutes.
- **Unload when idle** (Basalt) frees the video memory after a while without
  requests. The next request waits while the model loads again.
- **The bar below** shows the speed while a model answers, the video memory of
  the first NVIDIA card and the free RAM. You get a warning when less than 3 GiB
  of RAM is free.

- **The PC stays awake** while a model answers, so a long run of an agent does not
  end in sleep. *Settings* has a switch for it.
- **Activity** has the server's log, and adds up requests, tokens and speed per day and preset. Only numbers are
  kept, on this computer, not what was asked or answered.

- **Requests**, a tab there, shows why an app is slow or fails. While *Watch requests*
  is on, it lists the last 50 with their size, tokens, time and error. Nothing of it
  is saved, and it is off again when you close the app. An error may quote a part of
  what was asked.

Closing the window leaves the app and its server running in the tray. Its menu
starts, stops and switches presets, and is where you quit. If the app crashes,
Windows ends the server with it, so no video memory stays taken.

Only one copy runs at a time; starting it again shows the first one's window.

| Option | What it does |
| --- | --- |
| `--start` | Starts the preset selected last, also in a copy that already runs |
| `--hidden` | Opens in the tray, as *Start with Windows* does |

## Several models at once

Presets share one name, the *Model id* on the *Apps* page, so starting one takes the
place of the other. A preset with a *Model id* of its own, under *More settings*, runs
beside them instead.

- All are at the same address. The `model` in a request picks one, and a name that
  nobody has gets the model with the shared name.
- The list of models at `/v1/models` has those that run, or all of them when they
  start on request. The apps below get an entry for each.
- The bar below shows the preset you look at, and the others under *Also running*,
  each with a button to stop it.
- They share the memory of the card. *Start server* asks first when the others leave
  too little.

## Searching code

Some apps find code by its meaning, with a small model that turns text into numbers
(an embedding model). llama.cpp runs those too. In *Get models*, choose llama.cpp,
*More filters* and *Makes code searchable*, for example Qwen3 Embedding 0.6B.

- Its preset gets a *Model id* of its own, `local-embed`, so it runs beside the model
  you chat with. The app sees from the file what kind of model it is.
- Continue is set up to use it. Other apps ask for `local-embed` at
  `/v1/embeddings`. The apps that only chat are not told of it.

## Servers you already have

The *Engines* page finds Ollama and LM Studio while they run on this computer. For
others, enter the address and *Connect*, with a key if they ask for one. *Models*
then makes a preset of one of theirs, which your apps use like any other.

- *Start server* only connects to it, and *Stop* leaves it running. Its model is
  loaded and kept as that server does.
- *Context* and *Vision* only say what your apps are told.
- Only `http` addresses work, so the way to another computer is not encrypted. The
  key is kept in Windows' Credential Manager.

## Starting on request

With *Start the server when an app asks* in *Settings*, the server need not run all
the time. A request starts the preset with the name it asks for; of those that share
one, the preset that ran last. *Stop it when nobody asks* ends it again and frees
the memory.

- The first request waits while the model loads. That can take a minute or more for
  a large model, and an app with a short time limit may give up; the next request
  then finds it running.
- Only requests that need the model start it. The list of models is answered
  without, and web pages cannot start it.
- When the card has no room for another model, the one not used for longest is
  stopped. One that is answering is waited for.
- After *Stop* by hand it stays off until you start it.
- Model Launcher has to run, which it also does in the tray.

## Engines

The *Engines* page shows the version in use and the newest one. *Install* and
*Update* load the maker's release from GitHub, check its SHA-256 and unpack it in
`%LOCALAPPDATA%\ModelLauncher\engines`. Each version has a folder of its own, so a
running server is not touched. The new version is used from the next start, and
the one before is kept to go back to.

- Basalt also gets its Python environment, made with
  [uv](https://docs.astral.sh/uv/). Without uv on the `PATH`, the app loads its own.
- Basalt needs cuBLAS from NVIDIA's CUDA 13 toolkit, which is not installed for
  you. *Check this PC* says if it, or anything else, is missing.
- NInfer-all has several builds; the one for your card is picked.
- llama.cpp comes with NVIDIA's CUDA files. Without an NVIDIA card the app installs its
  Vulkan build, which runs on cards from AMD and Intel. How much of a model goes on
  the card is left to llama.cpp; the rest runs from RAM, which is slower.
- *Extra options* in a preset are added to the engine's command, for anything the
  app has no setting for.
- The app itself listens at the server's address and passes requests on. The engines
  have ports of their own, from two above it.

## Models

The *Models* page lists the model files with their size and presets. *New preset*
makes one with the defaults of the model's engine.

- **One folder for all models** can take the place of the engines' own. It has the
  subfolders `basalt`, `ninfer`, `ninfer-all` and `llama.cpp`. *Move them here* then moves the
  models there are; until then they are used from where they were.
- **Get models** lists the models on [Hugging Face](https://huggingface.co) made for
  an engine. Order them by likes, downloads or date, and show only abliterated
  ones, those with an ability, or new ones. This goes by their names and tags.
  Files go to that engine's models folder.
- **Download** on a row loads the model, or shows the files if there are several.
- A few models need access from their makers. For those, add a
  [Hugging Face token](https://huggingface.co/settings/tokens) that may read in
  *Settings*, and ask for access on the model's web page. The token is kept in
  Windows' Credential Manager and only sent to huggingface.co. Without one,
  everything else works.
- **The colours** say how a model runs on this PC: green works, orange might work
  and red does not. *Files* gives the reason. They are worked out from the size of
  the files, the card, the RAM and what the engine can keep in RAM, so they are an
  estimate. A model of a kind the engine does not know can still fail.
- ninfer files come in several formats, which only their first bytes tell. The app
  reads those of the models in view, and marks a file that the engine does not
  load in red.
- There are far too many `.gguf` models to list, so *Get models* shows the first 1,000
  chat models in the chosen order, and the search asks Hugging Face. A model in several
  files is shown, loaded, moved and deleted as one.
- To read images, a `.gguf` model needs a second file with `mmproj` in its name. It is
  downloaded with the model if the repository has one, and used by the models whose
  names start alike.
- A **draft model** makes a `.gguf` model write faster by guessing ahead. It is a small
  file with `dflash`, `dspark` or `eagle3` in its name, or `mtp-` before it. Put it
  beside the model it was made for, with the same name otherwise, and choose
  *Drafting* under *More settings*. An MTP file took Qwen3.5 4B from 270 to 415
  tokens/s here. Some are made for one version of llama.cpp only.
- A **LoRA adapter** changes a `.gguf` model as someone trained it to. Put the `.gguf`
  file of one in llama.cpp's models folder and choose it under *More settings*, which
  lists those made for the same kind of model.
- *Sampling* and *Chat template* under *More settings* take what the makers advise from
  the model's page, or the page of the model it was made from. Sampling is used where
  an app does not say.
- *Newer version* appears on a model when its maker has replaced the file on
  Hugging Face. *Update* loads it in place of the old one, and the presets stay as
  they are. The app knows where it downloaded a model from, and recognises
  others by name and size once they were listed under *Get models*.
- Hugging Face allows 500 requests in five minutes and gives sizes one model at a
  time. Showing only what works checks every model, which can take some minutes
  the first time. The sizes are kept.
- Two downloads run at the same time and others wait; *Load next* puts one first.
  *Settings* has the number and a speed limit for all together.
- A finished download offers *Create preset* and *Create preset and start*.
- A download can be paused, and carries on after the connection or the app was
  gone. The file only gets its name once its SHA-256 is right; until then it is
  in `.model-launcher` inside the models folder.
- **Move** takes a model to any folder, also on another drive. Its presets keep
  working. The original is deleted once the copy is complete.
- **Delete** removes the file for good, not to the Recycle Bin, and the presets
  that run it. It lists those first. *Clean up* does the same for presets whose
  model was deleted in another way.
- A file the running server uses can be neither moved nor deleted.
- Qwen4 on NInfer-all needs an n-gram table in a file of its own. *Find table*
  searches for one; with several, the largest one that fits the model is used.

Which of the two ninfers a `.ninfer` model is for is read from its name and tags,
so a few may be listed under the wrong one.

## Settings

Some settings give way to others. A context of 1,048,576 always uses the nvfp4 KV
cache, and so does bf16 above 150,000 tokens, because nothing larger fits on a
32 GB card.

*Export* writes all presets to a file and *Import* adds those of one. Look at the
extra options of presets from someone else, as they go into the engine's command.

*Look* is dark, light or the one Windows uses.

*Copy report* beside the log and in *Settings* copies what helps with a problem:
versions, the card, the preset and the end of the log. Keys, tokens and your user
name are taken out, but look it over before you post it.

Settings live in `%LOCALAPPDATA%\ModelLauncher\config.toml`. A file that cannot
be read is never written over; the window says what is wrong with it.

## Apps

Other apps need one entry whatever model runs, as presets are served under the same
*Model id* unless they have their own. Choose your own on the *Apps* page. A running server is started again
for it, and the apps below follow, also where OpenCode or Zed has the model picked.
Scripts of your own that name the model have to be changed by hand. The *Apps* page keeps that entry
up to date in the apps switched on there, at every start or with *Update now*:

| App | File | Entry |
| --- | --- | --- |
| OpenCode | `~/.config/opencode/opencode.json` | `provider.local` |
| pi | `~/.pi/agent/models.json` | `providers.local` |
| Zed | `%APPDATA%\Zed\settings.json` | `language_models.openai_compatible.local` |
| VS Code | `%APPDATA%\Code\User\chatLanguageModels.json` | the provider named `local` |
| Continue | `~/.continue/models/model-launcher*.yaml` | a file for each model, also for searching code |
| Cline | `~/.cline/data/settings/models.json` | `providers.local` |

All are switched on at first, so **the first start edits the files of those
you have**. The entry carries the model id, the port, the context and whether images work. It
belongs to this app, so changes made to it by hand are replaced; nothing else in
the file is touched. The first change leaves a copy beside it, ending in
`.before-model-launcher`. An app without its file is left alone.

- Zed asks for a key for the address once. Any text works.
- OpenCode reads its settings when it starts, so restart it after a change.
- In Cline, pick *Local server* as the provider once.

**Claude Code** and **[Aider](https://aider.chat)** open on the model from the *Apps*
page, in a folder you choose. Only that window uses it; your own login and settings
stay as they are.

## Other devices

The engines only listen on this computer and ask for no key. *Let other devices
use the model* in *Settings* opens a second port, one above the server's, for
phones and computers in your network:

- They need the key shown there, as `Authorization: Bearer …` or `x-api-key`. It
  is kept in Windows' Credential Manager. *New key* shuts out all that have the
  old one.
- *QR code* shows the address and the key for a phone to scan. Whoever sees it can
  use the model.
- Only the addresses under `/v1/` are passed on, not the engine's page or
  controls. Requests cannot name files on this computer.
- The connection is **not encrypted**. Use it at home, not in networks you do not
  trust, and do not open the port to the internet.

## Build

Needs Windows, and Rust 1.100 or newer with the MSVC toolchain.

```powershell
$env:RUSTC_WRAPPER = ''   # sccache fails on gpui-component (os error 206)
cargo build --release     # target\release\model-launcher.exe
cargo test
```

A tag such as `v0.5.0`, with the same version in `Cargo.toml`, has GitHub test,
build and publish the installer. To build that yourself, use
[Inno Setup](https://jrsoftware.org/isinfo.php):
`iscc /DVersion=0.5.0 installer\setup.iss`.

GitHub also signs the app and its installer once
[SignPath](https://signpath.org), which is free for open source, has accepted the
project. It needs the variable `SIGNPATH_ORGANIZATION` and the secret `SIGNPATH_TOKEN` in
the repository, and at SignPath a project `model-launcher` with the policy
`release-signing` and the artifact configurations `app` and `installer`. Without the
variable those steps are left out.

Each release run also makes the manifests for winget, as the artifact `winget`. To
hand them in, unpack it and run `wingetcreate submit <folder>`.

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
| `src/family.rs` | What each kind of model accepts and runs best with |
| `src/gguf.rs` | Reads what a `.gguf` model says about itself |
| `src/preset.rs` | A preset and the choices for each setting, with their texts |
| `src/engines.rs` | Installs and updates engines |
| `src/packs.rs` | Finds models; names and abilities of the known ones |
| `src/hub.rs` | Searches Hugging Face and reads files from it |
| `src/advice.rs` | Sampling and chat template from a model's page |
| `src/secrets.rs` | The Hugging Face token and the keys |
| `src/origins.rs` | Where models came from, to find newer versions |
| `src/fit.rs` | Whether a model runs on this PC |
| `src/transfer.rs`, `src/jobs.rs` | Downloads and moves, and the list of them |
| `src/launch.rs` | Builds an engine's command and checks it can run |
| `src/process.rs` | Runs it in a job object, reads its output, stops it |
| `src/server.rs` | The server's status, speed, log and lifecycle |
| `src/bench.rs` | The speed test |
| `src/trial.rs` | The test for coding |
| `src/tune.rs` | Which settings to try, and which are the fastest |
| `src/gate.rs` | Lets other devices in, with the key |
| `src/door.rs` | Stands at the server's address: picks the model, starts it on request |
| `src/request.rs` | Reads and changes the model in a request |
| `src/watch.rs` | What the last requests were like |
| `src/remote.rs` | Servers that this app does not run |
| `src/relay.rs` | Passes requests on, for both of these |
| `src/usage.rs` | Counts requests and tokens per day and preset |
| `src/report.rs` | Takes private things out of a report |
| `src/claude.rs`, `src/aider.rs` | Open Claude Code and Aider on the model |
| `src/preset_file.rs` | Presets in a file of their own |
| `src/updates.rs`, `installer/` | Newer versions of the app, and its installer |
| `src/apps.rs` | The `local` entry in other apps' settings |
| `src/config.rs`, `src/files.rs` | The settings file, folders and safe writing |
| `src/tray.rs`, `src/instance.rs`, `src/startup.rs` | Tray, single copy, autostart |
| `src/monitor.rs`, `src/system.rs` | Memory in use, and who holds a port |
| `src/view.rs`, `src/view/` | The window |
| `src/help.rs` | The texts of the Help page |
| `src/glyphs.rs` | The icons that ship with the app |
| `src/ui.rs` | Colours, type scale and the card and row building blocks |

## License

[MIT](LICENSE)
