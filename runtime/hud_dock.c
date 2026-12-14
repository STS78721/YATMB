// NS2_HUD_POSITION=edges with NS2_ASPECT=window (baseline A5): HUD pieces dock to the window's edges and corners.
//
// The game (UE5 UMG, 1.0.2 main module) builds each HUD and menu screen as a full-window SYsCanvasPanel that holds one
// 1280x720 canvas at its centre (slot anchors 0.5/0.5, alignment 0.5/0.5, size 1280x720: the 16:9 design area), and
// anchors its pieces to the corners and edges of that inner canvas. In a window of another shape the inner canvas is
// the centred 16:9 area, so the habitat portrait (anchor bottom-left) and the top-right pieces stay inside it.
//
// f_7000793340 is SConstraintCanvas::OnPaint (vtable 0x70076d7160 slot +0x240; SYsCanvasPanel::OnPaint f_70058a4fd4
// tints and calls it). It arranges the children (ArrangeLayeredChildren f_7000792b20) and paints them. Children:
// TArray<FSlot *> data +0x218, count +0x220. FSlot: widget +0x10, Offset FMargin floats +0x20 (left, top, right,
// bottom), Anchors doubles +0x48 (min x, min y, max x, max y), Alignment doubles +0x80. AllottedGeometry (x2): Size
// floats +0, Scale +8, AbsolutePosition floats +0xc (window pixels). Probe: proof/2026-12-14-hud2/README.md.
//
// When the canvas being painted is exactly the plan's 16:9 area, each child anchored to a point on an axis gets the
// plan's dock offset for that anchor (hud_plan.c hud_dock_offset) added to its offset for this paint only, and the
// slot is restored after: the game's own data never changes, children that stretch on an axis stay in the 16:9 area
// on it, and centre-anchored children do not move. At 16:9, and with NS2_HUD_POSITION=16:9, nothing changes.
#include <stdint.h>
#include <string.h>

#include "cfg.h"
#include "cpu.h"
#include "dispatch.h"
#include "game_profile.h"
#include "gfx_wsys.h"
#include "host.h"
#include "hud_plan.h"

#define CANVAS_SLOTS 0x218ull
#define CANVAS_SLOT_COUNT 0x220ull
#define SLOT_OFFSET_LEFT 0x20ull
#define SLOT_OFFSET_TOP 0x24ull
#define SLOT_ANCHORS 0x48ull
#define MAX_DOCKED_SLOTS 64

extern void __real_f_7000793340(Cpu *c) __attribute__((weak));

static float ldf(uint64_t a) { uint32_t b = LD32(a); float f; memcpy(&f, &b, 4); return f; }
static double ldd(uint64_t a) { uint64_t b = LD64(a); double d; memcpy(&d, &b, 8); return d; }
static void stf(uint64_t a, float f) { uint32_t b; memcpy(&b, &f, 4); ST32(a, b); }

static int hud_edges_wanted(void) {
    const char *asp = cfg_value("NS2_ASPECT"), *pos = cfg_value("NS2_HUD_POSITION");
    return game_profile_has(GAME_QUIRK_UE5_CVAR_RES) && asp && pos && !strcmp(asp, "window") && !strcmp(pos, "edges");
}

static void call_real(Cpu *c) {
    if (__real_f_7000793340) __real_f_7000793340(c);
    else {
        GuestFn orig = rt_dispatch_lookup(0x7000793340ull);
        if (orig) orig(c);
    }
}

void __wrap_f_7000793340(Cpu *c) {
    uint64_t canvas = c->x[0], geo = c->x[2];
    int ww = 0, wh = 0;
    if (!canvas || !geo || !hud_edges_wanted()) { call_real(c); return; }
    wsys_client_size(&ww, &wh);
    HudPlan plan = hud_plan(ww, wh, 1);
    float scale = ldf(geo + 8);
    HudRect r = {ldf(geo + 0xc), ldf(geo + 0x10), ldf(geo) * scale, ldf(geo + 4) * scale};
    uint32_t n = LD32(canvas + CANVAS_SLOT_COUNT);
    if (!plan.full_window_hud || scale <= 0 || !hud_is_area_16x9(&plan, r) || n == 0) { call_real(c); return; }

    uint64_t slots = LD64(canvas + CANVAS_SLOTS), moved[MAX_DOCKED_SLOTS];
    float left[MAX_DOCKED_SLOTS], top[MAX_DOCKED_SLOTS];
    int count = 0;
    for (uint32_t i = 0; i < n && count < MAX_DOCKED_SLOTS; i++) {
        uint64_t s = LD64(slots + i * 8ull);
        if (!s) continue;
        double ax0 = ldd(s + SLOT_ANCHORS), ay0 = ldd(s + SLOT_ANCHORS + 8);
        double ax1 = ldd(s + SLOT_ANCHORS + 16), ay1 = ldd(s + SLOT_ANCHORS + 24);
        float dx, dy;
        hud_dock_offset(&plan, (float)ax0, (float)ay0, &dx, &dy);
        if (ax0 != ax1) dx = 0;   // stretched on this axis: it stays the width of the 16:9 area
        if (ay0 != ay1) dy = 0;
        if (dx == 0 && dy == 0) continue;
        moved[count] = s, left[count] = ldf(s + SLOT_OFFSET_LEFT), top[count] = ldf(s + SLOT_OFFSET_TOP);
        stf(s + SLOT_OFFSET_LEFT, left[count] + dx / scale);   // window pixels to the canvas's own units
        stf(s + SLOT_OFFSET_TOP, top[count] + dy / scale);
        count++;
    }
    call_real(c);
    for (int i = 0; i < count; i++) stf(moved[i] + SLOT_OFFSET_LEFT, left[i]), stf(moved[i] + SLOT_OFFSET_TOP, top[i]);
}
