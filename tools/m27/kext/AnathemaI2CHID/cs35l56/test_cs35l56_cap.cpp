// the volume cap: -30 dB unless raised, never above -12 dB, never below -30 dB
#include <cassert>
#include <cstdio>
#include <cstdint>
#include <cstddef>
#include "cs35l56_amp.h"
using namespace cs35l56;
struct B { bool read(uint32_t, uint32_t &v) { v = 0; return true; } bool write(uint32_t, uint32_t) { return true; } void sleepUs(unsigned) {} };
int main() {
    assert(Amp<B>::clampVolume(-100) == -120);        // default cap -30 dB
    setMaxVolumeQ2(-96);  assert(Amp<B>::clampVolume(-50) == -96 && Amp<B>::clampVolume(-100) == -100);   // -24 dB
    setMaxVolumeQ2(-10);  assert(Amp<B>::clampVolume(0) == -48);                                           // ceiling -12 dB
    setMaxVolumeQ2(-200); assert(Amp<B>::clampVolume(0) == -120);                                          // never lower than -30 dB
    printf("cap: all passed\n");
}
