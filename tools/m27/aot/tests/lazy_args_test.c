// The first call through a slot of a lazily loaded library (macOS 27 `-lazy-l`): the linker's helper saves x0 and x1
// only and calls `_dyld_lazy_load`, which keeps every other argument register. Bridged as a plain call it came back
// with x2, x3 and v0..v3 overwritten: 27.3's xpcproxy lost the out pointer of xpc_support_copy_bundle_path and
// aborted, so no login item and no agent inside an app bundle ever started. The second call was always right.
#include <CoreGraphics/CoreGraphics.h>
#include <stdio.h>
#include <string.h>
#include <zlib.h>
int main(void) {
  for (int i = 0; i < 2; i++) {
    Bytef in[200], out[300];
    uLongf n = sizeof out;
    memset(in, 'a', sizeof in);
    int r = compress2(out, &n, in, sizeof in, 9); // x2, x3, x4
    printf("compress2 %d, %lu bytes\n", r, (unsigned long)n);
  }
  for (int i = 0; i < 2; i++) {
    CGPathRef p = CGPathCreateWithRect(CGRectMake(1.5, 2.5, 30.5, 40.5), NULL); // v0..v3
    CGRect b = CGPathGetBoundingBox(p);
    printf("path %g %g %g %g\n", b.origin.x, b.origin.y, b.size.width, b.size.height);
  }
  return 0;
}
