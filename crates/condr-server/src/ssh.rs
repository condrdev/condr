//! The remote end of an SSH connection (`condr server bridge`): it only forwards the local
//! socket. The Client side is `condr-host`'s `SshEndpoint`.

use condr_host::Endpoint;
use std::io::{self, Read, Write};
use std::sync::mpsc;
use std::thread;

/// Run only in the bridge CLI process: once either direction ends, `main` exits and
/// closes the other direction too, even if it is blocked on stdin or a local pipe.
pub fn bridge(path: &std::path::Path) -> io::Result<()> {
    // On the Server's own socket the bridge behaves like the GUI on its own machine:
    // nobody listening means start the Server, not fail. Any other path was chosen on
    // purpose and is only connected to.
    let endpoint = if path == condr_host::default_socket_path() {
        condr_host::ensure_local_server()?
    } else {
        Endpoint::local(path)
    };
    let mut reader = endpoint.connect().map_err(|error| {
        io::Error::other(format!(
            "{}; start the remote Server with `condr server start`",
            endpoint.describe_connect_error(&error)
        ))
    })?;
    let mut writer = reader.try_clone()?;
    let (done, result) = mpsc::channel();
    let input_done = done.clone();
    thread::Builder::new()
        .name("condr-bridge-stdin".into())
        .spawn(move || {
            let _ = input_done.send(io::copy(&mut io::stdin().lock(), &mut writer).map(|_| ()));
        })?;
    thread::Builder::new()
        .name("condr-bridge-stdout".into())
        .spawn(move || {
            let _ = done.send((|| {
                let mut stdout = io::stdout().lock();
                let mut buffer = [0; 64 * 1024];
                loop {
                    let count = reader.read(&mut buffer)?;
                    if count == 0 {
                        return Ok(());
                    }
                    stdout.write_all(&buffer[..count])?;
                    stdout.flush()?;
                }
            })());
        })?;
    result.recv().map_err(io::Error::other)?
}
