// difftest: flags=-O1
// arm64 pages are 16 KB, and programs have that number compiled in: Chromium asks for size + alignment - 1 rounded down
// to 16 KB and cuts the ends off, which only works if every mapping starts at a multiple of 16 KB.
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/mman.h>
#include <unistd.h>
#define PAGE 0x4000ul
static char *aligned(size_t size, size_t align) {
  size_t total = (size + align - 1) & ~(PAGE - 1);
  char *p = mmap(0, total, PROT_READ | PROT_WRITE, MAP_PRIVATE | MAP_ANON, -1, 0);
  if (p == MAP_FAILED) return 0;
  char *a = (char *)(((uintptr_t)p + align - 1) & -align);
  if (a != p) { if (munmap(p, a - p)) return 0; total -= a - p; }
  if (total != size && munmap(a + size, total - size)) return 0;
  return a;
}
int main(void) {
  int odd = 0, bad = 0, off = 0;
  for (int i = 0; i < 100; i++) {
    char *p = mmap(0, 4096, PROT_READ | PROT_WRITE, MAP_PRIVATE | MAP_ANON, -1, 0);
    odd += p == MAP_FAILED || (uintptr_t)p % PAGE; // kept, so that the next one starts behind it
    char *a = aligned(0x80000, i & 1 ? PAGE : 0x20000);
    if (a) memset(a, i, 0x80000); else bad++;
  }
  char name[] = "/tmp/mmap16k.XXXXXX";
  int fd = mkstemp(name);
  unlink(name);
  for (int i = 0; i < 0x8000; i += 4) write(fd, &i, 4);
  for (int i = 0; i < 20; i++) {
    int *p = mmap(0, 4096, PROT_READ | PROT_WRITE, i & 1 ? MAP_SHARED : MAP_PRIVATE, fd, PAGE);
    odd += p == MAP_FAILED || (uintptr_t)p % PAGE;
    off += p == MAP_FAILED || p[1] != (int)PAGE + 4;
  }
  // a fixed address stays what the program says, a wrong call stays an error
  char *r = mmap(0, 4 * PAGE, PROT_NONE, MAP_PRIVATE | MAP_ANON, -1, 0);
  char *f = mmap(r + PAGE, PAGE, PROT_READ | PROT_WRITE, MAP_PRIVATE | MAP_ANON | MAP_FIXED, -1, 0);
  if (f == r + PAGE) f[5] = 5;
  printf("not at 16 KB: %d, aligned maps that failed: %d, wrong contents: %d, fixed %d, no file %d\n", odd, bad, off, f == r + PAGE,
         mmap(0, PAGE, PROT_READ, MAP_PRIVATE, -1, 0) == MAP_FAILED);
}
