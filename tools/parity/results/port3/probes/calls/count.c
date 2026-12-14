#include <stdlib.h>
#include <stdio.h>
#include <stdatomic.h>
extern void *__libc_malloc(size_t);
extern void *__libc_realloc(void *,size_t);
extern void *__libc_calloc(size_t,size_t);
static _Atomic unsigned long n,bytes;
static void add(size_t size){atomic_fetch_add_explicit(&n,1,memory_order_relaxed);atomic_fetch_add_explicit(&bytes,size,memory_order_relaxed);}
void *malloc(size_t size){add(size);return __libc_malloc(size);}
void *calloc(size_t m, size_t size){add(m*size);return __libc_calloc(m,size);}
void *realloc(void *ptr,size_t size){add(size);return __libc_realloc(ptr,size);}
__attribute__((destructor)) static void report(void){fprintf(stderr,"%lu %lu\n",n,bytes);}
