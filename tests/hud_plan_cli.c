// Prints hud_plan() and hud_place() for one window size as JSON, for tools/hud_plan_render.py.
// Usage: hud_plan_cli <w> <h> <edges 0|1>
#include <stdio.h>
#include <stdlib.h>

#include "hud_plan.h"

static const char *const anchor_names[] = {"top-left", "top-centre", "top-right", "middle-left", "centre",
                                           "middle-right", "bottom-left", "bottom-centre", "bottom-right"};

int main(int argc, char **argv) {
    if (argc != 4) return 2;
    int w = atoi(argv[1]), h = atoi(argv[2]), edges = atoi(argv[3]);
    HudPlan p = hud_plan(w, h, edges);
    printf("{\"w\":%d,\"h\":%d,\"edges\":%d,\"is_16x9\":%d,\"ui_scale\":%.4f,\"uncap\":%d,"
           "\"area\":[%.1f,%.1f,%.1f,%.1f],\"hud_area\":[%.1f,%.1f,%.1f,%.1f],\"pieces\":[",
           w, h, edges, p.is_16x9, p.ui_scale, p.full_window_hud, p.area_16x9.x, p.area_16x9.y, p.area_16x9.w,
           p.area_16x9.h, p.hud_area.x, p.hud_area.y, p.hud_area.w, p.hud_area.h);
    for (int i = 0; i < hud_piece_count; i++) {
        float dx, dy;
        HudRect r = hud_place(&p, &hud_pieces[i], &dx, &dy);
        printf("%s{\"name\":\"%s\",\"group\":\"%s\",\"layer\":\"%s\",\"anchor\":\"%s\",\"game_docks\":%d,\"rect\":[%.1f,%.1f,%.1f,%.1f],"
               "\"offset\":[%.1f,%.1f]}", i ? "," : "", hud_pieces[i].name, hud_pieces[i].group, hud_pieces[i].layer,
               anchor_names[hud_pieces[i].anchor], hud_pieces[i].game_docks_window, r.x, r.y, r.w, r.h, dx, dy);
    }
    puts("]}");
    return 0;
}
