"""Build and run tests/mem_readable_check.c: plat_mem_readable() of runtime/platform/linux.c (win32.c on Windows)
on ranges that wrap past 2^64.

Usage: mem_readable_check.py
"""
import os
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / 'tests' / 'diff'))
from common import MSYS_BIN, compiler  # noqa: E402


def function(source, declaration):
    """The text of one function of source, from its declaration to its closing brace."""
    start = source.index(declaration)
    position = source.index('{', start)
    depth = 1
    end = position + 1
    while depth:
        depth += (source[end] == '{') - (source[end] == '}')
        end += 1
    return source[start:end]


def generate():
    platform = ROOT / 'runtime' / 'platform' / ('win32.c' if os.name == 'nt' else 'linux.c')
    source = platform.read_text()
    production = '\n\n'.join(function(source, d) for d in ('int plat_mem_read(', 'int plat_mem_readable('))
    fixture = (ROOT / 'tests' / 'mem_readable_check.c').read_text()
    if fixture.count('/* @PRODUCTION@ */') != 1:
        raise RuntimeError('unexpected fixture marker')
    return fixture.replace('/* @PRODUCTION@ */', production)


def main():
    work = ROOT / 'build' / 'test' / 'mem_readable'
    work.mkdir(parents=True, exist_ok=True)
    src = work / 'mem_readable_check.c'
    src.write_text(generate())
    exe = work / ('mem_readable_check.exe' if os.name == 'nt' else 'mem_readable_check')
    env = dict(os.environ)
    if os.name == 'nt' and MSYS_BIN.exists():
        env['PATH'] = str(MSYS_BIN) + os.pathsep + env.get('PATH', '')
    for opt in ('-O0', '-O2'):
        subprocess.check_call([compiler(), opt, '-Wall', str(src), '-o', str(exe)], env=env)
        print(opt, end=': ', flush=True)
        if subprocess.run([str(exe)], env=env).returncode:
            return 1
    return 0


if __name__ == '__main__':
    sys.exit(main())
