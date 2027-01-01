import subprocess, os
e = os.path.join('target', 'release', 'examples', 'emo' + ('.exe' if os.name == 'nt' else ''))
r = subprocess.run([e, '../probe/emo.pptx', '../out'], capture_output=True, text=True)
print(r.stdout, r.stderr[-1500:])
if os.name != 'nt':
    import resource
    print('max MiB', resource.getrusage(resource.RUSAGE_CHILDREN).ru_maxrss / 2**20)
