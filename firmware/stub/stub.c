/* O3C v2 RAM-loader stub protocol handler. Freestanding, no libc,
 * no gp-relative data (built -G0 -mno-relax), position-dependent at
 * flash 0x2C400. See ../README-firmware.md for the byte layout. */
#include <stdint.h>

/* Auto-resizing payload window (protocol v3, backward compatible):
 * BEGIN total selects the tier. Small payloads keep the historic
 * base so existing payloads linked at 0x2001C000 keep working.
 * Large payloads use a lower base, still above stock RAM use
 * (bss ..0x2000EF0C, stack top 0x20013800), giving 38912 B up to
 * stub state. Large payloads must be linked at PAYLOAD_BASE_LARGE.
 *
 * Protocol v4 (2026-12-21, 25740 B CRC mismatch): the payload
 * window overlaps the stock screen framebuffers! 160x80 RGB565
 * = 25600 B each, ping-pong at 0x20013800 and 0x20019C00
 * (fb ptr at gp-0x5E8 = 0x20000810, DMA1 CH3 SPI TX count
 * 0x3200 halfwords). Together they cover 0x20013800..0x20020000,
 * i.e. the whole payload window AND stub state at 0x2001F800.
 * Periodic screen redraw clobbers payload bytes and stub state
 * during a long upload; no base move escapes it (a higher base
 * is deeper into framebuffer B). Two defences:
 *  1. Minimal quiesce (screen-busy flag, LED sleep, DMA1 CH3
 *     screen-SPI DMA off) to slow/stop redraw.
 *  2. VERIFY subcommand returns per-1KiB-block CRC32s so the
 *     host can re-send only clobbered blocks and iterate until
 *     the resident image matches, then JUMP immediately.
 * Screen/LEDs freeze during upload; replug or JUMP recovers.
 *
 * Protocol v5 (2026-12-21, BEGIN timeout on device): v4 BEGIN
 * quiesced SysTick + TIM2/6/7 + ALL DMA1/2 channels + ADC1/2
 * before replying, and the BEGIN reply never arrived (STATUS
 * was fine, screen froze with stock numbers). Handler runs in
 * USB ISR (0x10412 -> 0xA5BA -> 0x84C4); reply TX is flag-
 * driven (gp-0x58e bit1) and the periodic TIM6 task (0x81DC)
 * paces USB reports/redraw/key scan, while SysTick is the
 * stock delay_us/ms busy-wait (0x15402/0x15438: poll SR bit0,
 * hangs forever if CTLR zeroed mid-delay). Killing that set
 * wedges reply flush / main loop. v5: BEGIN does NO quiesce
 * (reply first); minimal quiesce is deferred to first DATA
 * and touches only proven screen-path items stock itself
 * toggles: screen-busy flag (gp-0x7D7, set by DMA ISR
 * 0x12E8A), LED sleep mode, DMA1 CH3 CCR EN=0 (stock flush
 * setup 0x12E3E zeroes it; CH3 = SPI1 TX, CNTR 0x3200,
 * PADDR 0x4001300C, MADDR framebuffer). SysTick, TIM2/6/7,
 * other DMA channels (CH1=ADC1, DMA2) and ADCs stay running;
 * VERIFY/repair is the correctness guarantee regardless.
 *
 * Protocol v6 (2026-12-21, VERIFY did not converge in 20 rounds
 * on device): v5 quiesce was too weak AND one flag polarity was
 * inverted. Audit of stable disassembly, redraw path:
 *  - Main loop 0xBD0E: if flags word gp-0x564 (0x20000894) bit1
 *    is CLEAR, redraw is skipped entirely. If set: draw slice
 *    0x124CC (sole caller 0xBD38, slice counter gp-0x7F7, writes
 *    fb ptr gp-0x5E8 = 0x20019C00), then memcpy 25600 B fb ->
 *    0x20013800 (0xBD58) and flush (0xBD5C). Init 0x5A02 sets
 *    flags |= 6; syscmd 0xBE28/0xBE3A sets/clears bit1 (screen
 *    on/off). Clearing bit1 is the stock screen-off gate and
 *    stops ALL CPU framebuffer writes. Other fb writers: host
 *    image-write HID command 0xA3C4/0xA3E2 (only on host
 *    request; our tool never sends it).
 *  - Flush 0x12E14 runs only if screen-busy byte gp-0x7D7
 *    (0x20000621) is NONZERO (it clears it, arms DMA1 CH3 from
 *    0x20013800, CNTR 0x3200); DMA ISR 0x12E7E sets it = 1 on
 *    completion. v5 set it = 1, i.e. ENABLED the next flush.
 *    v6 sets it = 0.
 *  - TIM6 task 0x81DC (ISR 0x101A8; also dispatches queued OUT
 *    reports to this handler at 0x82B4, which is why killing
 *    TIM6 in v4 wedged BEGIN) producers that overwrite the
 *    shared reply buffer 0x20001424: 0x21 report if queue len
 *    gp-0x61B (0x200007DD) nonzero, 0x22 screen-stream chunks
 *    if enable byte gp-0x5F4+4 (0x20000808) nonzero. v6 zeroes
 *    both. TIM6/USB/SysTick themselves stay running.
 * v6 quiesce is flag/byte writes only (no timer/DMA-clock/SysTick
 * kills), so it is safe on BEGIN before replying; it is also
 * re-asserted on every DATA/VERIFY in case anything re-enables
 * the screen. Race: main may be mid-slice/memcpy when BEGIN
 * arrives; that one in-flight pass can still clobber, after
 * which the gate holds and VERIFY/repair converges. Screen and
 * LEDs freeze during upload; replug or JUMP recovers.
 *
 * Protocol v7 (2026-12-21, Lio wants ~50 KB cap): reclaim BOTH
 * framebuffers. With redraw gated (v6), fb A 0x20013800 and
 * fb B 0x20019C00 are dead RAM during upload, so add an XL tier
 * at fb A start. State shrinks from top 2 KiB to top 256 B
 * (struct is 24 B; payload stack at 0x20020000 overwrites it
 * after JUMP, which is fine). Tiers by BEGIN total:
 *   <=12288        @ 0x2001C000 (historic small)
 *   12289..38912   @ 0x20016000 (large; app.bin 25740 unchanged,
 *                    no relink)
 *   38913..50944   @ 0x20013800 (XL; link XL payloads HERE)
 * XL max = 0x2001FF00 - 0x20013800 = 50944 B. XL base is exactly
 * stock stack top: stack grows DOWN from 0x20013800, payload is
 * at/above it, no overlap. Caveat: XL range includes stock heap
 * paint region (..0x20015100); a stock malloc during upload
 * could clobber low XL bytes, VERIFY/repair covers it. Over
 * 50944 B is bootstrap territory (Lio's call).
 *
 * Protocol v8 (2026-12-21, VERIFY trend flat 25-26/26 after
 * flashing v7 bin): all-blocks-wrong is systematic, not slice
 * redraw. Either flashed stub was not actually running (v5
 * gate absent), or another fb writer bypasses bit1. v8 adds
 * READ subcommand (SRAM readback diag: payload head, flags
 * word, fb ptr) and a second slice gate: config screen-enable
 * byte config+0x1D3 (0x20003F37; main BD18 only slices when
 * nonzero) zeroed in quiesce, flags bits1+2 cleared. Tool
 * refuses large payloads on proto<6 and prints diagnostics. */
#define PAYLOAD_BASE       0x2001C000u
#define PAYLOAD_MAX_SMALL  12288u        /* ..0x2001F000 */
#define PAYLOAD_BASE_LARGE 0x20016000u
#define PAYLOAD_MAX_LARGE  38912u        /* ..0x2001F800, app.bin tier */
#define PAYLOAD_BASE_XL    0x20013800u   /* fb A start = stack top */
#define STATE_BASE         0x2001FF00u   /* stub state, top 256 B  */
#define PAYLOAD_MAX        (STATE_BASE - PAYLOAD_BASE_XL) /* 50944 */
#define PROTO_VER          8u
#define VERIFY_BLOCK       1024u
#define VERIFY_MAX_BLOCKS  12u   /* reply: 2+4+1+12*4 = 55 <= 60 */
#define STATE_MAGIC    0x4F334C44u       /* "O3LD" */
#define STACK_TOP      0x20020000u

enum { ST_IDLE = 0, ST_RECEIVING = 1, ST_READY = 2 };

struct state {
    uint32_t magic;
    uint32_t st;
    uint32_t total;
    uint32_t crc;       /* expected CRC32 of payload[0..total) */
    uint32_t received;  /* high-water mark: max(offset+len) seen */
    uint32_t base;      /* selected payload base (tier) */
};
#define S ((volatile struct state *)STATE_BASE)

static uint32_t rd32(const uint8_t *p) {
    return (uint32_t)p[0] | ((uint32_t)p[1] << 8) |
           ((uint32_t)p[2] << 16) | ((uint32_t)p[3] << 24);
}
static void wr32(uint8_t *p, uint32_t v) {
    p[0] = v; p[1] = v >> 8; p[2] = v >> 16; p[3] = v >> 24;
}
static void wr16(uint8_t *p, uint32_t v) { p[0] = v; p[1] = v >> 8; }

/* CRC32 IEEE 802.3, reflected, poly 0xEDB88320, init/xorout 0xFFFFFFFF.
 * Bitwise: 12 KiB worst case is trivial. */
static uint32_t crc32(const uint8_t *p, uint32_t n) {
    uint32_t c = 0xFFFFFFFFu;
    for (uint32_t i = 0; i < n; i++) {
        c ^= p[i];
        for (int k = 0; k < 8; k++)
            c = (c >> 1) ^ (0xEDB88320u & (uint32_t)-(int32_t)(c & 1u));
    }
    return c ^ 0xFFFFFFFFu;
}

#define REG32(a) (*(volatile uint32_t *)(a))
#define REG8(a)  (*(volatile uint8_t *)(a))

/* Pre-jump cleanup. Interrupts off first; everything after that is
 * best-effort quiescing so the payload starts from a calm machine.
 * Register map: CH32V30x. PFIC IENR=0xE000E100 / IRER=0xE000E180 /
 * IPRR=0xE000E280 (confirmed by stock firmware accesses to
 * 0xE000E100/104/108 and 0xE000E184 in the audit scan; 0xE000E400+
 * is IPRIOR, not an enable/disable register). */
/* Strong-but-safe quiesce (see v6 header). Flag/byte writes
 * only, plus stopping the in-flight screen DMA channel; safe on
 * BEGIN before replying because nothing here can wedge the
 * TIM6-dispatch / USB reply path (v4 wedged it by killing
 * SysTick + TIM2/6/7 + all DMA + ADCs). Idempotent; re-asserted
 * on BEGIN, every DATA and every VERIFY.
 *  - flags 0x20000894 (gp-0x564) &= ~2: stock screen-off gate;
 *    main loop 0xBD0E skips draw slice + fb memcpy + flush.
 *    This is the write that stops CPU framebuffer clobber.
 *  - screen-busy 0x20000621 (gp-0x7D7) = 0: flush 0x12E14 only
 *    runs while nonzero (v5 had this inverted).
 *  - LED mode 0x20000606 = 0xFF: stock sleep, ISR skips drive.
 *  - 0x21 queue len 0x200007DD (gp-0x61B) = 0 and 0x22 stream
 *    enable 0x20000808 (gp-0x5F4+4) = 0: TIM6 task producers
 *    that overwrite the shared reply buffer / interleave.
 *  - DMA1 CH3 CCR (0x40020030) EN=0 + IFCR CH3 flag clear:
 *    stop in-flight screen SPI DMA (stock flush setup zeroes
 *    this CCR at 0x12E3E before reconfig).
 * Deliberately does NOT touch SysTick, TIM2/6/7, other DMA
 * channels, ADC1/2, PFIC or USBHS. */
static void quiesce_stock(void) {
    REG32(0x20000894u) &= ~6u;               /* screen redraw gate off (bits1+2) */
    REG8(0x20003F37u) = 0u;                  /* config screen-enable byte (config+0x1D3): slice gate */
    REG8(0x20000621u) = 0u;                  /* flush pending: no */
    REG8(0x20000606u) = 0xFFu;               /* LED mode: sleep */
    REG8(0x200007DDu) = 0u;                  /* 0x21 queue len */
    REG8(0x20000808u) = 0u;                  /* 0x22 stream enable */
    REG32(0x40020030u) &= ~1u;               /* DMA1 CH3 CCR EN=0 */
    REG32(0x40020004u) = 0xF00u;             /* DMA1 IFCR: CH3 flags */
}

static void cleanup_and_jump(uint32_t base, uint32_t entry) __attribute__((noreturn));
static void cleanup_and_jump(uint32_t base, uint32_t entry) {
    /* ACK is already in the output buffer. Short busy delay in case
     * any part of the USB stack flushes it asynchronously; note the
     * stock caller normally sends the reply after the handler
     * returns, and we never return, so the host must treat the
     * disconnect itself as the JUMP success signal. */
    for (volatile uint32_t i = 0; i < 200000u; i++) { }

    __asm__ volatile("csrw mstatus, zero");  /* MIE/MPIE off */
    __asm__ volatile("csrw mie, zero");
    for (uint32_t i = 0; i < 8; i++) {
        REG32(0xE000E180u + 4u * i) = 0xFFFFFFFFu;  /* PFIC IRER: disable all */
        REG32(0xE000E280u + 4u * i) = 0xFFFFFFFFu;  /* PFIC IPRR: clear pending */
    }
    REG32(0xE000F000u) = 0;                  /* SysTick CTLR off */

    /* USBHS device (base 0x40023400). Exact CTRL bit layout not
     * pinned from a header here; conservative: zero the control and
     * interrupt-enable bytes at +0/+1, which clears device pull-up
     * enable / DMA / host-mode style bits on WCH USB cores and lets
     * the host see a clean disconnect. ASSUMPTION, see README. */
    REG8(0x40023400u) = 0;                   /* USBHS CTRL */
    REG8(0x40023401u) = 0;                   /* USBHS INT_EN (assumed) */

    REG32(0x40000000u) &= ~1u;               /* TIM2 CTLR1 CEN=0 */
    REG32(0x40001000u) &= ~1u;               /* TIM6 CTLR1 CEN=0 */
    REG32(0x40001400u) &= ~1u;               /* TIM7 CTLR1 CEN=0 */

    for (uint32_t ch = 0; ch < 7; ch++)      /* DMA1 channels CCR EN=0 */
        REG32(0x40020008u + 0x14u * ch) &= ~1u;
    for (uint32_t ch = 0; ch < 11; ch++)     /* DMA2 channels CCR EN=0 */
        REG32(0x40020408u + 0x14u * ch) &= ~1u;

    REG32(0x40012408u) &= ~1u;               /* ADC1 CTLR2 ADON=0 */
    REG32(0x40012808u) &= ~1u;               /* ADC2 CTLR2 ADON=0 */

    extern char _stub_trap;
    uint32_t trap = (uint32_t)&_stub_trap;
    uint32_t target = base + entry;
    __asm__ volatile(
        "csrw mtvec, %0\n"
        "mv gp, zero\n"
        "li sp, %1\n"
        "fence.i\n"
        "jr %2\n"
        :: "r"(trap), "i"(STACK_TOP), "r"(target) : "memory");
    __builtin_unreachable();
}

/* Stock report-0x02 framing (verified in caller at flash 0xA5BA and
 * on-device 2026-12-21): in = [0x02][cmd][len][payload len B][sum8],
 * sum8 = sum of first 3+len bytes, checked by caller before dispatch.
 * Reply: caller sets out[0]=0x02 and appends sum8 at out[3+out[2]];
 * handler sets out[1]=cmd echo, out[2]=len, payload at out[3..].
 * Our payload: [status][sub echo][data...]. Output buffer is 64 B. */
void stub_handle(const uint8_t *in, uint8_t *out) {
    uint8_t len = in[2];
    uint8_t sub = len >= 1 ? in[3] : 0;
    for (uint32_t i = 0; i < 64u; i++) out[i] = 0;
    out[1] = 0xF0;               /* cmd echo */
    out[2] = 2;                  /* reply payload len: status+sub */
    out[3] = 0xFF;               /* status: error until proven ok */
    out[4] = sub;                /* echo subcommand */

    switch (sub) {
    case 0x01: {                 /* BEGIN: total u32le, crc u32le */
        if (len < 9) return;
        uint32_t total = rd32(in + 4);
        uint32_t crc = rd32(in + 8);
        if (total == 0 || total > PAYLOAD_MAX) return;
        /* v6: quiesce here is flag writes only, cannot wedge
         * the reply path (v4 killed timers/DMA/SysTick; see
         * header). Gate redraw before any DATA arrives so main
         * finishes at most its in-flight slice/memcpy. BEGIN
         * stays idempotent: host may retry it on timeout. */
        quiesce_stock();
        S->magic = STATE_MAGIC;
        S->st = ST_RECEIVING;
        S->total = total;
        S->crc = crc;
        S->received = 0;
        S->base = total <= PAYLOAD_MAX_SMALL ? PAYLOAD_BASE
                : total <= PAYLOAD_MAX_LARGE ? PAYLOAD_BASE_LARGE
                                             : PAYLOAD_BASE_XL;
        out[2] = 14;
        wr32(out + 5, total);
        wr32(out + 9, S->base);
        wr32(out + 13, PAYLOAD_MAX);
        out[3] = 0;
        return;
    }
    case 0x02: {                 /* DATA: offset u32le, data... */
        if (len < 5) return;
        uint32_t off = rd32(in + 4);
        uint32_t dlen = len - 5;
        /* READY allowed too: VERIFY/repair re-sends clobbered
         * blocks after the initial full upload. */
        if (S->magic != STATE_MAGIC || S->st == ST_IDLE) return;
        if (S->base != PAYLOAD_BASE && S->base != PAYLOAD_BASE_LARGE &&
            S->base != PAYLOAD_BASE_XL)
            return;              /* state clobbered */
        if (off > S->total || dlen > S->total - off) return;
        quiesce_stock();         /* re-assert gate (v6, cheap) */
        uint8_t *dst = (uint8_t *)(S->base + off);
        const uint8_t *src = in + 8;
        for (uint32_t i = 0; i < dlen; i++) dst[i] = src[i];
        if (off + dlen > S->received) S->received = off + dlen;
        if (S->received >= S->total) S->st = ST_READY;
        out[2] = 8;
        wr32(out + 5, off);      /* echo offset */
        wr16(out + 9, dlen);
        out[3] = 0;
        return;
    }
    case 0x03: {                 /* JUMP: entry u32le */
        if (len < 5) return;
        uint32_t entry = rd32(in + 4);
        if (S->magic != STATE_MAGIC || S->st == ST_IDLE) return;
        if (S->base != PAYLOAD_BASE && S->base != PAYLOAD_BASE_LARGE &&
            S->base != PAYLOAD_BASE_XL)
            return;
        if (entry >= S->total) return;
        if (crc32((const uint8_t *)S->base, S->total) != S->crc)
            return;              /* 0xFF, stay in stock firmware */
        out[2] = 6;
        wr32(out + 5, entry);
        out[3] = 0;              /* ACK written before cleanup */
        cleanup_and_jump(S->base, entry); /* never returns */
    }
    case 0x04: {                 /* STATUS */
        /* v3: old 15-byte payload + ver u8, base u32, max u32,
         * state_addr u32. Old tools ignore the tail; new tools use
         * its presence to detect auto-resize support. base reported
         * is the large-tier window base; BEGIN reply confirms the
         * actual tier base selected for a given total. */
        out[3] = 0;
        out[2] = 28;
        uint32_t base = PAYLOAD_BASE_XL;  /* widest window (v7) */
        if (S->magic == STATE_MAGIC) {
            out[5] = (uint8_t)S->st;
            wr32(out + 6, S->total);
            wr32(out + 10, S->received);
            wr32(out + 14, S->crc);
        } else {
            out[5] = ST_IDLE;    /* total/received/crc stay 0 */
        }
        out[18] = PROTO_VER;
        wr32(out + 19, base);
        wr32(out + 23, PAYLOAD_MAX);
        wr32(out + 27, STATE_BASE);
        return;
    }
    case 0x05: {                 /* VERIFY: start u32le, count u8 */
        /* Reply: [status][sub][start u32le][count u8][crc32...]
         * one CRC32 per VERIFY_BLOCK block (last block partial).
         * Host compares against its image and re-sends bad blocks
         * via DATA, iterating until all match (protocol v4). */
        if (len < 6) return;
        uint32_t start = rd32(in + 4);
        uint32_t count = in[8];
        if (S->magic != STATE_MAGIC || S->st == ST_IDLE) return;
        if (S->base != PAYLOAD_BASE && S->base != PAYLOAD_BASE_LARGE &&
            S->base != PAYLOAD_BASE_XL)
            return;
        if (count == 0 || count > VERIFY_MAX_BLOCKS) return;
        uint32_t nblocks = (S->total + VERIFY_BLOCK - 1) / VERIFY_BLOCK;
        if (start >= nblocks || count > nblocks - start) return;
        quiesce_stock();         /* re-assert gate (v6) */
        out[2] = (uint8_t)(7 + 4 * count);
        wr32(out + 5, start);    /* echo: host lagged-reply check */
        out[9] = (uint8_t)count;
        for (uint32_t i = 0; i < count; i++) {
            uint32_t off = (start + i) * VERIFY_BLOCK;
            uint32_t n = S->total - off;
            if (n > VERIFY_BLOCK) n = VERIFY_BLOCK;
            wr32(out + 10 + 4 * i,
                 crc32((const uint8_t *)(S->base + off), n));
        }
        out[3] = 0;
        return;
    }
    case 0x06: {                 /* READ: addr u32le, len u8 (diag) */
        if (len < 6) return;
        uint32_t addr = rd32(in + 4);
        uint32_t n = in[8];
        if (n == 0 || n > 48u) return;
        if (addr < 0x20000000u || addr + n > 0x20020000u) return;
        out[2] = (uint8_t)(7 + n);
        wr32(out + 5, addr);
        out[9] = (uint8_t)n;
        const uint8_t *src = (const uint8_t *)addr;
        for (uint32_t i = 0; i < n; i++) out[10 + i] = src[i];
        out[3] = 0;
        return;
    }
    case 0x07: {                 /* ABORT: clear state, screen resumes */
        S->magic = 0;
        S->st = ST_IDLE;
        out[3] = 0;
        return;
    }
    default:
        return;                  /* unknown subcommand: 0xFF */
    }
}
