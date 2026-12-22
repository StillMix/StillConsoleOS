// Temporary Steam UI context only. State names/signatures referenced from:
// SteamClientHomebrew/Millennium, steam-client/Installs.ts (reference, no SDK copied).
// This function never accepts EULAs, passwords, CD keys or licenses.
async function stillConsoleInstall(request) {
  const installs = globalThis.SteamClient?.Installs;
  const diskApi = globalThis.SteamClient?.InstallFolder;
  const store = globalThis.appStore;
  const app = globalThis.App;
  const key = '__stillConsoleInstallSession';
  const deadline = Date.now() + 4300;
  let lastInfo = null;
  const release = session => {
    if (session?.timer) clearTimeout(session.timer);
  };
  const fail = code => {
    const session = globalThis[key];
    return { ok: false, code, appid: request.appid,
      detail: { state: lastInfo?.eInstallState, apps: ids(lastInfo), current: lastInfo?.currentAppID,
        folder: lastInfo?.iInstallFolder, required: lastInfo?.nDiskSpaceRequired, error: lastInfo?.eAppError,
        uri_triggered: session?.uriTriggered === true, app_fields: Object.keys(lastInfo?.rgApps?.[0] ?? {}) } };
  };
  const owned = () => app?.BHasCurrentUser?.() === true &&
    app.GetCurrentUser()?.strSteamID === request.account && store?.m_bIsInitialized === true &&
    store.allApps?.some(game => game.appid === request.appid && game.BIsOwned?.() === true);
  const ids = info => {
    const list = info?.rgApps ?? info?.rgAppIDs;
    const id = value => typeof value === 'number' && Number.isSafeInteger(value) && value > 0 ? value :
      typeof value === 'string' && /^[1-9][0-9]*$/.test(value) && Number.isSafeInteger(Number(value)) ? Number(value) : NaN;
    if (Array.isArray(list)) return list.map(item => id(typeof item === 'object' && item !== null ? item.nAppID ?? item.appid : item));
    if (list && typeof list === 'object') return Object.entries(list).map(([key, item]) => {
      const explicit = typeof item === 'object' && item !== null ? item.nAppID ?? item.appid : undefined;
      return explicit !== undefined && id(explicit) !== id(key) ? NaN : id(key);
    });
    return [];
  };
  const matches = info => {
    const list = ids(info);
    return list.length === 1 && list[0] === request.appid &&
      (info.currentAppID === 0 || info.currentAppID === request.appid);
  };
  const numeric = value => typeof value === 'number' && Number.isSafeInteger(value) && value >= 0;
  const log = (event, info) => {
    const record = JSON.stringify({ event, appid: request.appid, state: info?.eInstallState,
      apps: ids(info), current: info?.currentAppID, folder: info?.iInstallFolder,
      required: info?.nDiskSpaceRequired, error: info?.eAppError });
    if (globalThis.__stillConsoleInstallLog !== record) console.info('[StillConsole install]', record);
    globalThis.__stillConsoleInstallLog = record;
  };
  const bounded = call => {
    if (Date.now() >= deadline) throw new Error('install deadline exceeded');
    return Promise.race([call(), new Promise((_, reject) => setTimeout(() => reject(new Error('Steam read timeout')), Math.min(1400, deadline - Date.now())))]);
  };
  const read = () => bounded(() => installs.GetInstallManagerInfo()).then(info => { lastInfo = info; return info });
  const disks = () => bounded(() => diskApi.GetInstallFolders());
  const showConfig = 7, showEulas = 8, showPassword = 6;
  if (!Number.isInteger(request.appid) || request.appid <= 0 || !owned()) return fail('account_or_license_changed');
  if (!['GetInstallManagerInfo', 'SetInstallFolder', 'ContinueInstall', 'CancelInstall']
    .every(name => typeof installs?.[name] === 'function') || typeof diskApi?.GetInstallFolders !== 'function') return fail('api_unavailable');
  const prior = globalThis[key];
  if (request.op === 'cancel') {
    if (!prior || prior.ticket !== request.ticket || prior.appid !== request.appid || prior.account !== request.account) return fail('download_control_required');
    prior.cancelWasReady ??= prior.ready || prior.consumed;
    prior.cancelled = true;
    prior.ready = false;
    release(prior);
    const info = await read();
    if (matches(info) && [2,3,4,5,6,7,8,11,12,13].includes(info.eInstallState) && info.bIsBackupInstall !== true && !prior.cancelSent) {
      // Decline/close the selected wizard, including EULA. Never ContinueInstall.
      if (!owned()) return fail('account_or_license_changed');
      prior.cancelSent = true;
      installs.CancelInstall();
      lastInfo = await read();
      while (![0,16].includes(lastInfo.eInstallState) && Date.now() + 250 < deadline) {
        await new Promise(resolve => setTimeout(resolve,100));
        lastInfo = await read();
      }
    }
    if ([0,16].includes(lastInfo.eInstallState) && (prior.cancelSent || !prior.uriTriggered || (prior.cancelWasReady && lastInfo.eInstallState === 16 && matches(lastInfo)))) {
      delete globalThis[key];
      return {ok:true,appid:request.appid,status:'cancelled',wizard_cancelled:true};
    }
    if (prior.cancelSent || (!prior.consumed && [0,1,5].includes(lastInfo.eInstallState))) return {ok:true,appid:request.appid,status:'cancelling'};
    return fail('download_control_required');
  }
  if (request.op === 'download_focus_check') {
    if (!prior?.consumed || prior.cancelled || prior.ticket !== request.ticket || prior.appid !== request.appid ||
        prior.account !== request.account || prior.folder !== request.folder || !numeric(prior.downloadFocusExpires) || prior.downloadFocusExpires < Date.now()) return fail('confirmation_expired');
    const info = await read();
    // State 14 was observed after the VM's successful install request. Only
    // this exact completed wizard is safe; EULA/auth/unknown states stay visible.
    if (!owned() || !matches(info) || info.iInstallFolder !== prior.folder ||
        info.eInstallState !== 14 || info.eAppError !== 0 || info.bIsBackupInstall === true) return fail('steam_required');
    return {ok:true, appid:request.appid, status:'download_focus_safe'};
  }
  // Internal bridge acknowledgement. A browser cannot send this operation to
  // the HTTP API; it is issued only after spawning the exact steam://install URI.
  if (request.op === 'uri_started') {
    if (!prior || prior.ticket !== request.ticket || prior.appid !== request.appid || prior.account !== request.account || prior.consumed) return fail('confirmation_expired');
    prior.uriTriggered = true;
    return {ok:true, appid:request.appid, status:'preparing'};
  }
  if (request.op === 'focus_check') {
    const info = await read();
    if (!prior?.ready || !prior.uriTriggered || prior.invalid || prior.consumed || prior.expires < Date.now() || prior.ticket !== request.ticket || prior.folder !== request.folder || !owned() || !matches(info) || info.nDiskSpaceRequired !== prior.required ||
        info.eInstallState !== showConfig || info.eAppError !== 0 || info.bIsBackupInstall === true || info.iInstallFolder !== prior.folder) return fail('steam_required');
    return {ok:true, appid:request.appid, status:'focus_safe'};
  }
  if (request.op === 'confirm') {
    if (!prior || !prior.ready || prior.cancelled || !prior.uriTriggered || prior.invalid || prior.consumed || prior.ticket !== request.ticket || prior.appid !== request.appid ||
      prior.account !== request.account || prior.folder !== request.folder || prior.expires < Date.now()) return fail('confirmation_expired');
    // Gather fresh disks first, then the manager. No await between the final
    // manager/account checks and ContinueInstall: no second confirmation attempt.
    const folders = await disks();
    const info = await read();
    log('preflight', info);
    const disk = folders.find(item => item.nFolderIndex === prior.folder && item.bIsMounted === true);
    if (!owned() || globalThis[key] !== prior || prior.ticket !== request.ticket || prior.folder !== request.folder || !prior.ready || prior.invalid || prior.consumed || prior.expires < Date.now() || !matches(info)) return fail('appid_changed');
    if (info.eInstallState !== showConfig || info.eAppError !== 0 || info.bIsBackupInstall === true) return fail('steam_required');
    if (!disk || info.iInstallFolder !== prior.folder || !numeric(disk.nFreeSpace) ||
      !numeric(info.nDiskSpaceAvailable) || !numeric(info.nDiskSpaceRequired) || info.nDiskSpaceRequired <= 0 ||
      info.nDiskSpaceRequired !== prior.required || Math.min(disk.nFreeSpace, info.nDiskSpaceAvailable) < info.nDiskSpaceRequired) return fail('disk_or_size_changed');
    prior.consumed = true;
    prior.downloadFocusExpires = Date.now() + 120000;
    release(prior);
    installs.ContinueInstall();
    const after = await read();
    log('continued_once', after);
    return { ok: true, appid: request.appid,
      status: [showEulas, showPassword, 2, 3, 4, 13].includes(after.eInstallState) ? 'steam_required' :
        after.eInstallState === 15 ? 'failed' : 'requested' };
  }
  if (request.op !== 'plan') return fail('invalid_operation');
  let info = await read();
  const ours = prior && prior.appid === request.appid && prior.account === request.account && !prior.consumed;
  if (ours && prior.cancelled) return fail('confirmation_expired');
  if (request.poll === true && (!ours || prior.ticket !== request.ticket)) return fail('confirmation_expired');
  if (ours && Date.now() > (prior.ready ? prior.expires : prior.prepareDeadline)) return fail('wizard_timeout');
  if (ours && prior.invalid) return fail('appid_changed');
  if (!ours && ![0, 14, 15, 16].includes(info.eInstallState)) return fail('steam_busy_or_protected');
  const folders = await disks();
  if (!Array.isArray(folders)) return fail('invalid_disks');
  const folder = request.folder ?? (ours ? prior.folder : folders.find(item => item.bIsDefaultFolder && item.bIsMounted)?.nFolderIndex);
  const disk = folders.find(item => item.nFolderIndex === folder && item.bIsMounted === true);
  if (!disk || !Number.isInteger(folder) || !owned()) return fail('disk_unavailable');
  const session = ours ? prior : { appid: request.appid, account: request.account, consumed: false,
    uriTriggered: false, ready: false, invalid: false, prepareDeadline: Date.now() + 90000 };
  if (ours && session.ticket !== request.ticket) session.prepareDeadline = Date.now() + 90000;
  session.ticket = request.ticket;
  session.folder = folder;
  session.ready = false;
  globalThis[key] = session;
  if (!ours) {
    session.timer = setTimeout(() => { release(session); session.invalid = true; log('wizard_timeout', lastInfo) }, 90000);
    info = await read();
    if (!owned() || ![0, 14, 15, 16].includes(info.eInstallState)) { release(session); delete globalThis[key]; return fail('steam_busy_or_protected') }
  }
  const pending = () => ({ ok: true, status: 'preparing', appid: request.appid, ticket: session.ticket, folder,
    required_bytes: null, available_bytes: info.nDiskSpaceAvailable ?? null, can_install: false,
    trigger_uri: !session.uriTriggered,
    detail: {uri_triggered:session.uriTriggered, state:info.eInstallState, apps:ids(info), current:info.currentAppID},
    disks: folders.map(item => ({index:item.nFolderIndex, label:String(item.strUserLabel || item.strDriveName || `Диск ${item.nFolderIndex + 1}`).slice(0,60), mounted:item.bIsMounted === true, free_bytes:numeric(item.nFreeSpace) ? item.nFreeSpace : null})) });
  if (!session.uriTriggered) return pending();
  if (session.invalid) return fail('appid_changed');
  info = await read();
  log('prepare', info);
  if (!owned() || session.invalid) return fail('appid_changed');
  // A cancelled wizard can still contain the previous game's metadata.
  // Wait for this URI's active configuration; never confirm stale data.
  if ([0, 1, 2, 5, 14, 15, 16].includes(info.eInstallState)) return pending();
  if (ids(info).length && !matches(info)) return fail('appid_not_confirmed');
  if ([0, 1, 2, 5].includes(info.eInstallState) || !ids(info).length) return pending();
  if (!matches(info)) return fail('appid_not_confirmed');
  if (info.eInstallState !== showConfig || info.eAppError !== 0 || info.bIsBackupInstall === true) return fail('steam_required');
  if (info.iInstallFolder !== folder) {
    if (info.bCanChangeInstallFolder !== true) return fail('disk_locked');
    installs.SetInstallFolder(folder);
    info = await read();
  }
  if (!owned() || session.invalid || !matches(info) || info.eInstallState !== showConfig || info.iInstallFolder !== folder || info.eAppError !== 0) return fail('state_or_disk_changed');
  if (!numeric(info.nDiskSpaceRequired) || info.nDiskSpaceRequired <= 0 || !numeric(info.nDiskSpaceAvailable)) return pending();
  session.required = info.nDiskSpaceRequired;
  session.ready = true;
  session.expires = Date.now() + 120000;
  if (session.timer) clearTimeout(session.timer);
  return { ok: true, status: 'ready', appid: request.appid, ticket: session.ticket, folder,
    detail: {uri_triggered:session.uriTriggered, state:info.eInstallState, apps:ids(info), current:info.currentAppID},
    required_bytes: session.required, available_bytes: info.nDiskSpaceAvailable,
    can_install: numeric(disk.nFreeSpace) && Math.min(disk.nFreeSpace, info.nDiskSpaceAvailable) >= session.required,
    disks: folders.filter(item => Number.isInteger(item.nFolderIndex) && item.nFolderIndex >= 0).map(item => ({
      index: item.nFolderIndex, label: String(item.strUserLabel || item.strDriveName || `Диск ${item.nFolderIndex + 1}`).slice(0, 60),
      mounted: item.bIsMounted === true, free_bytes: numeric(item.nFreeSpace) ? item.nFreeSpace : null,
    })) };
}
