//! Sending a show folder to a kovvito box over its HTTP API
//! (CheremyPixelPusher's `src/llms.txt`, "LEDs (pixel boxes)").

use std::path::{Path, PathBuf};

/// A box's address as the API is reached at: `https://` unless it says
/// otherwise, no trailing `/`. Only a host and port, so nothing in it can
/// reach curl as anything but a URL.
pub fn box_url(address: &str) -> Result<String, String> {
    let address = address.trim().trim_end_matches('/');
    let (scheme, host) = match address.split_once("://") {
        Some((s @ ("http" | "https"), host)) => (s, host),
        Some(_) => return Err("a box's address is https://<box>.<tailnet>.ts.net".into()),
        None => ("https", address),
    };
    let plain = |c: char| c.is_ascii_alphanumeric() || ".-:".contains(c);
    if host.is_empty() || !host.chars().all(plain) {
        return Err(format!(
            "'{host}' isn't a box's name: <box>.<tailnet>.ts.net"
        ));
    }
    Ok(format!("{scheme}://{host}"))
}

/// One request to a box with the system's curl: it speaks the HTTPS a box's
/// Tailscale name needs, which no crate here does. Its body, or why not.
// ponytail: a curl process per file; an HTTP client crate with TLS if curl
// is ever missing where kovvboj runs (macOS and Windows 10+ ship it).
fn curl(args: &[&str]) -> Result<String, String> {
    let out = std::process::Command::new("curl")
        // -q first: no ~/.curlrc; --globoff: [] and {} are just characters.
        .args([
            "-q",
            "--globoff",
            "--silent",
            "--show-error",
            "--fail-with-body",
        ])
        .args(["--max-time", "30"])
        .args(args)
        .output()
        .map_err(|e| format!("couldn't run curl: {e}"))?;
    let body = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if out.status.success() {
        return Ok(body);
    }
    let error = String::from_utf8_lossy(&out.stderr).trim().to_string();
    let detail: String = body.chars().take(300).collect();
    Err(if detail.is_empty() {
        error
    } else {
        format!("{error}: {detail}")
    })
}

/// Send a show folder that [`write_show`] wrote to the box at `address`:
/// each look's `.fs` and `.json`, then the map, if there is one (the first
/// `*.ledmap.json`), then read back what the box says. `protocol` is the
/// map's output's: its universes mean that protocol's. A line per step.
pub fn send(address: &str, dir: &Path, protocol: Option<&str>) -> Vec<String> {
    let base = match box_url(address) {
        Ok(base) => base,
        Err(e) => return vec![e],
    };
    let put = |path: &str, file: &Path| {
        let body = format!("@{}", file.display());
        let url = format!("{base}{path}");
        curl(&[
            "-X",
            "PUT",
            "-H",
            "X-Looper: 1",
            "--data-binary",
            &body,
            &url,
        ])
    };
    let files = |dir: &Path, ext: &str| -> Vec<PathBuf> {
        let mut found: Vec<PathBuf> = std::fs::read_dir(dir)
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.to_string_lossy().ends_with(ext))
            .collect();
        found.sort();
        found
    };
    let mut lines = Vec::new();
    for fs in files(&dir.join("looks"), ".fs") {
        let name = fs
            .file_stem()
            .unwrap_or_default()
            .to_string_lossy()
            .to_string();
        let path = format!("/api/looks/{}", name.replace(' ', "%20"));
        let sent = put(&format!("{path}.fs"), &fs)
            .and_then(|_| put(&format!("{path}.json"), &fs.with_extension("json")));
        lines.push(match sent {
            Ok(_) => format!("look {name}: sent"),
            Err(e) => format!("look {name}: {e}"),
        });
    }
    if let Some(map) = files(dir, ".ledmap.json").first() {
        lines.push(match put("/api/ledmap", map) {
            Ok(body) => format!("map: sent, the box read {body}"),
            Err(e) => format!("map: {e}"),
        });
    }
    match curl(&[&format!("{base}/api/led")]).map(|b| serde_json::from_str::<serde_json::Value>(&b))
    {
        Ok(Ok(led)) => {
            let said = |key: &str| led[key].as_str().map(str::to_owned);
            if let (Some(box_protocol), Some(ours)) = (said("protocol"), protocol)
                && box_protocol != ours
            {
                lines.push(format!(
                    "the box sends {box_protocol} and this map's universes are {ours}'s: \
                     set LED_PROTOCOL on the box, or export the map from a {box_protocol} output"
                ));
            }
            if [said("protocol").as_deref(), protocol].contains(&Some("sacn")) {
                lines.push("sACN: tick Multicast in WLED's E1.31 settings".into());
            }
            for key in ["art_error", "look_error"] {
                if let Some(e) = said(key) {
                    lines.push(format!("the box says: {e}"));
                }
            }
        }
        Ok(Err(e)) => lines.push(format!("the box's /api/led isn't JSON: {e}")),
        Err(e) => lines.push(format!("reading the box back: {e}")),
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_box_address_is_a_host_and_nothing_else() {
        assert_eq!(
            box_url(" kovvito-b.tail1.ts.net/ ").unwrap(),
            "https://kovvito-b.tail1.ts.net"
        );
        assert_eq!(
            box_url("http://127.0.0.1:8080").unwrap(),
            "http://127.0.0.1:8080"
        );
        for bad in [
            "",
            "ftp://box",
            "box/api",
            "box?x",
            "box name",
            "-K/etc/passwd",
            "box[1]",
        ] {
            assert!(box_url(bad).is_err(), "{bad:?}");
        }
    }

    /// `send` against a stand-in for the box: every write is a PUT with
    /// `X-Looper: 1` and the file as the raw body, to the box's routes.
    #[test]
    fn sending_puts_each_file_where_the_box_takes_it() {
        use std::io::{BufRead, BufReader, Read, Write};
        let dir = std::env::temp_dir().join(format!("kovvito-send-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("looks")).unwrap();
        std::fs::write(dir.join("looks/Fire Ice.fs"), "shader").unwrap();
        std::fs::write(dir.join("looks/Fire Ice.json"), "{}").unwrap();
        std::fs::write(dir.join("B.ledmap.json"), "{\"leds\":[]}").unwrap();

        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = std::thread::spawn(move || {
            let mut seen = Vec::new();
            // A deadline, so a send that never arrives fails the test, not hangs it.
            listener.set_nonblocking(true).unwrap();
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
            while seen.len() < 4 && std::time::Instant::now() < deadline {
                let Ok((mut stream, _)) = listener.accept() else {
                    std::thread::sleep(std::time::Duration::from_millis(10));
                    continue;
                };
                stream.set_nonblocking(false).unwrap();
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let mut line = String::new();
                reader.read_line(&mut line).unwrap();
                let (mut length, mut looper) = (0, false);
                loop {
                    let mut header = String::new();
                    reader.read_line(&mut header).unwrap();
                    let lower = header.trim().to_ascii_lowercase();
                    if lower.is_empty() {
                        break;
                    }
                    looper |= lower == "x-looper: 1";
                    if let Some(n) = lower.strip_prefix("content-length: ") {
                        length = n.parse().unwrap();
                    }
                }
                let mut body = vec![0; length];
                reader.read_exact(&mut body).unwrap();
                let reply = if line.starts_with("GET /api/led ") {
                    r#"{"protocol": "artnet", "art_error": null, "look_error": "no such look"}"#
                } else {
                    r#"{"leds": 0}"#
                };
                write!(
                    stream,
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{reply}",
                    reply.len()
                )
                .unwrap();
                seen.push((
                    line.trim().to_string(),
                    looper,
                    String::from_utf8(body).unwrap(),
                ));
            }
            seen
        });

        let lines = send(&format!("http://127.0.0.1:{port}"), &dir, Some("sacn"));
        let seen = server.join().unwrap();
        let want = [
            ("PUT /api/looks/Fire%20Ice.fs HTTP/1.1", true, "shader"),
            ("PUT /api/looks/Fire%20Ice.json HTTP/1.1", true, "{}"),
            ("PUT /api/ledmap HTTP/1.1", true, "{\"leds\":[]}"),
            ("GET /api/led HTTP/1.1", false, ""),
        ];
        let seen: Vec<(&str, bool, &str)> = seen
            .iter()
            .map(|(l, x, b)| (l.as_str(), *x, b.as_str()))
            .collect();
        assert_eq!(seen, want);
        assert_eq!(lines[0], "look Fire Ice: sent");
        assert!(lines[2].contains("the box sends artnet"), "{lines:?}");
        assert_eq!(lines[3], "sACN: tick Multicast in WLED's E1.31 settings");
        assert_eq!(lines[4], "the box says: no such look");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
