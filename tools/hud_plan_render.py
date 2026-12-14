"""Offline render of runtime/hud_plan.c across the shape ladder: one SVG per shape and setting with the window, the
16:9 area and every HUD piece as a labelled box (docs: recomp layout method). Builds tests/hud_plan_cli.c with the host
C compiler. Usage: python tools/hud_plan_render.py <out-dir>"""
import json
import os
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
LADDER = [(1920, 1080), (2688, 1216), (1600, 1200), (1240, 1080), (2560, 1080), (5120, 1440), (640, 480), (1080, 1920)]
COLOURS = {'play': '#4caf50', 'dialog': '#2196f3', 'pause': '#ff9800'}


def svg(plan):
    w, h = plan['w'], plan['h']
    k = 480 / h if h > w else 960 / w   # draw at most 960 wide or 480 tall
    s = lambda v: v * k
    out = [f'<svg xmlns="http://www.w3.org/2000/svg" width="{s(w) + 20:.0f}" height="{s(h) + 60:.0f}">',
           f'<rect x="0" y="0" width="100%" height="100%" fill="#202020"/>',
           f'<rect x="10" y="10" width="{s(w):.1f}" height="{s(h):.1f}" fill="#3a3a3a" stroke="#ffffff"/>']
    ax, ay, aw, ah = plan['area']
    out.append(f'<rect x="{10 + s(ax):.1f}" y="{10 + s(ay):.1f}" width="{s(aw):.1f}" height="{s(ah):.1f}" '
               f'fill="none" stroke="#bbbbbb" stroke-dasharray="6,4"/>')
    for p in plan['pieces']:
        x, y, pw, ph = p['rect']
        c = COLOURS.get(p['layer'], '#e91e63')
        out.append(f'<rect x="{10 + s(x):.1f}" y="{10 + s(y):.1f}" width="{s(pw):.1f}" height="{s(ph):.1f}" '
                   f'fill="{c}" fill-opacity="0.55" stroke="{c}"/>')
        out.append(f'<text x="{12 + s(x):.1f}" y="{22 + s(y):.1f}" font-family="DejaVu Sans" font-size="10" '
                   f'fill="#ffffff">{p["name"]} {p["offset"][0]:+.0f},{p["offset"][1]:+.0f}</text>')
    label = (f'{w}x{h} {"edges" if plan["edges"] else "16:9 area"}  ui_scale {plan["ui_scale"]:.3f}'
             f'{"  (16:9: identity)" if plan["is_16x9"] else ""}  dashed = 16:9 area; green play, blue dialog, orange pause (layers)')
    out.append(f'<text x="10" y="{s(h) + 40:.0f}" font-family="DejaVu Sans" font-size="16" fill="#ffffff">{label}</text>')
    out.append('</svg>')
    return '\n'.join(out)


def main():
    out = Path(sys.argv[1])
    out.mkdir(parents=True, exist_ok=True)
    cc = os.environ.get('CC') or shutil.which('clang') or shutil.which('cc')
    with tempfile.TemporaryDirectory() as tmp:
        exe = Path(tmp) / 'hud_plan_cli'
        subprocess.run([cc, '-std=c11', '-Wall', '-I', ROOT / 'runtime', ROOT / 'tests/hud_plan_cli.c',
                        ROOT / 'runtime/hud_plan.c', '-lm', '-o', exe], check=True)
        plans = []
        for w, h in LADDER:
            for edges in (0, 1):
                plan = json.loads(subprocess.run([exe, str(w), str(h), str(edges)], capture_output=True, text=True,
                                                 check=True).stdout)
                plans.append(plan)
                (out / f'plan-{w}x{h}-{"edges" if edges else "16x9"}.svg').write_text(svg(plan))
        (out / 'plans.json').write_text(json.dumps(plans, indent=1))
    print(f'{len(plans)} renders in {out}')


if __name__ == '__main__':
    main()
