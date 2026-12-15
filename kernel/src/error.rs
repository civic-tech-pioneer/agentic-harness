//! Kernel errors and refusals: TECHNICAL 12 (kernel rows), 11 (refusal shape); AGT-F-40.

use crate::profile::Backend;
use crate::state::StateError;
use serde::{Deserialize, Serialize};
use std::fmt;

/// One refused field: nothing is dropped silently (TECHNICAL 11).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Refusal {
    pub field: String,
    pub backend: String,
    pub model: String,
    pub reason: String,
}

/// A field outside its grammar, before the backend and model are known.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Problem {
    pub field: String,
    pub reason: String,
}

impl Problem {
    pub fn new(field: impl Into<String>, reason: impl Into<String>) -> Self {
        Problem {
            field: field.into(),
            reason: reason.into(),
        }
    }

    pub fn refusal(&self, backend: Backend, model: &str) -> Refusal {
        Refusal {
            field: self.field.clone(),
            backend: backend.as_str().to_string(),
            model: model.to_string(),
            reason: self.reason.clone(),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum KernelError {
    State(StateError),
    NotOwner,
    UnknownSession(String),
    Refused(Vec<Refusal>),
    QueueFull,
    Quota(String),
    OwnerSessionLimit(u64),
    Paused(u64),
    Backend(String),
    UnknownInput(u64),
    UnknownAllow(String),
    Behind(u64),
    TooLarge(u64),
    Busy(String),
    Capacity(String),
}

impl From<StateError> for KernelError {
    fn from(error: StateError) -> Self {
        KernelError::State(error)
    }
}

impl KernelError {
    pub fn code(&self) -> &'static str {
        match self {
            KernelError::State(_) => "state",
            KernelError::NotOwner => "not-owner",
            KernelError::UnknownSession(_) => "unknown-session",
            KernelError::Refused(_) => "refused",
            KernelError::QueueFull => "queue-full",
            KernelError::Quota(_) => "quota",
            KernelError::OwnerSessionLimit(_) => "quota",
            KernelError::Paused(_) => "paused",
            KernelError::Backend(_) => "backend",
            KernelError::UnknownInput(_) => "unknown-input",
            KernelError::UnknownAllow(_) => "unknown-allow",
            KernelError::Behind(_) => "behind",
            KernelError::TooLarge(_) => "too-large",
            KernelError::Busy(_) => "busy",
            KernelError::Capacity(_) => "capacity",
        }
    }
}

impl fmt::Display for KernelError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            KernelError::State(error) => write!(f, "state: {error:?}"),
            KernelError::NotOwner => write!(f, "not-owner: the caller does not own this session"),
            KernelError::UnknownSession(id) => write!(f, "unknown-session: no session {id}"),
            KernelError::Refused(rs) => {
                write!(f, "refused: {} field(s) refused", rs.len())?;
                for (i, r) in rs.iter().enumerate() {
                    let sep = if i == 0 { ": " } else { "; " };
                    if r.backend.is_empty() && r.model.is_empty() {
                        write!(f, "{sep}{}: {}", r.field, r.reason)?;
                    } else {
                        write!(
                            f,
                            "{sep}{} ({}, {}): {}",
                            r.field, r.backend, r.model, r.reason
                        )?;
                    }
                }
                Ok(())
            }
            KernelError::QueueFull => write!(f, "queue-full: the session's input queue is full"),
            KernelError::Quota(cause) => write!(f, "quota: {cause}"),
            KernelError::OwnerSessionLimit(cap) => write!(f, "quota: {cap} sessions per owner"),
            KernelError::Paused(t) => write!(f, "paused: the backend is paused until {t}"),
            KernelError::Backend(m) => write!(f, "backend: {m}"),
            KernelError::UnknownInput(n) => write!(f, "unknown-input: no input number {n}"),
            KernelError::UnknownAllow(id) => write!(f, "unknown-allow: no session allow {id}"),
            KernelError::Behind(n) => write!(f, "behind: {n} entries stored, page with read"),
            KernelError::TooLarge(n) => write!(f, "too-large: over the limit of {n} bytes"),
            KernelError::Busy(cap) => write!(f, "busy: {cap}"),
            KernelError::Capacity(cap) => write!(f, "capacity: {cap}"),
        }
    }
}

impl std::error::Error for KernelError {}
