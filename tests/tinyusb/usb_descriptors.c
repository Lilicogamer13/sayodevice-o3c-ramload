
#include "tusb.h"
#define USB_VID 0x2525
#define USB_PID 0x2626
static tusb_desc_device_t const desc_device = {
  .bLength = sizeof(tusb_desc_device_t), .bDescriptorType = TUSB_DESC_DEVICE,
  .bcdUSB = 0x0200, .bDeviceClass = 0, .bDeviceSubClass = 0, .bDeviceProtocol = 0,
  .bMaxPacketSize0 = CFG_TUD_ENDPOINT0_SIZE, .idVendor = USB_VID, .idProduct = USB_PID,
  .bcdDevice = 0x0100, .iManufacturer = 0x01, .iProduct = 0x02, .iSerialNumber = 0x03,
  .bNumConfigurations = 0x01
};
uint8_t const * tud_descriptor_device_cb(void){ return (uint8_t const*)&desc_device; }
#define CONFIG_TOTAL_LEN (TUD_CONFIG_DESC_LEN + TUD_HID_INOUT_DESC_LEN)
#define EPNUM_HID 0x01
static uint8_t const desc_hid_report[] = { TUD_HID_REPORT_DESC_GENERIC_INOUT(64) };
uint8_t const * tud_hid_descriptor_report_cb(uint8_t itf){(void)itf; return desc_hid_report;}
static uint8_t const desc_configuration[] = {
  TUD_CONFIG_DESCRIPTOR(1, 1, 0, CONFIG_TOTAL_LEN, 0x00, 100),
  TUD_HID_INOUT_DESCRIPTOR(0, 4, HID_ITF_PROTOCOL_NONE, sizeof(desc_hid_report), EPNUM_HID, 0x80|EPNUM_HID, 64, 1)
};
uint8_t const * tud_descriptor_configuration_cb(uint8_t index){(void)index; return desc_configuration;}
static char const* string_desc_arr[] = {
  (const char[]){0x09,0x04}, "Lio", "ThisIsCustom", "0001", "HID"
};
static uint16_t _desc_str[32];
uint16_t const* tud_descriptor_string_cb(uint8_t index, uint16_t langid){
  (void)langid; uint8_t chr_count;
  if(index==0){ memcpy(&_desc_str[1], string_desc_arr[0], 2); chr_count=1; }
  else {
    if(index>=sizeof(string_desc_arr)/sizeof(string_desc_arr[0])) return NULL;
    const char* str=string_desc_arr[index]; chr_count=(uint8_t)strlen(str);
    if(chr_count>31) chr_count=31;
    for(uint8_t i=0;i<chr_count;i++) _desc_str[1+i]=str[i];
  }
  _desc_str[0]=(uint16_t)((TUSB_DESC_STRING<<8)|(2*chr_count+2));
  return _desc_str;
}
