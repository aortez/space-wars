//! Non-invasive remote watcher server (`engine-agent watch <PATH>...`).
//! Streams any existing Clock duck run directory — whether an already-running
//! background `engine-agent train` job or an old saved/completed run — without
//! acquiring `worker.lock` or disturbing the running trainer.
//!
//! Backed directly by `RemoteHub` and `RunCatalog`, so each attached UI head
//! independently chooses which watched run to stream and can fetch history or
//! champions across all discovered runs.

use super::{
    discovery::default_host_name,
    server::{NetworkRuntime, RemoteHub, ServeOptions},
};
use std::{net::SocketAddr, path::PathBuf, sync::Arc};

#[derive(Debug, Clone)]
pub struct WatchServeOptions {
    /// One or more run directories or parent folders containing run subdirectories.
    pub paths: Vec<PathBuf>,
    pub serve: ServeOptions,
}

/// Non-invasive TCP server that tails live background runs and serves old saved runs.
pub struct WatchServer {
    hub: Arc<RemoteHub>,
    net: NetworkRuntime,
}

impl WatchServer {
    pub fn start(options: WatchServeOptions) -> Result<Self, String> {
        if options.paths.is_empty() {
            return Err("Provide at least one run directory or parent folder to watch".into());
        }
        let host_name = options
            .serve
            .host_name
            .clone()
            .unwrap_or_else(default_host_name);
        let hub = RemoteHub::new_watcher(host_name, options.serve.read_only, options.paths);
        let net = NetworkRuntime::start(&hub, &options.serve)?;
        Ok(Self { hub, net })
    }

    pub fn local_addr(&self) -> SocketAddr {
        self.net.local_addr
    }

    pub fn host_name(&self) -> &str {
        &self.hub.host_name
    }

    pub fn wait(mut self) {
        self.net.wait_for_stop();
        self.net.shutdown(&self.hub);
    }

    pub fn shutdown(mut self) {
        self.net.shutdown(&self.hub);
    }
}

impl Drop for WatchServer {
    fn drop(&mut self) {
        self.net.shutdown(&self.hub);
    }
}
