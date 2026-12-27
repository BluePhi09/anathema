#include <sys/resource.h>
#ifndef RLIMIT_NOFILE
#define RLIMIT_NOFILE 8
#endif
int lib_here(void) { return 1; }
__attribute__((constructor)) static void no_more_files(void) {
  struct rlimit l;
  getrlimit(RLIMIT_NOFILE, &l);
  l.rlim_cur = 3;
  setrlimit(RLIMIT_NOFILE, &l);
}
