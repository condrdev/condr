//! The HTTP client of Condr Cloud's pushes (ADR 0047), `condr server upgrade` (ADR 0097)
//! and the GUI's update check (ADR 0029), through this machine's proxy (ADR 0038).

use std::io;

use condr_core::{ProxyMode, ProxySetting};

pub fn client(
    builder: reqwest::ClientBuilder,
    proxy: &ProxySetting,
) -> io::Result<reqwest::Client> {
    // reqwest is built without a crypto provider, as iroh builds it; ring is the one there.
    // rustls deprecates ring's provider for lacking post-quantum key exchange, with no
    // replacement on ring; aws-lc-rs would add a C dependency iroh does not build.
    #[allow(deprecated)]
    let _ = rustls::crypto::ring::default_provider().install_default();
    let builder = match (proxy.mode, proxy.manual_url()) {
        (ProxyMode::System, _) => builder,
        (ProxyMode::Manual, Some(url)) => {
            builder.proxy(reqwest::Proxy::all(url.as_str()).map_err(io::Error::other)?)
        }
        (ProxyMode::None | ProxyMode::Manual, _) => builder.no_proxy(),
    };
    builder.build().map_err(io::Error::other)
}
