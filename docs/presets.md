# Presets

Every setting of a preset, and the tests for speed and coding

[Back to README](../README.md) · [All docs](README.md)

A preset is a model with the settings to run it. The list on the left has them all, each with the mark of its engine. *New preset* below it adds one, *Duplicate* copies the one you look at, and *Delete* removes the preset but not the model.

![A preset with its settings, and two models running](preset.png)

Changes are saved as you make them and used at the next start. Only the settings that the model and its engine take are shown: the app reads from the file of a Basalt or llama.cpp model what it accepts. Those that few people need are under *More settings*.

**Recommended settings** goes back to the best ones for this model and this PC. The defaults were measured on an RTX 5090 with 64 GB of RAM.

**Will probably not fit** shows when a preset needs more video memory than the card has, or than other programs leave free. *Use settings that fit* picks a smaller KV cache, then a shorter context. It is an estimate.

## The settings

| Setting | Engines | What it does |
| --- | --- | --- |
| Context | all | The most tokens a conversation can hold |
| Vision | all | Whether the model reads images; strata-relic has none that does. On a server that you already have, it only says what apps are told |
| KV cache | all but Strata | How exactly the conversation is kept in video memory |
| Drafting | Basalt, ninfer, llama.cpp, strata-relic, Strata | Guesses tokens ahead to write faster. NInfer-all decides by itself |
| Requests at once | all | How many answers are written side by side, 1 to 64. More wait for their turn. strata-relic writes one at a time, and Strata decides by itself |
| N-gram table | Basalt | For Qwen4: read from the SSD, or kept in RAM |
| RAM limit | Basalt | The most RAM for what does not fit on the card; 0 leaves it to Basalt |
| Unload when idle | Basalt | Frees the video memory after some time without requests |
| Sampling | llama.cpp | How the next token is picked, where an app does not say |
| Chat template | llama.cpp | How a conversation is written down for the model |
| LoRA adapter | llama.cpp | A small file that changes the model |
| Model id | all | A name of its own, to [run beside the others](serving.md#several-models-at-once) |
| Extra options | all that the app runs | Added to the engine's command as they are |

### Context

Up to 32,768 is for chats and too short for coding tools. 131,072 is enough for coding in sessions that are not too long, and 160,000 is just enough for long Claude Code sessions. llama.cpp takes all the memory for it at the start, Basalt only as it fills. strata-relic offers 32,768 to 524,288.

### KV cache

| Size | Basalt | ninfer, NInfer-all | llama.cpp | strata-relic |
| --- | --- | --- | --- | --- |
| Smallest | nvfp4 | nvfp4 | q4_0 | q4_0 |
| Between | k8v4, int8, fp8 | k8v4, fp8, int8 | q8_0 | k8v4, int8 |
| Not compressed | fp16 | bf16 | f16 | fp16 |

Which of Basalt's are offered depends on the model. A context of 1,048,576 always uses nvfp4, and so does bf16 above 150,000 tokens, because nothing larger fits on a 32 GB card.

### Drafting

- **Basalt**: DFlash 2, MTP, or the one that Basalt has for the model
- **ninfer**: MTP works with every model. DFlash 2 is faster when much of the prompt is cached.
- **llama.cpp**: MTP, for models with layers for it, or a [draft model](models.md#draft-models-and-image-readers) in a file of its own
- **strata-relic**: DFlash 2, from the [file](models.md#files-of-strata-relic) that goes with the model
- **Strata**: the one that it has for the model

### Sampling and chat template

*Get from its page* takes what the makers advise from the model's page on Hugging Face, or from the page of the model it was made from. *Reset* goes back to what is in the file. This needs a model that the app knows from Hugging Face.

### Extra options

They come last in the engine's command, where they win over the same option given before. Values with spaces go in double quotes. An option that the engine does not know keeps it from starting; the server log then says which.

## Tests

Under *Tests* on a preset. Each starts the server if needed. Close other programs that use the card first.

### Speed

The model reads a prompt of about 8,000 tokens and writes an answer of 600, up to five times, and the middle one counts. The test is the same for every preset, so the numbers can be compared. The result stays with the preset, beside those of the others. It needs a context of 16,384 or more.

### Coding

Ten small tasks of the kinds that coding tools do all the time:

| Kind | Tasks | What is looked at |
| --- | --- | --- |
| Tools | 3 | Calling the right tool with the right values |
| JSON | 2 | Answering in the form that was asked for |
| Edits | 3 | Changing a file in just the right place |
| Long prompt | 2 | Finding a fact in a long text |

It shows how many went well and what went wrong. A model that writes fast can still fail here, and is then likely to fail in OpenCode or Claude Code too. It does not say how clever a model is.

### Fastest settings

*Find* tries the drafters first, then the KV caches with the best of those, and at last a longer and a shorter context, with a start and a speed test for each. That takes some minutes, and requests to the model fail meanwhile.

They are compared by how long a usual step of a coding tool takes: 8,000 tokens read and 600 written. Speeds differ from start to start, so those within 12% count as the same, and of these the one with the longest context is marked. Nothing changes until you press *Use*. The server then goes back to what ran before, also when you press *Cancel*.

## Sharing presets

*Export* and *Import* in *Settings* write all presets to a file and add those of one. Results of tests and chat templates are left out, as they belong to one computer, and presets that are there already are skipped. Look at the *Extra options* of presets from someone else, as they go into the engine's command.
