
#pragma once
#include <stdint.h>
/* Minimal CH32V30x shim: only what TinyUSB usbhs_v1 DCD needs.
   USBHS base 0x40023400 verified in stock Sayo firmware scan.
   Layout offsets from TinyUSB wch_usbhs_v1_reg.h. */
typedef struct {
  volatile uint8_t CONTROL;    /* 0x00 */
  volatile uint8_t HOST_CTRL;  /* 0x01 */
  volatile uint8_t INT_EN;     /* 0x02 */
  volatile uint8_t DEV_AD;     /* 0x03 */
  volatile uint16_t FRAME_NO;  /* 0x04 */
  volatile uint8_t SUSPEND;    /* 0x06 */
  volatile uint8_t RESERVED0;  /* 0x07 */
  volatile uint8_t SPEED_TYPE; /* 0x08 */
  volatile uint8_t MIS_ST;     /* 0x09 */
  volatile uint8_t INT_FG;     /* 0x0A */
  volatile uint8_t INT_ST;     /* 0x0B */
  volatile uint16_t RX_LEN;    /* 0x0C */
  volatile uint16_t RESERVED1; /* 0x0E */
  volatile uint32_t ENDP_CONFIG; /* 0x10 */
  volatile uint32_t ENDP_TYPE;   /* 0x14 */
  volatile uint32_t BUF_MODE;    /* 0x18 */
  volatile uint32_t UEP0_DMA;    /* 0x1C */
  volatile uint32_t UEP1_RX_DMA; /* 0x20, RX DMA ep n at 0x1C+4n */
  uint32_t _pad1[13];            /* 0x24..0x57 */
  volatile uint32_t UEP0_TX_DMA; /* 0x58 */
  volatile uint32_t UEP1_TX_DMA; /* 0x5C, TX DMA ep n at 0x58+4n */
  uint32_t _pad2[14];            /* 0x60..0x97 */
  volatile uint16_t UEP0_MAX_LEN;/* 0x98 */
  uint8_t _pad3[62];             /* ..0xD7 */
  volatile uint16_t UEP0_TX_LEN; /* 0xD8 */
  volatile uint8_t UEP0_TX_CTRL; /* 0xDA */
  volatile uint8_t UEP0_RX_CTRL; /* 0xDB */
} USBHSD_TypeDef;
#define USBHS_BASE 0x40023400u
#define USBHSD ((USBHSD_TypeDef*)USBHS_BASE)
#define USBHS_IRQn 85
/* Polling design: PFIC stays disabled (stub cleanup disabled it),
   main loop calls tud_int_handler(0) when INT_FG set. No-op on purpose. */
static inline void NVIC_EnableIRQ(int irq){(void)irq;}
static inline void NVIC_DisableIRQ(int irq){(void)irq;}
