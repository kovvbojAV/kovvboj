//! `cargo xtask maintainer [--ci]`: launches the real app on the fixture set in
//! `tests/maintainer/set/` and drives it over its REST API, checking what unit
//! tests can't reach. See CONTRIBUTING.md ("Maintainer checks").
//!
//! - Art-Net lands on the patched channels (the fixture sends 4 RGB fixtures
//!   to 127.0.0.1, universe 1, channels 10–21).
//! - MIX, STAGE and OUTPUT screenshot to valid PNGs (kept in
//!   `target/maintainer/` for the guide).
//! - REC writes a file that decodes to every frame it encoded; outside `--ci`
//!   (a release build) it may not drop any.
//! - With `KOVVBOJ_ARTNET_NODE=<ip>`, the patch is resent to a real node and
//!   you're asked whether the fixtures lit.
//!
//! The app runs with HOME pointed at a temp folder and without the webcam
//! feature, so it never reads your sets and never opens a camera.
//! ponytail: HOME isolation only works where `dirs` reads $HOME (macOS,
//! Linux); Windows would need APPDATA redirected too.

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream, UdpSocket};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

const FEATURES: &str = "mixer,egui,led,projection,api";
/// The fixture's patch: universe 1, channels 10..=21, four RGB fixtures.
const UNIVERSE: u16 = 1;
const PATCH: std::ops::RangeInclusive<usize> = 10..=21;

/// Kills the app however the run ends.
struct App(Child);
impl Drop for App {
    fn drop(&mut self) {
        self.0.kill().ok();
        self.0.wait().ok();
    }
}

pub fn run(root: &Path, ci: bool) -> Result<(), String> {
    let mut build = vec![
        "build",
        "--locked",
        "--no-default-features",
        "--features",
        FEATURES,
    ];
    if !ci {
        build.push("--release");
    }
    println!("== build: cargo {}", build.join(" "));
    crate::cargo(root, &build)?;
    let bin = root
        .join("target")
        .join(if ci { "debug" } else { "release" })
        .join(format!("kovvboj{}", std::env::consts::EXE_SUFFIX));

    let tmp = std::env::temp_dir().join(format!("kovvboj-maintainer-{}", std::process::id()));
    let (home, set) = (tmp.join("home"), tmp.join("run/.kovvboj"));
    std::fs::create_dir_all(&home).map_err(|e| e.to_string())?;
    std::fs::create_dir_all(&set).map_err(|e| e.to_string())?;
    for file in ["scene.json", "stage.json"] {
        std::fs::copy(root.join("tests/maintainer/set").join(file), set.join(file))
            .map_err(|e| format!("fixture {file}: {e}"))?;
    }

    // Before the launch, so no packet is missed and a busy port fails early.
    let artnet = UdpSocket::bind("127.0.0.1:6454").map_err(|e| {
        format!("can't listen for Art-Net on 127.0.0.1:6454 (another lighting app?): {e}")
    })?;
    artnet
        .set_read_timeout(Some(Duration::from_millis(200)))
        .map_err(|e| e.to_string())?;

    let port = TcpListener::bind("127.0.0.1:0")
        .and_then(|l| l.local_addr())
        .map_err(|e| e.to_string())?
        .port();
    // std seeds RandomState from the OS: a fresh, unguessable token per run.
    let token = {
        use std::hash::{BuildHasher, Hasher};
        let mut h = std::collections::hash_map::RandomState::new().build_hasher();
        h.write_u32(std::process::id());
        format!("{:016x}", h.finish())
    };
    let log_path = tmp.join("app.log");
    let log = std::fs::File::create(&log_path).map_err(|e| e.to_string())?;
    println!("== launch: {} (log {})", bin.display(), log_path.display());
    let app = App(Command::new(&bin)
        .current_dir(tmp.join("run"))
        .env("HOME", &home)
        .env("RUST_LOG", "info,wgpu=warn,naga=warn")
        .args([
            "--web",
            "--bind",
            "127.0.0.1",
            "--web-port",
            &port.to_string(),
            "--web-token",
            &token,
        ])
        .stdout(Stdio::null())
        .stderr(log)
        .spawn()
        .map_err(|e| format!("couldn't launch {}: {e}", bin.display()))?);
    let api = Api { port, token };
    let checks = (|| -> Result<(), String> {
        wait_for(Duration::from_secs(120), "the API", || {
            api.get("/api/app/state").is_ok()
        })?;
        check_artnet(&artnet)?;
        screenshots(root, &api, &set)?;
        recording(&api, &set, &log_path, ci)?;
        if let (false, Ok(node)) = (ci, std::env::var("KOVVBOJ_ARTNET_NODE")) {
            artnet_node(&api, &node)?;
        }
        Ok(())
    })();
    drop(app);
    match checks {
        Ok(()) => {
            std::fs::remove_dir_all(&tmp).ok();
            println!("\nmaintainer: all checks passed");
            Ok(())
        }
        Err(e) => Err(format!(
            "{e}\n  (app log and set kept in {})",
            tmp.display()
        )),
    }
}

/// The fixture's patch, and nothing else, carries light.
fn check_artnet(socket: &UdpSocket) -> Result<(), String> {
    println!("== artnet");
    let mut last = None;
    let mut buf = [0u8; 1024];
    let end = Instant::now() + Duration::from_secs(3);
    while Instant::now() < end {
        let Ok(n) = socket.recv(&mut buf) else {
            continue;
        };
        if let Some((universe, data)) = art_dmx(&buf[..n]) {
            if universe != UNIVERSE {
                return Err(format!(
                    "ArtDmx for universe {universe}; the fixture patches only {UNIVERSE}"
                ));
            }
            last = Some(data.to_vec());
        }
    }
    let dmx = last.ok_or("no ArtDmx arrived in 3 s")?;
    patch_problem(&dmx).map_or(Ok(()), Err)?;
    println!(
        "artnet: universe {UNIVERSE}, channels 10-21 lit as 4 x {:?}",
        &dmx[9..12]
    );
    Ok(())
}

/// The universe and DMX data of an ArtDmx packet.
fn art_dmx(packet: &[u8]) -> Option<(u16, &[u8])> {
    if packet.len() < 18 || &packet[..8] != b"Art-Net\0" || packet[8..10] != [0x00, 0x50] {
        return None;
    }
    let universe = u16::from_le_bytes([packet[14], packet[15]]);
    let len = usize::from(u16::from_be_bytes([packet[16], packet[17]]));
    Some((universe, packet.get(18..18 + len)?))
}

/// What's wrong with a universe the fixture's patch drove, if anything.
fn patch_problem(dmx: &[u8]) -> Option<String> {
    let stray: Vec<usize> = (1..=dmx.len())
        .filter(|c| dmx[c - 1] != 0 && !PATCH.contains(c))
        .collect();
    if !stray.is_empty() {
        return Some(format!("light outside channels 10-21: {stray:?}"));
    }
    let fixtures: Vec<&[u8]> = dmx.get(9..21)?.chunks(3).collect();
    if fixtures.iter().any(|f| f.iter().all(|&v| v == 0))
        || fixtures.windows(2).any(|w| w[0] != w[1])
    {
        return Some(format!(
            "a solid colour should light 4 equal fixtures, got {fixtures:?}"
        ));
    }
    None
}

fn screenshots(root: &Path, api: &Api, set: &Path) -> Result<(), String> {
    println!("== screenshots");
    let keep = root.join("target/maintainer");
    std::fs::create_dir_all(&keep).map_err(|e| e.to_string())?;
    for view in ["mix", "stage", "output"] {
        api.command(&format!(r#"{{"type":"show_view","view":"{view}"}}"#))?;
        // Let the view's layout and textures settle over a few frames.
        std::thread::sleep(Duration::from_millis(1500));
        api.command(&format!(r#"{{"type":"screenshot","name":"{view}"}}"#))?;
        let png = set.join("screenshots").join(format!("{view}.png"));
        wait_for(Duration::from_secs(10), &format!("{view}.png"), || {
            png_size(&png).is_some_and(|(w, h)| w > 0 && h > 0)
        })?;
        let (w, h) = png_size(&png).unwrap_or_default();
        std::fs::copy(&png, keep.join(format!("{view}.png"))).map_err(|e| e.to_string())?;
        println!("screenshot: {view} {w}x{h}");
    }
    println!("screenshots: kept in {}", keep.display());
    Ok(())
}

/// A PNG's width and height, once it's completely written.
fn png_size(path: &Path) -> Option<(u32, u32)> {
    let bytes = std::fs::read(path).ok()?;
    (bytes.starts_with(b"\x89PNG\r\n\x1a\n") && bytes.ends_with(b"IEND\xaeB`\x82")).then_some(())?;
    let word = |at: usize| Some(u32::from_be_bytes(bytes.get(at..at + 4)?.try_into().ok()?));
    Some((word(16)?, word(20)?))
}

fn recording(api: &Api, set: &Path, log: &Path, ci: bool) -> Result<(), String> {
    println!("== recording");
    api.command(r#"{"type":"record","on":true}"#)?;
    std::thread::sleep(Duration::from_secs(5));
    api.command(r#"{"type":"record","on":false}"#)?;
    let mut encoded = None;
    wait_for(Duration::from_secs(30), "the recorder to finish", || {
        let text = std::fs::read_to_string(log).unwrap_or_default();
        encoded = text.lines().find_map(|l| {
            l.split("[Recorder] finished — ")
                .nth(1)?
                .split(' ')
                .next()?
                .parse::<u64>()
                .ok()
        });
        encoded.is_some()
    })?;
    let encoded = encoded.unwrap_or_default();
    let file = std::fs::read_dir(set.join("recordings"))
        .map_err(|e| format!("no recordings folder: {e}"))?
        .flatten()
        .map(|e| e.path())
        .find(|p| p.extension().is_some_and(|x| x == "mp4"))
        .ok_or("REC wrote no .mp4")?;
    let decoded = ffprobe_frames(&file)?;
    let text = std::fs::read_to_string(log).unwrap_or_default();
    let dropped: u64 = text
        .lines()
        .find_map(|l| {
            l.split("[Recorder] ")
                .nth(1)?
                .split(" frame(s) dropped while encoding")
                .next()?
                .parse()
                .ok()
        })
        .unwrap_or(0);
    // ffmpeg stamps frames with the wallclock and pads any gap (a dropped
    // frame, a stall in the show), so the file may hold more frames than were
    // encoded, never fewer: give or take its tail.
    if decoded + 2 < encoded {
        return Err(format!(
            "{} decodes to {decoded} frames; the recorder encoded {encoded}",
            file.display()
        ));
    }
    match (dropped, ci) {
        (0, _) => {}
        (_, false) => return Err(format!("REC dropped {dropped} frame(s) in a release build")),
        (_, true) => {
            println!("recording: {dropped} dropped frame(s) allowed under --ci (machine speed)")
        }
    }
    println!("recording: {decoded} frames decode, {dropped} dropped");
    Ok(())
}

fn ffprobe_frames(file: &Path) -> Result<u64, String> {
    let out = Command::new("ffprobe")
        .args(["-v", "error", "-count_frames", "-select_streams", "v:0"])
        .args(["-show_entries", "stream=nb_read_frames", "-of", "csv=p=0"])
        .arg(file)
        .output()
        .map_err(|e| format!("ffprobe (it comes with ffmpeg, which REC needs anyway): {e}"))?;
    let text = String::from_utf8_lossy(&out.stdout);
    text.trim().parse().map_err(|_| {
        format!(
            "ffprobe couldn't count {}: {}",
            file.display(),
            String::from_utf8_lossy(&out.stderr)
        )
    })
}

/// A person checks a real node: the patch goes to it, and they say what lit.
fn artnet_node(api: &Api, node: &str) -> Result<(), String> {
    println!("== artnet node {node}");
    api.command(&format!(
        r#"{{"type":"configure_artnet","config":{{"name":"Art-Net","enabled":true,"dest_ip":"{node}","gamma":1.0,"fps":30.0,"universe":{UNIVERSE},"channel":10,"columns":4,"rows":1,"profile":"rgb"}}}}"#
    ))?;
    print!("Universe {UNIVERSE}, channels 10-21: do 4 RGB fixtures show the same magenta? [y/N] ");
    std::io::stdout().flush().ok();
    let mut answer = String::new();
    std::io::stdin().read_line(&mut answer).ok();
    if answer.trim().eq_ignore_ascii_case("y") {
        Ok(())
    } else {
        Err(format!(
            "the Art-Net node at {node} didn't light as patched"
        ))
    }
}

fn wait_for(limit: Duration, what: &str, mut ready: impl FnMut() -> bool) -> Result<(), String> {
    let end = Instant::now() + limit;
    while Instant::now() < end {
        if ready() {
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(250));
    }
    Err(format!(
        "gave up waiting for {what} after {}s",
        limit.as_secs()
    ))
}

struct Api {
    port: u16,
    token: String,
}

impl Api {
    fn get(&self, path: &str) -> Result<String, String> {
        self.request("GET", path, "")
    }

    /// Queue an app command. `ok` only means queued: a rejected command shows
    /// up in the app log as "remote show command failed".
    fn command(&self, json: &str) -> Result<String, String> {
        self.request("POST", "/api/app/command", json)
    }

    /// One HTTP/1.1 request on its own connection.
    /// ponytail: hand-rolled to keep xtask dependency-free; it only ever
    /// talks to our own server on localhost.
    fn request(&self, method: &str, path: &str, body: &str) -> Result<String, String> {
        let mut stream = TcpStream::connect(("127.0.0.1", self.port)).map_err(|e| e.to_string())?;
        stream.set_read_timeout(Some(Duration::from_secs(10))).ok();
        write!(
            stream,
            "{method} {path} HTTP/1.1\r\nHost: 127.0.0.1\r\nAuthorization: Bearer {}\r\n\
             Content-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            self.token,
            body.len()
        )
        .map_err(|e| e.to_string())?;
        let mut response = String::new();
        stream
            .read_to_string(&mut response)
            .map_err(|e| e.to_string())?;
        let status = response.split(' ').nth(1).unwrap_or("");
        if status != "200" {
            return Err(format!("{method} {path}: HTTP {status}"));
        }
        Ok(response.split("\r\n\r\n").nth(1).unwrap_or("").to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::{art_dmx, patch_problem};

    #[test]
    fn reads_art_dmx_and_judges_the_patch() {
        // Four magenta fixtures (64, 0, 64) at channels 10-21.
        let mut dmx = vec![0u8; 512];
        dmx[9..21].copy_from_slice(&[64, 0, 64].repeat(4));
        let mut packet = b"Art-Net\0\x00\x50\x00\x0e\x00\x00\x01\x00\x02\x00".to_vec();
        packet.extend(&dmx);
        let (universe, data) = art_dmx(&packet).unwrap();
        assert_eq!((universe, data.len()), (1, 512));
        assert_eq!(patch_problem(data), None);
        let mut stray = dmx.clone();
        stray[30] = 1;
        assert!(patch_problem(&stray).unwrap().contains("[31]"));
        let mut uneven = dmx.clone();
        uneven[20] = 1;
        assert!(patch_problem(&uneven).is_some());
        assert!(
            patch_problem(&[0; 512]).is_some(),
            "dark fixtures aren't a pass"
        );
    }
}
