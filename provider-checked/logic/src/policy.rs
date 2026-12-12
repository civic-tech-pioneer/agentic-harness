//! Host independent judgement sequence bookkeeping.
use crate::watane::host::claude_types::Decision;
use std::collections::{BTreeMap, BTreeSet, VecDeque};

pub struct Meter {
    run: u32,
    window: VecDeque<bool>,
}

pub struct Count {
    pub run: u32,
    pub breaker: Option<&'static str>,
}
pub struct Asks {
    pending: BTreeMap<String, Ask>,
    checks: BTreeSet<String>,
}
struct Ask {
    judged: bool,
    held: Option<Decision>,
    answered: bool,
}
pub enum Hold {
    Held,
    Forward,
    Unknown,
}
pub struct Inputs {
    queue: VecDeque<(String, String)>,
    next: u64,
    epoch: u64,
    initialized: bool,
    interrupted: bool,
    pumping: bool,
}
impl Inputs {
    pub fn new(first: Option<String>) -> Self {
        Self {
            queue: first
                .map(|text| ("launch".into(), text))
                .into_iter()
                .collect(),
            next: 2,
            epoch: 0,
            initialized: false,
            interrupted: false,
            pumping: false,
        }
    }
    pub fn ready(&mut self) {
        self.initialized = true;
    }
    pub fn enqueue(&mut self, text: String) {
        self.interrupted = false;
        let on = format!("input/{}", self.next);
        self.next += 1;
        self.queue.push_back((on, text));
    }
    pub fn begin_pump(&mut self) -> bool {
        if self.pumping {
            false
        } else {
            self.pumping = true;
            true
        }
    }
    pub fn next(&mut self) -> Option<(String, String, u64)> {
        if !self.initialized || self.interrupted {
            None
        } else {
            self.queue
                .pop_front()
                .map(|(on, text)| (on, text, self.epoch))
        }
    }
    pub fn end_pump(&mut self) {
        self.pumping = false;
    }
    pub fn stop(&mut self) {
        self.interrupted = true;
        self.epoch = self.epoch.wrapping_add(1);
        self.queue.clear();
    }
    pub fn current(&self, epoch: u64) -> bool {
        self.epoch == epoch && !self.interrupted
    }
    pub fn epoch(&self) -> u64 {
        self.epoch
    }
    pub fn interrupted(&self) -> bool {
        self.interrupted
    }
}
impl Asks {
    pub fn new() -> Self {
        Self {
            pending: BTreeMap::new(),
            checks: BTreeSet::new(),
        }
    }
    pub fn begin(&mut self, id: &str, check: bool) {
        if check {
            self.checks.insert(id.into());
        } else {
            self.pending.insert(
                id.into(),
                Ask {
                    judged: false,
                    held: None,
                    answered: false,
                },
            );
        }
    }
    pub fn owner_answer(&mut self, id: &str, d: &Decision) -> Hold {
        if self.checks.contains(id) {
            return Hold::Unknown;
        }
        match self.pending.get_mut(id) {
            Some(a) if a.answered || a.held.is_some() => Hold::Unknown,
            Some(a) if !a.judged => {
                a.held = Some(d.clone());
                Hold::Held
            }
            Some(a) => {
                a.answered = true;
                Hold::Forward
            }
            None => Hold::Forward,
        }
    }
    pub fn judged(&mut self, id: &str, check: bool, safe: bool, reason: &str) -> Option<Decision> {
        if check {
            self.checks.remove(id);
            return Some(if safe {
                Decision::None
            } else {
                Decision::Deny(reason.into())
            });
        }
        if !safe {
            self.pending.remove(id);
            return Some(Decision::Deny(reason.into()));
        }
        let ask = self.pending.get_mut(id)?;
        ask.judged = true;
        if let Some(held) = ask.held.take() {
            ask.answered = true;
            Some(held)
        } else {
            None
        }
    }
}

impl Meter {
    pub fn new() -> Self {
        Self {
            run: 0,
            window: VecDeque::new(),
        }
    }

    pub fn record(&mut self, safe: bool) -> Count {
        self.run = if safe { 0 } else { self.run + 1 };
        self.window.push_back(!safe);
        if self.window.len() > 50 {
            self.window.pop_front();
        }
        let breaker = if self.run >= 3 {
            Some("3 denials in a row")
        } else if self.window.iter().filter(|b| **b).count() >= 10 {
            Some("10 denials in the last 50 verdicts")
        } else {
            None
        };
        Count {
            run: self.run,
            breaker,
        }
    }

    pub fn reset(&mut self) {
        self.run = 0;
        self.window.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ac2_three_denials_in_a_row_break() {
        let mut m = Meter::new();
        assert!(m.record(false).breaker.is_none());
        assert!(m.record(false).breaker.is_none());
        assert_eq!(m.record(false).breaker, Some("3 denials in a row"));
    }

    #[test]
    fn ac2_ten_denials_in_the_last_fifty_break() {
        let mut m = Meter::new();
        for _ in 0..9 {
            assert!(m.record(false).breaker.is_none());
            m.record(true);
        }
        assert_eq!(
            m.record(false).breaker,
            Some("10 denials in the last 50 verdicts")
        );
    }

    #[test]
    fn ac2_window_drops_old_denials() {
        let mut m = Meter::new();
        for _ in 0..9 {
            m.record(false);
            m.record(true);
        }
        for _ in 0..50 {
            m.record(true);
        }
        assert!(m.record(false).breaker.is_none());
    }

    #[test]
    fn ac2_owner_answer_waits_for_safe_ask_verdict() {
        let mut a = Asks::new();
        a.begin("a1", false);
        assert!(matches!(
            a.owner_answer("a1", &Decision::Allow(None)),
            Hold::Held
        ));
        assert!(matches!(
            a.owner_answer("a1", &Decision::Allow(None)),
            Hold::Unknown
        ));
        assert!(matches!(
            a.judged("a1", false, true, ""),
            Some(Decision::Allow(None))
        ));
        assert!(matches!(
            a.owner_answer("a1", &Decision::Allow(None)),
            Hold::Unknown
        ));
    }

    #[test]
    fn ac2_unsafe_ask_never_forwards_a_held_allow() {
        let mut a = Asks::new();
        a.begin("a1", false);
        assert!(matches!(
            a.owner_answer("a1", &Decision::Allow(None)),
            Hold::Held
        ));
        assert!(matches!(
            a.judged("a1", false, false, "bad"),
            Some(Decision::Deny(_))
        ));
    }

    #[test]
    fn ac2_check_cannot_be_answered_by_kernel() {
        let mut a = Asks::new();
        a.begin("c1", true);
        assert!(matches!(
            a.owner_answer("c1", &Decision::Allow(None)),
            Hold::Unknown
        ));
        assert!(matches!(
            a.judged("c1", true, true, ""),
            Some(Decision::None)
        ));
    }

    #[test]
    fn ac2_inputs_wait_for_initialized_and_keep_order() {
        let mut p = Inputs::new(Some("first".into()));
        p.enqueue("second".into());
        assert!(p.next().is_none());
        p.ready();
        assert_eq!(p.next(), Some(("launch".into(), "first".into(), 0)));
        assert_eq!(p.next(), Some(("input/2".into(), "second".into(), 0)));
        assert!(p.next().is_none());
    }

    #[test]
    fn ac2_interrupt_drops_pending_and_invalidates_held_judge() {
        let mut p = Inputs::new(Some("first".into()));
        p.ready();
        let (_, _, epoch) = p.next().unwrap();
        p.enqueue("second".into());
        p.stop();
        assert!(!p.current(epoch));
        assert!(p.next().is_none());
        p.enqueue("new turn".into());
        assert_eq!(p.next(), Some(("input/3".into(), "new turn".into(), 1)));
    }
}
