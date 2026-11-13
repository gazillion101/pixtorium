#!/usr/bin/env python3
"""Ad hoc testing of the running Pixtorium window through its GUI driver
(`pixtorium --driver PORT`): the same MCP endpoint serves the editor's
tools and the ui_ tools (accessibility snapshot, clicks, keys, screenshots).
Works the same on Linux, macOS and Windows; nothing else is needed.

  adhoc.py start [IMAGE ...] [--debug]   start the app with the driver on a
                                         free port and scratch settings
                                         (ADHOC_INI='[ASSISTANT]\nMODEL=...' seeds them)
  adhoc.py snapshot                      the window as an accessibility tree
  adhoc.py state                         History, layers, tool, selection …
  adhoc.py click REF|LABEL|X Y [--double] [--right]
                                         click a widget (e12, or label text)
                                         or a point (window points)
  adhoc.py drag X1 Y1 X2 Y2 [--mods M]   drag between points, holding
                                         modifiers (e.g. shift, ctrl+shift)
  adhoc.py key COMBO                     e.g. ctrl+k, Enter, ctrl+shift+n
  adhoc.py type TEXT                     type into the focused widget
  adhoc.py wait TEXT                     wait until TEXT appears
  adhoc.py shot OUT.png [REF|--crop X,Y,W,H] [--max N]
                                         screenshot (of a widget, or a crop)
  adhoc.py call TOOL [JSON] [--out PNG]  call any MCP tool
  adhoc.py ops                           list operation names
  adhoc.py stop                          close the app

State (pid, port) is kept in $XDG_RUNTIME_DIR/pixtorium-adhoc.json. The
app's settings live in a scratch file, never the user's.
"""
import base64
import json
import os
import socket
import subprocess
import sys
import tempfile
import time
import urllib.request

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
# ADHOC_STATE names another file, so two runners keep their windows apart.
STATE = os.environ.get('ADHOC_STATE') or os.path.join(
    os.environ.get('XDG_RUNTIME_DIR', tempfile.gettempdir()), 'pixtorium-adhoc.json')


def load():
    try:
        with open(STATE) as f:
            return json.load(f)
    except FileNotFoundError:
        sys.exit('not running: adhoc.py start first')


def start(args):
    debug = '--debug' in args
    images = [os.path.abspath(a) for a in args if a != '--debug']
    profile = 'debug' if debug else 'release'
    build = ['cargo', 'build', '--bin', 'pixtorium'] + ([] if debug else ['--release'])
    subprocess.run(build, cwd=ROOT, check=True)
    with socket.socket() as s:
        s.bind(('127.0.0.1', 0))
        port = s.getsockname()[1]
    scratch = tempfile.mkdtemp(prefix='pixtorium-adhoc-')
    ini = os.path.join(scratch, 'pixtorium.ini')
    with open(ini, 'w') as f:
        f.write(os.environ.get('ADHOC_INI', ''))
    env = dict(os.environ, PIXTORIUM_SETTINGS=ini)
    if os.environ.get('ADHOC_DISPLAY'):
        env['DISPLAY'] = os.environ['ADHOC_DISPLAY']  # UX-415: out of the owner's sight
    exe = os.path.join(ROOT, 'target', profile, 'pixtorium')
    p = subprocess.Popen([exe, '--driver', str(port)] + images, env=env,
                         stdout=subprocess.DEVNULL, stderr=open(os.path.join(scratch, 'stderr.log'), 'w'),
                         start_new_session=True)
    for _ in range(100):
        try:
            rpc('ping', {}, port)
            break
        except OSError:
            time.sleep(0.1)
    with open(STATE, 'w') as f:
        json.dump({'pid': p.pid, 'port': port, 'scratch': scratch}, f)
    print(f'started pid {p.pid}, MCP and GUI driver on http://127.0.0.1:{port}/mcp')


def rpc(method, params, port=None):
    port = port or load()['port']
    body = json.dumps({'jsonrpc': '2.0', 'id': 1, 'method': method, 'params': params}).encode()
    req = urllib.request.Request(f'http://127.0.0.1:{port}/mcp', body, {'Content-Type': 'application/json'})
    with urllib.request.urlopen(req, timeout=600) as r:
        return json.loads(r.read())


def tool(name, arguments, out=None):
    r = rpc('tools/call', {'name': name, 'arguments': arguments})['result']
    for c in r['content']:
        if c['type'] == 'image':
            path = out or 'view.png'
            with open(path, 'wb') as f:
                f.write(base64.b64decode(c['data']))
            print(f'[image saved to {path}]')
        else:
            print(c['text'])
    if r.get('isError'):
        sys.exit(1)


def tool_text(name, arguments):
    """Calls a tool and returns its text (nothing printed, no exit on an
    error result); for scripts built on this one."""
    r = rpc('tools/call', {'name': name, 'arguments': arguments})['result']
    return '\n'.join(c['text'] for c in r['content'] if c['type'] == 'text')


def target(args):
    """A ref (e12), a label, or x y."""
    if len(args) >= 2 and all(a.replace('.', '', 1).lstrip('-').isdigit() for a in args[:2]):
        return {'x': float(args[0]), 'y': float(args[1])}
    a = args[0]
    if a.startswith('e') and a[1:].isdigit():
        return {'ref': a}
    return {'label': a}


def key(combo):
    parts = combo.split('+')
    names = {'return': 'Enter', 'esc': 'Escape', 'backslash': 'Backslash'}
    k = names.get(parts[-1].lower(), parts[-1] if len(parts[-1]) > 1 else parts[-1].upper())
    return {'key': k, 'modifiers': '+'.join(parts[:-1])}


def main():
    if len(sys.argv) < 2:
        print(__doc__)
        return
    cmd, args = sys.argv[1], sys.argv[2:]

    def flag(f):
        if f in args:
            args.remove(f)
            return True
        return False

    if cmd == 'start':
        start(args)
    elif cmd == 'snapshot':
        tool('ui_snapshot', {})
    elif cmd == 'state':
        tool('ui_state', {})
    elif cmd == 'click':
        double, right = flag('--double'), flag('--right')
        a = target(args)
        if double:
            a['double'] = True
        if right:
            a['button'] = 'right'
        tool('ui_click', a)
    elif cmd == 'drag':
        mods = None
        if '--mods' in args:
            i = args.index('--mods')
            mods = args[i + 1]
            args = args[:i] + args[i + 2:]
        x1, y1, x2, y2 = map(float, args[:4])
        a = {'x': x1, 'y': y1, 'to_x': x2, 'to_y': y2}
        if mods:
            a['modifiers'] = mods
        tool('ui_drag', a)
    elif cmd == 'key':
        tool('ui_press', key(args[0]))
    elif cmd == 'type':
        tool('ui_type', {'text': args[0]})
    elif cmd == 'wait':
        tool('ui_wait_for', {'text': args[0]})
    elif cmd == 'shot':
        out, rest = args[0], args[1:]
        a = {}
        if '--max' in rest:
            a['max_size'] = int(rest[rest.index('--max') + 1])
        if '--crop' in rest:
            x, y, w, h = map(float, rest[rest.index('--crop') + 1].split(','))
            a.update(x=x, y=y, width=w, height=h)
        elif rest and not rest[0].startswith('--'):
            a.update(target(rest))
        tool('ui_screenshot', a, out)
    elif cmd == 'call':
        out = None
        if '--out' in args:
            i = args.index('--out')
            out = args[i + 1]
            args = args[:i] + args[i + 2:]
        tool(args[0], json.loads(args[1]) if len(args) > 1 else {}, out)
    elif cmd == 'ops':
        r = rpc('tools/call', {'name': 'list_operations', 'arguments': {}})['result']
        for o in json.loads(r['content'][0]['text']):
            print(f"{o['name']:22} {o['group']:10} {o['title']}")
    elif cmd == 'stop':
        s = load()
        # The app runs in its own process group (start_new_session), and a
        # restart it makes (software drawing after the GPU ran out of
        # memory) stays in that group under a new pid: stop the group.
        try:
            if hasattr(os, 'killpg'):
                os.killpg(s['pid'], 15)
            else:
                os.kill(s['pid'], 15)
        except ProcessLookupError:
            pass
        os.remove(STATE)
        print('stopped')
    else:
        print(__doc__)


if __name__ == '__main__':
    main()
