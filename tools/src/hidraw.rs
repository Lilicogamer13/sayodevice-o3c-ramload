//! Linux hidraw transport + device discovery (std-only).
//!
//! Discovery: scan `/sys/class/hidraw/hidraw*/device/uevent` for
//! `HID_ID=0003:00008089:0000000X` (bus:VID:PID), then sniff
//! `device/report_descriptor` to pick the right interface — the O3C
//! exposes several HID interfaces (keyboard, NKRO/mouse/consumer, and
//! vendor reports 0x02/0x21/0x22), and only one carries a given report.
//!
//! PID ambiguity (see lib docs): config.json says app pid 5 /
//! bootloader pid2 9, but a real O3C app enumerates as 8089:0009.
//! Both PIDs are accepted; scoring prefers the interface whose
//! descriptor carries the wanted report ID, a "Bootloader" product
//! name for flashing, and a non-Bootloader name for RAM-loading.
//! `--device /dev/hidrawX` always overrides discovery.
//!
//! Transport: open the node O_RDWR|O_NONBLOCK, `write(2)` the whole
//! report (report ID byte first — hidraw convention), then `poll(2)` +
//! `read(2)` for the reply with a timeout. No ioctls: both protocols
//! use interrupt output/input reports, not feature reports.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::OpenOptionsExt;
use std::os::unix::io::AsRawFd;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use crate::{PID_APP_CONFIG, PID_BOOTLOADER_CONFIG, VID};

/// Which protocol's interface we are looking for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Want {
    /// RAM-loader stub: vendor report 0x02 on the app interface.
    Stub,
    /// Bootloader: report 0x02, usage page 0xFFA0, "Bootloader" name.
    Bootloader,
}

impl Want {
    fn report_id(self) -> u8 {
        match self {
            Want::Stub => crate::stub::REPORT_ID,
            Want::Bootloader => crate::boot::REPORT_ID,
        }
    }
}

/// One hidraw node that matched VID/PID, with a discovery score.
#[derive(Debug, Clone)]
pub struct Candidate {
    pub path: PathBuf,
    pub vid: u16,
    pub pid: u16,
    pub name: String,
    pub score: i32,
    pub notes: Vec<String>,
}

/// Parse `HID_ID` / `HID_NAME` out of a sysfs uevent blob.
/// Returns `(vid, pid, name)`.
pub fn parse_uevent(text: &str) -> Option<(u16, u16, String)> {
    let mut vid_pid = None;
    let mut name = String::new();
    for line in text.lines() {
        if let Some(v) = line.strip_prefix("HID_ID=") {
            // Format: BBBB:VVVVVVVV:PPPPPPPP (hex).
            let parts: Vec<&str> = v.split(':').collect();
            if parts.len() == 3 {
                let vid = u32::from_str_radix(parts[1], 16).ok()?;
                let pid = u32::from_str_radix(parts[2], 16).ok()?;
                vid_pid = Some((vid as u16, pid as u16));
            }
        } else if let Some(v) = line.strip_prefix("HID_NAME=") {
            name = v.to_string();
        }
    }
    vid_pid.map(|(vid, pid)| (vid, pid, name))
}

/// Does a HID report descriptor declare `report_id` (item 0x85)?
/// Also reports whether usage page 0xFFA0 (bootloader) is present.
/// This is a byte-pattern sniff, not a full descriptor parse — good
/// enough to tell the O3C's interfaces apart, and only used for
/// scoring, never as a hard gate when the descriptor is unreadable.
pub fn descriptor_flags(desc: &[u8], report_id: u8) -> (bool, bool) {
    let mut has_report = false;
    let mut has_ffa0 = false;
    let mut i = 0;
    while i < desc.len() {
        match desc[i] {
            // REPORT_ID (global item, 1-byte payload)
            0x85 if i + 1 < desc.len() => {
                if desc[i + 1] == report_id {
                    has_report = true;
                }
                i += 2;
            }
            // USAGE_PAGE (global item, 2-byte payload): 0xFFA0 = A0 FF
            0x06 if i + 2 < desc.len() => {
                if desc[i + 1] == 0xA0 && desc[i + 2] == 0xFF {
                    has_ffa0 = true;
                }
                i += 3;
            }
            _ => i += 1,
        }
    }
    (has_report, has_ffa0)
}

fn score(want: Want, pid: u16, name: &str, desc: Option<&[u8]>) -> (i32, Vec<String>) {
    let mut score = 0;
    let mut notes = Vec::new();
    let is_boot_name = name.to_ascii_lowercase().contains("bootloader");
    match desc {
        Some(d) => {
            let (has_report, has_ffa0) = descriptor_flags(d, want.report_id());
            if has_report {
                score += 100;
                notes.push(format!("report 0x{:02x} in descriptor", want.report_id()));
            } else {
                score -= 100;
                notes.push(format!("no report 0x{:02x} in descriptor", want.report_id()));
            }
            if want == Want::Bootloader && has_ffa0 {
                score += 50;
                notes.push("usage page 0xFFA0 (bootloader)".into());
            }
        }
        None => notes.push("report descriptor unreadable".into()),
    }
    match want {
        Want::Bootloader => {
            if is_boot_name {
                score += 40;
                notes.push("product name says Bootloader".into());
            }
            if pid == PID_BOOTLOADER_CONFIG {
                score += 10;
            }
        }
        Want::Stub => {
            if is_boot_name {
                // Bootloader also exposes report 0x02; name must outweigh
                // the descriptor match so app mode always wins.
                score -= 150;
                notes.push("product name says Bootloader (stub needs app mode)".into());
            }
            if pid == PID_BOOTLOADER_CONFIG {
                // Real O3C app mode is 8089:0009 despite config pid=5.
                score += 10;
                notes.push("pid 9 (O3C app enumeration)".into());
            }
        }
    }
    (score, notes)
}

/// Scan sysfs for SayoDevice hidraw nodes. Pure sysfs reads — this does
/// not open any device node.
pub fn discover(want: Want) -> Vec<Candidate> {
    discover_in(Path::new("/sys/class/hidraw"), want)
}

pub fn discover_in(sysfs: &Path, want: Want) -> Vec<Candidate> {
    let mut out = Vec::new();
    let Ok(entries) = fs::read_dir(sysfs) else {
        return out;
    };
    let mut names: Vec<_> = entries.flatten().collect();
    names.sort_by_key(|e| e.file_name());
    for entry in names {
        let node = entry.file_name();
        if !node.as_bytes().starts_with(b"hidraw") {
            continue;
        }
        let dev = entry.path().join("device");
        let Ok(uevent) = fs::read_to_string(dev.join("uevent")) else {
            continue;
        };
        let Some((vid, pid, name)) = parse_uevent(&uevent) else {
            continue;
        };
        if vid != VID || (pid != PID_APP_CONFIG && pid != PID_BOOTLOADER_CONFIG) {
            continue;
        }
        let desc = fs::read(dev.join("report_descriptor")).ok();
        let (score, notes) = score(want, pid, &name, desc.as_deref());
        out.push(Candidate {
            path: Path::new("/dev").join(&node),
            vid,
            pid,
            name,
            score,
            notes,
        });
    }
    out.sort_by(|a, b| b.score.cmp(&a.score).then(a.path.cmp(&b.path)));
    out
}

/// Pick the best candidate or explain what was (not) found.
pub fn pick(want: Want) -> Result<Candidate, String> {
    let cands = discover(want);
    match cands.first() {
        Some(c) if c.score > 0 => Ok(c.clone()),
        Some(_) => Err(format!(
            "found SayoDevice hidraw node(s) but none looks like the {} interface:\n{}\n\
             Is the device in the right mode? Override with --device /dev/hidrawX if sure.",
            match want {
                Want::Stub => "app (report 0x02)",
                Want::Bootloader => "bootloader (report 0x02)",
            },
            describe(&cands)
        )),
        None => Err(
            "no SayoDevice (8089:0005/0009) hidraw device found in /sys/class/hidraw.\n\
             Plug the pad in (bootloader mode for sayo-flash, app mode for sayo-ramload), \
             or pass --device /dev/hidrawX."
                .to_string(),
        ),
    }
}

pub fn describe(cands: &[Candidate]) -> String {
    cands
        .iter()
        .map(|c| {
            format!(
                "  {}  {:04x}:{:04x}  {:?}  score {} [{}]",
                c.path.display(),
                c.vid,
                c.pid,
                c.name,
                c.score,
                c.notes.join("; ")
            )
        })
        .collect::<Vec<_>>()
        .join("\n")
}

// ---- transport -----------------------------------------------------------

const O_NONBLOCK: i32 = 0o4000; // Linux (x86_64/aarch64/arm)
const POLLIN: i16 = 0x1;
const POLLOUT: i16 = 0x4;

#[repr(C)]
struct PollFd {
    fd: i32,
    events: i16,
    revents: i16,
}

extern "C" {
    fn poll(fds: *mut PollFd, nfds: u64, timeout_ms: i32) -> i32;
}

fn poll_fd(fd: i32, events: i16, timeout: Duration) -> io::Result<bool> {
    let mut pfd = PollFd {
        fd,
        events,
        revents: 0,
    };
    let ms = timeout.as_millis().min(i32::MAX as u128) as i32;
    let rc = unsafe { poll(&mut pfd, 1, ms) };
    if rc < 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(rc > 0 && pfd.revents != 0)
    }
}

/// An opened hidraw node.
pub struct Hidraw {
    file: File,
    pub path: PathBuf,
}

impl Hidraw {
    pub fn open(path: &Path) -> Result<Hidraw, String> {
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .custom_flags(O_NONBLOCK)
            .open(path)
            .map_err(|e| {
                format!(
                    "cannot open {}: {e}\n\
                     (permission? add a udev rule for 8089:0009/0005, e.g. \
                     SUBSYSTEM==\"hidraw\", ATTRS{{idVendor}}==\"8089\", MODE=\"0660\", TAG+=\"uaccess\")",
                    path.display()
                )
            })?;
        Ok(Hidraw {
            file,
            path: path.to_path_buf(),
        })
    }

    /// Write one whole report. hidraw wants the report ID as byte 0,
    /// which both protocol modules already include.
    pub fn write_report(&mut self, report: &[u8]) -> Result<(), String> {
        let mut written = 0;
        let deadline = Instant::now() + Duration::from_secs(5);
        while written < report.len() {
            match self.file.write(&report[written..]) {
                Ok(0) => return Err(format!("write to {} returned 0", self.path.display())),
                Ok(n) => written += n,
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                    if Instant::now() >= deadline {
                        return Err(format!("write to {} timed out", self.path.display()));
                    }
                    poll_fd(self.file.as_raw_fd(), POLLOUT, Duration::from_millis(100))
                        .map_err(|e| format!("poll {}: {e}", self.path.display()))?;
                }
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(e) => {
                    return Err(format!(
                        "write to {} failed after {written}/{} bytes: {e}",
                        self.path.display(),
                        report.len()
                    ))
                }
            }
        }
        Ok(())
    }

    /// Read one reply report, waiting up to `timeout`.
    /// `buf_len` caps the read (use the expected report length).
    pub fn read_report(&mut self, buf_len: usize, timeout: Duration) -> Result<Vec<u8>, String> {
        let deadline = Instant::now() + timeout;
        let mut buf = vec![0u8; buf_len];
        loop {
            match self.file.read(&mut buf) {
                Ok(0) => {
                    return Err(format!(
                        "read from {} returned 0 (device disconnected?)",
                        self.path.display()
                    ))
                }
                Ok(n) => {
                    buf.truncate(n);
                    return Ok(buf);
                }
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                    let now = Instant::now();
                    if now >= deadline {
                        return Err(format!(
                            "timed out after {} ms waiting for reply from {}",
                            timeout.as_millis(),
                            self.path.display()
                        ));
                    }
                    poll_fd(self.file.as_raw_fd(), POLLIN, deadline - now)
                        .map_err(|e| format!("poll {}: {e}", self.path.display()))?;
                }
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(e) => return Err(format!("read from {} failed: {e}", self.path.display())),
            }
        }
    }

    /// Discard any stale queued input reports (best effort, bounded).
    pub fn drain(&mut self) {
        let mut buf = [0u8; 2048];
        for _ in 0..64 {
            match self.file.read(&mut buf) {
                Ok(_) => continue,
                Err(_) => break,
            }
        }
    }

    /// Write a report and read its reply.
    pub fn transact(
        &mut self,
        report: &[u8],
        reply_len: usize,
        timeout: Duration,
    ) -> Result<Vec<u8>, String> {
        self.write_report(report)?;
        self.read_report(reply_len, timeout)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uevent_parse() {
        let text = "DRIVER=hid-generic\nHID_ID=0003:00008089:00000009\n\
                    HID_NAME=SayoDevice SayoDevice O3C\nHID_PHYS=usb-0000:00:14.0-1/input1\n";
        let (vid, pid, name) = parse_uevent(text).unwrap();
        assert_eq!((vid, pid), (0x8089, 9));
        assert!(name.contains("O3C"));
        assert!(parse_uevent("HID_NAME=x\n").is_none());
    }

    #[test]
    fn descriptor_sniff() {
        // Bootloader-ish: usage page FFA0, report ID 0x02.
        let boot_desc = [0x06, 0xA0, 0xFF, 0x09, 0x01, 0xA1, 0x01, 0x85, 0x02, 0xC0];
        assert_eq!(descriptor_flags(&boot_desc, 0x02), (true, true));
        assert_eq!(descriptor_flags(&boot_desc, 0x22), (false, true));
        // App-ish: vendor page FF12, report ID 0x22.
        let app_desc = [0x06, 0x12, 0xFF, 0x09, 0x01, 0xA1, 0x01, 0x85, 0x22, 0xC0];
        assert_eq!(descriptor_flags(&app_desc, 0x22), (true, false));
    }

    #[test]
    fn scoring_prefers_right_interface() {
        let boot_desc = [0x06, 0xA0, 0xFF, 0x85, 0x02];
        // App interface carries report 0x02 too (stub transport).
        let app_desc = [0x06, 0x00, 0xFF, 0x85, 0x02];
        let (boot_score, _) = score(Want::Bootloader, 9, "Bootloader", Some(&boot_desc));
        let (app_as_boot, _) = score(Want::Bootloader, 9, "SayoDevice O3C", Some(&app_desc));
        assert!(boot_score > app_as_boot);
        let (stub_score, _) = score(Want::Stub, 9, "SayoDevice O3C", Some(&app_desc));
        let (boot_as_stub, _) = score(Want::Stub, 9, "Bootloader", Some(&boot_desc));
        assert!(stub_score > 0 && boot_as_stub < 0);
    }
}
