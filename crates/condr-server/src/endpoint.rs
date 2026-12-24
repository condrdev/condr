mod local;

use crate::noise::ServerIdentity;
#[cfg(windows)]
use atomicwrites::{AtomicFile, DisallowOverwrite};
use condr_client::NoiseStream;
use condr_host::{EndpointStream, acquire_local_bind_lock, connect_local};
use interprocess::local_socket::traits::Listener as _;
use std::fs::{self, File};
use std::io;
use std::net::{SocketAddr, TcpListener};
use std::path::{Path, PathBuf};
use std::sync::Arc;
#[cfg(windows)]
use std::sync::atomic::{AtomicU64, Ordering};

pub use local::EndpointListener;
