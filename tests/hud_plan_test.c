// Host unit test for runtime/hud_plan.c (no game data). Built and run by tests/hud_plan_test.py.
#include <math.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#include "hud_plan.h"

static int fails;
#define CHECK(cond)                                                       \
    do {                                                                  \
        if (!(cond)) { fprintf(stderr, "FAIL %s:%d %s\n", __FILE__, __LINE__, #cond); fails++; } \
    } while (0)
#define NEAR(a, b) (fabsf((a) - (b)) < 0.01f)

static const int ladder[][2] = {{1920, 1080}, {2688, 1216}, {1600, 1200}, {1240, 1080}, {2560, 1080},
                                {5120, 1440}, {640, 480},   {1080, 1920}, {3840, 2160}, {1337, 777}};

int main(void) {
    // 16:9 is the identity at every size, with either setting: no uncap, every offset zero
    for (int e = 0; e < 2; e++) {
        HudPlan p = hud_plan(1920, 1080, e);
        CHECK(p.is_16x9 && !p.full_window_hud && NEAR(p.ui_scale, 1));
        for (int i = 0; i < hud_piece_count; i++) {
            float dx, dy;
            HudRect r = hud_place(&p, &hud_pieces[i], &dx, &dy);
            CHECK(NEAR(dx, 0) && NEAR(dy, 0));
            CHECK(NEAR(r.x, hud_pieces[i].rect_1080p.x) && NEAR(r.y, hud_pieces[i].rect_1080p.y));
        }
        p = hud_plan(3840, 2160, e);
        CHECK(p.is_16x9 && !p.full_window_hud && NEAR(p.ui_scale, 2));
    }
    for (size_t k = 0; k < sizeof ladder / sizeof *ladder; k++) {
        int w = ladder[k][0], h = ladder[k][1];
        HudPlan a = hud_plan(w, h, 0), b = hud_plan(w, h, 1);
        // the 16:9 area fits the window and touches two opposite sides
        CHECK(a.area_16x9.x >= -0.01f && a.area_16x9.y >= -0.01f);
        CHECK(NEAR(a.area_16x9.x, 0) || NEAR(a.area_16x9.y, 0));
        CHECK(NEAR(a.ui_scale, b.ui_scale));
        for (int i = 0; i < hud_piece_count; i++) {
            const HudPiece *pc = &hud_pieces[i];
            float dx0, dy0, dx, dy;
            HudRect r0 = hud_place(&a, pc, &dx0, &dy0), r = hud_place(&b, pc, &dx, &dy);
            // 16:9 area setting: no offsets
            CHECK(NEAR(dx0, 0) && NEAR(dy0, 0));
            // nothing leaves the window, shape kept
            CHECK(r.x >= -0.01f && r.y >= -0.01f && r.x + r.w <= w + 0.01f && r.y + r.h <= h + 0.01f);
            CHECK(NEAR(r.w / r.h, pc->rect_1080p.w / pc->rect_1080p.h));
            CHECK(NEAR(r.w, r0.w));
            // one move per piece: a piece the game docks itself never gets an offset
            if (pc->game_docks_window) CHECK(NEAR(dx, 0) && NEAR(dy, 0));
            // centred pieces stay centred on the axis they centre on
            int hx = pc->anchor % 3, vy = pc->anchor / 3;
            if (hx == 1) CHECK(NEAR(dx, 0));
            if (vy == 1) CHECK(NEAR(dy, 0));
            // left pieces only move left, right pieces only right (outward, never into the picture)
            if (hx == 0) CHECK(dx <= 0.01f);
            if (hx == 2) CHECK(dx >= -0.01f);
            if (vy == 0) CHECK(dy <= 0.01f);
            if (vy == 2) CHECK(dy >= -0.01f);
        }
    }
    // no two pieces of one layer overlap, at any shape and setting
    for (size_t k = 0; k < sizeof ladder / sizeof *ladder; k++)
        for (int e = 0; e < 2; e++) {
            HudPlan p = hud_plan(ladder[k][0], ladder[k][1], e);
            for (int i = 0; i < hud_piece_count; i++)
                for (int j = i + 1; j < hud_piece_count; j++) {
                    if (strcmp(hud_pieces[i].layer, hud_pieces[j].layer)) continue;
                    HudRect a = hud_place(&p, &hud_pieces[i], NULL, NULL), b = hud_place(&p, &hud_pieces[j], NULL, NULL);
                    int overlap = a.x < b.x + b.w && b.x < a.x + a.w && a.y < b.y + b.h && b.y < a.y + a.h;
                    if (overlap) fprintf(stderr, "overlap %s / %s at %dx%d\n", hud_pieces[i].name, hud_pieces[j].name,
                                         ladder[k][0], ladder[k][1]);
                    CHECK(!overlap);
                }
        }
    // a piece the game anchors to the window's left edge stays there
    HudPlan wide = hud_plan(2560, 1080, 1);
    float dx, dy;
    HudRect bl = hud_place(&wide, &hud_pieces[0], &dx, &dy);
    CHECK(NEAR(bl.x, 28) && NEAR(dx, -320));
    // the in-game rule (ui_canvas.c): a child anchored to a point of the centred design canvas moves by its anchor
    hud_dock_offset(&wide, 0, 1, &dx, &dy);
    CHECK(NEAR(dx, -320) && NEAR(dy, 0));
    hud_dock_offset(&wide, 1, 0, &dx, &dy);
    CHECK(NEAR(dx, 320) && NEAR(dy, 0));
    hud_dock_offset(&wide, 0.5f, 0.5f, &dx, &dy);
    CHECK(NEAR(dx, 0) && NEAR(dy, 0));
    CHECK(hud_is_area_16x9(&wide, (HudRect){320, 0, 1920, 1080}));
    CHECK(!hud_is_area_16x9(&wide, (HudRect){0, 0, 2560, 1080}));
    HudPlan tall = hud_plan(1600, 1200, 1);
    hud_dock_offset(&tall, 0, 1, &dx, &dy);
    CHECK(NEAR(dx, 0) && NEAR(dy, 150));
    CHECK(hud_is_area_16x9(&tall, (HudRect){0, 150, 1600, 900}));
    // a piece parked wholly outside the design canvas docks by that side, so it stays hidden; others by their anchor
    CHECK(NEAR(hud_dock_anchor(1, -120, -80, 1280), 0));
    CHECK(NEAR(hud_dock_anchor(0, 1300, 1400, 1280), 1));
    CHECK(NEAR(hud_dock_anchor(0.5f, 600, 700, 1280), 0.5f));
    CHECK(NEAR(hud_dock_anchor(0, -10, 40, 1280), 0));
    CHECK(NEAR(hud_dock_anchor(1, -10, 40, 1280), 1));
    for (size_t k = 0; k < sizeof ladder / sizeof *ladder; k++) {
        HudPlan off = hud_plan(ladder[k][0], ladder[k][1], 0);
        for (float a = 0; a <= 1; a += 0.5f) {
            hud_dock_offset(&off, a, 1 - a, &dx, &dy);
            CHECK(NEAR(dx, 0) && NEAR(dy, 0));   // 16:9 setting: no move anywhere
        }
    }
    if (fails) return 1;
    puts("hud_plan_test: ok");
    return 0;
}
