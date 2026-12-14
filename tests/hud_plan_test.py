"""Builds and runs tests/hud_plan_test.c against runtime/hud_plan.c with the host C compiler (no game data)."""
import os
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]


def main():
    cc = os.environ.get('CC') or shutil.which('clang') or shutil.which('cc')
    if not cc:
        sys.exit('no C compiler (set CC)')
    with tempfile.TemporaryDirectory() as tmp:
        exe = Path(tmp) / 'hud_plan_test'
        subprocess.run([cc, '-std=c11', '-Wall', '-Werror', '-I', ROOT / 'runtime', ROOT / 'tests/hud_plan_test.c',
                        ROOT / 'runtime/hud_plan.c', '-lm', '-o', exe], check=True)
        sys.exit(subprocess.run([exe]).returncode)


if __name__ == '__main__':
    main()
