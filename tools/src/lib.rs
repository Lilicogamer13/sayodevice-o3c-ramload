//! Host-side protocol + transport for the SayoDevice O3C v2.
//!
//! Two unrelated protocols live here:
//!
//! * [`stub`] — the RAM-loader stub protocol (vendor HID report `0x22`,
//!   command `0xF0`) defined in `../../STABLE_STUB_PLAN.md`. Fixed spec,
//!   built in parallel with the stub firmware.
//! * [`boot`] — the stock bootloader HID protocol (report `0x02`, 64-byte
//!   packets, 8-bit sum checksum) used to flash a whole firmware image.
//!   Framing pinned from the official `upgrade.exe` disassembly and the
//!   WonKey protocol notes; see the module docs and `README.md` for the
//!   evidence and the assumptions still needing on-device confirmation.
//!
//! [`hidraw`] is the Linux transport: device discovery through
//! `/sys/class/hidraw/*/device/uevent` (+ report-descriptor sniffing to
//! pick the right interface) and interrupt-report write/read with a
//! timeout. No feature reports / `HIDIOCSFEATURE`: both protocols use
//! plain output/input reports, so `write(2)`/`read(2)` on the hidraw node
//! is the whole transport.
//!
//! Everything is std-only so the crate builds offline.

pub mod boot;
pub mod crc32;
pub mod firmware;
pub mod hidraw;
pub mod stub;

/// USB vendor ID for all SayoDevice pads (config.json `vid: 32905`).
pub const VID: u16 = 0x8089;
/// App PID per the official config.json (`pid: 5`, firmware directory 5).
/// NOTE the ambiguity: a real O3C enumerates as `8089:0009` in app mode
/// (sayo-rea capture, fw 1.4.12), and config.json says the *bootloader*
/// is `pid2: 9`. So PID alone cannot distinguish app from bootloader on
/// the O3C; discovery therefore also looks at the product name
/// ("Bootloader") and the report descriptor. See README.md.
pub const PID_APP_CONFIG: u16 = 5;
/// Bootloader PID per config.json (`pid2: 9`); also the O3C's app PID.
pub const PID_BOOTLOADER_CONFIG: u16 = 9;

/// Format bytes as lowercase hex, truncated with an ellipsis note.
pub fn hex_summary(bytes: &[u8], max: usize) -> String {
    let shown = bytes.len().min(max);
    let mut s = String::with_capacity(shown * 3 + 24);
    for (i, b) in bytes[..shown].iter().enumerate() {
        if i > 0 {
            s.push(' ');
        }
        s.push_str(&format!("{b:02x}"));
    }
    if bytes.len() > shown {
        s.push_str(&format!(" … (+{} more bytes)", bytes.len() - shown));
    }
    s
}

/// Parse an integer given as decimal or `0x…` hex (CLI helper).
pub fn parse_u32(s: &str) -> Result<u32, String> {
    let t = s.trim();
    if let Some(hex) = t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
        u32::from_str_radix(hex, 16).map_err(|e| format!("bad number {s:?}: {e}"))
    } else {
        t.parse::<u32>()
            .map_err(|e| format!("bad number {s:?}: {e}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_numbers() {
        assert_eq!(parse_u32("0").unwrap(), 0);
        assert_eq!(parse_u32("12288").unwrap(), 12288);
        assert_eq!(parse_u32("0x4000").unwrap(), 0x4000);
        assert_eq!(parse_u32("0Xf0").unwrap(), 0xf0);
        assert!(parse_u32("nope").is_err());
        assert!(parse_u32("0xzz").is_err());
    }

    #[test]
    fn hex_summary_truncates() {
        assert_eq!(hex_summary(&[0x22, 0xf0, 0x01], 16), "22 f0 01");
        assert_eq!(
            hex_summary(&[1, 2, 3, 4], 2),
            "01 02 … (+2 more bytes)"
        );
    }
}
