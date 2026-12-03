/* Copyright (c) 2026 tre4surehunter9
 * test_mremap: resizing mmap'd memory, as libwayland (its shared memory
 * pools) and musl's realloc use it:
 *  1. smaller: the end goes, the rest keeps its data;
 *  2. bigger in place when the pages after it are free (no MREMAP_MAYMOVE
 *     needed), ENOMEM when they aren't;
 *  3. bigger with MREMAP_MAYMOVE: moved, with its data, the old range gone,
 *     the new pages zero;
 *  4. a shared file mapping (a memfd) moved and grown: the new pages show
 *     the file, and writes through it reach the file;
 *  5. MREMAP_FIXED: moved where asked;
 *  6. what musl does with the main thread's stack (pthread_getattr_np
 *     grows it a page at a time until EFAULT) still works;
 *  7. realloc of a big block keeps its data. */
#define _GNU_SOURCE
#include <errno.h>
#include <pthread.h>
#include <setjmp.h>
#include <signal.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/mman.h>
#include <unistd.h>

#define PAGE 4096

static int failures;

static void check(int ok, const char *what) {
    if (!ok) {
        printf("FAILED: %s (errno %d)\n", what, errno);
        failures++;
    }
}

static sigjmp_buf jump;

static void on_segv(int sig) {
    (void)sig;
    siglongjmp(jump, 1);
}

/* Does touching p fault? */
static int faults(volatile char *p) {
    struct sigaction sa = {.sa_handler = on_segv}, old;
    sigaction(SIGSEGV, &sa, &old);
    int f = 0;
    if (sigsetjmp(jump, 1) == 0)
        (void)*p;
    else
        f = 1;
    sigaction(SIGSEGV, &old, NULL);
    return f;
}

static void fill(char *p, size_t n, int seed) {
    for (size_t i = 0; i < n; i++)
        p[i] = (char)(i * 7 + seed);
}

static int same(const char *p, size_t n, int seed) {
    for (size_t i = 0; i < n; i++)
        if (p[i] != (char)(i * 7 + seed))
            return 0;
    return 1;
}

int main(void) {
    /* 1. Smaller. */
    char *a = mmap(NULL, 4 * PAGE, PROT_READ | PROT_WRITE, MAP_PRIVATE | MAP_ANONYMOUS, -1, 0);
    fill(a, 4 * PAGE, 1);
    check(mremap(a, 4 * PAGE, 2 * PAGE, 0) == a, "smaller, in place");
    check(same(a, 2 * PAGE, 1), "the rest keeps its data");
    check(faults(a + 3 * PAGE), "the end is gone");

    /* 2. Bigger in place (the 2 pages after it are free now). */
    check(mremap(a, 2 * PAGE, 4 * PAGE, 0) == a, "bigger in place");
    check(same(a, 2 * PAGE, 1) && a[3 * PAGE] == 0, "old data kept, new pages zero");
    char *wall = mmap(a + 4 * PAGE, PAGE, PROT_READ, MAP_PRIVATE | MAP_ANONYMOUS | MAP_FIXED_NOREPLACE, -1, 0);
    check(wall == a + 4 * PAGE, "a mapping right after it");
    check(mremap(a, 4 * PAGE, 8 * PAGE, 0) == MAP_FAILED && errno == ENOMEM, "no room, no MAYMOVE: ENOMEM");

    /* 3. Bigger, moved. */
    fill(a, 4 * PAGE, 2);
    char *b = mremap(a, 4 * PAGE, 16 * PAGE, MREMAP_MAYMOVE);
    check(b != MAP_FAILED && b != a, "MREMAP_MAYMOVE: moved");
    check(same(b, 4 * PAGE, 2), "with its data");
    check(b[15 * PAGE] == 0 && (b[15 * PAGE] = 5, b[15 * PAGE] == 5), "the new pages: zero, writable");
    check(faults(a), "the old range is gone");
    munmap(wall, PAGE);
    munmap(b, 16 * PAGE);

    /* 4. A shared file mapping, grown (libwayland's wl_shm_pool.resize). */
    int fd = memfd_create("pool", MFD_CLOEXEC);
    check(fd >= 0 && ftruncate(fd, 2 * PAGE) == 0, "a memfd of 2 pages");
    char *s = mmap(NULL, 2 * PAGE, PROT_READ | PROT_WRITE, MAP_SHARED, fd, 0);
    check(s != MAP_FAILED, "mapped shared");
    fill(s, 2 * PAGE, 3);
    char *block = mmap(s + 2 * PAGE, PAGE, PROT_READ, MAP_PRIVATE | MAP_ANONYMOUS | MAP_FIXED_NOREPLACE, -1, 0);
    check(ftruncate(fd, 8 * PAGE) == 0, "the file grows to 8 pages");
    char tail[16];
    memset(tail, 'T', sizeof tail);
    check(pwrite(fd, tail, sizeof tail, 6 * PAGE) == sizeof tail, "written into its new part");
    char *s2 = mremap(s, 2 * PAGE, 8 * PAGE, MREMAP_MAYMOVE);
    check(s2 != MAP_FAILED, "mremap the shared mapping");
    check(same(s2, 2 * PAGE, 3), "its first pages kept");
    check(s2[6 * PAGE] == 'T' && s2[6 * PAGE + 15] == 'T', "the new pages show the file");
    s2[7 * PAGE] = 'W';
    char back = 0;
    check(pread(fd, &back, 1, 7 * PAGE) == 1 && back == 'W', "writes through it reach the file");
    if (block != MAP_FAILED)
        munmap(block, PAGE);
    munmap(s2, 8 * PAGE);
    close(fd);

    /* 5. MREMAP_FIXED. */
    char *c = mmap(NULL, 2 * PAGE, PROT_READ | PROT_WRITE, MAP_PRIVATE | MAP_ANONYMOUS, -1, 0);
    char *target = mmap(NULL, 8 * PAGE, PROT_NONE, MAP_PRIVATE | MAP_ANONYMOUS, -1, 0);
    fill(c, 2 * PAGE, 4);
    char *d = mremap(c, 2 * PAGE, 3 * PAGE, MREMAP_MAYMOVE | MREMAP_FIXED, target + 4 * PAGE);
    check(d == target + 4 * PAGE, "MREMAP_FIXED: where asked");
    check(same(d, 2 * PAGE, 4) && d[2 * PAGE] == 0, "with its data");
    check(mremap(d, PAGE, PAGE, MREMAP_FIXED, target) == MAP_FAILED && errno == EINVAL, "MREMAP_FIXED alone: EINVAL");
    munmap(target, 8 * PAGE);

    /* 6. The main thread's stack, measured as musl does. */
    pthread_attr_t attr;
    size_t size = 0;
    void *addr;
    check(pthread_getattr_np(pthread_self(), &attr) == 0 && pthread_attr_getstack(&attr, &addr, &size) == 0, "pthread_getattr_np");
    check(size >= 64 * 1024 && size <= 1024u * 1024 * 1024, "the stack's size is sane");

    /* 7. realloc of big blocks (mmap'd by musl). */
    size_t n = 1 << 20;
    char *r = malloc(n);
    fill(r, n, 5);
    r = realloc(r, 8 * n);
    check(r && same(r, n, 5), "realloc keeps the data");
    r = realloc(r, n / 2);
    check(r && same(r, n / 2, 5), "and smaller");
    free(r);

    if (failures) {
        printf("%d checks failed\n", failures);
        return 1;
    }
    printf("all checks passed\n");
    return 0;
}
