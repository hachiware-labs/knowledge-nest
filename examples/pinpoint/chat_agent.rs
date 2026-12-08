//! An agent that gives the tools to a model over its HTTP API: an example of `Agent`, shared
//! by the examples. pinpoint-bench itself calls no model.
//!
//! Copied from `examples/common/chat_agent.rs` of pinpoint-bench 0.1.0 (MIT), whose examples
//! are not part of the published library, with `--reasoning-summary` added (docs/eval.md 7.3).
//!
//! It speaks three APIs, chosen with `--provider`:
//!
//! - `anthropic`: the Messages API of Claude (the default), with `ANTHROPIC_API_KEY`.
//! - `responses`: the Responses API of OpenAI, with `OPENAI_API_KEY`. Reasoning models of
//!   OpenAI take tools with reasoning only here.
//! - `openai`: an API in the form of Chat Completions, with `OPENAI_API_KEY`. Many services and
//!   local servers take this form; give their address with `--base-url`, and the variable that
//!   holds their key with `--key-env`.
//!
//! The loop is the same for all: send the conversation, pass each call of a tool to the relay,
//! send the results back, and stop once `submit` is taken. A model that ends without calling
//! `submit` is asked once to call it.

// Each example uses a part of this file.
#![allow(dead_code)]

use std::time::Duration;

use pinpoint_bench::{
    Agent, AgentInfo, AgentReport, AgentRequest, Error, ErrorKind, McpTool, Result, SUBMIT,
    ToolDefinition, Turn, Usage,
};
use serde_json::{Value, json};

/// The version of this agent, for `run.json`.
const VERSION: &str = "1";

/// The most replies of the model a task gets. The relay stops the tools after 30 calls.
const MAX_TURNS: u32 = 40;

/// The most output tokens of one reply.
const MAX_TOKENS: u32 = 16_000;

/// How many times a request that the service could not take now is sent again.
const RETRIES: u32 = 5;

/// What is sent when the model stops without answering.
const REMINDER: &str = "Call `submit` with the places to change, the most certain first.";

/// The API of the model.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Provider {
    /// The Messages API of Claude.
    Anthropic,
    /// An API in the form of Chat Completions.
    OpenAi,
    /// The Responses API of OpenAI.
    Responses,
}

/// An agent that calls a model.
pub struct ChatAgent {
    provider: Provider,
    model: String,
    base_url: String,
    key: String,
    /// The effort of a Claude model (`low`, `medium`, `high`, ...), or none to leave it out.
    effort: Option<String>,
    /// Whether to ask the Responses API for a summary of the reasoning, kept as what the agent
    /// said in the conversation of the results.
    reasoning_summary: bool,
    http: ureq::Agent,
}

/// The options of the agent on a command line, for the help of an example.
pub const OPTIONS: &str = "  --provider anthropic|responses|openai
                               the API of the model: the Messages API of Claude, the
                               Responses API of OpenAI, or Chat Completions (default: anthropic)
  --model NAME                 the model (default: claude-opus-5-5 with anthropic)
  --base-url URL               the address of the API (default: that of the provider,
                               or ANTHROPIC_BASE_URL / OPENAI_BASE_URL)
  --key-env NAME               the variable that holds the key (default: ANTHROPIC_API_KEY
                               or OPENAI_API_KEY)
  --effort LEVEL|none          the effort of a Claude model (default: medium), or the effort
                               of reasoning with responses and openai (default: the model's)
  --reasoning-summary          keep a summary of the reasoning of each reply in the conversation
                               of the results, with responses; the model reads the same
                               conversation as without it";

impl ChatAgent {
    /// Takes the options of the agent out of `args`, and leaves the rest.
    pub fn from_args(args: &mut Vec<String>) -> Result<Self> {
        let mut take = |name: &str| take_option(args, name);
        let provider = match take("--provider")?.as_deref() {
            None | Some("anthropic") => Provider::Anthropic,
            Some("openai") => Provider::OpenAi,
            Some("responses") => Provider::Responses,
            Some(other) => return Err(usage(format!("no provider {other}"))),
        };
        let model = take("--model")?;
        let base_url = take("--base-url")?;
        let key_env = take("--key-env")?;
        let effort = take("--effort")?;
        let reasoning_summary = take_flag(args, "--reasoning-summary");
        if reasoning_summary && provider != Provider::Responses {
            return Err(usage("--reasoning-summary needs --provider responses"));
        }
        let (default_url, url_env, default_key_env) = match provider {
            Provider::Anthropic => (
                "https://api.anthropic.com",
                "ANTHROPIC_BASE_URL",
                "ANTHROPIC_API_KEY",
            ),
            Provider::OpenAi | Provider::Responses => (
                "https://api.openai.com/v1",
                "OPENAI_BASE_URL",
                "OPENAI_API_KEY",
            ),
        };
        let model = match (model, provider) {
            (Some(model), _) => model,
            (None, Provider::Anthropic) => "claude-opus-5-5".into(),
            (None, _) => return Err(usage("--model is needed with responses and openai")),
        };
        let base_url = base_url
            .or_else(|| std::env::var(url_env).ok().filter(|url| !url.is_empty()))
            .unwrap_or_else(|| default_url.into());
        let key_env = key_env.unwrap_or_else(|| default_key_env.into());
        let key = std::env::var(&key_env)
            .map_err(|_| usage(format!("set {key_env} to the key of the API")))?;
        let effort = match (effort.as_deref(), provider) {
            (Some("none"), Provider::Anthropic)
            | (None, Provider::OpenAi | Provider::Responses) => None,
            (Some(level), _) => Some(level.to_owned()),
            (None, Provider::Anthropic) => Some("medium".into()),
        };
        let http = ureq::Agent::config_builder()
            .http_status_as_error(false)
            .timeout_global(Some(Duration::from_secs(600)))
            .build()
            .into();
        Ok(Self {
            provider,
            model,
            base_url: base_url.trim_end_matches('/').to_owned(),
            key,
            effort,
            reasoning_summary,
            http,
        })
    }

    /// Sends a request, again after a pause when the service is busy, and returns the JSON of
    /// the answer.
    fn post(&self, path: &str, body: &Value) -> Result<Value> {
        let url = format!("{}{path}", self.base_url);
        let body = body.to_string();
        let mut pause = Duration::from_secs(2);
        for attempt in 0..=RETRIES {
            let request = self
                .http
                .post(&url)
                .header("content-type", "application/json");
            let request = match self.provider {
                Provider::Anthropic => request
                    .header("x-api-key", &self.key)
                    .header("anthropic-version", "2026-10-21"),
                Provider::OpenAi | Provider::Responses => {
                    request.header("authorization", format!("Bearer {}", self.key))
                }
            };
            let (status, retry_after, text) = match request.send(&body) {
                Ok(mut response) => {
                    let retry_after = response
                        .headers()
                        .get("retry-after")
                        .and_then(|value| value.to_str().ok())
                        .and_then(|value| value.parse::<u64>().ok());
                    let text = response.body_mut().read_to_string().map_err(network)?;
                    (response.status().as_u16(), retry_after, text)
                }
                Err(error) if attempt < RETRIES => {
                    eprintln!("  {url}: {error}; trying again");
                    std::thread::sleep(pause);
                    pause *= 2;
                    continue;
                }
                Err(error) => return Err(network(error)),
            };
            if status == 200 {
                return serde_json::from_str(&text)
                    .map_err(|error| agent_error(format!("{url}: {error}")));
            }
            // Too many requests, or the service is busy or failed: wait and send it again.
            if matches!(status, 408 | 429 | 500..=599) && attempt < RETRIES {
                let wait = retry_after.map_or(pause, Duration::from_secs);
                eprintln!("  {url}: {status}; trying again in {} s", wait.as_secs());
                std::thread::sleep(wait);
                pause *= 2;
                continue;
            }
            return Err(agent_error(format!("{url}: {status}: {text}")));
        }
        unreachable!("the last attempt returns")
    }
}

impl Agent for ChatAgent {
    fn describe(&self) -> AgentInfo {
        let provider = match self.provider {
            Provider::Anthropic => "anthropic",
            Provider::OpenAi => "openai",
            Provider::Responses => "responses",
        };
        AgentInfo {
            name: format!("chat-agent/{provider}"),
            version: Some(
                [
                    Some(VERSION.to_owned()),
                    self.effort
                        .as_ref()
                        .map(|effort| format!("effort={effort}")),
                    self.reasoning_summary
                        .then(|| "reasoning-summary".to_owned()),
                ]
                .into_iter()
                .flatten()
                .collect::<Vec<_>>()
                .join(" "),
            ),
            model: Some(self.model.clone()),
            applies_system_prompt: true,
        }
    }

    fn solve(&self, request: &AgentRequest<'_>, tools: &mut dyn McpTool) -> Result<AgentReport> {
        let definitions = tools.tools()?;
        let mut chat: Box<dyn Conversation> = match self.provider {
            Provider::Anthropic => Box::new(Messages::new(self, request, &definitions)),
            Provider::OpenAi => Box::new(ChatCompletions::new(self, request, &definitions)),
            Provider::Responses => Box::new(Responses::new(self, request, &definitions)),
        };
        let mut conversation = Vec::new();
        let mut total = Usage::default();
        let mut reminded = false;
        for _ in 0..MAX_TURNS {
            if request.cancel.is_cancelled() {
                break;
            }
            let reply = chat.send(self)?;
            if !reply.thinking.is_empty() {
                conversation.push(Turn::Assistant {
                    text: reply.thinking.clone(),
                });
            }
            if !reply.text.is_empty() {
                conversation.push(Turn::Assistant {
                    text: reply.text.clone(),
                });
            }
            add(&mut total, &reply.usage);
            conversation.push(Turn::Usage(reply.usage));
            if reply.calls.is_empty() {
                // A refusal, or a model that keeps stopping, ends the task without an answer.
                if reply.refused || reminded {
                    break;
                }
                reminded = true;
                chat.remind();
                continue;
            }
            let mut results = Vec::new();
            let mut submitted = false;
            for call in reply.calls {
                conversation.push(Turn::ToolCall {
                    tool: call.name.clone(),
                    arguments: call.arguments.clone(),
                });
                let output = tools.call(&call.name, &call.arguments)?;
                conversation.push(Turn::ToolResult {
                    tool: call.name.clone(),
                    text: output.text.clone(),
                    error: output.error,
                });
                submitted |= call.name == SUBMIT && !output.error;
                results.push((call.id, output.text, output.error));
            }
            if submitted {
                break;
            }
            chat.results(results);
        }
        Ok(AgentReport {
            usage: Some(total),
            conversation: Some(conversation),
        })
    }
}

/// A call of a tool the model asked for.
struct Call {
    id: String,
    name: String,
    arguments: Value,
}

/// One reply of the model.
struct Reply {
    text: String,
    /// The summary of the reasoning, when it was asked for.
    thinking: String,
    calls: Vec<Call>,
    usage: Usage,
    refused: bool,
}

/// A conversation in the form of one API.
trait Conversation {
    /// Sends the conversation, and keeps the reply in it.
    fn send(&mut self, agent: &ChatAgent) -> Result<Reply>;
    /// Adds the results of the calls: the id of the call, the text, and whether it failed.
    fn results(&mut self, results: Vec<(String, String, bool)>);
    /// Asks the model to answer.
    fn remind(&mut self);
}

/// The Messages API of Claude.
struct Messages {
    body: Value,
}

impl Messages {
    fn new(agent: &ChatAgent, request: &AgentRequest<'_>, tools: &[ToolDefinition]) -> Self {
        let tools: Vec<Value> = tools
            .iter()
            .map(|tool| {
                json!({
                    "name": tool.name,
                    "description": tool.description.clone().unwrap_or_default(),
                    "input_schema": tool.input_schema,
                })
            })
            .collect();
        let mut body = json!({
            "model": agent.model,
            "max_tokens": MAX_TOKENS,
            "system": request.system_prompt,
            "tools": tools,
            "messages": [{"role": "user", "content": request.prompt}],
            // The tools, the system prompt and the turns before are read from the cache.
            "cache_control": {"type": "ephemeral"},
        });
        if let Some(effort) = &agent.effort {
            body["output_config"] = json!({"effort": effort});
        }
        Self { body }
    }

    fn messages(&mut self) -> &mut Vec<Value> {
        self.body["messages"]
            .as_array_mut()
            .expect("the messages are an array")
    }
}

impl Conversation for Messages {
    fn send(&mut self, agent: &ChatAgent) -> Result<Reply> {
        let answer = agent.post("/v1/messages", &self.body)?;
        let content = answer["content"].clone();
        let mut text = String::new();
        let mut calls = Vec::new();
        for block in content.as_array().into_iter().flatten() {
            match block["type"].as_str() {
                Some("text") => text.push_str(block["text"].as_str().unwrap_or("")),
                Some("tool_use") => calls.push(Call {
                    id: block["id"].as_str().unwrap_or("").to_owned(),
                    name: block["name"].as_str().unwrap_or("").to_owned(),
                    arguments: block["input"].clone(),
                }),
                _ => {}
            }
        }
        // The whole content goes back as it is, thinking included.
        self.messages()
            .push(json!({"role": "assistant", "content": content}));
        let usage = &answer["usage"];
        Ok(Reply {
            text,
            thinking: String::new(),
            calls,
            usage: Usage {
                input_tokens: number(&usage["input_tokens"])
                    + number(&usage["cache_read_input_tokens"])
                    + number(&usage["cache_creation_input_tokens"]),
                output_tokens: number(&usage["output_tokens"]),
                cache_read_tokens: usage["cache_read_input_tokens"].as_u64(),
                cache_write_tokens: usage["cache_creation_input_tokens"].as_u64(),
            },
            refused: answer["stop_reason"] == "refusal",
        })
    }

    fn results(&mut self, results: Vec<(String, String, bool)>) {
        // All the results of one reply go back in one message.
        let content: Vec<Value> = results
            .into_iter()
            .map(|(id, text, error)| {
                json!({"type": "tool_result", "tool_use_id": id, "content": text, "is_error": error})
            })
            .collect();
        self.messages()
            .push(json!({"role": "user", "content": content}));
    }

    fn remind(&mut self) {
        self.messages()
            .push(json!({"role": "user", "content": REMINDER}));
    }
}

/// An API in the form of Chat Completions.
struct ChatCompletions {
    body: Value,
}

impl ChatCompletions {
    fn new(agent: &ChatAgent, request: &AgentRequest<'_>, tools: &[ToolDefinition]) -> Self {
        let tools: Vec<Value> = tools
            .iter()
            .map(|tool| {
                json!({"type": "function", "function": {
                    "name": tool.name,
                    "description": tool.description.clone().unwrap_or_default(),
                    "parameters": tool.input_schema,
                }})
            })
            .collect();
        let mut body = json!({
            "model": agent.model,
            "tools": tools,
            "messages": [
                {"role": "system", "content": request.system_prompt},
                {"role": "user", "content": request.prompt},
            ],
        });
        if let Some(effort) = &agent.effort {
            body["reasoning_effort"] = json!(effort);
        }
        Self { body }
    }

    fn messages(&mut self) -> &mut Vec<Value> {
        self.body["messages"]
            .as_array_mut()
            .expect("the messages are an array")
    }
}

impl Conversation for ChatCompletions {
    fn send(&mut self, agent: &ChatAgent) -> Result<Reply> {
        let answer = agent.post("/chat/completions", &self.body)?;
        let choice = &answer["choices"][0];
        let message = choice["message"].clone();
        let calls = message["tool_calls"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|call| Call {
                id: call["id"].as_str().unwrap_or("").to_owned(),
                name: call["function"]["name"].as_str().unwrap_or("").to_owned(),
                // The arguments come as a string of JSON; one that does not parse is passed
                // on as a string, and the tool answers that it is wrong.
                arguments: call["function"]["arguments"]
                    .as_str()
                    .map(|text| serde_json::from_str(text).unwrap_or(json!(text)))
                    .unwrap_or(json!({})),
            })
            .collect();
        let text = message["content"].as_str().unwrap_or("").to_owned();
        let mut kept = json!({"role": "assistant", "content": message["content"]});
        if let Some(tool_calls) = message.get("tool_calls").filter(|calls| !calls.is_null()) {
            kept["tool_calls"] = tool_calls.clone();
        }
        self.messages().push(kept);
        let usage = &answer["usage"];
        let cached = usage["prompt_tokens_details"]["cached_tokens"].as_u64();
        Ok(Reply {
            text,
            thinking: String::new(),
            calls,
            usage: Usage {
                input_tokens: number(&usage["prompt_tokens"]),
                output_tokens: number(&usage["completion_tokens"]),
                cache_read_tokens: cached,
                cache_write_tokens: None,
            },
            refused: choice["finish_reason"] == "content_filter",
        })
    }

    fn results(&mut self, results: Vec<(String, String, bool)>) {
        for (id, text, error) in results {
            let content = if error {
                format!("Error: {text}")
            } else {
                text
            };
            self.messages()
                .push(json!({"role": "tool", "tool_call_id": id, "content": content}));
        }
    }

    fn remind(&mut self) {
        self.messages()
            .push(json!({"role": "user", "content": REMINDER}));
    }
}

/// The exit of an example: the message of an error, and 2 for a wrong command line.
pub fn exit(result: Result<()>) -> std::process::ExitCode {
    match result {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("error: {error}");
            std::process::ExitCode::from(if error.kind() == ErrorKind::Usage {
                2
            } else {
                1
            })
        }
    }
}

/// Takes the flag `name` out of `args`, and whether it was there.
pub fn take_flag(args: &mut Vec<String>, name: &str) -> bool {
    let before = args.len();
    args.retain(|arg| arg != name);
    args.len() != before
}

/// Takes `name` and its value out of `args`.
pub fn take_option(args: &mut Vec<String>, name: &str) -> Result<Option<String>> {
    let Some(index) = args.iter().position(|arg| arg == name) else {
        return Ok(None);
    };
    if index + 1 >= args.len() {
        return Err(usage(format!("{name} needs a value")));
    }
    let value = args.remove(index + 1);
    args.remove(index);
    Ok(Some(value))
}

/// The Responses API of OpenAI. Nothing is stored at OpenAI: the reasoning comes back
/// encrypted, and goes back with the rest of the conversation.
struct Responses {
    body: Value,
}

impl Responses {
    fn new(agent: &ChatAgent, request: &AgentRequest<'_>, tools: &[ToolDefinition]) -> Self {
        let tools: Vec<Value> = tools
            .iter()
            .map(|tool| {
                json!({
                    "type": "function",
                    "name": tool.name,
                    "description": tool.description.clone().unwrap_or_default(),
                    "parameters": tool.input_schema,
                })
            })
            .collect();
        let mut body = json!({
            "model": agent.model,
            "instructions": request.system_prompt,
            "tools": tools,
            "input": [{"role": "user", "content": request.prompt}],
            "store": false,
            "include": ["reasoning.encrypted_content"],
        });
        if let Some(effort) = &agent.effort {
            body["reasoning"]["effort"] = json!(effort);
        }
        if agent.reasoning_summary {
            body["reasoning"]["summary"] = json!("detailed");
        }
        Self { body }
    }

    fn input(&mut self) -> &mut Vec<Value> {
        self.body["input"]
            .as_array_mut()
            .expect("the input is an array")
    }
}

impl Conversation for Responses {
    fn send(&mut self, agent: &ChatAgent) -> Result<Reply> {
        let answer = agent.post("/responses", &self.body)?;
        let mut text = String::new();
        let mut calls = Vec::new();
        let mut refused = false;
        let mut output = answer["output"].as_array().cloned().unwrap_or_default();
        let mut thinking = Vec::new();
        for item in &mut output {
            match item["type"].as_str() {
                // The summary is kept for the results and left out of what goes back, so the
                // model reads the same conversation as without it.
                Some("reasoning") => {
                    for part in item["summary"].as_array().into_iter().flatten() {
                        if let Some(summary) = part["text"].as_str() {
                            thinking.push(summary.to_owned());
                        }
                    }
                    item["summary"] = json!([]);
                }
                Some("message") => {
                    for part in item["content"].as_array().into_iter().flatten() {
                        match part["type"].as_str() {
                            Some("output_text") => {
                                text.push_str(part["text"].as_str().unwrap_or(""))
                            }
                            Some("refusal") => refused = true,
                            _ => {}
                        }
                    }
                }
                Some("function_call") => calls.push(Call {
                    id: item["call_id"].as_str().unwrap_or("").to_owned(),
                    name: item["name"].as_str().unwrap_or("").to_owned(),
                    arguments: item["arguments"]
                        .as_str()
                        .map(|text| serde_json::from_str(text).unwrap_or(json!(text)))
                        .unwrap_or(json!({})),
                }),
                _ => {}
            }
        }
        // The whole output goes back, the encrypted reasoning included.
        self.input().extend(output);
        let usage = &answer["usage"];
        Ok(Reply {
            text,
            thinking: thinking.join("\n\n"),
            calls,
            usage: Usage {
                input_tokens: number(&usage["input_tokens"]),
                output_tokens: number(&usage["output_tokens"]),
                cache_read_tokens: usage["input_tokens_details"]["cached_tokens"].as_u64(),
                cache_write_tokens: None,
            },
            refused,
        })
    }

    fn results(&mut self, results: Vec<(String, String, bool)>) {
        for (id, text, error) in results {
            let output = if error {
                format!("Error: {text}")
            } else {
                text
            };
            self.input()
                .push(json!({"type": "function_call_output", "call_id": id, "output": output}));
        }
    }

    fn remind(&mut self) {
        self.input()
            .push(json!({"role": "user", "content": REMINDER}));
    }
}

fn number(value: &Value) -> u64 {
    value.as_u64().unwrap_or(0)
}

fn add(total: &mut Usage, usage: &Usage) {
    total.input_tokens += usage.input_tokens;
    total.output_tokens += usage.output_tokens;
    for (sum, part) in [
        (&mut total.cache_read_tokens, usage.cache_read_tokens),
        (&mut total.cache_write_tokens, usage.cache_write_tokens),
    ] {
        if let Some(part) = part {
            *sum = Some(sum.unwrap_or(0) + part);
        }
    }
}

fn usage(message: impl Into<String>) -> Error {
    Error::new(ErrorKind::Usage, message)
}

fn agent_error(message: impl Into<String>) -> Error {
    Error::new(ErrorKind::Agent, message)
}

fn network(error: ureq::Error) -> Error {
    Error::new(ErrorKind::Network, error.to_string())
}
