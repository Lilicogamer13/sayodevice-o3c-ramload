//! Stock bootloader HID protocol (whole-image flashing).
//!
//! ## Framing (pinned, two independent sources agree)
//!
//! Every packet is a 64-byte HID report, report ID `0x02`:
//!
//! ```text
//! byte 0          report ID 0x02
//! byte 1          command
//! byte 2          payload length N (bytes after this one, before checksum)
//! bytes 3..3+N    payload
//! byte 3+N        checksum: 8-bit sum of bytes 0..3+N (report ID included)
//! rest            zero padding to 64
//! ```
//!
//! Commands (official config.json `cmd` map, directory 5):
//! `GET_BOOT_VERSION 0x00`, `CHECK_FW 0x01`, `WRITE_DATA 0x02`,
//! `EXECUTE_APP 0x03`, `ERASE_FLASH 0x04`, `VERIFY 0x05`.
//! (`VERIFY 0x06` is mentioned by WonKey for some directories; config
//! here says 5, so 5 is the default and 6 is a CLI override.)
//!
//! Payloads:
//! * GET_BOOT_VERSION / CHECK_FW / ERASE_FLASH / VERIFY / EXECUTE_APP:
//!   empty (N=0), e.g. GET_BOOT_VERSION = `02 00 00 02`,
//!   CHECK_FW = `02 01 00 03`.
//! * WRITE_DATA: N = addr_len + 32. With `addr_len = 4`
//!   (config.json) and `addr_byte_order_be = 0`: u32le address @3,
//!   then exactly 32 data bytes @7, checksum @39.
//!   The final chunk is zero-padded to 32 bytes.
//!
//! Reply: 64-byte report; byte 1 is a status where `3` means error
//! (the official tool fails erase/write/verify exactly on status 3 and
//! tolerates other values). Info-style replies (GET_BOOT_VERSION in app
//! mode, CHECK_FW in bootloader mode) carry a version byte at reply[4]
//! and a big-endian model code at reply[5..7] — that is how the official
//! tool matches the device to a config.json `data[]` entry
//! (O3C model_code = 4).
//!
//! ## Evidence
//!
//! * Official `upgrade.exe` (o3cpatch/tools, `CH55X_HID_Bootloader`
//!   hidtest) disassembly: 64-byte buffer, `[0x02, cmd, len, …]`, the
//!   checksum loop sums `len + 3` bytes into `buf[len + 3]`, WRITE_DATA
//!   writes `addr_len` (2 or 4) little-endian address bytes + 32 data
//!   bytes, sequence erase → write → verify(0x05) → execute(0x03),
//!   read timeout 2000 ms, status `rx[1] == 3` is the failure test.
//! * WonKey protocol notes (github.com/wimpysworld/WonKey,
//!   wiki/protocol.md): bootloader report ID `0x02`, 64-byte packets,
//!   8-bit sum checksum including the report ID, signed constant
//!   packets `02 00 00 02` / `02 01 00 03`, 32-byte WRITE_DATA chunks,
//!   and a hardware-verified full flash (2x3P, directory 12,
//!   2026-11-09). WonKey also notes `hid_checksum` in the manifest
//!   gates only WRITE_DATA signing in the current web tool (the WRITE
//!   loop lives in `sayo_lib_rs_bg.wasm`); every other command is
//!   always signed. Directory 5 sets `hid_checksum: 1`, so WRITE_DATA
//!   is signed here. The older `upgrade.exe` signs everything, which
//!   matches this implementation.
//! * Official web tool `main.dart.js`: parses the config.json fields
//!   (`vid/pid/pid2/boot_info_addr/addr_len/addr_byte_order_be/
//!   encrypt_flag/hid_checksum/hid_err_for_size/erase_flash/cmd`) —
//!   note it does not even read `ERASE_FLASH` from `cmd`, consistent
//!   with erase being a fixed part of the upgrade routine.
//! * config.json (directory 5): vid 32905 (0x8089), pid 5, pid2 9,
//!   boot_info_addr 16320 (0x3FC0), addr_len 4, addr_byte_order_be 0,
//!   encrypt_flag 0, erase_flash 1, hid_checksum 1, hid_err_for_size 0.
//!
//! ## Assumptions needing on-device confirmation
//!
//! * WRITE_DATA address base. `upgrade.exe` sends the *file offset*
//!   starting at 0, not flash address `0x4000 + offset` — the
//!   bootloader evidently adds the app base itself (the image trailer
//!   carries load_addr 0x4000). This tool defaults to offset addressing
//!   (`--addr-base 0`); `--addr-base 0x4000` is available if the O3C v2
//!   bootloader turns out to want absolute addresses.
//!   NEEDS-ON-DEVICE-CONFIRM (first flash is the test; dry-run first).
//! * `boot_info_addr 0x3FC0` is not sent in any packet by
//!   `upgrade.exe`; it appears to be metadata for the bootloader's own
//!   info block, not host framing. Not used here.
//! * The image file is flashed *as-is*: the CDN `.bin` is AES-256-CBC
//!   encrypted and the bootloader decrypts on-chip. Do not flash a
//!   decrypted `.dec` image.
//! * Reply status values other than 0/3 are printed but not treated as
//!   fatal, mirroring `upgrade.exe`. GET_BOOT_VERSION in bootloader
//!   mode is expected to return a nonzero status (that is how
//!   `upgrade.exe` tells app mode from bootloader mode: status 0 →
//!   app info reply, nonzero → try CHECK_FW).

/// Bootloader HID report ID.
pub const REPORT_ID: u8 = 0x02;
/// Fixed packet length on the wire (report ID included).
pub const PACKET_LEN: usize = 64;
/// WRITE_DATA data chunk size.
pub const CHUNK: usize = 32;
/// Address length from config.json (`addr_len: 4`).
pub const ADDR_LEN: usize = 4;
/// `boot_info_addr` from config.json (metadata; not sent on the wire).
pub const BOOT_INFO_ADDR: u32 = 0x3FC0;
/// Expected O3C firmware image size (stable 1.4.12 / nightly 1.4.62).
pub const EXPECTED_IMAGE_SIZE: usize = 172_032;
/// Reply status byte value the official tool treats as failure.
pub const STATUS_ERROR: u8 = 3;

pub const CMD_GET_BOOT_VERSION: u8 = 0x00;
pub const CMD_CHECK_FW: u8 = 0x01;
pub const CMD_WRITE_DATA: u8 = 0x02;
pub const CMD_EXECUTE_APP: u8 = 0x03;
pub const CMD_ERASE_FLASH: u8 = 0x04;
pub const CMD_VERIFY: u8 = 0x05;
/// Alternate VERIFY seen in some directories (WonKey); not in dir-5 config.
pub const CMD_VERIFY_ALT: u8 = 0x06;

/// 8-bit additive checksum over the first `len + 3` bytes of a packet,
/// report ID included. Stored at `packet[len + 3]`.
pub fn checksum(packet: &[u8]) -> u8 {
    let n = packet[2] as usize + 3;
    packet[..n].iter().fold(0u8, |a, &b| a.wrapping_add(b))
}

/// Build a signed 64-byte packet for `cmd` with `payload`
/// (payload length must fit: 3 + payload + 1 checksum <= 64).
pub fn packet(cmd: u8, payload: &[u8]) -> [u8; PACKET_LEN] {
    assert!(
        3 + payload.len() + 1 <= PACKET_LEN,
        "bootloader payload too large: {}",
        payload.len()
    );
    let mut p = [0u8; PACKET_LEN];
    p[0] = REPORT_ID;
    p[1] = cmd;
    p[2] = payload.len() as u8;
    p[3..3 + payload.len()].copy_from_slice(payload);
    let sum = checksum(&p);
    p[3 + payload.len()] = sum;
    p
}

/// GET_BOOT_VERSION / CHECK_FW / ERASE_FLASH / VERIFY / EXECUTE_APP:
/// all are empty-payload signed packets.
pub fn simple_packet(cmd: u8) -> [u8; PACKET_LEN] {
    packet(cmd, &[])
}

/// WRITE_DATA packet: u32le address + exactly 32 data bytes
/// (caller zero-pads the final chunk; see [`write_chunks`]).
pub fn write_data_packet(addr: u32, data32: &[u8]) -> [u8; PACKET_LEN] {
    assert_eq!(data32.len(), CHUNK, "WRITE_DATA chunk must be 32 bytes");
    let mut payload = [0u8; ADDR_LEN + CHUNK];
    payload[..ADDR_LEN].copy_from_slice(&addr.to_le_bytes());
    payload[ADDR_LEN..].copy_from_slice(data32);
    packet(CMD_WRITE_DATA, &payload)
}

/// Split an image into `(address, 32-byte chunk)` pairs starting at
/// `addr_base`. The last chunk is zero-padded to 32 bytes, matching
/// `upgrade.exe` (which reads past EOF into a zeroed buffer).
pub fn write_chunks(image: &[u8], addr_base: u32) -> Vec<(u32, [u8; CHUNK])> {
    image
        .chunks(CHUNK)
        .enumerate()
        .map(|(i, c)| {
            let mut buf = [0u8; CHUNK];
            buf[..c.len()].copy_from_slice(c);
            (addr_base.wrapping_add((i * CHUNK) as u32), buf)
        })
        .collect()
}

/// Parsed bootloader reply (first bytes; raw kept for logging).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reply {
    /// Byte 1 status (3 = error per the official tool).
    pub status: u8,
    /// Byte 2 payload length as reported by the device.
    pub len: u8,
    /// Byte 4: version-ish byte in info replies (upgrade.exe compares
    /// it against the config entry version low byte).
    pub version_byte: u8,
    /// Bytes 5..7 big-endian model code in info replies (O3C = 4).
    pub model_code: u16,
    pub raw: Vec<u8>,
}

impl Reply {
    pub fn parse(raw: Vec<u8>) -> Result<Reply, String> {
        if raw.len() < 3 {
            return Err(format!("bootloader reply too short: {} byte(s)", raw.len()));
        }
        Ok(Reply {
            status: raw[1],
            len: raw[2],
            version_byte: raw.get(4).copied().unwrap_or(0),
            model_code: u16::from_be_bytes([
                raw.get(5).copied().unwrap_or(0),
                raw.get(6).copied().unwrap_or(0),
            ]),
            raw,
        })
    }

    /// The official tool's failure test: status == 3.
    pub fn is_error(&self) -> bool {
        self.status == STATUS_ERROR
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn signed_constant_packets() {
        // WonKey-documented constants.
        let g = simple_packet(CMD_GET_BOOT_VERSION);
        assert_eq!(&g[..4], &[0x02, 0x00, 0x00, 0x02]);
        assert!(g[4..].iter().all(|&b| b == 0));
        let c = simple_packet(CMD_CHECK_FW);
        assert_eq!(&c[..4], &[0x02, 0x01, 0x00, 0x03]);
        let e = simple_packet(CMD_ERASE_FLASH);
        assert_eq!(&e[..4], &[0x02, 0x04, 0x00, 0x06]);
        let v = simple_packet(CMD_VERIFY);
        assert_eq!(&v[..4], &[0x02, 0x05, 0x00, 0x07]);
        let x = simple_packet(CMD_EXECUTE_APP);
        assert_eq!(&x[..4], &[0x02, 0x03, 0x00, 0x05]);
    }

    #[test]
    fn write_data_framing() {
        let data: Vec<u8> = (0u8..32).collect();
        let p = write_data_packet(0x4000, &data);
        assert_eq!(p.len(), 64);
        assert_eq!(p[0], 0x02); // report ID
        assert_eq!(p[1], CMD_WRITE_DATA);
        assert_eq!(p[2], 36); // payload len = addr_len 4 + 32
        assert_eq!(&p[3..7], &0x4000u32.to_le_bytes()); // addr LE @3
        assert_eq!(&p[7..39], &data[..]); // data @7
        // Checksum @39 = sum of bytes 0..39 (report ID included).
        let expect: u8 = p[..39].iter().fold(0u8, |a, &b| a.wrapping_add(b));
        assert_eq!(p[39], expect);
        assert_eq!(checksum(&p), p[39]);
        assert!(p[40..].iter().all(|&b| b == 0));
    }

    #[test]
    fn write_chunks_split_and_pad() {
        let image = vec![0xAB; 70];
        let cs = write_chunks(&image, 0);
        assert_eq!(cs.len(), 3);
        assert_eq!(cs[0].0, 0);
        assert_eq!(cs[1].0, 32);
        assert_eq!(cs[2].0, 64);
        assert_eq!(&cs[2].1[..6], &[0xAB; 6]);
        assert!(cs[2].1[6..].iter().all(|&b| b == 0));
        // Full O3C image: exact multiple, 5376 chunks, no padding.
        let full = write_chunks(&vec![0u8; EXPECTED_IMAGE_SIZE], 0);
        assert_eq!(full.len(), 5376);
        assert_eq!(full.last().unwrap().0, (EXPECTED_IMAGE_SIZE - 32) as u32);
        // addr-base shifts every address.
        let shifted = write_chunks(&image, 0x4000);
        assert_eq!(shifted[0].0, 0x4000);
        assert_eq!(shifted[2].0, 0x4040);
    }

    #[test]
    fn reply_parse() {
        let mut raw = vec![0u8; 64];
        raw[0] = 0x02;
        raw[1] = 0; // OK
        raw[2] = 4;
        raw[4] = 0x0C; // version low byte-ish
        raw[5] = 0x00;
        raw[6] = 0x04; // model_code 4 = O3C, big-endian
        let r = Reply::parse(raw).unwrap();
        assert!(!r.is_error());
        assert_eq!(r.model_code, 4);
        assert_eq!(r.version_byte, 0x0C);

        let err = Reply::parse(vec![0x02, 3, 0]).unwrap();
        assert!(err.is_error());
        assert!(Reply::parse(vec![0x02]).is_err());
    }
}
