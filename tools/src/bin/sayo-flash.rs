//! sayo-flash — flash a whole firmware image through the stock
//! bootloader HID protocol (report 0x02). See README.md / boot.rs for
//! framing evidence and the assumptions still needing confirmation.
//!
//! SAFETY: dry-run is the DEFAULT. Nothing is written to any device
//! unless `--yes-write` is given explicitly. Even then, put the pad in
//! bootloader mode first (knob → Device → Factory recovery → Jump to
//! bootloader) and keep a stock image + recovery path handy.
//!
//! Sequence: GET_BOOT_VERSION → CHECK_FW → ERASE_FLASH →
//! WRITE_DATA (32-byte chunks) → VERIFY → EXECUTE_APP.

use std::path::PathBuf;
use std::process::ExitCode;
use std::time::Duration;

use sayo_host_tools::boot;
use sayo_host_tools::hidraw::{self, Hidraw, Want};
use sayo_host_tools::{hex_summary, parse_u32};

const HELP: &str = "\
sayo-flash — flash firmware via the SayoDevice bootloader (report 0x02)

USAGE:
    sayo-flash <firmware.bin> [OPTIONS]

ARGS:
    <firmware.bin>       Encrypted CDN-style image, flashed as-is
                         (bootloader decrypts on-chip; do NOT flash a .dec).
                         Must be exactly 172032 bytes unless --force-size.

OPTIONS:
    --dry-run            Print the plan/packets, open no device (DEFAULT)
    --yes-write          Actually flash. Required for any device write.
    --device <PATH>      hidraw node (default: auto-discover bootloader
                         interface, 8089:0009/0005 report 0x02)
    --force-size         Allow an image size other than 172032 bytes
    --addr-base <N>      WRITE_DATA address of file offset 0 (default 0,
                         matching official upgrade.exe; try 0x4000 only if
                         offset addressing is proven wrong on-device)
    --verify-cmd <N>     VERIFY command byte (default 0x05 per config.json;
                         0x06 exists in some directories)
    --skip-erase         Do not send ERASE_FLASH (config erase_flash=1 says erase)
    --timeout-ms <N>     Reply timeout per packet (default 2000, as upgrade.exe;
                         erase may need more on real hardware)
    --verbose            Dry-run: print every WRITE_DATA packet summary
    -h, --help           This help

EXAMPLES:
    sayo-flash ../../app_O3C_stable_1.4.12.bin --dry-run
    sayo-flash patched_stable.bin --yes-write
    sayo-flash patched_stable.bin --yes-write --device /dev/hidraw3
";

struct Args {
    file: PathBuf,
    yes_write: bool,
    device: Option<PathBuf>,
    force_size: bool,
    addr_base: u32,
    verify_cmd: u8,
    skip_erase: bool,
    timeout: Duration,
    verbose: bool,
}

fn parse_args() -> Result<Args, String> {
    let mut a = Args {
        file: PathBuf::new(),
        yes_write: false,
        device: None,
        force_size: false,
        addr_base: 0,
        verify_cmd: boot::CMD_VERIFY,
        skip_erase: false,
        timeout: Duration::from_millis(2000),
        verbose: false,
    };
    let mut have_file = false;
    let mut dry_run_seen = false;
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
            "--dry-run" => dry_run_seen = true,
            "--yes-write" => a.yes_write = true,
            "--device" => a.device = Some(PathBuf::from(value("--device")?)),
            "--force-size" => a.force_size = true,
            "--addr-base" => a.addr_base = parse_u32(&value("--addr-base")?)?,
            "--verify-cmd" => {
                let v = parse_u32(&value("--verify-cmd")?)?;
                a.verify_cmd = u8::try_from(v)
                    .map_err(|_| format!("--verify-cmd {v:#x} does not fit in a byte"))?;
            }
            "--skip-erase" => a.skip_erase = true,
            "--timeout-ms" => {
                a.timeout = Duration::from_millis(parse_u32(&value("--timeout-ms")?)? as u64)
            }
            "--verbose" => a.verbose = true,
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
    if !have_file {
        return Err(format!("missing firmware file\n\n{HELP}"));
    }
    if dry_run_seen && a.yes_write {
        return Err("--dry-run and --yes-write conflict; pick one".into());
    }
    Ok(a)
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("sayo-flash: error: {e}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> Result<(), String> {
    let args = parse_args()?;
    let image = std::fs::read(&args.file)
        .map_err(|e| format!("cannot read {}: {e}", args.file.display()))?;
    if image.len() != boot::EXPECTED_IMAGE_SIZE && !args.force_size {
        return Err(format!(
            "{} is {} bytes, expected exactly {} for an O3C image; \
             refusing (pass --force-size if you really mean it)",
            args.file.display(),
            image.len(),
            boot::EXPECTED_IMAGE_SIZE
        ));
    }
    let chunks = boot::write_chunks(&image, args.addr_base);
    println!(
        "{}: {} bytes, {} WRITE_DATA chunk(s) of 32 B, addr base {:#x}..{:#x}",
        args.file.display(),
        image.len(),
        chunks.len(),
        args.addr_base,
        args.addr_base.wrapping_add(image.len() as u32)
    );

    let steps: Vec<(&str, [u8; boot::PACKET_LEN])> = {
        let mut v = vec![
            (
                "GET_BOOT_VERSION",
                boot::simple_packet(boot::CMD_GET_BOOT_VERSION),
            ),
            ("CHECK_FW", boot::simple_packet(boot::CMD_CHECK_FW)),
        ];
        if !args.skip_erase {
            v.push(("ERASE_FLASH", boot::simple_packet(boot::CMD_ERASE_FLASH)));
        }
        v
    };
    let verify_pkt = boot::simple_packet(args.verify_cmd);
    let execute_pkt = boot::simple_packet(boot::CMD_EXECUTE_APP);

    if !args.yes_write {
        println!("dry-run (default): no device opened, nothing written.");
        println!("Sequence: GET_BOOT_VERSION -> CHECK_FW -> {}WRITE_DATA x{} -> VERIFY({:#04x}) -> EXECUTE_APP",
            if args.skip_erase { "" } else { "ERASE_FLASH -> " },
            chunks.len(), args.verify_cmd);
        for (name, pkt) in &steps {
            println!("  {name:<16} {}", hex_summary(pkt, 8));
        }
        if args.verbose {
            for (addr, data) in &chunks {
                let p = boot::write_data_packet(*addr, data);
                println!("  WRITE_DATA       addr {addr:#08x}  {}", hex_summary(&p, 16));
            }
        } else if let (Some(first), Some(last)) = (chunks.first(), chunks.last()) {
            let p = boot::write_data_packet(first.0, &first.1);
            println!(
                "  WRITE_DATA       addr {:#08x}  {}",
                first.0,
                hex_summary(&p, 16)
            );
            println!("  WRITE_DATA       … {} more chunk(s) …", chunks.len() - 2);
            let p = boot::write_data_packet(last.0, &last.1);
            println!(
                "  WRITE_DATA       addr {:#08x}  {}",
                last.0,
                hex_summary(&p, 16)
            );
        }
        println!("  {:<16} {}", "VERIFY", hex_summary(&verify_pkt, 8));
        println!("  {:<16} {}", "EXECUTE_APP", hex_summary(&execute_pkt, 8));
        println!("Re-run with --yes-write (pad in bootloader mode) to actually flash.");
        return Ok(());
    }

    // ---- real write path (only with --yes-write) ----
    let path = match &args.device {
        Some(p) => p.clone(),
        None => {
            let c = hidraw::pick(Want::Bootloader)?;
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
    println!("WARNING: flashing {} — do not unplug the pad.", args.file.display());

    for (name, pkt) in &steps {
        let raw = dev
            .transact(pkt, boot::PACKET_LEN, args.timeout)
            .map_err(|e| format!("{name}: {e} (is the pad in bootloader mode?)"))?;
        let reply = boot::Reply::parse(raw)?;
        println!(
            "{name}: status {} (len {}, version_byte {:#04x}, model_code {}), raw {}",
            reply.status,
            reply.len,
            reply.version_byte,
            reply.model_code,
            hex_summary(&reply.raw, 16)
        );
        // Mirror upgrade.exe: only status 3 is fatal, and only for
        // erase (GET_BOOT_VERSION/CHECK_FW statuses are informational:
        // nonzero GET_BOOT_VERSION is how bootloader mode presents).
        if *name == "ERASE_FLASH" && reply.is_error() {
            return Err("ERASE_FLASH failed (status 3); aborting before any write".into());
        }
        if *name == "CHECK_FW" && reply.model_code != 0 && reply.model_code != 4 {
            eprintln!(
                "warning: CHECK_FW model_code {} != 4 (O3C); continuing because \
                 reply layout is NEEDS-ON-DEVICE-CONFIRM, but double-check the pad",
                reply.model_code
            );
        }
    }

    for (i, (addr, data)) in chunks.iter().enumerate() {
        let pkt = boot::write_data_packet(*addr, data);
        let raw = dev
            .transact(&pkt, boot::PACKET_LEN, args.timeout)
            .map_err(|e| format!("WRITE_DATA addr {addr:#x} (chunk {}/{}): {e}", i + 1, chunks.len()))?;
        let reply = boot::Reply::parse(raw)?;
        if reply.is_error() {
            return Err(format!(
                "WRITE_DATA addr {addr:#x} failed (status 3) at chunk {}/{}; \
                 image is partially written — stay in bootloader mode and retry",
                i + 1,
                chunks.len()
            ));
        }
        if i % 64 == 0 || i + 1 == chunks.len() {
            print!(
                "\r  wrote {}/{} bytes ({}%)",
                (i + 1) * boot::CHUNK,
                image.len(),
                (i + 1) * 100 / chunks.len()
            );
            use std::io::Write;
            let _ = std::io::stdout().flush();
        }
    }
    println!("\nWRITE_DATA complete");

    let raw = dev.transact(&verify_pkt, boot::PACKET_LEN, args.timeout)?;
    let reply = boot::Reply::parse(raw)?;
    println!(
        "VERIFY({:#04x}): status {}, raw {}",
        args.verify_cmd,
        reply.status,
        hex_summary(&reply.raw, 16)
    );
    if reply.is_error() {
        return Err(
            "VERIFY failed (status 3); NOT executing app — stay in bootloader \
             mode, re-check the image, and retry the flash"
                .into(),
        );
    }

    dev.write_report(&execute_pkt)?;
    match dev.read_report(boot::PACKET_LEN, Duration::from_millis(500)) {
        Ok(raw) => {
            let reply = boot::Reply::parse(raw)?;
            println!("EXECUTE_APP: status {}", reply.status);
        }
        Err(e) => println!("EXECUTE_APP sent, no reply ({e}) — device should restart into the app"),
    }
    println!("done. Wait for the pad to re-enumerate, then check its firmware version.");
    Ok(())
}
