// difftest: flags=-O1
// errno belongs to the program: the runtime's own system calls must not show in it. Where a mapping for a JIT is refused
// (translated programs) the reason is EPERM; it once read as ENOENT, left by a file the runtime had looked for in the
// program's first call into a library, which was the __error() that asks for errno.
#include <errno.h>
#include <stdio.h>
#include <sys/mman.h>
#ifndef MAP_JIT
#define MAP_JIT 0x800
#endif
static int first;
__attribute__((constructor(101))) static void before_everything(void) {
  void *p = mmap(0, 0x4000, PROT_READ | PROT_WRITE | PROT_EXEC, MAP_PRIVATE | MAP_ANON | MAP_JIT, -1, 0);
  first = p == MAP_FAILED ? errno : 0;
}
int main(void) {
  if (first == 0 || first == EPERM) puts("mmap(MAP_JIT): given, or refused with EPERM");
  else printf("mmap(MAP_JIT): refused with errno %d\n", first);
}
