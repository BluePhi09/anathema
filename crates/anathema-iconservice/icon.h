// What the library in macOS' icon service (tools/m27/r273/icondraw) hands to the drawing. Must match src/lib.rs.
#include <stddef.h>
#include <stdint.h>

struct icon_stop { float at, color[4]; };                                        // red, green, blue (sRGB), alpha
struct icon_paint { uint32_t kind; float from[2], to[2]; size_t n; const struct icon_stop *stops; }; // 0 none, 1 one colour (the first stop), 2 gradient
struct icon_layer {
	uint32_t glass, blend, mirrored; float frame[4], opacity; struct icon_paint fill; // mirrored: turned round in its frame, drawings only
	const char *svg; size_t svg_len;                                             // either a drawing: its whole entry of Assets.car
	// or pixels: `unpack` fills in width * height of them, rows from the top, multiplied by alpha, all clear before. 0 if it
	// can't. Called on icon_draw's thread when it is this layer's turn: 15 layers at once had 240 MB
	int (*unpack)(const void *of, float (*to)[4]); const void *of; size_t width, height;
};
struct icon_group {
	uint32_t blend, shadow, edges, by_element, dark_inside, dark_outside;        // shadow: 0 none, 2 coloured, 3 neutral
	float opacity, translucency, blur, shadow_opacity, lens[2];
	size_t n; const struct icon_layer *layers;
};
// look: 0 light, 1 dark, 2 clear, 3 clear and dark, 4 tinted, 5 tinted and dark, with the groups macOS keeps for it. tint: as macOS
// hands it over, for the last two
struct icon { uint32_t look; float tint[4]; struct icon_paint background; size_t n; const struct icon_group *groups; };

// Draws into `out` (points * scale squared, 4 floats a pixel: extended sRGB, multiplied by alpha, up to ICON_MOST; `len` counts floats).
// 0, or -1 with the reason in `why`: macOS has to draw it then. -2 is the same, for this size in this look only.
#define ICON_MOST 1.2f
int icon_draw(const struct icon *, uint32_t points, uint32_t scale, uint32_t margin, float *out, size_t len, char *why, size_t why_len);
