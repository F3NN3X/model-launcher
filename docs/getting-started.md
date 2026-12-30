# Getting started

Install, the first model, starting and stopping, and the tray

[Back to README](../README.md) · [All docs](README.md)

## What you need

- Windows 10 version 1809 or newer, or Windows 11, on x64
- A graphics card helps a lot. Basalt, the ninfers and strata-relic need one from NVIDIA; llama.cpp also runs on cards from AMD and Intel, or without one. Strata has engines for cards from NVIDIA, AMD and Intel.
- Room on a drive: models take from under 1 GB to well over 100 GB

## Install

Get `model-launcher-X.Y.Z-setup.exe` from the newest [release](https://github.com/F3NN3X/model-launcher/releases/latest) and run it. It installs for you alone and needs no administrator rights. It is not signed, so Windows may warn about it the first time.

The app looks for a newer version when it starts. The sidebar then shows *Update* beside *Settings*, where *Install* loads and installs it. That stops a running server first. A copy that you built yourself is told of new versions too, but has to be replaced by hand.

## The first model

The first start opens *Get started*:

1. **Folder**: Keep all models in one folder, or leave it empty so that each engine has its own.
2. **Engine**: The program that runs the models. The app suggests one for your card and installs it.
3. **Model**: A few popular ones that fit your card. Pick one to download it.
4. **Start**: Runs it.

*Settings* opens the guide again. You can also do it by hand: install an engine on *Engines*, get a model on *Models*, and make a preset for it.

**The first start of a server edits the settings of the coding tools you have**, so that they find the model. See [Apps](apps.md) for which, and how to leave one alone.

## Starting and stopping

The bar at the bottom is about the preset you look at.

- **Start server** checks the engine, the model and the port, then starts it. If the preset probably does not fit in the video memory, it asks first.
- **Switch to …** shows when another preset runs. **Restart to apply** shows when you changed the one that runs.
- **Stop** asks the engine to end, so it can finish its work. It is ended by force after 30 seconds, or at once while it still loads.
- **Open chat page** opens the engine's own web page, to try the model without an app.
- A server that worked and then crashed is started again, once. If it ends again within ten minutes it stays off, and the bar says why.

The bar also shows the speed while a model answers, the video memory in use on the first NVIDIA card, and the free RAM. You get a warning when less than 3 GiB of RAM is free.

## The tray

Closing the window leaves the app and its server running in the tray. Click the icon to get the window back. Its menu starts and stops the server, switches presets, opens the [live window](settings.md#the-live-window), and has *Quit*, which ends the server too.

Only one copy runs at a time. Starting it again shows the window of the first.

| Option | What it does |
| --- | --- |
| `--start` | Starts the preset selected last, also in a copy that already runs |
| `--hidden` | Opens in the tray, as *Start with Windows* does |

## Uninstall

Quit the app from the tray, then remove it in Windows' settings. Your models stay, and so do the settings and the engines in `%LOCALAPPDATA%\ModelLauncher`, and the `local` entries in your apps. [What is stored where](settings.md#what-is-stored-where) lists them.
