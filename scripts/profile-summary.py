"""A samply profile (and its .syms.json sidecar, from --unstable-presymbolicate)
as text: for one thread, each function's inclusive share of the samples (a
flame graph's widths) and its self share; with --collapsed, the stacks
folded for inferno-flamegraph (`just profile` makes the SVG).

usage: profile-summary.py PROFILE.json.gz THREAD_NAME [TOP] [--collapsed OUT] [--within NAME]

--within NAME: only the samples with NAME on their stack, and only what
NAME called (what a function's own time went to). --without NAME: leave
out the samples with NAME on their stack.
"""
import bisect, gzip, json, re, sys, collections

path, thread_name = sys.argv[1], sys.argv[2]
top = int(sys.argv[3]) if len(sys.argv) > 3 and sys.argv[3].isdigit() else 60
collapsed_out = sys.argv[sys.argv.index('--collapsed') + 1] if '--collapsed' in sys.argv else None
within = sys.argv[sys.argv.index('--within') + 1] if '--within' in sys.argv else None
without = sys.argv[sys.argv.index('--without') + 1] if '--without' in sys.argv else None

prof = json.load(gzip.open(path))
syms = json.load(open(path[:-3] + '.syms.json' if path.endswith('.gz') else path + '.syms.json'))
strings = syms['string_table']
tables = {}
for lib in syms['data']:
    rows = sorted((s['rva'], s['size'], strings[s['symbol']]) for s in lib['symbol_table'])
    tables[(lib['debug_name'], lib['debug_id'])] = ([r[0] for r in rows], rows)

libs = prof['libs']

def lookup(lib_index, address):
    lib = libs[lib_index]
    for (name, _), (starts, rows) in tables.items():
        if name == lib.get('debugName'):
            i = bisect.bisect_right(starts, address) - 1
            if i >= 0 and address < rows[i][0] + max(rows[i][1], 1):
                return rows[i][2]
            return f'{name}+{address:#x}'
    return f"{lib.get('debugName')}+{address:#x}"

def clean(name):
    """A function's name with its modules' paths dropped (its types and
    their parameters kept: which `clone` it is matters)."""
    name = re.sub(r'::h[0-9a-f]{16}$', '', name)
    name = re.sub(r'\b[a-z_][a-z0-9_]*::', '', name)
    return name[:160]

threads = [t for t in prof['threads'] if t['name'] == thread_name]
if not threads:
    sys.exit('threads: ' + ', '.join(sorted({t['name'] for t in prof['threads']})))
thread = threads[0]
frames, funcs, res, stacks = thread['frameTable'], thread['funcTable'], thread['resourceTable'], thread['stackTable']
tstr = thread['stringArray']

def frame_name(f):
    func = frames['func'][f]
    address = frames['address'][f]
    resource = funcs['resource'][func]
    if address is not None and address >= 0 and resource is not None and resource >= 0:
        return clean(lookup(res['lib'][resource], address))
    return clean(tstr[funcs['name'][func]])

names = {}
def stack_frames(s):
    out = []
    while s is not None:
        f = stacks['frame'][s]
        if f not in names:
            names[f] = frame_name(f)
        out.append(names[f])
        s = stacks['prefix'][s]
    return out  # leaf first

samples = thread['samples']['stack']
inclusive = collections.Counter()
leaf = collections.Counter()
collapsed = collections.Counter()
count = 0
for s in samples:
    if s is None:
        continue
    chain = stack_frames(s)
    if without is not None and without in chain:
        continue
    if within is not None:
        at = next((i for i, name in enumerate(chain) if name == within), None)
        if at is None:
            continue
        chain = chain[:at + 1]
    count += 1
    leaf[chain[0]] += 1
    for name in set(chain):
        inclusive[name] += 1
    if collapsed_out:
        collapsed[';'.join(reversed(chain))] += 1
print(f'{thread_name}: {count} samples')
print('-- inclusive (flame graph width)')
for name, n in inclusive.most_common(top):
    print(f'{100 * n / count:5.1f}%  {name}')
print('-- self')
for name, n in leaf.most_common(25):
    print(f'{100 * n / count:5.1f}%  {name}')
if collapsed_out:
    with open(collapsed_out, 'w') as out:
        for stack, n in collapsed.items():
            out.write(f'{stack} {n}\n')
