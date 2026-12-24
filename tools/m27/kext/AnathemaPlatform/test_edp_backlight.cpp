// host test for edp_backlight.h: clang++ -std=gnu++17 -o /tmp/te test_edp_backlight.cpp && /tmp/te
#include "edp_backlight.h"
#include <assert.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

/* The first extension block of real panels' EDIDs, from https://github.com/linuxhw/EDID, and what they say about the whole screen's
 * luminance. Zeros at the end are left out up to the checksum. */
struct PanelEdid { const char *panel; uint32_t nits; const char *block; uint8_t checksum; };
static const PanelEdid kPanels[] = {
    {"LEN8BAD, a Lenovo 83JN (OLED, 'LEN160WQ+')", 496,
     "02032300e3058000e60605018f6a01731a0000030b1e7800a08f016a0278000000008d", 0xb2},
    {"SDC41AF, an ASUS Zenbook S 16 (OLED): the CTA block sits in a DisplayID one", 400,
     "702079020020000c4c8300af410000000000210021001d480d9808400b080700eeea50ecd3b63d420b014554405ed06018102378"
     "260009070603000000500000220014e7f309853f0b63001f000700070717000700070081001f731a00000303307800a074026002"
     "78000000008de3058000e60605017460020000000000bf", 0x90},
    {"SDC420C, a brighter OLED, 2 extensions", 992,
     "702079020020000cba41590c420000000000180021001d740d6908800cd00700e57a5185a3b94a020a024554d063406600452378"
     "2600090600000000005000002200284d110d057f0c670007001f00cf079f0077000f004d110d857f0c670007001f00cf070f09e7"
     "080f0081000be3058000e6060501a08a0100000000005a", 0x90},
    {"SHP14D2, an LCD", 300,
     "02030f00e3058000e6060501535342", 0xaa},
};
/* an EDID of two blocks with that extension; only its count matters in the base block */
static void panel_edid(const PanelEdid &p, uint8_t e[256]) {
    memset(e, 0, 256);
    e[126] = 1;
    for (size_t i = 0, v; sscanf(p.block + 2 * i, "%2zx", &v) == 1; i++) e[128 + i] = (uint8_t)v;
    e[255] = p.checksum;
}

int main() {
    EdpBacklightCaps c;
    assert(!edp_caps(0x01, 0, &c) && !c.aux_set);                   // PWM pin only: not for the AUX path
    assert(edp_caps(0x06, 0, &c) && c.two_bytes && c.max == 0xffff);
    assert(edp_caps(0x02, 0, &c) && !c.two_bytes && c.max == 0xff);
    assert(edp_caps(0x02, 0x3000, &c) && c.max == 0xff);            // an 8 bit sink cannot take more
    assert(edp_caps(0x06, 0x3000, &c) && c.max == 0x3000);

    assert(edp_curve(0, 1024) == 0 && edp_curve(1024, 1024) == 65535 && edp_curve(2000, 1024) == 65535 && edp_curve(5, 0) == 0);
    // monotonic, every one of the 1025 positions, and below the straight line in the middle (gamma 2.2)
    uint32_t last = 0;
    for (uint32_t p = 0; p <= 1024; p++) { uint32_t v = edp_curve(p, 1024); assert(v >= last); last = v; }
    assert(edp_curve(512, 1024) < 65535 / 2 && edp_curve(512, 1024) > 65535 / 6);           // 0.5^2.2 = 0.2176
    assert(edp_curve(512, 1024) > 14000 && edp_curve(512, 1024) < 14500);
    assert(edp_curve(32, 1024) == edp_gamma_lut[1]);

    assert(edp_caps(0x06, 0, &c));
    assert(edp_level(&c, 0, 1024, 0) == 0 && edp_level(&c, 0, 1024, 100) == 0);                // off stays off
    assert(edp_level(&c, 1024, 1024, 0) == 0xffff);
    assert(edp_level(&c, 1, 1024, 0) <= 1);                                                    // an OLED dims to almost nothing
    assert(edp_level(&c, 1, 1024, 120) == 120);                                                // a panel that must stay lit
    assert(edp_level(&c, 1024, 1024, 120) == 0xffff);
    EdpBacklightCaps e8; assert(edp_caps(0x02, 0, &e8));
    assert(edp_level(&e8, 1024, 1024, 0) == 0xff && edp_level(&e8, 512, 1024, 0) >= 55 && edp_level(&e8, 512, 1024, 0) <= 56);

    EdpWrite w[4];
    size_t n = edp_enable_plan(&c, 0x1234, w);
    assert(n == 4 && w[0].address == 0x721 && w[0].byte == 0x06 && w[1].address == 0x722 && w[1].byte == 0x12 &&
           w[2].address == 0x723 && w[2].byte == 0x34 && w[3].address == 0x720 && w[3].byte == 1);
    n = edp_enable_plan(&e8, 0x56, w);
    assert(n == 3 && w[1].address == 0x722 && w[1].byte == 0x56 && w[2].address == 0x720);
    EdpWrite l[2];
    assert(edp_level_plan(&c, 0xabcd, l) == 2 && l[0].address == 0x722 && l[0].byte == 0xab && l[1].address == 0x723 && l[1].byte == 0xcd);
    assert(edp_level_plan(&e8, 0x77, l) == 1 && l[0].address == 0x722 && l[0].byte == 0x77);
    assert(edp_off_plan().address == 0x720 && edp_off_plan().byte == 0);

    // how bright a panel goes, from its EDID; a damaged, short or silent one says nothing
    uint8_t e[256];
    for (const PanelEdid &p : kPanels) {
        panel_edid(p, e);
        assert(edid_nits(e, 256) == p.nits && !edid_nits(e, 128) && !edid_nits(e, 255));
        e[140] ^= 1;
        assert(!edid_nits(e, 256));
        // no byte of it, however wrong, is followed out of the block
        for (int at = 128; at < 255; at++)
            for (int v = 0; v < 256; v += 5) {
                panel_edid(p, e);
                e[255] = (uint8_t)(e[255] + e[at] - v);
                e[at] = (uint8_t)v;
                uint8_t *exact = (uint8_t *)malloc(256);
                memcpy(exact, e, 256);
                edid_nits(exact, 256);
                free(exact);
            }
    }
    memset(e, 0, sizeof(e));
    assert(!edid_nits(e, 256));

    // the slider's top: 270 nits unless asked for more, never more than the panel says
    assert(edp_max_millinits(0, 0) == 270000 && edp_max_millinits(496, 0) == 270000 && edp_max_millinits(200, 0) == 200000);
    assert(edp_max_millinits(496, 400) == 400000 && edp_max_millinits(496, 600) == 496000 && edp_max_millinits(0, 400) == 270000);
    assert(edp_max_millinits(496, 100) == 100000 && edp_max_millinits(496, 1) == 50000);
    assert(edp_millinits(0, 1024, 270000) == 2000 && edp_millinits(1024, 1024, 270000) == 270000 && edp_millinits(9999, 1024, 270000) == 270000);
    for (uint32_t v = 1, last = 2000; v <= 1024; v++) { const uint32_t m = edp_millinits(v, 1024, 496000); assert(m >= last); last = m; }
    puts("edp_backlight: ok");
}
