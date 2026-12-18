//! The OpenAI loop (TECHNICAL 9.5, S40-3): a session on a `backend: "openai"` profile sends
//! Responses requests through `https-stream`, shows the reply as the Claude backend's events are
//! shown, keeps the finished response in the wire history, and answers errors, usage limits,
//! `interrupt`, `cancel`, `delete` and a restart as 9.5 says. Tool calls go to `openai_calls`
//! (`tools.rs`, S40-4).
//!
//! The hooks live in `sessions.rs`; every state change here is made by a call that already holds
//! the session's record and accounts (`Cx`), or by a wrapper below that reads them.

use crate::active::Slots;
use crate::adapters::responses;
use crate::error::KernelError;
use crate::openai::answer::{self, backoff_ms, Failure, Sse};
use crate::openai::tools::{Call, CallState, Policy, SetupError, ToolSet, JOB};
use crate::openai::wire::{user_message, BodyArgs, Wire, WireItem, COMPACT_THRESHOLD};
use crate::openai::{skill, task};
use crate::overlay::apply_overlay;
use crate::profile::{parse_profile, Backend, Profile, Skill, SystemPrompt};
use crate::queue::Queue;
use crate::quota::Past;
use crate::record::{Activity, Deadline, Record, Stop, Turn};
use crate::sessions::{
    delta_only, input_text, wire_update, Acct, Called, Host, Kernel, Push, SinkOutcome, Step,
    StreamError, StreamKey, Work,
};
use crate::state::State;
use crate::transcript::Transcript;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

/// The `kind` of a request stream's `stream/<id>` (9.1).
pub(crate) const REQUEST: &str = "request";
const RETRY: &str = "retry";
const RESUME: &str = "resume";
const URL: &str = "https://api.openai.com/v1/responses";
/// The model's context window in tokens, as the `usage` item reports it (9.7).
pub const CONTEXT_WINDOW: u64 = 272_000;
/// The most bytes of the transcript's last assistant messages a summary restart carries (9.5).
pub const SUMMARY_BYTES: usize = 32 * 1024;
/// The most bytes of a non-2xx body the loop keeps to classify it (one host chunk, 9.5).
pub const ERROR_BODY: usize = 64 * 1024;

/// What the loop is doing (9.5). `Idle` is between turns.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(
    tag = "state",
    rename_all = "kebab-case",
    rename_all_fields = "kebab-case"
)]
pub enum Phase {
    #[default]
    Idle,
    /// An owner drive owns the account request; no host stream token is durable.
    Driving {
        turn: u64,
        attempt: u32,
    },
    /// Waiting to send: `wait` is the place in the FIFO (`slots/wait/<n>`), `attempt` the retry
    /// this request is.
    Ready {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        wait: Option<u64>,
        #[serde(default)]
        attempt: u32,
    },
    Requesting {
        stream: String,
        #[serde(default)]
        attempt: u32,
    },
    Retrying {
        attempt: u32,
    },
    Paused,
    /// A step's calls wait for the owner's answers (9.5, `waiting`).
    Waiting,
    /// A step's jobs run (9.5, `tools`); `wait` is the place in the FIFO while pending calls
    /// wait for a kernel or owner job slot.
    Tools {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        wait: Option<u64>,
    },
}

/// `loop/<id>` (9.1, 9.5).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", default)]
pub struct LoopState {
    #[serde(flatten)]
    pub phase: Phase,
    pub model: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
    /// Compiled once at `start`: the profile's prompt, then the overlay's append.
    pub instructions: String,
    /// The error text of the last failed request, kept when retries ran out (9.3).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_error: Option<String>,
    /// The turn ended `failed {too-large}`: the next input restarts from a summary.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub too_large: bool,
    /// Tokens and tool calls of the turn so far, for its `idle`.
    #[serde(skip_serializing_if = "is_zero")]
    pub turn_tokens: u64,
    #[serde(skip_serializing_if = "is_zero")]
    pub turn_calls: u64,
    /// Completed model steps of the turn, for `max-turns` (9.7 "Limits").
    #[serde(skip_serializing_if = "is_zero32")]
    pub turn_steps: u32,
    /// Remaining working milliseconds while a usage pause suspends the turn deadline.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub paused_turn_deadline: Option<u64>,
    /// Failed or denied calls in a row, for `max-tool-errors`; a success resets it.
    #[serde(skip_serializing_if = "is_zero32")]
    pub tool_errors_in_a_row: u32,
    /// The request under way (or next) is the one tool-free summary step of `max-turns`: a retry
    /// or a pause keeps it tool-free, and its response ends the turn.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub summary: bool,
    /// The policy holds the stage F limits (S134). A loop saved before them has none: its limits
    /// are compiled from the profile and overlay when it is next loaded (S134 r1 F1.8).
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub limits_compiled: bool,
    /// What the loop reads of the profile, compiled once at `start` (9.6).
    #[serde(skip_serializing_if = "Policy::is_empty")]
    pub policy: Policy,
    /// Rendered rows only. Skill files and revision digests are stored separately.
    #[serde(skip_serializing_if = "skill::Listing::is_empty")]
    pub skill_listing: skill::Listing,
    /// The session's handle on `agent-tools` and its described tools (9.5).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tools: Option<ToolSet>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub toolset_turn: Option<u64>,
    /// The calls of the step that have no output yet.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub calls: Vec<Call>,
    /// The input items of the owner's message that wait for the outputs of reissued calls
    /// (case 22): they go into the wire after those outputs, with the next request.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub held: Vec<Value>,
    /// The step's calls run one after another (a tool that is not `parallel`).
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub serial: bool,
    /// Job streams of the session that have not ended.
    #[serde(skip_serializing_if = "is_zero32")]
    pub jobs: u32,
    /// The `output_item.done` items of the response under way: its output when `completed` carries
    /// none (dev 18.3).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub items: Vec<Value>,
    /// The toolset consent the first request waits for (live; kept for `attach`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub consent: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub drive_status: Option<u16>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub drive_sse: bool,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub drive_error_body: String,
    #[serde(flatten)]
    pub wire: Wire,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OpenAiNext {
    Request(String),
    WaitUntil(u64),
    AwaitTools,
    Done,
}

impl LoopState {
    /// The counters of a turn (9.7 "Limits"), zero at each input that begins a turn.
    pub(crate) fn reset_turn(&mut self) {
        self.turn_tokens = 0;
        self.turn_calls = 0;
        self.turn_steps = 0;
        self.paused_turn_deadline = None;
        self.tool_errors_in_a_row = 0;
        self.summary = false;
    }
}

fn is_zero32(n: &u32) -> bool {
    *n == 0
}

fn is_zero(n: &u64) -> bool {
    *n == 0
}

/// `slots/wait/<n>` (9.1).
#[derive(Serialize, Deserialize)]
pub(crate) struct Waiting {
    pub(crate) session: String,
    pub(crate) boot: u64,
}

/// The call in hand: the slots and accounts it read, what it pushes, and the clock.
pub(crate) struct Cx<'a> {
    pub slots: &'a mut Slots,
    pub a: &'a mut Acct,
    pub work: &'a mut Work,
    pub past: Past,
    pub now: u64,
    /// `slots` changed and is not saved yet.
    pub dirty: bool,
}

/// What a turn adds to the wire before its request: a summary that starts the history anew
/// (`failed {too-large}`), and the input items.
#[derive(Debug, Clone, Default)]
pub(crate) struct Pending {
    summary: Option<String>,
    inputs: Vec<Value>,
}

/// How `launch` found the request: sent (before any write), waiting, or not sendable.
pub(crate) enum Launch {
    Wait,
    /// No request slot is free for a request the turn makes later, or the call may be another
    /// owner's: nothing is sent and the turn stops `busy` (9.5 Slots).
    Busy,
    Started(String),
    TooLarge,
    Host(String),
    /// The new toolset handle needs the opening call to commit.
    OpeningToolset,
    /// The toolset is usable and the session owes idempotent calls from before a restart: they
    /// run again before the request (case 22).
    Reissue,
    /// The toolsets wait for the participant's consent (9.5): the request is tried again.
    Consent(String),
    /// The toolsets cannot be opened: the turn ends `failed`.
    Failed(String),
}

/// What `start`, `say` and `interrupt` work out before their first write.
pub(crate) struct Prelaunch {
    pub ls: LoopState,
    go: Option<(Pending, Launch)>,
    skills: Vec<Skill>,
}

/// One item of a request stream, as the loop reads it.
enum Ev {
    Consent(String),
    Head {
        status: u16,
        sse: bool,
        cleared: bool,
    },
    BadHead,
    Data {
        bytes: Vec<u8>,
        status: u16,
    },
}

/// The `tools` of a request (9.5): the toolsets' definitions as described, then `task` for a root
/// that names delegates (9.7) and `skill` for a session with skills (11). A summary sends none.
fn request_tools(rec: &Record, ls: &LoopState) -> Vec<Value> {
    if ls.summary {
        return Vec::new();
    }
    let mut tools = ls
        .tools
        .as_ref()
        .map(|t| t.defs.clone())
        .unwrap_or_default();
    if rec.parent.is_none() && !ls.policy.delegates.is_empty() {
        tools.push(task::definition(&ls.policy.delegates));
    }
    if !ls.skill_listing.is_empty() {
        tools.push(skill::definition(&ls.skill_listing));
    }
    tools
}

fn request_json(body: &str) -> String {
    let body = serde_json::to_string(body).expect("a string serializes");
    format!(
        "{{\"url\":\"{URL}\",\"method\":\"POST\",\"headers\":{{\"content-type\":\"application/json\",\"accept\":\"text/event-stream\"}},\"body\":{body},\"account\":\"openai\",\"idle-s\":90}}"
    )
}

fn consent_what(v: &Value) -> Option<String> {
    if v.get("type").and_then(Value::as_str) != Some("consent-pending") {
        return None;
    }
    Some(
        v.get("what")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string(),
    )
}

/// The live `turn` push of a running turn with `activity` (9.3: live only).
fn running_push(rec: &Record, activity: Option<Activity>) -> Option<Push> {
    match rec.turn {
        Turn::Running { since, .. } => Some(Push::of(
            &rec.id,
            crate::sessions::turn_push(&Turn::Running { since, activity }),
        )),
        _ => None,
    }
}

/// The text of the final answer: the output text of the response's assistant messages, joined by
/// a blank line; none when it has no text.
fn final_text(output: &[Value]) -> Option<String> {
    let texts: Vec<String> = output
        .iter()
        .filter(|i| i["type"] == "message")
        .map(|m| {
            m["content"]
                .as_array()
                .into_iter()
                .flatten()
                .filter(|c| c["type"] == "output_text")
                .filter_map(|c| c["text"].as_str())
                .collect::<String>()
        })
        .filter(|t| !t.is_empty())
        .collect();
    (!texts.is_empty()).then(|| texts.join("\n\n"))
}

fn limit(name: &str) -> Stop {
    Stop::Stopped { limit: name.into() }
}

fn failed(error: impl Into<String>) -> Stop {
    Stop::Failed {
        error: error.into(),
        cause: None,
    }
}

impl<S: State, H: Host> Kernel<S, H> {
    // ---- the loop state

    pub(crate) fn driven_step(
        &mut self,
        owner: &str,
        session: &str,
        turn: u64,
        act: impl FnOnce(&mut Self, &mut Record, &mut LoopState, &mut Cx) -> Result<(), KernelError>,
    ) -> Result<Called<Option<OpenAiNext>>, KernelError> {
        self.begin()?;
        let rec = self.load_owned(owner, session)?;
        if rec.backend != "openai" || rec.drive_turn != turn || !rec.drive_active {
            return Err(KernelError::Busy(
                "the OpenAI drive no longer owns this turn".into(),
            ));
        }
        let ls = self
            .loop_load(session)
            .ok_or_else(|| KernelError::Backend("OpenAI loop state is missing".into()))?;
        if !matches!(ls.phase, Phase::Driving { turn: t, .. } if t == turn) {
            return Err(KernelError::Busy("the OpenAI request is not active".into()));
        }
        let work = self.with_loop(
            session,
            |ls| matches!(ls.phase, Phase::Driving { turn: t, .. } if t == turn),
            act,
        )?;
        let rec = self.load_owned(owner, session)?;
        let ls = self
            .loop_load(session)
            .ok_or_else(|| KernelError::Backend("OpenAI loop state is missing".into()))?;
        let next = match ls.phase {
            Phase::Retrying { .. } | Phase::Paused => rec
                .deadlines
                .iter()
                .find(|d| d.what == RETRY || d.what == RESUME)
                .map(|d| OpenAiNext::WaitUntil(d.at))
                .or(Some(OpenAiNext::Done)),
            Phase::Tools { .. } | Phase::Waiting => Some(OpenAiNext::AwaitTools),
            Phase::Idle => Some(OpenAiNext::Done),
            _ => None,
        };
        let pushes = self.flush(work, rec.live.as_deref());
        Ok(Called {
            value: next,
            pushes,
        })
    }

    pub fn drive_openai_progress(
        &mut self,
        owner: &str,
        session: &str,
        turn: u64,
        what: &str,
    ) -> Result<Called<Option<OpenAiNext>>, KernelError> {
        self.driven_step(owner, session, turn, |_, rec, ls, cx| {
            ls.consent = Some(what.to_string());
            cx.work.pushes.extend(running_push(
                rec,
                Some(Activity::Consent {
                    what: what.to_string(),
                }),
            ));
            Ok(())
        })
    }

    pub fn drive_openai_head(
        &mut self,
        owner: &str,
        session: &str,
        turn: u64,
        status: u16,
        content_type: &str,
    ) -> Result<Called<Option<OpenAiNext>>, KernelError> {
        self.driven_step(owner, session, turn, |this, rec, ls, cx| {
            if ls.drive_status.is_some() {
                return Err(KernelError::Backend("duplicate response head".into()));
            }
            ls.drive_status = Some(status);
            ls.drive_sse = content_type
                .split(';')
                .next()
                .is_some_and(|s| s.trim().eq_ignore_ascii_case("text/event-stream"));
            if ls.consent.take().is_some() {
                cx.work.pushes.extend(running_push(rec, None));
            }
            if (200..300).contains(&status) && !ls.drive_sse {
                this.drive_release(cx, rec);
                this.apply_failure(
                    rec,
                    ls,
                    cx,
                    Failure::Fatal("the response is not an event stream".into()),
                )?;
            }
            Ok(())
        })
    }

    pub fn drive_openai_event(
        &mut self,
        owner: &str,
        session: &str,
        turn: u64,
        json_bytes: &[u8],
    ) -> Result<Called<Option<OpenAiNext>>, KernelError> {
        let mut result = self.driven_step(owner, session, turn, |this, rec, ls, cx| {
            let status = ls
                .drive_status
                .ok_or_else(|| KernelError::Backend("the response head is missing".into()))?;
            if !(200..300).contains(&status) {
                let room = ERROR_BODY.saturating_sub(ls.drive_error_body.len());
                ls.drive_error_body.push_str(&String::from_utf8_lossy(
                    &json_bytes[..json_bytes.len().min(room)],
                ));
                return Ok(());
            }
            if !ls.drive_sse {
                return Err(KernelError::Backend(
                    "the response is not an event stream".into(),
                ));
            }
            match answer::sse(json_bytes, cx.now) {
                Sse::Completed { usage, output } => {
                    this.drive_release(cx, rec);
                    this.driven_completed(
                        rec,
                        ls,
                        cx,
                        usage,
                        answer::usage_reported(json_bytes),
                        output,
                    )?;
                }
                Sse::Failed(failure) => {
                    this.drive_release(cx, rec);
                    this.apply_failure(rec, ls, cx, failure)?;
                }
                Sse::Unreadable(cause) => {
                    this.unknown_entry(
                        rec,
                        cx.past,
                        Value::String(format!("unreadable OpenAI event: {cause}")),
                        cx.now,
                        cx.work,
                    )?;
                }
                event => {
                    if let Sse::Item(item) = &event {
                        ls.items.push(item.clone());
                    }
                    let value: Value = serde_json::from_slice(json_bytes).unwrap_or(Value::Null);
                    for out in responses::event(&value, cx.now) {
                        if let Some(e) = out.entry {
                            this.out_entry(rec, cx.past, e, cx.now, cx.work)?;
                        }
                        if let Some(u) = out.update {
                            cx.work
                                .pushes
                                .push(Push::of(&rec.id, wire_update(u, cx.now, cx.work.stored)));
                        }
                    }
                }
            }
            Ok(())
        })?;
        if self
            .loop_load(session)
            .is_some_and(|ls| matches!(ls.phase, Phase::Ready { .. }))
        {
            let next = self.drive_openai_resume(owner, session, turn)?;
            result.pushes.extend(next.pushes);
            result.value = next.value;
        }
        Ok(result)
    }

    pub fn drive_openai_end(
        &mut self,
        owner: &str,
        session: &str,
        turn: u64,
        transport_cause: Option<&str>,
    ) -> Result<Called<Option<OpenAiNext>>, KernelError> {
        if transport_cause.is_none() {
            if let Some(ls) = self.loop_load(session) {
                if matches!(
                    ls.phase,
                    Phase::Retrying { .. } | Phase::Paused | Phase::Ready { .. }
                ) {
                    return self.drive_openai_resume(owner, session, turn);
                }
                if matches!(ls.phase, Phase::Waiting | Phase::Tools { .. }) {
                    let rec = self.load_owned(owner, session)?;
                    if !rec.drive_active || rec.drive_turn != turn || rec.backend != "openai" {
                        return Err(KernelError::Busy(
                            "the OpenAI drive no longer owns this turn".into(),
                        ));
                    }
                    if !self.may_work(owner, &rec) {
                        return Err(self.work_access_error(owner, &rec));
                    }
                    let ready = if let Phase::Tools { wait } = ls.phase {
                        let slots = Slots::load(&mut self.state);
                        let acct = self.accounts(owner);
                        let earlier = self.earlier_job_waiter(&slots, wait.unwrap_or(slots.tail));
                        ls.calls.iter().any(|c| c.st == CallState::Pending)
                            && ls.jobs < self.limits.session_job
                            && slots.job < self.limits.job
                            && acct.owner.job_at(slots.boot) < self.limits.owner_job
                            && !earlier
                    } else {
                        false
                    };
                    return Ok(Called {
                        value: Some(if ready {
                            OpenAiNext::AwaitTools
                        } else {
                            OpenAiNext::WaitUntil(self.host.now().saturating_add(50))
                        }),
                        pushes: Vec::new(),
                    });
                }
            }
        }
        self.driven_step(owner, session, turn, |this, rec, ls, cx| {
            let failure = match ls.drive_status {
                Some(status) if !(200..300).contains(&status) => {
                    answer::error_body(status, ls.drive_error_body.as_bytes(), cx.now)
                }
                _ if transport_cause.is_some_and(|c| c.starts_with("consent-refused(")) => {
                    Failure::Fatal(transport_cause.unwrap().to_string())
                }
                _ => answer::ended(transport_cause, false).unwrap_or_else(|| {
                    Failure::Fatal("the response ended before it completed".into())
                }),
            };
            this.drive_release(cx, rec);
            this.apply_failure(rec, ls, cx, failure)
        })
    }

    pub(crate) fn drive_openai_resume(
        &mut self,
        owner: &str,
        session: &str,
        turn: u64,
    ) -> Result<Called<Option<OpenAiNext>>, KernelError> {
        let mut slots = self.begin()?;
        let mut rec = self.load_owned(owner, session)?;
        if !rec.drive_active || rec.drive_turn != turn || rec.backend != "openai" {
            return Err(KernelError::Busy(
                "the OpenAI drive no longer owns this turn".into(),
            ));
        }
        if !self.may_work(owner, &rec) {
            return Err(self.work_access_error(owner, &rec));
        }
        let mut ls = self
            .loop_load(session)
            .ok_or_else(|| KernelError::Backend("OpenAI loop state is missing".into()))?;
        let (attempt, deadline) = match ls.phase {
            Phase::Retrying { attempt } => (attempt, Some(RETRY)),
            Phase::Paused => (0, Some(RESUME)),
            Phase::Ready { attempt, .. } => (attempt, None),
            _ => return Err(KernelError::Busy("the OpenAI drive is not waiting".into())),
        };
        let at = match deadline {
            Some(deadline) => rec
                .deadlines
                .iter()
                .find(|d| d.what == deadline)
                .map(|d| d.at)
                .ok_or_else(|| KernelError::Busy("the OpenAI drive has no reset time".into()))?,
            None => 0,
        };
        let now = self.host.now();
        if now < at {
            return Ok(Called {
                value: Some(OpenAiNext::WaitUntil(at)),
                pushes: Vec::new(),
            });
        }
        let mut acct = self.accounts(owner);
        if slots.request >= self.limits.request
            || acct.owner.request_at(slots.boot) >= self.limits.owner_request
        {
            self.drive_end(
                owner,
                session,
                turn,
                crate::sessions::DriveOutcome::Limit("busy".into()),
            )?;
            return Ok(Called {
                value: Some(OpenAiNext::Done),
                pushes: Vec::new(),
            });
        }
        if ls.calls.is_empty() && !ls.held.is_empty() {
            let held = std::mem::take(&mut ls.held);
            ls.wire
                .append(&mut self.state, session, ls.wire.steps, None, held)?;
            self.loop_save(session, &ls)?;
        }
        // A persisted toolset description belongs to its earlier drive task. A new
        // claim must reopen it before sending a request or reissuing an owed call.
        let needs_tools = !ls.policy.toolsets.is_empty() && ls.toolset_turn != Some(turn);
        let request = if needs_tools {
            None
        } else {
            Some(self.openai_drive_request(&rec, None)?)
        };
        let before = rec.deadlines.clone();
        if let Some(deadline) = deadline {
            rec.deadlines.retain(|d| d.what != deadline);
        }
        if let Some(remaining) = ls.paused_turn_deadline.take() {
            rec.add_deadline(Deadline {
                what: "turn-deadline".into(),
                at: now.saturating_add(remaining),
            })?;
        }
        ls.phase = Phase::Driving { turn, attempt };
        ls.drive_status = None;
        ls.drive_sse = false;
        ls.drive_error_body.clear();
        slots.request += 1;
        acct.owner.open_request(slots.boot);
        self.sync_timer(&rec, &mut slots, &mut acct, &before, now, false);
        slots.save(&mut self.state)?;
        let mut work = Work::default();
        if matches!(rec.turn, Turn::Paused { .. }) {
            self.turn_to(
                &mut rec,
                acct.past,
                Turn::Running {
                    since: now,
                    activity: None,
                },
                now,
                &mut work,
            )?;
        }
        self.loop_save(session, &ls)?;
        rec.updated = now;
        self.seal(&mut rec)?;
        self.finish_as(None, &mut acct, false)?;
        let pushes = self.flush(work, rec.live.as_deref());
        Ok(Called {
            value: Some(request.map_or(OpenAiNext::AwaitTools, OpenAiNext::Request)),
            pushes,
        })
    }

    pub(crate) fn drive_release(&mut self, cx: &mut Cx, rec: &Record) {
        if rec.boot == cx.slots.boot {
            cx.slots.request = cx.slots.request.saturating_sub(1);
            cx.a.owner.close_request(cx.slots.boot);
            cx.dirty = true;
        }
    }

    fn driven_completed(
        &mut self,
        rec: &mut Record,
        ls: &mut LoopState,
        cx: &mut Cx,
        usage: answer::Usage,
        reported: bool,
        output: Vec<Value>,
    ) -> Result<(), KernelError> {
        let streamed = std::mem::take(&mut ls.items);
        let output = if output.is_empty() {
            streamed.clone()
        } else {
            output
        };
        ls.wire.steps += 1;
        let step = ls.wire.steps;
        ls.wire.append(
            &mut self.state,
            &rec.id,
            step,
            Some(&ls.model),
            output.clone(),
        )?;
        ls.turn_steps += 1;
        ls.turn_tokens += usage.input_tokens + usage.output_tokens;
        cx.work.pushes.push(Push::of(
            &rec.id,
            json!({"type":"usage",
            "context-used":usage.input_tokens,"context-window":CONTEXT_WINDOW,
            "compact-at":COMPACT_THRESHOLD}),
        ));
        for item in output
            .iter()
            .filter(|item| item["type"] == "compaction" && !streamed.contains(item))
        {
            let event = json!({"type":"response.output_item.done","item":item});
            for out in responses::event(&event, cx.now) {
                if let Some(entry) = out.entry {
                    self.out_entry(rec, cx.past, entry, cx.now, cx.work)?;
                }
            }
        }
        if !rec.turn.is_active() {
            ls.phase = Phase::Idle;
            ls.reset_turn();
            rec.drive_active = false;
            return Ok(());
        }
        let calls: Vec<Value> = output
            .iter()
            .filter(|v| v["type"] == "function_call")
            .cloned()
            .collect();
        let stop = match ls.policy.max_tokens {
            Some(_) if !reported => Some(failed("usage-unavailable")),
            Some(max) if ls.turn_tokens >= max => Some(limit("max-tokens")),
            _ if ls.summary => Some(limit("model-steps")),
            _ => None,
        };
        if calls.is_empty() {
            return self.end_turn_with(
                rec,
                ls,
                cx,
                stop.unwrap_or(Stop::Completed),
                final_text(&output),
            );
        }
        ls.turn_calls += calls.len() as u64;
        if let Some(stop) = stop {
            for call in &calls {
                self.put_aborted(rec, ls, cx, call)?;
            }
            return self.end_turn(rec, ls, cx, stop);
        }
        if ls.turn_steps >= ls.policy.max_turns.unwrap_or(1000) {
            for call in &calls {
                self.put_aborted(rec, ls, cx, call)?;
            }
            if !rec.turn.is_active() {
                return self.openai_stop(rec, ls, cx);
            }
            ls.summary = true;
            ls.phase = Phase::Ready {
                wait: None,
                attempt: 0,
            };
            return Ok(());
        }
        self.openai_calls(rec, ls, calls, cx)
    }

    pub(crate) fn openai_drive_start(
        &mut self,
        rec: &Record,
        input: &str,
        turn: u64,
    ) -> Result<(), KernelError> {
        let first_drive = self.loop_load(&rec.id).is_none();
        let mut ls = self.loop_for(rec);
        if first_drive && !ls.skill_listing.is_empty() {
            // The first driven request advertises this compiled listing. Keep the matching
            // files before the turn starts so later profile edits cannot change a skill result.
            let skills = self.compiled_of(rec).skills;
            skill::save(&mut self.state, &rec.id, skills)?;
        }
        ls.reset_turn();
        if ls.too_large {
            let summary = self.summary_text(rec);
            ls.wire
                .restart_from_summary(&mut self.state, &rec.id, &summary)?;
            ls.too_large = false;
        }
        let input = user_message(&input_text(input));
        if ls.calls.iter().any(|c| c.st == CallState::Reissue) {
            ls.held.push(input);
        } else {
            ls.wire
                .append(&mut self.state, &rec.id, 0, None, vec![input])?;
        }
        ls.phase = Phase::Driving { turn, attempt: 0 };
        ls.drive_status = None;
        ls.drive_sse = false;
        ls.drive_error_body.clear();
        self.loop_save(&rec.id, &ls)
    }

    pub(crate) fn loop_load(&mut self, id: &str) -> Option<LoopState> {
        let mut ls: LoopState = self
            .state
            .get(&format!("loop/{id}"))
            .and_then(|b| serde_json::from_slice(&b).ok())?;
        if !ls.limits_compiled {
            // A loop saved before stage F has no limits (S134 r1 F1.8): they are compiled from
            // the profile and overlay as they are now, once (fail closed: a cap the profile sets
            // applies, also to a turn in flight); the rest stays as compiled at `start`, and such
            // a root names no delegates. Saved with the loop's next change.
            if let Some(rec) = Record::load(&mut self.state, id) {
                if let Some(text) = self.profile_json(&rec.profile) {
                    if rec
                        .profile_digest
                        .as_deref()
                        .is_none_or(|d| crate::access::digest(text.as_bytes()) == d)
                    {
                        let c = self.compiled_of(&rec);
                        ls.policy.max_turns = c.max_turns;
                        ls.policy.max_tool_errors = c.max_tool_errors;
                        ls.policy.max_tokens = c.max_tokens;
                        ls.limits_compiled = true;
                    }
                }
            }
        }
        Some(ls)
    }

    /// The session's profile with its overlay applied (9.2).
    fn compiled_of(&mut self, rec: &Record) -> crate::profile::Profile {
        let json = self.profile_json(&rec.profile).unwrap_or_default();
        let json = crate::skill_offers::resolve_json(&mut self.state, &json).unwrap_or_default();
        let base = parse_profile(&json).0;
        apply_overlay(&base, &rec.overlay.clone().unwrap_or_default()).0
    }

    pub(crate) fn loop_save(&mut self, id: &str, ls: &LoopState) -> Result<(), KernelError> {
        let bytes = serde_json::to_vec(ls).expect("a loop state serializes");
        self.state
            .put(&format!("loop/{id}"), bytes)
            .map_err(|t| KernelError::TooLarge(t.0 as u64))
    }

    /// The session's loop state, or a new one from its profile and overlay (9.5: `instructions`
    /// are compiled once, at `start`).
    pub(crate) fn loop_for(&mut self, rec: &Record) -> LoopState {
        if let Some(ls) = self.loop_load(&rec.id) {
            return ls;
        }
        // Recovery must not compile a profile version the record never held. `prelaunch` refuses
        // this marker before it can start a request; timer-origin cleanup may still stop it.
        let Some(text) = self.profile_json(&rec.profile) else {
            return LoopState::default();
        };
        if rec
            .profile_digest
            .as_deref()
            .is_some_and(|d| crate::access::digest(text.as_bytes()) != d)
        {
            return LoopState::default();
        }
        let compiled = self.compiled_of(rec);
        let skills = compiled.skills.clone();
        Self::loop_from_profile(compiled, &skills)
    }

    /// Pin an adopted OpenAI skill at root admission, before the first drive.
    pub(crate) fn seed_adopted_openai(
        &mut self,
        rec: &Record,
        compiled: Profile,
    ) -> Result<(), KernelError> {
        let skills = compiled.skills.clone();
        skill::save(&mut self.state, &rec.id, skills.clone())?;
        self.loop_save(&rec.id, &Self::loop_from_profile(compiled, &skills))
    }

    pub(crate) fn loop_from_profile(compiled: Profile, skills: &[Skill]) -> LoopState {
        LoopState {
            limits_compiled: true,
            model: compiled.model.unwrap_or_default(),
            effort: compiled.effort,
            skill_listing: skill::listing(skills),
            policy: Policy {
                toolsets: compiled.toolsets,
                allow: compiled.allow,
                deny: compiled.deny,
                mode: compiled.mode,
                ask_expiry: compiled.ask_expiry,
                max_turns: compiled.max_turns,
                max_tool_errors: compiled.max_tool_errors,
                max_tokens: compiled.max_tokens,
                delegates: compiled.delegates,
                subagent_limits: compiled.subagent_limits,
                ask: compiled.ask,
                pre_tool_check: compiled.pre_tool_check,
                persist: compiled.persist,
            },
            instructions: match compiled.system_prompt {
                Some(SystemPrompt::Replace(s) | SystemPrompt::Append(s)) => s,
                None => String::new(),
            },
            ..LoopState::default()
        }
    }

    // ---- the request

    pub(crate) fn pending_for(&mut self, rec: &Record, ls: &LoopState, input: &str) -> Pending {
        Pending {
            summary: ls.too_large.then(|| self.summary_text(rec)),
            inputs: vec![user_message(&input_text(input))],
        }
    }

    /// Pure request preparation for an awaited drive. The wrapper issues this only after the
    /// native state transaction commits.
    pub(crate) fn openai_drive_request(
        &mut self,
        rec: &Record,
        input: Option<&str>,
    ) -> Result<String, KernelError> {
        let mut ls = self.loop_for(rec);
        if !ls.limits_compiled {
            return Err(KernelError::Backend(
                "OpenAI loop policy is unavailable".into(),
            ));
        }
        let pending =
            input.map_or_else(Pending::default, |input| self.pending_for(rec, &ls, input));
        let items = self.preview(rec, &ls, &pending);
        let reasoning = ls.effort.as_ref().map(|e| json!({ "effort": e }));
        let tools = request_tools(rec, &ls);
        let args = BodyArgs {
            session: &rec.id,
            model: &ls.model,
            instructions: &ls.instructions,
            tools: &tools,
            reasoning: reasoning.as_ref(),
            compact_threshold: COMPACT_THRESHOLD,
        };
        let body = ls
            .wire
            .body(&args, &items)
            .map_err(|_| KernelError::TooLarge(crate::openai::wire::BODY_MAX as u64))?;
        Ok(request_json(&body))
    }

    /// 9.5: the text of the transcript's last assistant messages, at most 32 KiB, newest kept.
    fn summary_text(&mut self, rec: &Record) -> String {
        let mut meta = rec.meta();
        let mut texts: Vec<String> = Vec::new();
        let mut bytes = 0usize;
        let mut before = Some(meta.last + 1);
        'pages: loop {
            let page = Transcript::new(&mut self.state, &rec.id, &mut meta).read(0, before, 256);
            let Ok(page) = page else { break };
            let Some(first) = page.entries.first() else {
                break;
            };
            let first_i = serde_json::from_str::<Value>(first)
                .ok()
                .and_then(|v| v["i"].as_u64())
                .unwrap_or(1);
            for line in page.entries.iter().rev() {
                let Ok(v) = serde_json::from_str::<Value>(line) else {
                    continue;
                };
                if v["kind"] != "message" || v["body"]["role"] != "agent" {
                    continue;
                }
                let text: String = v["body"]["content"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|c| c["text"].as_str())
                    .collect();
                if text.is_empty() {
                    continue;
                }
                bytes += text.len() + 2;
                texts.push(text);
                if bytes >= SUMMARY_BYTES {
                    break 'pages;
                }
            }
            if first_i <= 1 {
                break;
            }
            before = Some(first_i);
        }
        texts.reverse();
        let mut out = texts.join("\n\n");
        if out.len() > SUMMARY_BYTES {
            let mut cut = out.len() - SUMMARY_BYTES;
            while !out.is_char_boundary(cut) {
                cut += 1;
            }
            out = out[cut..].to_string();
        }
        out
    }

    /// The wire items the next request sends, with `pending` as it will be stored.
    fn preview(&mut self, rec: &Record, ls: &LoopState, pending: &Pending) -> Vec<WireItem> {
        let mut items = if pending.summary.is_some() {
            Vec::new()
        } else {
            ls.wire.active_items(&mut self.state, &rec.id)
        };
        let new = pending
            .summary
            .iter()
            .map(|s| user_message(s))
            .chain(pending.inputs.iter().cloned());
        for (i, item) in (ls.wire.next..).zip(new) {
            items.push(WireItem {
                i,
                step: ls.wire.steps,
                model: None,
                item,
            });
        }
        items
    }

    /// Builds the body and, when a request slot is free, starts the stream. Writes nothing (it
    /// sets only `ls.wire.trim` in memory), so a call can do it before its first write. In an
    /// items call (held) nothing is sent: the loop waits in the FIFO and the call's end sends it.
    fn launch(
        &mut self,
        rec: &Record,
        ls: &mut LoopState,
        slots: &Slots,
        a: &Acct,
        pending: &Pending,
        freeing: u32,
    ) -> Launch {
        if self.foreign {
            return Launch::Busy;
        }
        if self.held.is_some() {
            return Launch::Wait;
        }
        let room = slots.request.saturating_sub(freeing) < self.limits.request
            && a.owner.request_at(slots.boot).saturating_sub(freeing) < self.limits.owner_request;
        if !room {
            return Launch::Busy;
        }
        let task_active = crate::openai::tools::delegating(rec, ls);
        match self.tools_setup(ls, task_active, slots.boot) {
            Ok(()) => {}
            Err(SetupError::Opening) => return Launch::OpeningToolset,
            Err(SetupError::Consent(what)) => return Launch::Consent(what),
            Err(SetupError::Failed(e)) => return Launch::Failed(e),
        }
        if ls.calls.iter().any(|c| c.st == CallState::Reissue) {
            return Launch::Reissue;
        }
        if pending.summary.is_some() {
            ls.wire.trim = None;
        }
        let held;
        let pending = if ls.held.is_empty() {
            pending
        } else {
            held = Pending {
                summary: pending.summary.clone(),
                inputs: ls.held.iter().chain(&pending.inputs).cloned().collect(),
            };
            &held
        };
        let items = self.preview(rec, ls, pending);
        let reasoning = ls.effort.as_ref().map(|e| json!({ "effort": e }));
        let tools = request_tools(rec, ls);
        let args = BodyArgs {
            session: &rec.id,
            model: &ls.model,
            instructions: &ls.instructions,
            tools: &tools,
            reasoning: reasoning.as_ref(),
            compact_threshold: COMPACT_THRESHOLD,
        };
        let body = match ls.wire.body(&args, &items) {
            Ok(b) => b,
            Err(_) => return Launch::TooLarge,
        };
        match self.host.https_start(&request_json(&body)) {
            Ok(stream) => {
                self.opened = Some(stream.clone());
                Launch::Started(stream)
            }
            Err(e) => Launch::Host(e),
        }
    }

    /// What `start`, `say` and an `interrupt` replacement work out before their first write: the
    /// loop state, the input as wire items, and the request, sent at once. A host that refuses
    /// the request refuses the call (`backend`); no free request slot refuses it `busy`. `interrupting`: the request the
    /// session holds is about to be freed.
    pub(crate) fn openai_prelaunch(
        &mut self,
        rec: &Record,
        input: Option<&str>,
        slots: &Slots,
        a: &Acct,
        interrupting: bool,
    ) -> Result<Prelaunch, KernelError> {
        let ls = self.loop_for(rec);
        self.prelaunch(rec, input, slots, a, interrupting, ls)
    }

    #[allow(dead_code)] // Legacy synchronous admission retained until the async adapter migration.
    pub(crate) fn openai_start(
        &mut self,
        rec: &Record,
        input: &str,
        slots: &Slots,
        a: &Acct,
        mut compiled: Profile,
    ) -> Result<Prelaunch, KernelError> {
        let skills = std::mem::take(&mut compiled.skills);
        let ls = Self::loop_from_profile(compiled, &skills);
        let mut p = self.prelaunch(rec, Some(input), slots, a, false, ls)?;
        p.skills = skills;
        Ok(p)
    }

    fn prelaunch(
        &mut self,
        rec: &Record,
        input: Option<&str>,
        slots: &Slots,
        a: &Acct,
        interrupting: bool,
        mut ls: LoopState,
    ) -> Result<Prelaunch, KernelError> {
        if !ls.limits_compiled {
            return Err(KernelError::Refused(vec![crate::error::Problem::new(
                "profile",
                "changed since the participant allowed it",
            )
            .refusal(Backend::Openai, &ls.model)]));
        }
        let Some(input) = input else {
            return Ok(Prelaunch {
                ls,
                go: None,
                skills: Vec::new(),
            });
        };
        if interrupting {
            // The stop that follows discards a held input (S180 r1 F1.2): the request built here
            // must not carry it either.
            ls.held.clear();
        }
        let pending = self.pending_for(rec, &ls, input);
        let freeing = u32::from(interrupting && matches!(ls.phase, Phase::Requesting { .. }));
        let launch = self.launch(rec, &mut ls, slots, a, &pending, freeing);
        match launch {
            Launch::Host(e) => return Err(KernelError::Backend(e)),
            // The deputy's r4 ruling (F4.2): a request of the owner's call that finds no slot
            // does not wait in the FIFO, whose drain may run in another origin's call; the
            // call is refused `busy` before its first write and the owner sends again.
            Launch::Wait | Launch::Busy => {
                return Err(KernelError::Busy(format!(
                    "no request slot is free ({} in all, {} per owner)",
                    self.limits.request, self.limits.owner_request
                )));
            }
            _ => {}
        }
        Ok(Prelaunch {
            ls,
            go: Some((pending, launch)),
            skills: Vec::new(),
        })
    }

    /// The end of a call that began a turn: stores the input in the wire and registers the
    /// request (or its place in the FIFO). Saves the loop state.
    pub(crate) fn openai_finish(
        &mut self,
        rec: &mut Record,
        p: Prelaunch,
        cx: &mut Cx,
    ) -> Result<(), KernelError> {
        let Prelaunch { mut ls, go, skills } = p;
        skill::save(&mut self.state, &rec.id, skills)?;
        if let Some((pending, launch)) = go {
            ls.reset_turn();
            self.go(rec, &mut ls, cx, pending, Some(launch), 0)?;
        }
        self.loop_save(&rec.id, &ls)
    }

    /// Stores `pending` and takes the request's slot, or waits, or ends the turn (9.5 `ready`).
    pub(crate) fn go(
        &mut self,
        rec: &mut Record,
        ls: &mut LoopState,
        cx: &mut Cx,
        pending: Pending,
        launched: Option<Launch>,
        attempt: u32,
    ) -> Result<(), KernelError> {
        if !ls.limits_compiled {
            let reason = "changed since the participant allowed it";
            ls.last_error = Some(reason.into());
            return self.end_turn(
                rec,
                ls,
                cx,
                Stop::Failed {
                    error: "refused".into(),
                    cause: Some(reason.into()),
                },
            );
        }
        let launch = match launched {
            Some(l) => l,
            None => self.launch(rec, ls, cx.slots, cx.a, &pending, 0),
        };
        if ls.calls.iter().any(|c| c.st == CallState::Reissue) {
            // The input waits for the owed outputs, which go into the wire first (case 22), also
            // while the reopened toolset is not usable yet (S180 r1 F1.1).
            ls.held.extend(pending.inputs);
            if let Launch::Reissue = launch {
                return self.reissue(rec, ls, cx);
            }
        } else {
            if let Some(s) = &pending.summary {
                ls.wire.restart_from_summary(&mut self.state, &rec.id, s)?;
                ls.too_large = false;
            }
            let inputs: Vec<Value> = std::mem::take(&mut ls.held)
                .into_iter()
                .chain(pending.inputs)
                .collect();
            if !inputs.is_empty() {
                let step = ls.wire.steps;
                ls.wire
                    .append(&mut self.state, &rec.id, step, None, inputs)?;
            }
        }
        if let Some(t) = &ls.tools {
            if rec.handle.as_deref() != Some(t.handle.as_str()) {
                rec.handle = Some(t.handle.clone());
            }
        }
        match launch {
            Launch::Started(stream) => {
                if ls.consent.take().is_some() {
                    let push = running_push(rec, None);
                    cx.work.pushes.extend(push);
                }
                self.register_request(rec, ls, cx, stream, attempt)
            }
            Launch::Wait => self.enqueue(rec, ls, cx, attempt),
            Launch::Busy => self.stop_busy(rec, ls, cx),
            Launch::TooLarge => {
                ls.too_large = true;
                self.end_turn(rec, ls, cx, failed("too-large"))
            }
            Launch::Host(e) | Launch::Failed(e) => {
                ls.last_error = Some(e.clone());
                self.end_turn(rec, ls, cx, failed(e))
            }
            Launch::OpeningToolset => self.retry(rec, ls, cx, attempt, "opening toolset".into()),
            Launch::Reissue => unreachable!("handled above"),
            Launch::Consent(what) => {
                ls.consent = Some(what.clone());
                self.retry(rec, ls, cx, attempt, format!("consent-pending({what})"))?;
                if matches!(ls.phase, Phase::Retrying { .. }) {
                    let push = running_push(rec, Some(Activity::Consent { what }));
                    cx.work.pushes.extend(push);
                }
                Ok(())
            }
        }
    }

    /// Case 22 (9.5 "After a restart"): in the owner's own call, or a firing of her origin, with
    /// the toolset reopened and usable, the calls a restart kept run again under their keys, in
    /// call order within the job slots; the request follows their outputs.
    fn reissue(
        &mut self,
        rec: &mut Record,
        ls: &mut LoopState,
        cx: &mut Cx,
    ) -> Result<(), KernelError> {
        for c in &mut ls.calls {
            if c.st == CallState::Reissue {
                c.st = CallState::Pending;
            }
        }
        if let Some(t) = &ls.tools {
            if rec.handle.as_deref() != Some(t.handle.as_str()) {
                rec.handle = Some(t.handle.clone());
            }
        }
        if ls.consent.take().is_some() {
            let push = running_push(rec, None);
            cx.work.pushes.extend(push);
        }
        ls.phase = Phase::Tools { wait: None };
        self.settle_calls(rec, ls, cx, false)
    }

    fn register_request(
        &mut self,
        rec: &mut Record,
        ls: &mut LoopState,
        cx: &mut Cx,
        stream: String,
        attempt: u32,
    ) -> Result<(), KernelError> {
        let key = StreamKey::new(&rec.id, REQUEST);
        let bytes = serde_json::to_vec(&key).expect("a stream key serializes");
        self.state
            .put(&format!("stream/{stream}"), bytes)
            .map_err(|e| KernelError::TooLarge(e.0 as u64))?;
        rec.add_stream(stream.clone())?;
        cx.slots.request += 1;
        cx.a.owner.open_request(cx.slots.boot);
        cx.dirty = true;
        ls.phase = Phase::Requesting { stream, attempt };
        ls.items.clear();
        Ok(())
    }

    /// The request waits in the FIFO (9.5 Slots): `slots/wait/<n>` and `ready {wait}`.
    fn enqueue(
        &mut self,
        rec: &Record,
        ls: &mut LoopState,
        cx: &mut Cx,
        attempt: u32,
    ) -> Result<(), KernelError> {
        let n = self.fifo_entry(rec, cx)?;
        self.queued.push(n);
        ls.phase = Phase::Ready {
            wait: Some(n),
            attempt,
        };
        Ok(())
    }

    /// Takes the place `slots.tail` in the FIFO for the session and asks the call's end to send
    /// the oldest waiting work.
    pub(crate) fn fifo_entry(&mut self, rec: &Record, cx: &mut Cx) -> Result<u64, KernelError> {
        let n = cx.slots.tail;
        let entry = Waiting {
            session: rec.id.clone(),
            boot: cx.slots.boot,
        };
        self.state
            .put(
                &format!("slots/wait/{n}"),
                serde_json::to_vec(&entry).expect("an entry serializes"),
            )
            .map_err(|e| KernelError::TooLarge(e.0 as u64))?;
        cx.slots.tail += 1;
        cx.dirty = true;
        self.drain_due = true;
        Ok(n)
    }

    /// Frees a request stream's slot and keys; `cancel` ends the stream at the host too.
    fn release_request(&mut self, rec: &mut Record, stream: &str, cx: &mut Cx, cancel: bool) {
        self.state.delete(&format!("stream/{stream}"));
        if cancel {
            self.cancel_provider(stream);
        }
        rec.streams.retain(|s| s != stream);
        if rec.boot == cx.slots.boot {
            cx.slots.request = cx.slots.request.saturating_sub(1);
            cx.a.owner.close_request(cx.slots.boot);
            cx.dirty = true;
        }
        self.drain_due = true;
    }

    // ---- the end of a turn, errors, pauses

    /// The turn ends `idle {stop}`; the oldest queued input then starts the next turn.
    pub(crate) fn end_turn(
        &mut self,
        rec: &mut Record,
        ls: &mut LoopState,
        cx: &mut Cx,
        stop: Stop,
    ) -> Result<(), KernelError> {
        self.end_turn_with(rec, ls, cx, stop, None)
    }

    /// `end_turn`; `text` is the final answer of a turn that completed, for the `task` call a
    /// child's first turn resolves (9.7).
    pub(crate) fn end_turn_with(
        &mut self,
        rec: &mut Record,
        ls: &mut LoopState,
        cx: &mut Cx,
        stop: Stop,
        text: Option<String>,
    ) -> Result<(), KernelError> {
        let driven = rec.drive_active;
        let tokens = (ls.turn_tokens > 0).then_some(ls.turn_tokens);
        let tools = (ls.turn_calls > 0).then_some(ls.turn_calls);
        ls.phase = Phase::Idle;
        ls.reset_turn();
        ls.consent = None;
        // A turn that ends, however it ends, discards an input it held (S180 r2 F2.2).
        ls.held.clear();
        rec.deadlines
            .retain(|d| d.what != RETRY && d.what != RESUME && d.what != "turn-deadline");
        let idle = Turn::Idle {
            stop,
            seconds: None,
            tools,
            tokens,
        };
        self.turn_to(rec, cx.past, idle, cx.now, cx.work)?;
        // The first turn of a child resolves its root's call, before any queued input starts.
        self.end_task(rec, cx, text.as_deref())?;
        if driven {
            rec.drive_active = false;
            return Ok(());
        }
        if cx.past.is_past() || Self::room(rec).is_err() || !self.may_work(&rec.owner.clone(), rec)
        {
            return Ok(());
        }
        let mut q = Queue::load(&mut self.state, &rec.id);
        let Some(next) = q.take_oldest() else {
            return Ok(());
        };
        self.start_turn(
            rec,
            cx.past,
            next.input.clone(),
            false,
            None,
            cx.now,
            cx.work,
        )?;
        q.save(&mut self.state, &rec.id)?;
        cx.work.pushes.push(Push::of(&rec.id, q.push_value()));
        let pending = self.pending_for(rec, ls, &next.input);
        self.go(rec, ls, cx, pending, None, 0)
    }

    /// A request the turn makes later (after its jobs, at a retry, a resume or the next queued
    /// input) finds no request slot, or comes in a call that may be another owner's: it does not
    /// wait where another owner's call could send it (the deputy's r5 ruling). The turn stops
    /// `idle {stopped {limit: busy}}`, its wire, outputs and queue kept, as after a restart; the
    /// owner's next message continues it in her own call.
    fn stop_busy(
        &mut self,
        rec: &mut Record,
        ls: &mut LoopState,
        cx: &mut Cx,
    ) -> Result<(), KernelError> {
        let tokens = (ls.turn_tokens > 0).then_some(ls.turn_tokens);
        let tools = (ls.turn_calls > 0).then_some(ls.turn_calls);
        self.openai_stop(rec, ls, cx)?;
        if !rec.turn.is_active() {
            return Ok(());
        }
        let idle = Turn::Idle {
            stop: Stop::Stopped {
                limit: "busy".into(),
            },
            seconds: None,
            tools,
            tokens,
        };
        self.turn_to(rec, cx.past, idle, cx.now, cx.work)?;
        self.end_task(rec, cx, None)
    }

    /// Whether a session holding no timer yet finds none free (9.3).
    pub(crate) fn timer_capped(&self, rec: &Record, cx: &Cx) -> bool {
        rec.deadlines.is_empty()
            && (cx.slots.timers >= self.limits.timers
                || cx.a.owner.timers >= self.limits.owner_timers)
    }

    /// A usage limit (9.5): `paused {until}` with a `resume` deadline, or with no time when the
    /// reset is unknown or no timer is free.
    fn pause(
        &mut self,
        rec: &mut Record,
        ls: &mut LoopState,
        cx: &mut Cx,
        until: Option<u64>,
    ) -> Result<(), KernelError> {
        // A usage pause suspends working-time accounting for this turn.
        ls.paused_turn_deadline = rec
            .deadlines
            .iter()
            .find(|d| d.what == "turn-deadline")
            .map(|d| d.at.saturating_sub(cx.now));
        rec.deadlines
            .retain(|d| d.what != RETRY && d.what != RESUME && d.what != "turn-deadline");
        let at = until
            .map(|u| u.max(cx.now + 1000))
            .filter(|_| !self.timer_capped(rec, cx))
            .filter(|&at| {
                rec.add_deadline(Deadline {
                    what: RESUME.into(),
                    at,
                })
                .is_ok()
            });
        ls.phase = Phase::Paused;
        if at.is_none() {
            rec.drive_active = false;
        }
        self.turn_to(rec, cx.past, Turn::Paused { until: at }, cx.now, cx.work)
    }

    /// A retryable error (9.5): the next attempt after its backoff, or a pause with no time when
    /// the attempts ran out; no timer free ends the turn `failed {timers}` (9.3).
    fn retry(
        &mut self,
        rec: &mut Record,
        ls: &mut LoopState,
        cx: &mut Cx,
        failed_attempt: u32,
        msg: String,
    ) -> Result<(), KernelError> {
        ls.last_error = Some(msg);
        rec.deadlines
            .retain(|d| d.what != RETRY && d.what != RESUME);
        let attempt = failed_attempt + 1;
        let Some(ms) = backoff_ms(attempt) else {
            ls.phase = Phase::Paused;
            return self.turn_to(rec, cx.past, Turn::Paused { until: None }, cx.now, cx.work);
        };
        let deadline = Deadline {
            what: RETRY.into(),
            at: cx.now + ms,
        };
        if self.timer_capped(rec, cx) || rec.add_deadline(deadline).is_err() {
            return self.end_turn(rec, ls, cx, failed("timers"));
        }
        ls.phase = Phase::Retrying { attempt };
        Ok(())
    }

    pub(crate) fn apply_failure(
        &mut self,
        rec: &mut Record,
        ls: &mut LoopState,
        cx: &mut Cx,
        f: Failure,
    ) -> Result<(), KernelError> {
        let attempt = match &ls.phase {
            Phase::Requesting { attempt, .. } => *attempt,
            Phase::Driving { attempt, .. } => *attempt,
            _ => 0,
        };
        match f {
            Failure::UsageLimit { until } => self.pause(rec, ls, cx, until),
            Failure::Retryable(msg) => self.retry(rec, ls, cx, attempt, msg),
            Failure::Fatal(msg) => {
                ls.last_error = Some(msg.clone());
                self.end_turn(rec, ls, cx, failed(msg))
            }
        }
    }

    /// A response completed (9.5 `requesting`): its output goes to the wire, the owner gets
    /// `usage`, and the turn ends or the calls go on.
    fn on_completed(
        &mut self,
        rec: &mut Record,
        ls: &mut LoopState,
        cx: &mut Cx,
        usage: answer::Usage,
        reported: bool,
        output: Vec<Value>,
    ) -> Result<(), KernelError> {
        // dev 18.3: a stream may carry the items only as `output_item.done` events.
        let streamed = std::mem::take(&mut ls.items);
        let output = if output.is_empty() {
            streamed.clone()
        } else {
            output
        };
        ls.wire.steps += 1;
        let step = ls.wire.steps;
        let model = ls.model.clone();
        ls.wire
            .append(&mut self.state, &rec.id, step, Some(&model), output.clone())?;
        ls.turn_steps += 1;
        ls.turn_tokens += usage.input_tokens + usage.output_tokens;
        ls.last_error = None;
        cx.work.pushes.push(Push::of(
            &rec.id,
            json!({
                "type": "usage",
                "context-used": usage.input_tokens,
                "context-window": CONTEXT_WINDOW,
                "compact-at": COMPACT_THRESHOLD,
            }),
        ));
        // A compaction that did not stream is marked now (9.5 "Compaction items").
        for c in output
            .iter()
            .filter(|i| i["type"] == "compaction" && !streamed.contains(i))
        {
            let event = json!({"type": "response.output_item.done", "item": c});
            for out in responses::event(&event, cx.now) {
                if let Some(e) = out.entry {
                    self.out_entry(rec, cx.past, e, cx.now, cx.work)?;
                }
            }
        }
        if !rec.turn.is_active() {
            // The marker not stored past the quota ended the turn `stopped {quota}` (9.3): the
            // loop stops and the completion does not end the turn again.
            return self.openai_stop(rec, ls, cx);
        }
        let final_items = output.clone();
        let calls: Vec<Value> = output
            .into_iter()
            .filter(|i| i["type"] == "function_call")
            .collect();
        // 9.7 "Limits", in this order: a token cap that cannot be checked, the token cap, the
        // one summary step, then the step cap with calls.
        let policy = &ls.policy;
        let stop = match policy.max_tokens {
            Some(_) if !reported => Some(failed("usage-unavailable")),
            Some(max) if ls.turn_tokens >= max => Some(limit("max-tokens")),
            _ if ls.summary => Some(limit("model-steps")),
            _ => None,
        };
        let summarize = stop.is_none()
            && !calls.is_empty()
            && ls.turn_steps >= policy.max_turns.unwrap_or(1000);
        if calls.is_empty() {
            return self.end_turn_with(
                rec,
                ls,
                cx,
                stop.unwrap_or(Stop::Completed),
                final_text(&final_items),
            );
        }
        ls.turn_calls += calls.len() as u64;
        if streamed.is_empty() {
            // Not shown while they streamed: the calls appear as pending now.
            for c in &calls {
                let event = json!({"type": "response.output_item.done", "item": c});
                for out in responses::event(&event, cx.now) {
                    if let Some(u) = out.update {
                        let push = Push::of(&rec.id, wire_update(u, cx.now, None));
                        cx.work.pushes.push(push);
                    }
                }
            }
        }
        if stop.is_some() || summarize {
            // No job starts: the calls are closed as the interrupt cleanup does (9.5).
            for c in &calls {
                self.put_aborted(rec, ls, cx, c)?;
            }
            if !rec.turn.is_active() {
                return self.openai_stop(rec, ls, cx);
            }
            if let Some(stop) = stop {
                return self.end_turn(rec, ls, cx, stop);
            }
            ls.summary = true;
            ls.phase = Phase::Ready {
                wait: None,
                attempt: 0,
            };
            return self.enqueue(rec, ls, cx, 0);
        }
        self.openai_calls(rec, ls, calls, cx)?;
        if !rec.turn.is_active() && matches!(ls.phase, Phase::Waiting | Phase::Tools { .. }) {
            // A call or an ask not stored past the quota ended the turn (9.3): the loop stops.
            return self.openai_stop(rec, ls, cx);
        }
        if matches!(ls.phase, Phase::Ready { .. }) {
            let attempt = 0;
            self.enqueue(rec, ls, cx, attempt)?;
        }
        Ok(())
    }

    // ---- items and the end of a request stream

    pub(crate) fn request_key(&mut self, stream: &str) -> Option<StreamKey> {
        self.loop_key(stream).filter(|k| k.kind == REQUEST)
    }

    /// The key of a stream the loop consumes: a model request or a tool job.
    pub(crate) fn loop_key(&mut self, stream: &str) -> Option<StreamKey> {
        self.state
            .get(&format!("stream/{stream}"))
            .and_then(|b| serde_json::from_slice::<StreamKey>(&b).ok())
            .filter(|k| k.kind == REQUEST || k.kind == JOB)
    }

    /// `provider_lines` of a request stream (2.1 case 7, 9.5): the loop reads the head, each event
    /// and the consent notice.
    pub(crate) fn request_lines(
        &mut self,
        stream: &str,
        mut key: StreamKey,
        items: Vec<(u64, Vec<u8>)>,
    ) -> Result<Called<SinkOutcome>, KernelError> {
        let taken = || {
            Ok(Called {
                value: SinkOutcome::Taken,
                pushes: Vec::new(),
            })
        };
        let mut fresh: Vec<_> = items.into_iter().filter(|(n, _)| *n > key.last).collect();
        fresh.sort_by_key(|(n, _)| *n);
        let Some(last) = fresh.last().map(|(n, _)| *n) else {
            return taken();
        };
        self.foreign |= key.kind == JOB && key.drained;
        self.hold();
        let mut done = (Vec::new(), Vec::new(), Vec::new());
        let mut prev = key.last;
        for (seq, body) in fresh {
            if seq == prev {
                continue;
            }
            prev = seq;
            self.open_meter();
            let item = if key.kind == JOB {
                self.job_work(stream, &key, &body)
            } else {
                self.request_item(stream, &mut key, &body)
            };
            match item {
                Ok(Step::Done {
                    mut pushes,
                    mut requests,
                    gone,
                }) => {
                    done.0.append(&mut pushes);
                    done.1.append(&mut requests);
                    done.2.extend(gone);
                }
                other => {
                    let r = self.finish_items(other);
                    self.after_call();
                    return r;
                }
            }
            if self.state.get(&format!("stream/{stream}")).is_none() {
                break;
            }
        }
        let kept = self.take_request_seq(stream, key, last);
        let (pushes, requests, gone) = done;
        let r = self.finish_items(kept.map(|()| Step::Done {
            pushes,
            requests,
            gone,
        }));
        self.after_call();
        r
    }

    /// Keeps the stream's cursor, head and consent in `stream/<id>`, unless the batch ended it.
    fn take_request_seq(
        &mut self,
        stream: &str,
        mut key: StreamKey,
        last: u64,
    ) -> Result<(), KernelError> {
        let name = format!("stream/{stream}");
        if self.state.get(&name).is_none() {
            return Ok(());
        }
        self.open_meter();
        key.last = last;
        let bytes = serde_json::to_vec(&key).expect("a stream key serializes");
        self.state
            .put(&name, bytes)
            .map_err(|e| KernelError::TooLarge(e.0 as u64))?;
        let c = self.state.change();
        if c.owner == 0 && c.session == 0 {
            self.state.close();
            return Ok(());
        }
        match Record::load(&mut self.state, &key.session) {
            Some(mut rec) => {
                let mut acct = self.accounts(&rec.owner);
                self.finish_as(Some(&mut rec), &mut acct, true)
            }
            None => {
                self.state.close();
                Ok(())
            }
        }
    }

    /// One item: a delta only forwards (reads `live/<session>` alone, P09); anything else is
    /// the loop's work on the session.
    fn request_item(
        &mut self,
        stream: &str,
        key: &mut StreamKey,
        body: &[u8],
    ) -> Result<Step, KernelError> {
        let session = key.session.clone();
        let parsed: Option<Value> = serde_json::from_slice(body).ok();
        let ev = if let Some(what) = parsed.as_ref().and_then(consent_what) {
            key.consent = Some(what.clone());
            Ev::Consent(what)
        } else if key.head.is_none() {
            match answer::head(body) {
                Some(h) => {
                    key.head = Some(h.status);
                    key.sse = h.sse;
                    Ev::Head {
                        status: h.status,
                        sse: h.sse,
                        cleared: key.consent.take().is_some(),
                    }
                }
                None => Ev::BadHead,
            }
        } else {
            let status = key.head.unwrap_or(0);
            if !(200..300).contains(&status) {
                // A non-2xx body is classified over its items joined (S40-2 `error_body`): once
                // they read as JSON, else at `ended`.
                if key.body.len() < ERROR_BODY {
                    let room = ERROR_BODY - key.body.len();
                    key.body
                        .push_str(&String::from_utf8_lossy(&body[..body.len().min(room)]));
                }
                if serde_json::from_str::<Value>(&key.body).is_err() {
                    return Ok(Step::Done {
                        pushes: Vec::new(),
                        requests: Vec::new(),
                        gone: Vec::new(),
                    });
                }
                Ev::Data {
                    bytes: key.body.clone().into_bytes(),
                    status,
                }
            } else {
                Ev::Data {
                    bytes: body.to_vec(),
                    status,
                }
            }
        };
        let now = self.host.now();
        // Items after `response.completed` are of a finished request (9.5 Items).
        if key.done {
            return Ok(Step::Done {
                pushes: Vec::new(),
                requests: Vec::new(),
                gone: Vec::new(),
            });
        }
        if let (Ev::Data { status, .. }, true) = (&ev, key.sse) {
            if (200..300).contains(status)
                && matches!(answer::sse(body, now), Sse::Completed { .. })
            {
                key.done = true;
            }
        }
        // A delta reads no record (P09).
        if let (Ev::Data { status, .. }, true) = (&ev, key.sse) {
            if (200..300).contains(status) {
                if let Sse::Event(v) = answer::sse(body, now) {
                    let outs = responses::event(&v, now);
                    let updates: Vec<Value> = outs.iter().filter_map(delta_only).collect();
                    if updates.len() == outs.len() {
                        let pushes: Vec<Push> = updates
                            .into_iter()
                            .map(|u| Push::of(&session, wire_update(u, now, None)))
                            .collect();
                        let live = self.live_stream(&session);
                        return Ok(self.tail(&session, pushes, live, None, Vec::new()));
                    }
                }
            }
        }
        let work = self.openai_item(stream, &session, ev)?;
        let live = work.live.clone();
        Ok(self.tail(&session, work.pushes, live, work.peer, work.stopped))
    }

    /// One item of a job stream: the call's output, then the same end as a request's item.
    fn job_work(
        &mut self,
        stream: &str,
        key: &StreamKey,
        body: &[u8],
    ) -> Result<Step, KernelError> {
        let work = self.job_item(stream, &key.session, body)?;
        let live = work.live.clone();
        Ok(self.tail(&key.session, work.pushes, live, work.peer, work.stopped))
    }

    /// The end of an item's step, as `item_step` ends one: the pushes go to the live owner
    /// stream, and a full one defers the call.
    fn tail(
        &mut self,
        session: &str,
        mut pushes: Vec<Push>,
        live: Option<String>,
        peer: Option<(Option<String>, Vec<Push>)>,
        stopped: Vec<(Option<String>, Vec<Push>)>,
    ) -> Step {
        // The children a limit stop of this session interrupted get their pushes on their own
        // streams first, as `flush` sends them: the Stop of the root comes after its children's
        // (9.7; S134 r2 F2.2).
        let mut gone: Vec<(String, String)> = Vec::new();
        let mut theirs: Vec<Push> = Vec::new();
        for (clive, cpushes) in stopped {
            let cfailed = self.send_live(&cpushes, clive.as_deref());
            if cfailed == Some(StreamError::Full) {
                return Step::Defer;
            }
            if let (Some(o), Some(_), Some(first)) = (clive, cfailed, cpushes.first()) {
                gone.push((first.session.clone(), o));
            }
            theirs.extend(cpushes);
        }
        let failed = self.send_live(&pushes, live.as_deref());
        if failed == Some(StreamError::Full) {
            return Step::Defer;
        }
        gone.extend(
            live.filter(|_| failed.is_some())
                .map(|o| (session.to_string(), o)),
        );
        pushes.splice(0..0, theirs);
        // The root of a `task` call this item resolved gets its pushes on its own stream (9.7).
        if let Some((plive, ppushes)) = peer {
            let pfailed = self.send_live(&ppushes, plive.as_deref());
            if pfailed == Some(StreamError::Full) {
                return Step::Defer;
            }
            if let (Some(o), Some(_), Some(first)) = (plive, pfailed, ppushes.first()) {
                gone.push((first.session.clone(), o));
            }
            pushes.extend(ppushes);
        }
        Step::Done {
            pushes,
            requests: Vec::new(),
            gone,
        }
    }

    /// The loop's work for one item of its current request stream.
    fn openai_item(&mut self, stream: &str, session: &str, ev: Ev) -> Result<Work, KernelError> {
        let current = |ls: &LoopState| matches!(&ls.phase, Phase::Requesting { stream: s, .. } if s == stream);
        self.with_loop(session, current, |this, rec, ls, cx| {
            this.on_event(rec, ls, cx, stream, ev)
        })
    }

    /// The frame of an item's work on a session's loop: the record, the loop state and the
    /// accounts are read, `act` runs when `gate` finds the loop in the state the item is for, and
    /// what changed is saved. Nothing is read past `gate` otherwise.
    pub(crate) fn with_loop(
        &mut self,
        session: &str,
        gate: impl FnOnce(&LoopState) -> bool,
        act: impl FnOnce(&mut Self, &mut Record, &mut LoopState, &mut Cx) -> Result<(), KernelError>,
    ) -> Result<Work, KernelError> {
        let mut rec = Record::load(&mut self.state, session)
            .ok_or_else(|| KernelError::UnknownSession(session.to_string()))?;
        let mut work = Work::default();
        let Some(mut ls) = self.loop_load(session) else {
            return Ok(work);
        };
        if !gate(&ls) {
            return Ok(work);
        }
        let mut acct = self.accounts(&rec.owner);
        let past = acct.past;
        let mut slots = Slots::load(&mut self.state);
        let (before, before_ls) = (rec.clone(), ls.clone());
        let was = rec.turn.is_active();
        let now = self.host.now();
        let mut cx = Cx {
            slots: &mut slots,
            a: &mut acct,
            work: &mut work,
            past,
            now,
            dirty: false,
        };
        if !ls.limits_compiled {
            let reason = "changed since the participant allowed it";
            self.openai_stop(&mut rec, &mut ls, &mut cx)?;
            ls.last_error = Some(reason.into());
            self.end_turn(
                &mut rec,
                &mut ls,
                &mut cx,
                Stop::Failed {
                    error: "refused".into(),
                    cause: Some(reason.into()),
                },
            )?;
        } else {
            act(self, &mut rec, &mut ls, &mut cx)?;
        }
        let mut dirty = cx.dirty;
        self.settle_openai(
            &mut rec, &before, &mut slots, &mut acct, was, now, &mut dirty,
        )?;
        if dirty {
            slots.save(&mut self.state)?;
        }
        if ls != before_ls {
            self.loop_save(session, &ls)?;
        }
        let changed = rec != before;
        if changed {
            rec.updated = now;
        }
        // A loop-only write still belongs to this session's byte account. `seal` records the
        // change even when the visible Record fields did not change.
        self.finish_as(
            (changed || self.needs_seal()).then_some(&mut rec),
            &mut acct,
            true,
        )?;
        work.live = rec.live.clone();
        Ok(work)
    }

    /// The timer and the active index follow what the step did to the record.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn settle_openai(
        &mut self,
        rec: &mut Record,
        before: &Record,
        slots: &mut Slots,
        a: &mut Acct,
        was: bool,
        now: u64,
        dirty: &mut bool,
    ) -> Result<(), KernelError> {
        if rec.deadlines != before.deadlines {
            *dirty |= self.sync_timer(rec, slots, a, &before.deadlines, now, false);
        }
        if was != rec.turn.is_active() {
            *dirty |= self.sync_active(rec, slots, was)?;
        }
        Ok(())
    }

    fn on_event(
        &mut self,
        rec: &mut Record,
        ls: &mut LoopState,
        cx: &mut Cx,
        stream: &str,
        ev: Ev,
    ) -> Result<(), KernelError> {
        let running = running_push;
        match ev {
            Ev::Consent(what) => {
                let push = running(rec, Some(Activity::Consent { what }));
                cx.work.pushes.extend(push);
            }
            Ev::Head {
                status,
                sse,
                cleared,
            } => {
                if cleared {
                    let push = running(rec, None);
                    cx.work.pushes.extend(push);
                }
                if (200..300).contains(&status) && !sse {
                    let f = Failure::Fatal("the response is not an event stream".into());
                    self.release_request(rec, stream, cx, true);
                    self.apply_failure(rec, ls, cx, f)?;
                }
            }
            Ev::BadHead => {
                let f = Failure::Fatal("the stream's first item is not a response head".into());
                self.release_request(rec, stream, cx, true);
                self.apply_failure(rec, ls, cx, f)?;
            }
            Ev::Data { bytes, status } if !(200..300).contains(&status) => {
                let f = answer::error_body(status, &bytes, cx.now);
                self.release_request(rec, stream, cx, true);
                self.apply_failure(rec, ls, cx, f)?;
            }
            Ev::Data { bytes, .. } => {
                match answer::sse(&bytes, cx.now) {
                    Sse::Completed { usage, output } => {
                        let reported = answer::usage_reported(&bytes);
                        self.on_completed(rec, ls, cx, usage, reported, output)?;
                    }
                    Sse::Failed(f) => {
                        self.release_request(rec, stream, cx, true);
                        self.apply_failure(rec, ls, cx, f)?;
                    }
                    Sse::Unreadable(_) => {
                        let raw = Value::String(String::from_utf8_lossy(&bytes).into_owned());
                        self.unknown_entry(rec, cx.past, raw, cx.now, cx.work)?;
                    }
                    Sse::Event(_) | Sse::Item(_) => {
                        if let Sse::Item(item) = answer::sse(&bytes, cx.now) {
                            ls.items.push(item);
                        }
                        let v: Value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
                        for out in responses::event(&v, cx.now) {
                            if let Some(e) = out.entry {
                                self.out_entry(rec, cx.past, e, cx.now, cx.work)?;
                            }
                            if let Some(u) = out.update {
                                let push =
                                    Push::of(&rec.id, wire_update(u, cx.now, cx.work.stored));
                                cx.work.pushes.push(push);
                            }
                        }
                        // An item not stored past the quota ended the turn: the loop stops (9.3).
                        if !rec.turn.is_active() && matches!(ls.phase, Phase::Requesting { .. }) {
                            self.openai_stop(rec, ls, cx)?;
                        }
                    }
                }
            }
        }
        Ok(())
    }

    /// `stream-sink.ended` of a request stream (9.5).
    pub(crate) fn request_ended(
        &mut self,
        stream: &str,
        key: StreamKey,
        cause: Option<&str>,
    ) -> Result<Called<()>, KernelError> {
        self.foreign |= key.kind == JOB && key.drained;
        let r = self.openai_ended(stream, key, cause);
        self.after_call();
        r
    }

    fn openai_ended(
        &mut self,
        stream: &str,
        key: StreamKey,
        cause: Option<&str>,
    ) -> Result<Called<()>, KernelError> {
        let none = |this: &mut Self| {
            this.state.delete(&format!("stream/{stream}"));
            this.state.close();
            Ok(Called {
                value: (),
                pushes: Vec::new(),
            })
        };
        let Some(mut rec) = Record::load(&mut self.state, &key.session) else {
            return none(self);
        };
        let mut work = Work::default();
        let mut acct = self.accounts(&rec.owner);
        let past = acct.past;
        let mut slots = Slots::load(&mut self.state);
        let before = rec.clone();
        let was = rec.turn.is_active();
        let now = self.host.now();
        let mut ls = self.loop_load(&rec.id);
        let before_ls = ls.clone();
        let mut cx = Cx {
            slots: &mut slots,
            a: &mut acct,
            work: &mut work,
            past,
            now,
            dirty: false,
        };
        if key.kind == JOB {
            self.job_gone(&mut rec, ls.as_mut(), &mut cx, stream)?;
        } else {
            self.release_request(&mut rec, stream, &mut cx, false);
            if let Some(ls) = ls.as_mut() {
                let current =
                    matches!(&ls.phase, Phase::Requesting { stream: s, .. } if s == stream);
                if current {
                    let f = ended_failure(&key, cause, now);
                    self.apply_failure(&mut rec, ls, &mut cx, f)?;
                }
            }
        }
        let mut dirty = cx.dirty;
        self.settle_openai(
            &mut rec, &before, &mut slots, &mut acct, was, now, &mut dirty,
        )?;
        if dirty {
            slots.save(&mut self.state)?;
        }
        if let Some(ls) = ls.as_ref().filter(|l| Some(*l) != before_ls.as_ref()) {
            self.loop_save(&rec.id, ls)?;
        }
        let changed = rec != before;
        if changed {
            rec.updated = now;
        }
        self.finish_as(changed.then_some(&mut rec), &mut acct, true)?;
        let live = rec.live.clone();
        Ok(Called {
            value: (),
            pushes: self.flush(work, live.as_deref()),
        })
    }

    // ---- interrupt, cancel, delete

    /// Cancels every request stream of the session and frees their slots, aborts its calls and
    /// cancels its jobs (9.5 "any"): the loop is idle and no retry or resume is waiting.
    pub(crate) fn openai_stop(
        &mut self,
        rec: &mut Record,
        ls: &mut LoopState,
        cx: &mut Cx,
    ) -> Result<(), KernelError> {
        if matches!(ls.phase, Phase::Driving { .. }) {
            self.drive_release(cx, rec);
        }
        for s in rec.streams.clone() {
            if self.request_key(&s).is_some() {
                self.release_request(rec, &s, cx, true);
            }
        }
        if matches!(ls.phase, Phase::Tools { .. } | Phase::Waiting) || !ls.calls.is_empty() {
            self.abort_calls(rec, ls, cx)?;
        }
        ls.phase = Phase::Idle;
        ls.reset_turn();
        ls.consent = None;
        ls.items.clear();
        // An input that waited for reissued outputs goes with the stopped turn (S180 r1 F1.2).
        ls.held.clear();
        rec.deadlines
            .retain(|d| d.what != RETRY && d.what != RESUME && d.what != "turn-deadline");
        // A turn a quota stop ended already (9.3) resolves a child's root call as any end does.
        if matches!(rec.turn, Turn::Idle { .. }) {
            self.end_task(rec, cx, None)?;
        }
        Ok(())
    }

    // ---- timers

    /// End a foreign timer's turn and keep its queue and transcript for an ordinary owner call.
    pub(crate) fn openai_deny_timer(
        &mut self,
        rec: &mut Record,
        slots: &mut Slots,
        acct: &mut Acct,
        work: &mut Work,
        now: u64,
    ) -> Result<(), KernelError> {
        let past = acct.past;
        let mut cx = Cx {
            slots,
            a: acct,
            work,
            past,
            now,
            dirty: false,
        };
        let mut ls = self.loop_for(rec);
        self.stop_for_timer_origin(rec, &mut ls, &mut cx)?;
        // Defensive: `close_all_with` and `openai_stop` drop the ask, retry and resume deadlines;
        // this also drops any other one, so a denied firing leaves no timer to rearm (9.5).
        rec.deadlines.clear();
        self.loop_save(&rec.id, &ls)
    }

    pub(crate) fn stop_for_timer_origin(
        &mut self,
        rec: &mut Record,
        ls: &mut LoopState,
        cx: &mut Cx,
    ) -> Result<(), KernelError> {
        let why = "Timer did not carry the session owner's authority; send again to continue";
        self.close_all_with(rec, cx.past, "timer-origin", cx.now, cx.work, false)?;
        self.openai_stop(rec, ls, cx)?;
        rec.drive_active = false;
        if !rec.turn.is_active() {
            // Already idle (only deadlines were left): nothing to fail, no `idle` entry to write.
            return Ok(());
        }
        ls.last_error = Some(why.into());
        let idle = Turn::Idle {
            stop: failed(why),
            seconds: None,
            tools: None,
            tokens: None,
        };
        self.turn_to(rec, cx.past, idle, cx.now, cx.work)?;
        self.end_task(rec, cx, None)
    }

    /// A `retry` or `resume` deadline came due (9.3 deadlines, 9.5).
    pub(crate) fn openai_fire(
        &mut self,
        rec: &mut Record,
        slots: &mut Slots,
        acct: &mut Acct,
        work: &mut Work,
        now: u64,
        due: (bool, bool),
    ) -> Result<(), KernelError> {
        let Some(mut ls) = self.loop_load(&rec.id) else {
            return Ok(());
        };
        let before_ls = ls.clone();
        let past = acct.past;
        let mut cx = Cx {
            slots,
            a: acct,
            work,
            past,
            now,
            dirty: false,
        };
        match (&ls.phase, due) {
            (Phase::Retrying { attempt }, (true, _)) => {
                let attempt = *attempt;
                self.go(rec, &mut ls, &mut cx, Pending::default(), None, attempt)?;
            }
            (Phase::Paused, (_, true)) if matches!(rec.turn, Turn::Paused { .. }) => {
                // 9.7 "Revoking": a profile the owner may no longer use sends nothing; the turn
                // stays paused with no time.
                if !self.may_work(&rec.owner.clone(), rec) {
                    let paused = Turn::Paused { until: None };
                    self.turn_to(rec, past, paused, now, cx.work)?;
                    return Ok(());
                }
                let running = Turn::Running {
                    since: now,
                    activity: None,
                };
                self.turn_to(rec, past, running, now, cx.work)?;
                self.go(rec, &mut ls, &mut cx, Pending::default(), None, 0)?;
            }
            _ => {}
        }
        if cx.dirty {
            slots.save(&mut self.state)?;
        }
        if ls != before_ls {
            self.loop_save(&rec.id, &ls)?;
        }
        Ok(())
    }

    /// `ask <id>` deadlines came due (9.6): each ask is denied, reason `expired`.
    pub(crate) fn openai_expire(
        &mut self,
        rec: &mut Record,
        slots: &mut Slots,
        acct: &mut Acct,
        work: &mut Work,
        now: u64,
        ids: &[String],
    ) -> Result<(), KernelError> {
        let Some(mut ls) = self.loop_load(&rec.id) else {
            return Ok(());
        };
        let before_ls = ls.clone();
        let past = acct.past;
        let mut cx = Cx {
            slots,
            a: acct,
            work,
            past,
            now,
            dirty: false,
        };
        self.expire_asks(rec, &mut ls, &mut cx, ids)?;
        if cx.dirty {
            slots.save(&mut self.state)?;
        }
        if ls != before_ls {
            self.loop_save(&rec.id, &ls)?;
        }
        Ok(())
    }

    // ---- restart

    /// R4 (9.5 "After a restart"; the deputy's cut, 2026-11-25, and its r4 ruling): a mid-turn
    /// turn, `running` (`requesting`, `ready`, `retrying` or `tools`) or `waiting` for a tool
    /// approval, stops and becomes `unknown`, not running, with the transcript up to its last
    /// finished message. Its open asks are denied `by: kernel`, reason `restart`; its open and
    /// pending calls get `aborted`; its `retry` and `ask` deadlines go. The step makes no model
    /// request, toolset operation or consent for it, under whatever origin runs the step. A
    /// `stopped {quota}` that recording the aborts gave stays. `paused` is unchanged. The owner's
    /// next `say` continues the session, in her own call.
    pub(crate) fn openai_restart(
        &mut self,
        rec: &mut Record,
        a: &mut Acct,
        slots: &mut Slots,
        work: &mut Work,
        now: u64,
    ) -> Result<(), KernelError> {
        if !matches!(rec.turn, Turn::Running { .. } | Turn::Waiting { .. }) {
            return Ok(());
        }
        let Some(mut ls) = self.loop_load(&rec.id) else {
            return Ok(());
        };
        let before = rec.deadlines.clone();
        let past = a.past;
        // Case 22: an allowed call of an idempotent tool is kept, owed, not aborted; the owner's
        // next message runs it again under its key, in her own call.
        let kept = Self::take_reissue(rec, &mut ls);
        self.close_all_with(rec, past, "restart", now, work, false)?;
        let mut cx = Cx {
            slots,
            a,
            work,
            past,
            now,
            dirty: false,
        };
        self.openai_stop(rec, &mut ls, &mut cx)?;
        ls.calls = kept;
        if rec.turn.is_active() {
            self.turn_to(rec, past, Turn::Unknown, now, cx.work)?;
        }
        let mut dirty = cx.dirty;
        self.loop_save(&rec.id, &ls)?;
        dirty |= self.sync_timer(rec, slots, a, &before, now, false);
        if dirty {
            slots.save(&mut self.state)?;
        }
        Ok(())
    }

    /// R4 on a paused child: its `resume` deadline and timer go, its loop is idle and its turn
    /// `unknown`, with its queue and transcript kept for the owner's next message (9.3).
    pub(crate) fn openai_restart_paused(
        &mut self,
        rec: &mut Record,
        a: &mut Acct,
        slots: &mut Slots,
        work: &mut Work,
        now: u64,
    ) -> Result<(), KernelError> {
        let Some(mut ls) = self.loop_load(&rec.id) else {
            return Ok(());
        };
        let before = rec.deadlines.clone();
        rec.deadlines
            .retain(|d| d.what != RETRY && d.what != RESUME);
        ls.phase = Phase::Idle;
        ls.reset_turn();
        ls.consent = None;
        self.turn_to(rec, a.past, Turn::Unknown, now, work)?;
        self.loop_save(&rec.id, &ls)?;
        if self.sync_timer(rec, slots, a, &before, now, false) {
            slots.save(&mut self.state)?;
        }
        Ok(())
    }

    // ---- the FIFO

    /// An older live and eligible waiter must take a freed job slot first. Stale boots and
    /// owners already at their own cap do not hold up another owner.
    pub(crate) fn earlier_job_waiter(&mut self, slots: &Slots, before: u64) -> bool {
        for n in slots.head..before {
            let Some(bytes) = self.state.get(&format!("slots/wait/{n}")) else {
                continue;
            };
            let Ok(waiting) = serde_json::from_slice::<Waiting>(&bytes) else {
                continue;
            };
            if waiting.boot != slots.boot {
                continue;
            }
            let Some(rec) = Record::load(&mut self.state, &waiting.session) else {
                continue;
            };
            let Some(ls) = self.loop_load(&waiting.session) else {
                continue;
            };
            if !matches!(ls.phase, Phase::Tools { wait: Some(at) } if at == n)
                || ls.calls.is_empty()
            {
                continue;
            }
            let acct = self.accounts(&rec.owner);
            if acct.owner.job_at(slots.boot) < self.limits.owner_job
                && ls.jobs < self.limits.session_job
            {
                return true;
            }
        }
        false
    }

    /// Sends the oldest waiting requests whose session and owner are under their caps, while
    /// request slots are free (9.5 Slots). Each starts in a write of its own.
    pub(crate) fn after_call(&mut self) {
        self.finish_dispatch(false);
    }

    /// A successful client call can drain work a timer left in persistent state.
    pub fn drain_owed(&mut self) {
        let slots = Slots::load(&mut self.state);
        if slots.drain_owed {
            self.openai_drain(slots, false);
            self.queued.clear();
            self.foreign = false;
        }
    }

    pub(crate) fn after_timer(&mut self) {
        self.finish_dispatch(true);
    }

    fn finish_dispatch(&mut self, from_timer: bool) {
        if std::mem::take(&mut self.drain_due) {
            let slots = Slots::load(&mut self.state);
            self.openai_drain(slots, from_timer);
        }
        self.queued.clear();
        self.foreign = false;
    }

    fn openai_drain(&mut self, mut slots: Slots, from_timer: bool) {
        // The requests this call queued go first: sent now, in the call that queued them, or
        // their turns stop `busy` (9.5 Slots); none is left for another call.
        for at in std::mem::take(&mut self.queued) {
            let name = format!("slots/wait/{at}");
            if let Some(bytes) = self.state.get(&name) {
                self.drain_one(&mut slots, &name, at, &bytes, true);
            }
        }
        // Existing FIFO jobs may belong to another owner. A timer may only drain work it queued.
        if from_timer {
            // Reload because dispatch of a request queued by this callback can save slots.
            let mut current = Slots::load(&mut self.state);
            if !current.drain_owed && current.head < current.tail {
                current.drain_owed = true;
                let _ = current.save(&mut self.state);
            }
            return;
        }
        let (mut n, tail) = (slots.head, slots.tail);
        let mut first_kept: Option<u64> = None;
        let mut changed = std::mem::take(&mut slots.drain_owed);
        while n < tail && (slots.request < self.limits.request || slots.job < self.limits.job) {
            let at = n;
            n += 1;
            let name = format!("slots/wait/{at}");
            let Some(bytes) = self.state.get(&name) else {
                continue;
            };
            match self.drain_one(&mut slots, &name, at, &bytes, false) {
                Drain::Gone => changed = true,
                Drain::Kept => {
                    first_kept.get_or_insert(at);
                }
            }
        }
        // The rest of the FIFO is read only to find where it begins.
        while first_kept.is_none() && n < tail {
            if self.state.get(&format!("slots/wait/{n}")).is_some() {
                first_kept = Some(n);
            }
            n += 1;
        }
        let head = first_kept.unwrap_or(tail);
        if head != slots.head {
            slots.head = head;
            changed = true;
        }
        if changed {
            let _ = slots.save(&mut self.state);
        }
    }

    /// One FIFO entry: dropped when stale or sent now, or kept (its owner is at its cap). `mine`:
    /// a request this call queued. A request entry is sent only then, with a slot free; any other
    /// stops its turn `busy` (the call may be another owner's). Jobs are started with the call
    /// marked `foreign`, so the request after them is not sent in it.
    fn drain_one(
        &mut self,
        slots: &mut Slots,
        name: &str,
        at: u64,
        bytes: &[u8],
        mine: bool,
    ) -> Drain {
        let stale = |this: &mut Self| {
            this.state.delete(name);
            Drain::Gone
        };
        let Ok(w) = serde_json::from_slice::<Waiting>(bytes) else {
            return stale(self);
        };
        if w.boot != slots.boot {
            return stale(self);
        }
        let Some(mut rec) = Record::load(&mut self.state, &w.session) else {
            return stale(self);
        };
        let Some(mut ls) = self.loop_load(&w.session) else {
            return stale(self);
        };
        let (attempt, jobs) = match ls.phase {
            Phase::Ready {
                wait: Some(n),
                attempt,
            } if n == at => (attempt, false),
            Phase::Tools { wait: Some(n) } if n == at && !ls.calls.is_empty() => (0, true),
            _ => return stale(self),
        };
        // A driven turn is resumed by its owner's awaited wrapper. The legacy FIFO dispatcher
        // must never start a host job for its durable ticket in another call.
        if jobs && rec.drive_active {
            return Drain::Kept;
        }
        // An entry whose kind of slot is all taken waits (9.5 Slots): another kind's still goes.
        let full = if jobs {
            slots.job >= self.limits.job
        } else {
            slots.request >= self.limits.request
        };
        if full && jobs {
            return Drain::Kept;
        }
        self.open_meter();
        let mut acct = self.accounts(&rec.owner);
        let at_cap = if jobs {
            acct.owner.job_at(slots.boot) >= self.limits.owner_job
        } else {
            acct.owner.request_at(slots.boot) >= self.limits.owner_request
        };
        if at_cap && jobs {
            self.state.close();
            return Drain::Kept;
        }
        // A request goes only in the call that queued it, with a slot free (launch checks it
        // again); otherwise its turn stops `busy`.
        let was_foreign = self.foreign;
        self.foreign = jobs || !mine;
        if !jobs {
            self.state.delete(name);
        }
        let mut work = Work::default();
        let (past, now) = (acct.past, self.host.now());
        let before = rec.clone();
        let was = rec.turn.is_active();
        let mut cx = Cx {
            slots,
            a: &mut acct,
            work: &mut work,
            past,
            now,
            dirty: false,
        };
        let sent = if jobs {
            self.settle_calls(&mut rec, &mut ls, &mut cx, false)
        } else {
            self.go(
                &mut rec,
                &mut ls,
                &mut cx,
                Pending::default(),
                None,
                attempt,
            )
        };
        self.foreign = was_foreign;
        let mut dirty = cx.dirty;
        // A session still waiting for job slots keeps its place; the rest is done with.
        let kept = jobs && ls.phase == (Phase::Tools { wait: Some(at) });
        if jobs && !kept {
            self.state.delete(name);
        }
        if sent.is_ok() {
            let _ = self.settle_openai(&mut rec, &before, slots, &mut acct, was, now, &mut dirty);
            let _ = self.loop_save(&rec.id, &ls);
        }
        let _ = slots.save(&mut self.state);
        if rec != before {
            rec.updated = now;
        }
        let _ = self.finish_as(Some(&mut rec), &mut acct, true);
        let own = std::mem::take(&mut work.pushes);
        self.deliver_stopped(&mut work);
        self.deliver(&own, rec.live.as_deref());
        work.pushes.extend(own);
        self.deliver_peer(&mut work);
        if kept {
            Drain::Kept
        } else {
            Drain::Gone
        }
    }

    // ---- attach

    /// The activity a session's request shows an attaching page: its consent notice, if any.
    pub(crate) fn openai_activity(&mut self, rec: &Record) -> Option<Activity> {
        let ls = self.loop_load(&rec.id)?;
        if let (Phase::Retrying { .. }, Some(what)) = (&ls.phase, &ls.consent) {
            return Some(Activity::Consent { what: what.clone() });
        }
        let Phase::Requesting { stream, .. } = ls.phase else {
            return None;
        };
        let key = self.request_key(&stream)?;
        key.consent.map(|what| Activity::Consent { what })
    }

    /// `delete`: the loop state and the wire chunks go, uncharged (the record's `bytes` frees
    /// them); the request streams the session holds are the caller's.
    pub(crate) fn openai_delete(&mut self, id: &str) {
        if let Some(ls) = self.loop_load(id) {
            self.close_tools(&ls);
            for first in &ls.wire.wire_chunks {
                self.state.delete_uncharged(&format!("wire/{id}/{first}"));
            }
        }
        skill::delete(&mut self.state, id);
        self.state.delete_uncharged(&format!("loop/{id}"));
    }
}

enum Drain {
    Gone,
    Kept,
}

/// How a request stream's end reads (9.5 Errors): a refused stream has its head's status; one
/// refused by the consent says so.
fn ended_failure(key: &StreamKey, cause: Option<&str>, now: u64) -> Failure {
    if let Some(c) = cause.filter(|c| c.starts_with("consent-refused(")) {
        return Failure::Fatal(c.to_string());
    }
    match key.head {
        Some(status) if !(200..300).contains(&status) => {
            answer::error_body(status, key.body.as_bytes(), now)
        }
        _ => answer::ended(cause, false)
            .unwrap_or_else(|| Failure::Fatal("the response ended before it completed".into())),
    }
}

#[cfg(test)]
mod stage_f_recovery_tests {
    use super::*;
    use crate::sessions::FakeHost;
    use crate::state::MemState;

    #[test]
    fn missing_loop_does_not_compile_changed_profile_bytes() {
        let old = br#"{"backend":"openai","model":"gpt-5","max-tokens":100}"#;
        let new = br#"{"backend":"openai","model":"gpt-5","max-tokens":200}"#;
        let mut state = MemState::new();
        state.put("profile/o", new.to_vec()).unwrap();
        let mut kernel = Kernel::new(state, FakeHost::default());
        let rec = Record {
            id: "s1".into(),
            profile: "o".into(),
            profile_digest: Some(crate::access::digest(old)),
            ..Record::default()
        };
        let recovered = kernel.loop_for(&rec);
        assert!(!recovered.limits_compiled);
        assert_eq!(recovered.policy.max_tokens, None);
    }
}
