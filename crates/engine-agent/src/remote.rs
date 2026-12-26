//! Headless remote Clock duck training server, LAN discovery, and attachable client.

pub mod catalog;
pub mod client;
pub mod discovery;
pub mod queue;
pub mod server;
pub mod watch;
pub mod wire;

#[cfg(test)]
mod tests;

pub use catalog::{CatalogEntry, RunCatalog, continuous_progress_percent};
pub use client::{RemoteClient, RemoteEvent, RemoteHandle, RemoteSnapshot, RemoteWelcome};
pub use discovery::{DiscoveredTrainer, MdnsBrowser, MdnsPublisher, default_host_name};
pub use queue::{
    DEFAULT_ACTIVE_SLOTS, DEFAULT_SLICE_SECONDS, MAX_ACTIVE_SLOTS, MAX_SLICE_SECONDS,
    QUEUE_FILENAME, QUEUE_VERSION, QueueItem, QueueJobSpec, QueueJobStatus, QueueScheduleMode,
    QueueSnapshot, QueueStopConditions, format_share_percent, format_slice_duration,
};
pub use server::{AttachedServer, ManagedServeOptions, ManagedServer, ServeOptions};
pub use watch::{WatchServeOptions, WatchServer};
pub use wire::{
    DEFAULT_PORT, EditPatch, MAX_WIRE_HISTORY, MDNS_SERVICE, PROTOCOL_VERSION, RemoteEditOutcome,
    RemoteRunState, RunCardSummary, RunSeedSource, ServerCapabilities, WatchableRun,
    compact_wire_history, normalize_remote_addr, valid_host_label,
};
