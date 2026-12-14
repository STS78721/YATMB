// HUD placement for NS2_ASPECT=window (baseline A5): one pure decision from the window size and the HUD position
// setting, used by the UI DPI hook (resolution.c __wrap_f_7002d7a41c, ui_scale), the host unit test
// (tests/hud_plan_test.c) and the offline render (tools/hud_plan_render.py through tests/hud_plan_cli.c). Spike: the
// game lever that moves pieces to the window's edges is not found yet; NS2_HUD_POSITION=edges has no effect in game.
#pragma once

typedef struct { float x, y, w, h; } HudRect;

typedef enum {
    HUD_TOP_LEFT, HUD_TOP_CENTRE, HUD_TOP_RIGHT,
    HUD_MIDDLE_LEFT, HUD_CENTRE, HUD_MIDDLE_RIGHT,
    HUD_BOTTOM_LEFT, HUD_BOTTOM_CENTRE, HUD_BOTTOM_RIGHT,
} HudAnchor;

typedef struct {
    int window_w, window_h;
    int is_16x9;          // the window is 16:9: everything below is the identity
    float ui_scale;       // UI size against the game's 1080p scale: min(w / 1920, h / 1080), 1 at 1920x1080
    HudRect area_16x9;    // the centred 16:9 area of that scale, in window pixels
    HudRect hud_area;     // what edge-anchored HUD pieces lay out against: the window (edges) or area_16x9
    int full_window_hud;  // HUD pieces dock to the window (no game lever yet: proof/2026-12-14-hud/README.md)
} HudPlan;

// A HUD piece as the game places it at 1920x1080 (design pixels), from a probe of the real game.
typedef struct {
    const char *name, *group;
    const char *layer;       // pieces of one layer show at the same time; layers never collide-check each other
    HudAnchor anchor;
    HudRect rect_1080p;
    int game_docks_window;   // the game already places it at the window edge: no second move
} HudPiece;

// HUD position row: NS2_HUD_POSITION = 16:9 (pieces stay in the centred 16:9 area) | edges (pieces go to the window's
// edges and corners).
HudPlan hud_plan(int window_w, int window_h, int edges);

// Where piece p lands under plan, in window pixels, and its offset against the 16:9-area placement.
HudRect hud_place(const HudPlan *plan, const HudPiece *p, float *dx, float *dy);

// The probed pieces of the gameplay HUD and the book page.
extern const HudPiece hud_pieces[];
extern const int hud_piece_count;
