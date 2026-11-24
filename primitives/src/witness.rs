//! The application database entries a state transition reads.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex};

use kvdb::{KvBackend, KvIter, MemBackend, Op, WriteBatch};
use serde::{Deserialize, Serialize};

/// Key/value pairs of the application database, sorted by key.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Witness {
    /// The entries.
    pub entries: Vec<(Vec<u8>, Vec<u8>)>,
}

impl Witness {
    /// An in-memory database holding exactly the witness entries.
    #[must_use]
    pub fn backend(&self) -> Arc<dyn KvBackend> {
        let backend = MemBackend::new();
        let mut batch = WriteBatch::new();
        for (key, value) in &self.entries {
            batch.put(key.clone(), value.clone());
        }
        #[allow(clippy::expect_used)]
        backend.write(batch).expect("in-memory write");
        Arc::new(backend)
    }

    /// Total size of keys and values in bytes.
    #[must_use]
    pub fn byte_size(&self) -> usize {
        self.entries.iter().map(|(k, v)| k.len() + v.len()).sum()
    }
}

#[derive(Debug, Default)]
struct Recorded {
    read: BTreeMap<Vec<u8>, Vec<u8>>,
    written: BTreeSet<Vec<u8>>,
}

/// Wraps a database and records every entry read from it that the reader
/// did not write itself: the [`Witness`] of what was executed on top.
#[derive(Debug, Clone)]
pub struct RecordingBackend {
    inner: Arc<dyn KvBackend>,
    recorded: Arc<Mutex<Recorded>>,
}

impl RecordingBackend {
    /// Records reads of `inner`.
    #[must_use]
    pub fn new(inner: Arc<dyn KvBackend>) -> Self {
        Self {
            inner,
            recorded: Arc::default(),
        }
    }

    /// The entries read so far.
    #[must_use]
    pub fn witness(&self) -> Witness {
        let recorded = self
            .recorded
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        Witness {
            entries: recorded
                .read
                .iter()
                .map(|(k, v)| (k.clone(), v.clone()))
                .collect(),
        }
    }

    fn record(recorded: &Mutex<Recorded>, key: &[u8], value: &[u8]) {
        let mut recorded = recorded
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if !recorded.written.contains(key) {
            recorded.read.insert(key.to_vec(), value.to_vec());
        }
    }
}

impl KvBackend for RecordingBackend {
    fn get(&self, key: &[u8]) -> kvdb::Result<Option<Vec<u8>>> {
        let value = self.inner.get(key)?;
        if let Some(value) = &value {
            Self::record(&self.recorded, key, value);
        }
        Ok(value)
    }

    fn range(
        &self,
        start: Option<&[u8]>,
        end: Option<&[u8]>,
        reverse: bool,
    ) -> kvdb::Result<KvIter> {
        let recorded = Arc::clone(&self.recorded);
        Ok(Box::new(self.inner.range(start, end, reverse)?.inspect(
            move |item| {
                if let Ok((key, value)) = item {
                    Self::record(&recorded, key, value);
                }
            },
        )))
    }

    fn write(&self, batch: WriteBatch) -> kvdb::Result<()> {
        {
            let mut recorded = self
                .recorded
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            for op in batch.ops() {
                let (Op::Put(key, _) | Op::Delete(key)) = op;
                recorded.written.insert(key.clone());
            }
        }
        self.inner.write(batch)
    }

    fn sync(&self) -> kvdb::Result<()> {
        self.inner.sync()
    }
}
