//! Downloads through the system's curl, which macOS, Linux and Windows 10 and later all
//! ship, so the generators need no HTTP client of their own.

use crate::Result;
use std::process::Command;
use std::thread;

/// The text at `url`; `None` for a 404 when the file is `optional`. A leading BOM is
/// dropped, as the Node scripts these replace read text.
pub(crate) fn text(url: &str, optional: bool) -> Result<Option<String>> {
    let output = Command::new("curl")
        .args(["--silent", "--show-error", "--location"])
        .args(["--write-out", "\n%{http_code}", url])
        .output()
        .map_err(|error| format!("curl: {error}"))?;
    if !output.status.success() {
        let reason = String::from_utf8_lossy(&output.stderr);
        return Err(format!("{url}: {}", reason.trim()).into());
    }
    let response = String::from_utf8(output.stdout).map_err(|_| format!("{url}: not UTF-8"))?;
    let (body, status) = response
        .rsplit_once('\n')
        .ok_or_else(|| format!("{url}: no status"))?;
    match status {
        "200" => Ok(Some(
            body.strip_prefix('\u{feff}').unwrap_or(body).to_owned(),
        )),
        "404" if optional => Ok(None),
        status => Err(format!("{url}: HTTP {status}").into()),
    }
}

/// [`text`] of each `(url, optional)`, eight at a time, in order.
pub(crate) fn all(requests: &[(String, bool)]) -> Result<Vec<Option<String>>> {
    let mut texts = Vec::with_capacity(requests.len());
    for chunk in requests.chunks(8) {
        let fetched: Vec<_> = thread::scope(|scope| {
            let handles: Vec<_> = chunk
                .iter()
                .map(|(url, optional)| {
                    scope.spawn(move || text(url, *optional).map_err(|error| error.to_string()))
                })
                .collect();
            handles
                .into_iter()
                .map(|handle| handle.join().expect("a download thread panicked"))
                .collect()
        });
        for result in fetched {
            texts.push(result?);
        }
    }
    Ok(texts)
}
