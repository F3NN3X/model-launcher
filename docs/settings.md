# Settings and files

The settings, activity, `config.toml`, and what is stored where

[Back to README](../README.md) · [All docs](README.md)

## Settings

Changes are saved as you make them.

| Tab | Setting | What it does |
| --- | --- | --- |
| General | Model Launcher | The version, and installing a newer one |
| General | Look | Dark, light, or the one Windows uses |
| General | Start with Windows | Opens the app in the tray when you sign in |
| General | Start the server with the app | Runs the preset selected last |
| General | Get started | Opens the first steps again |
| General | Report for a problem | Copies versions, the card, the preset and the end of the log |
| General | Presets in a file | [Export and import](presets.md#sharing-presets) |
| Server | Port | Where apps find the models, 8081 at first |
| Server | Start the server when an app asks | [Starting on request](serving.md#starting-on-request) |
| Server | Keep the PC awake while a model answers | No sleep in the middle of a long task, and up to five minutes longer. The screen may still go off |
| Server | Let other devices use the model | [Other devices](serving.md#other-devices) |
| Downloads | Downloads at the same time, Speed limit | For all downloads together |
| Downloads | Access token | For [models that need one](models.md#models-that-need-a-token) |

## Activity

- **Usage** adds up requests, tokens and speed per day and preset. Only numbers are kept, on this computer, not what was asked or answered. Tests are not counted, nor are servers that this app does not run. *Clear…* deletes them.
- **Server log** has the last 5,000 lines of the engine, starting with its command.
- **Requests** shows why an app is slow or fails. While *Watch requests* is on, it lists the last 50 with their size, tokens, time and error. Nothing of it is saved, and it is off again when you close the app. An error may quote a part of what was asked.

### The live window

*Live window* in the bar at the bottom or in the tray menu opens a small window beside your work. It has the last question, the answer while it is written, the log, and below them the speed, the tokens, the time and the video memory in use. Half a minute after an answer the log takes its place. The number of tokens is an estimate until the answer is complete.

Questions and answers are read only while this window is open, are kept in memory, and are gone when you close it.

## What is stored where

Everything of the app is in `%LOCALAPPDATA%\ModelLauncher`:

| File or folder | What it holds |
| --- | --- |
| `config.toml` | Settings and presets |
| `engines\` | The engines that the app installed, a folder for each version |
| `usage.json` | The numbers under *Usage* |
| `origins.json` | Where models came from, to find newer versions |
| `hub-files.json`, `hub-formats.json` | Sizes and formats of files on Hugging Face, so they are not asked for again |
| `templates\` | Chat templates from the pages of models |
| `claude-code.json`, `aider-models.json` | What Claude Code and Aider are given when they are opened from here |
| `relic.py` | Starts strata-relic; written anew at each start |
| `strata_run.py`, `strata\` | Asks Strata for models and starts it; what Strata remembers |
| `updates\` | The installer of a newer version |

Elsewhere:

| Place | What it holds |
| --- | --- |
| Windows' Credential Manager, names starting with `ModelLauncher/` | The Hugging Face token, the key for other devices, and keys of other servers |
| `.model-launcher` in a models folder | Downloads and moves that are not finished |
| `prepared` in strata-relic's models folder | The copy of a model in the layout that the engine reads, about 14 GB |
| `totals-*.json` in Basalt's models folder | The totals on Basalt's own page |
| The settings of your [apps](apps.md) | The entry named `local`, and a copy from before the first change |
| `HKCU\Software\Microsoft\Windows\CurrentVersion\Run` | *Start with Windows* |

### What leaves this computer

What you ask a model stays here, unless the preset uses a server on another computer. The app asks GitHub for new versions of itself and of the engines, and Hugging Face for lists, files and newer versions of models.

*Copy report* takes out keys, tokens and your user name, but look it over before you post it.

## config.toml

The app writes this file, and everything in it can be set in the window. Close the app before you change it by hand, as it writes over it. A file that cannot be read is never written over; the window says what is wrong with it, and changes are not saved until it is fixed and the app started again.

| Key | Default | Meaning |
| --- | --- | --- |
| `port` | `8081` | Where apps find the models |
| `model_id` | `"local-model"` | The name that presets share. `"qwen-local"` in a file from before it could be changed |
| `models_folder` | none | One folder for all models |
| `model_folders` | none | More folders to look in, each with `engine` and `path` |
| `basalt_dir`, `ninfer_dir`, `ninfer_all_dir`, `llama_dir`, `relic_dir`, `strata_dir` | `C:\basalt` and so on | Your own copies of the engines |
| `basalt_models_dir` | `C:\basalt-models` | Basalt's models, without one folder for all |
| `managed` | none | Versions in use that the app installed, each with `engine` and `version` |
| `on_demand` | `false` | Start the server when an app asks |
| `idle_stop_secs` | `900` | When to stop it then; 0 for never |
| `keep_awake` | `true` | No sleep while a model answers |
| `share` | `false` | Let other devices use the model |
| `theme` | `"system"` | `"system"`, `"dark"` or `"light"` |
| `downloads_at_once` | `2` | Downloads at the same time |
| `download_limit` | `0` | MB/s for all together; 0 for no limit |
| `start_server` | `false` | Start the selected preset with the app |
| `skipped_apps` | none | Apps that are left alone |
| `selected`, `last_run`, `claude_folder`, `knows_guide`, `knows_tray` | | What the app remembers |

A preset is a `[[presets]]` table:

```toml
[[presets]]
name = "Qwen4 35B"
engine = "basalt"            # basalt, ninfer, ninfer-all, llama-cpp, relic, strata or other
model = "Some-Model.basalt"  # a file name in the engine's models folder
context = 262144
kv = "nvfp4"
vision = "dynamic"           # or "off"
drafter = "dflash2"          # dflash2, mtp, off, file or own
ngram_table = "direct"       # or "ram"
ram_cap_gib = 10             # 0 leaves it to Basalt
idle_unload_secs = 0         # 0 for never
parallel = 2                 # requests at once
extra_options = ""
own_id = "my-model"          # only to run beside the others
```

What is left out has its default. A preset for a server you already have uses the engine `other` and names its address in `server`.
