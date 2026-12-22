"""Ten-minute Bazzite VM session: live catalog and explicitly confirmed installs."""
import base64
import json
import os
from pathlib import Path
import signal
import shutil
import socket
import subprocess
import tempfile
import time
from urllib.parse import urlsplit
import temporary_cdp_probe as cdp
from vm_install_bridge import InstallBridge

CATALOG = r'''(() => {
  const store = globalThis.appStore, app = globalThis.App;
  if (!store?.m_bIsInitialized || !Array.isArray(store.allApps)) return null;
  if (typeof app?.BHasCurrentUser !== 'function' || !app.BHasCurrentUser()) return null;
  const id = app.GetCurrentUser()?.strSteamID;
  if (typeof id !== 'string' || !/^[0-9]{17}$/.test(id)) return null;
  const apps = store.allApps;
  if (!apps.every(game => typeof game.BIsOwned === 'function')) return null;
  const games = apps.filter(game => game.BIsOwned()).map(game => {
    let cover = null;
    try { cover = store.GetVerticalCapsuleURLForApp(game); } catch {}
    if (typeof cover === 'string') {
      try { const url = new URL(cover, location.href); url.search = ''; url.hash = ''; cover = url.href; } catch { cover = null; }
    }
    return {appid: game.appid, name: game.display_name, app_type: game.app_type ?? null, cover};
  });
  if (games.some(game => !Number.isInteger(game.appid) || game.appid <= 0 || game.appid > 4294967295 || typeof game.name !== 'string' || !game.name.trim())) return null;
  return {source:'steam-ui-vm-dev', initialized:true, account_id:id, games, downloads:stillConsoleDownloadSnapshot()};
})()'''


def safe_asset(url, appid):
    if not isinstance(url, str):
        return False
    parsed = urlsplit(url)
    host = parsed.hostname or ''
    allowed = host == 'steamloopback.host' or host == 'cdn.akamai.steamstatic.com' or host.endswith('.steamstatic.com') or host.endswith('.steamcontent.com') or host.endswith('.steampowered.com')
    parts = parsed.path.split('/')
    app_asset = str(appid) in parts or parts[-1].startswith(f'{appid}_library_')
    image_path = parsed.path.startswith(('/images/apps/', '/appcache/librarycache/', '/librarycache/', '/steam/apps/', '/store_item_assets/steam/apps/'))
    return (parsed.scheme == 'https' and allowed and not parsed.username and not parsed.password
            and not parsed.query and not parsed.fragment and app_asset and image_path)


def read_catalog():
    cdp.assert_loopback(cdp.bindings())
    with cdp.HTTP.open('http://127.0.0.1:8080/json/list', timeout=2) as response:
        targets = json.loads(response.read(2 * 1024 * 1024))
    targets.sort(key=lambda target: target.get('title') != 'SharedJSContext')
    for target in targets:
        debug = target.get('webSocketDebuggerUrl')
        if debug:
            try:
                data = cdp.evaluate(debug, Path(__file__).with_name('download_state.js').read_text() + '\n' + CATALOG)
            except cdp.CDPHandshakeError as error:
                cdp.report_handshake(error)
                if not error.retryable:
                    raise
                continue
            if data is not None:
                return debug, data
    return None, None


def capture_cover(debug, url, appid, destination):
    if not safe_asset(url, appid):
        return None
    expression = '''(async()=>{try{
      const response=await fetch(%s,{credentials:'omit',cache:'force-cache',signal:AbortSignal.timeout(2500)});
      if(!response.ok)return null;
      const blob=await response.blob();if(blob.size>1024*1024)return null;
      return await new Promise(resolve=>{const reader=new FileReader();reader.onload=()=>resolve(reader.result);reader.onerror=()=>resolve(null);reader.readAsDataURL(blob)});
    }catch{return null}})()''' % json.dumps(url)
    data = cdp.evaluate(debug, expression)
    if not isinstance(data, str) or not data.startswith('data:image/') or ';base64,' not in data:
        return None
    image = base64.b64decode(data.split(';base64,', 1)[1], validate=True)
    ext = 'png' if image.startswith(b'\x89PNG\r\n\x1a\n') else 'jpg' if image.startswith(b'\xff\xd8\xff') else 'webp' if image.startswith(b'RIFF') and image[8:12] == b'WEBP' else None
    if not ext or len(image) > 1024 * 1024:
        return None
    destination.mkdir(parents=True, exist_ok=True)
    (destination / f'{appid}.{ext}').write_bytes(image)
    return ext


def publish(path, data, covers, end):
    snapshot = {key: data[key] for key in ('source', 'initialized', 'account_id')}
    snapshot.update(observed_at=int(time.time()), expires_at=min(int(end), int(time.time()) + 15), games=[
        {key: game[key] for key in ('appid', 'name', 'app_type')} | {'cover_ext': covers.get((data['account_id'], game['appid']))}
        for game in data['games']
    ])
    downloads = data.get('downloads', {})
    snapshot['downloads'] = {key: downloads[key] for key in ('available', 'observed_at', 'revision', 'items', 'diagnostics') if key in downloads}
    temporary = path.with_suffix('.tmp')
    temporary.write_text(json.dumps(snapshot, ensure_ascii=False))
    temporary.chmod(0o600)
    temporary.replace(path)
    logged = getattr(publish, '_download_values', set())
    for item in downloads.get('items', []):
        key = (str(path), item['appid'])
        has_values=(item.get('total_bytes') or 0)>0 or bool(item.get('progress_entries'))
        if item['appid'] in (15100, 228980) and key not in logged and has_values:
            logged.add(key)
            print(json.dumps({'download_values': {'stage': 'json', 'appid': item['appid'], 'data': {field: item.get(field) for field in ('downloaded_bytes','total_bytes','bytes_per_second','seconds_remaining','progress_entries')}}}), flush=True)
    publish._download_values = logged


def main():
    project = Path(__file__).resolve().parents[1]
    binary = project / 'backend/target/release/stillconsole-backend'
    if not binary.is_file() or not (project / 'dist/index.html').is_file():
        raise cdp.Blocked('Нет собранных backend/dist в общем проекте.')
    with socket.socket() as test:
        if test.connect_ex(('127.0.0.1', 8765)) == 0:
            raise cdp.Blocked('Порт 8765 занят. Завершите предыдущий dev-backend перед VM-сессией.')
    # This guard/lifecycle is shared with the verified VM probe. It refuses Ubuntu/bare metal.
    with cdp.temporary_session(600, allow_install=True):
        end = time.time() + 595
        ready = time.monotonic() + 90
        signal.alarm(90)
        with tempfile.TemporaryDirectory(prefix='stillconsole-vm-') as directory:
            runtime = Path(directory)
            snapshot = runtime / 'catalog.json'
            covers = {}
            attempts = {}
            backend = None
            download_trace = None
            download_values = set()
            raw_download_values = {}
            install_bridge = InstallBridge(runtime / 'install.sock')
            try:
                while time.time() < end:
                    try:
                        debug, data = read_catalog()
                    except (OSError, ValueError):
                        debug, data = None, None
                    if data is None:
                        install_bridge.update(None)
                        snapshot.unlink(missing_ok=True)  # Never retain another account's live ownership.
                        if backend is None and time.monotonic() > ready:
                            raise cdp.Blocked('Steam UI не предоставил текущего пользователя и готовый каталог за 90 секунд.')
                        time.sleep(2)
                        continue
                    install_bridge.update(debug)
                    native = data.get('downloads', {})
                    for sample in native.get('diagnostics', []):
                        signature=json.dumps(sample['raw']['progress'],sort_keys=True)
                        if raw_download_values.get(sample['appid']) != signature:
                            raw_download_values[sample['appid']]=signature
                            print(json.dumps({'download_values': {'stage': 'steam', 'appid': sample['appid'], **sample['raw']}}, ensure_ascii=False), flush=True)
                    for item in native.get('items', []):
                        has_values=(item.get('total_bytes') or 0)>0 or bool(item.get('progress_entries'))
                        if item['appid'] in (15100,228980) and ('js',item['appid']) not in download_values and has_values:
                            download_values.add(('js',item['appid']))
                            print(json.dumps({'download_values': {'stage': 'js', 'appid': item['appid'], 'data': {field:item.get(field) for field in ('downloaded_bytes','total_bytes','bytes_per_second','seconds_remaining','progress_entries')}}}), flush=True)
                    trace = json.dumps(native.get('trace', {}), sort_keys=True)
                    if trace != download_trace:
                        download_trace = trace
                        print(json.dumps({'download_source': {'available': native.get('available'), 'shape': native.get('trace'),
                            'appids': [item['appid'] for item in native.get('items', [])[:20]]}}), flush=True)
                    publish(snapshot, data, covers, end)
                    if backend is None:
                        signal.alarm(max(1, int(end - time.time())))
                        env = os.environ.copy()
                        env['STILLCONSOLE_VM_DEV_CATALOG'] = str(snapshot)
                        env['STILLCONSOLE_VM_INSTALL_SOCKET'] = str(runtime / 'install.sock')
                        local_binary = runtime / 'stillconsole-backend'
                        shutil.copyfile(binary, local_binary)
                        local_binary.chmod(0o700)
                        backend = subprocess.Popen([str(local_binary), str(project / 'dist')], env=env)
                        print(json.dumps({'session_ready': {'cdp_loopback': True, 'initialized': data['initialized'], 'catalog_count': len(data['games'])}}), flush=True)
                        print('VM dev, максимум 10 минут: http://127.0.0.1:8765/ ; Ctrl+C завершает с очисткой CDP.', flush=True)
                    elif backend.poll() is not None:
                        raise cdp.Blocked('Dev-backend завершился.')
                    # Incremental cover copies keep the live lease fresh while large libraries load.
                    deadline = time.monotonic() + 3
                    for game in data['games']:
                        if time.monotonic() >= deadline:
                            break
                        key = (data['account_id'], game['appid'])
                        if key in covers or time.monotonic() - attempts.get(key, -1000) < 60:
                            continue
                        attempts[key] = time.monotonic()
                        try:
                            ext = capture_cover(debug, game.get('cover'), game['appid'], runtime / 'covers' / data['account_id'])
                        except (OSError, ValueError):
                            ext = None
                        if ext:
                            covers[key] = ext
                    publish(snapshot, data, covers, end)
                    time.sleep(2)
            finally:
                # Ignore a second Ctrl+C until both the process and Steam's CDP listener are closed.
                signal.signal(signal.SIGINT, signal.SIG_IGN)
                signal.signal(signal.SIGTERM, signal.SIG_IGN)
                signal.alarm(0)
                snapshot.unlink(missing_ok=True)
                install_bridge.close()
                if backend is not None and backend.poll() is None:
                    backend.terminate()
                    try:
                        backend.wait(timeout=8)
                    except subprocess.TimeoutExpired:
                        backend.kill()
                        backend.wait(timeout=3)


if __name__ == '__main__':
    try:
        main()
    except KeyboardInterrupt:
        print('VM dev завершён; выполнена очистка.')
    except cdp.Blocked as error:
        print(json.dumps({'blocker': str(error)}, ensure_ascii=False))
        raise SystemExit(1)
    except Exception as error:
        print(json.dumps({'blocker': type(error).__name__}))
        raise SystemExit(1)
