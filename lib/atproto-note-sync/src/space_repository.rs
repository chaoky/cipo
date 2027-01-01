//! What a sync needs of the space: to make sure it's there, to list the node records in the user's repo in it, and
//! to write records. `pds::SpaceOnPds` is the real one. `SpaceRepositoryInMemory` stands in for tests and the
//! browser mock, and can play another computer that changes records.

use crate::{NODE_RECORD_COLLECTION, SpaceAddress};
use anyhow::{Result, bail};
use std::collections::BTreeMap;

/// A record as the space lists it.
#[derive(Clone, Debug, PartialEq)]
pub struct ListedRecord {
    pub record_key: String,
    /// The content ID of this version of it, which changes with every write.
    pub cid: String,
    pub value: serde_json::Value,
}

/// A change to one record of `NODE_RECORD_COLLECTION`, as `com.atproto.space.applyWrites` takes it.
#[derive(Clone, Debug, PartialEq)]
pub enum RecordWrite {
    Create {
        record_key: String,
        value: serde_json::Value,
    },
    Update {
        record_key: String,
        value: serde_json::Value,
    },
    Delete {
        record_key: String,
    },
}

impl RecordWrite {
    pub fn record_key(&self) -> &str {
        match self {
            Self::Create { record_key, .. }
            | Self::Update { record_key, .. }
            | Self::Delete { record_key } => record_key,
        }
    }
}

pub trait SpaceRepository {
    fn space(&self) -> &SpaceAddress;
    /// Makes the space, as a personal one, if the user's PDS doesn't have it yet.
    fn make_sure_space_exists(&mut self) -> Result<()>;
    /// Every record of `NODE_RECORD_COLLECTION` in the user's repo in the space.
    fn list_node_records(&mut self) -> Result<Vec<ListedRecord>>;
    /// All of them or none. Gives each record's new CID, in their order, or `None` for a deletion.
    fn apply_writes(&mut self, writes: &[RecordWrite]) -> Result<Vec<Option<String>>>;
}

/// A space that lives in memory: for tests, and the browser mock's stand-in for a PDS.
#[derive(Clone, Debug)]
pub struct SpaceRepositoryInMemory {
    space: SpaceAddress,
    exists: bool,
    records: BTreeMap<String, (String, serde_json::Value)>,
    writes_so_far: u64,
}

impl SpaceRepositoryInMemory {
    pub fn new(space: SpaceAddress) -> Self {
        Self {
            space,
            exists: false,
            records: BTreeMap::new(),
            writes_so_far: 0,
        }
    }

    /// What another computer does when it syncs: writes a record, or deletes it with `None`.
    pub fn write_as_another_computer(
        &mut self,
        record_key: &str,
        value: Option<serde_json::Value>,
    ) {
        self.exists = true;
        match value {
            Some(value) => {
                let cid = self.next_cid();
                self.records.insert(record_key.into(), (cid, value));
            }
            None => {
                self.records.remove(record_key);
            }
        }
    }

    pub fn record(&self, record_key: &str) -> Option<&serde_json::Value> {
        self.records.get(record_key).map(|(_, value)| value)
    }

    pub fn record_keys(&self) -> Vec<String> {
        self.records.keys().cloned().collect()
    }

    /// Made up, but new for every write, as a real CID is for every new content.
    fn next_cid(&mut self) -> String {
        self.writes_so_far += 1;
        format!("bafyreimemory{:08}", self.writes_so_far)
    }
}

impl SpaceRepository for SpaceRepositoryInMemory {
    fn space(&self) -> &SpaceAddress {
        &self.space
    }

    fn make_sure_space_exists(&mut self) -> Result<()> {
        self.exists = true;
        Ok(())
    }

    fn list_node_records(&mut self) -> Result<Vec<ListedRecord>> {
        if !self.exists {
            bail!("SpaceNotFound: {}", self.space);
        }
        Ok(self
            .records
            .iter()
            .map(|(record_key, (cid, value))| ListedRecord {
                record_key: record_key.clone(),
                cid: cid.clone(),
                value: value.clone(),
            })
            .collect())
    }

    fn apply_writes(&mut self, writes: &[RecordWrite]) -> Result<Vec<Option<String>>> {
        for write in writes {
            let exists = self.records.contains_key(write.record_key());
            match write {
                RecordWrite::Create { record_key, .. } if exists => {
                    bail!("RecordAlreadyExists: {NODE_RECORD_COLLECTION}/{record_key}")
                }
                RecordWrite::Update { record_key, .. } if !exists => {
                    bail!("RecordNotFound: {NODE_RECORD_COLLECTION}/{record_key}")
                }
                _ => {}
            }
        }
        Ok(writes
            .iter()
            .map(|write| match write {
                RecordWrite::Create { record_key, value }
                | RecordWrite::Update { record_key, value } => {
                    let cid = self.next_cid();
                    self.records
                        .insert(record_key.clone(), (cid.clone(), value.clone()));
                    Some(cid)
                }
                RecordWrite::Delete { record_key } => {
                    self.records.remove(record_key);
                    None
                }
            })
            .collect())
    }
}
