//! Headless remote Clock duck training server, LAN discovery, and attachable client.

pub mod client;
pub mod discovery;
pub mod server;
pub mod watch;
pub mod wire;

#[cfg(test)]
mod tests;

pub use client::{RemoteClient, RemoteEvent, RemoteHandle, RemoteSnapshot, RemoteWelcome};
pub use discovery::{DiscoveredTrainer, MdnsBrowser, MdnsPublisher, default_host_name};
pub use server::{AttachedServer, ManagedServeOptions, ManagedServer, ServeOptions};
pub use watch::{WatchServeOptions, WatchServer};
pub use wire::{
    DEFAULT_PORT, EditPatch, MDNS_SERVICE, PROTOCOL_VERSION, RemoteEditOutcome, RemoteRunState,
    ServerCapabilities, WatchableRun, normalize_remote_addr, valid_host_label,
};
