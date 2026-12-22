#pragma once
#include <stddef.h>
#include <stdarg.h>
static inline int printf(const char*f,...){(void)f;return 0;}
static inline int snprintf(char*b,size_t n,const char*f,...){(void)b;(void)n;(void)f;return 0;}
static inline int vsnprintf(char*b,size_t n,const char*f,va_list a){(void)b;(void)n;(void)f;(void)a;return 0;}
