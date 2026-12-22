
#include <stdint.h>
#include <string.h>
#include "tusb.h"
__attribute__((naked, section(".text.start"), used))
void _start(void){
  __asm__ volatile(
    "la sp, _stack_top\n"
    "la t0, _bss_start\n la t1, _bss_end\n"
    "1: bgeu t0,t1,2f\n sw zero,0(t0)\n addi t0,t0,4\n j 1b\n"
    "2: call main\n 3: j 3b\n");
}
/* minimal libc bits clang/TinyUSB may emit */
void* memcpy(void* d,const void* s,size_t n){uint8_t*a=d;const uint8_t*b=s;while(n--)*a++=*b++;return d;}
void* memset(void* d,int v,size_t n){uint8_t*a=d;while(n--)*a++=(uint8_t)v;return d;}
void* memmove(void* d,const void* s,size_t n){uint8_t*a=d;const uint8_t*b=s;
  if(a<b){while(n--)*a++=*b++;}else{a+=n;b+=n;while(n--)*--a=*--b;}return d;}
size_t strlen(const char* s){size_t n=0;while(s[n])n++;return n;}
int memcmp(const void* a,const void* b,size_t n){const uint8_t*x=a,*y=b;
  while(n--){if(*x!=*y)return *x-*y;x++;y++;}return 0;}
/* SysTick poll for ms tick (stock clock left running by stub; approx ok) */
#define SYSTICK_CTLR (*(volatile uint32_t*)0xE000F000u)
#define SYSTICK_SR   (*(volatile uint32_t*)0xE000F004u)
#define SYSTICK_CNT  (*(volatile uint32_t*)0xE000F008u)
#define SYSTICK_CMP  (*(volatile uint32_t*)0xE000F010u)
static volatile uint32_t ms_ticks;
uint32_t tusb_time_millis_api(void){
  if(SYSTICK_SR & 1u){ SYSTICK_SR=0; ms_ticks++; }
  return ms_ticks;
}
uint16_t tud_hid_get_report_cb(uint8_t itf,uint8_t rid,hid_report_type_t t,uint8_t* b,uint16_t n){
  (void)itf;(void)rid;(void)t;(void)b;(void)n; return 0; }
void tud_hid_set_report_cb(uint8_t itf,uint8_t rid,hid_report_type_t t,uint8_t const* b,uint16_t n){
  (void)itf;(void)rid;(void)t;
  if(tud_hid_ready()) tud_hid_report(0,b,n); /* echo OUT -> IN */
}
void main(void){
  SYSTICK_CTLR=0; SYSTICK_SR=0; SYSTICK_CNT=0; SYSTICK_CMP=144000-1; SYSTICK_CTLR=0xF;
  tusb_init();
  for(;;){
    /* Polling IRQ: stub disabled PFIC, clocks/PHY left as stock set them */
    if(*(volatile uint8_t*)0x4002340Au) tud_int_handler(0);
    tud_task();
  }
}
