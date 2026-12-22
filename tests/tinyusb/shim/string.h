#pragma once
#include <stddef.h>
void* memcpy(void*,const void*,size_t); void* memset(void*,int,size_t);
void* memmove(void*,const void*,size_t); size_t strlen(const char*);
int memcmp(const void*,const void*,size_t);
static inline char* strcpy(char*d,const char*s){char*r=d;while((*d++=*s++));return r;}
static inline int strcmp(const char*a,const char*b){while(*a&&*a==*b){a++;b++;}return (unsigned char)*a-(unsigned char)*b;}
