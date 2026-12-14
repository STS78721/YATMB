// HUD placement for NS2_ASPECT=window (hud_plan.h). Pure: no runtime state, no game memory.
#include "hud_plan.h"

// The game lays out its UI for 1920x1080; the runtime's DPI hook (resolution.c __wrap_f_7002d7a41c) scales it by
// the smaller of the two axis ratios so the 16:9 layout always fits inside the window.
#define HUD_DESIGN_W 1920.0f
#define HUD_DESIGN_H 1080.0f

static int is_16x9(int w, int h) { return (long long)w * 9 == (long long)h * 16; }

HudPlan hud_plan(int window_w, int window_h, int edges) {
    HudPlan p = {0};
    p.window_w = window_w, p.window_h = window_h;
    p.is_16x9 = window_w > 0 && window_h > 0 && is_16x9(window_w, window_h);
    float sx = window_w / HUD_DESIGN_W, sy = window_h / HUD_DESIGN_H;
    p.ui_scale = sx < sy ? sx : sy;
    float aw = HUD_DESIGN_W * p.ui_scale, ah = HUD_DESIGN_H * p.ui_scale;
    p.area_16x9 = (HudRect){(window_w - aw) / 2, (window_h - ah) / 2, aw, ah};
    p.full_window_hud = edges && !p.is_16x9 && window_w > 0 && window_h > 0;
    p.hud_area = p.full_window_hud ? (HudRect){0, 0, (float)window_w, (float)window_h} : p.area_16x9;
    return p;
}

// One axis: a piece at [pos, pos + size) of a design span of `span`, anchored at the start (0), centre (1) or end (2)
// of an area [a0, a0 + alen), at scale s.
static float place_axis(int where, float pos, float size, float span, float a0, float alen, float s) {
    if (where == 0) return a0 + pos * s;
    if (where == 2) return a0 + alen - (span - pos) * s;
    return a0 + alen / 2 + (pos - span / 2) * s;
}

HudRect hud_place(const HudPlan *plan, const HudPiece *p, float *dx, float *dy) {
    int hx = p->anchor % 3, vy = p->anchor / 3;
    const HudRect *area = &plan->hud_area;
    HudRect whole = {0, 0, (float)plan->window_w, (float)plan->window_h};
    if (p->game_docks_window) area = &whole;   // one move per piece: the game already docks it
    float s = plan->ui_scale;
    const HudRect *r = &p->rect_1080p;
    HudRect out = {place_axis(hx, r->x, r->w, HUD_DESIGN_W, area->x, area->w, s),
                   place_axis(vy, r->y, r->h, HUD_DESIGN_H, area->y, area->h, s), r->w * s, r->h * s};
    const HudRect *base_area = p->game_docks_window ? &whole : &plan->area_16x9;
    if (dx) *dx = out.x - place_axis(hx, r->x, r->w, HUD_DESIGN_W, base_area->x, base_area->w, s);
    if (dy) *dy = out.y - place_axis(vy, r->y, r->h, HUD_DESIGN_H, base_area->y, base_area->h, s);
    return out;
}

// Probed from 1920x1080 shots of the 1.0.2 build (proof/2026-12-14-hud/README.md has the table and the shots).
const HudPiece hud_pieces[] = {
// The habitat portrait hides while a dialog shows (walk clip, 2026-12-14), so "play" and "dialog" are separate layers.
    {"portrait (L + Mr. Book)", "portrait", "play", HUD_BOTTOM_LEFT, {28, 880, 162, 135}, 0},
    {"capture frame", "capture frame", "play", HUD_TOP_RIGHT, {1685, 35, 80, 73}, 0},
    {"dialog band", "dialog", "dialog", HUD_BOTTOM_CENTRE, {100, 880, 1720, 170}, 0},
    {"star counter", "book counters", "book", HUD_TOP_LEFT, {75, 60, 115, 115}, 1},
    {"medal counter", "book counters", "book", HUD_TOP_LEFT, {80, 240, 110, 100}, 1},
};
const int hud_piece_count = sizeof hud_pieces / sizeof hud_pieces[0];
