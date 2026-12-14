// plat_mem_readable() of runtime/platform/linux.c (win32.c on Windows) on ranges that wrap past 2^64, next to
// ordinary mapped, unmapped and partly mapped ranges. tests/mem_readable_check.py puts the production functions in
// place of the marker below, then builds and runs this file; it prints each mismatch and exits 1 on any.
#define _GNU_SOURCE   // process_vm_readv, as in linux.c
#include <stdint.h>
#include <stdio.h>
#include <string.h>
#ifdef _WIN32
#include <windows.h>
#else
#include <sys/mman.h>
#include <sys/uio.h>
#include <unistd.h>
#endif

/* @PRODUCTION@ */

// Two pages: the first readable, the second not.
static uint8_t *two_pages(void) {
#ifdef _WIN32
    uint8_t *p = VirtualAlloc(NULL, 8192, MEM_RESERVE | MEM_COMMIT, PAGE_READWRITE);
    DWORD old;
    if (!p || !VirtualProtect(p + 4096, 4096, PAGE_NOACCESS, &old)) return NULL;
#else
    uint8_t *p = mmap(NULL, 8192, PROT_READ | PROT_WRITE, MAP_PRIVATE | MAP_ANONYMOUS, -1, 0);
    if (p == MAP_FAILED || mprotect(p + 4096, 4096, PROT_NONE)) return NULL;
#endif
    memset(p, 0xa5, 4096);
    return p;
}

static int fails;
static void check(const char *what, uint64_t addr, uint64_t n, int want) {
    int got = plat_mem_readable(addr, n);
    if (got != want) {
        fails++;
        printf("%s: plat_mem_readable(%#llx, %#llx) = %d, want %d\n", what, (unsigned long long)addr,
               (unsigned long long)n, got, want);
    }
}

int main(void) {
    uint8_t *p = two_pages();
    if (!p) {
        printf("could not map the test pages\n");
        return 1;
    }
    uint64_t a = (uint64_t)(uintptr_t)p;

    check("mapped page", a, 4096, 1);
    check("mapped page, n 0", a, 0, 1);
    check("mapped byte", a + 100, 1, 1);
    check("into the unreadable page", a + 4000, 200, 0);
    check("unreadable page", a + 4096, 8, 0);
    check("null page", 0, 8, 0);

    check("wraps: mapped start, n all ones", a, UINT64_MAX, 0);
    check("wraps: mapped start, end just past 2^64", a, UINT64_MAX - a + 2, 0);
    check("wraps: last page, 2 pages", UINT64_MAX - 4095, 8192, 0);
    check("wraps: last byte, 2 bytes", UINT64_MAX, 2, 0);
    check("ends at 2^64", UINT64_MAX - 4095, 4096, 0);

    printf("%s\n", fails ? "FAIL" : "ok");
    return fails != 0;
}
