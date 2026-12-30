# Models

Finding, downloading, moving and updating models

[Back to README](../README.md) · [All docs](README.md)

The *Models* page lists the model files on this computer with their size and presets. *New preset* makes one with the best settings for the model. A new file shows up when you return to the window.

![The models on this computer](models-light.png)

## Get models

*Get models…* lists the models on [Hugging Face](https://huggingface.co) that were made for an engine. Choose the engine first, as each runs its own kind of file.

![Models from Hugging Face, coloured by whether they run on this PC](get-models.png)

- **Order** by likes, downloads or date, for this week, this month or all time.
- **Hardware** can hide what does not run on this PC. That checks every model, which can take some minutes the first time. The sizes are kept.
- **More filters** shows only abliterated models or none of them, those with an ability, or those added lately. This goes by names and tags.
- **Download** loads the model, or shows the files if there are several.
- For llama.cpp there are far too many models to list. You see the first 1,000 chat models in the chosen order, and the search asks Hugging Face for others.
- Which of the two ninfers a `.ninfer` model is for is read from its name and tags, so a few may be listed under the wrong one.
- For strata-relic the list is fixed, as it runs one model: the original, an abliterated version, and the pages with the n-gram table and the DFlash 2 file.
- Strata has a [list of its own](engines.md#strata), which is shown once it is installed.

### What the colours mean

| Colour | Meaning |
| --- | --- |
| Green | Works: it fits on the card, with room for a conversation |
| Orange | Might work: it is tight, or a part of it runs from RAM |
| Red | Does not work: too large, or in a format that the engine does not load |

*Files* on a row gives the reason. They are worked out from the size of the files, the card, the RAM and what the engine can keep in RAM, so they are an estimate. A model of a kind that the engine does not know can still fail.

### Models that need a token

A few models need access from their makers. Ask for it on the model's web page, make a [token](https://huggingface.co/settings/tokens) that may read, and save it under *Settings*, *Downloads*, *Access token*. It is kept in Windows' Credential Manager and only sent to huggingface.co. Without one, everything else works.

## Downloads

- Two run at the same time and others wait. *Load next* puts one first. *Settings* has the number and a speed limit for all together.
- *Pause* and *Resume* work at any time, and a download carries on after the connection or the app was gone. *Discard* deletes what was loaded.
- A file only gets its name once its SHA-256 is right. Until then it is in `.model-launcher` inside the models folder.
- A finished download offers *Create preset* and *Create preset and start*.
- Hugging Face allows 500 requests in five minutes. When they are used up, sizes and lists take longer to appear.

## Folders

Each engine looks for models directly in its own models folder, not in folders further down. **One folder for all models** takes the place of those and has a subfolder for each engine:

```
D:\models
├── basalt        .basalt files
├── ninfer        .ninfer files
├── ninfer-all    .ninfer files
├── llama.cpp     .gguf files
├── strata-relic  .gguf, .gguf_file and .pack files
└── strata        kept by Strata; strata-<model>.json stands for a model
```

*Move them here* moves the models there are. Until then they are used from where they were.

## Moving and deleting

- **Move…** takes a model to any folder, also on another drive. Its presets keep working. The original is deleted once the copy is complete.
- Models of Strata cannot be moved.
- **Delete** removes the file for good, not to the Recycle Bin, and the presets that run it. It lists those first, and you can cancel.
- **Clean up…** deletes presets whose model is gone.
- A file that a running server uses can be neither moved nor deleted.
- A model in several files is shown, loaded, moved and deleted as one.

## Newer versions

*Update* appears on a model when its maker has replaced the file on Hugging Face. It loads the new one in place of the old one, and the presets stay as they are. The app knows where it downloaded a model from, and recognises others by name and size once they were listed under *Get models*.

## Files that go with a model

### Draft models and image readers

For llama.cpp, put these beside the model they were made for:

| File | Name | What it does |
| --- | --- | --- |
| Image reader | has `mmproj` in it | Lets the model read images. Downloaded with the model if the repository has one |
| Draft model | has `dflash`, `dspark` or `eagle3` in it, or starts with `mtp-` | Writes faster by guessing ahead. Choose it under *Drafting* |

Both are used by the models whose names start alike. An MTP file took Qwen3.5 4B from 270 to 415 tokens/s on the PC it was measured on. Some draft models are made for one version of llama.cpp only.

### LoRA adapters

A `.gguf` adapter in llama.cpp's models folder shows under *LoRA adapter* in presets for the same kind of model.

### N-gram tables

Qwen4 on NInfer-all needs an n-gram table in a file of its own. *Find table* searches for one. With several, the largest one that fits the model is used.

### Files of strata-relic

| File | What it is |
| --- | --- |
| `Qwen4-35B-A3B-GSQ-RCO-….gguf` | The model, 15.5 GB |
| `Qwen4-35B-A3B-engram-….gguf_file` | Its n-gram table, 15.4 GB. The engine does not start without it |
| `Qwen4-35B-A3B-DFlash2.pack` | Writes faster by guessing ahead, 0.4 GB. It is called `stage1_bf16.pack` on Hugging Face and gets this name when the app loads it |
| `prepared\` | The copy for the engine, made at the [first start](engines.md#strata-relic) |
