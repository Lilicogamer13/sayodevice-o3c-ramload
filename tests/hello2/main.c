/* Hello v2: maximally visible RAM payload.
 * Self-contained: enables AFIO+GPIOA-E clocks, configures every
 * candidate LED/screen pin as push-pull output, holds ALL ON ~1s
 * (visible even if it later hangs), then toggles all ~2Hz, then
 * walks mux combos. Writes OUTDR directly (no BSHR/BCR reliance).
 * Pins: PA3 PA4(RST) PA5 PA6(DC) PA7, PB0(CS) PB2 PB10 PB11,
 *       PC0 PC5 PC6.  Avoids PB6/PB7 (USBHS), PC1-3 (hall ADC). */
#include <stdint.h>
#define REG32(a) (*(volatile uint32_t *)(a))
#define RCC_APB2PCENR 0x40021018u
#define GPIOA 0x40010800u
#define GPIOB 0x40010C00u
#define GPIOC 0x40011000u
#define GPIOD 0x40011400u
#define GPIOE 0x40011800u
/* CFGLR +0, CFGHR +4, OUTDR +0x0C. Nibble 0x3 = out PP 50MHz. */
static void pin_cfg(uint32_t base, uint32_t pin) {
    uint32_t addr = base + (pin < 8 ? 0x00u : 0x04u);
    uint32_t shift = (pin & 7u) * 4u;
    REG32(addr) = (REG32(addr) & ~(0xFu << shift)) | (0x3u << shift);
}
static void out(uint32_t base, uint32_t mask, int on) {
    if (on) REG32(base + 0x0Cu) |= mask;
    else    REG32(base + 0x0Cu) &= ~mask;
}
/* Busy delay, no SysTick/interrupts. ~12M iters: at 144MHz stock
 * clock with ~4-6 cyc/iter this is roughly 0.35-0.5s. Even if the
 * core clock differs 4x, pattern stays human-visible. */
static void delay_n(uint32_t n) {
    for (volatile uint32_t i = 0; i < n; i++) { }
}
#define PA_MASK ((1u<<3)|(1u<<4)|(1u<<5)|(1u<<6)|(1u<<7))
#define PB_MASK ((1u<<0)|(1u<<2)|(1u<<10)|(1u<<11))
#define PC_MASK ((1u<<0)|(1u<<5)|(1u<<6))
static void all(int on) {
    out(GPIOA, PA_MASK, on);
    out(GPIOB, PB_MASK, on);
    out(GPIOC, PC_MASK, on);
}
int main(void) {
    /* AFIO(0) GPIOA(2) B(3) C(4) D(5) E(6) clocks on */
    REG32(RCC_APB2PCENR) |= (1u<<0)|(1u<<2)|(1u<<3)|(1u<<4)|(1u<<5)|(1u<<6);
    for (uint32_t p = 3; p <= 7; p++) pin_cfg(GPIOA, p);
    pin_cfg(GPIOB, 0); pin_cfg(GPIOB, 2);
    pin_cfg(GPIOB, 10); pin_cfg(GPIOB, 11);
    pin_cfg(GPIOC, 0); pin_cfg(GPIOC, 5); pin_cfg(GPIOC, 6);
    /* Phase 1: ALL ON ~1s, then ALL OFF ~1s. If payload reached
     * main at all, something must change state here. */
    all(1); delay_n(24000000u);
    all(0); delay_n(24000000u);
    for (;;) {
        /* Phase 2: toggle everything together ~2Hz x4 */
        for (int i = 0; i < 4; i++) {
            all(1); delay_n(12000000u);
            all(0); delay_n(12000000u);
        }
        /* Phase 3: walk PC mux lines against PB all-on, then
         * PB lines against PC all-on (both polarities covered
         * by phase 2 all-on/all-off). */
        const uint32_t pc_lines[3] = {1u<<0, 1u<<5, 1u<<6};
        const uint32_t pb_lines[3] = {1u<<2, 1u<<10, 1u<<11};
        for (int i = 0; i < 3; i++) {
            all(0);
            out(GPIOC, pc_lines[i], 1);
            out(GPIOB, PB_MASK, 1);
            out(GPIOA, PA_MASK, 1);
            delay_n(12000000u);
            all(0);
            out(GPIOB, pb_lines[i], 1);
            out(GPIOC, PC_MASK, 1);
            delay_n(12000000u);
        }
    }
}
