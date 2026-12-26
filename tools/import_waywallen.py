#!/usr/bin/env python3
"""Copy waywallen's playlists into PaperEngine's playlist file.

Reads waywallen's database read-only and writes ~/.config/paperengine/playlists.json.
Run again any time to refresh; existing PaperEngine playlists with the same name are replaced.
"""
import json
import os
import sqlite3
import sys

db = os.path.expanduser(sys.argv[1] if len(sys.argv) > 1 else '~/.local/share/waywallen/waywallen-v2.db')
out = os.path.expanduser('~/.config/paperengine/playlists.json')

con = sqlite3.connect('file:%s?mode=ro' % db, uri=True)
libraries = dict(con.execute('select id, path from library'))

playlists = []
for pid, name, mode, interval in con.execute('select id, name, mode, interval_secs from playlist order by id'):
    items = []
    rows = con.execute(
        'select i.library_id, i.path, i.type, i.display_name from playlist_item pi '
        'join item i on i.id = pi.entry_id where pi.playlist_id = ? order by pi.position', (pid,))
    for lib, path, kind, title in rows:
        full = path if os.path.isabs(path) else os.path.join(libraries.get(lib, ''), path)
        items.append({'path': os.path.realpath(full), 'type': kind, 'title': title})
    playlists.append({'id': pid, 'name': name, 'mode': mode, 'interval_secs': interval, 'items': items})

existing = {'playlists': []}
if os.path.exists(out):
    with open(out) as f:
        existing = json.load(f)
names = {p['name'] for p in playlists}
merged = [p for p in existing.get('playlists', []) if p['name'] not in names] + playlists
used = set()
for p in merged:
    while p['id'] in used:
        p['id'] += 1000
    used.add(p['id'])

os.makedirs(os.path.dirname(out), exist_ok=True)
tmp = out + '.tmp'
with open(tmp, 'w') as f:
    json.dump({'playlists': merged}, f, indent=2, ensure_ascii=False)
os.replace(tmp, out)
for p in playlists:
    print('%-14s %-10s every %5ss  %d items' % (p['name'], p['mode'], p['interval_secs'], len(p['items'])))
print('wrote', out)
