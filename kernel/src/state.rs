//! The kernel's view of host state: TECHNICAL 9.1 (keys), 7 and 2.1 (key-value, 4 MiB per value, no prefix scan).

use std::collections::BTreeMap;

/// The largest value host state takes (host 7).
pub const MAX_VALUE: usize = 4 * 1024 * 1024;

/// A value over `MAX_VALUE`; carries the limit in bytes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TooLarge(pub usize);

/// A state operation that cannot be treated as an absent key or successful write.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StateError {
    Conflict,
    Refused(String),
    TooLarge(usize),
}

/// Fallible host-state operations used while the native callers migrate to the 0.2.0 seam.
/// A `commit` is the durable point; adapters must keep staged writes invisible until it succeeds.
pub trait TryState {
    /// Return a prior host refusal before any staged write or external effect.
    fn check(&self) -> Result<(), StateError> {
        Ok(())
    }
    fn try_get(&mut self, key: &str) -> Result<Option<Vec<u8>>, StateError>;
    fn try_put(&mut self, key: &str, value: Vec<u8>) -> Result<(), StateError>;
    fn try_delete(&mut self, key: &str) -> Result<(), StateError>;
    fn try_commit(&mut self) -> Result<(), StateError>;
}

/// Retry one state-only step from fresh reads. The closure must perform no external effect;
/// a conflict can rerun it, while a refusal immediately fails closed.
pub fn retry_state_step<S, T>(
    state: &mut S,
    attempts: usize,
    mut step: impl FnMut(&mut S) -> Result<T, StateError>,
) -> Result<T, StateError> {
    for _ in 0..attempts {
        match step(state) {
            Err(StateError::Conflict) => continue,
            answer => return answer,
        }
    }
    Err(StateError::Conflict)
}

/// Host state as the kernel sees it: get, put, delete; nothing else.
pub trait State {
    /// `&mut`: a counting state counts reads.
    fn get(&mut self, key: &str) -> Option<Vec<u8>>;
    fn put(&mut self, key: &str, value: Vec<u8>) -> Result<(), TooLarge>;
    fn delete(&mut self, key: &str);
}

/// What a state was asked to do, so tests can prove what a call touched.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Counts {
    pub gets: u64,
    pub puts: u64,
    pub deletes: u64,
    pub bytes_read: u64,
    pub bytes_written: u64,
}

/// An in-memory state with call counts and the keys read.
#[derive(Debug, Default)]
pub struct MemState {
    map: BTreeMap<String, Vec<u8>>,
    counts: Counts,
    keys: Vec<String>,
}

impl MemState {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn counts(&self) -> Counts {
        self.counts
    }

    /// Zeroes the counts and forgets the keys read.
    pub fn reset_counts(&mut self) {
        self.counts = Counts::default();
        self.keys.clear();
    }

    /// The keys read since the last reset, in order.
    pub fn get_keys(&self) -> &[String] {
        &self.keys
    }

    /// The stored pairs, uncounted.
    pub fn entries(&self) -> impl Iterator<Item = (&String, &Vec<u8>)> {
        self.map.iter()
    }

    pub fn len(&self) -> usize {
        self.map.len()
    }

    pub fn is_empty(&self) -> bool {
        self.map.is_empty()
    }
}

impl State for MemState {
    fn get(&mut self, key: &str) -> Option<Vec<u8>> {
        self.counts.gets += 1;
        self.keys.push(key.to_string());
        let v = self.map.get(key).cloned();
        if let Some(v) = &v {
            self.counts.bytes_read += v.len() as u64;
        }
        v
    }

    fn put(&mut self, key: &str, value: Vec<u8>) -> Result<(), TooLarge> {
        if value.len() > MAX_VALUE {
            return Err(TooLarge(MAX_VALUE));
        }
        self.counts.puts += 1;
        self.counts.bytes_written += value.len() as u64;
        self.map.insert(key.to_string(), value);
        Ok(())
    }

    fn delete(&mut self, key: &str) {
        self.counts.deletes += 1;
        self.map.remove(key);
    }
}

impl TryState for MemState {
    fn try_get(&mut self, key: &str) -> Result<Option<Vec<u8>>, StateError> {
        Ok(self.get(key))
    }
    fn try_put(&mut self, key: &str, value: Vec<u8>) -> Result<(), StateError> {
        self.put(key, value)
            .map_err(|error| StateError::TooLarge(error.0))
    }
    fn try_delete(&mut self, key: &str) -> Result<(), StateError> {
        self.delete(key);
        Ok(())
    }
    fn try_commit(&mut self) -> Result<(), StateError> {
        Ok(())
    }
}

/// A state that keeps a call's writes to itself until `commit` (TECHNICAL 2.1, "A failed call
/// commits nothing", S32 R1): `get` sees them, the inner state does not, and `discard` drops them.
#[derive(Debug)]
pub struct Buffered<S: State> {
    inner: S,
    /// Each put (`Some`) and delete (`None`), in call order (S35-2 AC5).
    writes: Vec<(String, Option<Vec<u8>>)>,
    /// The last write of each key, for `get`.
    last: BTreeMap<String, usize>,
}

impl<S: State> Buffered<S> {
    pub fn new(inner: S) -> Self {
        Buffered {
            inner,
            writes: Vec::new(),
            last: BTreeMap::new(),
        }
    }

    /// Puts the buffered puts and deletes into the inner state, in call order, and gives it back.
    pub fn commit(mut self) -> S {
        for (k, v) in std::mem::take(&mut self.writes) {
            match v {
                Some(v) => {
                    // Checked against `MAX_VALUE` when buffered, so it fits.
                    let _ = self.inner.put(&k, v);
                }
                None => self.inner.delete(&k),
            }
        }
        self.inner
    }

    /// Drops the buffered writes and gives the inner state back as it was.
    pub fn discard(self) -> S {
        self.inner
    }

    fn write(&mut self, key: &str, value: Option<Vec<u8>>) {
        self.last.insert(key.to_string(), self.writes.len());
        self.writes.push((key.to_string(), value));
    }
}

impl<S: State + TryState> Buffered<S> {
    /// Flush staged writes at a durable fence before a host effect.
    pub fn flush(&mut self) -> Result<(), StateError> {
        self.inner.check()?;
        // A refused write leaves no buffered values to index on a later read.
        self.last.clear();
        for (key, value) in std::mem::take(&mut self.writes) {
            let result = match value {
                Some(value) => self.inner.try_put(&key, value),
                None => self.inner.try_delete(&key),
            };
            result?;
        }
        self.inner.try_commit()
    }

    /// Apply a call's writes to a transactional inner state, then make them durable.
    /// An error is returned with the inner state so the caller can abort its transaction.
    pub fn commit_fallible(mut self) -> Result<S, (StateError, S)> {
        if let Err(error) = self.flush() {
            return Err((error, self.inner));
        }
        Ok(self.inner)
    }
}

impl<S: State + TryState> TryState for Buffered<S> {
    fn check(&self) -> Result<(), StateError> {
        self.inner.check()
    }
    fn try_get(&mut self, key: &str) -> Result<Option<Vec<u8>>, StateError> {
        match self.last.get(key) {
            Some(&index) => Ok(self.writes[index].1.clone()),
            None => self.inner.try_get(key),
        }
    }

    fn try_put(&mut self, key: &str, value: Vec<u8>) -> Result<(), StateError> {
        if value.len() > MAX_VALUE {
            return Err(StateError::TooLarge(MAX_VALUE));
        }
        self.write(key, Some(value));
        Ok(())
    }

    fn try_delete(&mut self, key: &str) -> Result<(), StateError> {
        self.write(key, None);
        Ok(())
    }

    fn try_commit(&mut self) -> Result<(), StateError> {
        self.flush()
    }
}

impl<S: State> State for Buffered<S> {
    fn get(&mut self, key: &str) -> Option<Vec<u8>> {
        match self.last.get(key) {
            Some(&n) => self.writes[n].1.clone(),
            None => self.inner.get(key),
        }
    }

    fn put(&mut self, key: &str, value: Vec<u8>) -> Result<(), TooLarge> {
        if value.len() > MAX_VALUE {
            return Err(TooLarge(MAX_VALUE));
        }
        self.write(key, Some(value));
        Ok(())
    }

    fn delete(&mut self, key: &str) {
        self.write(key, None);
    }
}

#[cfg(test)]
mod fallible_tests {
    use super::*;

    #[derive(Default, Debug)]
    struct Transaction {
        stored: BTreeMap<String, Vec<u8>>,
        staged: BTreeMap<String, Option<Vec<u8>>>,
        log: Vec<String>,
        read_error: Option<StateError>,
        commit_error: Option<StateError>,
        reject_put_at: Option<usize>,
    }
    impl State for Transaction {
        fn get(&mut self, key: &str) -> Option<Vec<u8>> {
            self.staged
                .get(key)
                .cloned()
                .flatten()
                .or_else(|| self.stored.get(key).cloned())
        }
        fn put(&mut self, key: &str, value: Vec<u8>) -> Result<(), TooLarge> {
            self.staged.insert(key.into(), Some(value));
            Ok(())
        }
        fn delete(&mut self, key: &str) {
            self.staged.insert(key.into(), None);
        }
    }
    impl TryState for Transaction {
        fn try_get(&mut self, key: &str) -> Result<Option<Vec<u8>>, StateError> {
            if let Some(error) = self.read_error.take() {
                return Err(error);
            }
            Ok(self.get(key))
        }
        fn try_put(&mut self, key: &str, value: Vec<u8>) -> Result<(), StateError> {
            self.log.push(format!("put:{key}"));
            if self.reject_put_at
                == Some(
                    self.log
                        .iter()
                        .filter(|entry| entry.starts_with("put:"))
                        .count(),
                )
            {
                return Err(StateError::Refused("limit-state-size".into()));
            }
            self.put(key, value).map_err(|e| StateError::TooLarge(e.0))
        }
        fn try_delete(&mut self, key: &str) -> Result<(), StateError> {
            self.log.push(format!("delete:{key}"));
            self.delete(key);
            Ok(())
        }
        fn try_commit(&mut self) -> Result<(), StateError> {
            self.log.push("commit".into());
            if let Some(error) = self.commit_error.take() {
                return Err(error);
            }
            for (key, value) in std::mem::take(&mut self.staged) {
                match value {
                    Some(value) => {
                        self.stored.insert(key, value);
                    }
                    None => {
                        self.stored.remove(&key);
                    }
                }
            }
            Ok(())
        }
    }

    #[test]
    fn ac1_failed_commit_does_not_make_staged_writes_visible() {
        let inner = Transaction {
            commit_error: Some(StateError::Refused("storage".into())),
            ..Default::default()
        };
        let mut buffered = Buffered::new(inner);
        buffered.put("intent", b"effect".to_vec()).unwrap();
        let (error, inner) = buffered.commit_fallible().unwrap_err();
        assert_eq!(error, StateError::Refused("storage".into()));
        assert!(!inner.stored.contains_key("intent"));
        assert_eq!(inner.log, ["put:intent", "commit"]);
    }

    #[test]
    fn ac1_second_put_refusal_does_not_commit_earlier_staged_write() {
        let inner = Transaction {
            reject_put_at: Some(2),
            ..Default::default()
        };
        let mut buffered = Buffered::new(inner);
        buffered.put("first", b"ok".to_vec()).unwrap();
        buffered.put("second", b"refused".to_vec()).unwrap();
        let (error, inner) = buffered.commit_fallible().unwrap_err();
        assert_eq!(error, StateError::Refused("limit-state-size".into()));
        assert!(inner.stored.is_empty());
        assert_eq!(inner.log, ["put:first", "put:second"]);
    }

    #[test]
    fn review_p1_3_refused_put_cannot_leave_a_stale_buffer_index() {
        let inner = Transaction {
            reject_put_at: Some(2),
            ..Default::default()
        };
        let mut buffered = Buffered::new(inner);
        buffered.put("first", b"ok".to_vec()).unwrap();
        buffered.put("second", b"refused".to_vec()).unwrap();
        assert_eq!(
            buffered.try_commit(),
            Err(StateError::Refused("limit-state-size".into()))
        );
        assert_eq!(buffered.get("second"), None);
    }

    #[test]
    fn ac1_failed_read_is_not_an_absent_value() {
        let inner = Transaction {
            read_error: Some(StateError::Refused("storage".into())),
            ..Default::default()
        };
        let mut buffered = Buffered::new(inner);
        assert_eq!(
            buffered.try_get("missing"),
            Err(StateError::Refused("storage".into()))
        );
    }

    #[test]
    fn ac2_commit_is_after_all_writes_and_before_publication() {
        let mut buffered = Buffered::new(Transaction::default());
        buffered.put("intent", b"effect".to_vec()).unwrap();
        buffered.delete("old");
        let mut inner = buffered.commit_fallible().unwrap();
        inner.log.push("publish".into());
        assert_eq!(inner.log, ["put:intent", "delete:old", "commit", "publish"]);
        assert_eq!(inner.stored.get("intent"), Some(&b"effect".to_vec()));
    }

    #[derive(Default)]
    struct Faults {
        reads: u8,
        effects: u8,
    }

    #[test]
    fn ac3_conflict_retries_from_a_fresh_read_without_effect() {
        let mut state = Faults::default();
        let result = retry_state_step(&mut state, 3, |state| {
            state.reads += 1;
            if state.reads == 1 {
                Err(StateError::Conflict)
            } else {
                Ok(state.reads)
            }
        });
        assert_eq!(result, Ok(2));
        assert_eq!(state.reads, 2);
        assert_eq!(state.effects, 0);
    }

    #[test]
    fn ac3_refusal_and_exhaustion_are_named_once() {
        let mut state = Faults::default();
        let refusal = retry_state_step(&mut state, 3, |state| {
            state.reads += 1;
            Err::<(), _>(StateError::Refused("limit-state-size".into()))
        });
        assert_eq!(refusal, Err(StateError::Refused("limit-state-size".into())));
        assert_eq!(state.reads, 1);
        let exhaustion = retry_state_step(&mut state, 2, |state| {
            state.reads += 1;
            Err::<(), _>(StateError::Conflict)
        });
        assert_eq!(exhaustion, Err(StateError::Conflict));
        assert_eq!(state.reads, 3);
    }
}
