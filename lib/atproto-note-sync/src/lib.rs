//! Syncs a project's nodes with the user's own AT Protocol PDS, as records in a personal space: permissioned data
//! that only the user and the apps they allow can read, unlike the public records of an AT Protocol repo.
//!
//! - `space_address`: which space, as `at:space/{did}/{space type}/{space key}`, and the names Cipó's records use.
//! - `node_record`: one record per node, with its title, text, edges and whether it's archived.
//! - `space_repository`: what a sync needs of the space, and a copy kept in memory for tests and the browser mock.
//! - `sync_run`: one sync: read both sides, take in and send out what the plan in `cipo-core` says, note the result.
//!
//! With the `network` feature, `pds` is the real space on a PDS, reached with OAuth and DPoP (`oauth`), since app
//! passwords can't write to spaces.
//!
//! Built against the space lexicons in `@atproto/api` 0.35.1 and the PDS in `@atproto/pds` 0.7.3, which add spaces
//! as a proposal (bluesky-social/proposals 0016). Names may still change there.

mod node_record;
#[cfg(feature = "network")]
pub mod oauth;
#[cfg(feature = "network")]
pub mod pds;
mod space_address;
mod space_repository;
mod sync_run;

pub use node_record::{NodeRecord, NodeRecordEdge, RecordThatIsNoNode};
pub use space_address::{
    NODE_RECORD_COLLECTION, NOTES_SPACE_TYPE, SpaceAddress, is_valid_space_key,
};
pub use space_repository::{ListedRecord, RecordWrite, SpaceRepository, SpaceRepositoryInMemory};
pub use sync_run::{SyncReport, sync_project_with_space};
