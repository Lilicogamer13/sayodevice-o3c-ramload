//! sayo-ramload — load a payload into O3C SRAM via the RAM-loader stub
//! (report 0x02, cmd 0xF0, stock sum8 framing) and jump to it. See README.md / stub.rs.
//!
//! Sequence: STATUS → BEGIN(total, crc32) → DATA chunks (ACK + retry)
//! → JUMP(entry). The device disconnects on JUMP; a missing JUMP reply
//! is expected and not an error.

use std::path::PathBuf;
use std::process::ExitCode;
use std::time::Duration;

use sayo_host_tools::crc32::crc32;
use sayo_host_tools::hidraw::{self, Hidraw, Want};
use sayo_host_tools::firmware;
use sayo_host_tools::stub;
use sayo_host_tools::{hex_summary, parse_u32};

const HELP: &str = "\
sayo-ramload — load a payload into O3C v2 SRAM via the RAM-loader stub

USAGE:
    sayo-ramload <payload.bin> [OPTIONS]
    sayo-ramload --firmware <modified.bin> [--dry-run] [--allow-partial]

ARGS:
    <payload.bin>        Raw payload tiers: <=12288 B @0x2001C000,
                         12289..38912 B @0x20016000,
                         38913..50944 B @0x20013800 (v7 XL, both
                         framebuffers reclaimed); v6+ screen gate

OPTIONS:
    --entry <N>          Entry offset within the payload (default 0; dec or 0x…)
    --device <PATH>      hidraw node (default: auto-discover 8089:0009/0005,
                         report 0x02 interface)
    --dry-run            Print the packets that would be sent; open no device
    --chunk <N>          DATA chunk size in bytes (default 48, max 55)
    --report-len <N>     hidraw write length (default 64 incl. ID;
                         stock report-0x02 framing)
    --timeout-ms <N>     Reply timeout per packet (default 2000)
    --retries <N>        Attempts per DATA chunk (default 3)
    --recoveries <N>     Minimum state-loss recoveries: on DATA status
                         0xff, re-BEGIN and resume the same chunk
                         (default 16; budget auto-scales with payload
                         size, stall detection stops no-progress loops)
    --max-size <N>       Payload size cap (default 50944 auto-resize window;
                         negotiated down to 12288 on old stub)
    --no-jump            Upload and verify only; do not send JUMP
    --firmware <FILE>    Modified-stock image (encrypted CDN or decrypted):
                         diff vs stock stable 1.4.12, generate RAM
                         temp-patch payload, boot it. NEVER flashes.
    --stock <FILE>       Stock stable image for --firmware diff
                         (default: built/app_O3C_stable_1.4.12.bin search)
    --allow-partial      Boot even if code diffs cannot be RAM-patched
                         (they are reported and NOT applied)
    --out-payload <FILE> With --firmware: also write generated payload
    -h, --help           This help

EXAMPLES:
    sayo-ramload payload.bin --dry-run
    sayo-ramload payload.bin --entry 0
    sayo-ramload payload.bin --device /dev/hidraw3
";

struct Args {
    file: PathBuf,
    entry: u32,
    device: Option<PathBuf>,
    dry_run: bool,
    chunk: usize,
    report_len: usize,
    timeout: Duration,
    retries: u32,
    recoveries: u32,
    max_size: usize,
    no_jump: bool,
    firmware: Option<PathBuf>,
    stock: Option<PathBuf>,
    allow_partial: bool,
    out_payload: Option<PathBuf>,
}

fn parse_args() -> Result<Args, String> {
    let mut a = Args {
        file: PathBuf::new(),
        entry: 0,
        device: None,
        dry_run: false,
        chunk: stub::DEFAULT_CHUNK,
        report_len: stub::DEFAULT_REPORT_LEN,
        timeout: Duration::from_millis(2000),
        retries: 3,
        recoveries: 16,
        max_size: stub::MAX_PAYLOAD,
        no_jump: false,
        firmware: None,
        stock: None,
        allow_partial: false,
        out_payload: None,
    };
    let mut have_file = false;
    let mut it = std::env::args().skip(1);
    while let Some(arg) = it.next() {
        let mut value = |name: &str| {
            it.next()
                .ok_or_else(|| format!("{name} needs a value\n\n{HELP}"))
        };
        match arg.as_str() {
            "-h" | "--help" => {
                print!("{HELP}");
                std::process::exit(0);
            }
            "--entry" => a.entry = parse_u32(&value("--entry")?)?,
            "--device" => a.device = Some(PathBuf::from(value("--device")?)),
            "--dry-run" => a.dry_run = true,
            "--chunk" => a.chunk = parse_u32(&value("--chunk")?)? as usize,
            "--report-len" => a.report_len = parse_u32(&value("--report-len")?)? as usize,
            "--timeout-ms" => {
                a.timeout = Duration::from_millis(parse_u32(&value("--timeout-ms")?)? as u64)
            }
            "--retries" => a.retries = parse_u32(&value("--retries")?)?,
            "--recoveries" => a.recoveries = parse_u32(&value("--recoveries")?)?,
            "--max-size" => a.max_size = parse_u32(&value("--max-size")?)? as usize,
            "--no-jump" => a.no_jump = true,
            "--firmware" => a.firmware = Some(PathBuf::from(value("--firmware")?)),
            "--stock" => a.stock = Some(PathBuf::from(value("--stock")?)),
            "--allow-partial" => a.allow_partial = true,
            "--out-payload" => a.out_payload = Some(PathBuf::from(value("--out-payload")?)),
            s if s.starts_with('-') => return Err(format!("unknown option {s}\n\n{HELP}")),
            s => {
                if have_file {
                    return Err(format!("unexpected extra argument {s}\n\n{HELP}"));
                }
                a.file = PathBuf::from(s);
                have_file = true;
            }
        }
    }
    if !have_file && a.firmware.is_none() {
        return Err(format!("missing payload file\n\n{HELP}"));
    }
    if have_file && a.firmware.is_some() {
        return Err("give either payload.bin or --firmware, not both".into());
    }
    if a.chunk == 0 || 9 + a.chunk > a.report_len {
        return Err(format!(
            "--chunk {} does not fit in --report-len {} (8-byte header + sum8)",
            a.chunk, a.report_len
        ));
    }
    if a.retries == 0 {
        return Err("--retries must be at least 1".into());
    }
    Ok(a)
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("sayo-ramload: error: {e}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> Result<(), String> {
    let args = parse_args()?;
    let payload = if let Some(fw) = &args.firmware {
        firmware_payload(fw, &args)?
    } else {
        std::fs::read(&args.file)
            .map_err(|e| format!("cannot read {}: {e}", args.file.display()))?
    };
    if payload.is_empty() {
        return Err(format!("{} is empty", args.file.display()));
    }
    if payload.len() > args.max_size {
        return Err(format!(
            "payload is {} bytes, over the {}-byte auto-resize SRAM window \
             (XL tier 0x20013800..0x2001FF00, state in top 256 B); \
             over that needs a bootstrap/second-stage loader",
            payload.len(),
            args.max_size
        ));
    }
    if args.entry as usize >= payload.len() {
        return Err(format!(
            "--entry {:#x} is outside the {}-byte payload",
            args.entry,
            payload.len()
        ));
    }
    let crc = crc32(&payload);
    let chunks = stub::chunks(&payload, args.chunk);
    println!(
        "{}: {} bytes, crc32 {crc:#010x}, {} DATA chunk(s) of <= {} B, entry {:#x} \
         (jump to {:#010x})",
        args.firmware.as_ref().unwrap_or(&args.file).display(),
        payload.len(),
        chunks.len(),
        args.chunk,
        args.entry,
        stub::tier_base(payload.len()) + args.entry
    );

    let status_pkt = stub::status_packet(args.report_len);
    let begin_pkt = stub::begin_packet(args.report_len, payload.len() as u32, crc);
    let jump_pkt = stub::jump_packet(args.report_len, args.entry);

    if args.dry_run {
        println!("dry-run: no device opened. Packets ({} B each):", args.report_len);
        println!("  STATUS  {}", hex_summary(&status_pkt, 16));
        println!("  BEGIN   {}", hex_summary(&begin_pkt, 16));
        for (off, data) in &chunks {
            let p = stub::data_packet(args.report_len, *off, data);
            println!(
                "  DATA    offset {off:>6} len {:>4}  {}",
                data.len(),
                hex_summary(&p, 21)
            );
        }
        if args.no_jump {
            println!("  JUMP    (skipped, --no-jump)");
        } else {
            println!("  JUMP    {}", hex_summary(&jump_pkt, 16));
        }
        return Ok(());
    }

    let path = match &args.device {
        Some(p) => p.clone(),
        None => {
            let c = hidraw::pick(Want::Stub)?;
            println!(
                "device: {} ({:04x}:{:04x} {:?})",
                c.path.display(),
                c.vid,
                c.pid,
                c.name
            );
            c.path
        }
    };
    let mut dev = Hidraw::open(&path)?;
    dev.drain();

    // STATUS first: proves the stub is alive before we commit to BEGIN.
    let reply = transact_stub(&mut dev, &status_pkt, &args, stub::SUB_STATUS)
        .map_err(|e| format!("STATUS: {e} (is the stub firmware running?)"))?;
    println!(
        "STATUS reply: status {:#04x}, raw {}",
        reply.status,
        hex_summary(&reply.raw, 16)
    );
    if !reply.is_ok() {
        return Err(format!(
            "STATUS returned error status {:#04x}; not starting upload",
            reply.status
        ));
    }
    let mut proto_ver = 0u8;
    match stub::parse_window(&reply) {
        Some(w) => {
            proto_ver = w.proto_ver;
            println!(
                "stub window v{}: base {:#010x}, max {} bytes, state {:#010x}; \
                 payload tier base {:#010x}",
                w.proto_ver, w.window_base, w.max_payload, w.state_addr,
                stub::tier_base(payload.len())
            );
            if payload.len() > stub::MAX_PAYLOAD_SMALL && w.proto_ver < 6 {
                return Err(format!(
                    "stub proto v{} has no screen-redraw gate (v6+); large payload                      would be clobbered by framebuffer redraw (flat VERIFY trend).                      Flash current patched_stable_1.4.12.bin (v8), replug, retry;                      check the 'stub window vN' line above after flashing",
                    w.proto_ver));
            }
            if payload.len() > w.max_payload as usize {
                return Err(format!(
                    "payload {} bytes over stub-reported window max {} bytes{}",
                    payload.len(), w.max_payload,
                    if payload.len() > stub::MAX_PAYLOAD_LARGE && w.proto_ver < 7 {
                        "; XL tier (>38912 B @0x20013800) needs v7 patched firmware"
                    } else { "" }
                ));
            }
        }
        None => {
            println!("old stub (no window report): 12288-byte cap at 0x2001C000");
            if payload.len() > stub::MAX_PAYLOAD_OLD {
                return Err(format!(
                    "payload {} bytes over old stub 12288-byte window; \
                     flash patched_stable_1.4.12.bin with v3 auto-resize stub first",
                    payload.len()
                ));
            }
        }
    }

    // Outer passes: a JUMP reply of 0xff means CRC mismatch, i.e. the
    // resident payload bytes were clobbered after upload (stock tasks
    // share this RAM). Re-upload from scratch in that case.
    for pass in 1..=3u32 {
        begin(&mut dev, &begin_pkt, &args, payload.len(), crc)?;
        println!("BEGIN ok{}", if pass > 1 { " (re-upload pass)" } else { "" });

        upload_chunks(&mut dev, &args, &chunks, &begin_pkt, payload.len(), crc)?;
        println!("\nDATA complete");
        if proto_ver >= 4 {
            if let Err(e) = verify_repair(&mut dev, &args, &payload, &begin_pkt, crc, proto_ver) {
            if proto_ver >= 8 {
                let pkt = stub::abort_packet(args.report_len);
                let _ = transact_stub(&mut dev, &pkt, &args, stub::SUB_ABORT);
                eprintln!("ABORT sent: redraw gate open, screen resumes");
            }
            return Err(e);
        }
        }

        if args.no_jump {
            println!("--no-jump: payload resident in SRAM, stub still in control");
            return Ok(());
        }

        // JUMP: stub ACKs, then disconnects USB and branches. A timeout or
        // disconnect here is the expected success shape.
        dev.drain();
        dev.write_report(&jump_pkt)?;
        // Drain interleaved 0x21/stale reports while waiting for
        // the JUMP ack; timeout/disconnect is expected success.
        let jump_reply = {
            let deadline = std::time::Instant::now() + Duration::from_millis(500);
            let mut result = Err("no reply".to_string());
            while std::time::Instant::now() < deadline {
                match dev.read_report(
                    args.report_len,
                    deadline - std::time::Instant::now(),
                ) {
                    Ok(raw) => match stub::classify_reply(
                        raw,
                        &jump_pkt,
                        stub::SUB_JUMP,
                        None,
                    ) {
                        stub::ReplyClass::Accept(r) => {
                            result = Ok(r);
                            break;
                        }
                        stub::ReplyClass::Discard(_) => continue,
                        stub::ReplyClass::Reject(e) => {
                            result = Err(e);
                            break;
                        }
                    },
                    Err(e) => {
                        result = Err(e);
                        break;
                    }
                }
            }
            result
        };
        match jump_reply {
            Ok(r) => {
                if r.is_ok() && r.sub_echo == stub::SUB_JUMP {
                    println!("JUMP acked; payload should be running (device will disconnect)");
                    return Ok(());
                }
                if pass < 3 {
                    eprintln!(
                        "JUMP rejected (status {:#04x}, sub echo {:#04x}) — CRC mismatch;                          re-uploading (pass {}/3)",
                        r.status,
                        r.sub_echo,
                        pass + 1
                    );
                    continue;
                }
                return Err(format!(
                    "JUMP rejected (status {:#04x}) after {pass} upload pass(es) —                      CRC mismatch or bad entry?",
                    r.status
                ));
            }
            Err(e) => {
                println!("JUMP sent, no reply ({e}) — expected if the payload took over USB");
                return Ok(());
            }
        }
    }
    unreachable!()
}

/// Drain stale reports, send one stub packet, then keep reading
/// until our reply arrives: interleaved 0x21 status frames, stale
/// replies to earlier requests, and lagged DATA acks are discarded
/// (see stub::classify_reply; 25740 B upload log 2026-12-21).
fn transact_stub(
    dev: &mut Hidraw,
    pkt: &[u8],
    args: &Args,
    expect_sub: u8,
) -> Result<stub::Reply, String> {
    transact_stub_off(dev, pkt, args, expect_sub, None)
}

fn transact_stub_off(
    dev: &mut Hidraw,
    pkt: &[u8],
    args: &Args,
    expect_sub: u8,
    expect_offset: Option<u32>,
) -> Result<stub::Reply, String> {
    dev.drain();
    dev.write_report(pkt)?;
    let deadline = std::time::Instant::now() + args.timeout;
    let mut discarded: Vec<String> = Vec::new();
    loop {
        let now = std::time::Instant::now();
        if now >= deadline {
            return Err(format!(
                "timed out after {} ms waiting for stub reply sub {:#04x} \
                 (discarded {} interleaved/stale report(s): {})",
                args.timeout.as_millis(),
                expect_sub,
                discarded.len(),
                discarded.join(", ")
            ));
        }
        // Cap reads so a flood of 0x21 frames cannot spin forever;
        // deadline above is the real bound.
        if discarded.len() > 512 {
            return Err(format!(
                "over 512 interleaved/stale reports waiting for sub {:#04x}",
                expect_sub
            ));
        }
        let raw = dev.read_report(args.report_len, deadline - now)?;
        match stub::classify_reply(raw, pkt, expect_sub, expect_offset) {
            stub::ReplyClass::Accept(r) => return Ok(r),
            stub::ReplyClass::Discard(why) => discarded.push(why),
            stub::ReplyClass::Reject(e) => return Err(e),
        }
    }
}

/// v8 READ diagnostics: payload head vs expected, stock flags
/// word / fb ptr / screen-enable byte. Distinguishes DATA-not-
/// landing (head = framebuffer/zeros) from gate bypass
/// (flags bit1 set again) from wrong-base VERIFY.
fn diag_readback(dev: &mut Hidraw, args: &Args, payload: &[u8]) {
    let base = stub::tier_base(payload.len());
    let mut read = |addr: u32, n: u8| -> Option<Vec<u8>> {
        let pkt = stub::read_packet(args.report_len, addr, n);
        let r = transact_stub_off(dev, &pkt, args, stub::SUB_READ, Some(addr)).ok()?;
        if !r.is_ok() { return None; }
        stub::parse_read(&r).map(|(_, d)| d)
    };
    if let Some(head) = read(base, 48) {
        let want = &payload[..48.min(payload.len())];
        eprintln!("  READ payload@{base:#010x} resident {:02x?}", &head[..16.min(head.len())]);
        eprintln!("  READ payload expected          {:02x?}", &want[..16.min(want.len())]);
        eprintln!("  READ head match: {}", head[..want.len()] == *want);
    } else {
        eprintln!("  READ payload head failed (stub < v8?)");
    }
    if let Some(f) = read(0x2000_0894, 4) {
        eprintln!("  READ flags@0x20000894 = {:#010x} (bit1 screen gate, want clear)",
                  u32::from_le_bytes(f[..4].try_into().unwrap()));
    }
    if let Some(f) = read(0x2000_0810, 4) {
        eprintln!("  READ fb_ptr@0x20000810 = {:#010x}",
                  u32::from_le_bytes(f[..4].try_into().unwrap()));
    }
    if let Some(f) = read(0x2000_3F37, 1) {
        eprintln!("  READ config screen-enable@0x20003f37 = {:#04x} (want 0)", f[0]);
    }
}

/// Protocol v4 VERIFY/repair: resident payload overlaps stock
/// screen framebuffers (0x20013800/0x20019C00), so redraw can
/// clobber bytes during a long upload (25740 B CRC mismatch,
/// 2026-12-21). Compare per-1KiB-block CRC32s, re-send only bad
/// blocks, iterate until the resident image matches exactly.
fn verify_repair(
    dev: &mut Hidraw,
    args: &Args,
    payload: &[u8],
    begin_pkt: &[u8],
    crc: u32,
    proto_ver: u8,
) -> Result<(), String> {
    let expected = stub::block_crcs(payload);
    let mut trend: Vec<usize> = Vec::new();
    for round in 1..=20u32 {
        let mut resident: Vec<u32> = Vec::new();
        let mut state_lost = false;
        let mut start = 0usize;
        while start < expected.len() {
            let count = stub::VERIFY_MAX_BLOCKS.min(expected.len() - start);
            let pkt = stub::verify_packet(args.report_len, start as u32, count as u8);
            let reply = transact_stub_off(
                dev, &pkt, args, stub::SUB_VERIFY, Some(start as u32))?;
            if !reply.is_ok() {
                eprintln!("VERIFY round {round}: stub state lost; re-BEGIN");
                begin(dev, begin_pkt, args, payload.len(), crc)?;
                state_lost = true;
                break;
            }
            let (st, crcs) = stub::parse_verify(&reply)
                .ok_or("malformed VERIFY reply")?;
            if st as usize != start || crcs.len() != count {
                return Err(format!(
                    "VERIFY reply start/count {st}/{} (want {start}/{count})",
                    crcs.len()));
            }
            resident.extend(crcs);
            start += count;
        }
        if state_lost {
            continue;
        }
        let bad = stub::bad_blocks(&expected, &resident);
        trend.push(bad.len());
        if bad.is_empty() {
            println!(
                "VERIFY ok: all {} block(s) match (round {round}, \
                 clobbered trend {trend:?}); resident CRC verified",
                expected.len());
            return Ok(());
        }
        eprintln!(
            "VERIFY round {round}: {}/{} block(s) clobbered {bad:?} \
             (trend {trend:?}); re-sending",
            bad.len(), expected.len());
        if round == 1 {
            eprintln!("  block0 crc expected {:#010x} resident {:#010x}",
                      expected[0], resident[0]);
            if proto_ver >= 8 {
                diag_readback(dev, args, payload);
            }
        }
        // Flat ~all-blocks trend = systematic (old stub running,
        // gate bypassed, or DATA not landing), not redraw slices:
        // abort early with diagnostics instead of 20 futile rounds.
        if trend.len() >= 3 && trend.iter().all(|&b| b * 10 >= expected.len() * 9) {
            if proto_ver >= 8 { diag_readback(dev, args, payload); }
            return Err(format!(
                "VERIFY/repair not converging: clobbered trend {trend:?} of {} blocks \
                 (stub proto v{proto_ver}); systematic clobber, not redraw slices. \
                 If stub window line was not v8, flashed firmware is not running: \
                 reflash patched_stable_1.4.12.bin, replug, retry",
                expected.len()));
        }
        // Merge contiguous bad blocks into runs before chunking:
        // fewer, larger DATA sequences, no per-block restarts.
        fn flush_run<'a>(
            repair: &mut Vec<(u32, &'a [u8])>,
            payload: &'a [u8],
            chunk: usize,
            s_blk: usize,
            e_blk: usize,
        ) {
            let s = s_blk * stub::VERIFY_BLOCK;
            let e = (e_blk * stub::VERIFY_BLOCK).min(payload.len());
            repair.extend(stub::chunks(&payload[s..e], chunk)
                .into_iter()
                .map(|(off, d)| (s as u32 + off, d)));
        }
        let mut repair: Vec<(u32, &[u8])> = Vec::new();
        let mut run_start = bad[0];
        let mut run_end = bad[0] + 1;
        for &b in &bad[1..] {
            if b == run_end {
                run_end += 1;
            } else {
                flush_run(&mut repair, payload, args.chunk, run_start, run_end);
                run_start = b;
                run_end = b + 1;
            }
        }
        flush_run(&mut repair, payload, args.chunk, run_start, run_end);
        upload_chunks(dev, args, &repair, begin_pkt, payload.len(), crc)?;
        println!();
    }
    Err(format!(
        "VERIFY/repair did not converge in 20 rounds; clobbered-block \
         trend {trend:?} (stub proto v{proto_ver}; v8 gates redraw at BEGIN. \
         If stub window line was not v8, flashed firmware is not running: \
         reflash patched_stable_1.4.12.bin, replug, retry)"))
}

fn begin(
    dev: &mut Hidraw,
    begin_pkt: &[u8],
    args: &Args,
    total: usize,
    crc: u32,
) -> Result<(), String> {
    // BEGIN is idempotent (same total/crc, resets received
    // high-water, payload RAM untouched), so retry on timeout:
    // v4 stub quiesced before replying and BEGIN timed out at
    // 1999 ms on device (2026-12-21); a lost/late reply must not
    // abort the upload. transact_stub drains stale reports
    // before each attempt, so a late BEGIN ack is discarded by
    // classify_reply if it arrives during a later transaction.
    let mut reply = None;
    let mut last_err = String::new();
    for attempt in 1..=args.retries {
        match transact_stub(dev, begin_pkt, args, stub::SUB_BEGIN) {
            Ok(r) => {
                reply = Some(r);
                break;
            }
            Err(e) => {
                last_err = e;
                if attempt < args.retries {
                    eprintln!(
                        "BEGIN attempt {attempt}/{} failed ({last_err}), retrying (BEGIN is idempotent)",
                        args.retries
                    );
                }
            }
        }
    }
    let reply = reply.ok_or_else(|| {
        format!(
            "BEGIN timed out after {} attempt(s): {last_err} \
             (old stub quiesce bug? flash v8 patched firmware; replug if wedged)",
            args.retries
        )
    })?;
    if !reply.is_ok() {
        return Err(format!(
            "BEGIN rejected (status {:#04x}): payload {total} B / crc {crc:#010x}",
            reply.status
        ));
    }
    // v3 BEGIN reply tail: selected base + window max.
    if reply.raw.len() >= 17 && reply.raw[2] >= 14 {
        let base = u32::from_le_bytes(reply.raw[9..13].try_into().unwrap());
        let want = stub::tier_base(total);
        if base != want {
            return Err(format!(
                "BEGIN selected base {base:#010x}, expected tier {want:#010x}"
            ));
        }
        println!("BEGIN window: base {base:#010x}");
    }
    Ok(())
}

/// Best-effort STATUS snapshot for diagnostics after a DATA failure:
/// (state, total, received). Stub STATUS payload: [status][sub]
/// [state u8][total u32le][received u32le][crc u32le] at raw[3..].
fn status_snapshot(dev: &mut Hidraw, args: &Args) -> Option<(u8, u32, u32)> {
    let pkt = stub::status_packet(args.report_len);
    let r = transact_stub(dev, &pkt, args, stub::SUB_STATUS).ok()?;
    if r.raw.len() < 14 || r.raw[2] < 11 {
        return None;
    }
    Some((
        r.raw[5],
        u32::from_le_bytes(r.raw[6..10].try_into().ok()?),
        u32::from_le_bytes(r.raw[10..14].try_into().ok()?),
    ))
}

fn upload_chunks(
    dev: &mut Hidraw,
    args: &Args,
    chunks: &[(u32, &[u8])],
    begin_pkt: &[u8],
    total: usize,
    crc: u32,
) -> Result<(), String> {
    // Budget scales with payload size + stall detection: stock
    // clobbers stub state every ~800 B on large uploads, fixed 16
    // died at 8112/25740 B (2026-12-21).
    let mut policy = stub::RecoveryPolicy::new(chunks.len(), args.recoveries);
    let mut last_milestone = usize::MAX;
    for (i, (off, data)) in chunks.iter().enumerate() {
        let pkt = stub::data_packet(args.report_len, *off, data);
        let mut last_err = String::new();
        let mut done = false;
        let mut attempt = 0u32;
        // DATA 0xff from the stub means its state check failed
        // (magic/state/total) — on-device 2026-12-21 this happened at
        // offset 576 of an 804 B payload after 12 clean chunks, while a
        // 428 B payload uploaded fine. The stub bounds logic is exact
        // for offset 576/804, so the resident state was lost/clobbered
        // mid-upload (stock firmware shares this RAM). BEGIN does not
        // clear payload RAM, and JUMP CRC32-verifies the whole image,
        // so re-BEGIN + resume the same chunk is safe: earlier bytes
        // stay resident, and any clobbered byte fails CRC at JUMP,
        // which triggers a full re-upload pass.
        while attempt < args.retries {
            attempt += 1;
            match transact_stub_off(dev, &pkt, args, stub::SUB_DATA, Some(*off)) {
                Ok(r) if r.is_ok() && (r.offset_echo == *off || r.offset_echo == 0) => {
                    done = true;
                    break;
                }
                Ok(r) => {
                    last_err = format!(
                        "status {:#04x}, offset echo {} (want {off}), raw {}",
                        r.status,
                        r.offset_echo,
                        hex_summary(&r.raw, 16)
                    );
                    if r.status == stub::STATUS_ERR && policy.on_state_lost(*off) {
                        let snap = status_snapshot(dev, args);
                        eprintln!(
                            "\n  DATA offset {off}: stub state lost ({last_err});                              STATUS snapshot {snap:?}; re-BEGIN and resuming                              (recovery #{}, {} left)",
                            policy.used,
                            policy.budget_left()
                        );
                        begin(dev, begin_pkt, args, total, crc)?;
                        attempt = 0; // fresh retry budget for this chunk
                        continue;
                    }
                }
                Err(e) => last_err = e,
            }
            if attempt < args.retries {
                eprintln!(
                    "  DATA offset {off}: attempt {attempt}/{} failed ({last_err}), retrying",
                    args.retries
                );
            }
        }
        if !done {
            return Err(format!(
                "DATA offset {off} failed after {} attempt(s): {last_err}",
                args.retries
            ));
        }
        policy.on_progress();
        let sent = off + data.len() as u32;
        // Quiet progress: live \r line only on a tty; piped/logged
        // output gets one line per 10% milestone instead of a
        // line per chunk (537-line logs, 2026-12-21).
        use std::io::{IsTerminal, Write};
        let pct = sent as usize * 100 / total.max(1);
        if std::io::stdout().is_terminal() {
            print!(
                "\r  uploaded {sent}/{total} bytes ({pct}%, chunk {}/{})",
                i + 1,
                chunks.len()
            );
            let _ = std::io::stdout().flush();
        } else if pct / 10 != last_milestone {
            last_milestone = pct / 10;
            println!(
                "  uploaded {sent}/{total} bytes ({pct}%, chunk {}/{})",
                i + 1,
                chunks.len()
            );
        }
    }
    Ok(())
}


fn find_stock(args: &Args) -> Result<PathBuf, String> {
    if let Some(p) = &args.stock { return Ok(p.clone()); }
    let mut candidates = vec![
        PathBuf::from("built/app_O3C_stable_1.4.12.bin"),
        PathBuf::from("app_O3C_stable_1.4.12.bin"),
    ];
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            candidates.push(dir.join("app_O3C_stable_1.4.12.bin"));
            candidates.push(dir.join("../built/app_O3C_stable_1.4.12.bin"));
        }
    }
    if let Ok(home) = std::env::var("HOME") {
        candidates.push(PathBuf::from(home)
            .join("coding/sayodevice-ramload/built/app_O3C_stable_1.4.12.bin"));
    }
    candidates.into_iter().find(|p| p.exists()).ok_or_else(||
        "stock stable image not found; pass --stock <app_O3C_stable_1.4.12.bin>".into())
}

fn firmware_payload(fw: &PathBuf, args: &Args) -> Result<Vec<u8>, String> {
    let stock_path = find_stock(args)?;
    let stock_raw = std::fs::read(&stock_path)
        .map_err(|e| format!("cannot read stock {}: {e}", stock_path.display()))?;
    let modified_raw = std::fs::read(fw)
        .map_err(|e| format!("cannot read {}: {e}", fw.display()))?;
    let stock = firmware::to_decrypted(&stock_raw)
        .map_err(|e| format!("stock image: {e}"))?;
    let modified = firmware::to_decrypted(&modified_raw)
        .map_err(|e| format!("modified image: {e}"))?;
    println!("firmware diff vs stock {} (RAM temp patches only, never flashes)",
        stock_path.display());
    let d = firmware::diff(&stock, &modified)?;
    print!("{}", d.report());
    if d.payload.len() > args.max_size {
        return Err(format!(
            "generated payload {} bytes over {}-byte cap; diff too large for RAM temp patch",
            d.payload.len(), args.max_size));
    }
    if d.blocking() > 0 && !args.allow_partial {
        return Err(format!(
            "{} changed byte(s) are flash-code/vector diffs that RAM patching cannot apply; \
             refusing to boot a partial firmware (use --allow-partial to boot RAM diffs only)",
            d.blocking()));
    }
    if d.blocking() > 0 {
        eprintln!("warning: --allow-partial: {} code byte(s) NOT applied", d.blocking());
    }
    if let Some(out) = &args.out_payload {
        std::fs::write(out, &d.payload)
            .map_err(|e| format!("cannot write {}: {e}", out.display()))?;
        println!("generated payload written to {}", out.display());
    }
    Ok(d.payload)
}
