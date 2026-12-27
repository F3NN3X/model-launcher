# Apps

OpenCode, pi, Zed, VS Code, Continue, Cline, Claude Code and Aider

[Back to README](../README.md) · [All docs](README.md)

## Kept up to date

The *Apps* page keeps an entry named `local` in the settings of these apps, at every start of a server or with *Update now*:

| App | File | Entry |
| --- | --- | --- |
| OpenCode | `~/.config/opencode/opencode.json` or `.jsonc` | `provider.local` |
| pi | `~/.pi/agent/models.json` | `providers.local` |
| Zed | `%APPDATA%\Zed\settings.json` | `language_models.openai_compatible.local` |
| VS Code | `%APPDATA%\Code\User\chatLanguageModels.json` | the provider named `local` |
| Continue | `~/.continue/models/model-launcher*.yaml` | a file for each model, also for [code search](serving.md#code-search) |
| Cline | `~/.cline/data/settings/models.json` | `providers.local` |

All are switched on at first, so **the first start edits the files of those you have**. Switch an app off on the *Apps* page to leave it alone.

- The entry carries the model id, the address, the context and whether images work.
- It belongs to Model Launcher, so changes made to it by hand are replaced. Nothing else in the file is touched.
- The first change leaves a copy beside the file, ending in `.before-model-launcher`.
- An app that is not on this computer is left alone.

What some of them need once:

- **OpenCode** reads its settings when it starts, so restart it after a change.
- **Zed** asks for a key for the address. Any text works.
- **Cline**: pick *Local server* as the provider.

T3 Code, Orca, Paseo and OpenChamber follow by themselves, as their local models come from OpenCode, pi or Claude Code.

## Changing the model id

All presets are served under one name unless they have their own. Choose it on the *Apps* page and press *Change*. A running server is started again for it, and the apps above follow, also where OpenCode or Zed has the model picked. Scripts of your own that name the model have to be changed by hand.

A model id has up to 64 letters, digits and `. _ - : /`, and starts with a letter or digit.

## Claude Code and Aider

[Claude Code](https://claude.com/claude-code) and [Aider](https://aider.chat) open on the model from the *Apps* page, in a folder you choose. The server has to run. Only that window uses the model; your own login and settings stay as they are.

Give the preset a context of 160,000 or more for long Claude Code sessions.

## Any other app

Enter these where the app takes an OpenAI-compatible server:

| | |
| --- | --- |
| Address | `http://127.0.0.1:8081/v1` |
| Model | the *Model id* on the *Apps* page |
| Key | any text, if the app insists on one |

Both can be copied from the *Apps* page. Apps for the Anthropic API usually want the address without `/v1`. Some examples are in [API](api.md).
