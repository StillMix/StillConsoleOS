"""VM-only read-only install API inspection; never opens or advances a wizard."""
import json
import time
import temporary_cdp_probe as cdp


EXPRESSION = r'''(async () => {
  const app = globalThis.App, store = globalThis.appStore;
  if (!store?.m_bIsInitialized || !store.allApps?.length ||
      typeof app?.BHasCurrentUser !== 'function' || !app.BHasCurrentUser()) return null;
  const installs = globalThis.SteamClient?.Installs;
  const folders = globalThis.SteamClient?.InstallFolder;
  const methods = Object.fromEntries([
    'GetInstallManagerInfo', 'OpenInstallWizard', 'SetAppList',
    'SetInstallFolder', 'ContinueInstall', 'CancelInstall',
  ].map(name => [name, typeof installs?.[name] === 'function']));
  const bounded = call => Promise.race([
    call(), new Promise((_, reject) => setTimeout(() => reject(new Error('timeout')), 2500)),
  ]);
  const number = value => typeof value === 'number' && Number.isFinite(value) ? value : null;
  let manager = null, manager_error = null, disks = null, disks_error = null;
  if (methods.GetInstallManagerInfo) {
    try {
      const info = await bounded(() => installs.GetInstallManagerInfo());
      manager = {fields: Object.keys(info ?? {}).sort(),
        state: number(info?.eInstallState), current_appid: number(info?.currentAppID),
        apps: Array.isArray(info?.rgAppIDs) ? info.rgAppIDs.map(item => ({
          appid: number(typeof item === 'number' ? item : item?.nAppID),
          required_bytes: number(item?.lDiskSpaceRequiredBytes),
        })) : null,
        folder: number(info?.iInstallFolder), required_bytes: number(info?.nDiskSpaceRequired),
        available_bytes: number(info?.nDiskSpaceAvailable), error_code: number(info?.eAppError),
        can_change_folder: typeof info?.bCanChangeInstallFolder === 'boolean' ? info.bCanChangeInstallFolder : null};
    } catch { manager_error = 'read_failed_or_timed_out'; }
  }
  if (typeof folders?.GetInstallFolders === 'function') {
    try {
      const list = await bounded(() => folders.GetInstallFolders());
      if (!Array.isArray(list)) disks_error = 'unexpected_response_shape';
      else disks = list.map(folder => ({fields: Object.keys(folder).sort(),
        index: number(folder.nFolderIndex), mounted: folder.bIsMounted === true,
        default: folder.bIsDefaultFolder === true}));
    } catch { disks_error = 'read_failed_or_timed_out'; }
  }
  return {initialized: true, methods,
    GetInstallFolders_available: typeof folders?.GetInstallFolders === 'function',
    manager, manager_error, disks, disks_error,
    wizard_opened: false, ContinueInstall_called: false};
})()'''


def inspect():
    deadline = time.monotonic() + 90
    while time.monotonic() < deadline:
        addresses = cdp.bindings()
        cdp.assert_loopback(addresses)
        if addresses:
            try:
                with cdp.HTTP.open('http://127.0.0.1:8080/json/list', timeout=2) as response:
                    targets = json.loads(response.read(2 * 1024 * 1024))
                targets.sort(key=lambda target: target.get('title') != 'SharedJSContext')
                for target in targets:
                    if time.monotonic() >= deadline:
                        break
                    debug = target.get('webSocketDebuggerUrl')
                    result = cdp.evaluate(debug, EXPRESSION) if debug else None
                    if result and result.get('initialized') is True:
                        print(json.dumps({'install_probe': result}, ensure_ascii=False), flush=True)
                        return
            except (OSError, ValueError):
                pass
        time.sleep(1)
    raise cdp.Blocked('Steam UI не предоставил данные установки за 90 секунд.')


if __name__ == '__main__':
    try:
        with cdp.temporary_session(90):
            inspect()
    except KeyboardInterrupt:
        raise SystemExit(130)
    except cdp.Blocked as error:
        print(json.dumps({'blocker': str(error)}, ensure_ascii=False))
        raise SystemExit(1)
