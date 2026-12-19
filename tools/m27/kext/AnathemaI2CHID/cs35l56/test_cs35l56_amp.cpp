// g++ -std=gnu++17 -fsanitize=address,undefined test_cs35l56_amp.cpp -o /tmp/t && /tmp/t [amp1.bin amp2.bin amp3.bin amp4.bin]
// A model of one CS35L56 on I2C: registers by byte address, the ROM firmware's algorithm list in XM, mailbox that clears,
// a record of every write in order.
#include "cs35l56_amp.h"
#include <algorithm>
#include <cassert>
#include <cstdio>
#include <cstring>
#include <map>
#include <set>
#include <vector>
using namespace cs35l56;

static void put16(std::vector<uint8_t> &v, uint16_t x) { v.push_back(uint8_t(x)); v.push_back(uint8_t(x >> 8)); }
static void put32(std::vector<uint8_t> &v, uint32_t x) { for (int i = 0; i < 4; ++i) v.push_back(uint8_t(x >> (8 * i))); }
static void be(std::vector<uint8_t> &v, uint32_t x) { for (int i = 3; i >= 0; --i) v.push_back(uint8_t(x >> (8 * i))); }

struct Chip {
    std::map<uint32_t, uint32_t> r;
    std::vector<uint8_t> xm;                  // bytes at kXmUnpacked24
    bool ready = true, responds = true, hasResetPin = true, mboxStuck = false;
    unsigned resets = 0, haloAfter = 2, haloReads = 0;
    struct W { uint32_t reg; unsigned len; bool block; };
    std::vector<W> writes;
    std::vector<uint32_t> mboxes;
    bool tripAfterPlay = false;

    Chip() { r[kDevId] = 0x35A56; r[kRevId] = 0xB2; r[kFwVer] = 0x30010; r[kVolumeReg] = 0; r[kMuteReg] = 0; }
    void setAlgs(const std::vector<uint32_t> &ids) {
        xm.clear();
        for (int i = 0; i < 10; ++i) be(xm, i == 9 ? uint32_t(ids.size()) : 0x100 + i);
        for (size_t i = 0; i < ids.size(); ++i) { be(xm, ids[i]); be(xm, 0x01000000); be(xm, 0x100 + 0x40 * i); be(xm, 0x40); be(xm, 0x80 + 0x40 * i); be(xm, 0x40); }
        be(xm, kAlgListEnd);
    }
    bool haveResetPin() { return hasResetPin; }
    void resetPin(bool a) { if (a) { ++resets; responds = true; } }
    void sleepUs(unsigned) {}
    bool read(uint32_t reg, uint32_t &v) {
        if (!responds) return false;
        if (reg == kHaloState) { v = ++haloReads > haloAfter ? kHaloBootDone : kHaloShutdown; return true; }
        v = r[reg]; return true;
    }
    bool write(uint32_t reg, uint32_t v) {
        if (!responds) return false;
        writes.push_back({reg, 4, false});
        if (reg == kVirtualMbox1) { mboxes.push_back(v); r[reg] = mboxStuck ? v : 0;
            if (v == MboxAudioPlay && tripAfterPlay) r[kProtectionStatus] |= 2;
            return true; }
        r[reg] = v; return true;
    }
    bool readBlock(uint32_t reg, uint8_t *b, uint32_t n) {
        if (!responds || reg < kXmUnpacked24 || reg - kXmUnpacked24 + n > xm.size()) return false;
        memcpy(b, xm.data() + (reg - kXmUnpacked24), n); return true;
    }
    bool writeBlock(uint32_t reg, const uint8_t *, uint32_t n) { if (!responds) return false; writes.push_back({reg, n, true}); return true; }
};

static std::vector<uint8_t> tiny(const char *name, uint32_t alg = 0x9f206) {
    std::vector<uint8_t> v = {'W', 'M', 'D', 'R'}; put32(v, 16); put32(v, 0); put32(v, 0);
    size_t n = strlen(name) + 1;
    put16(v, 0); put16(v, kName); put32(v, 0); put32(v, 0); put32(v, 0); put32(v, uint32_t(n));
    for (size_t i = 0; i < n; ++i) v.push_back(uint8_t(name[i]));
    while (v.size() % 4) v.push_back(0);
    put16(v, 0x10); put16(v, kHaloXmPacked); put32(v, alg); put32(v, 0); put32(v, 0); put32(v, 12);
    for (int i = 0; i < 12; ++i) v.push_back(uint8_t(i));
    return v;
}
static const char *kName1 = "C:\\ProductSetting\\ASUS\\Zenbook\\UM5606\\Tuning_Release\\08212024\\init\\Right_Tweeter (1)-init.bin";

int main(int argc, char **argv) {
    auto t = tiny(kName1);
    Options mute;                       // load only
    { Chip c; c.setAlgs({0x9f206, 0x9f222}); Amp<Chip> a(c, 1);
      assert(a.bringUp(t.data(), t.size(), mute) == Step::Ok && c.resets == 0 && !a.info.resetUsed);
      assert(a.info.algs == 2 && a.info.tuningWrites == 1);
      // before the tuning block: mailbox prevent-hibernate, mute, volume -40 dB; after: reinit, and no play
      assert(c.mboxes.size() == 2 && c.mboxes[0] == MboxPreventHibernate && c.mboxes[1] == MboxAudioReinit);
      assert((c.r[kMuteReg] & 1) == 1 && volumeFrom(c.r[kVolumeReg]) == -160);
      size_t blk = 0; while (!c.writes[blk].block) ++blk;
      assert(c.writes[blk].reg == ((kXmPacked + 0x100 * 3) & ~3u) + 0 + 0x10 && c.writes[blk].len == 12);
      for (size_t i = 0; i < blk; ++i) assert(c.writes[i].reg != kAsp1Enables1);
      for (auto &w : c.writes) assert(w.reg != kAsp1Enables1 && w.reg != kAsp1Control1);   // no ASP touch when not playing
      assert(std::count(c.mboxes.begin(), c.mboxes.end(), MboxAudioPlay) == 0); }

    Options play; play.play = true; play.volumeQ2 = 40 * 4;       // asks for +40 dB
    { Chip c; c.setAlgs({0x9f206}); Amp<Chip> a(c, 1);
      assert(a.bringUp(t.data(), t.size(), play) == Step::Ok);
      assert(volumeFrom(c.r[kVolumeReg]) == kMaxVolumeQ2);       // clamped to -30 dB
      assert(c.r[kMuteReg] == 0 && c.mboxes.back() == MboxAudioPlay);
      assert(c.r[kAsp1Data5] == 0x18 && c.r[kAsp1Tx4In] == 0x28 && c.r[kAsp1Control2] == 0x20200200);
      assert(c.r[kAsp1Enables1] == ((1u << kRx1En) | (1u << kRx2En) | (1u << kTx1En)));
      // the mute is cleared last, after the stream and the protection check
      assert(c.writes.back().reg == kMuteReg);
      assert(a.pause() && c.mboxes.back() == MboxAudioPause && (c.r[kMuteReg] & 1)); }
    { Chip c; c.setAlgs({0x9f206}); c.tripAfterPlay = true; Amp<Chip> a(c, 1);
      assert(a.bringUp(t.data(), t.size(), play) == Step::ProtectionTripped && c.mboxes.back() == MboxAudioPause && (c.r[kMuteReg] & 1)); }

    // identity and state gates: nothing written when they fail
    auto noWrites = [](Chip &c) { assert(c.writes.empty()); (void)c; };
    { Chip c; c.setAlgs({0x9f206}); c.r[kDevId] = 0x35A63; Amp<Chip> a(c, 1); assert(a.bringUp(t.data(), t.size(), mute) == Step::WrongDevice); noWrites(c); }
    { Chip c; c.setAlgs({0x9f206}); c.r[kRevId] = 0xA0; Amp<Chip> a(c, 1); assert(a.bringUp(t.data(), t.size(), mute) == Step::WrongRevision); noWrites(c); }
    { Chip c; c.setAlgs({0x9f206}); c.r[kRestrictSts1] = 2; Amp<Chip> a(c, 1); assert(a.bringUp(t.data(), t.size(), mute) == Step::Restricted); noWrites(c); }
    { Chip c; c.setAlgs({0x9f206}); c.haloAfter = 1000000; Amp<Chip> a(c, 1); assert(a.bringUp(t.data(), t.size(), mute) == Step::NotBooted); noWrites(c); }
    // bare ROM (PROTECTION_STATUS bit 0, as on the Zenbook): nothing is written at all
    { Chip c; c.setAlgs({0x9f206}); c.r[kProtectionStatus] = kFirmwareMissing; Amp<Chip> a(c, 1); assert(a.bringUp(t.data(), t.size(), mute) == Step::FirmwareMissing); noWrites(c); }
    // the reset line is used only when the chip is silent
    { Chip c; c.setAlgs({0x9f206}); c.responds = false; Amp<Chip> a(c, 1); assert(a.bringUp(t.data(), t.size(), mute) == Step::Ok && c.resets == 1 && a.info.resetUsed); }
    { Chip c; c.responds = false; c.hasResetPin = false; Amp<Chip> a(c, 1); assert(a.bringUp(t.data(), t.size(), mute) == Step::NoDevice); }
    // wrong tuning file: another laptop, another amp, an algorithm the chip does not list, a damaged file
    { Chip c; c.setAlgs({0x9f206}); Amp<Chip> a(c, 1); auto o = tiny("C:\\X\\UM9999\\Right_Tweeter-init.bin");
      assert(a.bringUp(o.data(), o.size(), mute) == Step::WrongTuning); noWrites(c); }
    { Chip c; c.setAlgs({0x9f206}); Amp<Chip> a(c, 2); assert(a.bringUp(t.data(), t.size(), mute) == Step::WrongTuning); noWrites(c); }   // Right_Tweeter file on the woofer
    // algorithms the ROM does not list are skipped (as Linux cs_dsp does), the rest is written
    { auto t2 = t; put16(t2, 0x10); put16(t2, kHaloXmPacked); put32(t2, 0x777); put32(t2, 0); put32(t2, 0); put32(t2, 12); for (int i = 0; i < 12; ++i) t2.push_back(uint8_t(i));
      Chip c; c.setAlgs({0x9f206}); Amp<Chip> a(c, 1); Step r = a.bringUp(t2.data(), t2.size(), mute);
      assert(r == Step::Ok && a.info.skipped == 1 && a.info.skippedAlg[0] == 0x777 && a.info.tuningWrites == 1); }
    // none of the file's algorithms in the ROM: nothing to load, refused with no writes
    { Chip c; c.setAlgs({0x123456}); Amp<Chip> a(c, 1); assert(a.bringUp(t.data(), t.size(), mute) == Step::TuningFailed); noWrites(c); }
    { Chip c; c.setAlgs({0x9f206}); Amp<Chip> a(c, 1); assert(a.bringUp(t.data(), t.size() - 1, mute) == Step::TuningFailed && a.planResult == Plan::BadFile); noWrites(c); }
    { Chip c; c.setAlgs({0x9f206}); c.xm.back() ^= 0xff; Amp<Chip> a(c, 1); assert(a.bringUp(t.data(), t.size(), mute) == Step::AlgListFailed && a.listResult == ListResult::BadEnd); noWrites(c); }
    { Chip c; c.setAlgs({0x9f206}); c.xm[39] = 0; Amp<Chip> a(c, 1); assert(a.bringUp(t.data(), t.size(), mute) == Step::AlgListFailed && a.listResult == ListResult::BadCount); noWrites(c); }
    { Chip c; c.setAlgs({0x9f206}); c.mboxStuck = true; Amp<Chip> a(c, 1); assert(a.bringUp(t.data(), t.size(), mute) == Step::MboxFailed); }
    assert(volumeBits(-160) == 0xD800 && volumeFrom(0xD800) == -160 && volumeFrom(volumeBits(48)) == 48);
    assert(Amp<Chip>::clampVolume(-1000) == kVolMin && Amp<Chip>::clampVolume(-130) == -130);

    // real tuning files, one per amp, through the model with an algorithm list built from each file
    for (int i = 1; i < argc; ++i) {
        FILE *fp = fopen(argv[i], "rb"); assert(fp);
        std::vector<uint8_t> b(1 << 20); b.resize(fread(b.data(), 1, b.size(), fp)); fclose(fp);
        std::set<uint32_t> ids;
        forEachBlock(b.data(), b.size(), [&](const Block &k) { if (k.type < 0xf000 && k.alg) ids.insert(k.alg); return true; });
        Chip c; c.setAlgs(std::vector<uint32_t>(ids.begin(), ids.end()));
        Amp<Chip> a(c, unsigned(i));
        Step st = a.bringUp(b.data(), b.size(), mute);
        assert(st == Step::Ok && a.info.tuningWrites == 34 && a.info.algs == ids.size());
        for (auto &w : c.writes) if (w.block) assert(dspMemory(w.reg, w.len));
        printf("%s: loaded (34 writes, %zu algorithms), muted, not playing\n", argv[i], ids.size());
        // the same file on the wrong amp is refused
        Chip d; d.setAlgs(std::vector<uint32_t>(ids.begin(), ids.end())); Amp<Chip> wrong(d, unsigned(i % 4 + 1));
        assert(wrong.bringUp(b.data(), b.size(), mute) == Step::WrongTuning && d.writes.empty());
    }
    puts("cs35l56 amp: all passed");
}
