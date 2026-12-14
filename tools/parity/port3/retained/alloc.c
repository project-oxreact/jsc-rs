// SPDX-License-Identifier: BSD-3-Clause
// Linux/glibc diagnostic interposer. Count requested bytes, not live heap.
// Never preload this in a timed sample.
#include <stdatomic.h>
#include <stdio.h>
#include <stdlib.h>

extern void *__libc_malloc(size_t);
extern void *__libc_calloc(size_t, size_t);
extern void *__libc_realloc(void *, size_t);
static atomic_ulong requests, bytes;

static void count(size_t n)
{
    atomic_fetch_add_explicit(&requests, 1, memory_order_relaxed);
    atomic_fetch_add_explicit(&bytes, n, memory_order_relaxed);
}

void *malloc(size_t n)
{
    count(n);
    return __libc_malloc(n);
}

void *calloc(size_t n, size_t width)
{
    count(n * width);
    return __libc_calloc(n, width);
}

void *realloc(void *p, size_t n)
{
    count(n);
    return __libc_realloc(p, n);
}

__attribute__((destructor)) static void report(void)
{
    fprintf(stderr, "allocation requests=%lu bytes=%lu\n",
        atomic_load(&requests), atomic_load(&bytes));
}
