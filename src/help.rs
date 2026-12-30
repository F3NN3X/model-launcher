//! What the Help page says, kept as data so that it can be searched. `**` marks
//! the exact label of something in the app, which shows in bold.

pub enum Block {
    Text(&'static str),
    List(&'static [&'static str]),
}

/// Where in the app something is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    Guide,
    Preset,
    /// The settings of a preset that are folded in at first.
    MoreSettings,
    Models,
    GetModels,
    Engines,
    Apps,
    Usage,
    Log,
    Requests,
    General,
    Server,
    Downloads,
}

impl Place {
    pub fn name(self) -> &'static str {
        match self {
            Self::Guide => "Get started",
            Self::Preset => "The selected preset",
            Self::MoreSettings => "The selected preset, More settings",
            Self::Models => "Models",
            Self::GetModels => "Models, Get models",
            Self::Engines => "Engines",
            Self::Apps => "Apps",
            Self::Usage => "Activity, Usage",
            Self::Log => "Activity, Server log",
            Self::Requests => "Activity, Requests",
            Self::General => "Settings, General",
            Self::Server => "Settings, Server",
            Self::Downloads => "Settings, Downloads",
        }
    }
}

pub struct Topic {
    pub title: &'static str,
    /// The line under the title.
    pub about: &'static str,
    pub blocks: &'static [Block],
    /// What it is about, by label, and where that is.
    pub places: &'static [(&'static str, Place)],
    /// Topics to read next, by title.
    pub related: &'static [&'static str],
}

/// The cards of the Help page: a name, and the titles of the topics under it.
pub const GROUPS: &[(&str, &[&str])] = &[
    (
        "The basics",
        &[
            "First steps",
            "Presets",
            "Starting and stopping",
            "The bar at the bottom",
            "The tray and starting with Windows",
        ],
    ),
    (
        "Settings of a preset",
        &[
            "Context",
            "KV cache",
            "Drafting",
            "Images and video",
            "Memory for large models",
            "Requests at once",
            "Sampling and chat template",
            "LoRA adapters",
            "Extra options",
        ],
    ),
    (
        "Models",
        &[
            "Get models",
            "What runs on this PC",
            "Downloads",
            "Models that need a token",
            "Model folders",
            "Moving and deleting models",
            "Newer versions of models",
            "Searching code",
        ],
    ),
    (
        "Engines and servers",
        &[
            "Choosing an engine",
            "Installing and updating engines",
            "Strata",
            "Several models at once",
            "Starting on request",
            "Servers you already have",
            "Other devices",
        ],
    ),
    (
        "Apps",
        &[
            "Apps kept up to date",
            "Model id and address",
            "Claude Code and Aider",
        ],
    ),
    (
        "Tests and activity",
        &[
            "Speed test",
            "Coding test",
            "Fastest settings",
            "Usage",
            "Watching requests",
            "The live window",
        ],
    ),
    (
        "The app itself",
        &[
            "When something goes wrong",
            "Updating Model Launcher",
            "Presets in a file",
            "Look and sleep",
            "What is stored where",
        ],
    ),
];

/// The index of the topic titled `title`.
pub fn position(title: &str) -> Option<usize> {
    TOPICS.iter().position(|topic| topic.title == title)
}

/// The topics that hold every word of `query`, those with one in the title first.
pub fn search(query: &str) -> Vec<usize> {
    let query = query.to_lowercase();
    let words: Vec<&str> = query.split_whitespace().collect();
    let mut found: Vec<(bool, usize)> = TOPICS
        .iter()
        .enumerate()
        .filter_map(|(at, topic)| {
            let text = topic.text();
            let title = topic.title.to_lowercase();
            let holds_all = words.iter().all(|word| text.contains(word));
            holds_all.then(|| (!words.iter().any(|word| title.contains(word)), at))
        })
        .collect();
    found.sort();
    found.into_iter().map(|(_, at)| at).collect()
}

impl Topic {
    /// All that it says, in lower case and without the marks.
    fn text(&self) -> String {
        let blocks = self.blocks.iter().flat_map(|block| match block {
            Block::Text(text) => std::slice::from_ref(text),
            Block::List(items) => items,
        });
        let places = self.places.iter().map(|(label, _)| label);
        let all: Vec<&str> = [&self.title, &self.about]
            .into_iter()
            .chain(blocks)
            .chain(places)
            .copied()
            .collect();
        all.join("\n").replace("**", "").to_lowercase()
    }
}

use Block::{List, Text};

pub const TOPICS: &[Topic] = &[
    Topic {
        title: "First steps",
        about: "An engine, a model and a preset, and your apps can use it",
        blocks: &[
            Text(
                "Model Launcher runs language models on this computer and gives them to your apps. Three things are needed:",
            ),
            List(&[
                "An engine, the program that runs a model. The **Engines** page installs one.",
                "A model that the engine can run. **Get models…** on the Models page finds and downloads them.",
                "A preset, which says how to run that model. A finished download offers to make one.",
            ]),
            Text(
                "**Get started** leads through all three. It suggests an engine and a few models that fit your graphics card, and starts the first one.",
            ),
            Text(
                "Then press **Start server**. Apps such as OpenCode and Zed are told about the model by themselves, and the Apps page shows which.",
            ),
        ],
        places: &[
            ("Get started", Place::Guide),
            ("Engines", Place::Engines),
            ("Models", Place::Models),
        ],
        related: &["Choosing an engine", "Get models", "Apps kept up to date"],
    },
    Topic {
        title: "Presets",
        about: "A model together with the settings to run it with",
        blocks: &[
            Text(
                "The presets are in the list on the left, each with the mark of its engine. Click one to see and change it, and press **New preset** below them for another. You can have several for the same model, such as one with a long context and one that leaves memory for a game.",
            ),
            List(&[
                "Changes are saved as you make them, and used the next time the server starts",
                "Only the settings that the model and its engine take are shown. Those that few people need are under **More settings**.",
                "**Recommended settings** goes back to the best ones for this model and this computer. It is grey when the preset has them already.",
                "**Duplicate** makes a copy to try something with, and **Delete** removes the preset but not the model",
            ]),
            Text(
                "**Will probably not fit** shows when the preset needs more video memory than the card has, or than other programs leave free. **Use settings that fit** picks a smaller KV cache first, and then a shorter context. It is an estimate, so you can start it anyway.",
            ),
        ],
        places: &[
            ("Recommended settings", Place::Preset),
            ("More settings", Place::MoreSettings),
        ],
        related: &["Context", "Starting and stopping", "Fastest settings"],
    },
    Topic {
        title: "Starting and stopping",
        about: "Running a preset, changing to another one, and what happens after a crash",
        blocks: &[
            Text(
                "**Start server** in the bar at the bottom runs the preset you look at. The engine, the model and the port are checked first, and loading takes from a few seconds to a minute or more.",
            ),
            List(&[
                "With a server running, select another preset and the button offers to switch to it",
                "After changing the preset that runs, **Restart to apply** starts it again with the new settings",
                "**Stop** lets the engine finish its work. It is ended by force after 30 seconds, or at once while it still loads.",
                "**Start the server with the app**, in Settings, runs the preset you selected last whenever Model Launcher starts",
            ]),
            Text(
                "If a server that was working crashes, it is started again, once. If it ends again within ten minutes it stays off, and the bar says why. If Model Launcher itself crashes, Windows ends the server with it, so no video memory stays taken.",
            ),
        ],
        places: &[("Start the server with the app", Place::General)],
        related: &[
            "The bar at the bottom",
            "Starting on request",
            "When something goes wrong",
        ],
    },
    Topic {
        title: "The bar at the bottom",
        about: "What the server is doing, and how much memory is left",
        blocks: &[
            Text(
                "The bar is about the preset you look at. It shows whether its server runs, the address for apps, and the buttons to start and stop it.",
            ),
            List(&[
                "**Speed** is how fast the model writes while it answers, in tokens per second. A token is a word or a part of one.",
                "**Video memory** is what all programs together use of the first NVIDIA card",
                "**Free RAM** turns red when little is left. You also get a warning below 3 GiB.",
                "**Also running** lists the other models that run, each with a button to stop it",
                "**Open chat page** opens the engine's own page in your browser, to try the model without any app",
            ]),
        ],
        places: &[],
        related: &["Starting and stopping", "Several models at once"],
    },
    Topic {
        title: "The tray and starting with Windows",
        about: "Keeping the server at hand without the window",
        blocks: &[
            Text(
                "Closing the window leaves Model Launcher and its server running in the tray, next to the clock. Click the icon to get the window back. Its menu starts and stops the server, changes the preset under **Run preset**, and has **Quit**, which ends the app and its server.",
            ),
            Text(
                "**Start with Windows**, in Settings, opens the app in the tray when you sign in. Together with **Start the server with the app**, or with starting on request, the model is there without you doing anything.",
            ),
            Text("Only one copy runs at a time. From a shortcut or a script you can add:"),
            List(&[
                "--start to start the preset selected last, also in a copy that runs already",
                "--hidden to open in the tray",
            ]),
        ],
        places: &[
            ("Start with Windows", Place::General),
            ("Start the server with the app", Place::General),
        ],
        related: &["Starting on request", "Starting and stopping"],
    },
    Topic {
        title: "Context",
        about: "How much the model can keep in mind at a time",
        blocks: &[
            Text(
                "The context is the most tokens a conversation can hold: your questions, the files an app sends along and the answers. When it is full, an app has to shorten the conversation or start a new one.",
            ),
            List(&[
                "Up to 32,768 is for chats, and too short for coding tools",
                "131,072 is enough for coding in sessions that are not too long",
                "160,000 is just enough for long Claude Code sessions, and 262,144 leaves room",
            ]),
            Text(
                "A longer context takes more video memory. llama.cpp takes all of it at the start, and Basalt only as the conversation grows. For these two, only the lengths that the model was made for are listed.",
            ),
        ],
        places: &[("Context", Place::Preset)],
        related: &["KV cache", "Presets"],
    },
    Topic {
        title: "KV cache",
        about: "How exactly the conversation is kept in video memory",
        blocks: &[
            Text(
                "The KV cache is the model's memory of the conversation. Storing it smaller makes room for a longer context or a larger model, for a small loss of quality.",
            ),
            List(&[
                "nvfp4 and q4_0 are the smallest. In very long sessions some models get a little worse with them.",
                "k8v4, int8, fp8 and q8_0 are in between, and a good choice when they fit",
                "bf16, fp16 and f16 are not compressed, and the largest",
            ]),
            Text(
                "Which of them you can pick depends on the engine and the model. Basalt always uses nvfp4 for a context of 1,048,576, and ninfer uses it in place of bf16 above 150,000, because nothing larger fits on a 32 GB card. The setting says so when that happens.",
            ),
        ],
        places: &[("KV cache", Place::MoreSettings)],
        related: &["Context", "Fastest settings"],
    },
    Topic {
        title: "Drafting",
        about: "Writing faster by guessing ahead",
        blocks: &[
            Text(
                "With drafting, a small helper guesses the next few tokens and the model checks them all at once. Right guesses save time and wrong ones are thrown away, so it does not make the answers worse. It helps most with code, JSON and tool calls.",
            ),
            List(&[
                "Basalt and ninfer offer DFlash 2 and MTP. Which is faster depends on the model, and **Fastest settings** can find out.",
                "llama.cpp can use layers that some models have for it, or a draft model in a file of its own",
                "NInfer-all decides by itself and has no setting",
                "Strata uses the drafter that it has for the model",
                "strata-relic has DFlash 2, from a file that is downloaded with the model",
            ]),
            Text(
                "A draft model for llama.cpp is a small .gguf file with dflash, dspark or eagle3 in its name, or mtp- before it. Put it in the same folder as the model it was made for, with the same name otherwise, and choose it under **Drafting**. Some only work with one version of llama.cpp.",
            ),
        ],
        places: &[("Drafting", Place::MoreSettings)],
        related: &["Fastest settings", "Speed test"],
    },
    Topic {
        title: "Images and video",
        about: "Letting the model see pictures",
        blocks: &[
            Text(
                "Some models can read images. **Vision** switches that on or off, and apps are told whether they can send pictures. With **Text only**, a request with an image is refused.",
            ),
            List(&[
                "Basalt takes video memory for it only while it reads an image",
                "The ninfers and llama.cpp take about 1 GB all the time, so switch it off if you need the room",
                "A .gguf model needs a second file with mmproj in its name. It is downloaded together with the model if there is one, and is used by the models whose names start alike.",
            ]),
        ],
        places: &[("Vision", Place::Preset)],
        related: &["Get models", "Context"],
    },
    Topic {
        title: "Memory for large models",
        about: "Settings of Basalt for models that do not fit on the card",
        blocks: &[
            Text(
                "Basalt can run some models that are larger than the video memory, by keeping parts of them in RAM or reading them from the SSD. These settings only show for the models they apply to.",
            ),
            List(&[
                "**RAM limit** is the most RAM it may take for what does not fit on the card. 0 leaves it to Basalt.",
                "**N-gram table** is a large table that Qwen4 models look words up in. From the SSD it takes no RAM. In RAM it is read faster, but takes 10.7 GiB for Qwen4 35B and far more for larger ones.",
                "**Unload when idle** frees the video memory after some time without requests. The next request waits while the model loads again.",
            ]),
            Text(
                "llama.cpp decides by itself how much of a model goes on the card. The rest runs from RAM, which is slower.",
            ),
            Text(
                "strata-relic keeps as much of its table in RAM as there is room for, which can be most of the RAM. With --ple-ram-heads 0 under **Extra options** it reads the table from the SSD.",
            ),
        ],
        places: &[
            ("RAM limit", Place::MoreSettings),
            ("N-gram table", Place::MoreSettings),
            ("Unload when idle", Place::MoreSettings),
        ],
        related: &["What runs on this PC", "Starting on request"],
    },
    Topic {
        title: "Requests at once",
        about: "How many answers the model writes at the same time",
        blocks: &[
            Text(
                "Coding tools often ask several things at once, for example when they use helpers of their own. **Requests at once** is how many the model answers side by side, from 1 to 64. More than that wait for their turn.",
            ),
            Text(
                "Each one is a little slower when several run, and takes video memory for its own conversation. Two are enough for most tools. Some models answer only one at a time, and the setting then says so.",
            ),
        ],
        places: &[("Requests at once", Place::MoreSettings)],
        related: &["KV cache", "Watching requests"],
    },
    Topic {
        title: "Sampling and chat template",
        about: "What the makers of a model advise, for llama.cpp",
        blocks: &[
            Text(
                "**Sampling** is how the next word is picked, with values such as temperature. **Chat template** is how a conversation is written out for the model. Both are usually right as they are.",
            ),
            List(&[
                "**Get from its page** takes what the makers advise from the model's page on Hugging Face, or from the page of the model it was made from",
                "**Reset** goes back to what is in the model file",
                "Sampling is only used where an app does not send values of its own",
            ]),
            Text(
                "Try the newest chat template when a model calls tools wrongly, or shows odd marks in its answers. This only works for models that are known from Hugging Face.",
            ),
        ],
        places: &[
            ("Sampling", Place::MoreSettings),
            ("Chat template", Place::MoreSettings),
        ],
        related: &["Coding test", "When something goes wrong"],
    },
    Topic {
        title: "LoRA adapters",
        about: "Small files that change how a model behaves, for llama.cpp",
        blocks: &[
            Text(
                "A LoRA adapter is a small file that changes a model as someone trained it to, such as for a style of writing or a language. It is used together with the model it was made for.",
            ),
            Text(
                "Put its .gguf file in llama.cpp's models folder. **LoRA adapter** then shows in presets for the same kind of model, to choose it there. The Models page lists adapters too, and marks them.",
            ),
        ],
        places: &[
            ("LoRA adapter", Place::MoreSettings),
            ("Models", Place::Models),
        ],
        related: &["Model folders", "Sampling and chat template"],
    },
    Topic {
        title: "Extra options",
        about: "For what the engine can do and the app has no setting for",
        blocks: &[
            Text(
                "What you write in **Extra options** is added to the engine's command as it is. Put options with spaces in their values in double quotes. The engine's own documentation lists what there is.",
            ),
            Text(
                "An option the engine does not know keeps it from starting, and the server log then says which. Look at the extra options of presets you got from someone else before you run them.",
            ),
        ],
        places: &[("Extra options", Place::MoreSettings)],
        related: &["Presets in a file", "When something goes wrong"],
    },
    Topic {
        title: "Get models",
        about: "Finding models on Hugging Face and downloading them",
        blocks: &[
            Text(
                "**Get models…** on the Models page lists the models on Hugging Face that were made for an engine. Pick the engine first, as each runs its own kind of file.",
            ),
            List(&[
                "Search by name, and order the list by likes, downloads or date, for this week, this month or all time",
                "**Works on this PC** hides what will not run here. The first time this can take some minutes, as every model is checked.",
                "**More filters** shows only abliterated models, those with an ability such as coding or reading images, or new ones. This goes by their names and tags.",
                "**Download** on a row loads the model. If there are several files, it shows them for you to choose.",
                "**Open its web page** has what the makers say about it",
            ]),
            Text(
                "Abliterated means that someone took out the model's habit of refusing. For llama.cpp there are far too many models to list, so you see the first 1,000 in the chosen order, and the search asks Hugging Face for the others.",
            ),
        ],
        places: &[("Get models", Place::GetModels)],
        related: &[
            "What runs on this PC",
            "Downloads",
            "Models that need a token",
        ],
    },
    Topic {
        title: "What runs on this PC",
        about: "What green, orange and red mean under Get models",
        blocks: &[
            List(&[
                "Green works: the model fits, with room for a conversation",
                "Orange might work: it is tight, or runs partly from RAM and so more slowly",
                "Red does not work: it needs more memory than there is, or a file format that the engine does not load",
            ]),
            Text(
                "**Files** on a row gives the reason. The colours are worked out from the size of the files, your card, the RAM and what the engine can keep in RAM, so they are an estimate. A green model can still fail if it is of a kind that the engine does not know.",
            ),
        ],
        places: &[("Get models", Place::GetModels)],
        related: &[
            "Get models",
            "Choosing an engine",
            "Memory for large models",
        ],
    },
    Topic {
        title: "Downloads",
        about: "Pausing, going on later, and limiting the speed",
        blocks: &[
            List(&[
                "Two downloads run at the same time and the others wait. **Load next** puts one first.",
                "**Pause** and **Resume** work at any time. A download also goes on where it was after the connection was lost or the app was closed.",
                "**Discard** gives up on it and deletes what was loaded",
                "A finished file is checked before it is used. One that arrived damaged is deleted, and you can load it again.",
            ]),
            Text(
                "Afterwards you can make a preset with **Create preset**, or start the model right away with **Create preset and start**.",
            ),
            Text(
                "**Downloads at the same time** and **Speed limit**, in Settings, apply to all downloads together.",
            ),
        ],
        places: &[
            ("Downloads at the same time", Place::Downloads),
            ("Speed limit", Place::Downloads),
        ],
        related: &["Get models", "Model folders"],
    },
    Topic {
        title: "Models that need a token",
        about: "For the few whose makers want to know who loads them",
        blocks: &[
            Text(
                "Most models need no account. For the others, ask for access on the model's web page while you are signed in to Hugging Face. Then make a token there that may read, and add it under **Access token** in Settings. **Get one…** opens the right page.",
            ),
            Text(
                "The token is kept in Windows' Credential Manager and only sent to huggingface.co. **Remove** takes it out again.",
            ),
        ],
        places: &[("Access token", Place::Downloads)],
        related: &["Get models", "What is stored where"],
    },
    Topic {
        title: "Model folders",
        about: "Where the model files are, and using one folder for all",
        blocks: &[
            Text(
                "Each engine has its own folder for models. With **One folder for all models** you choose one place, such as D:\\models, and each engine gets a folder in it: basalt, ninfer, ninfer-all, llama.cpp, strata-relic and strata.",
            ),
            List(&[
                "**Move them here** moves the models you have to the new folder. Until then they are used from where they were.",
                "You can also copy files there yourself. A new one shows up when you come back to the window.",
                "Only files directly in these folders are found, not those in folders further down",
                "**Create preset** beside a model makes a preset with the best settings for it",
            ]),
        ],
        places: &[("One folder for all models", Place::Models)],
        related: &["Moving and deleting models", "Downloads"],
    },
    Topic {
        title: "Moving and deleting models",
        about: "Making room on a drive without breaking presets",
        blocks: &[
            List(&[
                "**Move…** takes a model to any folder, also on another drive. Its presets go on working. The original is deleted once the copy is complete.",
                "**Delete** removes the file for good, not to the Recycle Bin. If presets use the model, they are listed first and deleted with it, or you cancel.",
                "**Clean up…** removes presets whose model was deleted in another way",
            ]),
            Text("Stop the server first if it uses the model, as its file is then locked."),
        ],
        places: &[("Models", Place::Models)],
        related: &["Model folders", "Presets"],
    },
    Topic {
        title: "Newer versions of models",
        about: "When the makers replace a file on Hugging Face",
        blocks: &[
            Text(
                "Makers sometimes fix a model and put the new file in place of the old one. The model is then marked on the Models page, and the sidebar shows **Update**. It loads the new file in place of yours, and the presets stay as they are.",
            ),
            Text(
                "The app knows where it downloaded a model from. It recognises others by name and size, once they were listed under Get models.",
            ),
        ],
        places: &[("Models", Place::Models)],
        related: &["Installing and updating engines", "Downloads"],
    },
    Topic {
        title: "Searching code",
        about: "A small second model that finds code by its meaning",
        blocks: &[
            Text(
                "Some apps can find code by what it does and not only by its words. For that they need an embedding model, which turns text into numbers. It is small and runs beside the model you chat with.",
            ),
            List(&[
                "Install llama.cpp, and in Get models choose llama.cpp, **More filters** and **Makes code searchable**. Qwen3 Embedding 0.6B is a good start.",
                "Its preset gets a model id of its own, local-embed, so it does not take the place of your chat model. Start both.",
                "Continue is set up to use it by itself. In other apps, enter local-embed as the embedding model, at the address on the Apps page.",
            ]),
            Text(
                "Such a model cannot chat, so apps that only chat are not told of it, and its preset has no tests.",
            ),
        ],
        places: &[("Get models", Place::GetModels), ("Address", Place::Apps)],
        related: &["Several models at once", "Apps kept up to date"],
    },
    Topic {
        title: "Choosing an engine",
        about: "Which program to run a model with",
        blocks: &[
            List(&[
                "Basalt is the fastest on RTX 50 cards. It runs .basalt models, also some that are larger than the video memory.",
                "ninfer runs Qwen3.8 and Qwen3.6 as .ninfer files",
                "NInfer-all is a fork of ninfer that also runs Qwen4 and DeepSeek",
                "llama.cpp runs .gguf files on almost any card, or without one. It has the most models by far.",
                "strata-relic runs one model, Qwen4 35B in its GSQ-RCO version, on NVIDIA cards from the RTX 20 and GTX 16 on. It reads text only and answers one request at a time.",
                "Strata runs about 15 kinds of models from Qwen, Meta, Mistral, DeepSeek, Tencent and others, also ones that are much larger than the video memory",
            ]),
            Text(
                "With an NVIDIA card of the 50 series, start with Basalt. With any other card, or for a model that only exists as .gguf, take llama.cpp. You can install several and use them side by side.",
            ),
            Text(
                "Ollama, LM Studio and other servers can be used too, without an engine from here.",
            ),
        ],
        places: &[("Engines", Place::Engines)],
        related: &[
            "Installing and updating engines",
            "Servers you already have",
            "What runs on this PC",
        ],
    },
    Topic {
        title: "Strata",
        about: "Its own list of models, and what it decides by itself",
        blocks: &[
            Text(
                "Strata knows its models, what each needs and how to run it on this PC. So **Get models** shows its own list instead of Hugging Face, by family and with every version. The estimates of what works are Strata's.",
            ),
            List(&[
                "Strata loads a model itself, with the engine for it and for your card, its image reader and its drafter. You can pause that and carry on later. The speed limit for downloads does not apply.",
                "A preset only has the context, vision and drafting. Strata picks the rest by the model and the card.",
                "**Extra options** takes those of the command strata launch, such as --parallel 2 or --kv int8",
                "Files that several models share are loaded once, and stay as long as one of the models does",
                "Its models cannot be moved, as Strata notes where their files are",
            ]),
            Text(
                "After an update of Strata, the first start of a model loads the new engine for it, which takes longer.",
            ),
        ],
        places: &[
            ("Get models", Place::GetModels),
            ("Engines", Place::Engines),
        ],
        related: &["Choosing an engine", "Get models", "Extra options"],
    },
    Topic {
        title: "Installing and updating engines",
        about: "Getting them from their makers, or using your own copy",
        blocks: &[
            Text(
                "**Install** on the Engines page loads the makers' release from GitHub, checks it and unpacks it in a folder of the app. The other engines are under **More engines**. When there is a newer version, the sidebar shows **Update**.",
            ),
            List(&[
                "A running server is not touched. The new version is used from the next start.",
                "The version before is kept, so you can go back to it if the new one causes trouble",
                "**Use my own copy** goes back to one you unpacked yourself. Set its folder under **Use engines you have unpacked yourself**.",
            ]),
            Text(
                "Basalt needs cuBLAS from NVIDIA's CUDA 13 toolkit, which you have to install yourself. **Check this PC** says whether that or anything else is missing.",
            ),
        ],
        places: &[
            ("Look for updates", Place::Engines),
            ("Check this PC", Place::Engines),
        ],
        related: &["Choosing an engine", "Updating Model Launcher"],
    },
    Topic {
        title: "Several models at once",
        about: "Giving a preset a name of its own to run beside the others",
        blocks: &[
            Text(
                "Presets share one name, the **Model id** on the Apps page. So only one of them runs at a time, and starting another takes its place. That way your apps need no change when you switch models.",
            ),
            Text(
                "To run a preset beside the others, give it a **Model id** of its own under **More settings**. Then:",
            ),
            List(&[
                "All models are at the same address, and an app picks one by its name",
                "Apps that are kept up to date get an entry for each of them",
                "A name that nobody has gets the model with the shared name",
                "They share the memory of the card. You are asked before a start when the others leave too little.",
            ]),
        ],
        places: &[("Model id", Place::MoreSettings), ("Model id", Place::Apps)],
        related: &[
            "Model id and address",
            "Searching code",
            "Starting on request",
        ],
    },
    Topic {
        title: "Starting on request",
        about: "The model runs only while your apps use it",
        blocks: &[
            Text(
                "With **Start the server when an app asks**, in Settings, a request from an app starts the model it asks for. **Stop it when nobody asks** ends it again after some time and frees the memory. Model Launcher has to run for it, which it also does in the tray.",
            ),
            List(&[
                "The first request waits while the model loads. An app that is less patient may give up, and then finds it running when you try again.",
                "If the card has no room, the model that was not used for longest is stopped. One that is answering is waited for.",
                "A server that you stopped by hand stays off until you start it",
                "Only requests that need the model start it, and web pages cannot",
            ]),
        ],
        places: &[
            ("Start the server when an app asks", Place::Server),
            ("Stop it when nobody asks", Place::Server),
        ],
        related: &[
            "The tray and starting with Windows",
            "Several models at once",
        ],
    },
    Topic {
        title: "Servers you already have",
        about: "Ollama, LM Studio, or a model on another computer",
        blocks: &[
            Text(
                "The Engines page finds Ollama and LM Studio while they run on this computer. For others, enter the address under **Another address**, with a key if they ask for one, and press **Connect**. **Models** lists what they have, and **Create preset** makes a preset of one that your apps then use like any other.",
            ),
            List(&[
                "Starting such a preset only connects to the server, and stopping it leaves the server running",
                "Context and vision only say what your apps are told. The server has its own settings.",
                "Only addresses with http work, so what is sent to another computer is not encrypted",
            ]),
        ],
        places: &[("Servers you already have", Place::Engines)],
        related: &["Presets", "Other devices"],
    },
    Topic {
        title: "Other devices",
        about: "Using the model from a phone or another computer at home",
        blocks: &[
            Text(
                "Normally only this computer can use the model. **Let other devices use the model**, in Settings, opens a second address for your network, with a key.",
            ),
            List(&[
                "Enter **Address for them** and the **Key** in the app on the other device, as an OpenAI-compatible server with an API key",
                "**QR code** shows both for a phone to scan. Whoever sees it can use the model.",
                "**New key** shuts out all devices that have the old one",
                "If Windows asks whether to allow the app, private networks are enough",
            ]),
            Text(
                "The connection is not encrypted. Use it at home, not in networks you do not trust, and do not open the port to the internet.",
            ),
        ],
        places: &[("Let other devices use the model", Place::Server)],
        related: &["Model id and address", "Servers you already have"],
    },
    Topic {
        title: "Apps kept up to date",
        about: "OpenCode, pi, Zed, VS Code, Continue and Cline",
        blocks: &[
            Text(
                "Model Launcher writes an entry named local into the settings of these apps, with the model id, the address, the context and whether the model reads images. It does so at every start of the server, or with **Update now**. All are switched on at first, and the switch beside an app leaves it alone.",
            ),
            List(&[
                "Nothing else in those files is changed. The first time, a copy is left beside the file, ending in .before-model-launcher.",
                "The entry belongs to Model Launcher, so what you change in it is replaced",
                "OpenCode reads its settings when it starts, so restart it after a change",
                "Zed asks for a key once. Any text works.",
                "In Cline, pick Local server as the provider once",
                "T3 Code, Orca, Paseo and OpenChamber follow by themselves, as their models come from OpenCode, pi or Claude Code",
            ]),
        ],
        places: &[("Kept up to date", Place::Apps)],
        related: &["Model id and address", "Claude Code and Aider"],
    },
    Topic {
        title: "Model id and address",
        about: "For setting up any other app by hand",
        blocks: &[
            Text(
                "Any app that takes an OpenAI-compatible or Anthropic-compatible server can use the model. Copy the **Address** and the **Model id** from the Apps page. If the app insists on a key, any text works on this computer.",
            ),
            List(&[
                "The model id is the same for all presets that have none of their own, so an app needs to be set up only once",
                "Pick any name you like and press **Change**. The server is started again for it, and the apps that are kept up to date follow. Your own scripts have to be changed by hand.",
                "**Port**, in Settings, changes the address. The engines use the ports after it, so leave a few free.",
            ]),
        ],
        places: &[
            ("Model id", Place::Apps),
            ("Address", Place::Apps),
            ("Port", Place::Server),
        ],
        related: &[
            "Apps kept up to date",
            "Several models at once",
            "Other devices",
        ],
    },
    Topic {
        title: "Claude Code and Aider",
        about: "Opening them on your own model",
        blocks: &[
            Text(
                "With the server running, **Open in a folder…** on the Apps page opens Claude Code or Aider on your model, in the folder of your project. **Open** uses the last folder again.",
            ),
            Text(
                "Only that window uses the local model. Your own login and settings stay as they are, so a Claude Code you open in another way works as before. Give the preset a context of 160,000 or more for long sessions.",
            ),
        ],
        places: &[("Open on the model", Place::Apps)],
        related: &["Context", "Coding test", "Apps kept up to date"],
    },
    Topic {
        title: "Speed test",
        about: "How fast a preset reads and writes on this computer",
        blocks: &[
            Text(
                "**Speed**, under **Tests** on a preset, has the model read a long prompt and write a long answer, up to five times, and takes the middle. It starts the server if needed.",
            ),
            List(&[
                "The test is the same for every preset, so you can compare the numbers. The result stays with the preset, and those of the others are shown beside it.",
                "Close games and other programs that use the card first",
                "The preset needs a context of 16,384 tokens or more",
            ]),
            Text(
                "For coding tools, reading matters as much as writing, since they send a lot of text with each request.",
            ),
        ],
        places: &[("Tests", Place::Preset)],
        related: &["Fastest settings", "Coding test"],
    },
    Topic {
        title: "Coding test",
        about: "Whether a model can do what coding tools need",
        blocks: &[
            Text(
                "**Coding**, under **Tests** on a preset, gives the model ten small tasks: calling tools, writing JSON, editing a file and finding a fact in a long prompt. It shows how many went well, and what went wrong with the others.",
            ),
            Text(
                "A model that writes fast can still fail here, and will then probably fail in OpenCode or Claude Code too. The test does not say how clever a model is, or how well it writes code.",
            ),
            Text(
                "If a model fails at calling tools, try the newest chat template, or a KV cache that is less compressed.",
            ),
        ],
        places: &[("Tests", Place::Preset)],
        related: &["Speed test", "Sampling and chat template"],
    },
    Topic {
        title: "Fastest settings",
        about: "Trying out drafters, KV caches and contexts for you",
        blocks: &[
            Text(
                "**Find** beside **Fastest settings** starts the preset with one setting after the other and tests the speed of each. This takes some minutes, and requests to the model fail meanwhile.",
            ),
            List(&[
                "Speeds differ a little from start to start, so those within 12% count as the same. Of these, the one with the longest context is marked.",
                "Nothing changes until you press **Use** beside a result",
                "Afterwards, or when you press **Cancel**, the server goes back to what ran before",
            ]),
        ],
        places: &[("Tests", Place::Preset)],
        related: &["Speed test", "Drafting", "KV cache"],
    },
    Topic {
        title: "Usage",
        about: "Requests, tokens and speed for each day and preset",
        blocks: &[
            Text(
                "Activity adds up what the servers did: how many requests, how many tokens were read and written, and how fast. Choose the time at the top. Tests are not counted, nor are servers that this app does not run.",
            ),
            Text(
                "Only numbers are kept, on this computer, and never what was asked or answered. **Clear…** deletes them.",
            ),
        ],
        places: &[("Usage", Place::Usage)],
        related: &["Watching requests", "What is stored where"],
    },
    Topic {
        title: "Watching requests",
        about: "Finding out why an app is slow or fails",
        blocks: &[
            Text(
                "Switch on **Watch requests**, then use the model in the app. Each request shows up with its size, tokens, time and any error, up to the last 50.",
            ),
            List(&[
                "A request with very many tokens takes long to read, before the first word of the answer",
                "An error about the context means that the conversation is longer than the preset allows",
                "Cut off means that the answer came to the limit that the app or the context gave",
            ]),
            Text(
                "Nothing is saved, and it is off again when you close the app. The list does not hold what was asked or answered, but an error may quote a part of it.",
            ),
        ],
        places: &[("Watch requests", Place::Requests)],
        related: &["The live window", "Context", "When something goes wrong"],
    },
    Topic {
        title: "The live window",
        about: "A small window that shows what the model writes",
        blocks: &[
            Text(
                "**Live window** in the bar at the bottom, or in the menu of the tray icon, opens it. It shows the last question and the answer while it is written, with the log below, and the speed, the tokens, the time and the video memory in use.",
            ),
            List(&[
                "It works with every engine, for the apps that use the address of Model Launcher",
                "Half a minute after an answer the log takes its place, until the next request",
                "**Hide the log** leaves more room for the answer",
                "The number of tokens is an estimate until the answer is complete",
            ]),
            Text(
                "Questions and answers are only read while the window is open. They are kept in memory, never saved, and gone when you close it.",
            ),
        ],
        places: &[("Server log", Place::Log)],
        related: &[
            "Watching requests",
            "The bar at the bottom",
            "What is stored where",
        ],
    },
    Topic {
        title: "When something goes wrong",
        about: "Where to look when the server does not start or answers badly",
        blocks: &[
            List(&[
                "The server does not start: the bar says why, and **Show log** opens what the engine wrote. The last lines are usually the ones that matter.",
                "Not enough memory: press **Use settings that fit** on the preset, or close other programs that use the card",
                "The engine refuses a setting: press **Recommended settings**, and empty **Extra options**",
                "The port is taken: another program uses it. Close that, or change **Port** in Settings.",
                "An app does not find the model: see on the Apps page whether it is up to date, and restart the app",
                "An app fails or is slow: switch on **Watch requests** under Activity",
                "Trouble since an update of an engine: go back to the version before on the Engines page",
            ]),
            Text(
                "To ask for help, **Copy report** takes the versions, your card, the preset and the end of the log. Keys and your user name are taken out, but look it over before you post it.",
            ),
        ],
        places: &[
            ("Server log", Place::Log),
            ("Report for a problem", Place::General),
            ("Check this PC", Place::Engines),
        ],
        related: &["Starting and stopping", "Watching requests"],
    },
    Topic {
        title: "Updating Model Launcher",
        about: "How new versions of the app get here",
        blocks: &[
            Text(
                "The app looks for a newer version when it starts, and the sidebar then shows **Update** beside Settings. **What's new** tells what has changed, and **Install** loads and installs it. A running server is stopped for it, and your presets and settings stay.",
            ),
            Text(
                "The installer is not signed yet, so Windows may warn about it when you run it by hand.",
            ),
        ],
        places: &[("Look again", Place::General)],
        related: &[
            "Installing and updating engines",
            "Newer versions of models",
        ],
    },
    Topic {
        title: "Presets in a file",
        about: "Keeping a copy, or taking them to another computer",
        blocks: &[
            Text(
                "**Export…** in Settings writes all presets to a file, and **Import…** adds those of a file to yours. Presets you have already are left out. The models are not in the file, so get them on the other computer too.",
            ),
            Text(
                "Look at **Extra options** in presets from someone else, as they go into the engine's command.",
            ),
        ],
        places: &[("Presets in a file", Place::General)],
        related: &["Presets", "Extra options"],
    },
    Topic {
        title: "Look and sleep",
        about: "Dark or light, and staying awake for long work",
        blocks: &[
            Text("**Look** is dark, light, or the one that Windows uses."),
            Text(
                "**Keep the PC awake while a model answers** stops the computer from going to sleep in the middle of a long task of a coding tool, and for up to five minutes after. The screen may still go off. It is on unless you switch it off.",
            ),
        ],
        places: &[
            ("Look", Place::General),
            ("Keep the PC awake while a model answers", Place::Server),
        ],
        related: &["The tray and starting with Windows", "Usage"],
    },
    Topic {
        title: "What is stored where",
        about: "Your settings, your keys, and what leaves this computer",
        blocks: &[
            Text(
                "Models run on this computer, and what you ask them stays here, unless a preset uses a server on another computer.",
            ),
            List(&[
                "Settings and presets are in %LOCALAPPDATA%\\ModelLauncher\\config.toml. If that file cannot be read, it is left as it is and the window says what is wrong with it.",
                "Engines that the app installed are beside it, in the folder engines",
                "strata-relic makes a copy of its model at the first start, in the folder prepared beside the model. It takes about 14 GB more.",
                "The Hugging Face token, the key for other devices and keys of other servers are in Windows' Credential Manager",
                "The app asks GitHub for new versions of itself and the engines, and Hugging Face for models and newer versions of yours",
            ]),
        ],
        places: &[],
        related: &["Usage", "Models that need a token", "Presets in a file"],
    },
];

#[cfg(test)]
mod tests {
    use super::*;
    use std::{collections::HashSet, fs, path::Path};

    /// The source of the app without this file, to look labels up in. Without
    /// names for screen readers too, as nobody sees those.
    fn source(dir: &Path) -> String {
        let entries = fs::read_dir(dir)
            .unwrap()
            .map(|entry| entry.unwrap().path());
        entries
            .filter(|path| !path.ends_with("help.rs"))
            .map(|path| match path.is_dir() {
                true => source(&path),
                false => {
                    let text = fs::read_to_string(&path).unwrap();
                    let seen = |line: &&str| {
                        !line.contains("accessibility_label(") && !line.contains("aria_label(")
                    };
                    text.lines().filter(seen).collect::<Vec<_>>().join("\n")
                }
            })
            .collect()
    }

    fn all_texts(topic: &Topic) -> Vec<&'static str> {
        let blocks = topic.blocks.iter().flat_map(|block| match block {
            Block::Text(text) => std::slice::from_ref(text),
            Block::List(items) => items,
        });
        blocks.copied().collect()
    }

    #[test]
    fn every_topic_is_in_one_group() {
        let listed: Vec<&str> = GROUPS
            .iter()
            .flat_map(|(_, titles)| *titles)
            .copied()
            .collect();
        let titles: HashSet<&str> = TOPICS.iter().map(|topic| topic.title).collect();
        assert_eq!(titles.len(), TOPICS.len(), "two topics have the same title");
        assert_eq!(listed.len(), TOPICS.len());
        assert_eq!(listed.into_iter().collect::<HashSet<_>>(), titles);
    }

    #[test]
    fn related_topics_exist_and_are_others() {
        for topic in TOPICS {
            assert!(!topic.related.is_empty(), "{}", topic.title);
            for title in topic.related {
                assert!(position(title).is_some(), "{title} in {}", topic.title);
                assert_ne!(*title, topic.title);
            }
        }
    }

    /// A label that was renamed must not live on in the help.
    #[test]
    fn labels_are_those_of_the_app() {
        let source = source(&Path::new(env!("CARGO_MANIFEST_DIR")).join("src"));
        for topic in TOPICS {
            let mut labels: Vec<&str> = topic.places.iter().map(|(label, _)| *label).collect();
            for text in all_texts(topic) {
                let parts: Vec<&str> = text.split("**").collect();
                assert!(parts.len() % 2 == 1, "a mark is left open in: {text}");
                labels.extend(parts.into_iter().skip(1).step_by(2));
            }
            for label in labels {
                let is_there = source.contains(&format!("\"{label}\""));
                assert!(is_there, "“{label}” in {} is not in the app", topic.title);
            }
        }
    }

    #[test]
    fn search_wants_all_words_and_puts_titles_first() {
        let titles = |query: &str| -> Vec<&str> {
            search(query)
                .into_iter()
                .map(|at| TOPICS[at].title)
                .collect()
        };
        assert_eq!(titles("QR code"), ["Other devices"]);
        assert_eq!(titles("kv")[0], "KV cache");
        assert!(titles("ollama").contains(&"Servers you already have"));
        assert!(titles("credential token").contains(&"Models that need a token"));
        assert!(titles("credential zebra").is_empty());
        assert_eq!(titles(" ").len(), TOPICS.len());
    }
}
