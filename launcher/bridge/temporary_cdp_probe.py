"""VM-only, temporary Steam CDP inspection. Never calls an install/start method."""
import base64
from contextlib import contextmanager
import hashlib
import ipaddress
import json
import os
from pathlib import Path
import shutil
import signal
import socket
import struct
import subprocess
import time
from urllib.parse import urlsplit
from urllib.request import ProxyHandler, build_opener

PORT = 8080
HTTP = build_opener(ProxyHandler({}))
STEAM = None
_last_handshake_failure = None


class Blocked(Exception):
    pass


class CDPHandshakeError(Blocked):
    def __init__(self, status, reason):
        self.status = status
        self.reason = reason
        self.retryable = status in (404, 409, 503)
        super().__init__(f'CDP WebSocket: HTTP {status}; {reason}.')


def report_handshake(error):
    global _last_handshake_failure
    failure = (error.status, error.reason)
    if failure != _last_handshake_failure:
        print(json.dumps({'cdp_handshake': {'http_status': error.status, 'reason': error.reason, 'retryable': error.retryable}}), flush=True)
        _last_handshake_failure = failure


def command(args, timeout=10):
    return subprocess.run(args, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL,
                          text=True, timeout=timeout)


def client_pids():
    result = command(['pgrep', '-u', str(os.getuid()), '-x', 'steam|steamwebhelper'])
    return [int(pid) for pid in result.stdout.split()]


def bindings():
    result = command(['ss', '-H', '-ltn', 'sport', '=', f':{PORT}'])
    if result.returncode:
        raise Blocked('ss не смог проверить адрес CDP.')
    return [line.split()[3] for line in result.stdout.splitlines() if line.strip()]


def assert_loopback(addresses):
    for address in addresses:
        host = address.rsplit(':', 1)[0].strip('[]')
        if not ipaddress.ip_address(host).is_loopback:
            raise Blocked('Steam открыл CDP не на loopback; тест остановлен, клиент будет закрыт.')


def stop_client(force=False):
    try:
        subprocess.run([STEAM, '-shutdown'], stdout=subprocess.DEVNULL,
                       stderr=subprocess.DEVNULL, timeout=12)
    except subprocess.TimeoutExpired:
        pass
    deadline = time.monotonic() + 10
    while client_pids() and time.monotonic() < deadline:
        time.sleep(.25)
    if not force and client_pids():
        raise Blocked('Steam не завершился штатно; CDP не включался. Принудительное закрытие исходного клиента не выполнялось.')
    # Only this VM user's Steam client/helpers; never game executables or other processes.
    for sig in (signal.SIGTERM, signal.SIGKILL):
        for pid in client_pids():
            try:
                process = Path(f'/proc/{pid}')
                if process.stat().st_uid == os.getuid() and process.joinpath('comm').read_text().strip() in ('steam', 'steamwebhelper'):
                    os.kill(pid, sig)
            except (FileNotFoundError, ProcessLookupError):
                pass
        deadline = time.monotonic() + 3
        while client_pids() and time.monotonic() < deadline:
            time.sleep(.2)
    if client_pids() or bindings():
        raise Blocked('Не удалось подтвердить остановку Steam/CDP. Обычный клиент не запускался.')


def launch(args):
    subprocess.Popen([STEAM] + args, stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL,
                     stderr=subprocess.DEVNULL, start_new_session=True)


def exact(sock, length):
    data = b''
    while len(data) < length:
        chunk = sock.recv(length - len(data))
        if not chunk:
            raise Blocked('CDP закрыл соединение.')
        data += chunk
    return data


def frame(sock, payload, opcode=1):
    mask = os.urandom(4)
    size = len(payload)
    head = bytes([0x80 | opcode, 0x80 | size]) if size < 126 else bytes([0x80 | opcode, 0x80 | 126]) + struct.pack('!H', size)
    sock.sendall(head + mask + bytes(value ^ mask[i % 4] for i, value in enumerate(payload)))


def websocket_handshake(sock, url):
    key = base64.b64encode(os.urandom(16)).decode()
    host = f'[{url.hostname}]' if url.hostname == '::1' else url.hostname
    target = url.path + (f'?{url.query}' if url.query else '')
    request = (f'GET {target} HTTP/1.1\r\nHost: {host}:{PORT}\r\n'
               f'Upgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: {key}\r\nSec-WebSocket-Version: 13\r\n\r\n')
    sock.sendall(request.encode('ascii'))
    header = b''
    while not header.endswith(b'\r\n\r\n') and len(header) < 16384:
        header += exact(sock, 1)
    if not header.endswith(b'\r\n\r\n'):
        raise CDPHandshakeError(0, 'headers_too_large')
    lines = header[:-4].split(b'\r\n')
    status_line = lines.pop(0).split(b' ', 2)
    if len(status_line) < 2 or status_line[0] != b'HTTP/1.1' or not status_line[1].isdigit():
        raise CDPHandshakeError(0, 'invalid_http_response')
    status = int(status_line[1])
    headers = {}
    for line in lines:
        name, separator, value = line.partition(b':')
        if not separator or not name:
            raise CDPHandshakeError(status, 'invalid_http_headers')
        headers.setdefault(name.lower(), []).append(value.strip())
    if status != 101:
        reason = {400:'bad_upgrade_request',401:'authentication_required',403:'forbidden',
                  404:'target_unavailable',409:'target_not_ready',503:'debugger_not_ready'}.get(status, 'upgrade_rejected')
        # Inspect only a bounded error body to classify an Origin rejection.
        # Never include raw bodies, session URLs, keys or other headers in logs.
        length = headers.get(b'content-length', [b'0'])
        if len(length) == 1 and length[0].isdigit():
            body = exact(sock, min(int(length[0]), 512)).lower()
            if status == 403 and b'origin' in body:
                reason = 'origin_rejected'
        raise CDPHandshakeError(status, reason)
    accept = base64.b64encode(hashlib.sha1((key + '258EAFA5-E914-47DA-95CA-C5AB0DC85B11').encode()).digest())
    if [value.lower() for value in headers.get(b'upgrade', [])] != [b'websocket']:
        raise CDPHandshakeError(status, 'invalid_upgrade_header')
    connection = b','.join(headers.get(b'connection', [])).lower().split(b',')
    if b'upgrade' not in [value.strip() for value in connection]:
        raise CDPHandshakeError(status, 'invalid_connection_header')
    if headers.get(b'sec-websocket-accept') != [accept]:
        raise CDPHandshakeError(status, 'invalid_websocket_accept')


def evaluate(debug_url, expression):
    if not isinstance(debug_url, str) or any(ord(char) <= 32 or ord(char) >= 127 for char in debug_url):
        raise Blocked('Некорректный локальный CDP endpoint.')
    url = urlsplit(debug_url)
    if url.scheme != 'ws' or url.hostname not in ('127.0.0.1', 'localhost', '::1') or url.port != PORT or not url.path.startswith('/devtools/') or url.username is not None or url.password is not None or url.fragment:
        raise Blocked('CDP target не является ожидаемым локальным endpoint.')
    address = '::1' if url.hostname == '::1' else '127.0.0.1'
    with socket.create_connection((address, PORT), timeout=6) as sock:
        websocket_handshake(sock, url)
        frame(sock, json.dumps({'id': 1, 'method': 'Runtime.evaluate', 'params': {
            'expression': expression, 'returnByValue': True, 'awaitPromise': True}}).encode())
        message = b''
        while True:
            first, second = exact(sock, 2)
            size = second & 127
            if size == 126:
                size = struct.unpack('!H', exact(sock, 2))[0]
            elif size == 127:
                size = struct.unpack('!Q', exact(sock, 8))[0]
            if size > 2 * 1024 * 1024:
                raise Blocked('Неожиданно большой CDP-ответ.')
            mask = exact(sock, 4) if second & 128 else None
            payload = exact(sock, size)
            if mask:
                payload = bytes(value ^ mask[i % 4] for i, value in enumerate(payload))
            opcode = first & 15
            if opcode == 8:
                raise Blocked('CDP закрыл соединение.')
            if opcode == 9:
                frame(sock, payload, 10)
                continue
            if opcode not in (0, 1):
                continue
            message += payload
            if not first & 128:
                continue
            result = json.loads(message)
            message = b''
            if result.get('id') == 1:
                if 'error' in result or 'exceptionDetails' in result.get('result', {}):
                    return None
                return result.get('result', {}).get('result', {}).get('value')


EXPRESSION = r'''(async () => {
  const store = globalThis.appStore, installs = globalThis.SteamClient?.Installs;
  let apps;
  try { apps = store?.allApps; } catch { return null; }
  if (!Array.isArray(apps) || store.m_bIsInitialized !== true || apps.length === 0) return null;
  const checkable = apps.filter(app => typeof app.BIsOwned === 'function');
  const owned = checkable.filter(app => app.BIsOwned());
  let info = null, infoError = null;
  if (typeof installs?.GetInstallManagerInfo === 'function') {
    try {
      const data = await Promise.race([installs.GetInstallManagerInfo(), new Promise((_, reject) => setTimeout(() => reject(new Error()), 3000))]);
      info = {state: data?.eInstallState ?? null, app_count: Array.isArray(data?.rgAppIDs) ? data.rgAppIDs.length : null};
    } catch { infoError = 'read_failed_or_timed_out'; }
  }
  let covers = 0;
  for (const app of owned) {
    try { const url = store.GetVerticalCapsuleURLForApp?.(app); if (typeof url === 'string' && url.length > 0) covers++; } catch {}
  }
  return {allApps_available: true, initialized: store.m_bIsInitialized === true,
    catalog_count: apps.length, BIsOwned_callable_count: checkable.length, owned_count: owned.length,
    named_owned_count: owned.filter(app => typeof app.display_name === 'string' && app.display_name.trim().length > 0).length,
    cover_urls_resolved_count: covers,
    GetInstallManagerInfo_available: typeof installs?.GetInstallManagerInfo === 'function',
    install_manager_read: info, install_manager_read_error: infoError,
    ContinueInstall_available: typeof installs?.ContinueInstall === 'function', ContinueInstall_called: false};
})()'''


@contextmanager
def temporary_session(seconds=90, allow_install=False):
    global STEAM
    release = Path('/etc/os-release').read_text().lower()
    virt = command(['systemd-detect-virt', '--vm']).stdout.strip()
    if 'bazzite' not in release or virt not in ('qemu', 'kvm'):
        raise Blocked('Разрешена только Bazzite в QEMU/KVM; Steam не изменён.')
    STEAM = shutil.which('steam')
    if not STEAM or not shutil.which('ss') or not shutil.which('pgrep'):
        raise Blocked('Нужны уже установленные steam, ss и pgrep; ничего не устанавливалось.')
    if bindings():
        raise Blocked('Порт 8080 уже занят: исходное состояние не изменено.')
    home = Path.home()
    for root in (home / '.local/share/Steam', home / '.steam/steam', home / '.steam/root'):
        if (root / '.cef-enable-remote-debugging').exists():
            raise Blocked('Найден постоянный маркер CDP; он не изменён. Временный тест не запускался.')
    if not client_pids():
        raise Blocked('Сначала войдите в уже установленный официальный Steam в VM.')
    print('VM-only: Steam временно перезапустится; ' + ('установка только после подтверждения в StillConsole.' if allow_install else 'установки не вызываются.'), flush=True)
    signal.signal(signal.SIGTERM, lambda *_: (_ for _ in ()).throw(KeyboardInterrupt()))
    signal.signal(signal.SIGALRM, lambda *_: (_ for _ in ()).throw(Blocked('Истёк лимит теста.')))
    signal.alarm(120)
    debug_started = False
    try:
        stop_client()
        debug_started = True
        launch(['-cef-enable-debugging', '-devtools-address', '127.0.0.1', '-devtools-port', str(PORT)])
        signal.alarm(seconds)
        yield
    finally:
        signal.alarm(0)
        signal.signal(signal.SIGINT, signal.SIG_IGN)
        signal.signal(signal.SIGTERM, signal.SIG_IGN)
        if debug_started:
            stop_client(force=True)
            launch([])
            for _ in range(10):
                time.sleep(1)
                if bindings():
                    stop_client(force=True)
                    raise Blocked('Обычный запуск Steam снова включил CDP; клиент остановлен. Нужна проверка настроек запуска VM.')
            print(json.dumps({'cdp_disabled': True, 'normal_steam_restart_requested': True}), flush=True)


def main():
    with temporary_session(90):
        deadline = time.monotonic() + 90
        while time.monotonic() < deadline:
            addresses = bindings()
            assert_loopback(addresses)
            if addresses:
                try:
                    with HTTP.open(f'http://127.0.0.1:{PORT}/json/list', timeout=2) as response:
                        targets = json.loads(response.read(2 * 1024 * 1024))
                    targets.sort(key=lambda target: target.get('title') != 'SharedJSContext')
                    for target in targets:
                        if time.monotonic() >= deadline:
                            break
                        url = target.get('webSocketDebuggerUrl')
                        if url:
                            try:
                                result = evaluate(url, EXPRESSION)
                            except CDPHandshakeError as error:
                                report_handshake(error)
                                if not error.retryable:
                                    raise
                                continue
                            if result and result.get('initialized') is True and result.get('catalog_count', 0) > 0:
                                print(json.dumps({'cdp_bindings': addresses, 'probe': result}, ensure_ascii=False), flush=True)
                                return
                except (OSError, ValueError):
                    pass
            time.sleep(1)
        raise Blocked('За 90 секунд Steam UI не предоставил initialized=true и непустой appStore.allApps; доступ к готовому каталогу не доказан.')


if __name__ == '__main__':
    try:
        main()
    except KeyboardInterrupt:
        print('Тест прерван; выполнена процедура отключения CDP.')
        raise SystemExit(130)
    except Blocked as error:
        print(json.dumps({'blocker': str(error)}, ensure_ascii=False))
        raise SystemExit(1)
    except Exception as error:
        print(json.dumps({'blocker': type(error).__name__}))
        raise SystemExit(1)
