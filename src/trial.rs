//! The test for coding: a few small tasks of the kinds that coding tools give a
//! model all the time, the same for every preset. It finds models that write
//! fast and still fail in such a tool. It does not say how clever one is.

use std::time::Duration;

use anyhow::{Context as _, Result, ensure};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::bench;

/// For one task, with the thinking before the answer.
const LIMIT: Duration = Duration::from_secs(300);
const ANSWER: u32 = 4_096;
/// What reads as a failed answer, and not as a server that is gone.
type Verdict = Result<(), String>;

/// What a test of a preset found.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Skills {
    /// Which settings it was tested with; see `Preset::settings_id`.
    pub settings: String,
    /// What went wrong, in words for the user.
    pub failed: Vec<String>,
    pub parts: Vec<Part>,
}

/// How many tasks of one kind it did right.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Part {
    pub kind: Kind,
    pub passed: u32,
    pub of: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Tools,
    Json,
    Edits,
    Recall,
}

impl Kind {
    const ALL: [Self; 4] = [Self::Tools, Self::Json, Self::Edits, Self::Recall];

    fn label(self) -> &'static str {
        match self {
            Self::Tools => "Tools",
            Self::Json => "JSON",
            Self::Edits => "Edits",
            Self::Recall => "Long prompt",
        }
    }
}

impl Skills {
    fn new(settings: String, verdicts: &[Verdict]) -> Self {
        let done = || TASKS.iter().zip(verdicts);
        let parts = Kind::ALL.map(|kind| {
            let of_it = || done().filter(|(task, _)| task.kind == kind);
            Part {
                kind,
                passed: of_it().filter(|(_, verdict)| verdict.is_ok()).count() as u32,
                of: of_it().count() as u32,
            }
        });
        let failed = done().filter_map(|(task, verdict)| {
            let why = verdict.as_ref().err()?;
            Some(format!("{}: {why}", task.name))
        });
        Self {
            settings,
            failed: failed.collect(),
            parts: parts.into(),
        }
    }

    /// What went wrong, but not all of it if that is a lot.
    pub fn reasons(&self) -> String {
        const SHOWN: usize = 2;
        let mut shown = self.failed.iter().take(SHOWN).cloned().collect::<Vec<_>>();
        if self.failed.len() > SHOWN {
            shown.push(format!("And {} more", self.failed.len() - SHOWN));
        }
        shown.join(". ")
    }

    /// Such as "9 of 10".
    pub fn score(&self) -> String {
        let sum = |count: fn(&Part) -> u32| self.parts.iter().map(count).sum::<u32>();
        format!("{} of {}", sum(|part| part.passed), sum(|part| part.of))
    }

    /// Such as "Tools 3 of 3 · JSON 2 of 2".
    pub fn summary(&self) -> String {
        let parts = self.parts.iter().map(|part| {
            let Part { kind, passed, of } = part;
            format!("{} {passed} of {of}", kind.label())
        });
        parts.collect::<Vec<_>>().join(" · ")
    }
}

/// Something to ask, and whether the message that came back is right.
struct Task {
    kind: Kind,
    name: &'static str,
    /// The parts of the request that are its own.
    ask: fn() -> Value,
    check: fn(&Value) -> Verdict,
}

/// How many tasks there are.
pub const COUNT: usize = TASKS.len();

const TASKS: &[Task] = &[
    Task {
        kind: Kind::Tools,
        name: "Reading a file",
        ask: || {
            json!({
                "messages": [user("What does src/config.rs do? Look at the file first.")],
                "tools": tools(),
            })
        },
        check: |message| {
            let (name, given) = first_call(message)?;
            let path = given["path"]
                .as_str()
                .unwrap_or_default()
                .replace('\\', "/");
            demand(name == "read_file", || format!("it called {name}"))?;
            demand(path.ends_with("src/config.rs"), || {
                format!("it asked for “{}”", short(&path))
            })
        },
    },
    Task {
        kind: Kind::Tools,
        name: "Filling in a tool's fields",
        ask: || {
            let text = "Search the code for the word TODO, only in the folders src and tests, and show at most 20 results.";
            json!({ "messages": [user(text)], "tools": tools() })
        },
        check: |message| {
            let (name, given) = first_call(message)?;
            demand(name == "search_code", || format!("it called {name}"))?;
            demand(given["word"] == "TODO", || {
                "it searched for another word".into()
            })?;
            demand(given["most"] == 20, || {
                "the number of results was not the number 20".into()
            })?;
            let folders = given["folders"].as_array().cloned().unwrap_or_default();
            let has = |name: &str| {
                let is = |folder: &Value| {
                    let folder = folder.as_str().unwrap_or_default();
                    folder.trim_start_matches("./").trim_end_matches('/') == name
                };
                folders.iter().any(is)
            };
            demand(folders.len() == 2 && has("src") && has("tests"), || {
                "the folders were not a list of the two".into()
            })
        },
    },
    Task {
        kind: Kind::Tools,
        name: "Using what a tool found",
        ask: || {
            json!({
                "messages": [
                    user("Which port does the server in demo.toml use? Look at the file."),
                    {
                        "role": "assistant",
                        "content": "",
                        "tool_calls": [{
                            "id": "call00001",
                            "type": "function",
                            "function": { "name": "read_file", "arguments": "{\"path\":\"demo.toml\"}" },
                        }],
                    },
                    {
                        "role": "tool",
                        "tool_call_id": "call00001",
                        "content": "[metrics]\nport = 9310\n\n[server]\nhost = \"0.0.0.0\"\nport = 7462\n",
                    },
                ],
                "tools": tools(),
            })
        },
        check: |message| {
            let text = text_of(message)?.replace(',', "");
            demand(text.contains("7462"), || "it did not name the port".into())
        },
    },
    Task {
        kind: Kind::Json,
        name: "An object with set fields",
        ask: || {
            let text = "Describe this service as JSON: “The gateway answers on ports 8080 and 9090. It is not encrypted.” Use the fields name (text), ports (list of numbers) and encrypted (true or false). Answer with the JSON object only.";
            json!({ "messages": [user(text)] })
        },
        check: |message| {
            let found = json_of(message)?;
            let name = found["name"].as_str().unwrap_or_default().to_lowercase();
            demand(name.contains("gateway"), || "the name was not right".into())?;
            demand(found["ports"] == json!([8080, 9090]), || {
                "the ports were not a list of the two numbers".into()
            })?;
            demand(found["encrypted"] == false, || {
                "encrypted was not false".into()
            })
        },
    },
    Task {
        kind: Kind::Json,
        name: "A list with quoted text",
        ask: || {
            let text = "Turn these messages into a JSON list of objects with the fields file (text), line (number) and message (text, exactly as it is). Answer with the JSON only.\n\nsrc/a.rs:12: expected \",\" or \"}\"\nsrc/b.rs:7: unused variable: `x`";
            json!({ "messages": [user(text)] })
        },
        check: |message| {
            let found = json_of(message)?;
            let wanted = json!([
                { "file": "src/a.rs", "line": 12, "message": "expected \",\" or \"}\"" },
                { "file": "src/b.rs", "line": 7, "message": "unused variable: `x`" },
            ]);
            // The order of the fields does not matter.
            demand(found == wanted, || {
                "the list was not the same as the messages".into()
            })
        },
    },
    Task {
        kind: Kind::Edits,
        name: "Changing one of two like lines",
        ask: || edit("RETRY_TIMEOUT stays as it is. Set TIMEOUT to 60.", LIMITS),
        check: |message| is_edited(message, LIMITS, "\nTIMEOUT = 30\n", "\nTIMEOUT = 60\n"),
    },
    Task {
        kind: Kind::Edits,
        name: "Changing the right function",
        ask: || {
            let what = "Make the function welcome say \"Welcome, \" instead of \"Hello, \". The function greet stays as it is.";
            edit(what, GREETINGS)
        },
        check: |message| {
            is_edited(
                message,
                GREETINGS,
                "welcome(name):\n    text = \"Hello, \"",
                "welcome(name):\n    text = \"Welcome, \"",
            )
        },
    },
    Task {
        kind: Kind::Edits,
        name: "Adding a line",
        ask: || {
            let what = "Add the line `import os` right after the line `import json`.";
            edit(what, IMPORTS)
        },
        check: |message| {
            is_edited(
                message,
                IMPORTS,
                "import json\n",
                "import json\nimport os\n",
            )
        },
    },
    Task {
        kind: Kind::Recall,
        name: "A fact near the start",
        ask: || recall("In which room is the spare lantern kept? Answer with the number."),
        check: |message| {
            let is_right = text_of(message)?.contains("7319");
            demand(is_right, || "it did not find the room".into())
        },
    },
    Task {
        kind: Kind::Recall,
        name: "A fact near the end",
        ask: || recall("What is the password of the archive? Answer with the word."),
        check: |message| {
            let is_right = text_of(message)?.to_lowercase().contains("marmalade");
            demand(is_right, || "it did not find the password".into())
        },
    },
];

const LIMITS: &str = "NAME = \"demo\"\nRETRY_TIMEOUT = 30\nTIMEOUT = 30\nDEBUG = False\n";
const GREETINGS: &str = "def greet(name):\n    text = \"Hello, \"\n    return text + name\n\n\ndef welcome(name):\n    text = \"Hello, \"\n    return text + name\n";
const IMPORTS: &str = "import json\nimport sys\n\n\ndef load(path):\n    with open(path) as file:\n        return json.load(file)\n";

/// Give the model that the server at `url` serves as `model` all tasks. `step`
/// is told how many are done.
pub fn run(url: &str, model: &str, settings: String, step: impl Fn(usize)) -> Result<Skills> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(LIMIT))
        .http_status_as_error(false)
        .build()
        .into();
    let mut verdicts = Vec::new();
    for task in TASKS {
        let mut body = (task.ask)();
        body["model"] = model.into();
        body["max_tokens"] = ANSWER.into();
        body["temperature"] = 0.into();
        let mut answer = agent
            .post(format!("{url}/v1/chat/completions"))
            .header("Content-Type", "application/json")
            .send(body.to_string())
            .context("ask the model")?;
        let status = answer.status().as_u16();
        let text = answer.body_mut().read_to_string()?;
        // Not from the model, but because it is not there any more.
        ensure!(!matches!(status, 502 | 503), "the server stopped");
        verdicts.push(judge(task, status, &text));
        step(verdicts.len());
    }
    Ok(Skills::new(settings, &verdicts))
}

fn judge(task: &Task, status: u16, answer: &str) -> Verdict {
    let answer: Value = serde_json::from_str(answer).unwrap_or_default();
    if status >= 400 {
        let why = answer["error"]["message"]
            .as_str()
            .unwrap_or("no reason given");
        return Err(format!("the server refused it ({status}): {}", short(why)));
    }
    let choice = &answer["choices"][0];
    (task.check)(&choice["message"]).map_err(|why| match choice["finish_reason"].as_str() {
        Some("length") => format!("it had not finished after {ANSWER} tokens"),
        _ => why,
    })
}

fn demand(is_right: bool, why: impl FnOnce() -> String) -> Verdict {
    if is_right { Ok(()) } else { Err(why()) }
}

fn short(text: &str) -> String {
    text.chars().take(120).collect()
}

fn user(text: &str) -> Value {
    json!({ "role": "user", "content": text })
}

fn tool(name: &str, about: &str, fields: Value) -> Value {
    let all: Vec<&String> = fields
        .as_object()
        .into_iter()
        .flat_map(|f| f.keys())
        .collect();
    json!({
        "type": "function",
        "function": {
            "name": name,
            "description": about,
            "parameters": { "type": "object", "properties": fields, "required": all },
        },
    })
}

fn tools() -> Value {
    json!([
        tool(
            "read_file",
            "Read a text file",
            json!({ "path": { "type": "string" } })
        ),
        tool(
            "list_files",
            "List the files in a folder",
            json!({ "folder": { "type": "string" } })
        ),
        tool(
            "search_code",
            "Search for a word in files",
            json!({
                "word": { "type": "string" },
                "folders": { "type": "array", "items": { "type": "string" } },
                "most": { "type": "integer", "description": "The most results to show" },
            })
        ),
    ])
}

/// Ask for a change of `file`, with the tool that most coding tools have for it.
fn edit(what: &str, file: &str) -> Value {
    let text = format!(
        "This is the file demo.py:\n\n```python\n{file}```\n\n{what} Use the tool edit_file, and change nothing else."
    );
    let about = "Replace old_text in a file with new_text. old_text has to be in the file exactly once, with the same spaces and line breaks, so include enough of the lines around it";
    let fields = json!({
        "path": { "type": "string" },
        "old_text": { "type": "string" },
        "new_text": { "type": "string" },
    });
    json!({ "messages": [user(&text)], "tools": [tool("edit_file", about, fields)] })
}

fn recall(question: &str) -> Value {
    let mut log = bench::log();
    let count = log.len();
    log.insert(
        count / 8,
        "Note: the spare lantern is kept in room 7319.\n".into(),
    );
    log.insert(
        count * 7 / 8,
        "Note: the password of the archive is marmalade.\n".into(),
    );
    json!({ "messages": [user(&format!("{}\n{question}", log.concat()))] })
}

/// The tools that the message calls, with what it gives them.
fn calls(message: &Value) -> Result<Vec<(String, Value)>, String> {
    let calls = message["tool_calls"]
        .as_array()
        .filter(|calls| !calls.is_empty());
    let calls = calls.ok_or("it did not call a tool")?;
    let read = |call: &Value| {
        let call = &call["function"];
        let given = call["arguments"].as_str().unwrap_or_default();
        let given = serde_json::from_str(given).map_err(|_| "the call was not valid JSON")?;
        Ok((call["name"].as_str().unwrap_or_default().into(), given))
    };
    calls.iter().map(read).collect()
}

fn first_call(message: &Value) -> Result<(String, Value), String> {
    let calls = calls(message)?.into_iter().next();
    calls.ok_or("it did not call a tool".into())
}

fn text_of(message: &Value) -> Result<&str, String> {
    let text = message["content"].as_str().map(str::trim);
    text.filter(|text| !text.is_empty())
        .ok_or("it gave no answer".into())
}

/// Tools take JSON between the marks of a code block too, so that passes.
fn json_of(message: &Value) -> Result<Value, String> {
    let text = text_of(message)?;
    let inside = text
        .strip_prefix("```json")
        .or(text.strip_prefix("```"))
        .and_then(|text| text.strip_suffix("```"));
    serde_json::from_str(inside.unwrap_or(text).trim())
        .map_err(|_| "the answer was not only valid JSON".into())
}

/// Whether the calls make `file` what it is with `old` replaced by `new`.
fn is_edited(message: &Value, file: &str, old: &str, new: &str) -> Verdict {
    let mut now = file.to_string();
    for (_, given) in calls(message)? {
        let part = |name: &str| given[name].as_str().map(|text| text.replace("\r\n", "\n"));
        let (Some(old), Some(new)) = (part("old_text"), part("new_text")) else {
            return Err("a field of the call was missing".into());
        };
        match now.matches(&old).count() {
            1 if !old.is_empty() => now = now.replacen(&old, &new, 1),
            0 => return Err("the text to replace was not in the file".into()),
            _ => return Err("the text to replace was in the file more than once".into()),
        }
    }
    demand(
        now.trim_end() == file.replacen(old, new, 1).trim_end(),
        || "the file was not as asked afterwards".into(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn call(name: &str, given: Value) -> Value {
        json!({ "tool_calls": [{ "function": { "name": name, "arguments": given.to_string() } }] })
    }

    fn says(text: &str) -> Value {
        json!({ "content": text })
    }

    fn check(name: &str, message: &Value) -> Verdict {
        let task = TASKS.iter().find(|task| task.name == name).unwrap();
        let answer = json!({ "choices": [{ "message": message, "finish_reason": "stop" }] });
        judge(task, 200, &answer.to_string())
    }

    #[test]
    fn tools_have_to_be_called_with_the_right_fields() {
        let reads = |path: &str| check("Reading a file", &call("read_file", json!({"path": path})));
        assert_eq!(reads("./src/config.rs"), Ok(()));
        assert!(reads("config.rs").unwrap_err().contains("“config.rs”"));
        assert!(check("Reading a file", &says("It loads.")).is_err());

        let name = "Filling in a tool's fields";
        let given =
            |most: Value| json!({"word": "TODO", "folders": ["tests/", "src"], "most": most});
        assert_eq!(check(name, &call("search_code", given(json!(20)))), Ok(()));
        assert!(check(name, &call("search_code", given(json!("20")))).is_err());
        let broken = json!({ "tool_calls": [{ "function": { "name": "search_code", "arguments": "{\"word\"" } }] });
        assert!(check(name, &broken).unwrap_err().contains("valid JSON"));
        assert_eq!(
            check("Using what a tool found", &says("Port 7,462.")),
            Ok(())
        );
        assert!(check("Using what a tool found", &says("Port 9310.")).is_err());
    }

    #[test]
    fn json_may_be_in_a_code_block_but_not_among_words() {
        let name = "An object with set fields";
        let json = r#"{"encrypted": false, "ports": [8080, 9090], "name": "Gateway"}"#;
        assert_eq!(check(name, &says(json)), Ok(()));
        assert_eq!(check(name, &says(&format!("```json\n{json}\n```"))), Ok(()));
        assert!(check(name, &says(&format!("Here it is: {json}"))).is_err());
        let list = r#"[{"file":"src/a.rs","line":12,"message":"expected \",\" or \"}\""},{"line":7,"file":"src/b.rs","message":"unused variable: `x`"}]"#;
        assert_eq!(check("A list with quoted text", &says(list)), Ok(()));
    }

    #[test]
    fn an_edit_is_carried_out_as_a_coding_tool_does() {
        let edit = |name: &str, old: &str, new: &str| {
            check(
                name,
                &call(
                    "edit_file",
                    json!({"path": "demo.py", "old_text": old, "new_text": new}),
                ),
            )
        };
        let like = "Changing one of two like lines";
        assert_eq!(edit(like, "\nTIMEOUT = 30", "\nTIMEOUT = 60"), Ok(()));
        assert!(
            edit(like, "TIMEOUT = 30", "TIMEOUT = 60")
                .unwrap_err()
                .contains("more than once")
        );
        assert!(
            edit(like, "TIMEOUT=30", "TIMEOUT=60")
                .unwrap_err()
                .contains("not in the file")
        );
        let both = "RETRY_TIMEOUT = 30\nTIMEOUT = 30";
        assert!(edit(like, both, "RETRY_TIMEOUT = 60\nTIMEOUT = 60").is_err());
        let right = "Changing the right function";
        let old = "def welcome(name):\n    text = \"Hello, \"";
        assert_eq!(edit(right, old, &old.replace("Hello", "Welcome")), Ok(()));
        assert_eq!(
            edit("Adding a line", "import json\n", "import json\nimport os\n"),
            Ok(())
        );
    }

    #[test]
    fn the_result_says_what_went_wrong() {
        let refused = judge(&TASKS[0], 500, r#"{"error":{"message":"no tools"}}"#);
        assert!(refused.as_ref().unwrap_err().contains("(500): no tools"));
        let cut = r#"{"choices":[{"message":{"content":""},"finish_reason":"length"}]}"#;
        assert!(judge(&TASKS[0], 200, cut).unwrap_err().contains("4096"));
        let mut verdicts = vec![Ok(()); COUNT];
        verdicts[0] = refused;
        let skills = Skills::new("id".into(), &verdicts);
        assert_eq!(skills.score(), "9 of 10");
        assert!(skills.summary().starts_with("Tools 2 of 3 · JSON 2 of 2"));
        assert!(skills.failed[0].starts_with("Reading a file: the server"));
        let failed = vec!["a".to_string(); 4];
        let bad = Skills {
            failed,
            ..skills.clone()
        };
        assert_eq!(bad.reasons(), "a. a. And 2 more");
        let text = toml::to_string(&skills).unwrap();
        assert_eq!(toml::from_str::<Skills>(&text).unwrap(), skills);
    }

    #[test]
    fn both_facts_are_in_the_long_prompt() {
        let text = recall("?").to_string();
        assert!(text.contains("7319") && text.contains("marmalade") && text.len() > 20_000);
    }
}
