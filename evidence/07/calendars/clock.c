// SPDX-License-Identifier: BSD-3-Clause
// Test process only. Override civil time while preserving monotonic timers.
#define _GNU_SOURCE
#include <stdlib.h>
#include <time.h>
#include <sys/syscall.h>
#include <sys/time.h>
#include <unistd.h>

int clock_gettime(clockid_t id, struct timespec *t) {
    const char *value = getenv("FIXED_UNIX_SECONDS");
    if (id != CLOCK_REALTIME || !value)
        return syscall(SYS_clock_gettime, id, t);
    t->tv_sec = strtoll(value, NULL, 10);
    t->tv_nsec = 123456789;
    return 0;
}

int gettimeofday(struct timeval *t, void *zone) {
    struct timespec now;
    if (clock_gettime(CLOCK_REALTIME, &now))
        return -1;
    t->tv_sec = now.tv_sec;
    t->tv_usec = now.tv_nsec / 1000;
    return 0;
}
