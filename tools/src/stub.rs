//! RAM-loader stub protocol v2 (report 0x02, stock framing).
//!
//! Root cause of v1 failure (on-device 2026-12-21): the stub hook at
//! flash 0x84C4 is the stock handler for the 64-byte vendor report
//! 0x02, NOT the 1024-byte report 0x22. Report 0x22 uses an 8-byte
//! header ([id][echo][sum16][sta_len][cmd][index]) and the device
//! replied status 0x3C (CRC error): raw `22 00 26 f0 04 f0 00` =
//! id 0x22, echo 0, sum16 0xf026, sta_len 0xf004 (status 0x3C, len 4).
//! The stub never ran.
//!
//! Stock report-0x02 framing (caller at flash 0xA5BA, verified in
//! disassembly): request `[0x02][cmd][len][payload len B][sum8]`,
//! sum8 = sum of first 3+len bytes, verified by caller before the
//! handler runs. Reply: caller sets out[0]=in[0]; handler sets
//! out[1]=cmd echo, out[2]=len, payload at out[3..]. Stub payload:
//! `[status][sub echo][data...]`.
//!
//! Trailer quirk (on-device 2026-12-21, caller 0xA65A-0xA668): the
//! caller does NOT append a reply sum8. After the handler returns it
//! calls sum8(input, request_len) -- a1=s4=in[2], a0=input -- and
//! stores that at out[3+out[2]]. So the trailer byte equals the sum
//! of the first request_len bytes of the REQUEST. STATUS (len 1):
//! trailer = in[0] = 0x02, while the true reply sum was 0x05; v2
//! host wrongly expected the reply sum and rejected a good reply.
//!
//! ```text
//! request payload: [sub][args...]
//!   BEGIN  sub=1: u32le total, u32le crc32        (len 9)
//!   DATA   sub=2: u32le offset, data...           (len 5+data)
//!   JUMP   sub=3: u32le entry                     (len 5)
//!   STATUS sub=4: (no args)                       (len 1)
//! reply payload: [status][sub][...]
//!   BEGIN:  u32le total echo
//!   DATA:   u32le offset echo, u16le len echo
//!   STATUS: u8 state, u32le total, u32le received, u32le crc
//! ```
//!
//! Report is 64 bytes total including ID; max len 60, DATA chunk
//! default 48 bytes. Auto-resize tiers: <=12288 B at 0x2001C000
//! (compat), 12289..38912 B at 0x20016000, 38913..50944 B at
//! 0x20013800 (v7 XL tier reclaiming both framebuffers; state
//! at 0x2001FF00). STATUS tail reports the window; BEGIN reply
//! confirms selected base. Old stub: 12 KiB cap.

use crate::crc32::crc32;

pub const REPORT_ID: u8 = 0x02;
pub const CMD: u8 = 0xF0;
pub const SUB_BEGIN: u8 = 0x01;
pub const SUB_DATA: u8 = 0x02;
pub const SUB_JUMP: u8 = 0x03;
pub const SUB_STATUS: u8 = 0x04;
/// Protocol v4: per-block CRC32 verify for clobber repair.
/// Request [sub][start_block u32le][count u8]; reply
/// [status][sub][start u32le][count u8][crc32...].
pub const SUB_VERIFY: u8 = 0x05;
/// Protocol v8: SRAM readback diagnostic. Request [sub][addr u32le][len u8];
/// reply [status][sub][addr u32le][len u8][data...].
pub const SUB_READ: u8 = 0x06;
/// Protocol v8: clear stub state, redraw gate opens, screen resumes.
pub const SUB_ABORT: u8 = 0x07;
pub const VERIFY_BLOCK: usize = 1024;
pub const VERIFY_MAX_BLOCKS: usize = 12;

pub const STATUS_OK: u8 = 0x00;
pub const STATUS_ERR: u8 = 0xFF;

/// hidraw write length: 64-byte report including ID.
pub const DEFAULT_REPORT_LEN: usize = 64;
/// DATA chunk payload: header 8 + chunk + sum8 <= 64.
pub const DEFAULT_CHUNK: usize = 48;
/// Small-tier cap: payloads <= this keep historic base 0x2001C000.
pub const MAX_PAYLOAD_SMALL: usize = 12 * 1024;
/// Large-tier base (above stock heap paint end 0x20015100).
/// 12289..=38912 B payloads link here (app.bin 25740 B tier).
pub const LOAD_ADDR_LARGE: u32 = 0x2001_6000;
/// Large-tier cap; above this the XL tier base applies (v7+).
pub const MAX_PAYLOAD_LARGE: usize = 38912;
/// XL-tier base (v7): framebuffer A start = stock stack top.
/// 38913..=50944 B payloads must link here.
pub const LOAD_ADDR_XL: u32 = 0x2001_3800;
/// Stub state address (top 256 B of SRAM, v7+; was 0x2001F800).
pub const STATE_ADDR: u32 = 0x2001_FF00;
/// Auto-resize window max (v7 stub): STATE_ADDR - LOAD_ADDR_XL.
pub const MAX_PAYLOAD: usize = (STATE_ADDR - LOAD_ADDR_XL) as usize;
/// SRAM load address for small payloads (informational; stub owns it).
pub const LOAD_ADDR: u32 = 0x2001_C000;
/// Old-stub cap, used when STATUS has no v3 window tail.
pub const MAX_PAYLOAD_OLD: usize = MAX_PAYLOAD_SMALL;

/// Tier base the stub selects for a payload of `total` bytes.
/// Payloads must be linked at their tier base: small LOAD_ADDR,
/// large LOAD_ADDR_LARGE, XL (>38912 B, v7+) LOAD_ADDR_XL.
pub fn tier_base(total: usize) -> u32 {
    if total <= MAX_PAYLOAD_SMALL {
        LOAD_ADDR
    } else if total <= MAX_PAYLOAD_LARGE {
        LOAD_ADDR_LARGE
    } else {
        LOAD_ADDR_XL
    }
}

/// Window reported by v3 STATUS tail; None = old stub (12 KiB cap).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Window {
    pub proto_ver: u8,
    pub window_base: u32,
    pub max_payload: u32,
    pub state_addr: u32,
}

pub fn parse_window(reply: &Reply) -> Option<Window> {
    let raw = &reply.raw;
    if raw.len() < 31 || (raw[2] as usize) < 28 {
        return None;
    }
    Some(Window {
        proto_ver: raw[18],
        window_base: u32::from_le_bytes(raw[19..23].try_into().ok()?),
        max_payload: u32::from_le_bytes(raw[23..27].try_into().ok()?),
        state_addr: u32::from_le_bytes(raw[27..31].try_into().ok()?),
    })
}

fn packet(report_len: usize, payload: &[u8]) -> Vec<u8> {
    assert!(payload.len() <= 60 && 4 + payload.len() <= report_len);
    let mut p = vec![0u8; report_len];
    p[0] = REPORT_ID;
    p[1] = CMD;
    p[2] = payload.len() as u8;
    p[3..3 + payload.len()].copy_from_slice(payload);
    p[3 + payload.len()] = p[..3 + payload.len()]
        .iter()
        .fold(0u8, |a, &b| a.wrapping_add(b));
    p
}

pub fn begin_packet(report_len: usize, total: u32, crc: u32) -> Vec<u8> {
    let mut pl = vec![SUB_BEGIN];
    pl.extend_from_slice(&total.to_le_bytes());
    pl.extend_from_slice(&crc.to_le_bytes());
    packet(report_len, &pl)
}

pub fn data_packet(report_len: usize, offset: u32, data: &[u8]) -> Vec<u8> {
    let mut pl = vec![SUB_DATA];
    pl.extend_from_slice(&offset.to_le_bytes());
    pl.extend_from_slice(data);
    packet(report_len, &pl)
}

pub fn jump_packet(report_len: usize, entry_offset: u32) -> Vec<u8> {
    let mut pl = vec![SUB_JUMP];
    pl.extend_from_slice(&entry_offset.to_le_bytes());
    packet(report_len, &pl)
}

pub fn status_packet(report_len: usize) -> Vec<u8> {
    packet(report_len, &[SUB_STATUS])
}

pub fn verify_packet(report_len: usize, start_block: u32, count: u8) -> Vec<u8> {
    let mut pl = vec![SUB_VERIFY];
    pl.extend_from_slice(&start_block.to_le_bytes());
    pl.push(count);
    packet(report_len, &pl)
}

pub fn abort_packet(report_len: usize) -> Vec<u8> { packet(report_len, &[SUB_ABORT]) }

pub fn read_packet(report_len: usize, addr: u32, len: u8) -> Vec<u8> {
    let mut pl = vec![SUB_READ];
    pl.extend_from_slice(&addr.to_le_bytes());
    pl.push(len);
    packet(report_len, &pl)
}

/// Parse a READ reply into (addr, data).
pub fn parse_read(reply: &Reply) -> Option<(u32, Vec<u8>)> {
    let raw = &reply.raw;
    if reply.sub_echo != SUB_READ || raw.len() < 10 { return None; }
    let addr = u32::from_le_bytes(raw[5..9].try_into().ok()?);
    let n = raw[9] as usize;
    if n == 0 || n > 48 || raw.len() < 10 + n { return None; }
    Some((addr, raw[10..10 + n].to_vec()))
}

/// Expected CRC32 of each VERIFY_BLOCK block of `payload`
/// (last block partial), matching stub VERIFY replies.
pub fn block_crcs(payload: &[u8]) -> Vec<u32> {
    payload.chunks(VERIFY_BLOCK).map(crc32).collect()
}

/// Parse a VERIFY reply into (start_block, block CRCs).
pub fn parse_verify(reply: &Reply) -> Option<(u32, Vec<u32>)> {
    let raw = &reply.raw;
    if reply.sub_echo != SUB_VERIFY || raw.len() < 10 {
        return None;
    }
    let start = u32::from_le_bytes(raw[5..9].try_into().ok()?);
    let count = raw[9] as usize;
    if count == 0 || count > VERIFY_MAX_BLOCKS || raw.len() < 10 + 4 * count {
        return None;
    }
    let crcs = (0..count)
        .map(|i| u32::from_le_bytes(raw[10 + 4 * i..14 + 4 * i].try_into().unwrap()))
        .collect();
    Some((start, crcs))
}

/// Blocks whose resident CRC differs from the expected image:
/// exactly the blocks the repair loop must re-send.
pub fn bad_blocks(expected: &[u32], resident: &[u32]) -> Vec<usize> {
    expected
        .iter()
        .zip(resident.iter())
        .enumerate()
        .filter(|(_, (e, r))| e != r)
        .map(|(i, _)| i)
        .collect()
}

pub fn chunks<'a>(payload: &'a [u8], chunk: usize) -> Vec<(u32, &'a [u8])> {
    assert!(chunk > 0, "chunk size must be nonzero");
    payload
        .chunks(chunk)
        .enumerate()
        .map(|(i, c)| ((i * chunk) as u32, c))
        .collect()
}

/// Parsed stub reply: [0x02][0xF0][len][status][sub][data...][sum8]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reply {
    pub status: u8,
    pub sub_echo: u8,
    /// DATA offset echo (reply payload bytes 2..6), 0 if absent.
    pub offset_echo: u32,
    pub raw: Vec<u8>,
}

impl Reply {
    /// Parse a reply to `request` (the exact packet that was sent).
    /// The trailer at raw[3+len] is validated against the stock
    /// caller's quirk: sum of the first request_len request bytes
    /// (see module docs), NOT a sum of the reply.
    pub fn parse(raw: Vec<u8>, request: &[u8]) -> Result<Reply, String> {
        if raw.len() < 6 {
            return Err(format!(
                "stub reply too short: {} byte(s), raw {:02x?}",
                raw.len(),
                &raw[..]
            ));
        }
        if raw[0] != REPORT_ID || raw[1] != CMD {
            return Err(format!(
                "not a stub reply: id {:#04x} cmd {:#04x} (want 0x02/0xf0), raw {:02x?}",
                raw[0],
                raw[1],
                &raw[..raw.len().min(24)]
            ));
        }
        let len = raw[2] as usize;
        if len < 2 || 3 + len >= raw.len() {
            return Err(format!(
                "stub reply bad len {len} for {} bytes, raw {:02x?}",
                raw.len(),
                &raw[..raw.len().min(24)]
            ));
        }
        let (want, req_len) = trailer_want(request);
        if want != raw[3 + len] {
            return Err(format!(
                "stub reply trailer mismatch: computed {want:#04x}                  (sum of first {req_len} request byte(s), stock caller quirk),                  got {:#04x} at raw[{}], raw {:02x?}",
                raw[3 + len],
                3 + len,
                &raw[..raw.len().min(24)]
            ));
        }
        Ok(Self::from_raw_unchecked(raw))
    }

    fn from_raw_unchecked(raw: Vec<u8>) -> Reply {
        let len = raw[2] as usize;
        Reply {
            status: raw[3],
            sub_echo: raw[4],
            offset_echo: if len >= 6 {
                u32::from_le_bytes(raw[5..9].try_into().unwrap())
            } else {
                0
            },
            raw,
        }
    }

    pub fn is_ok(&self) -> bool {
        self.status == STATUS_OK
    }
}

/// Stock-caller trailer value for a reply to `request`:
/// sum of the first request_len (= request[2]) request bytes.
fn trailer_want(request: &[u8]) -> (u8, usize) {
    let req_len = if request.len() >= 3 {
        (request[2] as usize).min(request.len())
    } else {
        0
    };
    (
        request[..req_len]
            .iter()
            .fold(0u8, |a, &b| a.wrapping_add(b)),
        req_len,
    )
}

/// What to do with one queued input report while waiting for the
/// reply to a specific request.
///
/// On-device 2026-12-21 (25740 B upload): stock firmware emits
/// unsolicited report-0x21 status frames on the same interface.
/// Reading exactly one report per request meant a 0x21 frame ate
/// a DATA ack slot; the retry then read the *previous* chunk's
/// ack (trailer/offset lagging by one), cascading until a stale
/// STATUS reply was read as the BEGIN reply and its (correct, for
/// STATUS) trailer 0x02 mismatched the BEGIN request sum.
/// Correct handling: keep reading, discard anything that is not
/// the reply we are waiting for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReplyClass {
    /// The reply to our request.
    Accept(Reply),
    /// Interleaved/stale report; keep reading for our reply.
    Discard(String),
    /// Malformed stub reply; fail this attempt.
    Reject(String),
}

pub fn classify_reply(
    raw: Vec<u8>,
    request: &[u8],
    expect_sub: u8,
    expect_offset: Option<u32>,
) -> ReplyClass {
    if raw.is_empty() {
        return ReplyClass::Discard("empty report".into());
    }
    // Unsolicited stock status stream (0x21) and any other report
    // sharing the interface: not ours, drain it.
    if raw[0] != REPORT_ID {
        return ReplyClass::Discard(format!("interleaved report id {:#04x}", raw[0]));
    }
    if raw.len() < 6 || raw[1] != CMD {
        return ReplyClass::Discard(format!(
            "non-stub report {:02x?}",
            &raw[..raw.len().min(8)]
        ));
    }
    let len = raw[2] as usize;
    if len < 2 || 3 + len >= raw.len() {
        return ReplyClass::Reject(format!(
            "stub reply bad len {len} for {} bytes, raw {:02x?}",
            raw.len(),
            &raw[..raw.len().min(24)]
        ));
    }
    let reply = Reply::from_raw_unchecked(raw);
    // Stale reply to an earlier request (e.g. STATUS snapshot read
    // as BEGIN): sub echo gives it away before trailer checks.
    if reply.sub_echo != expect_sub {
        return ReplyClass::Discard(format!(
            "stale stub reply sub {:#04x} (want {:#04x})",
            reply.sub_echo, expect_sub
        ));
    }
    // Lagged DATA ack for a previous chunk: offset echo behind us.
    // STATUS_ERR (state lost) carries offset 0 and must surface
    // immediately for the recovery path, never be discarded.
    if expect_sub == SUB_DATA && reply.is_ok() {
        if let Some(off) = expect_offset {
            if reply.offset_echo != off && reply.offset_echo != 0 {
                return ReplyClass::Discard(format!(
                    "lagged DATA ack offset {} (want {off})",
                    reply.offset_echo
                ));
            }
        }
    }
    // Lagged VERIFY reply for an earlier block range: start echo
    // (same offset_echo field) gives it away. ERR surfaces.
    if expect_sub == SUB_VERIFY && reply.is_ok() {
        if let Some(start) = expect_offset {
            if reply.offset_echo != start {
                return ReplyClass::Discard(format!(
                    "lagged VERIFY reply start {} (want {start})",
                    reply.offset_echo
                ));
            }
        }
    }
    let (want, _req_len) = trailer_want(request);
    if want != reply.raw[3 + len] {
        // v3 long replies (STATUS len 28 / BEGIN len 14 window
        // tail): trailer position moved with the longer reply and
        // the stock caller sum no longer reliably lands there;
        // sub echo + window fields already identify the reply.
        // DATA ack with matching offset is likewise unambiguous.
        let v3_long = matches!(expect_sub, SUB_STATUS | SUB_BEGIN | SUB_VERIFY | SUB_READ) && len >= 14;
        let data_offset_match = expect_sub == SUB_DATA
            && expect_offset.is_some_and(|off| reply.offset_echo == off);
        if !v3_long && !data_offset_match && reply.is_ok() {
            // Trailer mismatch on an otherwise-matching OK reply
            // is most likely a lagged ack whose offset we cannot
            // distinguish (e.g. resend of same offset); discard
            // and keep reading rather than failing the chunk.
            return ReplyClass::Discard(format!(
                "trailer mismatch {:#04x} != {want:#04x}, treating as lagged reply",
                reply.raw[3 + len]
            ));
        }
    }
    ReplyClass::Accept(reply)
}

/// State-loss recovery budget for one upload pass.
///
/// Stock firmware clobbers stub state every ~500-1300 B during a
/// large upload (2026-12-21, 25740 B: ~10 losses in first 8 KiB),
/// so a fixed budget of 16 dies a third of the way through.
/// Budget scales with chunk count, and stall detection fails the
/// upload only when recoveries stop making forward progress.
#[derive(Debug, Clone)]
pub struct RecoveryPolicy {
    budget_left: u32,
    last_loss_offset: Option<u32>,
    stalls: u32,
    pub used: u32,
}

impl RecoveryPolicy {
    /// `min_recoveries` is the --recoveries floor; effective
    /// budget is max(min, chunks/8 + 16) (~1 loss per 384 B at
    /// 48 B chunks, well above the observed ~1 per 800 B).
    pub fn new(chunks: usize, min_recoveries: u32) -> Self {
        let scaled = (chunks as u32 / 8).saturating_add(16);
        RecoveryPolicy {
            budget_left: min_recoveries.max(scaled),
            last_loss_offset: None,
            stalls: 0,
            used: 0,
        }
    }

    pub fn budget_left(&self) -> u32 {
        self.budget_left
    }

    /// A chunk completed; forward progress resets stall count.
    pub fn on_progress(&mut self) {
        self.stalls = 0;
        self.last_loss_offset = None;
    }

    /// Stub state lost at `offset`. Returns true if recovery
    /// (re-BEGIN + resume) may proceed.
    pub fn on_state_lost(&mut self, offset: u32) -> bool {
        if self.budget_left == 0 {
            return false;
        }
        if self.last_loss_offset == Some(offset) {
            self.stalls += 1;
            // Same offset repeatedly with no chunk completing in
            // between: genuinely stuck, not just clobber noise.
            if self.stalls > 10 {
                return false;
            }
        } else {
            self.stalls = 0;
            self.last_loss_offset = Some(offset);
        }
        self.budget_left -= 1;
        self.used += 1;
        true
    }
}

pub fn begin_for_payload(report_len: usize, payload: &[u8]) -> Vec<u8> {
    begin_packet(report_len, payload.len() as u32, crc32(payload))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sum_ok(p: &[u8]) -> bool {
        let len = p[2] as usize;
        p[..3 + len].iter().fold(0u8, |a, &b| a.wrapping_add(b)) == p[3 + len]
    }

    #[test]
    fn packet_framing() {
        let s = status_packet(DEFAULT_REPORT_LEN);
        assert_eq!(s.len(), 64);
        assert_eq!(&s[0..4], &[0x02, 0xF0, 1, SUB_STATUS]);
        assert_eq!(s[4], 0x02u8.wrapping_add(0xF0).wrapping_add(1).wrapping_add(4));
        assert!(sum_ok(&s));
        let b = begin_packet(64, 428, 0x76c0aa0f);
        assert_eq!(&b[0..4], &[0x02, 0xF0, 9, SUB_BEGIN]);
        assert_eq!(&b[4..8], &428u32.to_le_bytes());
        assert!(sum_ok(&b));
        let d = data_packet(64, 48, &[0xAA; 48]);
        assert_eq!(d[2], 53);
        assert!(sum_ok(&d));
        let j = jump_packet(64, 0);
        assert_eq!(&j[0..4], &[0x02, 0xF0, 5, SUB_JUMP]);
        assert!(sum_ok(&j));
    }

    #[test]
    fn chunk_splitting() {
        let payload = vec![7u8; 428];
        let cs = chunks(&payload, DEFAULT_CHUNK);
        assert_eq!(cs.len(), 9);
        assert_eq!(cs[8].0, 384);
        assert_eq!(cs[8].1.len(), 44);
    }

    #[test]
    fn reply_parse() {
        // DATA ack: offset 48, len 48
        let mut raw = vec![0u8; 64];
        raw[0] = 0x02; raw[1] = 0xF0; raw[2] = 8; raw[3] = 0; raw[4] = SUB_DATA;
        raw[5..9].copy_from_slice(&48u32.to_le_bytes());
        raw[9..11].copy_from_slice(&48u16.to_le_bytes());
        let req = data_packet(64, 48, &[0xAA; 48]);
        raw[11] = req[..req[2] as usize]
            .iter()
            .fold(0u8, |a, &b| a.wrapping_add(b));
        let r = Reply::parse(raw, &req).unwrap();
        assert!(r.is_ok());
        assert_eq!(r.sub_echo, SUB_DATA);
        assert_eq!(r.offset_echo, 48);
        // v1 on-device CRC-error reply must be rejected, not parsed as ok
        let mut old = vec![0u8; 1024];
        old[..7].copy_from_slice(&[0x22, 0x00, 0x26, 0xf0, 0x04, 0xf0, 0x00]);
        assert!(Reply::parse(old, &status_packet(64)).is_err());
    }

    #[test]
    fn auto_resize_tiers_and_window() {
        assert_eq!(MAX_PAYLOAD, 50944);
        assert_eq!(tier_base(12288), LOAD_ADDR);
        assert_eq!(tier_base(12289), LOAD_ADDR_LARGE);
        assert_eq!(tier_base(25740), LOAD_ADDR_LARGE);
        assert_eq!(tier_base(38912), LOAD_ADDR_LARGE);
        assert_eq!(tier_base(38913), LOAD_ADDR_XL);
        assert_eq!(tier_base(50944), LOAD_ADDR_XL);
        assert!(25740 <= MAX_PAYLOAD_LARGE);
        // 25 KiB synthetic payload chunking / BEGIN
        let payload = vec![0xA5u8; 25740];
        let cs = chunks(&payload, DEFAULT_CHUNK);
        assert_eq!(cs.iter().map(|(_, c)| c.len()).sum::<usize>(), 25740);
        let b = begin_packet(64, 25740, crc32(&payload));
        assert_eq!(&b[4..8], &25740u32.to_le_bytes());
        // v3 STATUS tail parse
        let req = status_packet(64);
        let mut raw = vec![0u8; 64];
        raw[0] = 0x02; raw[1] = 0xF0; raw[2] = 28; raw[3] = 0; raw[4] = SUB_STATUS;
        raw[18] = 3;
        raw[19..23].copy_from_slice(&LOAD_ADDR_XL.to_le_bytes());
        raw[23..27].copy_from_slice(&(MAX_PAYLOAD as u32).to_le_bytes());
        raw[27..31].copy_from_slice(&STATE_ADDR.to_le_bytes());
        raw[31] = 0x02;
        let r = Reply::parse(raw, &req).unwrap();
        let w = parse_window(&r).unwrap();
        assert_eq!(w.proto_ver, 3);
        assert_eq!(w.max_payload as usize, MAX_PAYLOAD);
        assert_eq!(w.window_base, LOAD_ADDR_XL);
        assert_eq!(w.state_addr, STATE_ADDR);
        // old stub STATUS (len 15) -> no window, 12 KiB fallback
        let mut old = vec![0u8; 64];
        old[0] = 0x02; old[1] = 0xF0; old[2] = 15; old[3] = 0; old[4] = SUB_STATUS;
        old[18] = 0x02;
        let r = Reply::parse(old, &req).unwrap();
        assert!(parse_window(&r).is_none());
    }

    #[test]
    fn status_reply_trailer_quirk() {
        // On-device 2026-12-21: STATUS reply from patched stable.
        // Stub payload len 15: status 0, sub 4, state/total/recv/crc 0.
        // True reply sum8 would be 0x05, but stock caller appends
        // sum8(request[..request_len]) = request[0] = 0x02 at raw[18].
        let req = status_packet(64);
        let mut raw = vec![0u8; 64];
        raw[0] = 0x02; raw[1] = 0xF0; raw[2] = 15; raw[3] = 0; raw[4] = SUB_STATUS;
        raw[18] = 0x02;
        let r = Reply::parse(raw.clone(), &req).unwrap();
        assert!(r.is_ok());
        assert_eq!(r.sub_echo, SUB_STATUS);
        // The v2 expectation (reply sum 0x05) must now be rejected.
        raw[18] = 0x05;
        let err = Reply::parse(raw, &req).unwrap_err();
        assert!(err.contains("trailer mismatch"), "{err}");
        assert!(err.contains("raw"), "{err}");
    }

    #[test]
    fn classify_log_cases() {
        // Final failure in Lio's 25740 B log: stale v3 STATUS reply
        // (len 0x1c, sub 4, window tail, trailer 0x02 at raw[31])
        // read while waiting for BEGIN. Must discard, not error.
        let mut stale_status = vec![0u8; 64];
        stale_status[..24].copy_from_slice(&[
            0x02, 0xf0, 0x1c, 0x00, 0x04, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0x03, 0x00,
            0x60, 0x01, 0x20, 0x00,
        ]);
        stale_status[31] = 0x02;
        let begin_req = begin_packet(64, 25740, 0x1ea6cc92);
        assert!(matches!(
            classify_reply(stale_status.clone(), &begin_req, SUB_BEGIN, None),
            ReplyClass::Discard(_)
        ));
        // Same reply while actually waiting for STATUS: accept,
        // window tail parses.
        match classify_reply(stale_status, &status_packet(64), SUB_STATUS, None) {
            ReplyClass::Accept(r) => {
                let w = parse_window(&r).unwrap();
                assert_eq!(w.proto_ver, 3);
                assert_eq!(w.window_base, LOAD_ADDR_LARGE);
            }
            other => panic!("expected Accept, got {other:?}"),
        }
        // Interleaved unsolicited 0x21 status frame from log.
        let frame21 = vec![
            0x21, 0x00, 0xf7, 0x0f, 0x0b, 0x00, 0xff, 0x00, 0xc0, 0x0a, 0, 0, 0, 0x04, 0x0c,
            0, 0, 0, 0, 0, 0, 0, 0, 0,
        ];
        let data_req = data_packet(64, 7872, &[0x5A; 48]);
        assert!(matches!(
            classify_reply(frame21, &data_req, SUB_DATA, Some(7872)),
            ReplyClass::Discard(_)
        ));
        // Lagged DATA ack from log: offset echo 7872 (0x1ec0) read
        // while waiting for offset 7920, trailer from previous req.
        let mut lagged = vec![0u8; 64];
        lagged[..12].copy_from_slice(&[
            0x02, 0xf0, 0x08, 0x00, 0x02, 0xc0, 0x1e, 0x00, 0x00, 0x30, 0x00, 0xc3,
        ]);
        let req7920 = data_packet(64, 7920, &[0x5A; 48]);
        assert!(matches!(
            classify_reply(lagged, &req7920, SUB_DATA, Some(7920)),
            ReplyClass::Discard(_)
        ));
        // DATA ack, offset matches, trailer wrong: accept
        // (unambiguous), never fail the chunk on trailer alone.
        let mut ack = vec![0u8; 64];
        ack[0] = 0x02; ack[1] = 0xF0; ack[2] = 8; ack[3] = 0; ack[4] = SUB_DATA;
        ack[5..9].copy_from_slice(&7920u32.to_le_bytes());
        ack[11] = 0xEE;
        assert!(matches!(
            classify_reply(ack, &req7920, SUB_DATA, Some(7920)),
            ReplyClass::Accept(_)
        ));
        // State-lost ERR reply surfaces immediately for recovery.
        let mut err = vec![0u8; 64];
        err[..6].copy_from_slice(&[0x02, 0xf0, 0x02, 0xff, 0x02, 0x1f]);
        match classify_reply(err, &req7920, SUB_DATA, Some(7920)) {
            ReplyClass::Accept(r) => assert_eq!(r.status, STATUS_ERR),
            other => panic!("expected Accept(ERR), got {other:?}"),
        }
        // v3 BEGIN long reply with moved trailer: accept.
        let mut begin_ack = vec![0u8; 64];
        begin_ack[0] = 0x02; begin_ack[1] = 0xF0; begin_ack[2] = 14;
        begin_ack[3] = 0; begin_ack[4] = SUB_BEGIN;
        begin_ack[9..13].copy_from_slice(&LOAD_ADDR_LARGE.to_le_bytes());
        begin_ack[17] = 0x02;
        assert!(matches!(
            classify_reply(begin_ack, &begin_req, SUB_BEGIN, None),
            ReplyClass::Accept(_)
        ));
    }

    #[test]
    fn verify_repair_simulation() {
        // 25740 B image; resident copy clobbered by framebuffer
        // redraw (whole 1 KiB blocks + state-region tail) during
        // upload and again, less, during each repair round.
        // Repair loop must converge: verify -> resend bad -> ...
        let payload: Vec<u8> = (0..25740u32).map(|i| (i * 31 + 7) as u8).collect();
        let expected = block_crcs(&payload);
        assert_eq!(expected.len(), 26); // 25 full + 140 B tail
        let mut resident = payload.clone();
        // Round 0 clobber: blocks 3, 11, 12, 25 overwritten.
        for b in [3usize, 11, 12, 25] {
            let s = b * VERIFY_BLOCK;
            let e = (s + VERIFY_BLOCK).min(resident.len());
            resident[s..e].fill(0xEE);
        }
        let mut rounds = 0;
        loop {
            rounds += 1;
            assert!(rounds <= 10, "repair did not converge");
            // VERIFY in batches of VERIFY_MAX_BLOCKS, parse replies
            // through the real packet/reply framing.
            let mut resident_crcs = Vec::new();
            let mut start = 0usize;
            while start < expected.len() {
                let count = VERIFY_MAX_BLOCKS.min(expected.len() - start);
                let req = verify_packet(64, start as u32, count as u8);
                assert!(sum_ok(&req));
                let mut raw = vec![0u8; 64];
                raw[0] = 0x02; raw[1] = 0xF0;
                raw[2] = (7 + 4 * count) as u8;
                raw[3] = 0; raw[4] = SUB_VERIFY;
                raw[5..9].copy_from_slice(&(start as u32).to_le_bytes());
                raw[9] = count as u8;
                for i in 0..count {
                    let s = (start + i) * VERIFY_BLOCK;
                    let e = (s + VERIFY_BLOCK).min(resident.len());
                    let c = crc32(&resident[s..e]);
                    raw[10 + 4 * i..14 + 4 * i].copy_from_slice(&c.to_le_bytes());
                }
                match classify_reply(raw, &req, SUB_VERIFY, Some(start as u32)) {
                    ReplyClass::Accept(r) => {
                        let (st, crcs) = parse_verify(&r).unwrap();
                        assert_eq!(st as usize, start);
                        resident_crcs.extend(crcs);
                    }
                    other => panic!("verify classify: {other:?}"),
                }
                start += count;
            }
            let bad = bad_blocks(&expected, &resident_crcs);
            if bad.is_empty() {
                break;
            }
            // Re-send bad blocks (DATA repair), then a smaller
            // redraw clobbers one already-good block in round 1.
            for b in &bad {
                let s = b * VERIFY_BLOCK;
                let e = (s + VERIFY_BLOCK).min(resident.len());
                resident[s..e].copy_from_slice(&payload[s..e]);
            }
            if rounds == 1 {
                resident[20 * VERIFY_BLOCK..21 * VERIFY_BLOCK].fill(0x11);
            }
        }
        assert_eq!(resident, payload);
        assert_eq!(crc32(&resident), crc32(&payload));
        assert!(rounds >= 3, "expected multi-round repair, got {rounds}");
        // Lagged VERIFY reply discarded, ERR surfaces.
        let req = verify_packet(64, 12, 12);
        let mut lagged = vec![0u8; 64];
        lagged[0] = 0x02; lagged[1] = 0xF0; lagged[2] = 55;
        lagged[3] = 0; lagged[4] = SUB_VERIFY;
        assert!(matches!(
            classify_reply(lagged, &req, SUB_VERIFY, Some(12)),
            ReplyClass::Discard(_)
        ));
    }

    #[test]
    fn large_upload_clobber_simulation() {
        // Simulate 25740 B upload, stub state clobbered every
        // ~800 B, interleaved 0x21 frames + lagged acks in queue.
        let payload = vec![0xA5u8; 25740];
        let cs = chunks(&payload, DEFAULT_CHUNK);
        assert_eq!(cs.len(), 537);
        let mut policy = RecoveryPolicy::new(cs.len(), 16);
        assert!(policy.budget_left() > 16, "budget must scale");
        let mut sent = 0usize;
        let mut next_clobber = 800usize;
        let mut queue: Vec<Vec<u8>> = Vec::new();
        for (off, data) in &cs {
            // Device queue for this chunk: maybe a 0x21 frame and
            // a lagged ack first, then the real ack (or ERR).
            if *off > 0 && off % 2112 == 0 {
                queue.push(vec![0x21, 0x00, 0xf7, 0x0f]);
            }
            let req = data_packet(64, *off, data);
            let clobbered = sent >= next_clobber;
            if clobbered {
                next_clobber += 800;
                assert!(
                    policy.on_state_lost(*off),
                    "recovery refused at offset {off} after {} used",
                    policy.used
                );
                // re-BEGIN + resume same chunk: now acked below
            }
            let mut ack = vec![0u8; 64];
            ack[0] = 0x02; ack[1] = 0xF0; ack[2] = 8; ack[3] = 0; ack[4] = SUB_DATA;
            ack[5..9].copy_from_slice(&off.to_le_bytes());
            ack[11] = trailer_want(&req).0;
            queue.push(ack);
            // Drain queue through classifier like transact_stub.
            let mut accepted = false;
            for raw in queue.drain(..) {
                match classify_reply(raw, &req, SUB_DATA, Some(*off)) {
                    ReplyClass::Accept(r) => {
                        assert_eq!(r.offset_echo, *off);
                        accepted = true;
                    }
                    ReplyClass::Discard(_) => {}
                    ReplyClass::Reject(e) => panic!("reject at {off}: {e}"),
                }
            }
            assert!(accepted, "chunk at {off} never acked");
            sent += data.len();
            policy.on_progress();
        }
        assert_eq!(sent, 25740);
        assert!(policy.used >= 30, "expected ~32 clobbers, got {}", policy.used);
        // Stall detection: same offset, no progress, eventually refuses.
        let mut p2 = RecoveryPolicy::new(537, 16);
        let mut allowed = 0;
        while p2.on_state_lost(4096) {
            allowed += 1;
            assert!(allowed < 100);
        }
        assert!(allowed <= 11, "stall cap, got {allowed}");
        // Small payload keeps at least the --recoveries floor.
        assert!(RecoveryPolicy::new(9, 16).budget_left() >= 16);
    }
}
