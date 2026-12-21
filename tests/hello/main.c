/* Hello payload: blink the O3C LED mux pins + PA6.
 * Pin map from AUDIT.md (old+current fw identical): LED mux
 * PC0/PC5/PC6 push-pull out (mask 0x61), PB2/PB10/PB11 open-drain
 * (mask 0xC04, stock nibble 7). PA6 = screen DC in stock fw; here
 * just toggled as an extra visible/logic-analyzer signal.
 * UNCERTAINTY: exact LED matrix wiring (which mux combo lights
 * which LED, active level) is not pinned; this cycles combos so
 * *something* should visibly blink regardless. Safe: outputs only
 * on those pins, no other peripheral touched, clocks for GPIO
 * A/B/C + AFIO only. If nothing lights, probe PA6. */
#include <stdint.h>
#define REG32(a) (*(volatile uint32_t *)(a))
#define RCC_APB2PCENR 0x40021018u
#define GPIOA 0x40010800u
#define GPIOB 0x40010C00u
#define GPIOC 0x40011000u
/* GPIO regs: CFGLR +0x00, CFGHR +0x04, BSHR +0x10, BCR +0x14.
 * Nibble per pin: 0x3 = out PP 50MHz, 0x7 = out OD 50MHz. */
static void pin_cfg(uint32_t base, uint32_t pin, uint32_t nibble) {
    uint32_t addr = base + (pin < 8 ? 0x00u : 0x04u);
    uint32_t shift = (pin & 7u) * 4u;
    REG32(addr) = (REG32(addr) & ~(0xFu << shift)) | (nibble << shift);
}
static void pins(uint32_t base, uint32_t mask, int on) {
    REG32(base + (on ? 0x10u : 0x14u)) = mask;  /* BSHR / BCR */
}
static void delay(void) {  /* ~0.25-0.5s at stock clocks, uncalibrated */
    for (volatile uint32_t i = 0; i < 4000000u; i++) { }
}
int main(void) {
    REG32(RCC_APB2PCENR) |= (1u << 0) | (1u << 2) | (1u << 3) | (1u << 4);
    pin_cfg(GPIOC, 0, 0x3); pin_cfg(GPIOC, 5, 0x3); pin_cfg(GPIOC, 6, 0x3);
    pin_cfg(GPIOB, 2, 0x7); pin_cfg(GPIOB, 10, 0x7); pin_cfg(GPIOB, 11, 0x7);
    pin_cfg(GPIOA, 6, 0x3);
    const uint32_t pc = (1u << 0) | (1u << 5) | (1u << 6);      /* 0x61 */
    const uint32_t pb = (1u << 2) | (1u << 10) | (1u << 11);    /* 0xC04 */
    for (;;) {
        /* Walk each mux line individually, then all on, then all off. */
        for (uint32_t i = 0; i < 3; i++) {
            pins(GPIOC, pc, 0); pins(GPIOB, pb, 0);
            pins(GPIOC, (uint32_t[]){1u << 0, 1u << 5, 1u << 6}[i], 1);
            pins(GPIOB, pb, 1);
            pins(GPIOA, 1u << 6, 1);
            delay();
            pins(GPIOC, pc, 0); pins(GPIOB, pb, 0);
            pins(GPIOB, (uint32_t[]){1u << 2, 1u << 10, 1u << 11}[i], 1);
            pins(GPIOC, pc, 1);
            pins(GPIOA, 1u << 6, 0);
            delay();
        }
        pins(GPIOC, pc, 1); pins(GPIOB, pb, 1); pins(GPIOA, 1u << 6, 1);
        delay();
        pins(GPIOC, pc, 0); pins(GPIOB, pb, 0); pins(GPIOA, 1u << 6, 0);
        delay();
    }
}
