// difftest: flags=-O1 xlib=errno_refused_lib.c:liberef.dylib
// main starts with errno 0 also where the runtime's constructor is refused the console (another user, a sandbox; here the
// library, which starts first, takes the right to open files away).
#include <errno.h>
#include <stdio.h>
int lib_here(void);
int main(void) {
  int start = errno;
  printf("errno at the start of main: %d, library %d\n", start, lib_here());
}
