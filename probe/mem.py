import subprocess, os
e = os.path.join('target', 'release', 'examples', 'emo' + ('.exe' if os.name == 'nt' else ''))
for n in ('none', 'one', 'emo'):
    r = subprocess.run(['/usr/bin/time', '-l', e, f'../probe/{n}.pptx', '../out'], capture_output=True, text=True)
    print(n, r.stdout, [l for l in r.stderr.splitlines() if 'maximum' in l or 'footprint' in l])
