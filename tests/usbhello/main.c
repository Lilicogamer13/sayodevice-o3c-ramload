/* usbhello: RAM payload proof-of-life via USB re-enumeration.
 * Bare-metal CH32V305 USBHS device, polling EP0 only.
 * Register map + init sequence extracted from stock stable 1.4.12
 * disassembly (USB init 0x10D10, EP config 0x1035A, ISR 0x10412):
 *   base 0x40023400
 *   +0x00 CTRL     stock: 6 -> delay -> 2 -> 0x29 -> |=0x10
 *   +0x01 HOST_CTRL stock writes 0x10 (PHY suspend release)
 *   +0x02 INT_EN   stock writes 0x27
 *   +0x03 DEV_AD   stock clears on bus reset, writes addr on SET_ADDRESS
 *   +0x0A INT_FG   bit0 bus reset, bit1 transfer; write-1-to-clear
 *   +0x0B INT_ST   bits5:4 token (OUT=0,IN=2,SETUP=3), bits3:0 ep,
 *                  bit6 toggle-ok
 *   +0x10 EP config word stock 0x00190017, +0x14/+0x18 zero
 *   +0x1C EP0 DMA buffer address
 *   +0x98 EP0 max packet (stock 64), stride 4 per EP
 *   +0xD8 EP0 block: TX_LEN u16, TX_CTRL u8, RX_CTRL u8, stride 4
 * EP ctrl response bits1:0: ACK=0 NAK=2 STALL=3; bit3 data toggle;
 * bit5 (0x20) endpoint enable (EP1+; EP0 always on).
 * Clocks: stub cleanup does not touch RCC/PLL, stock 144MHz + USBHS
 * clock remain. We still set RCC HBPCENR USBHSEN (bit11) explicitly.
 * Enumerates 8089:9999 "RAMHELLO", vendor interface, EP0 only. */
#include <stdint.h>
#define REG32(a) (*(volatile uint32_t *)(a))
#define REG16(a) (*(volatile uint16_t *)(a))
#define REG8(a)  (*(volatile uint8_t *)(a))

#define RCC_HBPCENR   0x40021014u
#define RCC_APB2PCENR 0x40021018u
#define GPIOA 0x40010800u
#define GPIOB 0x40010C00u
#define GPIOC 0x40011000u

#define USB 0x40023400u
#define U_CTRL     REG8(USB + 0x00)
#define U_HOSTCTRL REG8(USB + 0x01)
#define U_INT_EN   REG8(USB + 0x02)
#define U_DEV_AD   REG8(USB + 0x03)
#define U_INT_FG   REG8(USB + 0x0A)
#define U_INT_ST   REG8(USB + 0x0B)
#define U_EPCFG    REG32(USB + 0x10)
#define U_EP0_DMA  REG32(USB + 0x1C)
#define U_EP0_MAX  REG16(USB + 0x98)
#define U_EP0_TXLEN REG16(USB + 0xD8)
#define U_EP0_TXC  REG8(USB + 0xDA)
#define U_EP0_RXC  REG8(USB + 0xDB)

#define RES_ACK 0u
#define RES_NAK 2u
#define RES_STALL 3u
#define TOG 0x08u

static uint8_t ep0buf[64] __attribute__((aligned(4)));

static void delay_n(uint32_t n) { for (volatile uint32_t i = 0; i < n; i++) { } }

/* ---- LED secondary signal (hello2 pins) ---- */
static void pin_cfg(uint32_t base, uint32_t pin) {
    uint32_t addr = base + (pin < 8 ? 0u : 4u);
    uint32_t shift = (pin & 7u) * 4u;
    REG32(addr) = (REG32(addr) & ~(0xFu << shift)) | (0x3u << shift);
}
#define PA_MASK ((1u<<3)|(1u<<4)|(1u<<5)|(1u<<6)|(1u<<7))
#define PB_MASK ((1u<<0)|(1u<<2)|(1u<<10)|(1u<<11))
#define PC_MASK ((1u<<0)|(1u<<5)|(1u<<6))
static void leds(int on) {
    if (on) { REG32(GPIOA+0xC)|=PA_MASK; REG32(GPIOB+0xC)|=PB_MASK; REG32(GPIOC+0xC)|=PC_MASK; }
    else    { REG32(GPIOA+0xC)&=~PA_MASK; REG32(GPIOB+0xC)&=~PB_MASK; REG32(GPIOC+0xC)&=~PC_MASK; }
}
static void led_init(void) {
    REG32(RCC_APB2PCENR) |= (1u<<0)|(1u<<2)|(1u<<3)|(1u<<4)|(1u<<5)|(1u<<6);
    for (uint32_t p = 3; p <= 7; p++) pin_cfg(GPIOA, p);
    pin_cfg(GPIOB,0); pin_cfg(GPIOB,2); pin_cfg(GPIOB,10); pin_cfg(GPIOB,11);
    pin_cfg(GPIOC,0); pin_cfg(GPIOC,5); pin_cfg(GPIOC,6);
    leds(1);
}

/* ---- descriptors ---- */
static const uint8_t dev_desc[18] = {
    18, 1, 0x00, 0x02,          /* bcdUSB 2.00 */
    0xFF, 0x00, 0x00,           /* vendor class */
    64,                         /* EP0 max packet */
    0x89, 0x80,                 /* VID 8089 */
    0x99, 0x99,                 /* PID 9999 */
    0x00, 0x01,                 /* bcdDevice 1.00 */
    1, 2, 3,                    /* iManufacturer, iProduct, iSerial */
    1                           /* configurations */
};
static const uint8_t cfg_desc[18] = {
    9, 2, 18, 0, 1, 1, 0, 0x80, 50,       /* config, bus powered 100mA */
    9, 4, 0, 0, 0, 0xFF, 0x00, 0x00, 0   /* interface 0, vendor, no EPs */
};
static const uint8_t str0[4] = {4, 3, 0x09, 0x04};            /* en-US */
static const uint8_t str1[] = {18,3,'S',0,'a',0,'y',0,'o',0,'R',0,'A',0,'M',0,'!',0};
static const uint8_t str2[] = {18,3,'R',0,'A',0,'M',0,'H',0,'E',0,'L',0,'L',0,'O',0};
static const uint8_t str3[] = {10,3,'0',0,'0',0,'0',0,'1',0};

/* ---- control transfer state ---- */
static const uint8_t *tx_ptr;
static uint32_t tx_remain;
static uint8_t tx_tog;          /* next IN data toggle: TOG or 0 */
static uint8_t pending_addr;    /* SET_ADDRESS deferred to status done */
static uint8_t have_pending_addr;
static uint8_t configured;

static void ep0_send_chunk(void) {
    uint32_t n = tx_remain > 64u ? 64u : tx_remain;
    for (uint32_t i = 0; i < n; i++) ep0buf[i] = tx_ptr[i];
    tx_ptr += n; tx_remain -= n;
    U_EP0_TXLEN = (uint16_t)n;
    U_EP0_TXC = (uint8_t)(tx_tog | RES_ACK);
    tx_tog ^= TOG;
}
static void ep0_status_in(void) {   /* zero-length DATA1 status stage */
    tx_ptr = dev_desc; tx_remain = 0; tx_tog = TOG;
    ep0_send_chunk();
}
static void ep0_stall(void) {
    U_EP0_TXC = (uint8_t)(TOG | RES_STALL);
    U_EP0_RXC = (uint8_t)(TOG | RES_STALL);
}

static void handle_setup(void) {
    uint8_t bm = ep0buf[0], req = ep0buf[1];
    uint16_t wValue = ep0buf[2] | (ep0buf[3] << 8);
    uint16_t wLength = ep0buf[6] | (ep0buf[7] << 8);
    /* RX: ACK next OUT (status/data), toggle DATA1 */
    U_EP0_RXC = (uint8_t)(TOG | RES_ACK);
    if ((bm & 0x60u) != 0) { ep0_stall(); return; }  /* class/vendor: stall */
    switch (req) {
    case 6: { /* GET_DESCRIPTOR */
        const uint8_t *d = 0; uint32_t len = 0;
        switch (wValue >> 8) {
        case 1: d = dev_desc; len = sizeof dev_desc; break;
        case 2: d = cfg_desc; len = sizeof cfg_desc; break;
        case 3:
            switch (wValue & 0xFF) {
            case 0: d = str0; len = sizeof str0; break;
            case 1: d = str1; len = sizeof str1; break;
            case 2: d = str2; len = sizeof str2; break;
            case 3: d = str3; len = sizeof str3; break;
            }
            break;
        }
        if (!d) { ep0_stall(); return; }
        if (len > wLength) len = wLength;
        tx_ptr = d; tx_remain = len; tx_tog = TOG;
        ep0_send_chunk();
        break;
    }
    case 5: /* SET_ADDRESS */
        pending_addr = (uint8_t)(wValue & 0x7F);
        have_pending_addr = 1;
        ep0_status_in();
        break;
    case 9: /* SET_CONFIGURATION */
        configured = (uint8_t)wValue;
        ep0_status_in();
        break;
    case 8: /* GET_CONFIGURATION */
        ep0buf[0] = configured;
        tx_ptr = ep0buf; tx_remain = 1; tx_tog = TOG;
        /* copy via chunk sender reads ep0buf into itself: safe byte-wise */
        U_EP0_TXLEN = 1; U_EP0_TXC = (uint8_t)(TOG | RES_ACK);
        tx_remain = 0;
        break;
    case 0: /* GET_STATUS */
        ep0buf[0] = 0; ep0buf[1] = 0;
        U_EP0_TXLEN = 2; U_EP0_TXC = (uint8_t)(TOG | RES_ACK);
        tx_remain = 0;
        break;
    case 1: case 3: /* CLEAR/SET_FEATURE: accept */
        ep0_status_in();
        break;
    default:
        ep0_stall();
        break;
    }
}

static void usb_init(void) {
    REG32(RCC_HBPCENR) |= (1u << 11);        /* USBHSEN */
    U_CTRL = 6;                              /* RESET_SIE | CLR_ALL (stock) */
    delay_n(200000u);
    U_CTRL = 2;                              /* DMA_EN (stock clears bit2) */
    U_HOSTCTRL = 0x10;                       /* PHY suspend release (stock) */
    U_DEV_AD = 0;
    U_CTRL = 0x29;                           /* DEV_PU_EN|INT_BUSY|DMA_EN */
    U_INT_EN = 0x27;                         /* stock interrupt enables */
    U_EPCFG = 0x00190017u;                   /* stock EP config word */
    REG32(USB + 0x14) = 0;
    REG32(USB + 0x18) = 0;
    U_EP0_DMA = (uint32_t)ep0buf;
    U_EP0_MAX = 64;
    U_EP0_TXLEN = 0;
    U_EP0_TXC = RES_NAK;
    U_EP0_RXC = RES_ACK;                     /* accept SETUP/OUT */
    U_INT_FG = 0xFF;                         /* clear all flags */
    delay_n(200000u);
    U_CTRL = 0x39;                           /* stock final |= 0x10 */
}

int main(void) {
    led_init();
    usb_init();
    uint32_t blink = 0;
    int led_on = 1;
    for (;;) {
        uint8_t fg = U_INT_FG;
        if (fg & 0x01u) {                    /* bus reset */
            U_INT_FG = 0x01;
            U_DEV_AD = 0;
            configured = 0; have_pending_addr = 0; tx_remain = 0;
            U_EP0_TXLEN = 0;
            U_EP0_TXC = RES_NAK;
            U_EP0_RXC = RES_ACK;
            leds(1); led_on = 1;
        }
        if (fg & 0x02u) {                    /* transfer complete */
            uint8_t st = U_INT_ST;
            U_INT_FG = 0x02;
            uint8_t token = (st >> 4) & 0x3u;
            uint8_t ep = st & 0x0Fu;
            if (ep == 0) {
                if (token == 3) {            /* SETUP */
                    handle_setup();
                } else if (token == 2) {     /* IN complete */
                    if (have_pending_addr) {
                        U_DEV_AD = pending_addr;
                        have_pending_addr = 0;
                    } else if (tx_remain > 0) {
                        ep0_send_chunk();
                    } else {
                        U_EP0_TXC = RES_NAK;
                    }
                } else if (token == 0) {     /* OUT complete: re-arm */
                    U_EP0_RXC = (uint8_t)(TOG | RES_ACK);
                }
            }
        }
        if (++blink > 4000000u) {            /* slow LED heartbeat */
            blink = 0; led_on = !led_on; leds(led_on);
        }
    }
}
