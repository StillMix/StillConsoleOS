"""Read-only VM diagnostic. No Steam calls, installs, credentials or raw session URLs."""
import json
from pathlib import Path
from urllib.error import HTTPError
from urllib.request import ProxyHandler, build_opener

for line in Path('/etc/os-release').read_text().splitlines():
    if line.startswith('PRETTY_NAME='):
        print(line)

opener = build_opener(ProxyHandler({}))
for port, path in ((8080, '/json/list'), (9222, '/json/list'), (1337, '/')):
    try:
        with opener.open(f'http://127.0.0.1:{port}{path}', timeout=2) as response:
            if port == 1337:
                print('Decky candidate 1337 HTTP', response.status)
                continue
            targets = json.loads(response.read(1024 * 1024))
            print('CDP', port, [
                {'type': target.get('type'),
                 'steam_ui': any(marker in target.get('url', '').lower()
                                 for marker in ('steamui', 'steamloopback.host')),
                 'debugger_available': bool(target.get('webSocketDebuggerUrl'))}
                for target in targets
            ])
    except HTTPError as error:
        print('Port', port, 'HTTP', error.code)
    except Exception as error:
        print('Port', port, type(error).__name__)
