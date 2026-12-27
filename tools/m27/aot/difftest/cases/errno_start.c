// difftest: flags=-O1
// main starts with errno 0 (C standard). The runtime looks for its watch file in a constructor before that and left ENOENT.
#include <errno.h>
#include <stdio.h>
int main(void) {
  int start = errno;
  printf("errno at the start of main: %d\n", start);
}
